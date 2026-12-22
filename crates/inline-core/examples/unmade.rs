//! Cuts the AI labels out of pictures, for trying it on real files: `unmade <picture>…`

fn main() {
    for f in std::env::args_os().skip(1) {
        match inline_core::unmake_file(f.as_ref()) {
            Ok(d) => {
                println!("{}\n  {}", f.display(), d.said());
                println!("  saved: {:?}", d.clean);
                for l in d.labels {
                    println!("  {}: {:.200}", l.kind, l.words.replace('\n', " | "));
                }
            }
            Err(e) => println!("{}\n  {e}", f.display()),
        }
    }
}
