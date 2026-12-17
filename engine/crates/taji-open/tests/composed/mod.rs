//! The sources and arms the kernel registers, folded as its boot folds
//! them: the built-in ones, then each plugin of [`taji_open::kernel`]'s. A
//! test that reads a moved vendor's facts with no hub in hand builds these
//! first: the facts table is the process's, filled as sources register.

use std::path::Path;
use std::sync::Arc;

use taji_trading::hub::Vendors;

/// Each plugin's `[[sidecars]]` rows run under `state_dir`, a temp dir the
/// test holds while the vendors live.
pub fn vendors(state_dir: &Path) -> Vendors {
    let (wake, _) = taji::data::wake_lanes();
    let native = Arc::new(taji::native::Native::new(None));
    let mut registry = taji::plugin::Registry::new(&wake, Some(state_dir));
    for plugin in taji_open::kernel().plugins() {
        registry.add(plugin, &wake, Some(&native));
    }
    registry.vendors().clone()
}
