use super::*;

#[derive(Default)]
pub(super) struct Details {
    pub(super) requested: bool,
    pub(super) value: Option<(TaskActivity, Instant)>,
    pub(super) notice: &'static str,
}
impl Details {
    pub(super) fn expire(&mut self, now: Instant) -> bool {
        if self.value.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.requested = false;
            self.value = None;
            self.notice = "关联信息已到期，请再次查看";
            return true;
        }
        false
    }
    pub(super) fn accept(&mut self, activity: Option<(TaskActivity, Instant)>, now: Instant) {
        // Dismissal and expiry win over a renewal that was already in flight.
        if self.requested {
            self.value = activity;
            if self.value.is_none() {
                self.requested = false;
                self.notice = "执行设备暂不支持任务关联，进度仍可查询";
            }
            self.expire(now);
        }
    }
}

impl Viewer {
    pub fn reference(&self, now: Instant) -> Option<&TaskRef> {
        self.progress(now)?;
        self.follow.as_ref().map(|f| &f.locator.task)
    }
    pub fn activity(&self, now: Instant) -> Option<&TaskActivity> {
        self.progress(now)?;
        self.details
            .value
            .as_ref()
            .filter(|(_, until)| now < *until)
            .map(|(a, _)| a)
    }
    pub fn expanding(&self) -> bool {
        self.details.requested
    }
    pub fn toggle_activity(&mut self, revision: u64, now: Instant) {
        self.edited(revision);
        if self.details.requested {
            self.details = Details::default();
            return;
        }
        if self.reading() || self.progress(now).is_none() {
            return;
        }
        if let Some(watch) = &mut self.follow {
            watch.until = now + FOLLOW;
        }
        self.details.requested = true;
        self.details.notice = "";
        self.send(now, None, true);
    }
}
