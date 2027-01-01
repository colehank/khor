//! Explicit, scoped attachment to the task's already-running PTY. No new
//! Shell, implicit controller, executable link or queued input on recovery.
use super::*;
use crate::terminal_grid::{GridSnapshot, TerminalEngine, new_engine};
use durable::SessionBinding;
use khor_protocol::Output;
use std::{collections::VecDeque, sync::Mutex};
mod fence;
mod transport;
pub(super) use transport::Connection;
mod receipts;
use receipts::Ledger;

fn matches(task: &OpenTask, binding: &SessionBinding, write: bool) -> bool {
    task.supported
        && task
            .context
            .current()
            .is_some_and(|s| s.binding == *binding && (!write || s.writable))
}

enum Action {
    Read(u64),
    Input(Vec<u8>),
    Check,
}

enum Frame {
    Data(Output),
    Delivered,
    Pending,
}

pub(super) struct Command {
    action: Action,
    deadline: Instant,
    response: oneshot::Sender<Result<Frame, Failure>>,
}

struct Waiting {
    reply: oneshot::Receiver<Result<Frame, Failure>>,
    deadline: Instant,
}

/// At most one operation in flight. The host gets a fresh command receiver
/// for each explicit attachment. A dropped screen cannot target its successor.
pub struct Screen {
    binding: SessionBinding,
    write: bool,
    grid: Box<dyn TerminalEngine>,
    queue: mpsc::Sender<Command>,
    waiting: VecDeque<Waiting>,
    next: Instant,
    cursor: u64,
    visible: Option<Instant>,
    last: &'static str,
    exited: bool,
    unresolved: bool,
    checks: u8,
    gap: bool,
}

#[derive(Default)]
pub(super) struct Port {
    pub queue: Option<mpsc::Sender<Connection>>,
    receipts: Arc<Mutex<Ledger>>,
    current: Option<Screen>,
    message: &'static str,
}

impl Port {
    pub fn open(
        &mut self,
        task: &OpenTask,
        binding: &SessionBinding,
        write: bool,
        now: Instant,
    ) -> bool {
        if !matches(task, binding, write)
            || (write
                && !self.get(now).is_some_and(|s| {
                    !s.write && !s.exited && s.binding == *binding && s.ready(now)
                }))
        {
            return false;
        }
        let Some(queue) = &self.queue else {
            return false;
        };
        let Some(grid) = new_engine(80, 24) else {
            return false;
        };
        let (commands, requests) = mpsc::channel(2);
        let Ok(scope) = durable::fingerprint(&("task-desktop-v1", binding)) else {
            return false;
        };
        let Ok(receipts) = self.receipts.lock() else {
            return false;
        };
        let unresolved = write && receipts.pending(&scope).is_some();
        drop(receipts);
        let connection = Connection::new(
            binding.clone(),
            write,
            scope,
            requests,
            self.receipts.clone(),
        );
        if queue.try_send(connection).is_err() {
            self.message = "终端连接暂忙，请再试";
            return false;
        }
        self.message = "";
        self.current = Some(Screen {
            binding: binding.clone(),
            write,
            grid,
            queue: commands,
            waiting: VecDeque::with_capacity(2),
            next: now,
            cursor: 0,
            visible: None,
            last: "",
            exited: false,
            unresolved,
            checks: 0,
            gap: false,
        });
        true
    }
    pub fn close(&mut self) {
        self.current = None;
        self.message = "";
    }
    pub fn get(&self, now: Instant) -> Option<&Screen> {
        self.current
            .as_ref()
            .filter(|s| s.visible.is_none_or(|until| now < until))
    }
    pub fn notice(&self) -> &'static str {
        self.message
    }
    pub fn send(&mut self, expected: &SessionBinding, line: &str, now: Instant) -> bool {
        let Some(screen) = self
            .current
            .as_mut()
            .filter(|s| &s.binding == expected && s.can_send(now))
        else {
            return false;
        };
        if line.is_empty() || line.len() > 1023 || line.chars().any(char::is_control) {
            self.message = "请输入一行文字，最多 1023 字节";
            return false;
        }
        let mut bytes = line.as_bytes().to_vec();
        bytes.push(b'\r');
        if screen.issue(Action::Input(bytes), now).is_err() {
            return false;
        }
        self.message = "";
        screen.unresolved = true;
        screen.checks = 0;
        screen.last = "正在核实输入";
        true
    }
    pub fn verify(&mut self, binding: &SessionBinding, now: Instant) -> bool {
        if let Some(s) = &mut self.current
            && &s.binding == binding
            && s.can_check(now)
            && s.issue(Action::Check, now).is_ok()
        {
            s.checks = 1;
            return true;
        }
        false
    }
    pub fn tick(&mut self, task: Option<&OpenTask>, now: Instant) -> bool {
        let Some(screen) = &mut self.current else {
            return false;
        };
        let result = if task.is_some_and(|t| matches(t, &screen.binding, screen.write)) {
            screen.advance(now)
        } else {
            trace::event(
                "terminal-port",
                if task.is_none() {
                    "no-current-context"
                } else {
                    "binding-mismatch"
                },
                Duration::ZERO,
            );
            Err(Failure::Changed)
        };
        match result {
            Ok(changed) => changed,
            Err(error) => {
                trace::event(
                    "terminal-port",
                    trace::result::<()>(&Err(error)),
                    Duration::ZERO,
                );
                self.message = match error {
                    _ if screen.unresolved => "输入结果未确认，未重发。请在原终端接管后核实",
                    Failure::Changed | Failure::Denied => "绑定或权限需要重新核实，已停止查看",
                    Failure::Unavailable => "终端连接已中断，按原任务重新查看",
                    _ => "终端输出校验失败，已停止查看",
                };
                self.current = None;
                true
            }
        }
    }
}

