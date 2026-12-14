//! Bounded, opt-in read/lock timing. Labels are compile-time constants: never
//! put a path, session ID, command, credential or error text in this trace.
use std::{
    cell::Cell,
    collections::VecDeque,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

const LIMIT: usize = 512;
static NEXT: AtomicU64 = AtomicU64::new(1);
static RECORDS: Mutex<VecDeque<Record>> = Mutex::new(VecDeque::new());
thread_local! { static CURRENT: Cell<u64> = const { Cell::new(0) }; }

#[derive(Clone, Debug, serde::Serialize)]
pub struct Record {
    pub id: u64,
    pub parent: u64,
    pub stage: &'static str,
    pub event: &'static str,
    pub at_us: u64,
    pub elapsed_us: u64,
    pub related: u64,
}

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    cfg!(test) || *ON.get_or_init(|| std::env::var_os("KHOR_READ_TRACE").is_some_and(|v| v == "1"))
}

fn clock() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START
        .get_or_init(Instant::now)
        .elapsed()
        .as_micros()
        .min(u64::MAX as u128) as u64
}

fn record(row: Record) {
    // No filesystem/pipe I/O while a measured trust or metadata lease is held.
    let mut rows = RECORDS.lock().unwrap_or_else(|e| e.into_inner());
    if rows.len() == LIMIT {
        rows.pop_front();
    }
    rows.push_back(row);
}

/// A snapshot is bounded and contains timing/anonymous correlation only.
pub fn snapshot() -> Vec<Record> {
    RECORDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .cloned()
        .collect()
}

/// Synchronous stage only. Never retain a span across an await or move it to
/// another thread; async callers create one inside their blocking worker.
pub struct Span {
    id: u64,
    parent: u64,
    stage: &'static str,
    started: u64,
    outcome: &'static str,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl Span {
    pub fn new(stage: &'static str) -> Self {
        let id = if enabled() {
            NEXT.fetch_add(1, Ordering::Relaxed)
        } else {
            0
        };
        let parent = if id != 0 { CURRENT.replace(id) } else { 0 };
        let started = if id != 0 { clock() } else { 0 };
        if id != 0 {
            record(Record {
                id,
                parent,
                stage,
                event: "begin",
                at_us: started,
                elapsed_us: 0,
                related: 0,
            });
        }
        Self {
            id,
            parent,
            stage,
            started,
            outcome: "uncompleted",
            _thread: std::marker::PhantomData,
        }
    }
    pub fn current() -> u64 {
        CURRENT.get()
    }
    pub fn outcome(&mut self, outcome: &'static str) {
        self.outcome = outcome;
    }
    pub fn event(stage: &'static str, related: u64) {
        if enabled() {
            record(Record {
                id: CURRENT.get(),
                parent: 0,
                stage,
                event: "point",
                at_us: clock(),
                elapsed_us: 0,
                related,
            });
        }
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        if self.id == 0 {
            return;
        }
        CURRENT.set(self.parent);
        let now = clock();
        record(Record {
            id: self.id,
            parent: self.parent,
            stage: self.stage,
            event: self.outcome,
            at_us: now,
            elapsed_us: now.saturating_sub(self.started),
            related: 0,
        });
    }
}

pub fn measure<T, E>(stage: &'static str, run: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    let mut span = Span::new(stage);
    let result = run();
    span.outcome(if result.is_ok() { "ok" } else { "error" });
    result
}

pub fn timed<T>(stage: &'static str, run: impl FnOnce() -> T) -> T {
    let mut span = Span::new(stage);
    let value = run();
    span.outcome("ok");
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trace_is_bounded_and_correlates_nested_stages() {
        let mut outer = Span::new("trace_test_outer");
        let id = Span::current();
        measure("trace_test_inner", || Ok::<_, ()>(())).unwrap();
        outer.outcome("ok");
        drop(outer);
        let rows = snapshot();
        assert!(
            rows.iter()
                .any(|r| r.stage == "trace_test_inner" && r.parent == id && r.event == "ok")
        );
        for _ in 0..LIMIT + 1 {
            Span::event("trace_test_point", 0);
        }
        assert_eq!(snapshot().len(), LIMIT);
    }
}
