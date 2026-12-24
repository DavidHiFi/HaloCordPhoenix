mod logic;

use std::{
   cell::RefCell,
   collections::BTreeMap,
};

use sunbird::plugin::{
   discord::get,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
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
      rename_channel,
   },
   settings,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "ignoredChannels",
      title = "Channels kept as they are",
      description = "Comma separated channel IDs whose names stay untouched. The Keep Original Name row on a channel adds to this",
      default = ""
   )]
   ignored: String,
   #[setting(
      key = "menu",
      title = "Keep Original Name row",
      description = "Add the row to a channel's right-click menu",
      default = true
   )]
   menu:    bool,
}

const KEEP: u32 = 1;
const APPLY: u32 = 9;
const READ: u32 = 100;

#[derive(Default)]
struct State {
   /// Every channel learned: id, (original name, type).
   channels: BTreeMap<u64, (String, u64)>,
   /// Names on screen now, with the handles keeping them there.
   shown:    BTreeMap<u64, (String, LocalOverride)>,
   _rows:    Vec<Action>,
   _hooks:   Vec<Subscription>,
   /// Bumped so only the newest apply run keeps going.
   run:      u64,
}

thread_local! {
   static STATE: RefCell<State> = const { RefCell::new(State {
      channels: BTreeMap::new(),
      shown: BTreeMap::new(),
      _rows: Vec::new(),
      _hooks: Vec::new(),
      run: 0,
   }) };
}

fn snowflake(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn text_of(value: &Value, key: &str) -> String {
   value.get(key).and_then(|inner| inner.text()).unwrap_or_default()
}

fn start_apply() {
   let run = STATE.with_borrow_mut(|state| {
      state.run += 1;
      state.run
   });
   defer(APPLY, run);
}

/// Brings the names on screen in line with the cleaned wanted list.
async fn apply(run: u64) {
   let options = Options::load();
   let wanted = STATE.with_borrow(|state| logic::wanted(&state.channels, &logic::ignored(&options.ignored)));
   let shown: BTreeMap<u64, String> =
      STATE.with_borrow(|state| state.shown.iter().map(|(id, (name, _))| (*id, name.clone())).collect());
   let (show, reset) = logic::diff(&shown, &wanted);
   STATE.with_borrow_mut(|state| {
      for id in &reset {
         state.shown.remove(id);
      }
   });
   for (channel, name) in show {
      if STATE.with_borrow(|state| state.run != run) {
         return;
      }
      match rename_channel(channel, name.clone()).await {
         Ok(handle) => STATE.with_borrow_mut(|state| {
            state.shown.insert(channel, (name, handle));
         }),
         Err(err) => write(Level::Info, &format!("hc-clean-channel-name: could not clean {channel}: {err}")),
      }
   }
}

/// Learns one channel object from a gateway payload, if it has a name.
fn learn(channel: &Value) {
   let Some(id) = channel.get("id").as_ref().and_then(snowflake) else {
      return;
   };
   let name = text_of(channel, "name");
   if name.is_empty() {
      return;
   }
   let kind = channel.get("type").and_then(|value| value.unsigned()).unwrap_or(0);
   let changed = STATE.with_borrow_mut(|state| {
      let before = state.channels.get(&id).cloned();
      state.channels.insert(id, (name, kind));
      before != Some((text_of(channel, "name"), kind))
   });
   if changed {
      start_apply();
   }
}

fn learn_guilds(json: &Value) {
   if let Some(guilds) = json.get("guilds").filter(|list| list.kind() == Kind::Array) {
      for guild in guilds.items() {
         learn_channels_of(&guild);
      }
   } else {
      learn_channels_of(json);
   }
}

fn learn_channels_of(guild: &Value) {
   if let Some(channels) = guild.get("channels").filter(|list| list.kind() == Kind::Array) {
      for channel in channels.items() {
         learn(&channel);
      }
   }
}

fn sync_rows(options: &Options) {
   STATE.with_borrow_mut(|state| state._rows.clear());
   if !options.menu {
      return;
   }
   let row = MenuAction {
      row:         Choice { label: "Keep Original Name".to_owned(), icon: None, danger: false },
      priority:    0,
      conditional: false,
      children:    Vec::new(),
   };
   match add_menu_action(KEEP, MenuTarget::Channel, &row) {
      Ok(action) => STATE.with_borrow_mut(|state| state._rows.push(action)),
      Err(err) => write(Level::Info, &format!("hc-clean-channel-name: no menu row: {}", err.name())),
   }
}

/// Reads your DM and group channels, whose names have no guild payload.
async fn learn_private() {
   if let Ok(reply) = get("/users/@me/channels".to_owned()).await
      && reply.status == 200
      && let Some(list) = Value::parse(&reply.body).filter(|value| value.kind() == Kind::Array)
   {
      for channel in list.items() {
         learn(&channel);
      }
   }
}

struct CleanChannelName;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read, rewrite],
   description: "Removes emoji and decoration from channel names in the list, only on this device",
   version: "0.1.0",
   author: "HaloCord (from Equicord's CleanChannelName by AutumnVN)",
)]
impl Plugin for CleanChannelName {
   async fn init() -> Result<(), String> {
      sync_rows(&Options::load());
      let mut hooks = Vec::new();
      for (index, event) in [
         Event::Ready.name(),
         Event::ReadySupplemental.name(),
         Event::GuildCreate.name(),
         Event::ChannelCreate.name(),
         Event::ChannelUpdate.name(),
         "THREAD_CREATE",
         "THREAD_UPDATE",
         Event::ChannelDelete.name(),
      ]
      .into_iter()
      .enumerate()
      {
         hooks.push(
            subscribe(
               READ + u32::try_from(index).unwrap_or(0),
               event,
               Filter { channel: None, guild: None, author: None },
            )
            .map_err(|err| err.name().to_owned())?,
         );
      }
      STATE.with_borrow_mut(|state| state._hooks = hooks);
      learn_private().await;
      start_apply();
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Ignored => start_apply(),
         OptionsKey::Menu => sync_rows(&settings),
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      match tag {
         x if (READ..=READ + 2).contains(&x) => learn_guilds(&json),
         x if (READ + 3..=READ + 6).contains(&x) => learn(&json),
         x if x == READ + 7 => {
            if let Some(id) = json.get("id").as_ref().and_then(snowflake) {
               STATE.with_borrow_mut(|state| {
                  state.channels.remove(&id);
               });
               start_apply();
            }
         },
         _ => {},
      }
   }

   async fn menu_action(tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      if tag == KEEP {
         let next = logic::toggled(&Options::load().ignored, id);
         settings::set("ignoredChannels", &settings::Value::Text(next));
         start_apply();
      }
   }

   async fn deferred(_tag: u32, run: u64) {
      apply(run).await;
   }
}
