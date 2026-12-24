mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   discord_write_handler::RequestVerdict,
   messages_handler::Verdict,
};
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
   },
   discord_write::intercept_requests,
   entities::Body,
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "sanitizeOutgoing",
      title = "Clean messages you send",
      description = "Take hidden characters out of new messages",
      default = true
   )]
   outgoing:   bool,
   #[setting(
      key = "sanitizeEdits",
      title = "Clean edits",
      description = "Take hidden characters out of messages you edit",
      default = true
   )]
   edits:      bool,
   #[setting(
      key = "keepEmojiJoiners",
      title = "Keep emoji joiners",
      description = "Leave the joiner that holds emoji such as a family together",
      default = true
   )]
   keep_emoji: bool,
   #[setting(
      key = "fillers",
      title = "Blank fillers too",
      description = "Also take out blank filler letters used for empty names",
      default = false
   )]
   fillers:    bool,
   #[setting(
      key = "showToastOnDetection",
      title = "Say when it cleans",
      description = "Show a short note when a message had hidden characters",
      default = true
   )]
   toast:      bool,
   #[setting(
      key = "verboseLogs",
      title = "Verbose logs",
      description = "Show detailed logs in console",
      default = false
   )]
   verbose:    bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Send,
   Edit,
}

thread_local! {
   static SEND: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static EDIT: RefCell<Option<Interceptor>> = const { RefCell::new(None) };
}

fn rules(options: &Options) -> logic::Rules {
   logic::Rules {
      keep_emoji: options.keep_emoji,
      fillers:    options.fillers,
   }
}

fn cleaned(options: &Options, what: &str) {
   if options.verbose {
      write(Level::Info, &format!("[ZeroWidthSanitizer] Removed invisible characters from {what}"));
   }
   if options.toast {
      toast("Took hidden characters out of your message");
   }
}

struct ZeroWidthSanitizer;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [messages, discord_write],
   description: "Takes zero-width spaces, direction marks and other hidden characters out of messages you send or edit",
   version: "0.1.1",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ZeroWidthSanitizer {
   async fn init() -> Result<(), String> {
      SEND.set(Some(hook_send(Hook::Send.into())));
      EDIT.set(Some(intercept_requests(Hook::Edit.into(), &Route {
         method:   Some(Method::Patch),
         endpoint: sunbird_sdk::Api::Message.into(),
      })));
      Ok(())
   }

   fn send(_tag: Hook, text: String, _place: Place) -> Verdict {
      let options = Options::load();
      if !options.outgoing {
         return Verdict::Keep;
      }
      match logic::clean(&text, rules(&options)) {
         Some(clean) => {
            cleaned(&options, "outgoing message");
            Verdict::Replace(clean)
         },
         None => Verdict::Keep,
      }
   }

   fn discord_request(_tag: Hook, _request: Request, body: &Body) -> RequestVerdict {
      let options = Options::load();
      if !options.edits {
         return RequestVerdict::Keep;
      }
      let Some(json) = body.json() else {
         return RequestVerdict::Keep;
      };
      let Some(content) = json.get("content").and_then(|content| content.text()) else {
         return RequestVerdict::Keep;
      };
      let Some(clean) = logic::clean(&content, rules(&options)) else {
         return RequestVerdict::Keep;
      };
      if !json.set("content", &logic::quote(&clean)) {
         return RequestVerdict::Keep;
      }
      cleaned(&options, "edited message");
      RequestVerdict::Replace(json.to_text())
   }
}
