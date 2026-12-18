//! Profiles in tree order, for the list beside the page.

pub use inline_ui::components::float::{FloatAlign, dismiss_layer, float_at, float_panel};

#[derive(Debug, Clone)]
pub struct SwitcherEntry {
    pub name: String,
    pub title: String,
    pub depth: usize,
}
