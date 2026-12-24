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

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Position {
   #[choice(value = "end", label = "After")]
   End,
   #[choice(value = "start", label = "Before")]
   Start,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "position",
      title = "Position",
      description = "Where to place them relative to your real badges",
      default = Position::End
   )]
   position:                     Position,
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
      key = "earlySupporter",
      title = "Early Supporter",
      description = "Show the Early Supporter badge on your profile",
      default = false
   )]
   early_supporter:              bool,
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
      key = "moderatorProgramsAlumni",
      title = "Moderator Programs Alumni",
      description = "Show the Moderator Programs Alumni badge on your profile",
      default = false
   )]
   moderator_programs_alumni:    bool,
   #[setting(
      key = "bugHunter",
      title = "Bug Hunter",
      description = "Show the Bug Hunter badge on your profile",
      default = false
   )]
   bug_hunter:                   bool,
   #[setting(
      key = "goldenBugHunter",
      title = "Golden Bug Hunter",
      description = "Show the Golden Bug Hunter badge on your profile",
      default = false
   )]
   golden_bug_hunter:            bool,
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
      key = "discordQuests",
      title = "Discord Quests",
      description = "Show the Discord Quests badge on your profile",
      default = false
   )]
   discord_quests:               bool,
   #[setting(
      key = "nitro",
      title = "Discord Nitro",
      description = "Show the Discord Nitro badge on your profile",
      default = false
   )]
   nitro:                        bool,
   #[setting(
      key = "serverBooster",
      title = "Server Booster",
      description = "Show the Server Booster badge on your profile",
      default = false
   )]
   server_booster:               bool,
   #[setting(
      key = "supportsCommands",
      title = "Supports Commands",
      description = "Show the Supports Commands badge on your profile",
      default = false
   )]
   supports_commands:            bool,
   #[setting(
      key = "premiumApp",
      title = "Premium App",
      description = "Show the Premium App badge on your profile",
      default = false
   )]
   premium_app:                  bool,
   #[setting(
      key = "usesAutomod",
      title = "Uses AutoMod",
      description = "Show the Uses AutoMod badge on your profile",
      default = false
   )]
   uses_automod:                 bool,
   #[setting(
      key = "legacyUsername",
      title = "Legacy Username",
      description = "Show the Legacy Username badge on your profile",
      default = false
   )]
   legacy_username:              bool,
}

impl Options {
   /// The ids of the badges you picked, in `logic::BADGES` order.
   fn chosen(&self) -> Vec<&'static str> {
      let picks = [
         self.discord_staff,
         self.partnered_server_owner,
         self.early_supporter,
         self.active_developer,
         self.early_verified_bot_developer,
         self.moderator_programs_alumni,
         self.bug_hunter,
         self.golden_bug_hunter,
         self.hypesquad_events,
         self.house_of_bravery,
         self.house_of_brilliance,
         self.house_of_balance,
         self.discord_quests,
         self.nitro,
         self.server_booster,
         self.supports_commands,
         self.premium_app,
         self.uses_automod,
         self.legacy_username,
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
   version: "0.2.0",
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
      let options = Options::load();
      let extra = logic::entries(&options.chosen(), &text);
      if extra.is_empty() {
         return None;
      }
      Some(Response {
         status,
         body: logic::add(&text, &extra, matches!(options.position, Position::Start))?,
      })
   }
}
