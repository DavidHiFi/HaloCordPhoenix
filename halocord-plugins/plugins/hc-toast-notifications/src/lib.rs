mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Cache,
   Delivery,
   Level,
   Notice,
   Place,
   Rules,
   Seen,
   Verdict,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      now,
   },
   json::Value,
   settings::{
      self,
      Choice,
      Kind,
      Select,
      Spec,
      SwitchSpec,
   },
   stores::{
      Cell,
      sql,
   },
   types::Place as Spot,
   ui::{
      Banner,
      Corner,
      Mounted,
      PictureShape,
      current_place,
      navigate,
      show_banner,
   },
};

const EXAMPLE: &str = "exampleButton";

const MESSAGE: u32 = 0;
const FRIEND: u32 = 1;
const UNFRIEND: u32 = 2;
const SESSIONS: u32 = 3;
const LEVELS: u32 = 4;
const FRIEND_UPDATE: u32 = 5;
const CHANNEL_CHANGE: u32 = 6;
const USER_SETTINGS: u32 = 7;
/// Banners are tagged from here, one after another.
const BANNER: u32 = 100;

const CHANNEL_MS: u64 = 15_000;
const FRIEND_MS: u64 = 60_000;
const STATUS_MS: u64 = 5_000;
const CHANNEL_SQL: &str = include_str!("channel.sql");

#[derive(Clone)]
struct Channel {
   kind:   Option<u64>,
   name:   Option<String>,
   server: Option<String>,
   muted:  bool,
   level:  Level,
}

type Jump = (Option<u64>, u64, u64);

/// A banner on screen, and the message it opens.
struct Shown {
   tag:   u32,
   /// When it closes by itself.
   until: Option<u64>,
   opens: Option<Jump>,
   _card: Mounted,
}

#[derive(Default)]
struct State {
   hooks:            Vec<Subscription>,
   rules:            Option<Rules>,
   friends:          Cache<u64, bool>,
   channels:         Cache<(u64, u64), Option<Channel>>,
   /// Whether you are on Do Not Disturb, once Discord has said.
   dnd:              Option<bool>,
   saved_dnd:        Option<(u64, bool)>,
   delivery:         Delivery,
   account:          u64,
   channel_revision: u64,
   friend_revision:  u64,
   shown:            Vec<Shown>,
   next:             u32,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|value| value.unsigned())
}

fn text(json: &Value, key: &str) -> Option<String> {
   json.get(key).and_then(|value| value.text())
}

fn flag(json: &Value, key: &str) -> bool {
   json
      .get(key)
      .and_then(|value| value.boolean())
      .unwrap_or(false)
}

fn load_rules() -> Rules {
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped"
   )]
   let most = number("maxNotifications", 3.0, 1.0, 5.0) as u8;
   Rules {
      dms: switch("directMessages", true),
      groups: switch("groupMessages", true),
      ignore_bots: switch("ignoreBots", false),
      friends: switch("friendServerNotifications", true),
      respect_dnd: switch("respectDoNotDisturb", false),
      most,
      ignored_users: logic::ids(&written("ignoreUsers")),
      always_channel: logic::ids(&written("notifyFor")),
   }
}

fn with_rules<T>(read: impl FnOnce(&Rules) -> T) -> T {
   STATE.with_borrow_mut(|state| read(state.rules.get_or_insert_with(load_rules)))
}

fn spec(key: &str, title: &str, description: &str, kind: Kind) -> Spec {
   Spec {
      key: key.to_owned(),
      title: title.to_owned(),
      description: Some(description.to_owned()),
      kind,
   }
}

const fn on(default: bool) -> Kind {
   Kind::Switch(SwitchSpec { default, holds: None })
}

fn choices(options: &[(&str, &str)], default: &str) -> Kind {
   let options = options
      .iter()
      .map(|(value, label)| Choice {
         value: (*value).to_owned(),
         label: (*label).to_owned(),
      })
      .collect();
   Kind::Select(Select {
      options,
      default: default.to_owned(),
   })
}

