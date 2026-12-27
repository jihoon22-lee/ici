//! A stalled Windows operation can't claim the next overlay or run unbounded
//! workers. Cancellation disconnects the receiver and signals the native loop.
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

static RUNNING: AtomicUsize = AtomicUsize::new(0);

struct Slot;
impl Drop for Slot {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::Relaxed);
    }
}
pub struct Task<T> {
    rx: Receiver<Result<T, String>>,
    stop: Arc<AtomicBool>,
    deadline: Instant,
}
impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
impl<T: Send + 'static> Task<T> {
    pub fn start(
        seconds: u64,
        work: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Result<Self, String> {
        RUNNING
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 2).then_some(n + 1)
            })
            .map_err(|_| "이전 Windows 작업을 정리하고 있습니다. 잠시 뒤 다시 시도하세요.")?;
        let slot = Slot;
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let deadline = Instant::now() + Duration::from_secs(seconds);
        std::thread::Builder::new()
            .name("ici-worker".into())
            .spawn(move || {
                let _slot = slot;
                if !flag.load(Ordering::Relaxed) && Instant::now() < deadline {
                    let _ = tx.send(work(&flag));
                }
            })
            .map_err(|e| format!("Windows 작업을 시작할 수 없습니다.\n{e}"))?;
        Ok(Self { rx, stop, deadline })
    }
    pub fn take(&self) -> Option<Result<T, String>> {
        if Instant::now() >= self.deadline {
            self.stop.store(true, Ordering::Relaxed);
            return Some(Err("응답 시간이 지났습니다. 다시 시도해 주세요.".into()));
        }
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Disconnected) => Some(Err("Windows 작업이 중단됐습니다.".into())),
            Err(TryRecvError::Empty) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_frames_are_rejected_even_if_already_queued() {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(7)).unwrap();
        let flag = Arc::new(AtomicBool::new(false));
        let t = Task {
            rx,
            stop: flag.clone(),
            deadline: Instant::now(),
        };
        assert!(t.take().unwrap().is_err());
        assert!(flag.load(Ordering::Relaxed));
    }
    #[test]
    fn abandoning_a_reader_signals_cancellation_and_rejects_late_results() {
        let (tx, rx) = mpsc::channel();
        let flag = Arc::new(AtomicBool::new(false));
        let t = Task {
            rx,
            stop: flag.clone(),
            deadline: Instant::now() + Duration::from_secs(30),
        };
        assert!(t.take().is_none());
        drop(t);
        assert!(flag.load(Ordering::Relaxed));
        assert!(tx.send(Ok(42)).is_err());
    }
}
