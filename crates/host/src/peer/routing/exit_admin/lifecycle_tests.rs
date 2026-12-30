//! Ordinary local-owner startup, directory compatibility and normal restart.
use super::*;

fn fixture() -> tempfile::TempDir {
    tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}
fn long_directory(parent: &Path) -> PathBuf {
    let path = parent.join("ordinary-workspace-data-".repeat(4));
    khor_protocol::private_dir(&path).unwrap();
    path
}

#[tokio::test]
async fn ordinary_short_data_directory_does_not_depend_on_long_tmpdir() {
    let root = fixture();
    let temporary = long_directory(root.path());
    let epoch = khor_protocol::token().unwrap();
    let admin = Admin::bind_at(root.path(), &epoch, &temporary).unwrap();
    let path = Address::resolve(root.path(), &epoch).unwrap();
    assert_eq!(path, root.path().canonicalize().unwrap().join("exit.sock"));
    assert_eq!(admin.status(), ExitAdministrationStatus::Bound);
    assert_eq!(admin.blocking(|| Ok(7)).await.unwrap(), 7);
    assert_eq!(admin.checks.available_permits(), 1);
    drop(admin);
    assert!(!path.exists());
    assert!(!root.path().join("exit-owner.json").exists());
    assert!(temporary.is_dir());
}

#[tokio::test]
async fn long_data_directory_uses_owned_temporary_address_and_cleans_normally() {
    let root = fixture();
    let data = long_directory(root.path());
    let publication = data.join("ordinary-business-record");
    std::fs::write(&publication, b"retained").unwrap();
    let epoch = khor_protocol::token().unwrap();
    let admin = Admin::bind_at(&data, &epoch, root.path()).unwrap();
    let path = Address::resolve(&data, &epoch).unwrap();
    let temporary = path.parent().unwrap().to_path_buf();
    assert_ne!(temporary, data);
    assert_eq!(temporary.parent(), Some(root.path()));
    khor_protocol::check_private_dir(&temporary).unwrap();
    assert_eq!(socket(&path).unwrap().mode() & 0o777, 0o600);
    drop(admin);
    assert!(!path.exists());
    assert!(!temporary.exists());
    assert!(!data.join("exit-owner.json").exists());
    assert_eq!(std::fs::read(&publication).unwrap(), b"retained");
}

#[tokio::test]
async fn normal_owner_restart_publishes_the_new_epoch_without_moving_business_data() {
    let root = fixture();
    let data = long_directory(root.path());
    let first_epoch = khor_protocol::token().unwrap();
    let first = Admin::bind_at(&data, &first_epoch, root.path()).unwrap();
    let first_path = Address::resolve(&data, &first_epoch).unwrap();
    drop(first);
    let next_epoch = khor_protocol::token().unwrap();
    let next = Admin::bind_at(&data, &next_epoch, root.path()).unwrap();
    let next_path = Address::resolve(&data, &next_epoch).unwrap();
    assert_ne!(first_path, next_path);
    assert!(!first_path.exists());
    assert!(Address::resolve(&data, &first_epoch).is_err());
    assert_eq!(next.status(), ExitAdministrationStatus::Bound);
    drop(next);
    assert!(data.is_dir());
    assert!(!next_path.exists());
}

#[test]
fn a_previous_owner_without_address_publication_gets_upgrade_guidance() {
    let root = fixture();
    let epoch = khor_protocol::token().unwrap();
    let error = Address::resolve(root.path(), &epoch)
        .unwrap_err()
        .to_string();
    assert!(error.contains("upgrade or restart"));
    assert!(!root.path().join("exit-owner.json").exists());
}

#[tokio::test]
async fn both_long_paths_report_a_shorter_tmpdir_without_changing_either_directory() {
    let root = fixture();
    let data = long_directory(root.path());
    let temporary = long_directory(&data);
    let epoch = khor_protocol::token().unwrap();
    let error = Admin::bind_at(&data, &epoch, &temporary)
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("shorter TMPDIR"));
    assert!(data.is_dir() && temporary.is_dir());
    assert!(!data.join("exit-owner.json").exists());
}

#[test]
fn ordinary_owner_address_setup_needs_no_entered_async_runtime() {
    let root = fixture();
    let epoch = khor_protocol::token().unwrap();
    let admin = Admin::bind_at(root.path(), &epoch, root.path()).unwrap();
    let path = Address::resolve(root.path(), &epoch).unwrap();
    assert_eq!(admin.status(), ExitAdministrationStatus::Bound);
    assert!(path.exists());
    drop(admin);
    assert!(!path.exists());
}

#[tokio::test]
async fn normal_served_listener_closes_before_its_owner_reclaims_the_directory() {
    let root = fixture();
    let data = long_directory(root.path());
    let epoch = khor_protocol::token().unwrap();
    let admin = Arc::new(Admin::bind_at(&data, &epoch, root.path()).unwrap());
    let path = Address::resolve(&data, &epoch).unwrap();
    let temporary = path.parent().unwrap().to_path_buf();
    let listener = admin.listener.lock().unwrap().take().unwrap();
    let owner = Arc::downgrade(&admin);
    let serving = Serving::new(
        UnixListener::from_std(listener).unwrap(),
        admin.clone(),
        Arc::new(exit_fence::Registry::default()),
    );
    assert_eq!(admin.status(), ExitAdministrationStatus::Serving);
    drop(admin);
    assert!(owner.upgrade().is_some());
    drop(serving);
    assert!(owner.upgrade().is_none());
    assert!(!path.exists());
    assert!(!temporary.exists());
    assert!(!data.join("exit-owner.json").exists());
    assert!(data.is_dir());
}
