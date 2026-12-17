//! The built-in indicators: every definition of `taji_indicators::defs::DEFS`
//! registered through the seam, in its order, which is the catalog's.

#![forbid(unsafe_code)]

use taji_plugin::{Build, Manifest, Plugin};

#[derive(Default)]
pub struct Indicators;

impl Plugin for Indicators {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        for def in taji_plugin::indicators::defs::DEFS {
            b.indicator(def);
        }
    }
}

#[cfg(test)]
mod tests {
    use taji_plugin::Post;

    use super::*;

    #[test]
    fn the_manifest_declares_every_built_in() {
        let mut b = Build::new(Post::new(|_| {}));
        Indicators.build(&mut b);
        b.agrees(&Indicators.manifest()).unwrap();
        assert_eq!(b.indicators.len(), 110);
        assert!(b.scripts.is_empty());
    }
}
