//! Edit Users (Vencord's EditUsers): give people a name, pronouns, banner colour and tag only you
//! see, and turn off their server nicknames, server avatars or server banners.
//!
//! Right-click a person and pick Edit User. Names show at once everywhere through Sunbird's local
//! rename. The rest is rewritten on this device as user and member data arrives and as messages,
//! search, pins and profiles load, so a change shows on what loads next and everywhere after a
//! restart. Nothing is sent to Discord.
//!
//! Not here, and why:
//! - Username colour: Custom User Colors does it.
//! - Avatar and banner pictures from a link: Discord's data carries image hashes on its own CDN, and
//!   Sunbird has no hook that swaps an image's source.
//! - Decorations, effects, nameplates and frames: these are shop items, not free text.
//! - The Original Poster tag: it is drawn from the thread, not from the user.

mod logic;

use std::{
   cell::RefCell,
   collections::BTreeMap,
};

use exports::sunbird::plugin::{
   rewrite_handler,
   ui_handler,
};
use hcs_logic::json::string as quote;
use logic::{
   Edit,
   Nick,
   SWITCHES,
   Tag as Badge,
};
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Response,
      Route,
   },
   discord_write::intercept_responses,
   entities::Body,
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   host::defer,
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   rewrite::{
      LocalOverride,
      intercept,
      rename_user,
      set_raw_json,
   },
   settings,
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Checkbox,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      MenuTarget,
      MessageAction,
      Mounted,
      Node,
      Select,
      SelectEntry,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Api;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "overrides",
      title = "Edits",
      description = "One person per line: user id = name | pronouns | #banner colour | tag | switches. The menu fills this in, and copying it is your backup",
      default = "",
      multiline
   )]
   overrides: String,
   #[setting(key = "menu", title = "Edit from the menu", description = "Add Edit User and Reset edits to a person's right-click menu", default = true)]
   menu:      bool,
}

const EDIT: u32 = 1;
const RESET: u32 = 2;
const DIALOG: u32 = 3;
const NAME: u32 = 4;
const PRONOUNS: u32 = 5;
const COLOUR: u32 = 6;
const TAG: u32 = 7;
const SAVE: u32 = 8;
const CLEAR: u32 = 9;
const CANCEL: u32 = 10;
const APPLY: u32 = 11;
/// The switches' checkboxes are `SWITCH + index`.
const SWITCH: u32 = 20;

/// Gateway events that carry users or members.
const EVENTS: [&str; 18] = [
   "READY",
   "GUILD_CREATE",
   "INITIAL_GUILD",
   "GUILD_MEMBERS_CHUNK",
   "GUILD_MEMBER_ADD",
   "GUILD_MEMBER_UPDATE",
   "GUILD_MEMBER_LIST_UPDATE",
   "THREAD_MEMBERS_UPDATE",
   "MESSAGE_CREATE",
   "MESSAGE_UPDATE",
   "TYPING_START",
   "VOICE_STATE_UPDATE",
   "MESSAGE_REACTION_ADD",
   "PRESENCE_UPDATE",
   "USER_UPDATE",
   "RELATIONSHIP_ADD",
   "RELATIONSHIP_UPDATE",
   "CHANNEL_CREATE",
];

struct Editing {
   user:     u64,
   draft:    Edit,
   colour:   String,
   tag:      Option<Node>,
   switches: Vec<Node>,
   _dialog:  Option<Mounted>,
}

