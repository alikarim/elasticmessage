//! The gate is a real child. The kernel identity sampled while it waits is
//! checked again after exec and on every short-lived adapter connection.
use super::*;
use em_client::{Client, adapter::Launch, remote::LaunchHost};
use std::{
    cell::RefCell,
    io::PipeWriter,
    os::unix::{
        fs::DirBuilderExt,
        net::{UnixListener, UnixStream},
        process::CommandExt,
    },
    process::{Child, Command},
};

const BRIDGE: &str = "EM_REMOTE_BRIDGE";

pub(super) fn internal(args: &[String]) -> anyhow::Result<()> {
    let a = args.iter().map(String::as_str).collect::<Vec<_>>();
    if let ["--remote-gate", n, parent, path, exe, rest @ ..] = &a[..] {
        anyhow::ensure!(std::env::var_os(BRIDGE).is_none(), "nested launch");
        let mut input = pipe(n)?;
        let mut byte = [0u8];
        input.read_exact(&mut byte)?;
        drop(input);
        anyhow::ensure!(
            byte == [1] && unsafe { libc::getppid() } == parent.parse::<i32>()?,
            "gate closed"
        );
        // This helper is single-threaded. Platform libraries can retain
        // additional descriptors during bootstrap. Pass only stdio to the host.
        let directory = if cfg!(target_os = "linux") {
            "/proc/self/fd"
        } else {
            "/dev/fd"
        };
        for entry in std::fs::read_dir(directory)? {
            let fd = entry?.file_name().to_string_lossy().parse::<i32>()?;
            if fd >= 3 && unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() != Some(libc::EBADF) {
                    return Err(error.into());
                }
            }
        }
        let err = Command::new(exe).args(rest).env(BRIDGE, path).exec();
        return Err(err.into());
    }
    let (home, ops) = match &a[..] {
        ["--remote-bridge", dir, tail @ ..] => {
            let d = PathBuf::from(dir);
            anyhow::ensure!(
                std::env::var_os(BRIDGE).is_none_or(|p| p == d),
                "wrong launch"
            );
            // This is the single-threaded callback entry point, before MCP starts.
            unsafe { std::env::set_var(BRIDGE, &d) };
            (d, tail)
        }
        _ => (
            PathBuf::from(std::env::var_os(BRIDGE).ok_or(Error::Denied)?),
            &a[..],
        ),
    };
    let c = Client {
        home,
        broker: vec![],
    };
    match ops {
        ["begin", action] if c.call("action.begin", json!({"action":action}))? == true => Ok(()),
        ["mcp"] => em_tools::serve(&c, None),
        ["mcp", "--page", n] => em_tools::serve(&c, Some(n.parse()?)),
        ["hook", "claude", event] => std::process::exit(
            crate::adapter("claude")
                .ok_or(Error::Profile)?
                .hook(&c, event),
        ),
        _ => Err(Error::Denied.into()),
    }
}

pub(super) fn quiet(pid: i64, start: i64) -> bool {
    if pid <= 1 || pid > i32::MAX as i64 || em_peer::alive(pid, start) {
        return false;
    }
    unsafe {
        libc::kill(-(pid as i32), 0) == -1
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
    }
}

