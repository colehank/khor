//! Bounded original-window event diagnostics. Never changes the original result.
use super::*;
use futures_lite::StreamExt;
use iroh::endpoint::{Connection, PathEvent, PathEventStream};
use std::future::Future;

pub(super) struct Window<'a> {
    caller: &'a Connection,
    server: &'a Connection,
    caller_events: PathEventStream,
    server_events: PathEventStream,
    paths: Vec<(u64, String)>,
    count: u64,
    complete: bool,
}
impl<'a> Window<'a> {
    pub(super) fn new(caller: &'a Connection, server: &'a Connection) -> Self {
        let window = Self {
            caller,
            server,
            caller_events: caller.path_events(),
            server_events: server.path_events(),
            paths: Vec::with_capacity(32),
            count: 0,
            complete: true,
        };
        record(
            "G6_DUAL_PATH_WINDOW",
            serde_json::json!({"stage":"subscribed_before_fault","observed_at_us":elapsed_us(),
            "caller_paths":path_numbers(caller),"server_paths":path_numbers(server)}),
        );
        window
    }
    fn observe_event(&mut self, side: u64, event: Option<PathEvent>) -> bool {
        self.count += 1;
        let connection = if side == 0 { self.caller } else { self.server };
        let (kind, path, carrier, stats, missed) = match event {
            Some(PathEvent::Opened {
                id, remote_addr, ..
            }) => (
                "opened",
                Some(id.to_string()),
                Some(family(&remote_addr)),
                connection.paths().get(id).map(|path| path.stats()),
                None,
            ),
            Some(PathEvent::Selected {
                id, remote_addr, ..
            }) => (
                "selected",
                Some(id.to_string()),
                Some(family(&remote_addr)),
                connection.paths().get(id).map(|path| path.stats()),
                None,
            ),
            Some(PathEvent::Closed {
                id,
                remote_addr,
                last_stats,
                ..
            }) => (
                "closed",
                Some(id.to_string()),
                Some(family(&remote_addr)),
                Some(*last_stats),
                None,
            ),
            Some(PathEvent::Lagged { missed, .. }) => {
                self.complete = false;
                ("lagged", None, None, None, Some(missed))
            }
            Some(_) => {
                self.complete = false;
                ("unknown", None, None, None, None)
            }
            None => {
                self.complete = false;
                ("ended", None, None, None, None)
            }
        };
        let ordinal = path.map(|path| {
            let key = (side, path);
            let index = self
                .paths
                .iter()
                .position(|prior| *prior == key)
                .unwrap_or_else(|| {
                    self.paths.push(key);
                    self.paths.len() - 1
                });
            index as u64
        });
        record(
            "G6_DUAL_PATH_EVENT",
            serde_json::json!({"side":side,"event":kind,"family":carrier,"path_ordinal":ordinal,
            "observed_at_us":elapsed_us(),"udp_rx":stats.as_ref().map(|s|s.udp_rx.datagrams),"udp_tx":stats.as_ref().map(|s|s.udp_tx.datagrams),
            "stream_rx":stats.as_ref().map(|s|s.frame_rx.stream),"stream_tx":stats.as_ref().map(|s|s.frame_tx.stream),
            "lost_packets":stats.as_ref().map(|s|s.lost_packets),"rtt_us":stats.as_ref().map(|s|s.rtt.as_micros().min(u64::MAX as u128) as u64),
            "missed":missed}),
        );
        self.complete
    }
    pub(super) async fn observe<F: Future<Output = Result<u64>>>(
        mut self,
        operation: F,
    ) -> Result<u64> {
        // The original absolute deadline was created before the fault. This
        // observation creates no deadline, traffic, permission or native action.
        record(
            "G6_DUAL_PATH_WINDOW",
            serde_json::json!({"stage":"fault_written_original_operation","observed_at_us":elapsed_us()}),
        );
        tokio::pin!(operation);
        let value = loop {
            if self.count >= 32 || !self.complete {
                self.complete = false;
                // Observer exhaustion cannot cancel or change the original IO.
                break operation.await;
            }
            tokio::select! {biased;
                event=self.caller_events.next()=>{self.observe_event(0,event);},
                event=self.server_events.next()=>{self.observe_event(1,event);},
                value=&mut operation=>break value,
            }
        };
        record(
            "G6_DUAL_PATH_WINDOW",
            serde_json::json!({"stage":"original_operation_finished","observed_at_us":elapsed_us(),
            "original_gate_ok":value.is_ok(),"complete":self.complete,"event_count":self.count,"limit":32,
            "caller_paths":path_numbers(self.caller),"server_paths":path_numbers(self.server)}),
        );
        value
    }
}