fn define() {
   settings::define(&[
      spec(
         "position",
         "Position",
         "The position of the toast notification",
         choices(
            &[
               ("bottom-left", "Bottom Left"),
               ("top-left", "Top Left"),
               ("top-right", "Top Right"),
               ("bottom-right", "Bottom Right"),
            ],
            "bottom-left",
         ),
      ),
      spec(
         "timeout",
         "Timeout",
         "Time in seconds notifications will be shown for, 1 to 15",
         Kind::Number(5.0),
      ),
      spec(
         "opacity",
         "Opacity",
         "The visible opacity of the notification, 10 to 100",
         Kind::Number(100.0),
      ),
      spec(
         "maxNotifications",
         "Most at once",
         "Maximum number of notifications displayed at once, 1 to 5",
         Kind::Number(3.0),
      ),
      spec(
         "respectDoNotDisturb",
         "Respect Do Not Disturb",
         "Do not show notifications when your status is Do Not Disturb",
         on(false),
      ),
      spec("directMessages", "Direct messages", "Show notifications for direct messages", on(true)),
      spec("groupMessages", "Group messages", "Show notifications for group messages", on(true)),
      spec(
         "friendServerNotifications",
         "Friends in servers",
         "Show notifications when friends send messages in servers they share with you",
         on(true),
      ),
      spec(
         "friendActivity",
         "Friend requests",
         "Show notifications when someone sends you a friend request or becomes your friend",
         on(true),
      ),
      spec(
         "ignoreUsers",
         "Ignored people",
         "A list of user IDs (separate by commas) to ignore displaying notifications for",
         Kind::Text(String::new()),
      ),
      spec(
         "notifyFor",
         "Always these channels",
         "A list of channel IDs (separate by commas) to always receive notifications from",
         Kind::Text(String::new()),
      ),
      spec(
         "style",
         "Show as",
         "A banner with a picture, or a small note that cannot be clicked",
         choices(&[("banner", "Banner"), ("toast", "Small note")], "banner"),
      ),
      spec("ignoreBots", "Ignore bots", "Skip messages from bots", on(false)),
      spec("avatar", "Show avatar", "Put the sender's avatar on the banner", on(true)),
      spec("sticky", "Keep banners up", "Leave the banner until it is closed", on(false)),
      spec("length", "Preview length", "Characters of the message shown", Kind::Number(500.0)),
      spec(
         EXAMPLE,
         "Show Example Notification",
         "Show one now, with the settings above",
         Kind::Button(None),
      ),
   ]);
}

fn switch(key: &str, default: bool) -> bool {
   match settings::get(key) {
      settings::Value::Switch(on) => on,
      _ => default,
   }
}

fn written(key: &str) -> String {
   match settings::get(key) {
      settings::Value::Text(text) => text,
      _ => String::new(),
   }
}

fn number(key: &str, default: f64, low: f64, high: f64) -> f64 {
   match settings::get(key) {
      settings::Value::Number(number) if number.is_finite() => number.clamp(low, high),
      _ => default,
   }
}

fn corner() -> Corner {
   match written("position").as_str() {
      "top-left" => Corner::TopLeft,
      "top-right" => Corner::TopRight,
      "bottom-right" => Corner::BottomRight,
      _ => Corner::BottomLeft,
   }
}

