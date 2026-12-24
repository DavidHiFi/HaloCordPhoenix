mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use logic::Entry;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as Arg,
      declare,
   },
   entities::Message,
   host,
   json::Value,
   storage,
   types::Place,
   ui::{
      Action,
      Choice,
      Decorator,
      MessageAction,
      Piece,
      Rendered,
      add_message_action,
      decorate,
      toast,
   },
};
use sunbird_sdk::Decoration;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "tags",
      title = "Tags",
      description = "The tags on a message's Tags menu, split with commas",
      default = "TODO, Important, Question, Funny"
   )]
   tags:    String,
   #[setting(key = "chips", title = "Show tags under messages", description = "Draw a message's tags under its text", default = true)]
   chips:   bool,
   #[setting(key = "chipColor", title = "Tag colour", description = "#rgb or #rrggbb for the tag line. Empty uses Discord's own", default = "")]
   color:   String,
   #[setting(key = "chipPrefix", title = "Tag line start", description = "Text before the tags under a message", default = "Tags:")]
   prefix:  String,
   #[setting(key = "toasts", title = "Say what changed", description = "Show a toast when a tag is added or taken off", default = true)]
   toasts:  bool,
   #[setting(key = "preview", title = "Preview length", description = "How many characters of each message the command shows", default = 80.0)]
   preview: f64,
   #[setting(key = "command", title = "Command name", description = "The slash command that lists tagged messages, without the slash", default = "messagetags")]
   command: String,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Menu,
   Chips,
   List,
}

#[derive(Default)]
struct State {
   entries: HashMap<u64, Entry>,
   tags:    Vec<String>,
   menu:    Option<Action>,
   chips:   Option<Decorator>,
   command: Option<Command>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

const PREFIX: &str = "m:";

fn id(value: Option<Value>) -> Option<u64> {
   let value = value?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn read(json: &str) -> Option<Entry> {
   let json = Value::parse(json)?;
   Some(Entry {
      id:      id(json.get("id"))?,
      channel: id(json.get("channel"))?,
      guild:   id(json.get("guild")),
      author:  json.get("author").and_then(|value| value.text()).unwrap_or_default(),
      content: json.get("content").and_then(|value| value.text()).unwrap_or_default(),
      tags:    json.get("tags").map(|tags| tags.items().iter().filter_map(Value::text).collect()).unwrap_or_default(),
      time:    json.get("time").and_then(|value| value.unsigned()).unwrap_or_default(),
   })
}

fn load() -> HashMap<u64, Entry> {
   storage::keys()
      .into_iter()
      .filter(|key| key.starts_with(PREFIX))
      .filter_map(|key| storage::get(&key).as_deref().and_then(read))
      .map(|entry| (entry.id, entry))
      .collect()
}

fn choice(label: &str, danger: bool) -> Choice {
   Choice { label: label.to_owned(), icon: None, danger }
}

fn build(options: &Options) {
   let tags = logic::list(&options.tags);
   let mut children: Vec<Choice> = tags.iter().map(|tag| choice(tag, false)).collect();
   children.push(choice("Clear tags", true));
   let menu = add_message_action(Hook::Menu.into(), &MessageAction {
      row: choice("Tags", false),
      priority: 0,
      conditional: false,
      children,
   });
   if let Err(err) = &menu {
      toast(&format!("Message Tags: menu {}", err.name()));
   }
   let chips = if options.chips { decorate(Hook::Chips.into(), Decoration::MessageContent.name(), 0).ok() } else { None };
   let name = options.command.trim().trim_start_matches('/').to_lowercase();
   let name = if name.is_empty() { "messagetags".to_owned() } else { name };
   let parameters = [
      Parameter {
         name:        "tag".to_owned(),
         description: "Only messages with this tag".to_owned(),
         kind:        ParameterKind::Text,
         required:    false,
      },
      Parameter {
         name:        "search".to_owned(),
         description: "Only messages whose author or text has this".to_owned(),
         kind:        ParameterKind::Text,
         required:    false,
      },
   ];
   let command = declare(Hook::List.into(), &name, "Lists the messages you tagged, with links to jump to them", None, &parameters).ok();
   STATE.with_borrow_mut(|state| {
      state.tags = tags;
      state.menu = menu.ok();
      state.chips = chips;
      state.command = command;
   });
}

fn save(entry: &Entry) {
   let key = format!("{PREFIX}{}", entry.id);
   if entry.tags.is_empty() {
      storage::delete(&key);
   } else if storage::set(&key, &entry.to_json()).is_err() {
      toast("Message Tags: couldn't save");
   }
}

fn redraw(id: u64) {
   STATE.with_borrow(|state| {
      if let Some(chips) = &state.chips {
         chips.invalidate(Some(id));
      }
   });
}

struct MessageTags;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [],
   description: "Tag messages with private labels like TODO or Important, see them under the message, and list them with /tags",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for MessageTags {
   async fn init() -> Result<(), String> {
      STATE.with_borrow_mut(|state| state.entries = load());
      build(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      STATE.with_borrow_mut(|state| {
         state.menu = None;
         state.chips = None;
         state.command = None;
      });
      build(&settings);
   }

   async fn message_action(_tag: Hook, child: Option<u32>, message: &Message) {
      let (Some(id), Some(channel), Some(child)) = (message.id(), message.channel(), child) else {
         return;
      };
      let options = Options::load();
      let picked = STATE.with_borrow(|state| state.tags.get(child as usize).cloned());
      let said = STATE.with_borrow_mut(|state| {
         let entry = state.entries.entry(id).or_insert_with(|| Entry {
            id,
            channel,
            guild: message.guild(),
            author: message.author().and_then(|author| author.username()).unwrap_or_else(|| "Unknown".to_owned()),
            content: logic::snippet(&message.content().unwrap_or_default(), 140),
            tags: Vec::new(),
            time: host::now(),
         });
         let said = match &picked {
            Some(tag) => {
               let (tags, added) = logic::toggle(&entry.tags, tag);
               entry.tags = tags;
               format!("{} {tag}", if added { "Tagged" } else { "Took off" })
            },
            None => {
               entry.tags.clear();
               "Cleared the tags".to_owned()
            },
         };
         save(entry);
         if entry.tags.is_empty() {
            state.entries.remove(&id);
         }
         said
      });
      redraw(id);
      if options.toasts {
         toast(&said);
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let tags = STATE.with_borrow(|state| state.entries.get(&id).map(|entry| entry.tags.join(", ")))?;
      let options = Options::load();
      let text = format!("{} {tags}", options.prefix.trim()).trim().to_owned();
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: logic::color(&options.color),
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }

   async fn command_with(_tag: Hook, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let mut tag = None;
      let mut search = None;
      for argument in arguments {
         match (argument.name.as_str(), argument.value) {
            ("tag", Arg::Text(text)) => tag = Some(text),
            ("search", Arg::Text(text)) => search = Some(text),
            _ => {},
         }
      }
      let preview = Options::load().preview.clamp(10.0, 300.0);
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 10..300")]
      let preview = preview as usize;
      let entries: Vec<Entry> = STATE.with_borrow(|state| state.entries.values().cloned().collect());
      Outcome::Reply(logic::report(&entries, tag.as_deref(), search.as_deref(), preview))
   }
}
