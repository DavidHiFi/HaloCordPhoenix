mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use logic::Who;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as CommandValue,
      declare,
   },
   discord::get,
   host::now,
   json::Value,
   rewrite::enqueue,
   types::Place,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "dismissButton",
      title = "Clyde dismiss button",
      description = "Put Clyde's Dismiss message button on spoofed Clyde messages",
      default = true
   )]
   dismiss: bool,
   #[setting(
      key = "sayWhenDone",
      title = "Say when spoofed",
      description = "Show a short note after each spoofed message lands",
      default = true
   )]
   say:     bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Boost,
   Clyde,
   ClydePlain,
   Join,
   Pin,
   Call,
   System,
   Purchase,
   Automod,
}

thread_local! {
   static COMMANDS: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
   static COUNTER: Cell<u64> = const { Cell::new(0) };
}

fn param(name: &str, description: &str, kind: ParameterKind, required: bool) -> Parameter {
   Parameter { name: name.to_owned(), description: description.to_owned(), kind, required }
}

fn declare_all() -> Result<(), String> {
   use ParameterKind::{
      Boolean,
      Channel,
      Integer,
      Text,
      User,
   };
   let channel = || param("channel", "Channel to send in", Channel, false);
   let specs: Vec<(Hook, &str, &str, Vec<Parameter>)> = vec![
      (
         Hook::Boost,
         "spoofv2boost",
         "Spoof a server boost notification only you can see",
         vec![
            param("booster", "User who boosted", User, true),
            param("tier", "Boost tier (1-3)", Integer, false),
            channel(),
            param("anonymous", "Send as anonymous boost", Boolean, false),
         ],
      ),
      (
         Hook::Clyde,
         "spoofv2clyde",
         "Spoof a message from Clyde (Discord's bot)",
         vec![param("message", "Message content from Clyde", Text, true), channel()],
      ),
      (
         Hook::ClydePlain,
         "spoofv2clydeplain",
         "Spoof a plain text message from Clyde (Discord's bot)",
         vec![param("message", "Plain text message content from Clyde", Text, true), channel()],
      ),
      (
         Hook::Join,
         "spoofv2join",
         "Spoof a user join notification",
         vec![param("user", "User who joined", User, true), channel()],
      ),
      (
         Hook::Pin,
         "spoofv2pin",
         "Spoof a message pin notification",
         vec![param("user", "User who pinned", User, true), channel()],
      ),
      (
         Hook::Call,
         "spoofv2call",
         "Spoof a call start/end notification",
         vec![
            param("user", "User who started/ended the call", User, true),
            channel(),
            param("action", "Call action: start or end", Text, false),
         ],
      ),
      (
         Hook::System,
         "spoofv2system",
         "Spoof an official Discord system message",
         vec![
            param("message", "System message content", Text, true),
            channel(),
            param("title", "Shade title", Text, false),
            param("type", "Shade colour: announcement, warning, update or maintenance", Text, false),
         ],
      ),
      (
         Hook::Purchase,
         "spoofv2purchase",
         "Spoof a purchase notification",
         vec![
            param("user", "User who made purchase", User, true),
            param("item", "Item purchased", Text, true),
            param("price", "Price (e.g., $9.99)", Text, true),
            channel(),
         ],
      ),
      (
         Hook::Automod,
         "spoofv2automod",
         "Spoof an AutoMod action notification",
         vec![
            param("rule", "AutoMod rule that was triggered", Text, true),
            param("action", "Action taken: block, alert or timeout", Text, true),
            param("user", "User who triggered it", User, false),
            channel(),
         ],
      ),
   ];
   let mut held = Vec::new();
   for (hook, name, description, params) in specs {
      match declare(hook.into(), name, description, None, &params) {
         Ok(command) => held.push(command),
         Err(err) => return Err(format!("/{name}: {err:?}")),
      }
   }
   COMMANDS.set(held);
   Ok(())
}

