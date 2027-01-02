//! Bounded background worker tasks with independent concurrency pools per kind
//! (Capture / OCR / Decode) so a stalled WinRT OCR call can never block capture.
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TaskKind {
    Capture,
    Ocr,
    Decode,
    Uia,
    Ai,
}

static RUNNING_CAPTURE: AtomicUsize = AtomicUsize::new(0);
static RUNNING_OCR: AtomicUsize = AtomicUsize::new(0);
static RUNNING_DECODE: AtomicUsize = AtomicUsize::new(0);
static RUNNING_UIA: AtomicUsize = AtomicUsize::new(0);
static RUNNING_AI: AtomicUsize = AtomicUsize::new(0);

fn counter(kind: TaskKind) -> &'static AtomicUsize {
    match kind {
        TaskKind::Capture => &RUNNING_CAPTURE,
        TaskKind::Ocr => &RUNNING_OCR,
        TaskKind::Decode => &RUNNING_DECODE,
        TaskKind::Uia => &RUNNING_UIA,
        TaskKind::Ai => &RUNNING_AI,
    }
}

struct Slot(TaskKind);
impl Drop for Slot {
    fn drop(&mut self) {
        counter(self.0).fetch_sub(1, Ordering::AcqRel);
    }
}

/// Wait briefly for active worker threads to wind down before process teardown
/// so WinRT/COM MTA cleanup does not race against an in-flight worker.
pub fn drain_all(timeout: Duration) {
    let start = Instant::now();
    while active_total() > 0 && start.elapsed() < timeout {
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub fn active_total() -> usize {
    RUNNING_CAPTURE.load(Ordering::Acquire)
        + RUNNING_OCR.load(Ordering::Acquire)
        + RUNNING_DECODE.load(Ordering::Acquire)
        + RUNNING_UIA.load(Ordering::Acquire)
        + RUNNING_AI.load(Ordering::Acquire)
}

pub struct Task<T> {
    rx: Receiver<Result<T, String>>,
    stop: Arc<AtomicBool>,
    deadline: Instant,
}

impl<T> Drop for Task<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

impl<T: Send + 'static> Task<T> {
    pub fn start(
        kind: TaskKind,
        seconds: u64,
        work: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Result<Self, String> {
        Self::start_with_notify(kind, seconds, || {}, work)
    }

    pub fn start_with_notify(
        kind: TaskKind,
        seconds: u64,
        notify: impl FnOnce() + Send + 'static,
        work: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> Result<Self, String> {
        counter(kind)
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < 2).then_some(n + 1)
            })
            .map_err(|_| "이전 Windows 작업을 정리하고 있습니다. 잠시 뒤 다시 시도하세요.")?;
        let slot = Slot(kind);
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let deadline = Instant::now() + Duration::from_secs(seconds);
        std::thread::Builder::new()
            .name(match kind {
                TaskKind::Capture => "ici-capture".into(),
                TaskKind::Ocr => "ici-ocr".into(),
                TaskKind::Decode => "ici-decode".into(),
                TaskKind::Uia => "ici-uia".into(),
                TaskKind::Ai => "ici-ai".into(),
            })
            .spawn(move || {
                let _slot = slot;
                if !flag.load(Ordering::Acquire) && Instant::now() < deadline {
                    let result = work(&flag);
                    if !flag.load(Ordering::Acquire) && tx.send(result).is_ok() {
                        notify();
                    }
                }
            })
            .map_err(|e| format!("Windows 작업을 시작할 수 없습니다.\n{e}"))?;
        Ok(Self { rx, stop, deadline })
    }

    pub fn take(&self) -> Option<Result<T, String>> {
        if Instant::now() >= self.deadline {
            self.stop.store(true, Ordering::Release);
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
        assert!(flag.load(Ordering::Acquire));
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
        assert!(flag.load(Ordering::Acquire));
        assert!(tx.send(Ok(42)).is_err());
    }

    #[test]
    fn task_notify_callback_fires_on_completion() {
        let fired = Arc::new(AtomicBool::new(false));
        let fired_c = fired.clone();
        let task = Task::start_with_notify(
            TaskKind::Decode,
            5,
            move || fired_c.store(true, Ordering::Release),
            |_| Ok(123usize),
        )
        .unwrap();
        let start = Instant::now();
        let mut got = None;
        while start.elapsed() < Duration::from_secs(2) {
            if let Some(res) = task.take() {
                got = Some(res);
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(got.unwrap().unwrap(), 123);
        // Notify fires right after tx.send; give it a moment to become visible.
        let wait = Instant::now();
        while !fired.load(Ordering::Acquire) && wait.elapsed() < Duration::from_millis(200) {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(fired.load(Ordering::Acquire));
    }
}
