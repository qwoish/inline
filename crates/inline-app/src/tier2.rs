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
    // Inline's own, above the built ones.
    #[allow(unused_mut)]
    let mut list: Vec<Registration> = vec![
        inline_ui::plugin::registration::<crate::first_party::accounts::AccountsPlugin>(),
        inline_ui::plugin::registration::<crate::first_party::markup::MarkupPlugin>(),
        inline_ui::plugin::registration::<crate::first_party::clipboard_view::ClipboardPlugin>(),
        inline_ui::plugin::registration::<crate::first_party::colours::ColoursPlugin>(),
        inline_ui::plugin::registration::<crate::first_party::ghost::GhostPlugin>(),
        inline_ui::plugin::registration::<crate::first_party::knock_tab::KnockPlugin>(),
        inline_ui::plugin::registration::<crate::first_party::pc::PcPlugin>(),
        inline_ui::plugin::registration::<crate::first_party::recorder::RecorderPlugin>(),
        inline_ui::plugin::registration::<crate::first_party::skills::SkillsPlugin>(),
        inline_ui::plugin::registration::<crate::first_party::unmade::UnmadePlugin>(),
        inline_ui::plugin::registration::<crate::first_party::voice::VoicePlugin>(),
    ];
    // >>> plugins built by `inl plugin build` (don't edit by hand)
    // <<< plugins built by `inl plugin build`
    list
}

/// Built-in plugins with no page of their own: they live where they're used.
pub const NO_PAGE: [&str; 1] = [crate::first_party::voice::ID];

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
    crate::first_party::clipboard_view::set_keeping(
        !all_off
            && !settings
                .plugins_off
                .iter()
                .any(|o| o == crate::first_party::clipboard_view::ID),
    );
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

#[cfg(test)]
mod tests {
    use gpui::{Context, IntoElement, ParentElement, Render, TestAppContext, Window, div};
    use inline_ui::plugin::{PluginContext, Running, why_stopped};

    struct Host {
        plugins: Vec<Box<dyn Running>>,
        said: Vec<String>,
    }

    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut root = div();
            self.said.clear();
            for p in &self.plugins {
                let _ = p.top(window, cx);
                match p.page(window, cx) {
                    Ok(el) => root = root.child(el),
                    Err(why) => self.said.push(format!("{}: {why}", p.info().name)),
                }
                if let Err(why) = p.live(window, cx) {
                    self.said.push(format!("{}: {why}", p.info().name));
                }
            }
            root
        }
    }

    #[test]
    fn built_in_names_are_reserved() {
        let first_party = [
            crate::first_party::accounts::ID,
            crate::first_party::clipboard_view::ID,
            crate::first_party::colours::ID,
            crate::first_party::ghost::ID,
            crate::first_party::knock_tab::ID,
            crate::first_party::markup::ID,
            crate::first_party::pc::ID,
            crate::first_party::recorder::ID,
            crate::first_party::skills::ID,
            crate::first_party::unmade::ID,
            crate::first_party::voice::ID,
        ];
        for id in first_party {
            assert!(inline_core::BUILT_IN_PLUGINS.contains(&id), "{id}");
        }
        assert_eq!(inline_core::BUILT_IN_PLUGINS.len(), first_party.len());
    }

    /// `inl plugin build --check` runs this: every built Tier 2 plugin starts and draws its
    /// page without panicking, headless.
    #[test]
    fn every_built_plugin_starts_and_draws() {
        let tmp = tempfile::tempdir().unwrap();
        let mut cx = TestAppContext::single();
        // What a page with a text field needs, as in `main`.
        cx.update(gpui_component::init);
        let mut plugins = Vec::new();
        for r in super::registrations() {
            let id = r.info.id;
            let ctx = PluginContext {
                vault: tmp.path().to_path_buf(),
                data: tmp.path().join(id).join("data"),
                cache: tmp.path().join(id).join("cache"),
            };
            let started = cx.update(|cx| inline_ui::plugin::contain(id, || r.start(ctx, cx)));
            match started {
                Ok(p) => plugins.push(p),
                Err(why) => panic!("{} failed while starting: {why}", r.info.name),
            }
        }
        let names: Vec<&str> = plugins.iter().map(|p| p.info().name).collect();
        let (host, vcx) = cx.add_window_view(|_, _| Host {
            plugins,
            said: Vec::new(),
        });
        vcx.run_until_parked();
        let said = host.read_with(vcx, |h, _| h.said.clone());
        assert!(said.is_empty(), "{}", said.join("\n"));
        for p in host.read_with(vcx, |h, _| {
            h.plugins.iter().map(|p| p.info().id).collect::<Vec<_>>()
        }) {
            assert!(why_stopped(p).is_none());
        }
        println!(
            "Drew {} Tier 2 plugin(s): {}",
            names.len(),
            names.join(", ")
        );
    }
}
