//! The lossless board model: `board.md`, card files, and the board built from them.

use crate::diagnostic::{Code, Diagnostic};
use crate::frontmatter::{
    Frontmatter, FrontmatterError, ValueError, format_value, key_line, line_number, parse_value,
    rewrite_line, strip_eol,
};
use crate::order::Decimal;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use thiserror::Error;

const COLUMN_ITEM_PREFIX: &str = "  - ";
const ITEM_KEY_INDENT: usize = 4;
const COLUMNS: &str = "columns";
const LANES: &str = "lanes";
const RULES: &str = "rules";
const RULE_ITEM_PREFIX: &str = "  - ";
const LANE_RULE_ITEM_PREFIX: &str = "      - ";
const LANE_RULE_INDENT: &str = "      ";

/// The named lane colours, in the order lanes take them by position.
pub const LANE_COLORS: [&str; 7] = ["blue", "violet", "amber", "green", "red", "teal", "slate"];

/// A column mutation was refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BoardError {
    #[error("board.md has no `columns:` block; add a line `columns:` to its frontmatter")]
    NoColumnsBlock,
    #[error("'{0}' is not a column of this board")]
    UnknownColumn(String),
    #[error("column '{0}' already exists")]
    DuplicateColumn(String),
    #[error("'{0}' is not a lane of this board")]
    UnknownLane(String),
    #[error("lane '{0}' already exists")]
    DuplicateLane(String),
    #[error(transparent)]
    Value(#[from] ValueError),
}

/// One item of the `columns:` or `lanes:` block, as found in the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub id: Option<String>,
    pub name: Option<String>,
    /// The item's `color` value (lanes), `None` when absent or empty.
    pub color: Option<String>,
    /// Index of the `color` line in the frontmatter lines.
    pub color_at: Option<usize>,
    /// The item's `rules` list (items with an empty value are left out).
    pub rules: Vec<String>,
    /// Index of the item's `rules:` line in the frontmatter lines.
    pub rules_at: Option<usize>,
    /// Index after the last line of the item's `rules` list; meaningful when `rules_at` is set.
    pub rules_end: usize,
    /// Value errors (key, error) found in `id` or `name`.
    pub errors: Vec<(&'static str, ValueError)>,
    /// Index of the item's first line in the frontmatter lines.
    pub start: usize,
    /// Index after the item's last line.
    pub end: usize,
}

impl Column {
    /// 1-based file line of the item.
    #[must_use]
    pub fn line(&self) -> u32 {
        line_number(self.start)
    }
}

/// `board.md`: frontmatter plus the description (everything after the closing `---`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardFile {
    pub frontmatter: Frontmatter,
    pub description: String,
}

