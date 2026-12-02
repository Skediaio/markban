//! Read-only viewer for a markban board (Dioxus fullstack).
//!
//! The server reads the board directory named by `MARKBAN_BOARD` and never writes to it.

mod api;
#[cfg(feature = "server")]
mod auth;
mod doc_tree;
#[cfg(feature = "server")]
mod git;
#[cfg(feature = "server")]
mod history;
#[cfg(feature = "server")]
mod server;

use api::{
    HistoryChange, HistoryCommit, HistoryWhat, Revs, auth_enabled, get_card, get_card_history,
    get_doc, get_history, history_available, search, slug, wait_for_change,
};
use dioxus::prelude::*;
use markban_core::links::RefKind;
use markban_core::search::SearchResults;
use markban_core::view::{BoardView, CardSummary, DocSummary};
use std::collections::BTreeSet;

const STYLE: Asset = asset!("/assets/main.css");
const THEME: Asset = asset!("/assets/theme.js");
const DRAG_SCROLL: Asset = asset!("/assets/drag-scroll.js");
const SEEN: Asset = asset!("/assets/seen.js");
const OVERLAY: Asset = asset!("/assets/overlay.js");

#[cfg(not(feature = "server"))]
fn main() {
    dioxus::launch(App);
}

/// The server serves the app through a custom router so every request passes the `Host` check
/// and, with `MARKBAN_PASSWORD` set, the password guard. `--healthcheck` probes a running server.
#[cfg(feature = "server")]
fn main() {
    use dioxus::server::axum::middleware::{from_fn, from_fn_with_state};
    use dioxus::server::axum::routing::get;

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
            let mut router = dioxus::server::router(App).route("/healthz", get(|| async { "ok" }));
            if let Some(auth) = auth {
                router = router.layer(from_fn_with_state(auth, auth::guard));
            }
            Ok(router.layer(from_fn(server::host_guard)))
        }
    });
}

#[cfg(target_arch = "wasm32")]
async fn sleep_ms(ms: u32) {
    gloo_timers::future::TimeoutFuture::new(ms).await;
}

// Only the browser runs the refresh loop, so there is nothing to wait for elsewhere.
#[cfg(not(target_arch = "wasm32"))]
async fn sleep_ms(_ms: u32) {}

/// Which page the viewer shows. `Docs(None)` is the docs list (the first doc on a wide screen).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Page {
    Board,
    Docs(Option<String>),
}

/// Viewer navigation shared through the context: the page, the heading a doc should scroll to
/// (`Some("")` scrolls to the top), and the open card dialog.
#[derive(Clone, Copy)]
struct Nav {
    page: Signal<Page>,
    frag: Signal<Option<String>>,
    selected: Signal<Option<String>>,
}

impl Nav {
    /// Shows doc `id` (at the heading with anchor `frag`) and closes the card dialog.
    fn open_doc(mut self, id: String, frag: Option<String>) {
        self.page.set(Page::Docs(Some(id)));
        self.frag.set(Some(frag.unwrap_or_default()));
        self.selected.set(None);
    }
}

/// The page, and the card to open, for a URL hash reported by `NAV_JS` as `[kind, value]`.
/// Only `#card=<id>` opens a card, on the board.
fn hash_target(kind: &str, value: String) -> (Page, Option<String>) {
    match kind {
        "doc" if !value.is_empty() => (Page::Docs(Some(value)), None),
        "doc" | "docs" => (Page::Docs(None), None),
        "card" if !value.is_empty() => (Page::Board, Some(value)),
        _ => (Page::Board, None),
    }
}

/// Browser side of the navigation, one long-lived script: reports the URL hash at the start and
/// on every change, and turns a click on a link the server rewrote (`data-mb`: a card chip, a
/// doc link, a `#fragment` link) into a message. Messages are `[kind, a, b]`.
const NAV_JS: &str = r##"
const post = (kind, a, b) => dioxus.send([kind, a || "", b || ""]);
const hash = () => {
  const m = /^#doc=(.*)$/.exec(location.hash);
  if (m) {
    try { return post("hash", "doc", decodeURIComponent(m[1])); } catch (_) {}
  }
  const c = /^#card=(.*)$/.exec(location.hash);
  if (c) {
    try { return post("hash", "card", decodeURIComponent(c[1])); } catch (_) {}
  }
  post("hash", location.hash === "#docs" ? "docs" : "", "");
};
hash();
addEventListener("hashchange", hash);
document.addEventListener("click", (e) => {
  const a = e.target instanceof Element ? e.target.closest("a[data-mb]") : null;
  if (!a || e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey) return;
  e.preventDefault();
  post(a.dataset.mb, a.dataset.id, a.dataset.frag);
});
"##;

/// Mirrors the page into the URL hash (`#doc=<id>`, `#docs`, none for the board) without adding
/// history entries. Receives `[mode, id]`.
const HASH_JS: &str = r##"
const [mode, id] = await dioxus.recv();
const hash = mode === "doc" ? "#doc=" + encodeURIComponent(id) : mode === "docs" ? "#docs" : "";
history.replaceState(null, "", location.pathname + location.search + hash);
"##;

/// Sends the ids of the docs the viewer unfolded last time (kept in `localStorage`, per browser
/// and board path, never written to the board); an empty list without or with blocked storage.
const DOCS_OPEN_LOAD_JS: &str = r##"
try {
  const v = JSON.parse(localStorage.getItem("markban-docs-open:" + location.pathname));
  dioxus.send(Array.isArray(v) ? v.filter((x) => typeof x === "string") : []);
} catch (_) {
  dioxus.send([]);
}
"##;

/// Remembers the unfolded docs. Receives the list of doc ids; without storage it does nothing.
const DOCS_OPEN_SAVE_JS: &str = r##"
const v = await dioxus.recv();
try { localStorage.setItem("markban-docs-open:" + location.pathname, JSON.stringify(v)); } catch (_) {}
"##;

/// Scrolls to the heading `h-<fragment>` of the open doc (to the top without a fragment).
/// Receives the fragment.
const SCROLL_JS: &str = r##"
const frag = await dioxus.recv();
requestAnimationFrame(() => {
  const el = frag ? document.getElementById("h-" + frag) : null;
  if (el) el.scrollIntoView({ block: "start" });
  else window.scrollTo(0, 0);
});
"##;

