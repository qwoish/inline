//! Accounts' keys: each account is a raised key with its logo,
//! your name for it and its email. Clicked, it's pressed in and opens where it is.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Entity, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, svg,
};
use gpui_component::input::{Input, InputState};
use inline_core::MyAccount;
use inline_ui::brands;

use crate::components::{Button, ButtonKind, Toggle, motion, plain_input};
use crate::theme::{self, Palette, TextStyled};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountEvent {
    /// Open it, or close it again.
    Press(String),
    CopyEmail(String),
    OpenSite(String),
    Edit(String),
    /// Whether agents hear about it.
    Agents(String, bool),
    Save,
    Cancel,
    Remove(String),
}

pub type AccountHandler = Rc<dyn Fn(&AccountEvent, &mut Window, &mut App)>;

/// What you type an account into.
#[derive(Clone)]
pub struct AccountFields {
    pub name: Entity<InputState>,
    pub email: Entity<InputState>,
    pub site: Entity<InputState>,
    pub note: Entity<InputState>,
    pub error: Option<String>,
    /// Not in the list yet.
    pub new: bool,
}

/// The least a key is wide, for how many fit beside each other: Copy, Open and Edit fit in one
/// row inside it.
const KEY_LEAST: f32 = 372.0;
const KEY_GAP: f32 = 14.0;

/// How many keys fit beside each other on a page this wide, in design px.
pub fn keys_across(page: f32) -> usize {
    ((page - 2.0 * theme::PAGE_EDGE_PX + KEY_GAP) / (KEY_LEAST + KEY_GAP))
        .floor()
        .clamp(1.0, 4.0) as usize
}

/// The logo of the service an account is at, or its first letter.
pub fn account_logo(name: &str, site: &str, size: f32, pal: Palette) -> AnyElement {
    let logo = inline_core::service_of(name, site).and_then(|s| brands::logo(s.id));
    match logo {
        Some(path) => svg()
            .flex_none()
            .size(theme::r(size))
            .path(SharedString::from(path))
            .text_color(pal.text)
            .into_any_element(),
        None => div()
            .flex_none()
            .size(theme::r(size))
            .flex()
            .items_center()
            .justify_center()
            .text_token(theme::LEAD_STRONG)
            .text_color(pal.muted)
            .child(SharedString::from(
                name.trim()
                    .chars()
                    .next()
                    .map(|c| c.to_uppercase().collect::<String>())
                    .unwrap_or_else(|| "?".into()),
            ))
            .into_any_element(),
    }
}

/// The site by its address, or by its name when the address is a long one.
fn open_says(a: &MyAccount, url: &str) -> String {
    let host = inline_core::host(url);
    let name = a.service().map(|s| s.name).filter(|_| host.len() > 12);
    name.unwrap_or(host).to_string()
}

/// One account.
#[derive(IntoElement)]
pub struct AccountKey {
    palette: Palette,
    account: MyAccount,
    open: bool,
    fields: Option<AccountFields>,
    on: Option<AccountHandler>,
}

impl AccountKey {
    pub fn new(palette: Palette, account: MyAccount) -> Self {
        Self {
            palette,
            account,
            open: false,
            fields: None,
            on: None,
        }
    }
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }
    /// Being typed into.
    pub fn fields(mut self, fields: Option<AccountFields>) -> Self {
        self.fields = fields;
        self
    }
    pub fn on_event(mut self, f: AccountHandler) -> Self {
        self.on = Some(f);
        self
    }
}

const LOGO: f32 = 26.0;
const LOGO_GAP: f32 = 16.0;

fn field(
    label: &'static str,
    input: &Entity<InputState>,
    lines: bool,
    wrong: bool,
    pal: Palette,
    window: &Window,
) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(theme::s4())
        .child(
            div()
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .child(label),
        )
        .child(
            div()
                .w_full()
                .px(theme::ctl_pad_x())
                .py(theme::input_pad_y())
                .rounded(theme::r_ctl())
                .bg(pal.shell)
                .border(theme::hairline(window))
                .border_color(if wrong { pal.danger } else { pal.line_strong })
                .when(!lines, |el| el.child(plain_input(input, theme::BODY)))
                .when(lines, |el| {
                    el.child(
                        Input::new(input)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .p_0()
                            .text_token(theme::BODY),
                    )
                }),
        )
        .into_any_element()
}

impl RenderOnce for AccountKey {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let a = self.account;
        let key: SharedString = format!("account-{}", a.id).into();
        let on = self.on;
        let does = |e: AccountEvent| {
            let on = on.clone();
            move |_: &gpui::ClickEvent, w: &mut Window, cx: &mut App| {
                if let Some(on) = &on {
                    on(&e, w, cx);
                }
            }
        };
        let id = |part: &str| SharedString::from(format!("account-{part}-{}", a.id));

