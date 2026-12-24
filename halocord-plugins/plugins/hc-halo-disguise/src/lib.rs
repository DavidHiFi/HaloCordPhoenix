//! Disguise and Fake connections: two of HaloCord Yapfast's people plugins, both only for
//! what you see.
//!
//! - Disguise: "Disguise as..." in someone's menu, yours too, gives them a name you choose, drawn
//!   after their own on their messages, in the member list and in your DMs. Phoenix lets plugins
//!   draw beside a name, not in its place, so the name shows as a label. "Remove disguise" takes
//!   it away. Kept in the plugin's storage.
//! - Fake connections: accounts you write show in the Connections of your own profile, as this
//!   client reads it. Nobody else sees them and nothing goes to Discord: only the answer Phoenix
//!   gets for your own profile is changed.
mod logic;

use std::{
   cell::RefCell,
   collections::BTreeMap,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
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
   host::current_user,
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   storage,
   types::Place,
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
      Input,
      InputStyle,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Piece,
      Rendered,
      Space,
      Stack,
      decorate,
      add_menu_action,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::{
   Api,
   Decoration,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "disguise",
      title = "Disguise",
      description = "\"Disguise as...\" in someone's menu gives them a name you choose, shown after theirs, for you alone",
      default = true
   )]
   disguise:    bool,
   #[setting(
      key = "fakeConnections",
      title = "Fake connections",
      description = "Show the accounts below in the Connections of your own profile, in this client only",
      default = true
   )]
   fakes:       bool,
   #[setting(
      key = "list",
      title = "Connections",
      description = "Split by semicolons: service|name|link, such as github|name|https://github.com/name; twitch|name. The link is optional",
      default = ""
   )]
   list:        String,
}

const SET_ROW: u32 = 1;
const REMOVE_ROW: u32 = 2;
const AUTHOR: u32 = 3;
const MEMBER: u32 = 4;
const PROFILE: u32 = 5;
const STATIC: u32 = 10;
const INPUT: u32 = 11;
const SAVE: u32 = 12;
const CANCEL: u32 = 13;

const LABEL: u32 = 0xFFB5_BAC1;
const KEY: &str = "disguises";

#[derive(Default)]
struct State {
   names:   BTreeMap<u64, String>,
   rows:    Vec<Action>,
   author:  Option<Decorator>,
   member:  Option<Decorator>,
   profile: Option<Interceptor>,
   dialog:  Option<Mounted>,
   editing: Option<u64>,
   typed:   String,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn load_names() -> BTreeMap<u64, String> {
   let Some(json) = storage::get(KEY).and_then(|text| Value::parse(&text)) else { return BTreeMap::new() };
   let pairs: Vec<(String, String)> =
      json.entries().into_iter().filter_map(|(id, name)| Some((id, name.text()?))).collect();
   logic::parse_disguises(&pairs)
}

fn save_names(names: &BTreeMap<u64, String>) {
   if let Err(err) = storage::set(KEY, &logic::disguises_json(names)) {
      write(Level::Warn, &format!("hc-halo-disguise: saving disguises: {err:?}"));
   }
}

fn redraw(user: Option<u64>) {
   STATE.with_borrow(|state| {
      for decorator in [&state.author, &state.member].into_iter().flatten() {
         decorator.invalidate(user);
      }
   });
}

fn set_name(user: u64, name: Option<String>) {
   STATE.with_borrow_mut(|state| {
      match name {
         Some(name) => state.names.insert(user, name),
         None => state.names.remove(&user),
      };
      save_names(&state.names);
   });
   redraw(Some(user));
}

fn node(tag: u32, component: &Component) -> Result<Node, String> {
   Node::create(tag, component).map_err(|err| format!("{err:?}"))
}

fn open_editor(user: u64) -> Result<(), String> {
   let current = STATE.with_borrow(|state| state.names.get(&user).cloned()).unwrap_or_default();
   let root = node(STATIC, &Component::Column(Stack { gap: Space::Md, align: Align::Stretch, wrap: false }))?;
   root.insert(
      &node(INPUT, &Component::Input(Input {
         initial:     current.clone(),
         placeholder: "The name to show for them".to_owned(),
         style:       InputStyle::Plain,
         multiline:   false,
      }))?,
      None,
   );
   let footer = node(STATIC, &Component::Row(Stack { gap: Space::Sm, align: Align::Center, wrap: false }))?;
   let button = |tag: u32, label: &str, style: ButtonStyle| {
      node(tag, &Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled: false }))
   };
   footer.insert(&button(CANCEL, "Cancel", ButtonStyle::Secondary)?, None);
   footer.insert(&button(SAVE, "Save", ButtonStyle::Primary)?, None);
   let dialog = Dialog {
      title:    "Disguise as...".to_owned(),
      subtitle: Some("Only you see it, after their own name.".to_owned()),
      size:     DialogSize::Small,
   };
   let mounted = open_dialog(&dialog, &root, Some(&footer)).map_err(|err| format!("{err:?}"))?;
   STATE.with_borrow_mut(|state| {
      state.dialog = Some(mounted);
      state.editing = Some(user);
      state.typed = current;
   });
   Ok(())
}

