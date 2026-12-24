mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method as DiscordMethod,
      Pattern,
      Request as DiscordRequest,
      Response,
      Route,
   },
   discord_write::intercept_responses,
   entities::Body,
   host::{
      defer,
      now,
   },
   http::{
      FetchError,
      Method,
      Request,
      fetch,
   },
   json::{
      Kind,
      Value,
   },
   types::Place,
   ui::{
      Align,
      Component,
      Image,
      Mounted,
      Node,
      ProfileTab,
      Space,
      Stack,
      Text,
      TextStyle,
      add_profile_tab,
      toast,
   },
};

/// The banner a profile shows when the person has both.
#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum First {
   #[choice(value = "true", label = "Nitro banner")]
   Nitro,
   #[choice(value = "false", label = "USRBG banner")]
   Usrbg,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "nitroFirst",
      title = "Nitro First",
      description = "Banner to use if both Nitro and USRBG banners are present",
      default = First::Nitro
   )]
   first:         First,
   #[setting(
      key = "api",
      title = "USRBG address",
      description = "Where the list of banners is read",
      default = "https://usrbg.is-hardly.online/users"
   )]
   api:           String,
   #[setting(
      key = "tab",
      title = "Banner tab on profiles",
      description = "A tab on profiles showing the person's USRBG banner. Desktop adds it to a message's menu as a page",
      default = true
   )]
   tab:           bool,
   #[setting(key = "width", title = "Banner width", description = "The picture's width in pixels", default = 600.0)]
   width:         f64,
   #[setting(key = "height", title = "Banner height", description = "The picture's height in pixels", default = 240.0)]
   height:        f64,
   #[setting(
      key = "cacheMinutes",
      title = "Keep the list for",
      description = "Minutes before the banner list is read again",
      default = 30.0
   )]
   cache_minutes: f64,
}

const TAB: u32 = 1;
const PAGE: u32 = 2;
const PROFILE: u32 = 5;
const LIST: u32 = 6;
/// The banner list: where the pictures live, and each person's version mark. `users` stays one
/// host value looked up per person: copying its entries out takes a handle each, and the list
/// is far past the host's handle limit.
struct Banners {
   endpoint: String,
   bucket:   String,
   prefix:   String,
   users:    Value,
   at:       u64,
}

thread_local! {
   static PROFILES: RefCell<Option<Interceptor>> = const { RefCell::new(None) };
   static TAB_HANDLE: RefCell<Option<ProfileTab>> = const { RefCell::new(None) };
   static PAGE_SHOWN: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   static BANNERS: RefCell<Option<Banners>> = const { RefCell::new(None) };
}

fn place_tab(shown: bool) {
   let tab = shown.then(|| add_profile_tab(TAB, "USRBG", 0).ok()).flatten();
   TAB_HANDLE.with_borrow_mut(|held| *held = tab);
}

fn words(text: &str, style: TextStyle) -> Component {
   Component::Text(Text { value: text.to_owned(), style, color: None })
}

/// Reads the banner list from `json`, or none when it is not the shape USRBG serves.
fn read(json: &Value, at: u64) -> Option<Banners> {
   let text = |name: &str| json.get(name).and_then(|value| value.text());
   let users = json.get("users").filter(|users| users.kind() == Kind::Object)?;
   Some(Banners {
      endpoint: text("endpoint")?,
      bucket: text("bucket")?,
      prefix: text("prefix")?,
      users,
      at,
   })
}

/// Whether the kept list is recent enough.
fn young(options: &Options) -> bool {
   let minutes = options.cache_minutes.clamp(0.0, 1440.0) as u64;
   BANNERS.with_borrow(|kept| kept.as_ref().is_some_and(|kept| logic::fresh(kept.at, now(), minutes)))
}

/// The banner list, read now if the kept one is old.
async fn banners(options: &Options) -> Result<(), String> {
   if young(options) {
      return Ok(());
   }
   let at = now();
   let request = Request {
      method:  Method::Get,
      url:     options.api.clone(),
      headers: Vec::new(),
      body:    None,
   };
   let response = fetch(request).await.map_err(|err| match err {
      FetchError::BadUrl => "the address is not a web address".to_owned(),
      FetchError::Timeout => "the request timed out".to_owned(),
      FetchError::TooLarge => "the answer is too large".to_owned(),
      FetchError::Network(why) => why,
   })?;
   if response.status != 200 {
      return Err(format!("USRBG answered {}", response.status));
   }
   let text = String::from_utf8(response.body).map_err(|_| "the answer is not text".to_owned())?;
   let json = Value::parse(&text).ok_or("the answer is not JSON")?;
   let read = read(&json, at).ok_or("the answer is not a banner list")?;
   BANNERS.with_borrow_mut(|kept| *kept = Some(read));
   Ok(())
}

