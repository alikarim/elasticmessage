//! Resource limits on the local transport, independent of protocol validation.
use std::{
    io::{self, BufRead, BufReader, ErrorKind},
    os::unix::net::UnixStream,
    sync::{
        Arc, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const CONNECTIONS: usize = 128;
const LINE_BYTES: usize = 1024 * 1024;
pub(super) const IO_TIME: Duration = Duration::from_secs(30);
pub(super) const WAIT_SECONDS: u64 = 300;

#[derive(Default, Clone)]
pub(super) struct Slots(Arc<AtomicUsize>);
pub(super) struct Permit(Slots);

impl Slots {
    pub(super) fn acquire(&self) -> Option<Permit> {
        self.acquire_up_to(CONNECTIONS)
    }

    pub(super) fn acquire_up_to(&self, limit: usize) -> Option<Permit> {
        self.0
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < limit).then_some(n + 1)
            })
            .ok()?;
        Some(Permit(self.clone()))
    }

    pub(super) fn active(&self) -> bool {
        self.0.load(Ordering::Relaxed) != 0
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.0.0.fetch_sub(1, Ordering::Relaxed);
    }
}

// A panic can leave a SQLite transaction unfinished. Stop this broker so
// SQLite rolls it back and a new process can open the durable state.
pub(super) fn poisoned<T>(_: PoisonError<T>) -> T {
    eprintln!("broker state lock poisoned, stopping for recovery");
    std::process::exit(1)
}

// One deadline for the entire frame, including clients that trickle bytes.
// Stop at the first newline, leaving subsequent requests in the buffer.
pub(super) fn frame(
    reader: &mut BufReader<UnixStream>,
    bytes: &mut Vec<u8>,
    budget: Duration,
) -> io::Result<bool> {
    bytes.clear();
    let start = Instant::now();
    loop {
        let left = budget.saturating_sub(start.elapsed());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        reader.get_ref().set_read_timeout(Some(left))?;
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            return Ok(!bytes.is_empty());
        }
        let end = buf.iter().position(|b| *b == b'\n');
        let n = end.unwrap_or(buf.len());
        if n > LINE_BYTES - bytes.len() {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "request exceeds 1 MiB",
            ));
        }
        bytes.extend_from_slice(&buf[..n]);
        reader.consume(n + usize::from(end.is_some()));
        if end.is_some() {
            return Ok(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn admission_is_bounded_and_released_on_unwind() {
        let slots = Slots::default();
        let mut held: Vec<_> = (0..CONNECTIONS).map(|_| slots.acquire().unwrap()).collect();
        assert!(slots.acquire().is_none());
        let permit = held.pop().unwrap();
        assert!(
            std::panic::catch_unwind(move || {
                let _permit = permit;
                panic!("worker stopped");
            })
            .is_err()
        );
        assert!(slots.acquire().is_some());
        drop(held);
        assert!(!slots.active());
    }

    #[test]
    fn exact_limit_pipeline_and_oversized_unterminated_input() {
        let (mut tx, rx) = UnixStream::pair().unwrap();
        let writer = std::thread::spawn(move || {
            tx.write_all(&vec![b'x'; LINE_BYTES]).unwrap();
            tx.write_all(b"\n{}\n").unwrap();
            tx.write_all(&vec![b'y'; LINE_BYTES + 1]).unwrap();
            tx
        });
        let mut reader = BufReader::new(rx);
        let mut bytes = Vec::new();
        assert!(frame(&mut reader, &mut bytes, IO_TIME).unwrap());
        assert_eq!(bytes.len(), LINE_BYTES);
        assert!(frame(&mut reader, &mut bytes, IO_TIME).unwrap());
        assert_eq!(bytes, b"{}");
        assert_eq!(
            frame(&mut reader, &mut bytes, IO_TIME).unwrap_err().kind(),
            ErrorKind::InvalidData
        );
        assert!(bytes.len() <= LINE_BYTES);
        drop(writer.join().unwrap());
    }

    #[test]
    fn partial_input_cannot_hold_a_slot_indefinitely() {
        let (mut tx, rx) = UnixStream::pair().unwrap();
        tx.write_all(b"{").unwrap();
        let error = frame(
            &mut BufReader::new(rx),
            &mut Vec::new(),
            Duration::from_millis(50),
        )
        .unwrap_err();
        assert!(matches!(
            error.kind(),
            ErrorKind::TimedOut | ErrorKind::WouldBlock
        ));
    }
}

#[test]
fn poisoned_state_stops_the_broker_instead_of_reusing_it() {
    const CHILD: &str = "EM_TEST_POISONED_LOCK";
    if std::env::var_os(CHILD).is_some() {
        let lock = std::sync::Mutex::new(());
        let _ = std::panic::catch_unwind(|| {
            let _held = lock.lock().unwrap();
            panic!("simulated interrupted transaction");
        });
        drop(lock.lock().unwrap_or_else(poisoned));
        return;
    }
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "server::limits::poisoned_state_stops_the_broker_instead_of_reusing_it",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert_eq!(child.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&child.stderr).contains("stopping for recovery"));
}
