//! Questify: the Quests page in your order, your colours, and without the promos.
//!
//! Ported from Equicord's Questify. The page is changed in Discord's own answer
//! to the client's quest request, so nothing is sent. The button, sounds and
//! completion half of the original is Quest Completer.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use hcs_logic::{
   json::{
      array,
      string,
   },
   local::iso_time,
};
use logic::{
   Card,
   Sorts,
   Status,
};
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Response,
      Route,
      get,
   },
   discord_write::intercept_responses,
   entities::Body,
   host::now,
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   settings::{
      self,
      Choice,
      Kind as SettingKind,
      Select,
      Spec,
      SwitchSpec,
      Value as SettingValue,
   },
   tweaks::{
      Held,
      hide,
   },
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Checkbox,
      Choice as Row,
      Component,
      Dialog,
      DialogSize,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      choose,
      copy,
      open_dialog,
      toast,
   },
};

const QUESTS: u32 = 0;
const DECISION: u32 = 1;
const PROFILE: u32 = 2;

const ROOT: u32 = 0;
const CLOSE: u32 = 1;
const QUEST: u32 = 100;

const ORDER: &str = "UNCLAIMED, CLAIMED, IGNORED, EXPIRED";
const SORTS: [(&str, &str); 6] = [
   ("Recent ASC", "Oldest first"),
   ("Recent DESC", "Newest first"),
   ("Expiring ASC", "Ending soonest first"),
   ("Expiring DESC", "Ending last first"),
   ("Claimed ASC", "Claimed longest ago first"),
   ("Claimed DESC", "Claimed most recently first"),
];
const RELOAD: &str = "Saved. The Quests page changes the next time it loads";

/// One quest as the dialog lists it.
struct Seen {
   card: Card,
   name: String,
}

struct Open {
   _dialog: Mounted,
   ids:     Vec<u64>,
}

