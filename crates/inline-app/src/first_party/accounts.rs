//! Accounts: which account you have where, with which email, and your notes on it
//!. Everything it knows is in inline-core's `my_accounts.rs`.

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, IntoElement, ParentElement, SharedString,
    Styled, Window, div,
};
use gpui_component::input::{InputEvent, InputState};
use inline_core::{MyAccount, Vault, next_account_name, service_of};
use inline_ui::plugin::{Plugin, PluginContext, PluginInfo, Top, listener};

use super::clipboard_view::VaultGeneration;
use super::{allowed, say};
use crate::components::account_form::{AccountFields, AccountForm, FormEvent, FormHandler};
use crate::components::account_keys::{
    AccountEvent, AccountHandler, AccountKey, MailRow, account_columns, keys_across,
};
use crate::components::{Button, ButtonKind, Segmented, empty_state};
use crate::theme;

pub const ID: &str = "accounts";

pub struct AccountsPlugin {
    vault: Option<Vault>,
    accounts: Vec<MyAccount>,
    /// Why they couldn't be read.
    trouble: Option<String>,
    read_at: Option<u64>,
    by_email: bool,
    open: Option<String>,
    /// The account being typed, and its fields.
    editing: Option<(MyAccount, AccountFields)>,
}

impl Plugin for AccountsPlugin {
    fn info() -> PluginInfo {
        PluginInfo {
            id: ID,
            name: "Accounts",
            about: "Which account you have where, with which email, and your notes on it.",
        }
    }

    fn new(ctx: PluginContext, _cx: &mut Context<Self>) -> Self {
        Self {
            vault: Vault::open(&ctx.vault).ok().map(|v| v.with_agent("app")),
            accounts: Vec::new(),
            trouble: None,
            read_at: None,
            by_email: false,
            open: None,
            editing: None,
        }
    }

    fn wide() -> bool {
        true
    }