fn text_arg(args: &[Argument], name: &str) -> Option<String> {
   args.iter().find_map(|argument| {
      if argument.name == name {
         match &argument.value {
            CommandValue::Text(text) => Some(text.clone()),
            _ => None,
         }
      } else {
         None
      }
   })
}

fn user_arg(args: &[Argument], name: &str) -> Option<u64> {
   args.iter().find_map(|argument| {
      if argument.name == name {
         match argument.value {
            CommandValue::User(user) => Some(user),
            _ => None,
         }
      } else {
         None
      }
   })
}

fn int_arg(args: &[Argument], name: &str) -> Option<i64> {
   args.iter().find_map(|argument| {
      if argument.name == name {
         match argument.value {
            CommandValue::Integer(value) => Some(value),
            _ => None,
         }
      } else {
         None
      }
   })
}

fn bool_arg(args: &[Argument], name: &str) -> bool {
   args.iter().any(|argument| argument.name == name && matches!(argument.value, CommandValue::Boolean(true)))
}

fn channel_arg(args: &[Argument], place: &Place) -> Option<u64> {
   args.iter()
      .find_map(|argument| {
         if argument.name == "channel" {
            match argument.value {
               CommandValue::Channel(channel) => Some(channel),
               _ => None,
            }
         } else {
            None
         }
      })
      .or(place.channel)
}

async fn who(id: u64) -> Option<Who> {
   match get(format!("/users/{id}")).await {
      Ok(reply) if reply.status < 300 => {
         let body = Value::parse(&reply.body)?;
         let username = body.get("username").and_then(|one| one.text()).unwrap_or_else(|| "Someone".to_owned());
         let avatar = body.get("avatar").and_then(|one| one.text());
         Some(Who::person(id, &username, avatar.as_deref()))
      },
      _ => None,
   }
}

#[expect(clippy::too_many_arguments, reason = "one argument per part of the spoofed message")]
fn post(kind: u64, who: &Who, content: &str, embeds: &str, components: &str, channel: u64, guild: Option<u64>, done: &str) -> Outcome {
   let seq = COUNTER.get() + 1;
   COUNTER.set(seq);
   let json = logic::message(kind, who, content, embeds, components, channel, guild, &logic::fake_id(now(), seq), now());
   match enqueue(Event::MessageCreate.name(), &json) {
      Ok(()) => Outcome::Reply(done.to_owned()),
      Err(err) => Outcome::Reply(format!("❌ Error: Discord refused it ({})", err.name())),
   }
}

struct SpoofSystemMessages;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [rewrite, discord_read],
   description: "Puts fake Discord system messages only you can see in the open chat",
   version: "0.1.0",
   author: "x2b",
)]
impl Plugin for SpoofSystemMessages {
   async fn init() -> Result<(), String> {
      declare_all()
   }

