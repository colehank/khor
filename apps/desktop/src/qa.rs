//! Explicit QA build only. Owns newly created files; never replaces any path.
use serde_json::Value;
use std::{
    fs::{File, OpenOptions},
    io::{Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
    sync::mpsc::{SyncSender, sync_channel},
};
pub struct Report {
    sender: SyncSender<Vec<u8>>,
    last: Option<Value>,
}
pub fn create_file(path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}
impl Report {
    pub fn create(path: &Path) -> std::io::Result<Self> {
        let mut file = create_file(path)?;
        let (sender, receiver) = sync_channel::<Vec<u8>>(1);
        std::thread::Builder::new()
            .name("khor-qa-report".into())
            .spawn(move || {
                while let Ok(bytes) = receiver.recv() {
                    if file
                        .seek(SeekFrom::Start(0))
                        .and_then(|_| file.set_len(0))
                        .and_then(|_| file.write_all(&bytes))
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        Ok(Self { sender, last: None })
    }
    pub fn publish(&mut self, value: Value) {
        if self.last.as_ref() == Some(&value) {
            return;
        }
        if let Ok(bytes) = serde_json::to_vec(&value)
            && self.sender.try_send(bytes).is_ok()
        {
            self.last = Some(value);
        }
    }
}
pub fn ink_pixels(image: &image::RgbaImage, dark: bool) -> usize {
    image
        .pixels()
        .filter(|pixel| {
            pixel[3] > 200
                && if dark {
                    pixel[0] > 128 && pixel[1] > 128 && pixel[2] > 128
                } else {
                    pixel[0] < 128 && pixel[1] < 128 && pixel[2] < 128
                }
        })
        .count()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn existing_report_and_adjacent_paths_are_never_overwritten() {
        let directory = tempfile::tempdir().unwrap();
        let report = directory.path().join("report.json");
        let adjacent = report.with_extension("new");
        std::fs::write(&report, "keep report").unwrap();
        std::fs::write(&adjacent, "keep adjacent").unwrap();
        assert!(Report::create(&report).is_err());
        assert!(create_file(&report).is_err());
        assert_eq!(std::fs::read_to_string(report).unwrap(), "keep report");
        assert_eq!(std::fs::read_to_string(adjacent).unwrap(), "keep adjacent");
    }
}