impl BoardFile {
    /// # Errors
    /// The frontmatter is missing or unterminated.
    pub fn parse(text: &str) -> Result<Self, FrontmatterError> {
        let (frontmatter, body) = Frontmatter::split(text)?;
        Ok(Self {
            frontmatter,
            description: body.to_string(),
        })
    }

    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_string().into_bytes()
    }

    /// `(header index, block end)`: the `key:` line and the index after the block's last
    /// non-blank line.
    fn block(&self, key: &str) -> Option<(usize, usize)> {
        let lines = self.frontmatter.lines();
        let header = lines.iter().position(
            |l| matches!(key_line(strip_eol(l)), Some((k, rest)) if k == key && rest.trim().is_empty()),
        )?;
        let mut end = header + 1;
        let mut index = end;
        while let Some(line) = lines.get(index) {
            let text = strip_eol(line);
            if text.trim().is_empty() {
                index += 1;
            } else if text.starts_with([' ', '\t']) {
                index += 1;
                end = index;
            } else {
                break;
            }
        }
        Some((header, end))
    }

    /// Whether `board.md` has a `columns:` block.
    #[must_use]
    pub fn has_columns_block(&self) -> bool {
        self.block(COLUMNS).is_some()
    }

    /// Whether `board.md` has a `lanes:` block.
    #[must_use]
    pub fn has_lanes_block(&self) -> bool {
        self.block(LANES).is_some()
    }

    /// The column items in file order.
    #[must_use]
    pub fn columns(&self) -> Vec<Column> {
        self.items(COLUMNS)
    }

    /// The lane items in file order.
    #[must_use]
    pub fn lanes(&self) -> Vec<Column> {
        self.items(LANES)
    }

    fn items(&self, key: &str) -> Vec<Column> {
        let Some((header, end)) = self.block(key) else {
            return Vec::new();
        };
        let lines = self.frontmatter.lines();
        let starts: Vec<usize> = (header + 1..end)
            .filter(|&i| {
                lines
                    .get(i)
                    .is_some_and(|l| strip_eol(l).starts_with(COLUMN_ITEM_PREFIX))
            })
            .collect();
        starts
            .iter()
            .enumerate()
            .map(|(n, &start)| {
                let item_end = starts.get(n + 1).copied().unwrap_or(end);
                parse_item(lines, start, item_end)
            })
            .collect()
    }

    fn find_item(&self, key: &str, id: &str) -> Result<Column, BoardError> {
        self.items(key)
            .into_iter()
            .find(|c| c.id.as_deref() == Some(id))
            .ok_or_else(|| unknown(key, id))
    }

    /// Line index where an item goes: before item `before`, or at the end of the block.
    fn insertion_point(&self, key: &str, before: Option<&str>) -> Result<usize, BoardError> {
        let (_, end) = self.block(key).ok_or(BoardError::NoColumnsBlock)?;
        match before {
            Some(id) => Ok(self.find_item(key, id)?.start),
            None => Ok(end),
        }
    }

    /// Changes the `name` line of a column (adds one when the item has none).
    ///
    /// # Errors
    /// Unknown column, or a name with a line break.
    pub fn rename_column(&mut self, id: &str, name: &str) -> Result<(), BoardError> {
        self.rename_item(COLUMNS, id, name)
    }

    /// Changes the `name` line of a lane (adds one when the item has none).
    ///
    /// # Errors
    /// Unknown lane, or a name with a line break.
    pub fn rename_lane(&mut self, id: &str, name: &str) -> Result<(), BoardError> {
        self.rename_item(LANES, id, name)
    }

    fn rename_item(&mut self, key: &str, id: &str, name: &str) -> Result<(), BoardError> {
        if name.contains(['\n', '\r']) {
            return Err(ValueError::Newline.into());
        }
        let column = self.find_item(key, id)?;
        let eol = self.frontmatter.dominant_eol();
        let lines = self.frontmatter.lines_mut();
        let existing = (column.start..column.end).find(|&i| {
            lines.get(i).is_some_and(|l| {
                matches!(item_key(strip_eol(l), i == column.start), Some(("name", _)))
            })
        });
        match existing {
            Some(i) => {
                if let Some(slot) = lines.get_mut(i) {
                    *slot = rewrite_line(slot, ITEM_KEY_INDENT, "name", name);
                }
            }
            None => {
                let last = (column.start..column.end)
                    .rev()
                    .find(|&i| {
                        lines
                            .get(i)
                            .is_some_and(|l| !strip_eol(l).trim().is_empty())
                    })
                    .unwrap_or(column.start);
                let line = rewrite_line(&format!("    name:{eol}"), ITEM_KEY_INDENT, "name", name);
                lines.insert((last + 1).min(lines.len()), line);
            }
        }
        Ok(())
    }

    /// Adds a column item before column `before`, or at the end.
    ///
    /// # Errors
    /// No columns block, duplicate id, unknown anchor, or a value with a line break.
    pub fn add_column(
        &mut self,
        id: &str,
        name: &str,
        before: Option<&str>,
    ) -> Result<(), BoardError> {
        self.add_item(COLUMNS, id, name, before)
    }

    /// Adds a lane item before lane `before`, or at the end. Creates the `lanes:` block (at
    /// the end of the frontmatter) when the board has none.
    ///
    /// # Errors
    /// Duplicate id, unknown anchor, or a value with a line break.
    pub fn add_lane(
        &mut self,
        id: &str,
        name: &str,
        before: Option<&str>,
    ) -> Result<(), BoardError> {
        self.add_lane_with_color(id, name, None, before)
    }

    /// [`BoardFile::add_lane`] with an optional `color` line after the name.
    ///
    /// # Errors
    /// As [`BoardFile::add_lane`].
    pub fn add_lane_with_color(
        &mut self,
        id: &str,
        name: &str,
        color: Option<&str>,
        before: Option<&str>,
    ) -> Result<(), BoardError> {
        if color.is_some_and(|c| c.contains(['\n', '\r'])) {
            return Err(ValueError::Newline.into());
        }
        if self.block(LANES).is_none() {
            let eol = self.frontmatter.dominant_eol();
            self.frontmatter.lines_mut().push(format!("{LANES}:{eol}"));
        }
        self.add_item(LANES, id, name, before)?;
        if let Some(color) = color {
            self.set_lane_color(id, Some(color))?;
        }
        Ok(())
    }

    /// Sets the `color` line of a lane (after `name`, or in place), or removes it with `None`.
    ///
    /// # Errors
    /// Unknown lane, or a value with a line break.
    pub fn set_lane_color(&mut self, id: &str, color: Option<&str>) -> Result<(), BoardError> {
        if color.is_some_and(|c| c.contains(['\n', '\r'])) {
            return Err(ValueError::Newline.into());
        }
        let lane = self.find_item(LANES, id)?;
        let eol = self.frontmatter.dominant_eol();
        let lines = self.frontmatter.lines_mut();
        match (lane.color_at, color) {
            (Some(i), Some(color)) => {
                if let Some(slot) = lines.get_mut(i) {
                    *slot = rewrite_line(slot, ITEM_KEY_INDENT, "color", color);
                }
            }
            (Some(i), None) => {
                if i < lines.len() {
                    lines.remove(i);
                }
            }
            (None, Some(color)) => {
                let name_at = (lane.start..lane.end).find(|&i| {
                    lines.get(i).is_some_and(|l| {
                        matches!(item_key(strip_eol(l), i == lane.start), Some(("name", _)))
                    })
                });
                let last = last_content_line(lines, &lane);
                let at = name_at.unwrap_or(last) + 1;
                let line =
                    rewrite_line(&format!("    color:{eol}"), ITEM_KEY_INDENT, "color", color);
                lines.insert(at.min(lines.len()), line);
            }
            (None, None) => {}
        }
        Ok(())
    }

    /// The board's `rules:` list in file order (items with an empty or malformed value are
    /// left out).
    #[must_use]
    pub fn rules(&self) -> Vec<String> {
        let Some((header, end)) = self.block(RULES) else {
            return Vec::new();
        };
        let lines = self.frontmatter.lines();
        (header + 1..end)
            .filter_map(|i| rule_value(strip_eol(lines.get(i)?), RULE_ITEM_PREFIX))
            .collect()
    }

    /// Adds a rule at the end of the board's `rules:` list, or of the lane `lane` (an id).
    /// Creates the list when missing: the board's just before `columns:`, a lane's after the
    /// lane's last key.
    ///
    /// # Errors
    /// Unknown lane, or a text with a line break.
    pub fn add_rule(&mut self, lane: Option<&str>, text: &str) -> Result<(), BoardError> {
        if text.contains(['\n', '\r']) {
            return Err(ValueError::Newline.into());
        }
        let eol = self.frontmatter.dominant_eol();
        let value = format_value(text);
        match lane {
            Some(id) => {
                let lane = self.find_item(LANES, id)?;
                let lines = self.frontmatter.lines_mut();
                let item = format!("{LANE_RULE_ITEM_PREFIX}{value}{eol}");
                match lane.rules_at {
                    Some(_) => lines.insert(lane.rules_end.min(lines.len()), item),
                    None => {
                        let last = last_content_line(lines, &lane);
                        let at = (last + 1).min(lines.len());
                        lines.splice(at..at, [format!("    {RULES}:{eol}"), item]);
                    }
                }
            }
            None => {
                let item = format!("{RULE_ITEM_PREFIX}{value}{eol}");
                if let Some((_, end)) = self.block(RULES) {
                    let lines = self.frontmatter.lines_mut();
                    lines.insert(end.min(lines.len()), item);
                } else {
                    let at = self
                        .block(COLUMNS)
                        .map_or(self.frontmatter.lines().len(), |(header, _)| header);
                    let lines = self.frontmatter.lines_mut();
                    let at = at.min(lines.len());
                    lines.splice(at..at, [format!("{RULES}:{eol}"), item]);
                }
            }
        }
        Ok(())
    }

    /// Removes the rule with exactly this text from the board's list, or the lane `lane`'s.
    /// Removing the last rule removes the `rules:` line too. Returns whether it was found.
    ///
    /// # Errors
    /// Unknown lane.
    pub fn remove_rule(&mut self, lane: Option<&str>, text: &str) -> Result<bool, BoardError> {
        // (header index, index after the list, item prefix)
        let (header, end, prefix) = match lane {
            Some(id) => {
                let lane = self.find_item(LANES, id)?;
                match lane.rules_at {
                    Some(header) => (header, lane.rules_end, LANE_RULE_ITEM_PREFIX),
                    None => return Ok(false),
                }
            }
            None => match self.block(RULES) {
                Some((header, end)) => (header, end, RULE_ITEM_PREFIX),
                None => return Ok(false),
            },
        };
        let lines = self.frontmatter.lines_mut();
        let found = (header + 1..end).find(|&i| {
            lines
                .get(i)
                .and_then(|l| rule_value(strip_eol(l), prefix))
                .is_some_and(|v| v == text)
        });
        let Some(at) = found else {
            return Ok(false);
        };
        lines.remove(at);
        if end == header + 2 {
            lines.remove(header);
        }
        Ok(true)
    }

    fn add_item(
        &mut self,
        key: &str,
        id: &str,
        name: &str,
        before: Option<&str>,
    ) -> Result<(), BoardError> {
        if id.contains(['\n', '\r']) || name.contains(['\n', '\r']) {
            return Err(ValueError::Newline.into());
        }
        if self.items(key).iter().any(|c| c.id.as_deref() == Some(id)) {
            return Err(duplicate(key, id));
        }
        let at = self.insertion_point(key, before)?;
        let eol = self.frontmatter.dominant_eol();
        let id_line = rewrite_line(&format!("  - id:{eol}"), ITEM_KEY_INDENT, "id", id);
        let name_line = rewrite_line(&format!("    name:{eol}"), ITEM_KEY_INDENT, "name", name);
        let lines = self.frontmatter.lines_mut();
        let at = at.min(lines.len());
        lines.splice(at..at, [id_line, name_line]);
        Ok(())
    }

    /// Moves a column item (all its lines) before column `before`, or to the end.
    ///
    /// # Errors
    /// Unknown column or anchor.
    pub fn move_column(&mut self, id: &str, before: Option<&str>) -> Result<(), BoardError> {
        self.move_item(COLUMNS, id, before)
    }

    /// Moves a lane item (all its lines) before lane `before`, or to the end.
    ///
    /// # Errors
    /// Unknown lane or anchor.
    pub fn move_lane(&mut self, id: &str, before: Option<&str>) -> Result<(), BoardError> {
        self.move_item(LANES, id, before)
    }

    fn move_item(&mut self, key: &str, id: &str, before: Option<&str>) -> Result<(), BoardError> {
        let column = self.find_item(key, id)?;
        if before == Some(id) {
            return Ok(());
        }
        // Validate the anchor before touching anything.
        self.insertion_point(key, before)?;
        let lines = self.frontmatter.lines_mut();
        let end = column.end.min(lines.len());
        let item: Vec<String> = lines.drain(column.start.min(end)..end).collect();
        let at = self.insertion_point(key, before)?;
        let lines = self.frontmatter.lines_mut();
        let at = at.min(lines.len());
        lines.splice(at..at, item);
        Ok(())
    }

    /// Removes a column item (all its lines).
    ///
    /// # Errors
    /// Unknown column.
    pub fn remove_column(&mut self, id: &str) -> Result<(), BoardError> {
        self.remove_item(COLUMNS, id)
    }

    /// Removes a lane item (all its lines). An emptied `lanes:` line stays.
    ///
    /// # Errors
    /// Unknown lane.
    pub fn remove_lane(&mut self, id: &str) -> Result<(), BoardError> {
        self.remove_item(LANES, id)
    }

    fn remove_item(&mut self, key: &str, id: &str) -> Result<(), BoardError> {
        let column = self.find_item(key, id)?;
        let lines = self.frontmatter.lines_mut();
        let end = column.end.min(lines.len());
        lines.drain(column.start.min(end)..end);
        Ok(())
    }
}

