//! Tier 2 plugins: Rust crates built into Inline. Starters and the build
//! list live here; the trait itself is in the `inline-ui` crate.

use crate::{Error, Result};

pub(crate) fn starter_files(_id: &str, _name: &str) -> Result<Vec<(String, Vec<u8>)>> {
    Err(Error::Invalid(
        "Tier 2 starters aren't ready yet. Start with a Tier 1 plugin.".into(),
    ))
}
