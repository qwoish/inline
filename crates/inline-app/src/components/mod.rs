//! UI components for Inline.
//!
//! Views compose only these components and never style raw elements.

pub mod agent_view;
pub mod capture_panel;
pub mod card_strip;
pub mod clip_grid;
pub mod gallery;
pub mod home_page;
pub mod inline_editor;
pub mod knock_page;
pub mod markup_stage;
pub mod markup_tools;
pub mod needs_you;
pub mod notes;
pub mod opened_rule;
pub mod plugin_page;
pub mod profile_menu;
pub mod project_page;
pub mod request_page;
pub mod rule_row;
pub mod search_panel;
pub mod settings_page;
pub mod tool_page;
pub mod top_bar;
pub mod voice_live;

pub(crate) mod inbox;
pub(crate) mod saved;

pub use inline_ui::components::motion;
pub use inline_ui::components::*;

pub use agent_view::{AgentLine, AgentSheet};
pub use capture_panel::{CaptureKind, CaptureMenu, CapturePanelView, MenuRow};
pub use card_strip::{CardEntry, CardStrip};
pub use gallery::{AddPhotoCard, GalleryGrid, PhotoPanel};
pub use home_page::HomePage;
pub use inline_editor::InlineEditor;
pub use needs_you::{FixBox, ProjectList};
pub use notes::{
    ActionMenu, AddBox, Anchor, DatedParts, KeyHandler, PartLook, PasteHandler, TitleList,
    TitleListRow, anchored, back_link,
};
pub use opened_rule::{OpenedRule, ReviewActions};
pub use plugin_page::PluginPage;
pub use profile_menu::{ProfileMenu, SwitcherEntry};
pub use project_page::ProjectOverview;
pub use request_page::{LineAnchors, NOTES_PLACEHOLDER, RequestPage};
pub use rule_row::{RuleLead, RuleRow};
pub use search_panel::{SearchPanel, SearchRow};
pub use settings_page::{HotkeyNote, SettingsPage, SettingsViewData};
pub use tool_page::{ToolMedia, ToolPage, ToolPart, ToolResult};
pub use top_bar::{TopBar, TopBarAnchors, TopBarTab};
