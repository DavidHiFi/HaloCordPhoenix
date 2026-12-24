mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   discord_write_handler::RequestVerdict,
   ui_handler::Event as UiEvent,
};
use sunbird::plugin::{
   commands::{
      Command,
      CommandOption,
      CommandShape,
      DeclareError,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      declare_command,
   },
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Response,
      Route,
      get,
   },
   discord_write::{
      intercept_requests,
      intercept_responses,
   },
   entities::{
      Body,
      Message,
   },
   host::{
      current_user,
      local_offset,
      now,
   },
   http::require_grant,
   json::Value,
   log::{
      Level,
      write,
   },
   rewrite::{
      enqueue,
      mark_local,
      unmark_local,
   },
   storage,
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
      Decorator,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      MessageAction,
      Mounted,
      Node,
      Piece,
      Rendered,
      Space,
      Stack,
      add_message_action,
      current_place,
      decorate,
      mount,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Slot;
use sunbird_sdk::{
   Api,
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "localMark",
      title = "Mark fake messages",
      description = "Show a small line under each fake message saying it is only on your screen",
      default = true
   )]
   local_mark: bool,
   #[setting(
      key = "markText",
      title = "Mark text",
      description = "The line shown under fake messages",
      default = "Local: only on your screen"
   )]
   mark_text:   String,
   #[setting(
      key = "chatButton",
      title = "Chat bar button",
      description = "Show a button beside the message box that adds a fake message",
      default = true
   )]
   chat_button: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Command,
   Mark,
   Remove,
   RemoveAll,
   Requests,
   History,
   Button,
   Field,
   From,
   Send,
   Cancel,
   Dialog,
}

/// The most fake messages kept; the oldest goes past this.
const MOST: usize = 500;
const STORE_KEY: &str = "fakes";

/// One fake message: its id, channel and the JSON a MESSAGE_CREATE carries.
#[derive(Clone)]
struct Fake {
   id:      u64,
   channel: u64,
   guild:   Option<u64>,
   /// The signed-in account that made it; other accounts never see it.
   account: u64,
   json:    String,
   /// Sunbird marked it local this run, so it may show. One whose mark was refused stays saved
   /// but off screen until a start that can guard it.
   shown:   bool,
   /// Hidden: its delete is queued again whenever its channel's history loads (a queued delete
   /// can expire unseen; deleting a row that is gone does nothing).
   unhide:  bool,
}

/// Ids of fakes removed, saved, never given to a new fake: a removed fake's row can stay on
/// screen (its delete is only queued) or in Discord's cache, guarded by its mark.
const RETIRED_KEY: &str = "retired";
const MOST_RETIRED: usize = 4096;
/// History requests remembered until their response, to splice only the asking account's fakes.
const MOST_PENDING: usize = 64;