fn finish(save: bool) {
   let (user, typed) = STATE.with_borrow_mut(|state| {
      state.dialog = None;
      (state.editing.take(), std::mem::take(&mut state.typed))
   });
   let Some(user) = user.filter(|_| save && Options::load().disguise) else { return };
   match logic::clean_name(&typed) {
      Some(name) => {
         set_name(user, Some(name));
         toast("Disguise saved");
      },
      None => toast("Type a name first"),
   }
}

fn sync(options: &Options) {
   STATE.with_borrow_mut(|state| {
      if !options.disguise {
         state.dialog = None;
         state.editing = None;
         state.typed.clear();
      }
      state.rows.clear();
      state.author = None;
      state.member = None;
      state.profile = None;
      if options.disguise {
         for (tag, label) in [(SET_ROW, "Disguise as..."), (REMOVE_ROW, "Remove disguise")] {
            let row = MenuAction {
               row:         Choice { label: label.to_owned(), icon: None, danger: false },
               priority:    0,
               conditional: true,
               children:    Vec::new(),
            };
            match add_menu_action(tag, MenuTarget::User, &row) {
               Ok(action) => state.rows.push(action),
               Err(err) => write(Level::Warn, &format!("hc-halo-disguise: {label}: {}", err.name())),
            }
         }
         state.author = decorate(AUTHOR, Decoration::AuthorName.name(), 0).ok();
         state.member = decorate(MEMBER, Decoration::MemberName.name(), 0).ok();
      }
      if options.fakes && !logic::parse_fakes(&options.list).is_empty() {
         state.profile = Some(intercept_responses(PROFILE, &Route { method: Some(Method::Get), endpoint: Api::Profile.into() }));
      }
   });
}

/// Your own profile's answer with the made-up connections after the real ones. Only a profile
/// whose own `user.id` is the account signed in now is changed.
fn with_fakes(body: &Body, me: u64) -> Option<String> {
   let fakes = logic::parse_fakes(&Options::load().list);
   if fakes.is_empty() {
      return None;
   }
   let profile = body.json().filter(|json| json.kind() == Kind::Object)?;
   let owner = profile.get("user").and_then(|user| user.get("id")).and_then(|id| id.unsigned());
   if owner != Some(me) {
      return None;
   }
   let real: Vec<String> =
      profile.get("connected_accounts").map(|list| list.items()).unwrap_or_default().iter().map(Value::to_text).collect();
   let made: Vec<String> = fakes.iter().enumerate().map(|(index, fake)| logic::fake_json(fake, index)).collect();
   // A copy of our own: the body Phoenix hands handlers may be read-only.
   let copy = Value::parse(&profile.to_text())?;
   copy.set("connected_accounts", &logic::joined_array(&real, &made)).then(|| copy.to_text())
}

struct Disguise;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_write],
   enabled: false,
   description: "Disguise and Fake connections: your own names for people, and made-up connections on your profile, seen only by you",
   version: "0.1.0",
   author: "Halo",
)]
impl Plugin for Disguise {
   async fn init() -> Result<(), String> {
      let names = load_names();
      write(Level::Info, &format!("hc-halo-disguise: {} disguises kept", names.len()));
      STATE.with_borrow_mut(|state| state.names = names);
      sync(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      sync(&settings);
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, id: u64) -> bool {
      let has = STATE.with_borrow(|state| state.names.contains_key(&id));
      match tag {
         SET_ROW => true,
         REMOVE_ROW => has,
         _ => false,
      }
   }

   async fn menu_action(tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      match tag {
         SET_ROW => {
            if let Err(err) = open_editor(id) {
               toast(&format!("Could not open the box: {err}"));
            }
         },
         REMOVE_ROW => {
            set_name(id, None);
            toast("Disguise removed");
         },
         _ => {},
      }
   }

   fn render(_tag: u32, user: u64) -> Option<Rendered> {
      let name = STATE.with_borrow(|state| state.names.get(&user).cloned())?;
      Some(Rendered { pieces: vec![Piece { text: format!("“{name}”"), color: Some(LABEL), icons: Vec::new() }], tint: None })
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (INPUT, UiEvent::Input(text)) => STATE.with_borrow_mut(|state| state.typed = text),
         (INPUT, UiEvent::Submit(text)) => {
            STATE.with_borrow_mut(|state| state.typed = text);
            finish(true);
         },
         (SAVE, UiEvent::Press) => finish(true),
         (CANCEL, UiEvent::Press) | (_, UiEvent::Dismissed) => finish(false),
         _ => {},
      }
   }

   async fn discord_rewrite_response(_tag: u32, request: Request, status: u16, body: &Body) -> Option<Response> {
      if !(200..300).contains(&status) || !Options::load().fakes {
         return None;
      }
      let me = current_user()?;
      // Only your own profile; `@me` or your id, never someone else's.
      let own = request.user == Some(me) || request.path.starts_with("/users/@me/profile");
      if !own {
         return None;
      }
      let changed = with_fakes(body, me)?;
      Some(Response { status, body: changed })
   }
}
