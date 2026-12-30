//! Explicit QA build only. Owns newly created files; never replaces any path.
use serde_json::Value;
use std::{
    fs::{File, OpenOptions},
    io::{BufReader, Read, Seek, SeekFrom, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::mpsc::{SyncSender, sync_channel},
};

pub fn receipt_ready(results_enabled: bool, active: bool, visible: bool) -> bool {
    results_enabled && active && visible
}
#[cfg(feature = "task-results")]
pub fn dispatch_receipt(
    results_enabled: bool,
    active: bool,
    visible: bool,
    action: impl FnOnce(),
) -> bool {
    if !receipt_ready(results_enabled, active, visible) {
        return false;
    }
    action();
    true
}
pub fn prepare_receipt_once(prepared: &mut bool, enabled: bool, activate: impl FnOnce()) {
    if !std::mem::replace(prepared, true) && enabled {
        activate();
    }
}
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
/// Complete bytes become visible at the destination in one no-clobber operation.
pub struct Image {
    file: File,
    temporary: Option<PathBuf>,
    destination: PathBuf,
}
impl Image {
    pub fn create(destination: &Path) -> std::io::Result<Self> {
        match std::fs::symlink_metadata(destination) {
            Ok(_) => return Err(std::io::ErrorKind::AlreadyExists.into()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let parent = destination
            .parent()
            .ok_or(std::io::ErrorKind::InvalidInput)?;
        let mut name = std::ffi::OsString::from(".");
        name.push(
            destination
                .file_name()
                .ok_or(std::io::ErrorKind::InvalidInput)?,
        );
        name.push(format!(
            ".{}.part",
            khor_protocol::token().map_err(std::io::Error::other)?
        ));
        let temporary = parent.join(name);
        let file = create_file(&temporary)?;
        Ok(Self {
            file,
            temporary: Some(temporary),
            destination: destination.into(),
        })
    }
    pub fn write(mut self, image: &image::RgbaImage) -> std::io::Result<()> {
        image
            .write_to(&mut self.file, image::ImageFormat::Png)
            .map_err(std::io::Error::other)?;
        self.file.flush()?;
        self.file.sync_all()?;
        let temporary = self.temporary.as_ref().expect("owned temporary image");
        // Unlike rename, hard_link cannot overwrite a destination created meanwhile.
        // Both names are in the same directory; readers see only the complete inode.
        std::fs::hard_link(temporary, &self.destination)?;
        std::fs::remove_file(temporary)?;
        self.temporary = None;
        File::open(self.destination.parent().expect("image parent"))?.sync_all()?;
        Ok(())
    }
}
impl Drop for Image {
    fn drop(&mut self) {
        if let Some(path) = &self.temporary {
            let _ = std::fs::remove_file(path);
        }
    }
}
pub fn verify_image(path: &Path) -> std::io::Result<(u32, u32)> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::End(-12))?;
    let mut ending = [0; 12];
    file.read_exact(&mut ending)?;
    if ending != [0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82] {
        return Err(std::io::Error::other("incomplete PNG ending"));
    }
    file.seek(SeekFrom::Start(0))?;
    let decoded = image::ImageReader::with_format(BufReader::new(file), image::ImageFormat::Png)
        .decode()
        .map_err(std::io::Error::other)?
        .into_rgba8();
    Ok(decoded.dimensions())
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
    #[cfg(feature = "task-results")]
    fn receipt_guard_dispatches_only_for_the_same_complete_ready_predicate() {
        for enabled in [false, true] {
            for active in [false, true] {
                for visible in [false, true] {
                    let mut dispatched = 0;
                    let passed = dispatch_receipt(enabled, active, visible, || dispatched += 1);
                    assert_eq!(passed, receipt_ready(enabled, active, visible));
                    assert_eq!(dispatched, usize::from(enabled && active && visible));
                }
            }
        }
    }
    #[test]
    fn receipt_prepare_can_activate_only_once_and_never_without_results() {
        let mut prepared = false;
        let mut activations = 0;
        prepare_receipt_once(&mut prepared, true, || activations += 1);
        prepare_receipt_once(&mut prepared, true, || activations += 1);
        assert_eq!(activations, 1);
        let mut unavailable = false;
        prepare_receipt_once(&mut unavailable, false, || activations += 1);
        assert!(unavailable);
        assert_eq!(activations, 1);
    }
    #[test]
    fn existing_report_and_adjacent_paths_are_never_overwritten() {
        let directory = tempfile::tempdir().unwrap();
        let report = directory.path().join("report.json");
        let adjacent = report.with_extension("new");
        std::fs::write(&report, "keep report").unwrap();
        std::fs::write(&adjacent, "keep adjacent").unwrap();
        assert!(Report::create(&report).is_err());
        assert!(create_file(&report).is_err());
        assert!(Image::create(&report).is_err());
        assert_eq!(std::fs::read_to_string(report).unwrap(), "keep report");
        assert_eq!(std::fs::read_to_string(adjacent).unwrap(), "keep adjacent");
    }
    #[test]
    fn images_publish_complete_without_overwriting_another_writer() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.png");
        let first = Image::create(&path).unwrap();
        let second = Image::create(&path).unwrap();
        assert!(!path.exists());
        first.write(&image::RgbaImage::new(2, 3)).unwrap();
        let original = std::fs::read(&path).unwrap();
        assert_eq!(verify_image(&path).unwrap(), (2, 3));
        assert!(second.write(&image::RgbaImage::new(4, 5)).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
        std::fs::write(&path, &original[..33]).unwrap();
        assert!(verify_image(&path).is_err());
    }
}
