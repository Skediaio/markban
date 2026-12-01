//! `check`: validates a board against spec section 6.

use crate::board::{Board, CardFile, LANE_COLORS};
use crate::diagnostic::{Code, Diagnostic};
use crate::frontmatter::ValueError;
use crate::frontmatter::line_number;
use crate::id::{MAX_ID_LEN, is_valid_id};
use crate::links::{self, RefKind};
use crate::order::Decimal;
use std::collections::{BTreeMap, BTreeSet};

/// The only format version this tool supports.
pub const SUPPORTED_VERSION: &str = "0.1";

const BOARD_FILE: &str = "board.md";

/// Reads a key as `Ok(Some(non-empty value))`, `Ok(None)` when absent or empty, or the
/// malformed-value error.
fn value(card: &CardFile, key: &str) -> Result<Option<String>, ValueError> {
    match card.get(key) {
        None => Ok(None),
        Some(Err(e)) => Err(e),
        Some(Ok(v)) if v.is_empty() => Ok(None),
        Some(Ok(v)) => Ok(Some(v)),
    }
}

/// Validates `board`; the result is sorted by file, line and code.
#[must_use]
pub fn check(board: &Board) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let (column_ids, lane_ids) = check_board_file(board, &mut out);
    let mut orders: BTreeMap<(String, Decimal), Vec<&str>> = BTreeMap::new();
    for (id, card) in &board.cards {
        check_card(id, card, &column_ids, &lane_ids, &mut out, &mut orders);
    }
    for ((column, _), ids) in &orders {
        for later in ids.iter().skip(1) {
            let first = ids.first().copied().unwrap_or_default();
            out.push(Diagnostic::new(
                Code::W002,
                format!("cards/{later}.md"),
                card_line(board, later, "order"),
                format!("card has the same order as '{first}' in column '{column}'; ties sort by id, give it another order"),
            ));
        }
    }
    for name in &board.ignored {
        out.push(Diagnostic::new(
            Code::W001,
            format!("cards/{name}"),
            None,
            "not a card file; cards are `<id>.md`, remove or move this entry",
        ));
    }
    check_docs(board, &mut out);
    check_links(board, &mut out);
    out.sort_by(|a, b| {
        (&a.file, a.line, a.code, &a.message).cmp(&(&b.file, b.line, b.code, &b.message))
    });
    out
}

/// W008 for the problems of `docs/`: entries that are not `<id>.md`, ids that are not valid, and
/// docs without frontmatter or `title`. A doc never produces an error.
fn check_docs(board: &Board, out: &mut Vec<Diagnostic>) {
    for name in &board.docs_ignored {
        out.push(Diagnostic::new(
            Code::W008,
            format!("docs/{name}"),
            None,
            "not a doc file; docs are `<id>.md`, remove or move this entry",
        ));
    }
    for (id, doc) in &board.docs {
        let file = format!("docs/{}", doc.file_name());
        let mut push = |code, line, message: String| {
            out.push(Diagnostic::new(code, file.clone(), line, message))
        };
        if !is_valid_id(id) || id.len() > MAX_ID_LEN {
            push(
                Code::W008,
                None,
                format!(
                    "doc file name '{id}.md' is not a valid id; use lowercase letters, digits and single '-', at most {MAX_ID_LEN} characters, e.g. 'business-rules'"
                ),
            );
        }
        let Some(fm) = &doc.frontmatter else {
            let why = doc.error.map(|e| e.to_string()).unwrap_or_default();
            push(
                Code::W008,
                Some(1),
                format!("doc has no frontmatter ({why}); the doc is listed by its id"),
            );
            continue;
        };
        if let Some(Ok(parent)) = doc
            .get("parent")
            .filter(|p| !p.as_ref().is_ok_and(String::is_empty))
        {
            let why = if parent == *id {
                Some("is the doc itself".to_string())
            } else if !board.docs.contains_key(&parent) {
                Some(format!(
                    "is not a doc; create docs/{parent}.md or fix `parent`"
                ))
            } else if board.doc_parent(id).is_none() {
                Some("leads back to this doc (a cycle)".to_string())
            } else {
                None
            };
            if let Some(why) = why {
                push(
                    Code::W009,
                    fm.line_of("parent"),
                    format!(
                        "doc `parent` '{parent}' {why}; the doc is listed at top level, set `parent` to another doc or remove it"
                    ),
                );
            }
        }
        if !matches!(value(doc, "title"), Ok(Some(_))) {
            push(
                Code::W008,
                fm.line_of("title").or(Some(1)),
                "doc `title` is missing; add `title: <text>`; the doc is listed by its id"
                    .to_string(),
            );
        }
    }
}

