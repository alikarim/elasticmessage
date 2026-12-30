//! A cursor for one broker lifetime. No durable log or client state.
use super::{Shared, hung_up, limits, read};
use crate::broker::Caller;
use em_protocol::{Refusal, refuse};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{os::unix::net::UnixStream, time::Duration};

// TEMP writes participate in the transaction and its savepoints. No revision for
// rolled back work, clock checkpoints, a repeated state or the passage of time.
pub(crate) fn install(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TEMP TABLE change_cursor(rev INTEGER NOT NULL);
        INSERT INTO change_cursor VALUES(0);",
    )?;
    for table in [
        "sessions",
        "messages",
        "obligation_events",
        "findings",
        "deliveries",
    ] {
        db.execute_batch(&format!(
            "CREATE TEMP TRIGGER change_{table}_insert AFTER INSERT ON main.{table}
            BEGIN UPDATE change_cursor SET rev=rev+1; END;"
        ))?;
    }
    for (table, fields) in [
        ("sessions", "state"),
        ("deliveries", "state visible deliver_at"),
        (
            "obligations",
            "state attempt cause reminders checked interrupted time_unknown waits_for start_at late asked_at",
        ),
    ] {
        let changed = fields
            .split_whitespace()
            .map(|f| format!("OLD.{f} IS NOT NEW.{f}"))
            .collect::<Vec<_>>()
            .join(" OR ");
        db.execute_batch(&format!(
            "CREATE TEMP TRIGGER change_{table}_update AFTER UPDATE ON main.{table}
            WHEN {changed} BEGIN UPDATE change_cursor SET rev=rev+1; END;"
        ))?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wait {
    epoch: Option<String>,
    after_rev: Option<u64>,
    seconds: Option<u64>,
}

pub(super) fn wait(
    s: &Shared,
    peer: &crate::peer::Peer,
    socket: &UnixStream,
    params: Value,
) -> Result<Value, Refusal> {
    let w: Wait = read(params)?;
    if w.epoch.is_some() != w.after_rev.is_some() || w.epoch.as_ref().is_some_and(|x| x.len() > 64)
    {
        return refuse("invalid", "supply epoch and after_rev together");
    }
    let until = em_clock::elapsed() + Duration::from_secs(w.seconds.unwrap_or(20).min(30));
    let mut guard = s.0.lock().unwrap_or_else(limits::poisoned);
    let mut permit = None;
    loop {
        if guard.b.caller(&peer.chain)? != Caller::Operator {
            return refuse("denied", "only an operator may observe broker changes");
        }
        let rev = guard.b.revision()?;
        let changed = w.epoch.as_deref() != Some(&guard.epoch) || w.after_rev != Some(rev as u64);
        let left = until.saturating_sub(em_clock::elapsed());
        if changed || left.is_zero() || hung_up(socket) {
            return Ok(json!({"epoch":guard.epoch,"rev":rev,"changed":changed,"reach":true}));
        }
        if permit.is_none() {
            permit = guard.observers.acquire_up_to(8);
            if permit.is_none() {
                return refuse("rate_limited", "too many change observers");
            }
        }
        // Existing tick() owns process death and deadline checks. Recheck the
        // predicate under the same lock after every notification or timeout.
        guard =
            s.1.wait_timeout(guard, left.min(Duration::from_secs(1)))
                .unwrap_or_else(limits::poisoned)
                .0;
    }
}
