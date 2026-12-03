#![allow(clippy::unwrap_used, clippy::expect_used)]

use dioxus::server::axum::body::Body;
use dioxus::server::axum::http::{Request, StatusCode};
use std::path::PathBuf;
use tower::ServiceExt;

fn get(uri: &str, host: &str) -> Request<Body> {
    Request::builder()
        .uri(uri)
        .header("host", host)
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn local_router_serves_the_board_to_loopback_hosts_only() {
    // Dioxus lists `public/` next to the executable when it builds the router and panics without
    // it; the test cannot set DIOXUS_PUBLIC_PATH (no `unsafe`), so it makes an empty one.
    let exe = std::env::current_exe().unwrap();
    std::fs::create_dir_all(exe.parent().unwrap().join("public")).unwrap();
    let board = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/lanes-board");
    let router = markban_app::local::router(board);

    let health = router
        .clone()
        .oneshot(get("/healthz", "127.0.0.1:8095"))
        .await
        .unwrap();
    assert_eq!(health.status(), StatusCode::OK);

    for host in ["127.0.0.1:8095", "localhost:8095"] {
        let page = router.clone().oneshot(get("/", host)).await.unwrap();
        assert_eq!(page.status(), StatusCode::OK, "host {host}");
    }

    // The board-file route is mounted: a missing image and a non-image are 404, not the app page.
    for uri in ["/board-files/assets/missing.png", "/board-files/board.md"] {
        let res = router
            .clone()
            .oneshot(get(uri, "127.0.0.1:8095"))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{uri}");
    }

    let foreign = router.oneshot(get("/", "evil.example")).await.unwrap();
    assert_eq!(foreign.status(), StatusCode::FORBIDDEN);
}
