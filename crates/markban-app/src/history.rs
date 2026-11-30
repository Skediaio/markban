//! Board history from git: the commits that touched the board directory, and what each did to
//! the cards. The files stay the truth; this only reads the checkout the viewer already serves.
//!
//! `git log` runs without a shell, with a timeout and a capped output. Its output is parsed by
//! [`parse_log`], a pure function that never panics on odd input.

use crate::api::{HistoryChange, HistoryCommit, HistoryWhat};
use markban_core::board::{BoardFile, CardFile};
use markban_core::label::parse_labels;
use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Most commits listed.
const MAX_COMMITS: &str = "200";
/// How far back the list goes.
const SINCE: &str = "--since=30.days.ago";
/// Most commits shown in a card's own history.
pub const MAX_CARD_COMMITS: usize = 20;
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_OUTPUT: u64 = 16 * 1024 * 1024;
const RECORD: char = '\u{1e}';
const FIELD: char = '\u{1f}';

/// Names of columns, lanes and cards as they are now: the fallback for what a commit does not
/// show itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Names {
    pub columns: BTreeMap<String, String>,
    pub lanes: BTreeMap<String, String>,
    pub titles: BTreeMap<String, String>,
}

/// `id -> name` of the items of a `columns:` or `lanes:` block that have both.
fn pairs(items: Vec<markban_core::board::Column>) -> BTreeMap<String, String> {
    items
        .into_iter()
        .filter_map(|c| Some((c.id?, c.name?)))
        .collect()
}

impl Names {
    /// The column and lane names of a `board.md` text; empty when it does not parse.
    fn from_board_md(text: &str) -> Self {
        let Ok(file) = BoardFile::parse(text) else {
            return Self::default();
        };
        Self {
            columns: pairs(file.columns()),
            lanes: pairs(file.lanes()),
            titles: BTreeMap::new(),
        }
    }

    /// The names of the board in `dir`; empty when it cannot be read.
    pub fn of_board(dir: &Path) -> Self {
        let Ok((Some(board), _)) = markban_core::fs::load(dir) else {
            return Self::default();
        };
        Self {
            columns: pairs(board.board.columns()),
            lanes: pairs(board.board.lanes()),
            titles: board
                .cards
                .iter()
                .filter_map(|(id, card)| {
                    let title = card.get("title")?.ok().filter(|t| !t.is_empty())?;
                    Some((id.clone(), title))
                })
                .collect(),
        }
    }
}

fn name_of(
    primary: &BTreeMap<String, String>,
    fallback: &BTreeMap<String, String>,
    id: &str,
) -> String {
    primary
        .get(id)
        .or_else(|| fallback.get(id))
        .cloned()
        .unwrap_or_else(|| id.to_string())
}

/// One file of a commit's patch: the lines of its old and new version (full context).
#[derive(Debug, Default)]
struct FileDiff {
    path: String,
    added: bool,
    removed: bool,
    old: Vec<String>,
    new: Vec<String>,
}

/// `X` of the `X b/X` that follows `diff --git a/` (the same path on both sides).
fn same_path(rest: &str) -> Option<String> {
    let len = rest.len().checked_sub(3)?;
    if len % 2 != 0 {
        return None;
    }
    let (a, tail) = rest.split_at_checked(len / 2)?;
    let b = tail.strip_prefix(" b/")?;
    (a == b).then(|| a.to_string())
}

fn parse_diff(text: &str) -> Vec<FileDiff> {
    let mut files = Vec::new();
    let mut current: Option<FileDiff> = None;
    let mut in_hunk = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("diff --git a/") {
            files.extend(current.take());
            in_hunk = false;
            current = same_path(rest).map(|path| FileDiff {
                path,
                ..FileDiff::default()
            });
            continue;
        }
        let Some(file) = current.as_mut() else {
            continue;
        };
        if line.starts_with("@@") {
            in_hunk = true;
        } else if !in_hunk {
            if line.starts_with("new file mode") {
                file.added = true;
            } else if line.starts_with("deleted file mode") {
                file.removed = true;
            }
        } else {
            match line.split_at_checked(1) {
                Some(("+", text)) => file.new.push(text.to_string()),
                Some(("-", text)) => file.old.push(text.to_string()),
                Some((" ", text)) => {
                    file.old.push(text.to_string());
                    file.new.push(text.to_string());
                }
                _ => {}
            }
        }
    }
    files.extend(current);
    files
}

