//! `inl`: Inline for agents and for you. Human-readable output by default, `--json` for agents.
//! Exit codes: 0 ok, 2 not found, 5 refused because of a secret, 1 anything else.

mod mcp;

use std::io::{IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use inline_core::setup::{self, ClaudePaths};
use inline_core::{
    AddRule, CheckState, Error, ImageInput, Level, LinkList, NewNote, NoteFilter, NoteSummary,
    PhotoKind, ReviewKind, SubmitReview, Vault,
};
use serde::Serialize;

#[derive(Parser)]
#[command(
    name = "inl",
    version,
    about = "Inline: one set of guidance that every AI tool you use follows."
)]
struct Cli {
    /// The vault folder. Default: INLINE_VAULT, else %USERPROFILE%\Inline.
    #[arg(long, global = true)]
    vault: Option<PathBuf>,
    /// Print JSON for agents.
    #[arg(long, global = true)]
    json: bool,
    /// Who is calling, for the log and the "added by" line. Default: INLINE_AGENT, else cli.
    #[arg(long, global = true)]
    agent: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Main, then this folder's project and its account check. Run it once, at the start of a chat.
    Start {
        /// Format for a Claude Code SessionStart hook (reads the hook's JSON on stdin).
        #[arg(long)]
        hook: bool,
        /// Only this part, for two hooks that give all of it: main, or rest for what's about
        /// this chat.
        #[arg(long, value_enum, requires = "hook")]
        part: Option<Part>,
        /// The project folder, if not the current one.
        #[arg(long)]
        folder: Option<PathBuf>,
    },
    /// A profile, rendered as agents receive it.
    Load {
        profile: String,
        /// Only this part of it, by its heading. Can be given more than once.
        #[arg(long)]
        section: Vec<String>,
        /// Also when this chat read it before and it's the same.
        #[arg(long)]
        again: bool,
    },
    /// Search rules, references and memory.
    Search {
        query: String,
        #[arg(long)]
        profile: Option<String>,
    },
    /// One or more references, pictures, rules, memories or notes by id: a 6+ character prefix,
    /// or the short id the user pastes (#7k2m, given here as 7k2m or in quotes)
    Get {
        #[arg(required = true, num_args = 1..)]
        ids: Vec<String>,
    },
    /// A profile's liked, disliked and reference photos.
    Gallery {
        #[command(subcommand)]
        cmd: GalleryCmd,
    },
    /// Rules.
    Rule {
        #[command(subcommand)]
        cmd: RuleCmd,
    },
    /// The Spellbook: words the user keeps for asking for things, with pictures of them.
    Word {
        #[command(subcommand)]
        cmd: WordCmd,
    },
    /// The skills on this PC, whatever tool's folder they're in: sort them, and link them to
    /// the profiles they belong to.
    Skill {
        #[command(subcommand)]
        cmd: SkillCmd,
    },
    /// Save a memory, reference, website or picture.
    Save {
        kind: Option<SaveKind>,
        #[arg(long)]
        profile: Option<String>,
        #[arg(long)]
        title: Option<String>,
        /// The body text, or - to read it from stdin.
        #[arg(long)]
        body: Option<String>,
        /// Reference: the one line agents see. Default is the body's first line.
        #[arg(long)]
        summary: Option<String>,
        /// Reference image or clip (ten minutes at most), or optional website screenshot.
        #[arg(long)]
        file: Option<PathBuf>,
        /// Reference: the URL it came from.
        #[arg(long)]
        source: Option<String>,
        /// Reference: the user's exact words about it.
        #[arg(long)]
        user_said: Option<String>,
        #[arg(long)]
        url: Option<String>,
        #[arg(long)]
        image: Option<PathBuf>,
        #[arg(long)]
        about: Option<String>,
        #[arg(long, conflicts_with = "shared")]
        private: bool,
        #[arg(long)]
        shared: bool,
    },
    /// Save a shared note that appears in the Inbox on this date.
    Remind {
        date: String,
        text: String,
        #[arg(long)]
        about: Option<String>,
    },
    /// Profiles.
    Profile {
        #[command(subcommand)]
        cmd: ProfileCmd,
    },
    /// Projects: a folder's purpose, profiles, account, tests and notes for agents.
    Project {
        #[command(subcommand)]
        cmd: ProjectCmd,
    },
    /// Send the user something to review (a plan, finished work, a plugin idea), and read the answer.
    Review {
        #[command(subcommand)]
        cmd: ReviewCmd,
    },
    /// Notes: private unless shared, or a letter to future agents.
    Note {
        #[command(subcommand)]
        cmd: NoteCmd,
    },
    /// Say you've read a letter. It stops showing at start until the user re-sends it.
    Ack { id: String },
    /// Typed links from a rule, reference, memory, note or project.
    Link {
        #[command(subcommand)]
        cmd: LinkCmd,
    },
    /// Replaced by projects. Edit or remove the project file instead.
    #[command(hide = true)]
    Unlink {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        rest: Vec<String>,
    },
    /// Your name for this session, what you're working on, and what you did when you're done.
    Agent {
        #[command(subcommand)]
        cmd: AgentCmd,
    },
    /// Messages between you and agents, kept in the vault: send, list, show, reply, ack, wait.
    Msg {
        #[command(subcommand)]
        cmd: MsgCmd,
    },
    /// Show the user a picture of your work on its project's board, version by version. Their
    /// feedback comes back to `inl msg wait`. Prints the preview's id and the copy's path.
    Preview {
        /// A PNG, JPEG, WebP or GIF.
        file: PathBuf,
        /// The project it's for. Default: the project of this folder.
        #[arg(long)]
        project: Option<String>,
        /// Its name, shown under it. Default: the file's name.
        #[arg(long)]
        title: Option<String>,
        /// What this version is or what changed: the message the user reads.
        #[arg(long)]
        caption: Option<String>,
        /// A tag; give it again for more.
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// wip (still working on it, waits for nobody), review (ready, the default) or done.
        #[arg(long)]
        state: Option<String>,
        /// A new version of this earlier preview, by its id.
        #[arg(long)]
        of: Option<String>,
    },
    /// Boards: pictures, notes, websites, words and arrows laid out on open ground.
    Board {
        #[command(subcommand)]
        cmd: BoardCmd,
    },
    /// Plugins: tool screens for you and commands for agents. Start with `inl plugin guide`.
    Plugin {
        #[command(subcommand)]
        cmd: PluginCmd,
    },
    /// Open something in a tab for the user: board:<name>, project:<name>, profile:<name>, plugin:<id>, or any id
    Show { what: String },
    /// Restore the previous version of an item, or undo the last change.
    Undo { id: Option<String> },
    /// Zip the vault, without its undo history, into a folder; the newest copies are kept.
    Snapshot {
        /// Where copies go. Default: a folder named after the vault, beside it.
        #[arg(long)]
        into: Option<PathBuf>,
        /// How many copies to keep there.
        #[arg(long, default_value_t = inline_core::copies::KEEP_COPIES)]
        keep: usize,
    },
    /// Recent loads and writes.
    Log {
        #[arg(short = 'n', long, default_value_t = 20)]
        limit: usize,
    },
    /// The MCP server over stdio: what AI clients launch.
    Mcp,
    /// Connect an AI tool. Shows the exact change; --yes applies it with backups.
    Setup {
        #[command(subcommand)]
        cmd: SetupCmd,
    },
}

#[derive(Subcommand)]
enum MsgCmd {
    /// Send a message to an agent by name, to anyone (the first agent to answer takes it) or to you.
    Send {
        #[arg(long)]
        to: String,
        /// The project it's about. Default: the project of this folder.
        #[arg(long)]
        project: Option<String>,
        /// A board it points to, by name or id: the user opens it from the message.
        #[arg(long)]
        board: Option<String>,
        /// The words, or - to read them from stdin.
        text: String,
    },
    /// Conversations you're in, newest first.
    List,
    /// A whole conversation, by the id of any message in it.
    Show { id: String },
    /// Answer a message in words. It stops showing for you.
    Reply {
        id: String,
        /// A board it points to, by name or id.
        #[arg(long)]
        board: Option<String>,
        /// The words, or - to read them from stdin.
        text: String,
    },
    /// Answer a message without words. It stops showing for you.
    Ack { id: String },
    /// Wait until a message for you arrives, then print it. Run it in the background and run it
    /// again after answering. Exit codes: 0 something arrived, 7 the wait ran out.
    Wait {
        /// Give up after this many seconds. Default: wait until something arrives.
        #[arg(long)]
        timeout: Option<u64>,
        /// Skip messages up to and including this id: the ones you already have.
        #[arg(long)]
        after: Option<String>,
    },
    /// What arrived since this chat last looked, each message once. For a tool that can run a
    /// command after an agent's steps.
    New {
        /// Format for a Claude Code PostToolBatch hook (reads the hook's JSON on stdin).
        #[arg(long)]
        hook: bool,
    },
    /// Runs beside a chat and wakes it when a message comes. Claude Code starts it by itself.
    Listen {
        /// Format for a Claude Code hook with asyncRewake (reads the hook's JSON on stdin).
        #[arg(long, required = true)]
        hook: bool,
    },
}

/// The parts of a start that two hooks share.
#[derive(Clone, Copy, clap::ValueEnum)]
enum Part {
    Main,
    Rest,
}

#[derive(Subcommand)]
enum AgentCmd {
    /// Take a name for this session from one word for what you're doing: fix gives FIX-3.
    /// Then call inl with --agent and that name, and use it as --chat in Knock.
    Start {
        word: String,
        /// What you're working on, in one line.
        doing: Option<String>,
    },
    /// Say what you're working on now, in one line.
    Doing {
        text: String,
        /// The animal you're drawn as on the Knock page, such as cat.
        #[arg(long)]
        animal: Option<String>,
    },
    /// You're done: what you did, in a few words, and a report file if you wrote one.
    Done {
        summary: String,
        #[arg(long)]
        report: Option<String>,
    },
    /// Agents that took a name, newest first.
    List,
}