    fn top(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Top {
        self.read_again(cx);
        let pal = theme::palette(cx);
        let mut top = Top::default();
        if self.accounts.len() > 1 {
            top.beside = Some(
                Segmented::new(
                    "accounts-by",
                    vec!["By service".into(), "By email".into()],
                    usize::from(self.by_email),
                    pal,
                )
                .on_select(listener(cx, |this, i: &usize, _, cx| {
                    this.by_email = *i == 1;
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        top.end = Some(
            Button::new("accounts-add", "Add", pal)
                .kind(ButtonKind::Main)
                .on_click(listener(cx, |this, _, w, cx| {
                    this.edit(MyAccount::default(), w, cx)
                }))
                .into_any_element(),
        );
        top
    }

    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.read_again(cx);
        let pal = theme::palette(cx);
        if let Some(t) = &self.trouble {
            return empty_state(t.clone(), pal);
        }
        if self.accounts.is_empty() {
            return empty_state(
                "Add the accounts you have: Claude 1, Claude 2, Discord. Each shows its logo and its email, and keeps your notes. Passwords don't belong here.",
                pal,
            );
        }
        let on: AccountHandler = Rc::new(listener(cx, |this, e: &AccountEvent, w, cx| {
            this.does(e, w, cx)
        }));
        let key = |a: &MyAccount| {
            AccountKey::new(pal, a.clone())
                .open(self.open.as_deref() == Some(a.id.as_str()))
                .on_event(on.clone())
                .into_any_element()
        };
        if !self.by_email {
            let keys = self.accounts.iter().map(key).collect();
            return account_columns(keys, keys_across(theme::layout_width(window)));
        }
        let mut page = div().w_full().flex().flex_col().gap(theme::s32());
        for (mail, accounts) in by_email(&self.accounts) {
            let opened = accounts
                .iter()
                .find(|a| self.open.as_deref() == Some(a.id.as_str()))
                .map(|a| (a.id.clone(), key(a)));
            page = page.child(
                MailRow::new(pal, mail, accounts)
                    .opened(opened)
                    .on_event(on.clone()),
            );
        }
        page.into_any_element()
    }

    fn over(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (a, f) = self.editing.as_ref()?;
        let on: FormHandler = Rc::new(listener(cx, |this, e: &FormEvent, w, cx| {
            this.fill_in(e, w, cx)
        }));
        let form = AccountForm::new(
            theme::palette(cx),
            a.clone(),
            f.clone(),
            emails(&self.accounts),
            on,
        );
        Some(form.into_any_element())
    }

    fn close_over(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        cx.notify();
    }

    fn unsaved(&self, cx: &App) -> Option<String> {
        let (a, f) = self.editing.as_ref()?;
        (f.typed(a, cx) != *a).then(|| {
            if a.id.is_empty() {
                "There's an account you haven't added yet.".into()
            } else {
                format!("Your changes to {} aren't saved.", a.name)
            }
        })
    }
}

/// The addresses with their accounts, the one with the most first.
fn by_email(all: &[MyAccount]) -> Vec<(String, Vec<MyAccount>)> {
    let mut out: Vec<(String, Vec<MyAccount>)> = Vec::new();
    for a in all {
        let mail = a.email.trim();
        match out.iter_mut().find(|(m, _)| m.eq_ignore_ascii_case(mail)) {
            Some((_, v)) => v.push(a.clone()),
            None => out.push((mail.to_string(), vec![a.clone()])),
        }
    }
    out.sort_by_key(|(m, v)| (m.is_empty(), std::cmp::Reverse(v.len()), m.to_lowercase()));
    for (m, _) in &mut out {
        if m.is_empty() {
            *m = "No email".into();
        }
    }
    out
}

/// The emails in use, the one used most first.
fn emails(all: &[MyAccount]) -> Vec<String> {
    by_email(all)
        .into_iter()
        .filter(|(m, v)| v.iter().any(|a| a.email.trim() == m))
        .map(|(m, _)| m)
        .take(6)
        .collect()
}

impl AccountsPlugin {
    /// Reads them again when the vault changed on disk.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        let generation = cx
            .try_global::<VaultGeneration>()
            .copied()
            .unwrap_or_default()
            .0;
        if self.read_at != Some(generation) {
            self.read_at = Some(generation);
            self.read();
        }
    }

    fn read(&mut self) {
        let Some(vault) = &self.vault else {
            self.trouble = Some("Inline couldn't open its folder.".into());
            return;
        };
        match vault.my_accounts() {
            Ok(all) => {
                self.accounts = all;
                self.trouble = None;
            }
            Err(e) => self.trouble = Some(e.to_string()),
        }
    }

    fn does(&mut self, e: &AccountEvent, window: &mut Window, cx: &mut Context<Self>) {
        let of = |id: &str| self.accounts.iter().find(|a| a.id == id).cloned();
        match e {
            AccountEvent::Press(id) => {
                self.open = (self.open.as_deref() != Some(id)).then(|| id.clone());
            }
            AccountEvent::CopyEmail(id) => {
                if let Some(a) = of(id) {
                    if allowed(cx).clipboard {
                        cx.write_to_clipboard(ClipboardItem::new_string(a.email.clone()));
                    }
                    say(format!("Copied {}.", a.email), None, cx);
                }
            }
            AccountEvent::OpenSite(id) => {
                if let Some(url) = of(id).and_then(|a| a.opens())
                    && allowed(cx).file_picker
                    && let Err(e) = crate::platform::open_url(&url)
                {
                    say(e, None, cx);
                }
            }
            AccountEvent::Edit(id) => {
                if let Some(a) = of(id) {
                    self.edit(a, window, cx);
                }
            }
            AccountEvent::Agents(id, on) => {
                if let (Some(v), Some(mut a)) = (self.vault.clone(), of(id)) {
                    a.agents = *on;
                    if let Err(e) = v.save_my_account(a) {
                        say(e.to_string(), None, cx);
                    }
                    self.read();
                }
            }
        }
        cx.notify();
    }

    /// What was done in the box.
    fn fill_in(&mut self, e: &FormEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((a, f)) = &mut self.editing else {
            return;
        };
        match e {
            FormEvent::Pick(id) => {
                let Some(s) = inline_core::SERVICES.iter().find(|s| s.id == *id) else {
                    return;
                };
                let now = f.name.read(cx).value().trim().to_string();
                let elsewhere = service_of(&now, "").is_some_and(|o| o.id != s.id);
                if now.is_empty() || now == f.auto_name || elsewhere {
                    let others: Vec<MyAccount> = self
                        .accounts
                        .iter()
                        .filter(|o| o.id != a.id)
                        .cloned()
                        .collect();
                    f.name_it(next_account_name(s.name, &others), window, cx);
                }
                f.from_find = false;
                f.site.update(cx, |i, cx| i.set_value(s.site, window, cx));
                f.find.update(cx, |i, cx| i.set_value("", window, cx));
                f.email.update(cx, |i, cx| i.focus(window, cx));
            }
            FormEvent::Email(m) => {
                f.email.update(cx, |i, cx| i.set_value(m, window, cx));
                f.note.update(cx, |i, cx| i.focus(window, cx));
            }
            FormEvent::Save => self.save(cx),
            FormEvent::Cancel => self.editing = None,
            FormEvent::Beside => {
                // A press beside it doesn't throw away what you typed.
                if f.typed(a, cx) == *a {
                    self.editing = None;
                }
            }
            FormEvent::Remove => {
                let a = a.clone();
                self.remove(&a, cx);
            }
        }
        cx.notify();
    }

    /// The name and site follow what's typed as another service.
    fn found(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((_, f)) = &mut self.editing else {
            return;
        };
        let text = f.find.read(cx).value().trim().to_string();
        let known = !f.found(cx).is_empty();
        let (name, site) = if text.contains('.') {
            let host = inline_core::host(&text);
            let called = service_of("", &text)
                .map(|s| s.name.to_string())
                .unwrap_or_else(|| {
                    let word = host.split('.').next().unwrap_or_default();
                    let mut c = word.chars();
                    c.next()
                        .map(|l| l.to_uppercase().chain(c).collect())
                        .unwrap_or_default()
                });
            (called, text)
        } else if !text.is_empty() && !known {
            (text, String::new())
        } else if f.from_find {
            (String::new(), String::new())
        } else {
            return;
        };
        f.from_find = !name.is_empty();
        let now = f.name.read(cx).value().trim().to_string();
        if now.is_empty() || now == f.auto_name {
            let name = if name.is_empty() {
                name
            } else {
                next_account_name(&name, &self.accounts)
            };
            f.name_it(name, window, cx);
        }
        f.site.update(cx, |i, cx| i.set_value(site, window, cx));
        cx.notify();
    }

    fn remove(&mut self, a: &MyAccount, cx: &mut Context<Self>) {
        let Some(v) = self.vault.clone() else {
            return;
        };
        match v.remove_my_account(&a.id) {
            Ok(op) => {
                self.editing = None;
                self.open = None;
                say(format!("Removed {}.", a.name), Some(op), cx);
                self.read();
            }
            Err(e) => say(e.to_string(), None, cx),
        }
    }

    fn edit(&mut self, a: MyAccount, window: &mut Window, cx: &mut Context<Self>) {
        let new = a.id.is_empty();
        let find = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(SharedString::from("Another service, or its site"))
        });
        cx.subscribe_in(&find, window, |this, _, ev, window, cx| match ev {
            InputEvent::Change => this.found(window, cx),
            InputEvent::PressEnter { .. } => {
                let Some((_, f)) = &this.editing else {
                    return;
                };
                match f.found(cx).first() {
                    Some(s) => this.fill_in(&FormEvent::Pick(s.id), window, cx),
                    None => {
                        let email = f.email.clone();
                        email.update(cx, |i, cx| i.focus(window, cx));
                    }
                }
            }
            InputEvent::Focus | InputEvent::Blur => cx.notify(),
        })
        .detach();
        let mut input = |value: &str, hint: &'static str, lines: bool| {
            let value = value.to_string();
            let made = cx.new(|cx| {
                let mut i = InputState::new(window, cx).placeholder(SharedString::from(hint));
                if lines {
                    i = i.multi_line(true).auto_grow(2, 6);
                }
                i.default_value(value)
            });
            cx.subscribe_in(&made, window, move |this, _, ev, _, cx| match ev {
                InputEvent::PressEnter { secondary } if *secondary || !lines => this.save(cx),
                // The keys and what it opens follow what's typed, and the ring the field.
                _ => cx.notify(),
            })
            .detach();
            made
        };
        let fields = AccountFields {
            email: input(&a.email, "", false),
            name: input(&a.name, "", false),
            site: input(&a.site, "example.com", false),
            note: input(&a.note, "What this one is for", true),
            find,
            auto_name: String::new(),
            from_find: false,
            error: None,
        };
        let first = if new { &fields.find } else { &fields.email };
        first.update(cx, |i, cx| i.focus(window, cx));
        self.editing = Some((a, fields));
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let (Some(vault), Some((a, f))) = (self.vault.clone(), &self.editing) else {
            return;
        };
        let mut a = f.typed(a, cx);
        // What agents may see can have been changed since the fields were opened.
        if let Some(now) = self.accounts.iter().find(|o| o.id == a.id) {
            a.agents = now.agents;
        }
        match vault.save_my_account(a) {
            Ok(saved) => {
                self.editing = None;
                self.open = Some(saved.id);
                self.read();
            }
            Err(e) => {
                if let Some((_, f)) = &mut self.editing {
                    f.error = Some(e.to_string());
                }
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_you_use_most_comes_first() {
        let a = |name: &str, email: &str| {
            let mut a = MyAccount::default();
            a.name = name.into();
            a.email = email.into();
            a
        };
        let all = [
            a("Bank", ""),
            a("Discord", "zoe@example.com"),
            a("Claude", "mara@example.com"),
            a("X", "Mara@example.com"),
        ];
        let got: Vec<(String, usize)> = by_email(&all)
            .into_iter()
            .map(|(m, v)| (m, v.len()))
            .collect();
        assert_eq!(emails(&all), ["mara@example.com", "zoe@example.com"]);
        assert_eq!(
            got,
            [
                ("mara@example.com".to_string(), 2),
                ("zoe@example.com".to_string(), 1),
                ("No email".to_string(), 1)
            ]
        );
    }
}
