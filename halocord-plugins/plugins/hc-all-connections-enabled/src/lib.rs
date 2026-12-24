//! All Connections Enabled: shows every connection on a profile as usable.
//!
//! Discord sends profiles with some connections switched off, and its profile
//! page then cannot link to them. This turns every connection on as the
//! profile arrives and marks the ones Discord had off, as the TestCord plugin
//! marked them in the page it patched.

mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Response,
      Route,
   },
   discord_write::intercept_responses,
   entities::Body,
   json::Value,
   log::{
      Level,
      write,
   },
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "suffix",
      title = "Mark for switched-off connections",
      description = "Added after the name of each connection Discord had switched off",
      default = " (Disabled)"
   )]
   suffix: String,
   #[setting(
      key = "sayWhenDone",
      title = "Say when one is switched on",
      description = "A short note naming each connection this switches on",
      default = false
   )]
   say:    bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Profile,
}

thread_local! {
   static INTERCEPTOR: RefCell<Option<Interceptor>> = const { RefCell::new(None) };
}

struct AllConnectionsEnabled;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [discord_write],
   description: "Turns every profile connection on, marking the ones Discord had off",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for AllConnectionsEnabled {
   async fn init() -> Result<(), String> {
      INTERCEPTOR.set(Some(intercept_responses(Hook::Profile.into(), &Route {
         method:   Some(Method::Get),
         endpoint: sunbird_sdk::Api::Profile.into(),
      })));
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {}

   async fn discord_rewrite_response(
      _tag: Hook,
      _request: Request,
      status: u16,
      body: &Body,
   ) -> Option<Response> {
      if !(200..300).contains(&status) {
         return None;
      }
      let options = Options::load();
      let profile = Value::parse(&body.text()?)?;
      let connections = profile.get("connected_accounts")?;
      let mut changed: Vec<String> = Vec::new();
      let mut texts: Vec<String> = Vec::new();
      for connection in connections.items() {
         let enabled = connection.get("enabled").and_then(|value| value.boolean());
         let name = connection
            .get("name")
            .and_then(|value| value.text())
            .unwrap_or_default();
         if let Some(marked) = logic::marked_name(enabled, &name, &options.suffix) {
            connection.set("enabled", "true");
            connection.set("name", &logic::json_string(&marked));
            changed.push(name);
         }
         texts.push(connection.to_text());
      }
      if changed.is_empty() {
         return None;
      }
      for name in &changed {
         write(Level::Info, &format!("All Connections Enabled: enabled connection {name}"));
         if options.say {
            toast(&format!("All Connections Enabled: switched on {name}"));
         }
      }
      profile
         .set("connected_accounts", &format!("[{}]", texts.join(",")))
         .then(|| Response {
            status,
            body: profile.to_text(),
         })
   }
}
