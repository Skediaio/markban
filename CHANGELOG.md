# Changelog

All notable changes to markban, newest first. The software follows [Semantic Versioning](https://semver.org);
the board format has its own version (`markban:` in `board.md`, see [`spec/SPEC.md`](spec/SPEC.md)). How a
release is made: [`docs/releasing.md`](docs/releasing.md).

## Unreleased

## [0.13.0] - 2026-12-03

### Added
- `markban view [DIR] [--port N] [--no-open]`: opens the read-only viewer for a board in the browser on
  `127.0.0.1` (default port 8080), with live refresh. The viewer is inside the released `markban` binary (no
  Docker, no dx); a build from source without the `viewer` feature says so and exits.
- Viewer: images embedded with a path relative to the card or doc file (`![x](../assets/x.png)`) show. The
  viewer serves image files inside the board directory at `/board-files/<path>`, behind the login, up to
  10 MiB; everything else, paths that leave the board and remote images stay refused or dropped.

### Changed
- Viewer: the board page no longer repeats the board title and description above the board, and the pill of
  the lane a card is for shows only the lane name (no icon, no "For:").

### Fixed
- Viewer: search results refresh when the board changes under an active query.

## [0.12.1] - 2026-12-01

### Fixed
- CLI: text options (`--append`, `--description`/`-d`, `--body`, `--title`) accept a value that starts with `-`,
  so `markban edit <id> --append "- 2026-12-01: ..."` adds a list line instead of failing as an unknown option.

## [0.12.0] - 2026-12-01

### Added

- Viewer: a link to a doc renders as a chip (doc icon, title, and the parent doc when it has one), like card links.
- Viewer: on a phone a doc's breadcrumb with more than two parents shows `first › … › last`.

### Changed

- Viewer: the docs list is a foldable tree of one-line rows (no cards or excerpts) with guide lines, a count of
  hidden docs on folded rows and a chevron per parent. Only the path to the open doc is unfolded by default; the
  viewer's own folding is remembered per browser (`localStorage`), never written to the board.

## [0.11.0] - 2026-12-01

### Added

- Nested docs: an optional `parent: <doc id>` key nests a doc under another, to any depth (files stay flat in
  `docs/`). The docs list is a tree; `order` sorts siblings. `doc.add` and `doc.move` take `parent` (`""` moves to top
  level), `doc.remove` refuses a doc with child docs, warning `W009` for a missing, self or cyclic `parent`. CLI:
  `markban docs` indents children, `markban doc <id>` prints `Path:` and `Children:`, `doc add --parent`,
  `doc mv --parent | --root`. Viewer: the Docs list is an indented tree, with a breadcrumb above the doc title and a
  "Pages" list of child docs under the body. Format version stays 0.1.

### Fixed

- Doc excerpts drop a leading list or quote marker (`- `, `1. `, `> `).

## [0.10.0] - 2026-11-30

### Added

- Board docs: optional `docs/<id>.md` files for product scope, business rules and working agreements
  (frontmatter `title`, optional `order`, free Markdown), linked to cards and to each other with plain relative
  Markdown links (`../cards/<id>.md`, `../docs/<id>.md#heading`). New commands `doc.add`, `doc.edit`, `doc.move`,
  `doc.remove`; CLI `markban docs`, `markban doc <id>` and `markban doc add|edit|mv|rm`; `show` lists where a card
  is referenced; `search` also finds docs. Warnings `W007` (link to a missing card or doc) and `W008` (bad entry
  in `docs/` or a doc without title). Format version stays 0.1 (additive).
- Viewer: a Board | Docs switch, key-doc pills under the board description, a Docs view (list and page) where links
  to cards show as chips with their column and lane colour, "Referenced in" in the card dialog, and doc hits in
  search.

## [0.9.0] - 2026-11-30

### Added

- Board and lane rules: an optional `rules:` list in `board.md` (and `rules:` under a lane), the commands
  `rule.add` and `rule.remove`, and the CLI `markban about [-l LANE]`, `markban rule add|rm "text" [-l LANE]`.
  `markban ls` ends with `rules: markban about` when there are rules, and `ls --json` carries `rules`. A card
  whose work is split into other cards is done: the rules are where a board says so. Format version stays 0.1
  (additive). The viewer shows them in a Rules dialog; on a phone the topbar buttons show only their icon, so they fit on one row.

## [0.8.0] - 2026-11-30

### Added

- Card keys `labels` (comma-separated short labels, `labels: TP, Billing`) and `for` (a lane id: the lane a card
  is meant for), with warning `W006` for a `for` that is not a lane. `card.add` and `card.edit` take `labels`
  and `for`; the CLI gets `--label` (repeatable), `--for`, `--no-labels` and `--no-for`, `ls --label X`, and
  `ls`/`show` print them. Format version stays 0.1 (additive). `labels` and `for` appear in `ls --json` and
  `show --json`.
- Viewer: label chips on cards and in the card dialog (colour derived from the label text, the same on every
  board) and a "For: <lane>" pill in that lane's colour.
- Viewer: cards changed since you last looked get a dot; a header button "N changed" filters to them and "Mark
  all seen" clears them. A card counts as seen only when its dialog is opened. Kept per browser, nothing is
  written to the board.
- Viewer: a "History" button (when the board is in a git work tree) lists the commits of the last 30 days
  grouped by day, with what each did to the cards (added, moved, lane, archived, edited); a card's dialog lists
  its own history. The hosted viewer now keeps the last 200 commits of the repository instead of one.

## [0.7.5] - 2026-11-30

### Fixed

- Viewer: "Show less" keeps its button where it was on screen, and focused, instead of leaving the board
  scrolled to where the long cell used to end.

## [0.7.4] - 2026-11-30

### Fixed

- Viewer: a board with lanes snaps sideways to a column edge again, with a touchpad, wheel or finger as well
  as after a mouse drag (just right of the lane labels; on phones, one column at a time).

## [0.7.3] - 2026-11-30

### Changed

- Viewer: headings inside a card are section-sized, so they stay below the dialog title.

## [0.7.2] - 2026-11-30

### Fixed

- Viewer: the card dialog opens above the sticky lane headers and labels; long card ids wrap; pills in the
  card dialog and search hits never break inside; on phones a laned board shows each lane's label as a slim
  heading above its row and columns at most of the screen width.

## [0.7.1] - 2026-11-30

### Fixed

- Viewer: a board with lanes can be dragged up and down as well as sideways; its scrollbars sit on the window
  edges; the corner above the lane labels masks them, so a label no longer slides over the column headers.

## [0.7.0] - 2026-11-30

### Added

- Viewer: a lane cell shows at most 3 cards; "Show N more" opens that cell, "Show less" folds it again.

## [0.6.0] - 2026-11-30

### Added

- Viewer: a light/dark/system switch in the top bar, remembered per browser (`localStorage`, never written
  to the board).

## [0.5.3] - 2026-11-30

### Fixed

- Viewer: a board with lanes fills the screen and is the only thing that scrolls (no second page
  scrollbar); the lane name stays in view while scrolling through a tall lane; thinner scrollbars.

## [0.5.2] - 2026-11-30

### Fixed

- Viewer: lane labels cover their whole row, so cards no longer show through them while scrolling sideways;
  cells keep their natural height and an empty cell drops its tint, so sparse lanes stay light.

## [0.5.1] - 2026-11-30

### Fixed

- Viewer: lane cells now take their lane's colour (the class was written literally, so cells stayed neutral).

## [0.5.0] - 2026-11-30

## [0.4.0] - 2026-11-30

### Added

- Swimlanes: an optional `lanes:` list in `board.md` and a `lane:` key on cards (format 0.1, optional keys),
  the commands `lane.add`, `lane.rename`, `lane.move`, `lane.remove` and a `lane` parameter on `card.add` and
  `card.move`, warning `W004` for an unknown card lane, and in the CLI `markban lane add|rename|mv|rm`,
  `add -l`, `mv -l` / `--no-lane` and `ls --lane`. Example: `examples/lanes-board`.
- Lane colours: optional `color` per lane (blue, violet, amber, green, red, teal, slate; default by position),
  warning `W005` for another value, `lane.color`, `lane.add` with `color`, `markban lane color` and
  `lane add --color`. The viewer tints each lane row.

## [0.3.0] - 2026-11-30

### Changed

- Viewer: new look in light and dark (follows the system setting): a navy dark theme, rounded cards with a
  soft shadow, pill counts and badges, a search field with an icon, a brand bar with the logout button, and a
  card dialog that shows the column as a pill next to the card id. Behaviour is unchanged.

### Added

- Release process: this changelog, `docs/releasing.md` and `scripts/release.sh`. The viewer image is also
  tagged with the release version.
- Roadmap: undecided ideas (human gates, human attention, visual labels, swimlanes, WIP limits).

## [0.2.0] - 2026-11-22

### Added

- Card archive: the frontmatter key `archived: true`, commands `card.archive` and `card.unarchive`,
  `markban archive|unarchive`, `markban ls --archived`, warning `W003`. Archived cards are hidden by default
  in the CLI, the viewer ("Show archived") and the packages.
- Search: `markban search` (local and remote), `GET …/search?q=` on the server, a search box in the viewer
  and a search API in `@markban/core`.
- Viewer: drag the board sideways with the mouse, glide and ease to the nearest column edge.
- Agent skill: agents handle git for people who do not, pull before every change and resolve card conflicts.

### Fixed

- Viewer: GitHub-style tables and strikethrough in cards, no mid-word breaks in tables, a wider card dialog.

## [0.1.0] - 2026-11-21

First release.

### Added

- Format spec v0.1 (format B: one Markdown file per card, column and order in its frontmatter) and an example
  board.
- `markban-core`: lossless parse and write, `check`, commands with atomic compare-and-swap writes.
- `markban` CLI: `ls`, `show`, sugar commands, `run`, `check`, exit codes for locked boards and partial writes.
- `markban serve`: several boards, access per user, a command API and a log; CLI remote mode.
- Read-only viewer (Dioxus fullstack): live refresh, card detail, syntax-highlighted code, a shared password,
  a board synced from git, a container image.
- Packages: `@markban/core` (WASM), `remark-markban`, `@markban/svelte` with a Vite plugin.
- Release binaries for Linux, macOS and Windows and a one-line install for the CLI and the agent skill.

[0.13.0]: https://github.com/Skediaio/markban/compare/v0.12.1...v0.13.0
[0.12.1]: https://github.com/Skediaio/markban/compare/v0.12.0...v0.12.1
[0.12.0]: https://github.com/Skediaio/markban/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/Skediaio/markban/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/Skediaio/markban/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/Skediaio/markban/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/Skediaio/markban/compare/v0.7.5...v0.8.0
[0.7.5]: https://github.com/Skediaio/markban/compare/v0.7.4...v0.7.5
[0.7.4]: https://github.com/Skediaio/markban/compare/v0.7.3...v0.7.4
[0.7.3]: https://github.com/Skediaio/markban/compare/v0.7.2...v0.7.3
[0.7.2]: https://github.com/Skediaio/markban/compare/v0.7.1...v0.7.2
[0.7.1]: https://github.com/Skediaio/markban/compare/v0.7.0...v0.7.1
[0.7.0]: https://github.com/Skediaio/markban/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/Skediaio/markban/compare/v0.5.3...v0.6.0
[0.5.3]: https://github.com/Skediaio/markban/compare/v0.5.2...v0.5.3
[0.5.2]: https://github.com/Skediaio/markban/compare/v0.5.1...v0.5.2
[0.5.1]: https://github.com/Skediaio/markban/compare/v0.5.0...v0.5.1
[0.5.0]: https://github.com/Skediaio/markban/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/Skediaio/markban/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/Skediaio/markban/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/Skediaio/markban/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/Skediaio/markban/releases/tag/v0.1.0
