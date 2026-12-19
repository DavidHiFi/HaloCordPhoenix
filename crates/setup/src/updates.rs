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
   let channel = if version.contains("-dev.") {
      Channel::Developer
   } else if version.contains("-pre.") {
      Channel::Nightly
   } else {
      Channel::Stable
   };
   format!("{}   {version}", channel.name())
}

const REPO: &str = "DavidHiFi/HaloCordPhoenix";
const LIMIT: u64 = 128 * 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
   Stable,
   Nightly,
   Developer,
}
impl Channel {
   pub fn name(self) -> &'static str {
      match self {
         Self::Stable => "Stable",
         Self::Nightly => "Nightly",
         Self::Developer => "Developer",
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
   let prerelease = channel != Channel::Stable;
   let prefix = match channel {
      Channel::Stable => "halocord-",
      Channel::Nightly => "nightly-",
      Channel::Developer => "developer-",
   };
   let release = if prerelease {
      json
         .as_array()
         .ok_or("Unexpected release list.")?
         .iter()
         .filter(|r| {
            r["draft"] == false
               && r["prerelease"] == true
               && r["tag_name"]
                  .as_str()
                  .is_some_and(|t| t.starts_with(prefix))
         })
         .max_by_key(|r| r["published_at"].as_str())
         .ok_or_else(|| {
            format!("No {} build is available. You can still choose Stable.", channel.name())
         })?
   } else {
      json
   };
   let tag = release["tag_name"]
      .as_str()
      .ok_or("Missing release name.")?;
   if release["draft"] != false
      || release["prerelease"] != prerelease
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

fn find_release(channel: Channel, fetch: impl Fn(&str) -> Result<Value, String>) -> Result<Release, String> {
   if channel == Channel::Stable {
      return select(&fetch("releases/latest")?, channel);
   }
   let prefix = if channel == Channel::Developer { "developer-" } else { "nightly-" };
   // A burst of developer builds can fill the first page. Stop on the first
   // matching page even if its latest asset is broken: never silently downgrade.
   for page in 1..=10 {
      let data = fetch(&format!("releases?per_page=30&page={page}"))?;
      let entries = data.as_array().ok_or("Unexpected release list.")?;
      if entries.len() < 30 || entries.iter().any(|r| {
         r["draft"] == false && r["prerelease"] == true
            && r["tag_name"].as_str().is_some_and(|s| s.starts_with(prefix))
      }) {
         return select(&data, channel);
      }
   }
   Err(format!("No recent {} build was found. You can still choose Stable.", channel.name()))
}

pub fn check(channel: Channel) -> Result<Release, String> {
   find_release(channel, |endpoint| {
      let data = get(&format!("https://api.github.com/repos/{REPO}/{endpoint}"), 4 * 1024 * 1024)?;
      serde_json::from_slice(&data).map_err(|_| "Could not read the GitHub response.".into())
   })
}

impl Release {
   fn matches(&self, data: &[u8]) -> bool {
      data.len() as u64 == self.size && format!("{:x}", Sha256::digest(data)) == self.digest
   }
   pub fn current(&self) -> bool {
      actions::intact()
         && env::current_exe().and_then(fs::read).is_ok_and(|bytes| self.matches(&bytes))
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
         // The child checked its own payload before committing the install.
         // The parent still embeds the previous build after a channel switch.
         if !status.success() || actions::installed().is_none()
            || !fs::read(actions::folder().join(SETUP)).is_ok_and(|v| self.matches(&v)) {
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
   fn release(tag: &str, prerelease: bool, date: &str) -> Value {
      json!({"tag_name":tag,"draft":false,"prerelease":prerelease,"published_at":date,
      "assets":[{"name":SETUP,"state":"uploaded","size":4,"digest":format!("sha256:{:x}",Sha256::digest(b"test"))}]})
   }
   #[test]
   fn developer_releases_cannot_hide_nightly() {
      let r = find_release(Channel::Nightly, |endpoint| match endpoint {
         "releases?per_page=30&page=1" => Ok(Value::Array(vec![release("developer-new", true, "2027"); 30])),
         "releases?per_page=30&page=2" => Ok(json!([release("nightly-good", true, "2026")])),
         _ => panic!("unexpected release page"),
      }).unwrap();
      assert_eq!(r.tag, "nightly-good");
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
      let mut list = json!([stable, draft, release("developer-new", true, "2030")]);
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
   fn developer_requires_a_published_developer_prerelease() {
      let stable = release("halocord-abc", false, "2026");
      let mut draft = release("developer-draft", true, "2031");
      draft["draft"] = json!(true);
      let mut list = json!([
         stable,
         draft,
         release("nightly-new", true, "2030"),
         release("developer-wrong-channel", false, "2029"),
      ]);
      assert_eq!(
         select(&list, Channel::Developer).unwrap_err(),
         "No Developer build is available. You can still choose Stable."
      );
      list.as_array_mut().unwrap().extend([
         release("developer-old", true, "2027"),
         release("developer-new", true, "2028"),
      ]);
      let developer = select(&list, Channel::Developer).unwrap();
      assert_eq!(developer.channel, Channel::Developer);
      assert_eq!(developer.tag, "developer-new");
      assert!(developer.matches(b"test"));
      assert!(!developer.matches(b"fake"));
      assert!(!developer.matches(b"test2"));
      assert_eq!(select(&list[0], Channel::Stable).unwrap().tag, "halocord-abc");
      assert!(select(&list[3], Channel::Stable).is_err());
   }
   #[test]
   fn developer_rejects_unverified_setup() {
      let latest = release("developer-new", true, "2027");
      let older = release("developer-old", true, "2026");
      for (key, value) in [
         ("name", json!("other.exe")),
         ("state", json!("open")),
         ("digest", Value::Null),
         ("digest", json!("sha256:fake")),
         ("size", json!(0)),
         ("size", json!(LIMIT + 1)),
      ] {
         let mut invalid = latest.clone();
         invalid["assets"][0][key] = value;
         assert!(select(&json!([older, invalid]), Channel::Developer).is_err(), "{key}");
      }
      let mut invalid_tag = latest;
      invalid_tag["tag_name"] = json!("developer-../spoof");
      assert!(select(&json!([invalid_tag]), Channel::Developer).is_err());
   }
   #[test]
   fn installed_version_identifies_its_channel() {
      for (version, expected) in [
         ("2026.12.20.1200-abc", "Stable   2026.12.20.1200-abc"),
         ("2026.12.20.1200-abc-pre.42", "Nightly   2026.12.20.1200-abc-pre.42"),
         ("2026.12.20.1200-abc-dev.42", "Developer   2026.12.20.1200-abc-dev.42"),
         ("2026.12.14.1351-3317fb429-pre.1797256318", "Earlier build"),
         ("", "Earlier build"),
      ] {
         assert_eq!(describe(version), expected);
      }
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
