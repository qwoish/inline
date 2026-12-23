//! Using the app from a test run (`--offscreen-keys`): keys, words and clicks go straight to
//! Inline's own off-screen window. Nothing is sent to the desktop, the real pointer doesn't
//! move, and it only works in a window opened with `--offscreen`.

use std::time::Duration;

use gpui::{Context, Keystroke, Modifiers, MouseButton, Window};

use super::MainWindow;
use crate::platform::{self, Mouse};

/// One step: `ctrl-k`, `type:Night~market` (`~` is a space), `click:120,300`,
/// `right:120,300`, `middle:120,300`, `move:120,300`, `down:120,300` (pressed and held), `drag:120,300,400,320` (press, move in
/// steps, let go), `wheel:600,400,-2` (two notches toward you) or `wait:500`. Places are in the
/// window's own px.
#[derive(Debug, Clone, PartialEq)]
enum Step {
    Key(String),
    Type(String),
    Press(Option<MouseButton>, f32, f32),
    /// The left button pressed and held there, to see what a held press looks like.
    Down(f32, f32),
    /// From, to, how long it takes in ms, and how long the press is held before moving.
    Drag(f32, f32, f32, f32, u64, u64),
    Wheel(f32, f32, i32),
    Wait(u64),
    /// What pasting this text would do, without the clipboard.
    Paste(String),
    /// Files dropped at a point.
    Drop(f32, f32, Vec<String>),
    /// A click, and how long until every picture on the page it opens is there. Written to
    /// the file `INLINE_DRIVE_LOG` names, with what's decoded.
    Timed(f32, f32),
    /// The same for opening an address: `go:profile:ui:references`.
    Go(String),
    /// A word in that file, for the test to measure at.
    Mark(String),
    /// Shift held (true) or let go, as the window sees it.
    Shift(bool),
}

fn parse(word: &str) -> Option<Step> {
    let Some((what, rest)) = word.split_once(':') else {
        // Never the clipboard: it's yours.
        let clipboard = matches!(
            word,
            "ctrl-c" | "ctrl-x" | "ctrl-v" | "ctrl-insert" | "shift-insert" | "shift-delete"
        );
        return (!clipboard).then(|| Step::Key(word.to_string()));
    };
    let at = || {
        let (x, y) = rest.split_once(',')?;
        Some((x.parse::<f32>().ok()?, y.parse::<f32>().ok()?))
    };
    match what {
        "type" => Some(Step::Type(rest.replace('~', " "))),
        "paste" => Some(Step::Paste(rest.replace('~', " "))),
        "hold" if rest == "shift" => Some(Step::Shift(true)),
        "let" if rest == "shift" => Some(Step::Shift(false)),
        "drop" => {
            let mut it = rest.splitn(3, ',');
            let x = it.next()?.parse().ok()?;
            let y = it.next()?.parse().ok()?;
            let files = it.next()?.split('|').map(|f| f.replace('~', " ")).collect();
            Some(Step::Drop(x, y, files))
        }
        "wait" => rest.parse().ok().map(Step::Wait),
        "click" => at().map(|(x, y)| Step::Press(Some(MouseButton::Left), x, y)),
        "right" => at().map(|(x, y)| Step::Press(Some(MouseButton::Right), x, y)),
        "middle" => at().map(|(x, y)| Step::Press(Some(MouseButton::Middle), x, y)),
        // The mouse's side buttons, back and forward.
        "xback" => at().map(|(x, y)| {
            Step::Press(
                Some(MouseButton::Navigate(gpui::NavigationDirection::Back)),
                x,
                y,
            )
        }),
        "xforward" => at().map(|(x, y)| {
            Step::Press(
                Some(MouseButton::Navigate(gpui::NavigationDirection::Forward)),
                x,
                y,
            )
        }),
        "move" => at().map(|(x, y)| Step::Press(None, x, y)),
        "timed" => at().map(|(x, y)| Step::Timed(x, y)),
        "go" => Some(Step::Go(rest.to_string())),
        "mark" => Some(Step::Mark(rest.to_string())),
        "down" => at().map(|(x, y)| Step::Down(x, y)),
        "drag" => {
            let n: Vec<f32> = rest.split(',').filter_map(|v| v.parse().ok()).collect();
            let ms = match n.len() {
                4 => 200,
                5 | 6 if n[4] >= 0.0 => n[4] as u64,
                _ => return None,
            };
            let hold = n.get(5).filter(|h| **h >= 0.0).map_or(0, |h| *h as u64);
            Some(Step::Drag(n[0], n[1], n[2], n[3], ms, hold))
        }
        "wheel" => {
            let mut it = rest.split(',');
            let x = it.next()?.parse().ok()?;
            let y = it.next()?.parse().ok()?;
            Some(Step::Wheel(x, y, it.next()?.parse().ok()?))
        }
        _ => None,
    }
}

