//! Serves the image files that live inside the board directory, so a card or doc can embed an
//! image by a path relative to its own file (`![x](../assets/x.png)`). Nothing else of the board
//! directory is served.

use dioxus::server::axum::Router;
use dioxus::server::axum::extract::{Path, State};
use dioxus::server::axum::http::{HeaderValue, StatusCode, header};
use dioxus::server::axum::response::{IntoResponse, Response};
use dioxus::server::axum::routing::get;
use std::path::PathBuf;

/// URL prefix of the route; `render` rewrites image sources to `/board-files/<path in board>`.
pub const PREFIX: &str = "/board-files";

/// The largest image served (10 MiB).
const MAX_BYTES: u64 = 10 * 1024 * 1024;

/// The route `GET /board-files/{*path}`. `root` is the board directory; `None` uses the
/// viewer's own board (`MARKBAN_BOARD` or the git clone), found on the first request.
pub fn router(root: Option<PathBuf>) -> Router {
    Router::new()
        .route("/board-files/{*path}", get(handler))
        .with_state(root)
}

async fn handler(State(root): State<Option<PathBuf>>, Path(rel): Path<String>) -> Response {
    let root = match root {
        Some(root) => root,
        None => match crate::server::state() {
            Ok(state) => state.dir().to_path_buf(),
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        },
    };
    tokio::task::spawn_blocking(move || serve(&root, &rel))
        .await
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// The content type of an image extension (any case), `None` for everything else.
fn image_type(name: &str) -> Option<&'static str> {
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

/// The image at `rel` (a path inside `root`) as a response; 404 for anything that is not an
/// image file inside the board directory, 413 over the size cap. The reason is never told.
fn serve(root: &std::path::Path, rel: &str) -> Response {
    use std::path::Component;
    let rel_path = std::path::Path::new(rel);
    // Normal components only: no `..`, no root, no drive prefix. Dot files and folders (`.git`)
    // are not served. A backslash or NUL never names a board file.
    let clean = !rel.is_empty()
        && !rel.contains(['\\', '\0'])
        && rel_path.components().all(|c| match c {
            Component::Normal(part) => !part.to_string_lossy().starts_with('.'),
            _ => false,
        });
    let Some(content_type) = image_type(rel).filter(|_| clean) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Canonicalising resolves symlinks, so one that leaves the board is caught here.
    let (Ok(root), Ok(file)) = (root.canonicalize(), root.join(rel_path).canonicalize()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !file.starts_with(&root) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(meta) = std::fs::metadata(&file) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !meta.is_file() {
        return StatusCode::NOT_FOUND.into_response();
    }
    if meta.len() > MAX_BYTES {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }
    let Ok(bytes) = std::fs::read(&file) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(content_type)),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
            // An SVG opened directly (not as an <img>) must not run script: no script, no
            // network, no framing context.
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox"),
            ),
            // `private`: behind a login, so no shared cache keeps it.
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, max-age=300"),
            ),
        ],
        bytes,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::server::axum::body::Body;
    use dioxus::server::axum::http::Request;
    use tower::ServiceExt;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake";

    fn board() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("assets/ai-1")).expect("mkdir");
        std::fs::write(dir.path().join("assets/ai-1/p.png"), PNG).expect("png");
        std::fs::write(dir.path().join("assets/ai-1/v.SVG"), "<svg/>").expect("svg");
        std::fs::write(dir.path().join("board.md"), "# secret board\n").expect("board");
        std::fs::write(dir.path().join("assets/notes.txt"), "text").expect("txt");
        dir
    }

    async fn get_path(root: &std::path::Path, uri: &str) -> Response {
        router(Some(root.to_path_buf()))
            .oneshot(
                Request::builder()
                    .uri(uri)
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("infallible")
    }

    #[tokio::test]
    async fn serves_an_image_with_type_and_safety_headers() {
        let dir = board();
        let res = get_path(dir.path(), "/board-files/assets/ai-1/p.png").await;
        assert_eq!(res.status(), StatusCode::OK);
        let h = res.headers();
        assert_eq!(h[header::CONTENT_TYPE], "image/png");
        assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        assert!(
            h[header::CACHE_CONTROL]
                .to_str()
                .expect("str")
                .contains("max-age")
        );
        let body = dioxus::server::axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .expect("body");
        assert_eq!(body.as_ref(), PNG);
        let svg = get_path(dir.path(), "/board-files/assets/ai-1/v.SVG").await;
        assert_eq!(svg.status(), StatusCode::OK);
        assert_eq!(svg.headers()[header::CONTENT_TYPE], "image/svg+xml");
        assert!(
            svg.headers()[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .expect("str")
                .contains("default-src 'none'")
        );
    }

    #[tokio::test]
    async fn refuses_path_traversal_in_every_encoding() {
        let dir = board();
        let outer = tempfile::tempdir().expect("tempdir");
        std::fs::write(outer.path().join("leak.png"), PNG).expect("leak");
        let root = dir.path().join("assets");
        std::fs::write(dir.path().join("top.png"), PNG).expect("top");
        for uri in [
            "/board-files/../top.png",
            "/board-files/%2e%2e/top.png",
            "/board-files/%2E%2E%2Ftop.png",
            "/board-files/ai-1/../../top.png",
            "/board-files/ai-1/..%5C..%5Ctop.png",
            "/board-files//top.png",
            "/board-files/%2Fetc/passwd.png",
        ] {
            let res = get_path(&root, uri).await;
            assert_ne!(res.status(), StatusCode::OK, "{uri}");
        }
        // Direct calls with the decoded forms a router could hand over.
        for rel in [
            "../top.png",
            "/top.png",
            "ai-1/../../top.png",
            "ai-1\\..\\p.png",
        ] {
            assert_eq!(serve(&root, rel).status(), StatusCode::NOT_FOUND, "{rel}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn refuses_a_symlink_that_leaves_the_board() {
        let dir = board();
        let outer = tempfile::tempdir().expect("tempdir");
        std::fs::write(outer.path().join("leak.png"), PNG).expect("leak");
        std::os::unix::fs::symlink(
            outer.path().join("leak.png"),
            dir.path().join("assets/l.png"),
        )
        .expect("file link");
        std::os::unix::fs::symlink(outer.path(), dir.path().join("assets/out")).expect("dir link");
        for uri in [
            "/board-files/assets/l.png",
            "/board-files/assets/out/leak.png",
        ] {
            let res = get_path(dir.path(), uri).await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "{uri}");
        }
    }

    #[tokio::test]
    async fn refuses_files_that_are_not_images() {
        let dir = board();
        for uri in [
            "/board-files/board.md",
            "/board-files/assets/notes.txt",
            "/board-files/assets/ai-1",
            "/board-files/assets/ai-1/missing.png",
            "/board-files/assets/ai-1/p.png.md",
        ] {
            let res = get_path(dir.path(), uri).await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND, "{uri}");
        }
    }

    #[test]
    fn refuses_dot_paths_and_oversized_images() {
        let dir = board();
        std::fs::create_dir_all(dir.path().join(".git")).expect("mkdir");
        std::fs::write(dir.path().join(".git/x.png"), PNG).expect("png");
        assert_eq!(
            serve(dir.path(), ".git/x.png").status(),
            StatusCode::NOT_FOUND
        );
        let big = dir.path().join("assets/big.png");
        let file = std::fs::File::create(&big).expect("create");
        file.set_len(MAX_BYTES + 1).expect("len");
        assert_eq!(
            serve(dir.path(), "assets/big.png").status(),
            StatusCode::PAYLOAD_TOO_LARGE
        );
    }
}
