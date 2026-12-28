//! Private fixture used by the runtime helper-boundary tests.

use khor_runtime::helper::{HELPER_PROTOCOL_VERSION, HelperRequest, HelperResponse};
use std::{
    env,
    io::{self, Read},
    thread,
    time::Duration,
};

fn main() {
    let mode = env::args().nth(1).unwrap_or_else(|| "echo".to_owned());
    #[cfg(all(target_os = "linux", feature = "linux-sandbox"))]
    if mode == "child" {
        return;
    }
    let mut input = String::new();
    io::stdin()
        .read_to_string(&mut input)
        .expect("read helper request");
    let request: HelperRequest = serde_json::from_str(&input).expect("valid helper request");
    assert_eq!(request.protocol_version, HELPER_PROTOCOL_VERSION);

    let mut output = request.request;
    match mode.as_str() {
        #[cfg(all(target_os = "linux", feature = "linux-sandbox"))]
        "isolation" => {
            let secret = output["secret"].as_str().unwrap();
            let port = u16::try_from(output["port"].as_u64().unwrap()).unwrap();
            let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
            let program = if env::current_dir().unwrap() == std::path::Path::new("/") {
                std::path::PathBuf::from("/helper")
            } else {
                env::current_exe().unwrap()
            };
            let fork = std::process::Command::new(program).arg("child").status();
            let mut memory = Vec::<u8>::new();
            output = serde_json::json!({
                "cwd": env::current_dir().unwrap(),
                "secret_hidden": std::fs::File::open(secret).is_err(),
                "package_hidden": !std::path::Path::new("manifest.json").exists(),
                "proc_hidden": !std::path::Path::new("/proc/self/status").exists(),
                "read_only": std::fs::File::create_new("fixture-write").is_err(),
                "host_loopback_hidden": std::net::TcpStream::connect_timeout(&address, Duration::from_millis(200)).is_err(),
                "spawned": fork.as_ref().is_ok_and(|status| status.success()),
                "fork_limited": fork.is_err_and(|e| matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::PermissionDenied)),
                "allocation_limited": memory.try_reserve_exact(32 * 1024 * 1024).is_err(),
            });
        }
        "context" => {
            output = serde_json::json!({
                "arguments": env::args().skip(2).collect::<Vec<_>>(),
                "cwd": env::current_dir().expect("fixture working directory"),
                "package": request.package_id,
                "inherited_sentinel": env::var_os("KHOR_HELPER_TEST_PARENT_SENTINEL").is_some(),
            });
        }
        "barrier" => {
            std::fs::write("entered", b"ready").unwrap();
            for _ in 0..500 {
                if std::path::Path::new("release").is_file() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        "sleep" => thread::sleep(Duration::from_secs(5)),
        "memory" => {
            let mut memory = vec![0_u8; 128 * 1024 * 1024];
            for byte in memory.iter_mut().step_by(4096) {
                *byte = 1;
            }
            thread::sleep(Duration::from_secs(5));
            std::hint::black_box(memory);
        }
        "spam" => {
            let bytes = vec![b'x'; 2 * 1024 * 1024];
            print!("{}", String::from_utf8(bytes).expect("fixture bytes"));
            return;
        }
        "reject" => {
            println!(
                "{}",
                serde_json::to_string(&HelperResponse {
                    protocol_version: HELPER_PROTOCOL_VERSION,
                    ok: false,
                    output: None,
                    error: Some("helper rejected request".into()),
                })
                .expect("serialize response")
            );
            return;
        }
        _ => {}
    }

    println!(
        "{}",
        serde_json::to_string(&HelperResponse {
            protocol_version: HELPER_PROTOCOL_VERSION,
            ok: true,
            output: Some(output),
            error: None,
        })
        .expect("serialize response")
    );
}