#[component]
fn App() -> Element {
    let mut board = use_signal(|| None::<BoardView>);
    let mut rev = use_signal(|| 0_u64);
    let mut error = use_signal(|| None::<String>);
    let mut selected = use_signal(|| None::<String>);
    let mut page = use_signal(|| Page::Board);
    let frag = use_signal(|| None::<String>);
    let nav = use_context_provider(|| Nav {
        page,
        frag,
        selected,
    });
    let mut hash_ready = use_signal(|| false);
    let login = use_resource(auth_enabled);
    // The card fingerprints for the "changed since you last looked" markers, and the board
    // itself (for lane names and colours), shared with the card buttons through the context.
    let mut revs = use_context_provider(|| Signal::new(Revs::new()));
    use_context_provider(|| board);
    let history_ok = use_resource(history_available);
    let mut show_history = use_signal(|| false);
    let mut show_rules = use_signal(|| false);

    // Long poll: each call returns when the server's revision changes (or after ~25 s).
    use_future(move || async move {
        loop {
            match wait_for_change(rev()).await {
                Ok((new_rev, view, new_revs)) => {
                    error.set(None);
                    rev.set(new_rev);
                    revs.set(new_revs);
                    board.set(Some(view));
                }
                Err(e) => {
                    error.set(Some(e.to_string()));
                    sleep_ms(2000).await;
                }
            }
        }
    });

    // Browser-side navigation: the URL hash and the links the server rewrote.
    use_future(move || async move {
        let mut eval = document::eval(NAV_JS);
        while let Ok(message) = eval.recv::<Vec<String>>().await {
            let mut parts = message.into_iter();
            let kind = parts.next().unwrap_or_default();
            let a = parts.next().unwrap_or_default();
            let b = parts.next().unwrap_or_default();
            match kind.as_str() {
                "hash" => {
                    let (target, card) = hash_target(&a, b);
                    page.set(target);
                    let mut frag = nav.frag;
                    frag.set(None);
                    if card.is_some() {
                        selected.set(card);
                    }
                    hash_ready.set(true);
                }
                "doc" => nav.open_doc(a, Some(b).filter(|f| !f.is_empty())),
                "card" => {
                    let mut frag = nav.frag;
                    frag.set(None);
                    selected.set(Some(a));
                }
                // Card bodies have no heading ids, so only a fragment link inside a doc counts.
                // `a` is the (absent) id; the fragment comes in `b`.
                "frag" if selected.peek().is_none() => {
                    let mut frag = nav.frag;
                    frag.set(Some(b));
                }
                _ => {}
            }
        }
    });
    use_effect(move || {
        let (mode, id) = match page() {
            Page::Board => ("", String::new()),
            Page::Docs(Some(id)) => ("doc", id),
            Page::Docs(None) => ("docs", String::new()),
        };
        if hash_ready() {
            let eval = document::eval(HASH_JS);
            let _ = eval.send([mode.to_string(), id]);
        }
    });
    let has_docs = board.read().as_ref().is_some_and(|v| !v.docs.is_empty());
    let show_docs = has_docs && matches!(page(), Page::Docs(_));

    rsx! {
        document::Stylesheet { href: STYLE }
        document::Script { src: THEME }
        document::Script { src: DRAG_SCROLL, defer: true }
        document::Script { src: SEEN, defer: true }
        document::Script { src: OVERLAY, defer: true }
        document::Title { "Markban" }
        main {
            class: "app",
            // Every active card's fingerprint, rendered or not (read by assets/seen.js).
            "data-revs": board().is_some().then(|| revs_json(&revs.read())),
            div { class: if has_docs { "topbar has-docs" } else { "topbar" },
                div { class: "topbar-left",
                    div { class: "brand",
                        span { class: "brand-mark", {icon("kanban", 16)} }
                        span { class: "brand-name", "markban" }
                    }
                    if has_docs {
                        div { class: "view-switch", role: "group", "aria-label": "View",
                            button {
                                class: "view-tab",
                                r#type: "button",
                                "aria-pressed": "{!show_docs}",
                                onclick: move |_| page.set(Page::Board),
                                {icon("square-kanban", 14)}
                                "Board"
                            }
                            button {
                                class: "view-tab",
                                r#type: "button",
                                "aria-pressed": "{show_docs}",
                                onclick: move |_| {
                                    if !matches!(page(), Page::Docs(_)) {
                                        page.set(Page::Docs(None));
                                    }
                                },
                                {icon("file-text", 14)}
                                "Docs"
                            }
                        }
                    }
                }
                div { class: "topbar-actions",
                    if board.read().as_ref().is_some_and(has_rules) {
                        button {
                            class: "rules-button",
                            title: "Rules",
                            "aria-label": "Rules",
                            r#type: "button",
                            onclick: move |_| show_rules.set(true),
                            {icon("scroll-text", 14)}
                            span { class: "action-label", "Rules" }
                        }
                    }
                    if let Some(Ok(true)) = *history_ok.read() {
                        button {
                            class: "history-button",
                            title: "History",
                            "aria-label": "History",
                            r#type: "button",
                            onclick: move |_| show_history.set(true),
                            {icon("history", 14)}
                            span { class: "action-label", "History" }
                        }
                    }
                    button {
                        class: "theme-toggle",
                        r#type: "button",
                        "aria-label": "Theme: system",
                        {icon_with("monitor", 14, "icon icon-monitor")}
                        {icon_with("sun", 14, "icon icon-sun")}
                        {icon_with("moon", 14, "icon icon-moon")}
                    }
                    if let Some(Ok(true)) = *login.read() {
                        a {
                            class: "logout",
                            href: "/logout",
                            title: "Log out",
                            "aria-label": "Log out",
                            {icon("log-out", 14)}
                            span { class: "action-label", "Log out" }
                        }
                    }
                }
            }
            if let Some(message) = error() {
                {error_banner(format!("Cannot reach the server: {message}"))}
            }
            match board() {
                Some(view) if show_docs => rsx! {
                    DocsPage { view, rev: rev() }
                },
                Some(view) => rsx! {
                    BoardPage { view, selected, rev: rev() }
                },
                None => rsx! { p { class: "loading", "Loading board..." } },
            }
        }
        if show_rules() {
            RulesPanel { show: show_rules }
        }
        if show_history() {
            HistoryPanel { show: show_history, selected }
        }
        if let Some(id) = selected() {
            CardModal { id, rev: rev(), selected }
        }
    }
}

/// `{"id":"rev",...}` for the `data-revs` attribute; the DOM layer escapes the attribute value.
fn revs_json(revs: &Revs) -> String {
    let quote = |text: &str| {
        let mut out = String::from("\"");
        for c in text.chars() {
            match c {
                '"' | '\\' => {
                    out.push('\\');
                    out.push(c);
                }
                c if c.is_control() => out.push(' '),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    };
    let items: Vec<String> = revs
        .iter()
        .map(|(id, rev)| format!("{}:{}", quote(id), quote(rev)))
        .collect();
    format!("{{{}}}", items.join(","))
}

#[component]
fn BoardPage(view: BoardView, selected: Signal<Option<String>>, rev: u64) -> Element {
    let nav = use_context::<Nav>();
    // Viewer state only: whether archived cards show, and the search query.
    // Nothing is written.
    let mut show_archived = use_signal(|| false);
    let mut query = use_signal(String::new);
    // Debounced search: every keystroke restarts the resource, so only a query that settles
    // for 200 ms reaches the server. A new board revision reruns it too, so the hits follow the
    // board under an active query; that rerun skips the debounce and keeps the old hits on screen
    // until the new ones arrive. An empty query never asks, and clearing it brings the board
    // back without any refetch of its own.
    let last_query = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(String::new())));
    let results = use_resource(use_reactive!(|(rev,)| {
        let _ = rev;
        let query = query().trim().to_string();
        let last_query = last_query.clone();
        async move {
            if query.is_empty() {
                last_query.borrow_mut().clear();
                None
            } else {
                if *last_query.borrow() != query {
                    sleep_ms(200).await;
                }
                *last_query.borrow_mut() = query.clone();
                Some(search(query).await)
            }
        }
    }));
    let title = if view.title.is_empty() {
        "Untitled board".to_string()
    } else {
        view.title.clone()
    };
    let unsorted = visible(&view.unsorted, show_archived());
    rsx! {
        header { class: "board-head",
            h1 { "{title}" }
            if !view.description.is_empty() {
                p { class: "description", {plain_description(&view.description, "")} }
            }
            if !view.key_docs.is_empty() {
                div { class: "key-docs",
                    span { class: "key-docs-label", "Key docs" }
                    for id in view.key_docs.iter() {
                        button {
                            key: "{id}",
                            class: "key-doc",
                            r#type: "button",
                            onclick: {
                                let id = id.clone();
                                move |_| nav.open_doc(id.clone(), None)
                            },
                            {icon("file-text", 13)}
                            "{doc_title(&view.docs, id)}"
                        }
                    }
                }
            }
            div { class: "tools",
                div { class: "search-field",
                    {icon("search", 16)}
                    input {
                        class: "search-input",
                        r#type: "search",
                        placeholder: if view.docs.is_empty() { "Search…" } else { "Search cards and docs…" },
                        "aria-label": "Search the board",
                        value: "{query()}",
                        oninput: move |e| query.set(e.value()),
                        onkeydown: move |e| {
                            if e.key() == Key::Escape {
                                query.set(String::new());
                            }
                        },
                    }
                    if !query().is_empty() {
                        button {
                            class: "search-clear",
                            "aria-label": "Clear search",
                            onclick: move |_| query.set(String::new()),
                            {icon("x", 14)}
                        }
                    }
                }
                label { class: "archived-toggle",
                    input {
                        r#type: "checkbox",
                        checked: show_archived(),
                        onchange: move |e| show_archived.set(e.checked()),
                    }
                    "Show archived"
                }
                // Driven by assets/seen.js (browser-only state); hidden until something changed.
                div { class: "seen-tools",
                    button {
                        class: "seen-filter",
                        r#type: "button",
                        hidden: true,
                        "aria-pressed": "false",
                        span { class: "seen-count" }
                        " changed"
                    }
                    button {
                        class: "seen-all",
                        r#type: "button",
                        hidden: true,
                        "Mark all seen"
                    }
                }
            }
        }
        if !view.diagnostics.is_empty() {
            div { class: "banner diagnostics", role: "alert",
                {icon("triangle-alert", 18)}
                div { class: "banner-body",
                    strong { "{view.diagnostics.len()} problem(s) in this board" }
                    ul {
                        for d in view.diagnostics.iter() {
                            li { "{d}" }
                        }
                    }
                }
            }
        }
        if query().trim().is_empty() && !view.lanes.is_empty() {
            LaneGrid { view: view.clone(), show_archived: show_archived(), selected }
        } else if query().trim().is_empty() {
            div { class: "columns",
                for column in view.columns.iter() {
                    Column {
                        key: "{column.id}",
                        name: column.name.clone(),
                        cards: visible(&column.cards, show_archived()),
                        selected,
                    }
                }
                if !unsorted.is_empty() {
                    Column { name: "Unsorted", cards: unsorted, selected, muted: true }
                }
            }
        } else {
            match &*results.read() {
                Some(Some(Ok(hits))) => rsx! {
                    SearchResultsPanel {
                        hits: hits.clone(),
                        view: view.clone(),
                        query: query().trim().to_string(),
                        selected,
                    }
                },
                Some(Some(Err(e))) => error_banner(format!("Search failed: {e}")),
                _ => rsx! { p { class: "search-hint", "Searching…" } },
            }
        }
    }
}

