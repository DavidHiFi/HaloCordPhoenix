//! Silent Typing (HaloCord's SilentTyping): Discord is never told you are
//! typing in the places your settings hide it. A button by the message box
//! toggles typing for the chat, the server or everywhere, and
//! `/silent-typing` changes the same settings.
mod logic;

use std::collections::HashMap;

use exports::sunbird::plugin::{
   discord_write_handler::RequestVerdict,
   rewrite_handler,
   ui_handler,
};
use logic::Implicit;
use sunbird::plugin::{
   commands::{
      Choice as CommandChoice,
      ChoiceValue,
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      declare_command,
   },
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
   },
   discord_write::intercept_requests,
   entities::Body,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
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
   rewrite::intercept,
   settings::{
      self,
      Value as SettingValue,
   },
   types::Place,
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      current_place,
      mount,
      open_sunbird_settings,
      toast,
   },
};
use sunbird_sdk::{
   Api,
   Event,
   Slot,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum ClickAction {
   #[choice(value = "global", label = "Toggle Typing Globally")]
   Global,
   #[choice(value = "channel", label = "Toggle Typing in Channel")]
   Channel,
   #[choice(value = "guild", label = "Toggle Typing in Guild")]
   Guild,
   #[choice(value = "settings", label = "Open Plugin Settings")]
   Settings,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "enabledGlobally",
      title = "Enabled Globally",
      description = "Toggle functionality of your own typing indicator globally.",
      default = true
   )]
   enabled_globally: bool,
   #[setting(
      key = "hideChatBoxTypingIndicators",
      title = "Hide Chat Box Typing Indicators",
      description = "Hide other users' typing indicators from above the chat bar.",
      default = false
   )]
   hide_chat_box: bool,
   #[setting(
      key = "hideMembersListTypingIndicators",
      title = "Hide Members List Typing Indicators",
      description = "Hide other users' typing indicators from the members list.",
      default = false
   )]
   hide_members_list: bool,
   #[setting(
      key = "chatIcon",
      title = "Chat Icon",
      description = "Show an icon in the chat bar for modifying the plugin on the go.",
      default = true
   )]
   chat_icon: bool,
   #[setting(
      key = "chatIconLeftClickAction",
      title = "Chat Icon Left Click Action",
      description = "What to do when left clicking the chat icon.",
      default = ClickAction::Channel
   )]
   left_click: ClickAction,
   // Kept so saved values carry over; the host has no middle/right-click or chat textarea menu yet.
   #[allow(dead_code)]
   #[setting(
      key = "chatIconMiddleClickAction",
      title = "Chat Icon Middle Click Action",
      description = "What to do when middle clicking the chat icon.",
      default = ClickAction::Settings
   )]
   middle_click: ClickAction,
   // Kept so saved values carry over; the host has no middle/right-click or chat textarea menu yet.
   #[allow(dead_code)]
   #[setting(
      key = "chatIconRightClickAction",
      title = "Chat Icon Right Click Action",
      description = "What to do when right clicking the chat icon.",
      default = ClickAction::Global
   )]
   right_click: ClickAction,
   // Kept so saved values carry over; the host has no middle/right-click or chat textarea menu yet.
   #[allow(dead_code)]
   #[setting(
      key = "chatContextMenu",
      title = "Chat Context Menu",
      description = "Show a dropdown in the chat context menu to modify plugin settings on the go.",
      default = true
   )]
   chat_context_menu: bool,
   #[setting(
      key = "defaultHidden",
      title = "Default Hidden",
      description = "If enabled, the plugin will hide your typing from others in any DMs/channels/guilds not listed in \"Disabled Locations\" below. If disabled, the plugin will show your typing to others for any DMs/channels/guilds not listed in \"Enabled Locations\" below.",
      default = true
   )]
   default_hidden: bool,
   #[setting(
      key = "alwaysEnableInActiveVoiceChat",
      title = "Always Enable In Active Voice Chat",
      description = "Always allow your typing indicator to show when typing in a voice channel you are connected to.",
      default = false
   )]
   always_in_voice: bool,
   #[setting(
      key = "temporaryEnableThresholdServers",
      title = "Temporary Enable Threshold Servers",
      description = "Temporarily allow your typing indicator to show for this many seconds after sending a message in a server channel. If the typing indicator is already visible in the channel, this setting will have no effect.",
      default = 0.0
   )]
   threshold_servers: f64,
   #[setting(
      key = "temporaryEnableThresholdDirectMessages",
      title = "Temporary Enable Threshold Direct Messages",
      description = "Temporarily allow your typing indicator to show for this many seconds after sending a message in a DM or Group DM. If the typing indicator is already visible in the channel, this setting will have no effect.",
      default = 0.0
   )]
   threshold_dms: f64,
   #[setting(
      key = "enabledLocations",
      title = "Enabled Locations",
      description = "Enable functionality for these IDs. Accepts a comma separated list of DM IDs, channel IDs, and guild IDs. Only used if \"Default Hidden\" is disabled.",
      default = ""
   )]
   enabled_locations: String,
   #[setting(
      key = "disabledLocations",
      title = "Disabled Locations",
      description = "Disable functionality for these IDs. Accepts a comma separated list of DM IDs, channel IDs, and guild IDs. Only used if \"Default Hidden\" is enabled.",
      default = ""
   )]
   disabled_locations: String,
}

