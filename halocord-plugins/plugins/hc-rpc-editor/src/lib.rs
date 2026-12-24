mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   gateway_send_handler::Verdict,
   ui_handler as ui_hook,
};
use logic::Snapshot;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   gateway_send::{
      SendHook,
      intercept,
   },
   host::current_user,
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
      Kind as SettingKind,
      Spec,
   },
   storage,
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Input,
      InputStyle,
      Mounted,
      Node,
      Scroll,
      Select,
      SelectEntry,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      UiError,
      open_page,
      toast,
   },
};
use sunbird_sdk::{
   Event,
   SendOp,
};

const OPEN_EDITOR: &str = "openEditor";
const SEND: u32 = 1;
const WATCH: u32 = 2;

const PAGE: u32 = 10;
const ADD: u32 = 20;
/// One block of sixteen tags per rule: ten inputs, then room to spare.
const FIELDS: u32 = 1000;
const ENABLED: u32 = 3000;
const HIDE_ASSETS: u32 = 4000;
const HIDE_TIMESTAMPS: u32 = 5000;
const DELETE: u32 = 6000;

const STREAMING: u32 = 1;

#[derive(Clone, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Rule {
   #[json(default)]
   app_id: String,
   #[json(default)]
   enabled: bool,
   #[json(default)]
   new_type: u32,
   #[json(default)]
   new_name: String,
   #[json(default)]
   new_details: String,
   #[json(default)]
   new_state: String,
   #[json(default)]
   new_large_image_url: String,
   #[json(default)]
   new_large_image_text: String,
   #[json(default)]
   new_small_image_url: String,
   #[json(default)]
   new_small_image_text: String,
   #[json(default)]
   new_stream_url: String,
   #[json(default)]
   disable_assets: bool,
   #[json(default)]
   disable_timestamps: bool,
}

impl Rule {
   fn blank() -> Rule {
      Rule {
         app_id: String::new(),
         enabled: true,
         new_type: 0,
         new_name: String::new(),
         new_details: String::new(),
         new_state: String::new(),
         new_large_image_url: String::new(),
         new_large_image_text: String::new(),
         new_small_image_url: String::new(),
         new_small_image_text: String::new(),
         new_stream_url: String::new(),
         disable_assets: false,
         disable_timestamps: false,
      }
   }
}

#[derive(Clone, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Store {
   items: Vec<Rule>,
}

struct Page {
   _page: Mounted,
   list:  Node,
   rows:  Vec<Node>,
}

