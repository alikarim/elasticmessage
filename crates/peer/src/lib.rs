//! Which process is calling, and which processes started it. The system answers; the caller is not asked.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
compile_error!(
    "only macOS and Linux are supported so far: peer identity needs a version for this system"
);
use std::os::{fd::AsRawFd, unix::net::UnixStream};

/// `start` tells a process from a later one with the same number. Only compare it: it is no time of day.
#[derive(Debug, Clone, Copy)]
pub struct Proc {
    pub pid: i64,
    pub start: i64,
    parent: i64,
    tty: bool,
    order: u64,
}

/// None when the process is gone, is a zombie, or belongs to somebody else.
#[cfg(target_os = "macos")]
pub fn process(pid: i64) -> Option<Proc> {
    // Keep the persisted identity compatible with running launchers. Compare
    // ancestry using boot-relative ticks, even after the wall clock changes.
    fn ticks(pid: i32) -> Option<u64> {
        let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v0>::uninit();
        // The selected flavor writes exactly one rusage_info_v0 on success.
        let rc =
            unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V0, usage.as_mut_ptr().cast()) };
        if rc != 0 {
            return None;
        }
        Some(unsafe { usage.assume_init() }.ri_proc_start_abstime)
    }
    let id = i32::try_from(pid).ok()?;
    let order = ticks(id)?;
    let mut i: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of_val(&i) as i32;
    let n = unsafe { libc::proc_pidinfo(id, libc::PROC_PIDTBSDINFO, 0, (&raw mut i).cast(), size) };
    if n != size || i.pbi_status == libc::SZOMB || ticks(id)? != order {
        return None;
    }
    Some(Proc {
        pid,
        start: i.pbi_start_tvsec as i64 * 1_000_000 + i.pbi_start_tvusec as i64,
        parent: i.pbi_ppid as i64,
        tty: i.e_tdev != 0 && i.e_tdev != u32::MAX,
        order,
    })
}
/// None when the process is gone or a zombie. Its start is counted from the start of the computer, in hundredths of a second,
/// so the name of that start is part of it: after a restart no process is taken for one from before.
#[cfg(target_os = "linux")]
pub fn process(pid: i64) -> Option<Proc> {
    // The first 20 bits of a random number that the system draws at each start.
    static BOOT: std::sync::LazyLock<i64> = std::sync::LazyLock::new(|| {
        std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .ok()
            .and_then(|b| i64::from_str_radix(b.get(..5)?, 16).ok())
            .unwrap_or(0)
    });
    let (parent, tty, ticks) = stat(&String::from_utf8_lossy(
        &std::fs::read(format!("/proc/{pid}/stat")).ok()?,
    ))?;
    Some(Proc {
        pid,
        start: *BOOT << 40 | ticks & ((1 << 40) - 1),
        parent,
        tty,
        order: ticks as u64,
    })
}
/// The parent, whether there is a terminal, and the start, from a line of `/proc/PID/stat`. The second field is the name of the
/// program in brackets. A program chooses it, brackets and spaces too, so the fields are counted from the last bracket.
#[cfg(any(target_os = "linux", test))]
fn stat(line: &str) -> Option<(i64, bool, i64)> {
    let f: Vec<&str> = line.rsplit_once(')')?.1.split_whitespace().collect();
    if ["Z", "X", "x"].contains(f.first()?) { return None; }
    Some((f.get(1)?.parse().ok()?, f.get(4)?.parse::<i64>().ok()? != 0, f.get(19)?.parse().ok()?))
}
/// A bounded, single-line executable label for terminal prompts. Apply it
/// both before publishing a label and when reading one from an older broker.
pub fn program_label(path: &str) -> String {
    let mut chars = path.chars().map(|c| {
        if c.is_control()
            || matches!(c, '\u{061c}' | '\u{200e}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            '�'
        } else {
            c
        }
    });
    let mut label: String = chars.by_ref().take(200).collect();
    if chars.next().is_some() {
        label.pop();
        label.push('…');
    }
    label
}