impl Options {
   /// The original's `getEffectiveList`: the list the default-hidden mode reads.
   fn effective(&self) -> (&'static str, Vec<String>) {
      if self.default_hidden {
         ("disabledLocations", logic::list(&self.disabled_locations))
      } else {
         ("enabledLocations", logic::list(&self.enabled_locations))
      }
   }
}

const COMMAND: u32 = 0;
const TYPING: u32 = 1;
const READY: u32 = 2;
const GUILD: u32 = 3;
const CHANNEL: u32 = 4;
const BUTTON: u32 = 5;
const VOICE: u32 = 6;
const SENT: u32 = 7;
const OTHERS_TYPING: u32 = 8;

/// Own sends remembered for the temporary threshold, oldest dropped past this.
const SENT_CAP: usize = 256;

const KEYS_PATH: &str = "M18.333 15.556H1.667a1.667 1.667 0 0 1 -1.667 -1.667v-10a1.667 1.667 0 0 1 1.667 -1.667h16.667a1.667 1.667 0 0 1 1.667 1.667v10a1.667 1.667 0 0 1 -1.667 1.667M4.444 6.25V4.861a0.417 0.417 0 0 0 -0.417 -0.417H2.639a0.417 0.417 0 0 0 -0.417 0.417V6.25a0.417 0.417 0 0 0 0.417 0.417h1.389a0.417 0.417 0 0 0 0.417 -0.417m3.333 0V4.861a0.417 0.417 0 0 0 -0.417 -0.417H5.973a0.417 0.417 0 0 0 -0.417 0.417V6.25a0.417 0.417 0 0 0 0.417 0.417h1.389a0.417 0.417 0 0 0 0.417 -0.417m3.333 0V4.861a0.417 0.417 0 0 0 -0.417 -0.417h-1.389a0.417 0.417 0 0 0 -0.417 0.417V6.25a0.417 0.417 0 0 0 0.417 0.417h1.389a0.417 0.417 0 0 0 0.417 -0.417m3.333 0V4.861a0.417 0.417 0 0 0 -0.417 -0.417h-1.389a0.417 0.417 0 0 0 -0.417 0.417V6.25a0.417 0.417 0 0 0 0.417 0.417h1.389a0.417 0.417 0 0 0 0.417 -0.417m3.333 0V4.861a0.417 0.417 0 0 0 -0.417 -0.417h-1.389a0.417 0.417 0 0 0 -0.417 0.417V6.25a0.417 0.417 0 0 0 0.417 0.417h1.389a0.417 0.417 0 0 0 0.417 -0.417m-11.667 3.333V8.194a0.417 0.417 0 0 0 -0.417 -0.417H4.306a0.417 0.417 0 0 0 -0.417 0.417V9.583a0.417 0.417 0 0 0 0.417 0.417h1.389a0.417 0.417 0 0 0 0.417 -0.417m3.333 0V8.194a0.417 0.417 0 0 0 -0.417 -0.417H7.639a0.417 0.417 0 0 0 -0.417 0.417V9.583a0.417 0.417 0 0 0 0.417 0.417h1.389a0.417 0.417 0 0 0 0.417 -0.417m3.333 0V8.194a0.417 0.417 0 0 0 -0.417 -0.417h-1.389a0.417 0.417 0 0 0 -0.417 0.417V9.583a0.417 0.417 0 0 0 0.417 0.417h1.389a0.417 0.417 0 0 0 0.417 -0.417m3.333 0V8.194a0.417 0.417 0 0 0 -0.417 -0.417h-1.389a0.417 0.417 0 0 0 -0.417 0.417V9.583a0.417 0.417 0 0 0 0.417 0.417h1.389a0.417 0.417 0 0 0 0.417 -0.417m-11.667 3.333v-1.389a0.417 0.417 0 0 0 -0.417 -0.417H2.639a0.417 0.417 0 0 0 -0.417 0.417V12.917a0.417 0.417 0 0 0 0.417 0.417h1.389a0.417 0.417 0 0 0 0.417 -0.417m10 0v-1.389a0.417 0.417 0 0 0 -0.417 -0.417H5.973a0.417 0.417 0 0 0 -0.417 0.417V12.917a0.417 0.417 0 0 0 0.417 0.417h8.056a0.417 0.417 0 0 0 0.417 -0.417m3.333 0v-1.389a0.417 0.417 0 0 0 -0.417 -0.417h-1.389a0.417 0.417 0 0 0 -0.417 0.417V12.917a0.417 0.417 0 0 0 0.417 0.417h1.389a0.417 0.417 0 0 0 0.417 -0.417";

