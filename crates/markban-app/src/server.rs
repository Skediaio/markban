//! Server side: board loading, markdown rendering, file watching and the revision counter.

use crate::api::{CardDetail, DocDetail, HistoryCommit, Revs, slug};
use dioxus::server::axum::extract::Request;
use dioxus::server::axum::http::StatusCode;
use dioxus::server::axum::middleware::Next;
use dioxus::server::axum::response::{IntoResponse, Response};
use markban_core::board::Board;
use markban_core::diagnostic::{Code, Diagnostic};
use markban_core::search::SearchResults;
use markban_core::view::{BoardView, view, view_with_archived};
use markban_server::{host_allowed, parse_hosts, request_host};
use notify_debouncer_full::notify::{self, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, Debouncer, RecommendedCache, new_debouncer};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::watch;

const DEBOUNCE: Duration = Duration::from_millis(150);
const LONG_POLL: Duration = Duration::from_secs(25);

/// Whether `url` is relative: no scheme and not protocol-relative. Browsers ignore tabs and
/// newlines inside URLs and read `\` like `/`, so those are normalised first.
fn is_relative_url(url: &str) -> bool {
    let url: String = url
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let url = url.trim_start_matches(|c: char| c.is_whitespace() || c.is_control());
    if url.starts_with("//") || url.starts_with("/\\") || url.starts_with('\\') {
        return false;
    }
    let head = url.split(['/', '?', '#']).next().unwrap_or_default();
    !head.contains(':')
}

/// The board-file route URL of image `src`, a path relative to a file in `dir` (`cards`, `docs`,
/// or empty for the board root). `None` when the path is absolute or climbs out of the board, so
/// the image is dropped.
fn image_url(dir: &str, src: &str) -> Option<String> {
    let clean: String = src
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let path = clean.trim().split(['?', '#']).next().unwrap_or_default();
    if path.starts_with('/') || path.contains('\\') || path.to_ascii_lowercase().contains("%5c") {
        return None;
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for segment in path.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!(
        "{}/{}",
        crate::board_files::PREFIX,
        parts.join("/")
    ))
}

/// Renders Markdown to HTML and strips everything active (scripts, event handlers,
/// `javascript:` URLs). Agents write this content, so it is never trusted.
///
/// Images with a remote `src` are dropped (a remote image leaks the viewer's address). Task-list
/// items become disabled checkboxes; any `<input>` is forced to a disabled checkbox.
#[cfg(test)]
#[must_use]
fn render_markdown(markdown: &str) -> String {
    render(markdown, None)
}

/// What a link to a card of the board shows as: a chip with the card's title and column.
struct CardInfo {
    title: String,
    /// The column's name; `None` for a card in no column of the board ("Unsorted").
    column_name: Option<String>,
    /// The resolved colour of the card's lane; `None` without a valid lane.
    lane_color: Option<String>,
}

/// The cards and docs of a board that links can point at, built once per render.
pub struct LinkIndex {
    cards: std::collections::BTreeMap<String, CardInfo>,
    docs: std::collections::BTreeMap<String, DocInfo>,
}

/// What a link to a doc of the board shows as: a chip with the doc's title and its parent's.
struct DocInfo {
    title: String,
    /// The title of the doc this one is nested under; `None` for a top-level doc.
    parent_title: Option<String>,
}

impl LinkIndex {
    /// Indexes every card (archived ones too) and every doc of `board`.
    #[must_use]
    pub fn new(board: &Board) -> Self {
        let board_view = view_with_archived(board);
        let mut cards = std::collections::BTreeMap::new();
        let in_columns = board_view
            .columns
            .iter()
            .flat_map(|c| c.cards.iter().map(move |card| (Some(c.name.clone()), card)));
        let unsorted = board_view.unsorted.iter().map(|card| (None, card));
        for (column_name, card) in in_columns.chain(unsorted) {
            let lane_color = card.lane.as_deref().and_then(|id| {
                board_view
                    .lanes
                    .iter()
                    .find(|l| l.id == id)
                    .map(|l| l.color.clone())
            });
            cards.insert(
                card.id.clone(),
                CardInfo {
                    title: card.title.clone(),
                    column_name,
                    lane_color,
                },
            );
        }
        let titles: std::collections::BTreeMap<&str, &str> = board_view
            .docs
            .iter()
            .map(|d| (d.id.as_str(), d.title.as_str()))
            .collect();
        let docs = board_view
            .docs
            .iter()
            .map(|d| {
                let parent_title = d
                    .parent
                    .as_deref()
                    .and_then(|p| titles.get(p))
                    .map(|t| (*t).to_string());
                let info = DocInfo {
                    title: d.title.clone(),
                    parent_title,
                };
                (d.id.clone(), info)
            })
            .collect();
        Self { cards, docs }
    }
}

/// How one Markdown file's links are rewritten: the index to resolve against, the directory the
/// file lives in (`cards` or `docs`), and whether headings get anchor ids.
struct LinkCtx<'a> {
    index: &'a LinkIndex,
    dir: &'static str,
    heading_ids: bool,
}

/// [`render_markdown`] for a file in `dir` (`cards` or `docs`) of a board: links to cards become
/// chips with the card's title and column (or a "missing card" chip), links to docs carry the
/// doc id (a "missing doc" chip when it does not exist), and `#fragment` links carry the
/// fragment. The viewer's script turns the `data-mb` attributes into navigation. With
/// `heading_ids`, headings get `h-<slug>` ids that fragments point at.
#[must_use]
pub fn render_with_links(
    markdown: &str,
    index: &LinkIndex,
    dir: &'static str,
    heading_ids: bool,
) -> String {
    render(
        markdown,
        Some(LinkCtx {
            index,
            dir,
            heading_ids,
        }),
    )
}

