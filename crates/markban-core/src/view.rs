//! `view`: the read-only projection of a board that a viewer renders.

use crate::board::{Board, CardFile, LANE_COLORS};
use crate::check::check;
use crate::diagnostic::Diagnostic;
use crate::label::parse_labels;
use crate::links::{self, RefKind};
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
    /// The docs in docs-list order (spec section 10); omitted when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub docs: Vec<DocSummary>,
    /// Ids of the docs the body of `board.md` links to, in order of first appearance; only docs
    /// that exist. Omitted when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub key_docs: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
}

/// A doc in the docs list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocSummary {
    pub id: String,
    /// The doc's `title`, the id when it has none.
    pub title: String,
    /// The id of the doc this one is nested under; omitted for a top-level doc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// How deep the doc is nested: 0 for a top-level doc.
    #[serde(default)]
    pub depth: usize,
    /// The first body line that is not empty and not a heading, trimmed and cut to
    /// [`EXCERPT_MAX`] characters (with a trailing `…`); empty when there is none.
    pub excerpt: String,
}

/// An excerpt holds at most this many characters.
pub const EXCERPT_MAX: usize = 140;

/// A card or doc that links to the one shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backlink {
    pub source_kind: RefKind,
    pub id: String,
    pub title: String,
    /// The nearest heading above the link in the source as plain text (see [`plain_text`]);
    /// omitted when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
}

/// A link from a doc to a card or another doc, resolved against the board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    pub target_kind: RefKind,
    pub id: String,
    /// The `#fragment` of the link; omitted when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fragment: Option<String>,
    /// Whether the card or doc exists (an archived card does).
    pub exists: bool,
    /// The target's title (its id when it has none); omitted when it does not exist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// A card's column id, only when it is a column of the board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column: Option<String>,
    /// The name of `column`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_name: Option<String>,
    /// The resolved colour of the card's lane, only when the card has a lane of the board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane_color: Option<String>,
    /// Present only when true: the target is an archived card.
    #[serde(default, skip_serializing_if = "is_false")]
    pub archived: bool,
}

/// A doc named by id and title, in a breadcrumb or a list of child docs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocRef {
    pub id: String,
    pub title: String,
}

/// One doc in full.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocDetail {
    pub id: String,
    pub title: String,
    /// The id of the doc this one is nested under; omitted for a top-level doc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The docs above this one, root first; omitted for a top-level doc.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ancestors: Vec<DocRef>,
    /// The docs nested directly under this one, in sibling order; omitted when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<DocRef>,
    /// The text after the frontmatter, without the leading blank line and trailing newlines.
    pub body: String,
    /// Lower-case hex SHA-256 of the doc file; pass it as `doc.edit`'s `if_unchanged`.
    pub sha256: String,
    /// The cards and docs this doc links to, in order of first appearance (a card or doc with
    /// the same fragment once); omitted when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<Reference>,
    /// The docs (in docs-list order) and then the cards (by id) that link to this doc; omitted
    /// when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub referenced_in: Vec<Backlink>,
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
    /// The docs (in docs-list order) and then the other cards (by id) that link to this card,
    /// once per heading; omitted when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub referenced_in: Vec<Backlink>,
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
        referenced_in: backlinks(board, RefKind::Card, id),
    })
}

fn body_text(file: &CardFile) -> &str {
    let body = file
        .body
        .strip_prefix("\r\n")
        .or_else(|| file.body.strip_prefix('\n'))
        .unwrap_or(&file.body);
    body.trim_end_matches(['\n', '\r'])
}

fn title_of(file: &CardFile) -> String {
    text(file, "title").unwrap_or_else(|| file.id.clone())
}

/// The docs and then the cards that link to the card or doc `(kind, id)`, once per source and
/// heading. A file never refers to itself.
fn backlinks(board: &Board, kind: RefKind, id: &str) -> Vec<Backlink> {
    let mut out: Vec<Backlink> = Vec::new();
    let mut add = |source_kind: RefKind, file: &CardFile, found: Vec<links::Link>| {
        if source_kind == kind && file.id == id {
            return;
        }
        for mut link in found.into_iter().filter(|l| l.kind == kind && l.id == id) {
            link.heading = link.heading.map(|h| plain_text(&h).trim().to_string());
            let seen = out.iter().any(|b| {
                b.source_kind == source_kind && b.id == file.id && b.heading == link.heading
            });
            if !seen {
                out.push(Backlink {
                    source_kind,
                    id: file.id.clone(),
                    title: title_of(file),
                    heading: link.heading,
                });
            }
        }
    };
    for (doc_id, _) in board.docs_in_order() {
        if let Some(doc) = board.docs.get(doc_id) {
            add(RefKind::Doc, doc, links::doc_links(doc));
        }
    }
    for card in board.cards.values() {
        add(RefKind::Card, card, links::card_links(card));
    }
    out
}

/// The doc `id` in full, `None` when the board has no such doc.
#[must_use]
pub fn doc(board: &Board, id: &str) -> Option<DocDetail> {
    let file = board.docs.get(id)?;
    let (columns, lanes, lane_colors) = layout(board);
    let mut references: Vec<Reference> = Vec::new();
    for link in links::doc_links(file) {
        let seen = references
            .iter()
            .any(|r| r.target_kind == link.kind && r.id == link.id && r.fragment == link.fragment);
        if !seen {
            references.push(reference(board, &link, &columns, &lanes, &lane_colors));
        }
    }
    Some(DocDetail {
        id: id.to_string(),
        title: title_of(file),
        parent: board.doc_parent(id).map(str::to_string),
        ancestors: doc_refs(board, board.doc_ancestors(id)),
        children: doc_refs(board, board.doc_children(id)),
        body: body_text(file).to_string(),
        sha256: crate::sha256_hex(&file.to_bytes()),
        references,
        referenced_in: backlinks(board, RefKind::Doc, id),
    })
}

