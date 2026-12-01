//! Commands: every change to a board (spec section 7), executed in memory on the lossless model.
//!
//! A command changes only the lines it must. After each command the result is checked; a
//! command that would introduce an error diagnostic is refused and the board is left untouched.

use crate::board::{Board, BoardError, BoardFile, CardFile, LANE_COLORS};
use crate::check::{SUPPORTED_VERSION, check};
use crate::diagnostic::{Diagnostic, Severity};
use crate::id::{MAX_ID_LEN, is_valid_id, slug};
use crate::label::label_problem;
use crate::order::{self, Decimal, OrderError};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

fn is_false(value: &bool) -> bool {
    !value
}

/// One command. JSON form: `{"cmd":"card.move","id":"x","top":true}`.
///
/// Positions are `top`, `before` or `after` (a card id); at most one may be given, the default
/// is the end of the column. Column parameters accept an id or a name, case-insensitively.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", deny_unknown_fields)]
pub enum Command {
    /// Creates a board. Needs a directory without `board.md`: see [`crate::fs::run`] and
    /// [`Board::init`]; [`execute`] refuses it because a board already exists.
    #[serde(rename = "board.init")]
    BoardInit { title: String, columns: Vec<String> },
    #[serde(rename = "card.add")]
    CardAdd {
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lane: Option<String>,
        /// The card's labels (each at most 32 characters, no comma or line break).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        labels: Option<Vec<String>>,
        /// A lane id or name: the lane the card is meant for.
        #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
        for_lane: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        top: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
    },
    #[serde(rename = "card.move")]
    CardMove {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        column: Option<String>,
        /// A lane id or name; `""` takes the card out of its lane; absent keeps it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lane: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        top: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
    },
    #[serde(rename = "card.edit")]
    CardEdit {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        append: Option<String>,
        /// Replaces the labels; an empty list removes the `labels` key.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        labels: Option<Vec<String>>,
        /// A lane id or name; `""` removes the `for` key; absent keeps it.
        #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
        for_lane: Option<String>,
        /// Optimistic check: the SHA-256 (hex) of the card file as last read (`show --json`
        /// gives it). A mismatch refuses the edit with [`CommandError::CardChanged`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        if_unchanged: Option<String>,
    },
    #[serde(rename = "card.remove")]
    CardRemove { id: String },
    #[serde(rename = "card.archive")]
    CardArchive { id: String },
    #[serde(rename = "card.unarchive")]
    CardUnarchive { id: String },
    #[serde(rename = "column.add")]
    ColumnAdd {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    #[serde(rename = "column.rename")]
    ColumnRename { column: String, name: String },
    #[serde(rename = "column.move")]
    ColumnMove {
        column: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    #[serde(rename = "column.remove")]
    ColumnRemove {
        column: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        move_to: Option<String>,
    },
    #[serde(rename = "lane.add")]
    LaneAdd {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    #[serde(rename = "lane.rename")]
    LaneRename { lane: String, name: String },
    /// `color` is a named colour, or `""` to remove the key.
    #[serde(rename = "lane.color")]
    LaneColor { lane: String, color: String },
    #[serde(rename = "lane.move")]
    LaneMove {
        lane: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
    },
    /// `move_to` may be `""`: the cards then end up without a lane.
    #[serde(rename = "lane.remove")]
    LaneRemove {
        lane: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        move_to: Option<String>,
    },
    /// Adds a rule to the board's `rules:` list, or to the lane `lane`'s.
    #[serde(rename = "rule.add")]
    RuleAdd {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lane: Option<String>,
    },
    /// Removes the rule with exactly this text from the board's list, or the lane `lane`'s.
    #[serde(rename = "rule.remove")]
    RuleRemove {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lane: Option<String>,
    },
    /// Adds a doc (`docs/<id>.md`). Positions use doc ids and sort among the siblings (the docs
    /// with the same `parent`).
    #[serde(rename = "doc.add")]
    DocAdd {
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        /// The doc to nest the new doc under; top level when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        top: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
    },
    #[serde(rename = "doc.edit")]
    DocEdit {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        append: Option<String>,
        /// Optimistic check: the SHA-256 (hex) of the doc file as last read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        if_unchanged: Option<String>,
    },
    #[serde(rename = "doc.move")]
    DocMove {
        id: String,
        /// The doc to nest under (`""` for top level); the current parent when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        #[serde(default, skip_serializing_if = "is_false")]
        top: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<String>,
    },
    #[serde(rename = "doc.remove")]
    DocRemove { id: String },
}

impl Command {
    /// Parses one JSON command.
    ///
    /// # Errors
    /// [`CommandError::Parse`] for bad JSON, an unknown `cmd`, an unknown or missing field.
    pub fn parse_line(line: &str) -> Result<Self, CommandError> {
        serde_json::from_str(line)
            .map_err(|e| CommandError::Parse(e.to_string().replace('\n', " ")))
    }
}

/// What a command touched: the card, doc, column or lane id, or the board title for `board.init`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub id: String,
}

/// A command was refused; the board is unchanged. Display is one actionable line.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CommandError {
    #[error("invalid command: {0}")]
    Parse(String),
    #[error("{0}")]
    Invalid(String),
    #[error("unknown column '{name}'; valid columns: {valid}")]
    UnknownColumn { name: String, valid: String },
    #[error("unknown lane '{name}'; valid lanes: {valid}")]
    UnknownLane { name: String, valid: String },
    #[error("no card '{0}'; card ids are the file names in cards/ without .md")]
    UnknownCard(String),
    #[error("card '{0}' already exists; leave out `id` to get a free one")]
    CardExists(String),
    #[error("give only one of `top`, `before` and `after`")]
    ConflictingPosition,
    #[error("cannot position relative to '{0}' itself")]
    AnchorIsSelf(String),
    #[error(
        "anchor card '{anchor}' is in column '{column}', not '{wanted}'; pass `column` or pick an anchor in '{wanted}'"
    )]
    AnchorElsewhere {
        anchor: String,
        column: String,
        wanted: String,
    },
    #[error(
        "anchor card '{0}' has no valid `order`; anchor on a card that has one, or add to the end"
    )]
    AnchorUnordered(String),
    #[error("card '{0}' is archived; run card.unarchive first")]
    CardArchived(String),
    #[error("anchor card '{0}' is archived; anchor on an active card or run card.unarchive first")]
    AnchorArchived(String),
    #[error(
        "column '{column}' still has {count} card(s){}; move or remove them first, or pass `move_to` with another column",
        archived_part(.archived)
    )]
    ColumnInUse {
        column: String,
        count: usize,
        archived: usize,
    },
    #[error(
        "lane '{lane}' still has {count} card(s){}; pass `move_to` with another lane (or \"\" for no lane)",
        archived_part(.archived)
    )]
    LaneInUse {
        lane: String,
        count: usize,
        archived: usize,
    },
    #[error(
        "card '{id}' changed since it was read (`if_unchanged` does not match); show it again and retry"
    )]
    CardChanged { id: String },
    #[error("card '{id}' has no valid frontmatter (E006); fix the file by hand first")]
    CardBroken { id: String },
    #[error("no doc '{0}'; doc ids are the file names in docs/ without .md")]
    UnknownDoc(String),
    #[error("doc '{0}' already exists; leave out `id` to get a free one")]
    DocExists(String),
    #[error(
        "doc '{id}' changed since it was read (`if_unchanged` does not match); show it again and retry"
    )]
    DocChanged { id: String },
    #[error("doc '{id}' has no valid frontmatter (W008); fix the file by hand first")]
    DocBroken { id: String },
    #[error(
        "anchor doc '{0}' has no valid `order`; anchor on a doc that has one, or add to the end"
    )]
    DocAnchorUnordered(String),
    #[error("board.init needs a directory without board.md; this board already exists")]
    AlreadyInitialised,
    #[error(transparent)]
    Order(#[from] OrderError),
    #[error(transparent)]
    Board(#[from] BoardError),
    #[error("change refused, it would make the board invalid: {}", summarize(.0))]
    WouldInvalidate(Vec<Diagnostic>),
}

/// A user-supplied value made safe for a one-line message: control characters become spaces and
/// long values are cut.
fn flat(text: &str) -> String {
    const MAX: usize = 80;
    let mut out: String = text
        .chars()
        .take(MAX)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if text.chars().count() > MAX {
        out.push('…');
    }
    out
}

/// The archived share of a [`CommandError::ColumnInUse`] message: `" (N archived)"` when the
/// column has archived cards, empty otherwise.
fn archived_part(archived: &usize) -> String {
    if *archived > 0 {
        format!(" ({archived} archived)")
    } else {
        String::new()
    }
}

fn summarize(diagnostics: &[Diagnostic]) -> String {
    let shown: Vec<String> = diagnostics
        .iter()
        .take(3)
        .map(ToString::to_string)
        .collect();
    let more = diagnostics.len().saturating_sub(3);
    if more == 0 {
        shown.join("; ")
    } else {
        format!("{}; and {more} more", shown.join("; "))
    }
}

/// Where a card goes in its column.
enum Position {
    End,
    Top,
    Before(String),
    After(String),
}

fn position(
    top: bool,
    before: Option<&String>,
    after: Option<&String>,
) -> Result<Option<Position>, CommandError> {
    match (top, before, after) {
        (false, None, None) => Ok(None),
        (true, None, None) => Ok(Some(Position::Top)),
        (false, Some(b), None) => Ok(Some(Position::Before(b.clone()))),
        (false, None, Some(a)) => Ok(Some(Position::After(a.clone()))),
        _ => Err(CommandError::ConflictingPosition),
    }
}

/// Runs `cmd` on `board`. All or nothing: on `Err` the board is unchanged.
///
/// `board.init` is refused here; use [`Board::init`] (and [`crate::fs::run`], which does it when
/// the directory has no `board.md`).
///
/// # Errors
/// A [`CommandError`] saying what is wrong and what is valid. A command whose result has an
/// error diagnostic that the board did not have before is refused with
/// [`CommandError::WouldInvalidate`].
pub fn execute(board: &mut Board, cmd: &Command) -> Result<Outcome, CommandError> {
    let mut known = error_counts(&check(board));
    let mut work = board.clone();
    let outcome = apply_command(&mut work, cmd)?;
    let fresh: Vec<Diagnostic> = check(&work)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .filter(|d| match known.get_mut(&diagnostic_key(d)) {
            Some(left) if *left > 0 => {
                *left -= 1;
                false
            }
            _ => true,
        })
        .collect();
    if !fresh.is_empty() {
        return Err(CommandError::WouldInvalidate(fresh));
    }
    *board = work;
    Ok(outcome)
}

/// Runs `cmds` in order, all or nothing: on `Err((index, error))` the board is unchanged.
///
/// # Errors
/// The index of the first failing command and its error.
pub fn execute_batch(
    board: &mut Board,
    cmds: &[Command],
) -> Result<Vec<Outcome>, (usize, CommandError)> {
    let mut work = board.clone();
    let mut outcomes = Vec::with_capacity(cmds.len());
    for (index, cmd) in cmds.iter().enumerate() {
        outcomes.push(execute(&mut work, cmd).map_err(|e| (index, e))?);
    }
    *board = work;
    Ok(outcomes)
}

/// Identity of a diagnostic for the "no new errors" guard: code and file, without the message
/// (which can embed lists that change, such as the columns in E007) or the line.
fn diagnostic_key(d: &Diagnostic) -> (String, String) {
    (d.code.to_string(), d.file.clone())
}

/// How many error diagnostics each (code, file) has.
fn error_counts(diagnostics: &[Diagnostic]) -> BTreeMap<(String, String), usize> {
    let mut counts = BTreeMap::new();
    for d in diagnostics.iter().filter(|d| d.severity == Severity::Error) {
        *counts.entry(diagnostic_key(d)).or_insert(0) += 1;
    }
    counts
}

fn apply_command(board: &mut Board, cmd: &Command) -> Result<Outcome, CommandError> {
    let id = match cmd {
        Command::BoardInit { .. } => return Err(CommandError::AlreadyInitialised),
        Command::CardAdd {
            title,
            column,
            lane,
            labels,
            for_lane,
            description,
            id,
            top,
            before,
            after,
        } => {
            let pos = position(*top, before.as_ref(), after.as_ref())?;
            card_add(
                board,
                title,
                &CardAddParams {
                    column: column.as_deref(),
                    lane: lane.as_deref(),
                    labels: labels.as_deref(),
                    for_lane: for_lane.as_deref(),
                    description: description.as_deref(),
                    id: id.as_deref(),
                },
                pos,
            )?
        }
        Command::CardMove {
            id,
            column,
            lane,
            top,
            before,
            after,
        } => {
            let pos = position(*top, before.as_ref(), after.as_ref())?;
            card_move(board, id, column.as_deref(), lane.as_deref(), pos)?;
            id.clone()
        }
        Command::CardEdit {
            id,
            title,
            description,
            append,
            labels,
            for_lane,
            if_unchanged,
        } => {
            card_edit(
                board,
                id,
                &CardEditParams {
                    title: title.as_deref(),
                    description: description.as_deref(),
                    append: append.as_deref(),
                    labels: labels.as_deref(),
                    for_lane: for_lane.as_deref(),
                },
                if_unchanged.as_deref(),
            )?;
            id.clone()
        }
        Command::CardRemove { id } => {
            board
                .cards
                .remove(id)
                .ok_or_else(|| CommandError::UnknownCard(flat(id)))?;
            id.clone()
        }
        Command::CardArchive { id } => {
            card_archive(board, id)?;
            id.clone()
        }
        Command::CardUnarchive { id } => {
            card_unarchive(board, id)?;
            id.clone()
        }
        Command::ColumnAdd { name, id, before } => {
            column_add(board, name, id.as_deref(), before.as_deref())?
        }
        Command::ColumnRename { column, name } => {
            one_line("column name", name)?;
            let column = resolve_column(board, column)?;
            board.board.rename_column(&column, name)?;
            column
        }
        Command::ColumnMove { column, before } => {
            let column = resolve_column(board, column)?;
            let before = before
                .as_deref()
                .map(|b| resolve_column(board, b))
                .transpose()?;
            board.board.move_column(&column, before.as_deref())?;
            column
        }
        Command::ColumnRemove { column, move_to } => {
            column_remove(board, column, move_to.as_deref())?
        }
        Command::LaneAdd {
            name,
            id,
            color,
            before,
        } => lane_add(
            board,
            name,
            id.as_deref(),
            color.as_deref(),
            before.as_deref(),
        )?,
        Command::LaneColor { lane, color } => {
            let lane = resolve_lane(board, lane)?;
            let color = lane_color_param(color)?;
            board.board.set_lane_color(&lane, color)?;
            lane
        }
        Command::LaneRename { lane, name } => {
            one_line("lane name", name)?;
            let lane = resolve_lane(board, lane)?;
            board.board.rename_lane(&lane, name)?;
            lane
        }
        Command::LaneMove { lane, before } => {
            let lane = resolve_lane(board, lane)?;
            let before = before
                .as_deref()
                .map(|b| resolve_lane(board, b))
                .transpose()?;
            board.board.move_lane(&lane, before.as_deref())?;
            lane
        }
        Command::LaneRemove { lane, move_to } => lane_remove(board, lane, move_to.as_deref())?,
        Command::RuleAdd { text, lane } => rule_add(board, text, lane.as_deref())?,
        Command::RuleRemove { text, lane } => rule_remove(board, text, lane.as_deref())?,
        Command::DocAdd {
            title,
            body,
            id,
            parent,
            top,
            before,
            after,
        } => {
            let pos = position(*top, before.as_ref(), after.as_ref())?;
            doc_add(
                board,
                title,
                body.as_deref(),
                id.as_deref(),
                parent.as_deref().filter(|p| !p.is_empty()),
                pos,
            )?
        }
        Command::DocEdit {
            id,
            title,
            body,
            append,
            if_unchanged,
        } => {
            doc_edit(
                board,
                id,
                &DocEditParams {
                    title: title.as_deref(),
                    body: body.as_deref(),
                    append: append.as_deref(),
                },
                if_unchanged.as_deref(),
            )?;
            id.clone()
        }
        Command::DocMove {
            id,
            parent,
            top,
            before,
            after,
        } => {
            let pos = position(*top, before.as_ref(), after.as_ref())?;
            if pos.is_none() && parent.is_none() {
                return Err(CommandError::Invalid(
                    "nothing to do: give one of `top`, `before`, `after`, `parent`".into(),
                ));
            }
            doc_move(board, id, parent.as_deref(), pos)?;
            id.clone()
        }
        Command::DocRemove { id } => {
            let children = board.doc_children(id);
            if !children.is_empty() {
                return Err(CommandError::Invalid(format!(
                    "doc '{}' still has child docs; move or remove them first: {}",
                    flat(id),
                    children.join(", ")
                )));
            }
            board
                .docs
                .remove(id)
                .ok_or_else(|| CommandError::UnknownDoc(flat(id)))?;
            id.clone()
        }
    };
    Ok(Outcome { id })
}

// ---- board.init ----

impl Board {
    /// A new board in memory: `board.md` with `title` and one column per name, no cards.
    /// Column ids are the slugs of the names, made unique with `-2`, `-3`, ….
    ///
    /// # Errors
    /// An empty or multi-line title or column name, or no columns at all.
    pub fn init(title: &str, columns: &[String]) -> Result<Self, CommandError> {
        one_line("board title", title)?;
        if columns.is_empty() {
            return Err(CommandError::Invalid(
                "board.init needs at least one column name in `columns`, e.g. [\"Todo\",\"Doing\",\"Done\"]".into(),
            ));
        }
        let skeleton = format!("---\nmarkban: {SUPPORTED_VERSION}\ntitle:\ncolumns:\n---\n");
        let mut file =
            BoardFile::parse(&skeleton).map_err(|e| CommandError::Invalid(e.to_string()))?;
        file.frontmatter
            .set("title", title)
            .map_err(|e| CommandError::Invalid(e.to_string()))?;
        let mut taken = BTreeSet::new();
        for name in columns {
            one_line("column name", name)?;
            let id = unique_id(&slug(name), None, |c| taken.contains(c))?;
            file.add_column(&id, name, None)?;
            taken.insert(id);
        }
        Ok(Self {
            board: file,
            cards: BTreeMap::new(),
            ignored: Vec::new(),
            taken: BTreeSet::new(),
            docs: BTreeMap::new(),
            docs_ignored: Vec::new(),
            docs_taken: BTreeSet::new(),
        })
    }
}

// ---- helpers ----

fn one_line(label: &str, value: &str) -> Result<(), CommandError> {
    if value.trim().is_empty() {
        return Err(CommandError::Invalid(format!("{label} must not be empty")));
    }
    if value.contains(['\n', '\r']) {
        return Err(CommandError::Invalid(format!("{label} must be one line")));
    }
    Ok(())
}

/// `base`, or `base-2`, `base-3`, … (kept within `max_len`) until `taken` is false.
fn unique_id(
    base: &str,
    max_len: Option<usize>,
    taken: impl Fn(&str) -> bool,
) -> Result<String, CommandError> {
    if !taken(base) {
        return Ok(base.to_string());
    }
    (2_usize..)
        .map(|n| {
            let suffix = format!("-{n}");
            let keep = max_len.map_or(base.len(), |m| m.saturating_sub(suffix.len()));
            let stem = base.get(..keep.min(base.len())).unwrap_or(base);
            format!("{}{suffix}", stem.trim_end_matches('-'))
        })
        .find(|candidate| !taken(candidate))
        .ok_or_else(|| CommandError::Invalid("no free id".into()))
}

/// `(id, name)` of every usable item (column or lane) in board order.
fn usable(items: Vec<crate::board::Column>) -> Vec<(String, String)> {
    items
        .into_iter()
        .filter_map(|c| {
            let id = c.id.filter(|id| is_valid_id(id))?;
            Some((id, c.name.unwrap_or_default()))
        })
        .collect()
}

/// `(id, name)` of every usable column, in board order.
fn columns(board: &Board) -> Vec<(String, String)> {
    usable(board.board.columns())
}

/// `(id, name)` of every usable lane, in board order.
fn lanes(board: &Board) -> Vec<(String, String)> {
    usable(board.board.lanes())
}

/// The id of the item that `wanted` names: an id first, then a name, case-insensitively.
fn find_named(items: &[(String, String)], wanted: &str) -> Option<String> {
    let lower = wanted.to_lowercase();
    items
        .iter()
        .find(|(id, _)| id.to_lowercase() == lower)
        .or_else(|| items.iter().find(|(_, name)| name.to_lowercase() == lower))
        .map(|(id, _)| id.clone())
}

fn valid_list(items: &[(String, String)], none: &str) -> String {
    if items.is_empty() {
        none.to_string()
    } else {
        items
            .iter()
            .map(|(id, name)| format!("{id} ({name})"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn resolve_column(board: &Board, wanted: &str) -> Result<String, CommandError> {
    let columns = columns(board);
    find_named(&columns, wanted).ok_or_else(|| CommandError::UnknownColumn {
        name: flat(wanted),
        valid: valid_list(&columns, "(none; add one with column.add)"),
    })
}

fn resolve_lane(board: &Board, wanted: &str) -> Result<String, CommandError> {
    let lanes = lanes(board);
    find_named(&lanes, wanted).ok_or_else(|| CommandError::UnknownLane {
        name: flat(wanted),
        valid: valid_list(&lanes, "(none; add one with lane.add)"),
    })
}

fn card_lane(card: &CardFile) -> Option<String> {
    card.get("lane")?.ok().filter(|v| !v.is_empty())
}

/// Writes `lane` right after `column`, or removes the `lane` line when there is none.
fn set_lane(card: &mut CardFile, lane: Option<&str>) -> Result<(), CommandError> {
    match lane {
        Some(lane) => broken(card)?
            .set_after("lane", lane, "column")
            .map_err(|e| CommandError::Invalid(e.to_string())),
        None => {
            broken(card)?.remove("lane");
            Ok(())
        }
    }
}

/// Resolves a `lane` parameter: `""` is "no lane" (`None`), anything else must be a lane.
fn resolve_lane_param(board: &Board, wanted: &str) -> Result<Option<String>, CommandError> {
    if wanted.is_empty() {
        Ok(None)
    } else {
        resolve_lane(board, wanted).map(Some)
    }
}

/// Validates labels and joins them into the value of the `labels` key.
fn labels_value(labels: &[String]) -> Result<Vec<String>, CommandError> {
    let mut out: Vec<String> = Vec::new();
    for label in labels {
        if let Some(problem) = label_problem(label) {
            return Err(CommandError::Invalid(format!(
                "label '{}' {problem}; a label is short text without a comma or line break",
                flat(label)
            )));
        }
        let label = label.trim();
        if !out.iter().any(|seen| seen == label) {
            out.push(label.to_string());
        }
    }
    Ok(out)
}

/// Writes `key` after the first of the `anchors` the card has (it goes last without any).
fn set_after_any(
    card: &mut CardFile,
    key: &str,
    value: &str,
    anchors: &[&str],
) -> Result<(), CommandError> {
    let fm = broken(card)?;
    let anchor = anchors
        .iter()
        .find(|a| fm.get(a).is_some())
        .copied()
        .unwrap_or("column");
    fm.set_after(key, value, anchor)
        .map_err(|e| CommandError::Invalid(e.to_string()))
}

/// Writes the `labels` key (none removes it).
fn set_labels(card: &mut CardFile, labels: &[String]) -> Result<(), CommandError> {
    if labels.is_empty() {
        broken(card)?.remove("labels");
        Ok(())
    } else {
        set_after_any(
            card,
            "labels",
            &labels.join(", "),
            &["for", "lane", "column"],
        )
    }
}

/// Writes the `for` key (none removes it).
fn set_for(card: &mut CardFile, lane: Option<&str>) -> Result<(), CommandError> {
    match lane {
        Some(lane) => set_after_any(card, "for", lane, &["lane", "column"]),
        None => {
            broken(card)?.remove("for");
            Ok(())
        }
    }
}

fn card_column(card: &CardFile) -> Option<String> {
    card.get("column")?.ok().filter(|v| !v.is_empty())
}

fn card_order(card: &CardFile) -> Option<Decimal> {
    Decimal::parse(&card.get("order")?.ok()?)
}

/// Active cards of `column` except `exclude`, in spec sort order, with their valid order.
/// Archived cards are invisible: they are not neighbours, not top or end anchors.
fn column_cards(
    board: &Board,
    column: &str,
    exclude: Option<&str>,
) -> Vec<(String, Option<Decimal>)> {
    let mut cards: Vec<(String, Option<Decimal>)> = board
        .cards
        .iter()
        .filter(|(id, card)| {
            Some(id.as_str()) != exclude
                && card_column(card).as_deref() == Some(column)
                && !card.is_archived()
        })
        .map(|(id, card)| (id.clone(), card_order(card)))
        .collect();
    cards.sort_by(|a, b| match (&a.1, &b.1) {
        (Some(x), Some(y)) => x.cmp(y).then_with(|| a.0.cmp(&b.0)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.0.cmp(&b.0),
    });
    cards
}

/// The order for `subject` at `pos` in `column`, `None` for "no `order` key": the end of a
/// column that has cards without a valid `order`, which sort after every ordered card.
/// Never touches other cards.
fn allocate(
    board: &Board,
    column: &str,
    subject: &str,
    pos: &Position,
) -> Result<Option<Decimal>, CommandError> {
    let cards = column_cards(board, column, Some(subject));
    allocate_in(
        &cards,
        subject,
        pos,
        |anchor| match board.cards.get(anchor) {
            None => CommandError::UnknownCard(flat(anchor)),
            Some(card) if card.is_archived() => CommandError::AnchorArchived(anchor.to_string()),
            Some(card) => CommandError::AnchorElsewhere {
                anchor: anchor.to_string(),
                column: card_column(card).unwrap_or_default(),
                wanted: column.to_string(),
            },
        },
        |anchor| CommandError::AnchorUnordered(anchor.to_string()),
    )
}

/// The order for `subject` at `pos` among `items` (already in sort order, without `subject`).
/// `not_listed` explains an anchor that is not among `items`, `unordered` one without `order`.
fn allocate_in(
    items: &[(String, Option<Decimal>)],
    subject: &str,
    pos: &Position,
    not_listed: impl Fn(&str) -> CommandError,
    unordered: impl Fn(&str) -> CommandError,
) -> Result<Option<Decimal>, CommandError> {
    let mut ordered = items.iter().filter_map(|c| c.1.as_ref());
    let anchor = match pos {
        Position::End if items.iter().any(|c| c.1.is_none()) => return Ok(None),
        Position::End => {
            return Ok(Some(order::end(subject, ordered.next_back())?));
        }
        Position::Top => return Ok(Some(order::top(subject, ordered.next())?)),
        Position::Before(a) | Position::After(a) => a,
    };
    if anchor == subject {
        return Err(CommandError::AnchorIsSelf(anchor.clone()));
    }
    let Some(at) = items.iter().position(|c| &c.0 == anchor) else {
        return Err(not_listed(anchor));
    };
    let anchor_order = items
        .get(at)
        .and_then(|c| c.1.as_ref())
        .ok_or_else(|| unordered(anchor))?;
    let neighbour =
        |index: Option<usize>| index.and_then(|i| items.get(i)).and_then(|c| c.1.as_ref());
    Ok(Some(match pos {
        Position::Before(_) => match neighbour(at.checked_sub(1)) {
            Some(prev) => order::between(subject, prev, anchor_order)?,
            None => order::top(subject, Some(anchor_order))?,
        },
        _ => match neighbour(at.checked_add(1)) {
            Some(next) => order::between(subject, anchor_order, next)?,
            None => order::end(subject, Some(anchor_order))?,
        },
    }))
}

fn broken(card: &mut CardFile) -> Result<&mut crate::frontmatter::Frontmatter, CommandError> {
    let id = card.id.clone();
    card.frontmatter
        .as_mut()
        .ok_or(CommandError::CardBroken { id })
}

fn set(card: &mut CardFile, key: &str, value: &str) -> Result<(), CommandError> {
    broken(card)?
        .set(key, value)
        .map_err(|e| CommandError::Invalid(e.to_string()))
}

/// Writes `order`, or removes the key when there is none.
fn set_order(card: &mut CardFile, order: Option<&Decimal>) -> Result<(), CommandError> {
    match order {
        Some(order) => set(card, "order", &order.to_string()),
        None => {
            broken(card)?.remove("order");
            Ok(())
        }
    }
}

/// `text` with every line break turned into `eol`, without trailing line breaks.
fn with_eol(text: &str, eol: &str) -> String {
    text.trim_end_matches(['\n', '\r'])
        .replace("\r\n", "\n")
        .replace('\n', eol)
}

fn body_of(text: &str, eol: &str) -> String {
    let text = with_eol(text, eol);
    if text.is_empty() {
        String::new()
    } else {
        format!("{eol}{text}{eol}")
    }
}

// ---- cards ----

/// The optional fields of `card.add`.
struct CardAddParams<'a> {
    column: Option<&'a str>,
    lane: Option<&'a str>,
    labels: Option<&'a [String]>,
    for_lane: Option<&'a str>,
    description: Option<&'a str>,
    id: Option<&'a str>,
}

fn card_add(
    board: &mut Board,
    title: &str,
    params: &CardAddParams<'_>,
    pos: Option<Position>,
) -> Result<String, CommandError> {
    let CardAddParams {
        column,
        lane,
        labels,
        for_lane,
        description,
        id,
    } = *params;
    one_line("title", title)?;
    let lane = lane
        .map(|l| resolve_lane_param(board, l))
        .transpose()?
        .flatten();
    let for_lane = for_lane
        .map(|l| resolve_lane_param(board, l))
        .transpose()?
        .flatten();
    let labels = labels.map(labels_value).transpose()?.unwrap_or_default();
    let column = match column {
        Some(c) => resolve_column(board, c)?,
        None => columns(board)
            .into_iter()
            .next()
            .map(|(id, _)| id)
            .ok_or_else(|| {
                CommandError::Invalid("board has no columns; add one with column.add".into())
            })?,
    };
    let id = match id {
        Some(id) if !is_valid_id(id) || id.len() > MAX_ID_LEN => {
            return Err(CommandError::Invalid(format!(
                "'{}' is not a valid id; use lowercase letters, digits and single '-', at most {MAX_ID_LEN} characters",
                flat(id)
            )));
        }
        Some(id) if board.id_taken(id) => {
            return Err(CommandError::CardExists(id.to_string()));
        }
        Some(id) => id.to_string(),
        None => unique_id(&slug(title), Some(MAX_ID_LEN), |c| board.id_taken(c))?,
    };
    let order = allocate(board, &column, &id, &pos.unwrap_or(Position::End))?;
    let mut card = CardFile::parse(&id, "---\n---\n");
    set(&mut card, "title", title)?;
    set(&mut card, "column", &column)?;
    if let Some(lane) = &lane {
        set_lane(&mut card, Some(lane))?;
    }
    if let Some(for_lane) = &for_lane {
        set_for(&mut card, Some(for_lane))?;
    }
    set_labels(&mut card, &labels)?;
    set_order(&mut card, order.as_ref())?;
    card.body = body_of(description.unwrap_or(""), "\n");
    board.cards.insert(id.clone(), card);
    Ok(id)
}

fn card_move(
    board: &mut Board,
    id: &str,
    column: Option<&str>,
    lane: Option<&str>,
    pos: Option<Position>,
) -> Result<(), CommandError> {
    let card = board
        .cards
        .get(id)
        .ok_or_else(|| CommandError::UnknownCard(flat(id)))?;
    if card.frontmatter.is_none() {
        return Err(CommandError::CardBroken { id: id.to_string() });
    }
    if card.is_archived() {
        return Err(CommandError::CardArchived(flat(id)));
    }
    let current = card_column(card);
    if column.is_none() && pos.is_none() && lane.is_none() {
        return Err(CommandError::Invalid(
            "nothing to do: give `column`, `lane` and/or one of `top`, `before`, `after`".into(),
        ));
    }
    let new_lane = lane.map(|l| resolve_lane_param(board, l)).transpose()?;
    // Only a lane change: the column and the place in it stay as they are.
    if column.is_none() && pos.is_none() {
        let card = board
            .cards
            .get_mut(id)
            .ok_or_else(|| CommandError::UnknownCard(flat(id)))?;
        return set_lane(card, new_lane.flatten().as_deref());
    }
    let target = match column {
        Some(c) => resolve_column(board, c)?,
        None => current.clone().ok_or_else(|| {
            CommandError::Invalid(format!("card '{id}' has no valid column; pass `column`"))
        })?,
    };
    let order = allocate(board, &target, id, &pos.unwrap_or(Position::End))?;
    let card = board
        .cards
        .get_mut(id)
        .ok_or_else(|| CommandError::UnknownCard(flat(id)))?;
    if let Some(new_lane) = new_lane {
        set_lane(card, new_lane.as_deref())?;
    }
    if current.as_deref() != Some(target.as_str()) {
        set(card, "column", &target)?;
    }
    set_order(card, order.as_ref())
}

/// `card.archive`: sets `archived: true`; the card keeps its column, order and everything else.
fn card_archive(board: &mut Board, id: &str) -> Result<(), CommandError> {
    let card = board
        .cards
        .get(id)
        .ok_or_else(|| CommandError::UnknownCard(flat(id)))?;
    if card.frontmatter.is_none() {
        return Err(CommandError::CardBroken { id: id.to_string() });
    }
    if card.is_archived() {
        return Err(CommandError::Invalid(format!(
            "card '{id}' is already archived"
        )));
    }
    let card = board
        .cards
        .get_mut(id)
        .ok_or_else(|| CommandError::UnknownCard(flat(id)))?;
    set(card, "archived", "true")
}

/// `card.unarchive`: removes the `archived` key line. Column and order are untouched, so the
/// card returns exactly to its old place.
fn card_unarchive(board: &mut Board, id: &str) -> Result<(), CommandError> {
    let card = board
        .cards
        .get_mut(id)
        .ok_or_else(|| CommandError::UnknownCard(flat(id)))?;
    if card.frontmatter.is_none() {
        return Err(CommandError::CardBroken { id: id.to_string() });
    }
    if !card.is_archived() {
        return Err(CommandError::Invalid(format!(
            "card '{id}' is not archived"
        )));
    }
    broken(card)?.remove("archived");
    Ok(())
}

/// The fields `card.edit` can change.
struct CardEditParams<'a> {
    title: Option<&'a str>,
    description: Option<&'a str>,
    append: Option<&'a str>,
    labels: Option<&'a [String]>,
    for_lane: Option<&'a str>,
}

fn card_edit(
    board: &mut Board,
    id: &str,
    params: &CardEditParams<'_>,
    if_unchanged: Option<&str>,
) -> Result<(), CommandError> {
    let CardEditParams {
        title,
        description,
        append,
        labels,
        for_lane,
    } = *params;
    if title.is_none()
        && description.is_none()
        && append.is_none()
        && labels.is_none()
        && for_lane.is_none()
    {
        return Err(CommandError::Invalid(
            "nothing to change: give `title`, `description`, `append`, `labels` and/or `for`"
                .into(),
        ));
    }
    let labels = labels.map(labels_value).transpose()?;
    let for_lane = for_lane.map(|l| resolve_lane_param(board, l)).transpose()?;
    if let Some(title) = title {
        one_line("title", title)?;
    }
    if let Some(expected) = if_unchanged
        && (expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(CommandError::Invalid(
            "`if_unchanged` must be the 64 hex digit sha256 of the card, as `show --json` prints it"
                .into(),
        ));
    }
    let card = board
        .cards
        .get_mut(id)
        .ok_or_else(|| CommandError::UnknownCard(flat(id)))?;
    if let Some(expected) = if_unchanged
        && !crate::sha256_hex(&card.to_bytes()).eq_ignore_ascii_case(expected)
    {
        return Err(CommandError::CardChanged { id: id.to_string() });
    }
    let eol = broken(card)?.dominant_eol();
    if let Some(title) = title {
        set(card, "title", title)?;
    }
    if let Some(for_lane) = for_lane {
        set_for(card, for_lane.as_deref())?;
    }
    if let Some(labels) = labels {
        set_labels(card, &labels)?;
    }
    if let Some(description) = description {
        card.body = body_of(description, eol);
    }
    if let Some(line) = append {
        append_body(card, &with_eol(line, eol), eol);
    }
    Ok(())
}

// ---- docs ----

/// The siblings under `parent` except `exclude`, in sibling order, with their valid order.
fn doc_items(
    board: &Board,
    parent: Option<&str>,
    exclude: Option<&str>,
) -> Vec<(String, Option<Decimal>)> {
    board
        .doc_siblings(parent)
        .into_iter()
        .filter(|(id, _)| Some(*id) != exclude)
        .map(|(id, order)| (id.to_string(), order))
        .collect()
}

/// The order for doc `subject` at `pos` among the docs under `parent`.
fn allocate_doc(
    board: &Board,
    subject: &str,
    parent: Option<&str>,
    pos: &Position,
) -> Result<Option<Decimal>, CommandError> {
    allocate_in(
        &doc_items(board, parent, Some(subject)),
        subject,
        pos,
        |anchor| {
            if board.docs.contains_key(anchor) {
                CommandError::Invalid(format!(
                    "anchor doc '{}' is not {}; anchor on a doc with the same parent",
                    flat(anchor),
                    match parent {
                        Some(p) => format!("under '{}'", flat(p)),
                        None => "at top level".to_string(),
                    }
                ))
            } else {
                CommandError::UnknownDoc(flat(anchor))
            }
        },
        |anchor| CommandError::DocAnchorUnordered(anchor.to_string()),
    )
}

/// Checks that `parent` is an existing doc and returns its key.
fn existing_parent<'a>(board: &'a Board, parent: &str) -> Result<&'a str, CommandError> {
    board
        .docs
        .get_key_value(parent)
        .map(|(key, _)| key.as_str())
        .ok_or_else(|| CommandError::UnknownDoc(flat(parent)))
}

/// Doc ids `markban doc <id>` cannot show, because they are subcommand names.
const RESERVED_DOC_IDS: [&str; 5] = ["add", "edit", "mv", "rm", "help"];

fn doc_add(
    board: &mut Board,
    title: &str,
    body: Option<&str>,
    id: Option<&str>,
    parent: Option<&str>,
    pos: Option<Position>,
) -> Result<String, CommandError> {
    one_line("title", title)?;
    let parent = parent.map(|p| existing_parent(board, p)).transpose()?;
    let id = match id {
        Some(id) if !is_valid_id(id) || id.len() > MAX_ID_LEN => {
            return Err(CommandError::Invalid(format!(
                "'{}' is not a valid id; use lowercase letters, digits and single '-', at most {MAX_ID_LEN} characters",
                flat(id)
            )));
        }
        Some(id) if RESERVED_DOC_IDS.contains(&id) => {
            return Err(CommandError::Invalid(format!(
                "'{id}' is reserved for the CLI (add, edit, mv, rm, help); pick another doc id"
            )));
        }
        Some(id) if board.doc_id_taken(id) => {
            return Err(CommandError::DocExists(id.to_string()));
        }
        Some(id) => id.to_string(),
        None => {
            let base = if title.chars().any(|c| c.is_ascii_alphanumeric()) {
                slug(title)
            } else {
                "doc".to_string()
            };
            unique_id(&base, Some(MAX_ID_LEN), |c| {
                RESERVED_DOC_IDS.contains(&c) || board.doc_id_taken(c)
            })?
        }
    };
    let order = allocate_doc(board, &id, parent, &pos.unwrap_or(Position::End))?;
    let parent = parent.map(str::to_string);
    let mut doc = CardFile::parse(&id, "---\n---\n");
    set(&mut doc, "title", title)?;
    if let Some(parent) = &parent {
        set(&mut doc, "parent", parent)?;
    }
    set_order(&mut doc, order.as_ref())?;
    doc.body = body_of(body.unwrap_or(""), "\n");
    board.docs.insert(id.clone(), doc);
    Ok(id)
}

fn doc_move(
    board: &mut Board,
    id: &str,
    parent: Option<&str>,
    pos: Option<Position>,
) -> Result<(), CommandError> {
    let doc = board
        .docs
        .get(id)
        .ok_or_else(|| CommandError::UnknownDoc(flat(id)))?;
    if doc.frontmatter.is_none() {
        return Err(CommandError::DocBroken { id: id.to_string() });
    }
    // `None`: keep the parent; `Some(None)`: top level; `Some(Some(p))`: under `p`.
    let new_parent: Option<Option<String>> = match parent {
        None => None,
        Some("") => Some(None),
        Some(p) => {
            let key = existing_parent(board, p)?;
            if key == id || board.doc_ancestors(key).contains(&id) {
                return Err(CommandError::Invalid(format!(
                    "cannot move doc '{}' under '{}': that is the doc itself or one of its child docs, which would make a cycle",
                    flat(id),
                    flat(p)
                )));
            }
            Some(Some(key.to_string()))
        }
    };
    let target: Option<String> = match &new_parent {
        Some(p) => p.clone(),
        None => board.doc_parent(id).map(str::to_string),
    };
    let order = allocate_doc(board, id, target.as_deref(), &pos.unwrap_or(Position::End))?;
    let doc = board
        .docs
        .get_mut(id)
        .ok_or_else(|| CommandError::UnknownDoc(flat(id)))?;
    match new_parent {
        Some(Some(p)) => set(doc, "parent", &p)?,
        Some(None) => {
            broken(doc)?.remove("parent");
        }
        None => {}
    }
    set_order(doc, order.as_ref())
}

/// The fields `doc.edit` can change.
struct DocEditParams<'a> {
    title: Option<&'a str>,
    body: Option<&'a str>,
    append: Option<&'a str>,
}

fn doc_edit(
    board: &mut Board,
    id: &str,
    params: &DocEditParams<'_>,
    if_unchanged: Option<&str>,
) -> Result<(), CommandError> {
    let DocEditParams {
        title,
        body,
        append,
    } = *params;
    if title.is_none() && body.is_none() && append.is_none() {
        return Err(CommandError::Invalid(
            "nothing to change: give `title`, `body` and/or `append`".into(),
        ));
    }
    if let Some(title) = title {
        one_line("title", title)?;
    }
    if let Some(expected) = if_unchanged
        && (expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(CommandError::Invalid(
            "`if_unchanged` must be the 64 hex digit sha256 of the doc, as `markban doc <id> --json` prints it"
                .into(),
        ));
    }
    let doc = board
        .docs
        .get_mut(id)
        .ok_or_else(|| CommandError::UnknownDoc(flat(id)))?;
    if let Some(expected) = if_unchanged
        && !crate::sha256_hex(&doc.to_bytes()).eq_ignore_ascii_case(expected)
    {
        return Err(CommandError::DocChanged { id: id.to_string() });
    }
    let eol = doc
        .frontmatter
        .as_ref()
        .ok_or_else(|| CommandError::DocBroken { id: id.to_string() })?
        .dominant_eol();
    if let Some(title) = title {
        set(doc, "title", title)?;
    }
    if let Some(body) = body {
        doc.body = body_of(body, eol);
    }
    if let Some(line) = append {
        append_body(doc, &with_eol(line, eol), eol);
    }
    Ok(())
}

/// Adds `line` (already with `eol` line breaks) at the end of the body.
fn append_body(file: &mut CardFile, line: &str, eol: &str) {
    if file.body.trim().is_empty() {
        file.body = format!("{eol}{line}{eol}");
    } else {
        if !file.body.ends_with('\n') {
            file.body.push_str(eol);
        }
        file.body.push_str(line);
        file.body.push_str(eol);
    }
}

// ---- lanes ----

/// A `color` parameter: a named colour, or `""` (`None`) to remove the key.
fn lane_color_param(color: &str) -> Result<Option<&str>, CommandError> {
    if color.is_empty() {
        Ok(None)
    } else if LANE_COLORS.contains(&color) {
        Ok(Some(color))
    } else {
        Err(CommandError::Invalid(format!(
            "'{}' is not a lane color; use {} (or \"\" to remove it)",
            flat(color),
            LANE_COLORS.join(", ")
        )))
    }
}

// ---- rules ----

/// Longest rule, in characters.
const MAX_RULE_CHARS: usize = 300;

/// The lane id a rule command acts on (`None`: the board), and the rules that list holds.
fn rule_scope(
    board: &Board,
    lane: Option<&str>,
) -> Result<(Option<String>, Vec<String>), CommandError> {
    match lane {
        None => Ok((None, board.board.rules())),
        Some(wanted) => {
            let id = resolve_lane(board, wanted)?;
            let rules = board
                .board
                .lanes()
                .into_iter()
                .find(|l| l.id.as_deref() == Some(id.as_str()))
                .map(|l| l.rules)
                .unwrap_or_default();
            Ok((Some(id), rules))
        }
    }
}

fn rule_add(board: &mut Board, text: &str, lane: Option<&str>) -> Result<String, CommandError> {
    one_line("rule text", text)?;
    if text.chars().count() > MAX_RULE_CHARS {
        return Err(CommandError::Invalid(format!(
            "rule text must be at most {MAX_RULE_CHARS} characters; shorten it"
        )));
    }
    let (lane, rules) = rule_scope(board, lane)?;
    let text = text.trim();
    if rules.iter().any(|r| r == text) {
        return Err(CommandError::Invalid(format!(
            "rule '{}' already exists{}",
            flat(text),
            lane.as_deref()
                .map_or_else(String::new, |l| format!(" in lane '{l}'"))
        )));
    }
    board.board.add_rule(lane.as_deref(), text)?;
    Ok(lane.unwrap_or_else(|| "board".to_string()))
}

fn rule_remove(board: &mut Board, text: &str, lane: Option<&str>) -> Result<String, CommandError> {
    let (lane, rules) = rule_scope(board, lane)?;
    let text = text.trim();
    if !board.board.remove_rule(lane.as_deref(), text)? {
        let existing = if rules.is_empty() {
            "(none)".to_string()
        } else {
            rules
                .iter()
                .map(|r| format!("'{}'", flat(r)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let scope = lane
            .as_deref()
            .map_or_else(|| "board".to_string(), |l| format!("lane '{l}'"));
        return Err(CommandError::Invalid(format!(
            "no {scope} rule '{}'; rules: {existing}",
            flat(text),
        )));
    }
    Ok(lane.unwrap_or_else(|| "board".to_string()))
}

fn lane_add(
    board: &mut Board,
    name: &str,
    id: Option<&str>,
    color: Option<&str>,
    before: Option<&str>,
) -> Result<String, CommandError> {
    one_line("lane name", name)?;
    let color = color.map(lane_color_param).transpose()?.flatten();
    let before = before.map(|b| resolve_lane(board, b)).transpose()?;
    let existing: BTreeSet<String> = board
        .board
        .lanes()
        .into_iter()
        .filter_map(|c| c.id)
        .collect();
    let id = match id {
        Some(id) if !is_valid_id(id) => {
            return Err(CommandError::Invalid(format!(
                "'{}' is not a valid lane id; use lowercase letters, digits and single '-'",
                flat(id)
            )));
        }
        Some(id) => id.to_string(),
        None => unique_id(&slug(name), None, |c| existing.contains(c))?,
    };
    board
        .board
        .add_lane_with_color(&id, name, color, before.as_deref())?;
    Ok(id)
}

fn lane_remove(
    board: &mut Board,
    lane: &str,
    move_to: Option<&str>,
) -> Result<String, CommandError> {
    let lane = resolve_lane(board, lane)?;
    // Every card in the lane, archived included: they count for the refusal and move along.
    let members: Vec<String> = board
        .cards
        .iter()
        .filter(|(_, card)| card_lane(card).as_deref() == Some(lane.as_str()))
        .map(|(id, _)| id.clone())
        .collect();
    let target = move_to.map(|t| resolve_lane_param(board, t)).transpose()?;
    if !members.is_empty() {
        let archived = members
            .iter()
            .filter(|id| board.cards.get(*id).is_some_and(CardFile::is_archived))
            .count();
        let Some(target) = target else {
            return Err(CommandError::LaneInUse {
                lane,
                count: members.len(),
                archived,
            });
        };
        if target.as_deref() == Some(lane.as_str()) {
            return Err(CommandError::Invalid(format!(
                "`move_to` cannot be the lane being removed itself ('{lane}'); pick another lane"
            )));
        }
        for id in members {
            let card = board
                .cards
                .get_mut(&id)
                .ok_or_else(|| CommandError::UnknownCard(flat(&id)))?;
            set_lane(card, target.as_deref())?;
        }
    }
    // Cards meant for the lane lose their `for` key: the lane is gone.
    for card in board.cards.values_mut() {
        if card.get("for").and_then(Result::ok).as_deref() == Some(lane.as_str()) {
            set_for(card, None)?;
        }
    }
    board.board.remove_lane(&lane)?;
    Ok(lane)
}

// ---- columns ----

fn column_add(
    board: &mut Board,
    name: &str,
    id: Option<&str>,
    before: Option<&str>,
) -> Result<String, CommandError> {
    one_line("column name", name)?;
    let before = before.map(|b| resolve_column(board, b)).transpose()?;
    let existing: BTreeSet<String> = board
        .board
        .columns()
        .into_iter()
        .filter_map(|c| c.id)
        .collect();
    let id = match id {
        Some(id) if !is_valid_id(id) => {
            return Err(CommandError::Invalid(format!(
                "'{}' is not a valid column id; use lowercase letters, digits and single '-'",
                flat(id)
            )));
        }
        Some(id) => id.to_string(),
        None => unique_id(&slug(name), None, |c| existing.contains(c))?,
    };
    board.board.add_column(&id, name, before.as_deref())?;
    Ok(id)
}

fn column_remove(
    board: &mut Board,
    column: &str,
    move_to: Option<&str>,
) -> Result<String, CommandError> {
    let column = resolve_column(board, column)?;
    // Every card of the column, archived included (they count for the refusal and move along).
    // Active cards come first in their sort order (so they keep their relative order at the
    // target), then the archived ones by id.
    let mut members: Vec<String> = column_cards(board, &column, None)
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    members.extend(
        board
            .cards
            .iter()
            .filter(|(_, card)| {
                card.is_archived() && card_column(card).as_deref() == Some(column.as_str())
            })
            .map(|(id, _)| id.clone()),
    );
    if !members.is_empty() {
        let archived = members
            .iter()
            .filter(|id| board.cards.get(*id).is_some_and(CardFile::is_archived))
            .count();
        let Some(target) = move_to else {
            return Err(CommandError::ColumnInUse {
                column,
                count: members.len(),
                archived,
            });
        };
        let target = resolve_column(board, target)?;
        if target == column {
            return Err(CommandError::Invalid(format!(
                "`move_to` cannot be the column being removed itself ('{column}'); pick another column"
            )));
        }
        for id in members {
            let is_archived = board.cards.get(&id).is_some_and(CardFile::is_archived);
            if is_archived {
                // `card_move` refuses archived cards; they only change their `column` key and
                // keep their order, so unarchiving puts them back in place.
                let card = board
                    .cards
                    .get_mut(&id)
                    .ok_or_else(|| CommandError::UnknownCard(flat(&id)))?;
                set(card, "column", &target)?;
            } else {
                card_move(board, &id, Some(&target), None, Some(Position::End))?;
            }
        }
    } else if let Some(target) = move_to {
        resolve_column(board, target)?;
    }
    board.board.remove_column(&column)?;
    Ok(column)
}