thread_local! {
   static HOOKS: RefCell<Vec<Interceptor>> = const { RefCell::new(Vec::new()) };
   static ROW: RefCell<Option<Held>> = const { RefCell::new(None) };
   static SEEN: RefCell<Vec<Seen>> = const { RefCell::new(Vec::new()) };
   static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

fn spec(key: &str, title: &str, description: &str, kind: SettingKind) -> Spec {
   Spec {
      key: key.to_owned(),
      title: title.to_owned(),
      description: Some(description.to_owned()),
      kind,
   }
}

const fn switch(default: bool) -> SettingKind {
   SettingKind::Switch(SwitchSpec { default, holds: None })
}

fn select(choices: &[(&str, &str)], default: &str) -> SettingKind {
   SettingKind::Select(Select {
      options: choices
         .iter()
         .map(|(value, label)| Choice {
            value: (*value).to_owned(),
            label: (*label).to_owned(),
         })
         .collect(),
      default: default.to_owned(),
   })
}

fn text(default: &str) -> SettingKind {
   SettingKind::Text(default.to_owned())
}

fn page() -> Vec<Spec> {
   const TILE: &str = "The tile's colour, like #2B5E7F. Blank keeps Discord's own";
   const SORT: &str = "How this group is sorted";
   vec![
      spec(
         "disableQuestsEverything",
         "Disable Quests Everywhere",
         "Empties the Quests page and hides the Quests row in your direct messages",
         switch(false),
      ),
      spec(
         "disableAccountPanelPromo",
         "Disable Account Panel Promo",
         "Hides the quest shown above your account panel",
         switch(true),
      ),
      spec(
         "disableSponsoredBanner",
         "Disable Sponsored Banner",
         "Hides the sponsored quest banner on the Quests page",
         switch(false),
      ),
      spec(
         "disableOrbsAndQuestsBadges",
         "Disable Orbs and Quests Badges",
         "Hides the Orbs and Quests badges on profiles",
         switch(false),
      ),
      spec(
         "makeMobileVideoQuestsDesktopCompatible",
         "Make Mobile Video Quests Desktop Compatible",
         "Lets you watch quest videos here that Discord offers only on phones",
         switch(false),
      ),
      spec(
         "questOrder",
         "Quest Order",
         "The groups from top to bottom: UNCLAIMED, CLAIMED, IGNORED, EXPIRED",
         text(ORDER),
      ),
      spec("unclaimedSubsort", "Unclaimed Sort", SORT, select(&SORTS[..4], "Expiring ASC")),
      spec("claimedSubsort", "Claimed Sort", SORT, select(&SORTS, "Claimed DESC")),
      spec("ignoredSubsort", "Ignored Sort", SORT, select(&SORTS[..4], "Recent DESC")),
      spec("expiredSubsort", "Expired Sort", SORT, select(&SORTS[..4], "Expiring DESC")),
      spec("hideUnclaimed", "Hide Unclaimed Quests", "Leaves them off the page", switch(false)),
      spec("hideClaimed", "Hide Claimed Quests", "Leaves them off the page", switch(false)),
      spec("hideIgnored", "Hide Ignored Quests", "Leaves them off the page", switch(false)),
      spec("hideExpired", "Hide Expired Quests", "Leaves them off the page", switch(false)),
      spec("questTileUnclaimedColor", "Unclaimed Color", TILE, text("#2B5E7F")),
      spec("questTileClaimedColor", "Claimed Color", TILE, text("#5D2B7F")),
      spec("questTileIgnoredColor", "Ignored Color", TILE, text("#7F2B2C")),
      spec("questTileExpiredColor", "Expired Color", TILE, text("#242429")),
      spec(
         "questTileGradient",
         "Tile Gradient",
         "How strongly the tile's colour darkens",
         select(
            &[("intense", "Intense"), ("default", "Default"), ("black", "Black"), ("hide", "Hide")],
            "intense",
         ),
      ),
      spec(
         "ignoredQuestIDs",
         "Ignored Quests",
         "The ids of the quests you ignore. The buttons below fill this in",
         text(""),
      ),
      spec(
         "chooseIgnored",
         "Choose Ignored Quests",
         "Tick the quests to ignore",
         SettingKind::Button(None),
      ),
      spec(
         "ignoreAll",
         "Mark All Ignored",
         "Ignores every quest you have not claimed",
         SettingKind::Button(None),
      ),
      spec(
         "resetIgnored",
         "Reset Ignored List",
         "Stops ignoring every quest",
         SettingKind::Button(None),
      ),
      spec(
         "fetchQuests",
         "Fetch Quests",
         "Asks Discord for your quests now and says how many you have not claimed",
         SettingKind::Button(None),
      ),
      spec(
         "copyQuestId",
         "Copy Quest ID",
         "Pick a quest to copy its id",
         SettingKind::Button(None),
      ),
   ]
}

fn on(key: &str) -> bool {
   matches!(settings::get(key), SettingValue::Switch(true))
}

fn words(key: &str) -> String {
   if let SettingValue::Text(text) = settings::get(key) { text } else { String::new() }
}

fn ignored() -> Vec<u64> {
   logic::ids(&words("ignoredQuestIDs"))
}

fn save_ignored(ids: &[u64]) {
   if !settings::set("ignoredQuestIDs", &SettingValue::Text(logic::id_text(ids))) {
      write(Level::Warn, "hc-questify: could not save the ignored quests");
   }
}

fn field(value: &Value, key: &str) -> Option<String> {
   value.get(key).and_then(|found| found.text())
}

fn read(quest: &Value) -> Option<Seen> {
   let config = quest.get("config")?;
   let state = quest.get("user_status");
   let of_user = |key: &str| state.as_ref().and_then(|state| field(state, key));
   Some(Seen {
      card: Card {
         id:        quest.get("id").or_else(|| config.get("id"))?.unsigned()?,
         starts:    field(&config, "starts_at").unwrap_or_default(),
         expires:   field(&config, "expires_at").unwrap_or_default(),
         claimed:   of_user("claimed_at"),
         completed: of_user("completed_at").is_some(),
      },
      name: config
         .get("messages")
         .and_then(|messages| field(&messages, "quest_name"))
         .unwrap_or_else(|| "Unnamed quest".to_owned()),
   })
}

/// Adds the desktop video task beside a phone only one, as the original does.
fn offer_video(config: &Value) {
   let Some(setup) = config.get("task_config_v2") else {
      return;
   };
   let Some(tasks) = setup.get("tasks") else {
      return;
   };
   if tasks.get("WATCH_VIDEO").is_some() {
      return;
   }
   let Some(phone) = tasks.get("WATCH_VIDEO_ON_MOBILE") else {
      return;
   };
   let Some(desktop) = Value::parse(&phone.to_text()) else {
      return;
   };
   if desktop.set("type", &string("WATCH_VIDEO"))
      && tasks.set("WATCH_VIDEO", &desktop.to_text())
      && setup.set("tasks", &tasks.to_text())
   {
      config.set("task_config_v2", &setup.to_text());
   }
}

fn paint(config: &Value, status: Status, style: &str) {
   let key = match status {
      Status::Unclaimed => "questTileUnclaimedColor",
      Status::Claimed => "questTileClaimedColor",
      Status::Ignored => "questTileIgnoredColor",
      Status::Expired => "questTileExpiredColor",
   };
   let Some(colour) = logic::colour(&words(key)) else {
      return;
   };
   let (primary, secondary) = logic::gradient(colour, style);
   config.set(
      "colors",
      &format!("{{\"primary\":{},\"secondary\":{}}}", string(&primary), string(&secondary)),
   );
}

/// The quest list as the settings want it.
fn rearrange(list: &Value) -> String {
   let quests = list.items();
   let (ignored, time, style) = (ignored(), iso_time(now()), words("questTileGradient"));
   let video = on("makeMobileVideoQuestsDesktopCompatible");
   let mut seen = Vec::with_capacity(quests.len());
   let (mut cards, mut texts, mut unknown) = (Vec::new(), Vec::new(), Vec::new());
   for quest in &quests {
      let (Some(found), Some(quest)) = (read(quest), Value::parse(&quest.to_text())) else {
         // A quest of a shape this does not know stays as Discord sent it.
         unknown.push(quest.to_text());
         continue;
      };
      let status = logic::status(&found.card, &ignored, &time);
      if let Some(config) = quest.get("config") {
         if video {
            offer_video(&config);
         }
         paint(&config, status, &style);
         quest.set("config", &config.to_text());
      }
      cards.push((found.card.clone(), status));
      texts.push(quest.to_text());
      seen.push(found);
   }
   SEEN.set(seen);
   let hidden: Vec<Status> = [
      ("hideUnclaimed", Status::Unclaimed),
      ("hideClaimed", Status::Claimed),
      ("hideIgnored", Status::Ignored),
      ("hideExpired", Status::Expired),
   ]
   .into_iter()
   .filter_map(|(key, status)| on(key).then_some(status))
   .collect();
   let sorts = Sorts {
      unclaimed: words("unclaimedSubsort"),
      claimed:   words("claimedSubsort"),
      ignored:   words("ignoredSubsort"),
      expired:   words("expiredSubsort"),
   };
   let shown = logic::arrange(&cards, &logic::order(&words("questOrder")), &hidden, &sorts);
   array(shown.into_iter().map(|at| texts[at].clone()).chain(unknown))
}

fn change_quests(answer: &Value) -> bool {
   if on("disableQuestsEverything") {
      return answer.set("quests", "[]");
   }
   answer.get("quests").is_some_and(|list| answer.set("quests", &rearrange(&list)))
}

/// Whether the promo this request asks for is one to hide. Placement 1 is the
/// account panel.
fn unwanted(request: &Request) -> bool {
   let panel = request.query.iter().any(|(key, value)| key == "placement" && value == "1");
   on("disableQuestsEverything")
      || on(if panel { "disableAccountPanelPromo" } else { "disableSponsoredBanner" })
}

fn blank(answer: &Value) -> bool {
   let mut changed = answer.get("quest").is_some() && answer.set("quest", "null");
   if let Some(list) = answer.get("decisions") {
      let decisions = list.items().into_iter().map(|decision| {
         let text = decision.to_text();
         Value::parse(&text).filter(|copy| copy.set("quest", "null")).map_or(text, |copy| copy.to_text())
      });
      changed |= answer.set("decisions", &array(decisions));
   }
   changed
}

fn drop_badges(profile: &Value) -> bool {
   if !on("disableOrbsAndQuestsBadges") {
      return false;
   }
   let Some(list) = profile.get("badges") else {
      return false;
   };
   let kept = list.items().into_iter().filter_map(|badge| {
      let id = field(&badge, "id").unwrap_or_default();
      (id != "quest_completed" && id != "orb_profile_badge").then(|| badge.to_text())
   });
   profile.set("badges", &array(kept))
}

fn sync_row() {
   ROW.set(None);
   if on("disableQuestsEverything") {
      ROW.set(
         hide("dm.quests")
            .inspect_err(|err| {
               write(Level::Info, &format!("hc-questify: the Quests row stays: {}", err.name()));
            })
            .ok(),
      );
   }
}

/// Asks Discord for the quests again. False when it gave no list.
async fn fetch_quests() -> bool {
   let reply = get("/quests/@me".to_owned()).await.ok();
   let answer = reply
      .filter(|reply| (200..300).contains(&reply.status))
      .and_then(|reply| Value::parse(&reply.body));
   let Some(list) = answer.and_then(|answer| answer.get("quests")) else {
      return false;
   };
   SEEN.set(list.items().iter().filter_map(read).collect());
   true
}

/// Says how many quests wait to be claimed, leaving out the ignored ones.
async fn fetch_and_tell() {
   if !fetch_quests().await {
      toast("Couldn't fetch your quests");
      return;
   }
   let (ignored, time) = (ignored(), iso_time(now()));
   let open = SEEN.with_borrow(|seen| {
      seen
         .iter()
         .filter(|quest| {
            matches!(logic::status(&quest.card, &ignored, &time), Status::Unclaimed)
         })
         .count()
   });
   toast(&match open {
      0 => "You have no unclaimed quests".to_owned(),
      1 => "You have 1 unclaimed quest".to_owned(),
      _ => format!("You have {open} unclaimed quests"),
   });
}

async fn copy_quest_id() {
   let quests: Vec<(u64, String)> = SEEN
      .with_borrow(|seen| seen.iter().map(|quest| (quest.card.id, quest.name.clone())).collect());
   let rows = quests
      .iter()
      .map(|(_, name)| Row {
         label:  name.clone(),
         icon:   None,
         danger: false,
      })
      .collect();
   let picked = choose(Some("Copy Quest ID".to_owned()), None, rows).await;
   let quest = picked.and_then(|at| usize::try_from(at).ok()).and_then(|at| quests.get(at));
   if let Some((id, _)) = quest {
      copy(&id.to_string());
      toast("Quest ID copied");
   }
}

/// The quests last seen, asked for once if the page has not loaded yet.
async fn known() -> bool {
   if SEEN.with_borrow(Vec::is_empty) {
      fetch_quests().await;
   }
   let any = SEEN.with_borrow(|seen| !seen.is_empty());
   if !any {
      toast("Discord gave no quests to list");
   }
   any
}

fn column() -> Component {
   Component::Column(Stack {
      gap:   Space::Sm,
      align: Align::Stretch,
      wrap:  false,
   })
}

fn choose_ignored() -> Result<Open, UiError> {
   let root = Node::create(ROOT, &column())?;
   let list = Node::create(ROOT, &Component::Scroll(Scroll {
      max_height: Some(420),
      columns:    1,
   }))?;
   let (marked, time) = (ignored(), iso_time(now()));
   let rows: Vec<(u64, String)> = SEEN.with_borrow(|seen| {
      seen
         .iter()
         .filter(|quest| {
            matches!(logic::status(&quest.card, &[], &time), Status::Unclaimed)
         })
         .map(|quest| (quest.card.id, quest.name.clone()))
         .collect()
   });
   if rows.is_empty() {
      let none = Component::Text(Text {
         value: "You have no unclaimed quests to ignore.".to_owned(),
         style: TextStyle::Muted,
         color: None,
      });
      list.insert(&Node::create(ROOT, &none)?, None);
   }
   let mut ids = Vec::with_capacity(rows.len());
   for (tag, (id, name)) in (QUEST..).zip(rows) {
      let row = Node::create_checkbox(tag, &Checkbox {
         label:   name,
         checked: marked.contains(&id),
      })?;
      list.insert(&row, None);
      ids.push(id);
   }
   root.insert(&list, None);
   let footer = Node::create(CLOSE, &Component::Button(Button {
      label:    "Done".to_owned(),
      icon:     None,
      style:    ButtonStyle::Primary,
      active:   false,
      disabled: false,
   }))?;
   let dialog = open_dialog(
      &Dialog {
         title:    "Ignored Quests".to_owned(),
         subtitle: Some("Tick the quests to ignore".to_owned()),
         size:     DialogSize::Medium,
      },
      &root,
      Some(&footer),
   )?;
   Ok(Open { _dialog: dialog, ids })
}

fn path(prefix: &str, suffix: Option<&str>) -> Route {
   Route {
      method:   Some(Method::Get),
      endpoint: Endpoint::Path(Pattern {
         prefix: prefix.to_owned(),
         suffix: suffix.map(str::to_owned),
      }),
   }
}

struct Questify;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_read, discord_write],
   enabled: false,
   description: "Sort, colour and hide quests on the Quests page, and hide quest promos",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for Questify {
   async fn init() -> Result<(), String> {
      settings::define(&page());
      HOOKS.set(vec![
         intercept_responses(QUESTS, &path("/quests/@me", Some("/@me"))),
         intercept_responses(DECISION, &path("/quests/decision", None)),
         intercept_responses(PROFILE, &path("/users/", Some("/profile"))),
      ]);
      sync_row();
      Ok(())
   }

   async fn discord_rewrite_response(tag: u32, request: Request, status: u16, body: &Body) -> Option<Response> {
      if !(200..300).contains(&status) || (tag == DECISION && !unwanted(&request)) {
         return None;
      }
      let answer = Value::parse(&body.text()?)?;
      if answer.kind() != Kind::Object {
         return None;
      }
      let changed = match tag {
         QUESTS => change_quests(&answer),
         DECISION => blank(&answer),
         _ => drop_badges(&answer),
      };
      changed.then(|| Response { status, body: answer.to_text() })
   }

   async fn setting_changed(key: String, _value: SettingValue) {
      if key == "disableQuestsEverything" {
         sync_row();
      }
   }

   async fn setting_pressed(key: String) {
      match key.as_str() {
         "chooseIgnored" if known().await => match choose_ignored() {
            Ok(open) => OPEN.set(Some(open)),
            Err(err) => write(Level::Warn, &format!("hc-questify: no dialog: {}", err.name())),
         },
         "ignoreAll" if known().await => {
            let mut all = ignored();
            SEEN.with_borrow(|seen| {
               for quest in seen {
                  if quest.card.claimed.is_none() && !all.contains(&quest.card.id) {
                     all.push(quest.card.id);
                  }
               }
            });
            save_ignored(&all);
            toast(RELOAD);
         },
         "fetchQuests" => fetch_and_tell().await,
         "copyQuestId" if known().await => copy_quest_id().await,
         "resetIgnored" => {
            save_ignored(&[]);
            toast(RELOAD);
         },
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (CLOSE, Event::Press) | (ROOT, Event::Dismissed) => OPEN.set(None),
         (_, Event::Toggled(ticked)) => {
            let at = tag.checked_sub(QUEST).and_then(|at| usize::try_from(at).ok());
            let id = at.and_then(|at| {
               OPEN.with_borrow(|open| open.as_ref().and_then(|open| open.ids.get(at).copied()))
            });
            if let Some(id) = id {
               let mut all = ignored();
               all.retain(|&other| other != id);
               if ticked {
                  all.push(id);
               }
               save_ignored(&all);
            }
         },
         _ => {},
      }
   }
}
