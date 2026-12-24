//! `cargo hcs <command>`: builds, packs and installs the HaloCord-Sunbird plugins.
//!
//! - `build [--dev] [plugin...]` packs every plugin (or the named ones) into `dist/`.
//! - `install [plugin...]` hot-loads them through HaloCord's debug shell when it runs,
//!   or copies them into Sunbird's plugin folder for its next start.
//! - `status` asks the debug shell whether Sunbird is up.
//! - `list` names the plugins.
//! - `readme [--check]` rebuilds the README's plugin list from each plugin's
//!   `[package.metadata.hcs]` (or `hcs.toml` for a script plugin); `--check` only
//!   reports plugins that have none.
//! - `changelog` moves the notes in `changes/*.md` into CHANGELOG.md under Unreleased.
//! - `index [--check] [plugin...]` writes the plugin repository's `dist/index.json`
//!   for Sunbird's catalog, with each built plugin's SHA-256; `--check` compares it
//!   with the one already there, and naming plugins writes just those.
//! - `parity [--check | --write] [plugin...]` compares each port with the source of the
//!   plugin it came from; `--check` fails when one fell further behind.
//!
//! Every program it starts runs without a window.

mod parity;

use std::{
   env,
   fs,
   io::{
      Read,
      Write,
   },
   net::{
      SocketAddr,
      TcpStream,
   },
   path::{
      Path,
      PathBuf,
   },
   process::{
      Command,
      ExitCode,
   },
   time::Duration,
};

/// HaloCord's own repository, which holds the plugin SDK and plugin-pack.
const SUNBIRD_GIT: &str = "https://github.com/DavidHiFi/HaloCordPhoenix";
/// The commit the plugins build against (tag `plugin-sdk`); plugin-pack comes from the same one.
const SUNBIRD_REV: &str = "801b5c0cab2ce4bfc9b5ef26d86707da17fe0e48";
const BINARYEN: &str = "version_134.a";
const SHELL: &str = "127.0.0.1:4242";

type Result<T = ()> = std::result::Result<T, String>;

fn main() -> ExitCode {
   let args: Vec<String> = env::args().skip(1).collect();
   let root = root();
   let outcome = match args.first().map(String::as_str) {
      Some("build") => build(&root, &args[1..]),
      Some("install") => install(&root, &args[1..]),
      Some("status") => status(),
      Some("readme") => readme(&root, args.get(1).is_some_and(|flag| flag == "--check")),
      Some("changelog") => changelog(&root),
      Some("index") => index(&root, &args[1..]),
      Some("parity") => parity::parity(&root, &args[1..]),
      Some("list") => plugins(&root, &[]).map(|found| {
         for plugin in found {
            println!("{}", name(&plugin));
         }
      }),
      _ => {
         eprintln!("usage: cargo hcs build [--dev] [plugin...] | install [plugin...] | status | list | readme [--check] | changelog | index [--check] [plugin...] | parity [--check | --write] [plugin...]");
         return ExitCode::from(2);
      },
   };
   match outcome {
      Ok(()) => ExitCode::SUCCESS,
      Err(why) => {
         eprintln!("hcs: {why}");
         ExitCode::FAILURE
      },
   }
}

fn root() -> PathBuf {
   Path::new(env!("CARGO_MANIFEST_DIR"))
      .ancestors()
      .nth(2)
      .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

fn name(dir: &Path) -> String {
   dir.file_name()
      .map(|name| name.to_string_lossy().into_owned())
      .unwrap_or_default()
}

/// Names in the `key = [ ... ]` list (`members` or `exclude`) of a workspace manifest.
fn list(manifest: &str, key: &str) -> Vec<String> {
   let Some(start) = manifest
      .match_indices(key)
      .map(|(at, _)| at)
      .find(|&at| (at == 0 || manifest[..at].ends_with('\n')) && manifest[at + key.len()..].trim_start().starts_with('='))
   else {
      return Vec::new();
   };
   let rest = &manifest[start..];
   let (Some(open), Some(close)) = (rest.find('['), rest.find(']')) else { return Vec::new() };
   rest[open + 1..close]
      .lines()
      .map(|line| line.split('#').next().unwrap_or_default())
      .flat_map(|line| line.split(','))
      .map(|item| item.trim().trim_matches('"').to_owned())
      .filter(|item| !item.is_empty())
      .collect()
}

/// The folders a member entry names: itself, or every folder its trailing `*` matches.
fn expand(dir: &Path, member: &str) -> Vec<PathBuf> {
   let Some(prefix) = member.strip_suffix('*') else { return vec![dir.join(member)] };
   fs::read_dir(dir)
      .map(|entries| {
         entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir() && name(path).starts_with(prefix))
            .collect()
      })
      .unwrap_or_default()
}

/// The Rust plugins listed in `plugins/Cargo.toml`, filtered to `wanted` when given.
fn plugins(root: &Path, wanted: &[String]) -> Result<Vec<PathBuf>> {
   let dir = root.join("plugins");
   let manifest = dir.join("Cargo.toml");
   let text = fs::read_to_string(&manifest).map_err(|err| format!("{}: {err}", manifest.display()))?;
   let excluded = list(&text, "exclude");
   let mut found: Vec<PathBuf> = list(&text, "members")
      .iter()
      .flat_map(|member| expand(&dir, member))
      .filter(|path| !excluded.contains(&name(path)))
      .filter(|path| path.join("Cargo.toml").is_file())
      .filter(|path| wanted.is_empty() || wanted.contains(&name(path)))
      .collect();
   found.sort();
   if let Some(missing) = wanted.iter().find(|want| !found.iter().any(|path| &name(path) == *want)) {
      return Err(format!("no plugin called {missing}"));
   }
   if found.is_empty() {
      return Err("no plugins found".to_owned());
   }
   Ok(found)
}

