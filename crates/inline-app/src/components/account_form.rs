//! The box an account is filled in with: press a service and its name,
//! site and logo fill themselves in, and the emails you already use are one click away.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Entity, Focusable, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};
use gpui_component::input::{IndentInline, Input, InputState, OutdentInline};
use inline_core::{MyAccount, Service, service_of, services_like};
use inline_ui::brands;

use crate::components::{Button, ButtonKind, float_panel, motion, plain_input, sunk};
use crate::theme::{self, Palette, TextStyled};

/// How many services stand beside each other.
const ACROSS: usize = 5;
/// The ones shown before anything is typed.
const FIRST: [&str; ACROSS] = ["claude", "openai", "googlegemini", "cursor", "github"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormEvent {
    /// A service was pressed, by its id.
    Pick(&'static str),
    /// An email you already use was pressed.
    Email(String),
    Save,
    Cancel,
    /// A press beside the box.
    Beside,
    Remove,
}

pub type FormHandler = Rc<dyn Fn(&FormEvent, &mut Window, &mut App)>;

/// What you type an account into.
#[derive(Clone)]
pub struct AccountFields {
    /// Another service, or its site.
    pub find: Entity<InputState>,
    pub email: Entity<InputState>,
    pub name: Entity<InputState>,
    /// Asked for only when Inline doesn't know the service.
    pub site: Entity<InputState>,
    pub note: Entity<InputState>,
    /// The name Inline filled in: it's only replaced while it still says this.
    pub auto_name: String,
    /// The name and site came from `find`, not from pressing a service.
    pub from_find: bool,
    pub error: Option<String>,
}

fn said(i: &Entity<InputState>, cx: &App) -> String {
    i.read(cx).value().trim().to_string()
}

impl AccountFields {
    /// The account with what's in its fields now.
    pub fn typed(&self, a: &MyAccount, cx: &App) -> MyAccount {
        let mut a = a.clone();
        a.name = self.name.read(cx).value().to_string();
        a.email = self.email.read(cx).value().to_string();
        a.note = self.note.read(cx).value().to_string();
        a.site = site_to_keep(&a.name, &said(&self.site, cx));
        a
    }

    pub fn service(&self, cx: &App) -> Option<&'static Service> {
        service_of(&said(&self.name, cx), &said(&self.site, cx))
    }

    /// What's typed in `find` may mean.
    pub fn found(&self, cx: &App) -> Vec<&'static Service> {
        services_like(&said(&self.find, cx), ACROSS)
    }

    /// Whether to ask for the site: a service Inline doesn't know, unless `find` says it.
    fn asks_site(&self, new: bool, cx: &App) -> bool {
        if self.service(cx).is_some() {
            return false;
        }
        let find = said(&self.find, cx);
        if find.is_empty() {
            return !new;
        }
        !find.contains('.') && self.found(cx).is_empty()
    }

    /// The fields that show, from top to bottom.
    fn order(&self, new: bool, cx: &App) -> Vec<Entity<InputState>> {
        let mut all = vec![self.find.clone()];
        if self.asks_site(new, cx) {
            all.push(self.site.clone());
        }
        all.extend([self.email.clone(), self.name.clone(), self.note.clone()]);
        all
    }

    /// Fills a name in, to be replaced again until you type one yourself.
    pub fn name_it(&mut self, name: String, window: &mut Window, cx: &mut App) {
        self.auto_name = name.clone();
        self.name.update(cx, |i, cx| i.set_value(name, window, cx));
    }

    /// Tab and Shift+Tab go round the fields.
    fn step(&self, new: bool, back: bool, window: &mut Window, cx: &mut App) {
        let all = self.order(new, cx);
        let at = all
            .iter()
            .position(|i| i.focus_handle(cx).is_focused(window));
        let to = match (at, back) {
            (None, _) => 0,
            (Some(i), false) => (i + 1) % all.len(),
            (Some(i), true) => (i + all.len() - 1) % all.len(),
        };
        if let Some(i) = all.get(to) {
            i.update(cx, |i, cx| i.focus(window, cx));
        }
    }
}

/// The site to write down: none when the name already says which service it is and the site is
/// only a service's own.
fn site_to_keep(name: &str, site: &str) -> String {
    let own = |s: &Service| {
        let bare = site.split_once("://").map_or(site, |(_, r)| r);
        bare.trim_end_matches('/').eq_ignore_ascii_case(s.site)
    };
    if service_of(name, "").is_some() && inline_core::SERVICES.iter().any(own) {
        String::new()
    } else {
        site.to_string()
    }
}

/// The services on the keys: what the typed words may mean, else the picked one with the usual.
fn on_keys(
    found: Vec<&'static Service>,
    picked: Option<&'static Service>,
) -> Vec<&'static Service> {
    if !found.is_empty() {
        return found;
    }
    let usual = || {
        FIRST
            .iter()
            .filter_map(|id| inline_core::SERVICES.iter().find(|s| s.id == *id))
    };
    let odd = picked.filter(|p| !FIRST.contains(&p.id));
    odd.into_iter().chain(usual()).take(ACROSS).collect()
}