/// Escapes `text` for use in HTML text and double-quoted attributes.
fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Gives every heading an id `h-<slug>`, numbered (`-1`, `-2`) when the slug repeats; a heading
/// without letters or digits gets none.
fn add_heading_ids(events: Vec<pulldown_cmark::Event<'_>>) -> Vec<pulldown_cmark::Event<'_>> {
    use pulldown_cmark::{Event, Tag, TagEnd};
    let mut out = Vec::with_capacity(events.len());
    let mut used: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut iter = events.into_iter();
    while let Some(event) = iter.next() {
        let Event::Start(Tag::Heading {
            level,
            id,
            classes,
            attrs,
        }) = event
        else {
            out.push(event);
            continue;
        };
        let mut inner = Vec::new();
        let mut text = String::new();
        for next in iter.by_ref() {
            let end = matches!(next, Event::End(TagEnd::Heading(_)));
            if let Event::Text(t) | Event::Code(t) = &next {
                text.push_str(t);
            }
            inner.push(next);
            if end {
                break;
            }
        }
        let base = slug(&text);
        let id = if base.is_empty() {
            id
        } else {
            let mut unique = base.clone();
            let mut n = 0_usize;
            while !used.insert(unique.clone()) {
                n += 1;
                unique = format!("{base}-{n}");
            }
            Some(format!("h-{unique}").into())
        };
        out.push(Event::Start(Tag::Heading {
            level,
            id,
            classes,
            attrs,
        }));
        out.extend(inner);
    }
    out
}

/// What to do with one Markdown link.
enum LinkAction {
    /// Leave it as written.
    Keep,
    /// Replace the opening tag with this HTML; the link text and `</a>` stay.
    Open(String),
    /// Replace the whole link, text included, with this HTML.
    Replace(String),
}

fn missing_chip(what: &str, id: &str) -> LinkAction {
    LinkAction::Replace(format!(
        "<span class=\"mb-chip mb-missing\">missing {what}: {}</span>",
        escape_html(id)
    ))
}

fn card_chip(id: &str, info: &CardInfo) -> LinkAction {
    let color = info.lane_color.as_deref().unwrap_or("slate");
    LinkAction::Replace(format!(
        "<a href=\"#card={id}\" data-mb=\"card\" data-id=\"{id}\" class=\"mb-chip lane-c-{color}\">\
         <span class=\"mb-dot\"></span><span class=\"mb-title\">{title}</span>\
         <span class=\"mb-sep\">\u{b7}</span><span class=\"mb-col\">{column}</span></a>",
        id = escape_html(id),
        color = escape_html(color),
        title = escape_html(&info.title),
        column = escape_html(info.column_name.as_deref().unwrap_or("Unsorted")),
    ))
}

fn doc_chip(id: &str, fragment: &str, info: &DocInfo) -> LinkAction {
    LinkAction::Replace(doc_chip_html(id, fragment, info))
}

fn doc_chip_html(id: &str, fragment: &str, info: &DocInfo) -> String {
    let parent = info.parent_title.as_deref().map_or_else(String::new, |p| {
        format!(
            "<span class=\"mb-sep\">\u{b7}</span><span class=\"mb-col\">{}</span>",
            escape_html(p)
        )
    });
    format!(
        "<a href=\"#doc={id}\" data-mb=\"doc\" data-id=\"{id}\" data-frag=\"{frag}\" class=\"mb-chip mb-doc\">\
         <span class=\"mb-icon\"></span><span class=\"mb-title\">{title}</span>{parent}</a>",
        id = escape_html(id),
        frag = escape_html(fragment),
        title = escape_html(&info.title),
    )
}

fn link_action(dest: &str, ctx: &LinkCtx<'_>) -> LinkAction {
    let (path, fragment) = match dest.split_once('#') {
        Some((path, fragment)) => (path, slug(fragment)),
        None => (dest, String::new()),
    };
    if path.is_empty() {
        return if fragment.is_empty() {
            LinkAction::Keep
        } else {
            LinkAction::Open(format!(
                "<a href=\"#\" data-mb=\"frag\" data-frag=\"{}\">",
                escape_html(&fragment)
            ))
        };
    }
    match markban_core::links::resolve(ctx.dir, path) {
        None => LinkAction::Keep,
        Some((markban_core::links::RefKind::Card, id)) => match ctx.index.cards.get(&id) {
            Some(info) => card_chip(&id, info),
            None => missing_chip("card", &id),
        },
        Some((markban_core::links::RefKind::Doc, id)) => match ctx.index.docs.get(&id) {
            Some(info) => doc_chip(&id, &fragment, info),
            None => missing_chip("doc", &id),
        },
    }
}

/// Rewrites the links of an event stream (see [`render_with_links`]).
fn rewrite_links<'a>(
    events: Vec<pulldown_cmark::Event<'a>>,
    ctx: &LinkCtx<'_>,
) -> Vec<pulldown_cmark::Event<'a>> {
    use pulldown_cmark::{Event, Tag, TagEnd};
    let mut out = Vec::with_capacity(events.len());
    let mut iter = events.into_iter();
    while let Some(event) = iter.next() {
        let Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) = event
        else {
            out.push(event);
            continue;
        };
        match link_action(&dest_url, ctx) {
            LinkAction::Keep => out.push(Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            })),
            LinkAction::Open(html) => out.push(Event::InlineHtml(html.into())),
            LinkAction::Replace(html) => {
                for next in iter.by_ref() {
                    if matches!(next, Event::End(TagEnd::Link)) {
                        break;
                    }
                }
                out.push(Event::InlineHtml(html.into()));
            }
        }
    }
    out
}

fn render(markdown: &str, links: Option<LinkCtx<'_>>) -> String {
    let image_dir = links.as_ref().map_or("", |ctx| ctx.dir);
    let mut html = String::new();
    let options = pulldown_cmark::Options::ENABLE_TASKLISTS
        | pulldown_cmark::Options::ENABLE_TABLES
        | pulldown_cmark::Options::ENABLE_STRIKETHROUGH;
    let parser = pulldown_cmark::Parser::new_ext(markdown, options);
    match links {
        Some(ctx) => {
            let mut events: Vec<_> = parser.collect();
            if ctx.heading_ids {
                events = add_heading_ids(events);
            }
            let events = rewrite_links(events, &ctx);
            pulldown_cmark::html::push_html(&mut html, HighlightFences::new(events.into_iter()));
        }
        None => pulldown_cmark::html::push_html(&mut html, HighlightFences::new(parser)),
    }
    let mut sanitizer = ammonia::Builder::default();
    sanitizer
        .add_tags(["input"])
        .add_tag_attributes("input", ["checked"])
        .add_tag_attributes("span", ["class"])
        .add_tag_attributes("code", ["class"])
        .add_tag_attributes("a", ["class", "data-mb", "data-id", "data-frag"])
        .add_tag_attributes("h1", ["id"])
        .add_tag_attributes("h2", ["id"])
        .add_tag_attributes("h3", ["id"])
        .add_tag_attributes("h4", ["id"])
        .add_tag_attributes("h5", ["id"])
        .add_tag_attributes("h6", ["id"])
        .set_tag_attribute_value("input", "type", "checkbox")
        .set_tag_attribute_value("input", "disabled", "")
        .attribute_filter(|element, attribute, value| {
            if element == "img" && attribute == "src" {
                // Remote images are dropped; a relative one is served from the board directory.
                is_relative_url(value)
                    .then(|| image_url(image_dir, value))
                    .flatten()
                    .map(Into::into)
            } else if attribute == "id" {
                // Only the heading anchors this module makes; any other id could clobber the page.
                value.starts_with("h-").then(|| value.into())
            } else if attribute == "class" {
                let prefixes: &[&str] = match element {
                    "span" => &["hl-", "mb-"],
                    "code" => &["language-"],
                    "a" => &["mb-", "lane-c-"],
                    _ => return None,
                };
                let kept: Vec<&str> = value
                    .split_whitespace()
                    .filter(|token| prefixes.iter().any(|p| token.starts_with(p)))
                    .collect();
                (!kept.is_empty()).then(|| kept.join(" ").into())
            } else {
                Some(value.into())
            }
        });
    sanitizer.clean(&html).to_string()
}

fn syntax_set() -> &'static syntect::parsing::SyntaxSet {
    static SET: OnceLock<syntect::parsing::SyntaxSet> = OnceLock::new();
    SET.get_or_init(syntect::parsing::SyntaxSet::load_defaults_newlines)
}

/// Highlights `code` as `lang` (first word of a fence info string) into class-annotated HTML,
/// or `None` when the language is unknown or highlighting fails.
fn highlight_fence(lang: &str, code: &str) -> Option<String> {
    use syntect::html::{ClassStyle, ClassedHTMLGenerator};
    use syntect::util::LinesWithEndings;
    let word = lang.split_whitespace().next()?;
    let token = match word.to_ascii_lowercase().as_str() {
        "ts" | "tsx" | "typescript" | "jsx" => "js".to_string(),
        "svelte" | "vue" => "html".to_string(),
        "sh" | "zsh" | "shell" => "bash".to_string(),
        other => other.to_string(),
    };
    let set = syntax_set();
    let syntax = set.find_syntax_by_token(&token).or_else(|| {
        (token == "bash")
            .then(|| set.find_syntax_by_token("sh"))
            .flatten()
    })?;
    let mut generator = ClassedHTMLGenerator::new_with_class_style(
        syntax,
        set,
        ClassStyle::SpacedPrefixed { prefix: "hl-" },
    );
    for line in LinesWithEndings::from(code) {
        generator
            .parse_html_for_line_which_includes_newline(line)
            .ok()?;
    }
    let body = generator.finalize();
    let class = if word
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '+' | '-'))
    {
        format!(" class=\"language-{word}\"")
    } else {
        String::new()
    };
    Some(format!("<pre><code{class}>{body}</code></pre>\n"))
}

/// Event adapter that replaces fenced code blocks of a known language with highlighted HTML.
/// Everything else passes through for pulldown-cmark to render.
struct HighlightFences<'a, I: Iterator<Item = pulldown_cmark::Event<'a>>> {
    inner: I,
    pending: std::collections::VecDeque<pulldown_cmark::Event<'a>>,
}

impl<'a, I: Iterator<Item = pulldown_cmark::Event<'a>>> HighlightFences<'a, I> {
    fn new(inner: I) -> Self {
        Self {
            inner,
            pending: std::collections::VecDeque::new(),
        }
    }
}

impl<'a, I: Iterator<Item = pulldown_cmark::Event<'a>>> Iterator for HighlightFences<'a, I> {
    type Item = pulldown_cmark::Event<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
        if let Some(event) = self.pending.pop_front() {
            return Some(event);
        }
        let event = self.inner.next()?;
        let Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(lang))) = &event else {
            return Some(event);
        };
        let lang = lang.clone();
        let mut code = String::new();
        let mut buffered = vec![event];
        for next in self.inner.by_ref() {
            let end = matches!(next, Event::End(TagEnd::CodeBlock));
            if let Event::Text(text) = &next {
                code.push_str(text);
            }
            buffered.push(next);
            if end {
                break;
            }
        }
        match highlight_fence(&lang, &code) {
            Some(html) => Some(Event::Html(html.into())),
            None => {
                self.pending.extend(buffered);
                self.pending.pop_front()
            }
        }
    }
}