/// Shows one banner, taking the oldest away when there are too many.
#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "every number is clamped to a small range"
)]
fn show(title: &str, body: &str, picture: Option<String>, opens: Option<Jump>, example: bool) {
   let small = written("style") == "toast";
   let opens = opens.filter(|_| !small);
   let most = with_rules(|rules| rules.most);
   let lasts = if !example && switch("sticky", false) {
      0
   } else {
      (number("timeout", 5.0, 1.0, 15.0) * 1000.0) as u32
   };
   let time = now();
   // The old cards are dropped after the borrow, as dropping one calls the
   // host.
   let tag = STATE.with_borrow_mut(|state| {
      let tag = BANNER + state.next;
      state.next = (state.next + 1) % 10_000;
      tag
   });
   let banner = Banner {
      title:       if small {
         format!("{title}: {body}")
      } else {
         title.to_owned()
      },
      body:        (!small).then(|| body.to_owned()),
      picture:     picture
         .filter(|_| !small)
         .map(|picture| (picture, PictureShape::Circle)),
      corner:      corner(),
      duration_ms: lasts,
      opacity:     number("opacity", 100.0, 10.0, 100.0) as u8,
      at_most:     most,
      pressable:   opens.is_some(),
   };
   if let Ok(card) = show_banner(tag, &banner) {
      let _gone = STATE.with_borrow_mut(|state| {
         let mut gone: Vec<_> = state
            .shown
            .extract_if(.., |shown| shown.until.is_some_and(|until| until <= time))
            .collect();
         let over = (state.shown.len() + 1).saturating_sub(usize::from(most));
         gone.extend(state.shown.drain(..over));
         state.shown.push(Shown {
            tag,
            until: (lasts > 0).then(|| time + u64::from(lasts)),
            opens,
            _card: card,
         });
         gone
      });
   }
}

async fn row(query: &str, args: Vec<String>) -> Option<Vec<Cell>> {
   sql(query.to_owned(), args)
      .await
      .ok()
      .and_then(|rows| rows.rows.into_iter().next())
}

fn integer(cell: Option<&Cell>) -> Option<i64> {
   match cell {
      Some(Cell::Integer(number)) => Some(*number),
      Some(Cell::Text(number)) => number.parse().ok(),
      _ => None,
   }
}

fn words(cell: Option<&Cell>) -> Option<String> {
   match cell {
      Some(Cell::Text(text)) if !text.is_empty() => Some(text.clone()),
      _ => None,
   }
}

async fn channel_settings(guild: u64, channel: u64) -> Option<Channel> {
   let key = (guild, channel);
   let time = now();
   let (known, account, revision) = STATE.with_borrow(|state| {
      (
         state.channels.get(&key, time).cloned(),
         state.account,
         state.channel_revision,
      )
   });
   if let Some(channel) = known {
      return channel;
   }
   let cells = row(CHANNEL_SQL, vec![
      format!("{guild:020}"),
      channel.to_string(),
      format!("{guild:020}:{channel:020}"),
      format!("{channel:020}"),
   ])
   .await;
   let fresh = cells.map(|cells| Channel {
      kind:   integer(cells.first()).and_then(|kind| u64::try_from(kind).ok()),
      name:   words(cells.get(1)),
      server: words(cells.get(2)),
      muted:  integer(cells.get(3)) == Some(1),
      level:  Level::of(integer(cells.get(4)), integer(cells.get(5))),
   });
   STATE.with_borrow_mut(|state| {
      if state.account != account || state.channel_revision != revision {
         return None;
      }
      let ttl = match &fresh {
         None => 500,
         Some(channel) if guild == 0 && channel.kind.is_none() => 1_000,
         Some(_) => CHANNEL_MS,
      };
      state
         .channels
         .insert(key, fresh.clone(), time.saturating_add(ttl));
      fresh
   })
}

async fn is_friend(user: u64) -> bool {
   let time = now();
   let (known, account, revision) = STATE.with_borrow(|state| {
      (
         state.friends.get(&user, time).copied(),
         state.account,
         state.friend_revision,
      )
   });
   if let Some(known) = known {
      return known;
   }
   let answer = row(
      "SELECT (SELECT json_extract(CAST(v AS TEXT), '$.type') FROM relationships WHERE k = ?1)",
      vec![format!("{user:020}")],
   )
   .await;
   STATE.with_borrow_mut(|state| {
      if state.account != account || state.friend_revision != revision {
         return state.friends.get(&user, time) == Some(&true);
      }
      let Some(cells) = answer else { return false };
      let friend = integer(cells.first()) == Some(1);
      state
         .friends
         .insert(user, friend, time.saturating_add(FRIEND_MS));
      friend
   })
}

