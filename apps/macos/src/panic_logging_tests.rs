//! panic 日志隔离进程测试：真实 panic hook 和 IMK 回调边界都不能记录 payload。

use std::io::{self, Write};
use std::panic;
use std::process::Command;
use std::sync::{Arc, Mutex};

const SENSITIVE_PAYLOAD: &str = "用户正文-PANIC-SECRET-6f2b756f";
const CHILD_TEST: &str = "panic_logging_tests::hook_and_catch_boundary_redact_sensitive_payload";

#[derive(Clone, Default)]
struct LogBuffer(Arc<Mutex<Vec<u8>>>);

impl LogBuffer {
    fn contents(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

impl Write for LogBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn panic_logging_runs_in_an_isolated_child_process() {
    let output = Command::new(std::env::current_exe().unwrap())
        .arg(CHILD_TEST)
        .arg("--exact")
        .arg("--ignored")
        .arg("--nocapture")
        .arg("--test-threads=1")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "隔离测试失败\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(!stdout.contains(SENSITIVE_PAYLOAD));
    assert!(!stderr.contains(SENSITIVE_PAYLOAD));
}

#[test]
#[ignore = "只由 panic_logging_runs_in_an_isolated_child_process 启动"]
fn hook_and_catch_boundary_redact_sensitive_payload() {
    let buffer = LogBuffer::default();
    let writer = buffer.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();

    tracing::subscriber::with_default(subscriber, || {
        let previous_hook = panic::take_hook();
        panic::set_hook(Box::new(super::panic_hook));

        let direct_panic = panic::catch_unwind(|| panic!("{SENSITIVE_PAYLOAD}"));
        assert!(direct_panic.is_err());
        let boundary_panic =
            crate::imk::catch_panic("handleEvent", || panic!("{SENSITIVE_PAYLOAD}"));
        assert!(boundary_panic.is_none());

        panic::set_hook(previous_hook);
    });

    let logs = buffer.contents();
    assert!(!logs.contains(SENSITIVE_PAYLOAD), "{logs}");
    assert_eq!(logs.matches("panic，正文已省略").count(), 2, "{logs}");
    assert!(logs.contains("panic_logging_tests.rs"), "{logs}");
    assert!(logs.contains("backtrace="), "{logs}");
    assert!(logs.contains("what=\"handleEvent\""), "{logs}");
    assert!(logs.contains("回调里 panic，已拦下"), "{logs}");
}
