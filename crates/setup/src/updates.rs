//! Only install a Windows release from the project's repository after
//! confirmation.
use std::{
   env,
   fs,
   io::Write,
   os::windows::process::CommandExt,
   path::Path,
   process::{
      Command,
      Stdio,
   },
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
   let Some((channel, _)) = identity(version) else {
      return "Version unavailable".into();
   };
   format!("{}   {version}", channel.name())
}

const REPO: &str = "DavidHiFi/HaloCordPhoenix";
const LIMIT: u64 = 128 * 1024 * 1024;
const PAGE_SIZE: usize = 30;
const MAX_PAGES: usize = 10;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
   Stable,
   Nightly,
   Developer,
}
impl Channel {
   pub const ALL: [Self; 3] = [Self::Stable, Self::Nightly, Self::Developer];

   pub fn name(self) -> &'static str {
      match self {
         Self::Stable => "Stable",
         Self::Nightly => "Nightly",
         Self::Developer => "Developer",
      }
   }

   /// One line for the version picker.
   pub fn about(self) -> &'static str {
      match self {
         Self::Stable => "Stable is the tested version. Best for most people.",
         Self::Nightly => "Nightly has the newest changes. Some may still have bugs.",
         Self::Developer => "Developer is for early testing. It can break.",
      }
   }

   /// The channel `version` was published on.
   pub fn of(version: &str) -> Option<Self> {
      identity(version).map(|(channel, _)| channel)
   }

   const fn prefix(self) -> &'static str {
      match self {
         Self::Stable => "halocord-",
         Self::Nightly => "nightly-",
         Self::Developer => "developer-",
      }
   }
}

#[derive(Clone, Debug)]
pub struct Release {
   pub tag:     String,
   pub channel: Channel,
   published:   String,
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

fn tag_channel(tag: &str) -> Option<Channel> {
   if tag.len() > 64
      || !tag
         .bytes()
         .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
   {
      return None;
   }
   Channel::ALL.into_iter().find(|channel| {
      tag.strip_prefix(channel.prefix())
         .is_some_and(|suffix| !suffix.is_empty())
   })
}

fn verified_release(release: &Value, channel: Channel) -> Result<Release, String> {
   let tag = release["tag_name"]
      .as_str()
      .ok_or("Missing release name.")?;
   if release["draft"] != false
      || release["prerelease"] != (channel != Channel::Stable)
      || tag_channel(tag) != Some(channel)
   {
      return Err("Unexpected release channel or tag.".into());
   }
   // The side-by-side package was introduced with the first Setup that
   // keeps Discord's own shortcuts and protocol registration intact.
   if !release["assets"].as_array().is_some_and(|items| {
      items
         .iter()
         .any(|a| a["name"] == "HaloCordPhoenix-Windows-x64.zip" && a["state"] == "uploaded")
   }) {
      return Err("This build predates the Discord shortcut fix. Choose a newer release.".into());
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
      published: release["published_at"]
         .as_str()
         .unwrap_or_default()
         .to_owned(),
      size,
      digest: digest.to_ascii_lowercase(),
   })
}

fn find_release(
   channel: Channel,
   fetch: impl Fn(&str) -> Result<Value, String>,
) -> Result<Release, String> {
   if channel == Channel::Stable {
      return verified_release(&fetch("releases/latest")?, channel);
   }
   // GitHub's list is not ordered by publication time. Check the whole
   // recent window, then verify only the winner so a broken release cannot
   // silently fall back to an older one.
   let mut latest: Option<Value> = None;
   for page in 1..=MAX_PAGES {
      let Value::Array(entries) = fetch(&release_page(page))? else {
         return Err("Unexpected release list.".into());
      };
      let last_page = entries.len() < PAGE_SIZE;
      for entry in entries.into_iter().filter(|r| {
         r["draft"] == false
            && r["prerelease"] == true
            && r["tag_name"]
               .as_str()
               .is_some_and(|tag| tag.starts_with(channel.prefix()))
      }) {
         let published = entry["published_at"].as_str();
         if latest.as_ref().is_none_or(|r| r["published_at"].as_str() < published) {
            latest = Some(entry);
         }
      }
      if last_page {
         break;
      }
   }
   if let Some(release) = latest {
      return verified_release(&release, channel);
   }
   Err(format!(
      "No {} build is available. You can still choose Stable.",
      channel.name()
   ))
}

fn release_page(page: usize) -> String {
   format!("releases?per_page={PAGE_SIZE}&page={page}")
}

