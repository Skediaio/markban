//! Links between board files (spec section 10): plain relative Markdown links that point at a
//! card (`cards/<id>.md`) or a doc (`docs/<id>.md`).
//!
//! Extraction is a small line scanner, not a Markdown parser: it skips fenced code blocks and
//! inline code spans (on one line), records the nearest ATX heading above each link, and never
//! panics on any input. Lines longer than [`MAX_LINE_CHARS`] are not scanned for links, so a
//! hostile file cannot make extraction quadratic.

use crate::board::{Board, BoardFile, CardFile};
use crate::frontmatter::Frontmatter;
use serde::{Deserialize, Serialize};

/// Lines longer than this many characters hold no links for extraction.
pub const MAX_LINE_CHARS: usize = 10_000;

/// Longest link text or destination (in characters) that still counts as a link.
const MAX_PART_CHARS: usize = 500;

/// What a reference points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RefKind {
    Card,
    Doc,
}

/// A Markdown inline link as written: `[text](target)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawLink {
    /// The destination without its `#fragment`.
    pub target: String,
    /// The part after the first `#`, `None` when there is none or it is empty.
    pub fragment: Option<String>,
    /// 1-based line within the scanned text.
    pub line: u32,
    /// Text of the nearest ATX heading above the link (or on its line).
    pub heading: Option<String>,
}

/// A link that resolves to `cards/<id>.md` or `docs/<id>.md`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub kind: RefKind,
    pub id: String,
    pub fragment: Option<String>,
    /// 1-based line within the file (frontmatter included).
    pub line: u32,
    pub heading: Option<String>,
}

fn line_no(index: usize) -> u32 {
    u32::try_from(index.saturating_add(1)).unwrap_or(u32::MAX)
}

/// The fence marker of a line: its character and run length, when the line opens or closes a
/// fenced code block (three or more backticks or tildes after at most three spaces).
fn fence_of(line: &str) -> Option<(char, usize, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = line.get(indent..)?;
    let marker = rest.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let run = rest.chars().take_while(|c| *c == marker).count();
    if run < 3 {
        return None;
    }
    Some((marker, run, rest.get(run..).unwrap_or("")))
}

/// `(line number, line)` of every line that is not inside (or part of) a fenced code block.
fn prose_lines(text: &str) -> Vec<(u32, &str)> {
    let mut out = Vec::new();
    let mut open: Option<(char, usize)> = None;
    for (index, line) in text.lines().enumerate() {
        match (open, fence_of(line)) {
            (None, Some((marker, run, _))) => open = Some((marker, run)),
            (Some((marker, run)), Some((m, r, rest)))
                if m == marker && r >= run && rest.trim().is_empty() =>
            {
                open = None;
            }
            (Some(_), _) => {}
            (None, None) => out.push((line_no(index), line)),
        }
    }
    out
}

/// The text of an ATX heading line (`#` to `######`, then a space or the end), without the
/// closing `#` run.
fn atx_heading(line: &str) -> Option<String> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = line.get(indent..)?;
    let hashes = rest.chars().take_while(|c| *c == '#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let after = rest.get(hashes..)?;
    if !after.is_empty() && !after.starts_with([' ', '\t']) {
        return None;
    }
    let text = after.trim();
    let without_closing = text.trim_end_matches('#');
    // A closing run needs a space before it; `C#` keeps its `#`.
    let text = if without_closing.is_empty() || without_closing.ends_with([' ', '\t']) {
        without_closing.trim()
    } else {
        text
    };
    Some(text.to_string())
}

/// `(line number, heading text)` of every ATX heading outside fenced code, in file order.
#[must_use]
pub fn headings(text: &str) -> Vec<(u32, String)> {
    prose_lines(text)
        .into_iter()
        .filter_map(|(line, content)| Some((line, atx_heading(content)?)))
        .collect()
}

/// The nearest heading at or above `line` (1-based) of `text`.
#[must_use]
pub fn heading_at(text: &str, line: u32) -> Option<String> {
    headings(text)
        .into_iter()
        .rev()
        .find(|(at, _)| *at <= line)
        .map(|(_, heading)| heading)
}

/// Index after the code span that opens at `at` (a backtick run), or the end of the run when
/// the span is never closed on this line.
fn skip_code(chars: &[char], at: usize) -> usize {
    let run = chars.iter().skip(at).take_while(|c| **c == '`').count();
    let start = at + run;
    let mut index = start;
    while index < chars.len() {
        let len = chars.iter().skip(index).take_while(|c| **c == '`').count();
        if len == 0 {
            index += 1;
        } else if len == run {
            return index + len;
        } else {
            index += len;
        }
    }
    start
}