fn card_from(id: &str, lines: &[String]) -> Option<CardFile> {
    let card = CardFile::parse(id, &format!("{}\n", lines.join("\n")));
    card.frontmatter.as_ref()?;
    Some(card)
}

fn field(card: Option<&CardFile>, key: &str) -> Option<String> {
    card?.get(key)?.ok().filter(|v| !v.is_empty())
}

/// The card id of a `cards/<id>.md` path.
fn card_id(path: &str) -> Option<&str> {
    let id = path.strip_prefix("cards/")?.strip_suffix(".md")?;
    (!id.is_empty() && !id.contains('/')).then_some(id)
}

/// Where the column and lane names of a commit come from: the `board.md` of its patch when it
/// changed, else the `board.md` at that commit (looked up once, only when a name is needed).
struct Lookup<'a> {
    diff: Option<(Names, Names)>,
    at: OnceCell<Names>,
    sha: &'a str,
    names_at: &'a dyn Fn(&str) -> Option<Names>,
    current: &'a Names,
}

impl Lookup<'_> {
    fn at(&self) -> &Names {
        self.at
            .get_or_init(|| (self.names_at)(self.sha).unwrap_or_default())
    }

    fn before(&self) -> &Names {
        self.diff.as_ref().map_or_else(|| self.at(), |(old, _)| old)
    }

    fn after(&self) -> &Names {
        self.diff.as_ref().map_or_else(|| self.at(), |(_, new)| new)
    }

    fn column(&self, names: &Names, id: Option<String>) -> String {
        id.map_or_else(
            || "none".to_string(),
            |id| name_of(&names.columns, &self.current.columns, &id),
        )
    }

    fn lane(&self, names: &Names, id: Option<String>) -> Option<String> {
        id.map(|id| name_of(&names.lanes, &self.current.lanes, &id))
    }
}

