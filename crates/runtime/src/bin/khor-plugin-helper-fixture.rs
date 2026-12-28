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
    let mut input = String::new();
    io::stdin()
        .read_to_string(&mut input)
        .expect("read helper request");
    let request: HelperRequest = serde_json::from_str(&input).expect("valid helper request");
    assert_eq!(request.protocol_version, HELPER_PROTOCOL_VERSION);

    let mut output = request.request;
    match mode.as_str() {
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
