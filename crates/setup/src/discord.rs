//! Keep Discord's own client separate. Only publish a new app directory
//! after we have checked the entire package and the staged executable.
use crate::system;
use sha2::{Digest, Sha256};
use std::{
   env, fs,
   io::{self, BufReader, Read},
   os::windows::process::CommandExt,
   path::{Component, Path},
   process::Command,
};

fn official_package(version: &str, url: &str) -> bool {
   let mut parts = version.split('.');
   (0..3).all(|_| parts.next().is_some_and(|p| {
      !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u32>().is_ok()
   })) && parts.next().is_none() && ["stable", "development"].iter().any(|channel| {
      url == format!(
         "https://{channel}.dl2.discordapp.net/distro/phoenix/{channel}/win/x64/{version}/full.distro"
      )
   })
}

fn pin() -> Result<serde_json::Value, String> {
   let manifest: serde_json::Value =
      serde_json::from_str(include_str!("../../../web/discord.json")).map_err(|e| e.to_string())?;
   let p = &manifest["distros"]["windows-x86_64"];
   let v = p["version"].as_str().unwrap_or_default();
   if !official_package(v, p["url"].as_str().unwrap_or_default())
      || p["sha256"]
         .as_str()
         .is_none_or(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
      || !matches!(p["size"].as_u64(), Some(1..=536_870_912))
   {
      return Err("Setup has no verified Windows package for this build.".into());
   }
   Ok(p.clone())
}

fn verify(mut file: impl Read, size: u64, digest: &str) -> io::Result<()> {
   let mut hash = Sha256::new();
   let mut buf = [0; 65536];
   let mut total = 0;
   loop {
      let n = file.read(&mut buf)?;
      if n == 0 {
         break;
      }
      total += n as u64;
      hash.update(&buf[..n]);
   }
   if total != size || format!("{:x}", hash.finalize()) != digest {
      return Err(io::Error::other(
         "Discord download failed verification. Please try again.",
      ));
   }
   Ok(())
}

fn unpack(file: &Path, app: &Path) -> io::Result<()> {
   fs::create_dir(app)?;
   let reader =
      brotli_decompressor::Decompressor::new(BufReader::new(fs::File::open(file)?), 1 << 16);
   let mut archive = tar::Archive::new(reader);
   for entry in archive.entries()? {
      let mut entry = entry?;
      if !entry.header().entry_type().is_file() {
         continue;
      }
      let path = entry.path()?.into_owned();
      let Ok(rel) = path.strip_prefix("files") else {
         continue;
      };
      if rel.as_os_str().is_empty()
         || !rel.components().all(|c| matches!(c, Component::Normal(_)))
         || rel.to_string_lossy().contains(':')
      {
         return Err(io::Error::other("Unexpected path in the Discord package."));
      }
      let dest = app.join(rel);
      if let Some(parent) = dest.parent() {
         fs::create_dir_all(parent)?;
      }
      entry.unpack(&dest)?;
   }
   Ok(())
}

fn download(work: &Path) -> Result<(), String> {
   let p = pin()?;
   let package = work.join("full.distro");
   let root = env::var_os("SystemRoot").ok_or("Windows could not locate curl.exe.")?;
   let status = Command::new(Path::new(&root).join("System32/curl.exe"))
      .creation_flags(system::CREATE_NO_WINDOW)
      .args([
         "-q",
         "--silent",
         "--fail",
         "--proto",
         "=https",
         "--connect-timeout",
         "15",
         "--max-time",
         "600",
         "--max-filesize",
         &p["size"].to_string(),
         "--output",
      ])
      .arg(&package)
      .arg(p["url"].as_str().unwrap())
      .status()
      .map_err(|e| e.to_string())?;
   if !status.success() {
      return Err("Could not download the supported app from Discord. Check your connection and try again. Your regular Discord is unchanged.".into());
   }
   fs::File::open(&package)
      .and_then(|file| {
         verify(
            file,
            p["size"].as_u64().unwrap(),
            p["sha256"].as_str().unwrap(),
         )
      })
      .and_then(|()| unpack(&package, &work.join("app")))
      .map_err(|e| e.to_string())
}

pub fn with_launcher(
   local: &Path,
   launcher: &[u8],
   job: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
   let work = local.join(format!("HaloCord-setup-{}", std::process::id()));
   fs::create_dir(&work).map_err(|e| e.to_string())?;
   let result = fs::write(work.join(halocord_paths::LAUNCHER), launcher)
      .map_err(|e| e.to_string())
      .and_then(|()| job(&work));
   let _ = fs::remove_dir_all(&work);
   result
}

pub fn ensure(local: &Path, launcher: &[u8]) -> Result<(), String> {
   with_launcher(local, launcher, |work| {
      match system::run_launcher(work,&["--check-discord"]) {
         Ok(0)=>return Ok(()),
         Ok(3)=>{},
         Ok(4)=>return Err("Your Discord Phoenix build is not supported by this release. Setup has left it in place. Check for a newer HaloCord build.".into()),
         _=>return Err("Could not check your Discord version. Nothing was installed.".into()),
      }
      let root = local.join("DiscordPhoenix");
      let dest = root.join("app");
      if dest.try_exists().map_err(|e| e.to_string())? {
         return Err(
            "An existing Discord Phoenix folder could not be verified. Setup left it untouched."
               .into(),
         );
      }
      download(work)?;
      let app = work.join("app");
      let path = app.to_str().ok_or("Unsupported Windows folder name.")?;
      if !matches!(
         system::run_launcher(work, &["--discord", path, "--check-discord"]),
         Ok(0)
      ) {
         return Err("The downloaded Discord build is incompatible. It was not installed.".into());
      }
      fs::create_dir_all(&root)
         .and_then(|()| fs::rename(app, dest))
         .map_err(|e| e.to_string())
   })
}

#[cfg(test)]
mod tests {
   use super::*;
   #[test]
   fn allow_only_matching_windows_downloads() {
      let stable = "https://stable.dl2.discordapp.net/distro/phoenix/stable/win/x64/2.0.101989/full.distro";
      assert!(official_package("2.0.101989", stable));
      assert!(official_package("2.0.101989", &stable.replace("stable", "development")));
      for bad in [
         stable.replacen("stable", "development", 1),
         stable.replace("x64", "arm64"),
         stable.replace("https:", "http:"),
         stable.replace(".net/", ".net.example/"),
         stable.replace("2.0.101989", "2.0.101990"),
      ] {
         assert!(!official_package("2.0.101989", &bad));
      }
      assert!(!official_package("..", &stable.replace("2.0.101989", "..")));
   }

   #[test]
   fn only_exact_downloads_pass() {
      pin().unwrap();
      let bytes = b"package";
      let hash = format!("{:x}", Sha256::digest(bytes));
      assert!(verify(&bytes[..], 7, &hash).is_ok());
      assert!(verify(&bytes[..], 8, &hash).is_err());
      assert!(verify(&b"damaged"[..], 7, &hash).is_err());
   }
}