fn fetch_release_data(endpoint: &str) -> Result<Value, String> {
   let data = get(
      &format!("https://api.github.com/repos/{REPO}/{endpoint}"),
      4 * 1024 * 1024,
   )?;
   serde_json::from_slice(&data).map_err(|_| "Could not read the GitHub response.".into())
}

pub fn check(channel: Channel) -> Result<Release, String> {
   find_release(channel, fetch_release_data)
}

fn release_sha(sha: &str) -> bool {
   sha.len() == 12 && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Only the channel workflow stamps builds this way. A copied or private
/// build must never turn into a different public build without asking.
fn identity(version: &str) -> Option<(Channel, String)> {
   let (date, suffix) = version.split_once('-')?;
   if date.len() != 15
      || !date.bytes().enumerate().all(|(i, b)| {
         if matches!(i, 4 | 7 | 10) {
            b == b'.'
         } else {
            b.is_ascii_digit()
         }
      })
   {
      return None;
   }
   let (sha, channel) = match suffix.split_once('-') {
      None => (suffix, Channel::Stable),
      Some((sha, marker)) => {
         let (kind, run) = marker.split_once('.')?;
           if run.len() > 20 || !run.bytes().all(|b| b.is_ascii_digit()) {
              return None;
           }
           run.parse::<u64>().ok()?;
         (sha, match kind {
            "dev" => Channel::Developer,
            "pre" => Channel::Nightly,
            _ => return None,
         })
      },
   };
   if !release_sha(sha) {
      return None;
   }
   Some((channel, format!("{}{sha}", channel.prefix())))
}

fn newer(installed: &Release, candidate: &Release) -> bool {
   // GitHub emits UTC RFC3339 timestamps with second precision. Commit times
   // are not reliable release order when a build is promoted or backported.
   let valid = |s: &str| {
      s.len() == 20
         && s.bytes().enumerate().all(|(i, b)| {
            match i {
               4 | 7 => b == b'-',
               10 => b == b'T',
               13 | 16 => b == b':',
               19 => b == b'Z',
               _ => b.is_ascii_digit(),
            }
         })
   };
   installed.channel == candidate.channel
      && installed.tag != candidate.tag
      && valid(&installed.published)
      && valid(&candidate.published)
      && installed.published < candidate.published
}

fn available(
   version: &str,
   fetch: impl Fn(&str) -> Result<Value, String>,
   current: impl FnOnce(&Release) -> bool,
) -> Result<Option<Release>, String> {
   let Some((channel, tag)) = identity(version) else {
      return Ok(None);
   };
   let candidate = find_release(channel, &fetch)?;
   let previous = (candidate.tag != tag).then(|| find_tag(&tag, fetch)).transpose()?;
   let installed = previous.as_ref().unwrap_or(&candidate);
   if !current(installed) {
      return Err("Could not verify the installed build. Run Setup to repair it.".into());
   }
   if !newer(installed, &candidate) {
      return Ok(None);
   }
   if !candidate.tag.strip_prefix(channel.prefix()).is_some_and(release_sha) {
      return Err(
         "This release has no desktop update identity. Open HaloCord Updates from Start.".into(),
      );
   }
   Ok(Some(candidate))
}

/// The installed copy of Setup does both checks. No path or download URL
/// comes from the renderer. Re-fetch before installing, including after a
/// long-lived banner, and require the exact asset the user was offered.
pub fn desktop(args: &[String]) -> Result<String, String> {
   let version = actions::version();
   if !matches!(args.len(), 1 | 3)
      || args[0] != version
      || actions::installed().as_deref() != Some(version)
      || !env::current_exe()
         .is_ok_and(|me| crate::files::same_file(&me, &actions::folder().join(SETUP)))
   {
      return Err("Setup and the running client differ.".into());
   }
   let Some(release) = available(version, fetch_release_data, Release::current)? else {
      return if args.len() == 1 {
         Ok("current".into())
      } else {
         Err("Offer expired.".into())
      };
   };
   if args.len() == 1 {
      return Ok(format!(
         "{} {} {}",
         release.channel.name(),
         release.tag,
         release.digest
      ));
   }
   if args[1] != release.tag || args[2] != release.digest {
      return Err("Offer changed.".into());
   }
   let (_, warning) = release.install_checked(Some(version), None)?;
   if !actions::installed()
      .as_deref()
      .and_then(identity)
      .is_some_and(|(channel, tag)| channel == release.channel && tag == release.tag)
   {
      return Err("Could not confirm the installed build.".into());
   }
   Ok(if warning { "installed-with-warning" } else { "installed" }.into())
}

fn find_tag(
   tag: &str,
   fetch: impl FnOnce(&str) -> Result<Value, String>,
) -> Result<Release, String> {
   let channel =
      tag_channel(tag).ok_or("Use Stable, Nightly, Developer, or a release tag from --list.")?;
   let release = fetch(&format!("releases/tags/{tag}"))
      .map_err(|error| format!("Could not look up release {tag}. {error}"))?;
   if release["tag_name"] != tag {
      return Err("GitHub returned a different release tag.".into());
   }
   verified_release(&release, channel)
}

fn named_channel(target: &str) -> Option<Channel> {
   Channel::ALL
      .into_iter()
      .find(|channel| channel.name().eq_ignore_ascii_case(target))
}

pub fn valid_target(target: &str) -> bool {
   named_channel(target)
      .or_else(|| tag_channel(target))
      .is_some()
}

pub fn resolve(target: &str) -> Result<Release, String> {
   match named_channel(target) {
      Some(channel) => check(channel),
      None => find_tag(target, fetch_release_data),
   }
}

fn collect_releases(
   fetch: impl Fn(&str) -> Result<Value, String>,
) -> Result<(Vec<Release>, bool), String> {
   let mut releases = Vec::new();
   for page in 1..=MAX_PAGES {
      let data = fetch(&release_page(page))?;
      let entries = data.as_array().ok_or("Unexpected release list.")?;
      releases.extend(entries.iter().filter_map(|entry| {
         let channel = tag_channel(entry["tag_name"].as_str()?)?;
         verified_release(entry, channel).ok()
      }));
      if entries.len() < PAGE_SIZE {
         return Ok((releases, false));
      }
   }
   Ok((releases, true))
}

pub fn list() -> Result<(Vec<Release>, bool), String> {
   collect_releases(fetch_release_data)
}

impl Release {
   pub const fn size(&self) -> u64 {
      self.size
   }

   pub fn digest(&self) -> &str {
      &self.digest
   }

   fn matches(&self, data: &[u8]) -> bool {
      data.len() as u64 == self.size && format!("{:x}", Sha256::digest(data)) == self.digest
   }
   pub fn current(&self) -> bool {
      actions::intact()
         && env::current_exe()
            .and_then(fs::read)
            .is_ok_and(|bytes| self.matches(&bytes))
         && fs::read(actions::folder().join(SETUP)).is_ok_and(|bytes| self.matches(&bytes))
   }
   /// `target` is a newly chosen install folder.
   pub fn install(&self, target: Option<&Path>) -> Result<String, String> {
      self.install_checked(None, target).map(|(message, _)| message)
   }

   fn install_checked(&self, expected: Option<&str>, target: Option<&Path>) -> Result<(String, bool), String> {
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
      // A Setup from before folders could be chosen would install a second copy
      // in the default one. A newer one carries the choice file's name.
      let choice = halocord_paths::CHOICE.as_bytes();
      if (target.is_some() || actions::custom_folder()) && !bytes.windows(choice.len()).any(|part| part == choice) {
         return Err(
            "That build is too old for your chosen folder. Pick another version. Nothing was changed."
               .into(),
         );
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
         let mut command = Command::new(&exe);
         if let Some(build) = expected {
            command.env("HALOCORD_UPDATE_FROM", build);
         }
         command.args(["--install", "--quiet"]);
         if let Some(target) = target {
            command.arg("--dir").arg(target);
         }
         let status = command
            .current_dir(&dir)
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| "Windows could not start Setup.")?;
         // The child checked its own payload before committing the install.
         // The parent still embeds the previous build after a channel switch.
         let installed = actions::installed();
         if installed.is_none()
            || !fs::read(actions::folder().join(SETUP)).is_ok_and(|v| self.matches(&v))
         {
            return Err(
               "Update stopped. Run the new Setup directly for details. If Phoenix is incompatible, keep your current HaloCord build until a compatible release is available.".into(),
            );
         }
         if !status.success() {
            // The shortcut pass runs after the file transaction. Only identify a
            // partial success if this update actually published a new version.
            if expected.is_some() && installed.as_deref() != expected
               && installed.as_deref().and_then(identity).is_some_and(|(channel, tag)| {
                  channel == self.channel && tag == self.tag
               })
            {
               return Ok(("HaloCord updated. Use Repair to restore missing shortcuts.".into(), true));
            }
            return Err("Setup could not finish. Run the new Setup directly to check files and shortcuts.".into());
         }
         Ok((format!(
            "Installed {} ({}).\n\nRestart Discord to load this build. Your plugins and settings \
             stay in place.",
            self.channel.name(),
            self.tag
         ), false))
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
   #[test]
   fn automatic_offers_never_switch_channels_or_move_backwards() {
      for (marker, channel, prefix) in [
         ("", Channel::Stable, "halocord"),
         ("-pre.4", Channel::Nightly, "nightly"),
         ("-dev.5", Channel::Developer, "developer"),
      ] {
         assert_eq!(
            identity(&format!("2026.12.20.1701-012345abcdef{marker}")),
            Some((channel, format!("{prefix}-012345abcdef")))
         );
      }
      for v in [
         "",
         "v0.1",
         "2026.12.20.1701-012345abcdef-beta",
         "2026.12.20.1701-012345abcdef-pre.x",
      ] {
         assert!(identity(v).is_none());
      }
      let first = verified_release(
         &release("nightly-aaaa", true, "2026-12-19T12:00:00Z"),
         Channel::Nightly,
      )
      .unwrap();
      let second = verified_release(
         &release("nightly-bbbb", true, "2026-12-20T12:00:00Z"),
         Channel::Nightly,
      )
      .unwrap();
      assert!(newer(&first, &second));
      assert!(!newer(&second, &first));
      assert!(!newer(&first, &first));
      assert!(!newer(&first, &Release {
         channel: Channel::Stable,
         ..second.clone()
      }));
      assert!(!newer(&first, &Release {
         published: "yesterday".into(),
         ..second
      }));
   }
   fn release(tag: &str, prerelease: bool, date: &str) -> Value {
      json!({"tag_name":tag,"draft":false,"prerelease":prerelease,"published_at":date,
      "assets":[{"name":SETUP,"state":"uploaded","size":4,"digest":format!("sha256:{:x}",Sha256::digest(b"test"))},
                {"name":"HaloCordPhoenix-Windows-x64.zip","state":"uploaded"}]})
   }

   fn select(json: &Value, channel: Channel) -> Result<Release, String> {
      find_release(channel, |_| Ok(json.clone()))
   }

   #[test]
   fn desktop_checks_the_installed_payload_even_when_the_channel_is_current() {
      let tag = "halocord-012345abcdef";
      let version = "2026.12.20.1701-012345abcdef";
      let fetch = |endpoint: &str| {
         assert_eq!(endpoint, "releases/latest");
         Ok(release(tag, false, "2026-12-20T12:00:00Z"))
      };
      assert!(
         available(version, fetch, |installed| installed.tag == tag)
            .unwrap()
            .is_none()
      );
      assert!(available(version, fetch, |_| false).is_err());
   }

   #[test]
   fn desktop_only_offers_a_newer_release_with_a_runtime_identity() {
      let version = "2026.12.20.1701-012345abcdef";
      let check = |tag: &str, date: &str| {
         available(
            version,
            |endpoint| match endpoint {
               "releases/latest" => Ok(release(tag, false, date)),
               "releases/tags/halocord-012345abcdef" => {
                  Ok(release("halocord-012345abcdef", false, "2026-12-20T12:00:00Z"))
               },
               _ => panic!("unexpected release lookup"),
            },
            |installed| installed.tag == "halocord-012345abcdef",
         )
      };
      let tag = "halocord-abcdef012345";
      assert!(check(tag, "2026-12-19T12:00:00Z").unwrap().is_none());
      assert!(check(tag, "2026-12-20T12:00:00Z").unwrap().is_none());
      assert_eq!(check(tag, "2026-12-21T12:00:00Z").unwrap().unwrap().tag, tag);
      assert!(check("halocord-legacy", "2026-12-21T12:00:00Z").is_err());
   }

   #[test]
   fn old_shortcut_installers_are_not_downgrade_targets() {
      let mut r = release("halocord-old", false, "2026");
      r["assets"].as_array_mut().unwrap().pop();
      assert!(select(&r, Channel::Stable).is_err());
   }
   #[test]
   fn developer_releases_cannot_hide_nightly() {
      let r = find_release(Channel::Nightly, |endpoint| {
         match endpoint {
            "releases?per_page=30&page=1" => {
               Ok(Value::Array(vec![
                  release("developer-new", true, "2027");
                  30
               ]))
            },
            "releases?per_page=30&page=2" => Ok(json!([release("nightly-good", true, "2026")])),
            _ => panic!("unexpected release page"),
         }
      })
      .unwrap();
      assert_eq!(r.tag, "nightly-good");
   }

   #[test]
   fn newest_nightly_can_be_on_a_later_page_and_blocks_fallback_if_broken() {
      let old = release("nightly-old", true, "2026-12-19T12:00:00Z");
      let mut newest = release("nightly-new", true, "2026-12-20T12:00:00Z");
      let fetch = |newest: &Value| {
         find_release(Channel::Nightly, |endpoint| match endpoint {
            "releases?per_page=30&page=1" => {
               let mut entries = vec![release("developer-other", true, "2027"); PAGE_SIZE - 1];
               entries.push(old.clone());
               Ok(Value::Array(entries))
            },
            "releases?per_page=30&page=2" => Ok(json!([newest])),
            _ => panic!("unexpected release page"),
         })
      };
      assert_eq!(fetch(&newest).unwrap().tag, "nightly-new");
      newest["assets"][0]["digest"] = Value::Null;
      assert!(fetch(&newest).is_err());
   }

   #[test]
   fn exact_tag_requires_a_matching_published_release() {
      for (tag, prerelease) in [
         ("developer-abc", true),
         ("nightly-abc", true),
         ("halocord-abc", false),
      ] {
         let found = find_tag(tag, |endpoint| {
            assert_eq!(endpoint, format!("releases/tags/{tag}"));
            Ok(release(tag, prerelease, "2026"))
         })
         .unwrap();
         assert_eq!(found.tag, tag);
         assert!(found.matches(b"test"));
      }
      assert!(
         find_tag("developer-../injected", |_| {
            panic!("bad tags must not be fetched")
         })
         .is_err()
      );
      assert!(find_tag("nightly-abc", |_| Ok(release("nightly-ABC", true, "2026"))).is_err());
      assert!(find_tag("nightly-abc", |_| Ok(release("nightly-abc", false, "2026"))).is_err());
      let mut draft = release("nightly-abc", true, "2026");
      draft["draft"] = json!(true);
      assert!(find_tag("nightly-abc", |_| Ok(draft)).is_err());
   }

   #[test]
   fn list_only_includes_installable_release_metadata_across_pages() {
      let mut missing_digest = release("developer-no-digest", true, "2026");
      missing_digest["assets"][0]["digest"] = Value::Null;
      let (releases, capped) = collect_releases(|endpoint| {
         match endpoint {
            "releases?per_page=30&page=1" => {
               let mut entries = vec![missing_digest.clone(); PAGE_SIZE - 1];
               entries.push(release("developer-ready", true, "2026"));
               Ok(Value::Array(entries))
            },
            "releases?per_page=30&page=2" => {
               Ok(json!([
                  release("nightly-ready", true, "2026"),
                  release("halocord-ready", false, "2026"),
                  release("nightly-wrong-channel", false, "2026"),
                  release("v0.7.0", false, "2026"),
               ]))
            },
            _ => panic!("unexpected release page"),
         }
      })
      .unwrap();
      assert!(!capped);
      assert_eq!(
         releases.iter().map(|r| r.tag.as_str()).collect::<Vec<_>>(),
         ["developer-ready", "nightly-ready", "halocord-ready"]
      );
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
      assert_eq!(
         select(&list[0], Channel::Stable).unwrap().tag,
         "halocord-abc"
      );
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
         assert!(
            select(&json!([older, invalid]), Channel::Developer).is_err(),
            "{key}"
         );
      }
      let mut invalid_tag = latest;
      invalid_tag["tag_name"] = json!("developer-../spoof");
      assert!(select(&json!([invalid_tag]), Channel::Developer).is_err());
   }
   #[test]
   fn installed_version_identifies_its_channel() {
      for (version, expected) in [
         ("2026.12.20.1200-abcdef123456", "Stable   2026.12.20.1200-abcdef123456"),
         (
            "2026.12.20.1200-abcdef123456-pre.42",
            "Nightly   2026.12.20.1200-abcdef123456-pre.42",
         ),
         (
            "2026.12.20.1200-abcdef123456-dev.42",
            "Developer   2026.12.20.1200-abcdef123456-dev.42",
         ),
         ("2026.12.14.1351-3317fb429-pre.1797256318", "Earlier build"),
         ("", "Earlier build"),
      ] {
         assert_eq!(describe(version), expected);
      }
   }
   #[test]
   fn malformed_metadata_is_never_labelled_stable_or_displayed() {
      for version in [
         "2026.12.20.1200-abc",
         "2026.12.20.1200-abcdef123456-dev.+3",
         "2026.12.20.1200-abcdef123456-pre.00000000000000000000001",
         "2026.12.20.1200-abcdef123456\nprivate text",
         "broken",
      ] {
         assert_eq!(describe(version), "Version unavailable");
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
