//! `view`: the read-only projection of a board that a viewer renders.

use crate::board::{Board, CardFile, LANE_COLORS};
use crate::check::check;
use crate::diagnostic::Diagnostic;
use crate::label::parse_labels;
use crate::order::Decimal;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardSummary {
    pub id: String,
    pub title: String,
    /// Present only when true: set on archived cards of [`view_with_archived`].
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
    /// The card's lane id, only when it is a lane of the board; omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<String>,
    /// The card's labels (see [`crate::label::parse_labels`]); omitted when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// The card's `for` lane id, only when it is a lane of the board; omitted otherwise.
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub for_lane: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneView {
    pub id: String,
    pub name: String,
    /// The resolved colour name: the lane's own valid `color`, else the one at its position.
    pub color: String,
    /// The lane's rules (`rules:` under the lane in `board.md`); omitted when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColumnView {
    pub id: String,
    pub name: String,
    pub cards: Vec<CardSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardView {
    pub title: String,
    pub description: String,
    /// The board's rules (`rules:` in `board.md`); omitted when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
    pub columns: Vec<ColumnView>,
    /// The board's lanes in display order; omitted when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lanes: Vec<LaneView>,
    /// Cards whose column is missing or not a column of the board, sorted by id.
    pub unsorted: Vec<CardSummary>,
    /// Archived cards, sorted by id: hidden from `columns` and `unsorted`.
    pub archived: Vec<CardSummary>,
    pub diagnostics: Vec<Diagnostic>,
}

/// One card in full: what `markban show` prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardDetail {
    pub id: String,
    pub title: String,
    pub column: Option<String>,
    /// The text after the frontmatter, without the leading blank line and trailing newlines.
    pub description: String,
    /// Lower-case hex SHA-256 of the card file; pass it as `card.edit`'s `if_unchanged`.
    pub sha256: String,
    /// Present only when true, so an active card serializes exactly as before.
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
    /// The card's `lane` value as written; omitted when it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<String>,
    /// The card's labels; omitted when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// The card's `for` value as written; omitted when it has none.
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub for_lane: Option<String>,
}

fn is_false(value: &bool) -> bool {
    !value
}

/// The card `id` in full, `None` when the board has no such card.
#[must_use]
pub fn card(board: &Board, id: &str) -> Option<CardDetail> {
    let card = board.cards.get(id)?;
    let body = card
        .body
        .strip_prefix("\r\n")
        .or_else(|| card.body.strip_prefix('\n'))
        .unwrap_or(&card.body);
    Some(CardDetail {
        id: id.to_string(),
        title: text(card, "title").unwrap_or_else(|| id.to_string()),
        column: text(card, "column"),
        description: body.trim_end_matches(['\n', '\r']).to_string(),
        sha256: crate::sha256_hex(&card.to_bytes()),
        archived: card.is_archived(),
        lane: text(card, "lane"),
        labels: labels(card),
        for_lane: text(card, "for"),
    })
}

struct Entry {
    order: Option<Decimal>,
    summary: CardSummary,
}

fn compare(a: &Entry, b: &Entry) -> Ordering {
    match (&a.order, &b.order) {
        (Some(x), Some(y)) => x.cmp(y).then_with(|| a.summary.id.cmp(&b.summary.id)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.summary.id.cmp(&b.summary.id),
    }
}

fn text(card: &CardFile, key: &str) -> Option<String> {
    card.get(key)?.ok().filter(|v| !v.is_empty())
}

fn labels(card: &CardFile) -> Vec<String> {
    text(card, "labels").map_or_else(Vec::new, |v| parse_labels(&v))
}

/// The colour of the lane at `index`: its own valid colour, else the positional one.
fn lane_color(own: Option<&String>, index: usize) -> String {
    own.filter(|c| LANE_COLORS.contains(&c.as_str()))
        .map(String::as_str)
        .or_else(|| LANE_COLORS.get(index % LANE_COLORS.len()).copied())
        .unwrap_or("blue")
        .to_string()
}

/// `(id, name)` of the usable items of a `columns:` or `lanes:` block: first-seen ids only,
/// a missing name falls back to the id.
fn named_items(items: Vec<crate::board::Column>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for item in items {
        if let Some(id) = item.id.filter(|id| !out.iter().any(|(seen, _)| seen == id)) {
            let name = item
                .name
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| id.clone());
            out.push((id, name));
        }
    }
    out
}

/// Builds the view. Sorting follows spec section 4: cards with an `order` ascending (exact
/// decimal comparison), ties by id; then cards without a valid `order`, by id.
#[must_use]
pub fn view(board: &Board) -> BoardView {
    build(board, false)
}

/// Like [`view`], but archived cards sit in their own column (or `unsorted`) at their `order`,
/// each marked `archived`, and `archived` stays empty. For viewers that offer "show archived".
#[must_use]
pub fn view_with_archived(board: &Board) -> BoardView {
    build(board, true)
}

fn build(board: &Board, include_archived: bool) -> BoardView {
    let file = &board.board;
    let columns = named_items(file.columns());
    let lane_items = file.lanes();
    let lane_colors: BTreeMap<String, String> = lane_items
        .iter()
        .filter_map(|l| Some((l.id.clone()?, l.color.clone()?)))
        .rev()
        .collect();
    let lane_rules: BTreeMap<String, Vec<String>> = lane_items
        .iter()
        .filter_map(|l| Some((l.id.clone()?, l.rules.clone())))
        .rev()
        .collect();
    let lanes = named_items(lane_items);

    let mut by_column: BTreeMap<&str, Vec<Entry>> = BTreeMap::new();
    let mut unsorted = Vec::new();
    let mut archived = Vec::new();
    for (id, card) in &board.cards {
        let summary = CardSummary {
            id: id.clone(),
            title: text(card, "title").unwrap_or_else(|| id.clone()),
            archived: include_archived && card.is_archived(),
            lane: text(card, "lane").filter(|l| lanes.iter().any(|(id, _)| id == l)),
            labels: labels(card),
            for_lane: text(card, "for").filter(|l| lanes.iter().any(|(id, _)| id == l)),
        };
        if !include_archived && card.is_archived() {
            archived.push(summary);
            continue;
        }
        let order = text(card, "order").and_then(|o| Decimal::parse(&o));
        let known = text(card, "column").and_then(|c| columns.iter().find(|(cid, _)| *cid == c));
        match known {
            Some((cid, _)) => by_column
                .entry(cid.as_str())
                .or_default()
                .push(Entry { order, summary }),
            None => unsorted.push(summary),
        }
    }

    let columns = columns
        .iter()
        .map(|(id, name)| {
            let mut entries = by_column.remove(id.as_str()).unwrap_or_default();
            entries.sort_by(compare);
            ColumnView {
                id: id.clone(),
                name: name.clone(),
                cards: entries.into_iter().map(|e| e.summary).collect(),
            }
        })
        .collect();

    BoardView {
        title: file
            .frontmatter
            .get("title")
            .and_then(Result::ok)
            .unwrap_or_default(),
        description: file.description.trim().to_string(),
        rules: file.rules(),
        columns,
        lanes: lanes
            .into_iter()
            .enumerate()
            .map(|(index, (id, name))| LaneView {
                color: lane_color(lane_colors.get(&id), index),
                rules: lane_rules.get(&id).cloned().unwrap_or_default(),
                id,
                name,
            })
            .collect(),
        unsorted,
        archived,
        diagnostics: check(board),
    }
}
