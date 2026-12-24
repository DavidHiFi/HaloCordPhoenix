mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use logic::{
   Action,
   Letters,
   Mail,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Suggestion,
      declare,
   },
   host::{
      defer,
      now,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::{
      Kind,
      Value,
   },
   storage,
   types::Place,
   ui::{
      Choice,
      choose,
      copy,
      notify,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Service {
   #[choice(value = "mail.tm", label = "mail.tm")]
   MailTm,
   #[choice(value = "mail.gw", label = "mail.gw")]
   MailGw,
}

impl Service {
   fn base(self) -> &'static str {
      match self {
         Self::MailTm => "https://api.mail.tm",
         Self::MailGw => "https://api.mail.gw",
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "command",
      title = "Command name",
      description = "The name you type after the slash",
      default = "tempmail"
   )]
   name:    String,
   #[setting(
      key = "defaultProvider",
      title = "Mail service",
      description = "Which free service makes new addresses. Both need no sign-up or key",
      default = Service::MailTm
   )]
   service: Service,
   #[setting(
      key = "autoRefreshSeconds",
      title = "Check every (seconds)",
      description = "How often the inbox is checked for new mail. 0 checks only when you ask",
      default = 15.0
   )]
   every:   f64,
   #[setting(
      key = "notifyNew",
      title = "Tell me about new mail",
      description = "Show a banner when new mail arrives",
      default = true
   )]
   tell:    bool,
   #[setting(
      key = "copyNew",
      title = "Copy new addresses",
      description = "Put a new address on the clipboard as soon as it is made",
      default = true
   )]
   copy:    bool,
   #[setting(
      key = "confirmDelete",
      title = "Ask before forgetting",
      description = "Ask once more before deleting the address and its mail",
      default = true
   )]
   confirm: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Mail,
   Poll,
}

/// The throwaway account, kept in this plugin's own storage.
struct Account {
   base:    String,
   address: String,
   id:      String,
   token:   String,
}

const KEY: &str = "account";

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static SEEN: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
   static POLLING: Cell<bool> = const { Cell::new(false) };
}

fn text(json: &Value, key: &str) -> String {
   json.get(key).and_then(|inner| inner.text()).unwrap_or_default()
}

fn load() -> Option<Account> {
   let json = Value::parse(&storage::get(KEY)?)?;
   let account = Account {
      base:    text(&json, "base"),
      address: text(&json, "address"),
      id:      text(&json, "id"),
      token:   text(&json, "token"),
   };
   (!account.address.is_empty() && !account.token.is_empty()).then_some(account)
}

fn quoted(text: &str) -> String {
   let mut out = String::from("\"");
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         letter if u32::from(letter) < 0x20 => {
            out.push_str(&format!("\\u{:04x}", u32::from(letter)));
         },
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

fn save(account: &Account) {
   let json = format!(
      "{{\"base\":{},\"address\":{},\"id\":{},\"token\":{}}}",
      quoted(&account.base),
      quoted(&account.address),
      quoted(&account.id),
      quoted(&account.token)
   );
   if storage::set(KEY, &json).is_err() {
      toast("Temp Mail: could not save the address");
   }
}

async fn call(
   method: Method,
   url: String,
   token: Option<&str>,
   body: Option<String>,
) -> Result<Value, String> {
   let mut headers = vec![("Accept".to_owned(), "application/json".to_owned())];
   if let Some(token) = token {
      headers.push(("Authorization".to_owned(), format!("Bearer {token}")));
   }
   if body.is_some() {
      headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
   }
   let request = Request { method, url, headers, body: body.map(String::into_bytes) };
   let reply = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&reply.status) {
      return Err(format!("the service answered {}", reply.status));
   }
   let body = String::from_utf8_lossy(&reply.body);
   if body.trim().is_empty() {
      return Value::parse("null").ok_or_else(|| "empty reply".to_owned());
   }
   Value::parse(&body).ok_or_else(|| "the service sent something unreadable".to_owned())
}