#[derive(Subcommand)]
enum BoardCmd {
    /// Make a board. One about a profile or project is shared with agents; a loose one is private.
    New {
        title: String,
        /// profile:<name> or project:<name>.
        #[arg(long)]
        about: Option<String>,
        /// Share it with agents, or with --private keep it to yourself.
        #[arg(long, conflicts_with = "private")]
        shared: bool,
        #[arg(long)]
        private: bool,
    },
    /// Every board you may see, most recently changed first.
    List,
    /// A board in words: what's on it, where, its arrows and what waits in To place.
    Show { board: String },
    /// Put something on a board. An agent's things wait in To place, unless they go in a frame it made.
    Add {
        board: String,
        /// A saved picture, website or note, or a reference, by id.
        id: Option<String>,
        /// A picture file: saved first, about the board's place.
        #[arg(long)]
        image: Option<PathBuf>,
        /// A website: linked to the saved one, else saved first.
        #[arg(long)]
        url: Option<String>,
        /// Words.
        #[arg(long)]
        text: Option<String>,
        /// A frame with this name.
        #[arg(long)]
        frame: Option<String>,
        /// A box or a circle, with --text for its words.
        #[arg(long, value_parser = ["box", "circle", "diamond"])]
        shape: Option<String>,
        /// Put it in this frame (its id).
        #[arg(long = "in")]
        inside: Option<String>,
        /// Where: x,y on the board.
        #[arg(long, allow_hyphen_values = true)]
        at: Option<String>,
        /// How big: width,height.
        #[arg(long)]
        size: Option<String>,
        /// A title for a picture or website saved on the way.
        #[arg(long)]
        title: Option<String>,
        /// How large its words are: s, m, l, xl or a number (m is 20).
        #[arg(long)]
        text_size: Option<String>,
    },
    /// Change something on a board. Agents change only what they added.
    Change {
        board: String,
        id: String,
        /// Move it: x,y on the board.
        #[arg(long, allow_hyphen_values = true)]
        at: Option<String>,
        /// How big: width,height.
        #[arg(long)]
        size: Option<String>,
        /// Its words, or a frame's name.
        #[arg(long)]
        text: Option<String>,
        /// How large its words are: s, m, l, xl or a number (m is 20).
        #[arg(long)]
        text_size: Option<String>,
        /// Over everything else.
        #[arg(long, conflicts_with = "back")]
        front: bool,
        /// Under everything else.
        #[arg(long)]
        back: bool,
        /// It stays where it is.
        #[arg(long, conflicts_with = "unlock")]
        lock: bool,
        /// It can be moved again.
        #[arg(long)]
        unlock: bool,
    },
    /// Join two things on a board with an arrow.
    Connect {
        board: String,
        from: String,
        to: String,
        /// Words on the arrow.
        #[arg(long)]
        label: Option<String>,
    },
    /// Take something off a board. A picture stays in Inline.
    Remove { board: String, id: String },
}

#[derive(Subcommand)]
enum GalleryCmd {
    /// List a profile's photos: Disliked, Liked and References.
    List { profile: String },
    /// Add a liked or disliked photo to a profile, in your words.
    Add {
        profile: String,
        image: PathBuf,
        #[arg(
            long,
            conflicts_with = "disliked",
            required_unless_present = "disliked"
        )]
        liked: bool,
        #[arg(long, conflicts_with = "liked", required_unless_present = "liked")]
        disliked: bool,
        /// What you liked or disliked about it, in your own words.
        #[arg(long)]
        said: String,
    },
}

#[derive(Subcommand)]
enum WordCmd {
    /// Every word, or the ones with these words in them.
    List { query: Vec<String> },
    /// Keep a word: "volumetric god rays" --means "Beams of light in the air" --picture forest.png
    Add {
        word: String,
        /// What it does, in a line.
        #[arg(long)]
        means: Option<String>,
        /// What kind of word it is, such as light. Give it again for another.
        #[arg(long = "tag")]
        tags: Vec<String>,
        /// A picture of it. Give it again for another.
        #[arg(long = "picture")]
        pictures: Vec<PathBuf>,
    },
    /// Learn many at once, from a JSON file: [{"word", "means", "tags": [], "pictures": []}].
    /// Pictures are paths, from the file's folder. One `inl undo` takes them all back.
    Import { file: PathBuf },
    /// Take a word out, by its id or as it's written. `inl undo` brings it back.
    Remove { word: String },
}

#[derive(Subcommand)]
enum SkillCmd {
    /// The skills that answer these words, best first. Without words, how many each group has.
    List {
        query: Vec<String>,
        /// Only this group.
        #[arg(long)]
        group: Option<String>,
        /// Only those linked to this profile.
        #[arg(long)]
        profile: Option<String>,
    },
    /// What one is for, where it is, and which tools read it by themselves.
    Show { name: String },
    /// Change what Inline says about skills. Their own files stay as they are.
    Set {
        #[arg(required = true)]
        names: Vec<String>,
        /// The group they stand in. Empty quotes give them back to Inline's own sorting.
        #[arg(long)]
        group: Option<String>,
        /// When to use it, in a line: agents read this in place of the skill's own words.
        #[arg(long)]
        note: Option<String>,
        /// Name it to every agent that loads this profile. Give it again for another.
        #[arg(long = "link")]
        link: Vec<String>,
        #[arg(long = "unlink")]
        unlink: Vec<String>,
    },
}

#[derive(Subcommand)]
enum RuleCmd {
    /// Add a rule. With --user-said it is live at once; without, it waits for review.
    Add {
        text: String,
        #[arg(long)]
        profile: String,
        #[arg(long)]
        level: LevelArg,
        #[arg(long)]
        why: Option<String>,
        #[arg(long = "user-said")]
        user_said: Option<String>,
        /// An image file of the specific part.
        #[arg(long)]
        screenshot: Option<PathBuf>,
        /// It would still be right in a completely different project of this kind. What's about
        /// one project goes in that project's knowledge/DECISIONS.md or LOOK.md.
        #[arg(long = "every-project")]
        every_project: bool,
    },
    /// Approve a proposed rule, so agents see it.
    Keep { id: String },
    /// Drop a proposed rule and its screenshot. `inl undo` can bring it back.
    Discard { id: String },
    /// Take a rule out of its profile, when the user asked for that. `inl undo` brings it back.
    Remove { id: String },
}

