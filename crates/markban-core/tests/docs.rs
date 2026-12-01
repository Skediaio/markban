#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! Board docs (spec section 10): model, loading, links, check, commands, view and search.

mod common;

use common::cmd;
use markban_core::board::Board;
use markban_core::command::{CommandError, execute};
use markban_core::diagnostic::{Code, Severity};
use markban_core::fs::{ApplyError, RunError, load, run};
use markban_core::links::{RefKind, extract_raw, heading_at, resolve};
use markban_core::view::{self, doc, view as board_view};
use tempfile::TempDir;

const BOARD: &str = "---\nmarkban: 0.1\ntitle: B\ncolumns:\n  - id: todo\n    name: To do\n  - id: done\n    name: Done\nlanes:\n  - id: dev\n    name: Dev\n    color: red\n---\n\nStart with [rules](docs/rules.md) and [glossary](docs/glossary.md).\n[again](docs/rules.md) [x](docs/nope.md)\n";

fn parts(files: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
    files
        .iter()
        .map(|(n, c)| ((*n).to_string(), c.as_bytes().to_vec()))
        .collect()
}

fn board(cards: &[(&str, &str)], docs: &[(&str, &str)]) -> Board {
    Board::parse_with_docs(BOARD.as_bytes(), parts(cards), vec![], parts(docs), vec![])
        .0
        .unwrap()
}

const CARD_A: &str = "---\ntitle: Refund card\ncolumn: todo\nlane: dev\norder: 1000\n---\n\nSee [rules](../docs/rules.md#refunds).\n";
const CARD_B: &str = "---\ntitle: Done card\ncolumn: done\narchived: true\n---\n";
const RULES: &str = "---\ntitle: Business rules\norder: 1000\n---\n\n# Business rules\n\nFirst line of rules.\n\n## Refunds\n\nSee [a](../cards/a.md), [again](../cards/a.md) and [b](../cards/b.md), [glossary](glossary.md#terms),\n[missing](../cards/zzz.md).\n";
const GLOSSARY: &str =
    "---\ntitle: Glossary\norder: 2000\n---\n\n## Terms\n\nBack to [rules](rules.md).\n";

fn sample() -> Board {
    board(
        &[("a.md", CARD_A), ("b.md", CARD_B)],
        &[("rules.md", RULES), ("glossary.md", GLOSSARY)],
    )
}

fn codes(board: &Board) -> Vec<(Code, String, Option<u32>)> {
    markban_core::check(board)
        .into_iter()
        .map(|d| (d.code, d.file, d.line))
        .collect()
}

// ---- model ----

#[test]
fn round_trips_byte_for_byte_with_docs() {
    let crlf = "---\r\ntitle: Win\r\n---\r\n\r\nbody [x](../cards/a.md)\r\n";
    let b = board(
        &[("a.md", CARD_A)],
        &[("rules.md", RULES), ("win.md", crlf)],
    );
    let files = b.files();
    let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        paths,
        ["board.md", "cards/a.md", "docs/rules.md", "docs/win.md"]
    );
    assert_eq!(files[3].1, crlf.as_bytes());
    assert_eq!(files[2].1, RULES.as_bytes());
}

#[test]
fn docs_without_frontmatter_round_trip() {
    let b = board(&[], &[("bare.md", "just text\n")]);
    assert_eq!(
        b.files()[1],
        ("docs/bare.md".to_string(), b"just text\n".to_vec())
    );
}

#[test]
fn a_board_without_docs_has_no_docs() {
    let b = Board::parse(BOARD.as_bytes(), vec![], vec![]).0.unwrap();
    assert!(b.docs.is_empty() && b.docs_ignored.is_empty() && b.docs_taken.is_empty());
}

// ---- loading ----

fn write_board(dir: &std::path::Path) {
    std::fs::write(dir.join("board.md"), BOARD).unwrap();
    std::fs::create_dir_all(dir.join("cards")).unwrap();
    std::fs::write(dir.join("cards/a.md"), CARD_A).unwrap();
}

#[test]
fn load_without_docs_dir_is_fine() {
    let dir = TempDir::new().unwrap();
    write_board(dir.path());
    let (b, diags) = load(dir.path()).unwrap();
    let b = b.unwrap();
    assert!(b.docs.is_empty());
    assert!(diags.iter().all(|d| d.code != Code::W008));
}

#[test]
fn load_reads_docs_and_reports_bad_entries() {
    let dir = TempDir::new().unwrap();
    write_board(dir.path());
    let docs = dir.path().join("docs");
    std::fs::create_dir_all(docs.join("sub")).unwrap();
    std::fs::write(docs.join("rules.md"), RULES).unwrap();
    std::fs::write(docs.join("notes.txt"), "x").unwrap();
    std::fs::write(docs.join("bad.md"), [0xff, 0xfe, b'\n']).unwrap();
    std::fs::write(docs.join("real.md"), "---\ntitle: Real\n---\n").unwrap();
    std::os::unix::fs::symlink(docs.join("real.md"), docs.join("link.md")).unwrap();
    let (b, diags) = load(dir.path()).unwrap();
    let b = b.unwrap();
    assert_eq!(
        b.docs.keys().map(String::as_str).collect::<Vec<_>>(),
        ["real", "rules"]
    );
    let w008: Vec<&str> = diags
        .iter()
        .filter(|d| d.code == Code::W008)
        .map(|d| d.file.as_str())
        .collect();
    for file in ["docs/sub", "docs/notes.txt", "docs/bad.md", "docs/link.md"] {
        assert!(w008.contains(&file), "{file} in {w008:?}");
    }
    // A doc never makes a board invalid.
    assert!(
        !diags.iter().any(|d| d.severity == Severity::Error),
        "{diags:?}"
    );
    // Names that exist on disk stay taken.
    assert!(b.doc_id_taken("bad") && b.doc_id_taken("link"));
}

