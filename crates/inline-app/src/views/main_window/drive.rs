//! Using the app from a test run (`--offscreen-keys`): keys, words and clicks go straight to
//! Inline's own off-screen window. Nothing is sent to the desktop, the real pointer doesn't
//! move, and it only works in a window opened with `--offscreen`.

use std::time::Duration;

use gpui::{Context, Keystroke, Modifiers, MouseButton, Window};

use super::MainWindow;
use crate::platform::{self, Mouse};

/// One step: `ctrl-k`, `type:Night~market` (`~` is a space), `click:120,300`,
/// `right:120,300`, `middle:120,300`, `move:120,300` or `wait:500`. Places are in the window's
/// own px.
#[derive(Debug, Clone, PartialEq)]
enum Step {
    Key(String),
    Type(String),
    Press(Option<MouseButton>, f32, f32),
    Wait(u64),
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
        "wait" => rest.parse().ok().map(Step::Wait),
        "click" => at().map(|(x, y)| Step::Press(Some(MouseButton::Left), x, y)),
        "right" => at().map(|(x, y)| Step::Press(Some(MouseButton::Right), x, y)),
        "middle" => at().map(|(x, y)| Step::Press(Some(MouseButton::Middle), x, y)),
        "move" => at().map(|(x, y)| Step::Press(None, x, y)),
        _ => None,
    }
}

impl MainWindow {
    pub(super) fn drive(&self, sequence: &str, window: &mut Window, cx: &mut Context<Self>) {
        let steps: Vec<Step> = sequence.split_whitespace().filter_map(parse).collect();
        cx.spawn_in(window, async move |_, cx| {
            let clock = cx.background_executor().clone();
            let pause = |ms| clock.timer(Duration::from_millis(ms));
            pause(450).await;
            for step in steps {
                match step {
                    Step::Wait(ms) => pause(ms).await,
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
        assert_eq!(parse("wait:90"), Some(Step::Wait(90)));
        assert_eq!(parse("ctrl-v"), None);
        assert_eq!(parse("click:here"), None);
    }
}