        let typed = self.fields.as_ref().map(|f| {
            (
                f.name.read(cx).value().to_string(),
                f.site.read(cx).value().to_string(),
            )
        });
        let (name, site) = typed.unwrap_or_else(|| (a.name.clone(), a.site.clone()));
        let pressed = self.open || self.fields.is_some();
        let (h, on_hover) = motion::hover(key.clone(), window, cx);
        let logo = div()
            .flex_none()
            .child(account_logo(&name, &site, LOGO, pal));

        let base = div()
            .id(key)
            .w_full()
            .rounded(theme::r(13.0))
            .py(theme::r(15.0))
            .px(theme::r(16.0))
            .flex()
            .flex_col()
            // Both looks have an edge, so pressing it in moves nothing.
            .border(theme::hairline(window))
            .when(pressed, |el| el.bg(pal.well).border_color(pal.line_strong))
            .when(!pressed, |el| {
                el.bg(theme::mix(pal.raised_big(), pal.control, h))
                    .border_color(pal.edge.opacity(0.0))
                    .shadow(pal.shadow_raised(window))
                    .cursor_pointer()
                    .on_hover(on_hover)
                    .on_click(does(AccountEvent::Press(a.id.clone())))
            });

        if let Some(f) = self.fields {
            let wrong = f.error.is_some();
            let buttons = div()
                .pt(theme::s4())
                .w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme::s8())
                .child(
                    Button::new(id("save"), if f.new { "Add" } else { "Save" }, pal)
                        .kind(ButtonKind::Main)
                        .on_click(does(AccountEvent::Save)),
                )
                .child(
                    Button::new(id("cancel"), "Cancel", pal)
                        .kind(ButtonKind::Quiet)
                        .on_click(does(AccountEvent::Cancel)),
                )
                .when(!f.new, |el| {
                    el.child(div().flex_1()).child(
                        Button::new(id("remove"), "Remove", pal)
                            .kind(ButtonKind::Quiet)
                            .on_click(does(AccountEvent::Remove(a.id.clone()))),
                    )
                });
            return base.child(
                div()
                    .w_full()
                    .flex()
                    .items_start()
                    .gap(theme::r(LOGO_GAP))
                    // Beside the name's field, under its label.
                    .child(logo.mt(theme::r(30.0)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(theme::s12())
                            .child(field("Name", &f.name, false, wrong, pal, window))
                            .child(field(
                                "Email or user name",
                                &f.email,
                                false,
                                false,
                                pal,
                                window,
                            ))
                            .child(field("Notes", &f.note, true, false, pal, window))
                            .child(field("Site", &f.site, false, false, pal, window))
                            .when_some(f.error, |el, e| {
                                el.child(
                                    div()
                                        .text_token(theme::SMALL)
                                        .text_color(pal.danger)
                                        .child(SharedString::from(e)),
                                )
                            })
                            .child(buttons),
                    ),
            );
        }

        let head = div()
            .w_full()
            .flex()
            .items_center()
            .gap(theme::r(LOGO_GAP))
            .child(logo)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_token(theme::LEAD_STRONG)
                            .text_color(pal.text)
                            .child(SharedString::from(a.name.clone())),
                    )
                    .when(!a.email.is_empty(), |el| {
                        el.child(
                            div()
                                .truncate()
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .child(SharedString::from(a.email.clone())),
                        )
                    }),
            );
        if !self.open {
            return base.child(head);
        }
        let opens = a.opens().map(|u| open_says(&a, &u));
        let buttons = div()
            .pt(theme::s16())
            .flex()
            .flex_wrap()
            .items_center()
            .gap(theme::s8())
            .when(!a.email.is_empty(), |el| {
                let what = if a.email.contains('@') {
                    "Copy email"
                } else {
                    "Copy user name"
                };
                el.child(
                    Button::new(id("copy"), what, pal)
                        .on_click(does(AccountEvent::CopyEmail(a.id.clone()))),
                )
            })
            .when_some(opens, |el, site| {
                el.child(
                    Button::new(id("site"), format!("Open {site}"), pal)
                        .on_click(does(AccountEvent::OpenSite(a.id.clone()))),
                )
            })
            .child(
                Button::new(id("edit"), "Edit", pal)
                    .kind(ButtonKind::Quiet)
                    .on_click(does(AccountEvent::Edit(a.id.clone()))),
            );
        base.child(
            // The name is what closes it again; the words under it can be read in peace.
            div()
                .id(id("head"))
                .w_full()
                .cursor_pointer()
                .on_click(does(AccountEvent::Press(a.id.clone())))
                .child(head),
        )
        .child(
            div()
                .pl(theme::r(LOGO + LOGO_GAP))
                .w_full()
                .flex()
                .flex_col()
                .when(!a.note.is_empty(), |el| {
                    el.child(
                        div()
                            .pt(theme::s12())
                            .text_token(theme::BODY)
                            .text_color(pal.ink)
                            .children(
                                a.note
                                    .split('\n')
                                    .map(|l| div().child(SharedString::from(l.to_string()))),
                            ),
                    )
                })
                .child(buttons)
                .child(
                    div()
                        .id(id("agents-line"))
                        .pt(theme::s12())
                        .flex()
                        .items_center()
                        .gap(theme::r(10.0))
                        .cursor_pointer()
                        .on_click(does(AccountEvent::Agents(a.id.clone(), !a.agents)))
                        .child(Toggle::new(id("agents"), a.agents, pal))
                        .child(
                            div()
                                .text_token(theme::SMALL)
                                .text_color(pal.muted)
                                .child("Agents can see this account"),
                        ),
                ),
        )
    }
}