/// The title of doc `id` (the id itself when the list lacks it).
fn doc_title(docs: &[DocSummary], id: &str) -> String {
    docs.iter()
        .find(|d| d.id == id)
        .map_or_else(|| id.to_string(), |d| d.title.clone())
}

/// Text for display (the board description from the board root, or a doc search snippet from
/// `docs`): a Markdown link to a card or doc shows as its text, since both are shown as plain text.
fn plain_description(text: &str, dir: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let (before, tail) = rest.split_at(open);
        out.push_str(before);
        let link = tail.get(1..).and_then(|t| {
            let (label, after) = t.split_once("](")?;
            let (target, after) = after.split_once(')')?;
            let path = target.split('#').next().unwrap_or_default();
            let plain = !label.contains(['[', ']', '\n']) && !target.contains('\n');
            (plain && markban_core::links::resolve(dir, path).is_some()).then_some((label, after))
        });
        match link {
            Some((label, after)) => {
                out.push_str(label);
                rest = after;
            }
            None => {
                out.push('[');
                rest = tail.get(1..).unwrap_or_default();
            }
        }
    }
    out.push_str(rest);
    out
}

/// `text` cut into `(piece, matched)` runs, where a run matches one of the search `terms`
/// (case-insensitively). Text whose lower-casing changes its length is returned whole.
fn highlight_runs(text: &str, terms: &[String]) -> Vec<(String, bool)> {
    let lower = text.to_lowercase();
    let whole = || vec![(text.to_string(), false)];
    if lower.len() != text.len() {
        return whole();
    }
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for term in terms.iter().filter(|t| !t.is_empty()) {
        let needle = term.to_lowercase();
        let mut from = 0;
        while let Some(found) = lower.get(from..).and_then(|t| t.find(&needle)) {
            let start = from + found;
            let end = start + needle.len();
            spans.push((start, end));
            from = end;
        }
    }
    spans.sort_unstable();
    let mut runs: Vec<(String, bool)> = Vec::new();
    let mut at = 0;
    for (start, end) in spans {
        let start = start.max(at);
        if end <= start {
            continue;
        }
        let (Some(plain), Some(hit)) = (text.get(at..start), text.get(start..end)) else {
            return whole();
        };
        if !plain.is_empty() {
            runs.push((plain.to_string(), false));
        }
        runs.push((hit.to_string(), true));
        at = end;
    }
    match text.get(at..) {
        Some(tail) if !tail.is_empty() => runs.push((tail.to_string(), false)),
        Some(_) => {}
        None => return whole(),
    }
    runs
}

/// `text` with the search terms in `<mark>`.
fn highlighted(text: &str, terms: &[String]) -> Element {
    rsx! {
        for (n , (piece , hit)) in highlight_runs(text, terms).into_iter().enumerate() {
            if hit {
                mark { key: "{n}", "{piece}" }
            } else {
                span { key: "{n}", "{piece}" }
            }
        }
    }
}

/// The cards to show: archived ones only when the viewer asked for them.
fn visible(cards: &[CardSummary], show_archived: bool) -> Vec<CardSummary> {
    cards
        .iter()
        .filter(|c| show_archived || !c.archived)
        .cloned()
        .collect()
}

/// The `(name, color)` of the lane of the card `id` when it has a valid lane, looked up in the view's summaries.
fn hit_lane(view: &BoardView, id: &str) -> Option<(String, String)> {
    let lane = view
        .columns
        .iter()
        .flat_map(|c| &c.cards)
        .chain(&view.unsorted)
        .chain(&view.archived)
        .find(|c| c.id == id)?
        .lane
        .as_deref()?;
    view.lanes
        .iter()
        .find(|l| l.id == lane)
        .map(|l| (l.name.clone(), l.color.clone()))
}

/// The displayed column name of a card hit: its column id resolved through the view, or
/// "Unsorted" (a hit's `column` is an id, `None` for a card without a valid one).
fn hit_column_name(view: &BoardView, column: Option<&str>) -> String {
    column
        .and_then(|id| view.columns.iter().find(|c| c.id == id))
        .map_or_else(|| "Unsorted".to_string(), |c| c.name.clone())
}

