//! The viewer as a local, loopback-only server: what `markban view` runs.
//!
//! No password, no git mode. The caller binds the listener (so it can report a busy port) and
//! points `DIOXUS_PUBLIC_PATH` at the directory with the web bundle (the dx `public/` output):
//! Dioxus 0.7 serves its assets and reads `index.html` from there and offers no way to give
//! them from memory. `dx` also patches the hashed asset paths into the binary it bundles, which a
//! plain cargo build lacks, so those are found in the directory too ([`bundled_url`]).

use crate::{App, server};
use dioxus::server::axum::Router;
use dioxus::server::axum::middleware::from_fn;
use dioxus::server::axum::routing::get;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The viewer's router for the board in `board`: the app, `/healthz`, and the local `Host` check.
pub fn router(board: PathBuf) -> Router {
    server::use_board(board);
    dioxus::server::router(App)
        .route("/healthz", get(|| async { "ok" }))
        .merge(crate::board_files::router(None))
        .layer(from_fn(server::local_host_guard))
}

/// Serves the board in `board` on `listener` until the process ends.
///
/// # Errors
/// A message when the runtime cannot start or the server stops with an error.
pub fn serve(board: PathBuf, listener: TcpListener) -> Result<(), String> {
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("cannot use the listener: {e}"))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("cannot start the runtime: {e}"))?;
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::from_std(listener)
            .map_err(|e| format!("cannot use the listener: {e}"))?;
        dioxus::server::axum::serve(listener, router(board))
            .await
            .map_err(|e| format!("the viewer stopped: {e}"))
    })
}

/// The file names in `<public>/assets`, read once; empty without `DIOXUS_PUBLIC_PATH`.
fn bundled_files() -> &'static [String] {
    static FILES: OnceLock<Vec<String>> = OnceLock::new();
    FILES.get_or_init(|| {
        let Some(public) = std::env::var_os("DIOXUS_PUBLIC_PATH") else {
            return Vec::new();
        };
        let Ok(entries) = std::fs::read_dir(Path::new(&public).join("assets")) else {
            return Vec::new();
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect();
        names.sort();
        names
    })
}

/// The URL of the bundled copy of the asset `name` (`main.css`): `/assets/main-dxh<hash>.css`.
/// `None` when there is no such file, which is the case outside `markban view`.
#[must_use]
pub fn bundled_url(name: &str) -> Option<String> {
    find_bundled(bundled_files(), name)
}

fn find_bundled(files: &[String], name: &str) -> Option<String> {
    let path = Path::new(name);
    let prefix = format!("{}-dxh", path.file_stem()?.to_str()?);
    let suffix = format!(".{}", path.extension()?.to_str()?);
    files
        .iter()
        .find(|f| f.starts_with(&prefix) && f.ends_with(&suffix))
        .map(|f| format!("/assets/{f}"))
}

#[cfg(test)]
mod tests {
    use super::find_bundled;

    #[test]
    fn finds_the_hashed_file_of_an_asset() {
        let files: Vec<String> = [
            "main-dxh0123.css",
            "markban-app-dxh9.js",
            "theme-dxhab.js",
            "seen-dxhcd.js",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            find_bundled(&files, "main.css").as_deref(),
            Some("/assets/main-dxh0123.css")
        );
        assert_eq!(
            find_bundled(&files, "theme.js").as_deref(),
            Some("/assets/theme-dxhab.js")
        );
        assert_eq!(find_bundled(&files, "main.js"), None);
        assert_eq!(find_bundled(&files, "overlay.js"), None);
        assert_eq!(find_bundled(&[], "main.css"), None);
    }
}