#[derive(Default)]
struct State {
   rules:        Vec<Rule>,
   _send:        Option<SendHook>,
   _watch:       Option<Subscription>,
   running:      Vec<(String, String)>,
   page:         Option<Page>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn define() {
   settings::define(&[Spec {
      key: OPEN_EDITOR.to_owned(),
      title: "Edit replacements".to_owned(),
      description: Some("Open the page that edits what your activities show".to_owned()),
      kind: SettingKind::Button(None),
   }]);
}

fn save() {
   let store = STATE.with_borrow(|state| Store { items: state.rules.clone() });
   if let Err(err) = storage::set("rules", &store.to_json()) {
      write(Level::Warn, &format!("hc-rpc-editor: saving: {}", err.name()));
   }
}

fn load() {
   let mut items = Vec::new();
   if let Some(json) = storage::get("rules")
      && let Some(store) = Store::parse(&json)
   {
      items = store.items;
   }
   STATE.with_borrow_mut(|state| state.rules = items);
}

fn activity_text(activity: &Value, key: &str) -> String {
   activity.get(key).and_then(|field| field.text()).unwrap_or_default()
}

fn snapshot(activity: &Value) -> Snapshot {
   let assets = activity.get("assets");
   let asset = |key: &str| {
      assets
         .as_ref()
         .and_then(|assets| assets.get(key))
         .and_then(|field| field.text())
         .unwrap_or_default()
   };
   Snapshot {
      name: activity_text(activity, "name"),
      details: activity_text(activity, "details"),
      state: activity_text(activity, "state"),
      large_image: asset("large_image"),
      large_text: asset("large_text"),
      small_image: asset("small_image"),
      small_text: asset("small_text"),
   }
}

fn set_asset(activity: &Value, key: &str, value: &str) {
   if activity.get("assets").is_none() {
      activity.set("assets", "{}");
   }
   if let Some(assets) = activity.get("assets") {
      assets.set(key, &logic::json_string(value));
   }
}

/// Applies the matching rules to one activity value, as the original patches it.
/// Rules run in order, each filling its fields from the activity as the last left it.
fn apply_rule(activity: &Value, rule: &Rule) {
   let snap = snapshot(activity);
   activity.set("type", &rule.new_type.to_string());
   if !rule.new_name.is_empty() {
      activity.set("name", &logic::json_string(&logic::fill(&rule.new_name, &snap)));
   }
   if rule.new_type == STREAMING && !rule.new_stream_url.is_empty() {
      activity.set("url", &logic::json_string(&rule.new_stream_url));
   }
   if !rule.new_details.is_empty() {
      activity.set("details", &logic::json_string(&logic::fill(&rule.new_details, &snap)));
   }
   if !rule.new_state.is_empty() {
      activity.set("state", &logic::json_string(&logic::fill(&rule.new_state, &snap)));
   }
   if !rule.new_large_image_text.is_empty() {
      set_asset(activity, "large_text", &logic::fill(&rule.new_large_image_text, &snap));
   }
   if !rule.new_large_image_url.is_empty() {
      set_asset(activity, "large_image", &logic::fill(&rule.new_large_image_url, &snap));
   }
   if !rule.new_small_image_text.is_empty() {
      set_asset(activity, "small_text", &logic::fill(&rule.new_small_image_text, &snap));
   }
   if !rule.new_small_image_url.is_empty() {
      set_asset(activity, "small_image", &logic::fill(&rule.new_small_image_url, &snap));
   }
   if rule.disable_assets {
      activity.set("assets", "{}");
   }
   if rule.disable_timestamps {
      activity.set("timestamps", "{}");
   }
}

/// The edited presence frame, or `None` when no rule matched.
fn edited(d: &str) -> Option<String> {
   let rules = STATE.with_borrow(|state| state.rules.clone());
   if !rules.iter().any(|rule| rule.enabled) {
      return None;
   }
   let root = Value::parse(d)?;
   let activities = root.get("activities")?;
   if activities.kind() != Kind::Array {
      return None;
   }
   let mut changed = false;
   for activity in activities.items() {
      let app_id = activity_text(&activity, "application_id");
      if app_id.is_empty() {
         continue;
      }
      for rule in rules.iter().filter(|rule| rule.enabled && rule.app_id == app_id) {
         apply_rule(&activity, rule);
         changed = true;
      }
   }
   changed.then(|| root.to_text())
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack { gap, align, wrap: false }
}

fn put(parent: &Node, child: &Node) {
   parent.insert(child, None);
}

fn heading(parent: &Node, label: &str) -> Result<(), UiError> {
   put(parent, &Node::create(PAGE, &text(label.to_owned(), TextStyle::Label))?);
   Ok(())
}

fn field(parent: &Node, tag: u32, hint: &str, initial: &str, multiline: bool) -> Result<(), UiError> {
   put(
      parent,
      &Node::create(
         tag,
         &Component::Input(Input {
            initial: initial.to_owned(),
            placeholder: hint.to_owned(),
            style: InputStyle::Plain,
            multiline,
         }),
      )?,
   );
   Ok(())
}

fn rule_card(at: usize, rule: &Rule) -> Result<Node, UiError> {
   let base = FIELDS + at as u32 * 16;
   let card = Node::create(PAGE, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   let valid = logic::valid_app_id(&rule.app_id);
   let head = Node::create(PAGE, &Component::Row(stack(Space::Sm, Align::Center)))?;
   if valid {
      put(
         &head,
         &Node::create(
            ENABLED + at as u32,
            &Component::Toggle(Toggle { label: "Apply edits to app".to_owned(), on: rule.enabled }),
         )?,
      );
   } else {
      put(&head, &Node::create(PAGE, &text(format!("Replacement {}", at + 1), TextStyle::Label))?);
   }
   put(
      &head,
      &Node::create(
         DELETE + at as u32,
         &Component::Button(Button {
            label: "Delete".to_owned(),
            icon: None,
            style: ButtonStyle::Danger,
            active: false,
            disabled: false,
         }),
      )?,
   );
   put(&card, &head);
   heading(&card, "Application ID")?;
   field(&card, base, "The app id from the list at the top of this page", &rule.app_id, false)?;
   if !valid {
      return Ok(card);
   }
   heading(&card, "New activity type")?;
   let entries: Vec<SelectEntry> = logic::TYPE_OPTIONS
      .iter()
      .map(|(label, value)| SelectEntry { value: value.to_string(), label: (*label).to_owned() })
      .collect();
   put(
      &card,
      &Node::create_select(
         base + 1,
         &Select { entries, selected: Some(rule.new_type.to_string()) },
      )?,
   );
   let streaming = rule.new_type == STREAMING;
   if streaming {
      heading(&card, "Stream URL (must be YouTube or Twitch)")?;
      field(&card, base + 2, "https://www.twitch.tv/you", &rule.new_stream_url, false)?;
   } else {
      heading(&card, if rule.new_type == 0 { "New name (first line)" } else { "New name" })?;
      field(&card, base + 3, "", &rule.new_name, false)?;
   }
   heading(&card, if rule.new_type == 0 { "New details (second line)" } else { "New details (first line)" })?;
   field(&card, base + 4, "", &rule.new_details, false)?;
   heading(&card, if rule.new_type == 0 { "New state (third line)" } else { "New state (second line)" })?;
   field(&card, base + 5, "", &rule.new_state, false)?;
   if !rule.disable_assets {
      heading(&card, "Large image text")?;
      field(&card, base + 6, "", &rule.new_large_image_text, false)?;
      heading(&card, "Large image URL")?;
      field(&card, base + 7, "", &rule.new_large_image_url, false)?;
      heading(&card, "Small image text")?;
      field(&card, base + 8, "", &rule.new_small_image_text, false)?;
      heading(&card, "Small image URL")?;
      field(&card, base + 9, "", &rule.new_small_image_url, false)?;
   }
   put(
      &card,
      &Node::create(
         HIDE_ASSETS + at as u32,
         &Component::Toggle(Toggle { label: "Hide assets (large and small images)".to_owned(), on: rule.disable_assets }),
      )?,
   );
   put(
      &card,
      &Node::create(
         HIDE_TIMESTAMPS + at as u32,
         &Component::Toggle(Toggle { label: "Hide timestamps".to_owned(), on: rule.disable_timestamps }),
      )?,
   );
   Ok(card)
}

fn fill() {
   STATE.with_borrow_mut(|state| {
      let Some(page) = &mut state.page else {
         return;
      };
      for old in page.rows.drain(..) {
         page.list.remove(&old);
      }
      for (at, rule) in state.rules.clone().iter().enumerate() {
         if let Ok(card) = rule_card(at, rule) {
            page.list.insert(&card, None);
            page.rows.push(card);
         }
      }
   });
}

fn open_editor() -> Result<(), UiError> {
   let root = Node::create(PAGE, &Component::Column(stack(Space::Md, Align::Stretch)))?;
   heading(&root, "IDs of currently running activities")?;
   let running = STATE.with_borrow(|state| state.running.clone());
   if running.is_empty() {
      put(&root, &Node::create(PAGE, &text("No running activities".to_owned(), TextStyle::Muted))?);
   } else {
      for (name, app_id) in &running {
         put(&root, &Node::create(PAGE, &text(format!("{name}: {app_id}"), TextStyle::Body))?);
      }
   }
   put(
      &root,
      &Node::create(
         PAGE,
         &text(
            "In any field but the stream URL you can put :name:, :details:, :state:, :large_image:, :large_text:, :small_image: or :small_text: and they are replaced with the original. Leave a field empty to keep it. Set a field to null to hide it. Changes apply the next time the activity updates, and may need a Discord reload like the original.".to_owned(),
            TextStyle::Muted,
         ),
      )?,
   );
   let list = Node::create(PAGE, &Component::Scroll(Scroll { max_height: None, columns: 1 }))?;
   put(&root, &list);
   put(
      &root,
      &Node::create(
         ADD,
         &Component::Button(Button {
            label: "Add replacement".to_owned(),
            icon: None,
            style: ButtonStyle::Primary,
            active: false,
            disabled: false,
         }),
      )?,
   );
   let page = open_page("RPC Editor", &root)?;
   STATE.with_borrow_mut(|state| {
      state.page = Some(Page { _page: page, list, rows: Vec::new() });
   });
   fill();
   Ok(())
}

struct RpcEditor;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [gateway, gateway_send],
   description: "Edits what your running games and apps show as your activity",
   version: "0.1.0",
   author: "HaloCord (from Equicord's RPCEditor)",
   enabled: false,
)]
impl Plugin for RpcEditor {
   async fn init() -> Result<(), String> {
      define();
      load();
      let send = intercept(SEND, SendOp::PresenceUpdate.op()).map_err(|err| format!("{err:?}"))?;
      let watch = current_user().and_then(|me| {
         subscribe(
            WATCH,
            Event::PresenceUpdate.name(),
            Filter { channel: None, guild: None, author: Some(me) },
         )
         .ok()
      });
      STATE.with_borrow_mut(|state| {
         state._send = Some(send);
         state._watch = watch;
      });
      Ok(())
   }