fn card_change(id: &str, file: &FileDiff, names: &Lookup<'_>) -> HistoryChange {
    let old = (!file.added).then(|| card_from(id, &file.old)).flatten();
    let new = (!file.removed).then(|| card_from(id, &file.new)).flatten();
    let title = field(new.as_ref(), "title")
        .or_else(|| field(old.as_ref(), "title"))
        .or_else(|| names.current.titles.get(id).cloned())
        .unwrap_or_else(|| id.to_string());
    let mut what = Vec::new();
    if file.added {
        what.push(HistoryWhat::Added);
    } else if file.removed {
        what.push(HistoryWhat::Removed);
    } else {
        let was = old.as_ref().is_some_and(CardFile::is_archived);
        let is = new.as_ref().is_some_and(CardFile::is_archived);
        if is && !was {
            what.push(HistoryWhat::Archived);
        } else if was && !is {
            what.push(HistoryWhat::Unarchived);
        }
        let (from, to) = (field(old.as_ref(), "column"), field(new.as_ref(), "column"));
        if from != to {
            what.push(HistoryWhat::Moved {
                from: names.column(names.before(), from),
                to: names.column(names.after(), to),
            });
        }
        let (from, to) = (field(old.as_ref(), "lane"), field(new.as_ref(), "lane"));
        if from != to {
            what.push(HistoryWhat::Lane {
                from: names.lane(names.before(), from),
                to: names.lane(names.after(), to),
            });
        }
        let (from, to) = (field(old.as_ref(), "for"), field(new.as_ref(), "for"));
        if from != to {
            what.push(HistoryWhat::For {
                from: names.lane(names.before(), from),
                to: names.lane(names.after(), to),
            });
        }
        let labels = |card: Option<&CardFile>| {
            field(card, "labels").map_or_else(Vec::new, |v| parse_labels(&v))
        };
        let (from, to) = (labels(old.as_ref()), labels(new.as_ref()));
        let added: Vec<String> = to.iter().filter(|l| !from.contains(l)).cloned().collect();
        let removed: Vec<String> = from.iter().filter(|l| !to.contains(l)).cloned().collect();
        if !added.is_empty() || !removed.is_empty() {
            what.push(HistoryWhat::Labels { added, removed });
        }
        if what.is_empty() {
            what.push(HistoryWhat::Edited);
        }
    }
    HistoryChange {
        id: Some(id.to_string()),
        title,
        what,
    }
}

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// "Mon 30 Nov 2026" for `2026-11-30`; `None` for anything that is not a date.
fn day_label(date: &str) -> Option<String> {
    let mut parts = date.split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Days since 1970-01-01 (Howard Hinnant's civil-date algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let weekday = WEEKDAYS.get(usize::try_from((days + 4).rem_euclid(7)).ok()?)?;
    let month_name = MONTHS.get(usize::try_from(month - 1).ok()?)?;
    Some(format!("{weekday} {day} {month_name} {year}"))
}

fn parse_commit(
    record: &str,
    shallow: bool,
    current: &Names,
    names_at: &dyn Fn(&str) -> Option<Names>,
) -> Option<HistoryCommit> {
    let (head, diff) = record.split_once('\n').unwrap_or((record, ""));
    let mut fields = head.split(FIELD);
    let sha = fields.next()?.trim();
    let when = fields.next()?;
    let author = fields.next()?;
    let parents = fields.next()?;
    let subject = fields.next().unwrap_or_default();
    // In a shallow clone the oldest commit has no parent and "adds" the whole board.
    if sha.is_empty() || (shallow && parents.trim().is_empty()) {
        return None;
    }
    let mut when = when.split_whitespace();
    let day = day_label(when.next()?)?;
    let time = when.next()?.get(..5)?.to_string();

    let files = parse_diff(diff);
    let board = files.iter().find(|f| f.path == "board.md");
    let names = Lookup {
        diff: board.map(|f| {
            (
                Names::from_board_md(&f.old.join("\n")),
                Names::from_board_md(&f.new.join("\n")),
            )
        }),
        at: OnceCell::new(),
        sha,
        names_at,
        current,
    };
    let mut changes: Vec<HistoryChange> = files
        .iter()
        .filter_map(|f| {
            let id = card_id(&f.path)?;
            Some(card_change(id, f, &names))
        })
        .collect();
    if board.is_some() {
        changes.push(HistoryChange {
            id: None,
            title: "board.md".to_string(),
            what: vec![HistoryWhat::BoardSettings],
        });
    }
    if changes.is_empty() {
        return None;
    }
    Some(HistoryCommit {
        sha: sha.chars().take(7).collect(),
        day,
        time,
        author: author.to_string(),
        subject: subject.to_string(),
        changes,
    })
}

/// Parses the output of [`LOG_ARGS`]: one record per commit, newest first as git prints them.
/// Commits that changed no card and not `board.md` are dropped, so is the oldest commit of a
/// `shallow` clone. `names_at(sha)` gives the names of the `board.md` at a commit; it is asked
/// only for a commit whose patch does not carry `board.md` and that moved a card or its lane.
#[must_use]
pub fn parse_log(
    output: &str,
    shallow: bool,
    current: &Names,
    names_at: &dyn Fn(&str) -> Option<Names>,
) -> Vec<HistoryCommit> {
    output
        .split(RECORD)
        .filter(|r| !r.trim().is_empty())
        .filter_map(|r| parse_commit(r, shallow, current, names_at))
        .collect()
}

/// The arguments of `git log` after `-C <board dir>`: the board directory is the pathspec `.`.
const LOG_ARGS: [&str; 14] = [
    "log",
    "--no-color",
    "--no-renames",
    "--no-ext-diff",
    "--no-textconv",
    "--relative",
    SINCE,
    "-n",
    MAX_COMMITS,
    "-U100000",
    "-p",
    "--format=%x1e%H%x1f%ai%x1f%an%x1f%P%x1f%s",
    "--",
    ".",
];

/// Runs git in `dir` (no shell), at most 10 seconds and 16 MB of output. `None` on any failure.
fn run_git(dir: &Path, args: &[&str]) -> Option<String> {
    let mut child = Command::new("git")
        .args(["-c", "core.quotepath=off", "-C"])
        .arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.take(MAX_OUTPUT).read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = reader.join().ok()?;
                return status
                    .success()
                    .then(|| String::from_utf8_lossy(&out).into_owned());
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return None;
            }
        }
    }
}

/// The checked-out commit of the work tree around `dir`; `None` outside one (or without commits).
#[must_use]
pub fn head_sha(dir: &Path) -> Option<String> {
    let out = run_git(dir, &["rev-parse", "HEAD"])?;
    let sha = out.trim();
    (!sha.is_empty()).then(|| sha.to_string())
}

