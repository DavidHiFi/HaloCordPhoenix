mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::discord_write_handler::RequestVerdict;
use logic::{
   Asked,
   Field,
};
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Route,
   },
   discord_write::intercept_requests,
   entities::Body,
   log::{
      Level,
      write,
   },
};

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Expiry {
   #[choice(value = "1800", label = "30 minutes")]
   HalfHour,
   #[choice(value = "3600", label = "1 hour")]
   Hour,
   #[choice(value = "21600", label = "6 hours")]
   SixHours,
   #[choice(value = "43200", label = "12 hours")]
   HalfDay,
   #[choice(value = "86400", label = "1 day")]
   Day,
   #[choice(value = "604800", label = "7 days")]
   Week,
   #[choice(value = "0", label = "Forever")]
   Never,
}

impl Expiry {
   const fn seconds(self) -> i64 {
      match self {
         Self::HalfHour => 1800,
         Self::Hour => 3600,
         Self::SixHours => 21_600,
         Self::HalfDay => 43_200,
         Self::Day => 86_400,
         Self::Week => 604_800,
         Self::Never => 0,
      }
   }
}

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Uses {
   #[choice(value = "0", label = "Infinite")]
   NoLimit,
   #[choice(value = "1", label = "1")]
   One,
   #[choice(value = "5", label = "5")]
   Five,
   #[choice(value = "10", label = "10")]
   Ten,
   #[choice(value = "25", label = "25")]
   TwentyFive,
   #[choice(value = "50", label = "50")]
   Fifty,
   #[choice(value = "100", label = "100")]
   Hundred,
}

impl Uses {
   const fn count(self) -> i64 {
      match self {
         Self::NoLimit => 0,
         Self::One => 1,
         Self::Five => 5,
         Self::Ten => 10,
         Self::TwentyFive => 25,
         Self::Fifty => 50,
         Self::Hundred => 100,
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "inviteDuration",
      title = "Invite duration",
      description = "How long the invite dialog's first link lasts. Links you make from the \
                     dialog's own settings keep what you pick there",
      default = Expiry::Never
   )]
   duration:  Expiry,
   #[setting(
      key = "maxUses",
      title = "Invite use count",
      description = "How many times the invite dialog's first link works",
      default = Uses::NoLimit
   )]
   uses:      Uses,
   #[setting(
      key = "temporaryMembership",
      title = "Temporary membership",
      description = "People who join through the invite dialog's first link are removed when they go offline",
      default = false
   )]
   temporary: bool,
}

thread_local! {
   static HOOK: RefCell<Option<Interceptor>> = const { RefCell::new(None) };
}

/// `key` of the body; a null counts as missing, as Discord reads it.
fn field_number(json: &sunbird::plugin::json::Value, key: &str) -> Field {
   use sunbird::plugin::json::Kind;
   let Some(value) = json.get(key) else { return Field::Missing };
   match value.kind() {
      Kind::Null => Field::Missing,
      Kind::Number => value
         .integer()
         .or_else(|| value.number().and_then(logic::whole))
         .map_or(Field::Unreadable, Field::Whole),
      _ => Field::Unreadable,
   }
}

struct InviteDefaults;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_write],
   enabled: false,
   warning: "Changes how long the invite dialog's first link lasts and how often it works",
   description: "The invite dialog's first link never expires and has no use limit, or lasts as long as you choose",
   version: "0.1.1",
   author: "Halo",
)]
impl Plugin for InviteDefaults {
   async fn init() -> Result<(), String> {
      let hook = intercept_requests(0, &Route {
         method:   Some(Method::Post),
         endpoint: Endpoint::Path(Pattern {
            prefix: "/channels/".to_owned(),
            suffix: Some("/invites".to_owned()),
         }),
      });
      HOOK.set(Some(hook));
      Ok(())
   }

   fn discord_request(_tag: u32, request: Request, body: &Body) -> RequestVerdict {
      if !logic::is_channel_invites(&request.path) {
         return RequestVerdict::Keep;
      }
      let Some(json) = body.text().as_deref().and_then(sunbird::plugin::json::Value::parse)
      else {
         return RequestVerdict::Keep;
      };
      let asked = Asked {
         max_age:  field_number(&json, "max_age"),
         max_uses: field_number(&json, "max_uses"),
         unique:   json.get("unique").and_then(|value| value.boolean()),
      };
      let options = Options::load();
      let Some((age, uses)) = logic::rewrite(asked, options.duration.seconds(), options.uses.count())
      else {
         return RequestVerdict::Keep;
      };
      if !json.set("max_age", &age.to_string())
         || !json.set("max_uses", &uses.to_string())
         || !json.set("temporary", if options.temporary { "true" } else { "false" })
      {
         return RequestVerdict::Keep;
      }
      write(
         Level::Info,
         &format!("invite-defaults: first link set to {age} s, {uses} uses, temporary {}", options.temporary),
      );
      RequestVerdict::Replace(json.to_text())
   }
}
