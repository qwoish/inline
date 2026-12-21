//! Inline-Setup.exe. Run, it installs Inline for this user, or
//! updates an older one, then opens it. Copied into the install folder without its payload,
//! it's the uninstaller Windows' Installed apps runs.
//!
//! - `--uninstall`: takes Inline away again (never the vault or settings).
//! - `--update --wait <pid>`: waits for that Inline to quit, updates without asking, and
//!   opens Inline again. Inline runs this when you pick Update.
//! - `--quiet`: asks nothing and shows nothing; the exit code says how it went.
//! - `--no-launch`: doesn't open Inline afterwards.
//! - `--allow-older`: lets an older version go over a newer one.
//!
//! `INLINE_SETUP_REG_ROOT` (tests): registry changes go under that key in HKCU instead of the
//! real Environment and Uninstall keys, and nothing is broadcast.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod system;

use std::time::Duration;

use inline_core::install::{self, Target};

#[derive(Debug, Default)]
struct Args {
    uninstall: bool,
    update: bool,
    quiet: bool,
    no_launch: bool,
    allow_older: bool,
    wait: Option<u32>,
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
    let quiet = a.quiet || a.update;
    match run(&a) {
        Ok(Some(done)) => {
            if !quiet {
                system::tell(&done, false);
            }
        }
        Ok(None) => {}
        Err(e) => {
            if quiet {
                eprintln!("{e}");
            } else {
                system::tell(&e, true);
            }
            std::process::exit(1);
        }
    }
}

/// Does what was asked. Returns what to tell the person, if anything.
fn run(a: &Args) -> Result<Option<String>, String> {
    let target = Target::for_this_user().map_err(|e| e.to_string())?;
    let mut sys = system::WinSystem::new();
    if a.uninstall {
        if !a.quiet
            && !system::ask(&format!(
                "Take Inline away from this PC?\n\nQuit Inline from the tray first. Your vault, settings and themes stay where they are. Inline is in {}.",
                target.dir.display()
            ))
        {
            return Ok(None);
        }
        let left = install::uninstall(&target, &mut sys).map_err(|e| e.to_string())?;
        system::delete_after_exit(&left);
        let running = if install::still_running(&left) {
            " Inline or an AI tool is still using it: its last files go once that closes."
        } else {
            ""
        };
        return Ok(Some(format!(
            "Inline is gone from this PC.{running} Your vault is still in {}.",
            inline_core::default_vault().display()
        )));
    }

    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let bytes = std::fs::read(&me).map_err(|e| format!("Setup can't read itself: {e}"))?;
    let (stub, payload) = install::split_setup(&bytes).map_err(|e| e.to_string())?;
    let Some(payload) = payload else {
        return Err(
            "This copy of Setup has nothing to install. Run Inline-Setup.exe instead.".into(),
        );
    };
    if let Some(pid) = a.wait {
        system::wait_for(pid, Duration::from_secs(60));
    }
    let before = target.installed_version();
    if !a.quiet && !a.update {
        let q = match &before {
            Some(v) if v == &payload.version => format!(
                "Inline {} is installed already. Install it again?",
                payload.version
            ),
            Some(v) => format!("Update Inline from {v} to {}?", payload.version),
            None => format!(
                "Install Inline {} for {}?\n\nIt goes in {}. No admin rights are needed.",
                payload.version,
                whoami(),
                target.dir.display()
            ),
        };
        if !system::ask(&q) {
            return Ok(None);
        }
    }
    // An Inline that's still open holds its program: try for a while, then say so.
    let mut tries = 0;
    let done = loop {
        match install::install(&target, &payload, stub, a.allow_older, &mut sys) {
            Err(inline_core::Error::Busy(msg)) if tries < 30 => {
                if !a.quiet
                    && !a.update
                    && tries == 0
                    && !system::ask(&format!("{msg}\n\nTry again?"))
                {
                    return Ok(None);
                }
                tries += 1;
                std::thread::sleep(Duration::from_secs(1));
            }
            other => break other.map_err(|e| e.to_string())?,
        }
    };
    if !a.no_launch && !a.quiet {
        let _ = std::process::Command::new(target.app())
            .current_dir(&target.dir)
            .spawn();
    }
    if a.update {
        return Ok(None);
    }
    Ok(Some(match done.previous {
        Some(prev) if prev != done.version => {
            format!("Inline is updated from {prev} to {}.", done.version)
        }
        _ => format!(
            "Inline {} is installed. Find it in the Start menu, and use inl in any terminal.",
            done.version
        ),
    }))
}

fn whoami() -> String {
    std::env::var("USERNAME").unwrap_or_else(|_| "you".into())
}
