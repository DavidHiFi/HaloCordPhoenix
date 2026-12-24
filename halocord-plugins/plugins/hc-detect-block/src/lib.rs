//! Detect Block: guesses who has blocked you and warns you when they are around.
//!
//! Ported from TestCord's `DetectBlock`. Discord sends the account of someone who blocked you
//! but not their profile, and every profile it loads for you is read for that at no extra cost.
//! It is a guess: Discord never says so outright.
//!
//! Phoenix cannot hold a voice join back, so "Join voice?" opens as you connect and "Don't join"
//! takes you out again. The badge has no tooltip and the window has no artwork on top, as plugins
//! have no hook for the first and Discord's picture is an SVG file.

mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
      VecDeque,
   },
   future::{
      Future,
      poll_fn,
   },
   pin::Pin,
   task::Poll,
};

use exports::sunbird::plugin::ui_handler;
use logic::{
   Seen,
   Verdict,
   Warning,
};
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Request,
      Route,
      get,
      observe,
   },
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Body,
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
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
      Decorator,
      Dialog,
      DialogSize,
      Glyph,
      GlyphArt,
      Image,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Piece,
      Rendered,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      decorate,
      open_dialog,
      toast,
   },
   voice,
};
use sunbird_sdk::{
   Api,
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
#[expect(clippy::struct_excessive_bools, reason = "one switch per setting")]
struct Options {
   #[setting(
      key = "showModal",
      title = "Show warnings",
      description = "Show the blocked user warning windows. Off turns off all three below",
      default = true
   )]
   warnings:    bool,
   #[setting(
      key = "voiceJoinModal",
      title = "Joining voice",
      description = "Ask when you join a voice channel with someone who blocked you",
      default = true
   )]
   voice_join:  bool,
   #[setting(
      key = "voiceWarn",
      title = "Staying in voice",
      description = "Ask before staying in a voice channel someone who blocked you joined",
      default = true
   )]
   voice_leave: bool,
   #[setting(
      key = "groupWarn",
      title = "Staying in a group",
      description = "Ask before staying in a group DM with someone who blocked you",
      default = true
   )]
   group:       bool,
   #[setting(
      key = "markNames",
      title = "Badge on names",
      description = "Show a badge beside the names of people who seem to have blocked you",
      default = true
   )]
   mark_names:  bool,
   #[setting(
      key = "label",
      title = "Words in place of the badge",
      description = "Shown beside their names. Empty shows the badge",
      default = ""
   )]
   label:       String,
   #[setting(
      key = "checkNames",
      title = "Check names in chat",
      description = "Also ask Discord about each person whose name shows in chat, one every few seconds",
      default = false
   )]
   check_names: bool,
   #[setting(
      key = "menuRow",
      title = "Menu row",
      description = "Add a check row to the menu on a person",
      default = true
   )]
   menu_row:    bool,
}