type BoardDebouncer = Debouncer<notify::RecommendedWatcher, RecommendedCache>;

/// The directories next to `board.md` that hold board files.
const WATCHED_DIRS: [&str; 2] = ["cards", "docs"];

/// Watches a board directory and bumps a revision on every change to `board.md`, `cards/*.md` or
/// `docs/*.md`.
///
/// Only the board directory, `cards/` and `docs/` are watched, both non-recursively: a board may live at
/// a repository root next to `.git/` and `target/`, which must not cost watches or churn.
pub struct Watcher {
    debouncer: Arc<Mutex<BoardDebouncer>>,
    watched: Arc<Mutex<Vec<PathBuf>>>,
    root: PathBuf,
    tx: Arc<watch::Sender<u64>>,
}

impl Watcher {
    /// Starts watching `dir`. The revision starts at 1.
    ///
    /// # Errors
    /// A message when the directory cannot be watched.
    pub fn start(dir: &Path) -> Result<(Self, watch::Receiver<u64>), String> {
        let (tx, rx) = watch::channel(1_u64);
        let tx = Arc::new(tx);
        let root = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
        let (dirs_tx, dirs_rx) = std::sync::mpsc::channel::<&'static str>();
        let handler = {
            let root = root.clone();
            let tx = Arc::clone(&tx);
            move |result: DebounceEventResult| {
                let relevant = match &result {
                    Ok(events) => {
                        for name in WATCHED_DIRS {
                            let dir = root.join(name);
                            if events
                                .iter()
                                .any(|e| e.kind.is_create() && e.paths.contains(&dir))
                            {
                                let _ = dirs_tx.send(name);
                            }
                        }
                        events.iter().any(|event| {
                            !event.kind.is_access()
                                && event.paths.iter().any(|p| is_board_path(&root, p))
                        })
                    }
                    Err(_) => true,
                };
                if relevant {
                    tx.send_modify(|rev| *rev += 1);
                }
            }
        };
        let mut debouncer = new_debouncer(DEBOUNCE, None, handler)
            .map_err(|e| format!("cannot start the file watcher: {e}"))?;
        debouncer
            .watch(&root, RecursiveMode::NonRecursive)
            .map_err(|e| format!("cannot watch '{}': {e}", root.display()))?;
        let watcher = Self {
            debouncer: Arc::new(Mutex::new(debouncer)),
            watched: Arc::new(Mutex::new(vec![root.clone()])),
            root,
            tx,
        };
        watcher.ensure_dirs();
        // A `cards/` or `docs/` that appears after the start is watched as soon as its create event arrives.
        // The thread holds only a weak reference, so dropping the watcher stops everything.
        let debouncer = Arc::downgrade(&watcher.debouncer);
        let (watched, root, tx) = (
            Arc::clone(&watcher.watched),
            watcher.root.clone(),
            Arc::clone(&watcher.tx),
        );
        std::thread::spawn(move || {
            while let Ok(name) = dirs_rx.recv() {
                let Some(debouncer) = debouncer.upgrade() else {
                    break;
                };
                add_dir_watch(&debouncer, &watched, &root, &tx, name);
            }
        });
        Ok((watcher, rx))
    }

    /// Adds the `cards/` and `docs/` watches when they are missing and the directories exist.
    /// Cheap to call often.
    pub fn ensure_dirs(&self) {
        for name in WATCHED_DIRS {
            add_dir_watch(&self.debouncer, &self.watched, &self.root, &self.tx, name);
        }
    }

    /// The directories currently watched (all non-recursively).
    #[cfg(test)]
    #[must_use]
    pub fn watched(&self) -> Vec<PathBuf> {
        self.watched.lock().map(|w| w.clone()).unwrap_or_default()
    }
}

/// Watches `<root>/<name>` non-recursively unless it already is, then bumps the revision: files
/// written before the watch existed would otherwise go unseen.
fn add_dir_watch(
    debouncer: &Mutex<BoardDebouncer>,
    watched: &Mutex<Vec<PathBuf>>,
    root: &Path,
    tx: &watch::Sender<u64>,
    name: &str,
) {
    let cards = root.join(name);
    let (Ok(mut watched), Ok(mut debouncer)) = (watched.lock(), debouncer.lock()) else {
        return;
    };
    if watched.contains(&cards) {
        return;
    }
    if debouncer.watch(&cards, RecursiveMode::NonRecursive).is_ok() {
        watched.push(cards);
        tx.send_modify(|rev| *rev += 1);
    }
}

/// Whether a changed path belongs to the board: `board.md`, `cards/` or `docs/`, or a `.md` file
/// directly in `cards/` or `docs/`.
fn is_board_path(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    let mut parts = relative.components().map(|c| c.as_os_str());
    match (parts.next(), parts.next(), parts.next()) {
        (Some(first), None, _) => first == "board.md" || first == "cards" || first == "docs",
        (Some(first), Some(name), None) => {
            (first == "cards" || first == "docs")
                && Path::new(name).extension().is_some_and(|e| e == "md")
        }
        _ => false,
    }
}

/// Extra allowed hosts from `MARKBAN_ALLOWED_HOSTS`, read once.
fn extra_hosts() -> &'static [String] {
    static EXTRA: OnceLock<Vec<String>> = OnceLock::new();
    EXTRA.get_or_init(|| parse_hosts(&std::env::var("MARKBAN_ALLOWED_HOSTS").unwrap_or_default()))
}

/// Middleware: answers 403 unless the request's `Host` is allowed (see [`host_allowed`]).
/// `/healthz` is exempt: it reveals nothing, and container health checks reach it under
/// whatever host name the container itself uses.
pub async fn host_guard(request: Request, next: Next) -> Response {
    if request.uri().path() == "/healthz"
        || request_host(&request).is_some_and(|h| host_allowed(&h, extra_hosts()))
    {
        next.run(request).await
    } else {
        (
            StatusCode::FORBIDDEN,
            "forbidden: unknown Host header; set MARKBAN_ALLOWED_HOSTS to allow it\n",
        )
            .into_response()
    }
}

/// Middleware for the local viewer (`markban view`): answers 403 unless the `Host` is
/// `localhost`, `127.0.0.1` or `[::1]` (any port). Unlike [`host_guard`] it ignores
/// `MARKBAN_ALLOWED_HOSTS`, so a stray variable cannot lock the owner out.
pub async fn local_host_guard(request: Request, next: Next) -> Response {
    if request.uri().path() == "/healthz"
        || request_host(&request).is_some_and(|h| host_allowed(&h, &[]))
    {
        next.run(request).await
    } else {
        (StatusCode::FORBIDDEN, "forbidden: unknown Host header\n").into_response()
    }
}

/// Returns the value in `cell`, creating it with `make` first when it is empty. A failure is
/// returned but not stored, so the next call tries again.
fn init_or_retry<T>(
    cell: &OnceLock<T>,
    make: impl FnOnce() -> Result<T, String>,
) -> Result<&T, String> {
    if let Some(value) = cell.get() {
        return Ok(value);
    }
    // Losing a race just drops this value; the winner's stays.
    let _ = cell.set(make()?);
    cell.get().ok_or_else(|| "state is unavailable".to_string())
}

pub struct State {
    dir: PathBuf,
    rx: watch::Receiver<u64>,
    watcher: Watcher,
}

static STATE: OnceLock<State> = OnceLock::new();

/// The board directory inside the git clone (`MARKBAN_GIT_URL`), or the one given to [`use_board`].
static GIT_BOARD: OnceLock<PathBuf> = OnceLock::new();

/// With `MARKBAN_GIT_URL` set: clones (or updates) the repository once, then keeps it in sync
/// in the background. A failed first sync is logged and retried; the server still starts.
///
/// # Errors
/// A message when the git settings are invalid.
pub fn start_git() -> Result<(), String> {
    let Some(source) = crate::git::GitSource::from_env()? else {
        return Ok(());
    };
    let _ = GIT_BOARD.set(source.board_dir());
    if let Err(e) = source.sync() {
        eprintln!("markban: git sync failed, retrying: {e}");
    }
    crate::git::spawn(source);
    Ok(())
}

