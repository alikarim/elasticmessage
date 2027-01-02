//! Foreground remote commands. No path through local broker startup.
mod launch;
use em_client::remote::{Credential, Error, Mode, Profile, Profiles, Remote, Result, block_on};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::unix::{
        fs::{FileTypeExt, OpenOptionsExt},
        io::{AsRawFd, FromRawFd},
    },
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub const HELP: &str =
    "em connect ALIAS --url https://HOST:PORT --ca ROOT.der --room ROOM --incarnation ID
    --mode observer|history|agent [--name NAME] [--host-slot SLOT] [--leaf-sha256 HEX] [--allow-remote]
em --server ALIAS status [--json] | watch | pending | receipt ID | recover ID
em --server ALIAS inform NAME TEXT | ask NAME TEXT | cancel QUESTION_ID
em --server ALIAS run claude|mcp [--name NAME] [--tasks-from A,B] [--replace] -- HOST_ARGS
em --server ALIAS stop | reconcile ACTION --note-fd N
    Supply the bearer at the terminal prompt or append --credential-fd N for a pipe.
    Use a new alias when the room incarnation, credential or trust changes.";

fn pipe(n: &str) -> Result<File> {
    let fd = n
        .parse::<i32>()
        .ok()
        .filter(|v| *v >= 3)
        .ok_or(Error::Credential)?;
    // Startup consumes the explicitly inherited descriptor before creating a runtime.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
        return Err(Error::Credential);
    }
    let f = unsafe { File::from_raw_fd(fd) };
    if !f.metadata()?.file_type().is_fifo() {
        return Err(Error::Credential);
    }
    Ok(f)
}

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
extern "C" fn interrupted(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

// Bound the whole input, including waiting for EOF after a pipe's first line.
// The prompt is single-threaded. A signal between reads also cancels it.
struct Input<'a>(&'a File, Instant);
impl Read for Input<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut f = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        loop {
            let left = self.1.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(std::io::ErrorKind::TimedOut.into());
            }
            if INTERRUPTED.load(Ordering::Relaxed) {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            let ms = left.as_millis().clamp(1, 250) as i32;
            match unsafe { libc::poll(&mut f, 1, ms) } {
                0 => continue,
                -1 => return Err(std::io::Error::last_os_error()),
                _ => return self.0.read(buf),
            }
        }
    }
}
fn credential(f: &File, terminal: bool) -> Result<Credential> {
    let c = Credential::read(Input(f, Instant::now() + Duration::from_secs(60)), terminal)?;
    if INTERRUPTED.load(Ordering::Relaxed) {
        return Err(Error::Credential);
    }
    Ok(c)
}
struct Prompt {
    tty: File,
    old: libc::termios,
    handlers: Vec<(i32, libc::sigaction)>,
}
impl Drop for Prompt {
    fn drop(&mut self) {
        unsafe {
            libc::tcsetattr(self.tty.as_raw_fd(), libc::TCSAFLUSH, &self.old);
            for (sig, old) in self.handlers.iter().rev() {
                libc::sigaction(*sig, old, std::ptr::null_mut());
            }
        }
        let _ = writeln!(self.tty);
    }
}
fn prompt() -> Result<Credential> {
    let tty = OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/tty")
        .map_err(|_| Error::Credential)?;
    let fd = tty.as_raw_fd();
    // Single-threaded at this point. Interrupt the read and restore terminal state
    // before reporting the failure. No allocations or terminal I/O in the handler.
    let mut guard = unsafe {
        let mut original = std::mem::zeroed();
        if libc::tcgetattr(fd, &mut original) != 0 {
            return Err(Error::Credential);
        }
        let mut g = Prompt {
            tty,
            old: original,
            handlers: Vec::new(),
        };
        for s in [
            libc::SIGINT,
            libc::SIGHUP,
            libc::SIGTERM,
            libc::SIGQUIT,
            libc::SIGTSTP,
        ] {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = interrupted as *const () as usize;
            libc::sigemptyset(&mut action.sa_mask);
            let mut old = std::mem::zeroed();
            if libc::sigaction(s, &action, &mut old) != 0 {
                return Err(Error::Credential);
            }
            g.handlers.push((s, old));
        }
        let mut quiet = original;
        quiet.c_lflag &= !(libc::ECHO | libc::ECHONL);
        if libc::tcsetattr(fd, libc::TCSAFLUSH, &quiet) != 0 {
            return Err(Error::Credential);
        }
        g
    };
    write!(guard.tty, "Room bearer: ")?;
    credential(&guard.tty, true)
}
fn configure(args: &[String]) -> Result<Profile> {
    let mut opts = std::collections::HashMap::new();
    let mut iter = args.iter();
    let mut remote = false;
    while let Some(k) = iter.next() {
        match k.as_str() {
            "--allow-remote" if !remote => remote = true,
            "--url" | "--ca" | "--room" | "--incarnation" | "--mode" | "--name"
            | "--leaf-sha256" | "--host-slot" => {
                let value = iter.next().ok_or(Error::Profile)?;
                if opts.insert(k.as_str(), value.clone()).is_some() {
                    return Err(Error::Profile);
                }
            }
            _ => return Err(Error::Profile),
        }
    }
    let slot = opts.remove("--host-slot");
    let mode = match (opts.remove("--mode").as_deref(), opts.remove("--name")) {
        (Some("agent"), Some(name)) => Mode::Agent {
            name,
            host_slot: slot.ok_or(Error::Profile)?,
        },
        (Some("observer"), None) if slot.is_none() => Mode::Observer,
        (Some("history"), Some(n)) if slot.is_none() => Mode::History(n),
        _ => return Err(Error::Profile),
    };
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(opts.remove("--ca").ok_or(Error::Profile)?)?;
    if !f.metadata()?.is_file() {
        return Err(Error::Profile);
    }
    let mut ca = Vec::new();
    f.take(65537).read_to_end(&mut ca)?;
    Ok(Profile {
        origin: opts.remove("--url").ok_or(Error::Profile)?,
        room: opts.remove("--room").ok_or(Error::Profile)?,
        incarnation: opts.remove("--incarnation").ok_or(Error::Profile)?,
        mode,
        ca,
        allow_remote: remote,
        pin: opts.remove("--leaf-sha256"),
    })
}
fn report(v: Value) -> Result<()> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{v}").map_err(|_| Error::Network)?;
    out.flush().map_err(|_| Error::Network)
}

