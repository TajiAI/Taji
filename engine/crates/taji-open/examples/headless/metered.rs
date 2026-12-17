//! The source `metered-chains`, seated on no key: `taji-trading`'s
//! [`MeteredChains`], a metered source of option chains of any underlying,
//! each quote [`taji_trading::hub::fake::CHAIN_COST`], so a purchase here is
//! never free. It takes `from` and `to` but answers every read with a chain
//! stamped at now, so it serves no past chain day. `fake` lists no chain but
//! its own symbols' and takes no `from`.

use taji_plugin::{Build, Manifest};
use taji_trading::hub::fake::{METERED_CHAINS, MeteredChains};

#[derive(Default)]
pub struct Metered;

impl taji_plugin::Plugin for Metered {
    fn manifest(&self) -> Manifest {
        let id = METERED_CHAINS.id;
        Manifest::parse(&format!(
            "id = \"{id}\"\nname = \"Metered chains\"\nversion = \"0.1.0\"\ntaji = \">=0.4, <0.5\"\n\n[[sources]]\nid = \"{id}\"\n"
        ))
    }

    fn build(&self, b: &mut Build) {
        b.source(MeteredChains::default);
    }
}