struct Host<'a> {
    proc: em_peer::Proc,
    gate: RefCell<Option<PipeWriter>>,
    adapter: &'a str,
}
impl LaunchHost for Host<'_> {
    fn identity(&self) -> (i64, i64) {
        (self.proc.pid, self.proc.start)
    }
    fn alive(&self) -> bool {
        !INTERRUPTED.load(Ordering::Relaxed) && em_peer::alive(self.proc.pid, self.proc.start)
    }
    fn peer(&self, s: &UnixStream) -> bool {
        self.alive() && em_peer::of(s).is_some_and(|p| p.chain.contains(&self.identity()))
    }
    fn quiescent(&self, pid: i64, start: i64) -> bool {
        quiet(pid, start)
    }
    fn adapter(&self) -> &str {
        self.adapter
    }
    fn release(&self, check: bool) -> Result<()> {
        if !self.alive() {
            return Err(Error::Quiescence);
        }
        if check {
            eprintln!(
                "Check-first recovery. Inspect prior work and report evidence. Do not repeat an earlier action."
            )
        }
        self.gate
            .borrow_mut()
            .take()
            .ok_or(Error::Quiescence)?
            .write_all(&[1])?;
        Ok(())
    }
}
struct Directory(PathBuf);
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// Give a foreground child its own process group. Restore the foreground
// terminal even on failed launch. A surviving group blocks replacement.
struct Foreground(Option<(File, i32)>);
impl Foreground {
    fn new(pid: i32) -> Self {
        let tty = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .ok();
        Self(tty.and_then(|tty| unsafe {
            let old = libc::tcgetpgrp(tty.as_raw_fd());
            if old != libc::getpgrp() || libc::tcsetpgrp(tty.as_raw_fd(), pid) != 0 {
                return None;
            }
            Some((tty, old))
        }))
    }
}
impl Drop for Foreground {
    fn drop(&mut self) {
        if let Some((tty, old)) = &self.0 {
            unsafe {
                let saved = libc::signal(libc::SIGTTOU, libc::SIG_IGN);
                libc::tcsetpgrp(tty.as_raw_fd(), *old);
                libc::signal(libc::SIGTTOU, saved);
            }
        }
    }
}
fn reap(child: &mut Child) -> Result<()> {
    if let Some(status) = child.try_wait()? {
        return if status.success() {
            Ok(())
        } else {
            Err(Error::Rejected)
        };
    }
    // Still our unreaped child, so its group number cannot have been reused.
    let group = -(child.id() as i32);
    unsafe {
        libc::kill(group, libc::SIGTERM);
    }
    for _ in 0..20 {
        if child.try_wait()?.is_some() {
            return Err(Error::Quiescence);
        }
        std::thread::sleep(Duration::from_millis(25))
    }
    unsafe {
        libc::kill(group, libc::SIGKILL);
    }
    child.wait()?;
    Err(Error::Quiescence)
}
fn options<'a>(
    name: &str,
    host: &str,
    args: &'a [String],
) -> Result<(Vec<String>, bool, &'a [String])> {
    let (mut tasks, mut replace, mut seen) = (None, false, false);
    let mut rest = args;
    while let Some((flag, tail)) = rest.split_first() {
        rest = tail;
        match flag.as_str() {
            "--" => break,
            "--replace" if !replace => replace = true,
            "--name" if !seen && tail.first().is_some_and(|s| s == name) => {
                seen = true;
                rest = &tail[1..]
            }
            "--tasks-from" if tasks.is_none() && !tail.is_empty() => {
                tasks = Some(if tail[0].is_empty() {
                    vec![]
                } else {
                    tail[0].split(',').map(str::to_owned).collect::<Vec<_>>()
                });
                rest = &tail[1..]
            }
            _ => return Err(Error::Profile),
        }
    }
    let tasks = tasks.unwrap_or_default();
    if host == "mcp" && (rest.is_empty() || !tasks.is_empty()) {
        return Err(Error::Profile);
    }
    if host == "claude"
        && rest.iter().any(|s| {
            s.starts_with("--resume")
                || s.starts_with("--continue")
                || s.starts_with("--worktree")
                || s.starts_with("-w")
                || s.starts_with("--session-id")
        })
    {
        return Err(Error::Profile);
    }
    Ok((tasks, replace, rest))
}
pub(super) async fn run(profiles: &Profiles, r: &Remote, argv: &[String]) -> Result<()> {
    let Mode::Agent { name, .. } = &r.profile().mode else {
        return Err(Error::Denied);
    };
    let (host, args) = argv.split_first().ok_or(Error::Profile)?;
    let (tasks, replace, rest) = options(name, host, args)?;
    let adapter = crate::adapter(host).ok_or(Error::Profile)?;
    adapter.accepts(rest).map_err(|_| Error::Profile)?;
    let supervisor = r.supervisor(profiles)?;
    let pending = supervisor.pending()?;
    if pending != json!([]) {
        eprintln!("Remote records for review {pending}")
    }
    let root = std::fs::canonicalize("/tmp")?;
    let path = root.join(format!(
        "em-{}-{}",
        std::process::id(),
        u128::from_be_bytes({
            let mut bytes = [0; 16];
            File::open("/dev/urandom")?.read_exact(&mut bytes)?;
            bytes
        })
    ));
    std::fs::DirBuilder::new().mode(0o700).create(&path)?;
    let _dir = Directory(path.clone());
    let listener = UnixListener::bind(path.join("broker.sock"))?;
    let c = Client {
        home: path.clone(),
        broker: vec![],
    };
    let mut back = crate::back(&path, host).map_err(|_| Error::Profile)?;
    back.tools[1] = "--remote-bridge".into();
    back.hook[1] = "--remote-bridge".into();
    back.guard.clear();
    let notice = adapter.notice(name, &tasks)
        + " For remote tasks, inspect prior work first. Use the one-time begin check supplied by acceptance. If absent or refused, stop. Do not repeat an earlier effect.";
    em_client::private_dir(&path.join("run"))?;
    em_client::private_file(&path.join("run").join(format!("{name}.txt")), false)?
        .write_all(notice.as_bytes())?;
    let reference = adapter.new_reference();
    let l = Launch {
        reference: reference.as_deref(),
        resume: false,
        notice: &notice,
        args: rest,
        back: &back,
        worktree: None,
    };
    let program = adapter.start(&c, &l).map_err(|_| Error::Profile)?.command;
    let (input, gate) = std::io::pipe()?;
    let fd = input.as_raw_fd();
    if fd < 3 {
        return Err(Error::Storage);
    }
    let mut start = Command::new(std::env::current_exe()?);
    start
        .args([
            "--remote-gate",
            &fd.to_string(),
            &std::process::id().to_string(),
        ])
        .arg(&path)
        .arg(program.get_program())
        .args(program.get_args())
        .process_group(0);
    // Only the child inherits the read end. No bearer or profile descriptor
    // crosses exec. fcntl is async-signal-safe in the post-fork child.
    unsafe {
        start.pre_exec(move || {
            if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
        for sig in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP, libc::SIGQUIT] {
            libc::signal(sig, interrupted as *const () as usize);
        }
    }
    let mut child = start.spawn()?;
    drop(input);
    let Some(proc) = em_peer::process(i64::from(child.id())) else {
        drop(gate);
        let _ = reap(&mut child);
        return Err(Error::Quiescence);
    };
    let _foreground = Foreground::new(child.id() as i32);
    let h = Host {
        proc,
        adapter: host,
        gate: RefCell::new(Some(gate)),
    };
    let outcome = supervisor.run(&h, listener, tasks, replace).await;
    drop(h);
    let status = reap(&mut child);
    outcome.and(status)
}