impl Options {
   const fn wants(&self, warning: Warning) -> bool {
      self.warnings
         && match warning {
            Warning::VoiceJoin => self.voice_join,
            Warning::VoiceLeave => self.voice_leave,
            Warning::Group => self.group,
         }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Profile,
   Names,
   Voice,
   Row,
   Window,
   Quiet,
   Main,
}

/// The gap between checks made for names in chat.
const NAME_GAP_MS: u32 = 3_000;
const MAX_QUEUE: usize = 50;
/// How many people are asked about at once.
const AT_ONCE: usize = 4;
/// How often, and how many times, a channel you just joined is asked who is in it.
const ROSTER_GAP_MS: u32 = 500;
const ROSTER_TRIES: u32 = 8;
const RED: u32 = 0xFFED_4245;
const BADGE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" fill-rule="evenodd" d="M12 23a11 11 0 1 0 0-22 11 11 0 0 0 0 22Zm0-2.75c1.7 0 3.27-.51 4.58-1.4L5.15 7.42A8.25 8.25 0 0 0 12 20.25Zm6.85-3.67A8.25 8.25 0 0 0 7.42 5.15l11.43 11.43Z" clip-rule="evenodd"/></svg>"#;
const TRIANGLE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" fill-rule="evenodd" d="M10 3.1a2.37 2.37 0 0 1 4 0l8.71 14.75c.84 1.41-.26 3.15-2 3.15H3.29c-1.74 0-2.84-1.74-2-3.15L9.99 3.1Zm3.25 14.65a1.25 1.25 0 1 1-2.5 0 1.25 1.25 0 0 1 2.5 0ZM13.06 14l.37-5.94a1 1 0 0 0-1-1.06h-.87a1 1 0 0 0-1 1.06l.38 5.94a1.06 1.06 0 0 0 2.12 0Z" clip-rule="evenodd"/></svg>"#;

/// The open warning, and the channel its buttons act on.
struct Shown {
   _dialog: Mounted,
   warning: Warning,
   channel: u64,
}

#[derive(Default)]
struct State {
   known:    HashMap<u64, (Verdict, u64)>,
   asking:   HashSet<u64>,
   queue:    VecDeque<u64>,
   draining: bool,
   voice:    Option<u64>,
   seen:     Seen,
   /// A look at the voice channel is running, and whether to look again after it.
   looking:  bool,
   again:    bool,
   /// The people each group was last warned about with.
   groups:   HashMap<u64, Vec<u64>>,
   shown:    Option<Shown>,
   watch:    Option<Interceptor>,
   hooks:    Vec<Subscription>,
   names:    Vec<Decorator>,
   row:      Option<Action>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn known(user: u64) -> Option<Verdict> {
   STATE.with_borrow(|state| {
      let (verdict, at) = *state.known.get(&user)?;
      logic::fresh(at, verdict, now()).then_some(verdict)
   })
}

fn remember(user: u64, verdict: Verdict) {
   STATE.with_borrow_mut(|state| {
      let before = state.known.insert(user, (verdict, now())).map(|(old, _)| old);
      if before != Some(verdict) {
         for names in &state.names {
            names.invalidate(Some(user));
         }
      }
   });
}

/// Asks Discord about `user` unless a recent guess still holds.
async fn check(user: u64) -> Verdict {
   while STATE.with_borrow(|state| state.asking.contains(&user)) {
      sleep(100).await;
   }
   if let Some(verdict) = known(user) {
      return verdict;
   }
   STATE.with_borrow_mut(|state| state.asking.insert(user));
   let verdict = match get(logic::profile_path(user)).await {
      Ok(response) => logic::verdict(response.status, &response.body),
      Err(_) => Verdict::Unknown,
   };
   STATE.with_borrow_mut(|state| state.asking.remove(&user));
   remember(user, verdict);
   verdict
}

/// Those of `people` who seem to have blocked you, in the same order.
async fn blocked_among(people: &[u64]) -> Vec<u64> {
   let mut blocked = Vec::new();
   for some in people.chunks(AT_ONCE) {
      let mut asks: Vec<Pin<Box<dyn Future<Output = Verdict>>>> =
         some.iter().map(|user| Box::pin(check(*user)) as _).collect();
      let mut answers = vec![None; some.len()];
      poll_fn(|cx| {
         for (ask, answer) in asks.iter_mut().zip(&mut answers) {
            if answer.is_none()
               && let Poll::Ready(verdict) = ask.as_mut().poll(cx)
            {
               *answer = Some(verdict);
            }
         }
         if answers.iter().all(Option::is_some) { Poll::Ready(()) } else { Poll::Pending }
      })
      .await;
      let found = some.iter().zip(&answers).filter(|(_, verdict)| **verdict == Some(Verdict::Blocked));
      blocked.extend(found.map(|(user, _)| *user));
   }
   blocked
}

async fn drain() {
   if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.draining, true)) {
      return;
   }
   while let Some(user) = STATE.with_borrow_mut(|state| state.queue.pop_front()) {
      if !Options::load().check_names {
         STATE.with_borrow_mut(|state| state.queue.clear());
         break;
      }
      check(user).await;
      sleep(NAME_GAP_MS).await;
   }
   STATE.with_borrow_mut(|state| state.draining = false);
}

fn snowflake(json: &Value, key: &str) -> Option<u64> {
   id_of(&json.get(key)?)
}

fn id_of(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn cell_text(cell: &Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
   .filter(|text| !text.is_empty())
}

/// One row from the cache.
async fn cached(text: &str, key: String) -> Option<Vec<Option<String>>> {
   match sql(text.to_owned(), vec![key]).await {
      Ok(rows) => Some(rows.rows.first()?.iter().map(cell_text).collect()),
      Err(err) => {
         write(Level::Warn, &format!("cache query failed: {err}"));
         None
      },
   }
}

/// Someone's name and picture.
async fn person(user: u64) -> (String, String) {
   let row = cached(
      "SELECT COALESCE(json_extract(CAST(v AS TEXT), '$.global_name'), \
       json_extract(CAST(v AS TEXT), '$.username')), json_extract(CAST(v AS TEXT), '$.avatar') \
       FROM users WHERE k = ? LIMIT 1",
      format!("{user:020}"),
   )
   .await
   .unwrap_or_default();
   let mut cells = row.into_iter();
   let name = cells.next().flatten().unwrap_or_else(|| "Unknown user".to_owned());
   let avatar = cells.next().flatten().map_or_else(
      || format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user >> 22) % 6),
      |hash| format!("https://cdn.discordapp.com/avatars/{user}/{hash}.png?size=64"),
   );
   (name, avatar)
}

