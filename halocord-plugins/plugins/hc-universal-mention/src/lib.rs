mod logic;

use std::cell::RefCell;

use logic::Person;
use sunbird::plugin::{
   commands::{
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      Suggestion,
      declare_command,
   },
   host::{
      defer,
      sleep,
   },
   stores::{
      Cell,
      sql,
   },
   types::Place,
   ui::{
      insert_composer,
      toast,
   },
};

/// Rows read per search, before ranking picks the best 25.
const READ_LIMIT: u32 = 400;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "globalMention", title = "Everyone Discord has seen", description = "Offer people from every server, not just the one you are in", default = false)]
   global:  bool,
   #[setting(key = "onlyDMUsers", title = "Only people you have DMs with", description = "Offer only people you have a direct message with. Wins over the switch above", default = false)]
   only_dm: bool,
   #[setting(key = "includeBots", title = "Include bots", description = "Offer bot accounts too", default = false)]
   bots:    bool,
   #[setting(key = "addSpace", title = "Space after the mention", description = "Type a space after the mention so you can keep writing", default = true)]
   space:   bool,
   #[setting(key = "commandName", title = "Command name", description = "What you type after the slash. Lowercase letters, digits, - and _", default = "mention")]
   name:    String,
   #[setting(key = "insertDelay", title = "Typing delay (ms)", description = "How long to wait after the command runs before typing the mention, so Discord has cleared the box", default = 150.0)]
   delay:   f64,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Mention,
   Insert,
}

#[derive(Default)]
struct State {
   command: Option<Command>,
   /// The mention waiting to be typed once the command has finished.
   pending: Option<String>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Declares the command under the name in settings, dropping the old one first.
fn declare() -> Result<(), String> {
   let options = Options::load();
   let name = logic::command_name(&options.name).unwrap_or_else(|| "mention".to_owned());
   STATE.with_borrow_mut(|state| state.command = None);
   let shape = CommandShape::Options(vec![CommandOption {
      name: "user".to_owned(),
      description: "Who to mention; start typing a name".to_owned(),
      kind: OptionKind::Text,
      required: true,
      autocomplete: true,
      ..Default::default()
   }]);
   let command = declare_command(
      Hook::Mention.into(),
      &name,
      "Mentions anyone, even people who cannot see this channel",
      None,
      &shape,
   )
   .map_err(|err| format!("/{name}: {err:?}"))?;
   STATE.with_borrow_mut(|state| state.command = Some(command));
   Ok(())
}

fn text(cell: Option<&Cell>) -> Option<String> {
   match cell {
      Some(Cell::Text(text)) => Some(text.clone()),
      _ => None,
   }
}

/// The people the settings allow here whose names hold `typed`, straight from the cache.
async fn search(typed: &str, place: &Place, options: &Options) -> Vec<Person> {
   let json = |table: &str, field: &str| format!("json_extract(CAST({table}.v AS TEXT), '$.{field}')");
   let (username, global, bot) = (json("u", "username"), json("u", "global_name"), json("u", "bot"));
   let bots = if options.bots { "1".to_owned() } else { format!("{bot} IS NOT 1") };
   let names = format!(
      "(?1 = '' OR instr(lower({username}), ?1) OR instr(lower(coalesce({global}, '')), ?1)"
   );
   let typed = typed.trim().trim_start_matches('@').to_lowercase();
   let (query, args) = if options.only_dm {
      let query = format!(
         "SELECT u.k, {username}, {global}, NULL FROM users u WHERE {bots} AND {names}) AND u.k IN \
          (SELECT printf('%020d', r.value) FROM channels c, \
          json_each(json_extract(CAST(c.v AS TEXT), '$.recipient_ids')) r \
          WHERE {} = 1) LIMIT {READ_LIMIT}",
         json("c", "type"),
      );
      (query, vec![typed])
   } else if let Some(guild) = place.guild.filter(|_| !options.global) {
      let nick = json("m", "nick");
      let query = format!(
         "SELECT u.k, {username}, {global}, {nick} FROM members m JOIN users u \
          ON u.k = substr(m.k, 22) WHERE m.k > ?2 || ':' AND m.k < ?2 || ';' AND {bots} \
          AND {names} OR instr(lower(coalesce({nick}, '')), ?1)) LIMIT {READ_LIMIT}"
      );
      (query, vec![typed, logic::key(guild)])
   } else {
      let query = format!(
         "SELECT u.k, {username}, {global}, NULL FROM users u WHERE {bots} AND {names}) \
          LIMIT {READ_LIMIT}"
      );
      (query, vec![typed])
   };
   let Ok(rows) = sql(query, args).await else {
      return Vec::new();
   };
   rows
      .rows
      .iter()
      .filter_map(|row| {
         Some(Person {
            id:       text(row.first())?.parse().ok()?,
            username: text(row.get(1))?,
            global:   text(row.get(2)),
            nick:     text(row.get(3)),
         })
      })
      .collect()
}

struct UniversalMention;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "A /mention command that types anyone's mention, even people who cannot see the channel",
   version: "0.1.0",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for UniversalMention {
   async fn init() -> Result<(), String> {
      declare()
   }

   async fn setting_changed(key: OptionsKey, _settings: Options) {
      if matches!(key, OptionsKey::Name)
         && let Err(err) = declare()
      {
         toast(&format!("Universal Mention: {err}"));
      }
   }

   async fn option_suggestions(
      _tag: Hook,
      _invocation: Invocation,
      _option: String,
      typed: String,
      place: Place,
   ) -> Vec<Suggestion> {
      let options = Options::load();
      let people = search(&typed, &place, &options).await;
      logic::pick(people, &typed)
         .into_iter()
         .map(|person| {
            Suggestion {
               label: person.label(),
               value: person.id.to_string(),
            }
         })
         .collect()
   }

   async fn invoked(_tag: Hook, invocation: Invocation, _place: Place) -> Outcome {
      let value = invocation.arguments.into_iter().find_map(|argument| {
         match argument.value {
            OptionValue::Text(text) => Some(text),
            _ => None,
         }
      });
      let Some(id) = value.as_deref().and_then(logic::user_id) else {
         return Outcome::Reply("Pick someone from the list as you type their name.".to_owned());
      };
      let mention = logic::mention(id, Options::load().space);
      STATE.with_borrow_mut(|state| state.pending = Some(mention));
      defer(Hook::Insert.into(), id);
      Outcome::None
   }

   async fn deferred(_tag: Hook, _id: u64) {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
      let wait = Options::load().delay.clamp(0.0, 5_000.0) as u32;
      sleep(wait).await;
      let Some(mention) = STATE.with_borrow_mut(|state| state.pending.take()) else {
         return;
      };
      if let Err(err) = insert_composer(&mention) {
         toast(&format!("Universal Mention: could not type the mention ({err:?})"));
      }
   }
}
