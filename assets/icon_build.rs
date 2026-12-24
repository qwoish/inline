// Puts the icons in assets in a program: 1 is its own (pale), 2 the dark one. Included by the build.rs of the programs that
// have one. A .res file is a list of entries, each a header and its bytes; the linker takes it
// as it is, so this needs no resource compiler.

fn put_icon_in(program: &str) {
    let icons = [
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/inline.ico"),
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/inline-dark.ico"),
    ];
    for ico in icons {
        println!("cargo:rerun-if-changed={ico}");
    }
    println!("cargo:rerun-if-changed=../../assets/icon_build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let mut res = Vec::new();
    let mut entry = |kind: u16, name: u16, bytes: &[u8]| {
        res.extend((bytes.len() as u32).to_le_bytes());
        res.extend(32u32.to_le_bytes());
        for v in [0xFFFF, kind, 0xFFFF, name] {
            res.extend(v.to_le_bytes());
        }
        res.extend(0u32.to_le_bytes());
        // Movable, discardable; US English.
        res.extend((if kind == 0 { 0u16 } else { 0x1030 }).to_le_bytes());
        res.extend((if kind == 0 { 0u16 } else { 0x0409 }).to_le_bytes());
        res.extend([0; 8]);
        res.extend(bytes);
        res.resize(res.len().next_multiple_of(4), 0);
    };
    entry(0, 0, &[]);
    let mut made = 0;
    for (which, ico) in icons.into_iter().enumerate() {
        let ico = std::fs::read(ico).expect("an icon in assets");
        let two = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
        let four = |at: usize| u32::from_le_bytes([ico[at], ico[at + 1], ico[at + 2], ico[at + 3]]);
        let mut group = ico[..6].to_vec();
        for n in 0..two(4) {
            let at = 6 + 16 * n as usize;
            let (long, from) = (four(at + 8) as usize, four(at + 12) as usize);
            // RT_ICON, numbered from 1.
            made += 1;
            entry(3, made, &ico[from..from + long]);
            group.extend(&ico[at..at + 12]);
            group.extend(made.to_le_bytes());
        }
        // RT_GROUP_ICON. Windows, GPUI's windows and the tray look for 1.
        entry(14, which as u16 + 1, &group);
    }

    let out = std::path::Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("icon.res");
    std::fs::write(&out, res).expect("write icon.res");
    println!("cargo:rustc-link-arg-bin={program}={}", out.display());
}
