//! What a PC needs to run well: its drivers, its protection, its way to the internet and
//! Windows' own services. The list of what starts leaves these out, so nobody stops one by
//! accident. When in doubt a thing is left out: a missing line costs less than a PC without
//! sound.

use std::path::Path;

use crate::startup::StartKind;

/// Who makes the chips and their drivers. Whatever starts of theirs is left alone.
const CHIPS: &[&str] = &[
    "nvidia",
    "advanced micro devices",
    "amd",
    "ati technologies",
    "intel",
    "realtek",
    "qualcomm",
    "mediatek",
    "broadcom",
    "marvell",
    "killer",
    "rivet networks",
    "synaptics",
    "elan",
    "elantech",
    "alps",
    "goodix",
    "conexant",
    "cirrus logic",
    "displaylink",
    "nahimic",
    "dolby",
    "wacom",
    "huion",
];

/// Protection against viruses, by who makes it. Its icon and windows are still yours to switch.
const GUARDS: &[&str] = &[
    "malwarebytes",
    "bitdefender",
    "avast",
    "avg",
    "avira",
    "eset",
    "kaspersky",
    "norton",
    "nortonlifelock",
    "symantec",
    "gen digital",
    "mcafee",
    "sophos",
    "f secure",
    "trend micro",
    "webroot",
    "crowdstrike",
    "sentinelone",
    "panda security",
];

/// In the name of a service or a task, these say that a device, the network or your sign-in
/// hangs on it.
const WORK: &[&str] = &[
    "driver",
    "drivers",
    "audio",
    "sound",
    "graphics",
    "display",
    "bluetooth",
    "wi fi",
    "wifi",
    "wireless",
    "wlan",
    "ethernet",
    "network",
    "nrpt",
    "firewall",
    "antivirus",
    "wireguard",
    "tailscale",
    "zerotier",
    "npcap",
    "npcapwatchdog",
    "touchpad",
    "touchscreen",
    "fingerprint",
    "biometric",
    "chipset",
    "thunderbolt",
    "firmware",
    "nvme",
    "veracrypt",
];

/// Services of Microsoft's that only bring updates or serve old phones. All the others are
/// left alone: games, Office and Linux hang on them.
const SPARE: &[&str] = &["edgeupdate", "edgeupdatem", "ipoverusbsvc"];

/// Lower case, with one space between the words and at both ends.
fn worded(s: &str) -> String {
    let low = s.to_lowercase();
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    format!(" {} ", words.join(" "))
}

fn has(words: &str, any: &[&str]) -> bool {
    any.iter().any(|a| words.contains(&format!(" {a} ")))
}

/// What's known about one thing that starts.
pub(crate) struct Known<'a> {
    pub kind: StartKind,
    /// The name Windows has for it: a service's own, or a task's path.
    pub own: &'a str,
    pub name: &'a str,
    pub says: &'a str,
    pub maker: &'a str,
    pub file: Option<&'a Path>,
}