#[derive(Default)]
struct State {
   fakes:     Vec<Fake>,
   retired:   Vec<u64>,
   /// History requests seen, oldest first: their path and the account that sent them.
   pending:   Vec<(String, Option<u64>)>,
   sequence:  u64,
   command:   Option<Command>,
   rows:      Vec<Action>,
   mark:      Option<Decorator>,
   hooks:     Vec<Interceptor>,
   dialog:    Option<Mounted>,
   text:      String,
   from:      String,
   /// Chat the button was pressed in. Place has no Default, so the two ids are stored apart.
   open_channel: Option<u64>,
   open_guild:   Option<u64>,
   button:    Option<(Node, Mounted)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn log(text: &str) {
   write(Level::Warn, &format!("fake-dms: {text}"));
}

/// Whether `id` (in `channel`, when known) is one of this account's fake messages.
fn is_fake_in(channel: Option<u64>, id: u64) -> bool {
   let me = current_user();
   STATE.with_borrow(|state| {
      state.fakes.iter().any(|fake| {
         fake.id == id && Some(fake.account) == me && channel.is_none_or(|channel| channel == fake.channel)
      })
   })
}

fn is_fake(id: u64) -> bool {
   is_fake_in(None, id)
}

fn load() {
   let retired = storage::get(RETIRED_KEY)
      .and_then(|text| Value::parse(&text))
      .map(|list| list.items().iter().filter_map(Value::unsigned).collect())
      .unwrap_or_default();
   STATE.with_borrow_mut(|state| state.retired = retired);
   let Some(text) = storage::get(STORE_KEY) else {
      return;
   };
   let Some(list) = Value::parse(&text) else {
      log("the saved fake messages weren't JSON; starting empty");
      return;
   };
   let fakes: Vec<Fake> = list
      .items()
      .iter()
      .filter_map(|item| {
         let message = item.get("message")?;
         Some(Fake {
            id:      message.get("id")?.unsigned()?,
            channel: message.get("channel_id")?.unsigned()?,
            guild:   message.get("guild_id").and_then(|guild| guild.unsigned()),
            account: item.get("account")?.unsigned()?,
            json:    message.to_text(),
            shown:   false,
            unhide:  false,
         })
      })
      .collect();
   // Sunbird drops any request Discord would send naming one, busy plugin or not, for as long
   // as Discord runs (also after this plugin is switched off, while the fakes stay on screen).
   // One it won't guard never shows: it is taken off the screen in case Discord's cache kept it.
   let mut fakes = fakes;
   for fake in &mut fakes {
      fake.shown = mark_local(fake.channel, fake.id);
      if !fake.shown {
         log("HaloCord refused to mark a fake message as local; it stays hidden");
         take_off_screen(fake);
         fake.unhide = true;
      }
   }
   STATE.with_borrow_mut(|state| state.fakes = fakes);
}

/// Queues the delete that takes `fake`'s row off the screen; false when Sunbird refused it.
fn take_off_screen(fake: &Fake) -> bool {
   let guild = fake.guild.map_or_else(String::new, |guild| format!(",\"guild_id\":\"{guild}\""));
   let json = format!("{{\"id\":\"{}\",\"channel_id\":\"{}\"{guild}}}", fake.id, fake.channel);
   if let Err(err) = enqueue(Event::MessageDelete.name(), &json) {
      log(&format!("couldn't take a fake message off the screen: {}", err.name()));
      return false;
   }
   true
}

/// Takes hidden fakes in `channel` off the screen again, as its history loads.
fn unhide_in(channel: u64) {
   let due: Vec<Fake> = STATE.with_borrow(|state| {
      state.fakes.iter().filter(|fake| fake.unhide && fake.channel == channel).cloned().collect()
   });
   for fake in due {
      take_off_screen(&fake);
   }
}

fn save_retired() {
   let text = STATE.with_borrow(|state| {
      let ids: Vec<String> = state.retired.iter().map(|id| format!("\"{id}\"")).collect();
      format!("[{}]", ids.join(","))
   });
   if let Err(err) = storage::set(RETIRED_KEY, &text) {
      log(&format!("couldn't save the removed ids: {err:?}"));
   }
}

fn save() {
   let text = STATE.with_borrow(|state| {
      let all: Vec<String> = state
         .fakes
         .iter()
         .map(|fake| format!("{{\"account\":\"{}\",\"message\":{}}}", fake.account, fake.json))
         .collect();
      format!("[{}]", all.join(","))
   });
   if let Err(err) = storage::set(STORE_KEY, &text) {
      log(&format!("couldn't save the fake messages: {err:?}"));
   }
}

fn invalidate(id: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(mark) = &state.mark {
         mark.invalidate(id);
      }
   });
}

/// Takes fake message `id` off the screen and out of the saved list.
fn remove(id: u64) -> bool {
   let Some(fake) = STATE.with_borrow_mut(|state| {
      let at = state.fakes.iter().position(|fake| fake.id == id)?;
      logic::retire(&mut state.retired, id, MOST_RETIRED);
      Some(state.fakes.remove(at))
   }) else {
      return false;
   };
   // The retired id is saved first: a stop between the two saves keeps the fake and its id.
   save_retired();
   save();
   take_off_screen(&fake);
   // The mark stays until Discord quits: the delete above is only queued, and a fake that
   // stays on screen (a failed or expired delete) must stay guarded.
   invalidate(Some(id));
   true
}

fn declare() -> Result<Command, String> {
   let options = vec![
      CommandOption {
         name: "text".to_owned(),
         description: "What the fake message says".to_owned(),
         kind: OptionKind::Text,
         required: true,
         ..Default::default()
      },
      CommandOption {
         name: "from".to_owned(),
         description: "Who it says it is from. Left out: the other person in this DM".to_owned(),
         kind: OptionKind::User,
         required: false,
         ..Default::default()
      },
      CommandOption {
         name: "when".to_owned(),
         description: "When it says it was sent: now, 5m ago, 14:30 or 2026-11-20 14:30".to_owned(),
         kind: OptionKind::Text,
         required: false,
         ..Default::default()
      },
   ];
   let shape = CommandShape::Options(options);
   let add = |name: &str| declare_command(
      Hook::Command.into(),
      name,
      "Add a message only you can see, as if someone sent it here. Nothing is sent",
      None,
      &shape,
   );
   match add("fakedm") {
      Err(DeclareError::Taken) => add("halodm").map_err(|err| format!("/halodm: {err:?}")),
      result => result.map_err(|err| format!("/fakedm: {err:?}")),
   }
}

