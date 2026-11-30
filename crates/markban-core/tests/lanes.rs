#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! Swimlanes: the `lanes:` block, the card `lane` key, check, commands and the view.

mod common;

use common::{changed_lines, cmd, read, temp_board};
use markban_core::board::Board;
use markban_core::command::{Command, execute};
use markban_core::diagnostic::{Code, Severity};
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

/// The commands fixture plus lanes `design` and `dev`.
fn laned_board() -> tempfile::TempDir {
    let dir = temp_board();
    run_one(dir.path(), r#"{"cmd":"lane.add","name":"Design"}"#);
    run_one(dir.path(), r#"{"cmd":"lane.add","name":"Development"}"#);
    dir
}

const BOARD: &str = "---\nmarkban: 0.1\ntitle: T\ncolumns:\n  - id: todo\n    name: Todo\n";

fn parse(board_tail: &str, cards: &[(&str, &str)]) -> Board {
    let board = format!("{BOARD}{board_tail}---\n");
    let cards = cards
        .iter()
        .map(|(id, fm)| (format!("{id}.md"), format!("---\n{fm}\n---\n").into_bytes()))
        .collect();
    Board::parse(board.as_bytes(), cards, vec![]).0.unwrap()
}

#[test]
fn every_lane_command_parses_from_json() {
    for line in [
        r#"{"cmd":"lane.add","name":"N","id":"n","before":"A"}"#,
        r#"{"cmd":"lane.rename","lane":"A","name":"N"}"#,
        r#"{"cmd":"lane.color","lane":"A","color":"red"}"#,
        r#"{"cmd":"lane.add","name":"N","color":"red"}"#,
        r#"{"cmd":"lane.move","lane":"A","before":"B"}"#,
        r#"{"cmd":"lane.remove","lane":"A","move_to":"B"}"#,
        r#"{"cmd":"card.add","title":"T","lane":"A"}"#,
        r#"{"cmd":"card.move","id":"x","lane":""}"#,
    ] {
        let c = Command::parse_line(line).unwrap();
        let again = Command::parse_line(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(c, again, "{line}");
    }
}

// ---- model and check ----

#[test]
fn board_without_lanes_has_none_and_round_trips() {
    let b = parse("", &[("a", "title: A\ncolumn: todo")]);
    assert!(!b.board.has_lanes_block());
    assert!(b.board.lanes().is_empty());
    assert!(view(&b).lanes.is_empty());
    assert!(check(&b).is_empty());
}

#[test]
fn lanes_parse_like_columns_and_keep_unknown_keys() {
    let b = parse(
        "lanes:\n  - id: design\n    name: Design\n    wip: 2\n  - id: dev\n    name: Dev\n",
        &[],
    );
    let lanes = b.board.lanes();
    assert_eq!(lanes.len(), 2);
    assert_eq!(lanes[0].id.as_deref(), Some("design"));
    assert_eq!(lanes[1].name.as_deref(), Some("Dev"));
    assert!(b.board.to_string().contains("    wip: 2\n"));
    assert!(check(&b).is_empty());
}

#[test]
fn malformed_duplicate_and_nameless_lanes_are_e004() {
    let cases = [
        (
            "lanes:\n  - id: Bad Id\n    name: X\n",
            "lane id 'Bad Id' is malformed",
        ),
        (
            "lanes:\n  - id: a\n    name: A\n  - id: a\n    name: B\n",
            "lane id 'a' is used twice",
        ),
        ("lanes:\n  - id: a\n", "lane 'a' has no `name`"),
        ("lanes:\n  - name: A\n", "lane item has no `id`"),
    ];
    for (tail, text) in cases {
        let diags = check(&parse(tail, &[]));
        assert_eq!(diags.len(), 1, "{tail}: {diags:?}");
        assert_eq!(diags[0].code, Code::E004);
        assert_eq!(diags[0].severity, Severity::Error);
        assert!(diags[0].message.contains(text), "{}", diags[0].message);
    }
}

#[test]
fn unknown_card_lane_is_w004_with_and_without_lanes() {
    let cards = [("a", "title: A\ncolumn: todo\nlane: ghost")];
    for tail in ["lanes:\n  - id: dev\n    name: Dev\n", ""] {
        let diags = check(&parse(tail, &cards));
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].code, Code::W004);
        assert_eq!(diags[0].severity, Severity::Warning);
        assert_eq!(diags[0].file, "cards/a.md");
        assert_eq!(diags[0].line, Some(4));
        assert!(diags[0].message.contains("'ghost'"), "{}", diags[0].message);
    }
    let known = parse(
        "lanes:\n  - id: dev\n    name: Dev\n",
        &[("a", "title: A\ncolumn: todo\nlane: dev")],
    );
    assert!(check(&known).is_empty());
}

// ---- view ----

#[test]
fn view_lists_lanes_and_only_valid_card_lanes() {
    let b = parse(
        "lanes:\n  - id: dev\n    name: Dev\n",
        &[
            ("a", "title: A\ncolumn: todo\nlane: dev\norder: 1"),
            ("b", "title: B\ncolumn: todo\nlane: ghost\norder: 2"),
            ("c", "title: C\ncolumn: todo\norder: 3"),
        ],
    );
    let v = view(&b);
    assert_eq!(v.lanes.len(), 1);
    assert_eq!(
        (v.lanes[0].id.as_str(), v.lanes[0].name.as_str()),
        ("dev", "Dev")
    );
    let cards = &v.columns[0].cards;
    assert_eq!(cards[0].lane.as_deref(), Some("dev"));
    assert_eq!(cards[1].lane, None);
    assert_eq!(cards[2].lane, None);
    let json = serde_json::to_string(&v).unwrap();
    assert!(
        json.contains(r#""lanes":[{"id":"dev","name":"Dev","color":"blue"}]"#),
        "{json}"
    );
    assert_eq!(json.matches(r#""lane":"#).count(), 1, "{json}");
}

#[test]
fn view_without_lanes_serializes_as_before() {
    let b = parse("", &[("a", "title: A\ncolumn: todo")]);
    let json = serde_json::to_string(&view(&b)).unwrap();
    assert!(!json.contains("lane"), "{json}");
}

#[test]
fn card_detail_reports_the_lane() {
    let b = parse(
        "lanes:\n  - id: dev\n    name: Dev\n",
        &[
            ("a", "title: A\ncolumn: todo\nlane: dev"),
            ("b", "title: B\ncolumn: todo"),
        ],
    );
    assert_eq!(view::card(&b, "a").unwrap().lane.as_deref(), Some("dev"));
    assert_eq!(view::card(&b, "b").unwrap().lane, None);
}

// ---- lane commands ----

#[test]
fn lane_add_creates_the_block_and_changes_only_board_md() {
    let dir = temp_board();
    let before = read(dir.path(), "board.md");
    assert_eq!(
        run_one(dir.path(), r#"{"cmd":"lane.add","name":"Big Design!"}"#),
        "big-design"
    );
    let after = read(dir.path(), "board.md");
    assert_eq!(
        after,
        before.replace(
            "    name: Done\n",
            "    name: Done\nlanes:\n  - id: big-design\n    name: Big Design!\n"
        )
    );
    // a second lane with the same slug gets a suffix; `before` puts it first
    assert_eq!(
        run_one(
            dir.path(),
            r#"{"cmd":"lane.add","name":"Big Design!","before":"big-design"}"#
        ),
        "big-design-2"
    );
    let board = read(dir.path(), "board.md");
    assert!(board.find("big-design-2").unwrap() < board.rfind("id: big-design\n").unwrap());
}

#[test]
fn lane_add_refuses_bad_ids_names_and_anchors() {
    let dir = laned_board();
    for (json, text) in [
        (
            r#"{"cmd":"lane.add","name":"X","id":"Bad"}"#,
            "not a valid lane id",
        ),
        (
            r#"{"cmd":"lane.add","name":"X","id":"design"}"#,
            "already exists",
        ),
        (r#"{"cmd":"lane.add","name":"x\ny"}"#, "one line"),
        (r#"{"cmd":"lane.add","name":" "}"#, "must not be empty"),
        (
            r#"{"cmd":"lane.add","name":"X","before":"nope"}"#,
            "unknown lane 'nope'",
        ),
    ] {
        let e = run_err(dir.path(), json);
        assert!(e.contains(text), "{json}: {e}");
    }
}

#[test]
fn lane_rename_and_move_accept_id_or_name() {
    let dir = laned_board();
    assert_eq!(
        run_one(
            dir.path(),
            r#"{"cmd":"lane.rename","lane":"DESIGN","name":"UX"}"#
        ),
        "design"
    );
    assert!(read(dir.path(), "board.md").contains("  - id: design\n    name: UX\n"));
    assert_eq!(
        run_one(dir.path(), r#"{"cmd":"lane.move","lane":"development"}"#),
        "development"
    );
    run_one(
        dir.path(),
        r#"{"cmd":"lane.move","lane":"development","before":"UX"}"#,
    );
    let (b, diags) = fs::load(dir.path()).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
    let ids: Vec<_> = b
        .unwrap()
        .board
        .lanes()
        .into_iter()
        .map(|l| l.id.unwrap())
        .collect();
    assert_eq!(ids, ["development", "design"]);
}

#[test]
fn unknown_lane_lists_the_valid_ones() {
    let dir = laned_board();
    let e = run_err(dir.path(), r#"{"cmd":"lane.rename","lane":"x","name":"y"}"#);
    assert_eq!(
        e,
        "command 1: unknown lane 'x'; valid lanes: design (Design), development (Development)"
    );
    let none = temp_board();
    let e = run_err(none.path(), r#"{"cmd":"lane.move","lane":"x"}"#);
    assert!(e.contains("(none; add one with lane.add)"), "{e}");
}

#[test]
fn lane_remove_empty_lane_and_last_lane() {
    let dir = laned_board();
    run_one(dir.path(), r#"{"cmd":"lane.remove","lane":"design"}"#);
    run_one(dir.path(), r#"{"cmd":"lane.remove","lane":"development"}"#);
    let (b, diags) = fs::load(dir.path()).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
    assert!(b.unwrap().board.lanes().is_empty());
}

#[test]
fn lane_remove_is_refused_while_cards_use_it_and_counts_archived() {
    let dir = laned_board();
    run_one(
        dir.path(),
        r#"{"cmd":"card.move","id":"a","lane":"design"}"#,
    );
    run_one(
        dir.path(),
        r#"{"cmd":"card.move","id":"b","lane":"design"}"#,
    );
    run_one(
        dir.path(),
        r#"{"cmd":"card.move","id":"c","lane":"design"}"#,
    );
    run_one(dir.path(), r#"{"cmd":"card.archive","id":"c"}"#);
    let e = run_err(dir.path(), r#"{"cmd":"lane.remove","lane":"design"}"#);
    assert!(
        e.contains("lane 'design' still has 3 card(s) (1 archived)"),
        "{e}"
    );
    assert!(e.contains("move_to"), "{e}");
    assert!(read(dir.path(), "board.md").contains("id: design"));
}

#[test]
fn lane_remove_move_to_moves_archived_cards_too_and_touches_only_lane_lines() {
    let dir = laned_board();
    for id in ["a", "b"] {
        run_one(
            dir.path(),
            &format!(r#"{{"cmd":"card.move","id":"{id}","lane":"design"}}"#),
        );
    }
    run_one(dir.path(), r#"{"cmd":"card.archive","id":"b"}"#);
    let (a_before, b_before) = (
        read(dir.path(), "cards/a.md"),
        read(dir.path(), "cards/b.md"),
    );
    run_one(
        dir.path(),
        r#"{"cmd":"lane.remove","lane":"design","move_to":"Development"}"#,
    );
    for (id, old) in [("a", a_before), ("b", b_before)] {
        let new = read(dir.path(), &format!("cards/{id}.md"));
        assert_eq!(
            changed_lines(&old, &new),
            [("lane: design".to_string(), "lane: development".to_string())],
            "{id}"
        );
    }
    assert!(!read(dir.path(), "board.md").contains("id: design"));
    let (_, diags) = fs::load(dir.path()).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn lane_remove_move_to_empty_takes_cards_out_of_the_lane() {
    let dir = laned_board();
    run_one(
        dir.path(),
        r#"{"cmd":"card.move","id":"a","lane":"design"}"#,
    );
    let with = read(dir.path(), "cards/a.md");
    run_one(
        dir.path(),
        r#"{"cmd":"lane.remove","lane":"design","move_to":""}"#,
    );
    assert_eq!(
        read(dir.path(), "cards/a.md"),
        with.replace("lane: design\n", "")
    );
}

#[test]
fn lane_remove_refuses_itself_and_unknown_targets_without_changes() {
    let dir = laned_board();
    run_one(
        dir.path(),
        r#"{"cmd":"card.move","id":"a","lane":"design"}"#,
    );
    let board = read(dir.path(), "board.md");
    let e = run_err(
        dir.path(),
        r#"{"cmd":"lane.remove","lane":"design","move_to":"design"}"#,
    );
    assert!(e.contains("cannot be the lane being removed"), "{e}");
    let e = run_err(
        dir.path(),
        r#"{"cmd":"lane.remove","lane":"design","move_to":"zz"}"#,
    );
    assert!(e.contains("unknown lane 'zz'"), "{e}");
    let e = run_err(
        dir.path(),
        r#"{"cmd":"lane.remove","lane":"development","move_to":"zz"}"#,
    );
    assert!(e.contains("unknown lane 'zz'"), "{e}");
    assert_eq!(read(dir.path(), "board.md"), board);
}

// ---- cards and lanes ----

#[test]
fn card_add_with_lane_writes_it_after_column() {
    let dir = laned_board();
    let id = run_one(
        dir.path(),
        r#"{"cmd":"card.add","title":"New","column":"doing","lane":"Design"}"#,
    );
    let text = read(dir.path(), &format!("cards/{id}.md"));
    assert!(
        text.starts_with("---\ntitle: New\ncolumn: doing\nlane: design\norder: "),
        "{text}"
    );
    let id = run_one(
        dir.path(),
        r#"{"cmd":"card.add","title":"Plain","lane":""}"#,
    );
    assert!(!read(dir.path(), &format!("cards/{id}.md")).contains("lane"));
}

#[test]
fn card_add_with_unknown_lane_is_refused() {
    let dir = laned_board();
    let e = run_err(dir.path(), r#"{"cmd":"card.add","title":"N","lane":"zz"}"#);
    assert_eq!(
        e,
        "command 1: unknown lane 'zz'; valid lanes: design (Design), development (Development)"
    );
    assert!(!common::exists(dir.path(), "cards/n.md"));
}

#[test]
fn card_move_with_only_lane_keeps_column_and_order_and_changes_one_line() {
    let dir = laned_board();
    let old = read(dir.path(), "cards/b.md");
    // "dev" is neither an id nor a name here: refused, nothing written
    run_err(dir.path(), r#"{"cmd":"card.move","id":"b","lane":"dev"}"#);
    assert_eq!(read(dir.path(), "cards/b.md"), old);
    run_one(
        dir.path(),
        r#"{"cmd":"card.move","id":"b","lane":"design"}"#,
    );
    let new = read(dir.path(), "cards/b.md");
    assert_eq!(
        new,
        old.replace("column: todo\n", "column: todo\nlane: design\n")
    );
    // change it, then clear it: the line is replaced in place, then removed
    run_one(
        dir.path(),
        r#"{"cmd":"card.move","id":"b","lane":"development"}"#,
    );
    assert_eq!(
        read(dir.path(), "cards/b.md"),
        new.replace("design", "development")
    );
    run_one(dir.path(), r#"{"cmd":"card.move","id":"b","lane":""}"#);
    assert_eq!(read(dir.path(), "cards/b.md"), old);
}

#[test]
fn card_move_with_column_and_lane_does_both_and_absent_lane_stays() {
    let dir = laned_board();
    run_one(
        dir.path(),
        r#"{"cmd":"card.move","id":"a","lane":"design"}"#,
    );
    run_one(
        dir.path(),
        r#"{"cmd":"card.move","id":"a","column":"done"}"#,
    );
    let a = read(dir.path(), "cards/a.md");
    assert!(a.contains("column: done\nlane: design\n"), "{a}");
    run_one(
        dir.path(),
        r#"{"cmd":"card.move","id":"a","column":"doing","lane":"development","top":true}"#,
    );
    let a = read(dir.path(), "cards/a.md");
    assert!(a.contains("column: doing\nlane: development\n"), "{a}");
}

#[test]
fn card_move_lane_refusals() {
    let dir = laned_board();
    let e = run_err(dir.path(), r#"{"cmd":"card.move","id":"a","lane":"zz"}"#);
    assert!(
        e.starts_with("command 1: unknown lane 'zz'; valid lanes: design"),
        "{e}"
    );
    let e = run_err(dir.path(), r#"{"cmd":"card.move","id":"a"}"#);
    assert!(e.contains("`lane`"), "{e}");
    run_one(dir.path(), r#"{"cmd":"card.archive","id":"a"}"#);
    let e = run_err(
        dir.path(),
        r#"{"cmd":"card.move","id":"a","lane":"design"}"#,
    );
    assert!(e.contains("archived"), "{e}");
}

#[test]
fn execute_never_rewrites_other_cards_for_lane_commands() {
    let mut b = fs::load(laned_board().path()).unwrap().0.unwrap();
    let snapshot = b.clone();
    execute(
        &mut b,
        &cmd(r#"{"cmd":"card.move","id":"a","lane":"design"}"#),
    )
    .unwrap();
    for (id, card) in &b.cards {
        if id != "a" {
            assert_eq!(card, &snapshot.cards[id]);
        }
    }
}

// ---- write ordering ----

fn applied(dir: &Path, cmds: &[&str]) -> Vec<String> {
    let before = fs::load(dir).unwrap().0.unwrap();
    let mut after = before.clone();
    for c in cmds {
        execute(&mut after, &cmd(c)).unwrap();
    }
    let mut writes = Vec::new();
    fs::apply_with_hook(dir, &before, &after, &mut |_, path| {
        writes.push(path.to_string());
        Ok(())
    })
    .unwrap();
    writes
}

#[test]
fn board_md_is_written_first_when_lanes_are_added_and_last_when_removed() {
    let dir = temp_board();
    let paths = applied(
        dir.path(),
        &[
            r#"{"cmd":"lane.add","name":"Design"}"#,
            r#"{"cmd":"card.move","id":"a","lane":"design"}"#,
        ],
    );
    assert_eq!(paths, ["board.md", "cards/a.md"]);
    let paths = applied(
        dir.path(),
        &[r#"{"cmd":"lane.remove","lane":"design","move_to":""}"#],
    );
    assert_eq!(paths, ["cards/a.md", "board.md"]);
}

#[test]
fn board_md_is_split_when_a_batch_adds_and_removes_lanes() {
    let dir = laned_board();
    let paths = applied(
        dir.path(),
        &[
            r#"{"cmd":"card.move","id":"a","lane":"design"}"#,
            r#"{"cmd":"lane.add","name":"Ops"}"#,
            r#"{"cmd":"lane.remove","lane":"design","move_to":"ops"}"#,
        ],
    );
    assert_eq!(paths, ["board.md", "cards/a.md", "board.md"]);
    let (_, diags) = fs::load(dir.path()).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
}

// ---- colours ----

#[test]
fn view_resolves_lane_colors_by_position_unless_valid_own() {
    let b = parse(
        "lanes:\n  - id: a\n    name: A\n  - id: b\n    name: B\n    color: red\n  - id: c\n    name: C\n    color: pink\n  - id: d\n    name: D\n",
        &[],
    );
    let colors: Vec<_> = view(&b).lanes.into_iter().map(|l| l.color).collect();
    assert_eq!(colors, ["blue", "red", "amber", "green"]);
}

#[test]
fn positional_colors_wrap_after_seven() {
    let mut tail = String::from("lanes:\n");
    for i in 0..9 {
        tail.push_str(&format!("  - id: l{i}\n    name: L{i}\n"));
    }
    let colors: Vec<_> = view(&parse(&tail, &[]))
        .lanes
        .into_iter()
        .map(|l| l.color)
        .collect();
    assert_eq!(colors[7], "blue");
    assert_eq!(colors[8], "violet");
}

#[test]
fn unknown_lane_color_is_w005_at_its_line() {
    let diags = check(&parse(
        "lanes:\n  - id: a\n    name: A\n    color: pink\n",
        &[],
    ));
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].code, Code::W005);
    assert_eq!(diags[0].severity, Severity::Warning);
    assert_eq!(diags[0].line, Some(10));
    let ok = check(&parse(
        "lanes:\n  - id: a\n    name: A\n    color: teal\n",
        &[],
    ));
    assert!(ok.is_empty(), "{ok:?}");
}

#[test]
fn lane_add_with_color_and_lane_color_touch_only_the_color_line() {
    let dir = temp_board();
    run_one(
        dir.path(),
        r#"{"cmd":"lane.add","name":"Design","color":"green"}"#,
    );
    run_one(dir.path(), r#"{"cmd":"lane.add","name":"Dev"}"#);
    let board = read(dir.path(), "board.md");
    assert!(
        board.contains(
            "  - id: design\n    name: Design\n    color: green\n  - id: dev\n    name: Dev\n---"
        ),
        "{board}"
    );
    run_one(
        dir.path(),
        r#"{"cmd":"lane.color","lane":"dev","color":"amber"}"#,
    );
    let with = read(dir.path(), "board.md");
    assert_eq!(
        with,
        board.replace("    name: Dev\n", "    name: Dev\n    color: amber\n")
    );
    run_one(
        dir.path(),
        r#"{"cmd":"lane.color","lane":"Dev","color":"slate"}"#,
    );
    assert_eq!(read(dir.path(), "board.md"), with.replace("amber", "slate"));
    run_one(
        dir.path(),
        r#"{"cmd":"lane.color","lane":"dev","color":""}"#,
    );
    assert_eq!(read(dir.path(), "board.md"), board);
    // removing a colour that is not there is fine
    run_one(
        dir.path(),
        r#"{"cmd":"lane.color","lane":"dev","color":""}"#,
    );
}

#[test]
fn lane_color_refusals() {
    let dir = laned_board();
    let e = run_err(
        dir.path(),
        r#"{"cmd":"lane.color","lane":"design","color":"pink"}"#,
    );
    assert!(
        e.contains("'pink' is not a lane color; use blue, violet"),
        "{e}"
    );
    let e = run_err(
        dir.path(),
        r#"{"cmd":"lane.add","name":"X","color":"pink"}"#,
    );
    assert!(e.contains("not a lane color"), "{e}");
    let e = run_err(
        dir.path(),
        r#"{"cmd":"lane.color","lane":"zz","color":"red"}"#,
    );
    assert!(e.contains("unknown lane 'zz'"), "{e}");
}

#[test]
fn color_survives_rename_and_move() {
    let dir = laned_board();
    run_one(
        dir.path(),
        r#"{"cmd":"lane.color","lane":"design","color":"red"}"#,
    );
    run_one(
        dir.path(),
        r#"{"cmd":"lane.rename","lane":"design","name":"UX"}"#,
    );
    run_one(dir.path(), r#"{"cmd":"lane.move","lane":"design"}"#);
    let (b, diags) = fs::load(dir.path()).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
    let lanes = view(&b.unwrap()).lanes;
    assert_eq!(
        (lanes[1].id.as_str(), lanes[1].color.as_str()),
        ("design", "red")
    );
}
