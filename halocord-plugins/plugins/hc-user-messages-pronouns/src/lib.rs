mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
      VecDeque,
   },
};

use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Request,
      Route,
      get,
      observe,
   },
   entities::Body,
   host::{
      current_user,
      defer,
      sleep,
   },
   ui::{
      Decorator,
      Piece,
      Rendered,
      current_place,
      decorate,
   },
};
use sunbird_sdk::{
   Api,
   Decoration,
};

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Format {
   #[choice(value = "LOWERCASE", label = "Lowercase")]
   Lowercase,
   #[choice(value = "CAPITALIZED", label = "As written")]
   Capitalized,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "pronounsFormat",
      title = "Format",
      description = "How pronouns appear in chat",
      default = Format::Lowercase
   )]
   pronouns_format: Format,
   #[setting(
      key = "showSelf",
      title = "Show mine",
      description = "Show your own pronouns on your messages",
      default = true
   )]
   show_self:       bool,
   #[setting(
      key = "serverPronouns",
      title = "Use server pronouns",
      description = "Prefer the pronouns someone set for this server over their account's",
      default = true
   )]
   server_pronouns: bool,
   #[setting(
      key = "fetchMissing",
      title = "Look up missing pronouns",
      description = "Load the profile of authors you have not opened yet. Off shows only profiles Discord already loaded",
      default = false
   )]
   fetch_missing:   bool,
   #[setting(
      key = "separator",
      title = "Separator",
      description = "Drawn before the pronouns. Leave empty for none",
      default = "•"
   )]
   separator:       String,
   #[setting(
      key = "color",
      title = "Colour",
      description = "A hex colour like #949ba4. Leave empty for the usual text colour",
      default = ""
   )]
   color:           String,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Name,
   Profile,
}

#[derive(sunbird_sdk::FromJson)]
struct ProfileUser {
   id:     Option<u64>,
   bot:    Option<bool>,
   system: Option<bool>,
}

#[derive(sunbird_sdk::FromJson)]
struct Pronouns {
   pronouns: Option<String>,
   guild_id: Option<u64>,
}

#[derive(sunbird_sdk::FromJson)]
struct Profile {
   user:                 Option<ProfileUser>,
   user_profile:         Option<Pronouns>,
   guild_member_profile: Option<Pronouns>,
}

#[derive(Default)]
struct Known {
   global: Option<String>,
   guilds: HashMap<u64, String>,
   /// Bots and Discord's system account get no pronouns, as in the original.
   hidden: bool,
}

/// Keeps memory flat in long sessions.
const MAX_KNOWN: usize = 4000;
/// Profiles waiting to be looked up, at most this many.
const MAX_QUEUE: usize = 40;
/// Gap between lookups, to stay well under Discord's profile limit.
const LOOKUP_GAP_MS: u32 = 1500;

#[derive(Default)]
struct State {
   known:    HashMap<u64, Known>,
   asked:    HashSet<u64>,
   queue:    VecDeque<(u64, Option<u64>)>,
   fetching: bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static NAME: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static WATCH: RefCell<Option<Interceptor>> = const { RefCell::new(None) };
}

fn redraw(id: Option<u64>) {
   NAME.with_borrow(|name| {
      if let Some(name) = name {
         name.invalidate(id);
      }
   });
}

/// Stores what a profile response says, and returns whose it was.
fn learn(text: &str, asked_for: Option<u64>, guild: Option<u64>) -> Option<u64> {
   let profile = Profile::parse(text)?;
   let user = profile.user.as_ref();
   let id = asked_for.or_else(|| user?.id)?;
   let hidden = user.is_some_and(|user| user.bot == Some(true) || user.system == Some(true));
   STATE.with_borrow_mut(|state| {
      if state.known.len() >= MAX_KNOWN && !state.known.contains_key(&id) {
         state.known.clear();
         state.asked.clear();
      }
      let known = state.known.entry(id).or_default();
      known.hidden = hidden;
      if let Some(global) = profile.user_profile.and_then(|profile| profile.pronouns) {
         known.global = Some(global);
      }
      if let Some(member) = profile.guild_member_profile
         && let Some(guild) = member.guild_id.or(guild)
      {
         match member.pronouns {
            Some(text) if !text.trim().is_empty() => {
               known.guilds.insert(guild, text);
            },
            _ => {
               known.guilds.remove(&guild);
            },
         }
      }
   });
   Some(id)
}

