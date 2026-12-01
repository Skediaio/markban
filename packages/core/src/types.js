/**
 * Shared JSDoc types of `@markban/core`. This file has no runtime code.
 * @module
 */

/**
 * One file of a board, with its UTF-8 text. `path` is relative to the board directory with `/`
 * separators: `board.md`, `cards/<id>.md` or `docs/<id>.md`. Below `cards/` or `docs/`, a path with a further
 * `/` (such as `cards/sub/` or `cards/sub/x.md`) stands for a subdirectory, which is reported as
 * not a card or doc.
 * @typedef {object} BoardFile
 * @property {string} path
 * @property {string} content
 * @property {boolean} [unreadable] The file exists but could not be loaded (a link, unreadable or
 *   not UTF-8): its name stays taken for new ids and links to it are not broken; `content` is ignored.
 */

/**
 * @typedef {object} Diagnostic
 * @property {'E001'|'E002'|'E003'|'E004'|'E005'|'E006'|'E007'|'E008'|'E009'|'W001'|'W002'|'W007'|'W008'} code
 * @property {'error'|'warning'} severity
 * @property {string} file Relative to the board directory.
 * @property {number|null} line 1-based, or null.
 * @property {string} message
 */

/**
 * @typedef {object} CardSummary
 * @property {string} id
 * @property {string} title
 * @property {boolean} [archived] Present (true) only on archived cards of a view that includes them.
 */

/**
 * @typedef {object} ColumnView
 * @property {string} id
 * @property {string} name
 * @property {CardSummary[]} cards In board order.
 */

/**
 * What `markban ls --json` prints.
 * @typedef {object} BoardView
 * @property {string} title
 * @property {string} description
 * @property {ColumnView[]} columns
 * @property {CardSummary[]} unsorted Cards whose column is missing or unknown, sorted by id.
 * @property {CardSummary[]} archived Archived cards, sorted by id; never in `columns` or `unsorted`.
 * @property {DocSummary[]} [docs] The docs, in docs-list order; absent or empty without docs.
 * @property {string[]} [key_docs] Ids of the docs `board.md` links to, in order of first appearance.
 * @property {Diagnostic[]} diagnostics
 */

/**
 * A doc in the docs list.
 * @typedef {object} DocSummary
 * @property {string} id
 * @property {string} title The doc's title, its id when it has none.
 * @property {string} [parent] Id of the doc this one is nested under; absent for a top-level doc.
 * @property {number} depth Nesting depth: 0 for a top-level doc.
 * @property {string} excerpt First body line that is no heading, cut to 140 characters; may be empty.
 */

/**
 * A card or doc that links to the card or doc shown.
 * @typedef {object} Backlink
 * @property {'card'|'doc'} source_kind
 * @property {string} id
 * @property {string} title
 * @property {string} [heading] Nearest heading above the link in the source.
 */

/**
 * A link from a doc to a card or another doc.
 * @typedef {object} Reference
 * @property {'card'|'doc'} target_kind
 * @property {string} id
 * @property {string} [fragment] The `#fragment` of the link.
 * @property {boolean} exists Whether the target exists (an archived card does).
 * @property {string} [title] The target's title; absent when it does not exist.
 */

/**
 * A doc named by id and title, in a breadcrumb or a list of child docs.
 * @typedef {object} DocRef
 * @property {string} id
 * @property {string} title
 */

/**
 * What `markban doc <id> --json` prints.
 * @typedef {object} DocDetail
 * @property {string} id
 * @property {string} title
 * @property {string} [parent] Id of the doc this one is nested under; absent for a top-level doc.
 * @property {DocRef[]} [ancestors] The docs above this one, root first; absent for a top-level doc.
 * @property {DocRef[]} [children] The docs directly under this one, in sibling order; absent when none.
 * @property {string} body Markdown after the frontmatter.
 * @property {string} sha256 Pass as `doc.edit`'s `if_unchanged`.
 * @property {Reference[]} references What the doc links to, in order of first appearance.
 * @property {Backlink[]} referenced_in Docs, then cards, that link to this doc.
 */

/**
 * What `markban show --json` prints.
 * @typedef {object} CardDetail
 * @property {string} id
 * @property {string} title
 * @property {string|null} column
 * @property {string} description Markdown after the frontmatter.
 * @property {boolean} [archived] Present, and `true`, only when the card is archived.
 * @property {Backlink[]} [referenced_in] Docs, then cards, that link to this card; absent when none.
 */

/**
 * One matching description line of a card hit.
 * @typedef {object} Snippet
 * @property {number} line 1-based line within the description.
 * @property {string} text The line, trimmed and capped at 120 characters with a trailing `…`.
 */

/**
 * A card whose id, title or description contains every term.
 * @typedef {object} CardHit
 * @property {string} id
 * @property {string} title
 * @property {string|null} column The card's column id; `null` when its `column` key is absent,
 *   empty or not a column of the board.
 * @property {boolean} archived
 * @property {Snippet|null} snippet The first description line containing a term, when any term
 *   matches the description.
 */

/**
 * A column whose id and name contain every term.
 * @typedef {object} ColumnHit
 * @property {string} id
 * @property {string} name
 */

/**
 * A doc whose id, title or body contains every term.
 * @typedef {object} DocHit
 * @property {string} id
 * @property {string} title
 * @property {string|null} heading Nearest heading above the first matching body line.
 * @property {Snippet|null} snippet That first matching body line.
 */

/**
 * The hits of one search.
 * @typedef {object} SearchResults
 * @property {CardHit[]} cards Matching cards: active ones first in `ls` order, then archived
 *   ones by id.
 * @property {ColumnHit[]} columns Matching columns, in board order.
 * @property {DocHit[]} [docs] Matching docs, in docs-list order; absent when none.
 * @property {boolean} board Whether the board title and description contain every term.
 */

export {};
