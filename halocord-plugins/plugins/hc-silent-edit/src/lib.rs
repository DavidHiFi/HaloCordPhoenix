mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::Reply;
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   host::{
      current_user,
      sleep,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Input,
      InputStyle,
      MessageAction,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      add_message_action,
      open_page,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "deleteOriginalMessage",
      title = "Delete the original",
      description = "Delete the old message after the new one is sent. Off leaves both in chat",
      default = true
   )]
   delete_original: bool,
   #[setting(
      key = "deleteDelay",
      title = "Wait before deleting (ms)",
      description = "How long to wait after sending before the original is deleted, 0 to 5000",
      default = 200.0
   )]
   delay:           f64,
   #[setting(
      key = "suppressNotifications",
      title = "Send silently",
      description = "The new message pings no one, even when it mentions people",
      default = true
   )]
   silent:          bool,
   #[setting(
      key = "accentColor",
      title = "Icon color",
      description = "The color of the Silent Edit icon, as #rrggbb",
      default = "#ed4245"
   )]
   accent:          String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Row,
   Root,
   Draft,
   Send,
   Cancel,
}

struct Page {
   _mounted: Mounted,
   channel:  u64,
   id:       u64,
   reply:    Option<Reply>,
   draft:    String,
}

#[derive(Default)]
struct State {
   row:  Option<Action>,
   page: Option<Page>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn ui_error(err: impl std::fmt::Debug) -> String {
   format!("{err:?}")
}

fn add_row(color: &str) -> Result<(), String> {
   STATE.with_borrow_mut(|state| state.row = None);
   let row = MessageAction {
      row:         Choice {
         label:  "Silent Edit".to_owned(),
         icon:   Some(Icon::Svg(logic::pencil_svg(color))),
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let action = add_message_action(Hook::Row.into(), &row).map_err(ui_error)?;
   STATE.with_borrow_mut(|state| state.row = Some(action));
   Ok(())
}

fn button(label: &str, tag: Hook, style: ButtonStyle) -> Result<Node, String> {
   let button =
      Button { label: label.to_owned(), icon: None, style, active: false, disabled: false };
   Node::create(tag.into(), &Component::Button(button)).map_err(ui_error)
}

fn show(channel: u64, id: u64, text: String, reply: Option<Reply>) -> Result<(), String> {
   let column = Stack { gap: Space::Md, align: Align::Stretch, wrap: false };
   let root = Node::create(Hook::Root.into(), &Component::Column(column)).map_err(ui_error)?;
   let hint = Text {
      value: "Sends this as a new message and deletes the old one, so there is no (edited) tag. \
              The new message shows at the bottom of the chat."
         .to_owned(),
      style: TextStyle::Muted,
      color: None,
   };
   let hint = Node::create(Hook::Root.into(), &Component::Text(hint)).map_err(ui_error)?;
   root.insert(&hint, None);
   let input = Input {
      initial:     text.clone(),
      placeholder: "The new text".to_owned(),
      style:       InputStyle::Plain,
      multiline:   true,
   };
   let input = Node::create(Hook::Draft.into(), &Component::Input(input)).map_err(ui_error)?;
   root.insert(&input, None);
   let row = Stack { gap: Space::Sm, align: Align::Center, wrap: true };
   let actions = Node::create(Hook::Root.into(), &Component::Row(row)).map_err(ui_error)?;
   actions.insert(&button("Send", Hook::Send, ButtonStyle::Primary)?, None);
   actions.insert(&button("Cancel", Hook::Cancel, ButtonStyle::Secondary)?, None);
   root.insert(&actions, None);
   let mounted = open_page("Silent Edit", &root).map_err(ui_error)?;
   STATE.with_borrow_mut(|state| {
      state.page = Some(Page { _mounted: mounted, channel, id, reply, draft: text });
   });
   Ok(())
}

async fn call(method: WriteMethod, path: String, body: Option<String>) -> Result<(), String> {
   match send(Write { method, path, body }).await {
      Ok(response) if (200..300).contains(&response.status) => Ok(()),
      Ok(response) => Err(format!("Discord answered {}", response.status)),
      Err(err) => Err(err.name().to_owned()),
   }
}

async fn submit() {
   let Some(page) = STATE.with_borrow_mut(|state| state.page.take()) else {
      return;
   };
   let content = match logic::check(&page.draft) {
      Ok(content) => content.to_owned(),
      Err(err) => {
         toast(&err);
         STATE.with_borrow_mut(|state| state.page = Some(page));
         return;
      },
   };
   let options = Options::load();
   let body = logic::body(&content, page.id, options.silent, page.reply);
   let path = format!("/channels/{}/messages", page.channel);
   if let Err(err) = call(WriteMethod::Post, path.clone(), Some(body)).await {
      toast(&format!("Silent Edit could not send: {err}"));
      return;
   }
   if !options.delete_original {
      return;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   sleep(options.delay.clamp(0.0, 5000.0) as u32).await;
   if let Err(err) = call(WriteMethod::Delete, format!("{path}/{}", page.id), None).await {
      toast(&format!("Sent, but the original could not be deleted: {err}"));
   }
}

struct SilentEdit;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [discord_write],
   description: "Edit your message without the (edited) tag: send it again, delete the old one",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for SilentEdit {
   async fn init() -> Result<(), String> {
      add_row(&Options::load().accent)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Accent) {
         let _ = add_row(&settings.accent);
      }
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      let me = current_user();
      me.is_some() && message.author().and_then(|author| author.id()) == me
   }

   async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
      let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
         return;
      };
      let reply = message.reply_to().map(|reply| Reply { channel, message: reply });
      if let Err(err) = show(channel, id, message.content().unwrap_or_default(), reply) {
         toast(&format!("Silent Edit could not open: {err}"));
      }
   }

   async fn ui_event(tag: Hook, event: Event, _place: Place) {
      match (tag, event) {
         (Hook::Draft, Event::Input(text)) => STATE.with_borrow_mut(|state| {
            if let Some(page) = &mut state.page {
               page.draft = text;
            }
         }),
         (Hook::Draft, Event::Submit(text)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(page) = &mut state.page {
                  page.draft = text;
               }
            });
            submit().await;
         },
         (Hook::Send, Event::Press) => submit().await,
         (Hook::Cancel, Event::Press) | (Hook::Root, Event::Dismissed) => {
            STATE.with_borrow_mut(|state| state.page = None);
         },
         _ => {},
      }
   }
}