/// Whether you are on Do Not Disturb. Discord only tells plugins when the
/// status changes, so until then the saved account settings answer.
async fn do_not_disturb() -> bool {
   let time = now();
   let (known, account) = STATE.with_borrow(|state| {
      let saved = state
         .saved_dnd
         .filter(|(until, _)| *until > time)
         .map(|(_, dnd)| dnd);
      (state.dnd.or(saved), state.account)
   });
   if let Some(known) = known {
      return known;
   }
   let cells = row(
      "SELECT v FROM user_settings_proto WHERE k = 'settings.preloaded'",
      Vec::new(),
   )
   .await
   .unwrap_or_default();
   let saved = matches!(cells.first(), Some(Cell::Blob(saved)) if logic::saved_dnd(saved));
   STATE.with_borrow_mut(|state| {
      if state.account == account {
         state.saved_dnd = Some((time.saturating_add(STATUS_MS), saved));
      }
      state.dnd.unwrap_or(saved)
   })
}

struct ToastNotifications;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [gateway],
   description: "Shows a toast notification whenever you receive a direct message, or a message your server settings would tell you about",
   version: "0.2.2",
   author: "DavidHiFi",
)]
impl Plugin for ToastNotifications {
   async fn init() -> Result<(), String> {
      define();
      let all = || {
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         }
      };
      let gateway = |err: GatewayError| err.name().to_owned();
      let mut hooks = vec![subscribe(MESSAGE, "MESSAGE_CREATE", all()).map_err(gateway)?];
      for (tag, event) in [
         (FRIEND, "RELATIONSHIP_ADD"),
         (FRIEND_UPDATE, "RELATIONSHIP_UPDATE"),
         (UNFRIEND, "RELATIONSHIP_REMOVE"),
         (SESSIONS, "SESSIONS_REPLACE"),
         (LEVELS, "USER_GUILD_SETTINGS_UPDATE"),
         (LEVELS, "USER_GUILD_SETTINGS_UPDATE_BULK"),
         (CHANNEL_CHANGE, "CHANNEL_UPDATE"),
         (CHANNEL_CHANGE, "CHANNEL_DELETE"),
         (CHANNEL_CHANGE, "THREAD_UPDATE"),
         (CHANNEL_CHANGE, "THREAD_DELETE"),
         (USER_SETTINGS, "USER_SETTINGS_PROTO_UPDATE"),
      ] {
         match subscribe(tag, event, all()) {
            Ok(hook) => hooks.push(hook),
            Err(GatewayError::NotInThisBuild) => {},
            Err(error) => return Err(gateway(error)),
         }
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      Ok(())
   }

   async fn account_switched(_user: u64) {
      let _gone = STATE.with_borrow_mut(|state| {
         state.friends.clear();
         state.channels.clear();
         state.dnd = None;
         state.saved_dnd = None;
         state.delivery = Delivery::default();
         state.rules = None;
         state.account = state.account.wrapping_add(1);
         std::mem::take(&mut state.shown)
      });
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      match tag {
         MESSAGE => message(payload).await,
         FRIEND | FRIEND_UPDATE | UNFRIEND => {
            let json = payload.json();
            let Some(user) = id(&json, "id")
               .or_else(|| id(&json, "user_id"))
               .or_else(|| json.get("user").and_then(|user| id(&user, "id")))
            else {
               return;
            };
            let kind = id(&json, "type").filter(|_| tag != UNFRIEND);
            let time = now();
            STATE.with_borrow_mut(|state| {
               state.friend_revision = state.friend_revision.wrapping_add(1);
               state
                  .friends
                  .insert(user, kind == Some(1), time.saturating_add(FRIEND_MS));
               if tag == UNFRIEND {
                  state.delivery.relationship_removed(user);
               }
            });
            if tag == FRIEND {
               friend_activity(&json, user, kind).await;
            }
         },
         SESSIONS => {
            let list = payload.json().items();
            let all = list
               .iter()
               .find(|session| text(session, "session_id").as_deref() == Some("all"))
               .or_else(|| list.first());
            if let Some(status) = all.and_then(|session| text(session, "status")) {
               STATE.with_borrow_mut(|state| state.dnd = Some(status == "dnd"));
            }
         },
         LEVELS | CHANNEL_CHANGE => {
            STATE.with_borrow_mut(|state| {
               state.channel_revision = state.channel_revision.wrapping_add(1);
               state.channels.clear();
            })
         },
         USER_SETTINGS => STATE.with_borrow_mut(|state| state.saved_dnd = None),
         _ => {},
      }
   }

