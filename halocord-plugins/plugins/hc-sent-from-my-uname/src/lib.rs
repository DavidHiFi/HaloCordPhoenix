mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use sunbird::plugin::{
   host::{
      running_on,
      sunbird_version,
   },
   messages::{
      SendHook,
      hook_send,
   },
   types::{
      Place,
      Platform,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "signature",
      title = "Signature",
      description = "What comes after Sent from my. Leave empty to name HaloCord and your system",
      default = ""
   )]
   signature: String,
   #[setting(
      key = "showVersion",
      title = "Show the HaloCord version",
      description = "Put the HaloCord version in the automatic signature",
      default = true
   )]
   version:   bool,
   #[setting(
      key = "channelWhitelist",
      title = "Only in these channels",
      description = "Channel ids, comma separated. Empty signs messages everywhere",
      default = ""
   )]
   channels:  String,
   #[setting(
      key = "escapePrefix",
      title = "Skip word",
      description = "Start a message with this word and a space to send it without a signature",
      default = "nouname"
   )]
   escape:    String,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
}

fn platform_name(platform: Platform) -> &'static str {
   match platform {
      Platform::Android => "Android",
      Platform::Ios => "iOS",
      Platform::Windows => "Windows",
      Platform::Linux => "Linux",
      Platform::Macos => "macOS",
   }
}

fn signature(options: &Options) -> String {
   let custom = options.signature.trim();
   if !custom.is_empty() {
      return custom.to_owned();
   }
   let version = options.version.then(sunbird_version);
   logic::automatic(platform_name(running_on()), version.as_deref())
}

struct SentFromMyUname;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [messages],
   description: "Signs every message you send with Sent from my and your system",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for SentFromMyUname {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(0)));
      Ok(())
   }

   fn send(_tag: u32, text: String, place: Place) -> Verdict {
      let options = Options::load();
      let allowed = logic::listed(&options.channels);
      let signature = signature(&options);
      match logic::sign(&text, place.channel, &allowed, &options.escape, &signature) {
         logic::Plan::Keep => Verdict::Keep,
         logic::Plan::Replace(text) => Verdict::Replace(text),
      }
   }
}
