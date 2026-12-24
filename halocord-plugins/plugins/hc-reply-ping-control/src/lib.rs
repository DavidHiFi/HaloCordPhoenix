mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler;
use logic::Action;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   host::current_user,
   rewrite::intercept,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "alwaysPingOnReply",
      title = "Always ping me on replies",
      description = "Get pinged whenever someone replies to you, even if they turned the ping off",
      default = false
   )]
   always_ping_on_reply: bool,
   #[setting(
      key = "replyPingWhitelist",
      title = "Always ping from",
      description = "User ids, separated by commas, whose replies always ping you",
      default = ""
   )]
   reply_ping_whitelist: String,
   #[setting(
      key = "replyPingBlacklist",
      title = "Never ping from",
      description = "User ids, separated by commas, whose replies never ping you. Wins over everything else",
      default = ""
   )]
   reply_ping_blacklist: String,
}

thread_local! {
   static SUB: RefCell<Option<Subscription>> = const { RefCell::new(None) };
}

fn snowflake(value: Option<sunbird::plugin::json::Value>) -> Option<u64> {
   value.and_then(|value| value.unsigned())
}

struct ReplyPingControl;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite],
   description: "Choose whether replies to your messages ping you, with always and never lists",
   version: "0.1.0",
   author: "HaloCord (from Equicord's ReplyPingControl by ant0n, MrDiamond and keircn)",
   enabled: false,
)]
impl Plugin for ReplyPingControl {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let sub = intercept(0, Event::MessageCreate.name(), all).map_err(|err| err.name().to_owned())?;
      SUB.set(Some(sub));
      Ok(())
   }

   fn rewrite(_tag: u32, payload: &Payload) -> rewrite_handler::Verdict {
      let (Some(me), Some(author)) = (current_user(), payload.author()) else {
         return rewrite_handler::Verdict::Keep;
      };
      let json = payload.json();
      let replied = json.get("referenced_message");
      let replied_author = replied.as_ref().and_then(|message| message.get("author"));
      let replied_to = snowflake(replied_author.as_ref().and_then(|user| user.get("id")));
      let options = Options::load();
      let action = logic::decide(
         me,
         author,
         replied_to,
         options.always_ping_on_reply,
         &options.reply_ping_whitelist,
         &options.reply_ping_blacklist,
      );
      if action == Action::Leave {
         return rewrite_handler::Verdict::Keep;
      }
      let mentions = json.get("mentions").map(|list| list.items()).unwrap_or_default();
      let mut kept: Vec<String> = mentions
         .iter()
         .filter(|user| snowflake(user.get("id")) != Some(me))
         .map(|user| user.to_text())
         .collect();
      let had_me = kept.len() != mentions.len();
      match action {
         Action::Remove if had_me => {},
         Action::Add if !had_me => {
            let Some(user) = replied_author else {
               return rewrite_handler::Verdict::Keep;
            };
            kept.push(user.to_text());
         },
         _ => return rewrite_handler::Verdict::Keep,
      }
      json.set("mentions", &format!("[{}]", kept.join(",")));
      rewrite_handler::Verdict::Keep
   }
}
