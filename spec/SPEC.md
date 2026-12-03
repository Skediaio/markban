# Markban format — v0.1

Markban is a plain-Markdown format for kanban boards. Its goals, in order:

1. **Agents work well with it**: one small file per change, few tokens to read or write, no hidden state.
2. **Code parses it deterministically**: a strict, line-based grammar; no LLM and no full YAML parser needed.
3. **Several writers can work at once**, in one shared directory or on git branches, without conflicts.
4. **People can view it** like a Trello board.

The choices below were measured; see `research/format-experiments` and `docs/decisions.md`.

## 1. Layout

A board is a directory:

```
<board>/
  board.md          # board title, columns, optional description
  cards/
    <id>.md         # one file per card: title, column, order, description
  docs/             # optional
    <id>.md         # one file per doc: product scope, business rules, agreements (§ 10)
  .markban.lock     # optional, tool-owned: advisory lock file, never part of the board
```

`.markban.lock` is created by tools that write the board, to take turns (see § 5). It is empty, may be left
in place, should be git-ignored, and tools never report it. Symbolic links are never followed: a link in
`cards/` is ignored (W001), a `cards/` directory that is itself a link is ignored (W001) and tools refuse to
write into it, and a `board.md` that is a link counts as missing.

Each card carries its own column and position, so moving, adding, editing or removing a card changes exactly
one file. No change to a card touches `board.md`.

## 2. Frontmatter subset

Both files start with a frontmatter block: a line `---`, then key lines, then a line `---`. Markban reads a
strict subset of YAML:

- A key line is `key: value`. Keys match `[a-z][a-z0-9_]*`.
- A value is either **plain** (the rest of the line, trimmed) or **double-quoted** (`"..."` with the escapes
  `\"` and `\\`). Writers quote a value when it is empty, starts or ends with a space, starts with one of
  `` "'[]{}&*!|>%@`#,?: ``, starts with `-` and is not a decimal number, or contains `: ` or ` #`.
- `board.md` has the block keys `columns:`, `lanes:` and `rules:`, each followed by list items (see § 3).
- An empty value counts as missing. If a key appears twice, the first one counts.
- Any other line inside the block, and any key markban does not know, is preserved byte for byte.

## 3. `board.md`

```markdown
---
markban: 0.1
title: Acme sprint board
columns:
  - id: backlog
    name: Backlog
  - id: doing
    name: Doing
  - id: done
    name: Done
lanes:
  - id: design
    name: Design
  - id: dev
    name: Development
---

Optional free Markdown describing the board.
```

| Key | Required | Notes |
|---|---|---|
| `markban` | yes | Format version. This document is `0.1`. |
| `title` | yes | Board title. |
| `columns` | yes | List of columns. List order is display order. |
| `columns[].id` | yes | `[a-z0-9]+(-[a-z0-9]+)*`, unique. Cards refer to it. Never renamed. |
| `columns[].name` | yes | Display name. Rename a column by changing this. |
| `lanes` | no | List of swimlanes: horizontal rows across all columns. List order is display order. |
| `lanes[].id` | yes | Same rules as a column id, unique among lanes. Cards refer to it. Never renamed. |
| `lanes[].name` | yes | Display name. |
| `rules` | no | The board's rules: how this board is used. One item per rule, `  - <value>`, one line each, with the normal value rules (plain or double-quoted). Empty items are ignored. |
| `lanes[].rules` | no | The lane's rules, as `    rules:` followed by items `      - <value>`. Columns have no rules. |
| `lanes[].color` | no | One of `blue`, `violet`, `amber`, `green`, `red`, `teal`, `slate`. Left out: the lane takes the colour at its position in that list (first lane blue, second violet, …, wrapping). Any other value is `W005`; the lane then takes its positional colour. A viewer tints the lane's label and cells with it. |

A column or lane item starts with `  - id: <id>`; its other keys follow on lines indented by four spaces.
Unknown item keys are preserved. Everything after the closing `---` is the board description.