pub fn selected(a: &[String]) -> bool {
    matches!(
        a.first().map(String::as_str),
        Some("connect" | "--server" | "--remote-bridge" | "--remote-gate")
    ) || std::env::var_os("EM_REMOTE_BRIDGE").is_some()
}

pub fn command(args: &[String]) -> anyhow::Result<()> {
    if std::env::var_os("EM_REMOTE_BRIDGE").is_some()
        || matches!(
            args.first().map(String::as_str),
            Some("--remote-bridge" | "--remote-gate")
        )
    {
        return launch::internal(args);
    }
    if args.len() == 2 && args[1] == "--help" {
        println!("{HELP}");
        return Ok(());
    }
    let (args, input) = match args {
        [args @ .., flag, n] if flag == "--credential-fd" => (args, Some(pipe(n)?)),
        _ => (args, None),
    };
    let [entry, alias, rest @ ..] = args else {
        anyhow::bail!("{HELP}")
    };
    let connect = entry == "connect";
    let a = rest.iter().map(String::as_str).collect::<Vec<_>>();
    if !connect
        && !matches!(
            &a[..],
            ["status"]
                | ["status", "--json"]
                | ["watch" | "pending" | "stop"]
                | ["run", "claude" | "mcp", ..]
                | ["reconcile", _, "--note-fd", _]
                | ["recover" | "receipt" | "cancel", _]
                | ["inform" | "ask", _, _]
        )
    {
        anyhow::bail!("unsupported remote command. Use a listed command for this profile.\n{HELP}")
    }
    let profile = if connect {
        Some(configure(rest)?)
    } else {
        None
    };
    let note = if let ["reconcile", _, "--note-fd", n] = &a[..] {
        if input
            .as_ref()
            .is_some_and(|fd| n.parse::<i32>().ok() == Some(fd.as_raw_fd()))
        {
            return Err(Error::Credential.into());
        }
        Some(pipe(n)?)
    } else {
        None
    };
    let credential = match input {
        Some(f) => credential(&f, false)?,
        None => prompt()?,
    };
    let home = PathBuf::from(std::env::var_os("HOME").ok_or(Error::Storage)?);
    let profiles = Profiles::open(&home)?;
    block_on(async {
        if let Some(p) = profile {
            let r = Remote::connect(p, credential).await?;
            r.save(&profiles, alias)?;
            return report(json!({"profile":alias,"room":r.profile().room,"read":r.readable()}));
        }
        if a == ["pending"] {
            return report(profiles.pending(alias, &credential).await?);
        }
        let p = profiles.load(alias, &credential)?;
        let pending = if a.first() == Some(&"status") {
            match profiles.pending(alias, &credential).await {
                Ok(v) => v,
                Err(Error::Busy) if matches!(p.mode, Mode::Agent { .. }) => {
                    json!({"unavailable":"busy"})
                }
                Err(e) => return Err(e),
            }
        } else {
            Value::Null
        };
        let r = Remote::connect(p, credential).await?;
        match &a[..] {
            ["run", ..] => launch::run(&profiles, &r, &rest[1..]).await,
            ["stop"] => r.supervisor(&profiles)?.recover_stop(launch::quiet).await,
            ["reconcile", action, ..] => {
                let f = note.ok_or(Error::Profile)?;
                let mut text = String::new();
                Input(&f, Instant::now() + Duration::from_secs(60))
                    .take(16001)
                    .read_to_string(&mut text)?;
                report(r.supervisor(&profiles)?.reconcile(action, &text).await?)
            }
            ["watch"] if matches!(r.profile().mode, Mode::Agent { .. }) => Err(Error::Denied),
            ["status", ..] => {
                let view = if r.readable() {
                    Some(r.snapshot(None).await?)
                } else {
                    None
                };
                let p = r.profile();
                if matches!(p.mode, Mode::Agent { .. }) && a.len() == 1 {
                    println!("Room read verified. This command opens no agent session.")
                }
                if a.len() == 2 {
                    return report(
                        json!({"format":"remote/1","origin":p.origin,"room":p.room,"mode":p.mode,"read":r.readable(),"snapshot":view,"pending":pending}),
                    );
                }
                if !pending.is_array() {
                    println!("{} · {} · pending records in use", p.origin, p.room)
                } else {
                    println!(
                        "{} · {} · {} pending records",
                        p.origin,
                        p.room,
                        pending.as_array().map_or(0, Vec::len)
                    );
                }
                if let Some(v) = view {
                    println!(
                        "{} participants · {} messages",
                        v.participants.as_array().unwrap().len(),
                        v.messages_seen
                    )
                } else {
                    println!("History sender verified. Room read unavailable.")
                }
                Ok(())
            }
            ["watch"] => {
                r.watch(|state| report(json!(state)).map_err(|_| Error::Storage))
                    .await
            }
            ["receipt", id] => report(r.receipt(id).await?),
            ["recover", id] => report(r.history(&profiles).await?.recover(id).await?),
            ["cancel", id] => report(
                r.history(&profiles)
                    .await?
                    .send("cancel", id, "Cancelled by sender")
                    .await?,
            ),
            [k, to, text] => report(r.history(&profiles).await?.send(k, to, text).await?),
            _ => Err(Error::Profile),
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn c05_consumed_before_child() {
        use std::os::unix::io::IntoRawFd;
        let (input, mut out) = std::io::pipe().unwrap();
        out.write_all(b"private-test-input\n").unwrap();
        drop(out);
        let raw = input.into_raw_fd();
        let f = pipe(&raw.to_string()).unwrap();
        assert_ne!(
            unsafe { libc::fcntl(raw, libc::F_GETFD) } & libc::FD_CLOEXEC,
            0
        );
        assert!(matches!(
            Credential::read(Input(&f, Instant::now()), false),
            Err(Error::Credential)
        ));
        let c = credential(&f, false).unwrap();
        drop(f);
        assert_eq!(unsafe { libc::fcntl(raw, libc::F_GETFD) }, -1);
        let child=std::process::Command::new("python3").args(["-c","import os,sys\ntry: os.fstat(int(sys.argv[1]))\nexcept OSError: sys.exit(0)\nsys.exit(1)",&raw.to_string()]).output().unwrap();
        assert!(child.status.success());
        assert!(!format!("{c:?}").contains("private-test-input"));
    }
}
