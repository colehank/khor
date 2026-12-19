//! Versioned local transport. Credentials never appear in diagnostic formatting.
#![cfg(unix)]
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader, BufWriter, Read, Write},
    net::{SocketAddr, TcpStream},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::Path,
    time::Duration,
};

pub const VERSION: u32 = 1;
pub const WINDOW: usize = 1024 * 1024;
pub const CHUNK: usize = 16384;
pub const MAX_FRAME: usize = 256 * 1024;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub fn fail<T>(message: &str) -> Result<T> {
    Err(io::Error::other(message).into())
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Endpoint {
    pub version: u32,
    pub port: u16,
    pub cookie: String,
    pub generation: String,
    pub pid: u32,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Session {
    pub id: String,
    pub generation: String,
    pub host_pid: u32,
    pub shell_pid: u32,
    pub endpoint: Endpoint,
}
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Start {
    pub request: String,
    pub cwd: String,
    pub program: String,
    pub args: Vec<String>,
}
#[derive(Serialize, Deserialize, Clone)]
pub enum Op {
    Ping,
    Stop,
    Create(Start),
    History {
        session: String,
    },
    Read {
        session: String,
        generation: String,
        cursor: u64,
    },
    Input {
        session: String,
        generation: String,
        request: String,
        bytes: Vec<u8>,
    },
    Receipt {
        session: String,
        generation: String,
        request: String,
    },
    End {
        session: String,
        generation: String,
    },
}
impl Op {
    pub fn target(&self) -> Option<(&str, Option<&str>)> {
        match self {
            Self::History { session } => Some((session, None)),
            Self::Read {
                session,
                generation,
                ..
            }
            | Self::Input {
                session,
                generation,
                ..
            }
            | Self::Receipt {
                session,
                generation,
                ..
            }
            | Self::End {
                session,
                generation,
            } => Some((session, Some(generation))),
            _ => None,
        }
    }
}
#[derive(Serialize, Deserialize)]
pub struct Request {
    pub version: u32,
    pub cookie: String,
    pub op: Op,
}
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Reply {
    pub ok: bool,
    pub value: serde_json::Value,
}
impl Reply {
    pub fn yes(value: impl Serialize) -> Self {
        Self {
            ok: true,
            value: serde_json::to_value(value).expect("serializable reply"),
        }
    }
    pub fn no(message: impl ToString) -> Self {
        Self {
            ok: false,
            value: serde_json::Value::String(message.to_string()),
        }
    }
}
#[derive(Serialize, Deserialize, Clone)]
pub struct InputReceipt {
    pub generation: String,
    pub digest: String,
    pub state: String,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Output {
    pub start: u64,
    pub next: u64,
    pub gap: bool,
    pub bytes: Vec<u8>,
    pub exited: bool,
    /// Live Host capacity for a Read at u64::MAX. Missing on older Hosts or
    /// ordinary output; never a reservation or permission to replay Input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_ready: Option<bool>,
}

pub fn token() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}
pub fn private_dir(path: &Path) -> Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    let m = fs::symlink_metadata(path)?;
    if !m.is_dir() || m.uid() != rustix::process::geteuid().as_raw() || m.mode() & 0o077 != 0 {
        return fail("data directory must be owned by current user and mode 0700");
    }
    Ok(())
}
pub fn lock(path: &Path) -> Result<File> {
    if path
        .symlink_metadata()
        .is_ok_and(|m| m.file_type().is_symlink())
    {
        return fail("symlink lock rejected");
    }
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)?;
    let m = f.metadata()?;
    if m.uid() != rustix::process::geteuid().as_raw() || m.mode() & 0o077 != 0 {
        return fail("unsafe lock ownership or permissions");
    }
    f.try_lock()?;
    Ok(f)
}
pub fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let tmp = path.with_extension(format!("{}.new", token()?));
    let result = (|| -> Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        {
            let mut writer = BufWriter::new(&mut f);
            serde_json::to_writer(&mut writer, value)?;
            writer.flush()?;
        }
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        File::open(
            path.parent()
                .ok_or_else(|| io::Error::other("missing parent"))?,
        )?
        .sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
pub fn load<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let m = fs::symlink_metadata(path)?;
    if !m.is_file()
        || m.uid() != rustix::process::geteuid().as_raw()
        || m.mode() & 0o077 != 0
        || m.len() > MAX_FRAME as u64 * 32
    {
        return fail("unsafe or oversized record");
    }
    Ok(serde_json::from_reader(BufReader::new(File::open(path)?))?)
}
pub fn send(stream: &mut TcpStream, value: &impl Serialize) -> Result<()> {
    stream.set_nodelay(true)?;
    let data = serde_json::to_vec(value)?;
    if data.len() > MAX_FRAME {
        return fail("frame too large");
    }
    stream.write_all(&(data.len() as u32).to_be_bytes())?;
    stream.write_all(&data)?;
    Ok(())
}
pub fn receive<T: DeserializeOwned>(stream: &mut TcpStream) -> Result<T> {
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut len = [0; 4];
    stream.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_FRAME {
        return fail("frame too large");
    }
    let mut data = vec![0; len];
    stream.read_exact(&mut data)?;
    Ok(serde_json::from_slice(&data)?)
}
pub fn call(endpoint: &Endpoint, op: Op) -> Result<Reply> {
    if endpoint.version != VERSION {
        return fail("incompatible endpoint; original process retained");
    }
    let mut stream = TcpStream::connect_timeout(
        &SocketAddr::from(([127, 0, 0, 1], endpoint.port)),
        Duration::from_secs(2),
    )?;
    send(
        &mut stream,
        &Request {
            version: VERSION,
            cookie: endpoint.cookie.clone(),
            op,
        },
    )?;
    receive(&mut stream)
}
pub fn authorize(request: &Request, endpoint: &Endpoint) -> Result<()> {
    if request.cookie != endpoint.cookie {
        return fail("access denied");
    }
    if request.version != VERSION {
        return fail("incompatible protocol; original process retained");
    }
    Ok(())
}

pub fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

impl Session {
    pub fn public(&self) -> serde_json::Value {
        serde_json::json!({"id":self.id,"generation":self.generation,"host_pid":self.host_pid,"shell_pid":self.shell_pid,"protocol":self.endpoint.version})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_output_omits_optional_live_capacity() {
        let legacy = serde_json::json!({"start":0,"next":0,"gap":false,"bytes":[],"exited":false});
        let output: Output = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(output.input_ready, None);
        assert_eq!(serde_json::to_value(&output).unwrap(), legacy);
        let mut live = output;
        live.input_ready = Some(false);
        let encoded = serde_json::to_value(live).unwrap();
        assert_eq!(
            serde_json::from_value::<Output>(encoded)
                .unwrap()
                .input_ready,
            Some(false)
        );
    }
}
