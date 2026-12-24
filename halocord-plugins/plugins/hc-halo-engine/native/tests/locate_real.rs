//! Runs the locator over the installed Phoenix's media library, laid out as the loader maps it
//! (each `PT_LOAD` at its address, `R_X86_64_RELATIVE` relocations applied so GOT slots hold
//! function addresses). Skipped when that library isn't installed. Set `HC_MEDIA_CORE` to check
//! another build's copy.

use hc_halo_engine_native::locate::{
   Image,
   Segment,
   locate,
   locate_decoder,
};

fn u16_at(bytes: &[u8], at: usize) -> usize {
   usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]))
}

fn u64_at(bytes: &[u8], at: usize) -> usize {
   usize::try_from(u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap())).unwrap()
}

#[test]
fn finds_the_encoder_in_the_installed_build() {
   let set = std::env::var_os("HC_MEDIA_CORE");
   let path = set.clone().map_or_else(
      || {
         std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
            .join(".local/opt/discord-phoenix/lib/discord-phoenix/libdiscord_media_core.so")
      },
      std::path::PathBuf::from,
   );
   let Ok(file) = std::fs::read(&path) else {
      assert!(set.is_none(), "HC_MEDIA_CORE names no readable file: {}", path.display());
      eprintln!("skipped: no {}", path.display());
      return;
   };
   let phoff = u64_at(&file, 0x20);
   let (phentsize, phnum) = (u16_at(&file, 0x36), u16_at(&file, 0x38));
   let mut loads = Vec::new();
   let mut eh_hdr = 0;
   let mut top = 0;
   for index in 0..phnum {
      let at = phoff + index * phentsize;
      let kind = u32::from_le_bytes(file[at..at + 4].try_into().unwrap());
      let flags = u32::from_le_bytes(file[at + 4..at + 8].try_into().unwrap());
      let (offset, vaddr, filesz) = (u64_at(&file, at + 8), u64_at(&file, at + 16), u64_at(&file, at + 32));
      match kind {
         1 => {
            loads.push((vaddr, offset, filesz, flags & 1 != 0, flags & 2 != 0));
            top = top.max(vaddr + filesz);
         },
         0x6474_e550 => eh_hdr = vaddr,
         _ => {},
      }
   }
   // One buffer with every segment at its address, base 0.
   let mut memory = vec![0_u8; top];
   for &(vaddr, offset, filesz, _, _) in &loads {
      memory[vaddr..vaddr + filesz].copy_from_slice(&file[offset..offset + filesz]);
   }
   // .rela.dyn RELATIVE entries, found through the section headers.
   let shoff = u64_at(&file, 0x28);
   let (shentsize, shnum) = (u16_at(&file, 0x3a), u16_at(&file, 0x3c));
   for index in 0..shnum {
      let at = shoff + index * shentsize;
      let kind = u32::from_le_bytes(file[at + 4..at + 8].try_into().unwrap());
      if kind != 4 {
         continue; // SHT_RELA
      }
      let (offset, size) = (u64_at(&file, at + 24), u64_at(&file, at + 32));
      for entry in file[offset..offset + size].as_chunks::<24>().0 {
         let r_offset = u64_at(entry, 0);
         let r_info = u64::from_le_bytes(entry[8..16].try_into().unwrap());
         let addend = i64::from_le_bytes(entry[16..24].try_into().unwrap());
         if r_info & 0xffff_ffff == 8 && r_offset + 8 <= memory.len() {
            memory[r_offset..r_offset + 8].copy_from_slice(&addend.to_le_bytes());
         }
      }
   }
   let read_word = |addr: usize| {
      memory
         .get(addr..addr + 8)
         .map(|bytes| u64::from_le_bytes(bytes.try_into().unwrap()))
   };
   let image = Image {
      segments: loads
         .iter()
         .filter(|&&(_, _, _, _, writable)| !writable)
         .map(|&(vaddr, _, filesz, exec, _)| Segment {
            addr: vaddr,
            bytes: &memory[vaddr..vaddr + filesz],
            exec,
         })
         .collect(),
      eh_hdr,
      read_word: &read_word,
   };
   let found = locate(&image).expect("the encoder is found");
   eprintln!(
      "opus_encode_native {:#x}, opus_encode_float {:#x}, opus_encoder_ctl {:#x}, channels at +{:?}",
      found.encode_native, found.encode_float, found.encoder_ctl, found.channels_offset
   );
   // Discord Phoenix 2.0.100825's library (build id ee5a57d0e8bb74d0e193fe72a2bc7c34473eaea6).
   if file.windows(20).any(|w| w == [0xee, 0x5a, 0x57, 0xd0, 0xe8, 0xbb, 0x74, 0xd0, 0xe1, 0x93, 0xfe, 0x72, 0xa2, 0xbc, 0x7c, 0x34, 0x47, 0x3e, 0xae, 0xa6]) {
      assert_eq!(found.encode_float, 0x565_2eb0);
      assert_eq!(found.encoder_ctl, 0x565_3020);
      assert_eq!(found.encode_native, 0x564_e380);
      assert_eq!(found.channels_offset, Some(0x74));
   }
   let decoder = locate_decoder(&image).expect("the decoder is found");
   eprintln!(
      "opus_decode {:#x}, opus_decode_native {:#x}, channels at +{:#x}",
      decoder.decode, decoder.decode_native, decoder.channels_offset
   );
   if file.windows(20).any(|w| w == [0xee, 0x5a, 0x57, 0xd0, 0xe8, 0xbb, 0x74, 0xd0, 0xe1, 0x93, 0xfe, 0x72, 0xa2, 0xbc, 0x7c, 0x34, 0x47, 0x3e, 0xae, 0xa6]) {
      assert_eq!(decoder.decode, 0x562_aa70);
      assert_eq!(decoder.decode_native, 0x562_8850);
      assert_eq!(decoder.channels_offset, 8);
   }
}