   async fn setting_pressed(key: String) {
      if key == OPEN_EDITOR
         && let Err(err) = open_editor()
      {
         toast(&format!("Could not open the RPC Editor page ({})", err.name()));
      }
   }

   fn gateway_send(_tag: u32, op: u32, d: String) -> Verdict {
      if op != SendOp::PresenceUpdate.op() {
         return Verdict::Keep;
      }
      match edited(&d) {
         Some(changed) => Verdict::Replace(changed),
         None => Verdict::Keep,
      }
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let json = payload.json();
      let Some(activities) = json.get("activities") else {
         return;
      };
      if activities.kind() != Kind::Array {
         return;
      }
      let mut running: Vec<(String, String)> = Vec::new();
      for activity in activities.items() {
         let flags = activity.get("flags").and_then(|flags| flags.unsigned()).unwrap_or(0);
         if flags & 192 == 192 {
            continue;
         }
         let name = activity_text(&activity, "name");
         let app_id = activity_text(&activity, "application_id");
         if !app_id.is_empty() && !running.iter().any(|(_, id)| id == &app_id) {
            running.push((name, app_id));
         }
      }
      STATE.with_borrow_mut(|state| state.running = running);
   }

   async fn ui_event(tag: u32, event: ui_hook::Event, _place: Place) {
      let submitted = matches!(event, ui_hook::Event::Submit(_));
      match (tag, event) {
         (ADD, ui_hook::Event::Press) => {
            STATE.with_borrow_mut(|state| state.rules.push(Rule::blank()));
            save();
            fill();
         },
         (PAGE, ui_hook::Event::Dismissed) => {
            STATE.with_borrow_mut(|state| state.page = None);
         },
         (at, ui_hook::Event::Input(text) | ui_hook::Event::Submit(text)) if (FIELDS..ENABLED).contains(&at) => {
            let index = ((at - FIELDS) / 16) as usize;
            let field = (at - FIELDS) % 16;
            let mut refill = false;
            STATE.with_borrow_mut(|state| {
               if let Some(rule) = state.rules.get_mut(index) {
                  match field {
                     0 => {
                        rule.app_id = text;
                        refill = submitted;
                     },
                     1 => {
                        if let Ok(new_type) = text.parse::<u32>() {
                           rule.new_type = new_type;
                           refill = true;
                        }
                     },
                     2 => {
                        if submitted && !text.is_empty() && !logic::valid_stream_url(&text) {
                           toast("Stream URL must be a Twitch or YouTube link");
                        }
                        rule.new_stream_url = text;
                     },
                     3 => rule.new_name = text,
                     4 => rule.new_details = text,
                     5 => rule.new_state = text,
                     6 => rule.new_large_image_text = text,
                     7 => rule.new_large_image_url = text,
                     8 => rule.new_small_image_text = text,
                     9 => rule.new_small_image_url = text,
                     _ => {},
                  }
               }
            });
            save();
            if refill {
               fill();
            }
         },
         (at, ui_hook::Event::Toggled(on)) if (ENABLED..HIDE_ASSETS).contains(&at) => {
            let index = (at - ENABLED) as usize;
            STATE.with_borrow_mut(|state| {
               if let Some(rule) = state.rules.get_mut(index) {
                  rule.enabled = on;
               }
            });
            save();
         },
         (at, ui_hook::Event::Toggled(on)) if (HIDE_ASSETS..HIDE_TIMESTAMPS).contains(&at) => {
            let index = (at - HIDE_ASSETS) as usize;
            STATE.with_borrow_mut(|state| {
               if let Some(rule) = state.rules.get_mut(index) {
                  rule.disable_assets = on;
               }
            });
            save();
            fill();
         },
         (at, ui_hook::Event::Toggled(on)) if (HIDE_TIMESTAMPS..DELETE).contains(&at) => {
            let index = (at - HIDE_TIMESTAMPS) as usize;
            STATE.with_borrow_mut(|state| {
               if let Some(rule) = state.rules.get_mut(index) {
                  rule.disable_timestamps = on;
               }
            });
            save();
         },
         (at, ui_hook::Event::Press) if at >= DELETE => {
            let index = (at - DELETE) as usize;
            STATE.with_borrow_mut(|state| {
               if index < state.rules.len() {
                  state.rules.remove(index);
               }
            });
            save();
            fill();
         },
         _ => {},
      }
   }
}
