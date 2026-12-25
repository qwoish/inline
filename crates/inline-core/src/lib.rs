//! Inline's core: the vault of Markdown files, profiles, notes and links, rendering,
//! search, writes with history, the secret check, the log and `inl setup`.
//!
//! `inl` and the app only call into this crate.

pub mod account;
mod agents;
mod boards;
mod changes;
mod clips;
mod colours;
mod content_mark;
pub mod copies;
mod covers;
pub mod crash;
mod cuts;
mod declined;
mod error;
mod folder_links;
mod frontmatter;
mod gallery;
mod ghost;
pub mod gitconfig;
mod here;
mod history;
pub mod install;
mod item_cache;
mod knock;
mod knowledge;
mod lead;
mod links;
mod lists;
mod manage;
mod markup;
mod media;
mod messages;
mod my_accounts;
mod needed;
mod notes;
mod notes_index;
pub mod online;
mod ops;
mod places;
pub mod plancheck;
mod plugin_run;
mod plugin_tier2;
mod plugins;
mod previews;
mod profile_text;
mod project;
mod project_board;
mod quick_note;
mod reach;
mod recordings;
mod render;
mod review;
mod running;
mod search;
pub mod secrets;
mod seed;
mod services;
pub mod setup;
mod setup_file;
mod shown;
mod skill_watch;
mod skills;
mod spellbook;
mod startup;
mod store;
mod themes;
mod this_pc;
mod unmade;
pub mod updates;
mod util;
mod vault;
mod wake;