fn unknown(key: &str, id: &str) -> BoardError {
    if key == LANES {
        BoardError::UnknownLane(id.to_string())
    } else {
        BoardError::UnknownColumn(id.to_string())
    }
}

fn duplicate(key: &str, id: &str) -> BoardError {
    if key == LANES {
        BoardError::DuplicateLane(id.to_string())
    } else {
        BoardError::DuplicateColumn(id.to_string())
    }
}

impl fmt::Display for BoardFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.frontmatter, self.description)
    }
}

/// `key: rest` of an item line: the first line is `  - key: ...`, later ones `    key: ...`.
fn item_key(text: &str, first: bool) -> Option<(&str, &str)> {
    let rest = if first {
        text.strip_prefix(COLUMN_ITEM_PREFIX)?
    } else {
        let rest = text.strip_prefix("    ")?;
        if rest.starts_with(' ') {
            return None;
        }
        rest
    };
    key_line(rest)
}

/// Index of the item's last non-blank line (its first line when all others are blank).
fn last_content_line(lines: &[String], item: &Column) -> usize {
    (item.start..item.end)
        .rev()
        .find(|&i| {
            lines
                .get(i)
                .is_some_and(|l| !strip_eol(l).trim().is_empty())
        })
        .unwrap_or(item.start)
}