/// Every account as keys, in columns that fill from left to right.
pub fn account_columns(keys: Vec<AnyElement>, across: usize) -> AnyElement {
    let mut columns: Vec<Vec<AnyElement>> = (0..across.max(1)).map(|_| Vec::new()).collect();
    for (i, k) in keys.into_iter().enumerate() {
        columns[i % across.max(1)].push(k);
    }
    div()
        .w_full()
        .flex()
        .items_start()
        .gap(theme::r(KEY_GAP))
        .children(columns.into_iter().map(|c| {
            div()
                .flex_1()
                .flex_basis(gpui::relative(0.0))
                .min_w_0()
                .flex()
                .flex_col()
                .gap(theme::r(KEY_GAP))
                .children(c)
        }))
        .into_any_element()
}

/// The accounts on one email address: its name, then a small key for each. The one that's
/// open is under them.
#[derive(IntoElement)]
pub struct MailRow {
    palette: Palette,
    mail: SharedString,
    accounts: Vec<MyAccount>,
    opened: Option<(String, AnyElement)>,
    on: Option<AccountHandler>,
}

impl MailRow {
    pub fn new(palette: Palette, mail: impl Into<SharedString>, accounts: Vec<MyAccount>) -> Self {
        Self {
            palette,
            mail: mail.into(),
            accounts,
            opened: None,
            on: None,
        }
    }
    pub fn opened(mut self, opened: Option<(String, AnyElement)>) -> Self {
        self.opened = opened;
        self
    }
    pub fn on_event(mut self, f: AccountHandler) -> Self {
        self.on = Some(f);
        self
    }
}

impl RenderOnce for MailRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let pal = self.palette;
        let mut keys = div().w_full().flex().flex_wrap().gap(theme::r(10.0));
        for a in self.accounts {
            let id = SharedString::from(format!("account-mini-{}", a.id));
            let on = self.on.clone();
            let open = self.opened.as_ref().is_some_and(|(o, _)| *o == a.id);
            let (h, on_hover) = motion::hover(id.clone(), window, cx);
            let account = a.id.clone();
            keys = keys.child(
                div()
                    .id(id)
                    .h(theme::r(42.0))
                    .px(theme::r(16.0))
                    .rounded(theme::r(11.0))
                    .flex()
                    .items_center()
                    .gap(theme::r(11.0))
                    .cursor_pointer()
                    .border(theme::hairline(window))
                    .when(open, |el| el.bg(pal.well).border_color(pal.line_strong))
                    .when(!open, |el| {
                        el.bg(theme::mix(pal.raised_big(), pal.control, h))
                            .border_color(pal.edge.opacity(0.0))
                            .shadow(pal.shadow_raised(window))
                    })
                    .on_hover(on_hover)
                    .on_click(move |_, w, cx| {
                        if let Some(on) = &on {
                            on(&AccountEvent::Press(account.clone()), w, cx);
                        }
                    })
                    .child(account_logo(&a.name, &a.site, 19.0, pal))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_token(theme::BODY_MEDIUM)
                            .text_color(pal.text)
                            .child(SharedString::from(a.name)),
                    ),
            );
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(theme::s12())
            .child(
                div()
                    .text_token(theme::BODY_STRONG)
                    .text_color(pal.text)
                    .child(self.mail),
            )
            .child(keys)
            .when_some(self.opened, |el, (_, k)| {
                el.child(div().w_full().max_w(theme::r(460.0)).child(k))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_many_keys_as_fit() {
        assert_eq!(keys_across(1222.0), 3);
        // A narrow page has fewer, wide enough for their buttons.
        assert_eq!(keys_across(1000.0), 2);
        assert_eq!(keys_across(800.0), 1);
        assert_eq!(keys_across(300.0), 1);
        assert_eq!(keys_across(4000.0), 4);
    }

    #[test]
    fn every_service_has_a_logo() {
        for s in inline_core::SERVICES {
            assert!(brands::logo(s.id).is_some(), "{} has no logo", s.id);
        }
        assert_eq!(brands::ALL.len(), inline_core::SERVICES.len());
    }
}