/// The box, over a shade.
#[derive(IntoElement)]
pub struct AccountForm {
    palette: Palette,
    account: MyAccount,
    fields: AccountFields,
    /// Emails already in use, the one used most first.
    emails: Vec<String>,
    on: FormHandler,
}

impl AccountForm {
    pub fn new(
        palette: Palette,
        account: MyAccount,
        fields: AccountFields,
        emails: Vec<String>,
        on: FormHandler,
    ) -> Self {
        Self {
            palette,
            account,
            fields,
            emails,
            on,
        }
    }
}

fn label(text: &'static str, pal: Palette) -> impl IntoElement {
    div()
        .pb(theme::r(6.0))
        .text_token(theme::SMALL_MEDIUM)
        .text_color(pal.text)
        .child(text)
}

/// A field pressed into the box, with a ring while you type in it.
fn field(
    input: &Entity<InputState>,
    lines: bool,
    wrong: bool,
    pal: Palette,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let here = input.focus_handle(cx).is_focused(window);
    let look = div()
        .w_full()
        .px(theme::ctl_pad_x())
        .py(theme::r(10.0))
        .border(theme::hairline(window))
        .border_color(if wrong {
            pal.danger
        } else if here {
            pal.muted
        } else {
            pal.edge
        });
    let typed = Input::new(input)
        .appearance(false)
        .bordered(false)
        .focus_bordered(false)
        .p_0()
        .text_token(theme::BODY);
    sunk(look, pal, window)
        .child(if lines {
            typed
        } else {
            plain_input(input, theme::BODY)
        })
        .into_any_element()
}

impl RenderOnce for AccountForm {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let f = self.fields;
        let new = self.account.id.is_empty();
        let does = |e: FormEvent| {
            let on = self.on.clone();
            move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| on(&e, w, cx)
        };
        let picked = f.service(cx);
        let now = f.typed(&self.account, cx);
        let wrong = f.error.is_some();
        let asks_site = f.asks_site(new, cx);

        let mut keys = div().w_full().flex().gap(theme::s8());
        let shown = on_keys(f.found(cx), picked);
        for i in 0..ACROSS {
            let slot = div().flex_1().flex_basis(gpui::relative(0.0)).min_w_0();
            let Some(s) = shown.get(i).copied() else {
                // Fewer than a row: the others keep their size.
                keys = keys.child(slot);
                continue;
            };
            let id = SharedString::from(format!("account-service-{}", s.id));
            let (h, on_hover) = motion::hover(id.clone(), window, cx);
            let key = slot
                .id(id)
                .h(theme::r(70.0))
                .rounded(theme::r_row())
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(theme::r(7.0))
                .border(theme::hairline(window))
                .cursor_pointer()
                .on_hover(on_hover)
                .on_click(does(FormEvent::Pick(s.id)))
                .children(brands::logo(s.id).map(|path| {
                    svg()
                        .flex_none()
                        .size(theme::r(22.0))
                        .path(SharedString::from(path))
                        .text_color(pal.text)
                }))
                .child(
                    div()
                        .max_w_full()
                        .px(theme::s4())
                        .truncate()
                        .text_token(theme::SMALL_MEDIUM)
                        .text_color(pal.text)
                        .child(s.name),
                );
            keys = keys.child(if picked.is_some_and(|p| p.id == s.id) {
                sunk(key.border_color(pal.muted), pal, window)
            } else {
                key.bg(theme::mix(pal.raised_big(), pal.control_hi, h))
                    .border_color(pal.edge.opacity(0.0))
                    .shadow(pal.shadow_key(window))
            });
        }

        let mail_now = now.email.trim().to_string();
        let chips = div()
            .pt(theme::s8())
            .w_full()
            .flex()
            .flex_wrap()
            .gap(theme::r(7.0))
            .children(self.emails.iter().map(|m| {
                let id = SharedString::from(format!("account-email-{m}"));
                let (h, on_hover) = motion::hover(id.clone(), window, cx);
                let chip = div()
                    .id(id)
                    .max_w_full()
                    .px(theme::r(10.0))
                    .py(theme::r(4.0))
                    .rounded(theme::r_seg())
                    .border(theme::hairline(window))
                    .cursor_pointer()
                    .truncate()
                    .text_token(theme::SMALL_MEDIUM)
                    .on_hover(on_hover)
                    .on_click(does(FormEvent::Email(m.clone())))
                    .child(SharedString::from(m.clone()));
                if m.eq_ignore_ascii_case(&mail_now) {
                    chip.bg(pal.well)
                        .border_color(pal.line_strong)
                        .text_color(pal.muted)
                } else {
                    chip.bg(theme::mix(pal.raised_big(), pal.control_hi, h))
                        .border_color(pal.edge.opacity(0.0))
                        .shadow(pal.shadow_key(window))
                        .text_color(pal.text)
                }
            }));

