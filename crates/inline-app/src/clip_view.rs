//! A reference's clip, playing over and over without sound while its picture is open. Its
//! reader and pictures go when it's closed.

use std::cell::Cell;
use std::collections::VecDeque;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    Context, IntoElement, ParentElement, Render, RenderImage, Styled, Window, canvas, div,
    prelude::FluentBuilder,
};
use inline_record::{Picture, Player};

use crate::player::drawable;

const MOVING: Duration = Duration::from_millis(8);
const STILL: Duration = Duration::from_millis(120);
/// Not drawn for this long, it's out of sight and waits.
const GONE: Duration = Duration::from_millis(1500);

pub struct ClipView {
    player: Player,
    from: Option<Arc<Picture>>,
    image: Option<Arc<RenderImage>>,
    /// Pictures the window may still be drawing.
    old: VecDeque<Arc<RenderImage>>,
    /// The room it has, in the screen's pixels.
    room: Rc<Cell<(u32, u32)>>,
    fitted: (u32, u32),
    seen: Instant,
}

impl ClipView {
    pub fn new(path: &Path, cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| {
            for image in this.old.drain(..).chain(this.image.take()) {
                cx.drop_image(image, None);
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(next) = this.update(cx, |this, cx| this.tick(cx)) else {
                    return;
                };
                cx.background_executor().timer(next).await;
            }
        })
        .detach();
        Self {
            player: Player::open(path, true),
            from: None,
            image: None,
            old: VecDeque::new(),
            room: Rc::default(),
            fitted: (0, 0),
            seen: Instant::now(),
        }
    }

    /// Shows the newest picture, starts over at the end, and says when to look again.
    fn tick(&mut self, cx: &mut Context<Self>) -> Duration {
        let now = self.player.now();
        if self.seen.elapsed() > GONE {
            if now.playing {
                self.player.play(false);
            }
            return STILL;
        }
        if now.trouble.is_some() {
            return STILL;
        }
        if now.ready && !now.playing {
            if now.length > 0.0 && now.at >= now.length - 0.1 {
                self.player.seek(0.0);
            }
            self.player.play(true);
        }
        if let Some(new) = self.player.picture()
            && self.from.as_ref().is_none_or(|p| !Arc::ptr_eq(p, &new))
        {
            if let Some(image) = drawable(&new)
                && let Some(was) = self.image.replace(image)
            {
                self.old.push_back(was);
            }
            self.from = Some(new);
            while self.old.len() > 2 {
                if let Some(image) = self.old.pop_front() {
                    cx.drop_image(image, None);
                }
            }
            cx.notify();
        }
        MOVING
    }
}

impl Render for ClipView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.seen = Instant::now();
        let fit = self.room.get();
        if fit != self.fitted && fit.0 > 0 {
            self.fitted = fit;
            self.player.fit(fit.0, fit.1);
        }
        if fit.0 == 0 {
            window.request_animation_frame();
        }
        let room = self.room.clone();
        div()
            .relative()
            .size_full()
            .child(
                canvas(
                    move |b, window, _| {
                        let real = |v: gpui::Pixels| (f32::from(v) * window.scale_factor()) as u32;
                        room.set((real(b.size.width), real(b.size.height)));
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .when_some(self.image.clone(), |el, image| {
                el.child(crate::pictures::whole(crate::pictures::decoded(image)))
            })
    }
}
