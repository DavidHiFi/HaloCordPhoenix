//! Puts a node where the originals put their header bar buttons. Include it with
//! `#[path = "../../shared/title_bar.rs"] mod title_bar;`.

use sunbird_sdk::Slot;

use crate::sunbird::plugin::ui::{
   Mounted,
   Node,
   UiError,
   mount,
};

/// Mounts `node` in the title bar, which draws icon buttons with Discord's own icons and nothing
/// else. A Sunbird without that row gets it in the channel header.
pub fn attach(node: &Node) -> Result<Mounted, UiError> {
   mount("title-bar", node).or_else(|_| mount(Slot::HeaderActions.name(), node))
}