#[derive(Subcommand)]
enum ProfileCmd {
    /// Create a profile. `ui/roblox` makes a child of ui.
    New {
        name: String,
        /// When agents should load it. Becomes its line in the parent's Profiles list.
        #[arg(long)]
        when: String,
        #[arg(long)]
        title: Option<String>,
        /// Show it only to agents working inside this folder. Repeat for more.
        #[arg(long)]
        lock: Vec<PathBuf>,
    },
    /// List profiles with their size.
    Ls,
    /// Add a profile from SEED.md that this vault doesn't have yet (such as me).
    /// Shows the files first; --yes writes them.
    Seed {
        name: String,
        #[arg(long)]
        yes: bool,
    },
    /// Write everything your profiles hold to one file: to read, or to set up another
    /// Inline with. The me profile and your quoted words stay out unless you ask.
    Pack {
        file: PathBuf,
        /// Take the me profile too.
        #[arg(long)]
        me: bool,
        /// Keep your quoted words beside the rules.
        #[arg(long)]
        quotes: bool,
    },
    /// Set this vault up from a file made with pack. Says what changes; --yes does it.
    Unpack {
        file: PathBuf,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum NoteCmd {
    /// Write a note. It's private unless --share or --letter.
    Add {
        /// The text, or - to read it from stdin.
        text: String,
        /// Default: the first line.
        #[arg(long)]
        title: Option<String>,
        /// What it's about: project:<name>, profile:<name> or id:<id>. Leave out for a loose note.
        #[arg(long)]
        about: Option<String>,
        /// A letter to agents in that project or profile, shown at every start until one acknowledges it.
        #[arg(long)]
        letter: bool,
        /// Let agents find and read it.
        #[arg(long)]
        share: bool,
        /// A date (YYYY-MM-DD, or with a time: "YYYY-MM-DD 18:30") when it should come back to you.
        #[arg(long)]
        remind: Option<String>,
        /// An image file.
        #[arg(long)]
        image: Option<PathBuf>,
    },
    /// Add a dated entry at the end of a note. The rest of it is untouched.
    Append {
        /// The note's id, id prefix or file name.
        note: String,
        /// The text, or - to read it from stdin.
        text: Option<String>,
        /// An image file.
        #[arg(long)]
        image: Option<PathBuf>,
    },
    /// Every note, oldest first.
    List {
        /// Only notes about nothing in particular.
        #[arg(long)]
        loose: bool,
        /// Only letters.
        #[arg(long, conflicts_with = "loose")]
        letters: bool,
        /// Only notes shared with agents.
        #[arg(long, conflicts_with_all = ["loose", "letters"])]
        shared: bool,
        /// Only archived notes. The other lists leave them out.
        #[arg(long, conflicts_with_all = ["loose", "letters", "shared"])]
        archived: bool,
    },
    /// A whole note, with who acknowledged a letter, its links and what links to it.
    Show { note: String },
    /// Notes whose reminder date has come.
    Due,
    /// Send on a letter an agent proposed, or show an acknowledged letter again.
    Resend { id: String },
    /// Share a note with agents, or with --off make it private again.
    Share {
        id: String,
        #[arg(long)]
        off: bool,
    },
    /// Put a note away: off every list, and out of agents' reach. --off brings it back.
    Archive {
        id: String,
        #[arg(long)]
        off: bool,
    },
    /// Set when a note comes back to you (YYYY-MM-DD, or "YYYY-MM-DD 18:30"), or clear it
    /// with --clear.
    Remind {
        id: String,
        #[arg(required_unless_present = "clear")]
        date: Option<String>,
        #[arg(long, conflicts_with = "date")]
        clear: bool,
    },
}

#[derive(Subcommand)]
enum LinkCmd {
    /// Link an item to a target: id:, profile:, project:, url:, file: or project-file:<project>/<path>.
    /// A web address, a path or an id also work as they are.
    Add {
        /// An id, or project:<name>.
        item: String,
        target: String,
        /// Why it's linked, in a few words.
        #[arg(long)]
        why: Option<String>,
    },
    /// Remove a link.
    Remove { item: String, target: String },
    /// An item's links, checked, and what links to it. profile:<name> lists what links to a profile.
    List { item: String },
    /// Folder links moved to project files.
    #[command(external_subcommand)]
    Old(Vec<String>),
}

#[derive(Subcommand)]
enum ProjectCmd {
    /// Write a draft project from a repo's settings, for you to correct.
    Draft {
        folder: PathBuf,
        /// What it's for, in one line.
        #[arg(long)]
        purpose: Option<String>,
        /// The profiles its work is in. Separate them with commas, or repeat the flag.
        #[arg(long, value_delimiter = ',')]
        profiles: Vec<String>,
    },
    /// The user doesn't want this folder as a project: agents there don't ask again.
    Skip { folder: PathBuf },
    /// Name the project's orchestrator: the agent the user talks the whole project through
    /// with. It keeps that name from chat to chat. Leave the name out to see who it is.
    Lead {
        /// Its name, as the user calls it. Empty quotes take it off.
        name: Option<String>,
        /// The project. Default: the one this folder is in.
        #[arg(long)]
        project: Option<String>,
        /// The file with its own rules, when it isn't knowledge/LEAD.md.
        #[arg(long)]
        page: Option<PathBuf>,
    },
    /// Every project.
    List,
    /// A project as agents receive it, with its account check.
    Show { name: String },
}

#[derive(Subcommand)]
enum PluginCmd {
    /// How to build a plugin: everything you need, without reading Inline's code.
    Guide,
    /// Write a starter plugin in the vault that runs as it is.
    New {
        /// Lowercase letters, digits and dashes, such as colour-codes.
        id: String,
        #[arg(long, default_value_t = 1)]
        tier: u8,
        /// The name people see. Default: from the id.
        #[arg(long)]
        name: Option<String>,
    },
    /// Copy a plugin folder into the vault. It waits there until the user keeps it.
    Add {
        folder: PathBuf,
        /// The plugin's name in the vault. Default: the folder's name.
        #[arg(long)]
        id: Option<String>,
        /// Update the plugin already there with this folder's files.
        #[arg(long)]
        replace: bool,
    },
    /// Say what's wrong with a plugin, or with every plugin, in plain words.
    Check { id: Option<String> },
    /// Every plugin and where it stands.
    List,
    /// What agents read about a plugin: its actions and their fields.
    Show { id: String },
    /// Run an action: inl plugin run <plugin> <action> field=value ...
    Run {
        id: String,
        action: String,
        /// Field values as field=value.
        fields: Vec<String>,
        /// Run the action's preview line instead, as the tool screen does while you choose.
        #[arg(long)]
        preview: bool,
    },
    /// Keep a waiting plugin so it goes live. Asks you first, in your own terminal.
    Keep { id: String },
    /// Discard a waiting plugin. Asks you first, in your own terminal.
    Discard { id: String },
    /// Turn a kept plugin on. Asks you first, in your own terminal.
    On { id: String },
    /// Turn a kept plugin off.
    Off { id: String },
    /// Build Tier 2 plugins into Inline: the ones built in now, plus these.
    Build {
        /// Tier 2 plugins in the vault to add or update.
        ids: Vec<String>,
        /// Take a built plugin out. Repeat for more.
        #[arg(long)]
        remove: Vec<String>,
        /// Compile and draw each plugin once, headless, then put Inline's source back.
        #[arg(long)]
        check: bool,
    },
}

#[derive(Subcommand)]
enum ReviewCmd {
    /// Send something for review. Prints its id at once; ask for the answer with `inl review get`.
    Submit {
        #[arg(long)]
        kind: KindArg,
        #[arg(long)]
        title: String,
        /// The text to review, or - to read it from stdin.
        #[arg(long)]
        file: PathBuf,
        /// A file to attach (a screenshot, a log). Repeat for more.
        #[arg(long)]
        attach: Vec<PathBuf>,
    },
    /// The answer: pending, approved, sent back or dismissed, with the user's notes.
    /// Exit codes: 0 approved, 3 sent back, 4 dismissed, 7 still pending.
    Get {
        id: String,
        /// Wait up to this many seconds for an answer. Running out says pending.
        #[arg(long)]
        wait: Option<u64>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum KindArg {
    Plan,
    Evidence,
    Plugin,
}

impl From<KindArg> for ReviewKind {
    fn from(k: KindArg) -> ReviewKind {
        match k {
            KindArg::Plan => ReviewKind::Plan,
            KindArg::Evidence => ReviewKind::Evidence,
            KindArg::Plugin => ReviewKind::Plugin,
        }
    }
}

#[derive(Subcommand)]
enum SetupCmd {
    /// Register `inl mcp` and a SessionStart hook in Claude Code, and remove the stopgap copy of Main.
    ClaudeCode {
        #[arg(long)]
        yes: bool,
        /// Only the hook and CLAUDE.md, not the MCP server.
        #[arg(long)]
        no_mcp: bool,
        /// Claude Code's folder, if not ~/.claude (for testing).
        #[arg(long, hide = true)]
        claude_dir: Option<PathBuf>,
    },
    /// Give Codex Inline's tools (config.toml) and tell it to run inl start first (AGENTS.md).
    Codex {
        #[arg(long)]
        yes: bool,
        /// Codex's folder, if not ~/.codex (for testing).
        #[arg(long, hide = true)]
        codex_dir: Option<PathBuf>,
    },
    /// Give Cursor Inline's tools (~/.cursor/mcp.json).
    Cursor {
        #[arg(long)]
        yes: bool,
        /// Cursor's folder, if not ~/.cursor (for testing).
        #[arg(long, hide = true)]
        cursor_dir: Option<PathBuf>,
    },
    /// Print the MCP config block for any other MCP tool.
    McpSnippet,
    /// Write the short "run inl start first" block into <folder>/AGENTS.md.
    AgentsMd {
        folder: Option<PathBuf>,
        #[arg(long)]
        yes: bool,
    },
    /// Take Inline out of a tool again.
    Remove {
        #[arg(value_enum)]
        from: RemoveFrom,
        /// The folder with AGENTS.md in it, for agents-md; without it, this one.
        folder: Option<PathBuf>,
        #[arg(long)]
        yes: bool,
        /// The home folder, if not yours (for testing).
        #[arg(long, hide = true)]
        home: Option<PathBuf>,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum RemoveFrom {
    ClaudeCode,
    Codex,
    Cursor,
    AgentsMd,
}

#[derive(Clone, Copy, ValueEnum)]
enum SaveKind {
    Memory,
    Reference,
    Website,
    Picture,
}

#[derive(Clone, Copy, ValueEnum)]
enum LevelArg {
    Never,
    Always,
    Avoid,
    Prefer,
}

impl From<LevelArg> for Level {
    fn from(l: LevelArg) -> Level {
        match l {
            LevelArg::Never => Level::Never,
            LevelArg::Always => Level::Always,
            LevelArg::Avoid => Level::Avoid,
            LevelArg::Prefer => Level::Prefer,
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let json = cli.json;
    match run(cli) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(code) => ExitCode::from(code as u8),
        Err(e) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({"error": e.to_string(), "code": e.exit_code()})
                );
            }
            eprintln!("inl: {e}");
            ExitCode::from(e.exit_code() as u8)
        }
    }
}

fn print_json<T: Serialize>(v: &T) -> Result<(), Error> {
    let s = serde_json::to_string_pretty(v).map_err(|e| Error::Invalid(e.to_string()))?;
    println!("{s}");
    Ok(())
}

fn warn(problems: &[String]) {
    for p in problems {
        eprintln!("inl: skipped {p}");
    }
}

/// What a Claude Code hook sends on stdin. The rest of it, such as everything a tool answered,
/// is skipped.
#[derive(serde::Deserialize)]
struct HookInput {
    cwd: PathBuf,
    /// Why a session starts: `compact` right after the chat was compacted.
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    session_id: Option<String>,
    /// What just happened, such as `Stop`: the agent ended its turn.
    #[serde(default)]
    hook_event_name: Option<String>,
    /// Set when a helper the agent started is the one working.
    #[serde(default)]
    agent_id: Option<String>,
}

impl HookInput {
    fn chat(&self) -> Option<String> {
        self.session_id.clone().filter(|s| !s.trim().is_empty())
    }
}

/// What a Claude Code hook sends on stdin, if anything. Waits only so long, so a
/// stdin that never closes can't hold an agent up.
fn hook_input(wait: Duration) -> Option<HookInput> {
    if std::io::stdin().is_terminal() {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = std::io::stdin().read_to_string(&mut s);
        let _ = tx.send(s);
    });
    serde_json::from_str(&rx.recv_timeout(wait).ok()?).ok()
}

fn exe() -> Result<PathBuf, Error> {
    std::env::current_exe().map_err(|e| Error::Io(format!("can't find inl's own path: {e}")))
}

fn show_plan(plan: &setup::Plan, yes: bool) -> Result<(), Error> {
    print!("{}", plan.describe());
    if plan.is_empty() {
        return Ok(());
    }
    if yes {
        for line in plan.apply()? {
            println!("{line}");
        }
    } else {
        println!("\nNothing written yet. Run again with --yes to apply. Backups are kept.");
    }
    Ok(())
}

/// A file's text, or stdin for `-`.
fn read_stdin_or_file(path: &Path) -> Result<String, Error> {
    if path.as_os_str() == "-" {
        let mut s = String::new();
        std::io::stdin()
            .read_to_string(&mut s)
            .map_err(|e| Error::Io(format!("stdin: {e}")))?;
        return Ok(s);
    }
    std::fs::read_to_string(path).map_err(|e| Error::Io(format!("{}: {e}", path.display())))
}

/// Whether the user is at the keyboard: there's a terminal, and no agent's tool runs it. A door,
/// not a lock: an agent that can run programs can also open the vault's files.
fn person_here() -> bool {
    // The tests run without a terminal. Not in a release.
    #[cfg(debug_assertions)]
    if std::env::var_os("INLINE_TEST_PERSON").is_some() {
        return true;
    }
    let agents_tool = [
        "CLAUDECODE",
        "CLAUDE_CODE_SESSION_ID",
        "CODEX_THREAD_ID",
        "CODEX_SANDBOX",
        "CURSOR_AGENT",
        "GEMINI_CLI",
    ]
    .iter()
    .any(|k| std::env::var_os(k).is_some());
    let terminal = std::io::stdin().is_terminal()
        || std::io::stdout().is_terminal()
        || std::io::stderr().is_terminal();
    terminal && !agents_tool
}

/// Who is calling. Only the user has the user's names, so an agent that takes one, or gives
/// none, is `agent`.
fn caller(name: Option<String>, person: bool) -> String {
    match name {
        Some(n) if !inline_core::is_the_user(&n) => n,
        _ if !person => "agent".into(),
        Some(n) => n,
        None => "cli".into(),
    }
}

/// Runs a command and returns its exit code (0, or a review's status code).
fn run(cli: Cli) -> Result<i32, Error> {
    let root = cli.vault.clone().unwrap_or_else(Vault::default_root);
    let agent = caller(
        cli.agent
            .clone()
            .or_else(|| std::env::var("INLINE_AGENT").ok()),
        person_here(),
    );
    let json = cli.json;
    let open = || Vault::open(&root).map(|v| v.with_agent(agent.clone()));

    match cli.cmd {
        Cmd::Start { hook, part, folder } => {
            let mut v = open()?;
            let input = if hook {
                hook_input(Duration::from_millis(300))
            } else {
                None
            };
            let source = input.as_ref().and_then(|i| i.source.clone());
            let mut caller = inline_core::Caller::of_this_process();
            if let Some(i) = input {
                caller.chat = i.chat().or(caller.chat);
                v = v.with_cwd(i.cwd);
            }
            if let Some(f) = folder {
                v = v.with_cwd(f);
            }
            v = v.with_caller(caller);
            // Who's here is only for looking at: it never stops a chat from starting.
            let _ = v.check_in(None, hook);
            // Connected with the hooks that come with these parts, one of which listens.
            if part.is_some() && claude_wakes_chats() {
                v.wakes_by_itself();
            }
            let (text, r) = if hook {
                let part = match part {
                    None => inline_core::StartPart::All,
                    Some(Part::Main) => inline_core::StartPart::Main,
                    Some(Part::Rest) => inline_core::StartPart::Rest,
                };
                v.hook_start(part, source.as_deref())?
            } else {
                (String::new(), v.start()?)
            };
            warn(&r.problems);
            if json {
                print_json(&r)?;
            } else if hook {
                print!("{text}");
            } else {
                print!("{}", r.text);
            }
            if r.account == Some(CheckState::Mismatch) && !json && !hook {
                eprintln!(
                    "inl: this repo's account doesn't match its project. See Account check above."
                );
            }
        }
        Cmd::Load {
            profile,
            section,
            again,
        } => {
            let v = open()?.with_caller(inline_core::Caller::of_this_process());
            let text = v
                .load_for_chat(&profile, &section, again || json)?
                .replace("load it with again", "add --again");
            if json {
                print_json(&serde_json::json!({"profile": profile, "text": text}))?;
            } else {
                print!("{text}");
            }
        }
        Cmd::Search { query, profile } => {
            let hits = open()?.search(&query, profile.as_deref())?;
            if json {
                print_json(&hits)?;
            } else if hits.is_empty() {
                println!("No matches.");
            } else {
                for h in hits {
                    match h.id {
                        Some(id) => {
                            println!("{}\n    {} / {} / {id}", h.text, h.profile, h.section)
                        }
                        None => println!("{}\n    {} / {}", h.text, h.profile, h.section),
                    }
                }
            }
        }
        Cmd::Get { ids } => {
            let results = open()?.get_many(&ids)?;
            if json {
                if results.len() == 1 {
                    print_json(&results[0])?;
                } else {
                    print_json(&results)?;
                }
            } else {
                for (i, r) in results.into_iter().enumerate() {
                    if i > 0 {
                        println!();
                    }
                    println!("{}", r.text);
                    if let Some(p) = r.image_path {
                        println!("Image: {p}");
                    }
                }
            }
        }
        Cmd::Gallery { cmd } => return gallery(open()?, cmd, json),
        Cmd::Word { cmd } => word(open()?, cmd, json)?,
        Cmd::Skill { cmd } => skill(open()?, cmd, json)?,
        Cmd::Rule {
            cmd:
                RuleCmd::Add {
                    text,
                    profile,
                    level,
                    why,
                    user_said,
                    screenshot,
                    every_project,
                },
        } => {
            let vault = open()?;
            vault.only_for_every_project(every_project.then_some(true))?;
            let saved = vault.add_rule(AddRule {
                profile,
                level: level.into(),
                text,
                why,
                user_said,
                screenshot: screenshot.map(ImageInput::Path),
            })?;
            if json {
                print_json(&saved)?;
            } else {
                println!(
                    "{} Id {}. Undo with: inl undo {}",
                    saved.message, saved.id, saved.id
                );
            }
        }
        Cmd::Rule {
            cmd: RuleCmd::Keep { id },
        } => {
            let r = open()?.keep(&id)?;
            if json {
                print_json(&r)?;
            } else {
                println!("{} {}", r.message, r.id);
            }
        }
        Cmd::Rule {
            cmd: RuleCmd::Discard { id },
        } => {
            let r = open()?.discard(&id)?;
            if json {
                print_json(&r)?;
            } else {
                println!("{} {}. Undo with: inl undo {}", r.message, r.id, r.id);
            }
        }
        Cmd::Rule {
            cmd: RuleCmd::Remove { id },
        } => {
            let r = open()?.decline(&id)?;
            if json {
                print_json(&r)?;
            } else {
                println!("{} {}. Undo with: inl undo {}", r.message, r.id, r.id);
            }
        }
        Cmd::Save {
            kind,
            profile,
            title,
            body,
            summary,
            file,
            source,
            user_said,
            url,
            image,
            about,
            private,
            shared,
        } => {
            let body = match body.as_deref() {
                Some("-") => {
                    let mut s = String::new();
                    std::io::stdin()
                        .read_to_string(&mut s)
                        .map_err(|e| Error::Io(format!("stdin: {e}")))?;
                    Some(s)
                }
                _ => body,
            };
            let v = open()?;
            let need = |value: Option<String>, field: &str| {
                value.ok_or_else(|| Error::Invalid(format!("Give {field}.")))
            };
            let saved = match kind {
                Some(SaveKind::Memory) => v.save_memory(
                    &need(profile, "--profile")?,
                    &need(title, "--title")?,
                    body.as_deref(),
                )?,
                Some(SaveKind::Reference) if profile.is_none() && about.is_some() => {
                    let about = inline_core::Target::parse(&about.unwrap_or_default())?;
                    let words = summary.or(body);
                    let image = file.or(image).map(ImageInput::Path);
                    let title = need(title, "--title")?;
                    v.keep_reference(&about, &title, words.as_deref(), image)?
                }
                Some(SaveKind::Reference) => v.add_reference(inline_core::NewReference {
                    profile: need(profile, "--profile")?,
                    title: need(title, "--title")?,
                    summary,
                    body,
                    file: file.or(image).map(ImageInput::Path),
                    source,
                    user_said,
                    look_at: Vec::new(),
                })?,
                Some(SaveKind::Website) => v.save_item(inline_core::NewSaved {
                    title,
                    url: Some(need(url, "--url")?),
                    body: body.unwrap_or_default(),
                    about: about.or_else(|| profile.map(|name| format!("profile:{name}"))),
                    share: if private {
                        Some(false)
                    } else if shared {
                        Some(true)
                    } else {
                        None
                    },
                    image: image.or(file).map(ImageInput::Path),
                })?,
                Some(SaveKind::Picture) => {
                    let pic = image
                        .or(file)
                        .ok_or_else(|| Error::Invalid("Give --image or --file.".into()))?;
                    v.save_item(inline_core::NewSaved {
                        title,
                        url: None,
                        body: body.unwrap_or_default(),
                        about: about.or_else(|| profile.map(|name| format!("profile:{name}"))),
                        share: if private {
                            Some(false)
                        } else if shared {
                            Some(true)
                        } else {
                            None
                        },
                        image: Some(ImageInput::Path(pic)),
                    })?
                }
                None => v.save_item(inline_core::NewSaved {
                    title,
                    url,
                    body: body.unwrap_or_default(),
                    about: about.or_else(|| profile.map(|name| format!("profile:{name}"))),
                    share: if private {
                        Some(false)
                    } else if shared {
                        Some(true)
                    } else {
                        None
                    },
                    image: image.or(file).map(ImageInput::Path),
                })?,
            };
            if json {
                print_json(&saved)?;
            } else {
                println!("{} Id {}.", saved.message, saved.id);
            }
        }
        Cmd::Remind { date, text, about } => {
            let saved = open()?.add_note(NewNote {
                body: text,
                about,
                share: true,
                remind: Some(date),
                ..Default::default()
            })?;
            if json {
                print_json(&saved)?;
            } else {
                println!("{} Id {}.", saved.message, saved.id);
            }
        }
        Cmd::Profile {
            cmd:
                ProfileCmd::New {
                    name,
                    when,
                    title,
                    lock,
                },
        } => {
            let saved = open()?.new_profile(&name, &when, title.as_deref(), &lock)?;
            if json {
                print_json(&saved)?;
            } else {
                println!("{} {}", saved.message, saved.path);
            }
        }
        Cmd::Profile {
            cmd: ProfileCmd::Ls,
        } => {
            let list = open()?.profile_list()?;
            if json {
                print_json(&list)?;
            } else {
                for p in list {
                    let size = match p.budget {
                        Some(b) => format!("{} of {b} tokens", p.tokens),
                        None => format!("{} tokens", p.tokens),
                    };
                    let mut extra = String::new();
                    if p.proposed > 0 {
                        extra.push_str(&format!(", {} proposed", p.proposed));
                    }
                    if !p.lock.is_empty() {
                        extra.push_str(&format!(", locked to {}", p.lock.join("; ")));
                    }
                    println!("{}  {}{extra}\n    {}", p.name, size, p.when);
                }
            }
        }
        Cmd::Link {
            cmd: LinkCmd::Old(rest),
        } => return Err(old_link(rest.first().map(String::as_str))),
        Cmd::Unlink { .. } => {
            return Err(old_link(None));
        }
        Cmd::Profile {
            cmd: ProfileCmd::Seed { name, yes },
        } => {
            let v = open()?;
            if yes {
                let saved = v.add_seed_profile(&name)?;
                if json {
                    print_json(&saved)?;
                } else {
                    println!(
                        "{} Undo with: inl undo {}",
                        saved.message,
                        saved.op.unwrap_or_default()
                    );
                }
            } else {
                let preview = v.seed_preview(&name)?;
                if json {
                    print_json(&preview)?;
                } else {
                    for (rel, text) in &preview.files {
                        println!("Would add {rel}:\n");
                        for line in text.lines() {
                            println!("  {line}");
                        }
                        println!();
                    }
                    println!(
                        "Nothing written yet. Run again with --yes to add it. Undo works as usual."
                    );
                }
            }
        }
        Cmd::Profile {
            cmd: ProfileCmd::Pack { file, me, quotes },
        } => {
            let made = open()?.setup_file(inline_core::SetupFileOptions {
                with_me: me,
                with_quotes: quotes,
            })?;
            made.save(&file)?;
            if json {
                print_json(&made)?;
            } else {
                println!(
                    "Wrote {} to {}: {}.",
                    if made.profiles.len() == 1 {
                        "1 profile".into()
                    } else {
                        format!("{} profiles", made.profiles.len())
                    },
                    file.display(),
                    made.profiles.join(", ")
                );
                if made.pictures_left > 0 {
                    println!(
                        "Pictures left out, since the file holds words only: {}.",
                        made.pictures_left
                    );
                }
                for rel in &made.names_places {
                    println!("Names a place on this PC: {rel}");
                }
            }
        }
        Cmd::Profile {
            cmd: ProfileCmd::Unpack { file, yes },
        } => {
            let text = inline_core::SetupFile::read(&file)?;
            let v = open()?;
            if yes {
                let saved = v.use_setup_file(&text)?;
                if json {
                    print_json(&saved)?;
                } else {
                    println!(
                        "{} Undo with: inl undo {}",
                        saved.message,
                        saved.op.unwrap_or_default()
                    );
                }
            } else {
                let plan = v.setup_file_plan(&text)?;
                if json {
                    print_json(&plan)?;
                } else {
                    for (what, names) in [
                        ("Would add", &plan.new),
                        ("Would replace", &plan.replaced),
                        ("Would leave as they are", &plan.kept),
                    ] {
                        if !names.is_empty() {
                            println!("{what}: {}", names.join(", "));
                        }
                    }
                    for (what, rules) in [
                        ("Rules that would go", &plan.rules_out),
                        ("Rules that would come", &plan.rules_in),
                    ] {
                        if !rules.is_empty() {
                            println!("{what}:");
                            for r in rules {
                                println!("  {r}");
                            }
                        }
                    }
                    println!(
                        "Nothing written yet. Run again with --yes to do it. Undo works as usual."
                    );
                }
            }
        }
        Cmd::Project { cmd } => match cmd {
            ProjectCmd::Skip { folder } => println!("{}", open()?.skip_project(&folder)?),
            ProjectCmd::Draft {
                folder,
                purpose,
                profiles,
            } => {
                let saved = open()?.draft_project_with(&folder, purpose.as_deref(), &profiles)?;
                if json {
                    print_json(&saved)?;
                } else {
                    println!("{}", saved.message);
                }
            }
            ProjectCmd::Lead {
                name,
                project,
                page,
            } => {
                let v = open()?;
                let project = match project {
                    Some(p) => p,
                    None => match v.match_project(v.cwd()) {
                        Some(m) => m.project.name,
                        None => {
                            return Err(inline_core::Error::NotFound(
                                "This folder isn't in a project. Say which with --project.".into(),
                            ));
                        }
                    },
                };
                if let Some(name) = &name {
                    v.set_lead(&project, name, page.as_deref())?;
                }
                match v.lead_desk(&v.project(&project)?) {
                    None => {
                        println!("{project} has no orchestrator. Name one: inl project lead <name>")
                    }
                    Some(d) => {
                        println!("{project}'s orchestrator is {}.", d.name);
                        match &d.page {
                            Some(p) => println!("Its page: {}", p.display()),
                            None => println!(
                                "It has no page yet. Write knowledge/LEAD.md in the project's folder: how it works here, the rules it keeps, the files it looks after."
                            ),
                        }
                        for f in &d.files {
                            println!("Keeps {}", f.path.display());
                        }
                    }
                }
            }
            ProjectCmd::List => {
                let list = open()?.project_list();
                if json {
                    print_json(&list)?;
                } else if list.is_empty() {
                    println!("No projects yet. Draft one with: inl project draft <folder>");
                } else {
                    for p in list {
                        println!("{}  {}", p.name, p.title);
                        if let Some(purpose) = p.purpose {
                            println!("    {purpose}");
                        }
                        for f in p.folders {
                            println!("    {f}");
                        }
                    }
                }
            }
            ProjectCmd::Show { name } => {
                let v = open()?;
                let p = v.project(&name)?;
                let check = v.check_project(&p);
                let mut text = v.project_text(&p);
                if let Some(c) = &check {
                    text.push_str(&c.agent_text());
                }
                if json {
                    print_json(&serde_json::json!({
                        "name": p.name,
                        "title": p.title(),
                        "folders": p.folders(),
                        "remotes": p.remotes(),
                        "profiles": p.profiles(),
                        "account": p.account(),
                        "text": text,
                        "check": check,
                    }))?;
                } else {
                    print!("{text}");
                    match check.map(|c| c.state) {
                        Some(CheckState::Ok) => {
                            println!(
                                "\nAccount check: commits and pushes go out as the project says."
                            )
                        }
                        None if p.expected().is_empty() => {
                            println!("\nAccount check: the project names no account.")
                        }
                        None => println!("\nAccount check: none of its folders is a git repo."),
                        _ => {}
                    }
                }
            }
        },
        Cmd::Plugin { cmd } => return plugin_cmd(open()?, cmd, json),
        Cmd::Review { cmd } => match cmd {
            ReviewCmd::Submit {
                kind,
                title,
                file,
                attach,
            } => {
                let body = read_stdin_or_file(&file)?;
                let s = open()?.submit_review(SubmitReview {
                    kind: kind.into(),
                    title,
                    body,
                    attach,
                })?;
                if json {
                    print_json(&s)?;
                } else {
                    println!("{}", s.id);
                    println!("{}", s.message.replace("get_review", "inl review get"));
                    for f in &s.flags {
                        println!("  {} (line {}): \"{}\"", f.label, f.line, f.quote);
                    }
                    println!(
                        "Ask for the answer with: inl review get {} --wait 300",
                        s.id
                    );
                }
            }
            ReviewCmd::Get { id, wait } => {
                let a = open()?.get_review(&id, wait.map(Duration::from_secs))?;
                if json {
                    print_json(&a)?;
                } else {
                    println!("{}", a.status.words());
                    println!("{}", a.message);
                    if let Some(n) = &a.notes {
                        println!("Notes: {n}");
                    }
                }
                return Ok(a.status.exit_code());
            }
        },
        Cmd::Note { cmd } => return note(open()?, cmd, json),
        Cmd::Board { cmd } => return board(open()?, cmd, json),
        Cmd::Msg {
            cmd: MsgCmd::New { hook: true },
        } => {
            // Whatever goes wrong here, the agent's work goes on: nothing is said, and the exit
            // code stays 0, as any other could stop it.
            if let Ok(v) = open() {
                between_steps_hook(v);
            }
        }
        Cmd::Msg {
            cmd: MsgCmd::Listen { .. },
        } => {
            if let Ok(v) = open() {
                return Ok(listen_hook(v));
            }
        }
        Cmd::Msg { cmd } => return msg(open()?, cmd, json),
        Cmd::Agent { cmd } => return agent_cmd(open()?, cmd, json),
        Cmd::Preview {
            file,
            project,
            title,
            caption,
            tags,
            state,
            of,
        } => {
            let v = open()?;
            let p = v.publish_preview(inline_core::NewPreview {
                file,
                project,
                title,
                caption,
                tags,
                state: state
                    .as_deref()
                    .map(inline_core::PreviewState::parse)
                    .transpose()?,
                of,
            })?;
            if json {
                print_json(&p)?;
            } else {
                println!("{}", p.id);
                println!("{}", p.message);
            }
        }
        Cmd::Ack { id } => {
            let r = open()?.ack(&id)?;
            if json {
                print_json(&r)?;
            } else {
                println!("{}", r.message);
            }
        }
        Cmd::Link { cmd } => return link(open()?, cmd, json),
        Cmd::Show { what } => {
            let said = open()?.show_user(&what)?;
            if json {
                print_json(&serde_json::json!({ "message": said }))?;
            } else {
                println!("{said}");
            }
        }
        Cmd::Undo { id } => {
            let r = open()?.undo(id.as_deref())?;
            if json {
                print_json(&r)?;
            } else {
                println!(
                    "Undid {} ({}). Redo with: inl undo {}",
                    r.undone_action,
                    r.files.join(", "),
                    r.op
                );
            }
        }
        Cmd::Snapshot { into, keep } => {
            let into = into.unwrap_or_else(|| inline_core::copies::default_copies_dir(&root));
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let c = inline_core::copies::make_copy(&root, &into, now, keep)?;
            if json {
                print_json(&serde_json::json!({
                    "path": c.path,
                    "bytes": c.bytes,
                    "made_utc": c.made,
                }))?;
            } else {
                println!(
                    "Copied the vault to {} ({} KB). The newest {} copies are kept there.",
                    c.path.display(),
                    c.bytes.div_ceil(1024),
                    keep.max(1)
                );
            }
        }
        Cmd::Log { limit } => {
            let entries = open()?.log_entries()?;
            let skip = entries.len().saturating_sub(limit);
            let recent = &entries[skip..];
            if json {
                print_json(&recent)?;
            } else {
                for e in recent {
                    let what = [
                        e.profiles.join(","),
                        e.items.join(","),
                        e.query.clone().unwrap_or_default(),
                    ]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join("  ");
                    println!("{}  {:<12} {:<14} {what}", e.time, e.agent, e.action);
                }
            }
        }
        Cmd::Mcp => {
            // Build the vault on first use before serving, so a seed error is visible.
            Vault::open(&root)?;
            mcp::serve(root).map_err(|e| Error::Io(format!("MCP server: {e}")))?;
        }
        Cmd::Setup { cmd } => match cmd {
            SetupCmd::ClaudeCode {
                yes,
                no_mcp,
                claude_dir,
            } => {
                let paths = match claude_dir {
                    Some(dir) => ClaudePaths {
                        json: dir.with_extension("json"),
                        dir,
                    },
                    None => ClaudePaths::default_paths(),
                };
                // The vault must exist before the hook starts calling it.
                open()?;
                let plan = setup::claude_code(&paths, &exe()?, !no_mcp)?;
                show_plan(&plan, yes)?;
            }
            SetupCmd::Codex { yes, codex_dir } => {
                open()?;
                let dir = codex_dir.unwrap_or_else(|| inline_core::home().join(".codex"));
                show_plan(&setup::codex(&dir, &exe()?)?, yes)?;
            }
            SetupCmd::Cursor { yes, cursor_dir } => {
                open()?;
                let dir = cursor_dir.unwrap_or_else(|| inline_core::home().join(".cursor"));
                show_plan(&setup::cursor(&dir, &exe()?)?, yes)?;
            }
            SetupCmd::McpSnippet => {
                println!("{}", setup::mcp_snippet(&exe()?));
                println!(
                    "\nPaste this into the tool's MCP settings. The server tells the agent to call start first."
                );
            }
            SetupCmd::AgentsMd { folder, yes } => {
                let folder = folder.unwrap_or_else(|| PathBuf::from("."));
                let plan = setup::agents_md(Path::new(&folder), &exe()?)?;
                show_plan(&plan, yes)?;
            }
            SetupCmd::Remove {
                from,
                folder,
                yes,
                home,
            } => {
                let home = home.unwrap_or_else(inline_core::home);
                let plan = match from {
                    RemoveFrom::ClaudeCode => setup::Tool::ClaudeCode.remove(&home)?,
                    RemoveFrom::Codex => setup::Tool::Codex.remove(&home)?,
                    RemoveFrom::Cursor => setup::Tool::Cursor.remove(&home)?,
                    RemoveFrom::AgentsMd => {
                        setup::agents_md_remove(&folder.unwrap_or_else(|| PathBuf::from(".")))?
                    }
                };
                if plan.is_empty() {
                    println!("Inline isn't in it.");
                } else {
                    show_plan(&plan, yes)?;
                }
            }
        },
    }
    Ok(0)
}

/// Text from an argument, or stdin for `-`.
fn text_arg(text: &str) -> Result<String, Error> {
    if text == "-" {
        read_stdin_or_file(Path::new("-"))
    } else {
        Ok(text.to_string())
    }
}

fn note_line(n: &NoteSummary) {
    println!("{}  {}", n.id, n.title);
    let mut parts = vec![format!("{}.", n.state)];
    match &n.about_label {
        Some(a) => parts.push(format!("About {a}.")),
        None => parts.push("Loose.".into()),
    }
    if let Some(r) = n.reminds() {
        parts.push(format!("Remind {r}."));
    }
    println!("    {}", parts.join(" "));
}

/// `x,y` as two numbers.
fn pair(s: Option<&str>, what: &str) -> Result<Option<(f64, f64)>, Error> {
    let Some(s) = s else { return Ok(None) };
    let bad = || Error::Invalid(format!("Give {what} as two numbers, such as 120,80."));
    let (a, b) = s.split_once(',').ok_or_else(bad)?;
    let a: f64 = a.trim().parse().map_err(|_| bad())?;
    let b: f64 = b.trim().parse().map_err(|_| bad())?;
    Ok(Some((a, b)))
}

fn board_edited(r: &inline_core::BoardEdited, json: bool, done: &str) -> Result<i32, Error> {
    if json {
        print_json(r)?;
    } else {
        for s in &r.skipped {
            println!("{s}");
        }
        if r.to_place > 0 {
            println!(
                "Waiting in To place on {} until the user puts it on the board.",
                r.board.title
            );
        } else if r.op.is_some() {
            println!("{done}");
        }
    }
    Ok(0)
}

/// The words of a message: as given, or stdin for `-`.
fn words(text: String) -> Result<String, Error> {
    if text == "-" {
        read_stdin_or_file(Path::new("-"))
    } else {
        Ok(text)
    }
}

fn agent_cmd(v: Vault, cmd: AgentCmd, json: bool) -> Result<i32, Error> {
    let v = v.with_caller(inline_core::Caller::of_this_process());
    let show = |a: &inline_core::AgentSession, said: String| -> Result<(), Error> {
        if json {
            print_json(&serde_json::json!({"agent": a, "message": said}))
        } else {
            println!("{said}");
            Ok(())
        }
    };
    match cmd {
        AgentCmd::Start { word, doing } => {
            let a = v.start_agent(&word, doing.as_deref().unwrap_or_default())?;
            let said = format!(
                "You are {0}. Call inl with --agent {0} from now on, and use --chat {0} in Knock.\n{1}",
                a.name,
                v.agent_hello(&a, false)
            );
            show(&a, said)?;
        }
        AgentCmd::Doing { text, animal } => {
            let mut a = v.agent_doing(&text)?;
            if let Some(f) = animal {
                a = v.set_agent_figure(&a.name, &f)?;
            }
            show(&a, format!("{} is working on: {}", a.name, a.doing))?;
        }
        AgentCmd::Done { summary, report } => {
            let a = v.finish_agent(&summary, report.as_deref())?;
            show(
                &a,
                format!("{} is done. The user sees your summary.", a.name),
            )?;
        }
        AgentCmd::List => {
            let all = v.agent_sessions();
            if json {
                print_json(&all)?;
            } else if all.is_empty() {
                println!("No agent has taken a name yet.");
            } else {
                for a in &all {
                    let state = if a.finished() { "done" } else { "working" };
                    println!("{:<14} {:<8} {:<12} {}", a.name, state, a.tool, a.doing);
                }
            }
        }
    }
    Ok(0)
}

fn msg(v: Vault, cmd: MsgCmd, json: bool) -> Result<i32, Error> {
    let v = v.with_caller(inline_core::Caller::of_this_process());
    let line = |m: &inline_core::Message| {
        let to = if m.to == inline_core::ANYONE {
            "anyone".to_string()
        } else {
            m.to.clone()
        };
        format!(
            "{} {} → {to}: {}",
            m.id,
            m.from,
            inline_core::truncate(&m.text, 160)
        )
    };
    match cmd {
        MsgCmd::Send {
            to,
            project,
            board,
            text,
        } => {
            let s = v.send_message_with_board(
                &to,
                project.as_deref(),
                &words(text)?,
                board.as_deref(),
            )?;
            if json {
                print_json(&s)?;
            } else {
                println!("{}", s.id);
                println!("{}", s.message);
            }
        }
        MsgCmd::Reply { id, board, text } => {
            let s = v.reply_message_with_board(&id, &words(text)?, board.as_deref())?;
            if json {
                print_json(&s)?;
            } else {
                println!("{}", s.id);
                println!("{}", s.message);
            }
        }
        MsgCmd::Ack { id } => {
            let m = v.ack_message(&id)?;
            if json {
                print_json(&serde_json::json!({"id": id, "message": m}))?;
            } else {
                println!("{m}");
            }
        }
        MsgCmd::List => {
            let all = v.conversations();
            if json {
                print_json(&all)?;
            } else if all.is_empty() {
                println!("No conversations.");
            } else {
                for c in &all {
                    let open = if c.waiting { "  (waiting)" } else { "" };
                    println!(
                        "{}  {} · {} message{}{open}",
                        c.thread,
                        c.people().join(", "),
                        c.messages.len(),
                        if c.messages.len() == 1 { "" } else { "s" }
                    );
                    println!("    {}", line(c.last()));
                }
            }
        }
        MsgCmd::Show { id } => {
            let c = v.conversation(&id)?;
            if json {
                print_json(&c)?;
            } else {
                for m in &c.messages {
                    let answered = if m.answered.is_empty() {
                        String::new()
                    } else {
                        let by: Vec<&str> = m.answered.iter().map(|a| a.by.as_str()).collect();
                        format!("  (answered by {})", by.join(", "))
                    };
                    println!("{} {} → {}{answered}", m.id, m.from, m.to);
                    for l in m.text.lines() {
                        println!("    {l}");
                    }
                }
            }
        }
        MsgCmd::Wait { timeout, after } => {
            let by_itself = timeout.is_none() && v.woken_by_itself();
            let timeout = if by_itself { Some(0) } else { timeout };
            let found = v.wait_messages(timeout.map(Duration::from_secs), after.as_deref())?;
            if json {
                print_json(&found)?;
            } else if found.is_empty() && by_itself {
                println!(
                    "Nothing yet, and no need to wait: a message comes to this chat by itself, also after your turn has ended. Go on, or end your turn."
                );
                return Ok(0);
            } else if found.is_empty() {
                println!("Nothing yet. Run it again to keep listening.");
            } else {
                print!(
                    "{}",
                    inline_core::messages_text(&v, &found, v.agent(), false)
                );
            }
            return Ok(if found.is_empty() { 7 } else { 0 });
        }
        MsgCmd::New { .. } => print!("{}", v.between_steps()),
        MsgCmd::Listen { .. } => {}
    }
    Ok(0)
}

/// Whether the Claude Code that called this wakes a chat for a hook that runs beside it. It
/// says which version it is, as in `claude-code_2-1-358_harness`.
fn claude_wakes_chats() -> bool {
    std::env::var("AI_AGENT").is_ok_and(|a| wakes_chats(&a))
}

fn wakes_chats(agent: &str) -> bool {
    /// The first one tried in which a hook that wakes does so once.
    const FROM: [u32; 3] = [2, 1, 287];
    let mut parts = agent.split('_');
    if parts.next() != Some("claude-code") {
        return false;
    }
    let version: Vec<u32> = parts
        .next()
        .unwrap_or_default()
        .split('-')
        .map_while(|n| n.parse().ok())
        .collect();
    version.len() == 3 && version.as_slice() >= FROM.as_slice()
}

/// Runs beside a chat until a message for it comes. Claude Code wakes the chat for exit code 2
/// and gives its agent what this wrote to stderr. Any other end goes unnoticed.
fn listen_hook(v: Vault) -> i32 {
    let Some(input) = hook_input(Duration::from_secs(5)) else {
        return 0;
    };
    let resting = input.hook_event_name.as_deref() == Some("Stop");
    if !claude_wakes_chats() {
        // This one would wait for the command to end, so it only gets what's there already.
        if !resting {
            hand_over_now(v, input);
        }
        return 0;
    }
    if input.agent_id.is_some() {
        return 0;
    }
    let mut caller = inline_core::Caller::of_this_process();
    caller.chat = input.chat().or(caller.chat);
    let text = v
        .with_cwd(input.cwd)
        .with_caller(caller)
        .listen_beside(resting);
    if text.is_empty() {
        return 0;
    }
    eprint!("{text}");
    2
}

/// Hands an agent what arrived while it was working, after a step it took. Prints nothing at
/// all when there's nothing new.
fn between_steps_hook(v: Vault) {
    if let Some(input) = hook_input(Duration::from_secs(5)) {
        hand_over_now(v, input);
    }
}

fn hand_over_now(v: Vault, input: HookInput) {
    // A helper an agent started works on its own: messages are for the one that leads the chat.
    if input.agent_id.is_some() {
        return;
    }
    let mut caller = inline_core::Caller::of_this_process();
    caller.chat = input.chat().or(caller.chat);
    let text = v.with_cwd(input.cwd).with_caller(caller).between_steps();
    if !text.is_empty() {
        println!(
            "{}",
            serde_json::json!({"hookSpecificOutput": {
                "hookEventName": "PostToolBatch",
                "additionalContext": text,
            }})
        );
    }
}

fn board(v: Vault, cmd: BoardCmd, json: bool) -> Result<i32, Error> {
    use inline_core::{BoardEdit, End, NewNode, What};
    match cmd {
        BoardCmd::New {
            title,
            about,
            shared,
            private,
        } => {
            let share = if shared {
                Some(true)
            } else if private {
                Some(false)
            } else {
                None
            };
            let b = v.new_board(&title, about.as_deref(), share)?;
            if json {
                print_json(&b)?;
            } else {
                let who = if b.shared {
                    "shared with agents"
                } else {
                    "private"
                };
                println!("Made the board {} ({}), {who}.", b.title, b.slug);
            }
        }
        BoardCmd::List => {
            let list = v.boards();
            if json {
                print_json(&list)?;
            } else if list.is_empty() {
                println!("No boards yet. Make one with: inl board new <name>");
            } else {
                for b in list {
                    let about = b.about.map(|a| format!("  about {a}")).unwrap_or_default();
                    let wait = if b.waiting > 0 {
                        format!(", {} to place", b.waiting)
                    } else {
                        String::new()
                    };
                    println!("{}  {} ({} on it{wait}){about}", b.slug, b.title, b.items);
                }
            }
        }
        BoardCmd::Show { board } => {
            if json {
                let (b, things) = v.board_for_caller(&board)?;
                print_json(&serde_json::json!({ "board": b, "things": things }))?;
            } else {
                print!("{}", v.board_text(&board)?);
            }
        }
        BoardCmd::Add {
            board,
            id,
            image,
            url,
            text,
            frame,
            shape,
            inside,
            at,
            size,
            title,
            text_size,
        } => {
            let what = match (id, image, url, frame, shape) {
                (Some(id), None, None, None, None) => What::Item(id),
                (None, Some(p), None, None, None) => What::Image(ImageInput::Path(p)),
                (None, None, Some(u), None, None) => What::Url(u),
                (None, None, None, Some(f), None) => What::Frame(f),
                (None, None, None, None, Some(s)) => {
                    let words = text.clone().unwrap_or_default();
                    match s.as_str() {
                        "circle" => What::Circle(words),
                        "diamond" => What::Diamond(words),
                        _ => What::Box(words),
                    }
                }
                (None, None, None, None, None) if text.is_some() => {
                    What::Text(text.clone().unwrap_or_default())
                }
                _ => {
                    return Err(Error::Invalid(
                        "Add one thing: an id, --image, --url, --text, --frame or --shape.".into(),
                    ));
                }
            };
            let mut n = NewNode::new(what);
            if let Some((x, y)) = pair(at.as_deref(), "--at")? {
                n = n.at(x, y);
            }
            if let Some((w, h)) = pair(size.as_deref(), "--size")? {
                n = n.size(w, h);
            }
            n.frame = inside;
            n.title = title;
            if let Some(s) = text_size {
                n.ink = Some(inline_core::Ink {
                    size: inline_core::text_size_arg(&s)?,
                    ..Default::default()
                });
            }
            let r = v.edit_board(&board, vec![BoardEdit::Add(n)])?;
            let id = r.ids.first().cloned().flatten().unwrap_or_default();
            return board_edited(&r, json, &format!("Added {id} to {}.", r.board.title));
        }
        BoardCmd::Change {
            board,
            id,
            at,
            size,
            text,
            text_size,
            front,
            back,
            lock,
            unlock,
        } => {
            let change = inline_core::BoardChange {
                at: pair(at.as_deref(), "--at")?,
                size: pair(size.as_deref(), "--size")?,
                text,
                text_size,
                front: (front || back).then_some(front),
                lock: (lock || unlock).then_some(lock),
            };
            let r = v.change_on_board(&board, &id, change)?;
            return board_edited(&r, json, &format!("Changed {id} on {}.", r.board.title));
        }
        BoardCmd::Connect {
            board,
            from,
            to,
            label,
        } => {
            let r = v.edit_board(
                &board,
                vec![BoardEdit::Connect {
                    from: End::Node(from),
                    to: End::Node(to),
                    label,
                    ink: None,
                }],
            )?;
            let id = r.ids.first().cloned().flatten().unwrap_or_default();
            return board_edited(&r, json, &format!("Added the arrow {id}."));
        }
        BoardCmd::Remove { board, id } => {
            let r = v.edit_board(&board, vec![BoardEdit::Remove { id: id.clone() }])?;
            return board_edited(
                &r,
                json,
                &format!(
                    "Took {id} off {}. Anything it showed is still in Inline.",
                    r.board.title
                ),
            );
        }
    }
    Ok(0)
}

fn note(v: Vault, cmd: NoteCmd, json: bool) -> Result<i32, Error> {
    match cmd {
        NoteCmd::Add {
            text,
            title,
            about,
            letter,
            share,
            remind,
            image,
        } => {
            let saved = v.add_note(NewNote {
                title,
                body: text_arg(&text)?,
                about,
                letter,
                share,
                remind,
                image: image.map(ImageInput::Path),
            })?;
            if json {
                print_json(&saved)?;
            } else {
                println!("{} Id {}.", saved.message, saved.id);
            }
        }
        NoteCmd::Append { note, text, image } => {
            let text = match text {
                Some(t) => text_arg(&t)?,
                None => String::new(),
            };
            let saved = v.append_note(&note, &text, image.map(ImageInput::Path))?;
            if json {
                print_json(&saved)?;
            } else {
                println!(
                    "{} Undo with: inl undo {}",
                    saved.message,
                    saved.op.unwrap_or_default()
                );
            }
        }
        NoteCmd::List {
            loose,
            letters,
            shared,
            archived,
        } => {
            let filter = if archived {
                NoteFilter::Archived
            } else if loose {
                NoteFilter::Loose
            } else if letters {
                NoteFilter::Letters
            } else if shared {
                NoteFilter::Shared
            } else {
                NoteFilter::All
            };
            let list = v.note_list(filter);
            if json {
                print_json(&list)?;
            } else if list.is_empty() {
                println!("No notes yet. Write one with: inl note add \"...\"");
            } else {
                list.iter().for_each(note_line);
            }
        }
        NoteCmd::Due => {
            let list = v.notes_due();
            if json {
                print_json(&list)?;
            } else if list.is_empty() {
                println!("No reminders due.");
            } else {
                list.iter().for_each(note_line);
            }
        }
        NoteCmd::Show { note } => {
            let n = v.note_show(&note)?;
            if json {
                print_json(&n)?;
                return Ok(0);
            }
            let s = &n.summary;
            println!("# {}", s.title);
            println!("Id {}. {}", s.id, s.path);
            match &s.about_label {
                Some(a) => println!("About {a}."),
                None => println!("A loose note."),
            }
            println!("{}.", s.state);
            if s.letter && s.acked_by.is_some() {
                println!("Re-send it with: inl note resend {}", s.id);
            }
            if let Some(r) = s.reminds() {
                println!("Remind: {r}");
            }
            match (&n.by, &n.created) {
                (Some(by), Some(at)) => println!("Added by {by} at {at}."),
                (Some(by), None) => println!("Added by {by}."),
                _ => {}
            }
            let body = n.body.trim();
            if !body.is_empty() {
                println!("\n{body}");
            }
            print_links(&n.links, true);
        }
        NoteCmd::Resend { id } => {
            let r = v.resend(&id)?;
            if json {
                print_json(&r)?;
            } else {
                println!("{}", r.message);
            }
        }
        NoteCmd::Share { id, off } => {
            let r = v.set_note_share(&id, !off)?;
            if json {
                print_json(&r)?;
            } else {
                println!("{}", r.message);
            }
        }
        NoteCmd::Archive { id, off } => {
            let r = v.archive_note(&id, !off)?;
            if json {
                print_json(&r)?;
            } else {
                println!("{}", r.message);
            }
        }
        NoteCmd::Remind { id, date, clear } => {
            let date = if clear { None } else { date };
            let r = v.set_note_remind(&id, date.as_deref())?;
            if json {
                print_json(&r)?;
            } else {
                println!("{}", r.message);
            }
        }
    }
    Ok(0)
}

fn print_links(list: &LinkList, blank_first: bool) {
    let key = list.key.to_string();
    let item = key.strip_prefix("id:").unwrap_or(&key);
    if blank_first && (!list.links.is_empty() || !list.backlinks.is_empty()) {
        println!();
    }
    if !list.links.is_empty() {
        println!("Links:");
    }
    for l in &list.links {
        let why = l
            .why
            .as_deref()
            .map(|w| format!(" ({w})"))
            .unwrap_or_default();
        if !l.missing {
            println!("  {}{why}\n      {}", l.to, l.what);
            continue;
        }
        println!(
            "  {}{why}\n      Missing: {}",
            l.to,
            l.problem.as_deref().unwrap_or("")
        );
        if let Some(s) = l.suggestions.first() {
            let others: Vec<String> = l.suggestions[1..].iter().map(|t| t.to_string()).collect();
            println!("      Same name in the project: {s}");
            if !others.is_empty() {
                println!("      Also: {}", others.join(", "));
            }
            println!("      Relink with:");
            println!("        inl link add {item} \"{s}\"");
            println!("        inl link remove {item} \"{}\"", l.to);
        }
    }
    if !list.backlinks.is_empty() {
        println!("Linked from:");
    }
    for b in &list.backlinks {
        let why = b
            .why
            .as_deref()
            .map(|w| format!(" ({w})"))
            .unwrap_or_default();
        let private = if b.private { ", private" } else { "" };
        println!("  {}{why}\n      {}{private}", b.what, b.from);
    }
}

fn link(v: Vault, cmd: LinkCmd, json: bool) -> Result<i32, Error> {
    let saved = match cmd {
        LinkCmd::Add { item, target, why } => v.add_link(&item, &target, why.as_deref())?,
        LinkCmd::Remove { item, target } => v.remove_link(&item, &target)?,
        LinkCmd::List { item } => {
            let list = v.link_list(&item)?;
            if json {
                print_json(&list)?;
            } else {
                println!("{}", list.what);
                if list.links.is_empty() && list.backlinks.is_empty() {
                    println!("No links, and nothing links here.");
                }
                print_links(&list, false);
            }
            return Ok(0);
        }
        LinkCmd::Old(rest) => return Err(old_link(rest.first().map(String::as_str))),
    };
    if json {
        print_json(&saved)?;
    } else {
        match &saved.op {
            Some(op) => println!("{} Undo with: inl undo {op}", saved.message),
            None => println!("{}", saved.message),
        }
    }
    Ok(0)
}

/// `inl link <folder> --profiles …` and `inl unlink` from before projects.
fn old_link(folder: Option<&str>) -> Error {
    let folder = folder.unwrap_or("<folder>");
    Error::Invalid(format!(
        "Folder links now live in project files, and inline.toml is only read. Run `inl project draft {folder}`, then list the profiles under profiles: in the file it writes. (inl link add links items, see inl link --help.)"
    ))
}

fn word(v: Vault, cmd: WordCmd, json: bool) -> Result<(), Error> {
    match cmd {
        WordCmd::List { query } => {
            let query = query.join(" ");
            let mut all = v.spells()?;
            all.retain(|s| s.matches(&query));
            if json {
                return print_json(&all);
            }
            if all.is_empty() {
                println!("No words.");
            }
            for s in all {
                let n = v.spell_pictures(&s).len();
                let pictures = match n {
                    0 => String::new(),
                    1 => " (a picture)".into(),
                    n => format!(" ({n} pictures)"),
                };
                println!("- {}: {}{pictures} [{}]", s.word, s.means, s.id);
            }
        }
        WordCmd::Add {
            word,
            means,
            tags,
            pictures,
        } => {
            let mut s = inline_core::Spell::new(word, means.unwrap_or_default());
            s.tags = tags;
            let pictures: Vec<_> = pictures.into_iter().map(ImageInput::Path).collect();
            let saved = v.learn_word(s, &pictures)?;
            if json {
                return print_json(&saved);
            }
            println!("{} {}", saved.message, saved.id);
        }
        WordCmd::Import { file } => {
            #[derive(serde::Deserialize)]
            struct Line {
                word: String,
                #[serde(default)]
                means: String,
                #[serde(default)]
                tags: Vec<String>,
                #[serde(default)]
                pictures: Vec<PathBuf>,
            }
            let text = std::fs::read_to_string(&file)
                .map_err(|e| Error::Invalid(format!("Can't read {}: {e}", file.display())))?;
            let lines: Vec<Line> = serde_json::from_str(&text)
                .map_err(|e| Error::Invalid(format!("Can't read {}: {e}", file.display())))?;
            let beside = file.parent().unwrap_or(std::path::Path::new(""));
            let n = lines.len();
            let words = lines
                .into_iter()
                .map(|l| {
                    let mut s = inline_core::Spell::new(l.word, l.means);
                    s.tags = l.tags;
                    let pictures = l.pictures.iter().map(|p| ImageInput::Path(beside.join(p)));
                    (s, pictures.collect())
                })
                .collect();
            let op = v.learn_words(words)?;
            println!("{n} words are in the Spellbook. Undo with: inl undo {op}");
        }
        WordCmd::Remove { word } => {
            let s = v.spell(&word)?;
            let op = v.remove_spell(&s.id)?;
            println!("Removed {}. Undo with: inl undo {op}", s.word);
        }
    }
    Ok(())
}

fn skill(v: Vault, cmd: SkillCmd, json: bool) -> Result<(), Error> {
    match cmd {
        SkillCmd::List {
            query,
            group,
            profile,
        } => {
            let query = query.join(" ");
            let all = v.skills()?;
            let total = all.len();
            let is = |g: &str, s: &str| g.eq_ignore_ascii_case(s);
            let all: Vec<_> = all
                .into_iter()
                .filter(|s| group.as_ref().is_none_or(|g| is(g, &s.group)))
                .filter(|s| {
                    let p = profile.as_ref();
                    p.is_none_or(|p| s.profiles.iter().any(|x| is(p, x)))
                })
                .collect();
            let found: Vec<_> = inline_core::find_skills(&all, &query)
                .into_iter()
                .map(|i| &all[i])
                .collect();
            if json {
                return print_json(&found);
            }
            if found.is_empty() {
                println!("No skills.");
            } else if query.is_empty() && group.is_none() && profile.is_none() {
                let mut groups = std::collections::BTreeMap::<&str, usize>::new();
                for s in &found {
                    *groups.entry(&s.group).or_default() += 1;
                }
                for (g, n) in groups {
                    println!("- {g}: {n}");
                }
                println!("{total} skills. Look with: inl skill list <words>, or --group <group>");
            } else {
                for s in &found {
                    let says = inline_core::first_sentence(&s.says).unwrap_or_default();
                    println!("- {}: {} [{}]", s.name, clip_line(&says), s.group);
                }
            }
        }
        SkillCmd::Show { name } => {
            let s = v.skill(&name)?;
            if json {
                return print_json(&s);
            }
            println!("{}: {}", s.name, s.says);
            println!("Group: {}", s.group);
            if !s.note.is_empty() {
                println!("Note: {}", s.note);
            }
            if !s.profiles.is_empty() {
                println!("Linked to: {}", s.profiles.join(", "));
            }
            for p in &s.places {
                let by = match p.read_by.is_empty() {
                    true => String::new(),
                    false => format!(" (read by {})", p.read_by.join(", ")),
                };
                println!("{}{by}", p.folder.join("SKILL.md").display());
            }
            if s.differs {
                println!("These aren't the same: one is a different version.");
            }
        }
        SkillCmd::Set {
            names,
            group,
            note,
            link,
            unlink,
        } => {
            let edit = inline_core::SkillEdit {
                group,
                note,
                link,
                unlink,
            };
            let op = v.edit_skills(&names, &edit)?;
            println!("Changed {}. Undo with: inl undo {op}", names.join(", "));
        }
    }
    Ok(())
}

/// One line of a list, short enough to scan.
fn clip_line(s: &str) -> String {
    match s.char_indices().nth(140) {
        Some((i, _)) => format!("{}…", s[..i].trim_end()),
        None => s.to_string(),
    }
}

fn gallery(v: Vault, cmd: GalleryCmd, json: bool) -> Result<i32, Error> {
    match cmd {
        GalleryCmd::List { profile } => {
            let p = v.load(&profile)?;
            let photos = v.profile_photos(&p);
            if json {
                print_json(&photos)?;
            } else if photos.is_empty() {
                println!("No photos in {}.", p.title());
            } else {
                let mut first = true;
                for kind in PhotoKind::ORDER {
                    let group: Vec<_> = photos.iter().filter(|ph| ph.kind == kind).collect();
                    if group.is_empty() {
                        continue;
                    }
                    if !first {
                        println!();
                    }
                    first = false;
                    println!("{}", kind.heading());
                    for ph in group {
                        match &ph.user_said {
                            Some(said) => println!("  {}  \u{201c}{said}\u{201d}", ph.id),
                            None => println!("  {}  {}", ph.id, ph.text),
                        }
                        if ph.user_said.as_deref() != Some(ph.text.as_str())
                            && ph.user_said.is_some()
                        {
                            println!("      {}", ph.text);
                        }
                        println!("      {}", ph.image_path.display());
                    }
                }
            }
        }
        GalleryCmd::Add {
            profile,
            image,
            liked,
            disliked: _,
            said,
        } => {
            let saved = v.add_photo(&profile, liked, ImageInput::Path(image), &said)?;
            if json {
                print_json(&saved)?;
            } else {
                println!(
                    "{} Id {}. Undo with: inl undo {}",
                    saved.message, saved.id, saved.id
                );
            }
        }
    }
    Ok(0)
}

const PLUGIN_GUIDE: &str = include_str!("../../../docs/guide/PLUGINS.md");

/// Asks the person at the terminal. Agents run without one, so what's the user's call stays theirs.
fn confirm(question: &str) -> Result<(), Error> {
    if !std::io::stdin().is_terminal() {
        return Err(Error::Invalid(
            "That's the user's call: they keep plugins in Inline's inbox, or run this in their own terminal."
                .into(),
        ));
    }
    eprint!("{question} [y/N] ");
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|e| Error::Io(format!("stdin: {e}")))?;
    if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        Ok(())
    } else {
        Err(Error::Invalid("Left as it was.".into()))
    }
}

fn plugin_line(p: &inline_core::Plugin) -> String {
    format!("{} ({}): {}", p.id, p.name, p.state.words())
}

fn plugin_cmd(v: Vault, cmd: PluginCmd, json: bool) -> Result<i32, Error> {
    match cmd {
        PluginCmd::Guide => print!("{PLUGIN_GUIDE}"),
        PluginCmd::New { id, tier, name } => {
            let dir = v.new_plugin(&id, name.as_deref(), tier)?;
            if json {
                print_json(&serde_json::json!({"id": id, "folder": dir}))?;
            } else {
                println!("Wrote a starter plugin in {}.", dir.display());
                if tier == 1 {
                    println!("Try it: inl plugin run {id} change-case text=\"hello there\"");
                    println!("Check it: inl plugin check {id}. The guide: inl plugin guide.");
                } else {
                    println!(
                        "Check it: inl plugin build {id} --check. The guide: inl plugin guide."
                    );
                }
            }
        }
        PluginCmd::Build { ids, remove, check } => {
            let source = inline_core::source_dir()?;
            let mode = if check {
                inline_core::BuildMode::Check
            } else {
                inline_core::BuildMode::Release
            };
            if !json {
                eprintln!(
                    "Building Inline from {} with cargo. The first build takes a while.",
                    source.display()
                );
            }
            let report = v.build_tier2(&source, &ids, &remove, mode)?;
            if json {
                print_json(&report)?;
            } else {
                let names: Vec<&str> = report.plugins.iter().map(|b| b.id.as_str()).collect();
                let list = if names.is_empty() {
                    "no Tier 2 plugins".to_string()
                } else {
                    names.join(", ")
                };
                if check {
                    println!(
                        "Checked: Inline builds with {list}, and each starts and draws its page. Inline's source is as it was."
                    );
                } else {
                    println!("Built Inline with {list}.");
                    println!(
                        "To use it, the user packs and installs it: they run `python scripts/build.py package` in {}, then open the Inline-Setup in its dist folder.",
                        report.source.display()
                    );
                }
            }
        }
        PluginCmd::Add {
            folder,
            id,
            replace,
        } => {
            let dir = v.add_plugin(&folder, id.as_deref(), replace)?;
            let id = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let p = v.plugin(&id)?;
            if json {
                print_json(&p)?;
            } else {
                println!("Copied into {}.", dir.display());
                println!("{}", plugin_line(&p));
                for e in &p.problems {
                    println!("  Problem: {e}");
                }
            }
        }
        PluginCmd::Check { id } => {
            let plugins = match id {
                Some(id) => vec![v.plugin(&id)?],
                None => v.plugins(),
            };
            let broken = plugins.iter().any(|p| !p.problems.is_empty());
            if json {
                print_json(&plugins)?;
            } else if plugins.is_empty() {
                println!("No plugins yet. Start one with: inl plugin new <name>");
            } else {
                for p in &plugins {
                    if p.problems.is_empty() {
                        println!("{} ({}): ready. It's {}.", p.id, p.name, p.state.words());
                    } else {
                        println!("{} ({}): can't run yet.", p.id, p.name);
                    }
                    for e in &p.problems {
                        println!("  Problem: {e}");
                    }
                    for w in &p.warnings {
                        println!("  Worth fixing: {w}");
                    }
                    if p.problems.is_empty() && p.tier == 1 {
                        let programs = p.programs();
                        if !programs.is_empty() {
                            println!("  Runs {}.", programs.join(", "));
                        }
                    }
                }
            }
            return Ok(if broken { 1 } else { 0 });
        }
        PluginCmd::List => {
            let plugins = v.plugins();
            if json {
                print_json(&plugins)?;
            } else if plugins.is_empty() {
                println!("No plugins yet. Start one with: inl plugin new <name>");
            } else {
                for p in &plugins {
                    println!("{}", plugin_line(p));
                    if !p.about.is_empty() {
                        println!("    {}", p.about);
                    }
                }
            }
        }
        PluginCmd::Show { id } => {
            let p = v.plugin(&id)?;
            if json {
                print_json(&p)?;
            } else {
                print!("{}", p.usage());
                if p.state != inline_core::PluginState::Live {
                    println!("\n(It's {}.)", p.state.words());
                }
            }
        }
        PluginCmd::Run {
            id,
            action,
            fields,
            preview,
        } => {
            let mut map = std::collections::BTreeMap::new();
            for f in fields {
                let Some((k, val)) = f.split_once('=') else {
                    return Err(Error::Invalid(format!(
                        "\"{f}\" isn't field=value. Quote values with spaces: text=\"two words\"."
                    )));
                };
                map.insert(k.trim().to_string(), val.to_string());
            }
            let out = v.run_plugin(inline_core::RunPlugin {
                plugin: id,
                action,
                fields: map,
                by_agent: false,
                preview,
            })?;
            // A "not kept yet" note is in the JSON; plain output is only the result.
            if json {
                print_json(&out)?;
            } else {
                if !out.text.is_empty() {
                    println!("{}", out.text);
                }
                if let Some(f) = &out.file {
                    println!("{}", f.display());
                }
            }
        }
        PluginCmd::Keep { id } => {
            let p = v.plugin(&id)?;
            let programs = p.programs();
            confirm(&format!(
                "Keep {}? It runs {}.",
                p.name,
                if programs.is_empty() {
                    "nothing yet".to_string()
                } else {
                    programs.join(", ")
                }
            ))?;
            let p = v.keep_plugin(&id)?;
            println!("{}", plugin_line(&p));
        }
        PluginCmd::Discard { id } => {
            let p = v.plugin(&id)?;
            confirm(&format!(
                "Discard {}? Its folder stays where it is.",
                p.name
            ))?;
            let p = v.discard_plugin(&id)?;
            println!("{}", plugin_line(&p));
        }
        PluginCmd::On { id } => {
            confirm(&format!("Turn {id} on?"))?;
            let p = v.set_plugin_on(&id, true)?;
            println!("{}", plugin_line(&p));
        }
        PluginCmd::Off { id } => {
            let p = v.set_plugin_on(&id, false)?;
            println!("{}", plugin_line(&p));
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::wakes_chats;

    #[test]
    fn only_a_claude_code_that_wakes_chats_gets_a_listener() {
        for (agent, wakes) in [
            ("claude-code_2-1-287_harness", true),
            ("claude-code_2-1-358_agent", true),
            ("claude-code_3-0-0_harness", true),
            ("claude-code_2-1-286_harness", false),
            ("claude-code_2-1_harness", false),
            ("claude-code", false),
            ("another-tool_9-9-9", false),
            ("", false),
        ] {
            assert_eq!(wakes_chats(agent), wakes, "{agent}");
        }
    }
}
