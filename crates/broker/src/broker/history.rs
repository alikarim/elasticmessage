//! Endpoint names and routes outlive the process, including while a reply is in flight.
//! A route confers no right to send. The server authenticates the sender.
use super::*;

pub(super) fn install(db: &Connection) -> rusqlite::Result<()> {
    let tx = db.unchecked_transaction()?;
    // Preserve routes and reserved names from the pre-release pairing prototype.
    // A conflicting destination aborts the transaction rather than merging grants.
    if tx.table_exists(Some("main"), "app_endpoints")? {
        tx.execute_batch(
            "ALTER TABLE app_endpoints RENAME TO client_participants;
             ALTER TABLE app_projects RENAME TO client_projects;
             DROP TRIGGER app_name_reserved;
             DROP TRIGGER app_name_free;
             DROP TRIGGER app_no_delivery;",
        )?;
    }
    tx.execute_batch(include_str!("../history-v3.sql"))?;
    tx.commit()
}

impl Broker {
    pub fn is_history(&self, name: &str) -> R<bool> {
        Ok(self
            .one(
                "SELECT 1 FROM client_participants WHERE name=?",
                [name],
                |_| Ok(()),
            )?
            .is_some())
    }

    pub fn check_endpoint(&self, name: &str) -> R<()> {
        if !name_ok(name) || matches!(name, "broker" | "user") {
            return refuse(
                "invalid",
                "choose a participant name other than broker or user",
            );
        }
        if self
            .one("SELECT 1 FROM agents WHERE name=?", [name], |_| Ok(()))?
            .is_some()
        {
            return refuse("denied", "that name already belongs to an agent");
        }
        Ok(())
    }

    pub fn register_endpoint(&self, name: &str, project: &str) -> R<()> {
        self.tx(|| {
            self.check_endpoint(name)?;
            self.run(
                "INSERT OR IGNORE INTO client_participants(name) VALUES(?)",
                [name],
            )?;
            self.run(
                "INSERT OR IGNORE INTO client_projects(name,project) VALUES(?,?)",
                [name, project],
            )?;
            Ok(())
        })
    }

    pub fn remove_route(&self, name: &str, project: &str) -> R<bool> {
        Ok(self.run(
            "DELETE FROM client_projects WHERE name=? AND project=?",
            [name, project],
        )? > 0)
    }

    pub fn routes_after(&self, name: &str, project: &str, limit: i64) -> R<Vec<(String, String)>> {
        self.rows("SELECT name,project FROM client_projects WHERE (name,project) > (?,?) ORDER BY name,project LIMIT ?",params![name,project,limit],|r|Ok((r.get(0)?,r.get(1)?)))
    }

    fn check_route(&self, name: &str, project: &str) -> R<()> {
        if self
            .one(
                "SELECT 1 FROM client_projects WHERE name=? AND project=?",
                [name, project],
                |_| Ok(()),
            )?
            .is_none()
        {
            return refuse("unknown_recipient", "no such endpoint in this project");
        }
        Ok(())
    }

    pub(super) fn check_history_recipient(&self, name: &str, project: &str, d: &Draft) -> R<()> {
        self.check_route(name, project)?;
        if d.kind != Kind::Inform {
            return refuse(
                "denied",
                format!(
                    "{name} reads history only. Use `tell` to leave a note or `answer` to reply to its question."
                ),
            );
        }
        if d.deliver_within_s.is_some() {
            return refuse(
                "invalid",
                format!("{name} reads history and cannot confirm delivery. Omit deliver_within_s."),
            );
        }
        Ok(())
    }

    // Agent names are permanently bound to a project. Check that binding before
    // the repeat path too, including when looking up an earlier cancellation.
    pub(super) fn check_history_sender(&self, from: &str, project: &str, d: &Draft) -> R<()> {
        self.check_route(from, project)?;
        if !d.id.as_deref().is_some_and(|id| id_ok(id, "msg_")) || d.attempt.is_some() {
            return refuse("invalid", "give a stable message id and omit attempt");
        }
        match d.kind {
            Kind::Cancel => {
                if !d.to.is_empty() {
                    return refuse("invalid", "cancel by reply_to alone");
                }
                let Some(o) = self.debt(d.reply_to.as_deref().unwrap_or_default())? else {
                    return refuse("not_open", "no such question");
                };
                if o.request.from != from
                    || o.request.kind != Kind::Ask
                    || !self.in_project(&o.debtor, project)?
                {
                    return refuse("not_yours", "cancel only your own question in this project");
                }
            }
            Kind::Ask | Kind::Inform => {
                if d.to.is_empty() {
                    return refuse(
                        "unknown_recipient",
                        "name at least one agent in this project",
                    );
                }
                if let Some(id) = &d.reply_to {
                    self.check_parent(from, project, id)?;
                }
                for t in &d.to {
                    if !self.in_project(t, project)? {
                        return refuse("unknown_recipient", "choose agents in this project");
                    }
                }
            }
            _ => {
                return refuse(
                    "denied",
                    "history participants may only ask, inform or cancel their own questions",
                );
            }
        }
        Ok(())
    }

    // An endpoint can span projects. Membership alone is insufficient.
    // Only the permanent worker bindings establish the original scope, even
    // if a route was revoked and the endpoint later paired elsewhere.
    fn check_parent(&self, from: &str, project: &str, id: &str) -> R<()> {
        let Some(parent) = self.message(id)? else {
            return refuse("invalid", "no such parent message");
        };
        if parent.from != from && !parent.to.iter().any(|n| n == from) {
            return refuse("not_yours", "the parent message is between others");
        }
        // A broker notice can refer to an undelivered inform as well as
        // a question. Both have an original message, only one has a debt.
        let source = if parent.from == "broker" {
            let Some(original) = self.message(parent.reply_to.as_deref().unwrap_or_default())?
            else {
                return refuse("not_yours", "cannot determine the project of that notice");
            };
            if original.from != from {
                return refuse("not_yours", "the notice is about another sender");
            }
            original
        } else {
            parent
        };
        let mut anchored = false;
        for name in std::iter::once(&source.from).chain(&source.to) {
            if name == from || self.is_history(name)? {
                continue;
            }
            if !self.in_project(name, project)? {
                return refuse("not_yours", "parent belongs to another project");
            }
            anchored = true;
        }
        if anchored {
            return Ok(());
        }
        refuse("not_yours", "the parent has no agent in this project")
    }

    fn in_project(&self, agent: &str, project: &str) -> R<bool> {
        Ok(self
            .one(
                "SELECT 1 FROM agents WHERE name=? AND project=?",
                [agent, project],
                |_| Ok(()),
            )?
            .is_some())
    }
}