**Rules** say how the board is used, for example "A card whose work is split into other cards is done." or, under
a lane, "A DES card goes to Done once the design is in the file." A card is always work, so rules are not
cards. A tool inserts a missing top-level `rules:` just before `columns:` and a lane's `rules:` after the lane's
last key line; removing a list's last rule removes its `rules:` line too. The key is optional and the format
version stays `0.1`: older tools preserve it as an unknown key. Lasting product rules (principles, acceptance
criteria) belong in the board's docs (`docs/<id>.md`, § 10), which a card links to, not in `rules:`.

**Lanes** group cards across the columns, for example per theme, team or urgency. They are optional: a board
without `lanes` has no lanes and looks as before. Lanes do not change the order of a column: `order` still sorts
a whole column, and a viewer shows each lane's cards of that column in that order. Cards without a valid lane
are shown in a last row, "No lane", when the board has lanes.

## 4. Card files (`cards/<id>.md`)

The filename without `.md` is the card id: `[a-z0-9]+(-[a-z0-9]+)*`, at most 64 characters. The id is the slug
of the title at creation (lowercase ASCII letters and digits kept, every run of other characters becomes `-`,
trimmed of `-`, `card` if nothing is left); on collision
append `-2`, `-3`, …. The id never changes, even when the title does.

```markdown
---
title: Fix login timeout
column: doing
order: 2000
---

Sessions expire after 5 minutes instead of 30.
```

| Key | Required | Notes |
|---|---|---|
| `title` | yes | One line. |
| `column` | yes | A `columns[].id` of `board.md`. |
| `order` | no | Decimal number matching `-?[0-9]+(\.[0-9]+)?` (`-12`, `1500`, `1500.25`). Sort key within the column, ascending. |
| `lane` | no | A `lanes[].id` of `board.md`. Missing: the card has no lane. An id that is not a lane is `W004`; the card is shown under "No lane". |
| `labels` | no | Short labels, comma-separated in one plain value: `labels: TP, Billing`. Read by splitting on `,`, trimming, dropping empty items and duplicates (the first stays), keeping the order. A viewer shows them as chips. Commands accept at most 32 characters per label, without a comma or line break. |
| `for` | no | A `lanes[].id` of `board.md`: the lane (team) the card is meant for, for example a card in a "Needs a human" lane that waits for the Product lane. An id that is not a lane is `W006`; the card counts as not for a lane. A viewer shows a badge with the lane name in that lane's colour. |
| `archived` | no | Only `true` is valid: the card is archived — hidden from listings and viewers by default (a viewer may offer a read-only "show archived" switch), not counted for positions or `W002`. Any other value is `W003` and the card counts as active. |

Everything after the closing `---` is the description, free Markdown. Unknown keys are preserved.

**Sorting a column**: cards with an `order` ascending, ties broken by id; then cards without `order`, by id.
A card whose `order` is invalid (E008) counts as a card without `order`.

A tool that places a card at the end of a column that has cards without `order` leaves `order` out of the
card (it would otherwise sort before those cards); the card then sorts by id among the unordered ones.

An archived card keeps its `column` and `order`; `card.unarchive` puts it back exactly there. If another card took that `order` in the meantime, the two tie
(sorted by id) and `W002` warns; the tie is not repaired.

## 5. Rules for writers

These rules hold for agents editing by hand and for tools.

- **Read the board**: `markban ls` prints it in one compact listing. By hand: read `board.md`, then the
  frontmatter of each card (`grep -H '^\(title\|column\|order\):' cards/*.md`).
- **Add a card**: create `cards/<id>.md`. Never overwrite an existing file; if the id is taken, use the next
  suffix. Leave out `order` to put the card at the end of its column.
- **Move a card**: change `column` and, if the position matters, `order`. Top of a column: lower than the
  lowest order there. Between two cards: any number strictly between theirs. Decimals are fine; never
  renumber other cards.
- **Edit a card**: change `title` or the description in its file.
- **Remove a card**: delete its file. Git history is the undo.
- **Archive a card**: add `archived: true` to its frontmatter; the card keeps its `column` and `order`.
  **Unarchive**: remove that line.