        let half = || div().flex_1().flex_basis(gpui::relative(0.0)).min_w_0();
        let opens = now.opens().map(|u| {
            let h = inline_core::host(&u).to_string();
            SharedString::from(format!("Opens {h}"))
        });
        let foot = div()
            .pt(theme::s20())
            .w_full()
            .flex()
            .items_center()
            .gap(theme::s8())
            .when(!new, |el| {
                el.child(
                    Button::new("account-remove", "Remove", pal)
                        .kind(ButtonKind::Danger)
                        .flush(true)
                        .on_click(does(FormEvent::Remove)),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_token(theme::SMALL)
                    .text_color(pal.muted)
                    .children(opens),
            )
            .child(
                Button::new("account-cancel", "Cancel", pal)
                    .kind(ButtonKind::Quiet)
                    .on_click(does(FormEvent::Cancel)),
            )
            .child(
                div().flex_none().w(theme::r(130.0)).child(
                    Button::new("account-save", if new { "Add" } else { "Save" }, pal)
                        .kind(ButtonKind::Main)
                        .on_click(does(FormEvent::Save)),
                ),
            );

        let size = window.viewport_size();
        let room = theme::to_pixels(window, 32.0);
        let (ahead, back) = (f.clone(), f.clone());
        let panel = float_panel(pal, window)
            .id("account-form")
            .w(theme::r(560.0))
            .max_w(size.width - room)
            .max_h(size.height - room)
            .overflow_y_scroll()
            .occlude()
            .p(theme::s24())
            .flex()
            .flex_col()
            .capture_action(move |_: &IndentInline, w, cx| {
                cx.stop_propagation();
                ahead.step(new, false, w, cx);
            })
            .capture_action(move |_: &OutdentInline, w, cx| {
                cx.stop_propagation();
                back.step(new, true, w, cx);
            })
            .child(
                div()
                    .pb(theme::s16())
                    .text_token(theme::LEAD_STRONG)
                    .text_color(pal.text)
                    .child(if new {
                        "Add an account"
                    } else {
                        "Edit account"
                    }),
            )
            .child(keys)
            .child(
                div()
                    .pt(theme::s8())
                    .child(field(&f.find, false, false, pal, window, cx)),
            )
            .when(asks_site, |el| {
                el.child(
                    div()
                        .pt(theme::s16())
                        .child(label("Site", pal))
                        .child(field(&f.site, false, false, pal, window, cx)),
                )
            })
            .child(
                div()
                    .pt(theme::s16())
                    .w_full()
                    .flex()
                    .gap(theme::r(14.0))
                    .child(
                        half()
                            .child(label("Email or user name", pal))
                            .child(field(&f.email, false, false, pal, window, cx)),
                    )
                    .child(
                        half()
                            .child(label("Name", pal))
                            .child(field(&f.name, false, wrong, pal, window, cx)),
                    ),
            )
            .when(!self.emails.is_empty(), |el| el.child(chips))
            .child(
                div()
                    .pt(theme::s16())
                    .child(label("Notes", pal))
                    .child(field(&f.note, true, false, pal, window, cx)),
            )
            .when_some(f.error, |el, e| {
                el.child(
                    div()
                        .pt(theme::s12())
                        .text_token(theme::SMALL)
                        .text_color(pal.danger)
                        .child(SharedString::from(e)),
                )
            })
            .child(foot)
            .on_click(|_, _, cx| cx.stop_propagation());

        div()
            .id("account-shade")
            .absolute()
            .inset_0()
            .occlude()
            .bg(pal.shade())
            .flex()
            .items_center()
            .justify_center()
            .on_click(does(FormEvent::Beside))
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_s_own_site_isn_t_written_down_twice() {
        assert_eq!(site_to_keep("Claude 4", "claude.ai"), "");
        // Named something else, the site is what says it's at Claude.
        assert_eq!(site_to_keep("Audits", "claude.ai"), "claude.ai");
        // The name now says another service than the one that was pressed.
        assert_eq!(site_to_keep("Discord", "https://claude.ai/"), "");
        assert_eq!(
            site_to_keep("Claude 4", "claude.ai/project/7"),
            "claude.ai/project/7"
        );
        assert_eq!(site_to_keep("Bank", "mybank.com"), "mybank.com");
    }

    #[test]
    fn the_keys_show_what_s_typed_or_the_usual_ones() {
        let ids = |v: Vec<&Service>| v.iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(ids(on_keys(Vec::new(), None)), FIRST);
        let discord = service_of("Discord", "");
        assert_eq!(ids(on_keys(Vec::new(), discord))[0], "discord");
        assert_eq!(on_keys(Vec::new(), discord).len(), ACROSS);
        assert_eq!(ids(on_keys(Vec::new(), service_of("GitHub", ""))), FIRST);
        assert_eq!(ids(on_keys(services_like("disc", 5), None)), ["discord"]);
    }
}
