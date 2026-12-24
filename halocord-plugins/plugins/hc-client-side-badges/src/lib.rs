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
   host::current_user,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "discordStaff",
      title = "Discord Staff",
      description = "Show the Discord Staff badge on your profile",
      default = false
   )]
   discord_staff:                bool,
   #[setting(
      key = "partneredServerOwner",
      title = "Partnered Server Owner",
      description = "Show the Partnered Server Owner badge on your profile",
      default = false
   )]
   partnered_server_owner:       bool,
   #[setting(
      key = "moderatorProgramsAlumni",
      title = "Moderator Programs Alumni",
      description = "Show the Moderator Programs Alumni badge on your profile",
      default = false
   )]
   moderator_programs_alumni:    bool,
   #[setting(
      key = "hypesquadEvents",
      title = "HypeSquad Events",
      description = "Show the HypeSquad Events badge on your profile",
      default = false
   )]
   hypesquad_events:             bool,
   #[setting(
      key = "houseOfBravery",
      title = "HypeSquad Bravery",
      description = "Show the HypeSquad Bravery badge on your profile",
      default = false
   )]
   house_of_bravery:             bool,
   #[setting(
      key = "houseOfBrilliance",
      title = "HypeSquad Brilliance",
      description = "Show the HypeSquad Brilliance badge on your profile",
      default = false
   )]
   house_of_brilliance:          bool,
   #[setting(
      key = "houseOfBalance",
      title = "HypeSquad Balance",
      description = "Show the HypeSquad Balance badge on your profile",
      default = false
   )]
   house_of_balance:             bool,
   #[setting(
      key = "bugHunter",
      title = "Bug Hunter",
      description = "Show the Bug Hunter badge on your profile",
      default = false
   )]
   bug_hunter:                   bool,
   #[setting(
      key = "goldenBugHunter",
      title = "Bug Hunter (gold)",
      description = "Show the golden Bug Hunter badge on your profile",
      default = false
   )]
   golden_bug_hunter:            bool,
   #[setting(
      key = "activeDeveloper",
      title = "Active Developer",
      description = "Show the Active Developer badge on your profile",
      default = false
   )]
   active_developer:             bool,
   #[setting(
      key = "earlyVerifiedBotDeveloper",
      title = "Early Verified Bot Developer",
      description = "Show the Early Verified Bot Developer badge on your profile",
      default = false
   )]
   early_verified_bot_developer: bool,
   #[setting(
      key = "earlySupporter",
      title = "Early Supporter",
      description = "Show the Early Supporter badge on your profile",
      default = false
   )]
   early_supporter:              bool,
   #[setting(
      key = "nitro",
      title = "Nitro subscriber",
      description = "Show the Nitro badge on your profile",
      default = false
   )]
   nitro:                        bool,
}

impl Options {
   fn chosen(&self) -> Vec<&'static str> {
      let picks = [
         self.discord_staff,
         self.partnered_server_owner,
         self.moderator_programs_alumni,
         self.hypesquad_events,
         self.house_of_bravery,
         self.house_of_brilliance,
         self.house_of_balance,
         self.bug_hunter,
         self.golden_bug_hunter,
         self.active_developer,
         self.early_verified_bot_developer,
         self.early_supporter,
         self.nitro,
      ];
      logic::BADGES
         .iter()
         .zip(picks)
         .filter_map(|(badge, on)| on.then_some(badge.id))
         .collect()
   }
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Profile,
}

thread_local! {
   static HOOK: RefCell<Option<Interceptor>> = const { RefCell::new(None) };
}

struct ClientSideBadges;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [discord_write],
   enabled: false,
   description: "Shows the badges you pick on your own profile. Only you see them; nothing is sent to Discord",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for ClientSideBadges {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(intercept_responses(Hook::Profile.into(), &Route {
         method:   Some(Method::Get),
         endpoint: sunbird_sdk::Api::Profile.into(),
      })));
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {}

   async fn discord_rewrite_response(
      _tag: Hook,
      request: Request,
      status: u16,
      body: &Body,
   ) -> Option<Response> {
      if !(200..300).contains(&status) || request.user? != current_user()? {
         return None;
      }
      let text = body.text()?;
      let extra = logic::entries(&Options::load().chosen(), &text);
      if extra.is_empty() {
         return None;
      }
      Some(Response {
         status,
         body: logic::add(&text, &extra)?,
      })
   }
}
