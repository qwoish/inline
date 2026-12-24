//! Inline-Setup.exe. Run, it installs Inline for this user, or
//! updates an older one, then opens it. Copied into the install folder without its payload,
//! it's the uninstaller Windows' Installed apps runs. Its window is drawn with Inline's own
//! parts (`ui.rs`).
//!
//! - `--uninstall`: takes Inline away again (never the vault or settings).
//! - `--update --wait <pid>`: waits for that Inline to quit, updates without asking in a
//!   small window, and opens Inline again. Inline runs this when you pick Update.
//! - `--quiet`: asks nothing and shows nothing; the exit code says how it went.
//! - `--no-launch`: doesn't open Inline afterwards.
//! - `--allow-older`: lets an older version go over a newer one.
//!
//! `INLINE_SETUP_REG_ROOT` (tests): registry changes go under that key in HKCU instead of the
//! real Environment and Uninstall keys, and nothing is broadcast.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod system;
mod ui;

use std::time::Duration;

use inline_core::install::{self, Installed, Payload, Target};
use inline_core::setup::Tool;

#[derive(Debug, Default, Clone)]
pub(crate) struct Args {
    uninstall: bool,
    update: bool,
    quiet: bool,
    no_launch: bool,
    allow_older: bool,
    wait: Option<u32>,
    /// Pictures of the window for the test kit: drawn off-screen, never shown.
    offscreen: bool,
    /// With `offscreen`: the screen to draw (`working`, `failed` or `gone`), and the look.
    screen: Option<String>,
    night: Option<bool>,
}

fn args() -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--uninstall" => a.uninstall = true,
            "--update" => a.update = true,
            "--quiet" => a.quiet = true,
            "--no-launch" => a.no_launch = true,
            "--allow-older" => a.allow_older = true,
            "--offscreen" => a.offscreen = true,
            "--screen" => a.screen = it.next(),
            "--night" => a.night = Some(true),
            "--day" => a.night = Some(false),
            "--wait" => {
                a.wait = Some(
                    it.next()
                        .and_then(|p| p.parse().ok())
                        .ok_or("--wait needs the id of the Inline to wait for.")?,
                )
            }
            other => return Err(format!("Setup doesn't know {other}.")),
        }
    }
    Ok(a)
}

fn main() {
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            system::tell(&e, true);
            std::process::exit(2);
        }
    };
    if !a.quiet {
        ui::run(a);
        return;
    }
    if let Err(e) = run_quiet(&a) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// `--quiet`: does what was asked without a window; the exit code says how it went.
fn run_quiet(a: &Args) -> Result<(), String> {
    let target = Target::for_this_user().map_err(|e| e.to_string())?;
    if a.uninstall {
        uninstall_now(&target)?;
        return Ok(());
    }
    let (stub, payload) = read_payload()?;
    if let Some(pid) = a.wait {
        system::wait_for(pid, Duration::from_secs(60));
    }
    install_now(&target, &stub, &payload, a.allow_older, true)?;
    if !a.no_launch {
        launch(&target);
    }
    Ok(())
}

/// Setup's own program and the Inline it carries.
pub(crate) fn read_payload() -> Result<(Vec<u8>, Payload), String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let bytes = std::fs::read(&me).map_err(|e| format!("Setup can't read itself: {e}"))?;
    let (stub, payload) = install::split_setup(&bytes).map_err(|e| e.to_string())?;
    let Some(payload) = payload else {
        return Err(
            "This copy of Setup has nothing to install. Run Inline-Setup.exe instead.".into(),
        );
    };
    Ok((stub.to_vec(), payload))
}

/// Installs, or updates. An Inline that's still open holds its program: with `keep_trying`
/// (an update Inline started, which quits first) it tries for half a minute, else once.
pub(crate) fn install_now(
    target: &Target,
    stub: &[u8],
    payload: &Payload,
    allow_older: bool,
    keep_trying: bool,
) -> Result<Installed, String> {
    // The Inline that's open would stay the old one: its program can be moved aside while it
    // runs, and the new one hands over to it and ends.
    if !system::quit_running(&target.app(), Duration::from_secs(10)) {
        return Err("Inline is still open. Quit it from the tray, then try again.".into());
    }
    let mut sys = system::WinSystem::new();
    let mut tries = 0;
    loop {
        match install::install(target, payload, stub, allow_older, &mut sys) {
            Err(inline_core::Error::Busy(_)) if keep_trying && tries < 30 => {
                tries += 1;
                std::thread::sleep(Duration::from_secs(1));
            }
            other => return other.map_err(|e| e.to_string()),
        }
    }
}

/// Takes Inline away. Says whether something still running keeps its last files until it
/// closes; they go then.
pub(crate) fn uninstall_now(target: &Target) -> Result<bool, String> {
    // One that can't quit keeps its last files until it closes.
    system::quit_running(&target.app(), Duration::from_secs(5));
    disconnect(target);
    let mut sys = system::WinSystem::new();
    let left = install::uninstall(target, &mut sys).map_err(|e| e.to_string())?;
    system::delete_after_exit(&left);
    Ok(install::still_running(&left))
}

/// The AI tools that start this Inline, which would call a program that's gone.
pub(crate) fn connected(target: &Target) -> Vec<Tool> {
    Tool::that_start_from(&target.dir, &inline_core::home())
}

/// Takes Inline out of them, with a backup of each file. One that can't be changed doesn't keep
/// Inline here: the guide says where to look.
fn disconnect(target: &Target) {
    for tool in connected(target) {
        let _ = tool.remove(&inline_core::home()).and_then(|p| p.apply());
    }
}

pub(crate) fn launch(target: &Target) {
    let _ = std::process::Command::new(target.app())
        .current_dir(&target.dir)
        .spawn();
}
