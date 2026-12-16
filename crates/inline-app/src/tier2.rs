//! Tier 2 plugins built into this copy of Inline: Rust crates with their own
//! screens. `inl plugin build` writes the list between the markers, and the matching lines in
//! this crate's Cargo.toml.

use std::path::Path;

use gpui::App;
use inline_core::Vault;
use inline_ui::plugin::{Breadcrumb, PluginContext, Registration, Running};

use crate::settings::AppSettings;

/// Every Tier 2 plugin compiled in.
pub fn registrations() -> Vec<Registration> {
    #[allow(unused_mut)]
    let mut list: Vec<Registration> = Vec::new();
    // >>> plugins built by `inl plugin build` (don't edit by hand)
    // <<< plugins built by `inl plugin build`
    list
}

pub struct Started {
    pub running: Vec<Box<dyn Running>>,
    /// Sentences for the user, such as a plugin turned off after it crashed Inline.
    pub notes: Vec<String>,
}

/// Starts every Tier 2 plugin that's on. A plugin that took Inline down while starting last
/// time is turned off first, so Inline can't crash-loop.
pub fn start(
    vault: &Vault,
    settings: &mut AppSettings,
    settings_path: &Path,
    all_off: bool,
    cx: &mut App,
) -> Started {
    let crumb = Breadcrumb::new(&inline_core::cache_root());
    let regs = registrations();
    let mut notes = Vec::new();
    if let Some(id) = crumb.left_over() {
        if !settings.plugins_off.contains(&id) {
            settings.plugins_off.push(id.clone());
            let _ = settings.save(settings_path);
        }
        let name = regs
            .iter()
            .find(|r| r.info.id == id)
            .map_or(id.as_str(), |r| r.info.name);
        notes.push(format!(
            "{name} stopped Inline while it was starting, so it's off now."
        ));
    }
    let mut running = Vec::new();
    if all_off {
        return Started { running, notes };
    }
    for r in regs {
        let id = r.info.id;
        if settings.plugins_off.iter().any(|o| o == id) {
            continue;
        }
        let ctx = PluginContext {
            vault: vault.root().to_path_buf(),
            data: vault.plugins_dir().join(id).join("data"),
            cache: vault.plugin_cache_dir(id),
        };
        crumb.starting(id);
        running.push(r.start(ctx, cx));
        crumb.started();
    }
    Started { running, notes }
}
