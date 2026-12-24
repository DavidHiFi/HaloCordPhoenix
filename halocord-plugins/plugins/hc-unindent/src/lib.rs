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
   json::Kind,
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "onSend",
      title = "Unindent messages you send",
      description = "Strip the shared indent from code blocks in messages as they go out",
      default = true
   )]
   on_send: bool,
   #[setting(
      key = "onEdit",
      title = "Unindent edits",
      description = "Do the same when you save an edited message",
      default = true
   )]
   on_edit: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Send,
   Edit,
}

#[derive(Default)]
/// Held so the hooks stay up. Dropping one takes it down.
struct Hooks {
   _send: Option<SendHook>,
   _edit: Option<Interceptor>,
}

thread_local! {
   static HOOKS: RefCell<Hooks> = RefCell::default();
}

/// The text with its code blocks unindented, or `None` when nothing moved.
fn fixed(text: &str) -> Option<String> {
   if !text.contains("```") {
      return None;
   }
   let out = logic::unindent_message(text);
   (out != text).then_some(out)
}

struct Unindent;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [messages, discord_write],
   enabled: false,
   warning: "Changes the code blocks in messages you send or edit before Discord gets them",
   description: "Removes the shared indent from code blocks in messages you send or edit, so \
                 pasted code lines up",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for Unindent {
   async fn init() -> Result<(), String> {
      let edit = Route {
         method:   Some(Method::Patch),
         endpoint: sunbird_sdk::Api::Message.into(),
      };
      HOOKS.set(Hooks {
         _send: Some(hook_send(Hook::Send.into())),
         _edit: Some(intercept_requests(Hook::Edit.into(), &edit)),
      });
      Ok(())
   }

   fn send(_tag: Hook, text: String, _place: Place) -> Verdict {
      if !Options::load().on_send {
         return Verdict::Keep;
      }
      fixed(&text).map_or(Verdict::Keep, Verdict::Replace)
   }

   fn discord_request(_tag: Hook, _request: Request, body: &Body) -> RequestVerdict {
      if !Options::load().on_edit {
         return RequestVerdict::Keep;
      }
      let Some(json) = body.json().filter(|json| json.kind() == Kind::Object) else {
         return RequestVerdict::Keep;
      };
      let Some(content) = json.get("content").and_then(|content| content.text()) else {
         return RequestVerdict::Keep;
      };
      let Some(out) = fixed(&content) else {
         return RequestVerdict::Keep;
      };
      if !json.set("content", &hcs_logic::json::string(&out)) {
         return RequestVerdict::Keep;
      }
      RequestVerdict::Replace(json.to_text())
   }
}
