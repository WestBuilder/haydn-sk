//! One outstanding read per service. Never wait for a Binder call or a snapshot lock on the UI thread.
//! A timed-out query stays disabled for this session, even if it returns late.
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(2);

pub enum Query<T> {
    Idle,
    Reading(Instant, Receiver<T>),
    Unavailable,
}

impl<T: Send + 'static> Query<T> {
    pub fn pending(&self) -> bool {
        matches!(self, Self::Reading(..))
    }

    pub fn start(&mut self, read: impl FnOnce() -> T + Send + 'static) -> Result<bool, String> {
        match self {
            Self::Reading(..) => return Ok(false),
            Self::Unavailable => return Err("reader unavailable for this session".into()),
            Self::Idle => (),
        }
        let (tx, rx) = mpsc::channel();
        let start = Instant::now();
        std::thread::Builder::new().name("status-reader".into()).spawn(move || {
            let _ = tx.send(read());
        }).map_err(|e| e.to_string())?;
        *self = Self::Reading(start, rx);
        Ok(true)
    }

    pub fn take(&mut self) -> Option<Result<T, String>> {
        let Self::Reading(start, rx) = self else { return None };
        let reply = if start.elapsed() >= LIMIT {
            Err("status query timeout".into())
        } else {
            match rx.try_recv() {
                Ok(answer) => Ok(answer),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => Err("status reader exited".into()),
            }
        };
        *self = if reply.is_ok() { Self::Idle } else { Self::Unavailable };
        Some(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocked_read_is_single_and_never_joined() {
        let (tx, rx) = mpsc::channel();
        let mut q = Query::Idle;
        assert!(q.start(move || rx.recv().unwrap_or(0)).unwrap());
        assert!(!q.start(|| 99).unwrap());
        assert!(q.take().is_none());
        let Query::Reading(start, _) = &mut q else { panic!() };
        *start -= LIMIT;
        assert!(q.take().unwrap().is_err());
        tx.send(1).unwrap();
        assert!(q.start(|| 99).is_err());
        assert!(q.take().is_none());
    }

    #[test]
    fn blocked_update_read_does_not_hold_up_slot_results() {
        let (_tx, rx) = mpsc::channel::<usize>();
        let mut update = Query::Reading(Instant::now(), rx);
        let (tx, rx) = mpsc::channel();
        tx.send(42).unwrap();
        let mut slot = Query::Reading(Instant::now(), rx);
        assert!(update.pending());
        assert!(update.take().is_none());
        assert_eq!(slot.take(), Some(Ok(42)));
        assert!(!slot.pending());
        let Query::Reading(start, _) = &mut update else { panic!() };
        *start -= LIMIT;
        assert!(update.take().unwrap().is_err());
        assert!(!update.pending());
        assert!(matches!(slot, Query::Idle));
    }

    #[test]
    fn refresh_after_a_completed_read() {
        let mut q = Query::Idle;
        for value in [1, 2] {
            assert!(q.start(move || value).unwrap());
            loop {
                if let Some(outcome) = q.take() {
                    assert_eq!(outcome.unwrap(), value);
                    break;
                }
                std::thread::yield_now();
            }
        }
    }

    #[test]
    fn late_reply_cannot_restore_switching() {
        let (tx, rx) = mpsc::channel();
        tx.send(1).unwrap();
        let mut q = Query::Reading(Instant::now() - LIMIT, rx);
        assert!(q.take().unwrap().is_err());
        assert!(q.take().is_none());
    }

    #[test]
    fn lost_worker_is_reported_once() {
        let (tx, rx) = mpsc::channel::<u8>();
        drop(tx);
        let mut q = Query::Reading(Instant::now(), rx);
        assert!(q.take().unwrap().is_err());
        assert!(q.take().is_none());
    }
}
