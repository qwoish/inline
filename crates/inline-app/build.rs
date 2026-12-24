include!("../../assets/icon_build.rs");

fn main() {
    put_icon_in("inline-app");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // The N editions of Windows come without these. Loaded when they're first used, Inline
        // opens there too, and only video doesn't work (inline-record's start_media_foundation).
        for dll in ["mfplat.dll", "mfreadwrite.dll"] {
            println!("cargo:rustc-link-arg-bins=/DELAYLOAD:{dll}");
        }
        println!("cargo:rustc-link-arg-bins=delayimp.lib");
    }
}