/// Makes `dir` the board the viewer shows, instead of `MARKBAN_BOARD`. Call it once, before the
/// first request; a later call changes nothing.
pub fn use_board(dir: PathBuf) {
    let _ = GIT_BOARD.set(dir);
}

/// Probes `GET /healthz` on this host's `PORT` (default 8080). True when it answers `ok`.
#[must_use]
pub fn healthcheck() -> bool {
    use std::io::{Read, Write};
    let port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(8080);
    let timeout = Some(Duration::from_secs(3));
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(3)) else {
        return false;
    };
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);
    if stream
        .write_all(b"GET /healthz HTTP/1.0\r\nHost: localhost\r\n\r\n")
        .is_err()
    {
        return false;
    }
    let mut answer = String::new();
    let _ = stream.take(4096).read_to_string(&mut answer);
    answer.split_whitespace().nth(1) == Some("200") && answer.ends_with("ok")
}

/// The shared state; created on first use from the git clone (`MARKBAN_GIT_URL`) or else
/// `MARKBAN_BOARD` (default: current directory).
/// A failed start is not cached: the next request tries again.
///
/// # Errors
/// A message when the watcher cannot start.
pub fn state() -> Result<&'static State, String> {
    let state = init_or_retry(&STATE, || {
        let dir = GIT_BOARD.get().cloned().unwrap_or_else(|| {
            std::env::var_os("MARKBAN_BOARD").map_or_else(|| PathBuf::from("."), PathBuf::from)
        });
        let (watcher, rx) = Watcher::start(&dir)?;
        Ok(State { dir, rx, watcher })
    })?;
    // A `cards/` or `docs/` that was missing at the start is picked up on the next request.
    state.watcher.ensure_dirs();
    Ok(state)
}

fn failed_view(message: String) -> BoardView {
    BoardView {
        title: String::new(),
        description: String::new(),
        rules: Vec::new(),
        columns: Vec::new(),
        lanes: Vec::new(),
        unsorted: Vec::new(),
        archived: Vec::new(),
        docs: Vec::new(),
        key_docs: Vec::new(),
        diagnostics: vec![Diagnostic::new(Code::E001, ".", None, message)],
    }
}

/// Loads the board in `dir` as a view, with the fingerprint of every active card's file (the
/// viewer's "changed since you last looked"). Problems become diagnostics; this never fails.
#[must_use]
pub fn load_view(dir: &Path) -> (BoardView, Revs) {
    match markban_core::fs::load(dir) {
        Ok((Some(board), _)) => {
            let revs = board
                .cards
                .iter()
                .filter(|(_, card)| !card.is_archived())
                .map(|(id, card)| {
                    (
                        id.clone(),
                        markban_core::label::fingerprint(&card.to_bytes()),
                    )
                })
                .collect();
            (view_with_archived(&board), revs)
        }
        Ok((None, diagnostics)) => (
            BoardView {
                diagnostics,
                ..failed_view(String::new())
            },
            Revs::new(),
        ),
        Err(e) => (failed_view(e.to_string()), Revs::new()),
    }
}

/// The name of the column that card `id` belongs to, or "Unsorted". The card's own `column`
/// key decides, so an archived card (absent from the view's columns) still shows its column.
fn column_name(board: &Board, id: &str) -> String {
    let Some(card) = board.cards.get(id) else {
        return "Unsorted".to_string();
    };
    let given = card
        .get("column")
        .and_then(Result::ok)
        .filter(|c| !c.is_empty());
    match given {
        Some(column) => view(board)
            .columns
            .into_iter()
            .find(|c| c.id == column)
            .map_or_else(|| "Unsorted".to_string(), |c| c.name),
        None => "Unsorted".to_string(),
    }
}

/// The `(name, color)` of the lane of card `id`; `None` when it has no lane or one the board lacks.
fn lane_of(board: &Board, id: &str) -> Option<(String, String)> {
    let lane = board
        .cards
        .get(id)?
        .get("lane")
        .and_then(Result::ok)
        .filter(|l| !l.is_empty())?;
    view(board)
        .lanes
        .into_iter()
        .find(|l| l.id == lane)
        .map(|l| (l.name, l.color))
}

/// Loads one card of the board in `dir` with its description rendered to sanitised HTML.
///
/// # Errors
/// A message when the board or the card cannot be read.
pub fn load_card(dir: &Path, id: &str) -> Result<CardDetail, String> {
    let (board, _) = markban_core::fs::load(dir).map_err(|e| e.to_string())?;
    let board = board.ok_or_else(|| "board.md is missing or unusable".to_string())?;
    let card = board
        .cards
        .get(id)
        .ok_or_else(|| format!("no card with id '{id}'"))?;
    let text = |key: &str| card.get(key).and_then(Result::ok).unwrap_or_default();
    let column = column_name(&board, id);
    let title = Some(text("title"))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| id.to_string());
    let lane = lane_of(&board, id);
    let board_view = view(&board);
    let lane_info = |lane_id: &str| {
        board_view
            .lanes
            .iter()
            .find(|l| l.id == lane_id)
            .map(|l| (l.name.clone(), l.color.clone()))
    };
    let labels = markban_core::label::parse_labels(&text("labels"))
        .into_iter()
        .map(|l| {
            let color = markban_core::label::label_color(&l).to_string();
            (l, color)
        })
        .collect();
    Ok(CardDetail {
        id: id.to_string(),
        title,
        column,
        lane_color: lane.as_ref().map(|(_, color)| color.clone()),
        lane: lane.map(|(name, _)| name),
        html: render_with_links(&card.body, &LinkIndex::new(&board), "cards", false),
        archived: card.is_archived(),
        labels,
        for_lane: lane_info(&text("for")),
        referenced_in: markban_core::view::card(&board, id)
            .map(|c| c.referenced_in)
            .unwrap_or_default(),
    })
}

/// Loads one doc of the board in `dir` with its body rendered to sanitised HTML.
///
/// # Errors
/// A message when the board or the doc cannot be read.
pub fn load_doc(dir: &Path, id: &str) -> Result<DocDetail, String> {
    let (board, _) = markban_core::fs::load(dir).map_err(|e| e.to_string())?;
    let board = board.ok_or_else(|| "board.md is missing or unusable".to_string())?;
    let doc =
        markban_core::view::doc(&board, id).ok_or_else(|| format!("no doc with id '{id}'"))?;
    Ok(DocDetail {
        id: doc.id,
        title: doc.title,
        ancestors: doc.ancestors,
        children: doc.children,
        html: render_with_links(&doc.body, &LinkIndex::new(&board), "docs", true),
    })
}

/// The hits of the words of `query` (split on ASCII whitespace) in the board in `dir`. A query
/// without terms, or a board that cannot be read, gives empty results: search is a read, never
/// a diagnostic.
///
/// # Errors
/// One line when the query has more than 32 distinct words or a word over 256 bytes.
pub fn load_search(dir: &Path, query: &str) -> Result<SearchResults, String> {
    let terms: Vec<String> = query.split_ascii_whitespace().map(str::to_string).collect();
    match markban_core::fs::load(dir) {
        Ok((Some(board), _)) => {
            markban_core::search::search(&board, &terms).map_err(|e| e.to_string())
        }
        _ => markban_core::search::check_terms(&terms)
            .map(|()| SearchResults {
                cards: Vec::new(),
                columns: Vec::new(),
                docs: Vec::new(),
                board: false,
            })
            .map_err(|e| e.to_string()),
    }
}

impl State {
    /// The board directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    #[must_use]
    pub fn board_view(&self) -> BoardView {
        load_view(&self.dir).0
    }