#[component]
fn SearchResultsPanel(
    hits: SearchResults,
    view: BoardView,
    query: String,
    selected: Signal<Option<String>>,
) -> Element {
    let nav = use_context::<Nav>();
    let terms: Vec<String> = query.split_ascii_whitespace().map(str::to_string).collect();
    let total = hits.cards.len() + hits.docs.len() + hits.columns.len() + usize::from(hits.board);
    let title = if view.title.is_empty() {
        "Untitled board".to_string()
    } else {
        view.title.clone()
    };
    rsx! {
        section { class: "search-results",
            p { class: "search-count", "{total} hit(s)" }
            if !hits.cards.is_empty() || !hits.docs.is_empty() {
                ul { class: "cards search-cards",
                    for hit in hits.cards.iter() {
                        li { key: "{hit.id}",
                            button {
                                class: "card",
                                onclick: {
                                    let id = hit.id.clone();
                                    move |_| selected.set(Some(id.clone()))
                                },
                                span { class: "hit-title", {highlighted(&hit.title, &terms)} }
                                span { class: "hit-meta",
                                    span { class: "card-id", "{hit.id}" }
                                    span { class: "hit-column", "{hit_column_name(&view, hit.column.as_deref())}" }
                                    if let Some((lane, color)) = hit_lane(&view, &hit.id) {
                                        span { class: "hit-column hit-lane lane-c-{color}",
                                            {icon("rows-3", 12)}
                                            "{lane}"
                                        }
                                    }
                                    if hit.archived {
                                        {archived_badge()}
                                    }
                                }
                            }
                        }
                    }
                    for hit in hits.docs.iter() {
                        li { key: "doc-{hit.id}",
                            button {
                                class: "card doc-hit",
                                onclick: {
                                    let (id, frag) = (hit.id.clone(), hit.heading.as_deref().map(slug));
                                    move |_| nav.open_doc(id.clone(), frag.clone())
                                },
                                span { class: "hit-title",
                                    {icon("file-text", 14)}
                                    span { class: "hit-text", {highlighted(&hit.title, &terms)} }
                                    if let Some(heading) = &hit.heading {
                                        {icon("chevron-right", 12)}
                                        span { class: "hit-text", {highlighted(heading, &terms)} }
                                    }
                                }
                                if let Some(snippet) = &hit.snippet {
                                    span { class: "hit-snippet", {highlighted(&plain_description(&snippet.text, "docs"), &terms)} }
                                }
                                span { class: "hit-meta",
                                    span { class: "card-id", "docs/{hit.id}.md" }
                                    span { class: "hit-column hit-doc", "Doc" }
                                }
                            }
                        }
                    }
                }
            }
            for column in hits.columns.iter() {
                p { class: "search-extra", key: "column-{column.id}", "Column: {column.name}" }
            }
            if hits.board {
                p { class: "search-extra", "Board: {title}" }
            }
        }
    }
}

/// One card button, shared by the plain columns and the lane grid.
fn card_button(card: &CardSummary, mut selected: Signal<Option<String>>) -> Element {
    let rev = try_consume_context::<Signal<Revs>>().and_then(|r| r.read().get(&card.id).cloned());
    let for_lane = card.for_lane.as_deref().and_then(|id| {
        let board = try_consume_context::<Signal<Option<BoardView>>>()?;
        let board = board.read();
        let lane = board.as_ref()?.lanes.iter().find(|l| l.id == id)?;
        Some((lane.name.clone(), lane.color.clone()))
    });
    let labels = card
        .labels
        .iter()
        .map(|l| (l.clone(), markban_core::label::label_color(l).to_string()))
        .collect();
    rsx! {
        button {
            class: if card.archived { "card archived" } else { "card" },
            "data-id": "{card.id}",
            "data-rev": rev,
            onclick: {
                let id = card.id.clone();
                move |_| selected.set(Some(id.clone()))
            },
            "{card.title}"
            if card.archived {
                {archived_badge()}
            }
            {chips(labels, for_lane)}
        }
    }
}

/// The label chips (coloured by a hash of their text) and the "For: <lane>" pill (outlined, in
/// the lane's colour). Renders nothing for a card with neither.
fn chips(labels: Vec<(String, String)>, for_lane: Option<(String, String)>) -> Element {
    if labels.is_empty() && for_lane.is_none() {
        return VNode::empty();
    }
    rsx! {
        span { class: "chips",
            if let Some((name, color)) = for_lane {
                span { class: "chip chip-for lane-c-{color}",
                    {icon("user", 11)}
                    "For: {name}"
                }
            }
            for (label , color) in labels {
                span { key: "{label}", class: "chip lane-c-{color}", "{label}" }
            }
        }
    }
}

/// One small muted pill of a history entry.
fn pill(text: String) -> Element {
    rsx! { span { class: "history-pill", "{text}" } }
}

/// A pill "<label> <from> [arrow] <to>".
fn pill_move(label: &str, from: String, to: String) -> Element {
    rsx! {
        span { class: "history-pill",
            "{label} {from}"
            {icon("arrow-right", 12)}
            "{to}"
        }
    }
}

fn what_view(what: &HistoryWhat) -> Element {
    let name = |n: &Option<String>| n.clone().unwrap_or_else(|| "none".to_string());
    match what {
        HistoryWhat::Added => pill("added".into()),
        HistoryWhat::Removed => pill("removed".into()),
        HistoryWhat::Archived => pill("archived".into()),
        HistoryWhat::Unarchived => pill("unarchived".into()),
        HistoryWhat::Edited => pill("edited".into()),
        HistoryWhat::BoardSettings => pill("board settings".into()),
        HistoryWhat::Moved { from, to } => pill_move("moved", from.clone(), to.clone()),
        HistoryWhat::Lane { from, to } => pill_move("lane", name(from), name(to)),
        HistoryWhat::For { from, to } => match (from, to) {
            (None, Some(to)) => pill(format!("for {to}")),
            (Some(_), None) => pill("for cleared".into()),
            (from, to) => pill_move("for", name(from), name(to)),
        },
        HistoryWhat::Labels { added, removed } => rsx! {
            if !added.is_empty() {
                {pill(format!("labels added {}", added.join(", ")))}
            }
            if !removed.is_empty() {
                {pill(format!("labels removed {}", removed.join(", ")))}
            }
        },
    }
}

fn whats_view(change: &HistoryChange) -> Element {
    rsx! {
        for (n , what) in change.what.iter().enumerate() {
            span { key: "{n}", class: "history-what", {what_view(what)} }
        }
    }
}

/// Whether the board view still has a card `id` (so a history row can open it).
fn card_exists(id: &str) -> bool {
    try_consume_context::<Signal<Option<BoardView>>>().is_some_and(|b| {
        b.read().as_ref().is_some_and(|v| {
            v.columns
                .iter()
                .flat_map(|c| &c.cards)
                .chain(&v.unsorted)
                .chain(&v.archived)
                .any(|c| c.id == id)
        })
    })
}

/// Whether the board or any of its lanes has rules.
fn has_rules(view: &BoardView) -> bool {
    !view.rules.is_empty() || view.lanes.iter().any(|l| !l.rules.is_empty())
}

/// One list of rules, in file order.
fn rules_list(rules: &[String]) -> Element {
    rsx! {
        ul { class: "rules-list",
            for (n , rule) in rules.iter().enumerate() {
                li { key: "{n}", "{rule}" }
            }
        }
    }
}

/// The board's rules, then those of each lane that has any.
#[component]
fn RulesPanel(show: Signal<bool>) -> Element {
    let board = use_context::<Signal<Option<BoardView>>>();
    let guard = board.read();
    let Some(view) = guard.as_ref() else {
        return VNode::empty();
    };
    rsx! {
        div {
            class: "overlay",
            tabindex: "0",
            onmounted: move |e| async move {
                let _ = e.set_focus(true).await;
            },
            onclick: move |_| show.set(false),
            onkeydown: move |e| {
                if e.key() == Key::Escape {
                    show.set(false);
                }
            },
            div {
                class: "modal rules-panel",
                role: "dialog",
                "aria-modal": "true",
                "aria-label": "Rules",
                onclick: move |e| e.stop_propagation(),
                button {
                    class: "close",
                    "aria-label": "Close",
                    onclick: move |_| show.set(false),
                    {icon("x", 20)}
                }
                h2 { "Rules" }
                if !view.rules.is_empty() {
                    {rules_list(&view.rules)}
                }
                for lane in view.lanes.iter().filter(|l| !l.rules.is_empty()) {
                    h3 { key: "{lane.id}", class: "rules-lane lane-c-{lane.color}",
                        span { class: "rules-dot" }
                        "{lane.name}"
                    }
                    {rules_list(&lane.rules)}
                }
            }
        }
    }
}