/// The user object Discord gives for `id`, as JSON.
async fn author(id: u64) -> String {
   match get(format!("/users/{id}")).await {
      Ok(response) if response.status == 200 => match Value::parse(&response.body) {
         Some(user) if user.get("id").is_some() => {
            // Only what a message's author carries.
            let wanted = ["id", "username", "global_name", "discriminator", "avatar", "public_flags", "avatar_decoration_data", "clan", "primary_guild"];
            let parts: Vec<String> = wanted
               .iter()
               .filter_map(|key| user.get(key).map(|value| format!("{}:{}", logic::quoted(key), value.to_text())))
               .collect();
            format!("{{{}}}", parts.join(","))
         },
         _ => logic::unknown_author(id),
      },
      Ok(response) => {
         log(&format!("Discord answered {} describing the author", response.status));
         logic::unknown_author(id)
      },
      Err(err) => {
         log(&format!("couldn't describe the author: {}", err.name()));
         logic::unknown_author(id)
      },
   }
}

/// The other person of the DM `channel`, when it is one.
async fn dm_partner(channel: u64) -> Option<u64> {
   let response = get(format!("/channels/{channel}")).await.ok()?;
   if response.status != 200 {
      return None;
   }
   let json = Value::parse(&response.body)?;
   let me = current_user();
   json.get("recipients")?
      .items()
      .iter()
      .filter_map(|user| user.get("id").and_then(|id| id.unsigned()))
      .find(|id| Some(*id) != me)
}

async fn add(invocation: Invocation, place: Place) -> Result<String, String> {
   let channel = place.channel.ok_or("open the chat to add it to first")?;
   let account = current_user().ok_or("Discord hasn't said who you are yet")?;
   if STATE.with_borrow(|state| state.fakes.len()) >= MOST {
      return Err(format!("you have {MOST} fake messages; remove some first"));
   }
   let mut text = String::new();
   let mut from = None;
   let mut when = String::new();
   for argument in invocation.arguments {
      match (argument.name.as_str(), argument.value) {
         ("text", OptionValue::Text(value)) => text = value,
         ("from", OptionValue::User(value)) => from = Some(value),
         ("when", OptionValue::Text(value)) => when = value,
         _ => {},
      }
   }
   if text.trim().is_empty() {
      return Err("the message needs some text".to_owned());
   }
   let from = match from {
      Some(id) => id,
      None => match dm_partner(channel).await {
         Some(id) => id,
         None => return Err("say who it is from (the from option) outside a DM".to_owned()),
      },
   };
   let at_now = now();
   let offset = local_offset(at_now).unwrap_or(0);
   let at = logic::parse_when(&when, at_now, offset)
      .ok_or("I couldn't read that time; try now, 5m ago, 14:30 or 2026-11-20 14:30")?;
   // A new id: none of the kept or removed fakes may have it, after a restart too.
   let id = STATE.with_borrow_mut(|state| loop {
      state.sequence += 1;
      let id = logic::fake_id(at, state.sequence);
      if !state.fakes.iter().any(|fake| fake.id == id) && !state.retired.contains(&id) {
         break id;
      }
   });
   let json = logic::message_json(id, channel, place.guild, &author(from).await, &text);
   // Again after the last wait: another /fakedm may have added one meanwhile.
   if STATE.with_borrow(|state| state.fakes.len()) >= MOST {
      return Err(format!("you have {MOST} fake messages; remove some first"));
   }
   // Marked before it shows, so no request naming it can ever leave.
   if !mark_local(channel, id) {
      return Err("HaloCord refused to mark it as local (too many marks)".to_owned());
   }
   if let Err(err) = enqueue(Event::MessageCreate.name(), &json) {
      unmark_local(id);
      return Err(format!("HaloCord refused it ({})", err.name()));
   }
   STATE.with_borrow_mut(|state| {
      state.fakes.push(Fake {
         id,
         channel,
         guild: place.guild,
         account,
         json,
         shown: true,
         unhide: false,
      });
   });
   save();
   invalidate(Some(id));
   Ok("Added a fake message, on your screen only.".to_owned())
}