#[derive(Default)]
struct State {
   edits:    BTreeMap<u64, Edit>,
   /// Names on screen now through Sunbird's rename, with the handles that keep them there.
   shown:    BTreeMap<u64, (String, LocalOverride)>,
   editing:  Option<Editing>,
   hooks:    Vec<Subscription>,
   watchers: Vec<Interceptor>,
   rows:     Vec<Action>,
   /// Bumped so only the newest rename run keeps going.
   run:      u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn edit_for(id: Option<u64>) -> Option<Edit> {
   let id = id?;
   STATE.with_borrow(|state| state.edits.get(&id).cloned())
}

fn id_of(value: &Value) -> Option<u64> {
   value.get("id")?.text()?.parse().ok()
}

fn boolean(value: &Value, key: &str) -> bool {
   value.get(key).and_then(|flag| flag.boolean()).unwrap_or(false)
}

/// Runs `fix` on the object at `path` under `value`, writing each changed level back. A step ending
/// in `[]` runs on every item of that array.
fn at(value: &Value, path: &[&str], fix: &dyn Fn(&Value) -> bool) -> bool {
   let Some((step, rest)) = path.split_first() else {
      return fix(value);
   };
   let (key, many) = step.strip_suffix("[]").map_or((*step, false), |key| (key, true));
   let Some(child) = value.get(key) else {
      return false;
   };
   if !many {
      return child.kind() == Kind::Object && at(&child, rest, fix) && value.set(key, &child.to_text());
   }
   if child.kind() != Kind::Array {
      return false;
   }
   let items = child.items();
   let mut changed = false;
   for item in items.iter().filter(|item| item.kind() == Kind::Object) {
      changed |= at(item, rest, fix);
   }
   changed && value.set(key, &format!("[{}]", items.iter().map(Value::to_text).collect::<Vec<_>>().join(",")))
}

/// Applies a person's edits to a user object.
fn user(value: &Value) -> bool {
   let Some(edit) = edit_for(id_of(value)) else {
      return false;
   };
   let mut changed = false;
   if !edit.name.is_empty() {
      changed |= value.set("global_name", &quote(&edit.name));
      changed |= value.set("username", &quote(&edit.name));
   }
   if let Some(colour) = edit.banner {
      changed |= value.set("accent_color", &colour.to_string());
      changed |= value.get("banner").is_some() && value.set("banner", "null");
   }
   if edit.on(2) && value.get("avatar").is_some() {
      changed |= value.set("avatar", "null");
   }
   if edit.tag != Badge::Default {
      let (bot, system) = edit.tag.flags(boolean(value, "bot"), boolean(value, "system"));
      changed |= value.set("bot", &bot.to_string());
      changed |= value.set("system", &system.to_string());
   }
   changed
}

/// Applies `id`'s edits to a server member, and to the user inside it.
fn member_of(value: &Value, id: Option<u64>) -> bool {
   let mut changed = at(value, &["user"], &user);
   let id = id.or_else(|| value.get("user").and_then(|inner| id_of(&inner))).or_else(|| {
      value.get("user_id")?.text()?.parse().ok()
   });
   let Some(edit) = edit_for(id) else {
      return changed;
   };
   match edit.nick(value.get("nick").and_then(|nick| nick.text()).as_deref()) {
      Nick::Keep => {},
      Nick::Set(name) => changed |= value.set("nick", &quote(&name)),
      Nick::Clear => changed |= value.set("nick", "null"),
   }
   if (edit.on(2) || edit.on(3)) && value.get("avatar").is_some() {
      changed |= value.set("avatar", "null");
   }
   if edit.on(4) && value.get("banner").is_some() {
      changed |= value.set("banner", "null");
   }
   changed
}

fn member(value: &Value) -> bool {
   member_of(value, None)
}

/// Applies edits to a message's author, their member, the people it mentions and the message it
/// replies to.
fn message(value: &Value) -> bool {
   let author = value.get("author").and_then(|author| id_of(&author));
   let mut changed = at(value, &["author"], &user);
   changed |= at(value, &["member"], &|inner| member_of(inner, author));
   changed |= at(value, &["mentions[]"], &|mention| {
      let id = id_of(mention);
      user(mention) | at(mention, &["member"], &|inner| member_of(inner, id))
   });
   changed |= at(value, &["referenced_message"], &message);
   changed
}

/// Applies edits to a gateway event's data.
fn event(name: &str, value: &Value) -> bool {
   let paths: &[&[&str]] = match name {
      "READY" => {
         let mut changed = at(value, &["user"], &user);
         let paths: [&[&str]; 3] = [&["users[]"], &["private_channels[]", "recipients[]"], &["relationships[]", "user"]];
         for path in paths {
            changed |= at(value, path, &user);
         }
         return changed | at(value, &["guilds[]", "members[]"], &member);
      },
      "GUILD_CREATE" | "INITIAL_GUILD" | "GUILD_MEMBERS_CHUNK" => &[&["members[]"]],
      "GUILD_MEMBER_ADD" | "GUILD_MEMBER_UPDATE" => return member(value),
      "GUILD_MEMBER_LIST_UPDATE" => &[&["ops[]", "items[]", "member"], &["ops[]", "item", "member"]],
      "THREAD_MEMBERS_UPDATE" => &[&["added_members[]", "member"]],
      "MESSAGE_CREATE" | "MESSAGE_UPDATE" => return message(value),
      "TYPING_START" | "VOICE_STATE_UPDATE" | "MESSAGE_REACTION_ADD" => &[&["member"]],
      "USER_UPDATE" => return user(value),
      "PRESENCE_UPDATE" | "RELATIONSHIP_ADD" | "RELATIONSHIP_UPDATE" => return at(value, &["user"], &user),
      "CHANNEL_CREATE" => return at(value, &["recipients[]"], &user),
      _ => return false,
   };
   paths.iter().fold(false, |changed, path| changed | at(value, path, &member))
}

/// Applies edits to a profile: its user, its pronouns and banner colour, and its server member.
fn profile(value: &Value) -> bool {
   let id = value.get("user").and_then(|inner| id_of(&inner));
   let mut changed = at(value, &["user"], &user);
   changed |= at(value, &["guild_member"], &|inner| member_of(inner, id));
   let Some(edit) = edit_for(id) else {
      return changed;
   };
   changed |= at(value, &["user_profile"], &|inner| {
      let mut changed = !edit.pronouns.is_empty() && inner.set("pronouns", &quote(&edit.pronouns));
      if let Some(colour) = edit.banner {
         changed |= inner.set("accent_color", &colour.to_string());
         changed |= inner.get("banner").is_some() && inner.set("banner", "null");
      }
      changed
   });
   if edit.on(4) {
      changed |= at(value, &["guild_member_profile"], &|inner| inner.get("banner").is_some() && inner.set("banner", "null"));
   }
   changed
}

/// Walks a loaded body (a message, a list of them, search results or pins). Its new text when
/// anything changed.
fn walk(value: &Value) -> Option<String> {
   match value.kind() {
      Kind::Array => {
         let mut changed = false;
         let texts: Vec<String> =
            value.items().iter().map(|item| walk(item).inspect(|_| changed = true).unwrap_or_else(|| item.to_text())).collect();
         changed.then(|| format!("[{}]", texts.join(",")))
      },
      Kind::Object if value.get("user_profile").is_some() => profile(value).then(|| value.to_text()),
      Kind::Object if value.get("author").is_some() && value.get("id").is_some() => message(value).then(|| value.to_text()),
      Kind::Object => {
         let mut changed = false;
         for (key, child) in value.entries() {
            if matches!(child.kind(), Kind::Array | Kind::Object)
               && let Some(text) = walk(&child)
            {
               changed |= value.set(&key, &text);
            }
         }
         changed.then(|| value.to_text())
      },
      _ => None,
   }
}

fn row(label: &str, danger: bool, conditional: bool) -> MessageAction {
   MessageAction { row: Choice { label: label.to_owned(), icon: None, danger }, priority: 0, conditional, children: Vec::new() }
}

fn rows(wanted: bool) -> Vec<Action> {
   if !wanted {
      return Vec::new();
   }
   [(EDIT, row("Edit User", false, false)), (RESET, row("Reset edits", true, true))]
      .iter()
      .filter_map(|(tag, action)| {
         add_menu_action(*tag, MenuTarget::User, action)
            .inspect_err(|err| write(Level::Info, &format!("hc-edit-users: no menu row: {}", err.name())))
            .ok()
      })
      .collect()
}

/// Reads the saved edits into the cache and lines the names on screen up with them.
fn reload(overrides: &str) {
   let edits = logic::parse(overrides);
   let run = STATE.with_borrow_mut(|state| {
      state.edits = edits;
      state.run += 1;
      state.run
   });
   defer(APPLY, run);
}

/// Names to show with Sunbird's rename: people with a name who do not prefer their nicknames.
fn wanted_names() -> BTreeMap<u64, String> {
   STATE.with_borrow(|state| {
      state.edits.iter().filter(|(_, edit)| !edit.name.is_empty() && !edit.on(1)).map(|(id, edit)| (*id, edit.name.clone())).collect()
   })
}

async fn apply(run: u64) {
   let wanted = wanted_names();
   let show: Vec<(u64, String)> = STATE.with_borrow_mut(|state| {
      state.shown.retain(|id, (name, _)| wanted.get(id) == Some(name));
      wanted.into_iter().filter(|(id, _)| !state.shown.contains_key(id)).collect()
   });
   for (id, name) in show {
      if STATE.with_borrow(|state| state.run != run) {
         return;
      }
      match rename_user(id, None, name.clone()).await {
         Ok(handle) => STATE.with_borrow_mut(|state| {
            state.shown.insert(id, (name, handle));
         }),
         Err(err) => write(Level::Info, &format!("hc-edit-users: could not rename {id}: {err}")),
      }
   }
}

/// Saves `edit` for `id`, or forgets the person when it is empty.
fn save(id: u64, edit: Edit) -> &'static str {
   let mut edits = logic::parse(&Options::load().overrides);
   let note = if edit.is_empty() {
      edits.remove(&id);
      "Edits reset."
   } else {
      edits.insert(id, edit);
      "Saved. It shows on what loads next, and everywhere after a restart."
   };
   let text = logic::render(&edits);
   settings::set("overrides", &settings::Value::Text(text.clone()));
   reload(&text);
   note
}