    /// Whether the board lives in a git work tree with at least one commit.
    pub async fn history_available(&self) -> bool {
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || crate::history::head_sha(&dir).is_some())
            .await
            .unwrap_or(false)
    }

    /// The board's git history (empty without git). Runs on the blocking pool.
    pub async fn history(&self) -> Vec<HistoryCommit> {
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || crate::history::history(&dir).as_ref().clone())
            .await
            .unwrap_or_default()
    }

    /// The git history of one card, at most 20 commits.
    pub async fn card_history(&self, id: &str) -> Vec<HistoryCommit> {
        crate::history::card_history(&self.history().await, id)
    }

    /// # Errors
    /// A message when the board or the card cannot be read.
    pub fn card(&self, id: &str) -> Result<CardDetail, String> {
        load_card(&self.dir, id)
    }

    /// # Errors
    /// A message when the board or the doc cannot be read.
    pub fn doc(&self, id: &str) -> Result<DocDetail, String> {
        load_doc(&self.dir, id)
    }

    /// Waits until the revision differs from `since` (at most 25 s), then returns it with the board.
    pub async fn wait_for_change(&self, since: u64) -> (u64, BoardView, Revs) {
        let mut rx = self.rx.clone();
        let _ = tokio::time::timeout(LONG_POLL, rx.wait_for(|rev| *rev != since)).await;
        let rev = *rx.borrow();
        let (view, revs) = load_view(&self.dir);
        (rev, view, revs)
    }

    /// Searches the watched board for the words of `query`. The file work
    /// runs on the blocking pool, never on the async workers.
    ///
    /// # Errors
    /// A message when the query is over the limits or the request fails on the server.
    pub async fn search(&self, query: &str) -> Result<SearchResults, String> {
        let dir = self.dir.clone();
        let query = query.to_string();
        tokio::task::spawn_blocking(move || load_search(&dir, &query))
            .await
            .map_err(|e| format!("the request failed on the server: {e}"))?
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)] // tests may expect
mod tests {
    use super::*;

