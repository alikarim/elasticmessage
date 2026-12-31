//! Upgrade the unpublished v3 pairing prototype in the same transaction that
//! installs the current schema. History routing only knows the current names.
use rusqlite::Connection;

pub(crate) fn install_history(db: &Connection) -> anyhow::Result<()> {
    let tx = db.unchecked_transaction()?;
    let has = |name| tx.table_exists(Some("main"), name);
    let names = has("app_endpoints")?;
    let routes = has("app_projects")?;
    if names || routes {
        anyhow::ensure!(
            names && routes && !has("client_participants")? && !has("client_projects")?,
            "incomplete or mixed preview history tables. Restore a consistent store from backup"
        );
        tx.execute_batch(
            "DROP TRIGGER app_name_reserved;
             DROP TRIGGER app_name_free;
             DROP TRIGGER app_no_delivery;",
        )?;
    }
    tx.execute_batch(include_str!("history-v3.sql"))?;
    if names {
        // Copy through the current constraints. A missing name or a collision
        // rolls back both the new tables and the removal of the old guards.
        tx.execute_batch(
            "INSERT INTO client_participants(name) SELECT name FROM app_endpoints;
             INSERT INTO client_projects(name,project) SELECT name,project FROM app_projects;
             DROP TABLE app_projects;
             DROP TABLE app_endpoints;",
        )?;
    }
    tx.commit()?;
    Ok(())
}
