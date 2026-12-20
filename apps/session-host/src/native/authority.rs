//! One read-only, bounded source observer per native execution profile.
//! It never holds the state mutex during filesystem work or mutates records.
use super::*;
#[derive(Clone)]
pub(super) struct Facts {
    pub dir: PathBuf,
    pub start: NativeStart,
    pub session: Session,
    pub binding: NativeBinding,
}
impl Facts {
    pub fn matches(&self) -> Result<bool> {
        source_matches(&self.dir, &self.start, &self.session, &self.binding)
    }
}
pub(super) struct Watch(std::sync::mpsc::Sender<()>);
impl Watch {
    pub fn start(facts: Facts, state: Arc<Mutex<State>>) -> Self {
        let (stop, stopped) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            loop {
                let started = std::time::Instant::now();
                let result = facts.matches();
                {
                    let mut state = state.lock().unwrap();
                    if !state.revoked {
                        match result {
                            Ok(true) => state.verified_at = Some(started),
                            Ok(false) => state.withdraw(),
                            Err(_) => state.verified_at = None,
                        }
                    }
                }
                match stopped.recv_timeout(Duration::from_millis(250)) {
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    _ => break,
                }
            }
        });
        Self(stop)
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}
