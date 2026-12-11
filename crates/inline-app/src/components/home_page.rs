//! Home: the waiting strip, the profile card strips, and Plugins.

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder,
};

use crate::components::{CardEntry, CardStrip, StrHandler, WaitingLine, focus_ring, motion};
use crate::plugin_ui::PluginUiSpec;
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone)]
pub struct WaitingData {
    /// The profile `Review them` opens.
    pub profile_name: String,
    pub sentence: String,
}

#[derive(IntoElement)]
pub struct HomePage {
    palette: Palette,
    waiting: Option<WaitingData>,
    cards: Vec<CardEntry>,
    plugins: Vec<PluginUiSpec>,
    /// Keyboard focus across cards, then plugins.
    focused: Option<usize>,
    pinned: Option<usize>,
    on_open_profile: Option<StrHandler>,
    on_open_plugin: Option<StrHandler>,
    on_review: Option<StrHandler>,
}

impl HomePage {
    pub fn new(
        palette: Palette,
        waiting: Option<WaitingData>,
        cards: Vec<CardEntry>,
        plugins: Vec<PluginUiSpec>,
    ) -> Self {
        Self {
            palette,
            waiting,
            cards,
            plugins,
            focused: None,
            pinned: None,
            on_open_profile: None,
            on_open_plugin: None,
            on_review: None,
        }
    }

    pub fn focused(mut self, focused: Option<usize>) -> Self {
        self.focused = focused;
        self
    }

    /// Widens a card as if hovered (for screenshots).
    pub fn pinned(mut self, pinned: Option<usize>) -> Self {
        self.pinned = pinned;
        self
    }

    pub fn on_open_profile(mut self, f: StrHandler) -> Self {
        self.on_open_profile = Some(f);
        self
    }

    pub fn on_open_plugin(mut self, f: StrHandler) -> Self {
        self.on_open_plugin = Some(f);
        self
    }

    pub fn on_review(mut self, f: StrHandler) -> Self {
        self.on_review = Some(f);
        self
    }

    /// Cards per strip row at the current window width.
    pub fn per_row(window: &Window) -> usize {
        theme::cards_per_row(theme::column_width_for(theme::layout_width(window)))
    }
}

fn block_heading(label: &'static str, pal: Palette) -> impl IntoElement {
    div()
        .mb(theme::heading_gap())
        .text_token(theme::SMALL_STRONG)
        .text_color(pal.muted)
        .child(label)
}

impl RenderOnce for HomePage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let per_row = Self::per_row(window);
        let card_count = self.cards.len();

        let waiting = self.waiting.map(|w| {
            let target = w.profile_name;
            let cb = self.on_review.clone();
            let mut line = WaitingLine::new(pal, w.sentence, "Review them").strip(true);
            if let Some(cb) = cb {
                line = line.on_action(move |_, window, cx| cb(&target, window, cx));
            }
            line
        });

        let mut strips = div().flex().flex_col().gap(theme::card_gap());
        for (row, chunk) in self.cards.chunks(per_row).enumerate() {
            let base = row * per_row;
            let focused = self
                .focused
                .filter(|&f| f >= base && f < base + chunk.len())
                .map(|f| f - base);
            let pinned = self
                .pinned
                .filter(|&f| f >= base && f < base + chunk.len())
                .map(|f| f - base);
            strips = strips.child(
                CardStrip::new(format!("card-strip-{row}"), pal, chunk.to_vec(), per_row)
                    .focused(focused)
                    .pinned(pinned)
                    .on_open(self.on_open_profile.clone()),
            );
        }
        let profiles = div()
            .flex()
            .flex_col()
            .child(block_heading("Profiles", pal))
            .child(strips);

        let plugins = (!self.plugins.is_empty()).then(|| {
            let mut col = div().flex().flex_col().gap(theme::card_gap());
            for (i, p) in self.plugins.iter().enumerate() {
                let id = ElementId::NamedInteger("home-plugin".into(), i as u64);
                let (h, on_hover) = motion::hover(id.clone(), window, cx);
                let focused = self.focused == Some(card_count + i);
                let target = p.id.clone();
                let cb = self.on_open_plugin.clone();
                col = col.child(
                    div()
                        .id(id)
                        .relative()
                        .w_full()
                        .py(theme::plugin_row_pad_y())
                        .px(theme::plugin_row_pad_x())
                        .rounded(theme::r_card())
                        .bg(theme::mix(pal.surface, pal.surface_hi, h))
                        .border(theme::hairline(window))
                        .border_color(pal.edge)
                        .flex()
                        .items_baseline()
                        .gap(theme::s24())
                        .cursor_pointer()
                        .on_hover(on_hover)
                        .when_some(cb, |el, cb| {
                            el.on_click(move |_, window, cx| cb(&target, window, cx))
                        })
                        .when(focused, |el| el.child(focus_ring(pal, theme::r_card())))
                        .child(
                            div()
                                .w(theme::plugin_name_width())
                                .flex_shrink_0()
                                .text_token(theme::BODY_STRONG)
                                .text_color(pal.text)
                                .truncate()
                                .child(SharedString::from(p.name.clone())),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_token(theme::BODY)
                                .text_color(pal.muted)
                                .child(SharedString::from(p.home_line.clone())),
                        ),
                );
            }
            div()
                .flex()
                .flex_col()
                .child(block_heading("Plugins", pal))
                .child(col)
        });

        div()
            .flex()
            .flex_col()
            .gap(theme::block_gap())
            .when_some(waiting, |el, w| el.child(w))
            .child(profiles)
            .when_some(plugins, |el, p| el.child(p))
    }
}
