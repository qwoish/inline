//! __NAME__: a Tier 2 plugin for Inline. It runs as it is; make it yours.
//!
//! Inline calls `registration()` to build it in. Use `plugin::listener` for event handlers
//! and `plugin::background` for slow work, so a panic turns this plugin off instead of
//! taking Inline down.

use gpui::{AnyElement, Context, IntoElement, ParentElement, Styled, Window, div};
use inline_ui::components::{Button, ButtonKind, PageHeader, Sheet, SheetGroup};
use inline_ui::plugin::{self, Plugin, PluginContext, PluginInfo, Registration};
use inline_ui::theme::{self, TextStyled};

/// What `inl plugin build` wires into Inline. Keep this name.
pub fn registration() -> Registration {
    plugin::registration::<Starter>()
}

pub struct Starter {
    ctx: PluginContext,
    clicks: u32,
    /// The last thing saving said.
    said: Option<String>,
}

impl Plugin for Starter {
    fn info() -> PluginInfo {
        PluginInfo {
            id: "__ID__",
            name: "__NAME__",
            about: "A starter page with a counter, saved state and background work.",
        }
    }

    fn new(ctx: PluginContext, _cx: &mut Context<Self>) -> Self {
        Starter {
            ctx,
            clicks: 0,
            said: None,
        }
    }

    fn page(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = theme::palette(cx);

        let count = Button::new("count", format!("Clicked {} times", self.clicks), pal)
            .kind(ButtonKind::Main)
            .on_click(plugin::listener(cx, |this: &mut Self, _, _, cx| {
                this.clicks += 1;
                cx.notify();
            }));

        let save = Button::new("save", "Save the count", pal).on_click(plugin::listener(
            cx,
            |this: &mut Self, _, _, cx| {
                let file = this.ctx.data.join("count.txt");
                let clicks = this.clicks;
                // Files are slow: write on a background thread, then show what happened.
                plugin::background(
                    cx,
                    move || {
                        std::fs::create_dir_all(file.parent().unwrap_or(&file))
                            .and_then(|_| std::fs::write(&file, clicks.to_string()))
                            .map(|_| format!("Saved to {}.", file.display()))
                            .unwrap_or_else(|e| format!("Couldn't save: {e}."))
                    },
                    |this: &mut Self, said, cx| {
                        this.said = Some(said);
                        cx.notify();
                    },
                );
            },
        ));

        // A panic here is contained: Inline shows one sentence and turns the plugin off.
        let crash = Button::new("crash", "Make it crash", pal)
            .kind(ButtonKind::Quiet)
            .on_click(plugin::listener(cx, |_: &mut Self, _, _, _| {
                panic!("the starter's crash button");
            }));

        let said = div()
            .text_token(theme::BODY)
            .text_color(pal.muted)
            .child(self.said.clone().unwrap_or_else(|| "Nothing saved yet.".into()));

        div()
            .flex()
            .flex_col()
            .gap(theme::block_gap())
            .child(PageHeader::new(pal, "__NAME__").when(Self::info().about))
            .child(
                Sheet::new(pal)
                    .group(SheetGroup::new("Count", vec![count.into_any_element()]))
                    .group(SheetGroup::new(
                        "Save",
                        vec![save.into_any_element(), said.into_any_element()],
                    ))
                    .group(SheetGroup::new("Crash", vec![crash.into_any_element()])),
            )
            .into_any_element()
    }
}
