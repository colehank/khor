//! Owned loopback HTTP fixture; diagnostics contain counters, never URLs/identities.
use super::*;
use std::sync::Arc;
use tokio::{
    io::AsyncReadExt,
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
};
#[derive(Default)]
struct Counts {
    accepted: AtomicUsize,
    requests: AtomicUsize,
    responses: AtomicUsize,
    eof: AtomicUsize,
    invalid: AtomicUsize,
    active: AtomicUsize,
    peak: AtomicUsize,
    deadlines: AtomicUsize,
    rejected: AtomicUsize,
    write_errors: AtomicUsize,
}
pub(super) struct Site {
    pub address: std::net::SocketAddr,
    counts: Arc<Counts>,
    task: Option<JoinHandle<()>>,
}
impl Site {
    pub async fn bind() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let counts = Arc::new(Counts::default());
        let observed = counts.clone();
        let task = tokio::spawn(async move {
            let capacity = Arc::new(tokio::sync::Semaphore::new(8));
            let mut requests = JoinSet::new();
            loop {
                while requests.try_join_next().is_some() {}
                let (mut stream, _) = listener.accept().await.unwrap();
                observed.accepted.fetch_add(1, Ordering::AcqRel);
                let Ok(permit) = capacity.clone().try_acquire_owned() else {
                    observed.rejected.fetch_add(1, Ordering::AcqRel);
                    continue;
                };
                let counts = observed.clone();
                let active = counts.active.fetch_add(1, Ordering::AcqRel) + 1;
                counts.peak.fetch_max(active, Ordering::AcqRel);
                requests.spawn(async move {
                    let _active = Active {
                        counts: counts.clone(),
                        _permit: permit,
                    };
                    if tokio::time::timeout(Duration::from_secs(3), serve(&mut stream, &counts))
                        .await
                        .is_err()
                    {
                        counts.deadlines.fetch_add(1, Ordering::AcqRel);
                    }
                });
            }
        });
        Self {
            address,
            counts,
            task: Some(task),
        }
    }
    pub async fn wait_accepted(&self, count: usize) {
        tokio::time::timeout(Duration::from_secs(1), async {
            while self.counts.accepted.load(Ordering::Acquire) < count {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }
    pub fn requests(&self) -> usize {
        self.counts.requests.load(Ordering::Acquire)
    }
    pub fn responses(&self) -> usize {
        self.counts.responses.load(Ordering::Acquire)
    }
    pub fn snapshot(&self) -> Value {
        json!({"accepted":self.counts.accepted.load(Ordering::Acquire),"complete_requests":self.requests(),"responses":self.responses(),"header_eof":self.counts.eof.load(Ordering::Acquire),"invalid":self.counts.invalid.load(Ordering::Acquire),"active":self.counts.active.load(Ordering::Acquire),"peak_connections":self.counts.peak.load(Ordering::Acquire),"header_deadlines":self.counts.deadlines.load(Ordering::Acquire),"capacity_rejections":self.counts.rejected.load(Ordering::Acquire),"write_errors":self.counts.write_errors.load(Ordering::Acquire),"server_finished":self.task.as_ref().is_none_or(|task|task.is_finished())})
    }
    pub async fn stop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
            let _ = task.await;
        }
    }
}
impl Drop for Site {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}
struct Active {
    counts: Arc<Counts>,
    _permit: tokio::sync::OwnedSemaphorePermit,
}
impl Drop for Active {
    fn drop(&mut self) {
        self.counts.active.fetch_sub(1, Ordering::AcqRel);
    }
}
async fn serve(stream: &mut TcpStream, counts: &Counts) {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() >= 8192 {
            counts.invalid.fetch_add(1, Ordering::AcqRel);
            return;
        }
        match stream.read_u8().await {
            Ok(byte) => head.push(byte),
            Err(_) => {
                counts.eof.fetch_add(1, Ordering::AcqRel);
                return;
            }
        }
    }
    if !head.starts_with(b"GET /marker HTTP/1.1\r\n") {
        counts.invalid.fetch_add(1, Ordering::AcqRel);
        return;
    }
    counts.requests.fetch_add(1, Ordering::AcqRel);
    let body = b"<html><body>isolated four window marker</body></html>";
    if stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",body.len()).as_bytes()).await.is_err() || stream.write_all(body).await.is_err(){counts.write_errors.fetch_add(1, Ordering::AcqRel);return;}
    counts.responses.fetch_add(1, Ordering::AcqRel);
}
#[tokio::test]
async fn idle_preconnect_does_not_block_a_complete_request() {
    let mut site = Site::bind().await;
    let idle = TcpStream::connect(site.address).await.unwrap();
    site.wait_accepted(1).await;
    let mut request = TcpStream::connect(site.address).await.unwrap();
    request
        .write_all(b"GET /marker HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .unwrap();
    let mut response = Vec::new();
    let result =
        tokio::time::timeout(Duration::from_secs(1), request.read_to_end(&mut response)).await;
    println!("{}", site.snapshot());
    assert!(
        result.is_ok(),
        "idle speculative connection blocked a complete GET"
    );
    assert!(response.ends_with(b"isolated four window marker</body></html>"));
    assert_eq!(site.responses(), 1);
    drop(idle);
    site.stop().await;
}
#[tokio::test]
async fn abandoned_preconnect_does_not_stop_the_site() {
    let mut site = Site::bind().await;
    let idle = TcpStream::connect(site.address).await.unwrap();
    site.wait_accepted(1).await;
    drop(idle);
    tokio::time::timeout(Duration::from_secs(1), async {
        while site.counts.eof.load(Ordering::Acquire) < 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let mut request = TcpStream::connect(site.address)
        .await
        .expect("abandoned connection stopped the listener");
    request
        .write_all(b"GET /marker HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .unwrap();
    let mut response = Vec::new();
    tokio::time::timeout(Duration::from_secs(1), request.read_to_end(&mut response))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(site.responses(), 1);
    site.stop().await;
}

#[tokio::test]
async fn an_oversize_head_is_bounded_and_does_not_stop_other_requests() {
    let mut site = Site::bind().await;
    let mut invalid = TcpStream::connect(site.address).await.unwrap();
    invalid.write_all(&[b'x'; 8192]).await.unwrap();
    tokio::time::timeout(Duration::from_secs(1), async {
        while site.counts.invalid.load(Ordering::Acquire) < 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let mut request = TcpStream::connect(site.address).await.unwrap();
    request
        .write_all(b"GET /marker HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .unwrap();
    let mut response = Vec::new();
    tokio::time::timeout(Duration::from_secs(1), request.read_to_end(&mut response))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(site.responses(), 1);
    site.stop().await;
}
#[tokio::test]
async fn speculative_connections_have_bounded_capacity_and_release_it() {
    let mut site = Site::bind().await;
    let mut idle = Vec::new();
    for _ in 0..8 {
        idle.push(TcpStream::connect(site.address).await.unwrap());
    }
    site.wait_accepted(8).await;
    let overflow = TcpStream::connect(site.address).await.unwrap();
    site.wait_accepted(9).await;
    tokio::time::timeout(Duration::from_secs(1), async {
        while site.counts.rejected.load(Ordering::Acquire) < 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(site.counts.peak.load(Ordering::Acquire), 8);
    drop(overflow);
    drop(idle);
    tokio::time::timeout(Duration::from_secs(1), async {
        while site.counts.active.load(Ordering::Acquire) != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let mut request = TcpStream::connect(site.address).await.unwrap();
    request
        .write_all(b"GET /marker HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .unwrap();
    let mut response = Vec::new();
    tokio::time::timeout(Duration::from_secs(1), request.read_to_end(&mut response))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(site.responses(), 1);
    site.stop().await;
}
