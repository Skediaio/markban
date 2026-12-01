//! Types and server functions shared by the server and the browser.

use dioxus::prelude::*;
use markban_core::search::SearchResults;
use markban_core::view::{Backlink, BoardView, DocRef};
use serde::{Deserialize, Serialize};

/// One card with its description rendered to sanitised HTML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardDetail {
    pub id: String,
    pub title: String,
    pub column: String,
    /// The name of the card's lane; `None` without a valid lane.
    pub lane: Option<String>,
    /// The resolved colour name of that lane; `None` without a lane.
    pub lane_color: Option<String>,
    pub html: String,
    /// True when the card is archived; the modal marks it.
    pub archived: bool,
    /// The card's labels with their colour names.
    pub labels: Vec<(String, String)>,
    /// `(name, colour)` of the lane the card is meant for (`for`); `None` without a valid one.
    pub for_lane: Option<(String, String)>,
    /// The docs and then the other cards that link to this card, once per heading.
    pub referenced_in: Vec<Backlink>,
}

/// One doc with its body rendered to sanitised HTML.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocDetail {
    pub id: String,
    pub title: String,
    /// The docs above this one, root first; empty for a top-level doc.
    pub ancestors: Vec<DocRef>,
    /// The docs nested directly under this one, in sibling order.
    pub children: Vec<DocRef>,
    pub html: String,
}

/// The anchor of a heading or fragment: lower-case letters and digits, spaces and `-` as `-`,
/// `_` kept, everything else dropped. Slugging a slug gives the slug back.
#[must_use]
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if c == ' ' || c == '-' {
            out.push('-');
        } else if c == '_' {
            out.push('_');
        }
    }
    out
}

/// The current board.
#[server]
pub async fn get_board() -> Result<BoardView, ServerFnError> {
    let state = crate::server::state().map_err(ServerFnError::new)?;
    Ok(state.board_view())
}

/// One card by id, with its description rendered to sanitised HTML.
#[server]
pub async fn get_card(id: String) -> Result<CardDetail, ServerFnError> {
    let state = crate::server::state().map_err(ServerFnError::new)?;
    state.card(&id).map_err(ServerFnError::new)
}

/// One doc by id, with its body rendered to sanitised HTML.
#[server]
pub async fn get_doc(id: String) -> Result<DocDetail, ServerFnError> {
    let state = crate::server::state().map_err(ServerFnError::new)?;
    state.doc(&id).map_err(ServerFnError::new)
}

/// Long poll: returns `(revision, board, card revisions)` as soon as the board's revision differs from `since`,
/// or after about 25 seconds with the unchanged revision.
#[server]
pub async fn wait_for_change(since: u64) -> Result<(u64, BoardView, Revs), ServerFnError> {
    let state = crate::server::state().map_err(ServerFnError::new)?;
    Ok(state.wait_for_change(since).await)
}

/// Full-text search over the watched board: the words of `query` (split on ASCII whitespace)
/// are the terms, and a hit must contain every one, case-insensitively.
#[server]
pub async fn search(query: String) -> Result<SearchResults, ServerFnError> {
    let state = crate::server::state().map_err(ServerFnError::new)?;
    state.search(&query).await.map_err(ServerFnError::new)
}

/// Whether the viewer sits behind a password, so the page offers a logout link.
#[server]
pub async fn auth_enabled() -> Result<bool, ServerFnError> {
    Ok(std::env::var_os("MARKBAN_PASSWORD").is_some_and(|p| !p.is_empty()))
}

/// What happened to one card (or to `board.md`) in a commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryWhat {
    Added,
    Removed,
    Archived,
    Unarchived,
    /// The `column:` line changed; both are column names (ids when the name is unknown).
    Moved {
        from: String,
        to: String,
    },
    /// The `lane:` line changed; names, `None` for no lane.
    Lane {
        from: Option<String>,
        to: Option<String>,
    },
    /// The `for:` line changed; lane names, `None` for none.
    For {
        from: Option<String>,
        to: Option<String>,
    },
    /// Labels added to and removed from the card.
    Labels {
        added: Vec<String>,
        removed: Vec<String>,
    },
    /// Anything else in the card file.
    Edited,
    /// `board.md` changed.
    BoardSettings,
}

/// One changed card (`id` set) or `board.md` (`id` `None`) of a commit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryChange {
    pub id: Option<String>,
    pub title: String,
    pub what: Vec<HistoryWhat>,
}

/// One commit that touched the board directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryCommit {
    pub sha: String,
    /// The author's local day, like "Mon 30 Nov 2026".
    pub day: String,
    /// The author's local time, "14:05".
    pub time: String,
    pub author: String,
    pub subject: String,
    pub changes: Vec<HistoryChange>,
}

/// The board's content revisions: card id to fingerprint of its file, archived cards left out.
pub type Revs = std::collections::BTreeMap<String, String>;

/// Whether the board lives in a git work tree, so the viewer offers History.
#[server]
pub async fn history_available() -> Result<bool, ServerFnError> {
    let state = crate::server::state().map_err(ServerFnError::new)?;
    Ok(state.history_available().await)
}

/// Commits that touched the board directory, newest first (at most 200, last 30 days).
/// Empty when the board is not in a git work tree.
#[server]
pub async fn get_history() -> Result<Vec<HistoryCommit>, ServerFnError> {
    let state = crate::server::state().map_err(ServerFnError::new)?;
    Ok(state.history().await)
}

/// The commits that touched card `id`, newest first, at most 20.
#[server]
pub async fn get_card_history(id: String) -> Result<Vec<HistoryCommit>, ServerFnError> {
    let state = crate::server::state().map_err(ServerFnError::new)?;
    Ok(state.card_history(&id).await)
}
