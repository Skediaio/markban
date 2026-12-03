//! The command line definition (clap). No logic lives here.

use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

/// Plain-Markdown kanban boards, built for agents. Success prints the affected id only.
#[derive(Debug, Parser)]
#[command(name = "markban", version, about)]
pub struct Cli {
    /// Board directory (default: $MARKBAN_BOARD, else the nearest parent of the current
    /// directory that contains board.md).
    #[arg(short = 'C', global = true, value_name = "DIR")]
    pub dir: Option<PathBuf>,
    /// Remote mode: the markban server's URL (default: $MARKBAN_URL).
    #[arg(long, global = true, value_name = "URL")]
    pub url: Option<String>,
    /// Remote mode: the access token (default: $MARKBAN_TOKEN; prefer the variable, a flag
    /// shows up in the process list).
    #[arg(long, global = true, value_name = "TOKEN")]
    pub token: Option<String>,
    /// Remote mode: the board id on the server (default: $MARKBAN_BOARD, which is a board id in
    /// remote mode and a directory locally).
    #[arg(short = 'b', long, global = true, value_name = "ID")]
    pub board: Option<String>,
    /// Remote mode: allow plain http:// to a host that is not loopback, which sends the token
    /// in clear (default: $MARKBAN_ALLOW_INSECURE_HTTP=1). Only on a network you trust.
    #[arg(long, global = true)]
    pub allow_insecure_http: bool,
    #[command(subcommand)]
    pub command: Cmd,
}