/// The original's keyboard, with its red slash while typing is hidden here.
fn icon(hidden: bool) -> String {
   if hidden {
      format!(
         r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><mask id="m"><path fill="#fff" d="M0 0h24v24H0Z"/><path stroke="#000" stroke-width="5.99068" d="M0 24 24 0" transform="translate(-2, -3)"/></mask></defs><path fill="currentColor" mask="url(#m)" d="{KEYS_PATH}" transform="translate(2, 3)"/><path fill="#ed4245" d="m21.178 1.70703 1.414 1.414L4.12103 21.593l-1.414-1.415L21.178 1.70703Z"/></svg>"##
      )
   } else {
      format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="{KEYS_PATH}" transform="translate(2, 3)"/></svg>"#)
   }
}

#[derive(Default)]
struct State {
   hooks:   Vec<Subscription>,
   /// Voice and own-message watches, held only while a setting needs them.
   watches: Vec<Subscription>,
   /// Drops other people's typing while both hide settings are on.
   others:  Option<Subscription>,
   calls:   Vec<Interceptor>,
   command: Option<Command>,
   button:  Option<(Node, Mounted)>,
}

/// What the plugin has learned from the gateway. Kept apart from `STATE`
/// because drawing the button reads it while `STATE` is held.
#[derive(Default)]
struct Seen {
   /// Channel id to its guild id, none for DMs.
   guilds: HashMap<u64, Option<u64>>,
   /// The voice channel you are connected to.
   voice:  Option<u64>,
   /// Channel id to when you last sent a message there, in ms.
   sent:   HashMap<u64, u64>,
}

