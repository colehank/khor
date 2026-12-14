//! Coalesce an in-flight list, scoped by the initialized reader and arrangement.
//! Completed answers are never lookup candidates: the next poll really reads.
use crate::SessionRow;
use khor_node::read_service::Reader;
use std::sync::{
    Arc, Condvar, Mutex, Weak,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};

const LIMIT: usize = 64;
static PENDING: Mutex<Vec<Weak<Reading>>> = Mutex::new(Vec::new());
struct Reading {
    reader: Reader,
    by: String,
    result: Mutex<Option<Result<Vec<SessionRow>, String>>>,
    changed: Condvar,
    completed: AtomicBool,
    users: AtomicUsize,
}
struct Joining(Arc<Reading>);
impl Drop for Joining {
    fn drop(&mut self) {
        self.0.users.fetch_sub(1, Ordering::Relaxed);
    }
}

pub(super) fn shared(
    reader: &Reader,
    by: &str,
    read: impl FnOnce() -> Result<Vec<SessionRow>, String>,
) -> Result<Vec<SessionRow>, String> {
    let (reading, owner) = {
        let mut pending = PENDING.lock().unwrap_or_else(|error| error.into_inner());
        pending.retain(|entry| {
            entry
                .upgrade()
                .is_some_and(|entry| !entry.completed.load(Ordering::Acquire))
        });
        if let Some(reading) = pending
            .iter()
            .filter_map(Weak::upgrade)
            .find(|entry| entry.by == by && entry.reader.shares_generation(reader))
        {
            reading
                .users
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |users| {
                    (users < LIMIT).then_some(users + 1)
                })
                .map_err(|_| "session reader waiter quota exceeded".to_owned())?;
            (reading, false)
        } else {
            if pending.len() >= LIMIT {
                return Err("session reader query quota exceeded".into());
            }
            let reading = Arc::new(Reading {
                reader: reader.clone(),
                by: by.into(),
                result: Mutex::new(None),
                changed: Condvar::new(),
                completed: AtomicBool::new(false),
                users: AtomicUsize::new(1),
            });
            pending.push(Arc::downgrade(&reading));
            (reading, true)
        }
    };
    let _joining = Joining(reading.clone());
    if owner {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            khor_node::read_trace::measure("session_list_query", || reader.finish(read()))
        }));
        let value = match &outcome {
            Ok(value) => value.clone(),
            Err(_) => Err("session list reader failed".into()),
        };
        *reading
            .result
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(value.clone());
        reading.completed.store(true, Ordering::Release);
        reading.changed.notify_all();
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
        value
    } else {
        khor_node::read_trace::Span::event("session_list_joined", 0);
        let mut result = reading
            .result
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        while result.is_none() {
            result = reading
                .changed
                .wait(result)
                .unwrap_or_else(|error| error.into_inner());
        }
        let value = result.as_ref().unwrap().clone();
        drop(result);
        reader.finish(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        path::PathBuf,
        sync::mpsc,
        time::{Duration, Instant},
    };
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "khor-shared-list-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn simultaneous_lists_join_once_but_the_next_poll_does_new_work() {
        let fixture = Fixture::new();
        let reader = khor_node::read_service::open(&fixture.0).unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let (started, wait_started) = mpsc::channel();
        let (release, wait_release) = mpsc::channel();
        let (first_reader, first_calls) = (reader.clone(), calls.clone());
        let first = std::thread::spawn(move || {
            shared(&first_reader, "recent", || {
                first_calls.fetch_add(1, Ordering::Relaxed);
                started.send(()).unwrap();
                wait_release.recv_timeout(Duration::from_secs(3)).unwrap();
                Ok(vec![])
            })
        });
        wait_started.recv_timeout(Duration::from_secs(3)).unwrap();
        let (second_reader, second_calls) = (reader.clone(), calls.clone());
        let second = std::thread::spawn(move || {
            shared(&second_reader, "recent", || {
                second_calls.fetch_add(1, Ordering::Relaxed);
                Ok(vec![])
            })
        });
        let until = Instant::now() + Duration::from_secs(2);
        let mut joined = false;
        while Instant::now() < until {
            joined = PENDING
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .iter()
                .filter_map(Weak::upgrade)
                .any(|entry| {
                    entry.reader.shares_generation(&reader)
                        && entry.users.load(Ordering::Relaxed) == 2
                });
            if joined {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        release.send(()).unwrap();
        first.join().unwrap().unwrap();
        second.join().unwrap().unwrap();
        assert!(joined);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        shared(&reader, "recent", || {
            calls.fetch_add(1, Ordering::Relaxed);
            Ok(vec![])
        })
        .unwrap();
        assert_eq!(
            calls.load(Ordering::Relaxed),
            2,
            "a completed result is not a cache"
        );
    }

    #[test]
    fn arrangements_are_separate_queries_and_failed_work_does_not_poison_next_read() {
        let fixture = Fixture::new();
        let reader = khor_node::read_service::open(&fixture.0).unwrap();
        let (started, wait_started) = mpsc::channel();
        let (release, wait_release) = mpsc::channel();
        let first_reader = reader.clone();
        let first = std::thread::spawn(move || {
            shared(&first_reader, "recent", || {
                started.send(()).unwrap();
                wait_release.recv_timeout(Duration::from_secs(3)).unwrap();
                Err("controlled read failure".into())
            })
        });
        wait_started.recv_timeout(Duration::from_secs(3)).unwrap();
        let other = shared(&reader, "category", || Ok(vec![]));
        release.send(()).unwrap();
        assert!(first.join().unwrap().is_err());
        assert!(other.is_ok());
        shared(&reader, "recent", || Ok(vec![])).unwrap();
    }
}
