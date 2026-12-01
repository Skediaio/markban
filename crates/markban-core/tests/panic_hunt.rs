#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! Panic hunt: adversarial commands against several board states. No command may panic; every
//! accepted command leaves a board without new errors that still round-trips.

mod common;

use markban_core::board::Board;
use markban_core::command::{Command, execute};
use markban_core::diagnostic::Severity;
use markban_core::fs::load;
use proptest::prelude::*;
use std::path::Path;
use std::sync::OnceLock;

fn boards() -> &'static Vec<Board> {
    static BOARDS: OnceLock<Vec<Board>> = OnceLock::new();
    BOARDS.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut dirs = vec![
            root.join("../../examples/demo-board"),
            common::fixture("commands"),
        ];
        let mut invalid: Vec<_> = std::fs::read_dir(common::fixture("invalid"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        invalid.sort();
        dirs.extend(invalid);
        let mut boards: Vec<Board> = dirs.iter().filter_map(|d| load(d).unwrap().0).collect();
        let empty = "---\nmarkban: 0.1\ntitle: Empty\ncolumns:\n---\n";
        boards.push(Board::parse(empty.as_bytes(), vec![], vec![]).0.unwrap());
        let laned = "---\nmarkban: 0.1\ntitle: Laned\ncolumns:\n  - id: todo\n    name: To do\n  - id: done\n    name: Done\nlanes:\n  - id: design\n    name: Design\n    x: 1\n  - id: dev\n    name: Dev\n---\n";
        let cards = vec![
            ("a.md".to_string(), b"---\ntitle: A\ncolumn: todo\nlane: design\norder: 1\n---\n".to_vec()),
            ("b.md".to_string(), b"---\ntitle: B\ncolumn: todo\nlane: nope\norder: 2\narchived: true\n---\n".to_vec()),
            ("c.md".to_string(), b"---\ntitle: C\ncolumn: done\nlane: dev\narchived: true\n---\n".to_vec()),
        ];
        boards.push(Board::parse(laned.as_bytes(), cards, vec![]).0.unwrap());
        let docs = vec![
            ("rules.md".to_string(), b"---\ntitle: Rules\norder: 1\n---\n\n# Top\n\nSee [a](../cards/a.md#x), [gone](../cards/gone.md), [d](other.md) and `[c](c.md)`.\n".to_vec()),
            ("other.md".to_string(), b"---\ntitle: Other\n---\n\n```\n[x](rules.md)\n```\n[r](rules.md)\n".to_vec()),
            ("bare.md".to_string(), b"no frontmatter [a](../cards/a.md)\n".to_vec()),
        ];
        boards.push(
            Board::parse_with_docs(laned.as_bytes(), vec![], vec![], docs, vec!["x.txt".to_string()])
                .0
                .unwrap(),
        );
        boards
    })
}

fn pool() -> Vec<String> {
    let mut words: Vec<String> = [
        "", " ", "a", "blue", "slate", "Done", "TODO", "-", "---", "a: b", "#", "\"", "\\", "日本",
        "x\ny", "\r", "1e3",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    words.push("z".repeat(5000));
    words.push("-".repeat(300));
    for board in boards() {
        words.extend(board.cards.keys().cloned());
        for c in board.board.columns() {
            words.extend(c.id);
            words.extend(c.name);
        }
        for c in board.board.lanes() {
            words.extend(c.id);
            words.extend(c.name);
        }
    }
    words.sort();
    words.dedup();
    words
}

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => proptest::sample::select(pool()),
        2 => any::<String>(),
        1 => "\\PC{0,24}",
    ]
}

fn opt() -> impl Strategy<Value = Option<String>> {
    prop_oneof![2 => Just(None), 3 => text().prop_map(Some)]
}

fn labels_opt() -> impl Strategy<Value = Option<Vec<String>>> {
    prop_oneof![
        2 => Just(None),
        3 => proptest::collection::vec(text(), 0..4).prop_map(Some),
    ]
}