/// Whether stopping it could take something from the PC itself.
pub(crate) fn needed(k: &Known) -> bool {
    let Some(at) = k.file.map(|f| f.to_string_lossy().to_lowercase()) else {
        return false;
    };
    // Anyone can call a program a driver. Only an administrator can put one in these places,
    // so what hides behind such a name anywhere else stays in the list.
    let root = |p: &str| at.get(1..).is_some_and(|rest| rest.starts_with(p));
    let safe_place = [
        ":\\windows\\",
        ":\\program files\\",
        ":\\program files (x86)\\",
    ];
    let defender = root(":\\programdata\\microsoft\\windows defender\\");
    if !defender && !safe_place.iter().any(|p| root(p)) {
        return false;
    }
    // A script that PowerShell or the like runs isn't known by the tool's own place and maker.
    let tool = [
        "powershell.exe",
        "pwsh.exe",
        "cmd.exe",
        "wscript.exe",
        "rundll32.exe",
    ];
    if tool.iter().any(|t| at.ends_with(&format!("\\{t}"))) {
        return false;
    }
    let maker = worded(k.maker);
    if defender || at.contains("\\driverstore\\") || has(&maker, CHIPS) {
        return true;
    }
    if k.kind == StartKind::App {
        return false;
    }
    if maker.starts_with(" microsoft ") {
        return k.kind == StartKind::Service && !SPARE.contains(&k.own.to_lowercase().as_str());
    }
    let all = worded(&format!("{} {} {} {}", k.own, k.name, k.says, k.maker));
    has(&maker, GUARDS) || has(&all, WORK) || all.contains("vpn")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is(kind: StartKind, own: &str, name: &str, maker: &str, file: &str) -> bool {
        needed(&Known {
            kind,
            own,
            name,
            says: "",
            maker,
            file: Some(Path::new(file)),
        })
    }

    #[test]
    fn what_the_pc_needs_is_known() {
        use StartKind::*;
        let pf = "C:\\Program Files\\X\\x.exe";
        for (kind, own, name, maker, file) in [
            (
                Service,
                "NvContainerLocalSystem",
                "NVIDIA LocalSystem Container",
                "NVIDIA Corporation",
                pf,
            ),
            (
                App,
                "RtkAudUService",
                "Realtek HD Audio",
                "Realtek Semiconductor",
                "C:\\Windows\\System32\\r.exe",
            ),
            (
                Service,
                "x",
                "Some panel",
                "",
                "C:\\Windows\\System32\\DriverStore\\FileRepository\\a\\b.exe",
            ),
            (
                Service,
                "MBAMService",
                "Malwarebytes Service",
                "Malwarebytes",
                pf,
            ),
            (
                Service,
                "MullvadVPN",
                "Mullvad VPN Service",
                "Mullvad VPN AB",
                pf,
            ),
            (
                Task,
                "\\Proton VPN NRPT watchdog",
                "Proton VPN NRPT watchdog",
                "ProtonVPN",
                pf,
            ),
            (
                Task,
                "\\npcapwatchdog",
                "npcapwatchdog",
                "",
                "C:\\Program Files\\Npcap\\CheckStatus.bat",
            ),
            (
                Service,
                "PartyMixLiveAudioDevMon",
                "Party Mix Live Audio Device Monitor",
                "Numark",
                pf,
            ),
            (
                Service,
                "GamingServices",
                "Gaming Services",
                "Microsoft Corporation",
                pf,
            ),
            (
                Service,
                "WinDefend",
                "Microsoft Defender",
                "",
                "C:\\ProgramData\\Microsoft\\Windows Defender\\Platform\\4\\MsMpEng.exe",
            ),
        ] {
            assert!(is(kind, own, name, maker, file), "{name}");
        }
    }

    #[test]
    fn everything_else_stays_yours_to_switch() {
        use StartKind::*;
        let pf = "C:\\Program Files (x86)\\X\\x.exe";
        for (kind, own, name, maker, file) in [
            (
                Service,
                "Razer Chroma SDK Service",
                "Razer Chroma SDK Service",
                "Razer Inc.",
                pf,
            ),
            (
                Service,
                "GoogleUpdaterService160.0",
                "Google Updater Service",
                "Google LLC",
                pf,
            ),
            (
                Service,
                "edgeupdate",
                "Microsoft Edge Update Service",
                "Microsoft Corporation",
                pf,
            ),
            (
                Task,
                "\\OneDrive Startup Task",
                "OneDrive Startup Task",
                "Microsoft Corporation",
                pf,
            ),
            (App, "Proton VPN", "Proton VPN", "ProtonVPN", pf),
            (App, "Malwarebytes", "Malwarebytes", "Malwarebytes", pf),
            (Service, "x", "Intelligent Lamp", "Intelligent Lamps", pf),
            (
                Task,
                "\\cua-driver-serve",
                "cua-driver-serve",
                "",
                "C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe",
            ),
            // A name anyone can take, from a folder anyone can write to.
            (
                Service,
                "x",
                "Realtek Audio Driver",
                "Realtek",
                "C:\\Users\\me\\AppData\\Local\\x.exe",
            ),
            (Service, "x", "Audio Driver", "", "powershell.exe"),
        ] {
            assert!(!is(kind, own, name, maker, file), "{name}");
        }
    }
}