pub use account::{AccountCheck, AccountFacts, CheckState, Expected, PushSignIn};
pub use agents::{
    AGENTS_DIR, AgentRow, AgentSession, AgentState, AgentsOverview, QUIET_AFTER_MS, Wait,
    agent_reply_target, agents_overview, first_sentence,
};
pub use boards::{
    Align, BOARDS_DIR, Board, BoardChange, BoardCopy, BoardEdge, BoardEdit, BoardEdited, BoardNode,
    BoardSummary, Crop, Dash, End, Fill, Font, Ink, NewNode, NodeKind, PlacePicture, Shelf,
    TextSize, Thing, TrayEntry, What, Width, free_spot, text_size_arg, thing_size,
};
pub use clips::Clip;
pub use colours::{Colour, read_hex, write_hex};
pub use content_mark::{ContentChange, ContentMark};
pub use covers::Cover;
pub use cuts::{Cuts, Piece};
pub use declined::{Declined, is_the_user};
pub use error::{Error, Result};
pub use frontmatter::Doc;
pub use gallery::{Photo, PhotoKind};
pub use ghost::{FAINTEST, GhostChoices, GhostKind, GhostSlider, LEADING, LINES};
pub use gitconfig::GitEnv;
pub use here::{Caller, Chats, FIGURES, Here, figure_for, next_figure, tool_name};
pub use history::{HistoryEntry, HistoryKind, OwnChange};
pub use knock::{
    KnockAgent, KnockDone, KnockLease, KnockPresence, KnockQueued, KnockQuiet, KnockStatus,
    knock_exe, knock_finished, knock_open, knock_status,
};
pub use knowledge::Knowledge;
pub use lead::{KeptFile, LeadDesk};
pub use links::{Backlink, Holder, Link, LinkList, LinkView, Target};
pub use markup::{
    HIGHLIGHT_OPACITY, MARK_COLOURS, MARK_RED, Mark, MarkKind, Markup, MarkupVersion, arrow_head,
    arrow_shaft_end, image_size,
};
pub use media::{VideoPreview, is_clip, video_preview};
pub use messages::{
    ACTIVITY_DIR, ANYONE, Answer, Conversation, KEEP_DAYS, Listener, MESSAGE_CHARS, Message,
    PREVIEWS_DIR, Sent, YOU, messages_text, who,
};
pub use my_accounts::{MyAccount, next_account_name};
pub use notes::{
    BodyHow, BodyWrite, HomeNotes, LETTER_CHARS, NewNote, NewSaved, Note, NoteFilter, NotePart,
    NotePartEdit, NotePartKey, NoteSound, NoteSummary, NoteView, ReadBatchGuard, START_CHARS,
    SavedKind, note_text_as_saved, today, wav_seconds,
};
pub use ops::{
    AddRule, GetResult, HOOK_CHARS, ImageInput, NewReference, ProfileSummary, Saved, StartPart,
    StartResult, UndoResult, file_here, hook_text, hook_text_compacted,
};
pub use places::{
    PORTABLE_MARKER, cache_dir, default_vault, home, portable_data, portable_root,
    portable_root_for, portable_vault, settings_dir, settings_file, unpacked_from_zip, vault_in,
};
pub use plancheck::{Flag, check_plan};
pub use plugin_run::{PluginOutput, RunPlugin, cache_root, env_name, parse_range};
pub use plugin_tier2::{
    BuildMode, BuildReport, BuiltPlugin, built_plugins, crate_name, source_dir,
};
pub use plugins::{
    Action as PluginAction, Audience, BUILT_IN as BUILT_IN_PLUGINS, Field as PluginField,
    FieldKind, PLUGIN_FILE, PLUGINS_DIR, Plugin, PluginState, RANGE_PARTS, ResultKind,
    check_plugin_id,
};
pub use previews::{
    Feedback, NewPreview, PREVIEW_BYTES, Preview, PreviewState, PreviewVersion, Published,
};
pub use profile_text::{ProfileText, ProfileTextKind};
pub use project::{
    MatchedBy, Project, ProjectDraft, ProjectEdit, ProjectFacts, ProjectFolders, ProjectMatch,
    ProjectRepository, ProjectSummary,
};
pub use project_board::PROJECT_FRAMES;
pub use quick_note::{QuickText, picture_words};
pub use reach::set_share_patience;
pub use recordings::{
    COUNTDOWNS, FRAME_RATES, PickedApp, REMOVED, REMOVED_DAYS, Recording, RecordingChoices,
    RemovedRecording, clock_words, cut_recording, mp4_seconds, new_recording, recordings,
    remove_recording, removed_recordings, removed_too_long, rename_recording, restore_recording,
    size_words,
};
pub use render::estimate_tokens;
pub use review::{Review, ReviewAnswer, ReviewKind, ReviewStatus, SubmitReview, Submitted};
pub use running::{Running, RunningApp, Watcher};
pub use search::{Hit, SearchSnapshot};
pub use seed::SeedAddition;
pub use services::{SERVICES, Service, host, service_of, services_like};
pub use setup_file::{SetupFile, SetupFileOptions, SetupFilePlan};
pub use shown::{SHOW_DIR, Shown};
pub use skill_watch::{SkillInside, SkillMemory, SkillNews};
pub use skills::{SKILL_GROUPS, Skill, SkillEdit, SkillPlace, UNSORTED, find_skills};
pub use spellbook::{STARTER_SPELLS, Spell};
pub use startup::{StartItem, StartKind, StartMemory, StartPlaces, Startup, Switch};
pub use store::{BOARD_HISTORY_KEEP, FileChange, LogEntry, RecoveryReport};
pub use themes::{
    EXAMPLE_THEMES, THEME_COLOURS, Theme, ThemeEntry, all_themes, contrast, make_theme_file,
    parse_colour, parse_theme, read_themes, theme_text, theme_warnings,
};
pub use unmade::{AiLabel, UnmadeFile, unmake_file};
pub use util::{
    count_word, folder_contains, has_every_word, new_id as new_change_id, one_line, short_code,
    truncate,
};
pub use vault::{Item, Kind, Level, Profile, Vault};

/// Sent to every MCP client as `instructions`, and printed by `inl setup`.
pub const INSTRUCTIONS: &str =
    "Inline holds the user's shared guidance. Every AI tool they use follows the same profiles.
- Call `start` once, at the beginning of a chat, and follow Main. Skip it when its text is
  already in the chat. After your chat was compacted, or when it goes on from a summary, call
  it again and read the project's knowledge files it names.
- Before work in an area listed under Profiles, call `load_profile` for it.
- When the user says they dislike or like something for good, call `add_rule` in the profile
  the work belongs to. Phrase it as a reusable instruction, put their words in `user_said`,
  and attach a screenshot of the specific part if you can capture one. For a rule you came
  up with yourself, leave `user_said` out.
- Profiles are for every project of their kind. What's about the project you're in (its look,
  its pieces, what to build first) goes in its own `knowledge/` DECISIONS or LOOK, never in a
  profile: the next project may be nothing like it.
- Save without asking in the chat: the user accepts or declines each one in Inline. What they
  decline is gone; carry on as if it never happened.
- Save durable knowledge only. Never save secrets, credentials or personal data.";