/// The list in a hydra reply, which mail.tm names `hydra:member` and newer builds `member`.
fn members(json: &Value) -> Vec<Value> {
   if json.kind() == Kind::Array {
      return json.items();
   }
   json.get("hydra:member")
      .or_else(|| json.get("member"))
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items())
      .unwrap_or_default()
}

async fn make() -> Result<Account, String> {
   let options = Options::load();
   let base = options.service.base().to_owned();
   let domains = call(Method::Get, format!("{base}/domains?page=1"), None, None).await?;
   let domain = members(&domains)
      .iter()
      .filter(|row| row.get("isActive").and_then(|flag| flag.boolean()) != Some(false))
      .map(|row| text(row, "domain"))
      .find(|domain| !domain.is_empty())
      .ok_or("the service has no domains right now")?;
   let mut letters = Letters::new(now());
   let address = format!("{}@{domain}", letters.word(12));
   let password = letters.word(20);
   let login = format!("{{\"address\":{},\"password\":{}}}", quoted(&address), quoted(&password));
   let made = call(Method::Post, format!("{base}/accounts"), None, Some(login.clone())).await?;
   let token = call(Method::Post, format!("{base}/token"), None, Some(login)).await?;
   let account = Account { base, address, id: text(&made, "id"), token: text(&token, "token") };
   if account.token.is_empty() {
      return Err("the service gave no sign-in for the new address".to_owned());
   }
   Ok(account)
}

async fn mails(account: &Account) -> Result<Vec<Mail>, String> {
   let url = format!("{}/messages?page=1", account.base);
   let list = call(Method::Get, url, Some(&account.token), None).await?;
   Ok(members(&list)
      .iter()
      .map(|row| {
         let from = row.get("from").map_or_else(String::new, |from| {
            let name = text(&from, "name");
            let address = text(&from, "address");
            if name.is_empty() { address } else { format!("{name} <{address}>") }
         });
         Mail {
            id: text(row, "id"),
            from,
            subject: text(row, "subject"),
            intro: text(row, "intro"),
            seen: row.get("seen").and_then(|seen| seen.boolean()).unwrap_or(false),
         }
      })
      .collect())
}

async fn read(account: &Account, number: usize) -> Result<String, String> {
   let list = mails(account).await?;
   let Some(mail) = number.checked_sub(1).and_then(|at| list.get(at)) else {
      return Ok(format!("There is no mail number {number}. The inbox has {}.", list.len()));
   };
   let url = format!("{}/messages/{}", account.base, mail.id);
   let full = call(Method::Get, url, Some(&account.token), None).await?;
   Ok(logic::letter(&mail.from, &mail.subject, &text(&full, "text")))
}

async fn forget(account: Account) -> String {
   if Options::load().confirm {
      let ask = format!("Delete {} and all its mail? This can't be undone.", account.address);
      let buttons = vec![
         Choice { label: "Delete it".to_owned(), icon: None, danger: true },
         Choice { label: "Keep it".to_owned(), icon: None, danger: false },
      ];
      if choose(Some("Forget this address?".to_owned()), Some(ask), buttons).await != Some(0) {
         return "Kept the address.".to_owned();
      }
   }
   if !account.id.is_empty() {
      let url = format!("{}/accounts/{}", account.base, account.id);
      // The local copy goes either way; the service drops idle addresses by itself.
      let _ = call(Method::Delete, url, Some(&account.token), None).await;
   }
   storage::delete(KEY);
   SEEN.set(None);
   format!("Forgot `{}`.", account.address)
}

fn start_polling() {
   if Options::load().every >= 1.0 && load().is_some() && !POLLING.replace(true) {
      defer(Hook::Poll.into(), 0);
   }
}

async fn check(tell: bool) {
   let Some(account) = load() else {
      return;
   };
   let Ok(list) = mails(&account).await else {
      return;
   };
   let before = SEEN.with_borrow(Clone::clone);
   if let Some(before) = before
      && tell
   {
      for mail in logic::arrived(&before, &list) {
         let subject = if mail.subject.is_empty() { "(no subject)" } else { &mail.subject };
         notify(&format!("New mail: {subject}"), Some(&format!("From {}", mail.from)), false);
      }
   }
   SEEN.set(Some(list.into_iter().map(|mail| mail.id).collect()));
}

