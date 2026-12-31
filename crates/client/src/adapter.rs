//! What an adapter in this repository offers to an app that starts agents. Not a part of the protocol: an adapter
//! in another language needs only the protocol.
use crate::Client;
use std::{any::Any, process::Command};

/// The commands of the app with which a host, or an adapter, calls back into it.
pub struct Back {
    /// Serves the agent's tools. `--page BYTES` may follow: the longest result that the host shows whole.
    pub tools: Vec<String>,
    /// Runs one hook; the name of the event follows.
    pub hook: Vec<String>,
    /// Runs the command that follows, and ends it when the app is gone.
    pub guard: Vec<String>,
}
pub struct Launch<'a> {
    pub reference: Option<&'a str>,
    pub resume: bool,
    pub notice: &'a str,
    pub args: &'a [String],
    pub worktree: Option<&'a std::path::Path>,
    pub back: &'a Back,
}
impl Launch<'_> {
    /// Apply to the terminal and to any companion that executes host work.
    pub fn prepare_host(&self, command: &mut Command) {
        if let Some(dir) = self.worktree {
            command.current_dir(dir).env("PWD", dir);
            for var in [
                "GIT_DIR",
                "GIT_WORK_TREE",
                "GIT_COMMON_DIR",
                "GIT_INDEX_FILE",
                "GIT_PREFIX",
            ] {
                command.env_remove(var);
            }
        }
    }
}
/// The program for the person's terminal, and what has to stay alive beside it.
pub struct Start {
    pub command: Command,
    pub beside: Option<Box<dyn Any>>,
}

pub trait Adapter {
    /// As it is typed and stored.
    fn name(&self) -> &'static str;
    /// The executable needed by this host, if different from its stored identity.
    fn executable(&self) -> &'static str {
        self.name()
    }
    /// As people know it.
    fn title(&self) -> &'static str;
    /// The id of a new conversation, if the host lets us choose it.
    fn new_reference(&self) -> Option<String> {
        None
    }
    /// What the program is told when it starts. The person can always see it.
    fn notice(&self, name: &str, tasks: &[String]) -> String {
        crate::notice(name, tasks)
    }
    /// False if the adapter cannot see when a conversation ends: then work that was interrupted could be done twice.
    fn takes_tasks(&self) -> bool {
        true
    }
    /// Asked before the name is taken: whether the person's own options can be used.
    fn accepts(&self, _args: &[String]) -> anyhow::Result<()> {
        Ok(())
    }
    fn start(&self, c: &Client, l: &Launch) -> anyhow::Result<Start>;
    /// One of the host's hooks ran. The result is the exit code.
    fn hook(&self, _: &Client, _event: &str) -> i32 {
        0
    }
}
