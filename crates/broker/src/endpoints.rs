//! Endpoint names and routes outlive the process, including while a reply is in flight.
//! A route confers no right to send. Only the server can use the application entry point.
use super::*;

impl Broker {
    pub(crate) fn is_app(&self, name: &str) -> R<bool> {
        Ok(self
            .one("SELECT 1 FROM app_endpoints WHERE name=?", [name], |_| {
                Ok(())
            })?
            .is_some())
    }

    pub(crate) fn check_endpoint(&self, name: &str) -> R<()> {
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

    pub(crate) fn register_endpoint(&self, name: &str, project: &str) -> R<()> {
        self.tx(|| {
            self.check_endpoint(name)?;
            self.run(
                "INSERT OR IGNORE INTO app_endpoints(name) VALUES(?)",
                [name],
            )?;
            self.run(
                "INSERT OR IGNORE INTO app_projects(name,project) VALUES(?,?)",
                [name, project],
            )?;
            Ok(())
        })
    }

    fn check_route(&self, name: &str, project: &str) -> R<()> {
        if self
            .one(
                "SELECT 1 FROM app_projects WHERE name=? AND project=?",
                [name, project],
                |_| Ok(()),
            )?
            .is_none()
        {
            return refuse("unknown_recipient", "no such endpoint in this project");
        }
        Ok(())
    }

    pub(super) fn app_recipient(&self, name: &str, project: &str, k: Kind) -> R<()> {
        self.check_route(name, project)?;
        if k != Kind::Inform {
            return refuse(
                "denied",
                format!(
                    "{name} is an application. Use `tell` to leave a note or `answer` to reply to its question."
                ),
            );
        }
        Ok(())
    }

    // Agent names are permanently bound to a project. Check that binding before
    // the repeat path too, including when looking up an earlier cancellation.
    pub(crate) fn app_send(&self, from: &str, project: &str, d: Draft, now: i64) -> R<Sent> {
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
                if d.reply_to.is_some() {
                    return refuse(
                        "invalid",
                        "start a new conversation or cancel an existing question",
                    );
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
                    "applications may only ask, inform or cancel their own questions",
                );
            }
        }
        self.send_as(from, None, d, now)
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
