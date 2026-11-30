#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The card keys `labels` and `for`: parsing, check (W006), commands and the view.

mod common;

use common::{changed_lines, cmd, read, temp_board};
use markban_core::diagnostic::Code;
use markban_core::label::parse_labels;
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

fn laned_board() -> tempfile::TempDir {
    let dir = temp_board();
    run_one(dir.path(), r#"{"cmd":"lane.add","name":"Design"}"#);
    run_one(dir.path(), r#"{"cmd":"lane.add","name":"Product"}"#);
    dir
}

#[test]
fn labels_and_for_parse_from_json() {
    for line in [
        r#"{"cmd":"card.add","title":"T","labels":["TP","Billing"],"for":"design"}"#,
        r#"{"cmd":"card.edit","id":"a","labels":[],"for":""}"#,
    ] {
        let c = markban_core::Command::parse_line(line).unwrap();
        let again = markban_core::Command::parse_line(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(c, again, "{line}");
    }
}

#[test]
fn parse_splits_trims_and_dedupes() {
    assert_eq!(parse_labels("TP, Billing,TP,, "), ["TP", "Billing"]);
}

#[test]
fn add_writes_both_keys_after_lane() {
    let dir = laned_board();
    let id = run_one(
        dir.path(),
        r#"{"cmd":"card.add","title":"Pay","lane":"design","labels":["TP"," Billing "],"for":"Product"}"#,
    );
    let text = read(dir.path(), &format!("cards/{id}.md"));
    assert!(
        text.contains("lane: design\nfor: product\nlabels: TP, Billing\n"),
        "{text}"
    );
    let (board, diags) = fs::load(dir.path()).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
    let v = view(&board.unwrap());
    let card = v
        .columns
        .iter()
        .flat_map(|c| &c.cards)
        .find(|c| c.id == id)
        .unwrap();
    assert_eq!(card.labels, ["TP", "Billing"]);
    assert_eq!(card.for_lane.as_deref(), Some("product"));
    let json = serde_json::to_value(card).unwrap();
    assert_eq!(json["for"], "product");
    assert_eq!(json["labels"], serde_json::json!(["TP", "Billing"]));
}

#[test]
fn edit_changes_only_its_lines_and_removes_keys() {
    let dir = laned_board();
    let before = read(dir.path(), "cards/a.md");
    run_one(
        dir.path(),
        r#"{"cmd":"card.edit","id":"a","labels":["TP"],"for":"design"}"#,
    );
    let mid = read(dir.path(), "cards/a.md");
    assert!(mid.contains("for: design\nlabels: TP\n"), "{mid}");
    assert_eq!(
        mid.lines().count(),
        before.lines().count() + 2,
        "{before}\n{mid}"
    );
    run_one(
        dir.path(),
        r#"{"cmd":"card.edit","id":"a","labels":["X","Y"]}"#,
    );
    let changed = changed_lines(&mid, &read(dir.path(), "cards/a.md"));
    assert_eq!(
        changed,
        [("labels: TP".to_string(), "labels: X, Y".to_string())]
    );
    run_one(
        dir.path(),
        r#"{"cmd":"card.edit","id":"a","labels":[],"for":""}"#,
    );
    assert_eq!(read(dir.path(), "cards/a.md"), before);
}

#[test]
fn refusals_are_one_actionable_line() {
    let dir = laned_board();
    for (json, needle) in [
        (r#"{"cmd":"card.edit","id":"a","labels":["a,b"]}"#, "comma"),
        (r#"{"cmd":"card.edit","id":"a","labels":["  "]}"#, "empty"),
        (
            r#"{"cmd":"card.edit","id":"a","labels":["a\nb"]}"#,
            "one line",
        ),
        (
            r#"{"cmd":"card.edit","id":"a","labels":["xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"]}"#,
            "32",
        ),
        (
            r#"{"cmd":"card.edit","id":"a","for":"nope"}"#,
            "unknown lane",
        ),
        (
            r#"{"cmd":"card.add","title":"T","for":"nope"}"#,
            "unknown lane",
        ),
        (
            r#"{"cmd":"card.add","title":"T","labels":["a,b"]}"#,
            "comma",
        ),
    ] {
        let e = run_err(dir.path(), json);
        assert!(e.contains(needle), "{json}: {e}");
        assert!(!e.contains('\n'), "{e}");
    }
}

#[test]
fn w006_for_hand_edited_unknown_lane() {
    let dir = laned_board();
    let path = dir.path().join("cards/a.md");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(
        &path,
        text.replacen("column: todo\n", "column: todo\nfor: nope\n", 1),
    )
    .unwrap();
    let (board, diags) = fs::load(dir.path()).unwrap();
    let w: Vec<_> = diags.iter().filter(|d| d.code == Code::W006).collect();
    assert_eq!(w.len(), 1, "{diags:?}");
    assert!(w[0].message.contains("'nope'"));
    let board = board.unwrap();
    assert!(check(&board).iter().all(|d| d.code != Code::E007));
    let v = view(&board);
    assert!(
        v.columns
            .iter()
            .flat_map(|c| &c.cards)
            .all(|c| c.for_lane.is_none())
    );
}

#[test]
fn lane_remove_clears_for() {
    let dir = laned_board();
    run_one(
        dir.path(),
        r#"{"cmd":"card.edit","id":"a","for":"product"}"#,
    );
    run_one(dir.path(), r#"{"cmd":"lane.remove","lane":"product"}"#);
    assert!(!read(dir.path(), "cards/a.md").contains("for:"));
    let (_, diags) = fs::load(dir.path()).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
}