/// The other people in group `channel`, sorted, or none when it is not a group.
async fn group_people(channel: u64) -> Option<Vec<u64>> {
   let row = cached(
      "SELECT json_extract(CAST(v AS TEXT), '$.type'), \
       json_extract(CAST(v AS TEXT), '$.recipient_ids') FROM channels WHERE k = ? LIMIT 1",
      format!("{:020}:{channel:020}", 0),
   )
   .await?;
   if row.first()?.as_deref() != Some("3") {
      return None;
   }
   let list = Value::parse(row.get(1)?.as_deref()?).filter(|list| list.kind() == Kind::Array)?;
   Some(others(list.items().iter().filter_map(id_of)))
}

/// `people` without you, sorted, each once.
fn others(people: impl Iterator<Item = u64>) -> Vec<u64> {
   let me = current_user();
   let mut people: Vec<u64> = people.filter(|user| Some(*user) != me).collect();
   people.sort_unstable();
   people.dedup();
   people
}

async fn voice_people(channel: u64) -> Vec<u64> {
   match voice::participants(Some(channel)).await {
      Ok(people) => others(people.iter().map(|person| person.user)),
      Err(_) => Vec::new(),
   }
}

fn in_voice(channel: u64) -> bool {
   STATE.with_borrow(|state| state.voice == Some(channel))
}

/// You connected to `channel`: asks about whoever is already there.
async fn joined(channel: u64) {
   let mut people = Vec::new();
   for _ in 0..ROSTER_TRIES {
      people = voice_people(channel).await;
      if !people.is_empty() || !in_voice(channel) {
         break;
      }
      sleep(ROSTER_GAP_MS).await;
   }
   if people.is_empty() || !Options::load().wants(Warning::VoiceJoin) {
      return;
   }
   let blocked = blocked_among(&people).await;
   if !in_voice(channel) {
      return;
   }
   let warn = STATE.with_borrow_mut(|state| state.seen.settle(people, &blocked));
   if warn {
      show(Warning::VoiceJoin, channel, &blocked).await;
   }
}

/// Someone came to or left your voice channel.
async fn look(channel: u64) {
   let busy = STATE.with_borrow_mut(|state| {
      state.again = state.looking;
      std::mem::replace(&mut state.looking, true)
   });
   if busy {
      return;
   }
   loop {
      look_once(channel).await;
      let again = STATE.with_borrow_mut(|state| {
         let again = std::mem::take(&mut state.again) && state.voice == Some(channel);
         state.looking = again;
         again
      });
      if !again {
         break;
      }
   }
}

async fn look_once(channel: u64) {
   if !Options::load().wants(Warning::VoiceLeave) {
      return;
   }
   let people = voice_people(channel).await;
   if !STATE.with_borrow_mut(|state| state.seen.someone_new(&people)) {
      return;
   }
   let blocked = blocked_among(&people).await;
   // Whoever came or went meanwhile brings another look.
   if !in_voice(channel) || voice_people(channel).await != people {
      return;
   }
   let warn = STATE.with_borrow_mut(|state| state.seen.settle(people, &blocked));
   if warn {
      show(Warning::VoiceLeave, channel, &blocked).await;
   }
}

async fn voice_state(json: &Value) {
   let (Some(me), Some(user)) = (current_user(), snowflake(json, "user_id")) else {
      return;
   };
   let channel = snowflake(json, "channel_id");
   if user != me {
      let mine = STATE.with_borrow(|state| {
         let mine = state.voice?;
         (channel == Some(mine) || state.seen.has(user)).then_some(mine)
      });
      if let Some(mine) = mine {
         look(mine).await;
      }
      return;
   }
   let moved = STATE.with_borrow_mut(|state| {
      let moved = state.voice != channel;
      if moved {
         state.voice = channel;
         state.seen = Seen::default();
         if state.shown.as_ref().is_some_and(|shown| shown.warning != Warning::Group) {
            state.shown = None;
         }
      }
      moved
   });
   if moved && let Some(channel) = channel {
      joined(channel).await;
   }
}