/// The docs `ids` as id and title.
fn doc_refs(board: &Board, ids: Vec<&str>) -> Vec<DocRef> {
    ids.into_iter()
        .filter_map(|id| board.docs.get(id))
        .map(|doc| DocRef {
            id: doc.id.clone(),
            title: title_of(doc),
        })
        .collect()
}

/// Columns `(id, name)`, lanes `(id, name)` and the lanes' resolved colours, as the view uses.
type Layout = (
    Vec<(String, String)>,
    Vec<(String, String)>,
    BTreeMap<String, String>,
);

fn layout(board: &Board) -> Layout {
    let file = &board.board;
    let lane_items = file.lanes();
    let own: BTreeMap<String, String> = lane_items
        .iter()
        .filter_map(|l| Some((l.id.clone()?, l.color.clone()?)))
        .rev()
        .collect();
    let lanes = named_items(lane_items);
    let colors = lanes
        .iter()
        .enumerate()
        .map(|(index, (id, _))| (id.clone(), lane_color(own.get(id), index)))
        .collect();
    (named_items(file.columns()), lanes, colors)
}

fn reference(
    board: &Board,
    link: &links::Link,
    columns: &[(String, String)],
    lanes: &[(String, String)],
    lane_colors: &BTreeMap<String, String>,
) -> Reference {
    let mut out = Reference {
        target_kind: link.kind,
        id: link.id.clone(),
        fragment: link.fragment.clone(),
        exists: false,
        title: None,
        column: None,
        column_name: None,
        lane_color: None,
        archived: false,
    };
    match link.kind {
        RefKind::Doc => {
            out.exists = board.doc_exists(&link.id);
            out.title = board.docs.get(&link.id).map(title_of);
        }
        RefKind::Card => {
            out.exists = board.card_exists(&link.id);
            if let Some(card) = board.cards.get(&link.id) {
                out.title = Some(title_of(card));
                out.archived = card.is_archived();
                if let Some((id, name)) =
                    text(card, "column").and_then(|c| columns.iter().find(|(id, _)| *id == c))
                {
                    out.column = Some(id.clone());
                    out.column_name = Some(name.clone());
                }
                out.lane_color = text(card, "lane")
                    .filter(|l| lanes.iter().any(|(id, _)| id == l))
                    .and_then(|l| lane_colors.get(&l).cloned());
            }
        }
    }
    out
}

/// The first body line that is not empty and not a heading, as plain text (see [`plain_text`]),
/// trimmed and cut to [`EXCERPT_MAX`] characters.
fn excerpt(file: &CardFile) -> String {
    let line = file
        .body
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))
        .unwrap_or("");
    let line = plain_text(strip_block_marker(line));
    let line = line.trim();
    if line.chars().count() <= EXCERPT_MAX {
        return line.to_string();
    }
    let mut cut: String = line.chars().take(EXCERPT_MAX - 1).collect();
    cut.push('…');
    cut
}

/// `line` without a leading list or quote marker (`- `, `* `, `+ `, `1. `, `1) `, `> `).
fn strip_block_marker(line: &str) -> &str {
    for marker in ["- ", "* ", "+ ", "> "] {
        if let Some(rest) = line.strip_prefix(marker) {
            return rest.trim_start();
        }
    }
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if (1..=9).contains(&digits) {
        let rest = line.get(digits..).unwrap_or_default();
        if let Some(rest) = rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")) {
            return rest.trim_start();
        }
    }
    line
}

/// `[label](target)` at the start of `tail` (just after the `[`): the label and what follows.
fn inline_link(tail: &str) -> Option<(&str, &str)> {
    let (label, after) = tail.split_once("](")?;
    let (_target, after) = after.split_once(')')?;
    (!label.contains(['[', ']'])).then_some((label, after))
}

/// One line of Markdown as plain text: a link shows as its label, an image is dropped, and
/// backticks, `*` and word-edge `_` emphasis markers are removed.
pub(crate) fn plain_text(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(c) = rest.chars().next() {
        let tail = rest.get(c.len_utf8()..).unwrap_or_default();
        rest = tail;
        match c {
            '[' => {
                if let Some((label, after)) = inline_link(tail) {
                    out.push_str(&plain_text(label));
                    rest = after;
                } else {
                    out.push(c);
                }
            }
            '!' if tail.starts_with('[') => {
                let link = tail.get(1..).and_then(inline_link);
                match link {
                    Some((_, after)) => rest = after,
                    None => out.push(c),
                }
            }
            '`' | '*' => {}
            '_' => {
                let word = |ch: Option<char>| ch.is_some_and(char::is_alphanumeric);
                if word(out.chars().next_back()) && word(tail.chars().next()) {
                    out.push(c);
                }
            }
            _ => out.push(c),
        }
    }
    out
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

/// The existing docs that the body of `board.md` links to, in order of first appearance.
fn key_docs(board: &Board) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for link in links::board_links(&board.board) {
        if link.kind == RefKind::Doc && board.docs.contains_key(&link.id) && !out.contains(&link.id)
        {
            out.push(link.id);
        }
    }
    out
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
        docs: board
            .docs_tree()
            .into_iter()
            .filter_map(|(id, _, depth)| Some((board.docs.get(id)?, depth)))
            .map(|(doc, depth)| DocSummary {
                id: doc.id.clone(),
                title: title_of(doc),
                parent: board.doc_parent(&doc.id).map(str::to_string),
                depth,
                excerpt: excerpt(doc),
            })
            .collect(),
        key_docs: key_docs(board),
        diagnostics: check(board),
    }
}