/// A command that opens no console window of its own.
fn quiet(program: impl AsRef<std::ffi::OsStr>) -> Command {
   #[cfg_attr(not(windows), allow(unused_mut))]
   let mut command = Command::new(program);
   #[cfg(windows)]
   {
      use std::os::windows::process::CommandExt;
      const CREATE_NO_WINDOW: u32 = 0x0800_0000;
      command.creation_flags(CREATE_NO_WINDOW);
   }
   command
}

fn run(command: &mut Command, what: &str) -> Result {
   let status = command.status().map_err(|err| format!("{what}: {err}"))?;
   if status.success() {
      Ok(())
   } else {
      Err(format!("{what} failed ({status})"))
   }
}

fn exe(name: &str) -> String {
   if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() }
}

fn on_path(program: &str) -> Option<PathBuf> {
   env::split_paths(&env::var_os("PATH")?)
      .map(|dir| dir.join(program))
      .find(|path| path.is_file())
}

/// plugin-pack from the pinned Sunbird commit, installed into `.tools` once.
fn plugin_pack(tools: &Path) -> Result<PathBuf> {
   let pack = tools.join("bin").join(exe("plugin-pack"));
   if pack.is_file() {
      return Ok(pack);
   }
   println!("hcs: installing plugin-pack from the pinned SDK revision {}", &SUNBIRD_REV[..7]);
   run(
      quiet("cargo")
         .env_remove("RUSTUP_TOOLCHAIN")
         .args(["install", "--locked", "--quiet", "--git", SUNBIRD_GIT])
         .args(["--rev", SUNBIRD_REV, "plugin-pack", "--root"])
         .arg(tools),
      "cargo install plugin-pack",
   )?;
   Ok(pack)
}

/// wasm-opt from `WASM_OPT`, the PATH, or a Binaryen release unpacked into `.tools`.
fn wasm_opt(tools: &Path) -> Result<PathBuf> {
   if let Some(set) = env::var_os("WASM_OPT") {
      return Ok(PathBuf::from(set));
   }
   if let Some(found) = on_path(&exe("wasm-opt")) {
      return Ok(found);
   }
   let local = tools.join(format!("binaryen-{BINARYEN}")).join("bin").join(exe("wasm-opt"));
   if local.is_file() {
      return Ok(local);
   }
   let platform = match (env::consts::OS, env::consts::ARCH) {
      ("windows", "x86_64") => "x86_64-windows",
      ("linux", "x86_64") => "x86_64-linux",
      ("linux", "aarch64") => "aarch64-linux",
      ("macos", "aarch64") => "arm64-macos",
      ("macos", "x86_64") => "x86_64-macos",
      (os, arch) => return Err(format!("no Binaryen download for {os} {arch}; set WASM_OPT")),
   };
   let file = format!("binaryen-{BINARYEN}-{platform}.tar.gz");
   let url = format!("https://github.com/WebAssembly/binaryen/releases/download/{BINARYEN}/{file}");
   println!("hcs: downloading Binaryen {BINARYEN}");
   fs::create_dir_all(tools).map_err(|err| err.to_string())?;
   let archive = tools.join(&file);
   run(quiet("curl").args(["-fsSL", "-o"]).arg(&archive).arg(&url), "curl")?;
   run(quiet("tar").arg("-xzf").arg(&archive).arg("-C").arg(tools), "tar")?;
   let _ = fs::remove_file(&archive);
   if local.is_file() { Ok(local) } else { Err(format!("{} missing after unpacking", local.display())) }
}

fn build(root: &Path, args: &[String]) -> Result {
   let dev = args.iter().any(|arg| arg == "--dev");
   let wanted: Vec<String> = args.iter().filter(|arg| !arg.starts_with("--")).cloned().collect();
   let found = plugins(root, &wanted)?;
   let tools = root.join(".tools");
   let pack = plugin_pack(&tools)?;
   let wasm_opt = wasm_opt(&tools)?;
   let dist = root.join("dist");
   fs::create_dir_all(&dist).map_err(|err| err.to_string())?;
   // Windows limits the whole command line to 32,767 UTF-16 code units.
   for batch in found.chunks(64) {
      let mut command = quiet(&pack);
      command
         .env_remove("RUSTUP_TOOLCHAIN")
         .env_remove("CARGO")
         .env_remove("CARGO_TARGET_DIR")
         .env("WASM_OPT", &wasm_opt);
      if dev {
         command.arg("--dev");
      }
      run(command.args(batch).arg("--out").arg(&dist), "plugin-pack")?;
   }
   for plugin in &found {
      let built = dist.join(format!("{}.wasm", name(plugin)));
      let size = fs::metadata(&built).map(|meta| meta.len()).unwrap_or(0);
      println!("hcs: {} {} KB", name(plugin), size.div_ceil(1024));
   }
   Ok(())
}

/// Sunbird's home beside Phoenix's data, where its plugins and debug shell token live.
/// Linux and macOS keep that data in `discord-phoenix` and `libdiscord` (or
/// `LIBDISCORD_DATA_DIR`), as Sunbird's `scripts/dev-linux.sh` and `dev-macos.sh` read it.
fn sunbird_home() -> Option<PathBuf> {
   if cfg!(windows) {
      let base = env::var_os("LOCALAPPDATA").map(PathBuf::from)?;
      return Some(base.join("DiscordPhoenix").join("sunbird"));
   }
   if let Some(set) = env::var_os("LIBDISCORD_DATA_DIR").filter(|set| !set.is_empty()) {
      return Some(PathBuf::from(set).join("sunbird"));
   }
   let home = env::var_os("HOME").map(PathBuf::from);
   let data = if cfg!(target_os = "macos") {
      home?.join("Library/Application Support/libdiscord")
   } else {
      env::var_os("XDG_DATA_HOME")
         .filter(|set| !set.is_empty())
         .map(PathBuf::from)
         .or_else(|| home.map(|home| home.join(".local/share")))?
         .join("discord-phoenix")
   };
   Some(data.join("sunbird"))
}

