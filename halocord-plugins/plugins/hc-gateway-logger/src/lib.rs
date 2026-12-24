//! Gateway Logger (TestCord's GatewayLogger): writes every gateway event Discord receives to the
//! plugin log, where the web original wrote to the console. Events holding session details show
//! only their name and size, and very long events are cut.

mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   log::{
      Level,
      write,
   },
};

thread_local! {
   static HOOK: RefCell<Option<Subscription>> = const { RefCell::new(None) };
}

struct GatewayLogger;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [gateway],
   enabled: false,
   description: "logs gateway events to the console",
   version: "0.1.0",
   author: "HaloCord (from TestCord's GatewayLogger by zastix and Death)",
)]
impl Plugin for GatewayLogger {
   async fn init() -> Result<(), String> {
      let hook = subscribe(0, "*", Filter { channel: None, guild: None, author: None })
         .map_err(|err| format!("gateway events: {}", err.name()))?;
      HOOK.set(Some(hook));
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      write(Level::Info, &logic::line(&payload.event(), &payload.json().to_text()));
   }
}
