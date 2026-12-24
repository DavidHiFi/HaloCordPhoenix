mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::current_user,
   json::Value,
   ui::{
      current_place,
      navigate,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "directMentions",
      title = "Direct mentions",
      description = "Jump when a message mentions you by name",
      default = true
   )]
   direct:    bool,
   #[setting(
      key = "everyoneHere",
      title = "@everyone and @here",
      description = "Also jump when a message uses @everyone or @here",
      default = false
   )]
   everyone:  bool,
   #[setting(
      key = "inDms",
      title = "In DMs",
      description = "Jump for mentions in direct messages too, not only in servers",
      default = true
   )]
   in_dms:    bool,
   #[setting(
      key = "onlyWhenElsewhere",
      title = "Only when you are elsewhere",
      description = "Stay put when the mention is already in the chat you are reading",
      default = true
   )]
   elsewhere: bool,
   #[setting(
      key = "cooldown",
      title = "Wait between jumps",
      description = "Seconds to wait after one jump before another mention can move you",
      default = 0.0
   )]
   cooldown:  f64,
   #[setting(
      key = "toast",
      title = "Say when jumping",
      description = "Show a short note each time a mention takes you to a message",
      default = false
   )]
   toast:     bool,
}

thread_local! {
   static HOOK: RefCell<Option<Subscription>> = const { RefCell::new(None) };
   static LAST_JUMP: Cell<u64> = const { Cell::new(0) };
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn mentions(json: &Value) -> Vec<u64> {
   json.get("mentions")
      .map(|list| list.items().iter().filter_map(|one| snowflake(&one.get("id")?)).collect())
      .unwrap_or_default()
}

struct AutoJumpToMention;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Takes you to a message when someone mentions you",
   version: "0.1.0",
   author: "SirPhantom89",
)]
impl Plugin for AutoJumpToMention {
   async fn init() -> Result<(), String> {
      let hook = subscribe(
         0,
         Event::MessageCreate.name(),
         Filter { channel: None, guild: None, author: None },
      )
      .map_err(|err| format!("message watch: {}", err.name()))?;
      HOOK.set(Some(hook));
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let options = Options::load();
      let me = current_user();
      let json = payload.json();
      let content = json.get("content").and_then(|text| text.text()).unwrap_or_default();
      if content.trim().is_empty() {
         return;
      }
      let author = json.get("author").and_then(|one| snowflake(&one.get("id")?));
      let everyone = options.everyone && (content.contains("@everyone") || content.contains("@here"));
      let direct = options.direct && logic::aimed(&mentions(&json), author, me, false);
      if !direct && !logic::aimed(&[], author, me, everyone) {
         return;
      }
      let Some(channel) = payload.channel().or_else(|| json.get("channel_id").and_then(|value| snowflake(&value))) else {
         return;
      };
      let guild = payload.guild().or_else(|| json.get("guild_id").and_then(|value| snowflake(&value)));
      if guild.is_none() && !options.in_dms {
         return;
      }
      if options.elsewhere && current_place().channel == Some(channel) {
         return;
      }
      let now = sunbird::plugin::host::now();
      let wait = logic::cooldown_ms(options.cooldown);
      if wait > 0 && now.saturating_sub(LAST_JUMP.get()) < wait {
         return;
      }
      LAST_JUMP.set(now);
      let message = payload.id();
      match navigate(guild, channel, message) {
         Ok(()) if options.toast => toast("Auto Jump to Mention: mentioned you, taking you there"),
         Ok(()) => {},
         Err(err) => toast(&format!("Auto Jump to Mention: could not jump ({})", err.name())),
      }
   }
}
