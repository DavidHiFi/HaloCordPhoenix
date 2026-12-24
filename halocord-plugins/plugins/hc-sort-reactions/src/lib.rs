mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler::Verdict;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   rewrite::intercept,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "ascending",
      title = "Smallest first",
      description = "Sort reactions from least used to most used instead of most used first",
      default = false
   )]
   ascending: bool,
}

thread_local! {
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

fn sort(json: &Value, ascending: bool) {
   let Some(reactions) = json.get("reactions") else {
      return;
   };
   let items = reactions.items();
   if items.len() < 2 {
      return;
   }
   let counts: Vec<u64> = items
      .iter()
      .map(|one| logic::count(one.get("count").and_then(|value| value.number()), one.get("count").and_then(|value| value.integer())))
      .collect();
   let order = logic::ordered(&counts, ascending);
   if order.iter().enumerate().all(|(at, &index)| at == index) {
      return;
   }
   let texts: Vec<String> = order.iter().map(|&index| items[index].to_text()).collect();
   json.set("reactions", &format!("[{}]", texts.join(",")));
}

struct SortReactions;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [rewrite],
   description: "Shows the most-used reaction first on every message",
   version: "0.1.0",
   author: "HAHALOSAH",
)]
impl Plugin for SortReactions {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::new();
      for event in [Event::MessageCreate.name(), Event::MessageUpdate.name()] {
         match intercept(
            0,
            event,
            Filter { channel: None, guild: None, author: None },
         ) {
            Ok(hook) => hooks.push(hook),
            Err(err) => write(Level::Info, &format!("hc-sort-reactions: could not watch a message ({})", err.name())),
         }
      }
      if hooks.is_empty() {
         return Err("no message events can be watched in this build".to_owned());
      }
      HOOKS.set(hooks);
      Ok(())
   }

   fn rewrite(_tag: u32, payload: &Payload) -> Verdict {
      sort(&payload.json(), Options::load().ascending);
      Verdict::Keep
   }
}