fn button(tag: u32, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(tag, &Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled: false }))
}

fn input(tag: u32, initial: &str, placeholder: &str) -> Result<Node, UiError> {
   Node::create(tag, &Component::Input(Input {
      initial:     initial.to_owned(),
      placeholder: placeholder.to_owned(),
      style:       InputStyle::Plain,
      multiline:   false,
   }))
}

fn label(text: &str) -> Result<Node, UiError> {
   Node::create(DIALOG, &Component::Text(Text { value: text.to_owned(), style: TextStyle::Label, color: None }))
}

fn tags(selected: Badge) -> Select {
   Select {
      entries:  Badge::ALL.iter().map(|(_, word, name)| SelectEntry { value: (*word).to_owned(), label: (*name).to_owned() }).collect(),
      selected: Some(selected.word().to_owned()),
   }
}

fn open_editor(id: u64) {
   let draft = logic::parse(&Options::load().overrides).remove(&id).unwrap_or_default();
   let colour = draft.banner.map(|colour| format!("#{colour:06X}")).unwrap_or_default();
   let built = (|| -> Result<(Node, Node, Node, Vec<Node>), UiError> {
      let root = Node::create(DIALOG, &Component::Column(Stack { gap: Space::Sm, align: Align::Start, wrap: false }))?;
      root.insert(&label("Name")?, None);
      root.insert(&input(NAME, &draft.name, "Their name, for you only")?, None);
      root.insert(&label("Pronouns")?, None);
      root.insert(&input(PRONOUNS, &draft.pronouns, "Shown on their profile")?, None);
      root.insert(&label("Banner colour")?, None);
      root.insert(&input(COLOUR, &colour, "#89B4FA")?, None);
      root.insert(&label("Tag")?, None);
      let tag = Node::create_select(TAG, &tags(draft.tag))?;
      root.insert(&tag, None);
      let mut switches = Vec::new();
      for (index, (_, name)) in (0_u32..).zip(SWITCHES) {
         let node = Node::create_checkbox(SWITCH + index, &Checkbox { label: name.to_owned(), checked: draft.on(index as usize) })?;
         root.insert(&node, None);
         switches.push(node);
      }
      let footer = Node::create(DIALOG, &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
      footer.insert(&button(CANCEL, "Cancel", ButtonStyle::Secondary)?, None);
      footer.insert(&button(CLEAR, "Reset", ButtonStyle::Danger)?, None);
      footer.insert(&button(SAVE, "Save", ButtonStyle::Primary)?, None);
      Ok((root, footer, tag, switches))
   })();
   let opened = built.and_then(|(root, footer, tag, switches)| {
      let dialog = Dialog { title: "Edit User".to_owned(), subtitle: Some("Only you see these changes".to_owned()), size: DialogSize::Small };
      open_dialog(&dialog, &root, Some(&footer)).map(|mounted| (mounted, tag, switches))
   });
   match opened {
      Ok((mounted, tag, switches)) => STATE.with_borrow_mut(|state| {
         state.editing = Some(Editing { user: id, draft, colour, tag: Some(tag), switches, _dialog: Some(mounted) });
      }),
      Err(err) => toast(&format!("Edit Users: could not open ({})", err.name())),
   }
}

fn draft(change: impl FnOnce(&mut Editing)) {
   STATE.with_borrow_mut(|state| {
      if let Some(editing) = &mut state.editing {
         change(editing);
      }
   });
}

/// Closes the editor, saving the draft when `keep`, or resetting the person when `reset`.
fn finish(keep: bool, reset: bool) {
   let Some(editing) = STATE.with_borrow_mut(|state| state.editing.take()) else {
      return;
   };
   if reset {
      toast(save(editing.user, Edit::default()));
      return;
   }
   if !keep {
      return;
   }
   let mut edit = editing.draft;
   edit.name = logic::clean(&edit.name);
   edit.pronouns = logic::clean(&edit.pronouns);
   edit.banner = logic::colour(&editing.colour);
   if !editing.colour.trim().is_empty() && edit.banner.is_none() {
      toast("Banner colour should look like #89B4FA. Left it out.");
   }
   toast(save(editing.user, edit));
}

struct EditUsers;

#[sunbird_sdk::plugin(
   enabled: false,
   platform: "desktop",
   settings: Options,
   grants: [rewrite, discord_write],
   description: "Edit users' names, pronouns, banner colour and tag, and hide their server nicknames, avatars or banners. Only you see it",
   version: "0.1.0",
   author: "HaloCord (from Vencord's EditUsers by Ven)",
)]
impl Plugin for EditUsers {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let all = Filter { channel: None, guild: None, author: None };
      let hooks = EVENTS
         .into_iter()
         .filter_map(|name| {
            intercept(0, name, all).inspect_err(|err| write(Level::Info, &format!("hc-edit-users: {name}: {err:?}"))).ok()
         })
         .collect();
      let route = |endpoint: Api| Route { method: Some(Method::Get), endpoint: endpoint.into() };
      let watchers = [Api::Profile, Api::Messages, Api::Message, Api::Search, Api::Pins]
         .into_iter()
         .map(|endpoint| intercept_responses(0, &route(endpoint)))
         .collect();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.watchers = watchers;
         state.rows = rows(options.menu);
      });
      reload(&options.overrides);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Overrides => reload(&options.overrides),
         OptionsKey::Menu => STATE.with_borrow_mut(|state| {
            state.rows = Vec::new();
            state.rows = rows(options.menu);
         }),
      }
   }

   async fn deferred(_tag: u32, run: u64) {
      apply(run).await;
   }

   fn rewrite(_tag: u32, payload: &Payload) -> rewrite_handler::Verdict {
      if STATE.with_borrow(|state| state.edits.is_empty()) {
         return rewrite_handler::Verdict::Keep;
      }
      let json = payload.json();
      if event(&payload.event(), &json)
         && let Err(err) = set_raw_json(payload, &json.to_text())
      {
         write(Level::Info, &format!("hc-edit-users: rewriting {}: {err:?}", payload.event()));
      }
      rewrite_handler::Verdict::Keep
   }

   async fn discord_rewrite_response(_tag: u32, _request: Request, status: u16, body: &Body) -> Option<Response> {
      if !(200..300).contains(&status) || STATE.with_borrow(|state| state.edits.is_empty()) {
         return None;
      }
      let root = Value::parse(&body.text()?)?;
      walk(&root).map(|body| Response { status, body })
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, id: u64) -> bool {
      tag != RESET || STATE.with_borrow(|state| state.edits.contains_key(&id))
   }

   async fn menu_action(tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      match tag {
         EDIT => open_editor(id),
         RESET => toast(save(id, Edit::default())),
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: ui_handler::Event, _place: Place) {
      match (tag, event) {
         (NAME, ui_handler::Event::Input(text)) => draft(|editing| editing.draft.name = text),
         (PRONOUNS, ui_handler::Event::Input(text)) => draft(|editing| editing.draft.pronouns = text),
         (COLOUR, ui_handler::Event::Input(text)) => draft(|editing| editing.colour = text),
         (TAG, ui_handler::Event::Input(word)) => draft(|editing| {
            editing.draft.tag = Badge::from_word(&word);
            if let Some(node) = &editing.tag {
               let _ = node.update_select(&tags(editing.draft.tag));
            }
         }),
         (NAME | PRONOUNS | COLOUR, ui_handler::Event::Submit(text)) => {
            draft(|editing| match tag {
               NAME => editing.draft.name = text,
               PRONOUNS => editing.draft.pronouns = text,
               _ => editing.colour = text,
            });
            finish(true, false);
         },
         (switch, ui_handler::Event::Toggled(on)) if (SWITCH..SWITCH + 5).contains(&switch) => draft(|editing| {
            let index = (switch - SWITCH) as usize;
            editing.draft.switches[index] = on;
            if let Some(node) = editing.switches.get(index) {
               let _ = node.update_checkbox(&Checkbox { label: SWITCHES[index].1.to_owned(), checked: on });
            }
         }),
         (SAVE, ui_handler::Event::Press) => finish(true, false),
         (CLEAR, ui_handler::Event::Press) => finish(false, true),
         (CANCEL, ui_handler::Event::Press) | (DIALOG, ui_handler::Event::Dismissed) => finish(false, false),
         _ => {},
      }
   }
}
