//! The camera respec locator against Phoenix's own media library, when one is installed:
//! `HC_PHOENIX_MEDIA` or `~/.local/opt/discord-phoenix/lib/discord-phoenix/libdiscord_media_core.so`.
//! Skips when there is none.

use std::{
   os::unix::fs::MetadataExt as _,
   path::PathBuf,
};

use hc_halo_stream_native::{
   VERIFIED_BUILDS,
   camera,
   scan::Library,
};

fn media() -> Option<PathBuf> {
   let path = std::env::var_os("HC_PHOENIX_MEDIA").map(PathBuf::from).or_else(|| {
      std::env::var_os("HOME")
         .map(|home| PathBuf::from(home).join(".local/opt/discord-phoenix/lib/discord-phoenix/libdiscord_media_core.so"))
   })?;
   path.is_file().then_some(path)
}

#[test]
fn finds_the_camera_respec() {
   let Some(path) = media() else {
      eprintln!("no Phoenix media library here; skipped");
      return;
   };
   let inode = std::fs::metadata(&path).unwrap().ino();
   let library = Library::open(&path, inode).unwrap();
   let build = library.build_id().unwrap_or_default();
   eprintln!("media build {build}");
   let found = camera::find_in_file(&library);
   eprintln!("camera respec: {found:x?}");
   if VERIFIED_BUILDS.contains(&build.as_str()) {
      // 2.0.100825: "camera layer respecced for the pixel budget".
      assert_eq!(found, Ok(camera::Respec { function: 0x450_5920 }));
   }
}
