mod logic;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::HashSet,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::Verdict;
use sunbird::plugin::{
   discord::get,
   entities::Message,
   http::{
      FetchError,
      Method,
      Request,
      fetch,
   },
   host::now,
   json::Value as Json,
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      MessageAction,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_message_action,
      copy,
      open_dialog,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Size {
   #[choice(value = "small", label = "Small")]
   Small,
   #[choice(value = "medium", label = "Medium")]
   Medium,
   #[choice(value = "large", label = "Large")]
   Large,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Row name",
      description = "What the row in a message's menu is called",
      default = "Check links"
   )]
   label:        String,
   #[setting(
      key = "mostLinks",
      title = "Most links per check",
      description = "How many links and files one check looks at, from 1 to 20",
      default = 5.0
   )]
   most:         f64,
   #[setting(
      key = "fishFish",
      title = "Phishing list (FishFish)",
      description = "Look the site up on FishFish's free list of known scam domains",
      default = true
   )]
   fishfish:     bool,
   #[setting(
      key = "certificates",
      title = "Site age (crt.sh)",
      description = "How long the site has had certificates. Brand new sites are a warning sign",
      default = true
   )]
   certificates: bool,
   #[setting(
      key = "wayback",
      title = "Archive history (Wayback Machine)",
      description = "See when the Wayback Machine first saved the site",
      default = true
   )]
   wayback:      bool,
   #[setting(
      key = "sucuri",
      title = "Site scan (Sucuri SiteCheck)",
      description = "Ask Sucuri's free scanner for its grade, malware finds and blocklists",
      default = true
   )]
   sucuri:       bool,
   #[setting(
      key = "invites",
      title = "Server invites",
      description = "For Discord invite links, show the server's name, size and badges",
      default = true
   )]
   invites:      bool,
   #[setting(
      key = "virusTotalKey",
      title = "VirusTotal key",
      description = "Your own free VirusTotal key. While empty, VirusTotal is skipped",
      default = "",
      secret
   )]
   vt_key:       String,
   #[setting(
      key = "checkFiles",
      title = "Check attached files",
      description = "Look files up on VirusTotal by fingerprint, never uploading. Needs the key",
      default = true
   )]
   files:        bool,
   #[setting(
      key = "maxFileMb",
      title = "Largest file to fingerprint (MB)",
      description = "Bigger files are skipped, from 1 to 100",
      default = 25.0
   )]
   max_file_mb:  f64,
   #[setting(
      key = "size",
      title = "Window size",
      description = "How big the results window opens",
      default = Size::Medium
   )]
   size:         Size,
   #[setting(
      key = "colours",
      title = "Colour the results",
      description = "Show results in green, orange and red",
      default = true
   )]
   colours:      bool,
}

const ROW: u32 = 1;
const ROOT: u32 = 2;
const CLOSE: u32 = 3;
const COPY: u32 = 4;
const QUIET: u32 = 5;

const HOUR_MS: u64 = 3_600_000;
const AGENT: &str = "HaloCord-VAnalyzer";
const GREEN: u32 = 0x3b_a5_5c;
const ORANGE: u32 = 0xfa_a6_1a;
const RED: u32 = 0xed_42_45;
const SHIELD: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" \
   fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" \
   stroke-linejoin=\"round\"><path d=\"M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z\"/>\
   <path d=\"m9 12 2 2 4-4\"/></svg>";

enum Target {
   Link(String),
   File { name: String, url: String },
}

struct Shown {
   _dialog:  Mounted,
   summary:  Node,
   sections: Vec<Node>,
   report:   Vec<String>,
   worst:    Verdict,
}

thread_local! {
   static ROW_HANDLE: RefCell<Option<Action>> = const { RefCell::new(None) };
   static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
   static RUN: Cell<u32> = const { Cell::new(0) };
   static PHISH: RefCell<Option<(u64, HashSet<String>)>> = const { RefCell::new(None) };
}

fn text(value: &str, style: TextStyle, color: Option<u32>) -> Component {
   Component::Text(Text { value: value.to_owned(), style, color })
}