/// Where a card goes in its column; default is the end.
#[derive(Debug, Args)]
pub struct Position {
    /// Put the card at the top of its column.
    #[arg(long, conflicts_with_all = ["before", "after"])]
    pub top: bool,
    /// Put the card right before this card.
    #[arg(long, value_name = "ID", conflicts_with = "after")]
    pub before: Option<String>,
    /// Put the card right after this card.
    #[arg(long, value_name = "ID")]
    pub after: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum Cmd {
    /// List the board: one line per card.
    Ls {
        /// Only this column (id or name, or "unsorted").
        column: Option<String>,
        /// Show only the archived cards.
        #[arg(long, conflicts_with = "column")]
        archived: bool,
        /// Only cards in this lane (id or name).
        #[arg(long, value_name = "LANE", conflicts_with = "archived")]
        lane: Option<String>,
        /// Only cards with this label (case-insensitive).
        #[arg(long, value_name = "LABEL", conflicts_with = "archived")]
        label: Option<String>,
        /// Print the board view as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show one card with its description.
    Show {
        id: String,
        /// Print the card as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Search cards, columns and the board; a hit contains every term.
    Search {
        /// Terms to find (case-insensitive, literal substrings; all of them required).
        #[arg(required = true, value_name = "TERM")]
        terms: Vec<String>,
        /// Print the hits as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Add a card.
    Add {
        title: String,
        /// Column id or name (default: the first column).
        #[arg(short, long, value_name = "COL")]
        column: Option<String>,
        /// Lane id or name (default: no lane).
        #[arg(short, long, value_name = "LANE")]
        lane: Option<String>,
        /// A label for the card (repeatable).
        #[arg(long = "label", value_name = "LABEL")]
        labels: Vec<String>,
        /// The lane (id or name) the card is meant for.
        #[arg(long = "for", value_name = "LANE")]
        for_lane: Option<String>,
        /// Description text, or `-` to read it from stdin.
        #[arg(short, long, value_name = "TEXT", allow_hyphen_values = true)]
        description: Option<String>,
        /// Card id (default: derived from the title).
        #[arg(long)]
        id: Option<String>,
        #[command(flatten)]
        position: Position,
    },
    /// Move a card to another column and/or position.
    Mv {
        id: String,
        /// Target column id or name (default: stay in the column).
        column: Option<String>,
        /// Put the card in this lane (id or name); the column and place stay.
        #[arg(short, long, value_name = "LANE", conflicts_with = "no_lane")]
        lane: Option<String>,
        /// Take the card out of its lane.
        #[arg(long)]
        no_lane: bool,
        #[command(flatten)]
        position: Position,
    },
    /// Change a card's title or description.
    Edit {
        id: String,
        #[arg(long, allow_hyphen_values = true)]
        title: Option<String>,
        /// Replace the description with TEXT, or `-` to read it from stdin.
        #[arg(short, long, value_name = "TEXT", allow_hyphen_values = true)]
        description: Option<String>,
        /// Append a line to the description, or `-` to read it from stdin.
        #[arg(
            long,
            value_name = "TEXT",
            allow_hyphen_values = true,
            conflicts_with = "description"
        )]
        append: Option<String>,
        /// Replace the card's labels; repeatable.
        #[arg(long = "label", value_name = "LABEL", conflicts_with = "no_labels")]
        labels: Vec<String>,
        /// Remove all labels.
        #[arg(long)]
        no_labels: bool,
        /// The lane (id or name) the card is meant for.
        #[arg(long = "for", value_name = "LANE", conflicts_with = "no_for")]
        for_lane: Option<String>,
        /// Remove the `for` lane.
        #[arg(long)]
        no_for: bool,
        /// Refuse (exit 3) unless the card still has this sha256, as `show --json` printed it.
        #[arg(long, value_name = "SHA256")]
        if_unchanged: Option<String>,
    },
    /// Remove a card.
    Rm { id: String },
    /// Archive a card: hide it from listings, keep its file and place.
    Archive { id: String },
    /// Put an archived card back, in its old column and place.
    Unarchive { id: String },
    /// Add, rename, move or remove columns.
    #[command(subcommand)]
    Col(ColCmd),
    /// Add, rename, move or remove swimlanes.
    #[command(subcommand)]
    Lane(LaneCmd),
    /// Print the board's rules, and those of every lane (or of one lane with -l).
    About {
        /// Only the rules of this lane (id or name), after the board's.
        #[arg(short, long, value_name = "LANE")]
        lane: Option<String>,
    },
    /// Add or remove board and lane rules.
    #[command(subcommand)]
    Rule(RuleCmd),
    /// List the docs: one line per doc.
    Docs {
        /// Print the docs as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show one doc (`doc <id>`), or add, edit, move or remove docs.
    #[command(
        args_conflicts_with_subcommands = true,
        subcommand_precedence_over_arg = true
    )]
    Doc {
        /// Doc id to show.
        id: Option<String>,
        /// Print the doc as JSON.
        #[arg(long, requires = "id")]
        json: bool,
        #[command(subcommand)]
        command: Option<DocCmd>,
    },
    /// Create a board in the target directory (default: the current directory).
    Init {
        title: String,
        #[arg(required = true, value_name = "COL")]
        columns: Vec<String>,
    },
    /// Run JSON-lines commands from FILE or stdin (`-`), all or nothing.
    Run {
        #[arg(value_name = "FILE", default_value = "-")]
        file: String,
    },
    /// Report all diagnostics; exit 1 when the board has errors.
    Check {
        /// Board directory (default: discovered like the other commands).
        dir: Option<PathBuf>,
    },
    /// List the boards on the server that the token may use (remote mode only).
    Boards {
        /// Print the list as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Print the last commands run on the board, one JSON line each (remote mode only).
    Log {
        /// How many entries.
        #[arg(short = 'n', default_value_t = 50, value_name = "N")]
        count: usize,
    },
    /// Open the read-only viewer for a board in the browser (on 127.0.0.1 only).
    View {
        /// Board directory (default: discovered like the other commands).
        dir: Option<PathBuf>,
        /// Port to listen on.
        #[arg(long, value_name = "PORT", default_value_t = 8080)]
        port: u16,
        /// Do not open the browser; only print the address.
        #[arg(long)]
        no_open: bool,
    },
    /// Serve the boards of a data directory over HTTP (see `markban server init`).
    Serve {
        /// Data directory (default: $MARKBAN_DATA, else the current directory).
        #[arg(long, value_name = "DIR")]
        data: Option<PathBuf>,
        /// Address to listen on; keep it on loopback behind a reverse proxy.
        #[arg(long, value_name = "ADDR", default_value = markban_server::DEFAULT_LISTEN)]
        listen: String,
        /// Most cards plus docs a board may hold after a change through the API.
        #[arg(long, value_name = "N", default_value_t = markban_server::DEFAULT_MAX_CARDS)]
        max_cards: usize,
        /// Largest card file, in bytes, a change through the API may write.
        #[arg(long, value_name = "BYTES", default_value_t = markban_server::DEFAULT_MAX_CARD_BYTES)]
        max_card_bytes: usize,
        /// Requests handled at once; more are answered 503 (exit code 3) at once.
        #[arg(long, value_name = "N", default_value_t = markban_server::DEFAULT_MAX_CONCURRENT)]
        max_requests: usize,
        /// Longest time for one request, body included, in seconds.
        #[arg(long, value_name = "SECONDS", default_value_t = markban_server::DEFAULT_REQUEST_TIMEOUT_SECS)]
        request_timeout: u64,
    },
    /// Administer a server's data directory directly on disk (never over HTTP).
    Server {
        /// Data directory (default: $MARKBAN_DATA, else the current directory).
        #[arg(long, value_name = "DIR")]
        data: Option<PathBuf>,
        #[command(subcommand)]
        command: ServerCmd,
    },
}

#[derive(Debug, Subcommand)]
pub enum ServerCmd {
    /// Create a data directory with a first admin user; prints its token once.
    Init {
        dir: PathBuf,
        /// Name of the first user.
        #[arg(long, value_name = "NAME", default_value = "admin")]
        admin: String,
        /// Write the token to this new file (mode 0600) instead of stdout.
        #[arg(long, value_name = "PATH")]
        token_file: Option<PathBuf>,
    },
    /// Add or remove users, or change their boards.
    #[command(subcommand)]
    User(UserCmd),
    /// Add, list or remove boards.
    #[command(subcommand)]
    Board(BoardCmd),
}

#[derive(Debug, Subcommand)]
pub enum UserCmd {
    /// Add a user; prints its token once.
    Add {
        name: String,
        /// Board ids the user may use, comma separated, or * for all.
        #[arg(long, required = true, value_delimiter = ',', value_name = "IDS")]
        boards: Vec<String>,
        /// Mark the user as an administrator.
        #[arg(long)]
        admin: bool,
        /// Write the token to this new file (mode 0600) instead of stdout.
        #[arg(long, value_name = "PATH")]
        token_file: Option<PathBuf>,
    },
    /// Remove a user; its token stops working at once.
    Remove { name: String },
    /// Replace the boards a user may use (comma separated, or * for all).
    Boards {
        name: String,
        #[arg(required = true, value_delimiter = ',', value_name = "IDS")]
        boards: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum BoardCmd {
    /// Create a board.
    Add {
        id: String,
        title: String,
        #[arg(required = true, value_name = "COL")]
        columns: Vec<String>,
    },
    /// List all boards.
    List,
    /// Take a board out: move it to <DATA>/removed/<id>-<time>/ (nothing is deleted) and drop
    /// it from every user's boards.
    Remove { id: String },
}

#[derive(Debug, Subcommand)]
pub enum ColCmd {
    /// Add a column.
    Add {
        name: String,
        #[arg(long)]
        id: Option<String>,
        /// Insert before this column (default: at the end).
        #[arg(long, value_name = "COL")]
        before: Option<String>,
    },
    /// Rename a column (its id stays).
    Rename { column: String, name: String },
    /// Move a column.
    Mv {
        column: String,
        /// Insert before this column (default: at the end).
        #[arg(long, value_name = "COL")]
        before: Option<String>,
    },
    /// Remove a column.
    Rm {
        column: String,
        /// Move its cards to this column first.
        #[arg(long, value_name = "COL")]
        move_to: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum RuleCmd {
    /// Add a rule (one line, at most 300 characters) to the board or to a lane.
    Add {
        text: String,
        /// Add it to this lane (id or name) instead of the board.
        #[arg(short, long, value_name = "LANE")]
        lane: Option<String>,
    },
    /// Remove the rule with exactly this text from the board or from a lane.
    Rm {
        text: String,
        /// Remove it from this lane (id or name) instead of the board.
        #[arg(short, long, value_name = "LANE")]
        lane: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub enum DocCmd {
    /// Add a doc.
    Add {
        title: String,
        /// Body text, or `-` to read it from stdin (`-d`, as `-b` is the global board).
        #[arg(short = 'd', long, value_name = "TEXT", allow_hyphen_values = true)]
        body: Option<String>,
        /// Doc id (default: derived from the title).
        #[arg(long)]
        id: Option<String>,
        /// Nest the doc under this doc (default: top level).
        #[arg(long, value_name = "ID")]
        parent: Option<String>,
        #[command(flatten)]
        position: DocPosition,
    },
    /// Change a doc's title or body.
    Edit {
        id: String,
        #[arg(long, allow_hyphen_values = true)]
        title: Option<String>,
        /// Replace the body with TEXT, or `-` to read it from stdin.
        #[arg(short = 'd', long, value_name = "TEXT", allow_hyphen_values = true)]
        body: Option<String>,
        /// Append a line to the body, or `-` to read it from stdin.
        #[arg(
            long,
            value_name = "TEXT",
            allow_hyphen_values = true,
            conflicts_with = "body"
        )]
        append: Option<String>,
        /// Refuse (exit 3) unless the doc still has this sha256, as `doc --json` printed it.
        #[arg(long, value_name = "SHA256")]
        if_unchanged: Option<String>,
    },
    /// Move a doc among its siblings, or under another doc (`--parent`) or to top level (`--root`).
    Mv {
        id: String,
        /// Nest the doc under this doc.
        #[arg(long, value_name = "ID", conflicts_with = "root")]
        parent: Option<String>,
        /// Move the doc to top level.
        #[arg(long)]
        root: bool,
        #[command(flatten)]
        position: DocPosition,
    },
    /// Remove a doc.
    Rm { id: String },
}

/// Where a doc goes among its siblings; default is the end.
#[derive(Debug, Args)]
pub struct DocPosition {
    /// Put the doc at the top.
    #[arg(long, conflicts_with_all = ["before", "after"])]
    pub top: bool,
    /// Put the doc right before this doc.
    #[arg(long, value_name = "ID", conflicts_with = "after")]
    pub before: Option<String>,
    /// Put the doc right after this doc.
    #[arg(long, value_name = "ID")]
    pub after: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum LaneCmd {
    /// Add a lane.
    Add {
        name: String,
        #[arg(long)]
        id: Option<String>,
        /// Colour: blue, violet, amber, green, red, teal or slate (default: by position).
        #[arg(long, value_name = "COLOR")]
        color: Option<String>,
        /// Insert before this lane (default: at the end).
        #[arg(long, value_name = "LANE")]
        before: Option<String>,
    },
    /// Rename a lane (its id stays).
    Rename { lane: String, name: String },
    /// Set a lane's colour; `""` goes back to the colour of its position.
    Color { lane: String, color: String },
    /// Move a lane.
    Mv {
        lane: String,
        /// Insert before this lane (default: at the end).
        #[arg(long, value_name = "LANE")]
        before: Option<String>,
    },
    /// Remove a lane.
    Rm {
        lane: String,
        /// Move its cards to this lane first (`""` for no lane).
        #[arg(long, value_name = "LANE")]
        move_to: Option<String>,
    },
}
