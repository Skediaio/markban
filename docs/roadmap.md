# Roadmap

## Current focus

Iteration 1: agents run a board through `markban`, people watch it in a read-only viewer.

| # | Milestone | Status |
|---|---|---|
| 0 | Principles, decisions, format experiments | Done 2026-11-21 |
| 1 | Spec v0.1 and example board | Done 2026-11-21 |
| 2 | Workspace, lints, `cargo xtask ci` | Done 2026-11-21 |
| 3 | Core: lossless parse and write, `check` | Done 2026-11-21 |
| 4 | Core: commands, atomic writes with compare and swap, panic hunt | Done 2026-11-21 |
| 5 | CLI: `ls`, `show`, sugar commands, `run`, `check` | Done 2026-11-21 |
| 6 | Viewer: Dioxus fullstack, columns and cards, live refresh, card detail | Done 2026-11-21 |

## Next

| # | Milestone | Status |
|---|---|---|
| 7 | Plugins: `@markban/core` (WASM), `remark-markban` | In progress |
| 8 | Server: `markban serve`, several boards, tokens with board access, command API, log; CLI remote mode | Done 2026-11-21; security hardening (limits, log rotation, auth before body, `board remove`, `/healthz`, `--token-file`) done 2026-11-21 |
| 9 | Viewer: board list, login, editing in the browser (move, add, edit) | Open |
| 10 | `@markban/svelte`, Vite plugin, SvelteKit + mdsvex example | Done 2026-11-21 (live reload of the dev server not yet checked in a real browser) |
| 11 | Agent skill for local and server mode | Open |
| 12 | `undo`, format v0.2 (assignee, labels, extra keys shown as chips) | Open |
| 13 | Viewer hosting: one shared password, board from a git repository, Dockerfile | Done 2026-11-21 |
| 14 | Viewer: syntax highlighting of fenced code in cards (server-side, syntect) | Done 2026-11-21 |
| 15 | Release binaries and one-line install (CLI + skill) | Done 2026-11-21 |
| 16 | Card archive: `archived` frontmatter key, `card.archive`/`card.unarchive`, hidden by default in CLI, viewer (read-only "Show archived" toggle) and packages | Done 2026-11-22 |
| 17 | Search: linear scan in core, `markban search` (local + remote), viewer search box, `@markban/core` API | Done 2026-11-22 |
| 18 | Viewer restyle: new palette, light and dark | Done 2026-11-30 (v0.3.0) |
| 19 | Release process: SemVer, `CHANGELOG.md`, `scripts/release.sh`, versioned viewer image | Done 2026-11-30 |
| 20 | Swimlanes: `lanes:` in `board.md`, `lane:` on cards, `W004`, `lane.*` commands, CLI, viewer rows | Done 2026-11-30 (v0.4.0); `@markban/svelte` does not draw lanes yet |
| 21 | Board and lane rules: `rules:` in `board.md`, `rule.add`/`rule.remove`, `markban about`, hint at the end of `ls` | Done 2026-11-30; the viewer shows them in a Rules panel, `check` does not warn about them |
| 22 | Board docs: `docs/<id>.md`, links to cards, W007/W008, `doc.*` commands, `markban docs`/`doc`, viewer Docs view | Done 2026-11-30 (open: `@markban/svelte` and `remark-markban` do not render docs yet; viewer History does not list doc changes) |
| 23 | Nested docs: `parent:` on a doc, W009, `parent` on `doc.add`/`doc.move`, tree in `markban docs`/`doc`, viewer tree, breadcrumb and Pages list | Done 2026-12-01 (v0.11.0) |
| 24 | Viewer docs list as a foldable tree (chevrons, guide lines, descendant counts, fold state per browser), doc links as chips, short breadcrumb on phones | Done 2026-12-01 |
| 25 | `markban view`: the viewer inside the release binary (feature `viewer`), opens on `127.0.0.1` | Done 2026-12-03 (open: macOS and Windows builds and browser opening not checked on those systems) |
| 26 | Viewer: images embedded by a path relative to the card or doc (`/board-files/<path>`, images only, inside the board, behind the login), also in `markban view` | Done 2026-12-03 |

## Open

- `@markban/svelte`: check Escape, focus return and live reload in a real browser (tests use a simulated DOM).

- Independent review of iteration 1.
- Viewer hosting: sessions live in memory (a restart logs everyone out); without `MARKBAN_TRUST_PROXY=1`
  all clients share one failed-login counter, because the Dioxus server does not expose the peer address.
- Server: token rotation (`server user token <name>`); HTTP admin endpoints for the `admin` flag (milestone 9);
  rate limits and per-client connection limits (left to the reverse proxy); a container image and deployment
  guide (deferred until the server is deployed).

## Out of scope for iteration 1

A database, MCP, labels and other reserved card keys.

## Ideas to consider (not decided)

Optional. Each one needs a decision in `docs/decisions.md` and, for anything touching the format, a proposal in
`spec/SPEC.md` first.

- **Human gates.** A card or column that an agent may not pass without a person's confirmation. The agent stops
  and asks the person a question instead of moving the card itself. Open points: is a gate a column property
  (like "Human gate" on Spec ready and Ready for dev in a board mock-up) or a card property, who may approve,
  and how an approval is recorded (a command with the approver's name, or only a log entry).
- **Human attention required.** A way to see at a glance which cards wait for a person to read, discuss or decide,
  instead of burying those questions in an agent's chat. Possible shapes: a horizontal "Needs a human" lane across
  the top of the board, a label on the card, or both. The motivating case is an epic where an agent stopped with
  open questions for the product manager and one of them sat only in the chat. Open points: who clears the flag (the agent when it asks, the person when
  answered), whether a card can wait for several people, and whether it is the same mechanism as human gates
  above.
- **Visual labels for the viewer.** Coloured tags on cards (for example Billing, Design system, Website)
  and small status badges (blocked, P0 to P3, agent or person assigned), to see the board at a glance. Front end
  only at first: labels are read from the frontmatter and do not change the format if they reuse existing keys.
  Ties in with format v0.2 (labels, assignee) in the milestone table. Done: `labels` and `for` card keys with
  coloured chips and a "For: <lane>" pill; "changed since you last looked" dots; a History view from git (all in
  the Unreleased changelog). Still open: status badges (blocked, P0 to P3), assignee.
- **Vertical categories (swimlanes).** Built as lanes in v0.4.0 (see `docs/decisions.md`). Still open: WIP
  limits per lane, and whether a sprint is a lane or a label.
- **WIP limits.** Already mentioned as out of scope in `spec/SPEC.md`; the mock-up shows them per column
  (for example "WIP 3/4"). Decide together with swimlanes, since both change how the board is validated.
