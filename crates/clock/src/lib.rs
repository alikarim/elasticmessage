//! Where the broker and the client read the time that their rules depend on: the time of day, and the time that has passed.
//! Limits on input and output, such as how long to wait for a socket, use the real time and are not here.
use std::time::Duration;

#[cfg(not(feature = "test-clock"))] use real as here;
#[cfg(feature = "test-clock")] use set as here;

/// The time of day, since 1970. It can jump, also back.
pub fn wall() -> Duration { here::wall() }
/// The time that has passed since some moment, also while the computer slept. It does not go back, whatever happens to the
/// time of day. Two values can be compared
/// if [`boot`] was the same.
pub fn elapsed() -> Duration { here::elapsed() }
/// Which start of the computer this is. Empty if the system does not say. [`since`] compares two.
pub fn boot() -> String { here::boot() }
/// What is known about the time since an earlier moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Since {
    /// The computer has not restarted. Exactly this much has passed.
    Same(Duration),
    /// The computer has restarted. This much has passed since then, and an unknown time before.
    Restarted(Duration),
    /// The system does not say whether it has restarted. At least this much has passed, in either case.
    Unknown(Duration),
}
/// A start without a name is no proof of a restart. That less has passed than before is one.
pub fn since(boot_then: &str, then: Duration, boot: &str, elapsed: Duration) -> Since {
    match elapsed.checked_sub(then) {
        None => Since::Restarted(elapsed),
        Some(_) if !boot_then.is_empty() && !boot.is_empty() && boot_then != boot => Since::Restarted(elapsed),
        Some(d) if boot_then.is_empty() || boot.is_empty() => Since::Unknown(d),
        Some(d) => Since::Same(d),
    }
}
/// Waits this long. While the computer sleeps, the wait stands still.
pub fn sleep(d: Duration) { here::sleep(d) }

mod real {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    pub fn wall() -> Duration { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default() }
    /// `Instant` is not enough: on macOS and Linux it stands still while the computer sleeps.
    pub fn elapsed() -> Duration {
        #[cfg(target_vendor = "apple")] const COUNTS_SLEEP: libc::clockid_t = libc::CLOCK_MONOTONIC_RAW;
        #[cfg(not(target_vendor = "apple"))] const COUNTS_SLEEP: libc::clockid_t = libc::CLOCK_BOOTTIME;
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 }; assert_eq!(unsafe { libc::clock_gettime(COUNTS_SLEEP, &mut t) }, 0, "this system has no clock that counts sleep");
        Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
    }
    #[cfg(target_vendor = "apple")]
    pub fn boot() -> String {
        let mut b = [0u8; 64]; let mut n = b.len(); let r = unsafe { libc::sysctlbyname(c"kern.bootsessionuuid".as_ptr(), b.as_mut_ptr().cast(), &mut n, std::ptr::null_mut(), 0) };
        if r == 0 { String::from_utf8_lossy(&b[..n]).trim_end_matches('\0').into() } else { String::new() }
    }
    #[cfg(not(target_vendor = "apple"))]
    pub fn boot() -> String { std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().into() }
    #[cfg_attr(feature = "test-clock", allow(dead_code))]
    pub fn sleep(d: Duration) { std::thread::sleep(d) }
}

/// Against what the system says of its start, which counts sleep. On a computer that has slept, a clock that does not count
/// it is wrong by that much.
#[cfg(test)]
#[test] fn the_time_that_has_passed_counts_sleep() {
    #[cfg(target_vendor = "apple")]
    let start = { let mut start = libc::timeval { tv_sec: 0, tv_usec: 0 }; let mut n = size_of_val(&start); assert_eq!(unsafe { libc::sysctlbyname(c"kern.boottime".as_ptr(), (&raw mut start).cast(), &mut n, std::ptr::null_mut(), 0) }, 0); start.tv_sec };
    #[cfg(not(target_vendor = "apple"))]
    let start: i64 = std::fs::read_to_string("/proc/stat").unwrap().lines().find_map(|l| l.strip_prefix("btime ")).unwrap().trim().parse().unwrap();
    assert!(real::boot().len() >= 32 && real::boot() == real::boot());
    let since = real::wall().as_secs() as i64 - start; let said = real::elapsed().as_secs() as i64; assert!((since - said).abs() < 10 + since / 10_000, "{since} s since the start, but the clock says {said}");
}

/// The time stands in a file, as four numbers: the time of day, the time that has passed and how much of that the computer
/// was awake, in milliseconds, and which start of the computer it is, 0 if
/// the system does not say. It moves only when a test writes the file. Without a file, the time is the real one.
#[cfg(feature = "test-clock")]
mod set {
    use super::real;
    use std::{path::PathBuf, sync::Mutex, time::Duration};
    static WOKEN: Mutex<Option<Duration>> = Mutex::new(None);
    fn file() -> Option<PathBuf> { std::env::var_os("EM_TEST_CLOCK").map(PathBuf::from) }
    fn read() -> Option<[Duration; 4]> {
        let f = file()?; let s = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("the test clock {}: {e}", f.display()));
        let mut n = s.split_whitespace().map(|x| Duration::from_millis(x.parse().expect("the test clock holds four numbers"))); Some(std::array::from_fn(|_| n.next().unwrap()))
    }
    pub fn wall() -> Duration { read().map_or_else(real::wall, |t| t[0]) }
    pub fn elapsed() -> Duration { read().map_or_else(real::elapsed, |t| t[1]) }
    pub fn boot() -> String { read().map_or_else(real::boot, |t| match t[3].as_millis() { 0 => String::new(), n => n.to_string() }) }
    fn awake() -> Duration { read().unwrap()[2] }
    pub fn sleep(d: Duration) { if file().is_some() { pause(d, || ()) } else { real::sleep(d) } }
    /// Before it waits, a process says how far it has come: everything that was due at that moment has been done. Whoever
    /// reads this may move the time at once, so the end of the wait is fixed before. `said` runs right after.
    fn pause(d: Duration, said: impl FnOnce()) {
        let end = awake() + d; let done = WOKEN.lock().unwrap().unwrap_or(end - d); say(done); said();
        let now = loop { let t = awake(); if t >= end { break t; } std::thread::sleep(Duration::from_millis(2)); };
        *WOKEN.lock().unwrap() = Some(now);
    }
    fn say(t: Duration) { let f = file().unwrap(); let (new, own) = (f.with_extension(format!("new-{}", std::process::id())), f.with_extension(std::process::id().to_string())); std::fs::write(&new, t.as_millis().to_string()).unwrap(); std::fs::rename(new, own).unwrap(); }

    /// The time moves in the moment in which the process has said that it is done. It has to wake, without a second push.
    #[test] fn time_that_moves_right_after_the_word_is_not_missed() {
        let f = std::env::temp_dir().join(format!("em-clock-{}", std::process::id())); let set = |s: u64| std::fs::write(&f, format!("0 0 {} 1", s * 1000)).unwrap(); set(10);
        unsafe { std::env::set_var("EM_TEST_CLOCK", &f); } // the only test of this program
        let (woke, wait) = std::sync::mpsc::channel(); let g = f.clone();
        std::thread::spawn(move || for s in [11, 12, 13] { pause(Duration::from_secs(1), || std::fs::write(&g, format!("0 0 {} 1", s * 1000)).unwrap()); woke.send(s).unwrap(); });
        for s in [11, 12, 13] { assert_eq!(wait.recv_timeout(Duration::from_secs(10)), Ok(s), "the push to {s} was missed"); }
        for x in ["".into(), format!(".{}", std::process::id())] { let _ = std::fs::remove_file(format!("{}{x}", f.display())); }
    }
}
