//! Track observable store changes on this SQLite connection.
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
