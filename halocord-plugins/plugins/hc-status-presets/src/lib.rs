mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use hcs_logic::{
   json,
   time,
};
use logic::{
   ClearAfter,
   Status,
};
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      current_user,
      local_offset,
      now,
   },
   json::Value,
   settings::{
      self,
      Kind,
      Spec,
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
      MenuTarget,
      MessageAction,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      open_page,
      toast,
   },
};

const OPEN: &str = "openPresets";
const KEEP: &str = "keepStatus";
/// The original's setting key, so saved presets read the same.
const SAVED: &str = "StatusPresets";

const MENU: u32 = 1;
const PAGE: u32 = 10;
const KEEP_BUTTON: u32 = 11;
/// Preset buttons are tagged from here, two per preset: set, then delete.
const ROW: u32 = 1000;
const PRESETS_MAX: usize = 100;
const DAY: u64 = 86_400_000;

#[derive(Clone, Debug)]
struct Emoji {
   animated: bool,
   id:       Option<u64>,
   name:     String,
}

#[derive(Clone, Debug)]
struct Preset {
   text:  String,
   emoji: Option<Emoji>,
   clear: ClearAfter,
}

struct Page {
   _page: Mounted,
   list:  Node,
   rows:  Vec<Node>,
}

#[derive(Default)]
struct State {
   presets: Vec<Preset>,
   nitro:   Option<bool>,
   menu:    Option<Action>,
   page:    Option<Page>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn define() {
   let button = |key: &str, title: &str, description: &str| {
      Spec {
         key:         key.to_owned(),
         title:       title.to_owned(),
         description: Some(description.to_owned()),
         kind:        Kind::Button(None),
      }
   };
   settings::define(&[
      button(
         OPEN,
         "Status Presets",
         "Set or delete the statuses you kept",
      ),
      button(
         KEEP,
         "Keep current status",
         "Remember the custom status you have now",
      ),
   ]);
}

// ---- saved presets
// ----------------------------------------------------------------------------

fn parse(value: &Value) -> Option<Preset> {
   let text = value.get("text")?.text()?;
   let emoji = value.get("emojiInfo").and_then(|emoji| {
      Some(Emoji {
         animated: emoji
            .get("animated")
            .and_then(|on| on.boolean())
            .unwrap_or(false),
         id:       emoji.get("id").and_then(|id| id.text()?.parse().ok()),
         name:     emoji.get("name")?.text()?,
      })
   });
   let clear = match value.get("clearAfter") {
      Some(clear) if clear.text().as_deref() == Some("TODAY") => ClearAfter::Today,
      Some(clear) => {
         clear
            .unsigned()
            .map_or(ClearAfter::Never, ClearAfter::After)
      },
      None => ClearAfter::Never,
   };
   Some(Preset { text, emoji, clear })
}

fn load() -> Vec<Preset> {
   let Some(saved) = storage::get(SAVED).and_then(|raw| Value::parse(&raw)) else {
      return Vec::new();
   };
   let mut presets: Vec<Preset> = saved
      .entries()
      .iter()
      .filter_map(|(_, value)| parse(value))
      .take(PRESETS_MAX)
      .collect();
   presets.sort_by(|one, two| one.text.cmp(&two.text));
   presets
}

fn to_json(preset: &Preset) -> String {
   let emoji = preset.emoji.as_ref().map_or_else(
      || "null".to_owned(),
      |emoji| {
         json::object([
            ("animated", emoji.animated.to_string()),
            (
               "id",
               emoji
                  .id
                  .map_or("null".to_owned(), |id| json::string(&id.to_string())),
            ),
            ("name", json::string(&emoji.name)),
         ])
      },
   );
   let clear = match preset.clear {
      ClearAfter::Never => "null".to_owned(),
      ClearAfter::Today => json::string("TODAY"),
      ClearAfter::After(ms) => ms.to_string(),
   };
   json::object([
      ("text", json::string(&preset.text)),
      ("emojiInfo", emoji),
      ("clearAfter", clear),
   ])
}

fn store(presets: &[Preset]) {
   let body = json::object(
      presets
         .iter()
         .map(|preset| (preset.text.as_str(), to_json(preset))),
   );
   if let Err(err) = storage::set(SAVED, &body) {
      toast(&format!("Could not save the presets ({})", err.name()));
   }
}

// ---- Discord
// ----------------------------------------------------------------------------------

fn now_ms() -> u64 {
   now()
}

/// The start of tomorrow on this device, as the original's "today" counts it.
fn midnight(at: u64) -> u64 {
   let at_ms = i64::try_from(at).unwrap_or_default();
   let offset = local_offset(at).unwrap_or_default();
   let today = time::civil(at_ms, offset);
   let tomorrow = time::to_days(today.year, today.month, today.day) + 1;
   let guess = u64::try_from(tomorrow).unwrap_or_default() * DAY;
   let local = local_offset(guess).unwrap_or(offset);
   guess.saturating_add_signed(-i64::from(local) * 1000)
}

async fn has_nitro() -> bool {
   if let Some(known) = STATE.with_borrow(|state| state.nitro) {
      return known;
   }
   let nitro = match get("/users/@me".to_owned()).await {
      Ok(response) if (200..300).contains(&response.status) => {
         Value::parse(&response.body)
            .and_then(|me| me.get("premium_type")?.unsigned())
            .is_some_and(|kind| kind > 0)
      },
      _ => return true,
   };
   STATE.with_borrow_mut(|state| state.nitro = Some(nitro));
   nitro
}

async fn set_status(preset: Preset) {
   if preset
      .emoji
      .as_ref()
      .is_some_and(|emoji| emoji.id.is_some())
      && !has_nitro().await
   {
      toast("This preset's emoji needs Nitro");
      return;
   }
   let at = now_ms();
   let status = Status {
      text:       preset.text.trim().to_owned(),
      emoji_id:   preset
         .emoji
         .as_ref()
         .and_then(|emoji| emoji.id)
         .unwrap_or_default(),
      emoji_name: preset
         .emoji
         .as_ref()
         .map(|emoji| emoji.name.clone())
         .unwrap_or_default(),
      expires_at: logic::expires_at(preset.clear, at, midnight(at)),
   };
   let settings = logic::base64(&logic::encode(&status, at));
   let body = json::object([("settings", json::string(&settings))]);
   let sent = send(Write {
      method: WriteMethod::Patch,
      path:   "/users/@me/settings-proto/1".to_owned(),
      body:   Some(body),
   })
   .await;
   match sent {
      Ok(response) if (200..300).contains(&response.status) => {},
      Ok(response) => toast(&format!("Discord refused the status ({})", response.status)),
      Err(err) => toast(&format!("Could not set the status ({})", err.name())),
   }
}

async fn keep_current() {
   let response = match get("/users/@me/settings-proto/1".to_owned()).await {
      Ok(response) if (200..300).contains(&response.status) => response,
      Ok(response) => {
         toast(&format!(
            "Discord refused to share your status ({})",
            response.status
         ));
         return;
      },
      Err(err) => {
         toast(&format!("Could not read your status ({})", err.name()));
         return;
      },
   };
   let status = Value::parse(&response.body)
      .and_then(|body| body.get("settings")?.text())
      .and_then(|text| logic::unbase64(&text))
      .and_then(|bytes| logic::decode(&bytes))
      .filter(|status| !status.text.trim().is_empty());
   let Some(status) = status else {
      toast("You have no custom status to keep");
      return;
   };
   let at = now_ms();
   let emoji = (!status.emoji_name.is_empty()).then(|| {
      Emoji {
         animated: false,
         id:       (status.emoji_id != 0).then_some(status.emoji_id),
         name:     status.emoji_name.clone(),
      }
   });
   let preset = Preset {
      text: status.text.clone(),
      emoji,
      clear: logic::clear_after(status.expires_at, at, midnight(at)),
   };
   let kept = STATE.with_borrow_mut(|state| {
      state.presets.retain(|each| each.text != preset.text);
      if state.presets.len() >= PRESETS_MAX {
         return false;
      }
      state.presets.push(preset);
      state.presets.sort_by(|one, two| one.text.cmp(&two.text));
      store(&state.presets);
      true
   });
   if kept {
      toast("Successfully Saved Status");
      redraw();
   } else {
      toast("Too many presets; delete one first");
   }
}

fn delete(index: usize) {
   STATE.with_borrow_mut(|state| {
      if index < state.presets.len() {
         state.presets.remove(index);
         store(&state.presets);
      }
   });
   redraw();
}

// ---- page -------------------------------------------------------------------------------------

fn label(preset: &Preset) -> String {
   match &preset.emoji {
      Some(emoji) if emoji.id.is_none() => format!("{} {}", emoji.name, preset.text),
      Some(emoji) => format!(":{}: {}", emoji.name, preset.text),
      None => preset.text.clone(),
   }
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

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn rows(presets: &[Preset]) -> Result<Vec<Node>, UiError> {
   if presets.is_empty() {
      let empty = Component::Text(Text {
         value: "No presets yet. Set a custom status, then keep it here.".to_owned(),
         style: TextStyle::Muted,
         color: None,
      });
      return Ok(vec![Node::create(PAGE, &empty)?]);
   }
   let mut out = Vec::new();
   for (index, preset) in (0u32..).zip(presets) {
      let row = Node::create(PAGE, &Component::Row(stack(Space::Sm, Align::Center)))?;
      let text = Component::Text(Text {
         value: label(preset),
         style: TextStyle::Body,
         color: None,
      });
      row.insert(&Node::create(PAGE, &text)?, None);
      row.insert(
         &Node::create(ROW + index * 2, &button("Set", ButtonStyle::Primary))?,
         None,
      );
      let remove = button("Delete Preset", ButtonStyle::Danger);
      row.insert(&Node::create(ROW + index * 2 + 1, &remove)?, None);
      out.push(row);
   }
   Ok(out)
}

fn open() -> Result<(), UiError> {
   let root = Node::create(PAGE, &Component::Column(stack(Space::Md, Align::Stretch)))?;
   let keep = button("Keep current status", ButtonStyle::Secondary);
   root.insert(&Node::create(KEEP_BUTTON, &keep)?, None);
   let list = Node::create(PAGE, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   root.insert(&list, None);
   let made = STATE.with_borrow(|state| rows(&state.presets))?;
   for row in &made {
      list.insert(row, None);
   }
   let page = open_page("Status Presets", &root)?;
   STATE.with_borrow_mut(|state| {
      state.page = Some(Page {
         _page: page,
         list,
         rows: made,
      })
   });
   Ok(())
}

fn redraw() {
   register_menu();
   STATE.with_borrow_mut(|state| {
      let presets = state.presets.clone();
      let Some(page) = &mut state.page else {
         return;
      };
      let Ok(made) = rows(&presets) else {
         return;
      };
      for old in page.rows.drain(..) {
         page.list.remove(&old);
      }
      for row in &made {
         page.list.insert(row, None);
      }
      page.rows = made;
   });
}

/// The row on your own name, with a submenu row per preset. Discord takes a
/// submenu's rows when the row is added, so it is added again whenever the
/// presets change.
fn register_menu() {
   let children: Vec<Choice> = STATE.with_borrow(|state| {
      state
         .presets
         .iter()
         .map(|preset| {
            Choice {
               label:  label(preset),
               icon:   None,
               danger: false,
            }
         })
         .chain([Choice {
            label:  "Edit presets".to_owned(),
            icon:   None,
            danger: false,
         }])
         .collect()
   });
   STATE.with_borrow_mut(|state| state.menu = None);
   let menu = add_menu_action(MENU, MenuTarget::User, &MessageAction {
      row: Choice {
         label:  "Status Presets".to_owned(),
         icon:   None,
         danger: false,
      },
      priority: 0,
      conditional: true,
      children,
   })
   .ok();
   STATE.with_borrow_mut(|state| state.menu = menu);
}

fn open_or_warn() {
   if let Err(err) = open() {
      toast(&format!("Could not open the presets ({})", err.name()));
   }
}

struct StatusPresets;

#[sunbird_sdk::plugin(
   grants: [discord_read, discord_write],
   enabled: false,
   warning: "Changes your custom status when you pick a preset",
   description: "Allows you to remember your statuses and set them later",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for StatusPresets {
   async fn init() -> Result<(), String> {
      define();
      let presets = load();
      STATE.with_borrow_mut(|state| state.presets = presets);
      register_menu();
      Ok(())
   }

   async fn setting_pressed(key: String) {
      match key.as_str() {
         OPEN => open_or_warn(),
         KEEP => keep_current().await,
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (PAGE, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.page = None),
         (KEEP_BUTTON, UiEvent::Press) => keep_current().await,
         (tag, UiEvent::Press) if tag >= ROW => {
            let index = usize::try_from((tag - ROW) / 2).unwrap_or(usize::MAX);
            if (tag - ROW) % 2 == 1 {
               delete(index);
            } else if let Some(preset) =
               STATE.with_borrow(|state| state.presets.get(index).cloned())
            {
               set_status(preset).await;
            }
         },
         _ => {},
      }
   }

   fn menu_action_visible(_tag: u32, target: MenuTarget, id: u64) -> bool {
      target == MenuTarget::User && current_user() == Some(id)
   }

   async fn menu_action(_tag: u32, child: Option<u32>, _target: MenuTarget, _id: u64) {
      let picked = child
         .and_then(|child| STATE.with_borrow(|state| state.presets.get(child as usize).cloned()));
      match picked {
         Some(preset) => set_status(preset).await,
         None => open_or_warn(),
      }
   }
}
