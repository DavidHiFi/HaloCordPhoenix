//! Only explicit, user-selected Windows releases from the project's repository.
use std::{
   env,
   fs,
   io::Write,
   os::windows::process::CommandExt,
   process::Command,
   time::SystemTime,
};

use serde_json::Value;
use sha2::{
   Digest,
   Sha256,
};

use crate::{
   actions,
   files::SETUP,
   system::CREATE_NO_WINDOW,
};

pub fn describe(version: &str) -> String {
   if version.is_empty() || version == "2026.12.14.1351-3317fb429-pre.1797256318" {
      return "Earlier build".into();
   }
   let channel = if version.contains("-pre.") {
      "Nightly"
   } else {
      "Stable"
   };
   format!("{channel}   {version}")
}

const REPO: &str = "DavidHiFi/HaloCordPhoenix";
const LIMIT: u64 = 128 * 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
   Stable,
   Nightly,
}
impl Channel {
   pub fn name(self) -> &'static str {
      match self {
         Self::Stable => "Stable",
         Self::Nightly => "Nightly",
      }
   }
}

#[derive(Clone, Debug)]
pub struct Release {
   pub tag:     String,
   pub channel: Channel,
   size:        u64,
   digest:      String,
}

fn get(url: &str, limit: u64) -> Result<Vec<u8>, String> {
   let root = env::var_os("SystemRoot").ok_or("Windows could not locate its download tool.")?;
   let curl = std::path::PathBuf::from(root).join("System32/curl.exe");
   let output = Command::new(curl)
      .creation_flags(CREATE_NO_WINDOW)
      .args([
         "-q",
         "--fail",
         "--silent",
         "--location",
         "--proto",
         "=https",
         "--proto-redir",
         "=https",
         "--connect-timeout",
         "10",
         "--max-time",
         if limit == LIMIT { "120" } else { "25" },
         "--max-filesize",
         &limit.to_string(),
         "--user-agent",
         "HaloCordPhoenix-Setup",
         url,
      ])
      .output()
      .map_err(|_| "Windows could not start curl.exe.")?;
   if !output.status.success() || output.stdout.len() as u64 > limit {
      return Err(
         "Could not download from GitHub. Check your connection or try again later.".into(),
      );
   }
   Ok(output.stdout)
}

fn select(json: &Value, channel: Channel) -> Result<Release, String> {
   let nightly = channel == Channel::Nightly;
   let release = if nightly {
      json
         .as_array()
         .ok_or("Unexpected release list.")?
         .iter()
         .filter(|r| {
            r["draft"] == false
               && r["prerelease"] == true
               && r["tag_name"]
                  .as_str()
                  .is_some_and(|t| t.starts_with("nightly-"))
         })
         .max_by_key(|r| r["published_at"].as_str())
         .ok_or("No Nightly has been published yet. Stable is still available.")?
   } else {
      json
   };
   let tag = release["tag_name"]
      .as_str()
      .ok_or("Missing release name.")?;
   let prefix = if nightly { "nightly-" } else { "halocord-" };
   if release["draft"] != false
      || release["prerelease"] != nightly
      || !tag.starts_with(prefix)
      || tag.len() <= prefix.len()
      || tag.len() > 64
      || !tag
         .bytes()
         .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
   {
      return Err("Unexpected release channel or tag.".into());
   }
   let asset = release["assets"]
      .as_array()
      .and_then(|a| {
         a.iter()
            .find(|v| v["name"] == SETUP && v["state"] == "uploaded")
      })
      .ok_or("Setup is missing from this release. Try again later.")?;
   let digest = asset["digest"]
      .as_str()
      .and_then(|s| s.strip_prefix("sha256:"))
      .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
      .ok_or("Missing SHA-256. Update cancelled.")?;
   let size = asset["size"]
      .as_u64()
      .filter(|s| (1..=LIMIT).contains(s))
      .ok_or("Invalid installer size.")?;
   Ok(Release {
      tag: tag.to_owned(),
      channel,
      size,
      digest: digest.to_ascii_lowercase(),
   })
}

pub fn check(channel: Channel) -> Result<Release, String> {
   let endpoint = match channel {
      Channel::Stable => "releases/latest",
      Channel::Nightly => "releases?per_page=30",
   };
   let data = get(
      &format!("https://api.github.com/repos/{REPO}/{endpoint}"),
      4 * 1024 * 1024,
   )?;
   select(
      &serde_json::from_slice(&data).map_err(|_| "Could not read the GitHub response.")?,
      channel,
   )
}

