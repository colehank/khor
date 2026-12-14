//! A seekable DSH snapshot keeps its identity while the source only grows.
//! Publish replacements atomically; readers never open a truncated rewrite.
use crate::adaptor::transcript_page::FileVersion;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
struct Version {
    source: FileVersion,
    snapshot: FileVersion,
}
fn version(path: &Path) -> io::Result<FileVersion> {
    FileVersion::of(&File::open(path)?)
}

pub(super) fn snapshot(root: &Path, source: &Path, native: &str) -> io::Result<PathBuf> {
    snapshot_with(root, source, native, || {
        crate::dsh_sessions::transcript_at(source).map_err(io::Error::other)
    })
}

fn snapshot_with(
    root: &Path,
    source: &Path,
    native: &str,
    decode: impl FnOnce() -> io::Result<String>,
) -> io::Result<PathBuf> {
    let source = source.canonicalize()?;
    let mut hash = blake3::Hasher::new();
    hash.update(source.as_os_str().as_encoded_bytes());
    hash.update(native.as_bytes());
    let dir = root.join(".khor/cache/dsh");
    fs::create_dir_all(&dir)?;
    let key = hash.finalize().to_hex().to_string();
    let path = dir.join(format!("{key}.jsonl"));
    let stamp = dir.join(format!("{key}.version"));
    // The lock covers only regenerable snapshots, not native history or node
    // state. Other processes wait for a complete publication, then reuse it.
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(format!("{key}.lock")))?;
    lock.lock()?;
    let before = version(&source)?;
    if let Ok(bytes) = fs::read(&stamp)
        && let Ok(saved) = serde_json::from_slice::<Version>(&bytes)
        && saved.source == before
        && version(&path).is_ok_and(|now| now == saved.snapshot)
    {
        return Ok(path);
    }
    let text = decode()?;
    if version(&source)? != before {
        return Err(io::Error::other(
            "DSH history changed while preparing its snapshot",
        ));
    }
    let bytes = text.as_bytes();
    // A flush may end inside a physical record. Do not publish that prefix:
    // appending the rest later would mutate a record already admitted by IO.
    let complete = bytes
        .iter()
        .rposition(|b| *b == b'\n')
        .map_or(0, |at| at + 1);
    let bytes = &bytes[..complete];
    let prior = fs::read(&path).ok();
    if prior.as_deref() != Some(bytes) {
        if let Some(prior) = prior.as_deref().filter(|prior| bytes.starts_with(prior)) {
            let mut file = File::options().append(true).open(&path)?;
            file.write_all(&bytes[prior.len()..])?;
            file.flush()?;
        } else {
            let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
            temp.write_all(bytes)?;
            temp.flush()?;
            temp.persist(&path).map_err(|error| error.error)?;
        }
    }
    let saved = Version {
        source: before,
        snapshot: version(&path)?,
    };
    let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
    serde_json::to_writer(&mut temp, &saved)?;
    temp.persist(&stamp).map_err(|error| error.error)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn prepare(root: &Path, source: &Path) -> PathBuf {
        snapshot_with(root, source, "fixture", || fs::read_to_string(source)).unwrap()
    }
    #[test]
    fn unchanged_source_reuses_snapshot_without_decoding_and_append_preserves_identity() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::write(&source, "first\n").unwrap();
        let path = prepare(root.path(), &source);
        let first = version(&path).unwrap();
        let again = snapshot_with(root.path(), &source, "fixture", || {
            panic!("unchanged source decoded")
        })
        .unwrap();
        assert_eq!(path, again);
        assert_eq!(first, version(&again).unwrap());
        fs::write(&source, "first\nsecond\n").unwrap();
        prepare(root.path(), &source);
        let next = version(&path).unwrap();
        assert_eq!(first.file, next.file);
        assert!(next.len > first.len);
        assert_eq!(fs::read_to_string(path).unwrap(), "first\nsecond\n");
    }
    #[test]
    fn replacements_and_truncation_publish_new_files_without_mutating_open_readers() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::write(&source, "first\n").unwrap();
        let path = prepare(root.path(), &source);
        let held = File::open(&path).unwrap();
        let first = version(&path).unwrap();
        fs::write(&source, "other\n").unwrap();
        prepare(root.path(), &source);
        assert_ne!(first.file, version(&path).unwrap().file);
        use std::io::Read;
        let mut old = String::new();
        (&held).read_to_string(&mut old).unwrap();
        assert_eq!(old, "first\n");
        let replaced = version(&path).unwrap();
        fs::write(&source, "x\n").unwrap();
        prepare(root.path(), &source);
        assert_ne!(replaced.file, version(&path).unwrap().file);
    }
    #[test]
    fn a_waiting_snapshot_does_not_block_an_unrelated_session() {
        use std::{sync::mpsc, thread, time::Duration};
        let root = tempfile::tempdir().unwrap();
        let a = root.path().join("source-a");
        let b = root.path().join("source-b");
        fs::write(&a, "a\n").unwrap();
        fs::write(&b, "b\n").unwrap();
        let (entered, ready) = mpsc::channel();
        let (release, blocked) = mpsc::channel();
        let first_root = root.path().to_owned();
        let first = thread::spawn(move || {
            snapshot_with(&first_root, &a, "same-native-id", || {
                entered.send(()).unwrap();
                blocked.recv_timeout(Duration::from_secs(10)).unwrap();
                Ok("a\n".into())
            })
            .unwrap()
        });
        ready.recv_timeout(Duration::from_secs(2)).unwrap();
        let (finished, done) = mpsc::channel();
        let second_root = root.path().to_owned();
        let second = thread::spawn(move || {
            let result = snapshot_with(&second_root, &b, "same-native-id", || Ok("b\n".into()));
            finished.send(result.is_ok()).unwrap();
        });
        let independent = done.recv_timeout(Duration::from_secs(2)).unwrap_or(false);
        release.send(()).unwrap();
        first.join().unwrap();
        second.join().unwrap();
        assert!(
            independent,
            "unrelated DSH profiles/sessions shared a snapshot lock"
        );
    }

    #[test]
    fn incomplete_tail_is_not_published_and_identical_decoded_bytes_do_not_reset() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("source");
        fs::write(&source, "first\n").unwrap();
        let path = prepare(root.path(), &source);
        let first = version(&path).unwrap();
        fs::write(&source, "first\npartial").unwrap();
        prepare(root.path(), &source);
        assert_eq!(first, version(&path).unwrap());
        fs::write(&source, "first\npartial\n").unwrap();
        prepare(root.path(), &source);
        assert_eq!(first.file, version(&path).unwrap().file);
        assert_eq!(fs::read_to_string(path).unwrap(), "first\npartial\n");
    }
}