fn guild_of(request: &Request) -> Option<u64> {
   request.guild.or_else(|| {
      request.query.iter().find(|(key, _)| key == "guild_id").and_then(|(_, value)| value.parse().ok())
   })
}

async fn fetch_queued() {
   if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.fetching, true)) {
      return;
   }
   while let Some((user, guild)) = STATE.with_borrow_mut(|state| state.queue.pop_front()) {
      if !Options::load().fetch_missing {
         STATE.with_borrow_mut(|state| state.queue.clear());
         break;
      }
      let mut path = format!("/users/{user}/profile?with_mutual_guilds=false");
      if let Some(guild) = guild {
         path.push_str(&format!("&guild_id={guild}"));
      }
      match get(path).await {
         Ok(response) if response.status == 200 => {
            if learn(&response.body, Some(user), guild).is_some() {
               redraw(Some(user));
            }
         },
         Ok(response) if response.status == 429 => {
            // Discord wants a break: try this one again after a longer pause.
            STATE.with_borrow_mut(|state| state.queue.push_front((user, guild)));
            sleep(LOOKUP_GAP_MS * 10).await;
            continue;
         },
         _ => {},
      }
      sleep(LOOKUP_GAP_MS).await;
   }
   STATE.with_borrow_mut(|state| state.fetching = false);
}

struct UserMessagesPronouns;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [discord_read],
   description: "Shows pronouns beside names in chat",
   version: "0.1.0",
   author: "HaloCord (from Vencord's UserMessagesPronouns by Tyman, TheKodeToad, Ven and Elvyra)",
   enabled: false,
)]
impl Plugin for UserMessagesPronouns {
   async fn init() -> Result<(), String> {
      let route = Route {
         method:   Some(Method::Get),
         endpoint: Endpoint::Named(Api::Profile.name().to_owned()),
      };
      WATCH.set(Some(observe(Hook::Profile.into(), &route)));
      let name = decorate(Hook::Name.into(), Decoration::AuthorName.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      NAME.set(Some(name));
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      redraw(None);
   }

   async fn discord_response(_tag: Hook, request: Request, status: u16, body: &Body) {
      if status != 200 {
         return;
      }
      let Some(text) = body.text() else {
         return;
      };
      if let Some(id) = learn(&text, request.user, guild_of(&request)) {
         redraw(Some(id));
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let options = Options::load();
      if !options.show_self && current_user() == Some(id) {
         return None;
      }
      let guild = current_place().guild;
      let found = STATE.with_borrow_mut(|state| {
         if let Some(known) = state.known.get(&id) {
            if known.hidden {
               return None;
            }
            let server = guild
               .filter(|_| options.server_pronouns)
               .and_then(|guild| known.guilds.get(&guild))
               .map(String::as_str);
            return logic::pick(server, known.global.as_deref()).map(str::to_owned);
         }
         if options.fetch_missing && state.queue.len() < MAX_QUEUE && state.asked.insert(id) {
            state.queue.push_back((id, guild));
            defer(Hook::Name.into(), id);
         }
         None
      })?;
      let lowercase = matches!(options.pronouns_format, Format::Lowercase);
      let pronouns = logic::format(&found, lowercase)?;
      Some(Rendered {
         pieces: vec![Piece {
            text:  logic::label(&options.separator, &pronouns),
            color: logic::color(&options.color),
            icons: vec![],
         }],
         tint:   None,
      })
   }

   async fn deferred(_tag: Hook, _id: u64) {
      fetch_queued().await;
   }
}