/// The value of a rule item line (`prefix` then the value); `None` when the line is no item
/// or its value is empty or malformed.
fn rule_value(text: &str, prefix: &str) -> Option<String> {
    let value = parse_value(text.strip_prefix(prefix)?).ok()?;
    Some(value).filter(|v| !v.is_empty())
}

fn parse_item(lines: &[String], start: usize, end: usize) -> Column {
    let mut column = Column {
        id: None,
        name: None,
        color: None,
        color_at: None,
        rules: Vec::new(),
        rules_at: None,
        rules_end: start,
        errors: Vec::new(),
        start,
        end,
    };
    for i in start..end {
        let Some(line) = lines.get(i) else { break };
        match item_key(strip_eol(line), i == start) {
            Some(("id", rest)) if column.id.is_none() => match parse_value(rest) {
                Ok(v) => column.id = Some(v),
                Err(e) => column.errors.push(("id", e)),
            },
            Some(("name", rest)) if column.name.is_none() => match parse_value(rest) {
                Ok(v) => column.name = Some(v),
                Err(e) => column.errors.push(("name", e)),
            },
            Some(("color", rest)) if column.color_at.is_none() => {
                column.color_at = Some(i);
                match parse_value(rest) {
                    Ok(v) => column.color = Some(v).filter(|v| !v.is_empty()),
                    Err(e) => column.errors.push(("color", e)),
                }
            }
            Some((RULES, rest)) if column.rules_at.is_none() && rest.trim().is_empty() => {
                column.rules_at = Some(i);
                column.rules_end = i + 1;
                while let Some(item) = lines
                    .get(column.rules_end)
                    .filter(|_| column.rules_end < end)
                    .map(|l| strip_eol(l))
                    .filter(|t| t.starts_with(LANE_RULE_INDENT))
                {
                    column.rules.extend(rule_value(item, LANE_RULE_ITEM_PREFIX));
                    column.rules_end += 1;
                }
            }
            _ => {}
        }
    }
    column
}

