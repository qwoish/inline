//! A plugin's tab, drawn by Inline from its declarative spec.

use std::rc::Rc;

use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
    prelude::FluentBuilder,
};

use crate::components::{
    Button, ButtonKind, IndexHandler, PageHeader, Segmented, Sheet, SheetGroup, empty_state,
};
use crate::plugin_ui::{PluginActionSpec, PluginUiSpec};
use crate::theme::{self, Palette, TextStyled};

pub type PluginActionHandler = Rc<dyn Fn(&(String, String), &mut Window, &mut App) + 'static>;

#[derive(IntoElement)]
pub struct PluginPage {
    palette: Palette,
    plugin: PluginUiSpec,
    view: usize,
    on_view: Option<IndexHandler>,
    on_action: Option<PluginActionHandler>,
}

impl PluginPage {
    pub fn new(palette: Palette, plugin: PluginUiSpec, view: usize) -> Self {
        Self {
            palette,
            plugin,
            view,
            on_view: None,
            on_action: None,
        }
    }

    pub fn on_view(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_view = Some(Rc::new(f));
        self
    }

    pub fn on_action(
        mut self,
        f: impl Fn(&(String, String), &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_action = Some(Rc::new(f));
        self
    }
}

fn action_button(
    act: PluginActionSpec,
    pal: Palette,
    on_action: Option<PluginActionHandler>,
) -> Button {
    let payload = (act.id.clone(), act.command);
    Button::new(
        SharedString::from(format!("plugin-act-{}", act.id)),
        act.label,
        pal,
    )
    .kind(if act.main {
        ButtonKind::Main
    } else {
        ButtonKind::Quiet
    })
    .when_some(on_action, |b, cb| {
        b.on_click(move |_, window, cx| cb(&payload, window, cx))
    })
}

impl RenderOnce for PluginPage {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let Some(tab) = self.plugin.tab else {
            return div().into_any_element();
        };
        let view_idx = self.view.min(tab.views.len().saturating_sub(1));

        let mut header = PageHeader::new(pal, tab.label.clone()).when(tab.subtitle.clone());
        if tab.views.len() > 1 {
            let labels = tab
                .views
                .iter()
                .map(|v| SharedString::from(v.label.clone()))
                .collect();
            let mut seg = Segmented::new("plugin-views", labels, view_idx, pal);
            if let Some(cb) = self.on_view.clone() {
                seg = seg.on_select(move |i, w, cx| cb(i, w, cx));
            }
            header = header.trailing(seg);
        }
        if let Some(act) = tab.primary_action {
            header = header.trailing(action_button(act, pal, self.on_action.clone()));
        }

        let body: AnyElement = match tab.views.into_iter().nth(view_idx) {
            Some(view) if !view.items.is_empty() => {
                let groups = view.items.into_iter().map(|item| {
                    let mut acts = div().flex().flex_wrap().gap(theme::s8());
                    let has_actions = !item.actions.is_empty();
                    for (i, mut act) in item.actions.into_iter().enumerate() {
                        // Only the item waiting for you gets the accent.
                        act.main &= item.waiting;
                        let flush = i == 0 && !act.main;
                        acts = acts
                            .child(action_button(act, pal, self.on_action.clone()).flush(flush));
                    }
                    let row = div()
                        .pt(theme::side_heading_nudge())
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_token(theme::BODY)
                                .text_color(pal.text)
                                .child(SharedString::from(item.title)),
                        )
                        .when_some(item.detail, |el, d| {
                            el.child(
                                div()
                                    .mt(theme::s4())
                                    .text_token(theme::BODY)
                                    .text_color(pal.muted)
                                    .child(SharedString::from(d)),
                            )
                        })
                        .when(has_actions, |el| {
                            el.child(div().mt(theme::s12()).child(acts))
                        });
                    SheetGroup::new(item.label, vec![row.into_any_element()])
                });
                Sheet::new(pal).groups(groups).into_any_element()
            }
            Some(view) => empty_state(view.empty, pal),
            None => div().into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .gap(theme::block_gap())
            .child(header)
            .child(body)
            .when(self.plugin.is_sample, |el| {
                el.child(empty_state(
                    "A sample plugin. Inline draws it from Knock's description of itself; none of Knock's code runs here.",
                    pal,
                ))
            })
            .into_any_element()
    }
}
