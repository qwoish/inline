//! Inline's look, shared by the app and Tier 2 plugins: the theme, the
//! components, the embedded fonts and icons, and the plugin trait.
//!
//! `inl` never depends on this crate.

pub mod assets;
pub mod brands;
pub mod components;
pub mod plugin;
pub mod theme;
/// The component library Inline's text fields come from, so plugins needn't add it.
pub use gpui_component;
