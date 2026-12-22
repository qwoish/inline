//! Makes a new video from pieces of one: `cut in.mp4 out.mp4 0-0.5 3-4`.
use std::sync::atomic::AtomicBool;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let pieces: Vec<(f64, f64)> = a[2..]
        .iter()
        .filter_map(|p| p.split_once('-'))
        .filter_map(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
        .collect();
    // As in the app, where the video is open while a piece of it is saved.
    let player = std::env::var_os("CUT_PLAYING").map(|_| {
        let p = inline_record::Player::open(a[0].as_ref(), true);
        std::thread::sleep(std::time::Duration::from_millis(1500));
        p.only(pieces.clone());
        p.seek(0.5);
        std::thread::sleep(std::time::Duration::from_millis(300));
        p
    });
    let began = std::time::Instant::now();
    let done = inline_record::save_pieces(
        a[0].as_ref(),
        a[1].as_ref(),
        &pieces,
        |p| eprint!("\r{:.0} %", p * 100.0),
        &AtomicBool::new(false),
    );
    println!("\n{done:?} in {:.2} s", began.elapsed().as_secs_f64());
    drop(player);
}
