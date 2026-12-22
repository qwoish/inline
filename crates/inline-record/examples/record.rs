//! Records from the command line, for `the test kit`.
//!
//!     record apps
//!     record <file> <seconds> [--display <id>] [--fps <n>] [--hide <exe>] [--sound <exe>|all|none]
//!            [--then <seconds>:display=<id>|fps=<n>|pause|go|hide=<exe>] ...

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use inline_record::{Recorder, Settings, Sound, apps_on_screen, apps_with_sound, displays};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() {
    // SAFETY: sets this program's own way of seeing pixels.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.first().is_some_and(|x| x == "apps") {
        for d in displays() {
            println!("{d:?}");
        }
        println!(
            "on screen: {:?}",
            apps_on_screen().iter().map(|a| &a.name).collect::<Vec<_>>()
        );
        println!(
            "with sound: {:?}",
            apps_with_sound()
                .iter()
                .map(|a| &a.name)
                .collect::<Vec<_>>()
        );
        return;
    }
    let (file, seconds) = (Path::new(&a[0]), a[1].parse::<f64>().unwrap());
    let mut s = Settings {
        sound: Sound::Nothing,
        ..Default::default()
    };
    let mut later: Vec<(f64, String)> = Vec::new();
    for w in a[2..].chunks(2) {
        match w[0].as_str() {
            "--display" => s.display = w[1].clone(),
            "--fps" => s.fps = w[1].parse().unwrap(),
            "--hide" => s.hidden.push(w[1].clone()),
            "--sound" => {
                s.sound = match w[1].as_str() {
                    "all" => Sound::Everything,
                    "none" => Sound::Nothing,
                    x => Sound::Apps(vec![x.into()]),
                }
            }
            "--then" => {
                let (t, what) = w[1].split_once(':').unwrap();
                later.push((t.parse().unwrap(), what.into()));
            }
            x => panic!("{x}?"),
        }
    }
    let r = Recorder::new(s.clone());
    r.watch(true);
    std::thread::sleep(Duration::from_millis(500));
    let t = Instant::now();
    r.start(file).unwrap();
    println!("started in {} ms", t.elapsed().as_millis());
    let t = Instant::now();
    // What the page would show: how many new pictures came, and the longest wait for one.
    let (mut last, mut new, mut at, mut gap) = (r.picture(), 0, t, Duration::ZERO);
    while t.elapsed().as_secs_f64() < seconds {
        std::thread::sleep(Duration::from_millis(4));
        let now = r.picture();
        if let Some(p) = &now
            && last.as_ref().is_none_or(|l| !Arc::ptr_eq(l, p))
        {
            new += 1;
            gap = gap.max(at.elapsed());
            at = Instant::now();
            last = now;
        }
        while later
            .first()
            .is_some_and(|(at, _)| t.elapsed().as_secs_f64() >= *at)
        {
            let (_, what) = later.remove(0);
            match what.split_once('=') {
                Some(("display", d)) => s.display = d.into(),
                Some(("fps", n)) => s.fps = n.parse().unwrap(),
                Some(("hide", x)) => s.hidden = vec![x.into()],
                _ => r.pause(what == "pause"),
            }
            r.set(s.clone());
        }
    }
    println!(
        "preview {new} pictures, longest wait {} ms",
        gap.as_millis()
    );
    println!("length {:?}, picture {}", r.length(), r.picture().is_some());
    if let Some((e, f)) = r.broke() {
        println!("BROKE {e} {f:?}");
    }
    let t = Instant::now();
    println!("{:?} in {} ms", r.stop(), t.elapsed().as_millis());
}
