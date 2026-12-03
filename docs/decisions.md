# Decisions

Decisions taken, newest first, each with its reason. Open decisions at the bottom are the developer's to settle.

## Taken

### 2026-11-30: Docs are `docs/<id>.md` files, linked with plain relative Markdown links

Product scope, business rules and working agreements need a home inside the board: before, they lived in
chat, in archived card descriptions or in repo files next to the board, where agents did not find them.

- **One file per doc in an optional `docs/`**, the same shape as a card (frontmatter `title`, optional `order`,
  free Markdown body), so the parser, the lossless writer, `order` positions and the one-file-per-change rule
  carry over. No fixed kinds: "scope" or "rules" are just docs.
- **References are ordinary relative links** (`../cards/<id>.md`, `../docs/<id>.md#heading`), not a new
  syntax, so they work on a git host and in any editor. Broken links are a warning (`W007`), never an error: a
  doc never makes a board invalid, and older tools keep `docs/` untouched. The format stays 0.1.
- **Key docs and "Referenced in" are derived on read**, never stored (the files are the truth). The body of
  `board.md` names the key docs by linking to them, which also makes it the agent's starting point.
- **The UI was settled first as a FigCraft mock-up** (Board | Docs switch, key-doc pills, docs list and page with
  card chips, "Referenced in" in the card dialog, doc hits in search, phone list and page).

### 2026-11-30: Cards are work; board and lane rules are a `rules:` list in board.md

