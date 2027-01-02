use super::{Broker, LIVE, R};

/// Counts at the image cut. Held counts include work already with the operator.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RestoreCounts {
    pub sessions_fenced: u64,
    pub tasks_held: u64,
    pub questions_held: u64,
    pub deliveries_withdrawn: u64,
}

impl Broker {
    /// Offline maintenance on an exclusively held staging copy. Call before
    /// advancing time or serving any requests. The caller fences host authority
    /// separately, and must discard the copy on an ambiguous commit.
    pub fn quarantine_after_restore(&mut self, now: i64) -> R<RestoreCounts> {
        // at(), gone() and to_person() can all process deadlines first.
        self.tx(|| {
            let sessions = self.run("UPDATE sessions SET state='gone' WHERE state<>'gone'", [])?;
            let withdrawn = self.run(
                "UPDATE deliveries SET state='expired',deliver_at=NULL,lease_until=NULL,not_before=NULL
                 WHERE state IN ('queued','claimed')", [])?;
            self.run("UPDATE deliveries SET deliver_at=NULL WHERE deliver_at IS NOT NULL", [])?;
            let mut counts = RestoreCounts {
                sessions_fenced: sessions as u64,
                deliveries_withdrawn: withdrawn as u64,
                ..Default::default()
            };
            // Do not create check prompts or confer visibility. Keep the
            // original delivery generations, claims, findings and attempts.
            for (task, state) in [(true, "uncertain"), (false, "escalated")] {
                let filter = format!("o.state IN {LIVE} AND (m.kind='task')=?1");
                let count = self.one(&format!(
                    "SELECT count(*) FROM obligations o JOIN messages m ON m.seq=o.message_seq
                     WHERE {filter}"), [task], |r| r.get::<_,i64>(0))?.unwrap_or_default() as u64;
                if task {
                    counts.tasks_held = count;
                } else {
                    counts.questions_held = count;
                }
                self.run(&format!("INSERT INTO obligation_events(message_seq,event,cause,why,at)
                     SELECT o.message_seq,?2,'broker','time_unknown',?3 FROM obligations o
                     JOIN messages m ON m.seq=o.message_seq WHERE {filter} AND o.state<>?2
                     ORDER BY o.message_seq"), rusqlite::params![task,state,self.day(now)])?;
                self.run(&format!("UPDATE obligations SET state=?2, cause='time_unknown',
                     start_at=NULL,outcome_at=NULL,time_unknown=1,interrupted=?1
                     WHERE message_seq IN (SELECT o.message_seq FROM obligations o
                     JOIN messages m ON m.seq=o.message_seq WHERE {filter})
                     AND (state<>?2 OR cause IS NOT 'time_unknown' OR start_at IS NOT NULL
                          OR outcome_at IS NOT NULL OR time_unknown<>1 OR interrupted<>?1)"),
                    rusqlite::params![task,state])?;
            }
            Ok(counts)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::text;
    use super::*;
    use crate::{Caller, Draft, Open, Point};
    use em_protocol::Kind;

    fn open(b: &Broker, name: &str, pid: i64, now: i64) -> Caller {
        let o = Open {
            name: name.into(),
            host: "test".into(),
            host_ref: None,
            project: "p".into(),
            tasks_from: vec!["alice".into()],
        };
        let v = b
            .open_session(&Caller::Operator, &o, (pid, 1), now)
            .unwrap();
        Caller::Agent {
            session: v["session"].as_str().unwrap().into(),
            name: name.into(),
        }
    }
    #[test]
    fn b02_b03_before_limits_preserves_visibility_and_history() {
        let mut b = Broker::open(std::path::Path::new(":memory:")).unwrap();
        let a = open(&b, "alice", 1, 0);
        let Caller::Agent { session: sid, .. } = open(&b, "bob", 2, 0) else {
            unreachable!()
        };
        let send = |kind, label: &str| {
            b.send(
                &a,
                Draft {
                    id: None,
                    to: vec!["bob".into()],
                    kind,
                    parts: text(label),
                    reply_to: None,
                    timing: Default::default(),
                    expires_in_s: None,
                    deliver_within_s: Some(10),
                    start_within_s: None,
                    attempt: None,
                },
                1,
            )
            .unwrap()
            .id
        };
        let seen = send(Kind::Task, "seen");
        let batch = b.take(&sid, Point::Inbox, 2).unwrap().unwrap();
        b.confirm(&sid, &batch.receipt, 2).unwrap();
        let lost = send(Kind::Task, "lost");
        let claim = b.take(&sid, Point::Inbox, 3).unwrap().unwrap();
        send(Kind::Ask, "question");
        send(Kind::Inform, "notice");
        let counts = b.quarantine_after_restore(5000).unwrap();
        assert_eq!(
            counts,
            RestoreCounts {
                sessions_fenced: 2,
                tasks_held: 2,
                questions_held: 1,
                deliveries_withdrawn: 3
            }
        );
        b.confirm(&sid, &claim.receipt, 5000).unwrap();
        assert!(!b.debt(&lost).unwrap().unwrap().visible);
        let changes = b.db.total_changes();
        b.quarantine_after_restore(5001).unwrap();
        assert_eq!(changes, b.db.total_changes());
        b.restarted(6000, |_, _| false).unwrap();
        let who = open(&b, "bob", 3, 6001);
        let Caller::Agent { ref session, .. } = who else {
            unreachable!()
        };
        assert!(b.pending(session, false, 6002).unwrap().is_none());
        assert!(b.take(session, Point::Inbox, 6003).unwrap().is_none());
        assert!(
            b.checked(&who, &lost, Some(1), "check", "unclear", "no", 6004)
                .is_err()
        );
        b.checked(&who, &seen, Some(1), "check", "unclear", "yes", 6004)
            .unwrap();
        assert_eq!(b.debt(&lost).unwrap().unwrap().state, "uncertain");
    }

    #[test]
    fn b02_retried_timed_and_closed_obligations() {
        for state in [
            "open",
            "accepted",
            "uncertain",
            "escalated",
            "answered",
            "failed",
            "declined",
            "expired",
            "cancelled",
        ] {
            for timer in ["start_at", "outcome_at"] {
                let mut b = Broker::open(std::path::Path::new(":memory:")).unwrap();
                let alice = open(&b, "alice", 1, 0);
                open(&b, "bob", 2, 0);
                let d:Draft=serde_json::from_value(serde_json::json!({"kind":"task","to":["bob"],"parts":[{"type":"text","text":"work"}]})).unwrap();
                let id = b.send(&alice, d, 1).unwrap().id;
                let live = matches!(state, "open" | "accepted" | "uncertain" | "escalated");
                // Exercise each stored classification independently of
                // whatever path brought the original attempt there.
                b.db.execute(
                    &format!("UPDATE obligations SET state=?1,attempt=3,{timer}=?2"),
                    rusqlite::params![state, live.then_some(2)],
                )
                .unwrap();
                if !live {
                    b.db.execute("UPDATE deliveries SET state='expired'", [])
                        .unwrap();
                }
                let before =
                    b.db.query_row("SELECT count(*) FROM obligation_events", [], |r| {
                        r.get::<_, i64>(0)
                    })
                    .unwrap();
                let c = b.quarantine_after_restore(100).unwrap();
                b.advance(200).unwrap();
                let debt = b.debt(&id).unwrap().unwrap();
                assert_eq!(debt.state, if live { "uncertain" } else { state });
                assert_eq!(debt.attempt, 3);
                assert_eq!((debt.interrupted, debt.unknown), (live, live));
                assert_eq!(c.tasks_held, u64::from(live));
                let after =
                    b.db.query_row("SELECT count(*) FROM obligation_events", [], |r| {
                        r.get::<_, i64>(0)
                    })
                    .unwrap();
                assert_eq!(after - before, i64::from(live && state != "uncertain"));
            }
        }
    }
}
