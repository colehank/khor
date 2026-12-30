//! Short-lived discovery over the selected authenticated execution node.
use super::*;
pub(super) struct Request {
    pub after: Option<TaskRef>,
    pub deadline: Instant,
    pub reply: oneshot::Sender<Result<Vec<TaskRef>, Failure>>,
}
#[derive(Default)]
pub(super) struct List {
    pub queue: Option<mpsc::Sender<Request>>,
    pending: Option<(Instant, oneshot::Receiver<Result<Vec<TaskRef>, Failure>>)>,
    visible: Option<(Instant, Vec<TaskRef>)>,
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
            .filter(|(until, _)| now < *until)
            .map(|(_, rows)| rows.as_slice())
            .unwrap_or(&[])
    }
    pub fn start(&mut self, now: Instant) {
        self.page(now, None);
    }
    pub fn next(&mut self, now: Instant) {
        let after = self.rows(now).last().cloned();
        if after.is_some() {
            self.page(now, after);
        }
    }
    fn page(&mut self, now: Instant, after: Option<TaskRef>) {
        if self.busy() {
            return;
        }
        self.visible = None;
        let (reply, receiver) = oneshot::channel();
        let deadline = now + BUDGET;
        if self.queue.as_ref().is_some_and(|queue| {
            queue
                .try_send(Request {
                    after,
                    deadline,
                    reply,
                })
                .is_ok()
        }) {
            self.pending = Some((deadline, receiver));
            self.notice = "正在核实授权任务";
        } else {
            self.notice = "任务发现暂不可用";
        }
    }
    pub fn tick(&mut self, now: Instant) -> bool {
        if self
            .visible
            .as_ref()
            .is_some_and(|(until, _)| now >= *until)
        {
            self.visible = None;
            self.notice = "任务列表核验已到期，请重新发现";
            return true;
        }
        let Some((deadline, receiver)) = &mut self.pending else {
            return false;
        };
        let until = *deadline;
        if now >= until {
            self.clear();
            self.notice = "任务发现已到期，请重试";
            return true;
        }
        match receiver.try_recv() {
            Ok(Ok(rows)) => {
                self.visible = Some((until, rows));
                self.pending = None;
                self.notice = "仅列出当前获准查看的任务";
                true
            }
            Ok(Err(_)) | Err(oneshot::error::TryRecvError::Closed) => {
                self.clear();
                self.notice = "无法核实任务列表，请检查授权或执行端版本";
                true
            }
            Err(oneshot::error::TryRecvError::Empty) => false,
        }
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
        let info = client.task(&TaskAction::Info).await;
        confirmed(&info)?;
        let value = info.value.ok_or(Failure::Invalid)?;
        let generation = negotiated_store(&value, &self.target())?;
        let node = self.target();
        self.check_within(deadline).await?;
        let reply = client
            .task(&TaskAction::Discover {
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
}
