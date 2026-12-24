//! Runs the encoder and frame rate locators over the media library installed on this machine, as
//! the library does in Discord's process (in the file, read in chunks), when there is one. The
//! GOT slot is resolved through the file's own `R_X86_64_RELATIVE` relocations, as the loader
//! fills it.

use std::{
   os::unix::fs::MetadataExt as _,
   path::PathBuf,
};

use hc_halo_stream_native::{
   encoder,
   framerate,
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

/// The value the loader writes into the word at `slot`: its `R_X86_64_RELATIVE` addend.
fn relocated(data: &[u8], slot: u64) -> Option<u64> {
   let word = |at: usize| Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?));
   let half = |at: usize| Some(usize::from(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?)));
   let shoff = usize::try_from(word(0x28)?).ok()?;
   let (entsize, count) = (half(0x3a)?, half(0x3c)?);
   for index in 0..count {
      let at = shoff + index * entsize;
      if u32::from_le_bytes(data.get(at + 4..at + 8)?.try_into().ok()?) != 4 {
         continue; // SHT_RELA
      }
      let (offset, size) = (usize::try_from(word(at + 24)?).ok()?, usize::try_from(word(at + 32)?).ok()?);
      for entry in data.get(offset..offset + size)?.as_chunks::<24>().0 {
         let (r_offset, r_info) = (u64::from_le_bytes(entry[..8].try_into().ok()?), u64::from_le_bytes(entry[8..16].try_into().ok()?));
         if r_offset == slot && r_info & 0xffff_ffff == 8 {
            return Some(u64::from_le_bytes(entry[16..24].try_into().ok()?));
         }
      }
   }
   None
}

#[test]
fn the_installed_library_has_the_video_hooks() {
   let Some(path) = library_path() else {
      eprintln!("no media library; skipped");
      return;
   };
   let inode = std::fs::metadata(&path).expect("metadata").ino();
   assert!(Library::open(&path, inode + 1).is_err(), "another inode is refused");
   let library = Library::open(&path, inode).expect("opened");
   let build = library.build_id();
   eprintln!("build id {build:?}");

   let layers = encoder::find_in_file(&library).expect("the encoder's layers call");
   let data = std::fs::read(&path).expect("read");
   let target = relocated(&data, layers.slot).expect("the slot is relocated");
   encoder::check_callee(&library, target).expect("the layers' function");
   eprintln!("layers call at media+{:#x}, slot media+{:#x}, function media+{target:#x}", layers.call, layers.slot);

   let rates = framerate::find_in_file(&library).expect("the frame rate hooks");
   eprintln!("{rates:?}");
   // Build 2.0.100825 (build id ee5a57d0...): the places this crate's README names.
   if data.windows(20).any(|w| w == [0xee, 0x5a, 0x57, 0xd0, 0xe8, 0xbb, 0x74, 0xd0, 0xe1, 0x93, 0xfe, 0x72, 0xa2, 0xbc, 0x7c, 0x34, 0x47, 0x3e, 0xae, 0xa6]) {
      assert_eq!(build.as_deref(), Some(hc_halo_stream_native::VERIFIED_BUILDS[0]));
      assert_eq!(layers.call, 0x469_ba29);
      assert_eq!(target, 0x4ff_8d59);
      assert_eq!(rates, framerate::Rates {
         handler:          0x468_4c60,
         tag_offset:       0xe0,
         framerate_offset: 0xec,
         capture:          0x47b_32f0,
         requested_offset: 0x68,
      });
   }
}