An agent that split a design card into build cards left the design card behind with only rules in it and no open
task; it would not move it to Done ("it's not a task"), so it sat in the backlog. The board had no place for
how it is used and no way for an agent to find that. Decision: a card is always work, so there is no rule-card
type. The rules live in the frontmatter of `board.md` as `rules:` (a list, one line per rule), one list for the
board and one per lane, read with `markban about` and changed with `rule.add` / `rule.remove`. Rejected: a
rule-card type (a card that is never done breaks the board's meaning and every "what is open" query);
multi-line rule text (it needs a block scalar, which breaks the strict line-based subset and costs tokens: a
rule that needs paragraphs is documentation, and belongs in the project's docs with a link from the card).
`rule.remove` matches the exact text instead of a number, because a number hits the wrong rule when someone
edits the list at the same time. The format version stays 0.1: the key is optional and older tools preserve it
as an unknown key. Product rules (principles, acceptance criteria) stay in the project's docs, not on the board.

### 2026-11-30: Labels, `for`, change dots and History in the viewer

- **`labels` is a comma list in one plain value** because the frontmatter subset has no card lists. Items are
  split, trimmed, deduplicated; a label never holds a comma. Additive, so the format stays 0.1 and older tools
  keep the key as an unknown one.
- **`for` points at a lane**, so the badge reuses lane names and colours and `W006` can check it. Removing a lane
  removes the `for` key of cards meant for it.
- **A label's colour is derived from its text**: FNV-1a (64 bit, not std's randomized hasher) of the label
  modulo the 7 named lane colours (`markban_core::label::label_color`). The same label has the same colour on
  every board and in every tool, with nothing stored.
- **"Changed since you last looked" is per browser by design**: the viewer is read-only and has no users, so the
  seen state lives in `localStorage`, never in the board. The fingerprint is a hash of the card file's content
  (FNV-1a), not a modification time, because a git checkout resets mtimes. A card counts as seen only when its
  dialog is opened, so an idle visit or a scroll loses nothing.
- **History comes from git** because the files are the truth and the hosted viewer already reads a git checkout;
  commits are the record of who changed what. A board outside a git work tree shows no History button, never an
  error. The hosted clone keeps the last 200 commits (was 1), the most History lists; the oldest commit of a
  shallow clone is left out because it would show the whole board as added. Card titles in an entry come from the
  patch, falling back to the current title.

### 2026-11-30: Swimlanes are a `lane:` key on the card and a `lanes:` list in `board.md`

Lanes group cards across all columns (per theme, team or urgency). A card's lane is the optional frontmatter
key `lane: <id>`; `board.md` lists the lanes like the columns (`lanes:` with `id` and `name`, list order is
display order). Chosen over a section per lane in `board.md` or a directory per lane because format B's core
property holds: moving a card to another lane touches that one card file. Lanes do not change ordering: `order`
still sorts a whole column, so positions, anchors and `W002` work as before and a viewer simply groups a
column's cards by lane. An unknown lane is a warning (`W004`), not an error, and such a card shows under "No
lane": a 0.1 tool that ignores lanes still sees a valid board, and a removed lane never makes a board invalid
(`lane.remove` still refuses while cards use it, unless `move_to`). The format version stays 0.1, like for
`archived`: the keys are optional and older tools preserve them. WIP limits per lane stay out of scope.

### 2026-11-30: Releases follow SemVer, one version, a minor per finished milestone

The software has one version for all crates (the workspace version), released as the tag `vX.Y.Z` on `main`.
Before 1.0 a minor carries features and breaking changes to the CLI, its JSON, the server API or command
parameters; a patch carries fixes only. A finished milestone ships as a minor and a noticeable fix as a patch,
with no fixed calendar: the project moves in milestones, so a calendar would ship empty releases or hold back
finished ones. The board format keeps its own version (`markban:`), because a board file must say which rules
it follows independently of the tool that wrote it. User-visible changes go under `## Unreleased` in
`CHANGELOG.md` in the same commit; `scripts/release.sh` dates that section, bumps the version and tags, and
the release notes on GitHub are that section. The npm packages stay private and unversioned until they are
published. Steps: `docs/releasing.md`.

### 2026-11-22: Search is a linear scan in core, no index

`markban search` reads the parsed board and scans it: card ids, titles, descriptions, column ids and names,
and the board title and description. A board is bounded (a server refuses runs past 5000 cards or 256 KiB per
card) and typical boards are hundreds of cards, so the scan is milliseconds — an index would add a derived
store to keep fresh, startup cost and a second thing that can drift from the files, to win nothing at this
scale. The files stay the only truth. Terms are literal, case-insensitive substrings, all of them required
(AND); no regex or wildcards, because a pattern language buys little for an agent and costs crash-safety and
determinism. Archived cards are hits like any other, marked `(archived)`: search is how archived work stays
findable — that is why cards are archived rather than deleted. One implementation in `markban-core`, exposed
by the CLI (local scan), the server (`GET …/search?q=`) and the WASM package.

### 2026-11-22: Archiving is a status in the card's frontmatter, not a directory

Boards fill up with finished work; the archive is the optional key `archived: true` in `cards/<id>.md`.
Chosen over an `archive/` directory because format B's core property is that every card change touches one
card file: a move would break that, split the id namespace across two directories (a new card could take a
parked id) and lose the card's column and order. The removal experiment of 2026-11-21 measured restoring a
removed card, not a status, so its verdict stands: removal stays deletion. An archived card keeps a valid
`column` — no exception on E007 — so a 0.1 tool that ignores `archived` still sees a valid board and treats
the card as active, which is harmless; `column.remove` therefore counts archived cards and moves them with
`move_to`, refusing without it ("column done still has 3 cards (2 archived); pass move_to"), and an
unarchive to a removed column cannot happen. No date in the value: git history and the server log already
record when; any value other than `true` is `W003` and the card counts as active. The format version stays
0.1.

### 2026-11-21: The server has fixed resource limits and a bounded, clipped log

A security review found that one client could exhaust the server: an unbounded log read whole on every
`GET /log`, bodies read before authentication, waiting runs holding blocking threads, and boards without size
limits. The server now authenticates from the headers before the body, admits at most 64 requests at once
(503 beyond, at once rather than queued, so clients back off) with a 30 s request and 10 s header timeout,
waits for a board on the async side, and refuses runs past 5000 cards per board or 256 KiB per card file
(checked by `fs::run_guarded` before anything is written). All limits are flags with these defaults. The log
is an audit trail, not a backup: text fields over 2 KiB are clipped, the file rotates at 16 MiB keeping one
previous file, and reads go backwards from the end. Partial runs are logged too; a failed log write still
answers success with `"log":"failed"`, because the board has changed and a retry would apply twice. Removing a
board moves it to `removed/` instead of deleting it. `GET /healthz` is unauthenticated for health checks.

### 2026-11-21: The server API lives in its own crate, `markban-server`, served by `markban serve`

The API is a small axum router in `markban-server` (the axum 0.8 that Dioxus fullstack already pulls in), and
the `markban` binary serves it. Putting it inside `markban-app` would make the CLI depend on the Dioxus viewer
(the wrong direction) and would need `dx` and a WASM build to test the access rules; as a plain library the
CLI's remote-mode tests run a real server in-process on an ephemeral port. Milestone 9 mounts the same router
in the viewer, which already uses the crate for its `Host` check. Admin commands edit `access.toml` on disk
and never go over HTTP; the `admin` flag is stored for the browser administration of milestone 9.

### 2026-11-21: A markban server for live, shared boards without git

Agents struggle with abstractions such as git workflows and external trackers. `markban serve` hosts several
boards; agents and people use the same CLI commands against it by setting `MARKBAN_URL` and `MARKBAN_TOKEN`,
and the browser UI sends the same commands. The board's Markdown files stay the database, on the server.
Conflicts reduce to clear errors because the server runs commands one at a time with the existing lock and
compare-and-swap, and commands carry intent ("move card X to Done") rather than diffs. Each user or agent has
a token that lists the boards it may see. An append-only log per board records who ran which command. Local
mode (a board directory in a repository, edited with git) stays fully supported. This revises "the viewer is
read-only": the viewer gains editing, through commands only.

### 2026-11-21: Format B, per-card frontmatter carries column and order

Measured in `research/format-experiments` against an index in `board.md` (A) and a single file (C). With
several writers, A and C lose updates because every change touches `board.md` (40% and 60% lost with four
naive writers in a shared directory; 98% and 97% of four-branch git merges conflict, and `merge=union` leaves
92% and 88% of boards invalid). B lost 0.3% and had no git conflicts at all, because every card change touches
one card file. Haiku agents solved all seven tasks correctly in every format with similar token use; reading
the whole board is cheapest in A, so `markban ls` gives agents that compact listing on top of B.

### 2026-11-21: `order` is a decimal number with an id-derived offset

Agents can compute a number between two neighbours by hand (1000 and 2000 give 1500; decimals are allowed, so
no renumbering). The residual loss in B came from two writers inserting into the same gap and picking the same
number; tools now add a small offset derived from the card id, deterministic and distinct per card. Chosen over
string keys (fractional indexing) because those are hard for an agent to compute by hand.

### 2026-11-21: Card ids are title slugs, created with create-new semantics

A counter (`0042-...`) needs a scan for the highest number and collides when two agents create at once. A slug
of the title, with `-2` on collision and a create-new write, fails loudly instead.

### 2026-11-21: Removing a card deletes its file

Git is the undo. In the experiment, restoring a deleted card from git cost an agent less than restoring one
from `archive/` (8.6k against 9.6k tokens of context, 5 against 8 tool calls). `archive/` stays reserved.

### 2026-11-21: Both collaboration modes are supported

One shared directory (the viewer watches it) and git branches per agent both work with format B. The CLI writes
atomically and re-reads before replacing a file (compare and swap).

### 2026-11-21: Agents are the only writers in iteration 1; the viewer is read-only

Agents create and manage cards and columns. People watch the board in a viewer and decide. Whether the viewer
gets editing later is a separate decision; an editor would send the same commands as the CLI.

### 2026-11-21: Viewer is Dioxus fullstack in the browser

The board must be viewable on any device, later including phones. A browser page served next to the board
directory does that with nothing to install. This deliberately departs from 3DCraft's "native window, no
webview" rule: all code stays Rust (server plus WASM), but rendering is DOM/CSS. Dioxus desktop was rejected
(a system webview, and it needs `webkit2gtk-4.1`). Pinned at Dioxus 0.7.10, matching the installed `dx`.

### 2026-11-21: The Markdown files are the database

The developer confirmed: the board's Markdown files are the database. There is no separate store of record.

A read-only viewer of one board needs none: parsing a board takes microseconds and an in-memory snapshot
rebuilt on each file change is correct by construction. The requested combination of sqlx and Turso does not
exist today: sqlx speaks C SQLite only, Turso (`turso` crate) has its own async API, and the only adapter
(`sqlx-turso` 0.1.0-alpha.1) is an unmaintained-looking alpha. When a database earns its place (search across
boards, users, an activity log), it is a derived, disposable index; the choice between `turso` directly and
`sqlx` with SQLite is made then.

### 2026-11-21: Adopt the 3DCraft principles

Built with and for AI; everything is a command; the files are the truth; never crash; tests are the gate;
determinism; platform, not applications. Adopted as principles, without 3DCraft's process weight. See
`AGENTS.md` § 3.

### 2026-12-01: Docs nest with an optional `parent`, the files stay flat

A scope doc needs pages under it that refine it (an *Order module* with *Order cart* and *Order lines*), to any depth.

- **An optional `parent: <doc id>` key**; `docs/<id>.md` stays one flat directory. The tree is derived on read, never
  stored elsewhere. `order` now sorts siblings; the docs list is the tree, depth-first.
- **Subdirectories (`docs/order/cart.md`) were rejected**: moving a page would move its file, which breaks every
  link to it, contradicts "never rename a doc id", and changes link resolution, ids and `W008`.
- **A bad `parent` (missing, itself, a cycle) is warning `W009`** and the doc is listed at top level, like `W007` and
  `W008`: a doc never makes a board invalid. The format stays 0.1 (older tools keep the key as an unknown one).
- **`doc.move` and `doc.remove` guard the tree**: a doc cannot move under itself or a descendant, and a doc with
  child docs cannot be removed until they are moved or removed.

### 2026-12-03: `markban view` embeds the viewer and unpacks it once

One command should open the viewer in any repository, without Docker or dx.

- **The `markban` release binary carries the viewer.** `markban-app` is also a library (`markban_app::local`);
  `markban-cli` links it behind the cargo feature `viewer`, so a plain build and CI clippy need no web bundle. The
  bundle (the output of `dx build -p markban-app --release --web`, directory `public/`) is compiled in with
  `include_dir` from `MARKBAN_VIEWER_DIST`; the release workflow builds it once and every target embeds it.
  Without the feature, `markban view` says the build has no viewer.
- **Served from a directory, not from memory.** Dioxus 0.7.10 reads `index.html` and the assets from
  `DIOXUS_PUBLIC_PATH` (default `public/` next to the executable) and keeps its `IndexHtml` type private, so there is
  no way to hand it the bundle in memory. The first run unpacks the bundle to `<cache>/markban/viewer/<version>-<hash>`
  and the process starts itself again with that variable (on Unix `exec`, same PID; elsewhere a child). Setting the
  variable in-process needs `unsafe`, which the workspace forbids.
- **Hashed asset paths come from the directory too.** `dx` patches the hashed `asset!` paths into the binary it
  bundles; a plain cargo build keeps a placeholder. The viewer therefore looks `main.css`, `theme.js` and the other
  head assets up in `<public>/assets` first (`markban_app::local::bundled_url`) and uses `asset!` otherwise.
- **Local means loopback, no password, no git.** It binds `127.0.0.1` only and accepts the hosts `localhost`,
  `127.0.0.1` and `[::1]` on any port, ignoring `MARKBAN_ALLOWED_HOSTS`. A busy port is an error with the
  `--port` hint; no other port is picked silently, so the printed address is the one you asked for.

## Open

- None for iteration 1.
