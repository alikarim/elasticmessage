//! Which process is calling, and which processes started it. The system answers; the caller is not asked.
#[cfg(not(target_os = "macos"))]
compile_error!("only macOS is supported so far: peer identity needs a version for this system");
use std::os::{fd::AsRawFd, unix::net::UnixStream};

#[derive(Debug, Clone, Copy)]
pub struct Proc { pub pid: i64, pub start: i64, parent: i64, tty: bool }

/// None when the process is gone, is a zombie, or belongs to somebody else.
pub fn process(pid: i64) -> Option<Proc> {
    let mut i: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of_val(&i) as i32;
    let n = unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDTBSDINFO, 0, (&raw mut i).cast(), size) };
    (n == size && i.pbi_status != libc::SZOMB).then(|| Proc { pid, start: i.pbi_start_tvsec as i64 * 1_000_000 + i.pbi_start_tvusec as i64, parent: i.pbi_ppid as i64, tty: i.e_tdev != 0 && i.e_tdev != u32::MAX })
}
pub fn alive(pid: i64, start: i64) -> bool { process(pid).is_some_and(|p| p.start == start) }

pub struct Peer { pub chain: Vec<(i64, i64)>, pub tty: bool }
pub fn of(s: &UnixStream) -> Option<Peer> {
    let (mut pid, mut len) = (0i32, 4u32);
    if unsafe { libc::getsockopt(s.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID, (&raw mut pid).cast(), &mut len) } != 0 { return None; }
    let first = process(pid as i64)?;
    let (mut chain, mut at) = (vec![], Some(first));
    while let Some(p) = at { chain.push((p.pid, p.start)); at = if p.parent > 1 && chain.len() < 64 { process(p.parent) } else { None }; }
    Some(Peer { chain, tty: first.tty })
}
