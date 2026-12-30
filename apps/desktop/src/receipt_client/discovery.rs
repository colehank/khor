//! Short-lived discovery over the selected authenticated execution node.
use super::*;
pub(super) struct Request {
    pub after: Option<TaskRef>,
    pub deadline: Instant,
    pub reply: oneshot::Sender<Result<Vec<TaskRef>, Failure>>,
}
struct Pending {
    deadline: Instant,
    accept_until: Instant,
    after: Option<TaskRef>,
    reply: oneshot::Receiver<Result<Vec<TaskRef>, Failure>>,
}
struct Page {
    server_confirmed: bool,
    until: Instant,
    refresh_at: Instant,
    after: Option<TaskRef>,
    rows: Vec<TaskRef>,
}
#[derive(Default)]
pub(super) struct List {
    pub queue: Option<mpsc::Sender<Request>>,
    pending: Option<Pending>,
    visible: Option<Page>,
    pub notice: &'static str,
}
impl List {
    pub fn clear(&mut self) {
        self.pending = None;
        self.visible = None;
        self.notice = "";
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }
    pub fn active(&self) -> bool {
        self.pending.is_some() || self.visible.is_some()
    }
    pub fn rows(&self, now: Instant) -> &[TaskRef] {
        self.visible
            .as_ref()
            .filter(|page| now < page.until)
            .map(|page| page.rows.as_slice())
            .unwrap_or(&[])
    }
    pub fn confirmed(&self, now: Instant) -> bool {
        self.visible
            .as_ref()
            .is_some_and(|page| page.server_confirmed && now < page.until)
    }
    pub fn denied_task(&mut self, task: &TaskRef, now: Instant) {
        // No response issued before this refusal may reintroduce its Task.
        let pending = self.pending.take();
        if let Some(page) = &mut self.visible {
            let count = page.rows.len();
            page.rows.retain(|row| row != task);
            if page.rows.len() != count {
                page.server_confirmed = false;
            }
            // Other rows retain only their original issue-time proof. A real
            // post-refusal response is required to confirm a filtered page.
            page.refresh_at = now;
        } else if let Some(pending) = pending
            && now < pending.accept_until.min(pending.deadline)
        {
            self.issue(
                now,
                pending.after,
                pending.accept_until.min(pending.deadline),
            );
        }
    }
    pub fn start(&mut self, now: Instant) {
        self.page(now, None);
    }
    pub fn next(&mut self, now: Instant) {
        if let Some(after) = self.rows(now).last().cloned() {
            self.page(now, Some(after));
        }
    }
    fn page(&mut self, now: Instant, after: Option<TaskRef>) {
        self.clear();
        self.issue(now, after, now + BUDGET);
    }
    fn issue(&mut self, now: Instant, after: Option<TaskRef>, accept_until: Instant) {
        if self.pending.is_some() {
            return;
        }
        let (reply, receiver) = oneshot::channel();
        let deadline = now + BUDGET;
        if self.queue.as_ref().is_some_and(|queue| {
            queue
                .try_send(Request {
                    after: after.clone(),
                    deadline,
                    reply,
                })
                .is_ok()
        }) {
            self.pending = Some(Pending {
                deadline,
                accept_until,
                after,
                reply: receiver,
            });
            if self.visible.is_none() {
                self.notice = "正在核实授权任务";
            }
        } else {
            self.notice = "任务发现暂不可用";
        }
    }
    pub fn tick(&mut self, now: Instant) -> bool {
        if self.visible.as_ref().is_some_and(|page| now >= page.until) {
            self.clear();
            self.notice = "任务列表核验已到期，请重新发现";
            return true;
        }
        if let Some(pending) = &mut self.pending {
            if now >= pending.accept_until || now >= pending.deadline {
                self.pending = None;
                self.notice = "任务发现已到期，请重试";
                return true;
            }
            match pending.reply.try_recv() {
                Ok(Ok(rows)) => {
                    let pending = self.pending.take().unwrap();
                    self.visible = Some(Page {
                        server_confirmed: true,
                        until: pending.deadline,
                        refresh_at: pending.deadline - BUDGET / 2,
                        after: pending.after,
                        rows,
                    });
                    self.notice = "仅列出当前获准查看的任务";
                    return true;
                }
                Ok(Err(Failure::Denied | Failure::Changed | Failure::Invalid)) => {
                    self.clear();
                    self.notice = "任务列表授权已失效，请重新发现";
                    return true;
                }
                Ok(Err(Failure::Unavailable)) | Err(oneshot::error::TryRecvError::Closed) => {
                    self.pending = None;
                    self.notice = "无法核实任务列表，请检查授权或执行端版本";
                    return true;
                }
                Err(oneshot::error::TryRecvError::Empty) => {}
            }
        }
        if self.pending.is_none()
            && let Some(page) = &mut self.visible
            && now >= page.refresh_at
        {
            let after = page.after.clone();
            let until = page.until;
            page.refresh_at = now + BUDGET / 2;
            self.issue(now, after, until);
        }
        false
    }
}
fn negotiated_store(value: &serde_json::Value, target: &str) -> Result<String, Failure> {
    let identity = value.get("identity").ok_or(Failure::Invalid)?;
    let node = identity
        .get("node")
        .and_then(|v| v.as_str())
        .ok_or(Failure::Invalid)?;
    let generation = identity
        .get("generation")
        .and_then(|v| v.as_str())
        .ok_or(Failure::Invalid)?;
    if node != target
        || identity.get("version").and_then(|v| v.as_u64()) != Some(2)
        || !durable::valid_id(generation)
        || value.get("task_discovery").and_then(|v| v.as_u64()) != Some(1)
    {
        return Err(Failure::Invalid);
    }
    Ok(generation.to_owned())
}
impl Settings {
    pub(super) async fn discover(
        &self,
        after: Option<TaskRef>,
        channel: &mut Option<Channel>,
        deadline: Instant,
    ) -> Result<Vec<TaskRef>, Failure> {
        self.open_channel(channel, deadline).await?;
        let client = &channel.as_ref().ok_or(Failure::Unavailable)?.client;
        let info = client.read_task(&TaskAction::Info).await;
        confirmed(&info)?;
        let value = info.value.ok_or(Failure::Invalid)?;
        let generation = negotiated_store(&value, &self.target())?;
        let node = self.target();
        self.check_within(deadline).await?;
        let reply = client
            .read_task(&TaskAction::Discover {
                after: after.clone(),
            })
            .await;
        confirmed(&reply)?;
        let refs: Vec<TaskRef> = serde_json::from_value(reply.value.ok_or(Failure::Invalid)?)
            .map_err(|_| Failure::Invalid)?;
        if after.as_ref().is_some_and(|after| {
            after.node != node
                || after.store != generation
                || refs.first().is_some_and(|first| first.task <= after.task)
        }) || refs.len() > 64
            || refs
                .iter()
                .any(|r| r.node != node || r.store != generation || !durable::valid_id(&r.task))
            || refs.windows(2).any(|pair| pair[0].task >= pair[1].task)
        {
            return Err(Failure::Invalid);
        }
        self.check_within(deadline).await?;
        Ok(refs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confirmed_empty_page_requires_success_and_expires_without_reviving() {
        let (queue, mut requests) = mpsc::channel(1);
        let mut list = List {
            queue: Some(queue),
            ..Default::default()
        };
        let now = Instant::now();
        for failure in [Failure::Denied, Failure::Unavailable, Failure::Invalid] {
            list.start(now);
            assert!(!list.confirmed(now));
            requests
                .try_recv()
                .unwrap()
                .reply
                .send(Err(failure))
                .unwrap();
            list.tick(now);
            assert!(list.rows(now).is_empty());
            assert!(!list.confirmed(now));
        }
        list.start(now);
        requests
            .try_recv()
            .unwrap()
            .reply
            .send(Ok(Vec::new()))
            .unwrap();
        list.tick(now);
        assert!(list.rows(now).is_empty() && list.confirmed(now));
        assert!(!list.confirmed(now + BUDGET));
        list.clear();
        assert!(!list.confirmed(now));
    }
    #[test]
    fn negotiation_requires_explicit_capability_and_selected_store_identity() {
        let mut info =
            serde_json::json!({"identity":{"node":"node","generation":"store","version":2}});
        assert_eq!(negotiated_store(&info, "node"), Err(Failure::Invalid));
        info["task_discovery"] = serde_json::json!(1);
        assert_eq!(negotiated_store(&info, "node"), Ok("store".into()));
        assert_eq!(negotiated_store(&info, "other"), Err(Failure::Invalid));
        info["task_discovery"] = serde_json::json!(2);
        assert_eq!(negotiated_store(&info, "node"), Err(Failure::Invalid));
    }
    #[test]
    fn cleared_and_expired_lists_cannot_accept_late_replies() {
        let (queue, mut requests) = mpsc::channel(1);
        let mut list = List {
            queue: Some(queue),
            ..Default::default()
        };
        let now = Instant::now();
        list.start(now);
        let request = requests.try_recv().unwrap();
        list.clear();
        assert!(request.reply.send(Ok(Vec::new())).is_err());
        assert!(!list.tick(now));
        list.start(now);
        let request = requests.try_recv().unwrap();
        assert!(list.tick(now + BUDGET));
        assert!(request.reply.send(Ok(Vec::new())).is_err());
        assert!(list.rows(now + BUDGET).is_empty());
    }
    #[test]
    fn discovery_expiry_and_failure_do_not_supply_authority() {
        let (queue, mut requests) = mpsc::channel(1);
        let mut list = List {
            queue: Some(queue),
            ..Default::default()
        };
        let now = Instant::now();
        let task = TaskRef {
            node: "node".into(),
            store: "store".into(),
            task: "task".into(),
        };
        list.start(now);
        requests
            .try_recv()
            .unwrap()
            .reply
            .send(Ok(vec![task.clone()]))
            .unwrap();
        assert!(list.tick(now));
        assert_eq!(list.rows(now), &[task]);
        assert!(list.rows(now + BUDGET).is_empty());
        assert!(list.tick(now + BUDGET));
        list.start(now + BUDGET);
        requests
            .try_recv()
            .unwrap()
            .reply
            .send(Err(Failure::Unavailable))
            .unwrap();
        assert!(list.tick(now + BUDGET));
        assert!(list.rows(now + BUDGET).is_empty());
    }
    #[test]
    fn fresh_same_page_proof_renews_but_late_proof_cannot_reopen_expired_page() {
        let (queue, mut requests) = mpsc::channel(1);
        let mut list = List {
            queue: Some(queue),
            ..Default::default()
        };
        let now = Instant::now();
        list.start(now);
        requests
            .try_recv()
            .unwrap()
            .reply
            .send(Ok(Vec::new()))
            .unwrap();
        assert!(list.tick(now));
        assert!(!list.tick(now + BUDGET / 2));
        let refresh = requests.try_recv().unwrap();
        assert!(refresh.after.is_none());
        refresh.reply.send(Ok(Vec::new())).unwrap();
        assert!(list.tick(now + BUDGET / 2));
        assert!(list.active());
        list.tick(now + BUDGET);
        let late = requests.try_recv().unwrap();
        assert!(list.tick(now + BUDGET + BUDGET / 2));
        assert!(late.reply.send(Ok(Vec::new())).is_err());
        assert!(!list.active());
    }
    #[test]
    fn refresh_failure_keeps_only_original_unexpired_proof() {
        let (queue, mut requests) = mpsc::channel(1);
        let mut list = List {
            queue: Some(queue),
            ..Default::default()
        };
        let now = Instant::now();
        let task = TaskRef {
            node: "node".into(),
            store: "store".into(),
            task: "task".into(),
        };
        list.start(now);
        requests
            .try_recv()
            .unwrap()
            .reply
            .send(Ok(vec![task.clone()]))
            .unwrap();
        list.tick(now);
        list.tick(now + BUDGET / 2);
        requests
            .try_recv()
            .unwrap()
            .reply
            .send(Err(Failure::Unavailable))
            .unwrap();
        list.tick(now + BUDGET / 2);
        assert_eq!(list.rows(now + BUDGET / 2), &[task]);
        list.tick(now + BUDGET);
        assert!(!list.active());
    }
    #[test]
    fn explicit_page_change_discards_old_refresh_and_denial_clears_only_list() {
        let (queue, mut requests) = mpsc::channel(1);
        let mut list = List {
            queue: Some(queue),
            ..Default::default()
        };
        let now = Instant::now();
        let task = TaskRef {
            node: "node".into(),
            store: "store".into(),
            task: "task".into(),
        };
        list.start(now);
        requests
            .try_recv()
            .unwrap()
            .reply
            .send(Ok(vec![task.clone()]))
            .unwrap();
        list.tick(now);
        list.tick(now + BUDGET / 2);
        let old = requests.try_recv().unwrap();
        list.next(now + BUDGET / 2);
        assert!(old.reply.send(Ok(vec![task.clone()])).is_err());
        let next = requests.try_recv().unwrap();
        assert_eq!(next.after, Some(task));
        next.reply.send(Err(Failure::Denied)).unwrap();
        list.tick(now + BUDGET / 2);
        assert!(!list.active());
    }
}
