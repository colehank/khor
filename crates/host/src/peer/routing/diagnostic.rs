//! Opt-in private QA timings. No request content or correlation identifiers.
use std::{sync::OnceLock, time::Instant};
static ORIGIN: OnceLock<Instant> = OnceLock::new();
#[derive(Clone, Copy, Debug)]
pub enum BrowserStage {
    DesktopLease,
    LeaseReady,
    Retry,
    Deadline,
    RendererSend,
    ResponseStarted,
    Preparing,
    ScopeCheck,
    ProxyReady,
    Watching,
    ProxyClosing,
    Permit,
    Authorize,
    Admission,
    Dial,
    PermitReply,
    ProxyConnect,
    OpenStream,
    ConnectReply,
    RoutingSlot,
    RoutingReply,
}
/// Enabled only by KHOR_BROWSER_QA_TIMING=1 in each process. stderr only.
pub struct BrowserTiming {
    start: Option<Instant>,
    stage: BrowserStage,
    complete: bool,
}
impl BrowserTiming {
    pub fn new(stage: BrowserStage) -> Self {
        let mut timing = Self {
            start: (std::env::var_os("KHOR_BROWSER_QA_TIMING").as_deref()
                == Some(std::ffi::OsStr::new("1")))
            .then(Instant::now),
            stage,
            complete: false,
        };
        timing.step(stage);
        timing
    }
    pub fn step(&mut self, stage: BrowserStage) {
        self.stage = stage;
        self.emit("stage");
    }
    pub fn complete(&mut self) {
        self.complete = true;
    }
    fn emit(&self, event: &str) {
        if let Some(start) = self.start {
            let process_ms = ORIGIN.get_or_init(Instant::now).elapsed().as_millis();
            eprintln!(
                "khor_browser_qa event={} stage={:?} elapsed_ms={} process_ms={}",
                event,
                self.stage,
                start.elapsed().as_millis(),
                process_ms
            );
        }
    }
}
impl Drop for BrowserTiming {
    fn drop(&mut self) {
        self.emit(if self.complete { "complete" } else { "ended" });
    }
}
