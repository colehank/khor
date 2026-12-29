//! All calls run on a serialized native background executor. No raw access to
//! caller memory, credentials, writer epochs or terminal lease objects.

use super::{Command, MobilePeer, Open};
mod lease;
use khor_host::peer::NetworkConfig;
pub(crate) use lease::khor_transport_task_epoch;
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
};
use tokio::runtime::{Builder, Runtime};

#[cfg(feature = "device-qa")]
fn append_device_qa(mut original: Vec<u8>, path: &str, elapsed_ms: u64) -> Vec<u8> {
    if !matches!(path, "ip" | "relay" | "peer")
        || original.first() != Some(&b'{')
        || original.last() != Some(&b'}')
    {
        return original;
    }
    // The business serializer already produced an object. Append only a small
    // fixed-vocabulary suffix; never parse/copy a File payload for diagnostics.
    let Ok(metadata) = serde_json::to_vec(&serde_json::json!({
        "selected_path_after_response": path, "successful_response_ms": elapsed_ms,
        "first_network_packet_ms": null
    })) else {
        return original;
    };
    let prefix = b",\"_device_qa\":";
    if original.len() + prefix.len() + metadata.len() > MAX_REPLY {
        return original;
    }
    original.pop();
    original.extend_from_slice(prefix);
    original.extend_from_slice(&metadata);
    original.push(b'}');
    original
}

const MAX_CLIENTS: usize = 8;
const MAX_REPLY: usize = 128 * 1024;
const REJECTED: i32 = -1;
const STALE: i32 = -2;
const BUSY: i32 = -3;
const MALFORMED: i32 = -4;
const REVOKED: i32 = -5;
const UNCONFIRMED: i32 = -6;
const UNAVAILABLE: i32 = -7;
const STALE_TASK: i32 = -8;
const FILE_DENIED: i32 = -9;
fn failure_code(error: &(dyn std::error::Error + Send + Sync + 'static)) -> i32 {
    if error.is::<khor_host::peer::routing::FileReadDenied>() {
        FILE_DENIED
    } else if error.is::<super::tasks::StaleTask>() {
        STALE_TASK
    } else if error.is::<khor_host::peer::terminal::AuthorityLost>() {
        REVOKED
    } else if error.is::<super::session::Refused>() {
        REJECTED
    } else {
        UNAVAILABLE
    }
}

#[repr(C)]
pub struct KhorTransportRequest {
    length: u32,
    bytes: [u8; 8192],
}
impl KhorTransportRequest {
    fn parse<T: serde::de::DeserializeOwned>(&self) -> Result<T, i32> {
        let body = self.bytes.get(..self.length as usize).ok_or(MALFORMED)?;
        serde_json::from_slice(body).map_err(|_| MALFORMED)
    }
}

#[repr(C)]
#[derive(Default)]
pub struct KhorTransportReply {
    code: i32,
    length: u32,
    handle: u64,
    route: u64,
    sequence: u64,
    pending: u64,
}

#[repr(C)]
pub struct KhorTransportPage {
    code: i32,
    length: u32,
    bytes: [u8; 4096],
}

/// May run on the native UI callback thread. No client lock, disk or business RPC.
#[unsafe(no_mangle)]
pub extern "C" fn khor_transport_network_changed() {
    khor_host::peer::DirectEndpoint::notify_network_change();
}

// A local administrator choice, never a pairing-message policy or fallback.
#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum PublicRelayMode {
    RelayOnly,
    AutoDirectRelay,
    NativeAutoDirectRelay,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Launch {
    version: u32,
    store: PathBuf,
    network: bool,
    public_relay: Option<String>,
    public_relay_mode: Option<PublicRelayMode>,
    selection: Open,
    epoch: Option<u64>,
}

struct Client {
    runtime: Runtime,
    peer: Option<MobilePeer>,
    sequence: u64,
    reply: Vec<u8>,
    _slot: Slot,
}

impl Client {
    fn metadata(&self, handle: u64, code: i32) -> Result<KhorTransportReply, i32> {
        let peer = self.peer.as_ref().ok_or(REJECTED)?;
        Ok(KhorTransportReply {
            code,
            length: self.reply.len() as u32,
            handle,
            route: peer.route(),
            sequence: self.sequence,
            pending: peer.pending().unwrap_or(0),
        })
    }
}

type Registry = BTreeMap<u64, Arc<Mutex<Client>>>;
static CLIENTS: LazyLock<Mutex<Registry>> = LazyLock::new(|| Mutex::new(Registry::new()));
static NEXT_HANDLE: AtomicU64 = AtomicU64::new(1);

// Admission is reserved before any runtime or network is created. Opening
// sessions concurrently cannot multiply the native worker budget.
static LIVE: AtomicUsize = AtomicUsize::new(0);
struct Slot;
impl Slot {
    fn take() -> Result<Self, i32> {
        let mut count = LIVE.load(Ordering::Relaxed);
        while count < MAX_CLIENTS {
            match LIVE.compare_exchange_weak(count, count + 1, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => return Ok(Self),
                Err(actual) => count = actual,
            }
        }
        Err(BUSY)
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::AcqRel);
    }
}