struct Cached {
    dir: PathBuf,
    head: String,
    commits: Arc<Vec<HistoryCommit>>,
}

static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

/// The history of the board in `dir`: empty outside a git work tree. Cached on the HEAD sha, so
/// live updates of the working files do not run `git log` again.
#[must_use]
pub fn history(dir: &Path) -> Arc<Vec<HistoryCommit>> {
    let Some(head) = head_sha(dir) else {
        return Arc::new(Vec::new());
    };
    {
        let cache = CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(c) = cache.as_ref().filter(|c| c.dir == dir && c.head == head) {
            return Arc::clone(&c.commits);
        }
    }
    let shallow = run_git(dir, &["rev-parse", "--is-shallow-repository"])
        .is_some_and(|out| out.trim() == "true");
    let names_at = |sha: &str| {
        let text = run_git(dir, &["show", &format!("{sha}:./board.md")])?;
        Some(Names::from_board_md(&text))
    };
    let commits = Arc::new(
        run_git(dir, &LOG_ARGS)
            .map(|out| parse_log(&out, shallow, &Names::of_board(dir), &names_at))
            .unwrap_or_default(),
    );
    *CACHE.lock().unwrap_or_else(PoisonError::into_inner) = Some(Cached {
        dir: dir.to_path_buf(),
        head,
        commits: Arc::clone(&commits),
    });
    commits
}

/// The commits that touched card `id`, with only that card's change, newest first, at most 20.
#[must_use]
pub fn card_history(commits: &[HistoryCommit], id: &str) -> Vec<HistoryCommit> {
    commits
        .iter()
        .filter_map(|commit| {
            let changes: Vec<HistoryChange> = commit
                .changes
                .iter()
                .filter(|c| c.id.as_deref() == Some(id))
                .cloned()
                .collect();
            (!changes.is_empty()).then(|| HistoryCommit {
                changes,
                ..commit.clone()
            })
        })
        .take(MAX_CARD_COMMITS)
        .collect()
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)] // tests may expect and index
mod tests {
    use super::*;

    const BOARD_OLD: &str = "---\nmarkban: 0.1\ntitle: T\ncolumns:\n  - id: todo\n    name: Backlog\n  - id: test\n    name: Testing\nlanes:\n  - id: ux\n    name: UX\n  - id: dev\n    name: Design\n---\n";

    fn record(sha: &str, when: &str, subject: &str, parents: &str, diff: &str) -> String {
        format!("\u{1e}{sha}\u{1f}{when}\u{1f}Anna\u{1f}{parents}\u{1f}{subject}\n\n{diff}")
    }

    fn patch(path: &str, mode: &str, hunk: &[&str]) -> String {
        let mut out = format!(
            "diff --git a/{path} b/{path}\n{mode}index 1..2 100644\n--- a/{path}\n+++ b/{path}\n@@ -1,{0} +1,{0} @@\n",
            hunk.len()
        );
        for line in hunk {
            out.push_str(line);
            out.push('\n');
        }
        out
    }

    fn current() -> Names {
        Names {
            columns: [
                ("todo".into(), "Backlog".into()),
                ("test".into(), "Testing".into()),
            ]
            .into(),
            lanes: [("ux".into(), "UX".into()), ("dev".into(), "Design".into())].into(),
            titles: [("a".into(), "Alpha".into())].into(),
        }
    }

    #[test]
    fn day_labels() {
        assert_eq!(day_label("2026-11-30").as_deref(), Some("Mon 30 Nov 2026"));
        assert_eq!(day_label("1970-01-01").as_deref(), Some("Thu 1 Jan 1970"));
        assert_eq!(day_label("2024-02-29").as_deref(), Some("Thu 29 Feb 2024"));
        assert_eq!(day_label("2026-13-01"), None);
        assert_eq!(day_label("nonsense"), None);
    }