   async fn setting_changed(_key: String, _value: settings::Value) {
      STATE.with_borrow_mut(|state| state.rules = None);
   }

   async fn setting_pressed(key: String) {
      if key != EXAMPLE {
         return;
      }
      let Some(me) = current_user() else { return };
      let picture = if pictures_enabled() {
         let cells = row(
            "SELECT json_extract(CAST(v AS TEXT), '$.avatar') FROM users WHERE k = ?1",
            vec![format!("{me:020}")],
         )
         .await
         .unwrap_or_default();
         Some(logic::avatar(me, words(cells.first()).as_deref()))
      } else {
         None
      };
      if current_user() == Some(me) {
         show(
            "Example Notification",
            "This is an example toast notification!",
            picture,
            None,
            true,
         );
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Spot) {
      if !matches!(&event, UiEvent::Press | UiEvent::Dismissed) {
         return;
      }
      let gone = STATE.with_borrow_mut(|state| {
         let at = state.shown.iter().position(|shown| shown.tag == tag)?;
         Some(state.shown.remove(at))
      });
      if let (UiEvent::Press, Some((guild, channel, message))) =
         (event, gone.and_then(|shown| shown.opens))
      {
         let _ = navigate(guild, channel, Some(message));
      }
   }
}

fn pictures_enabled() -> bool {
   switch("avatar", true) && written("style") != "toast"
}

fn picture(user: u64, person: Option<&Value>) -> Option<String> {
   pictures_enabled().then(|| {
      logic::avatar(
         user,
         person.and_then(|person| text(person, "avatar")).as_deref(),
      )
   })
}

fn first(notice: Notice) -> Option<u64> {
   let time = now();
   let most = with_rules(|rules| rules.most);
   STATE.with_borrow_mut(|state| {
      (state.delivery.first(notice, time) && state.delivery.room(time, most))
         .then_some(state.account)
   })
}

fn admit(account: u64) -> bool {
   let most = with_rules(|rules| rules.most);
   let time = now();
   STATE.with_borrow_mut(|state| state.account == account && state.delivery.allow(time, most))
}

/// A friend request came in (type 3) or someone new became a friend (type 1).
async fn friend_activity(json: &Value, user: u64, kind: Option<u64>) {
   let Some(kind) = kind else { return };
   let line = match kind {
      3 => "sent you a friend request",
      1 => "is now your friend",
      _ => return,
   };
   if !switch("friendActivity", true) {
      return;
   }
   let person = json.get("user");
   let bot = person.as_ref().is_some_and(|person| flag(person, "bot"));
   let (ignored, dnd) = with_rules(|rules| (rules.ignores(user, bot), rules.respect_dnd));
   if ignored || current_user().is_none_or(|me| me == user) {
      return;
   }
   let Some(account) = first(Notice::Relationship(user, kind)) else {
      return;
   };
   if (dnd && do_not_disturb().await) || !admit(account) {
      return;
   }
   let name = person
      .as_ref()
      .and_then(|person| text(person, "global_name").or_else(|| text(person, "username")))
      .unwrap_or_else(|| "Someone".to_owned());
   show(&name, line, picture(user, person.as_ref()), None, false);
}

async fn message(payload: &Payload) {
   let (Some(me), Some(author_id), Some(channel), Some(message)) = (
      current_user(),
      payload.author(),
      payload.channel(),
      payload.id(),
   ) else {
      return;
   };
   if author_id == me {
      return;
   }
   let Some(account) = first(Notice::Message(message)) else {
      return;
   };
   if current_place().channel == Some(channel) {
      return;
   }
   let json = payload.json();
   let Some(author) = json.get("author") else {
      return;
   };
   let guild = payload.guild();
   let server = guild.unwrap_or(0);
   let mut seen = Seen {
      me,
      author: author_id,
      channel,
      place: Place::of(id(&json, "channel_type"), guild),
      bot: flag(&author, "bot"),
      open: false,
   };
   let (decision, dnd) = with_rules(|rules| (logic::verdict(&seen, rules), rules.respect_dnd));
   if decision == Verdict::Skip || (dnd && do_not_disturb().await) {
      return;
   }
   let revision = STATE.with_borrow(|state| state.channel_revision);
   let info = match (decision, seen.place) {
      (Verdict::Show, Some(Place::Dm)) => None,
      _ => channel_settings(server, channel).await,
   };
   if decision == Verdict::ResolvePrivate {
      seen.place = Place::of(info.as_ref().and_then(|info| info.kind), guild);
   }
   let Some(place) = seen.place else { return };
   let (decision, friends) = with_rules(|rules| (logic::verdict(&seen, rules), rules.friends));
   let mut content = None;
   let mut mentions = None;
   let wanted = match decision {
      Verdict::Show => true,
      Verdict::UnlessMuted => info.as_ref().is_some_and(|info| !info.muted),
      Verdict::AsServer => {
         let normal = info.as_ref().is_some_and(|info| {
            let mentioned = !info.muted && info.level == Level::Mentions && {
               mentions = json.get("mentions").map(|list| list.items());
               mentions.as_ref().map_or_else(
                  || {
                     logic::mentions_user(content.insert(payload.content().unwrap_or_default()), me)
                  },
                  |people| people.iter().any(|user| id(user, "id") == Some(me)),
               )
            };
            logic::server_wants(info.muted, info.level, mentioned)
         });
         normal || (friends && is_friend(author_id).await)
      },
      Verdict::Skip | Verdict::ResolvePrivate => false,
   };
   if !wanted
      || STATE.with_borrow(|state| {
         state.channel_revision != revision || (dnd && state.dnd == Some(true))
      })
      || current_place().channel == Some(channel)
      || !admit(account)
   {
      return;
   }
   let name = json
      .get("member")
      .and_then(|member| text(&member, "nick"))
      .or_else(|| text(&author, "global_name"))
      .or_else(|| text(&author, "username"))
      .unwrap_or_else(|| "Someone".to_owned());
   let content = content.unwrap_or_else(|| payload.content().unwrap_or_default());
   let people: Vec<(u64, String)> = if content.contains("<@") {
      mentions
         .or_else(|| json.get("mentions").map(|list| list.items()))
         .unwrap_or_default()
         .iter()
         .filter_map(|user| {
            let shown = text(user, "global_name").or_else(|| text(user, "username"))?;
            Some((id(user, "id")?, shown))
         })
         .collect()
   } else {
      Vec::new()
   };
   let files = if content.trim().is_empty() {
      json.get("attachments").map_or(0, |list| list.items().len())
   } else {
      0
   };
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped"
   )]
   let limit = number("length", 500.0, 10.0, 2000.0) as usize;
   let body = logic::preview(&logic::plain(&content, &people), files, limit);
   let channel_name = info.as_ref().and_then(|info| info.name.as_deref());
   let (title, body) = match place {
      Place::Dm => (name, body),
      Place::Group => {
         (
            logic::cut(channel_name.unwrap_or("Group message"), 20),
            format!("{name}: {body}"),
         )
      },
      Place::Server => {
         let server = info
            .as_ref()
            .and_then(|info| info.server.as_deref())
            .unwrap_or("Unknown Server");
         let title = channel_name.map_or_else(
            || server.to_owned(),
            |channel| format!("{server} \u{203A} #{channel}"),
         );
         (title, format!("{name}: {body}"))
      },
   };
   show(
      &title,
      &body,
      picture(author_id, Some(&author)),
      Some((guild, channel, message)),
      false,
   );
}