fn stack(gap: Space) -> Stack {
   Stack { gap, align: Align::Stretch, wrap: false }
}

fn button(label: &str, style: ButtonStyle) -> Component {
   Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   })
}

fn why(err: &FetchError) -> String {
   match err {
      FetchError::BadUrl => "the address was not valid".to_owned(),
      FetchError::Timeout => "no answer in time".to_owned(),
      FetchError::TooLarge => "the answer was too big".to_owned(),
      FetchError::Network(reason) => reason.clone(),
   }
}

fn colour(verdict: Verdict) -> Option<u32> {
   if !Options::load().colours {
      return None;
   }
   match verdict {
      Verdict::Good => Some(GREEN),
      Verdict::Warn => Some(ORANGE),
      Verdict::Danger => Some(RED),
      Verdict::Info | Verdict::Unknown => None,
   }
}

fn add_row(label: String) -> Result<(), String> {
   ROW_HANDLE.with_borrow_mut(|row| *row = None);
   let row = MessageAction {
      row:         Choice { label, icon: Some(Icon::Svg(SHIELD.to_owned())), danger: false },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let action =
      add_message_action(ROW, &row).map_err(|err| format!("message row: {}", err.name()))?;
   ROW_HANDLE.with_borrow_mut(|handle| *handle = Some(action));
   Ok(())
}

/// Everything a message says, with forwarded copies, embed links and the reply it quotes.
fn words(message: &Message) -> String {
   let mut all = message.content().unwrap_or_default();
   for embed in message.embeds() {
      if let Some(url) = embed.url() {
         all.push(' ');
         all.push_str(&url);
      }
   }
   for copy in message.snapshots() {
      all.push(' ');
      all.push_str(&copy.content().unwrap_or_default());
   }
   all
}

fn most() -> usize {
   Options::load().most.clamp(1.0, 20.0) as usize
}

fn files_on(options: &Options) -> bool {
   options.files && !options.vt_key.trim().is_empty()
}

fn targets(message: &Message, options: &Options) -> Vec<Target> {
   let most = most();
   let mut list: Vec<Target> =
      logic::links(&words(message), most).into_iter().map(Target::Link).collect();
   if files_on(options) {
      for file in message.attachments() {
         if list.len() >= most {
            break;
         }
         if let Some(url) = file.url() {
            let name = file.filename().unwrap_or_else(|| "file".to_owned());
            list.push(Target::File { name, url });
         }
      }
   }
   list
}

fn open(targets: &[Target], options: &Options) -> Result<(), UiError> {
   let root = Node::create(ROOT, &Component::Column(stack(Space::Md)))?;
   let summary = Node::create(QUIET, &text("Checking\u{2026}", TextStyle::Muted, None))?;
   root.insert(&summary, None);
   let scroll = Component::Scroll(Scroll { max_height: Some(520), columns: 1 });
   let list = Node::create(QUIET, &scroll)?;
   let mut sections = Vec::with_capacity(targets.len());
   for target in targets {
      let section = Node::create(QUIET, &Component::Column(stack(Space::Sm)))?;
      let heading = match target {
         Target::Link(url) => logic::short(url, 80),
         Target::File { name, .. } => format!("File: {}", logic::short(name, 70)),
      };
      section.insert(&Node::create(QUIET, &text(&heading, TextStyle::Heading, None))?, None);
      list.insert(&section, None);
      list.insert(&Node::create(QUIET, &Component::Divider)?, None);
      sections.push(section);
   }
   root.insert(&list, None);
   let footer = Node::create(QUIET, &Component::Row(Stack {
      gap:   Space::Sm,
      align: Align::End,
      wrap:  false,
   }))?;
   footer.insert(&Node::create(COPY, &button("Copy results", ButtonStyle::Secondary))?, None);
   footer.insert(&Node::create(CLOSE, &button("Close", ButtonStyle::Primary))?, None);
   let size = match options.size {
      Size::Small => DialogSize::Small,
      Size::Medium => DialogSize::Medium,
      Size::Large => DialogSize::Large,
   };
   let count = targets.len();
   let dialog = open_dialog(
      &Dialog {
         title: "VAnalyzer".to_owned(),
         subtitle: Some(format!("{count} {}", if count == 1 { "item" } else { "items" })),
         size,
      },
      &root,
      Some(&footer),
   )?;
   SHOWN.with_borrow_mut(|shown| {
      *shown = Some(Shown {
         _dialog: dialog,
         summary,
         sections,
         report: Vec::new(),
         worst: Verdict::Good,
      });
   });
   Ok(())
}

/// Adds one service's answer under item `at`, unless a newer check took the window.
fn add(run: u32, at: usize, service: &str, verdict: Verdict, line: &str) {
   if RUN.get() != run {
      return;
   }
   let value = format!("{service}: {}. {line}", verdict.word());
   let style = if verdict == Verdict::Info { TextStyle::Body } else { TextStyle::Label };
   SHOWN.with_borrow_mut(|shown| {
      let Some(shown) = shown.as_mut() else {
         return;
      };
      let Some(section) = shown.sections.get(at) else {
         return;
      };
      if let Ok(node) = Node::create(QUIET, &text(&value, style, colour(verdict))) {
         section.insert(&node, None);
      }
      shown.report.push(value);
      shown.worst = shown.worst.max(verdict);
   });
}

/// Starts item `title` in the copied results.
fn heading(run: u32, title: &str) {
   if RUN.get() != run {
      return;
   }
   SHOWN.with_borrow_mut(|shown| {
      if let Some(shown) = shown.as_mut() {
         shown.report.push(String::new());
         shown.report.push(title.to_owned());
      }
   });
}

fn finish(run: u32) {
   if RUN.get() != run {
      return;
   }
   SHOWN.with_borrow_mut(|shown| {
      let Some(shown) = shown.as_mut() else {
         return;
      };
      let line = match shown.worst {
         Verdict::Danger => "Done. At least one thing looks dangerous: don't open it",
         Verdict::Warn => "Done. Something needs care before you open it",
         Verdict::Unknown => "Done. Some services gave no answer",
         Verdict::Good | Verdict::Info => "Done. Nothing bad found",
      };
      let _ = shown.summary.update(&text(line, TextStyle::Label, colour(shown.worst)));
   });
}

async fn web(url: String, headers: Vec<(String, String)>) -> Result<(u16, Vec<u8>), FetchError> {
   let mut headers = headers;
   headers.push(("user-agent".to_owned(), AGENT.to_owned()));
   headers.push(("accept".to_owned(), "application/json".to_owned()));
   let request = Request { method: Method::Get, url, headers, body: None };
   fetch(request).await.map(|response| (response.status, response.body))
}

fn json(body: &[u8]) -> Option<Json> {
   Json::parse(&String::from_utf8_lossy(body))
}

fn field(value: &Json, path: &[&str]) -> Option<Json> {
   let mut at = value.get(path.first()?)?;
   for key in &path[1..] {
      at = at.get(key)?;
   }
   Some(at)
}

fn count(value: &Json, path: &[&str]) -> u64 {
   field(value, path).and_then(|value| value.unsigned()).unwrap_or(0)
}

async fn phishing(host: &str) -> Result<Option<String>, String> {
   let fresh = PHISH.with_borrow(|cache| {
      cache.as_ref().is_some_and(|(at, _)| now().saturating_sub(*at) < HOUR_MS)
   });
   if !fresh {
      let url = "https://api.fishfish.gg/v1/domains".to_owned();
      let (status, body) = web(url, vec![]).await.map_err(|err| why(&err))?;
      if status != 200 {
         return Err(format!("FishFish answered {status}"));
      }
      let list = json(&body).ok_or("FishFish sent something unreadable")?;
      let set: HashSet<String> = list
         .items()
         .iter()
         .filter_map(|item| item.text())
         .map(|domain| domain.to_ascii_lowercase())
         .collect();
      PHISH.with_borrow_mut(|cache| *cache = Some((now(), set)));
   }
   Ok(PHISH.with_borrow(|cache| {
      let set = &cache.as_ref()?.1;
      logic::listed(host, |domain| set.contains(domain))
   }))
}

async fn check_fishfish(run: u32, at: usize, host: &str) {
   const NAME: &str = "FishFish";
   match phishing(host).await {
      Ok(Some(domain)) => {
         add(run, at, NAME, Verdict::Danger, &format!("{domain} is on the scam list"))
      },
      Ok(None) => add(run, at, NAME, Verdict::Good, "Not on the scam list"),
      Err(err) => add(run, at, NAME, Verdict::Unknown, &format!("No answer: {err}")),
   }
}

async fn check_certificates(run: u32, at: usize, host: &str) {
   const NAME: &str = "Site age";
   let url = format!("https://crt.sh/?q={host}&output=json");
   let (status, body) = match web(url, vec![]).await {
      Ok(answer) => answer,
      Err(FetchError::TooLarge) => {
         let line = "So many certificates that the list is too big. A long-standing site";
         return add(run, at, NAME, Verdict::Good, line);
      },
      Err(err) => return add(run, at, NAME, Verdict::Unknown, &format!("No answer: {}", why(&err))),
   };
   if status != 200 {
      return add(run, at, NAME, Verdict::Unknown, &format!("crt.sh answered {status}"));
   }
   let Some(list) = json(&body) else {
      return add(run, at, NAME, Verdict::Unknown, "crt.sh sent something unreadable");
   };
   let mut oldest: Option<i64> = None;
   let mut latest: Option<i64> = None;
   let day = |cert: &Json, key: &str| {
      cert.get(key).and_then(|value| value.text()).as_deref().and_then(logic::day_of)
   };
   for cert in list.items() {
      if let Some(start) = day(&cert, "not_before") {
         oldest = Some(oldest.map_or(start, |day| day.min(start)));
      }
      if let Some(end) = day(&cert, "not_after") {
         latest = Some(latest.map_or(end, |day| day.max(end)));
      }
   }
   let (verdict, line) = logic::grade_certs(oldest, latest, logic::today(now()));
   add(run, at, NAME, verdict, &line);
}

async fn check_archive(run: u32, at: usize, host: &str) {
   const NAME: &str = "Archive";
   let url = format!("https://archive.org/wayback/available?url={host}&timestamp=19960101");
   let (status, body) = match web(url, vec![]).await {
      Ok(answer) => answer,
      Err(err) => return add(run, at, NAME, Verdict::Unknown, &format!("No answer: {}", why(&err))),
   };
   if status != 200 {
      let line = format!("The Wayback Machine answered {status}");
      return add(run, at, NAME, Verdict::Unknown, &line);
   }
   let closest = json(&body).and_then(|body| field(&body, &["archived_snapshots", "closest"]));
   let stamp = closest
      .filter(|closest| closest.get("available").and_then(|v| v.boolean()).unwrap_or(true))
      .and_then(|closest| closest.get("timestamp"))
      .and_then(|stamp| stamp.text());
   let (verdict, line) = logic::grade_archive(stamp.as_deref(), logic::today(now()));
   add(run, at, NAME, verdict, &line);
}

async fn check_sucuri(run: u32, at: usize, host: &str) {
   const NAME: &str = "Sucuri";
   let url = format!("https://sitecheck.sucuri.net/api/v3/?scan={host}");
   let (status, body) = match web(url, vec![]).await {
      Ok(answer) => answer,
      Err(err) => return add(run, at, NAME, Verdict::Unknown, &format!("No answer: {}", why(&err))),
   };
   let Some(scan) = json(&body).filter(|_| status == 200) else {
      return add(run, at, NAME, Verdict::Unknown, &format!("Sucuri answered {status}"));
   };
   let malware = field(&scan, &["warnings", "malware"])
      .or_else(|| field(&scan, &["warnings", "security", "malware"]))
      .map(|list| list.items())
      .unwrap_or_default();
   if let Some(first) = malware.first() {
      let what = first.get("msg").and_then(|v| v.text()).unwrap_or_else(|| "malware".to_owned());
      return add(run, at, NAME, Verdict::Danger, &format!("Found {}", logic::short(&what, 120)));
   }
   let lists = scan.get("blacklists").map(|list| list.items().len()).unwrap_or(0);
   if lists > 0 {
      let line = format!("On {lists} blocklist{}", if lists == 1 { "" } else { "s" });
      return add(run, at, NAME, Verdict::Danger, &line);
   }
   let grade = |key: &str| {
      field(&scan, &["ratings", key, "rating"]).and_then(|v| v.text()).unwrap_or_default()
   };
   let (security, total) = (grade("security"), grade("total"));
   if security.is_empty() {
      return add(run, at, NAME, Verdict::Unknown, "No grade given");
   }
   let line = if total.is_empty() || total == security {
      format!("Security grade {security}, no malware or blocklists")
   } else {
      format!("Security grade {security} (overall {total}), no malware or blocklists")
   };
   add(run, at, NAME, logic::grade_letter(&security), &line);
}

async fn check_invite(run: u32, at: usize, code: &str) {
   const NAME: &str = "Invite";
   let response = match get(format!("/invites/{code}?with_counts=true")).await {
      Ok(response) => response,
      Err(err) => {
         return add(run, at, NAME, Verdict::Unknown, &format!("No answer: {}", err.name()));
      },
   };
   if response.status == 404 {
      return add(run, at, NAME, Verdict::Warn, "This invite has run out or never existed");
   }
   let Some(invite) = Json::parse(&response.body).filter(|_| response.status == 200) else {
      let line = format!("Discord answered {}", response.status);
      return add(run, at, NAME, Verdict::Unknown, &line);
   };
   let Some(guild) = invite.get("guild") else {
      return add(run, at, NAME, Verdict::Info, "An invite to a group chat or a friend request");
   };
   let name = guild.get("name").and_then(|v| v.text()).unwrap_or_else(|| "a server".to_owned());
   let members = count(&invite, &["approximate_member_count"]);
   let online = count(&invite, &["approximate_presence_count"]);
   let features: Vec<String> = guild
      .get("features")
      .map(|list| list.items().iter().filter_map(|item| item.text()).collect())
      .unwrap_or_default();
   let badge = if features.iter().any(|f| f == "VERIFIED") {
      ", verified"
   } else if features.iter().any(|f| f == "PARTNERED") {
      ", partnered"
   } else {
      ""
   };
   let line = format!(
      "{}: {} members, {} online{badge}",
      logic::short(&name, 60),
      logic::thousands(members),
      logic::thousands(online)
   );
   let verdict = if badge.is_empty() { Verdict::Info } else { Verdict::Good };
   add(run, at, NAME, verdict, &line);
}

/// Reads VirusTotal's tally for a link or a file fingerprint.
async fn check_virustotal(run: u32, at: usize, path: String, key: &str) {
   const NAME: &str = "VirusTotal";
   let url = format!("https://www.virustotal.com/api/v3/{path}");
   let headers = vec![("x-apikey".to_owned(), key.trim().to_owned())];
   let (status, body) = match web(url, headers).await {
      Ok(answer) => answer,
      Err(err) => return add(run, at, NAME, Verdict::Unknown, &format!("No answer: {}", why(&err))),
   };
   let line = match status {
      200 => {
         let Some(body) = json(&body) else {
            return add(run, at, NAME, Verdict::Unknown, "VirusTotal sent something unreadable");
         };
         let stats = ["data", "attributes", "last_analysis_stats"];
         let Some(stats) = field(&body, &stats) else {
            return add(run, at, NAME, Verdict::Unknown, "No scan results yet");
         };
         let tally = |key: &str| count(&stats, &[key]);
         let total = ["malicious", "suspicious", "harmless", "undetected", "timeout"]
            .iter()
            .map(|key| tally(key))
            .sum();
         let (bad, odd) = (tally("malicious"), tally("suspicious"));
         let (verdict, line) = logic::grade_scanners(bad, odd, total);
         return add(run, at, NAME, verdict, &line);
      },
      404 => "VirusTotal has never seen this before".to_owned(),
      401 | 403 => "VirusTotal turned the key down. Check it in the settings".to_owned(),
      429 => "VirusTotal's free limit is used up for now. Try again in a minute".to_owned(),
      other => format!("VirusTotal answered {other}"),
   };
   add(run, at, NAME, Verdict::Unknown, &line);
}

async fn check_link(run: u32, at: usize, url: &str, options: &Options) {
   let Some(host) = logic::host(url) else {
      return add(run, at, "Link", Verdict::Unknown, "Could not read the site's name");
   };
   if let Some(code) = logic::invite_code(url) {
      if options.invites {
         check_invite(run, at, &code).await;
      }
      return;
   }
   let live = || RUN.get() == run;
   if options.fishfish && live() {
      check_fishfish(run, at, &host).await;
   }
   if options.certificates && live() {
      check_certificates(run, at, &host).await;
   }
   if options.wayback && live() {
      check_archive(run, at, &host).await;
   }
   if options.sucuri && live() {
      check_sucuri(run, at, &host).await;
   }
   let key = options.vt_key.trim();
   if !key.is_empty() && live() {
      let id = logic::base64url(url.as_bytes());
      check_virustotal(run, at, format!("urls/{id}"), key).await;
   }
}

async fn check_file(run: u32, at: usize, url: &str, options: &Options) {
   const NAME: &str = "File";
   let limit = (options.max_file_mb.clamp(1.0, 100.0) * 1_048_576.0) as u64;
   let head = Request { method: Method::Head, url: url.to_owned(), headers: vec![], body: None };
   if let Ok(answer) = fetch(head).await {
      let size = answer
         .headers
         .iter()
         .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
         .and_then(|(_, value)| value.trim().parse::<u64>().ok());
      if size.is_some_and(|size| size > limit) {
         let line = "Bigger than the size limit in the settings, so it was skipped";
         return add(run, at, NAME, Verdict::Unknown, line);
      }
   }
   let (status, body) = match web(url.to_owned(), vec![]).await {
      Ok(answer) => answer,
      Err(err) => {
         return add(run, at, NAME, Verdict::Unknown, &format!("Could not read it: {}", why(&err)));
      },
   };
   if status != 200 || body.len() as u64 > limit {
      let line = format!("Could not read it (answer {status})");
      return add(run, at, NAME, Verdict::Unknown, &line);
   }
   let hash = logic::sha256(&body);
   drop(body);
   add(run, at, NAME, Verdict::Info, &format!("Fingerprint {hash}"));
   check_virustotal(run, at, format!("files/{hash}"), &options.vt_key).await;
}

fn close() {
   RUN.set(RUN.get().wrapping_add(1));
   SHOWN.with_borrow_mut(|shown| *shown = None);
}

struct VAnalyzer;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http, discord_read],
   enabled: false,
   warning: "Sends the links you check to outside safety services",
   description: "Adds Check links to messages, asking free safety services about each link",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for VAnalyzer {
   async fn init() -> Result<(), String> {
      add_row(Options::load().label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label) {
         let _ = add_row(settings.label);
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      let options = Options::load();
      !logic::links(&words(message), 1).is_empty()
         || (files_on(&options) && !message.attachments().is_empty())
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let options = Options::load();
      let targets = targets(message, &options);
      if targets.is_empty() {
         toast("VAnalyzer: nothing to check in this message");
         return;
      }
      close();
      let run = RUN.get();
      if let Err(err) = open(&targets, &options) {
         toast(&format!("VAnalyzer could not open its window: {}", err.name()));
         return;
      }
      for (at, target) in targets.iter().enumerate() {
         if RUN.get() != run {
            return;
         }
         match target {
            Target::Link(url) => {
               heading(run, url);
               check_link(run, at, url, &options).await;
            },
            Target::File { name, url } => {
               heading(run, &format!("File: {name}"));
               check_file(run, at, url, &options).await;
            },
         }
      }
      finish(run);
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (ROOT, Event::Dismissed) | (CLOSE, Event::Press) => close(),
         (COPY, Event::Press) => {
            let report = SHOWN.with_borrow(|shown| {
               shown.as_ref().map(|shown| shown.report.join("\n").trim().to_owned())
            });
            if let Some(report) = report.filter(|report| !report.is_empty()) {
               copy(&report);
               toast("Results copied");
            }
         },
         _ => {},
      }
   }
}
