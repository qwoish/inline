//! UI components for Inline.
//!
//! Views compose only these components and never style raw elements.

pub mod account_form;
pub mod account_keys;
pub mod action_menu;
pub mod agent_view;
pub mod agents;
pub mod board;
pub mod capture_panel;
pub mod clip_grid;
pub mod colours_page;
pub mod figures;
pub mod find_bar;
pub mod gallery;
pub mod ghost;
pub mod go_panel;
pub mod guide;
pub mod history;
pub mod home_page;
pub mod inline_editor;
pub mod lead;
pub mod make_menu;
pub mod markup_stage;
pub mod markup_tools;
pub mod needs_you;
pub mod notes;
pub mod opened_rule;
pub mod page_list;
pub mod pc_page;
pub mod picture_page;
pub mod player;
pub mod plugin_page;
pub mod preview_view;
pub mod profile_index;
pub mod profile_menu;
pub mod project_form;
pub mod project_page;
pub mod quick_note;
pub mod recorder;
pub mod remind_panel;
pub mod request_page;
pub mod rule_row;
pub mod search_panel;
pub mod settings_page;
pub mod shelves;
pub mod side_cover;
pub mod side_motion;
pub mod sidebar;
pub mod skill_shelf;
pub mod spells;
pub mod things;
pub mod title_bar;
pub mod tool_page;
pub mod tour;
pub mod unmade_stage;
pub mod voice_live;
pub mod wall;
pub mod written;

pub(crate) mod inbox;
pub(crate) mod saved;

pub use inline_ui::components::motion;
pub use inline_ui::components::*;

pub use action_menu::{ActionMenu, MenuItem, MenuTitle};
pub use agent_view::{AgentLine, AgentSheet};
pub use board::{BoardEvent, BoardView, picture_panel};
pub use capture_panel::{CaptureKind, CaptureMenu, CapturePanelView, MenuRow};
pub use clip_grid::{ClipAction, ClipBar, ClipHandler, pick_tick, reference_items};
pub use gallery::{AddPhotoCard, PhotoPanel};
pub use go_panel::{GoPanel, GoPanelRow, name_panel};
pub use guide::{
    Cover, GuideRule, PlaceTabs, RuleShape, Steps, Vow, guide_column, guide_part, guide_width,
    kept_part, reading_column, reading_width, said_stack, side_by_side, vow_lines,
};
pub use home_page::HomePage;
pub use inline_editor::InlineEditor;
pub use make_menu::{Make, MakeMenu};
pub use needs_you::FixBox;
pub use notes::{Anchor, DatedParts, PartLook, TitleList, TitleListRow, anchored, back_link};
pub use opened_rule::{OpenedRule, ReviewActions};
pub use plugin_page::PluginPage;
pub use profile_menu::SwitcherEntry;
pub use project_form::{FormPart, ProjectForm, form_fields, form_list};
pub use project_page::{Hero, ProjectOverview};
pub use request_page::{LineAnchors, NOTES_PLACEHOLDER, RequestPage};
pub use rule_row::{RuleLead, RuleRow};
pub use search_panel::{SearchPanel, SearchRow};
pub use settings_page::{HotkeyNote, SettingsPage, SettingsViewData};
pub use sidebar::{
    GoHandler, GoMenuHandler, Head, How, Lead, SideGroup, SideRow, Sidebar, goes_to,
};
pub use things::{Mini, at_the_edges, grid, page_stack};
pub use title_bar::{TitleBar, TitleBarAnchors, TitleBarTab};
pub use tool_page::read_colour;
pub use tool_page::{ToolMedia, ToolPage, ToolPart, ToolResult};
pub use wall::{Picking, TileFace, TileMenuHandler, Viewer, Wall, WallTile};
pub use written::{NotePaper, NoteTitle, PenBar, SpotHandler, Written, note_width};

/// `Copy #7k2m`: the short id you give an agent to point it at this.
pub fn copy_id_label(id: &str) -> gpui::SharedString {
    format!("Copy {}", inline_core::short_code(id)).into()
}