- **Add, rename or reorder a column**: edit `columns` in `board.md`. Keep every `id`.
- **Put a card in a lane**: set `lane` to a lane id; remove the line to take it out of its lane. Add, rename
  or reorder lanes in `lanes` in `board.md`; remove a lane only when no card refers to it (archived cards count).
- **Remove a column**: only when no card refers to it (archived cards count); move or remove its cards first.
- **Read the rules** (`markban about [-l <lane>]`) before changing cards.
- **Finish a split card**: a card whose remaining work is split into other cards is done; move it to the done
  column. Lasting product rules go in a doc (`docs/<id>.md`, § 10), which the card links to.
- **Add or remove a rule**: edit `rules:` in `board.md` (a lane's under its item), one line per rule.
- Preserve unknown keys, lines and content. Keep line endings as they are.
- Never write a file partially: write a temporary file next to it and rename it into place.
- Tools that write take an exclusive advisory lock on `.markban.lock` in the board directory for the whole
  read, change and write cycle, so two tools never interleave. By hand, there is nothing to lock: just
  follow the rules above.
- Write in an order that keeps the board valid at every step: when a change adds columns, write `board.md`
  first; when it removes columns, write it last, after the cards moved away; when it does both, write a
  `board.md` with the union of the old and new columns first, then the cards, then the final `board.md`.

## 6. Validity

`markban check <board>` reports diagnostics with file and line. Errors make a board invalid:

| Code | Meaning |
|---|---|
| `E001` | `board.md` missing, or its frontmatter is missing or unterminated. |
| `E002` | `markban` missing, or a version this tool does not support. |
| `E003` | `title` missing (board or card). |
| `E004` | `columns` block missing; column id missing, malformed or duplicated; column name missing. |
| `E005` | Card file name is not a valid id. |
| `E006` | Card frontmatter missing or unterminated. |
| `E007` | Card `column` missing, or not a column of `board.md`. |
| `E008` | Card `order` is not a decimal number. |
| `E009` | A file is not valid UTF-8, or a quoted value is malformed. |

Warnings do not make a board invalid:

| Code | Meaning |
|---|---|
| `W001` | A file or directory in `cards/` that is not `<id>.md`, or a symbolic link (`symbolic link ignored`). `.markban.lock` is not reported. |
| `W002` | Two active cards in one column with the same `order` (ties sort by id). |
| `W003` | `archived` with a value other than `true`; the card counts as active. |
| `W004` | Card `lane` is not a lane of `board.md` (or the board has no `lanes`); the card counts as without a lane. A malformed or duplicated lane id or a lane without a name in `board.md` is `E004`. |
| `W005` | Lane `color` is not one of the named colours; the lane takes its positional colour. |
| `W006` | Card `for` is not a lane of `board.md` (or the board has no `lanes`); the card counts as not for a lane. |
| `W007` | A link in `board.md`, a card or a doc points into `cards/` or `docs/` at a card or doc that does not exist (§ 10). |
| `W008` | A file or directory in `docs/` that is not `<id>.md`, a symbolic link, or a doc without frontmatter or `title` (it is listed by its id). |
| `W009` | A doc's `parent` is not an existing doc, is the doc itself, or is part of a cycle; the doc counts as top level (§ 10). |

A viewer shows cards with an unknown column in an extra "Unsorted" column and still renders the rest.

## 7. Commands

Every change has a command in `markban-core`, reachable as `markban run` JSON lines (`{"cmd":"card.move",…}`)
and as CLI sugar. A command validates the board after the change and refuses one that would make it invalid.
Column parameters accept an id or a name (case-insensitive). Positions are anchors, never indexes.

| Command | Parameters |
|---|---|
| `board.init` | `title`, `columns` (names) |
| `card.add` | `title`, `column?` (default: first), `lane?`, `labels?`¶, `for?`¶, `description?`, `id?`, position† |
| `card.move` | `id`, `column?`, `lane?`§, position† |
| `card.edit` | `id`, `title?`, `description?`, `append?`, `labels?`¶, `for?`¶, `if_unchanged?`‡ |
| `card.remove` | `id` |
| `card.archive` | `id` |
| `card.unarchive` | `id` |
| `column.add` | `name`, `id?`, `before?` (column; default: end) |
| `column.rename` | `column`, `name` |
| `column.move` | `column`, `before?` (column; default: end) |
| `column.remove` | `column`, `move_to?` (column) |
| `lane.add` | `name`, `id?`, `color?`, `before?` (lane; default: end) |
| `lane.color` | `lane`, `color` (a named colour, or `""` to remove the key and use the positional colour) |
| `lane.rename` | `lane`, `name` |
| `lane.move` | `lane`, `before?` (lane; default: end) |
| `lane.remove` | `lane`, `move_to?` (lane) |
| `rule.add` | `text`, `lane?` (lane; default: the board's rules) |
| `rule.remove` | `text`, `lane?` (lane; default: the board's rules) |
| `doc.add` | `title`, `body?`, `id?`, `parent?` (doc), position◊ |
| `doc.edit` | `id`, `title?`, `body?`, `append?`, `if_unchanged?`‡ |
| `doc.move` | `id`, `parent?` (doc, or `""` for top level), position◊ |
| `doc.remove` | `id` |

† Position: one of `top: true`, `before: <card id>`, `after: <card id>`; default the end of the column.

¶ `labels`: a JSON array of strings (an empty array on `card.edit` removes the key); `for`: a lane id or name
(an empty string on `card.edit` removes the key). A command refuses a `for` that is not a lane and a label that is
empty, over 32 characters or holds a comma or line break. The keys are written after `lane` (or `column`).
`lane.remove` removes the `for` key of cards meant for the removed lane.

`rule.add` refuses a text that is empty, holds a line break, is longer than 300 characters or is already in that
list, and an unknown lane (the error lists the valid ones). `rule.remove` matches the exact text, never a
number, so a concurrent edit of the list cannot make it hit the wrong rule; when nothing matches, the error lists
the rules that exist. Both print `board` or the lane id as the affected id.

§ `lane`: a lane id or name (case-insensitive); an empty string takes the card out of its lane; left out, the
lane stays as it is. `card.move` with only `lane` changes the lane and keeps the card's place in its column.
Lane parameters accept an id or a name. `lane.remove` counts archived cards like `column.remove`: with
`move_to` they move to that lane, without it the command is refused with the counts.

◊ Doc position: one of `top: true`, `before: <doc id>`, `after: <doc id>`; default the end of its siblings (the docs
with the same `parent`). It sets the doc's `order` exactly as card positions do within a column; an anchor with a
different parent is refused. `doc.move` without a position but with `parent` puts the doc last under that parent.
`doc.move` refuses a `parent` that is the doc or one of its child docs, and `doc.remove` refuses a doc that still has
child docs.

‡ `if_unchanged`: the SHA-256 (64 hex digits) of the card (or doc) file as last read; `markban show --json` prints it as
`sha256`. When the card changed since, the edit is refused as contention (exit code 3) and nothing is written.

When a tool picks an `order` between two neighbours, it takes the midpoint and moves it by a small offset
derived from the card id, so two writers inserting into the same gap at once get different, deterministic
orders.

Orders written by hand may have any number of decimals. For the end and the top of a column a tool works from
the integer ceiling or floor of the extreme order. Between two cards it works at one decimal more than the
longest neighbour (at least 6, at most 18) and refuses beyond that.

Archived cards do not count for positions: not for the top or the end of a column, not as a neighbour for
`order`, not for `W002`. A position pointing at an archived card (`before`/`after`) is refused, and so is
`card.move` on an archived card ("card X is archived; run card.unarchive first"); `card.edit` is allowed.
`card.unarchive` restores the card in its own column with its own order. `column.remove` counts archived cards
too: with `move_to` they move along, without it the command is refused with the counts ("column done still has
3 cards (2 archived); pass move_to").

## 8. Agent quick reference

```
markban init "Title" COL...      # create a board in the current directory
markban ls [Column] [--lane L] [--label X] [--archived]  # whole board, one line per card
markban show <id>               # one card with its description
markban search <term>…          # every card, column and board field with all terms
markban add "Title" [-c Doing] [-l Lane] [--label X]... [--for Lane] [-d "text"] [--top | --before <id> | --after <id>]
markban mv <id> [Column] [-l Lane | --no-lane] [--top | --before <id> | --after <id>]
markban edit <id> [--title "..."] [-d "..." | --append "..."] [--label X]... [--no-labels] [--for Lane | --no-for]
markban rm <id>
markban archive <id>            # hide a done card; its file, column and place stay
markban unarchive <id>          # back, in its old column and place
markban col add|rename|mv|rm ...
markban lane add|rename|mv|rm|color ...
markban about [-l Lane]         # the board's rules, then each lane's (or one lane's); read before changing cards
markban rule add "text" [-l Lane]   # add a rule to the board, or to a lane
markban rule rm "text" [-l Lane]    # remove the rule with exactly this text
markban docs                    # every doc as a tree, one line each, children indented two spaces: <id>  <title>
markban doc <id>                # one doc with its body; `Path: A › B` when nested, `Children:` when it has any
markban doc add "Title" [-d "text"] [--parent <id>] [--top | --before <id> | --after <id>]
markban doc edit <id> [--title "..."] [-d "..." | --append "..."]
markban doc mv <id> (--top | --before <id> | --after <id> | --parent <id> | --root)
markban doc rm <id>
markban run < commands.jsonl    # many commands, all or nothing
markban check
```

In `markban ls`, a card in a lane prints its lane id as a third field: `<id>  <title>  [<lane>]`; labels follow as
`[TP,Billing]` and a `for` lane as `for:<lane>`, each only when present.

When the board or a lane has rules, `markban ls` ends with one line, `rules: markban about` (with `--lane L`:
`rules: markban about -l L`, which shows only that lane's rules after the board's). `markban about` prints the
board's rules as `- <rule>`, then each lane that has rules under `## <Lane name> (<id>)`; with no rules at all it
prints `no rules; markban rule add "..." [-l <lane>]`. `ls --json` and the board view carry `rules` (board and
lane), left out when empty.

Success prints the affected id only. An error is one line saying what is wrong and what is valid.
`markban ls` prints at most one line about problems (`! N problem(s); run markban check`); `markban check`
prints them all. Archived cards are not listed: `ls` ends with `N archived card(s); markban ls --archived`,
and `--archived` lists only them. Text output replaces control characters from board content (except
newline and tab) with U+FFFD, so a board cannot inject terminal escape sequences; `--json` output is exact.
`-d -` and `--append -` read the text from stdin.

**Search.** `markban search <term> [<term>…]` matches every term (case-insensitive, literal substring, no
wildcards or patterns) somewhere in the searched text; a hit needs all terms. Searched text: per card its id,
title and description; per column its id and name; per doc its id, title and body; and the board title and
description. Cards print in `ls`
order as `<id>  <title>  <column>`, with `(archived)` appended for archived cards and, when a term matched
only the description, the first matching description line as an indented snippet (`:<line no>: <trimmed
text>`). Matching columns print `column <id>  <name>`, a matching board `board  <title>`, after the cards.
Repeated terms count once; a search takes at most 32 distinct terms of at most 256 bytes each, and anything
over that is refused with one line (code 1 in the CLI, 400 on the server). No hits print `0 hit(s)`; exit
code 0 either way. `--json` prints the hits as JSON. No index is read or
written: the scan runs over the parsed board.

Exit codes:

| Code | Meaning |
|---|---|
| 0 | Success (`check`: no errors; warnings are fine). |
| 1 | Invalid input or the command was refused: fix the input. `check` also uses 1 when the board has errors. |
| 2 | Usage error (unknown option, missing argument). |
| 3 | Contention: another writer changed the board while the command ran, the board lock could not be taken within the timeout, or `if_unchanged` did not match. Nothing was written; retry (after reading the card again). |
| 4 | Partially applied: some files were written before a failure. Run `markban check` and inspect before retrying. |

## 9. Server mode

`markban serve` hosts several boards for people and agents without git. The board files stay the database;
the server runs every change as a command, one at a time per board, with the same lock and compare and swap.

**Data directory** (`markban serve --data <DIR>`, default `$MARKBAN_DATA`, else the current directory):

```
access.toml           users, their token hashes and boards
access.toml.lock      held while an admin command edits access.toml
boards/<board-id>/    one ordinary board each (sections 1 to 8 apply unchanged)
log/<board-id>.jsonl  append-only log, outside the board so it never shows up as a card
log/<board-id>.jsonl.1  the previous log, after one rotation
removed/<id>-<time>/  boards taken out by `markban server board remove`
```

A board id is `[a-z0-9]+(-[a-z0-9]+)*`, at most 64 characters. A symbolic link in `boards/` is not a board.
On Unix the tools create the data directory, `boards/`, `log/` and `removed/` with mode 0700 and
`access.toml`, its lock file and the log files with mode 0600.

**Access.** `access.toml` lists users:

```toml
[users.alice]
token_sha256 = "<64 hex digits>"
boards = ["*"]          # every board
admin = true            # reserved for administration from the browser
[users.designer-anna]
token_sha256 = "<64 hex digits>"
boards = ["acme"]
```

A token is 32 random bytes (`mb_` and 64 hex digits), shown once and stored only as its SHA-256; hashes are
compared in constant time. The server parses `access.toml` again whenever its size, modification time or inode
changes, so changes apply at once; a file it cannot parse refuses every request (fail closed, also after an
earlier good read). A board the user may not use answers exactly like a board that does not exist. A grant
names a board id, not a board: `*`, or an id written into `access.toml` by hand before that board exists,
reaches the board as soon as it is created.

**Administration** runs on the server with direct file access, never over HTTP:

```
markban server init <DIR> [--admin NAME] [--token-file PATH]   # layout plus a first user with "*"
markban server user add <name> --boards a,b [--admin] [--token-file PATH]
markban server user remove <name>
markban server user boards <name> a,b             # or * for all boards
markban server board add <id> "Title" COL...      # board.init in boards/<id>
markban server board list
markban server board remove <id>                  # move to removed/<id>-<UTC time>/, drop every grant
```

The `server` commands take `--data <DIR>` (default `$MARKBAN_DATA`, else the current directory) and edit
`access.toml` atomically under an exclusive lock on `access.toml.lock` (waiting up to 5 seconds for another
admin command), keeping comments and unknown keys. A new token goes to stdout, or with `--token-file` into a
new file with mode 0600 (an existing file is refused before anything changes), so it never reaches a
container or terminal log. `board remove` never deletes: the board directory and its log move to `removed/`,
and the id is dropped from every user's `boards` (`*` stays); a later board with the same id starts without
the old grants.

**API.** Every `/api/` request needs `Authorization: Bearer <token>`; a missing or wrong token is 401. The
token is checked from the headers alone, before the request body is read. The server binds `127.0.0.1:7171`
by default (`--listen`). Without `MARKBAN_ALLOWED_HOSTS` it answers 403 to a `Host` header that is not
loopback; with `MARKBAN_ALLOWED_HOSTS` (comma separated host names or `name:port`) it serves only the listed
hosts, loopback included only when listed.

| Request | Answer |
|---|---|
| `GET /healthz` | `ok` (200), without a token, the `Host` check or the request limit; reveals nothing else |
| `GET /api/boards` | `[{"id","title"}]`, the boards the token may use |
| `GET /api/boards/<id>` | the board view, as `markban ls --json` |
| `GET /api/boards/<id>/cards/<card>` | the card, as `markban show --json` |
| `GET /api/boards/<id>/docs/<doc>` | the doc, as `markban doc <id> --json` |
| `POST /api/boards/<id>/run` | body: a JSON array of commands, all or nothing; `{"outcomes":[{"id"}]}` |
| `GET /api/boards/<id>/log?limit=N` | the last N log entries (default 50, at most 1000), newest last |

An error is `{"error": "<one line>", "code": <exit code>, "index": <failing command>?}` with HTTP status 400
(code 1), 409 (code 3), 500 (code 4 or a server fault), 503 (busy or timed out), 401, 403, 404 (unknown board,
card or endpoint) or 413. A request body may hold at most 1 MiB and 1000 commands.

**Limits.** Each is configurable on `markban serve`; a run that breaks a board limit writes nothing and is
refused with code 1 and one line.

| Limit | Default | Flag | Past it |
|---|---|---|---|
| cards plus docs per board after a run | 5000 | `--max-cards` | 400, code 1 (a board may always shrink) |
| bytes per card or doc file a run writes | 256 KiB | `--max-card-bytes` | 400, code 1 |
| requests in flight | 64 | `--max-requests` | 503, code 3, at once |
| time per request, body included | 30 s | `--request-timeout` | 503; code 3 for a read, code 4 for a write (it may still have been applied: check the log) |
| time to send the request headers, and keep-alive idle time | 10 s | | connection closed |
| open connections | 256 | | wait in the listen queue |
| blocking file-system jobs, over all boards | 16 | | wait |
| search terms per query, after removing duplicates | 32 | | 400, code 1 |
| bytes per search term | 256 | | 400, code 1 |

Runs on one board wait for each other without holding a file-system thread, so a busy board never stalls the
others.

**Log.** After a successful run each command appends one line: `{"ts":"<RFC 3339 UTC>","user":"<name>",
"cmd":{…},"outcome":"<id>"}`. After a partially applied run (code 4) each command appends
`"outcome":"partial"` with `"written":[<paths>]`. Text fields longer than 2 KiB are cut to their first 2 KiB
plus `…(truncated, N bytes)`: the log is an audit trail, not a copy of the board. When the board changed but
the line could not be written, the answer is still a success with `"log":"failed"` (the CLI warns on stderr)
and the server writes the reason to its stderr. At 16 MiB the log is renamed to `<id>.jsonl.1` (replacing an
older one) and a new one starts; `GET …/log` reads both from the end, never the whole file. Only changes through
the API are logged: the local CLI writing `boards/<id>` on the server directly bypasses the log.

**Reverse proxy.** Run the server on loopback (or an internal network) behind an HTTPS reverse proxy, and
set `MARKBAN_ALLOWED_HOSTS` to the public host name the proxy forwards. The proxy must still provide TLS, rate
limiting and per-client connection limits, and limits on slow clients beyond the header and request timeouts
above; the server has no notion of client addresses.

**CLI remote mode.** With `MARKBAN_URL` (or `--url`) set, every board command (`ls`, `show`, `search`, `add`,
`mv`, `edit`, `rm`, `archive`, `unarchive`, `col`, `lane`, `rule`, `about`, `init`, `run`, `check`) sends the same commands to the
server and prints the same output with the same exit codes as locally. The token comes from `MARKBAN_TOKEN` (`--token` works but shows in the
process list); the board from `-b <id>` or `MARKBAN_BOARD`, which is a board id in remote mode and a
directory locally. `-C` is refused in remote mode. Two commands only work remotely: `markban boards [--json]`
and `markban log [-n N]` (JSON lines). A network failure is one line with exit code 1.

The CLI refuses a URL with a user name or password (without echoing it), and plain `http://` to a host that is
not loopback (`localhost`, `127.0.0.0/8`, `[::1]`), because the token would cross the network in clear;
`--allow-insecure-http` or `MARKBAN_ALLOW_INSECURE_HTTP=1` lifts that on a trusted network. Loopback `http://`
never goes through a proxy; any other URL honours `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY` from
the environment, so a proxy set there sees the server's host name (for `https://`, not the token).

## 10. Docs (`docs/<id>.md`)

Docs hold what is true for the whole product rather than for one card: its scope, business rules, working
agreements, a glossary. They live next to the cards so agents and people read them in the same place, and they
link to the cards that implement them.

```markdown
---
title: Business rules
order: 2000
---

## Refunds

Customers can request a refund within 14 days. [Refund within 14 days](../cards/refund-14-days.md) implements
the self-service request.
```

| Key | Required | Notes |
|---|---|---|
| `title` | yes | One line. Missing (or no frontmatter): `W008`, and the doc is listed by its id. |
| `parent` | no | The id of another doc this one is nested under (a page that refines it), to any depth. A `parent` that is missing, the doc itself or part of a cycle is `W009`, and the doc counts as top level (every doc in a cycle does). |
| `order` | no | Same syntax as a card's `order`. Sorts a doc among its siblings (docs with the same `parent`): docs with an `order` ascending, ties by id, then docs without `order` by id. An invalid `order` counts as missing. |

The docs list is the tree: top-level docs in that order, each followed depth-first by its children, which are
sorted the same way. Files stay flat as `docs/<id>.md`; only `parent` nests, so moving a doc never renames a file
or breaks a link.

The file name without `.md` is the doc id, with the same rules as a card id (§ 4); doc ids and card ids are
separate namespaces. Everything after the closing `---` is the body, free Markdown. Unknown keys are preserved.
`docs/` is optional; symbolic links in it are ignored like in `cards/`. A doc never makes a board invalid: its
problems are warnings.

**Links.** References are plain relative Markdown links, `[text](path)` or `[text](path#heading)`, so they also
work on a git host and in any editor. A link is a reference when its path, resolved against the directory of
the file it is in, is `cards/<id>.md` or `docs/<id>.md` of the board: from a doc `../cards/<id>.md` or
`<id>.md`, from a card `../docs/<id>.md`, from the body of `board.md` `docs/<id>.md`. Links with a scheme
(`https:`, `mailto:`), absolute paths, paths that leave the board, and links inside code are not references. A
reference to an id that does not exist is `W007` (an archived card exists). The part after `#` is not checked.
Only fenced code blocks and inline code are skipped: indented code blocks, fences inside blockquotes or lists,
reference-style links and links in raw HTML blocks are not treated specially (the first two may count as
references, the last two are not found). A heading shown with a backlink is its plain text: links show their
label, images are dropped and emphasis and code markers are removed.

**Images.** A card or doc may embed an image by a path relative to its own file, inside the board directory
(`![shot](../assets/ai-304/shot.png)` from a card, `![x](pics/x.png)` from a doc). Viewers serve only such
image files (png, jpg, jpeg, gif, webp, svg) and nothing else of the board directory; a path that is absolute or
leaves the board, and a remote or `data:` image, shows nothing.

**Derived views** (computed on read, never stored):

- *Key docs*: the docs the body of `board.md` links to, in order of first appearance. A viewer shows them at the
  top of the board; agents read them before they act.
- *Referenced in*: per card or doc, the docs and cards that link to it, each with the nearest heading above
  the link (`Business rules › Refunds`).

**Rules for writers.** Add a doc by creating `docs/<id>.md` (create `docs/` when missing). Edit its title or
body in place; never rename a doc id. Set `parent: <doc id>` to nest a doc; move it by editing `parent`, never by renaming it. The ids `add`, `edit`, `mv`, `rm` and `help` are reserved: `markban doc <id>` reads
them as subcommands, so `doc.add` never allocates them. Remove a doc by deleting its file; links to it then warn (`W007`), and a child doc left behind warns (`W009`) and moves to top level. Record a
rule or agreement in a doc, not in a card's chat or description, and link the cards that implement it.

## Reserved for later versions

Assignees, due dates, WIP limits (per column or per lane), checklists, comments, attachments, card relations. Tools
preserve such keys and content today; they get a meaning in a later version.
