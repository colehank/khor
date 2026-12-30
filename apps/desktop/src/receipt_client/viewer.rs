use super::*;
mod activity;
use activity::Details;

const REFRESH: Duration = Duration::from_millis(2500);
const FOLLOW: Duration = Duration::from_secs(90);
const PREVIEW: Duration = Duration::from_secs(4);

struct Pending {
    reply: oneshot::Receiver<Response>,
    started: Instant,
    body: Option<Body>,
    explicit: bool,
}
struct Preview {
    artifact: Artifact,
    text: String,
    renewable: bool,
    until: Instant,
}
struct Follow {
    locator: Locator,
    next: Instant,
    until: Instant,
}

/// The view owns its input field. Losing visibility or changing the field
/// drops the receiver, so even a late reply cannot repopulate a new query.
pub struct Viewer {
    discovery: discovery::List,
    target: DeviceId,
    terminal: shell::Port,
    queue: mpsc::Sender<Request>,
    revision: u64,
    pending: Option<Pending>,
    follow: Option<Follow>,
    progress: Option<(Status, Instant)>,
    preview: Option<Preview>,
    details: Details,
    notice: &'static str,
    body_notice: &'static str,
    last_body_failure: Option<Failure>,
    last_progress_failure: Option<Failure>,
}

impl Viewer {
    pub fn new(settings: Settings) -> Result<Self, &'static str> {
        let (queue, requests) = mpsc::channel(1);
        let mut viewer = Self::with_queue(settings.target, queue);
        let (discovery, discoveries) = mpsc::channel(1);
        viewer.discovery.queue = Some(discovery);
        let (port, sessions) = mpsc::channel(1);
        viewer.terminal.queue = Some(port);
        std::thread::Builder::new()
            .name("khor-task-reader".into())
            .spawn(move || {
                if let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    runtime.block_on(settings.serve(requests, sessions, discoveries));
                    runtime.shutdown_timeout(Duration::from_secs(1));
                }
            })
            .map_err(|_| "未能启动查询，请重新打开任务页面")?;
        Ok(viewer)
    }

    fn with_queue(target: DeviceId, queue: mpsc::Sender<Request>) -> Self {
        Self {
            target,
            discovery: Default::default(),
            terminal: Default::default(),
            queue,
            revision: 0,
            pending: None,
            follow: None,
            progress: None,
            preview: None,
            details: Details::default(),
            notice: "",
            body_notice: "",
            last_body_failure: None,
            last_progress_failure: None,
        }
    }

    pub fn clear(&mut self) {
        self.discovery.clear();
        self.clear_task();
    }
    fn clear_task(&mut self) {
        self.terminal.close();
        self.pending = None;
        self.follow = None;
        self.details = Details::default();
        self.progress = None;
        self.preview = None;
        self.notice = "";
        self.body_notice = "";
        self.last_body_failure = None;
        self.last_progress_failure = None;
    }
    pub fn edited(&mut self, revision: u64) {
        if revision != self.revision {
            self.clear();
            self.revision = revision;
        }
    }
    #[cfg(test)]
    pub(in crate::receipt_client) fn test_pending(&self) -> bool {
        self.pending.is_some()
    }
    #[cfg(test)]
    pub(in crate::receipt_client) fn test_progress_until(&self) -> Option<Instant> {
        self.progress.as_ref().map(|(_, until)| *until)
    }

    #[cfg(test)]
    pub(in crate::receipt_client) fn test_terminal_setup_tick(&mut self, now: Instant) -> bool {
        // The real-PTY fixture establishes its frames without dispatching an
        // unrelated automatic Context. Do not edit follow/display timers or
        // accept an expired Context; use the same active proof as normal tick.
        let active = match &self.progress {
            Some((Status::Task(task), until)) if now < *until => Some(&**task),
            _ => None,
        };
        self.terminal.tick(active, now)
    }

    pub fn discover(&mut self, now: Instant) {
        self.discovery.start(now);
    }
    pub fn discover_next(&mut self, now: Instant) {
        self.discovery.next(now);
    }
    pub fn discovering(&self) -> bool {
        self.discovery.busy()
    }
    pub fn discovery_active(&self) -> bool {
        self.discovery.active()
    }
    pub fn discovered(&self, now: Instant) -> &[TaskRef] {
        self.discovery.rows(now)
    }
    pub fn discovery_confirmed(&self, now: Instant) -> bool {
        self.discovery.confirmed(now)
    }
    pub fn body_denied(&self) -> bool {
        self.last_body_failure == Some(Failure::Denied)
    }
    pub fn progress_denied(&self) -> bool {
        self.last_progress_failure == Some(Failure::Denied)
    }
    pub fn discovery_notice(&self) -> &'static str {
        self.discovery.notice
    }
    pub fn reading(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.explicit)
    }
    pub fn observing(&self) -> bool {
        self.follow.is_some()
    }
    pub fn notice(&self) -> &'static str {
        if self.notice.is_empty() && self.body_notice.is_empty() {
            self.details.notice
        } else if self.notice.is_empty() {
            self.body_notice
        } else {
            self.notice
        }
    }
    pub fn task(&self) -> Option<&str> {
        self.follow.as_ref().map(|f| f.locator.task.task.as_str())
    }
    pub fn task_view(&self, now: Instant) -> Option<&OpenTask> {
        match self.status(now)? {
            Status::Task(ctx) => Some(ctx),
            _ => None,
        }
    }
    pub fn progress(&self, now: Instant) -> Option<&Run> {
        self.status(now)?.run()
    }
    fn status(&self, now: Instant) -> Option<&Status> {
        self.progress
            .as_ref()
            .filter(|(_, until)| now < *until)
            .map(|(run, _)| run)
    }
    pub fn preview(&self, artifact: &Artifact, now: Instant) -> Option<&str> {
        self.progress(now)?;
        self.preview
            .as_ref()
            .filter(|p| now < p.until && &p.artifact == artifact)
            .map(|p| p.text.as_str())
    }
    pub fn open_terminal(
        &mut self,
        expected: &durable::SessionBinding,
        write: bool,
        now: Instant,
    ) -> bool {
        let mut port = std::mem::take(&mut self.terminal);
        let opened = self
            .task_view(now)
            .is_some_and(|t| port.open(t, expected, write, now));
        self.terminal = port;
        if opened && let Some(f) = &mut self.follow {
            f.until = now + FOLLOW;
        }
        opened
    }
    pub fn stop_terminal(&mut self) {
        self.terminal.close();
    }
    pub fn terminal(&self, now: Instant) -> Option<&Screen> {
        self.task_view(now)?;
        self.terminal.get(now)
    }
    pub fn terminal_notice(&self) -> &'static str {
        self.terminal.notice()
    }
    pub fn verify_input(&mut self, binding: &durable::SessionBinding, now: Instant) -> bool {
        self.task_view(now).is_some_and(|t| {
            t.context
                .current()
                .is_some_and(|s| s.writable && &s.binding == binding)
        }) && self.terminal.verify(binding, now)
    }
    pub fn send_line(
        &mut self,
        expected: &durable::SessionBinding,
        line: &str,
        now: Instant,
    ) -> bool {
        if self.task_view(now).is_some_and(|t| {
            t.context
                .current()
                .is_some_and(|s| s.writable && s.binding == *expected)
        }) && self.terminal.send(expected, line, now)
        {
            if let Some(f) = &mut self.follow {
                f.until = now + FOLLOW;
            }
            return true;
        }
        false
    }
    pub fn lookup(&mut self, input: &str, revision: u64, now: Instant) {
        self.edited(revision);
        if self.reading() {
            return;
        }
        let Some(locator) = Locator::parse(input, self.target) else {
            self.clear();
            self.notice = "请核对执行设备与任务引用，运行编号可选";
            return;
        };
        if self
            .follow
            .as_ref()
            .is_some_and(|watch| watch.locator != locator)
        {
            self.clear();
        }
        self.follow = Some(Follow {
            locator,
            next: now,
            until: now + FOLLOW,
        });
        self.send(now, None, true);
    }

    /// The button captures the exact artifact. It must still belong to the
    /// displayed result, and the server must confirm it again before Body.
    pub fn open_preview(&mut self, artifact: &Artifact, revision: u64, now: Instant) {
        self.edited(revision);
        if self.reading()
            || !self
                .progress(now)
                .is_some_and(|r| r.artifacts.contains(artifact))
        {
            return;
        }
        self.preview = None;
        self.body_notice = "";
        self.last_body_failure = None;
        if let Some(watch) = &mut self.follow {
            watch.until = now + FOLLOW;
        }
        self.send(now, Some(artifact.clone()), true);
    }

    fn send(&mut self, now: Instant, artifact: Option<Artifact>, explicit: bool) {
        let Some(watch) = self.follow.as_mut() else {
            return;
        };
        watch.next = now + REFRESH;
        let body = artifact.map(Body::Open).or_else(|| {
            self.preview
                .as_ref()
                .filter(|p| p.renewable && now < p.until)
                .map(|p| Body::Check(p.artifact.clone()))
        });
        let query = Query {
            locator: watch.locator.clone(),
            body: body.clone(),
            activity: self.details.requested,
        };
        let (response, reply) = oneshot::channel();
        if self
            .queue
            .try_send(Request {
                query,
                response,
                deadline: now + BUDGET,
            })
            .is_ok()
        {
            trace::event("progress-queued", "started", Duration::ZERO);
            self.pending = Some(Pending {
                reply,
                started: now,
                body,
                explicit,
            });
        } else {
            self.notice = "连接暂忙，可以按原编号再查";
        }
    }

    /// Called only while visible. Start display deadlines at issue time, so
    /// a sleeping UI cannot resurrect an expired progress or body reply.
    pub fn tick(&mut self, revision: u64, now: Instant) -> bool {
        let changed = self.progress_step(revision, now);
        let active = match &self.progress {
            Some((Status::Task(t), until)) if now < *until => Some(&**t),
            _ => None,
        };
        let event = self.terminal.tick(active, now);
        self.discovery.tick(now) || changed || event
    }
    fn progress_step(&mut self, revision: u64, now: Instant) -> bool {
        let mut changed = self.revision != revision;
        self.edited(revision);
        changed |= self.details.expire(now);
        if self.preview.as_ref().is_some_and(|p| now >= p.until) {
            self.preview = None;
            self.body_notice = "正文核验已到期，内容已收起，请再次打开";
            changed = true;
        }
        if self
            .progress
            .as_ref()
            .is_some_and(|(_, until)| now >= *until)
        {
            trace::event("progress-visible-expired", "expired", Duration::ZERO);
            self.progress = None;
            self.details = Details::default();
            self.preview = None;
            self.notice = "上次结果已收起，正在核对访问权限";
            changed = true;
        }
        if self.follow.as_ref().is_some_and(|f| now >= f.until) {
            self.clear_task();
            self.notice = "自动刷新已暂停，可以按原编号再查";
            return true;
        }
        if let Some(mut pending) = self.pending.take() {
            let response = if now >= pending.started + BUDGET {
                Err(Failure::Unavailable)
            } else {
                match pending.reply.try_recv() {
                    Ok(answer) => answer,
                    Err(oneshot::error::TryRecvError::Closed) => Err(Failure::Unavailable),
                    Err(oneshot::error::TryRecvError::Empty) => {
                        self.pending = Some(pending);
                        return changed;
                    }
                }
            };
            trace::since("progress-result", trace::result(&response), pending.started);
            let prior_notice = self.notice();
            let redraw = pending.explicit
                || self.details.value.as_ref().map(|(a, _)| a)
                    != response
                        .as_ref()
                        .ok()
                        .and_then(|r| r.activity.as_ref().map(|(a, _)| a))
                || self.progress.as_ref().map(|(run, _)| run)
                    != response.as_ref().ok().map(|read| &read.status)
                || !matches!(
                    &response,
                    Ok(Readout {
                        display: Some(Ok(Display::Continued(_))) | None,
                        ..
                    })
                );
            self.finish(pending, response, now);
            return changed || redraw || self.notice() != prior_notice;
        }
        if self.follow.as_ref().is_some_and(|f| now >= f.next) {
            self.send(now, None, false);
            return changed || !self.notice.is_empty();
        }
        changed
    }

    fn finish(&mut self, pending: Pending, result: Response, now: Instant) {
        match result {
            Err(Failure::Unavailable) => {
                self.notice = "暂时无法核实进度，将按原编号重查";
            }
            Err(error) => {
                if error == Failure::Changed {
                    self.clear();
                } else {
                    if error == Failure::Denied
                        && let Some(follow) = &self.follow
                    {
                        self.discovery.denied_task(&follow.locator.task, now);
                    }
                    self.clear_task();
                }
                self.last_progress_failure = Some(error);
                self.notice = match error {
                    Failure::Denied => "当前无法访问这次运行，请检查授权",
                    Failure::Changed => "本机身份、配对或网络设置已变化，请重新选择执行设备",
                    _ => "无法核对原任务与运行编号，请检查引用",
                };
            }
            Ok(Readout {
                status,
                progress_until,
                activity,
                display,
            }) => {
                if self
                    .progress
                    .as_ref()
                    .is_none_or(|(prior, _)| prior != &status)
                {
                    self.preview = None;
                }
                self.notice = "";
                self.last_progress_failure = None;
                self.details.accept(activity, now);
                self.progress = Some((status, progress_until));
                if let Some(body) = pending.body {
                    match (body, display) {
                        (
                            Body::Open(artifact),
                            Some(Ok(Display::Opened {
                                text,
                                visible_until,
                            })),
                        ) if now < visible_until.unwrap_or(pending.started + PREVIEW) => {
                            self.last_body_failure = None;
                            self.preview = Some(Preview {
                                artifact,
                                text,
                                until: visible_until.unwrap_or(pending.started + PREVIEW),
                                renewable: visible_until.is_some(),
                            });
                            self.body_notice = if visible_until.is_some() {
                                ""
                            } else {
                                "执行设备不支持持续核验，正文最多展示 4 秒"
                            };
                        }
                        (Body::Check(artifact), Some(Ok(Display::Continued(until))))
                            if now < until =>
                        {
                            // Never recreate a body that expired or was hidden while checking.
                            if let Some(visible) = &mut self.preview
                                && visible.artifact == artifact
                                && visible.renewable
                                && visible.until > now
                            {
                                visible.until = until;
                                self.body_notice = "";
                            }
                        }
                        (_, Some(Err(Failure::Unavailable))) if self.preview.is_some() => {
                            self.body_notice = "暂时无法核验，将在原授权到期后收起正文";
                        }
                        (_, error) => {
                            self.preview = None;
                            self.last_body_failure = match &error {
                                Some(Err(failure)) => Some(*failure),
                                _ => None,
                            };
                            self.body_notice = match error {
                                Some(Err(Failure::Denied)) => "正文需要单独授权，请联系任务所有者",
                                Some(Err(Failure::Invalid)) => "无法核对正文版本，内容已收起",
                                Some(Ok(_)) => "正文核验已到期，内容已收起，请再次打开",
                                _ => "正文授权尚未核实或已到期，可再次打开",
                            };
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
