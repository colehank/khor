//! Windows local Runtime files. The caller provisions a private root before
//! startup. Never repair a pre-existing ACL or follow a junction to find it.
use super::*;
use std::{
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Component, Prefix},
};
use windows_permissions::{
    LocalBox, Sid,
    constants::{
        AccessRights as Rights, AceFlags, AceType, SeObjectType::SE_FILE_OBJECT,
        SecurityInformation as Info,
    },
    wrappers::{GetSecurityInfo, SetSecurityInfo},
};
use winsafe::{HACCESSTOKEN, TokenInfo, co};

fn user() -> Result<LocalBox<Sid>> {
    let token = HACCESSTOKEN::GetCurrentProcessToken();
    let TokenInfo::User(user) = token.GetTokenInformation(co::TOKEN_INFORMATION_CLASS::User)?
    else {
        return fail("current user unavailable");
    };
    let sid = user.User.Sid().ok_or("missing current user SID")?;
    Ok(winsafe::ConvertSidToStringSid(sid)?.to_string().parse()?)
}

fn local(path: &Path) -> Result<()> {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return fail("absolute local path required");
    };
    if !matches!(prefix.kind(), Prefix::Disk(_))
        || parts.next() != Some(Component::RootDir)
        || winsafe::GetDriveType(path.ancestors().last().and_then(Path::to_str)) != co::DRIVE::FIXED
    {
        return fail("fixed local drive required");
    }
    for part in parts {
        let Component::Normal(name) = part else {
            return fail("non-local path component");
        };
        let name = name.to_str().ok_or("invalid path component")?;
        let stem = name
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        if name.contains([':', '\0'])
            || name.ends_with(['.', ' '])
            || matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            || (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.chars().count() == 4
                && stem.ends_with(|c: char| c.is_numeric())
        {
            return fail("reserved Windows path");
        }
    }
    Ok(())
}

pub fn check_local_binary(path: &Path) -> Result<()> {
    local(path)?;
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
        || !path.is_file()
    {
        return fail("absolute native executable required");
    }
    Ok(())
}

pub fn check_shell_start(start: &Start) -> Result<()> {
    check_local_binary(Path::new(&start.program))?;
    let cwd = Path::new(&start.cwd);
    local(cwd)?;
    if !cwd.is_dir() || start.args.iter().any(|s| s.contains('\0')) {
        return fail("invalid shell launch");
    }
    Ok(())
}

fn options() -> OpenOptions {
    let mut o = OpenOptions::new();
    o.custom_flags(u32::from(
        co::FILE_FLAG::OPEN_REPARSE_POINT | co::FILE_FLAG::BACKUP_SEMANTICS,
    ));
    o
}

fn keep_name() -> u32 {
    u32::from(co::FILE_SHARE::READ | co::FILE_SHARE::WRITE)
}

fn require_kind(file: &File, directory: bool) -> Result<()> {
    let meta = file.metadata()?;
    if !directory && winapi_util::file::information(file)?.number_of_links() != 1 {
        return fail("linked private record");
    }
    if meta.file_attributes() & u32::from(co::FILE_ATTRIBUTE::REPARSE_POINT) != 0
        || if directory {
            !meta.is_dir()
        } else {
            !meta.is_file()
        }
    {
        return fail("unexpected Runtime object or reparse point");
    }
    Ok(())
}

// No DELETE sharing on directories or ownership locks. A validated handle
// keeps its name stable while the caller opens or publishes a child.
fn directory(path: &Path, new: bool) -> Result<File> {
    let mut rights = Rights::ReadControl | Rights::FileGenericRead;
    if new {
        rights |= Rights::WriteOwner;
    }
    let handle = options()
        .access_mode(rights.bits())
        .share_mode(keep_name())
        .open(path)?;
    require_kind(&handle, true)?;
    Ok(handle)
}

fn private(mut file: File, directory: bool, new: bool) -> Result<File> {
    require_kind(&file, directory)?;
    let sid = user()?;
    let sd = GetSecurityInfo(&file, SE_FILE_OBJECT, Info::Owner | Info::Dacl)?;
    let acl = sd.dacl().ok_or("missing private DACL")?;
    let ace = acl.get_ace(0).ok_or("empty private DACL")?;
    let expected = if directory {
        AceFlags::ObjectInherit | AceFlags::ContainerInherit
    } else {
        AceFlags::empty()
    };
    if acl.len() != 1
        || ace.ace_type() != AceType::ACCESS_ALLOWED_ACE_TYPE
        || ace.mask() != Rights::FileAllAccess
        || ace.sid() != Some(&sid)
        || ace.flags() - AceFlags::Inherited != expected
    {
        return fail("Runtime requires a single full-control ACE for the current user");
    }
    // An elevated token may default the owner to Administrators even when
    // only this user inherits access. Set the owner on NEW objects only.
    if sd.owner() != Some(&sid) {
        if !new {
            return fail("Runtime owner must be the current user");
        }
        SetSecurityInfo(
            &mut file,
            SE_FILE_OBJECT,
            Info::Owner,
            Some(&sid),
            None,
            None,
            None,
        )?;
        return private(file, directory, false);
    }
    Ok(file)
}

