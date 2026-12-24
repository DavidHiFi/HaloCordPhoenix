mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler;
use sunbird::plugin::{
   commands::pick_files,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      defer,
      now,
      sleep,
   },
   log::{
      Level,
      write,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Dialog,
      DialogSize,
      Mounted,
      Node,
      Select,
      SelectEntry,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      UiError,
      current_place,
      mount,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Location {
   #[choice(value = "chatbar", label = "Beside the message box")]
   ChatBar,
   #[choice(value = "headerbar", label = "In the title bar")]
   HeaderBar,
   #[choice(value = "channeltoolbar", label = "In the channel header")]
   ChannelToolbar,
   #[choice(value = "disabled", label = "Nowhere")]
   Disabled,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "location",
      title = "Where the button goes",
      description = "Beside the message box, in the title bar, in the channel header, or nowhere",
      default = Location::ChatBar
   )]
   location:        Location,
   #[setting(
      key = "defaultDelay",
      title = "Delay between messages (milliseconds)",
      description = "The wait the panel starts on. It can be changed in the panel",
      default = 500.0
   )]
   default_delay:   f64,
   #[setting(
      key = "defaultShuffle",
      title = "Random order at first",
      description = "Start each flood picking phrases at random instead of in order",
      default = true
   )]
   default_shuffle: bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Open,
   Dialog,
   Load,
   Default,
   Delay,
   Shuffle,
   StartStop,
   Close,
   Tick,
}

const ICON: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">"#,
   r##"<path fill="currentColor" fill-rule="evenodd" d="M22 4v1.51a6 6 0 0 1-1.76 4.25l-4.1 4.1a.5.5 0 0 0-.14.35v3.74a3 3 0 0 1-.66 1.87l-1.79 2.24a.5.5 0 0 1-.86-.14l-1.86-5.02a.5.5 0 0 0-.11-.18l-3.46-3.46a.5.5 0 0 0-.17-.11l-4.8-1.85a.5.5 0 0 1-.15-.85l2.02-1.73A3 3 0 0 1 6.1 8h3.68a.5.5 0 0 0 .36-.15l4.1-4.1A6 6 0 0 1 18.48 2H20a2 2 0 0 1 2 2Z" clip-rule="evenodd"/>"##,
   r#"<path fill="currentColor" d="M17 9a2 2 0 1 0 0-4 2 2 0 0 0 0 4Z"/><path fill="currentColor" d="M9 19a1 1 0 0 0-1-1H7a1 1 0 0 1-1-1v-1a1 1 0 0 0-1-1 3 3 0 0 0-3 3v3a1 1 0 0 0 1 1h3a3 3 0 0 0 3-3Z"/></svg>"#
);

struct Panel {
   _dialog:     Mounted,
   channel:     u64,
   messages:    Vec<String>,
   source:      Node,
   status:      Node,
   start:       Node,
   delay_ms:    u64,
   shuffle:     bool,
   running:     bool,
   generation:  u64,
   sent:        u64,
   index:       u64,
   extra_ms:    u64,
   random_state: u64,
}

#[derive(Default)]
struct State {
   _button: Option<(Node, Mounted)>,
   panel:   Option<Panel>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack { gap, align, wrap: false }
}

fn plain_button(tag: Hook, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(
      tag.into(),
      &Component::Button(Button {
         label: label.to_owned(),
         icon: None,
         style,
         active: false,
         disabled: false,
      }),
   )
}

fn start_look(running: bool) -> Component {
   Component::Button(Button {
      label: if running { "Stop flood".to_owned() } else { "Start flood".to_owned() },
      icon: None,
      style: if running { ButtonStyle::Danger } else { ButtonStyle::Primary },
      active: running,
      disabled: false,
   })
}

fn set_status(status: &str) {
   STATE.with_borrow(|state| {
      if let Some(panel) = &state.panel {
         let _ = panel.status.update(&text(status.to_owned(), TextStyle::Muted));
      }
   });
}

fn set_source(label: &str) {
   STATE.with_borrow(|state| {
      if let Some(panel) = &state.panel {
         let _ = panel.source.update(&text(label.to_owned(), TextStyle::Body));
      }
   });
}

fn refresh_start() {
   STATE.with_borrow(|state| {
      if let Some(panel) = &state.panel {
         let _ = panel.start.update(&start_look(panel.running));
      }
   });
}

fn stop_flood(note: &str) {
   STATE.with_borrow_mut(|state| {
      if let Some(panel) = &mut state.panel {
         panel.running = false;
         panel.generation += 1;
         panel.extra_ms = 0;
      }
   });
   refresh_start();
   set_status(note);
}

