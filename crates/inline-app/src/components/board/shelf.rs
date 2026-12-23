//! The references at a board's side: a place's pictures or Saved, to drag onto the board or
//! put on all at once. It looks like To place, which stands in the same spot.

use std::collections::HashSet;
use std::path::PathBuf;

use gpui::{
    AnyElement, AppContext, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ObjectFit, ParentElement, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, prelude::FluentBuilder, svg,
};
use inline_core::{Shelf, Thing};

use super::{BoardEvent, BoardView, Drag};
use crate::assets;
use crate::components::{Button, ButtonKind, float_panel, icon_button, motion};
use crate::theme::{self, TextStyled};

/// Design px.
pub(super) const PANEL_PX: f32 = 272.0;
const PAD: f32 = 10.0;
const GAP: f32 = 8.0;
const COL: f32 = (PANEL_PX - 2.0 * PAD - GAP) / 2.0;
/// One with no picture: its name.
const NAME_H: f32 = 56.0;
/// How far past the edge of the list pictures are readied, so scrolling never shows a gap.
const AHEAD: f32 = 400.0;

#[derive(Default)]
pub(super) struct Shelves {
    pub open: bool,
    /// Every place with pictures, then Saved. None until it was read once.
    all: Option<Vec<Shelf>>,
    /// Which one shows: a place, or Saved (none). Not picked yet: the board's own place.
    at: Option<Option<String>>,
    /// The list of them shows instead of the pictures.
    choosing: bool,
    reading: bool,
    /// Something changed while it was being read.
    again: bool,
    putting: bool,
    scroll: ScrollHandle,
}

/// Where each tile stands in two columns: its column, its top and its height, and how tall
/// they all are together.
fn columns(heights: impl Iterator<Item = f32>) -> (Vec<(usize, f32, f32)>, f32) {
    let mut ends = [0.0f32; 2];
    let spots = heights
        .map(|h| {
            let col = usize::from(ends[1] < ends[0]);
            let top = ends[col];
            ends[col] = top + h + GAP;
            (col, top, h)
        })
        .collect();
    (spots, (ends[0].max(ends[1]) - GAP).max(0.0))
}