/// The board's git history, grouped by day; a row opens its card.
#[component]
fn HistoryPanel(show: Signal<bool>, selected: Signal<Option<String>>) -> Element {
    let history = use_resource(get_history);
    rsx! {
        div {
            class: "overlay",
            tabindex: "0",
            onmounted: move |e| async move {
                let _ = e.set_focus(true).await;
            },
            onclick: move |_| show.set(false),
            onkeydown: move |e| {
                if e.key() == Key::Escape {
                    show.set(false);
                }
            },
            div {
                class: "modal history-panel",
                role: "dialog",
                "aria-modal": "true",
                "aria-label": "History",
                onclick: move |e| e.stop_propagation(),
                button {
                    class: "close",
                    "aria-label": "Close",
                    onclick: move |_| show.set(false),
                    {icon("x", 20)}
                }
                h2 { "History" }
                match &*history.read() {
                    Some(Ok(commits)) if commits.is_empty() => rsx! {
                        p { class: "loading", "Nothing in the last 30 days." }
                    },
                    Some(Ok(commits)) => rsx! {
                        for (n , commit) in commits.iter().enumerate() {
                            div { key: "{commit.sha}-{n}", class: "history-group",
                                if n == 0 || commits.get(n - 1).is_none_or(|p| p.day != commit.day) {
                                    h3 { class: "history-day", "{commit.day}" }
                                }
                                HistoryCommitView { commit: commit.clone(), show, selected }
                            }
                        }
                    },
                    Some(Err(e)) => error_banner(e.to_string()),
                    None => rsx! { p { class: "loading", "Loading..." } },
                }
            }
        }
    }
}

/// Card rows a commit shows before "+N more".
const HISTORY_ROWS: usize = 5;

/// One commit: time and author, the subject, then its card rows (the first few, the rest behind
/// a toggle).
#[component]
fn HistoryCommitView(
    commit: HistoryCommit,
    show: Signal<bool>,
    selected: Signal<Option<String>>,
) -> Element {
    let mut all = use_signal(|| false);
    let total = commit.changes.len();
    let shown = if all() {
        total
    } else {
        total.min(HISTORY_ROWS)
    };
    rsx! {
        div { class: "history-commit",
            p { class: "history-meta",
                span { "{commit.time}" }
                span { "{commit.author}" }
            }
            p { class: "history-subject", "{commit.subject}" }
            ul { class: "history-changes",
                for (m , change) in commit.changes.iter().take(shown).enumerate() {
                    li { key: "{m}", {history_row(change, show, selected)} }
                }
            }
            if total > HISTORY_ROWS {
                button {
                    class: "history-more",
                    r#type: "button",
                    "aria-expanded": "{all()}",
                    onclick: move |_| all.set(!all()),
                    if all() {
                        "Show fewer"
                    } else {
                        "+{total - HISTORY_ROWS} more"
                    }
                }
            }
        }
    }
}

/// One changed card of a commit: its title and what happened on one line; a button that opens
/// the card while it still exists.
fn history_row(
    change: &HistoryChange,
    mut show: Signal<bool>,
    mut selected: Signal<Option<String>>,
) -> Element {
    let open = change.id.clone().filter(|id| card_exists(id));
    match open {
        Some(id) => rsx! {
            button {
                class: "history-row",
                r#type: "button",
                onclick: move |_| {
                    show.set(false);
                    selected.set(Some(id.clone()));
                },
                span { class: "history-title", "{change.title}" }
                {whats_view(change)}
            }
        },
        None => rsx! {
            span { class: "history-row static",
                span { class: "history-title", "{change.title}" }
                {whats_view(change)}
            }
        },
    }
}

/// Most cards a lane cell shows before "Show N more".
const CELL_PREVIEW: usize = 3;

/// `(shown, hidden)` card counts of a lane cell with `len` cards.
fn cell_preview(len: usize, expanded: bool) -> (usize, usize) {
    if expanded || len <= CELL_PREVIEW {
        (len, 0)
    } else {
        (CELL_PREVIEW, len - CELL_PREVIEW)
    }
}