/// You opened `channel`: when it is a group, asks about the people in it.
async fn opened(channel: u64) {
   if !Options::load().wants(Warning::Group) {
      return;
   }
   let Some(people) = group_people(channel).await else {
      return;
   };
   if STATE.with_borrow(|state| state.groups.get(&channel) == Some(&people)) {
      return;
   }
   let blocked = blocked_among(&people).await;
   if blocked.is_empty() {
      STATE.with_borrow_mut(|state| state.groups.remove(&channel));
      return;
   }
   let fresh =
      STATE.with_borrow_mut(|state| state.groups.insert(channel, people.clone()) != Some(people));
   if fresh {
      show(Warning::Group, channel, &blocked).await;
   }
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn text(value: &str) -> Result<Node, UiError> {
   Node::create(Hook::Window.into(), &Component::Text(Text {
      value: value.to_owned(),
      style: TextStyle::Body,
      color: None,
   }))
}

fn button(tag: Hook, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(tag.into(), &Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   }))
}

/// A picture with words beside it.
fn line(picture: &Component, words: &str) -> Result<Node, UiError> {
   let row = Node::create(Hook::Window.into(), &Component::Row(stack(Space::Md, Align::Center)))?;
   row.insert(&Node::create(Hook::Window.into(), picture)?, None);
   row.insert(&text(words)?, None);
   Ok(row)
}

async fn show(warning: Warning, channel: u64, blocked: &[u64]) {
   let mut names = Vec::new();
   let mut picture = String::new();
   for user in blocked {
      let (name, avatar) = person(*user).await;
      if picture.is_empty() {
         picture = avatar;
      }
      names.push(name);
   }
   let recipe = warning.recipe();
   let opened = (|| {
      let window = Hook::Window.into();
      let root = Node::create(window, &Component::Column(stack(Space::Md, Align::Stretch)))?;
      let avatar = Component::Image(Image {
         url:    picture,
         width:  32,
         height: 32,
      });
      root.insert(&line(&avatar, &logic::who_is_here(&names))?, None);
      root.insert(&Node::create(window, &Component::Divider)?, None);
      let triangle = Component::Icon(Icon::Svg(TRIANGLE.to_owned()));
      root.insert(&line(&triangle, recipe.hearing)?, None);
      let footer = Node::create(window, &Component::Row(stack(Space::Sm, Align::Center)))?;
      footer.insert(&button(Hook::Quiet, recipe.buttons[0], ButtonStyle::Secondary)?, None);
      footer.insert(&button(Hook::Main, recipe.buttons[1], ButtonStyle::Primary)?, None);
      open_dialog(
         &Dialog {
            title:    recipe.title.to_owned(),
            subtitle: Some(recipe.subtitle.to_owned()),
            size:     DialogSize::Medium,
         },
         &root,
         Some(&footer),
      )
   })();
   match opened {
      Ok(dialog) => STATE.with_borrow_mut(|state| {
         state.shown = Some(Shown {
            _dialog: dialog,
            warning,
            channel,
         });
      }),
      Err(err) => write(Level::Warn, &format!("warning window: {}", err.name())),
   }
}

/// Leaves the voice channel or the group that `shown` is about.
async fn leave(shown: Shown) {
   let Shown {
      warning,
      channel,
      ..
   } = shown;
   let left = if warning == Warning::Group {
      let gone = send(Write {
         method: WriteMethod::Delete,
         path:   format!("/channels/{channel}"),
         body:   None,
      })
      .await;
      gone.is_ok_and(|reply| reply.status < 300)
   } else if in_voice(channel) {
      voice::leave().await.is_ok()
   } else {
      true
   };
   if !left {
      toast("Discord did not let you leave. Try leaving by hand");
   }
}

fn place_names(on: bool) {
   let mut names = Vec::new();
   if on {
      for place in [Decoration::AuthorName, Decoration::MemberName] {
         if let Ok(decorator) = decorate(Hook::Names.into(), place.name(), 0) {
            names.push(decorator);
         }
      }
   }
   STATE.with_borrow_mut(|state| state.names = names);
}