fn reserve() -> Result<u64, i32> {
    let mut value = NEXT_HANDLE.load(Ordering::Relaxed);
    loop {
        let next = value.checked_add(1).ok_or(REJECTED)?;
        match NEXT_HANDLE.compare_exchange_weak(value, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Ok(value),
            Err(actual) => value = actual,
        }
    }
}

fn configuration(
    version: u32,
    store: &std::path::Path,
    route: Option<(&str, &str)>,
    expected_file: Option<bool>,
    public_relay: Option<&str>,
    public_relay_mode: Option<PublicRelayMode>,
) -> Result<NetworkConfig, i32> {
    if version != 1 || !store.is_absolute() || tokio::runtime::Handle::try_current().is_ok() {
        return Err(MALFORMED);
    }
    let Some(addresses) = route else {
        // Removing a pairing locally remains possible with invalid infrastructure.
        return (public_relay.is_none() && public_relay_mode.is_none())
            .then(NetworkConfig::default)
            .ok_or(REJECTED);
    };
    let path = store.join("network.json");
    let installed = match path.symlink_metadata() {
        Ok(meta) if meta.is_file() => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        _ => return Err(REJECTED),
    };
    if expected_file.is_some_and(|expected| installed != expected) {
        return Err(REJECTED);
    }
    match (installed, public_relay, public_relay_mode) {
        (true, None, None) => NetworkConfig::load(&path).map_err(|_| REJECTED),
        (false, None, None) => Ok(NetworkConfig::default()),
        (false, Some(origin), None | Some(PublicRelayMode::RelayOnly))
            if addresses == ("relay", "relay") =>
        {
            NetworkConfig::public_relay_only(origin).map_err(|_| REJECTED)
        }
        (false, Some(origin), Some(PublicRelayMode::AutoDirectRelay))
            if addresses.0.parse::<std::net::SocketAddr>().is_ok()
                && addresses.1.parse::<std::net::SocketAddr>().is_ok() =>
        {
            NetworkConfig::public_auto_direct_relay(origin).map_err(|_| REJECTED)
        }
        (false, Some(origin), Some(PublicRelayMode::NativeAutoDirectRelay))
            if addresses == ("native-auto", "native-auto") =>
        {
            NetworkConfig::public_native_auto_direct_relay(origin).map_err(|_| REJECTED)
        }
        _ => Err(REJECTED),
    }
    .map(NetworkConfig::with_platform_network_changes)
}

