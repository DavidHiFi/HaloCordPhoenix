//! The surface matrix locator against Phoenix's own app, when one is installed: `HC_PHOENIX_APP`
//! or `~/.local/opt/discord-phoenix/bin/discord-phoenix`. Skips when there is none.

use std::{
   os::unix::fs::MetadataExt as _,
   path::PathBuf,
};

use hc_halo_stream_native::{
   VERIFIED_APP_BUILDS,
   picture,
   scan::Library,
};

fn app() -> Option<PathBuf> {
   let path = std::env::var_os("HC_PHOENIX_APP").map(PathBuf::from).or_else(|| {
      std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/opt/discord-phoenix/bin/discord-phoenix"))
   })?;
   path.is_file().then_some(path)
}

#[test]
fn finds_the_surface_uniform_function() {
   let Some(path) = app() else {
      eprintln!("no Phoenix app here; skipped");
      return;
   };
   let inode = std::fs::metadata(&path).unwrap().ino();
   let library = Library::open(&path, inode).unwrap();
   let build = library.build_id().unwrap_or_default();
   eprintln!("app build {build}");
   let found = picture::find_in_file(&library);
   eprintln!("surface uniform function: {found:x?}");
   if VERIFIED_APP_BUILDS.contains(&build.as_str()) {
      // 2.0.100825: the function the dmabuf and uploaded-plane surface draws both call.
      assert_eq!(found, Ok(picture::Surface { function: 0x12f1_f1f0 }));
   }
}