fn place_row(on: bool) {
   STATE.with_borrow_mut(|state| state.row = None);
   if !on {
      return;
   }
   let row = MenuAction {
      row:         Choice {
         label:  "Did they block me?".to_owned(),
         icon:   None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   if let Ok(action) = add_menu_action(Hook::Row.into(), MenuTarget::User, &row) {
      STATE.with_borrow_mut(|state| state.row = Some(action));
   }
}

struct DetectBlock;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read, discord_write, voice],
   enabled: false,
   description: "Detects users who have blocked you and warns when they appear in voice channels or group DMs",
   version: "0.2.0",
   author: "HaloCord (from TestCord's DetectBlock)",
)]
impl Plugin for DetectBlock {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let voice_hook = subscribe(Hook::Voice.into(), Event::VoiceStateUpdate.name(), all)
         .map_err(|err: GatewayError| err.name().to_owned())?;
      let watch = observe(Hook::Profile.into(), &Route {
         method:   Some(Method::Get),
         endpoint: Endpoint::Named(Api::Profile.name().to_owned()),
      });
      STATE.with_borrow_mut(|state| {
         state.hooks = vec![voice_hook];
         state.watch = Some(watch);
      });
      let options = Options::load();
      place_names(options.mark_names);
      place_row(options.menu_row);
      // Already in a channel as the plugin starts is not joining one.
      if let Ok(now) = voice::state().await {
         STATE.with_borrow_mut(|state| state.voice = state.voice.or(now.channel));
      }
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::MarkNames => place_names(settings.mark_names),
         OptionsKey::MenuRow => place_row(settings.menu_row),
         OptionsKey::Label | OptionsKey::CheckNames => STATE.with_borrow(|state| {
            for names in &state.names {
               names.invalidate(None);
            }
         }),
         _ => STATE.with_borrow_mut(|state| {
            state.seen = Seen::default();
            state.groups.clear();
         }),
      }
   }

   async fn account_switched(_user: u64) {
      STATE.with_borrow_mut(|state| {
         state.known.clear();
         state.queue.clear();
         state.groups.clear();
         state.seen = Seen::default();
         state.voice = None;
         state.shown = None;
      });
   }

   async fn place_changed(place: Place) {
      if let Some(channel) = place.channel {
         opened(channel).await;
      }
   }

   async fn discord_response(_tag: Hook, request: Request, status: u16, body: &Body) {
      let (Some(user), Some(text)) = (request.user, body.text()) else {
         return;
      };
      if Some(user) == current_user() {
         return;
      }
      let verdict = logic::verdict(status, &text);
      if verdict != Verdict::Unknown {
         remember(user, verdict);
      }
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      voice_state(&payload.json()).await;
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      if Some(id) == current_user() {
         return None;
      }
      let verdict = known(id);
      if verdict == Some(Verdict::Blocked) {
         let label = Options::load().label;
         let label = label.trim();
         let icons = if label.is_empty() {
            vec![Glyph {
               art:   GlyphArt::Svg(BADGE.to_owned()),
               color: Some(RED),
               uri:   None,
            }]
         } else {
            Vec::new()
         };
         return Some(Rendered {
            pieces: vec![Piece {
               text: if label.is_empty() { String::new() } else { format!(" {label}") },
               color: Some(RED),
               icons,
            }],
            tint:   None,
         });
      }
      if verdict.is_none() && Options::load().check_names {
         let queued = STATE.with_borrow_mut(|state| {
            let fresh = state.queue.len() < MAX_QUEUE && !state.queue.contains(&id);
            if fresh {
               state.queue.push_back(id);
            }
            fresh
         });
         if queued {
            defer(Hook::Names.into(), id);
         }
      }
      None
   }

   async fn deferred(_tag: Hook, _id: u64) {
      drain().await;
   }

   async fn ui_event(tag: Hook, event: ui_handler::Event, _place: Place) {
      let main = match (tag, event) {
         (Hook::Quiet, ui_handler::Event::Press) => false,
         (Hook::Main, ui_handler::Event::Press) => true,
         (Hook::Window, ui_handler::Event::Dismissed) => {
            // Closing "Join voice?" without an answer is not joining, as in the original.
            STATE.with_borrow(|state| {
               state.shown.as_ref().is_some_and(|shown| shown.warning == Warning::VoiceJoin)
            })
         },
         _ => return,
      };
      let shown = STATE.with_borrow_mut(|state| state.shown.take());
      if main && let Some(shown) = shown {
         leave(shown).await;
      }
   }

   fn menu_action_visible(_tag: Hook, target: MenuTarget, id: u64) -> bool {
      target == MenuTarget::User && Some(id) != current_user()
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, target: MenuTarget, id: u64) {
      if target != MenuTarget::User {
         return;
      }
      toast(match check(id).await {
         Verdict::Blocked => "Looks like they blocked you: Discord left out their profile",
         Verdict::Clear => "No sign they blocked you",
         Verdict::Unknown => "Could not tell. Try again in a moment",
      });
   }
}