/// A line in the file `INLINE_DRIVE_LOG` names.
fn write_log(line: &str) {
    use std::io::Write;
    if let Some(log) = std::env::var_os("INLINE_DRIVE_LOG") {
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .and_then(|mut f| writeln!(f, "{line}"));
    }
}

impl MainWindow {
    pub(super) fn drive(&self, sequence: &str, window: &mut Window, cx: &mut Context<Self>) {
        let steps: Vec<Step> = sequence.split_whitespace().filter_map(parse).collect();
        cx.spawn_in(window, async move |this, cx| {
            let clock = cx.background_executor().clone();
            let pause = |ms| clock.timer(Duration::from_millis(ms));
            pause(450).await;
            for step in steps {
                match step {
                    Step::Wait(ms) => pause(ms).await,
                    Step::Shift(down) => {
                        let _ = cx.update(|_, _| platform::hold_shift_in_this_thread(down));
                    }
                    Step::Paste(text) => {
                        let _ = this
                            .update_in(cx, |view, window, cx| view.drive_paste(&text, window, cx));
                    }
                    Step::Drop(x, y, files) => {
                        let _ = this.update_in(cx, |view, window, cx| {
                            let paths = files.iter().map(std::path::PathBuf::from).collect();
                            view.drive_drop(
                                gpui::point(gpui::px(x), gpui::px(y)),
                                paths,
                                window,
                                cx,
                            )
                        });
                    }
                    Step::Key(key) => {
                        if let Ok(mut key) = Keystroke::parse(&key) {
                            // GPUI would type a line break here. Windows never does.
                            if key.key == "enter" {
                                key.key_char = Some(String::new());
                            }
                            let _ = cx.update(|window, cx| window.dispatch_keystroke(key, cx));
                        }
                    }
                    Step::Type(words) => {
                        for c in words.chars() {
                            let key = Keystroke {
                                modifiers: Modifiers::default(),
                                key: c.to_lowercase().to_string(),
                                key_char: Some(c.to_string()),
                            };
                            let _ = cx.update(|window, cx| window.dispatch_keystroke(key, cx));
                        }
                    }
                    Step::Wheel(x, y, notches) => {
                        let _ = cx.update(|window, _| {
                            let Some(own) = platform::hwnd_of(window) else {
                                return;
                            };
                            let scale = window.scale_factor();
                            let at = ((x * scale) as i32, (y * scale) as i32);
                            platform::post_wheel_to_own(own, at, notches);
                        });
                    }
                    Step::Drag(x0, y0, x1, y1, ms, hold) => {
                        // By the clock, not by counting: a short timer can last twice as
                        // long on Windows, and a drag should take the time it says.
                        // The pointer gets there first, as a hand would bring it: GPUI
                        // knows what's under it from the last move.
                        let _ = cx.update(|window, _| {
                            if let Some(own) = platform::hwnd_of(window) {
                                let scale = window.scale_factor();
                                let at = ((x0 * scale) as i32, (y0 * scale) as i32);
                                platform::post_mouse_to_own(own, Mouse::Move, None, at);
                            }
                        });
                        pause(30).await;
                        let mut began = std::time::Instant::now();
                        let mut part = Mouse::Down;
                        let mut held = hold == 0;
                        loop {
                            let gone = began.elapsed().as_millis() as f32 / ms.max(1) as f32;
                            let t = if part == Mouse::Down {
                                0.0
                            } else {
                                gone.min(1.0)
                            };
                            let _ = cx.update(|window, _| {
                                let Some(own) = platform::hwnd_of(window) else {
                                    return;
                                };
                                let scale = window.scale_factor();
                                let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
                                let at = ((x * scale) as i32, (y * scale) as i32);
                                platform::post_mouse_to_own(own, part, Some(MouseButton::Left), at);
                            });
                            if !held {
                                held = true;
                                pause(hold).await;
                                began = std::time::Instant::now();
                            }
                            part = match part {
                                Mouse::Up => break,
                                _ if t >= 1.0 => Mouse::Up,
                                _ => Mouse::Drag,
                            };
                            pause(16).await;
                        }
                    }
                    Step::Down(x, y) => {
                        for part in [Mouse::Move, Mouse::Down] {
                            let _ = cx.update(|window, _| {
                                let Some(own) = platform::hwnd_of(window) else {
                                    return;
                                };
                                let scale = window.scale_factor();
                                let at = ((x * scale) as i32, (y * scale) as i32);
                                platform::post_mouse_to_own(own, part, Some(MouseButton::Left), at);
                            });
                            pause(30).await;
                        }
                    }
                    Step::Mark(word) => write_log(&format!("mark {word}")),
                    step @ (Step::Timed(..) | Step::Go(_)) => {
                        let (x, y) = if let Step::Timed(x, y) = step {
                            (x, y)
                        } else {
                            (0., 0.)
                        };
                        let to = if let Step::Go(to) = &step {
                            to.as_str()
                        } else {
                            ""
                        };
                        if let Some(address) = crate::tabs::Address::parse(to) {
                            let _ = this.update_in(cx, |view, window, cx| {
                                view.open_address(&address, window, cx)
                            });
                        }
                        let clicks = matches!(step, Step::Timed(..));
                        for part in [Mouse::Move, Mouse::Down, Mouse::Up] {
                            let _ = cx.update(|window, _| {
                                if let Some(own) = platform::hwnd_of(window).filter(|_| clicks) {
                                    let scale = window.scale_factor();
                                    let at = ((x * scale) as i32, (y * scale) as i32);
                                    platform::post_mouse_to_own(
                                        own,
                                        part,
                                        Some(MouseButton::Left),
                                        at,
                                    );
                                }
                            });
                        }
                        let began = std::time::Instant::now();
                        // There when it stays there: the page itself takes a frame or two.
                        let (mut since, mut calm) = (None, 0);
                        while calm < 8 && began.elapsed().as_secs() < 20 {
                            pause(10).await;
                            if crate::pictures::state().0 {
                                since.get_or_insert(began.elapsed().as_millis());
                                calm += 1;
                            } else {
                                (since, calm) = (None, 0);
                            }
                        }
                        let (_, bytes, count) = crate::pictures::state();
                        let ms = since.unwrap_or(20_000);
                        write_log(&format!("{ms} ms {count} pictures {} MB {to}", bytes >> 20));
                    }
                    Step::Press(button, x, y) => {
                        for part in [Mouse::Move, Mouse::Down, Mouse::Up] {
                            if button.is_none() && part != Mouse::Move {
                                continue;
                            }
                            let _ = cx.update(|window, _| {
                                let Some(own) = platform::hwnd_of(window) else {
                                    return;
                                };
                                let scale = window.scale_factor();
                                let at = ((x * scale) as i32, (y * scale) as i32);
                                platform::post_mouse_to_own(own, part, button, at);
                            });
                            pause(30).await;
                        }
                    }
                }
                pause(80).await;
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_read_and_the_clipboard_is_left_alone() {
        assert_eq!(parse("ctrl-k"), Some(Step::Key("ctrl-k".into())));
        assert_eq!(parse("type:Night~x"), Some(Step::Type("Night x".into())));
        assert_eq!(
            parse("right:10,20.5"),
            Some(Step::Press(Some(MouseButton::Right), 10.0, 20.5))
        );
        assert_eq!(parse("move:1,2"), Some(Step::Press(None, 1.0, 2.0)));
        assert_eq!(parse("down:1,2"), Some(Step::Down(1.0, 2.0)));
        assert_eq!(parse("wait:90"), Some(Step::Wait(90)));
        assert_eq!(
            parse("drag:1,2,3,4"),
            Some(Step::Drag(1.0, 2.0, 3.0, 4.0, 200, 0))
        );
        assert_eq!(
            parse("drag:1,2,3,4,3000"),
            Some(Step::Drag(1.0, 2.0, 3.0, 4.0, 3000, 0))
        );
        assert_eq!(parse("wheel:5,6,-2"), Some(Step::Wheel(5.0, 6.0, -2)));
        assert_eq!(parse("drag:1,2,3"), None);
        assert_eq!(parse("hold:shift"), Some(Step::Shift(true)));
        assert_eq!(parse("let:shift"), Some(Step::Shift(false)));
        assert_eq!(parse("hold:ctrl"), None);
        assert_eq!(
            parse("paste:https://example.com/a"),
            Some(Step::Paste("https://example.com/a".into()))
        );
        assert_eq!(
            parse("drop:5,6,C:/a.png|C:/b~c.png"),
            Some(Step::Drop(
                5.0,
                6.0,
                vec!["C:/a.png".into(), "C:/b c.png".into()]
            ))
        );
        assert_eq!(parse("ctrl-v"), None);
        assert_eq!(parse("click:here"), None);
    }
}
