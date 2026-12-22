//! Where the broker and the client read the time that their rules depend on: the time of day, and the time that has passed.
//! Limits on input and output, such as how long to wait for a socket, use the real time and are not here.
use std::time::Duration;

#[cfg(all(feature = "test-clock", not(debug_assertions)))]
compile_error!("`test-clock` is for tests. It must not be in a program that somebody uses");

#[cfg(not(feature = "test-clock"))] use real as here;
#[cfg(feature = "test-clock")] use set as here;

/// The time of day, since 1970. It can jump, also back.
pub fn wall() -> Duration { here::wall() }
/// The time that has passed since some moment. It does not go back. Only two values of one process can be compared.
pub fn elapsed() -> Duration { here::elapsed() }
/// Waits until this much time has passed.
pub fn sleep(d: Duration) { here::sleep(d) }

mod real {
    use std::{sync::OnceLock, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
    static START: OnceLock<Instant> = OnceLock::new();
    pub fn wall() -> Duration { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default() }
    pub fn elapsed() -> Duration { START.get_or_init(Instant::now).elapsed() }
    #[cfg_attr(feature = "test-clock", allow(dead_code))]
    pub fn sleep(d: Duration) { std::thread::sleep(d) }
}

/// The time stands in a file, as two numbers of milliseconds: the time of day and the time that has passed. It moves only
/// when a test writes the file. Without a file, the time is the real one.
#[cfg(feature = "test-clock")]
mod set {
    use super::real;
    use std::{path::PathBuf, sync::Mutex, time::Duration};
    static WOKEN: Mutex<Option<Duration>> = Mutex::new(None);
    fn file() -> Option<PathBuf> { std::env::var_os("EM_TEST_CLOCK").map(PathBuf::from) }
    fn read() -> Option<(Duration, Duration)> {
        let f = file()?; let s = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("the test clock {}: {e}", f.display()));
        let mut n = s.split_whitespace().map(|x| Duration::from_millis(x.parse().expect("the test clock holds two numbers"))); Some((n.next().unwrap(), n.next().unwrap()))
    }
    pub fn wall() -> Duration { read().map_or_else(real::wall, |t| t.0) }
    pub fn elapsed() -> Duration { read().map_or_else(real::elapsed, |t| t.1) }
    /// Before it waits again, a process says how far it has come: everything that was due at that moment has been done.
    pub fn sleep(d: Duration) {
        let Some(f) = file() else { return real::sleep(d) };
        if let Some(t) = *WOKEN.lock().unwrap() { let (new, own) = (f.with_extension(format!("new-{}", std::process::id())), f.with_extension(std::process::id().to_string())); std::fs::write(&new, t.as_millis().to_string()).unwrap(); std::fs::rename(new, own).unwrap(); }
        let end = elapsed() + d; let now = loop { let t = elapsed(); if t >= end { break t; } std::thread::sleep(Duration::from_millis(2)); };
        *WOKEN.lock().unwrap() = Some(now);
    }
}