fn command() -> impl Strategy<Value = Command> {
    prop_oneof![
        (text(), proptest::collection::vec(text(), 0..4))
            .prop_map(|(title, columns)| Command::BoardInit { title, columns }),
        (
            text(),
            opt(),
            opt(),
            labels_opt(),
            opt(),
            opt(),
            opt(),
            any::<bool>(),
            opt(),
            opt()
        )
            .prop_map(
                |(title, column, lane, labels, for_lane, description, id, top, before, after)| {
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
                    }
                }
            ),
        (text(), opt(), opt(), any::<bool>(), opt(), opt()).prop_map(
            |(id, column, lane, top, before, after)| Command::CardMove {
                id,
                column,
                lane,
                top,
                before,
                after
            }
        ),
        (text(), opt(), opt(), opt(), labels_opt(), opt(), opt()).prop_map(
            |(id, title, description, append, labels, for_lane, if_unchanged)| Command::CardEdit {
                id,
                title,
                description,
                append,
                labels,
                for_lane,
                if_unchanged,
            }
        ),
        text().prop_map(|id| Command::CardRemove { id }),
        text().prop_map(|id| Command::CardArchive { id }),
        text().prop_map(|id| Command::CardUnarchive { id }),
        (text(), opt(), opt()).prop_map(|(name, id, before)| Command::ColumnAdd {
            name,
            id,
            before
        }),
        (text(), text()).prop_map(|(column, name)| Command::ColumnRename { column, name }),
        (text(), opt()).prop_map(|(column, before)| Command::ColumnMove { column, before }),
        (text(), opt()).prop_map(|(column, move_to)| Command::ColumnRemove { column, move_to }),
        (text(), opt(), opt(), opt()).prop_map(|(name, id, color, before)| Command::LaneAdd {
            name,
            id,
            color,
            before
        }),
        (text(), text()).prop_map(|(lane, color)| Command::LaneColor { lane, color }),
        (text(), text()).prop_map(|(lane, name)| Command::LaneRename { lane, name }),
        (text(), opt()).prop_map(|(lane, before)| Command::LaneMove { lane, before }),
        (text(), opt()).prop_map(|(lane, move_to)| Command::LaneRemove { lane, move_to }),
        (text(), opt()).prop_map(|(text, lane)| Command::RuleAdd { text, lane }),
        (text(), opt()).prop_map(|(text, lane)| Command::RuleRemove { text, lane }),
        (text(), opt(), opt(), opt(), any::<bool>(), opt(), opt()).prop_map(
            |(title, body, id, parent, top, before, after)| Command::DocAdd {
                title,
                body,
                id,
                parent,
                top,
                before,
                after
            }
        ),
        (text(), opt(), opt(), opt(), opt()).prop_map(|(id, title, body, append, if_unchanged)| {
            Command::DocEdit {
                id,
                title,
                body,
                append,
                if_unchanged,
            }
        }),
        (text(), opt(), any::<bool>(), opt(), opt()).prop_map(
            |(id, parent, top, before, after)| {
                Command::DocMove {
                    id,
                    parent,
                    top,
                    before,
                    after,
                }
            }
        ),
        text().prop_map(|id| Command::DocRemove { id }),
    ]
}

/// Error (code, file) pairs; the message is left out because it can embed changing lists.
fn error_keys(board: &Board) -> Vec<(String, String)> {
    markban_core::check(board)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| (d.code.to_string(), d.file))
        .collect()
}

fn reparse(board: &Board) -> Board {
    let files = board.files();
    let (board_md, rest) = files.split_first().unwrap();
    let part = |dir: &str| -> Vec<(String, Vec<u8>)> {
        rest.iter()
            .filter_map(|(path, bytes)| {
                Some((
                    path.strip_prefix(dir)?.strip_prefix('/')?.to_string(),
                    bytes.clone(),
                ))
            })
            .collect()
    };
    Board::parse_with_docs(
        &board_md.1,
        part("cards"),
        board.ignored.clone(),
        part("docs"),
        board.docs_ignored.clone(),
    )
    .0
    .unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn commands_never_panic_and_keep_boards_valid(
        start in 0..boards().len(),
        cmds in proptest::collection::vec(command(), 1..5),
    ) {
        let mut board = boards()[start].clone();
        for cmd in &cmds {
            let known = error_keys(&board);
            let snapshot = board.clone();
            match execute(&mut board, cmd) {
                Ok(_) => {
                    for key in error_keys(&board) {
                        prop_assert!(known.contains(&key), "new error {key:?} after {cmd:?}");
                    }
                    prop_assert_eq!(reparse(&board).files(), board.files());
                    let _ = markban_core::view::view(&board);
                    for id in board.docs.keys() {
                        prop_assert!(markban_core::view::doc(&board, id).is_some());
                    }
                    let _ = markban_core::search(&board, &["a".to_string()]);
                }
                Err(e) => {
                    let line = e.to_string();
                    prop_assert!(!line.is_empty() && !line.contains('\n'), "{line:?}");
                    prop_assert_eq!(&board, &snapshot);
                }
            }
        }
    }

    #[test]
    fn link_extraction_never_panics(text in "[\\[\\]()`~#!<>\\\\ \\n.a/:-]{0,300}") {
        for link in markban_core::links::extract_raw(&text) {
            let _ = markban_core::links::resolve("docs", &link.target);
        }
        let _ = markban_core::links::headings(&text);
        let _ = markban_core::links::heading_at(&text, 3);
    }

    #[test]
    fn resolve_never_panics(dir in "(|cards|docs)", target in "\\PC{0,60}") {
        let _ = markban_core::links::resolve(&dir, &target);
    }

    #[test]
    fn json_lines_never_panic(line in "\\PC{0,200}") {
        let _ = Command::parse_line(&line);
    }
}

#[test]
fn added_titles_and_names_read_back_unchanged() {
    for title in [
        "a: b",
        " lead",
        "trail ",
        "\"q\"",
        "#x",
        "- dash",
        "back\\slash",
        "日本語",
        "[x]",
    ] {
        let mut board = boards()[1].clone();
        let id = execute(
            &mut board,
            &Command::CardAdd {
                title: title.into(),
                column: None,
                lane: None,
                labels: None,
                for_lane: None,
                description: None,
                id: None,
                top: false,
                before: None,
                after: None,
            },
        )
        .unwrap()
        .id;
        assert_eq!(board.cards[&id].get("title").unwrap().unwrap(), title);
        assert_eq!(
            reparse(&board).cards[&id].get("title").unwrap().unwrap(),
            title
        );
    }
}