/// A card file. A file whose frontmatter is missing or broken keeps the whole text as `body`
/// and records why in `error`, so it still round-trips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardFile {
    pub id: String,
    pub frontmatter: Option<Frontmatter>,
    pub error: Option<FrontmatterError>,
    pub body: String,
}

impl CardFile {
    #[must_use]
    pub fn parse(id: &str, text: &str) -> Self {
        match Frontmatter::split(text) {
            Ok((frontmatter, body)) => Self {
                id: id.to_string(),
                frontmatter: Some(frontmatter),
                error: None,
                body: body.to_string(),
            },
            Err(error) => Self {
                id: id.to_string(),
                frontmatter: None,
                error: Some(error),
                body: text.to_string(),
            },
        }
    }

    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_string().into_bytes()
    }

    /// Value of `key`; `None` when absent or the card has no frontmatter.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<Result<String, ValueError>> {
        self.frontmatter.as_ref()?.get(key)
    }

    /// Whether the card is archived: an `archived` key whose value is exactly `true` (plain or
    /// double-quoted; an empty value counts as missing). Any other value counts as active
    /// (warning W003).
    #[must_use]
    pub fn is_archived(&self) -> bool {
        matches!(self.get("archived"), Some(Ok(v)) if v == "true")
    }

    /// The card's file name.
    #[must_use]
    pub fn file_name(&self) -> String {
        format!("{}.md", self.id)
    }
}