impl Release {
   fn matches(&self, data: &[u8]) -> bool {
      data.len() as u64 == self.size && format!("{:x}", Sha256::digest(data)) == self.digest
   }
   pub fn current(&self) -> bool {
      actions::installed().is_some()
         && fs::read(actions::folder().join(SETUP)).is_ok_and(|bytes| self.matches(&bytes))
   }
   pub fn install(&self) -> Result<String, String> {
      let bytes = get(
         &format!(
            "https://github.com/{REPO}/releases/download/{}/{SETUP}",
            self.tag
         ),
         LIMIT,
      )?;
      if !self.matches(&bytes) {
         return Err("The download did not match GitHub's SHA-256. Nothing was installed.".into());
      }
      let stamp = SystemTime::now()
         .duration_since(SystemTime::UNIX_EPOCH)
         .unwrap_or_default()
         .as_nanos();
      let dir = env::temp_dir().join(format!("HaloCord-{}-{stamp}", std::process::id()));
      fs::create_dir(&dir).map_err(|_| "Could not create a temporary folder.")?;
      let exe = dir.join(SETUP);
      let result = (|| {
         let mut f = fs::File::create_new(&exe).map_err(|_| "Could not create the installer.")?;
         f.write_all(&bytes)
            .map_err(|_| "Could not save the installer.")?;
         drop(f);
         let status = Command::new(&exe)
            .args(["--install", "--quiet"])
            .current_dir(&dir)
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|_| "Windows could not start Setup.")?;
         if !status.success() || !self.current() {
            return Err(
               "Could not verify the installation. Close Discord and run Setup again.".into(),
            );
         }
         Ok(format!(
            "Installed {} ({}).\n\nRestart Discord to load this build. Your plugins and settings \
             stay in place.",
            self.channel.name(),
            self.tag
         ))
      })();
      let _ = fs::remove_file(exe);
      let _ = fs::remove_dir(dir);
      result
   }
}

#[cfg(test)]
mod tests {
   use serde_json::json;

   use super::*;
   fn release(tag: &str, nightly: bool, date: &str) -> Value {
      json!({"tag_name":tag,"draft":false,"prerelease":nightly,"published_at":date,
      "assets":[{"name":SETUP,"state":"uploaded","size":4,"digest":format!("sha256:{:x}",Sha256::digest(b"test"))}]})
   }
   #[test]
   fn stable_rejects_prereleases_and_bad_assets() {
      let mut r = release("halocord-abc", false, "2026");
      let found = select(&r, Channel::Stable).unwrap();
      assert!(found.matches(b"test"));
      assert!(!found.matches(b"fake"));
      assert!(!found.matches(b"test2"));
      r["prerelease"] = json!(true);
      assert!(select(&r, Channel::Stable).is_err());
      r["prerelease"] = json!(false);
      r["assets"][0]["digest"] = Value::Null;
      assert!(select(&r, Channel::Stable).is_err());
   }
   #[test]
   fn nightly_never_falls_back_or_selects_drafts() {
      let stable = release("halocord-abc", false, "2028");
      let mut draft = release("nightly-draft", true, "2029");
      draft["draft"] = json!(true);
      let mut list = json!([stable, draft, release("beta-abc", true, "2030")]);
      assert!(select(&list, Channel::Nightly).is_err());
      list.as_array_mut().unwrap().extend([
         release("nightly-new", true, "2027"),
         release("nightly-old", true, "2026"),
      ]);
      assert_eq!(select(&list, Channel::Nightly).unwrap().tag, "nightly-new");
      assert!(
         select(
            &json!([release("nightly-../spoof", true, "2030")]),
            Channel::Nightly
         )
         .is_err()
      );
   }
   #[test]
   #[ignore = "uses the public GitHub release"]
   fn public_stable() {
      let r = check(Channel::Stable).unwrap();
      let data = get(
         &format!(
            "https://github.com/{REPO}/releases/download/{}/{SETUP}",
            r.tag
         ),
         LIMIT,
      )
      .unwrap();
      assert!(r.matches(&data));
   }
}