/// W007 for every link into `cards/` or `docs/` whose card or doc does not exist.
fn check_links(board: &Board, out: &mut Vec<Diagnostic>) {
    for (source, link) in links::all_links(board) {
        let (exists, kind, dir) = match link.kind {
            RefKind::Card => (board.card_exists(&link.id), "card", "cards"),
            RefKind::Doc => (board.doc_exists(&link.id), "doc", "docs"),
        };
        if !exists {
            out.push(Diagnostic::new(
                Code::W007,
                source.path(),
                Some(link.line),
                format!(
                    "link to missing {kind} '{id}'; create {dir}/{id}.md or fix the link",
                    id = link.id
                ),
            ));
        }
    }
}

fn card_line(board: &Board, id: &str, key: &str) -> Option<u32> {
    board.cards.get(id)?.frontmatter.as_ref()?.line_of(key)
}

/// Checks `board.md`; returns the valid, first-seen column ids and lane ids in order.
fn check_board_file(board: &Board, out: &mut Vec<Diagnostic>) -> (Vec<String>, Vec<String>) {
    let file = &board.board;
    let fm = &file.frontmatter;
    let mut push = |code, line, message: String| {
        out.push(Diagnostic::new(code, BOARD_FILE, line, message));
    };

    match fm.get("markban") {
        Some(Err(e)) => push(Code::E009, fm.line_of("markban"), e.to_string()),
        Some(Ok(v)) if !v.is_empty() => {
            if v != SUPPORTED_VERSION {
                push(
                    Code::E002,
                    fm.line_of("markban"),
                    format!("unsupported version '{v}'; this tool supports {SUPPORTED_VERSION}"),
                );
            }
        }
        _ => push(
            Code::E002,
            Some(1),
            format!("`markban` is missing; add `markban: {SUPPORTED_VERSION}`"),
        ),
    }
    match fm.get("title") {
        Some(Err(e)) => push(Code::E009, fm.line_of("title"), e.to_string()),
        Some(Ok(v)) if !v.is_empty() => {}
        _ => push(
            Code::E003,
            Some(1),
            "board `title` is missing; add `title: <name>`".to_string(),
        ),
    }

    if !file.has_columns_block() {
        push(
            Code::E004,
            Some(1),
            "`columns:` block is missing; add `columns:` followed by items `  - id: <id>` and `    name: <name>`"
                .to_string(),
        );
    }
    let ids = check_items(file.columns(), "column", out);
    let lanes = check_items(file.lanes(), "lane", out);
    (ids, lanes)
}

/// Checks the items of `columns:` or `lanes:` (`kind` is "column" or "lane"); returns the
/// valid, first-seen ids in order.
fn check_items(
    items: Vec<crate::board::Column>,
    kind: &str,
    out: &mut Vec<Diagnostic>,
) -> Vec<String> {
    let mut push = |code, line, message: String| {
        out.push(Diagnostic::new(code, BOARD_FILE, line, message));
    };
    let mut seen = BTreeSet::new();
    let mut ids = Vec::new();
    for column in items {
        for (key, e) in &column.errors {
            push(
                Code::E009,
                Some(column.line()),
                format!("{kind} {key}: {e}"),
            );
        }
        match column.id.as_deref() {
            None | Some("") => {
                if !column.errors.iter().any(|(k, _)| *k == "id") {
                    push(
                        Code::E004,
                        Some(column.line()),
                        format!("{kind} item has no `id`; add `  - id: <id>`"),
                    );
                }
            }
            Some(id) if !is_valid_id(id) => push(
                Code::E004,
                Some(column.line()),
                format!(
                    "{kind} id '{id}' is malformed; use lowercase letters, digits and single '-'"
                ),
            ),
            Some(id) if !seen.insert(id.to_string()) => push(
                Code::E004,
                Some(column.line()),
                format!("{kind} id '{id}' is used twice; ids must be unique"),
            ),
            Some(id) => ids.push(id.to_string()),
        }
        if let (Some(color), Some(at)) = (&column.color, column.color_at)
            && kind == "lane"
            && !LANE_COLORS.contains(&color.as_str())
        {
            push(
                Code::W005,
                Some(line_number(at)),
                format!(
                    "lane color '{color}' is not a named colour; use {}; the lane takes its positional colour",
                    LANE_COLORS.join(", ")
                ),
            );
        }
        if column.name.as_deref().is_none_or(str::is_empty)
            && !column.errors.iter().any(|(k, _)| *k == "name")
        {
            push(
                Code::E004,
                Some(column.line()),
                format!(
                    "{kind} '{}' has no `name`; add `    name: <name>`",
                    column.id.as_deref().unwrap_or("?")
                ),
            );
        }
    }
    ids
}