fn row(label: &str, danger: bool) -> MessageAction {
   MessageAction {
      row:         Choice {
         label: label.to_owned(),
         icon: None,
         danger,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   }
}

fn hooks() -> Vec<Interceptor> {
   let any = |endpoint: Endpoint| Route {
      method: None,
      endpoint,
   };
   vec![
      // Every request about one message: reactions, edits, deletes, acks, pins, threads.
      intercept_requests(Hook::Requests.into(), &any(Endpoint::Path(Pattern {
         prefix: "/channels/".to_owned(),
         suffix: None,
      }))),
      intercept_requests(Hook::Requests.into(), &any(Api::Message.into())),
      intercept_requests(Hook::Requests.into(), &any(Api::Reaction.into())),
      // Replies to a fake.
      intercept_requests(Hook::Requests.into(), &Route {
         method:   Some(Method::Post),
         endpoint: Api::Messages.into(),
      }),
      intercept_responses(Hook::History.into(), &Route {
         method:   Some(Method::Get),
         endpoint: Api::Messages.into(),
      }),
   ]
}

/// What a request about a fake message gets: nothing reaches Discord.
fn screen(request: &Request, body: &Body) -> RequestVerdict {
   if matches!(request.method, Method::Get) {
      // Who asks for a page of history, so its answer gets only that account's fakes.
      if logic::is_history(&request.path) {
         let me = current_user();
         STATE.with_borrow_mut(|state| logic::remember(&mut state.pending, request.path.clone(), me, MOST_PENDING));
      }
      return RequestVerdict::Keep;
   }
   let channel = request.channel.or_else(|| logic::path_channel(&request.path));
   let named = logic::path_message(&request.path).or(request.message);
   if let Some(id) = named
      && is_fake_in(channel, id)
   {
      // Deleting your own fake takes it away, as a delete would.
      if matches!(request.method, Method::Delete) && logic::is_message_route(&request.path) {
         remove(id);
      }
      return RequestVerdict::Drop;
   }
   let replies_to_fake = match body.json() {
      // A forward names the source channel in the reference; a reply may leave it out.
      Some(json) => json.get("message_reference").is_some_and(|reference| {
         let from = reference.get("channel_id").and_then(|id| id.unsigned()).or(channel);
         reference.get("message_id").and_then(|id| id.unsigned()).is_some_and(|id| is_fake_in(from, id))
      }),
      // A multipart send carries its JSON in a text part: look for a reference to a fake.
      None => body.text().is_some_and(|text| {
         let me = current_user();
         STATE.with_borrow(|state| {
            state.fakes.iter().any(|fake| {
               Some(fake.account) == me && logic::references(&text, fake.id)
            })
         })
      }),
   };
   if replies_to_fake {
      toast("That's a fake message; replies to it can't be sent");
      return RequestVerdict::Drop;
   }
   RequestVerdict::Keep
}

/// Discord's page of `channel`'s history with its fake messages put in.
fn splice(request: &Request, status: u16, body: &Body) -> Option<Response> {
   if status != 200 {
      return None;
   }
   let channel = request.channel.or_else(|| logic::path_channel(&request.path))?;
   unhide_in(channel);
   // The account that sent this request, which must still be the one in front: after a switch,
   // a page another account asked for gets no fakes.
   let asked = STATE.with_borrow_mut(|state| logic::take_pending(&mut state.pending, &request.path))?;
   let me = current_user();
   if asked.is_none() || asked != me {
      return None;
   }
   let fakes: Vec<Fake> = STATE.with_borrow(|state| {
      state
         .fakes
         .iter()
         .filter(|fake| fake.shown && fake.channel == channel && Some(fake.account) == me)
         .cloned()
         .collect()
   });
   if fakes.is_empty() {
      return None;
   }
   let page = body.json()?;
   let real: Vec<(u64, String)> = page
      .items()
      .iter()
      .filter_map(|item| Some((item.get("id")?.unsigned()?, item.to_text())))
      .collect();
   let ids: Vec<u64> = real.iter().map(|(id, _)| *id).collect();
   let window = logic::window(&request.query, &ids);
   let wanted: Vec<(u64, String)> =
      fakes.into_iter().filter(|fake| window.holds(fake.id)).map(|fake| (fake.id, fake.json)).collect();
   if wanted.is_empty() {
      return None;
   }
   Some(Response {
      status,
      body: logic::merge(real, wanted),
   })
}

const ENVELOPE: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">"#,
   r#"<path fill="currentColor" d="M20 4H4a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2Zm0 4.2-8 5.3-8-5.3V6l8 5.3L20 6v2.2Z"/>"#,
   "</svg>",
);