fn open_panel() {
   let Some(channel) = current_place().channel else {
      toast("Open a channel first");
      return;
   };
   let options = Options::load();
   let delay = logic::nearest_delay(options.default_delay);
   let built = (|| -> Result<(Mounted, Node, Node, Node), UiError> {
      let root = Node::create(Hook::Dialog.into(), &Component::Column(stack(Space::Md, Align::Stretch)))?;
      root.insert(&Node::create(Hook::Dialog.into(), &text("Messages source".to_owned(), TextStyle::Label))?, None);
      let source = Node::create(Hook::Dialog.into(), &text(format!("Default ({} phrases)", logic::DEFAULT_PHRASES.len()), TextStyle::Body))?;
      root.insert(&source, None);
      let row = Node::create(Hook::Dialog.into(), &Component::Row(stack(Space::Sm, Align::Center)))?;
      row.insert(&plain_button(Hook::Load, "Load .txt", ButtonStyle::Secondary)?, None);
      row.insert(&plain_button(Hook::Default, "Default", ButtonStyle::Secondary)?, None);
      root.insert(&row, None);
      root.insert(&Node::create(Hook::Dialog.into(), &text("Delay between messages".to_owned(), TextStyle::Label))?, None);
      let entries: Vec<SelectEntry> = logic::DELAY_OPTIONS_MS
         .iter()
         .map(|ms| SelectEntry { value: ms.to_string(), label: logic::delay_label(*ms) })
         .collect();
      root.insert(
         &Node::create_select(
            Hook::Delay.into(),
            &Select { entries, selected: Some(delay.to_string()) },
         )?,
         None,
      );
      root.insert(
         &Node::create(
            Hook::Shuffle.into(),
            &Component::Toggle(Toggle { label: "Random order".to_owned(), on: options.default_shuffle }),
         )?,
         None,
      );
      let status = Node::create(Hook::Dialog.into(), &text(String::new(), TextStyle::Muted))?;
      root.insert(&status, None);
      let footer = Node::create(Hook::Dialog.into(), &Component::Row(stack(Space::Sm, Align::End)))?;
      let start = Node::create(Hook::StartStop.into(), &start_look(false))?;
      footer.insert(&start, None);
      footer.insert(&plain_button(Hook::Close, "Close", ButtonStyle::Secondary)?, None);
      let dialog = open_dialog(
         &Dialog {
            title: "Flood Panel".to_owned(),
            subtitle: None,
            size: DialogSize::Medium,
         },
         &root,
         Some(&footer),
      )?;
      Ok((dialog, source, status, start))
   })();
   match built {
      Ok((dialog, source, status, start)) => {
         STATE.with_borrow_mut(|state| {
            state.panel = Some(Panel {
               _dialog: dialog,
               channel,
               messages: logic::DEFAULT_PHRASES.iter().map(|line| (*line).to_owned()).collect(),
               source,
               status,
               start,
               delay_ms: delay,
               shuffle: options.default_shuffle,
               running: false,
               generation: 0,
               sent: 0,
               index: 0,
               extra_ms: 0,
               random_state: now() ^ 0xF100_D5EED,
            });
         });
      },
      Err(err) => toast(&format!("Flood Panel: could not open ({})", err.name())),
   }
}

async fn load_text() {
   match pick_files().await {
      Some(mut files) if !files.is_empty() => {
         let file = files.remove(0);
         let lines = logic::lines_from_text(&String::from_utf8_lossy(&file.bytes));
         if lines.is_empty() {
            toast("That file has no phrases in it");
            return;
         }
         let label = format!("{} ({} phrases)", file.filename, lines.len());
         STATE.with_borrow_mut(|state| {
            if let Some(panel) = &mut state.panel {
               panel.messages = lines;
            }
         });
         set_source(&label);
      },
      _ => toast("The file picker is not available on this platform yet. The built-in phrases still work"),
   }
}

async fn ticker(generation: u64) {
   loop {
      let Some((channel, delay, extra)) = STATE.with_borrow(|state| {
         state
            .panel
            .as_ref()
            .map(|panel| (panel.channel, panel.delay_ms, panel.extra_ms))
      }) else {
         return;
      };
      sleep(logic::effective_delay(delay, extra).min(3_600_000) as u32).await;
      let job = STATE.with_borrow_mut(|state| {
         let panel = state.panel.as_mut()?;
         if panel.generation != generation || !panel.running {
            return None;
         }
         let at = logic::pick_index(panel.messages.len(), panel.shuffle, panel.index, &mut panel.random_state);
         panel.index += 1;
         let content = panel.messages.get(at)?.clone();
         panel.extra_ms = 0;
         Some((channel, content))
      });
      let Some((channel, content)) = job else {
         return;
      };
      let rand = STATE.with_borrow_mut(|state| {
         state
            .panel
            .as_mut()
            .map(|panel| logic::next_random(&mut panel.random_state))
            .unwrap_or_default()
      });
      let request = Write {
         method: WriteMethod::Post,
         path: format!("/channels/{channel}/messages"),
         body: Some(logic::body(&content, &logic::make_nonce(now(), rand))),
      };
      match send(request).await {
         Ok(response) if response.status == 429 => {
            STATE.with_borrow_mut(|state| {
               if let Some(panel) = &mut state.panel {
                  panel.extra_ms = 1000;
               }
            });
            set_status("Rate limited — waiting...");
         },
         Ok(_) => {
            let sent = STATE.with_borrow_mut(|state| {
               let Some(panel) = state.panel.as_mut() else {
                  return 0;
               };
               panel.sent += 1;
               panel.sent
            });
            set_status(&format!("Sent: {sent}"));
         },
         Err(_) => set_status("Network error..."),
      }
   }
}