impl fmt::Display for CardFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(frontmatter) = &self.frontmatter {
            write!(f, "{frontmatter}")?;
        }
        f.write_str(&self.body)
    }
}

/// A doc file (`docs/<id>.md`): the same shape as a card, so it parses and writes losslessly
/// the same way.
pub type DocFile = CardFile;

/// A whole board held in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub board: BoardFile,
    /// Cards by id (the file name without `.md`), sorted.
    pub cards: BTreeMap<String, CardFile>,
    /// Names in `cards/` that are not `<id>.md` (reported as W001).
    pub ignored: Vec<String>,
    /// Names in `cards/` that no card in `cards` accounts for (ignored entries, files that are
    /// not UTF-8, symbolic links): an id whose `<id>.md` is among them is not free.
    pub taken: BTreeSet<String>,
    /// Docs by id (the file name in `docs/` without `.md`), sorted.
    pub docs: BTreeMap<String, DocFile>,
    /// Names in `docs/` that are not `<id>.md` (reported as W008).
    pub docs_ignored: Vec<String>,
    /// Names in `docs/` that no doc in `docs` accounts for, like [`Board::taken`].
    pub docs_taken: BTreeSet<String>,
}

fn utf8_diagnostic(code: Code, file: &str, bytes: &[u8]) -> Option<Diagnostic> {
    let error = std::str::from_utf8(bytes).err()?;
    let valid = bytes.get(..error.valid_up_to()).unwrap_or(&[]);
    let line = valid.iter().filter(|&&b| b == b'\n').count() + 1;
    Some(Diagnostic::new(
        code,
        file,
        u32::try_from(line).ok(),
        format!(
            "file is not valid UTF-8 (first bad byte at offset {}); re-save it as UTF-8",
            error.valid_up_to()
        ),
    ))
}

/// Splits `(file name, bytes)` entries of `cards/` or `docs/` into parsed files (by id), the
/// names that are not `.md` files, the names of files that are not UTF-8 and their diagnostics
/// (`code`, file `dir/name`).
fn parse_files(
    dir: &str,
    code: Code,
    entries: Vec<(String, Vec<u8>)>,
    ignored: &mut Vec<String>,
    taken: &mut BTreeSet<String>,
    diagnostics: &mut Vec<Diagnostic>,
) -> BTreeMap<String, CardFile> {
    let mut files = BTreeMap::new();
    for (name, bytes) in entries {
        let Some(id) = name.strip_suffix(".md") else {
            ignored.push(name);
            continue;
        };
        match std::str::from_utf8(&bytes) {
            Ok(text) => {
                files.insert(id.to_string(), CardFile::parse(id, text));
            }
            Err(_) => {
                taken.insert(name.clone());
                diagnostics.extend(utf8_diagnostic(code, &format!("{dir}/{name}"), &bytes));
            }
        }
    }
    ignored.sort();
    ignored.dedup();
    taken.extend(ignored.iter().cloned());
    files
}