thread_local! {
   static STATE: std::cell::RefCell<State> = std::cell::RefCell::new(State::default());
   static SEEN: std::cell::RefCell<Seen> = std::cell::RefCell::new(Seen::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn items(json: &Value, key: &str) -> Vec<Value> {
   json.get(key).filter(|list| list.kind() == Kind::Array).map(|list| list.items()).unwrap_or_default()
}

fn learn_guild(guild: &Value) {
   let Some(guild_id) = id(guild, "id") else { return };
   let me = current_user();
   SEEN.with_borrow_mut(|seen| {
      for key in ["channels", "threads"] {
         for channel in items(guild, key) {
            if let Some(channel) = id(&channel, "id") {
               seen.guilds.insert(channel, Some(guild_id));
            }
         }
      }
      for state in items(guild, "voice_states") {
         if me.is_some() && id(&state, "user_id") == me {
            seen.voice = id(&state, "channel_id");
         }
      }
   });
}

fn learn_ready(json: &Value) {
   for guild in items(json, "guilds") {
      learn_guild(&guild);
   }
   SEEN.with_borrow_mut(|seen| {
      for channel in items(json, "private_channels") {
         if let Some(channel) = id(&channel, "id") {
            seen.guilds.insert(channel, None);
         }
      }
   });
}

fn guild_of(channel: u64) -> Option<u64> {
   SEEN.with_borrow(|seen| seen.guilds.get(&channel).copied().flatten())
}

/// The original's verdict for a channel: hidden by the lists, and why it
/// shows anyway if it does.
fn judge(options: &Options, channel: u64) -> (bool, Implicit, &'static str) {
   let guild = guild_of(channel).map(|guild| guild.to_string());
   let channel_text = channel.to_string();
   let (_, list) = options.effective();
   let disallowed = logic::explicitly_disallowed(options.enabled_globally, options.default_hidden, &list, guild.as_deref(), &channel_text);
   let threshold = if guild.is_some() { options.threshold_servers } else { options.threshold_dms };
   let (in_voice, sent) = SEEN.with_borrow(|seen| (seen.voice == Some(channel), seen.sent.get(&channel).copied()));
   let implicit = logic::implicitly_allowed(options.always_in_voice, in_voice, threshold, sent, now());
   (disallowed, implicit, logic::location(&list, guild.as_deref(), &channel_text))
}

fn look() -> Component {
   let options = Options::load();
   let (label, hidden) = match current_place().channel {
      Some(channel) => {
         let (disallowed, implicit, location) = judge(&options, channel);
         (logic::tooltip(options.enabled_globally, implicit, disallowed, location), disallowed && implicit == Implicit::No)
      },
      None => (logic::tooltip(options.enabled_globally, Implicit::No, false, "Global"), false),
   };
   Component::Button(Button {
      label,
      icon: Some(sunbird::plugin::types::Icon::Svg(icon(hidden))),
      style: ButtonStyle::Icon,
      active: hidden,
      disabled: false,
   })
}

fn refresh() {
   STATE.with_borrow(|state| {
      if let Some((node, _)) = &state.button {
         let _ = node.update(&look());
      }
   });
}

impl State {
   fn place_button(&mut self, options: &Options) {
      self.button = None;
      if !options.chat_icon {
         return;
      }
      match Node::create(BUTTON, &look()).and_then(|node| mount(Slot::ComposerActions.name(), &node).map(|mounted| (node, mounted))) {
         Ok(held) => self.button = Some(held),
         Err(err) => write(Level::Info, &format!("silent-typing: no button: {}", err.name())),
      }
   }

   /// Watches voice moves and your own messages only while a setting reads them.
   fn watch(&mut self, options: &Options) {
      self.watches.clear();
      let me = current_user();
      if options.always_in_voice {
         let filter = Filter { channel: None, guild: None, author: None };
         if let Ok(hook) = subscribe(VOICE, Event::VoiceStateUpdate.name(), filter) {
            self.watches.push(hook);
         }
      }
      if options.threshold_servers > 0.0 || options.threshold_dms > 0.0 {
         let filter = Filter { channel: None, guild: None, author: me };
         if let Ok(hook) = subscribe(SENT, Event::MessageCreate.name(), filter) {
            self.watches.push(hook);
         }
      }
      self.others = if options.hide_chat_box && options.hide_members_list {
         let all = Filter { channel: None, guild: None, author: None };
         intercept(OTHERS_TYPING, Event::TypingStart.name(), all)
            .inspect_err(|err| write(Level::Info, &format!("silent-typing: typing hook: {err:?}")))
            .ok()
      } else {
         None
      };
   }
}

fn set_text(key: &str, value: String) {
   let _ = settings::set(key, &SettingValue::Text(value));
}

fn set_switch(key: &str, on: bool) {
   let _ = settings::set(key, &SettingValue::Switch(on));
}

/// The original's `performAction` for the chat the button sits in.
fn perform(action: ClickAction, channel: Option<u64>) {
   let options = Options::load();
   match action {
      ClickAction::Global => set_switch("enabledGlobally", !options.enabled_globally),
      ClickAction::Channel => {
         if let Some(channel) = channel {
            let (key, list) = options.effective();
            set_text(key, logic::toggle(&list.join(", "), &channel.to_string()));
         }
      },
      ClickAction::Guild => {
         if let Some(guild) = channel.and_then(guild_of) {
            let (key, list) = options.effective();
            set_text(key, logic::toggle(&list.join(", "), &guild.to_string()));
         }
      },
      ClickAction::Settings => {
         if open_sunbird_settings(Some("hc-silent-typing")).is_err() {
            toast("Silent Typing: the settings did not open");
         }
      },
   }
   refresh();
}

fn bool_option(name: &str, description: &str) -> CommandOption {
   CommandOption {
      name: name.to_owned(),
      description: description.to_owned(),
      kind: OptionKind::Boolean,
      required: false,
      ..Default::default()
   }
}

fn declare() -> Result<Command, String> {
   let choice = |name: &str, value: &str| CommandChoice { name: name.to_owned(), value: ChoiceValue::Text(value.to_owned()) };
   let options = vec![
      CommandOption {
         name: "toggle".to_owned(),
         description: "Toggle functionality globally, for the channel, or for the guild.".to_owned(),
         kind: OptionKind::Text,
         required: false,
         choices: vec![choice("Global", "global"), choice("Channel", "channel"), choice("Guild", "guild")],
         ..Default::default()
      },
      bool_option("chat-bar-indicators", "Hide other users' typing indicators from above the chat bar."),
      bool_option("members-list-indicators", "Hide other users' typing indicators from the members list."),
      bool_option("chat-icon", "Show an icon in the chat bar for toggling the plugin on the go."),
      bool_option("chat-context-menu", "Show a dropdown in the chat context menu to toggle plugin settings on the go."),
      bool_option("default-hidden", "Whether to hide typing in DMs/channels/guilds by default or not."),
   ];
   declare_command(COMMAND, "silent-typing", "Hide your typing indicator from chat.", None, &CommandShape::Options(options))
      .map_err(|err| format!("/silent-typing: {err:?}"))
}

struct SilentTyping;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, rewrite, discord_write],
   enabled: false,
   description: "Silent Typing: hide that you are typing",
   version: "0.2.0",
   author: "Halo (from HaloCord's SilentTyping)",
)]
impl Plugin for SilentTyping {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let hooks = vec![
         subscribe(READY, Event::Ready.name(), all()).map_err(gateway)?,
         subscribe(GUILD, Event::GuildCreate.name(), all()).map_err(gateway)?,
         subscribe(CHANNEL, Event::ChannelCreate.name(), all()).map_err(gateway)?,
      ];
      let route = Route {
         method: Some(Method::Post),
         endpoint: Api::Typing.into(),
      };
      let calls = vec![intercept_requests(TYPING, &route)];
      let command = declare()?;
      let options = Options::load();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.calls = calls;
         state.command = Some(command);
         state.watch(&options);
         state.place_button(&options);
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| match key {
         OptionsKey::ChatIcon => state.place_button(&options),
         OptionsKey::AlwaysInVoice | OptionsKey::ThresholdServers | OptionsKey::ThresholdDms | OptionsKey::HideChatBox | OptionsKey::HideMembersList => {
            state.watch(&options);
         },
         _ => {},
      });
      refresh();
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      match tag {
         READY => learn_ready(&payload.json()),
         GUILD => learn_guild(&payload.json()),
         CHANNEL => {
            let json = payload.json();
            if let Some(channel) = id(&json, "id") {
               let guild = id(&json, "guild_id");
               SEEN.with_borrow_mut(|seen| {
                  seen.guilds.insert(channel, guild);
               });
            }
         },
         VOICE => {
            let json = payload.json();
            if current_user().is_some() && id(&json, "user_id") == current_user() {
               SEEN.with_borrow_mut(|seen| seen.voice = id(&json, "channel_id"));
               refresh();
            }
         },
         SENT => {
            let json = payload.json();
            let Some(channel) = id(&json, "channel_id") else { return };
            let guild = id(&json, "guild_id");
            SEEN.with_borrow_mut(|seen| {
               if seen.sent.len() >= SENT_CAP
                  && !seen.sent.contains_key(&channel)
                  && let Some(oldest) = seen.sent.iter().min_by_key(|(_, at)| **at).map(|(channel, _)| *channel)
               {
                  seen.sent.remove(&oldest);
               }
               seen.sent.insert(channel, now());
               if guild.is_some() {
                  seen.guilds.insert(channel, guild);
               }
            });
            let options = Options::load();
            let threshold = if guild.is_some() { options.threshold_servers } else { options.threshold_dms };
            if threshold > 0.0 {
               refresh();
               // Redraws once the window closes, as the original's timer did.
               let wait = (threshold * 1000.0 + 25.0).min(3_600_000.0) as u32;
               sleep(wait).await;
               refresh();
            }
         },
         _ => {},
      }
   }

   fn rewrite(_tag: u32, payload: &Payload) -> rewrite_handler::Verdict {
      let json = payload.json();
      if current_user().is_some() && id(&json, "user_id") == current_user() {
         return rewrite_handler::Verdict::Keep;
      }
      rewrite_handler::Verdict::Drop
   }

   fn discord_request(_tag: u32, request: Request, _body: &Body) -> RequestVerdict {
      let Some(channel) = request.channel else {
         return RequestVerdict::Keep;
      };
      let (disallowed, implicit, _) = judge(&Options::load(), channel);
      if disallowed && implicit == Implicit::No { RequestVerdict::Drop } else { RequestVerdict::Keep }
   }

   async fn invoked(_tag: u32, invocation: Invocation, place: Place) -> Outcome {
      let mut updated = false;
      for argument in invocation.arguments {
         match (argument.name.as_str(), argument.value) {
            ("toggle", OptionValue::Text(location)) => {
               updated = true;
               match location.as_str() {
                  "global" => perform(ClickAction::Global, place.channel),
                  "guild" => perform(ClickAction::Guild, place.channel),
                  _ => perform(ClickAction::Channel, place.channel),
               }
            },
            ("chat-icon", OptionValue::Boolean(on)) => {
               updated = true;
               set_switch("chatIcon", on);
            },
            ("chat-context-menu", OptionValue::Boolean(on)) => {
               updated = true;
               set_switch("chatContextMenu", on);
            },
            ("default-hidden", OptionValue::Boolean(on)) => {
               updated = true;
               set_switch("defaultHidden", on);
            },
            _ => {},
         }
      }
      refresh();
      Outcome::Reply(if updated { "Silent typing settings updated." } else { "No changes made to silent typing settings." }.to_owned())
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, place: Place) {
      if let ui_handler::Event::Press = event {
         perform(Options::load().left_click, place.channel.or(current_place().channel));
      }
   }
}