#[test]
fn a_symlinked_docs_dir_is_not_read_and_not_written() {
    let dir = TempDir::new().unwrap();
    write_board(dir.path());
    let elsewhere = TempDir::new().unwrap();
    std::fs::write(elsewhere.path().join("x.md"), "---\ntitle: X\n---\n").unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), dir.path().join("docs")).unwrap();
    let (b, diags) = load(dir.path()).unwrap();
    assert!(b.unwrap().docs.is_empty());
    assert!(
        diags
            .iter()
            .any(|d| d.code == Code::W008 && d.file == "docs")
    );
    let err = run(dir.path(), &[cmd(r#"{"cmd":"doc.add","title":"New"}"#)]).unwrap_err();
    assert!(
        matches!(err, RunError::Apply(ApplyError::Io { .. })),
        "{err:?}"
    );
    assert!(!elsewhere.path().join("new.md").exists());
}

#[test]
fn the_first_doc_creates_docs_dir_and_the_file_is_exact() {
    let dir = TempDir::new().unwrap();
    write_board(dir.path());
    run(
        dir.path(),
        &[cmd(
            r#"{"cmd":"doc.add","title":"Business rules","body":"Hello"}"#,
        )],
    )
    .unwrap();
    assert_eq!(
        common::read(dir.path(), "docs/business-rules.md"),
        "---\ntitle: Business rules\norder: 1000\n---\n\nHello\n"
    );
    // Only the doc was written.
    assert_eq!(common::read(dir.path(), "board.md"), BOARD);
}

#[test]
fn doc_edit_is_compare_and_swap_on_disk() {
    let dir = TempDir::new().unwrap();
    write_board(dir.path());
    std::fs::create_dir_all(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs/rules.md"), RULES).unwrap();
    let mut hook = |attempt: usize| {
        let text = format!("---\ntitle: Raced {attempt}\n---\n");
        std::fs::write(dir.path().join("docs/rules.md"), text).unwrap();
    };
    let err = markban_core::fs::run_with_hook(
        dir.path(),
        &[cmd(r#"{"cmd":"doc.edit","id":"rules","title":"Mine"}"#)],
        &mut hook,
    )
    .unwrap_err();
    assert!(matches!(err, RunError::Contended { .. }), "{err:?}");
    assert!(common::read(dir.path(), "docs/rules.md").contains("Raced"));
}

#[test]
fn doc_namespace_is_separate_from_cards_on_disk() {
    let dir = TempDir::new().unwrap();
    write_board(dir.path());
    // A card `a` exists; a doc `a` must still be creatable.
    run(dir.path(), &[cmd(r#"{"cmd":"doc.add","title":"A"}"#)]).unwrap();
    assert!(common::exists(dir.path(), "docs/a.md"));
}

// ---- links ----

fn targets(text: &str) -> Vec<(String, Option<String>, u32)> {
    extract_raw(text)
        .into_iter()
        .map(|l| (l.target, l.fragment, l.line))
        .collect()
}

#[test]
fn extracts_inline_links_with_fragment_line_and_heading() {
    let text =
        "# Title\n\nsee [a](../cards/a.md#sec) and [b](b.md \"title\")\n## Sub ##\n[c](<c d.md>)\n";
    let links = extract_raw(text);
    assert_eq!(links.len(), 3);
    assert_eq!(links[0].target, "../cards/a.md");
    assert_eq!(links[0].fragment.as_deref(), Some("sec"));
    assert_eq!(
        (links[0].line, links[0].heading.as_deref()),
        (3, Some("Title"))
    );
    assert_eq!(links[1].target, "b.md");
    assert_eq!(links[2].target, "c d.md");
    assert_eq!(
        (links[2].line, links[2].heading.as_deref()),
        (5, Some("Sub"))
    );
}

#[test]
fn skips_fenced_code_and_inline_code() {
    let text = "```\n[a](a.md)\n```\n~~~~\n[b](b.md)\n~~~\n[still in](c.md)\n~~~~\n`[d](d.md)` ``[e](e.md)`` [f](f.md)\n    \n````\n[g](g.md)\n```\n[h](h.md)\n````\n[i](i.md)\n";
    let found: Vec<String> = targets(text).into_iter().map(|t| t.0).collect();
    assert_eq!(found, ["f.md", "i.md"]);
}

#[test]
fn unclosed_fence_hides_the_rest_and_headings_in_code_do_not_count() {
    assert!(targets("```\n[a](a.md)\n").is_empty());
    let text = "# Real\n```\n# Fake\n```\n[a](a.md)\n";
    assert_eq!(extract_raw(text)[0].heading.as_deref(), Some("Real"));
}

#[test]
fn images_escapes_and_malformed_links_are_not_links() {
    assert!(targets("![img](a.md)").is_empty());
    assert!(targets("\\[a](a.md)").is_empty());
    assert!(targets("[a] (a.md)").is_empty());
    assert!(targets("[a](a.md").is_empty());
    assert!(targets("[unclosed(a.md)").is_empty());
    assert_eq!(targets("[a](a(1).md)")[0].0, "a(1).md");
    assert_eq!(targets("[a [b]](a.md)")[0].0, "a.md");
}

#[test]
fn heading_rules() {
    assert_eq!(heading_at("#x\n####### seven\nplain\n", 3), None);
    assert_eq!(heading_at("# C#\ntext\n", 2).as_deref(), Some("C#"));
    assert_eq!(heading_at("###### Six\ntext\n", 2).as_deref(), Some("Six"));
    assert_eq!(heading_at("text\n# H\n", 1), None);
    assert_eq!(heading_at("# H\ntext\n", 1).as_deref(), Some("H"));
}

#[test]
fn resolves_relative_to_the_file_directory() {
    let card = |id: &str| Some((RefKind::Card, id.to_string()));
    let docp = |id: &str| Some((RefKind::Doc, id.to_string()));
    assert_eq!(resolve("docs", "../cards/a.md"), card("a"));
    assert_eq!(resolve("docs", "b.md"), docp("b"));
    assert_eq!(resolve("docs", "./b.md"), docp("b"));
    assert_eq!(resolve("docs", "../docs/b.md"), docp("b"));
    assert_eq!(resolve("cards", "../docs/b.md"), docp("b"));
    assert_eq!(resolve("cards", "x.md"), card("x"));
    assert_eq!(resolve("", "docs/b.md"), docp("b"));
    assert_eq!(resolve("", "./cards//a.md"), card("a"));
    assert_eq!(resolve("", "docs/../cards/a.md"), card("a"));
}

#[test]
fn ignores_everything_else() {
    for (dir, target) in [
        ("docs", "https://x.y/cards/a.md"),
        ("docs", "mailto:a@b.c"),
        ("docs", "/cards/a.md"),
        ("docs", "../../cards/a.md"),
        ("", "../cards/a.md"),
        ("docs", "../a.md"),
        ("docs", "../cards/a.txt"),
        ("docs", "../cards/.md"),
        ("docs", "../cards/sub/a.md"),
        ("docs", "../cards"),
        ("", "board.md"),
        ("docs", ""),
        ("docs", ".."),
        ("docs", "c:/x"),
    ] {
        assert_eq!(resolve(dir, target), None, "{dir} {target}");
    }
    // Only a scheme if it is one: a colon after a slash is a path.
    assert!(resolve("docs", "./a:b.md").is_some());
}

// ---- check ----

#[test]
fn w007_for_links_to_missing_cards_and_docs_with_file_and_line() {
    let b = sample();
    let w007: Vec<_> = codes(&b)
        .into_iter()
        .filter(|d| d.0 == Code::W007)
        .collect();
    assert_eq!(
        w007,
        [
            (Code::W007, "board.md".to_string(), Some(16)),
            (Code::W007, "docs/rules.md".to_string(), Some(13)),
        ]
    );
}

#[test]
fn archived_cards_exist_for_links() {
    let b = sample();
    let diags = markban_core::check(&b);
    assert!(
        !diags
            .iter()
            .any(|d| d.code == Code::W007 && d.message.contains("'b'"))
    );
}

#[test]
fn w007_message_is_one_actionable_line() {
    let b = sample();
    let d = markban_core::check(&b)
        .into_iter()
        .find(|d| d.code == Code::W007 && d.file == "docs/rules.md")
        .unwrap();
    assert!(d.message.contains("missing card 'zzz'") && d.message.contains("cards/zzz.md"));
    assert!(!d.message.contains('\n'));
    assert_eq!(d.severity, Severity::Warning);
}

#[test]
fn w008_for_docs_without_title_or_frontmatter_or_valid_id() {
    let b = Board::parse_with_docs(
        BOARD.as_bytes(),
        vec![],
        vec![],
        parts(&[
            ("bare.md", "no frontmatter\n"),
            ("untitled.md", "---\norder: 1\n---\n"),
            ("Bad_Name.md", "---\ntitle: T\n---\n"),
            ("ok.md", "---\ntitle: Fine\n---\n"),
        ]),
        vec!["dir".to_string()],
    )
    .0
    .unwrap();
    let w008: Vec<String> = markban_core::check(&b)
        .into_iter()
        .filter(|d| d.code == Code::W008)
        .map(|d| d.file)
        .collect();
    assert_eq!(
        w008,
        [
            "docs/Bad_Name.md",
            "docs/bare.md",
            "docs/dir",
            "docs/untitled.md"
        ]
    );
    assert!(
        markban_core::check(&b)
            .iter()
            .all(|d| d.severity == Severity::Warning || d.file == "board.md")
    );
}

#[test]
fn an_invalid_doc_order_is_not_diagnosed_and_counts_as_missing() {
    let b = board(
        &[],
        &[
            ("a.md", "---\ntitle: A\norder: nope\n---\n"),
            ("b.md", "---\ntitle: B\norder: 5\n---\n"),
        ],
    );
    assert!(!codes(&b).iter().any(|d| d.1 == "docs/a.md"));
    let ids: Vec<String> = board_view(&b).docs.into_iter().map(|d| d.id).collect();
    assert_eq!(ids, ["b", "a"]);
}

// ---- commands ----

fn run_cmds(board: &mut Board, jsons: &[&str]) -> Vec<String> {
    jsons
        .iter()
        .map(|j| execute(board, &cmd(j)).unwrap().id)
        .collect()
}

fn doc_ids(board: &Board) -> Vec<String> {
    board_view(board).docs.into_iter().map(|d| d.id).collect()
}

fn refused(board: &mut Board, json: &str) -> String {
    let before = board.clone();
    let err = execute(board, &cmd(json)).unwrap_err().to_string();
    assert_eq!(*board, before, "board changed by a refused command");
    assert!(!err.contains('\n'), "{err}");
    err
}

#[test]
fn doc_add_makes_a_slug_id_and_suffixes_collisions() {
    let mut b = sample();
    let ids = run_cmds(
        &mut b,
        &[
            r#"{"cmd":"doc.add","title":"Working agreements"}"#,
            r#"{"cmd":"doc.add","title":"Working agreements"}"#,
            r#"{"cmd":"doc.add","title":"Working agreements"}"#,
            r#"{"cmd":"doc.add","title":"???"}"#,
            r#"{"cmd":"doc.add","title":"Chosen","id":"mine"}"#,
        ],
    );
    assert_eq!(
        ids,
        [
            "working-agreements",
            "working-agreements-2",
            "working-agreements-3",
            "doc",
            "mine"
        ]
    );
    assert!(
        refused(&mut b, r#"{"cmd":"doc.add","title":"X","id":"mine"}"#).contains("already exists")
    );
    assert!(
        refused(&mut b, r#"{"cmd":"doc.add","title":"X","id":"Bad Id"}"#)
            .contains("not a valid id")
    );
    assert!(refused(&mut b, r#"{"cmd":"doc.add","title":""}"#).contains("title"));
    assert!(refused(&mut b, r#"{"cmd":"doc.add","title":"a\nb"}"#).contains("one line"));
}

#[test]
fn doc_add_collision_is_case_insensitive_with_unreadable_files() {
    let b = Board::parse_with_docs(
        BOARD.as_bytes(),
        vec![],
        vec![],
        vec![("scope.md".to_string(), vec![0xff])],
        vec![],
    )
    .0
    .unwrap();
    let mut b = b;
    assert_eq!(
        run_cmds(&mut b, &[r#"{"cmd":"doc.add","title":"Scope"}"#]),
        ["scope-2"]
    );
}

#[test]
fn doc_add_positions() {
    let mut b = sample();
    run_cmds(
        &mut b,
        &[
            r#"{"cmd":"doc.add","title":"End one"}"#,
            r#"{"cmd":"doc.add","title":"Top one","top":true}"#,
            r#"{"cmd":"doc.add","title":"After rules","after":"rules"}"#,
            r#"{"cmd":"doc.add","title":"Before glossary","before":"glossary"}"#,
            r#"{"cmd":"doc.add","title":"Last","after":"end-one"}"#,
        ],
    );
    assert_eq!(
        doc_ids(&b),
        [
            "top-one",
            "rules",
            "after-rules",
            "before-glossary",
            "glossary",
            "end-one",
            "last"
        ]
    );
    assert!(
        refused(
            &mut b,
            r#"{"cmd":"doc.add","title":"X","top":true,"after":"rules"}"#
        )
        .contains("only one")
    );
    assert!(
        refused(&mut b, r#"{"cmd":"doc.add","title":"X","before":"nope"}"#)
            .contains("no doc 'nope'")
    );
    // Cards are not anchors in the docs namespace.
    assert!(
        refused(&mut b, r#"{"cmd":"doc.add","title":"X","before":"a"}"#).contains("no doc 'a'")
    );
}

#[test]
fn doc_add_end_after_unordered_docs_has_no_order() {
    let mut b = board(&[], &[("u.md", "---\ntitle: U\n---\n")]);
    run_cmds(&mut b, &[r#"{"cmd":"doc.add","title":"New"}"#]);
    assert!(b.docs["new"].get("order").is_none());
    assert_eq!(doc_ids(&b), ["new", "u"]);
}

#[test]
fn doc_add_body_is_written_after_frontmatter() {
    let mut b = sample();
    run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.add","title":"T","body":"line1\nline2\n\n"}"#],
    );
    let text = String::from_utf8(b.docs["t"].to_bytes()).unwrap();
    assert!(text.starts_with("---\ntitle: T\norder: 3"), "{text}");
    assert!(text.ends_with("\n---\n\nline1\nline2\n"), "{text}");
}

#[test]
fn doc_edit_changes_title_body_append_and_keeps_the_rest() {
    let mut b = sample();
    run_cmds(
        &mut b,
        &[
            r#"{"cmd":"doc.edit","id":"glossary","title":"Terms: all"}"#,
            r#"{"cmd":"doc.edit","id":"glossary","append":"Extra line"}"#,
        ],
    );
    let text = String::from_utf8(b.docs["glossary"].to_bytes()).unwrap();
    assert!(
        text.starts_with("---\ntitle: \"Terms: all\"\norder: 2000\n---\n"),
        "{text}"
    );
    assert!(
        text.ends_with("Back to [rules](rules.md).\nExtra line\n"),
        "{text}"
    );
    run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.edit","id":"glossary","body":"Replaced"}"#],
    );
    assert_eq!(
        String::from_utf8(b.docs["glossary"].to_bytes()).unwrap(),
        "---\ntitle: \"Terms: all\"\norder: 2000\n---\n\nReplaced\n"
    );
    assert!(refused(&mut b, r#"{"cmd":"doc.edit","id":"glossary"}"#).contains("nothing to change"));
    assert!(
        refused(&mut b, r#"{"cmd":"doc.edit","id":"nope","title":"x"}"#).contains("no doc 'nope'")
    );
}

#[test]
fn doc_edit_if_unchanged() {
    let mut b = sample();
    let sha = doc(&b, "rules").unwrap().sha256;
    assert!(
        refused(
            &mut b,
            r#"{"cmd":"doc.edit","id":"rules","title":"x","if_unchanged":"zz"}"#
        )
        .contains("64 hex")
    );
    run_cmds(
        &mut b,
        &[&format!(
            r#"{{"cmd":"doc.edit","id":"rules","title":"New","if_unchanged":"{sha}"}}"#
        )],
    );
    let err = execute(
        &mut b,
        &cmd(&format!(
            r#"{{"cmd":"doc.edit","id":"rules","title":"Again","if_unchanged":"{sha}"}}"#
        )),
    )
    .unwrap_err();
    assert!(matches!(err, CommandError::DocChanged { .. }), "{err:?}");
    assert_eq!(b.docs["rules"].get("title").unwrap().unwrap(), "New");
}

#[test]
fn doc_changed_is_contention_exit_code() {
    let dir = TempDir::new().unwrap();
    write_board(dir.path());
    std::fs::create_dir_all(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs/rules.md"), RULES).unwrap();
    let wrong = "0".repeat(64);
    let err = run(
        dir.path(),
        &[cmd(&format!(
            r#"{{"cmd":"doc.edit","id":"rules","title":"x","if_unchanged":"{wrong}"}}"#
        ))],
    )
    .unwrap_err();
    assert_eq!(err.exit_code(), markban_core::fs::EXIT_CONTENDED);
}

#[test]
fn doc_edit_and_move_refuse_a_doc_without_frontmatter() {
    let mut b = board(
        &[],
        &[("bare.md", "text\n"), ("ok.md", "---\ntitle: Ok\n---\n")],
    );
    assert!(
        refused(&mut b, r#"{"cmd":"doc.edit","id":"bare","title":"x"}"#)
            .contains("no valid frontmatter")
    );
    assert!(
        refused(&mut b, r#"{"cmd":"doc.move","id":"bare","top":true}"#)
            .contains("no valid frontmatter")
    );
}

#[test]
fn doc_move_positions_and_errors() {
    let mut b = sample();
    run_cmds(&mut b, &[r#"{"cmd":"doc.add","title":"Third"}"#]);
    assert_eq!(doc_ids(&b), ["rules", "glossary", "third"]);
    run_cmds(&mut b, &[r#"{"cmd":"doc.move","id":"third","top":true}"#]);
    assert_eq!(doc_ids(&b), ["third", "rules", "glossary"]);
    run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.move","id":"third","after":"glossary"}"#],
    );
    assert_eq!(doc_ids(&b), ["rules", "glossary", "third"]);
    run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.move","id":"third","before":"glossary"}"#],
    );
    assert_eq!(doc_ids(&b), ["rules", "third", "glossary"]);
    let before = b.docs["rules"].clone();
    run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.move","id":"glossary","before":"rules"}"#],
    );
    assert_eq!(doc_ids(&b), ["glossary", "rules", "third"]);
    assert_eq!(b.docs["rules"], before, "other docs are never touched");
    assert!(refused(&mut b, r#"{"cmd":"doc.move","id":"rules"}"#).contains("nothing to do"));
    assert!(
        refused(
            &mut b,
            r#"{"cmd":"doc.move","id":"rules","before":"rules"}"#
        )
        .contains("itself")
    );
    assert!(
        refused(
            &mut b,
            r#"{"cmd":"doc.move","id":"rules","top":true,"before":"third"}"#
        )
        .contains("only one")
    );
    assert!(
        refused(&mut b, r#"{"cmd":"doc.move","id":"nope","top":true}"#).contains("no doc 'nope'")
    );
}

#[test]
fn doc_move_to_an_unordered_anchor_is_refused() {
    let mut b = board(
        &[],
        &[
            ("a.md", "---\ntitle: A\norder: 1\n---\n"),
            ("u.md", "---\ntitle: U\n---\n"),
        ],
    );
    let err = refused(&mut b, r#"{"cmd":"doc.move","id":"a","after":"u"}"#);
    assert!(err.contains("no valid `order`"), "{err}");
}

#[test]
fn doc_remove_deletes_the_doc_and_links_to_it_warn() {
    let mut b = sample();
    assert_eq!(
        run_cmds(&mut b, &[r#"{"cmd":"doc.remove","id":"glossary"}"#]),
        ["glossary"]
    );
    assert!(!b.docs.contains_key("glossary"));
    assert!(markban_core::check(&b).iter().any(|d| d.code == Code::W007
        && d.file == "board.md"
        && d.message.contains("doc 'glossary'")));
    assert!(
        refused(&mut b, r#"{"cmd":"doc.remove","id":"glossary"}"#).contains("no doc 'glossary'")
    );
}

// ---- view ----

#[test]
fn docs_are_sorted_by_order_then_id_then_unordered_by_id() {
    let b = board(
        &[],
        &[
            ("z-unordered.md", "---\ntitle: Z\n---\n"),
            ("a-unordered.md", "---\ntitle: A\n---\n"),
            ("late.md", "---\ntitle: Late\norder: 20\n---\n"),
            ("tie-b.md", "---\ntitle: Tie B\norder: 10\n---\n"),
            ("tie-a.md", "---\ntitle: Tie A\norder: 10.0\n---\n"),
            ("neg.md", "---\ntitle: Neg\norder: -5\n---\n"),
        ],
    );
    assert_eq!(
        doc_ids(&b),
        [
            "neg",
            "tie-a",
            "tie-b",
            "late",
            "a-unordered",
            "z-unordered"
        ]
    );
}

#[test]
fn doc_summary_has_title_fallback_and_excerpt() {
    let long = format!("---\ntitle: Long\n---\n\n{}\n", "é".repeat(300));
    let b = board(
        &[],
        &[
            (
                "plain.md",
                "---\ntitle: Plain\n---\n\n# Heading\n\n   First **real** line  \nsecond\n",
            ),
            ("untitled.md", "---\norder: 1\n---\n"),
            ("headings-only.md", "---\ntitle: H\n---\n# a\n## b\n"),
            ("long.md", &long),
        ],
    );
    let v = board_view(&b);
    let by = |id: &str| v.docs.iter().find(|d| d.id == id).unwrap();
    assert_eq!(by("plain").excerpt, "First real line");
    assert_eq!(by("untitled").title, "untitled");
    assert_eq!(by("untitled").excerpt, "");
    assert_eq!(by("headings-only").excerpt, "");
    let e = &by("long").excerpt;
    assert_eq!(e.chars().count(), view::EXCERPT_MAX);
    assert!(e.ends_with('…'));
}

#[test]
fn doc_excerpt_is_plain_text_cut_after_stripping() {
    let body = |t: &str| format!("---\ntitle: T\n---\n\n{t}\n");
    let long = body(&format!("[{}](../cards/a.md) tail", "é".repeat(200)));
    let b = board(
        &[],
        &[
            (
                "a.md",
                &body(
                    "See [Research](../cards/0004-research.md), `code`, *it* _em_ snake_case ![img](x.png)end.",
                ),
            ),
            ("b.md", &long),
        ],
    );
    let v = board_view(&b);
    let by = |id: &str| v.docs.iter().find(|d| d.id == id).unwrap();
    assert_eq!(by("a").excerpt, "See Research, code, it em snake_case end.");
    let e = &by("b").excerpt;
    assert_eq!(e.chars().count(), view::EXCERPT_MAX);
    assert!(e.starts_with("éé") && !e.contains(']'));
}

#[test]
fn doc_excerpt_drops_a_leading_list_or_quote_marker() {
    let body = |t: &str| format!("---\ntitle: T\n---\n\n{t}\n");
    let b = board(
        &[],
        &[
            ("a.md", &body("- **Design:** the file")),
            ("b.md", &body("1. First step")),
            ("c.md", &body("> Quoted")),
            ("d.md", &body("2026-12-01 is a date")),
        ],
    );
    let v = board_view(&b);
    let by = |id: &str| v.docs.iter().find(|d| d.id == id).unwrap().excerpt.clone();
    assert_eq!(by("a"), "Design: the file");
    assert_eq!(by("b"), "First step");
    assert_eq!(by("c"), "Quoted");
    assert_eq!(by("d"), "2026-12-01 is a date");
}

#[test]
fn key_docs_are_the_existing_docs_linked_from_the_board_body_in_order() {
    let b = sample();
    assert_eq!(board_view(&b).key_docs, ["rules", "glossary"]);
    let mut b = b;
    run_cmds(&mut b, &[r#"{"cmd":"doc.remove","id":"rules"}"#]);
    assert_eq!(board_view(&b).key_docs, ["glossary"]);
    let none = Board::parse(BOARD.as_bytes(), vec![], vec![]).0.unwrap();
    assert!(board_view(&none).key_docs.is_empty());
}

#[test]
fn view_json_is_unchanged_without_docs() {
    let none = Board::parse(BOARD.as_bytes(), vec![], vec![]).0.unwrap();
    let json = serde_json::to_string(&board_view(&none)).unwrap();
    assert!(
        !json.contains("\"docs\"") && !json.contains("key_docs"),
        "{json}"
    );
}

#[test]
fn doc_detail_has_body_sha_references_and_backlinks() {
    let b = sample();
    let d = doc(&b, "rules").unwrap();
    assert_eq!(
        (d.id.as_str(), d.title.as_str()),
        ("rules", "Business rules")
    );
    assert!(
        d.body.starts_with("# Business rules") && d.body.ends_with("[missing](../cards/zzz.md).")
    );
    assert_eq!(
        d.sha256,
        markban_core::sha256_hex(&b.docs["rules"].to_bytes())
    );
    assert!(doc(&b, "nope").is_none());

    // References: card a once (same fragment), archived card b, doc glossary with a fragment,
    // missing card zzz.
    let refs: Vec<(RefKind, &str, Option<&str>, bool)> = d
        .references
        .iter()
        .map(|r| {
            (
                r.target_kind,
                r.id.as_str(),
                r.fragment.as_deref(),
                r.exists,
            )
        })
        .collect();
    assert_eq!(
        refs,
        [
            (RefKind::Card, "a", None, true),
            (RefKind::Card, "b", None, true),
            (RefKind::Doc, "glossary", Some("terms"), true),
            (RefKind::Card, "zzz", None, false),
        ]
    );
    let a = &d.references[0];
    assert_eq!(a.title.as_deref(), Some("Refund card"));
    assert_eq!(a.column.as_deref(), Some("todo"));
    assert_eq!(a.column_name.as_deref(), Some("To do"));
    assert_eq!(a.lane_color.as_deref(), Some("red"));
    assert!(!a.archived);
    assert!(d.references[1].archived);
    assert_eq!(d.references[2].title.as_deref(), Some("Glossary"));
    assert!(d.references[3].title.is_none() && d.references[3].column.is_none());

    // Backlinks to rules: glossary (doc) at "Terms", card a at no heading.
    let back: Vec<(RefKind, &str, Option<&str>)> = d
        .referenced_in
        .iter()
        .map(|b| (b.source_kind, b.id.as_str(), b.heading.as_deref()))
        .collect();
    assert_eq!(
        back,
        [
            (RefKind::Doc, "glossary", Some("Terms")),
            (RefKind::Card, "a", None)
        ]
    );
}

#[test]
fn card_detail_lists_referenced_in_docs_first_then_cards_deduped_per_heading() {
    let b = sample();
    let a = view::card(&b, "a").unwrap();
    // rules links to a twice under one heading: one backlink.
    let back: Vec<(RefKind, &str, Option<&str>, &str)> = a
        .referenced_in
        .iter()
        .map(|b| {
            (
                b.source_kind,
                b.id.as_str(),
                b.heading.as_deref(),
                b.title.as_str(),
            )
        })
        .collect();
    assert_eq!(
        back,
        [(RefKind::Doc, "rules", Some("Refunds"), "Business rules")]
    );
    // Card links from another card come after docs, ordered by id; headings split entries.
    let mut b = b;
    run_cmds(
        &mut b,
        &[
            r##"{"cmd":"doc.edit","id":"glossary","append":"# Two\n[a](../cards/a.md)\n# Three\n[a](../cards/a.md)"}"##,
            r#"{"cmd":"card.add","title":"Linker","id":"linker","description":"[a](a.md)"}"#,
        ],
    );
    let a = view::card(&b, "a").unwrap();
    let back: Vec<(&str, Option<&str>)> = a
        .referenced_in
        .iter()
        .map(|b| (b.id.as_str(), b.heading.as_deref()))
        .collect();
    assert_eq!(
        back,
        [
            ("rules", Some("Refunds")),
            ("glossary", Some("Two")),
            ("glossary", Some("Three")),
            ("linker", None)
        ]
    );
    // A card with no links to it serializes without the key.
    run_cmds(
        &mut b,
        &[r#"{"cmd":"card.add","title":"Lonely","id":"lonely"}"#],
    );
    let json = serde_json::to_string(&view::card(&b, "lonely").unwrap()).unwrap();
    assert!(!json.contains("referenced_in"), "{json}");
}

#[test]
fn a_file_never_links_back_to_itself() {
    let b = board(&[], &[("me.md", "---\ntitle: Me\n---\n[self](me.md)\n")]);
    assert!(doc(&b, "me").unwrap().referenced_in.is_empty());
}

#[test]
fn views_serialize_with_kinds_in_lowercase() {
    let b = sample();
    let json = serde_json::to_string(&doc(&b, "rules").unwrap()).unwrap();
    assert!(
        json.contains("\"target_kind\":\"card\"") && json.contains("\"source_kind\":\"doc\""),
        "{json}"
    );
    let round: view::DocDetail = serde_json::from_str(&json).unwrap();
    assert_eq!(round, doc(&b, "rules").unwrap());
}

// ---- search ----

fn terms(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_string()).collect()
}

#[test]
fn search_finds_docs_by_id_title_and_body_with_heading_and_snippet() {
    let b = sample();
    // Body only: the match is on the "First line of rules." line under "# Business rules".
    let hits = markban_core::search(&b, &terms(&["first", "line"])).unwrap();
    assert_eq!(hits.docs.len(), 1);
    let hit = &hits.docs[0];
    assert_eq!(hit.id, "rules");
    assert_eq!(hit.title, "Business rules");
    assert_eq!(hit.heading.as_deref(), Some("Business rules"));
    let snippet = hit.snippet.as_ref().unwrap();
    assert_eq!(snippet.text, "First line of rules.");
    assert_eq!(snippet.line, 3);

    // Deeper in the body: nearest heading above the first matching line.
    let hits = markban_core::search(&b, &terms(&["missing"])).unwrap();
    assert_eq!(hits.docs[0].heading.as_deref(), Some("Refunds"));

    // Title and id matches carry no snippet; ids and titles are searched.
    let hits = markban_core::search(&b, &terms(&["GLOSSARY"])).unwrap();
    assert_eq!(
        hits.docs.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
        ["rules", "glossary"]
    );
    let hits = markban_core::search(&b, &terms(&["glossary", "back"])).unwrap();
    assert_eq!(hits.docs.len(), 1);
    assert_eq!(hits.docs[0].id, "glossary");
    assert_eq!(hits.docs[0].heading.as_deref(), Some("Terms"));
    let hits = markban_core::search(&b, &terms(&["business"])).unwrap();
    assert_eq!(hits.docs[0].id, "rules");
    assert!(hits.docs[0].snippet.is_none());
}

#[test]
fn search_docs_are_in_docs_list_order_and_all_terms_must_match() {
    let b = sample();
    let hits = markban_core::search(&b, &terms(&["rules"])).unwrap();
    assert_eq!(
        hits.docs.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
        ["rules", "glossary"]
    );
    assert!(
        markban_core::search(&b, &terms(&["rules", "zebra"]))
            .unwrap()
            .docs
            .is_empty()
    );
}

#[test]
fn search_leaves_cards_columns_and_board_unchanged_and_json_omits_empty_docs() {
    let b = sample();
    let hits = markban_core::search(&b, &terms(&["done", "card"])).unwrap();
    assert_eq!(hits.cards.len(), 1);
    assert!(hits.docs.is_empty());
    assert!(!serde_json::to_string(&hits).unwrap().contains("\"docs\""));
    let hits = markban_core::search(&b, &terms(&["done"])).unwrap();
    assert_eq!(hits.columns.len(), 1);
}

// ---- review fixes ----

#[test]
fn doc_add_never_allocates_an_id_the_cli_reserves() {
    let mut b = sample();
    let ids = run_cmds(
        &mut b,
        &[
            r#"{"cmd":"doc.add","title":"Help"}"#,
            r#"{"cmd":"doc.add","title":"Add"}"#,
            r#"{"cmd":"doc.add","title":"Edit"}"#,
            r#"{"cmd":"doc.add","title":"Mv"}"#,
            r#"{"cmd":"doc.add","title":"Rm"}"#,
        ],
    );
    assert_eq!(ids, ["help-2", "add-2", "edit-2", "mv-2", "rm-2"]);
    let err = refused(&mut b, r#"{"cmd":"doc.add","title":"X","id":"help"}"#);
    assert!(err.contains("reserved"), "{err}");
}

#[test]
fn backlink_headings_are_plain_text() {
    let mut b = sample();
    run_cmds(
        &mut b,
        &[
            r###"{"cmd":"doc.edit","id":"glossary","append":"## Refunds ([card](../cards/a.md)) and `code` **bold** _it_\n[a](../cards/a.md)"}"###,
        ],
    );
    let a = view::card(&b, "a").unwrap();
    let headings: Vec<_> = a
        .referenced_in
        .iter()
        .filter_map(|b| b.heading.as_deref())
        .collect();
    assert!(
        headings.contains(&"Refunds (card) and code bold it"),
        "{headings:?}"
    );
}

#[test]
fn search_hit_headings_are_plain_text() {
    let mut b = sample();
    run_cmds(
        &mut b,
        &[
            r###"{"cmd":"doc.edit","id":"glossary","append":"## Refunds ([card](../cards/a.md)) and `code`\nzebraword here"}"###,
        ],
    );
    let hits = markban_core::search(&b, &terms(&["zebraword"])).unwrap();
    assert_eq!(
        hits.docs[0].heading.as_deref(),
        Some("Refunds (card) and code")
    );
}

#[test]
fn a_docs_file_is_w008_and_doc_add_says_so() {
    let dir = TempDir::new().unwrap();
    write_board(dir.path());
    std::fs::write(dir.path().join("docs"), "x").unwrap();
    let (b, diags) = load(dir.path()).unwrap();
    assert!(b.is_some());
    assert!(
        diags
            .iter()
            .any(|d| d.code == Code::W008 && d.file == "docs"),
        "{diags:?}"
    );
    assert!(!diags.iter().any(|d| d.severity == Severity::Error));
    let err = run(dir.path(), &[cmd(r#"{"cmd":"doc.add","title":"New"}"#)])
        .unwrap_err()
        .to_string();
    assert!(err.contains("docs is not a directory"), "{err}");
    assert!(!err.contains('\n'), "{err}");
}

#[test]
fn doc_detail_omits_empty_references_and_backlinks() {
    let b = board(&[], &[("lonely.md", "---\ntitle: Lonely\n---\n")]);
    let json = serde_json::to_string(&doc(&b, "lonely").unwrap()).unwrap();
    assert!(
        !json.contains("references") && !json.contains("referenced_in"),
        "{json}"
    );
    let round: view::DocDetail = serde_json::from_str(&json).unwrap();
    assert_eq!(round, doc(&b, "lonely").unwrap());
}

// ---- nested docs (`parent`) ----

fn tree_board() -> Board {
    board(
        &[],
        &[
            ("scope.md", "---\ntitle: Scope\norder: 1\n---\n"),
            (
                "cart.md",
                "---\ntitle: Cart\nparent: scope\norder: 2\n---\n\nCart body.\n",
            ),
            (
                "lines.md",
                "---\ntitle: Lines\nparent: scope\norder: 1\n---\n",
            ),
            ("deep.md", "---\ntitle: Deep\nparent: lines\n---\n"),
            ("rules.md", "---\ntitle: Rules\norder: 2\n---\n"),
        ],
    )
}

fn depths(board: &Board) -> Vec<(String, usize)> {
    board_view(board)
        .docs
        .into_iter()
        .map(|d| (d.id, d.depth))
        .collect()
}

#[test]
fn docs_list_is_a_depth_first_tree_with_siblings_by_order() {
    let b = tree_board();
    assert_eq!(doc_ids(&b), ["scope", "lines", "deep", "cart", "rules"]);
    let d: Vec<_> = depths(&b).into_iter().map(|(_, d)| d).collect();
    assert_eq!(d, [0, 1, 2, 1, 0]);
    let v = board_view(&b);
    assert_eq!(v.docs[1].parent.as_deref(), Some("scope"));
    assert_eq!(v.docs[0].parent, None);
    assert_eq!(b.doc_children("scope"), ["lines", "cart"]);
    assert_eq!(b.doc_ancestors("deep"), ["scope", "lines"]);
    assert!(codes(&b).iter().all(|(c, ..)| *c != Code::W009));
}

#[test]
fn doc_detail_has_parent_ancestors_and_children() {
    let b = tree_board();
    let d = doc(&b, "deep").unwrap();
    assert_eq!(d.parent.as_deref(), Some("lines"));
    let ids = |v: &[view::DocRef]| v.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&d.ancestors), ["scope", "lines"]);
    assert_eq!(d.ancestors[0].title, "Scope");
    assert!(d.children.is_empty());
    let s = doc(&b, "scope").unwrap();
    assert_eq!(s.parent, None);
    assert_eq!(ids(&s.children), ["lines", "cart"]);
    let json = serde_json::to_string(&doc(&b, "rules").unwrap()).unwrap();
    assert!(!json.contains("parent") && !json.contains("ancestors") && !json.contains("children"));
}

#[test]
fn w009_for_missing_self_and_cyclic_parents_and_the_doc_goes_top_level() {
    let b = board(
        &[],
        &[
            ("missing.md", "---\ntitle: M\nparent: nope\n---\n"),
            ("selfie.md", "---\ntitle: S\nparent: selfie\n---\n"),
            ("a.md", "---\ntitle: A\nparent: b\n---\n"),
            ("b.md", "---\ntitle: B\nparent: a\n---\n"),
            ("tail.md", "---\ntitle: T\nparent: a\n---\n"),
            ("fine.md", "---\ntitle: F\n---\n"),
        ],
    );
    let warned: Vec<_> = codes(&b)
        .into_iter()
        .filter(|(c, ..)| *c == Code::W009)
        .map(|(_, f, l)| (f, l))
        .collect();
    assert_eq!(
        warned,
        [
            ("docs/a.md".to_string(), Some(3)),
            ("docs/b.md".to_string(), Some(3)),
            ("docs/missing.md".to_string(), Some(3)),
            ("docs/selfie.md".to_string(), Some(3)),
        ]
    );
    assert!(
        markban_core::check(&b)
            .iter()
            .all(|d| d.severity == Severity::Warning)
    );
    let v = board_view(&b);
    assert_eq!(
        v.docs
            .iter()
            .map(|d| (d.id.as_str(), d.depth))
            .collect::<Vec<_>>(),
        [
            ("a", 0),
            ("tail", 1),
            ("b", 0),
            ("fine", 0),
            ("missing", 0),
            ("selfie", 0)
        ]
    );
    assert!(
        markban_core::check(&b)
            .iter()
            .all(|d| !d.message.contains('\n'))
    );
}

#[test]
fn doc_add_with_parent_positions_among_siblings() {
    let mut b = tree_board();
    let id = run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.add","title":"Totals","parent":"scope"}"#],
    );
    assert_eq!(id, ["totals"]);
    assert_eq!(
        doc_ids(&b),
        ["scope", "lines", "deep", "cart", "totals", "rules"]
    );
    assert!(
        b.docs["totals"]
            .to_bytes()
            .starts_with(b"---\ntitle: Totals\nparent: scope\norder: ")
    );
    run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.add","title":"First","parent":"scope","top":true}"#],
    );
    assert_eq!(
        b.doc_children("scope"),
        ["first", "lines", "cart", "totals"]
    );
    run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.add","title":"Mid","parent":"scope","after":"lines"}"#],
    );
    assert_eq!(
        b.doc_children("scope"),
        ["first", "lines", "mid", "cart", "totals"]
    );
    // An empty parent is top level.
    run_cmds(&mut b, &[r#"{"cmd":"doc.add","title":"Top","parent":""}"#]);
    assert_eq!(b.doc_parent("top"), None);
    assert!(!b.docs["top"].to_bytes().windows(6).any(|w| w == b"parent"));
}

#[test]
fn doc_add_with_a_bad_parent_or_anchor_is_refused() {
    let mut b = tree_board();
    let err = refused(&mut b, r#"{"cmd":"doc.add","title":"X","parent":"nope"}"#);
    assert!(err.contains("no doc 'nope'"), "{err}");
    let err = refused(
        &mut b,
        r#"{"cmd":"doc.add","title":"X","parent":"scope","after":"rules"}"#,
    );
    assert!(
        err.contains("anchor doc 'rules' is not under 'scope'"),
        "{err}"
    );
    let err = refused(&mut b, r#"{"cmd":"doc.add","title":"X","after":"cart"}"#);
    assert!(
        err.contains("anchor doc 'cart' is not at top level"),
        "{err}"
    );
}

#[test]
fn doc_move_changes_parent_and_positions_among_new_siblings() {
    let mut b = tree_board();
    run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.move","id":"rules","parent":"scope"}"#],
    );
    assert_eq!(b.doc_children("scope"), ["lines", "cart", "rules"]);
    run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.move","id":"rules","parent":"scope","top":true}"#],
    );
    assert_eq!(b.doc_children("scope"), ["rules", "lines", "cart"]);
    // Positions alone keep the parent.
    run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.move","id":"cart","before":"lines"}"#],
    );
    assert_eq!(b.doc_children("scope"), ["rules", "cart", "lines"]);
    // Back to top level.
    run_cmds(&mut b, &[r#"{"cmd":"doc.move","id":"deep","parent":""}"#]);
    assert_eq!(b.doc_parent("deep"), None);
    assert!(!b.docs["deep"].to_bytes().windows(6).any(|w| w == b"parent"));
    run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.move","id":"deep","parent":"","before":"scope"}"#],
    );
    assert_eq!(doc_ids(&b)[0], "deep");
    assert!(codes(&b).iter().all(|(c, ..)| *c != Code::W009));
}

#[test]
fn doc_move_refuses_a_cycle_a_missing_parent_and_a_foreign_anchor() {
    let mut b = tree_board();
    for parent in ["scope", "lines", "deep"] {
        let json = format!(r#"{{"cmd":"doc.move","id":"scope","parent":"{parent}"}}"#);
        let err = refused(&mut b, &json);
        assert!(err.contains("would make a cycle"), "{err}");
    }
    let err = refused(&mut b, r#"{"cmd":"doc.move","id":"lines","parent":"deep"}"#);
    assert!(err.contains("would make a cycle"), "{err}");
    let err = refused(&mut b, r#"{"cmd":"doc.move","id":"rules","parent":"nope"}"#);
    assert!(err.contains("no doc 'nope'"), "{err}");
    let err = refused(
        &mut b,
        r#"{"cmd":"doc.move","id":"rules","parent":"scope","after":"deep"}"#,
    );
    assert!(
        err.contains("anchor doc 'deep' is not under 'scope'"),
        "{err}"
    );
}

#[test]
fn doc_remove_refuses_a_doc_with_children() {
    let mut b = tree_board();
    let err = refused(&mut b, r#"{"cmd":"doc.remove","id":"scope"}"#);
    assert!(
        err.contains("still has child docs; move or remove them first: lines, cart"),
        "{err}"
    );
    run_cmds(&mut b, &[r#"{"cmd":"doc.remove","id":"deep"}"#]);
    run_cmds(&mut b, &[r#"{"cmd":"doc.remove","id":"cart"}"#]);
    assert_eq!(doc_ids(&b), ["scope", "lines", "rules"]);
}

#[test]
fn parent_round_trips_losslessly_and_edit_keeps_it() {
    let crlf = "---\r\ntitle: Win\r\nparent: scope\r\nx-extra: 1\r\n---\r\n\r\nbody\r\n";
    let mut b = board(
        &[],
        &[("scope.md", "---\ntitle: Scope\n---\n"), ("win.md", crlf)],
    );
    let files = b.files();
    assert!(
        files
            .iter()
            .any(|(p, bytes)| p == "docs/win.md" && bytes == crlf.as_bytes())
    );
    run_cmds(
        &mut b,
        &[r#"{"cmd":"doc.edit","id":"win","title":"Windows"}"#],
    );
    assert_eq!(b.doc_parent("win"), Some("scope"));
    assert!(
        b.docs["win"]
            .to_bytes()
            .windows(8)
            .any(|w| w == b"x-extra:")
    );
}