fn toggle_flood() {
   let generation = STATE.with_borrow_mut(|state| {
      let panel = state.panel.as_mut()?;
      if panel.running {
         panel.running = false;
         panel.generation += 1;
         return None;
      }
      if panel.messages.is_empty() {
         return None;
      }
      panel.running = true;
      panel.generation += 1;
      Some(panel.generation)
   });
   match generation {
      Some(generation) => {
         refresh_start();
         set_status("Running...");
         defer(Hook::Tick.into(), generation);
      },
      None => {
         let running = STATE.with_borrow(|state| state.panel.as_ref().is_some_and(|panel| panel.running));
         if !running && STATE.with_borrow(|state| state.panel.is_some()) {
            stop_flood("Stopped");
         } else if STATE.with_borrow(|state| state.panel.as_ref().is_some_and(|panel| panel.messages.is_empty())) {
            toast("No phrases to send");
         }
      },
   }
}

/// The title bar is where HaloCord put header buttons. A Sunbird without that row has the channel
/// header.
fn attach(slot: Slot, title_bar: bool, node: &Node) -> Result<Mounted, sunbird::plugin::ui::UiError> {
   if title_bar && let Ok(mounted) = mount("title-bar", node) {
      return Ok(mounted);
   }
   mount(slot.name(), node)
}

fn sync_button(location: Location) {
   STATE.with_borrow_mut(|state| {
      state._button = None;
      let slot = match location {
         Location::ChatBar => Slot::ComposerActions,
         Location::HeaderBar | Location::ChannelToolbar => Slot::HeaderActions,
         Location::Disabled => return,
      };
      let look = Component::Button(Button {
         label: "Flood Panel".to_owned(),
         icon: Some(if matches!(slot, Slot::HeaderActions) {
            // The header bar draws only Discord's own icons.
            Icon::Mana("Chat".to_owned())
         } else {
            Icon::Svg(ICON.to_owned())
         }),
         style: ButtonStyle::Icon,
         active: false,
         disabled: false,
      });
      let made = Node::create(Hook::Open.into(), &look)
         .map_err(|err| err.name().to_owned())
         .and_then(|node| attach(slot, matches!(location, Location::HeaderBar), &node).map(|mounted| (node, mounted)).map_err(|err| err.name().to_owned()));
      match made {
         Ok(button) => state._button = Some(button),
         Err(err) => write(Level::Info, &format!("hc-flood-panel: no button: {err}")),
      }
   });
}

struct FloodPanel;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [discord_write],
   description: "Sends a flood of messages from built-in phrases or a text file, at your pace",
   version: "0.1.2",
   author: "HaloCord (from TestCord's FloodPanel)",
   enabled: false,
)]
impl Plugin for FloodPanel {
   async fn init() -> Result<(), String> {
      sync_button(Options::load().location);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Location) {
         sync_button(options.location);
      }
   }

   async fn ui_event(tag: Hook, event: ui_handler::Event, _place: Place) {
      match (tag, event) {
         (Hook::Open, ui_handler::Event::Press) => open_panel(),
         (Hook::Load, ui_handler::Event::Press) => load_text().await,
         (Hook::Default, ui_handler::Event::Press) => {
            STATE.with_borrow_mut(|state| {
               if let Some(panel) = &mut state.panel {
                  panel.messages = logic::DEFAULT_PHRASES.iter().map(|line| (*line).to_owned()).collect();
               }
            });
            set_source(&format!("Default ({} phrases)", logic::DEFAULT_PHRASES.len()));
         },
         (Hook::Delay, ui_handler::Event::Input(value)) => {
            if let Ok(ms) = value.parse::<u64>() {
               STATE.with_borrow_mut(|state| {
                  if let Some(panel) = &mut state.panel {
                     panel.delay_ms = ms;
                  }
               });
            }
         },
         (Hook::Shuffle, ui_handler::Event::Toggled(on)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(panel) = &mut state.panel {
                  panel.shuffle = on;
               }
            });
         },
         (Hook::StartStop, ui_handler::Event::Press) => toggle_flood(),
         (Hook::Close, ui_handler::Event::Press) | (Hook::Dialog, ui_handler::Event::Dismissed) => {
            stop_flood("Stopped");
            STATE.with_borrow_mut(|state| state.panel = None);
         },
         _ => {},
      }
   }

   async fn deferred(tag: Hook, id: u64) {
      if matches!(tag, Hook::Tick) {
         ticker(id).await;
      }
   }
}