/// The banner picture for `user`, if they have one.
fn banner(user: u64) -> Option<String> {
   BANNERS.with_borrow(|kept| {
      let kept = kept.as_ref()?;
      let etag = kept.users.get(&user.to_string())?.text()?;
      Some(logic::image_url(&kept.endpoint, &kept.bucket, &kept.prefix, user, &etag))
   })
}

/// Puts `user`'s USRBG banner into the profile Discord is about to show. Whether it changed.
fn dress(profile: &Value, user: u64, first: First) -> bool {
   let Some(url) = banner(user) else {
      return false;
   };
   let parts = ["user", "user_profile", "guild_member_profile"]
      .into_iter()
      .filter_map(|part| profile.get(part))
      .filter(|part| part.kind() == Kind::Object)
      .collect::<Vec<_>>();
   let own = parts.iter().any(|part| part.get("banner").and_then(|banner| banner.text()).is_some_and(|banner| !banner.is_empty()));
   if own && first == First::Nitro {
      return false;
   }
   let Some(name) = logic::picture(&url) else {
      return false;
   };
   for part in &parts {
      part.set("banner", &format!("\"badge-icons/{name}\""));
   }
   !parts.is_empty()
}

fn node(tag: u32, component: &Component) -> Result<Node, String> {
   Node::create(tag, component).map_err(|err| err.name().to_owned())
}

async fn show(user: u64) {
   let options = Options::load();
   if let Err(err) = banners(&options).await {
      toast(&format!("USRBG: {err}"));
      return;
   }
   let Some(url) = banner(user) else {
      toast("This person has no USRBG banner");
      return;
   };
   let width = logic::pixels(options.width, 600);
   let height = logic::pixels(options.height, 240);
   let built = node(PAGE, &Component::Column(Stack { gap: Space::Sm, align: Align::Center, wrap: false })).and_then(|root| {
      root.insert(&node(PAGE + 1, &Component::Image(Image { url, width, height }))?, None);
      root.insert(&node(PAGE + 2, &words("Banner from USRBG", TextStyle::Muted))?, None);
      Ok(root)
   });
   let root = match built {
      Ok(root) => root,
      Err(err) => {
         toast(&format!("USRBG: could not draw the banner ({err})"));
         return;
      },
   };
   let shown = TAB_HANDLE.with_borrow(|tab| tab.as_ref().map(|tab| tab.show(user, &root)).map(|shown| shown.map_err(|err| err.name().to_owned())));
   match shown {
      Some(Ok(mounted)) => PAGE_SHOWN.with_borrow_mut(|held| *held = Some(mounted)),
      Some(Err(err)) => toast(&format!("USRBG: could not open the banner ({err})")),
      None => {},
   }
}

struct Usrbg;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [http, discord_read, discord_write],
   description: "Displays user banners from USRBG, allowing anyone to get a banner without Nitro",
   version: "0.2.1",
   author: "DavidHiFi",
)]
impl Plugin for Usrbg {
   async fn init() -> Result<(), String> {
      place_tab(Options::load().tab);
      let profiles = intercept_responses(PROFILE, &Route {
         method:   Some(DiscordMethod::Get),
         endpoint: Endpoint::Path(Pattern { prefix: "/users/".to_owned(), suffix: Some("/profile".to_owned()) }),
      });
      PROFILES.set(Some(profiles));
      defer(LIST, 0);
      Ok(())
   }

   async fn deferred(_tag: u32, _id: u64) {
      // A list that cannot be read is tried again with the next profile.
      let _ = banners(&Options::load()).await;
   }

   async fn discord_rewrite_response(_tag: u32, request: DiscordRequest, status: u16, body: &Body) -> Option<Response> {
      if !(200..300).contains(&status) {
         return None;
      }
      let user = logic::profile_of(&request.path)?;
      let options = Options::load();
      // The profile never waits for the list: an old one is used while the new one is read.
      if !young(&options) {
         defer(LIST, 0);
      }
      let profile = Value::parse(&body.text()?)?;
      dress(&profile, user, options.first).then(|| Response { status, body: profile.to_text() })
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Tab) {
         place_tab(options.tab);
      }
      if matches!(key, OptionsKey::Api | OptionsKey::CacheMinutes) {
         BANNERS.with_borrow_mut(|kept| *kept = None);
         defer(LIST, 0);
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      if let (TAB, Event::Opened(user)) = (tag, event) {
         show(user).await;
      }
   }
}