/// The debug shell's token, when Sunbird's developer shell is on. Never printed.
fn token() -> Option<String> {
   let text = fs::read_to_string(sunbird_home()?.join("debug-shell-token")).ok()?;
   let token = text.trim().to_owned();
   (!token.is_empty()).then_some(token)
}

/// One HTTP/1.1 request to the debug shell; returns the status code and body.
fn request(method: &str, path: &str, token: &str, body: &[u8]) -> Result<(u16, String)> {
   let addr: SocketAddr = SHELL.parse().map_err(|_| "bad shell address".to_owned())?;
   let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))
      .map_err(|err| format!("HaloCord's debug shell is not answering on {SHELL} ({err})"))?;
   stream.set_read_timeout(Some(Duration::from_secs(30))).map_err(|err| err.to_string())?;
   let head = format!(
      "{method} {path} HTTP/1.1\r\nHost: {SHELL}\r\nX-Sunbird-Token: {token}\r\nContent-Type: \
       application/wasm\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
      body.len()
   );
   stream.write_all(head.as_bytes()).map_err(|err| err.to_string())?;
   stream.write_all(body).map_err(|err| err.to_string())?;
   let mut reply = Vec::new();
   stream.read_to_end(&mut reply).map_err(|err| err.to_string())?;
   let reply = String::from_utf8_lossy(&reply);
   let code = reply
      .split_whitespace()
      .nth(1)
      .and_then(|code| code.parse().ok())
      .ok_or_else(|| "the debug shell sent no status".to_owned())?;
   let body = reply.split_once("\r\n\r\n").map_or("", |(_, body)| body).trim().to_owned();
   Ok((code, body))
}

fn install(root: &Path, args: &[String]) -> Result {
   let found = plugins(root, args)?;
   let dist = root.join("dist");
   let live = token();
   for plugin in &found {
      let name = name(plugin);
      let file = dist.join(format!("{name}.wasm"));
      let bytes = fs::read(&file)
         .map_err(|err| format!("{}: {err} (run `cargo hcs build` first)", file.display()))?;
      if let Some(token) = &live {
         match request("PUT", &format!("/plugins/{name}"), token, &bytes) {
            Ok((200..=299, _)) => {
               println!("hcs: {name} loaded into the running HaloCord client");
               continue;
            },
            Ok((code, body)) => return Err(format!("{name}: debug shell answered {code}: {body}")),
            Err(why) => println!("hcs: {why}; copying instead"),
         }
      }
      let home = sunbird_home().ok_or_else(|| "no HaloCord data folder on this system".to_owned())?;
      let folder = home.join("plugins");
      fs::create_dir_all(&folder).map_err(|err| err.to_string())?;
      fs::write(folder.join(format!("{name}.wasm")), &bytes).map_err(|err| err.to_string())?;
      println!("hcs: {name} copied; it loads the next time HaloCord starts");
   }
   Ok(())
}

fn status() -> Result {
   let token = token().ok_or_else(|| "the debug shell is off (no token file)".to_owned())?;
   let (code, body) = request("GET", "/health", &token, &[])?;
   println!("hcs: debug shell {code}: {body}");
   Ok(())
}

/// The README sections, in order. A plugin may name a new one; it goes after these.
const SECTIONS: &[&str] = &["Copy things", "Chat", "Voice", "Notifications", "People and servers", "Privacy", "Account tools", "Look", "Stream Deck"];
const ACCOUNT_NOTE: &str = "These act as you on your account.";
const LEGEND: &str = "One line each. *(off)* means it starts switched off: turn it on in **User Settings > HaloCord Settings > Plugins**.";
const OFF: &str = "Off at first.";
const START: &str = "<!-- plugins:start (made by `cargo hcs readme` from each plugin's [package.metadata.hcs]; edit those, not this list) -->";
const END: &str = "<!-- plugins:end -->";

/// The quoted value of `key = "..."` or `key = '''...'''` in a manifest.
fn value(manifest: &str, key: &str) -> Option<String> {
   let mut from = 0;
   for line in manifest.split_inclusive('\n') {
      if line.trim_start().strip_prefix(key).is_some_and(|rest| rest.trim_start().starts_with('=')) {
         break;
      }
      from += line.len();
   }
   let rest = manifest.get(from..)?.split_once('=')?.1.trim_start();
   for quote in ["'''", "\"", "'"] {
      if let Some(body) = rest.strip_prefix(quote) {
         return body.find(quote).map(|end| body[..end].trim().to_owned());
      }
   }
   None
}

/// A plugin's (section, README line).
type Blurb = (String, String);

