#![allow(clippy::unwrap_used, clippy::expect_used)]

use assert_cmd::Command;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

struct Out {
    stdout: String,
    stderr: String,
    code: i32,
}

fn bin() -> Command {
    let mut cmd = Command::cargo_bin("markban").unwrap();
    cmd.env_remove("MARKBAN_BOARD")
        .env_remove("MARKBAN_URL")
        .env_remove("MARKBAN_TOKEN")
        .env_remove("MARKBAN_DATA");
    cmd
}

fn out(o: &std::process::Output) -> Out {
    Out {
        stdout: String::from_utf8(o.stdout.clone()).unwrap(),
        stderr: String::from_utf8(o.stderr.clone()).unwrap(),
        code: o.status.code().unwrap(),
    }
}

/// Runs `markban -C dir args...`.
fn mb(dir: &Path, args: &[&str]) -> Out {
    out(&bin().arg("-C").arg(dir).args(args).output().unwrap())
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let o = mb(dir, args);
    assert_eq!(o.code, 0, "args {args:?}: stderr {}", o.stderr);
    assert_eq!(o.stderr, "");
    o.stdout
}

fn read(dir: &Path, rel: &str) -> String {
    std::fs::read_to_string(dir.join(rel)).unwrap()
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn demo() -> PathBuf {
    repo_root().join("examples/demo-board")
}

fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, dir: &Path, acc: &mut Vec<(String, Vec<u8>)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                walk(base, &path, acc);
            } else {
                let rel = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                acc.push((rel, std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut acc = Vec::new();
    walk(dir, dir, &mut acc);
    acc
}

fn init_board() -> TempDir {
    let dir = TempDir::new().unwrap();
    assert_eq!(
        ok(dir.path(), &["init", "Demo", "Todo", "Doing", "Done"]),
        "Demo\n"
    );
    dir
}

#[test]
fn init_creates_board_with_exact_bytes() {
    let dir = init_board();
    assert_eq!(
        read(dir.path(), "board.md"),
        "---\nmarkban: 0.1\ntitle: Demo\ncolumns:\n  - id: todo\n    name: Todo\n  - id: doing\n    name: Doing\n  - id: done\n    name: Done\n---\n"
    );
    let again = mb(dir.path(), &["init", "Other", "A"]);
    assert_eq!(again.code, 1);
    assert_eq!(again.stdout, "");
    assert!(again.stderr.starts_with("error: "), "{}", again.stderr);
    assert_eq!(again.stderr.lines().count(), 1);
}

#[test]
fn init_defaults_to_current_directory() {
    let dir = TempDir::new().unwrap();
    let o = out(&bin()
        .current_dir(dir.path())
        .args(["init", "Here", "Todo"])
        .output()
        .unwrap());
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(dir.path().join("board.md").is_file());
}

#[test]
fn add_prints_id_and_writes_exact_card() {
    let dir = init_board();
    assert_eq!(
        ok(dir.path(), &["add", "Write the docs", "-d", "Some text."]),
        "write-the-docs\n"
    );
    assert_eq!(
        read(dir.path(), "cards/write-the-docs.md"),
        "---\ntitle: Write the docs\ncolumn: todo\norder: 1000\n---\n\nSome text.\n"
    );
    assert_eq!(
        ok(dir.path(), &["add", "Second", "-c", "Doing", "--id", "two"]),
        "two\n"
    );
    assert!(read(dir.path(), "cards/two.md").contains("column: doing\n"));
}

#[test]
fn add_reads_description_from_stdin() {
    let dir = init_board();
    let o = out(&bin()
        .arg("-C")
        .arg(dir.path())
        .args(["add", "From stdin", "-d", "-"])
        .write_stdin("line one\nline two\n")
        .output()
        .unwrap());
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.stdout, "from-stdin\n");
    assert!(read(dir.path(), "cards/from-stdin.md").ends_with("---\n\nline one\nline two\n"));
}

#[test]
fn add_positions() {
    let dir = init_board();
    ok(dir.path(), &["add", "A", "--id", "a"]);
    ok(dir.path(), &["add", "B", "--id", "b"]);
    ok(dir.path(), &["add", "Top", "--id", "t", "--top"]);
    ok(dir.path(), &["add", "Mid", "--id", "m", "--after", "t"]);
    ok(dir.path(), &["add", "Pre", "--id", "p", "--before", "b"]);
    let ls = ok(dir.path(), &["ls"]);
    let ids: Vec<&str> = ls
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(|l| l.split("  ").next().unwrap())
        .collect();
    assert_eq!(ids, ["t", "m", "a", "p", "b"]);
}

#[test]
fn mv_edit_rm_flow() {
    let dir = init_board();
    ok(dir.path(), &["add", "Task", "--id", "task"]);
    assert_eq!(ok(dir.path(), &["mv", "task", "Doing"]), "task\n");
    let card = read(dir.path(), "cards/task.md");
    assert!(
        card.starts_with("---\ntitle: Task\ncolumn: doing\norder: "),
        "{card}"
    );
    ok(
        dir.path(),
        &["add", "Other", "--id", "other", "-c", "doing"],
    );
    assert_eq!(ok(dir.path(), &["mv", "other", "--top"]), "other\n");
    let ls = ok(dir.path(), &["ls", "doing"]);
    assert_eq!(ls, "# Demo\n## Doing (doing) 2\nother  Other\ntask  Task\n");

    assert_eq!(
        ok(
            dir.path(),
            &["edit", "task", "--title", "Renamed", "-d", "Body"]
        ),
        "task\n"
    );
    assert_eq!(
        ok(dir.path(), &["edit", "task", "--append", "More"]),
        "task\n"
    );
    let show = ok(dir.path(), &["show", "task"]);
    assert_eq!(show, "task  Renamed\ncolumn: doing\n\nBody\nMore\n");

    assert_eq!(ok(dir.path(), &["rm", "task"]), "task\n");
    assert!(!dir.path().join("cards/task.md").exists());
}

#[test]
fn col_operations() {
    let dir = init_board();
    ok(dir.path(), &["add", "X", "--id", "x", "-c", "done"]);
    assert_eq!(
        ok(dir.path(), &["col", "add", "Review", "--before", "Done"]),
        "review\n"
    );
    assert_eq!(
        ok(dir.path(), &["col", "add", "Later", "--id", "someday"]),
        "someday\n"
    );
    assert_eq!(
        ok(dir.path(), &["col", "rename", "someday", "Someday"]),
        "someday\n"
    );
    assert_eq!(
        ok(dir.path(), &["col", "mv", "someday", "--before", "todo"]),
        "someday\n"
    );
    assert_eq!(
        ok(dir.path(), &["ls"]),
        "# Demo\n## Someday (someday) 0\n## Todo (todo) 0\n## Doing (doing) 0\n## Review (review) 0\n## Done (done) 1\nx  X\n"
    );
    let refused = mb(dir.path(), &["col", "rm", "done"]);
    assert_eq!(refused.code, 1);
    assert!(
        refused
            .stderr
            .starts_with("error: column 'done' still has 1 card(s)"),
        "{}",
        refused.stderr
    );
    assert_eq!(
        ok(dir.path(), &["col", "rm", "done", "--move-to", "review"]),
        "done\n"
    );
    assert!(read(dir.path(), "cards/x.md").contains("column: review\n"));
}

#[test]
fn errors_are_one_line_on_stderr_with_exit_1() {
    let dir = init_board();
    let o = mb(dir.path(), &["mv", "ghost", "Doing"]);
    assert_eq!(o.code, 1);
    assert_eq!(o.stdout, "");
    assert_eq!(
        o.stderr,
        "error: no card 'ghost'; card ids are the file names in cards/ without .md\n"
    );
    let o = mb(dir.path(), &["add", "T", "-c", "Nope"]);
    assert_eq!(o.code, 1);
    assert_eq!(
        o.stderr,
        "error: unknown column 'Nope'; valid columns: todo (Todo), doing (Doing), done (Done)\n"
    );
}

#[test]
fn usage_errors_exit_2() {
    let dir = init_board();
    assert_eq!(mb(dir.path(), &["frobnicate"]).code, 2);
    assert_eq!(mb(dir.path(), &["add"]).code, 2);
    assert_eq!(
        mb(dir.path(), &["add", "T", "--top", "--before", "x"]).code,
        2
    );
}

#[test]
fn ls_on_demo_board_is_exact() {
    let o = mb(&demo(), &["ls"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(
        o.stdout,
        "# Markban roadmap\n## Backlog (backlog) 0\n## Doing (doing) 0\n## Done (done) 3\n0001-spec-draft  Write spec v0.1\n0002-parser  Core library and CLI\n0003-board-ui  Read-only board viewer\n1 archived card(s); markban ls --archived\ndocs: markban docs\n"
    );
    let archived = mb(&demo(), &["ls", "--archived"]);
    assert_eq!(archived.code, 0, "{}", archived.stderr);
    assert_eq!(
        archived.stdout,
        "# Markban roadmap\n## Archived (1)\n0004-research  Format experiments\n"
    );
    // the flag and a column filter exclude each other
    assert_eq!(mb(&demo(), &["ls", "--archived", "done"]).code, 2);
}

#[test]
fn ls_json_is_the_board_view() {
    let o = mb(&demo(), &["ls", "--json"]);
    assert_eq!(o.code, 0);
    let v: serde_json::Value = serde_json::from_str(&o.stdout).unwrap();
    assert_eq!(v["title"], "Markban roadmap");
    assert_eq!(v["columns"][0]["id"], "backlog");
    assert_eq!(v["columns"][2]["id"], "done");
    assert_eq!(v["columns"][2]["cards"][0]["id"], "0001-spec-draft");
    assert_eq!(v["archived"][0]["id"], "0004-research");
}

#[test]
fn ls_shows_unsorted_and_diagnostics() {
    let dir = init_board();
    ok(dir.path(), &["add", "A", "--id", "a"]);
    std::fs::write(
        dir.path().join("cards/lost.md"),
        "---\ntitle: Lost\ncolumn: gone\n---\n",
    )
    .unwrap();
    let o = mb(dir.path(), &["ls"]);
    assert_eq!(o.code, 0);
    assert!(
        o.stdout.contains("## Unsorted 1\nlost  Lost\n"),
        "{}",
        o.stdout
    );
    assert!(
        o.stdout.ends_with("\n! 1 problem(s); run markban check\n"),
        "{}",
        o.stdout
    );
    assert!(!o.stdout.contains("E007"), "{}", o.stdout);
    let json = mb(dir.path(), &["ls", "--json"]);
    assert!(json.stdout.contains("E007"), "{}", json.stdout);
}

#[test]
fn archive_and_unarchive_flow() {
    let dir = init_board();
    ok(dir.path(), &["add", "Task", "--id", "task"]);
    assert_eq!(ok(dir.path(), &["archive", "task"]), "task\n");
    let card = read(dir.path(), "cards/task.md");
    assert!(card.contains("archived: true\n"), "{card}");
    // hidden from the listing, but announced in the footer
    let ls = ok(dir.path(), &["ls"]);
    assert_eq!(
        ls,
        "# Demo\n## Todo (todo) 0\n## Doing (doing) 0\n## Done (done) 0\n1 archived card(s); markban ls --archived\n"
    );
    assert_eq!(
        ok(dir.path(), &["ls", "--archived"]),
        "# Demo\n## Archived (1)\ntask  Task\n"
    );
    // archiving twice is refused with one line
    let twice = mb(dir.path(), &["archive", "task"]);
    assert_eq!(twice.code, 1);
    assert_eq!(twice.stderr, "error: card 'task' is already archived\n");
    // moving an archived card is refused
    let mv = mb(dir.path(), &["mv", "task", "Doing"]);
    assert_eq!(mv.code, 1);
    assert_eq!(
        mv.stderr,
        "error: card 'task' is archived; run card.unarchive first\n"
    );
    // unarchive prints the id and brings the card back in its old column
    assert_eq!(ok(dir.path(), &["unarchive", "task"]), "task\n");
    assert!(
        !read(dir.path(), "cards/task.md").contains("archived"),
        "{}",
        read(dir.path(), "cards/task.md")
    );
    assert_eq!(
        ok(dir.path(), &["ls"]),
        "# Demo\n## Todo (todo) 1\ntask  Task\n## Doing (doing) 0\n## Done (done) 0\n"
    );
    let unarchive_active = mb(dir.path(), &["unarchive", "task"]);
    assert_eq!(unarchive_active.code, 1);
    assert_eq!(
        unarchive_active.stderr,
        "error: card 'task' is not archived\n"
    );
}

#[test]
fn append_reads_from_stdin() {
    let dir = init_board();
    ok(dir.path(), &["add", "Task", "--id", "task", "-d", "Body"]);
    let o = out(&bin()
        .arg("-C")
        .arg(dir.path())
        .args(["edit", "task", "--append", "-"])
        .write_stdin("From stdin\n")
        .output()
        .unwrap());
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(
        ok(dir.path(), &["show", "task"]),
        "task  Task\ncolumn: todo\n\nBody\nFrom stdin\n"
    );
}

#[test]
fn text_options_accept_a_leading_hyphen() {
    let dir = init_board();
    ok(
        dir.path(),
        &["add", "Task", "--id", "task", "-d", "- first"],
    );
    ok(
        dir.path(),
        &["edit", "task", "--append", "- 2026-12-01: logged"],
    );
    ok(dir.path(), &["edit", "task", "--title", "-x title"]);
    assert_eq!(
        ok(dir.path(), &["show", "task"]),
        "task  -x title\ncolumn: todo\n\n- first\n- 2026-12-01: logged\n"
    );

    ok(
        dir.path(),
        &["doc", "add", "Notes", "--id", "notes", "-d", "- one"],
    );
    ok(dir.path(), &["doc", "edit", "notes", "--append", "- two"]);
    let doc = std::fs::read_to_string(dir.path().join("docs/notes.md")).unwrap();
    assert!(doc.ends_with("- one\n- two\n"), "{doc}");
}

#[test]
fn terminal_escapes_in_board_content_are_neutralised_in_text_mode() {
    let dir = init_board();
    std::fs::create_dir_all(dir.path().join("cards")).unwrap();
    std::fs::write(
        dir.path().join("cards/evil.md"),
        "---\ntitle: Evil \u{1b}[31mred\u{9b}\ncolumn: todo\norder: 1000\n---\n\nbody \u{1b}]0;pwned\u{7}\tkept\n",
    )
    .unwrap();
    for args in [&["ls"][..], &["show", "evil"], &["check"]] {
        let o = mb(dir.path(), args);
        assert!(
            !o.stdout
                .chars()
                .any(|c| c.is_control() && c != '\n' && c != '\t'),
            "{args:?}: {:?}",
            o.stdout
        );
    }
    let show = mb(dir.path(), &["show", "evil"]);
    assert!(
        show.stdout.contains("Evil \u{fffd}[31mred\u{fffd}"),
        "{:?}",
        show.stdout
    );
    assert!(show.stdout.contains("\tkept"), "{:?}", show.stdout);
    let json = mb(dir.path(), &["show", "evil", "--json"]);
    assert!(json.stdout.contains("\\u001b[31mred"), "{:?}", json.stdout);
}

#[test]
fn show_prints_card_and_json() {
    let o = mb(&demo(), &["show", "0001-spec-draft"]);
    assert_eq!(o.code, 0);
    assert_eq!(
        o.stdout,
        "0001-spec-draft  Write spec v0.1\ncolumn: done\n\nThe format in `spec/SPEC.md`, chosen after the experiments in `research/format-experiments`.\n\nReferenced in:\ndoc scope  Scope \u{203a} In scope\n"
    );
    let o = mb(&demo(), &["show", "0001-spec-draft", "--json"]);
    let v: serde_json::Value = serde_json::from_str(&o.stdout).unwrap();
    assert_eq!(v["title"], "Write spec v0.1");
    assert_eq!(v["column"], "done");
    let o = mb(&demo(), &["show", "nope"]);
    assert_eq!(o.code, 1);
    assert!(o.stderr.starts_with("error: no card 'nope'"));
}

#[test]
fn check_demo_board_passes() {
    let o = out(&bin().arg("check").arg(demo()).output().unwrap());
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.stdout, "");
}

#[test]
fn check_invalid_fixture_fails() {
    let fixture = repo_root().join("crates/markban-core/tests/fixtures/invalid/E007");
    let o = out(&bin().arg("check").arg(&fixture).output().unwrap());
    assert_eq!(o.code, 1);
    assert_eq!(
        o.stdout,
        "cards/x.md:3: E007 card column 'dong' is not a column; columns: todo, done\n"
    );
}

#[test]
fn check_warnings_exit_0() {
    let dir = init_board();
    std::fs::create_dir_all(dir.path().join("cards")).unwrap();
    std::fs::write(dir.path().join("cards/notes.txt"), "x").unwrap();
    let o = mb(dir.path(), &["check"]);
    assert_eq!(o.code, 0);
    assert!(o.stdout.contains("W001"), "{}", o.stdout);
}

#[test]
fn run_applies_all_commands_and_prints_ids() {
    let dir = init_board();
    let script = "# a comment\n\n{\"cmd\":\"card.add\",\"title\":\"One\"}\n{\"cmd\":\"card.add\",\"title\":\"Two\",\"column\":\"doing\"}\n";
    let o = out(&bin()
        .arg("-C")
        .arg(dir.path())
        .args(["run", "-"])
        .write_stdin(script)
        .output()
        .unwrap());
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.stdout, "one\ntwo\n");
    assert!(dir.path().join("cards/two.md").is_file());
}

#[test]
fn run_reads_a_file_and_can_init_a_board() {
    let dir = TempDir::new().unwrap();
    let script = dir.path().join("script.jsonl");
    std::fs::write(
        &script,
        "{\"cmd\":\"board.init\",\"title\":\"New\",\"columns\":[\"A\",\"B\"]}\n{\"cmd\":\"card.add\",\"title\":\"Hi\"}\n",
    )
    .unwrap();
    let board = dir.path().join("board");
    std::fs::create_dir(&board).unwrap();
    let o = mb(&board, &["run", script.to_str().unwrap()]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(o.stdout, "New\nhi\n");
}

#[test]
fn run_is_all_or_nothing_and_names_the_line() {
    let dir = init_board();
    let before = tree(dir.path());
    let script = "{\"cmd\":\"card.add\",\"title\":\"One\"}\n# skip\n{\"cmd\":\"card.move\",\"id\":\"ghost\"}\n";
    let o = out(&bin()
        .arg("-C")
        .arg(dir.path())
        .args(["run", "-"])
        .write_stdin(script)
        .output()
        .unwrap());
    assert_eq!(o.code, 1);
    assert_eq!(o.stdout, "");
    assert!(o.stderr.starts_with("error: line 3: "), "{}", o.stderr);
    assert_eq!(o.stderr.lines().count(), 1);
    assert_eq!(tree(dir.path()), before);
}

#[test]
fn run_reports_unparseable_line() {
    let dir = init_board();
    let before = tree(dir.path());
    let script = "{\"cmd\":\"card.add\",\"title\":\"One\"}\nnot json\n";
    let o = out(&bin()
        .arg("-C")
        .arg(dir.path())
        .args(["run", "-"])
        .write_stdin(script)
        .output()
        .unwrap());
    assert_eq!(o.code, 1);
    assert!(o.stderr.starts_with("error: line 2: "), "{}", o.stderr);
    assert_eq!(tree(dir.path()), before);
}

#[test]
fn same_script_gives_byte_identical_trees() {
    let script = "{\"cmd\":\"board.init\",\"title\":\"T\",\"columns\":[\"A\",\"B\"]}\n{\"cmd\":\"card.add\",\"title\":\"One\"}\n{\"cmd\":\"card.add\",\"title\":\"Two\"}\n{\"cmd\":\"card.move\",\"id\":\"two\",\"top\":true}\n{\"cmd\":\"card.move\",\"id\":\"one\",\"column\":\"B\"}\n";
    let run_in = |dir: &Path| {
        let o = out(&bin()
            .arg("-C")
            .arg(dir)
            .args(["run", "-"])
            .write_stdin(script)
            .output()
            .unwrap());
        assert_eq!(o.code, 0, "{}", o.stderr);
    };
    let (a, b) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    run_in(a.path());
    run_in(b.path());
    assert_eq!(tree(a.path()), tree(b.path()));
}

#[test]
fn discovery_via_flag_env_and_walk_up() {
    let dir = init_board();
    ok(dir.path(), &["add", "A", "--id", "a"]);
    let want = "# Demo\n## Todo (todo) 1\na  A\n## Doing (doing) 0\n## Done (done) 0\n";
    assert_eq!(ok(dir.path(), &["ls"]), want);

    let env = out(&bin()
        .env("MARKBAN_BOARD", dir.path())
        .current_dir(repo_root())
        .arg("ls")
        .output()
        .unwrap());
    assert_eq!(env.stdout, want, "{}", env.stderr);

    let deep = dir.path().join("cards");
    let up = out(&bin().current_dir(&deep).arg("ls").output().unwrap());
    assert_eq!(up.stdout, want, "{}", up.stderr);

    // -C beats the environment.
    let flag = out(&bin()
        .env("MARKBAN_BOARD", dir.path())
        .arg("-C")
        .arg(demo())
        .arg("ls")
        .output()
        .unwrap());
    assert!(flag.stdout.starts_with("# Markban roadmap\n"));
}

#[test]
fn discovery_failure_is_a_one_line_error() {
    let dir = TempDir::new().unwrap();
    let o = out(&bin().current_dir(dir.path()).arg("ls").output().unwrap());
    assert_eq!(o.code, 1);
    assert_eq!(o.stdout, "");
    assert!(
        o.stderr.starts_with("error: no board.md found"),
        "{}",
        o.stderr
    );
    assert_eq!(o.stderr.lines().count(), 1);
}

#[test]
fn edit_description_and_append_conflict() {
    let dir = init_board();
    ok(dir.path(), &["add", "A", "-c", "Todo", "--id", "a"]);
    let o = mb(dir.path(), &["edit", "a", "-d", "-", "--append", "-"]);
    assert_eq!(o.code, 2, "stderr {}", o.stderr);
    assert!(o.stderr.contains("cannot be used with"), "{}", o.stderr);
}

/// A board with every kind of hit: an active card, an archived card with a snippet, an
/// unsorted card, plus column and board fields.
fn search_board() -> TempDir {
    let dir = init_board();
    ok(dir.path(), &["add", "Write the docs", "-d", "Some text."]);
    ok(dir.path(), &["add", "Second", "-c", "Doing", "--id", "two"]);
    std::fs::write(
        dir.path().join("cards/old-thing.md"),
        "---\ntitle: Old thing\ncolumn: done\narchived: true\n---\n\nFirst.\nThe thing is done.\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("cards/lost.md"),
        "---\ntitle: Lost thing\ncolumn: gone\n---\n",
    )
    .unwrap();
    dir
}

#[test]
fn search_renders_every_kind_of_hit_exactly() {
    let dir = search_board();
    assert_eq!(
        ok(dir.path(), &["search", "thing"]),
        "2 hit(s)\nlost  Lost thing  unsorted\nold-thing  Old thing  done (archived)\n"
    );
    // A term that matched the title earns no snippet, even when the description has it too.
    assert_eq!(
        ok(dir.path(), &["search", "docs"]),
        "1 hit(s)\nwrite-the-docs  Write the docs  todo\n"
    );
    // Terms match the description: the snippet line follows the card.
    assert_eq!(
        ok(dir.path(), &["search", "some", "text"]),
        "1 hit(s)\nwrite-the-docs  Write the docs  todo\n  :1: Some text.\n"
    );
    // Column and board hits.
    assert_eq!(
        ok(dir.path(), &["search", "doing"]),
        "1 hit(s)\ncolumn doing  Doing\n"
    );
    assert_eq!(
        ok(dir.path(), &["search", "demo"]),
        "1 hit(s)\nboard  Demo\n"
    );
    // Two terms, one per field of one candidate.
    assert_eq!(
        ok(dir.path(), &["search", "write", "text"]),
        "1 hit(s)\nwrite-the-docs  Write the docs  todo\n  :1: Some text.\n"
    );
}

#[test]
fn search_without_hits_or_with_terms_nowhere() {
    let dir = search_board();
    assert_eq!(ok(dir.path(), &["search", "zzz"]), "0 hit(s)\n");
    // Both terms must occur somewhere in one candidate.
    assert_eq!(ok(dir.path(), &["search", "docs", "zzz"]), "0 hit(s)\n");
    // Matching is case-insensitive on both sides.
    assert_eq!(
        ok(dir.path(), &["search", "WRITE", "TEXT"]),
        "1 hit(s)\nwrite-the-docs  Write the docs  todo\n  :1: Some text.\n"
    );
}

#[test]
fn search_json_prints_the_hits_exactly() {
    let dir = search_board();
    assert_eq!(
        ok(dir.path(), &["search", "--json", "thing"]),
        "{\"cards\":[{\"id\":\"lost\",\"title\":\"Lost thing\",\"column\":null,\"archived\":false,\"snippet\":null},{\"id\":\"old-thing\",\"title\":\"Old thing\",\"column\":\"done\",\"archived\":true,\"snippet\":null}],\"columns\":[],\"board\":false}\n"
    );
    let o = mb(dir.path(), &["search", "--json", "demo"]);
    assert_eq!(o.code, 0);
    assert_eq!(o.stdout, "{\"cards\":[],\"columns\":[],\"board\":true}\n");
}

#[test]
fn search_with_no_terms_is_a_usage_error() {
    let dir = search_board();
    // clap refuses no argument at all.
    assert_eq!(mb(dir.path(), &["search"]).code, 2);
    // Whitespace-only arguments are dropped, and then nothing remains.
    for args in [
        &["search", ""][..],
        &["search", "  "],
        &["search", "\t", "  "],
    ] {
        let o = mb(dir.path(), args);
        assert_eq!(o.code, 2, "{args:?}");
        assert_eq!(o.stdout, "");
        assert!(o.stderr.starts_with("error: "), "{args:?}");
        assert_eq!(o.stderr.lines().count(), 1, "{args:?}");
    }
}

#[test]
fn lane_commands_and_card_flags() {
    let dir = init_board();
    assert_eq!(ok(dir.path(), &["lane", "add", "Design"]), "design\n");
    assert_eq!(
        ok(dir.path(), &["lane", "add", "Dev Work", "--id", "dev"]),
        "dev\n"
    );
    assert_eq!(
        ok(dir.path(), &["lane", "add", "Ops", "--before", "dev"]),
        "ops\n"
    );
    assert_eq!(
        ok(dir.path(), &["lane", "rename", "ops", "Operations"]),
        "ops\n"
    );
    assert_eq!(ok(dir.path(), &["lane", "mv", "ops"]), "ops\n");
    assert_eq!(
        read(dir.path(), "board.md"),
        "---\nmarkban: 0.1\ntitle: Demo\ncolumns:\n  - id: todo\n    name: Todo\n  - id: doing\n    name: Doing\n  - id: done\n    name: Done\nlanes:\n  - id: design\n    name: Design\n  - id: dev\n    name: Dev Work\n  - id: ops\n    name: Operations\n---\n"
    );

    assert_eq!(
        ok(dir.path(), &["add", "One", "--id", "one", "-l", "Design"]),
        "one\n"
    );
    ok(
        dir.path(),
        &["add", "Two", "--id", "two", "--lane", "dev", "-c", "doing"],
    );
    ok(dir.path(), &["add", "Three", "--id", "three"]);
    assert_eq!(
        ok(dir.path(), &["ls"]),
        "# Demo\n## Todo (todo) 2\none  One  [design]\nthree  Three\n## Doing (doing) 1\ntwo  Two  [dev]\n## Done (done) 0\n"
    );
    assert_eq!(
        ok(dir.path(), &["ls", "--lane", "Dev Work"]),
        "# Demo\n## Todo (todo) 0\n## Doing (doing) 1\ntwo  Two  [dev]\n## Done (done) 0\n"
    );
    let bad = mb(dir.path(), &["ls", "--lane", "zz"]);
    assert_eq!(bad.code, 1);
    assert_eq!(
        bad.stderr,
        "error: unknown lane 'zz'; valid lanes: design, dev, ops\n"
    );

    // json carries the lanes and the card lane
    let v: serde_json::Value = serde_json::from_str(&ok(dir.path(), &["ls", "--json"])).unwrap();
    assert_eq!(v["lanes"][1]["id"], "dev");
    assert_eq!(v["columns"][0]["cards"][0]["lane"], "design");
    assert!(v["columns"][0]["cards"][1].get("lane").is_none());
    let s: serde_json::Value =
        serde_json::from_str(&ok(dir.path(), &["show", "one", "--json"])).unwrap();
    assert_eq!(s["lane"], "design");
    assert!(ok(dir.path(), &["show", "one"]).starts_with("one  One\ncolumn: todo\nlane: design\n"));

    // mv: lane only keeps column and order; --no-lane clears
    let before = read(dir.path(), "cards/three.md");
    assert_eq!(ok(dir.path(), &["mv", "three", "-l", "ops"]), "three\n");
    assert_eq!(
        read(dir.path(), "cards/three.md"),
        before.replace("column: todo\n", "column: todo\nlane: ops\n")
    );
    ok(dir.path(), &["mv", "three", "--no-lane"]);
    assert_eq!(read(dir.path(), "cards/three.md"), before);
    assert_eq!(
        mb(dir.path(), &["mv", "three", "-l", "x", "--no-lane"]).code,
        2
    );

    // rm is refused while used, then moves the cards
    let refused = mb(dir.path(), &["lane", "rm", "design"]);
    assert_eq!(refused.code, 1);
    assert!(
        refused
            .stderr
            .starts_with("error: lane 'design' still has 1 card(s)"),
        "{}",
        refused.stderr
    );
    assert_eq!(
        ok(dir.path(), &["lane", "rm", "design", "--move-to", "ops"]),
        "design\n"
    );
    assert!(read(dir.path(), "cards/one.md").contains("lane: ops\n"));
    assert_eq!(mb(dir.path(), &["check"]).code, 0);
}

#[test]
fn ls_does_not_show_a_lane_that_is_not_a_lane() {
    let dir = init_board();
    ok(dir.path(), &["add", "One", "--id", "one"]);
    let card =
        read(dir.path(), "cards/one.md").replace("column: todo\n", "column: todo\nlane: ghost\n");
    std::fs::write(dir.path().join("cards/one.md"), card).unwrap();
    let o = mb(dir.path(), &["ls"]);
    assert_eq!(o.code, 0);
    assert_eq!(
        o.stdout,
        "# Demo\n## Todo (todo) 1\none  One\n## Doing (doing) 0\n## Done (done) 0\n! 1 problem(s); run markban check\n"
    );
}

#[test]
fn lane_color_commands() {
    let dir = init_board();
    assert_eq!(
        ok(dir.path(), &["lane", "add", "Design", "--color", "red"]),
        "design\n"
    );
    assert_eq!(ok(dir.path(), &["lane", "add", "Dev"]), "dev\n");
    assert_eq!(ok(dir.path(), &["lane", "color", "dev", "teal"]), "dev\n");
    let board = read(dir.path(), "board.md");
    assert!(board.ends_with("lanes:\n  - id: design\n    name: Design\n    color: red\n  - id: dev\n    name: Dev\n    color: teal\n---\n"), "{board}");
    let v: serde_json::Value = serde_json::from_str(&ok(dir.path(), &["ls", "--json"])).unwrap();
    assert_eq!(v["lanes"][0]["color"], "red");
    assert_eq!(v["lanes"][1]["color"], "teal");
    ok(dir.path(), &["lane", "color", "dev", ""]);
    let v: serde_json::Value = serde_json::from_str(&ok(dir.path(), &["ls", "--json"])).unwrap();
    assert_eq!(v["lanes"][1]["color"], "violet");
    let bad = mb(dir.path(), &["lane", "color", "dev", "pink"]);
    assert_eq!(bad.code, 1);
    assert!(
        bad.stderr.starts_with("error: 'pink' is not a lane color"),
        "{}",
        bad.stderr
    );
}

#[test]
fn labels_and_for_flags() {
    let dir = init_board();
    ok(dir.path(), &["lane", "add", "Product"]);
    assert_eq!(
        ok(
            dir.path(),
            &[
                "add", "Pay", "--id", "pay", "--label", "TP", "--label", "Billing", "--for",
                "Product"
            ]
        ),
        "pay\n"
    );
    ok(dir.path(), &["add", "Plain", "--id", "plain"]);
    let ls = ok(dir.path(), &["ls"]);
    assert!(ls.contains("pay  Pay  [TP,Billing]  for:product\n"), "{ls}");
    assert!(ls.contains("plain  Plain\n"), "{ls}");
    let filtered = ok(dir.path(), &["ls", "--label", "tp"]);
    assert!(
        filtered.contains("pay  Pay") && !filtered.contains("plain"),
        "{filtered}"
    );
    let shown = ok(dir.path(), &["show", "pay"]);
    assert!(
        shown.contains("labels: TP, Billing\nfor: product\n"),
        "{shown}"
    );
    let json = ok(dir.path(), &["show", "pay", "--json"]);
    assert!(
        json.contains(r#""labels":["TP","Billing"]"#) && json.contains(r#""for":"product""#),
        "{json}"
    );

    ok(dir.path(), &["edit", "pay", "--label", "X"]);
    assert!(read(dir.path(), "cards/pay.md").contains("labels: X\n"));
    ok(dir.path(), &["edit", "pay", "--no-labels", "--no-for"]);
    let text = read(dir.path(), "cards/pay.md");
    assert!(!text.contains("labels") && !text.contains("for:"), "{text}");

    let bad = mb(dir.path(), &["edit", "pay", "--for", "nope"]);
    assert_ne!(bad.code, 0);
    assert!(bad.stderr.contains("unknown lane"), "{}", bad.stderr);
}

#[test]
fn rules_about_and_the_ls_hint() {
    let dir = init_board();
    ok(dir.path(), &["lane", "add", "Design"]);
    ok(dir.path(), &["lane", "add", "Dev Work", "--id", "dev"]);
    let plain = ok(dir.path(), &["ls"]);
    assert!(!plain.contains("rules:"), "{plain}");
    assert_eq!(
        ok(dir.path(), &["about"]),
        "no rules; markban rule add \"...\" [-l <lane>]\n"
    );
    let before = read(dir.path(), "board.md");

    assert_eq!(
        ok(dir.path(), &["rule", "add", "Split cards are done."]),
        "board\n"
    );
    assert_eq!(
        ok(
            dir.path(),
            &["rule", "add", "Design: goes to Done.", "-l", "Design"]
        ),
        "design\n"
    );
    assert_eq!(
        ok(dir.path(), &["rule", "add", "Dev rule", "-l", "dev"]),
        "dev\n"
    );
    assert_eq!(
        read(dir.path(), "board.md"),
        before
            .replace(
                "columns:\n",
                "rules:\n  - Split cards are done.\ncolumns:\n"
            )
            .replace(
                "    name: Design\n",
                "    name: Design\n    rules:\n      - \"Design: goes to Done.\"\n"
            )
            .replace(
                "    name: Dev Work\n",
                "    name: Dev Work\n    rules:\n      - Dev rule\n"
            )
    );

    assert_eq!(
        ok(dir.path(), &["about"]),
        "- Split cards are done.\n## Design (design)\n- Design: goes to Done.\n## Dev Work (dev)\n- Dev rule\n"
    );
    assert_eq!(
        ok(dir.path(), &["about", "-l", "design"]),
        "- Split cards are done.\n## Design (design)\n- Design: goes to Done.\n"
    );
    assert_eq!(
        ok(dir.path(), &["about", "-l", "Dev Work"]),
        "- Split cards are done.\n## Dev Work (dev)\n- Dev rule\n"
    );
    let bad = mb(dir.path(), &["about", "-l", "zz"]);
    assert_eq!(bad.code, 1);
    assert_eq!(
        bad.stderr,
        "error: unknown lane 'zz'; valid lanes: design, dev\n"
    );
    let v: serde_json::Value = serde_json::from_str(&ok(dir.path(), &["ls", "--json"])).unwrap();
    assert_eq!(v["rules"][0], "Split cards are done.");
    assert_eq!(v["lanes"][0]["rules"][0], "Design: goes to Done.");

    let listing = ok(dir.path(), &["ls"]);
    assert!(listing.ends_with("\nrules: markban about\n"), "{listing}");
    let listing = ok(dir.path(), &["ls", "--lane", "dev"]);
    assert!(
        listing.ends_with("\nrules: markban about -l dev\n"),
        "{listing}"
    );
    let archived = ok(dir.path(), &["ls", "--archived"]);
    assert!(!archived.contains("rules:"), "{archived}");

    // Remove, with and without a lane; errors are one line.
    let missing = mb(dir.path(), &["rule", "rm", "nope"]);
    assert_eq!(missing.code, 1);
    assert_eq!(
        missing.stderr,
        "error: no board rule 'nope'; rules: 'Split cards are done.'\n"
    );
    ok(dir.path(), &["rule", "rm", "Dev rule", "-l", "dev"]);
    ok(
        dir.path(),
        &["rule", "rm", "Design: goes to Done.", "-l", "design"],
    );
    // only the board has rules now: the hint stays for any lane filter
    let listing = ok(dir.path(), &["ls", "--lane", "dev"]);
    assert!(
        listing.ends_with("\nrules: markban about -l dev\n"),
        "{listing}"
    );
    ok(dir.path(), &["rule", "rm", "Split cards are done."]);
    assert_eq!(read(dir.path(), "board.md"), before);
    assert!(!ok(dir.path(), &["ls"]).contains("rules:"));
    assert_eq!(
        mb(dir.path(), &["rule", "add", ""]).stderr,
        "error: rule text must not be empty\n"
    );
}

#[test]
fn docs_list_show_search_and_the_ls_hint() {
    let dir = init_board();
    assert_eq!(ok(dir.path(), &["docs"]), "");
    assert!(!ok(dir.path(), &["ls"]).contains("docs:"));
    ok(dir.path(), &["add", "Refund"]);
    assert_eq!(
        ok(
            dir.path(),
            &[
                "doc",
                "add",
                "Business rules",
                "-d",
                "## Refunds\n\nSee [Refund](../cards/refund.md)."
            ]
        ),
        "business-rules\n"
    );
    assert_eq!(
        ok(dir.path(), &["doc", "add", "Glossary", "--top"]),
        "glossary\n"
    );
    assert_eq!(
        ok(dir.path(), &["docs"]),
        "glossary  Glossary\nbusiness-rules  Business rules\n"
    );
    assert_eq!(
        ok(dir.path(), &["doc", "business-rules"]),
        "business-rules  Business rules\n\n## Refunds\n\nSee [Refund](../cards/refund.md).\n"
    );
    let json: serde_json::Value =
        serde_json::from_str(&ok(dir.path(), &["doc", "business-rules", "--json"])).unwrap();
    assert_eq!(json["title"], "Business rules");
    assert_eq!(json["references"][0]["id"], "refund");
    // A card shows where it is referenced.
    ok(
        dir.path(),
        &[
            "doc",
            "edit",
            "glossary",
            "--append",
            "[x](../cards/refund.md)",
        ],
    );
    assert_eq!(
        ok(dir.path(), &["show", "refund"]),
        "refund  Refund\ncolumn: todo\n\nReferenced in:\ndoc glossary  Glossary\ndoc business-rules  Business rules \u{203a} Refunds\n"
    );
    assert_eq!(
        ok(dir.path(), &["search", "refunds"]),
        "1 hit(s)\ndoc business-rules  Business rules \u{203a} Refunds\n  :1: ## Refunds\n"
    );
    assert!(
        ok(dir.path(), &["ls"]).ends_with("\ndocs: markban docs\n"),
        "hint"
    );
    // Moving, removing and the errors.
    assert_eq!(
        ok(
            dir.path(),
            &["doc", "mv", "glossary", "--after", "business-rules"]
        ),
        "glossary\n"
    );
    assert_eq!(
        ok(dir.path(), &["docs"]),
        "business-rules  Business rules\nglossary  Glossary\n"
    );
    let bad = mb(dir.path(), &["doc", "nope"]);
    assert_eq!(bad.code, 1);
    assert!(
        bad.stderr.starts_with("error: no doc 'nope'"),
        "{}",
        bad.stderr
    );
    assert_eq!(ok(dir.path(), &["doc", "rm", "glossary"]), "glossary\n");
    assert_eq!(mb(dir.path(), &["doc"]).code, 2);
}

#[test]
fn nested_docs_list_show_add_and_move() {
    let dir = init_board();
    ok(dir.path(), &["doc", "add", "Order module", "--id", "order"]);
    ok(
        dir.path(),
        &[
            "doc",
            "add",
            "Order cart",
            "--parent",
            "order",
            "-d",
            "Cart text.",
        ],
    );
    ok(
        dir.path(),
        &["doc", "add", "Order lines", "--parent", "order", "--top"],
    );
    ok(dir.path(), &["doc", "add", "Glossary"]);
    assert_eq!(
        ok(dir.path(), &["docs"]),
        "order  Order module\n  order-lines  Order lines\n  order-cart  Order cart\nglossary  Glossary\n"
    );
    assert_eq!(
        ok(dir.path(), &["doc", "order-cart"]),
        "order-cart  Order cart\nPath: Order module \u{203a} Order cart\n\nCart text.\n"
    );
    assert_eq!(
        ok(dir.path(), &["doc", "order"]),
        "order  Order module\n\nChildren:\norder-lines  Order lines\norder-cart  Order cart\n"
    );
    let json: serde_json::Value =
        serde_json::from_str(&ok(dir.path(), &["doc", "order-cart", "--json"])).unwrap();
    assert_eq!(json["parent"], "order");
    assert_eq!(json["ancestors"][0]["id"], "order");
    // Move under another doc, back to the root, and the errors.
    assert_eq!(
        ok(
            dir.path(),
            &["doc", "mv", "glossary", "--parent", "order-cart"]
        ),
        "glossary\n"
    );
    assert_eq!(
        ok(dir.path(), &["docs"]),
        "order  Order module\n  order-lines  Order lines\n  order-cart  Order cart\n    glossary  Glossary\n"
    );
    let cycle = mb(dir.path(), &["doc", "mv", "order", "--parent", "glossary"]);
    assert_eq!(cycle.code, 1);
    assert!(
        cycle.stderr.contains("would make a cycle"),
        "{}",
        cycle.stderr
    );
    let busy = mb(dir.path(), &["doc", "rm", "order"]);
    assert_eq!(busy.code, 1);
    assert!(
        busy.stderr.contains("still has child docs"),
        "{}",
        busy.stderr
    );
    assert_eq!(mb(dir.path(), &["doc", "mv", "order"]).code, 1);
    assert_eq!(
        mb(
            dir.path(),
            &["doc", "mv", "glossary", "--root", "--parent", "order"]
        )
        .code,
        2
    );
    ok(dir.path(), &["doc", "mv", "glossary", "--root", "--top"]);
    assert_eq!(
        ok(dir.path(), &["docs"]),
        "glossary  Glossary\norder  Order module\n  order-lines  Order lines\n  order-cart  Order cart\n"
    );
}