/// Index of the `]` that closes the `[` at `open`, within [`MAX_PART_CHARS`].
fn close_bracket(chars: &[char], open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    let mut index = open;
    let limit = open.saturating_add(MAX_PART_CHARS);
    while index < chars.len() && index <= limit {
        match chars.get(index)? {
            '\\' => index += 1,
            '`' => {
                index = skip_code(chars, index);
                continue;
            }
            '[' => depth += 1,
            ']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

/// Reads the destination that starts at `from` (just after `(`): `<...>` or a run without
/// spaces (balanced parentheses allowed). Returns it and the index after it.
fn destination(chars: &[char], from: usize) -> Option<(String, usize)> {
    let mut index = from;
    while chars.get(index).is_some_and(|c| *c == ' ' || *c == '\t') {
        index += 1;
    }
    let mut dest = String::new();
    if chars.get(index) == Some(&'<') {
        index += 1;
        loop {
            let c = *chars.get(index)?;
            index += 1;
            match c {
                '>' => break,
                '\\' => {
                    if let Some(next) = chars.get(index) {
                        dest.push(*next);
                        index += 1;
                    }
                }
                _ => dest.push(c),
            }
            if dest.chars().count() > MAX_PART_CHARS {
                return None;
            }
        }
        return Some((dest, index));
    }
    let mut depth = 0_usize;
    while let Some(c) = chars.get(index) {
        match c {
            c if c.is_whitespace() => break,
            '(' => depth += 1,
            ')' => match depth.checked_sub(1) {
                Some(d) => depth = d,
                None => break,
            },
            '\\' => {
                if let Some(next) = chars.get(index + 1) {
                    dest.push(*next);
                    index += 2;
                    continue;
                }
            }
            _ => {}
        }
        dest.push(*c);
        index += 1;
        if dest.chars().count() > MAX_PART_CHARS {
            return None;
        }
    }
    Some((dest, index))
}

/// Index after the `)` that ends a link whose destination ended at `from`: only an optional
/// title (`"..."`, `'...'` or `(...)`) and blanks may sit in between.
fn link_end(chars: &[char], from: usize) -> Option<usize> {
    let mut index = from;
    while chars.get(index).is_some_and(|c| *c == ' ' || *c == '\t') {
        index += 1;
    }
    let first = *chars.get(index)?;
    match first {
        ')' => Some(index + 1),
        '"' | '\'' | '(' => {
            let close = if first == '(' { ')' } else { first };
            index += 1;
            let limit = index.saturating_add(MAX_PART_CHARS);
            while index <= limit {
                let c = *chars.get(index)?;
                index += 1;
                if c == '\\' {
                    index += 1;
                } else if c == close {
                    break;
                }
            }
            while chars.get(index).is_some_and(|c| *c == ' ' || *c == '\t') {
                index += 1;
            }
            (chars.get(index) == Some(&')')).then_some(index + 1)
        }
        _ => None,
    }
}

/// The `(target, fragment)` of every inline link on one line, outside code spans. Images
/// (`![alt](x)`) are not links.
fn line_links(line: &str) -> Vec<(String, Option<String>)> {
    let chars: Vec<char> = line.chars().collect();
    if chars.len() > MAX_LINE_CHARS {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut index = 0;
    while let Some(c) = chars.get(index) {
        match c {
            '\\' => index += 2,
            '`' => index = skip_code(&chars, index),
            '[' => {
                let image = index > 0 && chars.get(index - 1) == Some(&'!');
                let link = close_bracket(&chars, index)
                    .filter(|close| chars.get(close + 1) == Some(&'('))
                    .and_then(|close| {
                        let (dest, after) = destination(&chars, close + 2)?;
                        Some((dest, link_end(&chars, after)?))
                    });
                match link {
                    Some((dest, end)) => {
                        if !image {
                            out.push(split_fragment(&dest));
                        }
                        index = end;
                    }
                    None => index += 1,
                }
            }
            _ => index += 1,
        }
    }
    out
}

fn split_fragment(dest: &str) -> (String, Option<String>) {
    match dest.split_once('#') {
        Some((path, fragment)) => (
            path.to_string(),
            Some(fragment.to_string()).filter(|f| !f.is_empty()),
        ),
        None => (dest.to_string(), None),
    }
}

/// Every inline Markdown link of `text`, in order, skipping fenced code blocks and inline code
/// spans. Lines are numbered from 1 within `text`.
#[must_use]
pub fn extract_raw(text: &str) -> Vec<RawLink> {
    let mut out = Vec::new();
    let mut heading: Option<String> = None;
    for (line, content) in prose_lines(text) {
        if let Some(found) = atx_heading(content) {
            heading = Some(found);
        }
        for (target, fragment) in line_links(content) {
            out.push(RawLink {
                target,
                fragment,
                line,
                heading: heading.clone(),
            });
        }
    }
    out
}

/// Whether `target` starts with a URI scheme (`https:`, `mailto:`, ...).
fn has_scheme(target: &str) -> bool {
    let mut chars = target.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    for c in chars {
        if c == ':' {
            return true;
        }
        if !(c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')) {
            return false;
        }
    }
    false
}

/// Resolves `target` against `from_dir` (`""` for the board root, `"cards"` or `"docs"`) and
/// returns the card or doc it names, `None` for anything else: a scheme, an absolute path, a
/// path that leaves the board, or a path that is not exactly `cards/<id>.md` or `docs/<id>.md`.
#[must_use]
pub fn resolve(from_dir: &str, target: &str) -> Option<(RefKind, String)> {
    if target.is_empty() || target.starts_with('/') || has_scheme(target) {
        return None;
    }
    let mut stack: Vec<&str> = from_dir.split('/').filter(|s| !s.is_empty()).collect();
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                stack.pop()?;
            }
            other => stack.push(other),
        }
    }
    let [dir, file] = stack.as_slice() else {
        return None;
    };
    let kind = match *dir {
        "cards" => RefKind::Card,
        "docs" => RefKind::Doc,
        _ => return None,
    };
    let id = file.strip_suffix(".md").filter(|id| !id.is_empty())?;
    Some((kind, id.to_string()))
}

/// The references in `text` (Markdown) of a file in `from_dir`; `line_offset` is added to the
/// line numbers (the lines before the text in the file).
#[must_use]
pub fn extract(text: &str, from_dir: &str, line_offset: u32) -> Vec<Link> {
    extract_raw(text)
        .into_iter()
        .filter_map(|raw| {
            let (kind, id) = resolve(from_dir, &raw.target)?;
            Some(Link {
                kind,
                id,
                fragment: raw.fragment,
                line: raw.line.saturating_add(line_offset),
                heading: raw.heading,
            })
        })
        .collect()
}

/// Number of lines the frontmatter takes in the file.
fn frontmatter_lines(frontmatter: Option<&Frontmatter>) -> u32 {
    let count = frontmatter.map_or(0, |f| f.to_string().matches('\n').count());
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// References in the body of `board.md`.
#[must_use]
pub fn board_links(file: &BoardFile) -> Vec<Link> {
    extract(
        &file.description,
        "",
        frontmatter_lines(Some(&file.frontmatter)),
    )
}

/// References in the body of a card.
#[must_use]
pub fn card_links(card: &CardFile) -> Vec<Link> {
    extract(
        &card.body,
        "cards",
        frontmatter_lines(card.frontmatter.as_ref()),
    )
}

/// References in the body of a doc.
#[must_use]
pub fn doc_links(doc: &CardFile) -> Vec<Link> {
    extract(
        &doc.body,
        "docs",
        frontmatter_lines(doc.frontmatter.as_ref()),
    )
}

/// The file a link was found in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Board,
    Card(String),
    Doc(String),
}

impl Source {
    /// Path of the file relative to the board directory.
    #[must_use]
    pub fn path(&self) -> String {
        match self {
            Self::Board => "board.md".to_string(),
            Self::Card(id) => format!("cards/{id}.md"),
            Self::Doc(id) => format!("docs/{id}.md"),
        }
    }
}

/// Every reference of the board: `board.md` first, then docs by id, then cards by id.
#[must_use]
pub fn all_links(board: &Board) -> Vec<(Source, Link)> {
    let mut out: Vec<(Source, Link)> = board_links(&board.board)
        .into_iter()
        .map(|l| (Source::Board, l))
        .collect();
    for (id, doc) in &board.docs {
        out.extend(
            doc_links(doc)
                .into_iter()
                .map(|l| (Source::Doc(id.clone()), l)),
        );
    }
    for (id, card) in &board.cards {
        out.extend(
            card_links(card)
                .into_iter()
                .map(|l| (Source::Card(id.clone()), l)),
        );
    }
    out
}