/// Each plugin folder's blurb for the README, and the folders that have none.
///
/// Script plugins sit in the workspace `exclude` list so they are not crates,
/// and they still appear here. A Rust plugin in that list is kept in the tree
/// and is not offered (Halo Engine is Linux-only).
fn blurbs(root: &Path) -> Result<(Vec<Blurb>, Vec<String>)> {
   let dir = root.join("plugins");
   let excluded = list(
      &fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default(),
      "exclude",
   );
   let entries = fs::read_dir(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
   let (mut found, mut missing) = (Vec::new(), Vec::new());
   for path in entries.flatten().map(|entry| entry.path()).filter(|path| name(path).starts_with("hc-")) {
      let plugin = name(&path);
      if excluded.contains(&plugin) && !path.join(format!("{plugin}.js")).is_file() {
         continue;
      }
      let text = ["Cargo.toml", "hcs.toml"]
         .iter()
         .filter_map(|file| fs::read_to_string(path.join(file)).ok())
         .collect::<Vec<_>>()
         .join("\n");
      match (value(&text, "section"), value(&text, "blurb")) {
         (Some(section), Some(blurb)) => found.push((section, blurb)),
         _ if text.is_empty() => {},
         _ => missing.push(name(&path)),
      }
   }
   missing.sort();
   Ok((found, missing))
}

/// One plugin's README line: a capital after the name, and a trailing "Off at first." shortened to *(off)*.
fn short_line(blurb: &str) -> String {
   let blurb = blurb.trim();
   let (text, off) = match blurb.strip_suffix(OFF) {
      Some(rest) => (rest.trim_end(), true),
      None => (blurb, false),
   };
   let mut line = text.to_owned();
   if let Some(at) = line.find(":** ").map(|at| at + 4)
      && let Some(first) = line[at..].chars().next()
      && first.is_ascii_lowercase()
   {
      line.replace_range(at..at + 1, &first.to_ascii_uppercase().to_string());
   }
   if off {
      line.push_str(" *(off)*");
   }
   line
}

/// The README's plugin list, folded into one details block, grouped by section and sorted inside each one.
fn feature_list(mut found: Vec<Blurb>) -> String {
   let rank = |section: &str| SECTIONS.iter().position(|known| *known == section).unwrap_or(SECTIONS.len());
   found.sort_by(|a, b| (rank(&a.0), &a.0, a.1.to_lowercase()).cmp(&(rank(&b.0), &b.0, b.1.to_lowercase())));
   let mut out = format!(
      "{START}\n\n<details>\n<summary><b>Every plugin ({})</b></summary>\n\n<br>\n\n{LEGEND}\n",
      found.len()
   );
   let mut current = None;
   for (section, blurb) in &found {
      if current != Some(section) {
         out.push_str(&format!("\n**{section}**\n\n"));
         if section == "Account tools" {
            out.push_str(&format!("{ACCOUNT_NOTE}\n\n"));
         }
         current = Some(section);
      }
      out.push_str(&format!("- {}\n", short_line(blurb)));
   }
   out.push_str(&format!("\n</details>\n\n{END}"));
   out
}

fn readme(root: &Path, check: bool) -> Result {
   let (found, missing) = blurbs(root)?;
   if !missing.is_empty() {
      return Err(format!(
         "no [package.metadata.hcs] section and blurb in: {} (see AGENTS.md)",
         missing.join(", ")
      ));
   }
   if check {
      println!("hcs: {} plugins have a README line", found.len());
      return Ok(());
   }
   let path = root.join("README.md");
   let text = fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
   let (Some(start), Some(end)) = (text.find("<!-- plugins:start"), text.find(END)) else {
      return Err("README.md has no plugins:start and plugins:end markers".to_owned());
   };
   let updated = format!("{}{}{}", &text[..start], feature_list(found), &text[end + END.len()..]);
   if updated != text {
      fs::write(&path, updated).map_err(|err| format!("{}: {err}", path.display()))?;
      println!("hcs: README.md plugin list rebuilt");
   }
   Ok(())
}

fn changelog(root: &Path) -> Result {
   let dir = root.join("changes");
   let mut notes: Vec<PathBuf> = fs::read_dir(&dir)
      .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
      .unwrap_or_default();
   notes.retain(|path| path.extension().is_some_and(|ext| ext == "md") && name(path) != "README.md");
   if notes.is_empty() {
      return Ok(());
   }
   notes.sort();
   let lines: String = notes
      .iter()
      .filter_map(|path| fs::read_to_string(path).ok())
      .flat_map(|text| text.lines().map(str::trim_end).filter(|line| !line.is_empty()).map(str::to_owned).collect::<Vec<_>>())
      .map(|line| format!("{line}\n"))
      .collect();
   let path = root.join("CHANGELOG.md");
   let text = fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
   let heading = text.find("## Unreleased").ok_or("CHANGELOG.md has no Unreleased heading")?;
   let after = text[heading..].find('\n').map_or(text.len(), |end| heading + end + 1);
   let at = after + (text[after..].len() - text[after..].trim_start().len());
   fs::write(&path, format!("{}{lines}{}", &text[..at], &text[at..])).map_err(|err| format!("{}: {err}", path.display()))?;
   for note in &notes {
      fs::remove_file(note).map_err(|err| format!("{}: {err}", note.display()))?;
   }
   println!("hcs: {} change notes moved into CHANGELOG.md", notes.len());
   Ok(())
}

/// The index Sunbird's catalog reads from the `catalog` branch, and the
/// plugins it lists beside it.
const INDEX_FILE: &str = "index.json";

/// One plugin as the catalog index lists it.
struct IndexEntry {
   name:        String,
   title:       String,
   description: String,
   source:      String,
   developer:   String,
   platform:    Option<Vec<String>>,
   format:      &'static str,
   sha256:      String,
}

/// One catalog entry from a plugin's manifest text: its human name from the
/// blurb's `**Name:**` (else its id tidied up), where it was ported from and
/// who wrote the original, both from `[package.metadata.hcs]`.
fn index_entry(
   name: String,
   manifest: &str,
   platform: Option<Vec<String>>,
   format: &'static str,
   sha256: String,
) -> IndexEntry {
   let blurb = value(manifest, "blurb").unwrap_or_default();
   IndexEntry {
      title: title_of(&name, &blurb),
      name,
      description: describe(&blurb),
      source: value(manifest, "source").unwrap_or_default(),
      developer: value(manifest, "developer").unwrap_or_default(),
      platform,
      format,
      sha256,
   }
}

/// A blurb's leading `**Name:**` as a plain title, or the plugin id without
/// its `hc-` and dashes when the blurb has none.
fn title_of(name: &str, blurb: &str) -> String {
   let trimmed = blurb.trim();
   if let Some(rest) = trimmed.strip_prefix("**")
      && let Some(end) = rest.find(":**")
   {
      return plain(rest[..end].trim()).trim().to_owned();
   }
   name.strip_prefix("hc-")
      .unwrap_or(name)
      .split('-')
      .map(|word| {
         let mut chars = word.chars();
         match chars.next() {
            Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
            None => String::new(),
         }
      })
      .collect::<Vec<_>>()
      .join(" ")
}

/// Writes `dist/index.json` for Sunbird's catalog, staging the script plugins
/// in `dist/` too, or with `--check` only verifies the index already there
/// lists every built plugin with its current hash. Naming plugins writes an
/// index of just those, so the generator can be tried without building all.
fn index(root: &Path, args: &[String]) -> Result {
   let check = args.iter().any(|arg| arg == "--check");
   let wanted: Vec<String> = args.iter().filter(|arg| !arg.starts_with("--")).cloned().collect();
   if check && !wanted.is_empty() {
      return Err("index --check compares the whole index; leave the plugin names out".to_owned());
   }
   let dist = root.join("dist");
   let built = plugins(root, &[])?
      .into_iter()
      .filter(|plugin| wanted.is_empty() || wanted.contains(&name(plugin)))
      .collect::<Vec<_>>();
   let mut entries = Vec::new();
   for plugin in &built {
      let name = name(plugin);
      let wasm = dist.join(format!("{name}.wasm"));
      let bytes = fs::read(&wasm)
         .map_err(|err| format!("{}: {err} (run `cargo hcs build` first)", wasm.display()))?;
      let manifest = ["Cargo.toml", "hcs.toml"]
         .iter()
         .filter_map(|file| fs::read_to_string(plugin.join(file)).ok())
         .collect::<Vec<_>>()
         .join("\n");
      entries.push(index_entry(
         name,
         &manifest,
         declared_platform(plugin),
         "wasm",
         sha256(&bytes),
      ));
   }
   for (folder, manifest) in plugin_folders(root) {
      let name = name(&folder);
      if !wanted.is_empty() && !wanted.contains(&name) {
         continue;
      }
      if built.iter().any(|plugin| self::name(plugin) == name) {
         continue;
      }
      let source = folder.join(format!("{name}.js"));
      let Ok(text) = fs::read_to_string(&source) else { continue };
      let served = dist.join(format!("{name}.js"));
      if check {
         if let Ok(published) = fs::read_to_string(&served)
            && published != text
         {
            return Err(format!("{} is out of date; run `cargo hcs index`", served.display()));
         }
      } else {
         fs::write(&served, &text).map_err(|err| format!("{}: {err}", served.display()))?;
      }
      entries.push(index_entry(
         name,
         &manifest,
         None,
         "js",
         sha256(text.as_bytes()),
      ));
   }
   entries.sort_by(|a, b| a.name.cmp(&b.name));
   if let Some(missing) = wanted.iter().find(|want| !entries.iter().any(|entry| &entry.name == *want)) {
      return Err(format!("no plugin called {missing}"));
   }
   if let Some(entry) = entries.iter().find(|entry| entry.description.is_empty()) {
      return Err(format!(
         "{} has no [package.metadata.hcs] blurb, which the catalog shows",
         entry.name
      ));
   }
   if let Some(entry) = entries
      .iter()
      .find(|entry| entry.source.is_empty() || entry.developer.is_empty())
   {
      return Err(format!(
         "{} has no source and developer in [package.metadata.hcs], which the catalog filters by",
         entry.name
      ));
   }
   let text = index_json(&entries);
   let path = dist.join(INDEX_FILE);
   if check {
      let there = fs::read_to_string(&path)
         .map_err(|err| format!("{}: {err} (run `cargo hcs index` first)", path.display()))?;
      if there != text {
         return Err(format!("{} does not match the plugins; run `cargo hcs index`", path.display()));
      }
      println!("hcs: {} is current with {} plugins", path.display(), entries.len());
      return Ok(());
   }
   fs::write(&path, &text).map_err(|err| format!("{}: {err}", path.display()))?;
   println!("hcs: {} lists {} plugins", path.display(), entries.len());
   Ok(())
}

/// Every `hc-*` folder in `plugins/`, with its manifest text. Rust and script
/// plugins alike, since the catalog serves both.
fn plugin_folders(root: &Path) -> Vec<(PathBuf, String)> {
   let dir = root.join("plugins");
   let Ok(entries) = fs::read_dir(&dir) else { return Vec::new() };
   let mut found = entries
      .flatten()
      .map(|entry| entry.path())
      .filter(|path| path.is_dir() && name(path).starts_with("hc-"))
      .map(|path| {
         let text = ["Cargo.toml", "hcs.toml"]
            .iter()
            .filter_map(|file| fs::read_to_string(path.join(file)).ok())
            .collect::<Vec<_>>()
            .join("\n");
         (path, text)
      })
      .collect::<Vec<_>>();
   found.sort_by(|a, b| a.0.cmp(&b.0));
   found
}

/// A README blurb as the catalog shows it: without its leading `**Name:**`
/// and with markdown links reduced to their text, since the catalog is plain.
fn describe(blurb: &str) -> String {
   let trimmed = blurb.trim();
   let text = if let Some(rest) = trimmed.strip_prefix("**")
      && let Some(end) = rest.find(":**")
   {
      &rest[end + 3..]
   } else {
      trimmed
   };
   plain(text.trim()).trim().to_owned()
}

/// `text` with every `[label](target)` reduced to `label`.
fn plain(text: &str) -> String {
   let mut out = String::new();
   let mut rest = text;
   while let Some(open) = rest.find('[') {
      let Some((label, tail)) = rest[open + 1..].split_once("](") else { break };
      let Some((_, tail)) = tail.split_once(')') else { break };
      out.push_str(&rest[..open]);
      out.push_str(label);
      rest = tail;
   }
   out.push_str(rest);
   out
}

/// The index as JSON, one plugin per line block, in name order.
fn index_json(entries: &[IndexEntry]) -> String {
   let mut out = String::from("[\n");
   for (position, entry) in entries.iter().enumerate() {
      out.push_str("   {\n");
      out.push_str(&format!("      \"name\": {},\n", json_string(&entry.name)));
      if !entry.title.is_empty() {
         out.push_str(&format!("      \"title\": {},\n", json_string(&entry.title)));
      }
      out.push_str(&format!("      \"description\": {},\n", json_string(&entry.description)));
      if !entry.source.is_empty() {
         out.push_str(&format!("      \"source\": {},\n", json_string(&entry.source)));
      }
      if !entry.developer.is_empty() {
         out.push_str(&format!("      \"developer\": {},\n", json_string(&entry.developer)));
      }
      if let Some(platform) = &entry.platform {
         let values = platform.iter().map(|value| json_string(value)).collect::<Vec<_>>().join(", ");
         out.push_str(&format!("      \"platform\": [{values}],\n"));
      }
      out.push_str(&format!("      \"format\": \"{}\",\n", entry.format));
      out.push_str(&format!(
         "      \"url\": {},\n",
         json_string(&format!("{}.{}", entry.name, entry.format))
      ));
      out.push_str(&format!("      \"sha256\": \"{}\"\n", entry.sha256));
      out.push_str(if position + 1 == entries.len() { "   }\n" } else { "   },\n" });
   }
   out.push(']');
   out
}

/// `text` as a JSON string, quotes and control characters escaped.
fn json_string(text: &str) -> String {
   let mut out = String::from("\"");
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if ch < ' ' => out.push_str(&format!("\\u{:04x}", ch as u32)),
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

/// The platform a plugin's manifest declares, from its
/// `#[sunbird_sdk::plugin(...)]` attribute. None means every platform, which
/// the index leaves out.
fn declared_platform(plugin: &Path) -> Option<Vec<String>> {
   let text = fs::read_to_string(plugin.join("src").join("lib.rs")).ok()?;
   let marker = "#[sunbird_sdk::plugin(";
   let start = text.find(marker)? + marker.len();
   platform_list(&text[start..])
}

/// The `platform:` value in an attribute body, if it has one.
fn platform_list(body: &str) -> Option<Vec<String>> {
   let bytes = body.as_bytes();
   let (mut depth, mut at) = (0usize, 0usize);
   while at < bytes.len() {
      match bytes[at] {
         b'"' => at = string_end(bytes, at)?,
         b'(' | b'[' | b'{' => {
            depth += 1;
            at += 1;
         },
         b')' | b']' | b'}' => {
            if depth == 0 {
               return None;
            }
            depth -= 1;
            at += 1;
         },
         _ if depth == 0 && bytes[at..].starts_with(b"platform") => {
            let mut key = at + "platform".len();
            while key < bytes.len() && bytes[key].is_ascii_whitespace() {
               key += 1;
            }
            if bytes.get(key) == Some(&b':') {
               return platform_value(&bytes[key + 1..]);
            }
            at = key;
         },
         _ => at += 1,
      }
   }
   None
}

/// Just past the string literal that opens at `open`, escapes included.
fn string_end(bytes: &[u8], open: usize) -> Option<usize> {
   let mut at = open + 1;
   while at < bytes.len() {
      match bytes[at] {
         b'\\' => at += 2,
         b'"' => return Some(at + 1),
         _ => at += 1,
      }
   }
   None
}

/// `"desktop"` or `["desktop", "android"]` after `platform:`.
fn platform_value(bytes: &[u8]) -> Option<Vec<String>> {
   let mut at = 0;
   while at < bytes.len() && bytes[at].is_ascii_whitespace() {
      at += 1;
   }
   let mut values = Vec::new();
   if bytes.get(at) == Some(&b'[') {
      at += 1;
      loop {
         while at < bytes.len() && (bytes[at].is_ascii_whitespace() || bytes[at] == b',') {
            at += 1;
         }
         match bytes.get(at) {
            Some(b']') => return Some(values),
            Some(b'"') => {
               let end = string_end(bytes, at)?;
               values.push(String::from_utf8_lossy(&bytes[at + 1..end - 1]).into_owned());
               at = end;
            },
            _ => return None,
         }
      }
   }
   (bytes.get(at) == Some(&b'"')).then(|| {
      string_end(bytes, at)
         .map(|end| vec![String::from_utf8_lossy(&bytes[at + 1..end - 1]).into_owned()])
   })?
}

/// SHA-256's round constants (FIPS 180-4).
const SHA256_K: [u32; 64] = [
   0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4,
   0xab1c_5ed5, 0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe,
   0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f,
   0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da, 0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7,
   0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc,
   0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b,
   0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070, 0x19a4_c116,
   0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
   0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7,
   0xc671_78f2,
];

/// SHA-256 of `bytes`, lowercase hex, which the index's `sha256` field is.
fn sha256(bytes: &[u8]) -> String {
   let mut state: [u32; 8] = [
      0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a, 0x510e_527f, 0x9b05_688c, 0x1f83_d9ab,
      0x5be0_cd19,
   ];
   let mut message = bytes.to_vec();
   message.push(0x80);
   while message.len() % 64 != 56 {
      message.push(0);
   }
   message.extend_from_slice(&((bytes.len() as u64) * 8).to_be_bytes());
   for chunk in message.as_chunks::<64>().0 {
      let mut w = [0u32; 64];
      for (word, bytes) in w.iter_mut().zip(chunk.as_chunks::<4>().0) {
         *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
      }
      for i in 16..64 {
         let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
         let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
         w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
      }
      let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
      for (&k, &word) in SHA256_K.iter().zip(w.iter()) {
         let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
         let choice = (e & f) ^ (!e & g);
         let t1 = h
            .wrapping_add(s1)
            .wrapping_add(choice)
            .wrapping_add(k)
            .wrapping_add(word);
         let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
         let majority = (a & b) ^ (a & c) ^ (b & c);
         let t2 = s0.wrapping_add(majority);
         h = g;
         g = f;
         f = e;
         e = d.wrapping_add(t1);
         d = c;
         c = b;
         b = a;
         a = t1.wrapping_add(t2);
      }
      for (state, value) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
         *state = state.wrapping_add(value);
      }
   }
   state.iter().map(|word| format!("{word:08x}")).collect()
}

#[cfg(test)]
mod tests {
   use super::{
      blurbs,
      describe,
      feature_list,
      index,
      index_json,
      list,
      platform_list,
      sha256,
      short_line,
      value,
      IndexEntry,
   };

   #[test]
   fn reads_the_member_list() {
      let manifest = "[workspace]\n# note\nmembers  = [\n   \"hc-a\",\n   \"hc-b\", # comment\n]\nresolver = \"3\"\n";
      assert_eq!(list(manifest, "members"), ["hc-a", "hc-b"]);
      assert_eq!(list("members = [\"hc-a\", \"hc-b\"]", "members"), ["hc-a", "hc-b"]);
      assert!(list("[workspace]", "members").is_empty());
   }

   #[test]
   fn reads_exclude_and_skips_comments() {
      let manifest = "# members and exclude are lists\nmembers = [ \"hc-*\" ]\nexclude = [ \"hc-deck\" ]\n";
      assert_eq!(list(manifest, "members"), ["hc-*"]);
      assert_eq!(list(manifest, "exclude"), ["hc-deck"]);
   }

   #[test]
   fn reads_quoted_values() {
      let manifest = "[package.metadata.hcs]\nsection = \"Chat\"\nblurb   = \'\'\'**A:** it\'s \"quoted\".\'\'\'\n";
      assert_eq!(value(manifest, "section").as_deref(), Some("Chat"));
      assert_eq!(value(manifest, "blurb").as_deref(), Some("**A:** it\'s \"quoted\"."));
      assert_eq!(value(manifest, "missing"), None);
   }

   #[test]
   fn reads_values_with_windows_line_ends() {
      let manifest = "[package]\r\nname = \"hc-a\"\r\n[package.metadata.hcs]\r\nsection = \"Voice\"\r\n";
      assert_eq!(value(manifest, "section").as_deref(), Some("Voice"));
   }

   #[test]
   fn groups_in_section_order() {
      let list = feature_list(vec![
         ("Look".into(), "**Z:** z".into()),
         ("Chat".into(), "**B:** b".into()),
         ("Chat".into(), "**a:** a".into()),
      ]);
      let chat = list.find("**Chat**").unwrap();
      let look = list.find("**Look**").unwrap();
      assert!(chat < look);
      assert!(list.find("**a:**").unwrap() < list.find("**B:**").unwrap());
      assert!(list.contains("<summary><b>Every plugin (3)</b></summary>"));
      assert!(list.find("<details>").unwrap() < chat && list.rfind("</details>").unwrap() > look);
   }

   #[test]
   fn shortens_each_line() {
      assert_eq!(short_line("**A:** does a thing. Off at first."), "**A:** Does a thing. *(off)*");
      assert_eq!(short_line("**B:** `/b` does b."), "**B:** `/b` does b.");
   }

   #[test]
   fn hashes_like_sha256() {
      assert_eq!(
         sha256(b""),
         "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
      );
      assert_eq!(
         sha256(b"abc"),
         "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
      );
      assert_eq!(sha256(&[0u8; 1000]).len(), 64);
   }

   #[test]
   fn reads_the_declared_platform() {
      assert_eq!(
         platform_list("platform: \"desktop\", settings: Options"),
         Some(vec!["desktop".to_owned()])
      );
      assert_eq!(
         platform_list("grants: [voice], platform: [\"desktop\", \"android\"], version: \"1\""),
         Some(vec!["desktop".to_owned(), "android".to_owned()])
      );
      assert_eq!(platform_list("description: \"platform: not a key\""), None);
      assert_eq!(platform_list("settings: Options"), None);
      // The attribute ends at its own closing bracket.
      assert_eq!(platform_list("settings: Options) Platform::Windows"), None);
   }

   #[test]
   fn describes_without_the_name() {
      assert_eq!(
         describe("**Avatar Grabber:** /avatar gives the full-size picture."),
         "/avatar gives the full-size picture."
      );
      assert_eq!(describe("Plain words."), "Plain words.");
      assert_eq!(
         describe("**Ignore Activities:** Hides things. [How to add it](plugins/x/README.md)."),
         "Hides things. How to add it."
      );
      assert_eq!(describe("  "), "");
   }

   #[test]
   fn writes_the_index_json() {
      let entries = vec![
         IndexEntry {
            name:        "hc-a".to_owned(),
            title:       "A".to_owned(),
            description: "Says \"hi\".".to_owned(),
            source:      "Vencord".to_owned(),
            developer:   "zt".to_owned(),
            platform:    Some(vec!["desktop".to_owned()]),
            format:      "wasm",
            sha256:      "ab".repeat(32),
         },
         IndexEntry {
            name:        "hc-b".to_owned(),
            title:       "B".to_owned(),
            description: "Quiet.".to_owned(),
            source:      "HaloCord".to_owned(),
            developer:   "DavidHiFi".to_owned(),
            platform:    None,
            format:      "js",
            sha256:      "cd".repeat(32),
         },
      ];
      let expected = format!(
         "[\n   {{\n      \"name\": \"hc-a\",\n      \"title\": \"A\",\n      \
          \"description\": \"Says \\\"hi\\\".\",\n      \"source\": \"Vencord\",\n      \
          \"developer\": \"zt\",\n      \"platform\": [\"desktop\"],\n      \"format\": \"wasm\",\n      \
          \"url\": \"hc-a.wasm\",\n      \"sha256\": \"{}\"\n   }},\n   {{\n      \"name\": \"hc-b\",\n      \
          \"title\": \"B\",\n      \"description\": \"Quiet.\",\n      \"source\": \"HaloCord\",\n      \
          \"developer\": \"DavidHiFi\",\n      \"format\": \"js\",\n      \"url\": \"hc-b.js\",\n      \
          \"sha256\": \"{}\"\n   }}\n]",
         "ab".repeat(32),
         "cd".repeat(32)
      );
      assert_eq!(index_json(&entries), expected);
   }

   #[test]
   fn writes_the_index_for_rust_and_script_plugins() {
      let root = std::env::temp_dir().join(format!("hcs-index-{}", std::process::id()));
      let _ = std::fs::remove_dir_all(&root);
      let plugins = root.join("plugins");
      std::fs::create_dir_all(plugins.join("hc-a")).unwrap();
      std::fs::create_dir_all(plugins.join("hc-b")).unwrap();
      std::fs::create_dir_all(root.join("dist")).unwrap();
      std::fs::write(
         plugins.join("Cargo.toml"),
         "[workspace]\nmembers = [\"hc-*\"]\nexclude = [\"hc-b\"]\n",
      )
      .unwrap();
      std::fs::write(
         plugins.join("hc-a").join("Cargo.toml"),
         "[package.metadata.hcs]\nsection = \"Chat\"\nblurb = '''**A:** Does a.'''\nsource = \"Vencord\"\ndeveloper = \"zt\"\n",
      )
      .unwrap();
      std::fs::write(
         plugins.join("hc-b").join("hcs.toml"),
         "[hcs]\nblurb = '''**B:** Does b.'''\nsource = \"HaloCord\"\ndeveloper = \"DavidHiFi\"\n",
      )
      .unwrap();
      std::fs::write(plugins.join("hc-b").join("hc-b.js"), "// @description Does b\n").unwrap();
      std::fs::write(root.join("dist").join("hc-a.wasm"), b"\0asm").unwrap();
      index(&root, &[]).unwrap();
      let text = std::fs::read_to_string(root.join("dist").join("index.json")).unwrap();
      assert!(text.contains("\"name\": \"hc-a\""));
      assert!(text.contains("\"title\": \"A\""));
      assert!(text.contains("\"source\": \"Vencord\""));
      assert!(text.contains("\"developer\": \"zt\""));
      assert!(text.contains("\"description\": \"Does a.\""));
      assert!(text.contains("\"format\": \"js\""));
      assert!(text.contains("\"url\": \"hc-b.js\""));
      assert_eq!(
         std::fs::read_to_string(root.join("dist").join("hc-b.js")).unwrap(),
         "// @description Does b\n"
      );
      // A named plugin writes an index of just that plugin.
      index(&root, &["hc-a".to_owned()]).unwrap();
      let sample = std::fs::read_to_string(root.join("dist").join("index.json")).unwrap();
      assert!(sample.contains("\"name\": \"hc-a\""));
      assert!(!sample.contains("\"name\": \"hc-b\""));
      assert!(index(&root, &["hc-nope".to_owned()]).is_err());
      assert!(index(&root, &["--check".to_owned(), "hc-a".to_owned()]).is_err());
      index(&root, &[]).unwrap();
      index(&root, &["--check".to_owned()]).unwrap();
      std::fs::write(root.join("dist").join("hc-a.wasm"), b"\0asm\0").unwrap();
      assert!(index(&root, &["--check".to_owned()]).is_err());
      std::fs::remove_dir_all(&root).unwrap();
   }

   #[test]
   fn readme_skips_an_excluded_rust_plugin_and_keeps_script_plugins() {
      let root = std::env::temp_dir().join(format!("hcs-blurbs-{}", std::process::id()));
      let _ = std::fs::remove_dir_all(&root);
      let plugins = root.join("plugins");
      std::fs::create_dir_all(plugins.join("hc-engine")).unwrap();
      std::fs::create_dir_all(plugins.join("hc-script")).unwrap();
      std::fs::create_dir_all(plugins.join("hc-kept")).unwrap();
      std::fs::write(
         plugins.join("Cargo.toml"),
         "[workspace]\nmembers = [\"hc-*\"]\nexclude = [\"hc-engine\", \"hc-script\"]\n",
      )
      .unwrap();
      std::fs::write(
         plugins.join("hc-engine").join("Cargo.toml"),
         "[package.metadata.hcs]\nsection = \"Voice\"\nblurb = '''**Engine:** Linux only.'''\n",
      )
      .unwrap();
      std::fs::write(
         plugins.join("hc-script").join("hcs.toml"),
         "section = \"Chat\"\nblurb = '''**Script:** A button.'''\n",
      )
      .unwrap();
      std::fs::write(plugins.join("hc-script").join("hc-script.js"), "// plugin\n").unwrap();
      std::fs::write(
         plugins.join("hc-kept").join("Cargo.toml"),
         "[package.metadata.hcs]\nsection = \"Voice\"\nblurb = '''**Kept:** Stays.'''\n",
      )
      .unwrap();
      let (found, missing) = blurbs(&root).unwrap();
      let lines = found
         .iter()
         .map(|(_, line)| line.as_str())
         .collect::<Vec<_>>();
      assert!(lines.iter().any(|line| line.contains("Kept")));
      assert!(lines.iter().any(|line| line.contains("Script")));
      assert!(!lines.iter().any(|line| line.contains("Engine")));
      assert!(missing.is_empty());
      std::fs::remove_dir_all(&root).unwrap();
   }
}