fn check_card<'a>(
    id: &str,
    card: &'a CardFile,
    column_ids: &[String],
    lane_ids: &[String],
    out: &mut Vec<Diagnostic>,
    orders: &mut BTreeMap<(String, Decimal), Vec<&'a str>>,
) {
    let file = format!("cards/{}", card.file_name());
    let mut push =
        |code, line, message: String| out.push(Diagnostic::new(code, file.clone(), line, message));

    if !is_valid_id(id) || id.len() > MAX_ID_LEN {
        push(
            Code::E005,
            None,
            format!(
                "card file name '{id}.md' is not a valid id; use lowercase letters, digits and single '-', at most {MAX_ID_LEN} characters, e.g. 'fix-login'"
            ),
        );
    }
    let Some(fm) = &card.frontmatter else {
        let why = card.error.map(|e| e.to_string()).unwrap_or_default();
        push(Code::E006, Some(1), why);
        return;
    };

    match value(card, "title") {
        Err(e) => push(Code::E009, fm.line_of("title"), e.to_string()),
        Ok(None) => push(
            Code::E003,
            Some(1),
            "card `title` is missing; add `title: <text>`".to_string(),
        ),
        Ok(Some(_)) => {}
    }

    let known = if column_ids.is_empty() {
        "(none)".to_string()
    } else {
        column_ids.join(", ")
    };
    let column = match value(card, "column") {
        Err(e) => {
            push(Code::E009, fm.line_of("column"), e.to_string());
            None
        }
        Ok(None) => {
            push(
                Code::E007,
                Some(1),
                format!("card has no `column`; columns: {known}"),
            );
            None
        }
        Ok(Some(c)) if !column_ids.contains(&c) => {
            push(
                Code::E007,
                fm.line_of("column"),
                format!("card column '{c}' is not a column; columns: {known}"),
            );
            None
        }
        Ok(Some(c)) => Some(c),
    };

    match value(card, "order") {
        Ok(None) => {}
        Err(e) => push(Code::E009, fm.line_of("order"), e.to_string()),
        Ok(Some(text)) => match Decimal::parse(&text) {
            None => push(
                Code::E008,
                fm.line_of("order"),
                format!("card order '{text}' is not a decimal number; use e.g. 1500 or 1500.25"),
            ),
            Some(order) => {
                if let Some(column) = column {
                    // Archived cards do not count for W002.
                    if !card.is_archived() {
                        orders.entry((column, order)).or_default().push(&card.id);
                    }
                }
            }
        },
    }

    match value(card, "lane") {
        Err(e) => push(Code::E009, fm.line_of("lane"), e.to_string()),
        Ok(Some(l)) if !lane_ids.contains(&l) => push(
            Code::W004,
            fm.line_of("lane"),
            format!(
                "card lane '{l}' is not a lane; lanes: {}; the card counts as without a lane",
                if lane_ids.is_empty() {
                    "(none)".to_string()
                } else {
                    lane_ids.join(", ")
                }
            ),
        ),
        Ok(_) => {}
    }

    match value(card, "for") {
        Err(e) => push(Code::E009, fm.line_of("for"), e.to_string()),
        Ok(Some(l)) if !lane_ids.contains(&l) => push(
            Code::W006,
            fm.line_of("for"),
            format!(
                "card for '{l}' is not a lane; lanes: {}; the card counts as not for a lane",
                if lane_ids.is_empty() {
                    "(none)".to_string()
                } else {
                    lane_ids.join(", ")
                }
            ),
        ),
        Ok(_) => {}
    }

    if let Err(e) = value(card, "labels") {
        push(Code::E009, fm.line_of("labels"), e.to_string());
    }

    match value(card, "archived") {
        Err(e) => push(Code::E009, fm.line_of("archived"), e.to_string()),
        // `value` returns `Ok(None)` for an absent key and for an empty one (both fine), and
        // `Ok("true")` means archived; anything else counts as active (W003).
        Ok(Some(v)) if v != "true" => push(
            Code::W003,
            fm.line_of("archived"),
            format!("`archived` is '{v}' but only `true` is valid; the card counts as active"),
        ),
        Ok(_) => {}
    }
}