   async fn command_with(tag: Hook, args: Vec<Argument>, place: Place) -> Outcome {
      let options = Options::load();
      let Some(channel) = channel_arg(&args, &place) else {
         return Outcome::Reply("❌ Error: Invalid channel specified".to_owned());
      };
      let guild = place.guild;
      let done = |text: &str| -> String {
         if options.say {
            text.to_owned()
         } else {
            String::new()
         }
      };
      match tag {
         Hook::Boost => {
            let Some(booster) = user_arg(&args, "booster") else {
               return Outcome::Reply("❌ Error: Invalid booster user specified".to_owned());
            };
            let anonymous = bool_arg(&args, "anonymous");
            let tier = u64::try_from(int_arg(&args, "tier").unwrap_or(1)).unwrap_or(1);
            let embed = logic::boost_embed(tier, (!anonymous).then_some(booster));
            post(8, &Who::system(), "", &embed, "[]", channel, guild, &done("✅ Server boost spoofed!"))
         },
         Hook::Clyde | Hook::ClydePlain => {
            let text = text_arg(&args, "message").unwrap_or_default();
            if let Some(err) = logic::check(&text, "Message", 500) {
               return Outcome::Reply(format!("❌ Error: {err}"));
            }
            if tag == Hook::Clyde {
               let components = if options.dismiss { logic::clyde_components() } else { "[]" };
               post(0, &Who::clyde(), "", &logic::clyde_embed(&text), components, channel, guild, &done("✅ Clyde message spoofed!"))
            } else {
               post(0, &Who::clyde(), &text, "", "[]", channel, guild, &done("✅ Clyde message spoofed!"))
            }
         },
         Hook::Join => {
            let Some(id) = user_arg(&args, "user") else {
               return Outcome::Reply("❌ Error: Invalid user specified".to_owned());
            };
            match who(id).await {
               Some(person) => post(7, &person, "", "", "[]", channel, guild, &done("✅ Join message spoofed!")),
               None => Outcome::Reply("❌ Error: User not found".to_owned()),
            }
         },
         Hook::Pin => {
            let Some(id) = user_arg(&args, "user") else {
               return Outcome::Reply("❌ Error: Invalid user specified".to_owned());
            };
            match who(id).await {
               Some(_) => post(6, &Who::system(), &format!("<@{id}> pinned a message to this channel."), "", "[]", channel, guild, &done("✅ Pin message spoofed!")),
               None => Outcome::Reply("❌ Error: User not found".to_owned()),
            }
         },
         Hook::Call => {
            let id = user_arg(&args, "user").unwrap_or(0);
            let name = match who(id).await {
               Some(_) => format!("<@{id}>"),
               None => "Someone".to_owned(),
            };
            let action = text_arg(&args, "action").unwrap_or_else(|| "start".to_owned());
            let content = if action == "end" {
               format!("{name} ended the call.")
            } else {
               format!("{name} started a call.")
            };
            post(3, &Who::system(), &content, "", "[]", channel, guild, &done("✅ Call message spoofed!"))
         },
         Hook::System => {
            let text = text_arg(&args, "message").unwrap_or_default();
            if let Some(err) = logic::check(&text, "Message", 500) {
               return Outcome::Reply(format!("❌ Error: {err}"));
            }
            let title = text_arg(&args, "title").unwrap_or_else(|| "Discord".to_owned());
            let kind = text_arg(&args, "type").unwrap_or_else(|| "announcement".to_owned());
            post(0, &Who::system(), "", &logic::system_embed(&title, &text, &kind), "[]", channel, guild, &done("✅ System message spoofed!"))
         },
         Hook::Purchase => {
            let Some(id) = user_arg(&args, "user") else {
               return Outcome::Reply("❌ Error: Invalid user specified".to_owned());
            };
            let item = text_arg(&args, "item").unwrap_or_default();
            let price = text_arg(&args, "price").unwrap_or_default();
            if let Some(err) = logic::check(&item, "Item", 100).or_else(|| logic::check(&price, "Price", 20)) {
               return Outcome::Reply(format!("❌ Error: {err}"));
            }
            match who(id).await {
               Some(_) => post(0, &Who::system(), "", &logic::purchase_embed(&item, &price, Some(id)), "[]", channel, guild, &done("✅ Purchase notification spoofed!")),
               None => Outcome::Reply("❌ Error: User not found".to_owned()),
            }
         },
         Hook::Automod => {
            let rule = text_arg(&args, "rule").unwrap_or_default();
            if let Some(err) = logic::check(&rule, "Rule", 100) {
               return Outcome::Reply(format!("❌ Error: {err}"));
            }
            let action = logic::automod_action(&text_arg(&args, "action").unwrap_or_default());
            let user = user_arg(&args, "user");
            post(0, &Who::system(), "", &logic::automod_embed(&rule, &action, user), "[]", channel, guild, &done("✅ AutoMod message spoofed!"))
         },
      }
   }
}