    #[test]
    fn a_move_names_the_columns() {
        let diff = patch(
            "cards/a.md",
            "",
            &[
                " ---",
                " title: Alpha",
                "-column: todo",
                "+column: test",
                " ---",
            ],
        );
        let out = parse_log(
            &record(
                "abcdef0123",
                "2026-11-30 14:05:12 +0100",
                "Move it",
                "p1",
                &diff,
            ),
            false,
            &current(),
            &|_| None,
        );
        assert_eq!(out.len(), 1);
        let c = &out[0];
        assert_eq!(
            (c.sha.as_str(), c.day.as_str(), c.time.as_str()),
            ("abcdef0", "Mon 30 Nov 2026", "14:05")
        );
        assert_eq!((c.author.as_str(), c.subject.as_str()), ("Anna", "Move it"));
        assert_eq!(c.changes.len(), 1);
        assert_eq!(c.changes[0].id.as_deref(), Some("a"));
        assert_eq!(c.changes[0].title, "Alpha");
        assert_eq!(
            c.changes[0].what,
            [HistoryWhat::Moved {
                from: "Backlog".into(),
                to: "Testing".into()
            }]
        );
    }

    #[test]
    fn added_removed_archived_lane_and_edited() {
        let added = patch(
            "cards/n.md",
            "new file mode 100644\n",
            &["+---", "+title: New", "+column: todo", "+---"],
        );
        let removed = patch(
            "cards/r.md",
            "deleted file mode 100644\n",
            &["----", "-title: Gone", "-column: todo", "----"],
        );
        let archived = patch(
            "cards/z.md",
            "",
            &[
                " ---",
                " title: Zed",
                " column: todo",
                "+archived: true",
                " ---",
            ],
        );
        let lane = patch(
            "cards/l.md",
            "",
            &[" ---", " title: Ell", "-lane: ux", "+lane: dev", " ---"],
        );
        let edited = patch(
            "cards/e.md",
            "",
            &[
                " ---",
                "-title: Old",
                "+title: Ee",
                " ---",
                " ",
                "-body",
                "+body 2",
            ],
        );
        let diff = [added, removed, archived, lane, edited].concat();
        let out = parse_log(
            &record("a1", "2026-11-29 09:00:00 +0000", "Many", "p", &diff),
            false,
            &current(),
            &|_| None,
        );
        let whats: Vec<_> = out[0]
            .changes
            .iter()
            .map(|c| {
                (
                    c.id.clone().unwrap_or_default(),
                    c.title.clone(),
                    c.what.clone(),
                )
            })
            .collect();
        assert_eq!(
            whats[0],
            ("n".into(), "New".into(), vec![HistoryWhat::Added])
        );
        assert_eq!(
            whats[1],
            ("r".into(), "Gone".into(), vec![HistoryWhat::Removed])
        );
        assert_eq!(whats[2].2, [HistoryWhat::Archived]);
        assert_eq!(
            whats[3].2,
            [HistoryWhat::Lane {
                from: Some("UX".into()),
                to: Some("Design".into())
            }]
        );
        assert_eq!(
            whats[4],
            ("e".into(), "Ee".into(), vec![HistoryWhat::Edited])
        );
    }

    #[test]
    fn board_md_names_come_from_that_commit() {
        let board = patch(
            "board.md",
            "",
            &[
                " ---",
                " markban: 0.1",
                " title: T",
                " columns:",
                "   - id: todo",
                "-    name: Old name",
                "+    name: New name",
                " ---",
            ],
        );
        let card = patch(
            "cards/a.md",
            "",
            &[
                " ---",
                " title: Alpha",
                "-column: todo",
                "+column: gone",
                " ---",
            ],
        );
        let out = parse_log(
            &record(
                "b2",
                "2026-11-28 10:00:00 +0100",
                "Rename",
                "p",
                &format!("{card}{board}"),
            ),
            false,
            &current(),
            &|_| None,
        );
        let changes = &out[0].changes;
        assert_eq!(
            changes[0].what,
            [HistoryWhat::Moved {
                from: "Old name".into(),
                to: "gone".into()
            }]
        );
        assert_eq!(changes[1].id, None);
        assert_eq!(changes[1].what, [HistoryWhat::BoardSettings]);
    }

    #[test]
    fn labels_and_for_changes_are_named_and_names_come_from_the_commit() {
        let diff = patch(
            "cards/a.md",
            "",
            &[
                " ---",
                " title: Alpha",
                "-for: ux",
                "+for: dev",
                "-labels: TP, old",
                "+labels: TP, Billing",
                " ---",
            ],
        );
        let at_commit = |sha: &str| {
            assert_eq!(sha, "b3");
            Some(Names::from_board_md(BOARD_OLD))
        };
        let out = parse_log(
            &record("b3", "2026-11-27 10:00:00 +0100", "Tag", "p", &diff),
            false,
            &Names::default(),
            &at_commit,
        );
        assert_eq!(
            out[0].changes[0].what,
            [
                HistoryWhat::For {
                    from: Some("UX".into()),
                    to: Some("Design".into())
                },
                HistoryWhat::Labels {
                    added: vec!["Billing".into()],
                    removed: vec!["old".into()]
                }
            ]
        );
    }

