//! Inline's core: the vault of Markdown files, profiles, rendering, search,
//! writes with history, the secret check, the log and `inl setup`.
//!
//! `inl` and the app only call into this crate.

pub mod account;
mod error;
mod frontmatter;
pub mod gitconfig;
mod links;
mod ops;
pub mod plancheck;
mod project;
mod render;
mod review;
mod search;
pub mod secrets;
mod seed;
pub mod setup;
mod store;
mod util;
mod vault;

pub use error::{Error, Result};
pub use frontmatter::Doc;
pub use account::{AccountCheck, AccountFacts, CheckState, Expected, PushSignIn};
pub use gitconfig::GitEnv;
pub use ops::{
    AddRule, GetResult, ImageInput, ProfileSummary, Saved, StartResult, UndoResult, hook_text,
};
pub use plancheck::{Flag, check_plan};
pub use project::{MatchedBy, Project, ProjectMatch, ProjectSummary};
pub use seed::SeedAddition;
pub use review::{Review, ReviewAnswer, ReviewKind, ReviewStatus, SubmitReview, Submitted};
pub use util::count_word;
pub use render::estimate_tokens;
pub use search::Hit;
pub use store::LogEntry;
pub use vault::{Item, Kind, Level, Profile, Vault};

/// Sent to every MCP client as `instructions`, and printed by `inl setup`.
pub const INSTRUCTIONS: &str =
    "Inline holds the user's shared guidance. Every AI tool they use follows the same profiles.
- Call `start` at the beginning of every task and follow Main.
- Before work in an area listed under Profiles, call `load_profile` for it.
- When the user says they dislike or like something and wants it remembered, call `add_rule`
  in the profile the work belongs to. Phrase it as a reusable instruction, put their words
  in `user_said`, and attach a screenshot of the specific part if you can capture one.
- Rules you come up with yourself: call `add_rule` without `user_said`. The user reviews them.
- Save durable knowledge only. Never save secrets, credentials or personal data.";
