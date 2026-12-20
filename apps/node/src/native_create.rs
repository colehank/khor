//! Dedicated creation records preserve the legacy Start schema on disk.
use khor_protocol::*;
use std::{
    path::Path,
    process::Child,
    sync::mpsc::Sender,
    time::{Duration, Instant},
};
fn record(root: &Path, request: &str) -> Result<Option<(NativeStart, String)>> {
    if !valid_id(request) {
        return fail("invalid native creation request");
    }
    let directory = root.join("native-creates");
    match std::fs::symlink_metadata(&directory) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
        Ok(_) => {}
    }
    check_private_dir(&directory)?;
    let path = directory.join(request);
    match std::fs::symlink_metadata(&path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
        Ok(_) => {}
    }
    let (start, id): (NativeStart, String) = load(&path)?;
    if start.start.request != request || !valid_id(&id) {
        return fail("native creation identity mismatch");
    }
    Ok(Some((start, id)))
}
fn bound(root: &Path, start: &NativeStart, id: &str) -> Result<serde_json::Value> {
    check_private_dir(&root.join("sessions"))?;
    let dir = root.join("sessions").join(id);
    check_private_dir(&dir)?;
    let saved: NativeStart = load(&dir.join("native-start.json"))?;
    let binding: NativeBinding = load(&dir.join("native.json"))?;
    let session: Session = load(&dir.join("session.json"))?;
    if saved != *start
        || !binding.valid()
        || session.id != id
        || session.generation != binding.generation
        || session.endpoint.generation != session.generation
    {
        return fail("native published identity mismatch");
    }
    Ok(serde_json::json!({"session":session.public(),"native":binding}))
}
pub(super) fn receipt(root: &Path, request: &str) -> Result<Reply> {
    if !valid_id(request) {
        return fail("invalid native creation request");
    }
    let op = Op::NativeCreateReceipt {
        request: request.into(),
    };
    match record(root, request) {
        Ok(None) => Ok(Reply::yes(
            serde_json::json!({"request":request,"state":"not_found"}),
        )),
        Ok(Some((start, id))) => match bound(root, &start, &id) {
            Ok(value) => Ok(Reply::yes(
                serde_json::json!({"request":request,"state":"confirmed","resource":value}),
            )),
            Err(_) => Ok(unresolved(&op, Delivery::Unknown)),
        },
        Err(_) => Ok(unresolved(&op, Delivery::Unknown)),
    }
}
pub(super) fn create(
    root: &Path,
    host: &str,
    start: &NativeStart,
    reaper: &Sender<Child>,
) -> Result<Reply> {
    if !valid_id(&start.start.request)
        || !Path::new(&start.start.program).is_absolute()
        || !Path::new(&start.start.cwd).is_absolute()
        || !Path::new(&start.home).is_absolute()
    {
        return fail("invalid native launch definition");
    }
    let directory = root.join("native-creates");
    private_dir(&directory)?;
    check_private_dir(&root.join("sessions"))?;
    let intent = directory.join(&start.start.request);
    let _guard = lock(&intent.with_extension("lock"))?;
    let existing = record(root, &start.start.request)?;
    if existing.as_ref().is_some_and(|(saved, _)| saved != start) {
        return fail("native creation request conflict");
    }
    let op = Op::NativeCreate(start.clone());
    let accepted = (|| -> Result<Reply> {
        let id = if let Some((_, id)) = existing {
            id
        } else {
            let id = token()?;
            save(&intent, &(start, &id))?;
            let dir = root.join("sessions").join(&id);
            private_dir(&dir)?;
            // Old Hosts never see start.json, so an unsupported profile fails closed.
            save(&dir.join("native-start.json"), start)?;
            crate::platform::spawn_host(host, &dir, true, reaper)?;
            id
        };
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            if let Ok(value) = bound(root, start, &id) {
                return Ok(Reply::yes(value));
            }
            if Instant::now() >= deadline {
                return Ok(unresolved(&op, Delivery::Unknown));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    })();
    accepted.or_else(|_| Ok(unresolved(&op, Delivery::Unknown)))
}

pub(super) fn retained(dir: &Path, session: &Session, op: &Op) -> Result<Option<Reply>> {
    let (native_id, request) = match op {
        Op::NativeReceipt {
            native_id, request, ..
        } => (native_id, Some(request)),
        Op::NativeRead { native_id, .. } => (native_id, None),
        _ => return Ok(None),
    };
    let binding: NativeBinding = load(&dir.join("native.json"))?;
    if !binding.valid()
        || binding.generation != session.generation
        || binding.native_id != *native_id
    {
        return fail("native binding no longer matches");
    }
    let mut owner = lock(&dir.join("host.lock")).ok();
    if owner.is_none() {
        if let Ok(reply) = call(&session.endpoint, op.clone()) {
            return Ok(Some(reply));
        }
        owner = lock(&dir.join("host.lock")).ok();
    }
    if let Some(request) = request {
        let Op::NativeReceipt { intent, .. } = op else {
            unreachable!()
        };
        if !valid_id(intent)
            || request
                .parse::<u64>()
                .ok()
                .map(|v| v.to_string())
                .as_deref()
                != Some(request.as_str())
        {
            return fail("invalid native receipt identity");
        }
        let mut result = NativeReceipt {
            generation: session.generation.clone(),
            native_id: native_id.clone(),
            request: request.clone(),
            intent: intent.clone(),
            digest: String::new(),
            state: NativeReceiptState::Unknown,
            stop_reason: None,
        };
        let path = dir.join("receipts").join(request);
        if owner.is_some()
            && let Ok(record) = load::<NativeReceipt>(&path)
            && record.valid()
            && record.generation == session.generation
            && record.native_id == *native_id
            && record.request == *request
            && record.intent == *intent
            && matches!(
                record.state,
                NativeReceiptState::Completed | NativeReceiptState::Stopped
            )
            && std::fs::File::open(&path)
                .and_then(|file| file.sync_all())
                .is_ok()
            && std::fs::File::open(dir.join("receipts"))
                .and_then(|file| file.sync_all())
                .is_ok()
        {
            result = record;
        }
        return Ok(Some(Reply::yes(result)));
    }
    if owner.is_none() {
        return Ok(Some(unresolved(op, Delivery::Unknown)));
    }
    let Op::NativeRead { cursor, .. } = op else {
        unreachable!()
    };
    let mut output: NativeOutput = load(&dir.join("native-final.json"))?;
    if output.generation != session.generation
        || output.native_id != *native_id
        || output.next != output.end
        || output.connected
        || output.next.checked_sub(output.start) != Some(output.events.len() as u64)
    {
        return fail("invalid native final snapshot");
    }
    let start = (*cursor).max(output.start).min(output.next);
    let mut size = 0;
    let events = output
        .events
        .into_iter()
        .skip((start - output.start) as usize)
        .take_while(|event| {
            size += serde_json::to_vec(event).map_or(usize::MAX / 2, |value| value.len());
            size <= 128 * 1024
        })
        .collect::<Vec<_>>();
    output.start = start;
    output.next = start + events.len() as u64;
    output.events = events;
    output.input_ready = false;
    Ok(Some(Reply::yes(output)))
}

pub(super) fn validate_scope(dir: &Path, session: &Session, op: &Op) -> Result<()> {
    let native_id = match op {
        Op::NativeWriteOffer { native_id, .. }
        | Op::NativeRead { native_id, .. }
        | Op::NativePrompt { native_id, .. }
        | Op::NativeReceipt { native_id, .. }
        | Op::NativeCancel { native_id, .. } => native_id,
        _ => return Ok(()),
    };
    let binding: NativeBinding = load(&dir.join("native.json"))?;
    if !binding.valid()
        || binding.generation != session.generation
        || binding.native_id != *native_id
    {
        return fail("native binding no longer matches");
    }
    Ok(())
}