impl Board {
    /// Whether a card with this id exists, or its file name is occupied on disk by something
    /// the board could not load. Compared ignoring ASCII case, so ids stay distinct on
    /// case-insensitive filesystems.
    #[must_use]
    pub fn id_taken(&self, id: &str) -> bool {
        let file = format!("{id}.md");
        self.cards.keys().any(|c| c.eq_ignore_ascii_case(id))
            || self.taken.iter().any(|t| t.eq_ignore_ascii_case(&file))
    }

    /// Whether a doc with this id exists, or its file name is occupied on disk by something the
    /// board could not load. Compared ignoring ASCII case, like [`Board::id_taken`].
    #[must_use]
    pub fn doc_id_taken(&self, id: &str) -> bool {
        let file = format!("{id}.md");
        self.docs.keys().any(|d| d.eq_ignore_ascii_case(id))
            || self
                .docs_taken
                .iter()
                .any(|t| t.eq_ignore_ascii_case(&file))
    }

    /// The doc ids in docs-list order (spec section 10): the doc tree, depth-first. Siblings
    /// (docs with the same parent) come with a valid `order` ascending, ties by id, then those
    /// without one by id; each id comes with its valid `order`.
    #[must_use]
    pub fn docs_in_order(&self) -> Vec<(&str, Option<Decimal>)> {
        self.docs_tree()
            .into_iter()
            .map(|(id, order, _)| (id, order))
            .collect()
    }

    /// [`Board::docs_in_order`] with each doc's depth in the tree (0 for top level).
    #[must_use]
    pub fn docs_tree(&self) -> Vec<(&str, Option<Decimal>, usize)> {
        let mut out = Vec::with_capacity(self.docs.len());
        let mut stack: Vec<(&str, Option<Decimal>, usize)> = self
            .doc_siblings(None)
            .into_iter()
            .rev()
            .map(|(id, order)| (id, order, 0))
            .collect();
        while let Some((id, order, depth)) = stack.pop() {
            out.push((id, order, depth));
            for (child, child_order) in self.doc_siblings(Some(id)).into_iter().rev() {
                stack.push((child, child_order, depth.saturating_add(1)));
            }
        }
        out
    }

