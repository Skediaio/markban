//! `markban view`: the read-only viewer of `markban-app` on a loopback port.
//!
//! The web bundle is compiled into the binary (feature `viewer`, from `MARKBAN_VIEWER_DIST`).
//! Dioxus can only serve its assets from a directory, so the first run unpacks the bundle into
//! the user's cache directory, named by version and content, and the process restarts itself
//! (same PID on Unix) with `DIOXUS_PUBLIC_PATH` pointing there: setting an environment variable
//! in-process needs `unsafe`, which this workspace forbids.

use std::path::Path;

/// The first line of the error for a board directory without a `board.md`.
fn require_board(dir: &Path) -> Result<(), String> {
    if dir.join("board.md").is_file() {
        Ok(())
    } else {
        Err(format!(
            "no board.md in '{}'; pass the board directory or run `markban init`",
            dir.display()
        ))
    }
}

#[cfg(any(test, feature = "viewer"))]
/// The line `markban view` prints once it listens.
fn banner(port: u16) -> String {
    format!("markban view: http://127.0.0.1:{port}/ (Ctrl+C to stop)")
}

#[cfg(not(feature = "viewer"))]
pub fn run(board: &Path, _port: u16, _open: bool) -> Result<std::process::ExitCode, String> {
    require_board(board)?;
    Err(
        "this build has no viewer; install a release build (https://github.com/Skediaio/markban/releases)"
            .to_string(),
    )
}

#[cfg(feature = "viewer")]
pub use embedded::run;

#[cfg(feature = "viewer")]
mod embedded {
    use super::{banner, require_board};
    use include_dir::{Dir, DirEntry, include_dir};
    use std::hash::{Hash, Hasher};
    use std::io::ErrorKind;
    use std::net::{Ipv4Addr, SocketAddr, TcpListener};
    use std::path::{Path, PathBuf};
    use std::process::{Command, ExitCode, Stdio};

    static DIST: Dir<'static> = include_dir!("$MARKBAN_VIEWER_DIST");

    /// Set on the restarted process: the bundle is already unpacked and announced.
    const RESTARTED: &str = "MARKBAN_VIEW_RESTARTED";

    pub fn run(board: &Path, port: u16, open: bool) -> Result<ExitCode, String> {
        require_board(board)?;
        if std::env::var_os(RESTARTED).is_none() {
            return restart(&unpack()?);
        }
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).map_err(
            |e| match e.kind() {
                ErrorKind::AddrInUse => {
                    format!("port {port} is in use; pick another with --port <PORT>")
                }
                _ => format!("cannot listen on 127.0.0.1:{port}: {e}"),
            },
        )?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        println!("{}", banner(port));
        if open {
            open_browser(&format!("http://127.0.0.1:{port}/"));
        }
        markban_app::local::serve(board.to_path_buf(), listener)?;
        Ok(ExitCode::SUCCESS)
    }

    /// Runs this program again with the bundle's directory set.
    fn restart(public: &Path) -> Result<ExitCode, String> {
        let exe = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
        let mut command = Command::new(exe);
        command
            .args(std::env::args_os().skip(1))
            .env("DIOXUS_PUBLIC_PATH", public)
            .env(RESTARTED, "1");
        replace_process(&mut command)
    }

    /// On Unix the new program takes over this process (same PID); it returns only on failure.
    #[cfg(unix)]
    fn replace_process(command: &mut Command) -> Result<ExitCode, String> {
        use std::os::unix::process::CommandExt;
        Err(format!("cannot start the viewer: {}", command.exec()))
    }

    /// Elsewhere the new program runs as a child and its exit code is passed on.
    #[cfg(not(unix))]
    fn replace_process(command: &mut Command) -> Result<ExitCode, String> {
        let status = command
            .status()
            .map_err(|e| format!("cannot start the viewer: {e}"))?;
        Ok(status
            .code()
            .and_then(|c| u8::try_from(c).ok())
            .map_or(ExitCode::FAILURE, ExitCode::from))
    }

    /// Unpacks the bundle once per version and content; returns its directory.
    fn unpack() -> Result<PathBuf, String> {
        let root = dirs::cache_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("markban")
            .join("viewer");
        let public = root.join(format!("{}-{:016x}", env!("CARGO_PKG_VERSION"), digest()));
        if public.join("index.html").is_file() {
            return Ok(public);
        }
        let fail =
            |e: std::io::Error| format!("cannot unpack the viewer into {}: {e}", root.display());
        let staging = root.join(format!(".unpack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging).map_err(fail)?;
        let done = DIST
            .extract(&staging)
            .and_then(|()| std::fs::rename(&staging, &public));
        if let Err(e) = done {
            let _ = std::fs::remove_dir_all(&staging);
            // A concurrent run may have unpacked the same bundle first.
            return if public.join("index.html").is_file() {
                Ok(public)
            } else {
                Err(fail(e))
            };
        }
        Ok(public)
    }

    /// A hash over every file's path and bytes, naming the unpack directory.
    fn digest() -> u64 {
        fn walk(dir: &Dir<'_>, hasher: &mut impl Hasher) {
            for entry in dir.entries() {
                match entry {
                    DirEntry::Dir(d) => walk(d, hasher),
                    DirEntry::File(f) => {
                        f.path().hash(hasher);
                        f.contents().hash(hasher);
                    }
                }
            }
        }
        let mut hasher = std::hash::DefaultHasher::new();
        walk(&DIST, &mut hasher);
        hasher.finish()
    }

    /// Asks the system to open `url`; a failure is not an error (the URL is printed anyway).
    fn open_browser(url: &str) {
        #[cfg(target_os = "windows")]
        let mut command = {
            let mut c = Command::new("cmd");
            c.args(["/C", "start", ""]);
            c
        };
        #[cfg(target_os = "macos")]
        let mut command = Command::new("open");
        #[cfg(all(unix, not(target_os = "macos")))]
        let mut command = Command::new("xdg-open");
        let _ = command
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn banner_is_one_line_with_the_url() {
        assert_eq!(
            banner(8095),
            "markban view: http://127.0.0.1:8095/ (Ctrl+C to stop)"
        );
    }

    #[test]
    fn a_directory_without_board_md_is_refused_in_one_line() {
        let dir = tempfile::tempdir().unwrap();
        let error = require_board(dir.path()).unwrap_err();
        assert!(error.starts_with("no board.md in '"), "{error}");
        assert!(!error.contains('\n'));
    }

    #[test]
    fn a_directory_with_board_md_is_accepted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("board.md"), "# b\n").unwrap();
        assert!(require_board(dir.path()).is_ok());
    }
}