impl BoardView {
    /// Reads what can stand at the side again, in the background. What's shown stays until
    /// then.
    pub(super) fn read_shelves(&mut self, cx: &mut Context<Self>) {
        if self.shelves.reading {
            self.shelves.again = true;
            return;
        }
        self.shelves.reading = true;
        let vault = self.vault.clone();
        cx.spawn(async move |this, cx| {
            let all = cx.background_spawn(async move { vault.shelves() }).await;
            let _ = this.update(cx, |this, cx| {
                this.shelves.reading = false;
                this.shelves.all = Some(all);
                if std::mem::take(&mut this.shelves.again) {
                    this.read_shelves(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The board changed, or the vault did: what's at the side is read again if it's used.
    pub(super) fn shelves_stale(&mut self, cx: &mut Context<Self>) {
        let empty = self.board.as_ref().is_some_and(|b| b.nodes.is_empty());
        if self.shelves.open || empty && self.place.is_some() {
            self.read_shelves(cx);
        } else {
            self.shelves.all = None;
        }
    }

    pub(super) fn toggle_shelves(&mut self, cx: &mut Context<Self>) {
        self.shelves.open = !self.shelves.open;
        if self.shelves.open {
            self.tray_open = false;
            self.shelves.choosing = false;
            self.read_shelves(cx);
        }
        cx.notify();
    }

    /// The one that shows: what was picked, else the board's own place, else Saved, else the
    /// first with something in it.
    fn shelf(&self) -> Option<&Shelf> {
        let all = self.shelves.all.as_ref()?;
        let find = |about: &Option<String>| all.iter().find(|s| s.about == *about);
        if let Some(at) = &self.shelves.at
            && let Some(s) = find(at)
        {
            return Some(s);
        }
        let own = self.place.as_ref().and_then(|p| find(&Some(p.0.clone())));
        own.or_else(|| find(&None)).or_else(|| all.first())
    }

    /// Something at the side, by its id.
    pub(super) fn shelf_thing(&self, item: &str) -> Option<&Thing> {
        let all = self.shelves.all.as_ref()?;
        all.iter()
            .flat_map(|s| &s.things)
            .find(|t| t.id.eq_ignore_ascii_case(item))
    }

    /// The board's own references that aren't on it yet, when it has a place with some.
    pub(super) fn own_shelf_left(&self) -> usize {
        let Some((about, _)) = &self.place else {
            return 0;
        };
        let all = self.shelves.all.as_deref().unwrap_or_default();
        let on = self.on_board();
        all.iter()
            .filter(|s| s.about.as_ref() == Some(about))
            .flat_map(|s| &s.things)
            .filter(|t| !on.contains(&t.id.to_ascii_uppercase()))
            .count()
    }

    fn on_board(&self) -> HashSet<String> {
        let ids = self.board.as_ref().map(|b| b.item_ids());
        let ids = ids.unwrap_or_default();
        ids.into_iter().map(|i| i.to_ascii_uppercase()).collect()
    }

    /// Puts everything of the one that shows on the board, in rows under what's there, as one
    /// change. `own` takes the board's own place, whatever shows.
    pub(super) fn put_shelf(&mut self, own: bool, cx: &mut Context<Self>) {
        let shelf = if own {
            let about = self.place.as_ref().map(|p| p.0.clone());
            let all = self.shelves.all.as_ref();
            all.and_then(|a| a.iter().find(|s| s.about == about))
        } else {
            self.shelf()
        };
        let Some(ids) = shelf.map(|s| s.things.iter().map(|t| t.id.clone()).collect::<Vec<_>>())
        else {
            return;
        };
        if std::mem::replace(&mut self.shelves.putting, true) {
            return;
        }
        let (vault, slug) = (self.vault.clone(), self.slug.clone());
        cx.spawn(async move |this, cx| {
            let edits = cx
                .background_spawn(async move { vault.edits_for_picked(&ids, &slug) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.shelves.putting = false;
                match edits {
                    Ok(edits) => {
                        // The whole board comes into view once they're on it.
                        this.fit_next = true;
                        this.save(edits, true, cx);
                    }
                    Err(e) => cx.emit(BoardEvent::Say(e.to_string())),
                }
            });
        })
        .detach();
    }

    /// Pictures of the ones that show, and a little past them.
    pub(super) fn shelf_media(&self, window: &Window) -> Vec<PathBuf> {
        if !self.shelves.open || self.shelves.choosing {
            return Vec::new();
        }
        let Some(s) = self.shelf() else {
            return Vec::new();
        };
        let (spots, _) = self.shelf_spots(s);
        let (from, to) = self.shelf_seen(window);
        s.things
            .iter()
            .zip(&spots)
            .filter(|(_, (_, top, h))| top + h > from && *top < to)
            .filter_map(|(t, _)| t.path.clone().filter(|_| !t.note))
            .collect()
    }

    fn shelf_spots(&self, s: &Shelf) -> (Vec<(usize, f32, f32)>, f32) {
        columns(s.things.iter().map(|t| {
            let small = self.shelf_picture(t);
            small.map_or_else(
                || {
                    if t.path.is_some() && !t.note {
                        COL * 0.7
                    } else {
                        NAME_H
                    }
                },
                |p| (COL * crate::thumbs::shape(&p)).clamp(40.0, COL * 2.2),
            )
        }))
    }

    /// What part of the list is in sight, with some to spare, in design px.
    fn shelf_seen(&self, window: &Window) -> (f32, f32) {
        let unit = f32::from(window.rem_size()) / theme::BASE_REM_PX;
        let at = -f32::from(self.shelves.scroll.offset().y) / unit;
        let tall = f32::from(window.viewport_size().height) / unit;
        (at - AHEAD, at + tall + AHEAD)
    }

    fn shelf_picture(&self, t: &Thing) -> Option<PathBuf> {
        let c = self.copies.get(t.path.as_ref().filter(|_| !t.note)?)?;
        c.small.clone().or_else(|| c.mid.clone())
    }

    pub(super) fn shelf_panel(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.shelves.open {
            return None;
        }
        let pal = self.pal;
        let close = icon_button("board-shelf-close", assets::CLOSE, pal, window, cx).on_click(
            cx.listener(|this, _, _, cx| {
                this.shelves.open = false;
                cx.notify();
            }),
        );
        let shelf = self.shelf();
        let choosing = self.shelves.choosing;
        let name = match shelf {
            _ if choosing => "Take pictures from".to_string(),
            Some(s) => s.title.clone(),
            None => "References".to_string(),
        };
        let (h, on_hover) = motion::hover("board-shelf-from", window, cx);
        let from = div()
            .id("board-shelf-from")
            .min_w_0()
            .h(theme::ctl_height())
            .px(theme::s8())
            .flex()
            .items_center()
            .gap(theme::s4())
            .rounded(theme::r_ctl())
            .text_token(theme::BODY_MEDIUM)
            .text_color(pal.text)
            .child(div().min_w_0().truncate().child(name))
            .when(!choosing, |el| {
                el.cursor_pointer()
                    .on_hover(on_hover)
                    .bg(theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h))
                    .child(
                        svg()
                            .path(assets::CHEVRON_DOWN)
                            .size(theme::r(12.0))
                            .flex_shrink_0()
                            .text_color(pal.muted),
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shelves.choosing = true;
                        cx.notify();
                    }))
            });
        let head = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .child(from)
            .child(close);
        let (body, foot) = if choosing {
            (self.shelf_names(window, cx), None)
        } else {
            self.shelf_tiles(shelf, window, cx)
        };
        Some(
            float_panel(pal, window)
                .id("board-shelf")
                .occlude()
                .absolute()
                .right(theme::r(14.0))
                .top(theme::r(14.0))
                .bottom(theme::r(84.0))
                .w(theme::r(PANEL_PX))
                .p(theme::r(PAD))
                .flex()
                .flex_col()
                .gap(theme::r(PAD))
                .child(head)
                .child(body)
                .children(foot)
                .into_any_element(),
        )
    }

    /// Every place with pictures, and Saved.
    fn shelf_names(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let now = self.shelf().map(|s| s.about.clone());
        let all = self.shelves.all.as_deref().unwrap_or_default();
        let rows: Vec<AnyElement> = all
            .iter()
            .map(|s| {
                let id = SharedString::from(format!(
                    "board-shelf-{}",
                    s.about.as_deref().unwrap_or("saved")
                ));
                let on = now.as_ref() == Some(&s.about);
                let (h, on_hover) = motion::hover(id.clone(), window, cx);
                let about = s.about.clone();
                div()
                    .id(id)
                    .h(theme::menu_row_height())
                    .flex_shrink_0()
                    .px(theme::s8())
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(theme::s8())
                    .rounded(theme::r_ctl())
                    .cursor_pointer()
                    .on_hover(on_hover)
                    .bg(if on {
                        pal.surface_hi
                    } else {
                        theme::mix(pal.surface_hi.opacity(0.0), pal.surface_hi, h)
                    })
                    .text_token(theme::SMALL)
                    .text_color(if on { pal.text } else { pal.ink })
                    .child(div().min_w_0().truncate().child(s.title.clone()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(pal.muted)
                            .child(s.things.len().to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.shelves.at = Some(about.clone());
                        this.shelves.choosing = false;
                        this.shelves.scroll.set_offset(gpui::Point::default());
                        cx.notify();
                    }))
                    .into_any_element()
            })
            .collect();
        div()
            .id("board-shelf-names")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .children(rows)
            .into_any_element()
    }

    fn shelf_tiles(
        &self,
        shelf: Option<&Shelf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<AnyElement>) {
        let pal = self.pal;
        let says = |s: &'static str| {
            div()
                .flex_1()
                .px(theme::s8())
                .text_token(theme::SMALL)
                .text_color(pal.muted)
                .child(s)
                .into_any_element()
        };
        let Some(s) = shelf.filter(|s| !s.things.is_empty()) else {
            // Nothing is said while it's read the first time: that takes a blink.
            let read = self.shelves.all.is_some();
            let words = if read {
                "Pictures you add to a profile, and what you save, can be dragged on from here."
            } else {
                ""
            };
            return (says(words), None);
        };
        let on = self.on_board();
        let (spots, tall) = self.shelf_spots(s);
        let (from, to) = self.shelf_seen(window);
        let tiles: Vec<AnyElement> = s
            .things
            .iter()
            .zip(spots)
            .filter(|(_, (_, top, h))| top + h > from && *top < to)
            .map(|(t, (col, top, h))| {
                let there = on.contains(&t.id.to_ascii_uppercase());
                let item = t.id.clone();
                let id = SharedString::from(format!("board-shelf-item-{}", t.id));
                let (lit, on_hover) = motion::hover(id.clone(), window, cx);
                let picture = self.shelf_picture(t);
                let bare = picture.is_none();
                div()
                    .id(id)
                    .absolute()
                    .left(theme::r(col as f32 * (COL + GAP)))
                    .top(theme::r(top))
                    .w(theme::r(COL))
                    .h(theme::r(h))
                    .rounded(theme::r(8.0))
                    .overflow_hidden()
                    .cursor(gpui::CursorStyle::OpenHand)
                    .on_hover(on_hover)
                    .when(bare, |el| {
                        el.bg(pal.well)
                            .p(theme::s8())
                            .text_token(theme::SMALL)
                            .text_color(pal.muted)
                            .child(div().line_clamp(2).child(t.title.clone()))
                    })
                    .when_some(picture, |el, p| {
                        el.child(
                            crate::pictures::show(p)
                                .size_full()
                                .rounded(theme::r(8.0))
                                .object_fit(ObjectFit::Cover),
                        )
                    })
                    // One that's on the board already steps back, and can be put on again.
                    .when(there, |el| el.opacity(0.5 + 0.5 * lit))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.drag = Some(Drag::Tray {
                                item: item.clone(),
                                from: ev.position,
                                far: false,
                                shelf: true,
                            });
                            cx.notify();
                        }),
                    )
                    .into_any_element()
            })
            .collect();
        let list = div()
            .id("board-shelf-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.shelves.scroll)
            .child(div().relative().w_full().h(theme::r(tall)).children(tiles))
            .into_any_element();
        let left = s
            .things
            .iter()
            .filter(|t| !on.contains(&t.id.to_ascii_uppercase()))
            .count();
        // Everything you ever saved at once would bury the board.
        let foot = (left > 0 && s.about.is_some()).then(|| {
            let says = match left {
                1 => "Put it on the board".to_string(),
                n if n == s.things.len() => format!("Put all {n} on the board"),
                n => format!("Put the other {n} on the board"),
            };
            div()
                .flex_shrink_0()
                .flex()
                .justify_center()
                .child(
                    Button::new("board-shelf-all", says, pal)
                        .on_click(cx.listener(|this, _, _, cx| this.put_shelf(false, cx))),
                )
                .into_any_element()
        });
        (list, foot)
    }

    /// An empty board of a place with references offers to put them all on.
    pub(super) fn empty_words(&self, cx: &mut Context<Self>) -> AnyElement {
        let pal = self.pal;
        let n = self.own_shelf_left();
        div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(theme::s16())
            .text_token(theme::LEAD)
            .text_color(pal.muted)
            .child("Drop or paste pictures here. Double-click to write.")
            .when(n > 0, |el| {
                let says = match n {
                    1 => "Put its reference on".to_string(),
                    n => format!("Put all {n} references on"),
                };
                el.child(
                    Button::new("board-all-on", says, pal)
                        .kind(ButtonKind::Main)
                        .occlude()
                        .on_click(cx.listener(|this, _, _, cx| this.put_shelf(true, cx))),
                )
            })
            .into_any_element()
    }

    /// Things by id that have a picture, for what's dragged: on the board, waiting, or at
    /// the side.
    pub(super) fn known(&self, item: &str) -> Option<&Thing> {
        self.things
            .get(&item.to_ascii_uppercase())
            .or_else(|| self.shelf_thing(item))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn by_column(spots: &[(usize, f32, f32)]) -> HashMap<usize, Vec<f32>> {
        let mut out: HashMap<usize, Vec<f32>> = HashMap::new();
        for (c, top, _) in spots {
            out.entry(*c).or_default().push(*top);
        }
        out
    }

    #[test]
    fn pictures_fill_the_shorter_column_first() {
        let (spots, tall) = columns([100.0, 50.0, 60.0, 20.0].into_iter());
        assert_eq!(spots.iter().map(|s| s.0).collect::<Vec<_>>(), [0, 1, 1, 0]);
        let by = by_column(&spots);
        assert_eq!(by[&1], [0.0, 58.0]);
        assert_eq!(tall, 128.0);
        assert_eq!(columns(std::iter::empty()).1, 0.0);
    }
}
