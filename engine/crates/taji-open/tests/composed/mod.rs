//! The sources and arms the kernel registers, folded as its boot folds
//! them: the built-in ones, then each plugin of [`taji_open::kernel`]'s. A
//! test that reads a moved vendor's facts with no hub in hand builds these
//! first: the facts table is the process's, filled as sources register.

use taji_plugin::{Build, Post};
use taji_trading::hub::Vendors;

pub fn vendors() -> Vendors {
    let mut vendors = Vendors::builtin();
    for plugin in taji_open::kernel().plugins() {
        let mut build = Build::new(Post::new(|_| {}));
        plugin.build(&mut build);
        (vendors.add(build.sources, build.venues, build.auths)).expect("what Open registers");
    }
    vendors
}
