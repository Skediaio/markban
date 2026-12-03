//! The standalone viewer server (Dioxus fullstack): `dx serve`, the Docker image.

#[cfg(not(feature = "server"))]
fn main() {
    dioxus::launch(markban_app::App);
}

/// The server serves the app through a custom router so every request passes the `Host` check
/// and, with `MARKBAN_PASSWORD` set, the password guard. `--healthcheck` probes a running server.
#[cfg(feature = "server")]
fn main() {
    use dioxus::server::axum::middleware::{from_fn, from_fn_with_state};
    use dioxus::server::axum::routing::get;
    use markban_app::{App, auth, server};

    if std::env::args().any(|a| a == "--healthcheck") {
        std::process::exit(i32::from(!server::healthcheck()));
    }
    if let Err(e) = server::start_git() {
        eprintln!("markban: {e}");
        std::process::exit(2);
    }
    let auth = auth::Auth::from_env();
    dioxus::serve(move || {
        let auth = auth.clone();
        async move {
            let mut router = dioxus::server::router(App)
                .route("/healthz", get(|| async { "ok" }))
                .merge(markban_app::board_files::router(None));
            if let Some(auth) = auth {
                router = router.layer(from_fn_with_state(auth, auth::guard));
            }
            Ok(router.layer(from_fn(server::host_guard)))
        }
    });
}