pub fn pin_runtime(path: &Path) -> Result<Vec<File>> {
    local(path)?;
    let mut pins = Vec::new();
    let ancestors = path.ancestors().collect::<Vec<_>>();
    if ancestors.len() > 64 {
        return fail("Runtime directory nesting limit exceeded");
    }
    for dir in ancestors.iter().rev().skip(1) {
        pins.push(directory(dir, false)?);
    }
    let root = pins
        .pop()
        .ok_or("drive root cannot be the Runtime directory")?;
    let root = private(root, true, false)?;
    let sd = GetSecurityInfo(&root, SE_FILE_OBJECT, Info::Dacl)?;
    let ace = sd
        .dacl()
        .and_then(|acl| acl.get_ace(0))
        .ok_or("missing root DACL")?;
    if ace.flags().contains(AceFlags::Inherited) {
        return fail("explicit user-only Runtime root required");
    }
    pins.push(root);
    Ok(pins)
}

fn parent(path: &Path) -> Result<File> {
    local(path)?;
    private(
        directory(path.parent().ok_or("missing parent")?, false)?,
        true,
        false,
    )
}

pub fn private_dir(path: &Path) -> Result<()> {
    let _parent = parent(path)?;
    let created = match fs::create_dir(path) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => false,
        Err(e) => return Err(e.into()),
    };
    private(directory(path, created)?, true, created)?;
    Ok(())
}

pub fn check_private_dir(path: &Path) -> Result<()> {
    local(path)?;
    private(directory(path, false)?, true, false)?;
    Ok(())
}

fn create(path: &Path) -> Result<File> {
    let rights = Rights::GenericRead | Rights::GenericWrite | Rights::WriteOwner;
    let file = options()
        // Rust 1.95 requires write even with an explicit Windows access_mask.
        .write(true)
        .access_mode(rights.bits())
        .share_mode(keep_name())
        .create_new(true)
        .open(path)?;
    private(file, false, true)
}

fn writable(path: &Path) -> Result<File> {
    private(
        options()
            .read(true)
            .write(true)
            .share_mode(keep_name())
            .open(path)?,
        false,
        false,
    )
}

pub fn lock(path: &Path) -> Result<File> {
    let _parent = parent(path)?;
    let file = match create(path) {
        Err(e)
            if e.downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::AlreadyExists) =>
        {
            writable(path)?
        }
        other => other?,
    };
    file.try_lock()?;
    Ok(file)
}

pub fn private_lock_held(path: &Path) -> Result<bool> {
    let _parent = parent(path)?;
    let file = match writable(path) {
        Err(e)
            if e.downcast_ref::<io::Error>()
                .is_some_and(|e| e.kind() == io::ErrorKind::NotFound) =>
        {
            return Ok(false);
        }
        other => other?,
    };
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Err(error) => Err(error.into()),
    }
}

pub fn sync_record(path: &Path) -> Result<()> {
    let _parent = parent(path)?;
    writable(path)?.sync_all()?;
    Ok(())
}

pub fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    publish(path, |file| {
        let mut writer = BufWriter::new(file);
        serde_json::to_writer(&mut writer, value)?;
        writer.flush()?;
        Ok(())
    })
}

// Network can share the OS boundary but has no need for Runtime frames or sessions.
pub mod private_records {
    use super::*;
    pub use super::{lock, pin_runtime};

    pub fn open(path: &Path, limit: u64) -> Result<File> {
        let _parent = parent(path)?;
        let file = private(options().read(true).open(path)?, false, false)?;
        if file.metadata()?.len() > limit {
            return fail("oversized private record");
        }
        Ok(file)
    }

    pub fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
        publish(path, |file| Ok(file.write_all(bytes)?))
    }
}

fn publish(path: &Path, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let _parent = parent(path)?;
    let tmp = path.with_extension(format!("{}.new", token()?));
    let mut file = create(&tmp)?;
    let result = (|| -> Result<()> {
        write(&mut file)?;
        file.sync_all()?;
        drop(file);
        // Only replace an existing, validated private regular record.
        match writable(path) {
            Ok(_) => {}
            Err(e)
                if e.downcast_ref::<io::Error>()
                    .is_some_and(|e| e.kind() == io::ErrorKind::NotFound) => {}
            Err(error) => return Err(error),
        }
        fs::rename(&tmp, path)?;
        sync_record(path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn load<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let file = private_records::open(path, MAX_FRAME as u64 * 32)?;
    Ok(serde_json::from_reader(BufReader::new(file))?)
}