    #[test]
    fn shallow_root_and_unrelated_commits_are_dropped_and_odd_input_is_fine() {
        let diff = patch(
            "cards/a.md",
            "new file mode 100644\n",
            &["+---", "+title: A", "+---"],
        );
        let root = record("c3", "2026-11-27 10:00:00 +0100", "root", "", &diff);
        assert_eq!(parse_log(&root, true, &current(), &|_| None).len(), 0);
        assert_eq!(parse_log(&root, false, &current(), &|_| None).len(), 1);
        let other = record(
            "c4",
            "2026-11-27 10:00:00 +0100",
            "notes",
            "p",
            &patch("notes.txt", "", &["+x"]),
        );
        assert!(parse_log(&other, false, &current(), &|_| None).is_empty());
        for junk in [
            "",
            "\u{1e}",
            "\u{1e}\u{1f}\u{1f}",
            "\u{1e}a\u{1f}b",
            "diff --git a/",
            "\u{1e}a\u{1f}2026-99-99 x\u{1f}n\u{1f}p\u{1f}s\ndiff --git a/cards/x.md b/cards/x.md\n@@\n+\u{1f}",
        ] {
            let _ = parse_log(junk, false, &current(), &|_| None);
        }
        assert_eq!(
            same_path("cards/a.md b/cards/a.md").as_deref(),
            Some("cards/a.md")
        );
        assert_eq!(same_path("a b/b"), None);
    }

    #[test]
    fn card_history_filters_and_caps() {
        let change = |id: &str| HistoryChange {
            id: Some(id.into()),
            title: id.into(),
            what: vec![HistoryWhat::Edited],
        };
        let commits: Vec<HistoryCommit> = (0..30)
            .map(|n| HistoryCommit {
                sha: n.to_string(),
                day: "d".into(),
                time: "t".into(),
                author: "a".into(),
                subject: "s".into(),
                changes: vec![change("a"), change("b")],
            })
            .collect();
        let own = card_history(&commits, "a");
        assert_eq!(own.len(), MAX_CARD_COMMITS);
        assert!(own.iter().all(|c| c.changes.len() == 1));
        assert!(card_history(&commits, "zzz").is_empty());
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=Tester",
                "-c",
                "user.email=t@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git runs");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn real_git_checkout_gives_history_and_a_plain_directory_none() {
        let plain = tempfile::tempdir().expect("tempdir");
        assert!(head_sha(plain.path()).is_none());
        assert!(history(plain.path()).is_empty());

        let repo = tempfile::tempdir().expect("tempdir");
        let board = repo.path().join("board");
        std::fs::create_dir_all(board.join("cards")).expect("dirs");
        git(repo.path(), &["init", "-b", "main"]);
        std::fs::write(board.join("board.md"), BOARD_OLD).expect("board");
        std::fs::write(
            board.join("cards/a.md"),
            "---\ntitle: Alpha\ncolumn: todo\n---\n",
        )
        .expect("card");
        git(repo.path(), &["add", "."]);
        git(repo.path(), &["commit", "-m", "start"]);
        std::fs::write(
            board.join("cards/a.md"),
            "---\ntitle: Alpha\ncolumn: test\n---\n",
        )
        .expect("card");
        git(repo.path(), &["commit", "-am", "Move Alpha"]);
        std::fs::write(repo.path().join("other.txt"), "x").expect("other");
        git(repo.path(), &["add", "."]);
        git(repo.path(), &["commit", "-m", "elsewhere"]);

        let commits = history(&board);
        assert_eq!(commits.len(), 2, "{commits:?}");
        assert_eq!(commits[0].subject, "Move Alpha");
        assert_eq!(
            commits[0].changes[0].what,
            [HistoryWhat::Moved {
                from: "Backlog".into(),
                to: "Testing".into()
            }]
        );
        assert!(
            commits[1]
                .changes
                .iter()
                .any(|c| c.what == [HistoryWhat::Added])
        );
        assert_eq!(card_history(&commits, "a").len(), 2);
    }
}