fn composer_button() -> Component {
   Component::Button(Button {
      label:    "Fake message".to_owned(),
      icon:     Some(Icon::Svg(ENVELOPE.to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   })
}

fn sync_button(on: bool) {
   STATE.with_borrow_mut(|state| {
      if !on {
         state.button = None;
         return;
      }
      if state.button.is_some() {
         return;
      }
      match Node::create(Hook::Button.into(), &composer_button()).and_then(|node| {
         let mounted = mount(Slot::ComposerActions.name(), &node)?;
         Ok((node, mounted))
      }) {
         Ok(pair) => state.button = Some(pair),
         Err(err) => log(&format!("no chat bar button: {}", err.name())),
      }
   });
}

fn close_dialog() {
   STATE.with_borrow_mut(|state| {
      state.dialog = None;
      state.text.clear();
      state.from.clear();
   });
}

fn open_form(place: Place) {
   let place = if place.channel.is_some() { place } else { current_place() };
   STATE.with_borrow_mut(|state| {
      if state.dialog.is_some() {
         return;
      }
      state.open_channel = place.channel;
      state.open_guild = place.guild;
      state.text.clear();
      state.from.clear();
   });
   let root = Node::create(
      Hook::Dialog.into(),
      &Component::Column(Stack {
         gap:   Space::Sm,
         align: Align::Stretch,
         wrap:  false,
      }),
   );
   let footer = Node::create(
      Hook::Dialog.into(),
      &Component::Row(Stack {
         gap:   Space::Sm,
         align: Align::End,
         wrap:  false,
      }),
   );
   let built = root.and_then(|root| {
      let message = Node::create(
         Hook::Field.into(),
         &Component::Input(Input {
            initial:     String::new(),
            placeholder: "Message only you will see".to_owned(),
            style:       InputStyle::Plain,
            multiline:   true,
         }),
      )?;
      let from = Node::create(
         Hook::From.into(),
         &Component::Input(Input {
            initial:     String::new(),
            placeholder: "Who it is from (a user id). Empty in a DM uses the other person".to_owned(),
            style:       InputStyle::Plain,
            multiline:   false,
         }),
      )?;
      root.insert(&message, None);
      root.insert(&from, None);
      let footer = footer?;
      let cancel = Node::create(
         Hook::Cancel.into(),
         &Component::Button(Button {
            label:    "Cancel".to_owned(),
            icon:     None,
            style:    ButtonStyle::Secondary,
            active:   false,
            disabled: false,
         }),
      )?;
      let send = Node::create(
         Hook::Send.into(),
         &Component::Button(Button {
            label:    "Add".to_owned(),
            icon:     None,
            style:    ButtonStyle::Primary,
            active:   false,
            disabled: false,
         }),
      )?;
      footer.insert(&cancel, None);
      footer.insert(&send, None);
      let mounted = open_dialog(
         &Dialog {
            title:    "Fake message".to_owned(),
            subtitle: Some("Only on your screen. Nothing is sent.".to_owned()),
            size:     DialogSize::Small,
         },
         &root,
         Some(&footer),
      )?;
      Ok(mounted)
   });
   match built {
      Ok(mounted) => STATE.with_borrow_mut(|state| state.dialog = Some(mounted)),
      Err(err) => toast(&format!("Couldn't open the fake message box ({})", err.name())),
   }
}

async fn submit() {
   let (text, from, channel, guild) =
      STATE.with_borrow(|state| (state.text.clone(), state.from.clone(), state.open_channel, state.open_guild));
   let place = Place { channel, guild };
   if place.channel.is_none() {
      toast("Open a chat first");
      return;
   }
   let mut arguments = vec![sunbird::plugin::commands::OptionArgument {
      name:  "text".to_owned(),
      value: OptionValue::Text(text),
   }];
   if let Ok(id) = from.trim().parse::<u64>() {
      arguments.push(sunbird::plugin::commands::OptionArgument {
         name:  "from".to_owned(),
         value: OptionValue::User(id),
      });
   } else if !from.trim().is_empty() {
      toast("The sender has to be a user id, or left empty in a DM");
      return;
   }
   match add(Invocation { path: Vec::new(), arguments }, place).await {
      Ok(done) => {
         close_dialog();
         toast(&done);
      },
      Err(err) => toast(&err),
   }
}

fn start(options: &Options) -> Result<(), String> {
   let rows = vec![
      add_message_action(Hook::Remove.into(), &row("Remove fake message", true))
         .map_err(|err| format!("remove row: {}", err.name()))?,
      add_message_action(Hook::RemoveAll.into(), &row("Remove all fake messages here", true))
         .map_err(|err| format!("remove all row: {}", err.name()))?,
   ];
   let mark = if options.local_mark {
      Some(
         decorate(Hook::Mark.into(), Decoration::MessageContent.name(), 0)
            .map_err(|err| format!("mark: {}", err.name()))?,
      )
   } else {
      None
   };
   STATE.with_borrow_mut(|state| {
      state.rows = rows;
      state.mark = mark;
   });
   Ok(())
}

struct FakeDms;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [rewrite, discord_write, http],
   enabled: false,
   description: "A chat bar button and /fakedm add a message only you can see, as if someone sent it. Nothing is ever sent",
   version: "0.1.6",
   author: "Halo",
)]
impl Plugin for FakeDms {
   async fn init() -> Result<(), String> {
      // Lets a fake message carry links to any site.
      require_grant();
      load();
      let command = declare()?;
      STATE.with_borrow_mut(|state| {
         state.command = Some(command);
         state.hooks = hooks();
      });
      let options = Options::load();
      start(&options)?;
      sync_button(options.chat_button);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if let Err(err) = start(&settings) {
         log(&err);
      }
      if matches!(key, OptionsKey::ChatButton) {
         sync_button(settings.chat_button);
      }
      invalidate(None);
   }