/// The board with swimlanes: a header row, then one row per lane (and "No lane" last when some
/// card has none). Cells keep the column's card order.
#[component]
fn LaneGrid(view: BoardView, show_archived: bool, selected: Signal<Option<String>>) -> Element {
    // (name, cards, muted) per displayed column; Unsorted is an extra last one.
    let mut cols: Vec<(String, Vec<CardSummary>, bool)> = view
        .columns
        .iter()
        .map(|c| (c.name.clone(), visible(&c.cards, show_archived), false))
        .collect();
    let unsorted = visible(&view.unsorted, show_archived);
    if !unsorted.is_empty() {
        cols.push(("Unsorted".to_string(), unsorted, true));
    }
    let valid = |card: &CardSummary| {
        card.lane
            .as_deref()
            .is_some_and(|l| view.lanes.iter().any(|x| x.id == l))
    };
    let has_unlaned = cols
        .iter()
        .any(|(_, cards, _)| cards.iter().any(|c| !valid(c)));
    // (lane id, name, colour class) per row.
    let mut rows: Vec<(Option<String>, String, String)> = view
        .lanes
        .iter()
        .map(|l| {
            (
                Some(l.id.clone()),
                l.name.clone(),
                format!("lane-c-{}", l.color),
            )
        })
        .collect();
    if has_unlaned {
        rows.push((None, "No lane".to_string(), "lane-nolane".to_string()));
    }
    let in_row = |card: &CardSummary, lane: &Option<String>| match lane {
        Some(id) => card.lane.as_deref() == Some(id.as_str()),
        None => !valid(card),
    };
    let style = format!("--n: {}", cols.len());
    // Viewer state only: the ids of the collapsed lanes ("" is the "No lane" row).
    let mut collapsed = use_signal(Vec::<String>::new);
    // Likewise the expanded cells, keyed "<lane or empty>|<column id>" so a refresh keeps them.
    let mut expanded = use_signal(Vec::<String>::new);
    let col_ids: Vec<String> = view
        .columns
        .iter()
        .map(|c| c.id.clone())
        .chain(std::iter::once("~unsorted".to_string()))
        .collect();
    rsx! {
        div { class: "columns laned",
            div { class: "lane-grid", style,
                div { class: "lane-corner" }
                for (name , cards , muted) in cols.iter() {
                    h2 { class: if *muted { "lane-colhead muted" } else { "lane-colhead" },
                        "{name}"
                        span { class: "count", "{cards.len()}" }
                    }
                }
                for (lane , name , tone) in rows.iter() {
                    {
                        let key = lane.clone().unwrap_or_default();
                        let closed = collapsed.read().contains(&key);
                        let total: usize = cols
                            .iter()
                            .map(|(_, cards, _)| cards.iter().filter(|c| in_row(c, lane)).count())
                            .sum();
                        rsx! {
                            button {
                                class: if closed { "lane-label closed {tone}" } else { "lane-label {tone}" },
                                "aria-expanded": "{!closed}",
                                onclick: {
                                    let key = key.clone();
                                    move |_| {
                                        let mut list = collapsed.write();
                                        if let Some(at) = list.iter().position(|k| *k == key) {
                                            list.remove(at);
                                        } else {
                                            list.push(key.clone());
                                        }
                                    }
                                },
                                span { class: "lane-head",
                                    span { class: "lane-title",
                                        {icon(if closed { "chevron-right" } else { "chevron-down" }, 16)}
                                        span { class: "lane-name", "{name}" }
                                    }
                                    span { class: "lane-count", "{total}" }
                                }
                            }
                            for (n , (_ , cards , muted)) in cols.iter().enumerate() {
                                {
                                    let here: Vec<&CardSummary> = cards
                                        .iter()
                                        .filter(|c| in_row(c, lane))
                                        .collect();
                                    let class = lane_cell_class(*muted, tone, closed);
                                    let cell_key = format!(
                                        "{key}|{}",
                                        col_ids.get(n).map_or("~unsorted", String::as_str)
                                    );
                                    let open = expanded.read().contains(&cell_key);
                                    let (shown, hidden) = cell_preview(here.len(), open);
                                    rsx! {
                                        div { class: "{class}",
                                            // Every card is rendered (the ones beyond the preview, and
                                            // those of a closed lane, are hidden by CSS) so the
                                            // "changed" filter can show them.
                                            ul { class: "cards",
                                                for (i , card) in here.iter().enumerate() {
                                                    li {
                                                        key: "{n}-{card.id}",
                                                        class: if i >= shown && !closed { "beyond" } else { "" },
                                                        {card_button(card, selected)}
                                                    }
                                                }
                                            }
                                            if closed {
                                                if !here.is_empty() {
                                                    span { class: "count", "{here.len()}" }
                                                }
                                            } else {
                                                if here.len() > CELL_PREVIEW {
                                                    button {
                                                        class: "cell-more",
                                                        "aria-expanded": "{open}",
                                                        onclick: move |_| {
                                                            let mut list = expanded.write();
                                                            if let Some(at) = list.iter().position(|k| *k == cell_key) {
                                                                list.remove(at);
                                                            } else {
                                                                list.push(cell_key.clone());
                                                            }
                                                        },
                                                        {icon(if open { "chevron-up" } else { "chevron-down" }, 14)}
                                                        if open {
                                                            "Show less"
                                                        } else {
                                                            "Show {hidden} more"
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Column(
    name: String,
    cards: Vec<CardSummary>,
    selected: Signal<Option<String>>,
    #[props(default)] muted: bool,
) -> Element {
    let class = if muted { "column muted" } else { "column" };
    rsx! {
        section { class,
            h2 {
                "{name}"
                span { class: "count", "{cards.len()}" }
            }
            ul { class: "cards",
                for card in cards {
                    li { key: "{card.id}", {card_button(&card, selected)} }
                }
            }
        }
    }
}

/// The docs view: the list of docs on the left (the whole page on a phone) and the open doc on
/// the right (the whole page on a phone, with a back button to the list).
#[component]
fn DocsPage(view: BoardView, rev: u64) -> Element {
    let nav = use_context::<Nav>();
    let chosen = match nav.page.read().clone() {
        Page::Docs(Some(id)) if view.docs.iter().any(|d| d.id == id) => Some(id),
        _ => None,
    };
    let current = chosen
        .clone()
        .or_else(|| view.docs.first().map(|d| d.id.clone()));
    let title = if view.title.is_empty() {
        "Untitled board".to_string()
    } else {
        view.title.clone()
    };
    let count = view.docs.len();
    // Folded by default, except the path to the open doc; the viewer's own folding is remembered.
    let path = current
        .as_deref()
        .map(|id| doc_tree::ancestors(&view.docs, id))
        .unwrap_or_default();
    let mut open = use_signal(|| path.iter().cloned().collect::<BTreeSet<String>>());
    use_effect(use_reactive!(|path| {
        open.write().extend(path);
    }));
    use_effect(move || {
        spawn(async move {
            let mut eval = document::eval(DOCS_OPEN_LOAD_JS);
            if let Ok(ids) = eval.recv::<Vec<String>>().await {
                open.write().extend(ids);
            }
        });
    });
    let mut toggle = move |id: String| {
        let list: Vec<String> = {
            let mut set = open.write();
            if !set.remove(&id) {
                set.insert(id);
            }
            set.iter().cloned().collect()
        };
        let eval = document::eval(DOCS_OPEN_SAVE_JS);
        let _ = eval.send(list);
    };
    let open_now = open.read().clone();
    rsx! {
        section { class: if chosen.is_some() { "docs-view has-doc" } else { "docs-view" },
            nav { class: "doc-rail", "aria-label": "Docs",
                header { class: "docs-head",
                    h1 { "Docs" }
                    p { "{title} \u{b7} {count} documents" }
                }
                p { class: "rail-title",
                    "Docs"
                    span { class: "count", "{count}" }
                }
                ul {
                    for row in doc_tree::rows(&view.docs, &open_now) {
                        li {
                            key: "{row.doc.id}",
                            class: "doc-row",
                            style: "--gl: {row.indent}",
                            div {
                                class: {
                                    let selected = current.as_deref() == Some(row.doc.id.as_str());
                                    match (selected, row.slot) {
                                        (true, true) => "doc-line slot selected",
                                        (true, false) => "doc-line flat selected",
                                        (false, true) => "doc-line slot",
                                        (false, false) => "doc-line flat",
                                    }
                                },
                                if row.slot {
                                    if row.has_children {
                                        button {
                                            class: "doc-fold",
                                            r#type: "button",
                                            "aria-expanded": "{row.open}",
                                            "aria-label": if row.open { "Collapse {row.doc.title}" } else { "Expand {row.doc.title}" },
                                            onclick: {
                                                let id = row.doc.id.clone();
                                                move |_| toggle(id.clone())
                                            },
                                            {icon(if row.open { "chevron-down" } else { "chevron-right" }, 16)}
                                        }
                                    } else {
                                        span { class: "doc-fold-gap" }
                                    }
                                }
                                button {
                                    class: "doc-open",
                                    r#type: "button",
                                    "aria-current": "{current.as_deref() == Some(row.doc.id.as_str())}",
                                    onclick: {
                                        let id = row.doc.id.clone();
                                        move |_| nav.open_doc(id.clone(), None)
                                    },
                                    {icon("file-text", 15)}
                                    span { class: "doc-name", "{row.doc.title}" }
                                }
                                if row.has_children && !row.open {
                                    span { class: "doc-count", "{row.count}" }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "doc-panel",
                button {
                    class: "doc-back",
                    r#type: "button",
                    onclick: move |_| {
                        let mut page = nav.page;
                        page.set(Page::Docs(None));
                    },
                    {icon("chevron-left", 18)}
                    "Docs"
                }
                if let Some(id) = current {
                    DocBody { key: "{id}", id, rev }
                }
            }
        }
    }
}

/// One doc: its path, title and rendered body. Re-fetched when the board revision changes, so an
/// open doc follows edits to its file; scrolls to the heading the navigation asked for.
#[component]
fn DocBody(id: String, rev: u64) -> Element {
    let nav = use_context::<Nav>();
    let doc_id = id.clone();
    let detail = use_resource(use_reactive!(|(id, rev)| async move {
        let _ = rev;
        get_doc(id).await
    }));
    use_effect(move || {
        let Some(target) = nav.frag.read().clone() else {
            return;
        };
        if matches!(&*detail.read(), Some(Ok(_))) {
            let eval = document::eval(SCROLL_JS);
            let _ = eval.send(target);
            let mut frag = nav.frag;
            frag.set(None);
        }
    });
    rsx! {
        article { class: "doc-page",
            match &*detail.read() {
                Some(Ok(doc)) => rsx! {
                    p { class: "doc-path",
                        {icon("file-text", 14)}
                        "docs/{doc_id}.md"
                    }
                    if !doc.ancestors.is_empty() {
                        nav { class: "doc-crumbs", "aria-label": "Parent docs",
                            for (i, ancestor) in doc.ancestors.iter().enumerate() {
                                {
                                    let mid = doc_tree::crumb_is_middle(doc.ancestors.len(), i);
                                    rsx! {
                                        button {
                                            key: "{ancestor.id}",
                                            class: if mid { "doc-crumb mid" } else { "doc-crumb" },
                                            r#type: "button",
                                            onclick: {
                                                let id = ancestor.id.clone();
                                                move |_| nav.open_doc(id.clone(), None)
                                            },
                                            "{ancestor.title}"
                                        }
                                        span {
                                            class: if mid { "doc-crumb-sep mid" } else { "doc-crumb-sep" },
                                            "aria-hidden": "true",
                                            "\u{203a}"
                                        }
                                        if i == 0 && doc.ancestors.len() > 2 {
                                            span { class: "doc-crumb-gap", "aria-hidden": "true", "\u{2026}" }
                                            span { class: "doc-crumb-gap", "aria-hidden": "true", "\u{203a}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    h1 { class: "doc-title", "{doc.title}" }
                    div { class: "markdown", dangerous_inner_html: "{doc.html}" }
                    if !doc.children.is_empty() {
                        section { class: "doc-children",
                            h3 { "Pages" }
                            ul {
                                for child in doc.children.iter() {
                                    li { key: "{child.id}",
                                        button {
                                            class: "doc-child",
                                            r#type: "button",
                                            onclick: {
                                                let id = child.id.clone();
                                                move |_| nav.open_doc(id.clone(), None)
                                            },
                                            {icon("file-text", 14)}
                                            "{child.title}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                Some(Err(e)) => error_banner(e.to_string()),
                None => rsx! { p { class: "loading", "Loading..." } },
            }
        }
    }
}

#[component]
fn CardModal(id: String, rev: u64, selected: Signal<Option<String>>) -> Element {
    let nav = use_context::<Nav>();
    // Re-fetch when the card or the board revision changes, so an open card stays current.
    let card_id = id.clone();
    let history_id = id.clone();
    let detail = use_resource(use_reactive!(|(id, rev)| async move {
        let _ = rev;
        get_card(id).await
    }));
    let history = use_resource(use_reactive!(|(history_id, rev)| async move {
        let _ = rev;
        get_card_history(history_id).await
    }));
    rsx! {
        div {
            class: "overlay",
            tabindex: "0",
            onmounted: move |e| async move {
                let _ = e.set_focus(true).await;
            },
            onclick: move |_| selected.set(None),
            onkeydown: move |e| {
                if e.key() == Key::Escape {
                    selected.set(None);
                }
            },
            div {
                class: "modal",
                role: "dialog",
                "aria-modal": "true",
                "data-card": "{card_id}",
                onclick: move |e| e.stop_propagation(),
                button {
                    class: "close",
                    "aria-label": "Close",
                    onclick: move |_| selected.set(None),
                    {icon("x", 20)}
                }
                match &*detail.read() {
                    Some(Ok(card)) => rsx! {
                        h2 { "{card.title}" }
                        p { class: "meta",
                            span { class: "meta-column",
                                {icon("columns-3", 12)}
                                "{card.column}"
                            }
                            if let Some(lane) = &card.lane {
                                span { class: "meta-lane lane-c-{card.lane_color.as_deref().unwrap_or(\"slate\")}",
                                    {icon("rows-3", 12)}
                                    "{lane}"
                                }
                            }
                            span { class: "card-id", "{card.id}" }
                            if card.archived {
                                {archived_badge()}
                            }
                        }
                        {chips(card.labels.clone(), card.for_lane.clone())}
                        hr { class: "divider" }
                        div { class: "markdown", dangerous_inner_html: "{card.html}" }
                        if !card.referenced_in.is_empty() {
                            section { class: "card-refs",
                                h3 { "Referenced in" }
                                div { class: "ref-pills",
                                    for (n , back) in card.referenced_in.iter().enumerate() {
                                        button {
                                            key: "{n}",
                                            class: "ref-pill",
                                            r#type: "button",
                                            onclick: {
                                                let back = back.clone();
                                                move |_| match back.source_kind {
                                                    RefKind::Doc => {
                                                        nav.open_doc(back.id.clone(), back.heading.as_deref().map(slug));
                                                    }
                                                    RefKind::Card => selected.set(Some(back.id.clone())),
                                                }
                                            },
                                            {icon(if back.source_kind == RefKind::Doc { "file-text" } else { "square-kanban" }, 14)}
                                            "{back.title}"
                                            if let Some(heading) = &back.heading {
                                                {icon("chevron-right", 12)}
                                                "{heading}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(Ok(commits)) = &*history.read() {
                            if !commits.is_empty() {
                                section { class: "card-history",
                                    h3 { "History" }
                                    ul {
                                        for (n , commit) in commits.iter().enumerate() {
                                            li { key: "{n}",
                                                p { class: "history-meta",
                                                    span { "{commit.day}" }
                                                    span { "{commit.time}" }
                                                }
                                                p { class: "history-subject", "{commit.subject}" }
                                                p { class: "history-pills",
                                                    for change in commit.changes.iter() {
                                                        {whats_view(change)}
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    },
                    Some(Err(e)) => error_banner(e.to_string()),
                    None => rsx! { p { class: "loading", "Loading..." } },
                }
            }
        }
    }
}

/// A red banner with a warning icon and one line of text.
fn error_banner(message: String) -> Element {
    rsx! {
        p { class: "banner error",
            {icon("triangle-alert", 18)}
            span { "{message}" }
        }
    }
}

/// The "archived" pill shown on archived cards.
fn archived_badge() -> Element {
    rsx! {
        span { class: "badge-archived",
            {icon("archive", 12)}
            "archived"
        }
    }
}

/// An inline Lucide icon; an unknown name renders nothing.
fn icon(name: &'static str, size: u32) -> Element {
    icon_with(name, size, "icon")
}

/// [`icon`] with its own CSS class.
fn icon_with(name: &'static str, size: u32, class: &'static str) -> Element {
    let shapes = match name {
        "kanban" => rsx! {
            path { d: "M6 5v11" }
            path { d: "M12 5v6" }
            path { d: "M18 5v14" }
        },
        "log-out" => rsx! {
            path { d: "m16 17 5-5-5-5" }
            path { d: "M21 12H9" }
            path { d: "M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" }
        },
        "search" => rsx! {
            path { d: "m21 21-4.34-4.34" }
            circle { cx: "11", cy: "11", r: "8" }
        },
        "x" => rsx! {
            path { d: "M18 6 6 18" }
            path { d: "m6 6 12 12" }
        },
        "triangle-alert" => rsx! {
            path { d: "m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3" }
            path { d: "M12 9v4" }
            path { d: "M12 17h.01" }
        },
        "archive" => rsx! {
            rect { width: "20", height: "5", x: "2", y: "3", rx: "1" }
            path { d: "M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8" }
            path { d: "M10 12h4" }
        },
        "columns-3" => rsx! {
            rect { width: "18", height: "18", x: "3", y: "3", rx: "2" }
            path { d: "M9 3v18" }
            path { d: "M15 3v18" }
        },
        "chevron-down" => rsx! {
            path { d: "m6 9 6 6 6-6" }
        },
        "chevron-up" => rsx! {
            path { d: "m18 15-6-6-6 6" }
        },
        "chevron-right" => rsx! {
            path { d: "m9 18 6-6-6-6" }
        },
        "chevron-left" => rsx! {
            path { d: "m15 18-6-6 6-6" }
        },
        "file-text" => rsx! {
            path { d: "M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z" }
            path { d: "M14 2v5a1 1 0 0 0 1 1h5" }
            path { d: "M10 9H8" }
            path { d: "M16 13H8" }
            path { d: "M16 17H8" }
        },
        "square-kanban" => rsx! {
            rect { width: "18", height: "18", x: "3", y: "3", rx: "2" }
            path { d: "M8 7v7" }
            path { d: "M12 7v4" }
            path { d: "M16 7v9" }
        },
        "monitor" => rsx! {
            rect { width: "20", height: "14", x: "2", y: "3", rx: "2" }
            path { d: "M8 21h8" }
            path { d: "M12 17v4" }
        },
        "sun" => rsx! {
            circle { cx: "12", cy: "12", r: "4" }
            path { d: "M12 2v2" }
            path { d: "M12 20v2" }
            path { d: "m4.93 4.93 1.41 1.41" }
            path { d: "m17.66 17.66 1.41 1.41" }
            path { d: "M2 12h2" }
            path { d: "M20 12h2" }
            path { d: "m6.34 17.66-1.41 1.41" }
            path { d: "m19.07 4.93-1.41 1.41" }
        },
        "moon" => rsx! {
            path { d: "M20.985 12.486a9 9 0 1 1-9.473-9.472c.405-.022.617.46.402.803a6 6 0 0 0 8.268 8.268c.344-.215.825-.004.803.401" }
        },
        "user" => rsx! {
            path { d: "M19 21v-2a4 4 0 0 0-4-4H9a4 4 0 0 0-4 4v2" }
            circle { cx: "12", cy: "7", r: "4" }
        },
        "arrow-right" => rsx! {
            path { d: "M5 12h14" }
            path { d: "m12 5 7 7-7 7" }
        },
        "history" => rsx! {
            path { d: "M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" }
            path { d: "M3 3v5h5" }
            path { d: "M12 7v5l4 2" }
        },
        "scroll-text" => rsx! {
            path { d: "M15 12h-5" }
            path { d: "M15 8h-5" }
            path { d: "M19 17V5a2 2 0 0 0-2-2H4" }
            path { d: "M8 21h12a2 2 0 0 0 2-2v-1a1 1 0 0 0-1-1H11a1 1 0 0 0-1 1v1a2 2 0 1 1-4 0V5a2 2 0 1 0-4 0v2a1 1 0 0 0 1 1h3" }
        },
        "rows-3" => rsx! {
            rect { width: "18", height: "18", x: "3", y: "3", rx: "2" }
            path { d: "M21 9H3" }
            path { d: "M21 15H3" }
        },
        _ => return VNode::empty(),
    };
    rsx! {
        svg {
            class,
            width: "{size}",
            height: "{size}",
            view_box: "0 0 24 24",
            fill: "none",
            stroke: "currentColor",
            stroke_width: "2",
            stroke_linecap: "round",
            stroke_linejoin: "round",
            "aria-hidden": "true",
            {shapes}
        }
    }
}

/// The class of one lane cell: the Unsorted column stays neutral, every other cell takes the
/// lane's tone class; a collapsed lane adds `closed`.
fn lane_cell_class(muted: bool, tone: &str, closed: bool) -> String {
    let base = if muted {
        "lane-cell muted".to_string()
    } else {
        format!("lane-cell {tone}")
    };
    if closed {
        format!("{base} closed")
    } else {
        base
    }
}

#[cfg(test)]
mod has_rules_tests {
    use super::has_rules;
    use markban_core::view::{BoardView, LaneView};

    fn view(rules: &[&str], lane_rules: &[&str]) -> BoardView {
        BoardView {
            title: String::new(),
            description: String::new(),
            rules: rules.iter().map(|r| r.to_string()).collect(),
            columns: Vec::new(),
            lanes: vec![LaneView {
                id: "a".into(),
                name: "A".into(),
                color: "blue".into(),
                rules: lane_rules.iter().map(|r| r.to_string()).collect(),
            }],
            unsorted: Vec::new(),
            archived: Vec::new(),
            docs: Vec::new(),
            key_docs: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    #[test]
    fn rules_on_the_board_or_any_lane_count() {
        assert!(!has_rules(&view(&[], &[])));
        assert!(has_rules(&view(&["r"], &[])));
        assert!(has_rules(&view(&[], &["r"])));
    }
}

#[cfg(test)]
mod lane_cell_class_tests {
    use super::lane_cell_class;

    #[test]
    fn a_cell_carries_its_lane_tone() {
        assert_eq!(
            lane_cell_class(false, "lane-c-red", false),
            "lane-cell lane-c-red"
        );
        assert_eq!(
            lane_cell_class(false, "lane-c-red", true),
            "lane-cell lane-c-red closed"
        );
        assert_eq!(
            lane_cell_class(true, "lane-c-red", false),
            "lane-cell muted"
        );
    }
}

#[cfg(test)]
mod cell_preview_tests {
    use super::cell_preview;

    #[test]
    fn shows_three_cards_and_counts_the_rest() {
        assert_eq!(cell_preview(0, false), (0, 0));
        assert_eq!(cell_preview(3, false), (3, 0));
        assert_eq!(cell_preview(11, false), (3, 8));
        assert_eq!(cell_preview(11, true), (11, 0));
    }
}

#[cfg(test)]
mod revs_json_tests {
    use super::{Revs, revs_json};

    #[test]
    fn revs_become_a_json_object() {
        assert_eq!(revs_json(&Revs::new()), "{}");
        let revs: Revs = [("a".into(), "01".into()), ("b\"".into(), "02".into())].into();
        assert_eq!(revs_json(&revs), r#"{"a":"01","b\"":"02"}"#);
    }
}

#[cfg(test)]
mod docs_ui_tests {
    use super::{highlight_runs, plain_description};

    #[test]
    fn description_links_to_cards_and_docs_show_their_text() {
        assert_eq!(
            plain_description(
                "Start with [Scope](docs/scope.md#in), then [Card](cards/a.md).",
                ""
            ),
            "Start with Scope, then Card."
        );
        // Other links, broken syntax and plain brackets stay as written.
        for text in [
            "See [site](https://example.com).",
            "A [note] and [x](",
            "[a](notes/x.md)",
            "Unclosed [",
            "[multi\nline](docs/a.md)",
            "",
        ] {
            assert_eq!(plain_description(text, ""), text, "{text}");
        }
        assert_eq!(plain_description("[a](../cards/x.md)", "docs"), "a");
    }

    #[test]
    fn highlight_marks_every_term_case_insensitively() {
        let runs = highlight_runs(
            "Refunds and REFUND rules",
            &["refund".into(), "rule".into()],
        );
        let marked: Vec<&str> = runs
            .iter()
            .filter(|(_, hit)| *hit)
            .map(|(t, _)| t.as_str())
            .collect();
        assert_eq!(marked, ["Refund", "REFUND", "rule"]);
        let joined: String = runs.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(joined, "Refunds and REFUND rules");
    }

    #[test]
    fn highlight_merges_overlaps_and_survives_odd_text() {
        let runs = highlight_runs("abcd", &["abc".into(), "bcd".into()]);
        assert!(runs.iter().all(|(_, hit)| *hit), "{runs:?}");
        assert_eq!(
            runs.iter().map(|(t, _)| t.as_str()).collect::<String>(),
            "abcd"
        );
        assert_eq!(
            highlight_runs("abc", &["".into()]),
            vec![("abc".to_string(), false)]
        );
        // Lower-casing changes the length of this text: no marks, nothing lost.
        let odd = "İstanbul";
        assert_eq!(
            highlight_runs(odd, &["i".into()]),
            vec![(odd.to_string(), false)]
        );
        assert_eq!(
            highlight_runs("", &["a".into()]),
            Vec::<(String, bool)>::new()
        );
    }
}

#[cfg(test)]
mod hash_tests {
    use super::*;

    #[test]
    fn hash_targets() {
        assert_eq!(
            hash_target("card", "a".into()),
            (Page::Board, Some("a".into()))
        );
        assert_eq!(hash_target("card", String::new()), (Page::Board, None));
        assert_eq!(
            hash_target("doc", "d".into()),
            (Page::Docs(Some("d".into())), None)
        );
        assert_eq!(hash_target("doc", String::new()), (Page::Docs(None), None));
        assert_eq!(hash_target("docs", String::new()), (Page::Docs(None), None));
        assert_eq!(hash_target("", String::new()), (Page::Board, None));
    }
}
