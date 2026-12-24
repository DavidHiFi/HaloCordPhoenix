//! Runs the send codec plan's locator over the media library installed on this machine, as the
//! library does in Discord's process, when there is one. On the checked build it must find the
//! plan at the place read instruction by instruction.

use std::{
   os::unix::fs::MetadataExt as _,
   path::PathBuf,
};

use hc_halo_stream_native::{
   CODEC_VERIFIED_BUILDS,
   codec,
   scan::Library,
};

fn library_path() -> Option<PathBuf> {
   match std::env::var_os("HC_MEDIA_CORE") {
      Some(set) => {
         let path = PathBuf::from(set);
         assert!(path.exists(), "HC_MEDIA_CORE names no file: {}", path.display());
         Some(path)
      },
      None => {
         let path = PathBuf::from(std::env::var_os("HOME")?).join(".local/opt/discord-phoenix/lib/discord-phoenix/libdiscord_media_core.so");
         path.exists().then_some(path)
      },
   }
}

#[test]
fn the_plan_is_found_in_the_installed_library() {
   let Some(path) = library_path() else {
      eprintln!("no Phoenix media library here; skipped");
      return;
   };
   let inode = std::fs::metadata(&path).expect("metadata").ino();
   let library = Library::open(&path, inode).expect("opens");
   let build = library.build_id();
   let found = codec::find_in_file(&library);
   if build.as_deref() == Some(CODEC_VERIFIED_BUILDS[0]) {
      // Phoenix 2.0.100825: the plan read instruction by instruction.
      assert_eq!(found, Ok(codec::Plan { function: 0x467_aaa0 }));
   } else {
      eprintln!("build {build:?} is not the checked one; locator says {found:?}");
   }
}