fn place_command(name: &str) {
   COMMAND.set(None);
   let name: String = name
      .trim()
      .trim_start_matches('/')
      .chars()
      .filter(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
      .collect::<String>()
      .to_ascii_lowercase();
   let name = if name.is_empty() { "tempmail".to_owned() } else { name };
   let parameter = Parameter {
      name:        "do".to_owned(),
      description: "new, inbox, read 2, copy or forget. Leave it out to see the inbox".to_owned(),
      kind:        ParameterKind::Text,
      required:    false,
   };
   let about = "A throwaway email address and its inbox, only shown to you";
   match declare(Hook::Mail.into(), &name, about, None, &[parameter]) {
      Ok(command) => {
         // Phones have no suggestion list and run what was typed.
         let _ = command.suggest("do");
         COMMAND.set(Some(command));
      },
      Err(err) => toast(&format!("Temp Mail: /{name} is unavailable ({err:?})")),
   }
}

struct TempMail;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [http],
   description: "Adds /tempmail: a throwaway email address from mail.tm or mail.gw, with its inbox",
   version: "0.1.1",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for TempMail {
   async fn init() -> Result<(), String> {
      place_command(&Options::load().name);
      start_polling();
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Name => place_command(&options.name),
         OptionsKey::Every => start_polling(),
         _ => {},
      }
   }

   async fn command(_tag: Hook, args: String, _place: Place) -> Outcome {
      let account = load();
      let reply = match (logic::action(&args), account) {
         (Action::Help, _) => logic::HELP.to_owned(),
         (Action::New, Some(account)) => format!(
            "You already have `{}`. Use `/tempmail forget` first to make another.",
            account.address
         ),
         (Action::New, None) => match make().await {
            Ok(account) => {
               save(&account);
               SEEN.set(Some(Vec::new()));
               if Options::load().copy {
                  copy(&account.address);
               }
               start_polling();
               format!("Your throwaway address is `{}`. Mail shows up here.", account.address)
            },
            Err(err) => format!("Temp Mail could not make an address: {err}."),
         },
         (_, None) => "No address yet. Make one with `/tempmail new`.".to_owned(),
         (Action::Inbox, Some(account)) => match mails(&account).await {
            Ok(list) => {
               SEEN.set(Some(list.iter().map(|mail| mail.id.clone()).collect()));
               logic::inbox(&account.address, &list)
            },
            Err(err) => format!("Temp Mail could not open the inbox: {err}."),
         },
         (Action::Read(number), Some(account)) => read(&account, number)
            .await
            .unwrap_or_else(|err| format!("Temp Mail could not open that mail: {err}.")),
         (Action::Copy, Some(account)) => {
            copy(&account.address);
            format!("Copied `{}`.", account.address)
         },
         (Action::Forget, Some(account)) => forget(account).await,
      };
      Outcome::Reply(reply)
   }

   async fn suggestions(
      _tag: Hook,
      _parameter: String,
      typed: String,
      _arguments: Vec<Argument>,
      _place: Place,
   ) -> Vec<Suggestion> {
      let typed = typed.trim().to_lowercase();
      [
         ("inbox", "See the inbox"),
         ("new", "Make a new address"),
         ("read 1", "Read the newest mail"),
         ("copy", "Copy the address"),
         ("forget", "Delete the address and its mail"),
      ]
      .into_iter()
      .filter(|(value, _)| value.starts_with(&typed))
      .map(|(value, label)| Suggestion {
         label: format!("{value}: {label}"),
         value: value.to_owned(),
      })
      .collect()
   }

   async fn deferred(_tag: Hook, _id: u64) {
      loop {
         let every = Options::load().every;
         if every < 1.0 || load().is_none() {
            POLLING.set(false);
            return;
         }
         #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
         sleep((every.clamp(5.0, 3600.0) * 1000.0) as u32).await;
         check(Options::load().tell).await;
      }
   }
}
