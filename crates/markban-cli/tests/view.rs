#![allow(clippy::unwrap_used, clippy::expect_used)]

use assert_cmd::Command;
use std::path::PathBuf;

fn bin() -> Command {
    let mut cmd = Command::cargo_bin("markban").unwrap();
    cmd.env_remove("MARKBAN_BOARD").env_remove("MARKBAN_URL");
    cmd
}

fn board() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/lanes-board")
}

#[test]
fn view_without_a_board_is_one_actionable_line() {
    let dir = tempfile::tempdir().unwrap();
    let out = bin()
        .args(["view", "--no-open"])
        .arg(dir.path())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.starts_with("error: no board.md in '"), "{err}");
    assert_eq!(err.lines().count(), 1);
}

#[cfg(not(feature = "viewer"))]
#[test]
fn view_without_the_viewer_feature_says_so_in_one_line() {
    let out = bin()
        .args(["view", "--no-open", "--port", "0"])
        .arg(board())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.starts_with("error: this build has no viewer"), "{err}");
    assert_eq!(err.lines().count(), 1);
}

/// Needs `MARKBAN_VIEWER_DIST=<crate>/tests/viewer-dist cargo test -p markban-cli --features viewer`.
#[cfg(feature = "viewer")]
mod viewer {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpStream;
    use std::process::{Child, Stdio};

    struct Guard(Child);

    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn fetch(port: u16, path: &str, host: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(stream, "GET {path} HTTP/1.0\r\nHost: {host}\r\n\r\n").unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let status = answer.split_whitespace().nth(1).unwrap().parse().unwrap();
        (status, answer)
    }

    #[test]
    fn view_serves_the_board_and_the_embedded_bundle_on_loopback() {
        let cache = tempfile::tempdir().unwrap();
        let mut command = std::process::Command::new(assert_cmd::cargo::cargo_bin("markban"));
        let child = command
            .args(["view", "--no-open", "--port", "0"])
            .arg(board())
            .env("XDG_CACHE_HOME", cache.path())
            .env("LOCALAPPDATA", cache.path())
            .env("HOME", cache.path())
            .env_remove("MARKBAN_ALLOWED_HOSTS")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut guard = Guard(child);
        let stdout = guard.0.stdout.take().unwrap();
        let mut line = String::new();
        BufReader::new(stdout).read_line(&mut line).unwrap();
        let url = line
            .trim()
            .strip_prefix("markban view: http://127.0.0.1:")
            .and_then(|rest| rest.strip_suffix("/ (Ctrl+C to stop)"))
            .unwrap_or_else(|| panic!("unexpected first line: {line:?}"));
        let port: u16 = url.parse().unwrap();

        let (status, body) = fetch(port, "/healthz", "127.0.0.1");
        assert_eq!(status, 200);
        assert!(body.ends_with("ok"));
        for host in ["127.0.0.1", "localhost"] {
            assert_eq!(fetch(port, "/", host).0, 200, "host {host}");
        }
        let (status, js) = fetch(port, "/assets/app-dxh0123456789.js", "localhost");
        assert_eq!(status, 200);
        assert!(js.contains("fixture"));
        assert_eq!(fetch(port, "/", "evil.example").0, 403);
    }

    #[test]
    fn a_busy_port_is_one_actionable_line() {
        let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        let out = std::process::Command::new(assert_cmd::cargo::cargo_bin("markban"))
            .args(["view", "--no-open", "--port", &port.to_string()])
            .arg(board())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains(&format!("port {port} is in use")), "{err}");
        assert_eq!(err.lines().count(), 1);
    }
}