fn worker() -> Result<Runtime, i32> {
    let runtime = Builder::new_multi_thread()
        // Swift cooperative workers have a small stack. Never poll nested
        // transport futures there, including on the first dial after resume.
        .worker_threads(1)
        .thread_stack_size(4 * 1024 * 1024)
        .max_blocking_threads(4)
        .enable_all()
        .build()
        .map_err(|_| REJECTED)?;
    Ok(runtime)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskRequest {
    launch: Launch,
    action: super::tasks::Intent,
}

fn task(request: KhorTransportRequest) -> Result<Vec<u8>, i32> {
    let TaskRequest { launch, action } = request.parse()?;
    if launch.selection.task.is_some() {
        return Err(REJECTED);
    }
    let epoch = launch.epoch;
    let (slot, runtime, network, route) = lease::checkout(&launch)?;
    let (result, reusable) = runtime
        .block_on(runtime.spawn(async move {
            let route = match route {
                Some(route) => route,
                None => super::tasks::Route::dial(&launch.store, network, &launch.selection)
                    .await
                    .map_err(|e| failure_code(e.as_ref()))?,
            };
            if !lease::current(epoch) {
                route.close().await;
                return Err(STALE);
            }
            let result = route.execute(action, epoch).await;
            // Fail closed. An uncertain write can only be reconciled by its
            // original request. Never redial and retry it in this operation.
            if epoch.is_some()
                && result.as_ref().is_ok_and(super::tasks::Status::can_park)
                && lease::current(epoch)
                && route.check().is_ok()
            {
                Ok((result, Some(route)))
            } else {
                route.close().await;
                Ok((result, None))
            }
        }))
        .map_err(|_| UNAVAILABLE)??;
    if let (Some(route), Some(epoch)) = (reusable, epoch) {
        lease::park(runtime, route, slot, epoch)?;
    }
    if !lease::current(epoch) {
        return Err(STALE);
    }
    let result = result.map_err(|error| failure_code(error.as_ref()))?;
    serde_json::to_vec(&result).map_err(|_| UNAVAILABLE)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DirectoryRequest {
    version: u32,
    store: PathBuf,
    public_relay: Option<String>,
    public_relay_mode: Option<PublicRelayMode>,
    action: super::directory::Action,
}

fn directory(request: KhorTransportRequest) -> Result<Vec<u8>, i32> {
    let DirectoryRequest {
        version,
        store,
        public_relay,
        public_relay_mode,
        action,
    } = request.parse()?;
    let _slot = Slot::take()?;
    let network = configuration(
        version,
        &store,
        action.route(),
        None,
        public_relay.as_deref(),
        public_relay_mode,
    )?;
    let runtime = worker()?;
    let id = reserve()?;
    let result = runtime
        .block_on(
            runtime.spawn(async move { super::directory::run(&store, network, action, id).await }),
        )
        .map_err(|_| UNAVAILABLE)?
        .map_err(|error| failure_code(error.as_ref()))?;
    serde_json::to_vec(&result).map_err(|_| UNAVAILABLE)
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_transport_directory(request: KhorTransportRequest) -> KhorTransportPage {
    page_result(directory(request))
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_transport_task(request: KhorTransportRequest) -> KhorTransportPage {
    page_result(task(request))
}

fn page_result(response: Result<Vec<u8>, i32>) -> KhorTransportPage {
    let mut page = KhorTransportPage {
        code: 0,
        length: 0,
        bytes: [0; 4096],
    };
    match response {
        Ok(bytes) if bytes.len() <= page.bytes.len() => {
            page.bytes[..bytes.len()].copy_from_slice(&bytes);
            page.length = bytes.len() as u32;
        }
        Ok(_) => page.code = UNAVAILABLE,
        Err(code) => page.code = code,
    }
    page
}

fn open(request: KhorTransportRequest) -> Result<KhorTransportReply, i32> {
    let launch: Launch = request.parse()?;
    let epoch = launch.epoch;
    if epoch.is_some() && launch.selection.task.is_none() {
        return Err(REJECTED);
    }
    let (slot, runtime, network, route) = lease::checkout(&launch)?;
    let handle = reserve()?;
    let peer = runtime
        .block_on(runtime.spawn(async move {
            if !lease::current(epoch) {
                return Err(STALE);
            }
            let mut peer = MobilePeer::open_on(&launch.store, network, launch.selection, route)
                .await
                .map_err(|err| failure_code(err.as_ref()))?;
            if !lease::current(epoch) {
                peer.close().await;
                return Err(STALE);
            }
            Ok(peer)
        }))
        .map_err(|_| REJECTED)??;
    let client = Client {
        runtime,
        peer: Some(peer),
        sequence: 0,
        reply: Vec::new(),
        _slot: slot,
    };
    let reply = client.metadata(handle, 0)?;
    let mut registry = CLIENTS.lock().map_err(|_| BUSY)?;
    registry.insert(handle, Arc::new(Mutex::new(client)));
    Ok(reply)
}

fn with_client<T>(
    handle: u64,
    operation: impl FnOnce(&mut Client) -> Result<T, i32>,
) -> Result<T, i32> {
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err(REJECTED);
    }
    let registry = CLIENTS.lock().map_err(|_| BUSY)?;
    let client = registry.get(&handle).ok_or(STALE)?.clone();
    let mut client_guard = client.try_lock().map_err(|_| BUSY)?;
    drop(registry);
    operation(&mut client_guard)
}

fn failure(code: i32) -> KhorTransportReply {
    KhorTransportReply {
        code,
        ..Default::default()
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_transport_open(request: KhorTransportRequest) -> KhorTransportReply {
    open(request).unwrap_or_else(failure)
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_transport_call(
    handle: u64,
    route: u64,
    request: KhorTransportRequest,
) -> KhorTransportReply {
    with_client(handle, |client| {
        if client.peer.as_ref().ok_or(REJECTED)?.route() != route {
            return Err(STALE);
        }
        let command: Command = request.parse()?;
        #[cfg(feature = "device-qa")]
        let qa_terminal = matches!(
            &command,
            Command::Read { .. }
                | Command::Input { .. }
                | Command::Receipt { .. }
                | Command::Reconnect { .. }
        );
        #[cfg(feature = "device-qa")]
        let qa_started = std::time::Instant::now();
        client.sequence = client.sequence.checked_add(1).ok_or(REJECTED)?;
        client.reply.clear();
        let mut peer = client.peer.take().ok_or(REJECTED)?;
        let worker = client.runtime.spawn(async move {
            let result = peer.act(route, command).await;
            if result
                .as_ref()
                .is_err_and(|error| matches!(failure_code(error.as_ref()), REVOKED | STALE_TASK))
            {
                peer.close().await;
            }
            (peer, result)
        });
        let (peer, result) = client.runtime.block_on(worker).map_err(|_| REJECTED)?;
        #[cfg(feature = "device-qa")]
        let qa_path = peer.device_qa_path(qa_terminal);
        #[cfg(feature = "device-qa")]
        let qa_elapsed_ms = qa_started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        client.peer = Some(peer);
        let response = match result {
            Ok(response) => response,
            Err(error) => {
                let code = failure_code(error.as_ref());
                let mut metadata = client.metadata(handle, code)?;
                if code == UNAVAILABLE && metadata.pending != 0 {
                    metadata.code = UNCONFIRMED;
                }
                return Ok(metadata);
            }
        };
        let Some(reply) = serde_json::to_vec(&response)
            .ok()
            .filter(|bytes| bytes.len() <= MAX_REPLY)
        else {
            return client.metadata(handle, REJECTED);
        };
        #[cfg(feature = "device-qa")]
        let reply = append_device_qa(reply, qa_path, qa_elapsed_ms);
        client.reply = reply;
        client.metadata(handle, 0)
    })
    .unwrap_or_else(failure)
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_transport_page(
    handle: u64,
    route: u64,
    sequence: u64,
    index: u32,
) -> KhorTransportPage {
    let mut page = KhorTransportPage {
        code: 0,
        length: 0,
        bytes: [0; 4096],
    };
    let result = with_client(handle, |client| {
        if client.peer.as_ref().ok_or(REJECTED)?.route() != route || client.sequence != sequence {
            return Err(STALE);
        }
        let chunk = client
            .reply
            .chunks(page.bytes.len())
            .nth(index as usize)
            .ok_or(MALFORMED)?;
        page.bytes[..chunk.len()].copy_from_slice(chunk);
        page.length = chunk.len() as u32;
        Ok(())
    });
    if let Err(code) = result {
        page.code = code;
    }
    page
}

fn close(handle: u64) -> Result<(), i32> {
    if tokio::runtime::Handle::try_current().is_ok() {
        return Err(REJECTED);
    }
    let mut registry = CLIENTS.lock().map_err(|_| BUSY)?;
    let client = registry.get(&handle).ok_or(STALE)?.clone();
    let mut locked = client.try_lock().map_err(|_| BUSY)?;
    registry.remove(&handle);
    drop(registry);
    let Client { runtime, peer, .. } = &mut *locked;
    if let Some(mut peer) = peer.take() {
        let worker = runtime.spawn(async move { peer.close().await });
        runtime.block_on(worker).map_err(|_| REJECTED)?;
    }
    Ok(())
}

#[unsafe(no_mangle)]
pub extern "C" fn khor_transport_close(handle: u64) -> i32 {
    close(handle).map_or_else(|code| code, |()| 0)
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "device-qa")]
    #[test]
    fn device_qa_is_allowlisted_and_cannot_overflow_business_reply() {
        let original = br#"{"kind":"suspended"}"#.to_vec();
        let unchanged = append_device_qa(original.clone(), "untrusted-address-or-id", 12);
        assert_eq!(unchanged, original);
        let augmented = append_device_qa(original.clone(), "ip", 12);
        let parsed: serde_json::Value = serde_json::from_slice(&augmented).unwrap();
        assert_eq!(parsed["kind"], "suspended");
        assert_eq!(parsed["_device_qa"]["selected_path_after_response"], "ip");
        assert_eq!(parsed["_device_qa"]["successful_response_ms"], 12);
        assert!(parsed["_device_qa"]["first_network_packet_ms"].is_null());
        let unknown = br#"{"value":"large file body"}"#.to_vec();
        let pointer = unknown.as_ptr();
        let untouched = append_device_qa(unknown, "unknown", 1);
        assert_eq!(untouched.as_ptr(), pointer);
        let full =
            serde_json::to_vec(&serde_json::json!({"value":"x".repeat(MAX_REPLY - 12)})).unwrap();
        assert_eq!(full.len(), MAX_REPLY);
        assert_eq!(append_device_qa(full.clone(), "ip", 1), full);
        assert_eq!(append_device_qa(b"invalid".to_vec(), "ip", 1), b"invalid");
    }

    use super::*;
    #[test]
    fn creator_abi_is_narrow_and_generic_coordination_stays_malformed() {
        fn packet(action: serde_json::Value) -> KhorTransportRequest {
            let value = serde_json::json!({"launch":{"version":1,"store":"/synthetic-not-opened","network":false,
                "selection":{"actor":"actor","node":"node","session":"session","generation":"generation","attachment":"view","write":true,"bind":"127.0.0.1:0","hint":"127.0.0.1:1"}}, "action":action});
            let data = serde_json::to_vec(&value).unwrap();
            let mut packet = KhorTransportRequest {
                length: data.len() as u32,
                bytes: [0; 8192],
            };
            packet.bytes[..data.len()].copy_from_slice(&data);
            packet
        }
        let original = serde_json::json!({"task":{"node":"node","store":"store","task":"task"},"origin":"original-submit","run":"original-run","attempt":{"revision":2,"request":"original-start","operation":42}});
        let valid = packet(
            serde_json::json!({"op":"creator","command":{"kind":"choices","original":original,"offset":0}}),
        );
        assert!(matches!(
            valid.parse::<TaskRequest>().unwrap().action,
            super::super::tasks::Intent::Creator { .. }
        ));
        for action in [
            serde_json::json!({"op":"coordination","action":{"op":"prepare"}}),
            serde_json::json!({"op":"creator","command":{"kind":"grant_approver"}}),
            serde_json::json!({"op":"creator","command":{"kind":"prepare","selection":{}}}),
        ] {
            let reply = khor_transport_task(packet(action));
            assert_eq!(reply.code, MALFORMED);
            assert_eq!(reply.length, 0);
            assert!(reply.bytes.iter().all(|byte| *byte == 0));
        }
    }

    #[test]
    fn fresh_install_never_substitutes_a_public_relay_for_private_policy() {
        use std::{
            fs,
            os::unix::fs::{PermissionsExt, symlink},
        };
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path();
        fs::set_permissions(store, fs::Permissions::from_mode(0o700)).unwrap();
        let path = store.join("network.json");
        let origin = Some("https://relay.example");
        let relay = Some(("relay", "relay"));
        let direct = Some(("127.0.0.1:0", "127.0.0.1:2222"));
        let setup = |route, file, url| configuration(1, store, route, file, url, None);
        let reject = |result| assert!(matches!(result, Err(REJECTED)));
        let first = setup(relay, None, origin).unwrap();
        assert_eq!(first.mode(), "relay_only");
        assert!(first.same_configuration(&setup(relay, Some(false), origin).unwrap()));
        let changed = setup(relay, Some(false), Some("https://other.example")).unwrap();
        assert!(!first.same_configuration(&changed));
        assert_eq!(setup(direct, None, None).unwrap().mode(), "direct_private");
        reject(setup(direct, None, origin));
        reject(setup(None, None, origin));
        reject(setup(relay, Some(true), None));
        reject(setup(
            relay,
            Some(false),
            Some("https://relay.example/?key=secret"),
        ));

        fs::write(
            &path,
            br#"{"mode":"relay_only","relay_url":"https://private.example/"}"#,
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        let private = setup(relay, None, None).unwrap();
        assert!(!private.same_configuration(&first));
        assert!(private.same_configuration(&setup(relay, Some(true), None).unwrap()));
        for file in [None, Some(true), Some(false)] {
            reject(setup(relay, file, origin));
        }
        reject(setup(direct, Some(false), None));
        fs::write(&path, br#"{"mode":"disabled"}"#).unwrap();
        reject(setup(relay, None, origin));
        reject(setup(direct, None, None));
        assert!(setup(None, None, None).is_ok());
        fs::remove_file(&path).unwrap();
        symlink(store.join("absent"), &path).unwrap();
        reject(setup(relay, None, origin));
        reject(setup(direct, Some(false), None));
    }

    #[test]
    fn public_automatic_mode_is_explicit_and_cannot_promote_an_imported_policy() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path();
        fs::set_permissions(store, fs::Permissions::from_mode(0o700)).unwrap();
        let direct = Some(("127.0.0.1:0", "127.0.0.1:2222"));
        let relay = Some(("relay", "relay"));
        let origin_url = "https://relay.example/";
        let origin = Some(origin_url);
        let auto = Some(PublicRelayMode::AutoDirectRelay);
        let strict = Some(PublicRelayMode::RelayOnly);
        let setup = |route, file, url, mode| configuration(1, store, route, file, url, mode);
        let reject = |result| assert!(matches!(result, Err(REJECTED)));
        let public = setup(direct, Some(false), origin, auto).unwrap();
        assert_eq!(public.mode(), "auto_direct_relay");
        assert!(public.same_configuration(&setup(direct, None, origin, auto).unwrap()));
        assert!(!public.same_configuration(&setup(relay, None, origin, strict).unwrap()));
        assert!(!public.same_configuration(
            &setup(direct, None, Some("https://other.example/"), auto).unwrap()
        ));
        assert_eq!(
            setup(direct, Some(false), None, None).unwrap().mode(),
            "direct_private"
        );
        assert_eq!(
            setup(relay, Some(false), origin, None).unwrap().mode(),
            "relay_only"
        );
        for mode in [auto, strict] {
            reject(setup(direct, None, None, mode));
            reject(setup(None, None, origin, mode));
        }
        reject(setup(relay, None, origin, auto));
        reject(setup(Some(("relay", "127.0.0.1:2222")), None, origin, auto));
        reject(setup(Some(("127.0.0.1:0", "relay")), None, origin, auto));
        reject(setup(
            Some(("127.0.0.1:0", "bad-address")),
            None,
            origin,
            auto,
        ));
        reject(setup(direct, None, origin, None));
        reject(setup(
            direct,
            None,
            Some("https://relay.example/?token=x"),
            auto,
        ));
        assert!(serde_json::from_str::<PublicRelayMode>("\"auto\"").is_err());
        let path = store.join("network.json");
        for mode in ["relay_only", "auto_direct_relay"] {
            fs::write(
                &path,
                serde_json::to_vec(&serde_json::json!({
                    "mode": mode, "relay_url": origin_url,
                }))
                .unwrap(),
            )
            .unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            let imported = setup(direct, Some(true), None, None).unwrap();
            assert_eq!(imported.mode(), mode);
            assert!(!public.same_configuration(&imported));
            for requested in [None, auto, strict] {
                reject(setup(direct, None, origin, requested));
            }
            reject(setup(direct, Some(true), None, auto));
            reject(setup(direct, Some(false), None, None));
        }
    }

    #[test]
    fn node_id_native_auto_requires_an_explicit_origin_mode_and_two_native_addresses() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path();
        fs::set_permissions(store, fs::Permissions::from_mode(0o700)).unwrap();
        let native = Some(("native-auto", "native-auto"));
        let origin_url = "https://relay.example/";
        let origin = Some(origin_url);
        let mode = Some(PublicRelayMode::NativeAutoDirectRelay);
        let setup = |route, file, url, mode| configuration(1, store, route, file, url, mode);
        let reject = |result| assert!(matches!(result, Err(REJECTED)));
        let config = setup(native, Some(false), origin, mode).unwrap();
        assert_eq!(config.mode(), "native_auto_direct_relay");
        assert!(config.same_configuration(&setup(native, None, origin, mode).unwrap()));
        for route in [
            None,
            Some(("relay", "relay")),
            Some(("127.0.0.1:0", "127.0.0.1:2222")),
            Some(("native-auto", "relay")),
            Some(("relay", "native-auto")),
            Some(("native-auto", "bad")),
        ] {
            reject(setup(route, Some(false), origin, mode));
        }
        for requested in [
            None,
            Some(PublicRelayMode::RelayOnly),
            Some(PublicRelayMode::AutoDirectRelay),
        ] {
            reject(setup(native, Some(false), origin, requested));
        }
        reject(setup(native, None, None, mode));
        for invalid in [
            "http://127.0.0.1/",
            "https://user@relay.example/",
            "https://relay.example/?token=x",
        ] {
            reject(setup(native, None, Some(invalid), mode));
        }
        fs::write(
            store.join("network.json"),
            serde_json::to_vec(&serde_json::json!({
                "mode":"auto_direct_relay", "relay_url":origin_url,
            }))
            .unwrap(),
        )
        .unwrap();
        fs::set_permissions(
            store.join("network.json"),
            fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        reject(setup(native, Some(true), origin, mode));
        reject(setup(native, Some(true), None, mode));
        assert_eq!(
            setup(native, Some(true), None, None).unwrap().mode(),
            "auto_direct_relay"
        );
    }

    #[test]
    fn admission_is_bounded_and_released_on_drop() {
        let slots: Vec<_> = (0..MAX_CLIENTS).map(|_| Slot::take().unwrap()).collect();
        assert!(matches!(Slot::take(), Err(BUSY)));
        drop(slots);
        assert!(Slot::take().is_ok());
    }

    #[test]
    fn invalid_packets_and_retired_handles_do_not_expose_output() {
        let packet = || KhorTransportRequest {
            length: u32::MAX,
            bytes: [0; 8192],
        };
        assert_eq!(khor_transport_open(packet()).code, MALFORMED);
        assert_eq!(khor_transport_call(0, 1, packet()).code, STALE);
        let page = khor_transport_page(0, 1, 1, 0);
        assert_eq!(page.code, STALE);
        assert_eq!(page.length, 0);
        assert!(page.bytes.iter().all(|byte| *byte == 0));
        assert_eq!(khor_transport_close(0), STALE);
    }
}