    fn heading_ids_of(md: &str) -> Vec<String> {
        use pulldown_cmark::{Event, Parser, Tag};
        add_heading_ids(Parser::new(md).collect())
            .into_iter()
            .filter_map(|e| match e {
                Event::Start(Tag::Heading { id, .. }) => id.map(|i| i.to_string()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn heading_ids_stay_unique_when_a_suffix_collides() {
        let ids = heading_ids_of("## A\n\n## A\n\n## A 1\n\n## A\n");
        assert_eq!(ids, ["h-a", "h-a-1", "h-a-1-1", "h-a-2"]);
    }

    async fn guarded_status(path: &str, host: &str) -> StatusCode {
        use dioxus::server::axum::Router;
        use dioxus::server::axum::body::Body;
        use dioxus::server::axum::routing::get;
        use tower::ServiceExt;
        let app = Router::new()
            .route("/", get(|| async { "the board" }))
            .route("/healthz", get(|| async { "ok" }))
            .layer(dioxus::server::axum::middleware::from_fn(host_guard));
        let request = Request::builder()
            .uri(path)
            .header("host", host)
            .body(Body::empty())
            .expect("request");
        app.oneshot(request).await.expect("infallible").status()
    }

    #[tokio::test]
    async fn healthz_ignores_the_host_guard_but_pages_do_not() {
        assert_eq!(
            guarded_status("/healthz", "evil.example").await,
            StatusCode::OK
        );
        assert_eq!(
            guarded_status("/", "evil.example").await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(guarded_status("/", "127.0.0.1:8080").await, StatusCode::OK);
    }

    #[test]
    fn strips_script_tags() {
        let html = render_markdown("hello <script>alert(1)</script> world");
        assert!(!html.contains("script"), "{html}");
        assert!(!html.contains("alert"), "{html}");
        assert!(html.contains("hello"));
    }

    #[test]
    fn strips_javascript_links() {
        let html =
            render_markdown("[x](javascript:alert(1)) and <a href=\"javascript:alert(2)\">y</a>");
        assert!(!html.contains("javascript"), "{html}");
    }

    #[test]
    fn strips_event_handlers() {
        let html = render_markdown("<img src=x onerror=\"alert(1)\">");
        assert!(!html.contains("onerror"), "{html}");
    }

    #[test]
    fn keeps_normal_markdown() {
        let html = render_markdown("# Title\n\n- a\n- [b](https://example.com)");
        assert!(html.contains("<h1>Title</h1>"), "{html}");
        assert!(html.contains("<li>a</li>"), "{html}");
        assert!(html.contains("href=\"https://example.com\""), "{html}");
    }

    #[test]
    fn remote_images_are_dropped() {
        for md in [
            "![x](https://example.com/p.png)",
            "<img src=\"//evil.example/p.png\">",
            "<img src=\"/\\evil.example/p.png\">",
            "<img src=\"data:image/png;base64,AAAA\">",
            "<img src=\"HTTP://evil.example/p.png\">",
        ] {
            let html = render_markdown(md);
            assert!(!html.contains("evil.example"), "{md}: {html}");
            assert!(!html.contains("example.com"), "{md}: {html}");
            assert!(!html.contains("data:"), "{md}: {html}");
        }
    }

    fn images(md: &str, dir: &'static str) -> String {
        let (_dir, index) = docs_index();
        render_with_links(md, &index, dir, false)
    }

    #[test]
    fn relative_images_point_at_the_board_file_route() {
        let html = images("![FigCraft](../assets/ai-304/p-2560.png)", "cards");
        assert!(
            html.contains("src=\"/board-files/assets/ai-304/p-2560.png\""),
            "{html}"
        );
        let html = images("![x](pics/p.png)", "docs");
        assert!(
            html.contains("src=\"/board-files/docs/pics/p.png\""),
            "{html}"
        );
        let html = images("![x](./a/../b.png?v=1#f)", "docs");
        assert!(html.contains("src=\"/board-files/docs/b.png\""), "{html}");
        let html = images("<img src=\"../assets/x.png\" alt=\"y\">", "cards");
        assert!(html.contains("src=\"/board-files/assets/x.png\""), "{html}");
    }

    #[test]
    fn images_outside_the_board_or_remote_stay_dropped_when_rendered_with_links() {
        for md in [
            "![x](../../etc/p.png)",
            "![x](../../../p.png)",
            "![x](/etc/p.png)",
            "![x](..\\p.png)",
            "![x](https://example.com/p.png)",
            "![x](//evil.example/p.png)",
            "![x](data:image/png;base64,AAAA)",
        ] {
            let html = images(md, "cards");
            assert!(!html.contains("src="), "{md}: {html}");
        }
    }

    #[test]
    fn task_lists_render_as_disabled_checkboxes() {
        let html = render_markdown("- [x] done\n- [ ] open\n");
        assert_eq!(html.matches("<input").count(), 2, "{html}");
        assert_eq!(html.matches("type=\"checkbox\"").count(), 2, "{html}");
        assert_eq!(html.matches("disabled").count(), 2, "{html}");
        assert_eq!(html.matches("checked").count(), 1, "{html}");
    }

    #[test]
    fn raw_inputs_become_disabled_checkboxes_only() {
        let html = render_markdown("<input type=\"text\" name=\"q\" value=\"v\" onfocus=\"x()\">");
        assert!(html.contains("type=\"checkbox\""), "{html}");
        assert!(html.contains("disabled"), "{html}");
        assert!(!html.contains("text"), "{html}");
        assert!(!html.contains("name="), "{html}");
        assert!(!html.contains("onfocus"), "{html}");
    }

    #[test]
    fn failed_setup_is_retried_not_cached() {
        let cell = OnceLock::new();
        assert!(init_or_retry(&cell, || Err::<u32, _>("boom".to_string())).is_err());
        assert_eq!(init_or_retry(&cell, || Ok(7)).copied(), Ok(7));
        // Once set, the value stays and `make` is not called again.
        assert_eq!(
            init_or_retry(&cell, || Err("must not run".to_string())).copied(),
            Ok(7)
        );
    }

    #[test]
    fn only_board_files_count_as_board_paths() {
        let root = Path::new("/b");
        for yes in ["/b/board.md", "/b/cards", "/b/cards/a.md"] {
            assert!(is_board_path(root, Path::new(yes)), "{yes}");
        }
        for no in [
            "/b",
            "/b/notes.md",
            "/b/cards/a.txt",
            "/b/cards/sub/a.md",
            "/b/.git/HEAD",
            "/b/target/x.md",
            "/elsewhere/board.md",
        ] {
            assert!(!is_board_path(root, Path::new(no)), "{no}");
        }
    }

    #[test]
    fn card_detail_shows_the_column_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("board.md"),
            "---\nmarkban: 0.1\ncolumns:\n  - id: todo\n    name: To do\n---\n",
        )
        .expect("board");
        std::fs::create_dir(dir.path().join("cards")).expect("cards");
        std::fs::write(
            dir.path().join("cards/a.md"),
            "---\ntitle: A\ncolumn: todo\norder: 1000\n---\n",
        )
        .expect("a");
        std::fs::write(
            dir.path().join("cards/lost.md"),
            "---\ntitle: L\ncolumn: gone\n---\n",
        )
        .expect("lost");
        assert_eq!(load_card(dir.path(), "a").expect("a").column, "To do");
        assert_eq!(load_card(dir.path(), "lost").expect("l").column, "Unsorted");
    }

    #[test]
    fn card_detail_shows_the_lane_name_only_for_a_valid_lane() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("board.md"),
            "---\nmarkban: 0.1\ncolumns:\n  - id: todo\n    name: To do\nlanes:\n  - id: ux\n    name: User experience\n---\n",
        )
        .expect("board");
        std::fs::create_dir(dir.path().join("cards")).expect("cards");
        for (file, fm) in [
            ("a", "title: A\ncolumn: todo\nlane: ux\n"),
            ("b", "title: B\ncolumn: todo\nlane: ghost\n"),
            ("c", "title: C\ncolumn: todo\n"),
            ("d", "title: D\ncolumn: todo\nlane: ux\narchived: true\n"),
        ] {
            std::fs::write(
                dir.path().join(format!("cards/{file}.md")),
                format!("---\n{fm}---\n"),
            )
            .expect("card");
        }
        let lane = |id| load_card(dir.path(), id).expect("card").lane;
        assert_eq!(
            load_card(dir.path(), "a").expect("a").lane_color.as_deref(),
            Some("blue")
        );
        assert_eq!(load_card(dir.path(), "b").expect("b").lane_color, None);
        assert_eq!(lane("a").as_deref(), Some("User experience"));
        assert_eq!(lane("b"), None);
        assert_eq!(lane("c"), None);
        assert_eq!(lane("d").as_deref(), Some("User experience"));
        let (view, _) = load_view(dir.path());
        assert_eq!(view.lanes.len(), 1);
        assert_eq!(
            view.columns[0]
                .cards
                .iter()
                .find(|c| c.id == "b")
                .expect("b")
                .lane,
            None
        );
    }

    #[test]
    fn an_archived_card_keeps_its_column_and_reports_the_flag() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("board.md"),
            "---\nmarkban: 0.1\ncolumns:\n  - id: todo\n    name: To do\n---\n",
        )
        .expect("board");
        std::fs::create_dir(dir.path().join("cards")).expect("cards");
        std::fs::write(
            dir.path().join("cards/a.md"),
            "---\ntitle: A\ncolumn: todo\narchived: true\n---\n",
        )
        .expect("a");
        let detail = load_card(dir.path(), "a").expect("a");
        assert!(detail.archived);
        assert_eq!(detail.column, "To do");
    }

    #[test]
    fn load_view_keeps_archived_cards_in_their_column_marked() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("board.md"),
            "---\nmarkban: 0.1\ncolumns:\n  - id: todo\n    name: To do\n---\n",
        )
        .expect("board");
        std::fs::create_dir(dir.path().join("cards")).expect("cards");
        std::fs::write(
            dir.path().join("cards/a.md"),
            "---\ntitle: A\ncolumn: todo\norder: 1000\narchived: true\n---\n",
        )
        .expect("a");
        let (view, _) = load_view(dir.path());
        let cards = &view.columns.first().expect("column").cards;
        assert_eq!(cards.len(), 1);
        assert!(cards.first().expect("card").archived);
        assert!(view.archived.is_empty());
    }

    #[test]
    fn revs_follow_card_content_and_skip_archived_cards() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("cards")).expect("cards");
        std::fs::write(
            dir.path().join("board.md"),
            "---\nmarkban: 0.1\ntitle: T\ncolumns:\n  - id: todo\n    name: Todo\nlanes:\n  - id: product\n    name: Product\n---\n",
        )
        .expect("board");
        let card = |name: &str, text: &str| {
            std::fs::write(dir.path().join(format!("cards/{name}.md")), text).expect("card");
        };
        card(
            "a",
            "---\ntitle: A\ncolumn: todo\nfor: product\nlabels: TP, bug\n---\n",
        );
        card("b", "---\ntitle: B\ncolumn: todo\narchived: true\n---\n");
        let (_, first) = load_view(dir.path());
        assert_eq!(first.keys().collect::<Vec<_>>(), ["a"]);
        card(
            "a",
            "---\ntitle: A\ncolumn: todo\nfor: product\nlabels: TP, bug\n---\nBody\n",
        );
        let (_, second) = load_view(dir.path());
        assert_ne!(first.get("a"), second.get("a"));
        let detail = load_card(dir.path(), "a").expect("a");
        assert_eq!(
            detail.labels,
            [
                ("TP".to_string(), "amber".to_string()),
                ("bug".to_string(), "red".to_string())
            ]
        );
        assert_eq!(
            detail.for_lane.map(|(name, _)| name).as_deref(),
            Some("Product")
        );
    }

    /// A board for the search tests: two cards mentioning the parser (one archived), one that
    /// does not, and a column and board title of their own.
    fn search_board(dir: &tempfile::TempDir) {
        std::fs::write(
            dir.path().join("board.md"),
            "---\nmarkban: 0.1\ntitle: Roadmap\ncolumns:\n  - id: todo\n    name: To do\n---\n\nThe plan.\n",
        )
        .expect("board");
        std::fs::create_dir(dir.path().join("cards")).expect("cards");
        std::fs::write(
            dir.path().join("cards/0001-a.md"),
            "---\ntitle: Fix the parser\ncolumn: todo\n---\n\nThe parser crashes on empty input.\n",
        )
        .expect("a");
        std::fs::write(
            dir.path().join("cards/0002-b.md"),
            "---\ntitle: Old thing\ncolumn: todo\narchived: true\n---\n\nThe parser was slow once.\n",
        )
        .expect("b");
        std::fs::write(
            dir.path().join("cards/0003-c.md"),
            "---\ntitle: Unrelated\ncolumn: nowhere\n---\n\nNothing here.\n",
        )
        .expect("c");
    }

    #[test]
    fn load_search_splits_terms_and_returns_the_hits() {
        let dir = tempfile::tempdir().expect("tempdir");
        search_board(&dir);

        // Every term must match (case-insensitive); active cards come first, archived by id.
        let hits = load_search(dir.path(), "PARSER  the\t").expect("hits");
        assert_eq!(
            hits.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["0001-a", "0002-b"],
            "both terms in the id, title or description"
        );
        assert!(!hits.cards[0].archived);
        assert!(hits.cards[1].archived, "the archived card is a hit too");
        assert_eq!(hits.cards[1].column.as_deref(), Some("todo"));
        assert!(hits.columns.is_empty() && !hits.board);
        assert!(
            hits.cards[0].snippet.is_none() && hits.cards[1].snippet.is_some(),
            "a snippet only for terms that matched just the description"
        );
        let hits = load_search(dir.path(), "parser crashes").expect("hits");
        assert_eq!(hits.cards.len(), 1);
        assert_eq!(
            hits.cards[0]
                .snippet
                .as_ref()
                .map(|s| (s.line, s.text.as_str())),
            Some((1, "The parser crashes on empty input."))
        );

        // Column hits by id or name, and the board title/description.
        let hits = load_search(dir.path(), "todo").expect("hits");
        assert_eq!(
            hits.columns,
            vec![markban_core::search::ColumnHit {
                id: "todo".to_string(),
                name: "To do".to_string()
            }]
        );
        let hits = load_search(dir.path(), "roadmap plan").expect("hits");
        assert!(hits.board && hits.cards.is_empty() && hits.columns.is_empty());

        // A query without terms gives empty results, and so does an unreadable board.
        for query in ["", "   \t "] {
            let hits = load_search(dir.path(), query).expect("hits");
            assert!(hits.cards.is_empty() && hits.columns.is_empty() && !hits.board);
        }
        let too_long = "a".repeat(257);
        let error = load_search(dir.path(), &too_long).expect_err("refused");
        assert!(error.contains("257") && !error.contains('\n'), "{error}");
        let empty = tempfile::tempdir().expect("tempdir");
        let hits = load_search(empty.path(), "parser").expect("hits");
        assert!(hits.cards.is_empty() && hits.columns.is_empty() && !hits.board);
    }

    #[tokio::test]
    async fn state_search_runs_off_the_async_workers() {
        let dir = tempfile::tempdir().expect("tempdir");
        search_board(&dir);
        let (watcher, rx) = Watcher::start(dir.path()).expect("watcher");
        let state = State {
            dir: dir.path().to_path_buf(),
            rx,
            watcher,
        };
        let hits = state.search("parser").await.expect("search");
        assert_eq!(
            hits.cards.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            vec!["0001-a", "0002-b"]
        );
    }

    #[tokio::test]
    async fn cards_dir_created_after_start_is_watched() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("board.md"), "---\nmarkban: 0.1\n---\n").expect("board");
        let (_watcher, mut rx) = Watcher::start(dir.path()).expect("watcher");
        let before = *rx.borrow();
        std::fs::create_dir(dir.path().join("cards")).expect("cards");
        let card = dir.path().join("cards/0001-a.md");
        std::fs::write(&card, "---\ntitle: A\ncolumn: todo\n---\n").expect("card");
        tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|rev| *rev != before))
            .await
            .expect("bumped after cards/ and a card appeared")
            .expect("sender alive");
        // Let the first burst settle, then edit: a watcher on the new directory must see it.
        tokio::time::sleep(Duration::from_millis(600)).await;
        let settled = *rx.borrow();
        std::fs::write(&card, "---\ntitle: B\ncolumn: todo\n---\n").expect("edit");
        tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|rev| *rev != settled))
            .await
            .expect("edit in the new cards/ seen")
            .expect("sender alive");
    }

    #[tokio::test]
    async fn nested_directories_are_not_watched() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("board.md"), "---\nmarkban: 0.1\n---\n").expect("board");
        std::fs::create_dir(dir.path().join("cards")).expect("cards");
        std::fs::create_dir_all(dir.path().join("deep/x")).expect("deep");
        let (watcher, rx) = Watcher::start(dir.path()).expect("watcher");
        let root = dir.path().canonicalize().expect("root");
        let mut watched = watcher.watched();
        watched.sort();
        assert_eq!(watched, vec![root.clone(), root.join("cards")]);
        let before = *rx.borrow();
        std::fs::write(dir.path().join("deep/x/y.md"), "x").expect("nested");
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert_eq!(*rx.borrow(), before);
    }

    #[tokio::test]
    async fn unrelated_files_do_not_bump_revision() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("board.md"), "---\nmarkban: 0.1\n---\n").expect("board");
        let (_watcher, rx) = Watcher::start(dir.path()).expect("watcher");
        let before = *rx.borrow();
        std::fs::write(dir.path().join("scratch.txt"), "x").expect("scratch");
        tokio::time::sleep(Duration::from_millis(800)).await;
        assert_eq!(*rx.borrow(), before);
    }

    #[tokio::test]
    async fn card_change_bumps_revision() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("board.md"), "---\nmarkban: 0.1\n---\n").expect("board");
        std::fs::create_dir(dir.path().join("cards")).expect("cards");
        let card = dir.path().join("cards/0001-a.md");
        std::fs::write(&card, "---\ntitle: A\ncolumn: todo\n---\n").expect("card");

        let (_watcher, mut rx) = Watcher::start(dir.path()).expect("watcher");
        let before = *rx.borrow();
        std::fs::write(&card, "---\ntitle: B\ncolumn: todo\n---\n").expect("edit");
        tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|rev| *rev != before))
            .await
            .expect("revision bumped in time")
            .expect("sender alive");
        assert!(*rx.borrow() > before);
    }

    #[tokio::test]
    async fn board_change_bumps_revision() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("board.md"), "---\nmarkban: 0.1\n---\n").expect("board");
        let (_watcher, mut rx) = Watcher::start(dir.path()).expect("watcher");
        let before = *rx.borrow();
        std::fs::write(
            dir.path().join("board.md"),
            "---\nmarkban: 0.1\ntitle: T\n---\n",
        )
        .expect("edit");
        tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|rev| *rev != before))
            .await
            .expect("revision bumped in time")
            .expect("sender alive");
    }

    #[test]
    fn highlights_rust_fences() {
        let html = render_markdown("```rust\nfn main() {}\n```\n");
        assert!(html.contains("<span class=\"hl-"), "{html}");
        assert!(html.contains("language-rust"), "{html}");
    }

    #[test]
    fn highlights_bash_and_js_fences() {
        for md in [
            "```bash\necho \"hi\" # c\n```\n",
            "```js\nconst a = 1;\n```\n",
        ] {
            let html = render_markdown(md);
            assert!(html.contains("<span class=\"hl-"), "{html}");
        }
        let html = render_markdown("```ts\nconst a = 1;\n```\n");
        assert!(html.contains("<span class=\"hl-"), "{html}");
    }

    #[test]
    fn unknown_or_missing_lang_stays_plain() {
        for md in [
            "```nosuchlang\na < b\n```\n",
            "```\na < b\n```\n",
            "    a < b\n",
        ] {
            let html = render_markdown(md);
            assert!(!html.contains("hl-"), "{html}");
            assert!(html.contains("a &lt; b"), "{html}");
        }
    }

    #[test]
    fn code_block_content_stays_escaped() {
        let html = render_markdown("```rust\n</code><script>alert(1)</script>\n```\n");
        assert!(!html.contains("<script"), "{html}");
        assert!(html.contains("&lt;"), "{html}");
    }

    #[test]
    fn class_attributes_are_filtered() {
        let html = render_markdown("<span class=\"evil hl-x\" onclick=\"x()\">a</span>");
        assert!(html.contains("class=\"hl-x\""), "{html}");
        assert!(
            !html.contains("evil") && !html.contains("onclick"),
            "{html}"
        );
        let html = render_markdown("<code class=\"language-x evil\">a</code>");
        assert!(html.contains("class=\"language-x\""), "{html}");
        assert!(!html.contains("evil"), "{html}");
        let html = render_markdown("<code class=\"evil\">a</code>");
        assert!(!html.contains("class") && !html.contains("evil"), "{html}");
    }

    #[test]
    fn garbage_lang_injects_nothing() {
        let html = render_markdown("```\"><img src=x>\nfoo\n```\n");
        assert!(!html.contains("<img"), "{html}");
        assert!(!html.contains("onerror"), "{html}");
    }

    #[test]
    fn renders_tables_and_strikethrough() {
        let html = render_markdown("| Lane | What |\n|---|---|\n| **Dev** | ~~old~~ new |\n");
        assert!(html.contains("<table>"), "{html}");
        assert!(html.contains("<th>Lane</th>"), "{html}");
        assert!(html.contains("<td><strong>Dev</strong></td>"), "{html}");
        assert!(html.contains("<del>old</del>"), "{html}");
    }

    /// A board with a lane, a laned card, an unlaned one, an archived one and two docs.
    fn docs_board() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tempdir");
        let write = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            std::fs::write(path, text).expect("write");
        };
        write(
            "board.md",
            "---\nmarkban: 0.1\ncolumns:\n  - id: doing\n    name: Doing\nlanes:\n  - id: dev\n    name: Dev\n    color: violet\n---\n\nSee [Rules](docs/rules.md).\n",
        );
        write(
            "cards/refund.md",
            "---\ntitle: Refund within 14 days\ncolumn: doing\nlane: dev\n---\n\nSee [rules](../docs/rules.md#Refund-Policy) and [bad](../docs/nope.md).\n",
        );
        write(
            "cards/loose.md",
            "---\ntitle: <img src=x onerror=alert(1)>\ncolumn: nowhere\n---\n",
        );
        write(
            "docs/rules.md",
            "---\ntitle: Business rules\n---\n\n## Refund Policy\n\nSee [the card](../cards/refund.md), [loose](../cards/loose.md), \
             [gone](../cards/old-flow.md), [other](other.md#Deep-Dive) and [jump](#refund-policy).\n\n## Refund Policy\n\n[ext](https://example.com)\n",
        );
        write("docs/other.md", "---\n---\n\n# Other\n\n## Deep Dive\n");
        dir
    }

    fn docs_index() -> (tempfile::TempDir, LinkIndex) {
        let dir = docs_board();
        let (board, _) = markban_core::fs::load(dir.path()).expect("load");
        let index = LinkIndex::new(&board.expect("board"));
        (dir, index)
    }

    #[test]
    fn card_links_become_chips_with_title_column_and_lane() {
        let (_dir, index) = docs_index();
        let html = render_with_links("[x](../cards/refund.md)", &index, "docs", false);
        assert!(html.contains("data-mb=\"card\""), "{html}");
        assert!(html.contains("data-id=\"refund\""), "{html}");
        assert!(html.contains("lane-c-violet"), "{html}");
        assert!(html.contains("Refund within 14 days"), "{html}");
        assert!(html.contains(">Doing<"), "{html}");
        assert!(!html.contains(">x<"), "the link text is replaced: {html}");
        let html = render_with_links("[x](../cards/loose.md)", &index, "docs", false);
        assert!(html.contains("lane-c-slate"), "{html}");
        assert!(html.contains(">Unsorted<"), "{html}");
    }

    #[test]
    fn doc_links_become_chips_with_title_and_parent() {
        let (_dir, index) = docs_index();
        let html = render_with_links("[x](other.md#Deep-Dive)", &index, "docs", false);
        assert!(html.contains("data-mb=\"doc\""), "{html}");
        assert!(html.contains("data-id=\"other\""), "{html}");
        assert!(html.contains("data-frag=\"deep-dive\""), "{html}");
        assert!(html.contains("mb-doc"), "{html}");
        assert!(
            html.contains("<span class=\"mb-title\">other</span>"),
            "{html}"
        );
        assert!(
            !html.contains("mb-col"),
            "a top-level doc has no parent suffix: {html}"
        );
        assert!(!html.contains(">x<"), "the link text is replaced: {html}");
    }

    #[test]
    fn doc_chip_shows_the_parent_title_escaped() {
        let info = DocInfo {
            title: "A <b>".to_string(),
            parent_title: Some("P & \"Q\"".to_string()),
        };
        let html = doc_chip_html("a\"b", "f", &info);
        assert!(html.contains("A &lt;b&gt;"), "{html}");
        assert!(
            html.contains("<span class=\"mb-col\">P &amp; &quot;Q&quot;</span>"),
            "{html}"
        );
        assert!(html.contains("data-id=\"a&quot;b\""), "{html}");
    }

    #[test]
    fn card_titles_in_chips_are_escaped() {
        let (_dir, index) = docs_index();
        let html = render_with_links("[x](../cards/loose.md)", &index, "docs", false);
        assert!(!html.contains("<img"), "{html}");
        assert!(html.contains("&lt;img"), "{html}");
        assert!(!html.contains("onerror=\""), "{html}");
    }

    #[test]
    fn links_to_missing_targets_become_warn_chips() {
        let (_dir, index) = docs_index();
        let html = render_with_links("[x](../cards/old-flow.md)", &index, "docs", false);
        assert!(html.contains("mb-missing"), "{html}");
        assert!(html.contains("missing card: old-flow"), "{html}");
        assert!(!html.contains("<a "), "{html}");
        let html = render_with_links("[x](nope.md)", &index, "docs", false);
        assert!(html.contains("missing doc: nope"), "{html}");
        // A hostile id stays inert text.
        let html = render_with_links("[x](../cards/a\"b'c.md)", &index, "docs", false);
        assert!(html.contains("missing card: a\"b'c"), "{html}");
    }

    #[test]
    fn doc_links_carry_id_and_fragment() {
        let (_dir, index) = docs_index();
        let html = render_with_links("[other](other.md#Deep-Dive)", &index, "docs", false);
        assert!(html.contains("data-mb=\"doc\""), "{html}");
        assert!(html.contains("data-id=\"other\""), "{html}");
        assert!(html.contains("data-frag=\"deep-dive\""), "{html}");
        // From a card the same doc is one directory up.
        let html = render_with_links("[o](../docs/other.md)", &index, "cards", false);
        assert!(html.contains("data-id=\"other\""), "{html}");
        let html = render_with_links("[o](#Refund-Policy)", &index, "docs", false);
        assert!(html.contains("data-mb=\"frag\""), "{html}");
        assert!(html.contains("data-frag=\"refund-policy\""), "{html}");
    }

    #[test]
    fn other_links_stay_as_written_and_javascript_stays_stripped() {
        let (_dir, index) = docs_index();
        let html = render_with_links(
            "[a](https://example.com) [b](javascript:alert(1)) [c](notes/x.md)",
            &index,
            "docs",
            false,
        );
        assert!(html.contains("href=\"https://example.com\""), "{html}");
        assert!(!html.contains("javascript"), "{html}");
        assert!(html.contains("href=\"notes/x.md\""), "{html}");
        assert!(!html.contains("data-mb"), "{html}");
    }

    #[test]
    fn raw_html_cannot_forge_ids_or_foreign_classes() {
        let (_dir, index) = docs_index();
        let html = render_with_links(
            "<h2 id=\"app\">a</h2><a class=\"evil mb-chip\" href=\"x\">b</a>",
            &index,
            "docs",
            true,
        );
        assert!(!html.contains("id=\"app\""), "{html}");
        assert!(!html.contains("evil"), "{html}");
        assert!(html.contains("class=\"mb-chip\""), "{html}");
    }

    #[test]
    fn headings_get_unique_anchor_ids_only_when_asked() {
        let (_dir, index) = docs_index();
        let md = "## Refund Policy\n\n## Refund Policy\n\n### Q&A: why?\n";
        let html = render_with_links(md, &index, "docs", true);
        assert!(html.contains("id=\"h-refund-policy\""), "{html}");
        assert!(html.contains("id=\"h-refund-policy-1\""), "{html}");
        assert!(html.contains("id=\"h-qa-why\""), "{html}");
        let html = render_with_links(md, &index, "cards", false);
        assert!(!html.contains("id="), "{html}");
        assert!(!render_markdown(md).contains("id="));
    }

    #[test]
    fn load_doc_renders_the_body_with_chips_and_anchors() {
        let dir = docs_board();
        let doc = load_doc(dir.path(), "rules").expect("doc");
        assert_eq!(doc.id, "rules");
        assert_eq!(doc.title, "Business rules");
        assert!(doc.html.contains("id=\"h-refund-policy\""), "{}", doc.html);
        assert!(doc.html.contains("Refund within 14 days"), "{}", doc.html);
        assert!(doc.html.contains("missing card: old-flow"), "{}", doc.html);
        assert!(doc.html.contains("data-frag=\"deep-dive\""), "{}", doc.html);
        let err = load_doc(dir.path(), "nope").expect_err("unknown doc");
        assert!(err.contains("no doc with id 'nope'"), "{err}");
    }

    #[test]
    fn load_card_links_docs_and_lists_where_it_is_referenced() {
        let dir = docs_board();
        let card = load_card(dir.path(), "refund").expect("card");
        assert!(card.html.contains("data-mb=\"doc\""), "{}", card.html);
        assert!(card.html.contains("missing doc: nope"), "{}", card.html);
        assert_eq!(card.referenced_in.len(), 1, "{:?}", card.referenced_in);
        let back = card.referenced_in.first().expect("backlink");
        assert_eq!(
            (back.id.as_str(), back.title.as_str()),
            ("rules", "Business rules")
        );
        assert_eq!(back.heading.as_deref(), Some("Refund Policy"));
    }

    #[test]
    fn docs_files_count_as_board_paths() {
        let root = Path::new("/b");
        for yes in ["/b/docs", "/b/docs/a.md"] {
            assert!(is_board_path(root, Path::new(yes)), "{yes}");
        }
        for no in ["/b/docs/a.txt", "/b/docs/sub/a.md"] {
            assert!(!is_board_path(root, Path::new(no)), "{no}");
        }
    }

    #[tokio::test]
    async fn doc_change_bumps_revision_and_a_new_docs_dir_is_watched() {
        let dir = docs_board();
        let (watcher, mut rx) = Watcher::start(dir.path()).expect("watcher");
        let root = dir.path().canonicalize().expect("root");
        assert!(watcher.watched().contains(&root.join("docs")));
        let before = *rx.borrow();
        std::fs::write(dir.path().join("docs/other.md"), "---\n---\n\nEdited\n").expect("edit");
        tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|rev| *rev != before))
            .await
            .expect("a doc edit bumps the revision")
            .expect("sender alive");

        let bare = tempfile::tempdir().expect("tempdir");
        std::fs::write(bare.path().join("board.md"), "---\nmarkban: 0.1\n---\n").expect("board");
        let (_watcher, mut rx) = Watcher::start(bare.path()).expect("watcher");
        let before = *rx.borrow();
        std::fs::create_dir(bare.path().join("docs")).expect("docs");
        std::fs::write(bare.path().join("docs/a.md"), "---\n---\n\nA\n").expect("doc");
        tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|rev| *rev != before))
            .await
            .expect("docs/ appearing bumps the revision")
            .expect("sender alive");
        tokio::time::sleep(Duration::from_millis(600)).await;
        let settled = *rx.borrow();
        std::fs::write(bare.path().join("docs/a.md"), "---\n---\n\nB\n").expect("edit");
        tokio::time::timeout(Duration::from_secs(5), rx.wait_for(|rev| *rev != settled))
            .await
            .expect("an edit in the new docs/ is seen")
            .expect("sender alive");
    }
}
