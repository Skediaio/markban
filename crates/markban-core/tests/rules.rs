#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! Board and lane rules: the `rules:` lists of `board.md`.

mod common;

use common::{cmd, read, temp_board};
use markban_core::board::{Board, BoardFile};
use markban_core::command::Command;
use markban_core::{check, fs, view};
use std::path::Path;

fn run_one(dir: &Path, json: &str) -> String {
    fs::run(dir, &[cmd(json)]).unwrap().remove(0).id
}

fn run_err(dir: &Path, json: &str) -> String {
    match fs::run(dir, &[cmd(json)]) {
        Err(e) => e.to_string(),
        Ok(o) => panic!("expected an error, got {o:?}"),
    }
}

const HEAD: &str = "---\nmarkban: 0.1\ntitle: T\n";
const COLUMNS: &str = "columns:\n  - id: todo\n    name: Todo\n";

fn file(text: &str) -> BoardFile {
    BoardFile::parse(text).unwrap()
}

#[test]
fn rule_commands_parse_from_json() {
    for line in [
        r#"{"cmd":"rule.add","text":"A rule"}"#,
        r#"{"cmd":"rule.add","text":"A rule","lane":"design"}"#,
        r#"{"cmd":"rule.remove","text":"A rule"}"#,
        r#"{"cmd":"rule.remove","text":"A rule","lane":"design"}"#,
    ] {
        let c = Command::parse_line(line).unwrap();
        let again = Command::parse_line(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(c, again, "{line}");
    }
}

#[test]
fn rules_are_parsed_and_the_board_round_trips() {
    let text = format!(
        "{HEAD}rules:\n  - First\n  - \"Quoted: with colon\"\n  - \n  - Third\n{COLUMNS}lanes:\n  - id: design\n    name: Design\n    rules:\n      - Lane one\n      - Lane two\n    color: red\n  - id: dev\n    name: Dev\n---\n\nBody\n"
    );
    let f = file(&text);
    assert_eq!(f.rules(), ["First", "Quoted: with colon", "Third"]);
    let lanes = f.lanes();
    assert_eq!(lanes[0].rules, ["Lane one", "Lane two"]);
    assert_eq!(lanes[0].color.as_deref(), Some("red"));
    assert!(lanes[1].rules.is_empty());
    assert_eq!(f.to_string(), text);
}

#[test]
fn add_board_rule_creates_the_block_before_columns() {
    let mut f = file(&format!("{HEAD}{COLUMNS}---\n"));
    f.add_rule(None, "Do it: now").unwrap();
    assert_eq!(
        f.to_string(),
        format!("{HEAD}rules:\n  - \"Do it: now\"\n{COLUMNS}---\n")
    );
    f.add_rule(None, "Second").unwrap();
    assert_eq!(
        f.to_string(),
        format!("{HEAD}rules:\n  - \"Do it: now\"\n  - Second\n{COLUMNS}---\n")
    );
}

#[test]
fn add_board_rule_to_an_existing_block_appends() {
    let mut f = file(&format!("{HEAD}rules:\n  - One\n\n{COLUMNS}---\n"));
    f.add_rule(None, "Two").unwrap();
    assert_eq!(
        f.to_string(),
        format!("{HEAD}rules:\n  - One\n  - Two\n\n{COLUMNS}---\n")
    );
}

#[test]
fn rules_keep_crlf() {
    let text = "---\r\nmarkban: 0.1\r\ntitle: T\r\ncolumns:\r\n  - id: todo\r\n    name: Todo\r\nlanes:\r\n  - id: a\r\n    name: A\r\n---\r\n";
    let mut f = file(text);
    f.add_rule(None, "Board").unwrap();
    f.add_rule(Some("a"), "Lane").unwrap();
    assert_eq!(
        f.to_string(),
        "---\r\nmarkban: 0.1\r\ntitle: T\r\nrules:\r\n  - Board\r\ncolumns:\r\n  - id: todo\r\n    name: Todo\r\nlanes:\r\n  - id: a\r\n    name: A\r\n    rules:\r\n      - Lane\r\n---\r\n"
    );
    f.remove_rule(None, "Board").unwrap();
    f.remove_rule(Some("a"), "Lane").unwrap();
    assert_eq!(f.to_string(), text);
}

#[test]
fn add_lane_rule_goes_after_the_last_key_or_rule() {
    let base = format!(
        "{HEAD}{COLUMNS}lanes:\n  - id: a\n    name: A\n    color: red\n  - id: b\n    name: B\n---\n"
    );
    let mut f = file(&base);
    f.add_rule(Some("a"), "One").unwrap();
    f.add_rule(Some("a"), "Two").unwrap();
    assert_eq!(
        f.to_string(),
        format!(
            "{HEAD}{COLUMNS}lanes:\n  - id: a\n    name: A\n    color: red\n    rules:\n      - One\n      - Two\n  - id: b\n    name: B\n---\n"
        )
    );
}

#[test]
fn add_lane_rule_keeps_keys_after_an_existing_rules_block() {
    let mut f = file(&format!(
        "{HEAD}{COLUMNS}lanes:\n  - id: a\n    name: A\n    rules:\n      - One\n    color: red\n---\n"
    ));
    f.add_rule(Some("a"), "Two").unwrap();
    assert_eq!(
        f.to_string(),
        format!(
            "{HEAD}{COLUMNS}lanes:\n  - id: a\n    name: A\n    rules:\n      - One\n      - Two\n    color: red\n---\n"
        )
    );
}

#[test]
fn removing_the_last_rule_removes_the_header() {
    let board = format!("{HEAD}rules:\n  - One\n  - Two\n{COLUMNS}---\n");
    let mut f = file(&board);
    f.remove_rule(None, "One").unwrap();
    assert_eq!(
        f.to_string(),
        format!("{HEAD}rules:\n  - Two\n{COLUMNS}---\n")
    );
    f.remove_rule(None, "Two").unwrap();
    assert_eq!(f.to_string(), format!("{HEAD}{COLUMNS}---\n"));

    let lanes = format!(
        "{HEAD}{COLUMNS}lanes:\n  - id: a\n    name: A\n    rules:\n      - One\n    color: red\n---\n"
    );
    let mut f = file(&lanes);
    f.remove_rule(Some("a"), "One").unwrap();
    assert_eq!(
        f.to_string(),
        format!("{HEAD}{COLUMNS}lanes:\n  - id: a\n    name: A\n    color: red\n---\n")
    );
}

#[test]
fn lane_move_and_remove_carry_or_drop_the_rules() {
    let dir = temp_board();
    run_one(dir.path(), r#"{"cmd":"lane.add","name":"A"}"#);
    run_one(dir.path(), r#"{"cmd":"lane.add","name":"B"}"#);
    run_one(
        dir.path(),
        r#"{"cmd":"rule.add","text":"For A","lane":"a"}"#,
    );
    run_one(
        dir.path(),
        r#"{"cmd":"rule.add","text":"For B","lane":"b"}"#,
    );
    run_one(dir.path(), r#"{"cmd":"lane.move","lane":"a"}"#);
    let text = read(dir.path(), "board.md");
    assert!(
        text.ends_with(
            "lanes:\n  - id: b\n    name: B\n    rules:\n      - For B\n  - id: a\n    name: A\n    rules:\n      - For A\n---\n\nFixture description.\n"
        ),
        "{text}"
    );
    run_one(dir.path(), r#"{"cmd":"lane.remove","lane":"b"}"#);
    let text = read(dir.path(), "board.md");
    assert!(!text.contains("For B"), "{text}");
    assert!(text.contains("For A"), "{text}");
}

#[test]
fn rule_add_and_remove_commands_touch_only_rule_lines() {
    let dir = temp_board();
    run_one(dir.path(), r#"{"cmd":"lane.add","name":"Design"}"#);
    let before = read(dir.path(), "board.md");
    assert_eq!(
        run_one(dir.path(), r#"{"cmd":"rule.add","text":"Board rule"}"#),
        "board"
    );
    assert_eq!(
        run_one(
            dir.path(),
            r#"{"cmd":"rule.add","text":"Lane rule","lane":"Design"}"#
        ),
        "design"
    );
    let after = read(dir.path(), "board.md");
    assert_eq!(
        after,
        before
            .replace("columns:\n", "rules:\n  - Board rule\ncolumns:\n")
            .replace(
                "    name: Design\n",
                "    name: Design\n    rules:\n      - Lane rule\n"
            )
    );
    run_one(dir.path(), r#"{"cmd":"rule.remove","text":"Board rule"}"#);
    run_one(
        dir.path(),
        r#"{"cmd":"rule.remove","text":"Lane rule","lane":"design"}"#,
    );
    assert_eq!(read(dir.path(), "board.md"), before);
}

#[test]
fn rule_add_refusals() {
    let dir = temp_board();
    run_one(dir.path(), r#"{"cmd":"lane.add","name":"Design"}"#);
    run_one(dir.path(), r#"{"cmd":"rule.add","text":"Once"}"#);
    let long = format!(r#"{{"cmd":"rule.add","text":"{}"}}"#, "x".repeat(301));
    for (json, want) in [
        (r#"{"cmd":"rule.add","text":""}"#, "must not be empty"),
        (r#"{"cmd":"rule.add","text":"   "}"#, "must not be empty"),
        (r#"{"cmd":"rule.add","text":"a\nb"}"#, "must be one line"),
        (long.as_str(), "at most 300 characters"),
        (r#"{"cmd":"rule.add","text":"Once"}"#, "already"),
        (
            r#"{"cmd":"rule.add","text":"X","lane":"nope"}"#,
            "unknown lane 'nope'; valid lanes: design",
        ),
    ] {
        let e = run_err(dir.path(), json);
        assert!(e.contains(want), "{json}: {e}");
    }
}

#[test]
fn rule_remove_refusals_list_the_existing_rules() {
    let dir = temp_board();
    let e = run_err(dir.path(), r#"{"cmd":"rule.remove","text":"Nope"}"#);
    assert!(e.contains("no board rule 'Nope'"), "{e}");
    assert!(e.contains("(none)"), "{e}");
    run_one(dir.path(), r#"{"cmd":"rule.add","text":"One"}"#);
    run_one(dir.path(), r#"{"cmd":"rule.add","text":"Two"}"#);
    let e = run_err(dir.path(), r#"{"cmd":"rule.remove","text":"Nope"}"#);
    assert!(e.contains("rules: 'One', 'Two'"), "{e}");
    let e = run_err(
        dir.path(),
        r#"{"cmd":"rule.remove","text":"One","lane":"zz"}"#,
    );
    assert!(e.contains("unknown lane 'zz'"), "{e}");
}

#[test]
fn view_carries_rules_and_omits_empty_lists() {
    let text = format!(
        "{HEAD}rules:\n  - B1\n{COLUMNS}lanes:\n  - id: a\n    name: A\n    rules:\n      - L1\n  - id: b\n    name: B\n---\n"
    );
    let (board, _) = Board::parse(text.as_bytes(), vec![], vec![]);
    let v = view::view(&board.unwrap());
    assert_eq!(v.rules, ["B1"]);
    assert_eq!(v.lanes[0].rules, ["L1"]);
    assert!(v.lanes[1].rules.is_empty());
    let json = serde_json::to_value(&v).unwrap();
    assert_eq!(json["rules"][0], "B1");
    assert_eq!(json["lanes"][0]["rules"][0], "L1");
    assert!(json["lanes"][1].get("rules").is_none());
    let back: markban_core::view::BoardView = serde_json::from_value(json).unwrap();
    assert_eq!(back, v);

    let (board, _) = Board::parse(format!("{HEAD}{COLUMNS}---\n").as_bytes(), vec![], vec![]);
    let json = serde_json::to_value(view::view(&board.unwrap())).unwrap();
    assert!(json.get("rules").is_none());
}

#[test]
fn a_board_with_rules_passes_check() {
    let text = format!(
        "{HEAD}rules:\n  - B1\n{COLUMNS}lanes:\n  - id: a\n    name: A\n    rules:\n      - L1\n---\n"
    );
    let (board, _) = Board::parse(text.as_bytes(), vec![], vec![]);
    assert!(check(&board.unwrap()).is_empty());
}

#[test]
fn rule_remove_trims_the_text_like_rule_add() {
    let dir = temp_board();
    let before = read(dir.path(), "board.md");
    run_one(dir.path(), r#"{"cmd":"rule.add","text":"  Padded rule  "}"#);
    assert_eq!(
        run_one(
            dir.path(),
            r#"{"cmd":"rule.remove","text":" Padded rule "}"#
        ),
        "board"
    );
    assert_eq!(read(dir.path(), "board.md"), before);
}