impl Screen {
    #[cfg(test)]
    pub(in crate::receipt_client) fn test_visible_until(&self) -> Option<Instant> {
        self.visible
    }

    pub fn frame(&self, now: Instant) -> Option<khor_terminal::TerminalFrame> {
        self.ready(now).then(|| self.grid.frame())
    }

    pub fn snapshot(&self, now: Instant) -> Option<GridSnapshot> {
        self.ready(now).then(|| self.grid.snapshot())
    }
    pub fn ready(&self, now: Instant) -> bool {
        self.visible.is_some_and(|until| now < until) && !self.queue.is_closed()
    }
    pub fn controlling(&self) -> bool {
        self.write
    }
    pub fn exited(&self) -> bool {
        self.exited
    }
    pub fn can_check(&self, now: Instant) -> bool {
        self.unresolved
            && self.write
            && self.checks >= 3
            && self.waiting.len() < 2
            && self.ready(now)
    }
    pub fn can_send(&self, now: Instant) -> bool {
        self.write && !self.exited && !self.unresolved && self.waiting.len() < 2 && self.ready(now)
    }
    pub fn notice(&self) -> &'static str {
        if self.exited {
            "终端已结束"
        } else if self.visible.is_none() {
            "正在核对绑定和权限"
        } else if self.unresolved {
            "输入待核实，未重发"
        } else if !self.last.is_empty() {
            self.last
        } else if self.gap {
            "先前部分输出已过期"
        } else {
            ""
        }
    }
    fn issue(&mut self, action: Action, now: Instant) -> Result<(), Failure> {
        if self.waiting.len() >= 2 {
            return Err(Failure::Unavailable);
        }
        let (response, reply) = oneshot::channel();
        let deadline = now + BUDGET;
        self.queue
            .try_send(Command {
                action,
                deadline,
                response,
            })
            .map_err(|_| Failure::Unavailable)?;
        self.waiting.push_back(Waiting { reply, deadline });
        Ok(())
    }
    fn advance(&mut self, now: Instant) -> Result<bool, Failure> {
        if self.visible.is_some_and(|until| now >= until) {
            trace::event("terminal-visible-expired", "expired", Duration::ZERO);
        }
        if self.queue.is_closed() && self.waiting.is_empty() {
            trace::event("terminal-port", "closed", Duration::ZERO);
        }
        if (self.queue.is_closed() && self.waiting.is_empty())
            || self.visible.is_some_and(|u| now >= u)
        {
            return Err(Failure::Unavailable);
        }
        if let Some(waiting) = self.waiting.front_mut() {
            if now >= waiting.deadline {
                return Err(Failure::Unavailable);
            }
            let frame = match waiting.reply.try_recv() {
                Ok(value) => value?,
                Err(oneshot::error::TryRecvError::Empty) => return Ok(false),
                Err(_) => return Err(Failure::Unavailable),
            };
            let deadline = waiting.deadline;
            self.waiting.pop_front();
            self.next = now + Duration::from_millis(600);
            let first = self.visible.is_none();
            self.visible = Some(deadline);
            return Ok(match frame {
                Frame::Data(output) => {
                    if output.bytes.len() > khor_protocol::CHUNK
                        || output.next < self.cursor
                        || output.start.checked_add(output.bytes.len() as u64) != Some(output.next)
                        || output.start < self.cursor
                        || output.gap != (output.start > self.cursor)
                    {
                        return Err(Failure::Invalid);
                    }
                    if output.gap {
                        self.grid = new_engine(80, 24).ok_or(Failure::Unavailable)?;
                        self.gap = true;
                    }
                    self.cursor = output.next;
                    self.exited = output.exited;
                    // Viewing remote output never emits automatic terminal input.
                    let _ = self.grid.feed_in_epoch(&output.bytes, None);
                    if output.bytes.len() == khor_protocol::CHUNK {
                        self.next = now;
                    }
                    first || output.gap || self.exited || !output.bytes.is_empty()
                }
                Frame::Delivered => {
                    self.unresolved = false;
                    self.last = "已送达";
                    self.next = now;
                    true
                }
                Frame::Pending => {
                    self.unresolved = true;
                    true
                }
            });
        }
        if now >= self.next && !self.exited {
            let action = if self.unresolved && self.visible.is_some() && self.checks < 3 {
                self.checks += 1;
                Action::Check
            } else {
                Action::Read(self.cursor)
            };
            self.issue(action, now)?;
            return Ok(false);
        }
        Ok(false)
    }
}
#[cfg(test)]
mod live;
#[cfg(test)]
mod tests;