/// The program file of a process, for the person to read. None if the system does not say.
#[cfg(target_os = "macos")]
pub fn program(pid: i64) -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut b = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize]; let n = unsafe { libc::proc_pidpath(pid as i32, b.as_mut_ptr().cast(), b.len() as u32) };
    if n <= 0 { return None; } b.truncate(n as usize); Some(std::ffi::OsString::from_vec(b).into())
}
#[cfg(target_os = "linux")]
pub fn program(pid: i64) -> Option<std::path::PathBuf> { std::fs::read_link(format!("/proc/{pid}/exe")).ok() }
pub fn alive(pid: i64, start: i64) -> bool { process(pid).is_some_and(|p| p.start == start) }

pub struct Peer {
    pub chain: Vec<(i64, i64)>,
    pub tty: bool,
}
pub fn of(s: &UnixStream) -> Option<Peer> {
    let first = process(caller(s)?)?;
    let (mut chain, mut at) = (vec![], Some(first));
    while let Some(p) = at {
        if chain.len() >= 64 || chain.contains(&(p.pid, p.start)) {
            return None;
        }
        chain.push((p.pid, p.start));
        at = if p.parent > 1 { process(p.parent) } else { None };
        if at.is_some_and(|parent| parent.order > p.order) {
            return None;
        }
    }
    Some(Peer { chain, tty: first.tty })
}
#[cfg(target_os = "macos")]
fn caller(s: &UnixStream) -> Option<i64> {
    let (mut uid, mut gid) = (0, 0);
    if unsafe { libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) } != 0
        || uid != unsafe { libc::geteuid() }
    {
        return None;
    }
    let (mut pid, mut len) = (0i32, 4u32);
    (unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID, (&raw mut pid).cast(), &mut len) } == 0).then_some(pid as i64)
}
/// The process that connected. The number is 0 if this program cannot see it, as from outside its container.
#[cfg(target_os = "linux")]
fn caller(s: &UnixStream) -> Option<i64> {
    let mut c = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut len = std::mem::size_of_val(&c) as u32;
    (unsafe {
        libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut c).cast(),
            &mut len,
        )
    } == 0
        && c.uid == unsafe { libc::geteuid() }
        && c.pid > 0)
        .then_some(c.pid as i64)
}

#[cfg(test)]
#[test] fn a_name_with_brackets_changes_no_field() {
    let line = |name: &str, state: &str, tty: i64| format!("77 ({name}) {state} 41 77 77 {tty} 77 4194304 1 0 0 0 0 0 0 0 20 0 1 0 987654 1 2 3");
    for name in ["sh", "a b", ") S 1 1 1 0 (", "x) Z 9 (y"] { assert_eq!(stat(&line(name, "S", 34816)), Some((41, true, 987654)), "{name}"); }
    assert_eq!(stat(&line("sh", "R", 0)), Some((41, false, 987654))); for state in ["Z", "X"] { assert_eq!(stat(&line("sh", state, 0)), None); } assert_eq!(stat("77 (sh"), None);
}
#[cfg(test)]
#[test] fn a_process_and_its_parent_are_found() {
    let me = process(std::process::id() as i64).unwrap(); assert_eq!(me.parent, unsafe { libc::getppid() } as i64); assert!(me.start > 0 && alive(me.pid, me.start) && !alive(me.pid, me.start + 1));
    let mut k = std::process::Command::new("sleep").arg("60").spawn().unwrap(); let p = process(k.id() as i64).unwrap(); assert_eq!(p.parent, me.pid); assert!(me.order > 0 && p.order >= me.order);
    assert!(program(p.pid).unwrap().ends_with("sleep") || cfg!(target_os = "linux")); assert_eq!(program(me.pid).unwrap().canonicalize().unwrap(), std::env::current_exe().unwrap().canonicalize().unwrap());
    k.kill().unwrap(); std::thread::sleep(std::time::Duration::from_millis(200)); assert!(process(p.pid).is_none(), "a zombie counts as gone"); k.wait().unwrap(); assert!(!alive(p.pid, p.start));
    let (a, b) = UnixStream::pair().unwrap(); let c = of(&a).unwrap(); assert_eq!(c.chain[0], (me.pid, me.start)); assert!(c.chain.len() > 1); drop(b);
}