    /// The docs whose effective parent is `parent` (`None`: top level), in sibling order, each
    /// with its valid `order`.
    #[must_use]
    pub fn doc_siblings(&self, parent: Option<&str>) -> Vec<(&str, Option<Decimal>)> {
        let mut docs: Vec<(&str, Option<Decimal>)> = self
            .docs
            .iter()
            .filter(|(id, _)| self.doc_parent(id) == parent)
            .map(|(id, doc)| {
                let order = doc
                    .get("order")
                    .and_then(Result::ok)
                    .and_then(|o| Decimal::parse(&o));
                (id.as_str(), order)
            })
            .collect();
        docs.sort_by(|a, b| match (&a.1, &b.1) {
            (Some(x), Some(y)) => x.cmp(y).then_with(|| a.0.cmp(b.0)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => a.0.cmp(b.0),
        });
        docs
    }

    /// The existing doc that the `parent` key of `id` names (it may be `id` itself or part of a
    /// cycle); `None` for no key, an unreadable one, or a doc that does not exist.
    fn doc_parent_named(&self, id: &str) -> Option<&str> {
        let raw = self.docs.get(id)?.get("parent")?.ok()?;
        self.docs.get_key_value(&raw).map(|(key, _)| key.as_str())
    }

    /// The effective parent of a doc: its `parent` when that names another existing doc and the
    /// chain does not lead back to the doc; `None` for a top-level doc and for a `parent` that is
    /// missing, the doc itself or part of a cycle (all W009).
    #[must_use]
    pub fn doc_parent(&self, id: &str) -> Option<&str> {
        let parent = self.doc_parent_named(id)?;
        if parent == id {
            return None;
        }
        // Follow the chain; a doc in a cycle comes back to itself.
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut at = parent;
        while seen.insert(at) {
            match self.doc_parent_named(at) {
                Some(next) if next == id => return None,
                Some(next) => at = next,
                None => break,
            }
        }
        Some(parent)
    }

    /// The child docs of `id`, in sibling order.
    #[must_use]
    pub fn doc_children(&self, id: &str) -> Vec<&str> {
        self.doc_siblings(Some(id))
            .into_iter()
            .map(|(child, _)| child)
            .collect()
    }

    /// The ancestors of `id`, root first, without `id` itself.
    #[must_use]
    pub fn doc_ancestors(&self, id: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut at = id;
        while let Some(parent) = self.doc_parent(at) {
            if out.contains(&parent) {
                break;
            }
            out.push(parent);
            at = parent;
        }
        out.reverse();
        out
    }

    /// Whether a card with this exact id exists, or an unreadable file of that name does.
    #[must_use]
    pub fn card_exists(&self, id: &str) -> bool {
        self.cards.contains_key(id) || self.taken.contains(&format!("{id}.md"))
    }

    /// Whether a doc with this exact id exists, or an unreadable file of that name does.
    #[must_use]
    pub fn doc_exists(&self, id: &str) -> bool {
        self.docs.contains_key(id) || self.docs_taken.contains(&format!("{id}.md"))
    }

    /// [`Board::parse_with_docs`] for a board without docs.
    #[must_use]
    pub fn parse(
        board_md: &[u8],
        cards: Vec<(String, Vec<u8>)>,
        ignored: Vec<String>,
    ) -> (Option<Self>, Vec<Diagnostic>) {
        Self::parse_with_docs(board_md, cards, ignored, Vec::new(), Vec::new())
    }

    /// Builds a board from in-memory files. Tolerant: whatever parses is kept, problems come
    /// back as diagnostics (E001 for `board.md`, E009 for card files that are not UTF-8, W008
    /// for doc files that are not).
    ///
    /// `cards` and `docs` are `(file name, bytes)`; names ending in `.md` become cards or docs,
    /// others are ignored (W001 for cards, W008 for docs). `ignored` and `docs_ignored` list
    /// extra names the caller already skipped, such as directories. Semantic problems are found
    /// by [`crate::check`].
    #[must_use]
    pub fn parse_with_docs(
        board_md: &[u8],
        cards: Vec<(String, Vec<u8>)>,
        ignored: Vec<String>,
        docs: Vec<(String, Vec<u8>)>,
        docs_ignored: Vec<String>,
    ) -> (Option<Self>, Vec<Diagnostic>) {
        let mut diagnostics = Vec::new();
        let (mut ignored, mut taken) = (ignored, BTreeSet::new());
        let card_files = parse_files(
            "cards",
            Code::E009,
            cards,
            &mut ignored,
            &mut taken,
            &mut diagnostics,
        );
        let (mut docs_ignored, mut docs_taken) = (docs_ignored, BTreeSet::new());
        let doc_files = parse_files(
            "docs",
            Code::W008,
            docs,
            &mut docs_ignored,
            &mut docs_taken,
            &mut diagnostics,
        );

        let board = match std::str::from_utf8(board_md) {
            Err(_) => {
                diagnostics.extend(utf8_diagnostic(Code::E009, "board.md", board_md));
                None
            }
            Ok(text) => match BoardFile::parse(text) {
                Ok(board) => Some(board),
                Err(error) => {
                    diagnostics.push(Diagnostic::new(
                        Code::E001,
                        "board.md",
                        Some(1),
                        error.to_string(),
                    ));
                    None
                }
            },
        };
        let board = board.map(|board| Self {
            board,
            cards: card_files,
            ignored,
            taken,
            docs: doc_files,
            docs_ignored,
            docs_taken,
        });
        (board, diagnostics)
    }

    /// Every file of the board as `(relative path, bytes)`: `board.md` first, then the cards and
    /// then the docs, each sorted by id.
    /// Each is byte-identical to the input it was parsed from.
    #[must_use]
    pub fn files(&self) -> Vec<(String, Vec<u8>)> {
        let mut files = vec![("board.md".to_string(), self.board.to_bytes())];
        files.extend(
            self.cards
                .values()
                .map(|c| (format!("cards/{}", c.file_name()), c.to_bytes())),
        );
        files.extend(
            self.docs
                .values()
                .map(|d| (format!("docs/{}", d.file_name()), d.to_bytes())),
        );
        files
    }
}