   async fn ui_event(tag: Hook, event: UiEvent, place: Place) {
      match (tag, event) {
         (Hook::Button, UiEvent::Press) => open_form(place),
         (Hook::Field, UiEvent::Input(text) | UiEvent::Submit(text)) => {
            STATE.with_borrow_mut(|state| state.text = text);
         },
         (Hook::From, UiEvent::Input(text) | UiEvent::Submit(text)) => {
            STATE.with_borrow_mut(|state| state.from = text);
         },
         (Hook::Send, UiEvent::Press) => submit().await,
         (Hook::Cancel, UiEvent::Press) | (Hook::Dialog, UiEvent::Dismissed) => close_dialog(),
         _ => {},
      }
   }

   async fn invoked(_tag: Hook, invocation: Invocation, place: Place) -> Outcome {
      match add(invocation, place).await {
         Ok(_) => Outcome::None,
         Err(reason) => Outcome::Reply(format!("No fake message added: {reason}")),
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      if !is_fake(id) {
         return None;
      }
      Some(Rendered {
         pieces: vec![Piece {
            text:  Options::load().mark_text,
            color: Some(0xFF94_9BA4),
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      message.id().is_some_and(|id| is_fake_in(message.channel(), id))
   }

   async fn message_action(tag: Hook, _child: Option<u32>, message: &Message) {
      let Some(id) = message.id() else {
         return;
      };
      match tag {
         Hook::Remove => {
            remove(id);
         },
         Hook::RemoveAll => {
            let chosen = message.channel();
            let owner = STATE.with_borrow(|state| {
               state
                  .fakes
                  .iter()
                  .find(|fake| fake.id == id && chosen.is_none_or(|chosen| chosen == fake.channel))
                  .map(|fake| (fake.channel, fake.account))
            });
            let ids: Vec<u64> = STATE.with_borrow(|state| {
               state
                  .fakes
                  .iter()
                  .filter(|fake| Some((fake.channel, fake.account)) == owner)
                  .map(|fake| fake.id)
                  .collect()
            });
            for id in &ids {
               remove(*id);
            }
            toast(&format!("Removed {} fake message{}", ids.len(), if ids.len() == 1 { "" } else { "s" }));
         },
         _ => {},
      }
   }

   fn discord_request(_tag: Hook, request: Request, body: &Body) -> RequestVerdict {
      screen(&request, body)
   }

   async fn discord_rewrite_response(_tag: Hook, request: Request, status: u16, body: &Body) -> Option<Response> {
      splice(&request, status, body)
   }
}
