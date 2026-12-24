//! Fake Connections: adds made-up connections to your own profile, as only you see it.
//!
//! Each line of the list becomes an entry in the connections Discord sends for your profile.
//! Nothing is saved to your account, so nobody else sees them.

mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
    discord::{Interceptor, Method, Request, Response, Route},
    discord_write::intercept_responses,
    entities::Body,
    host::current_user,
    json::Value,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
    #[setting(
        key = "connections",
        title = "Connections",
        description = "One per line, as kind | name, like github | octocat. Kinds: battlenet, bluesky, \
                     bungie, crunchyroll, domain, ebay, epicgames, facebook, github, instagram, \
                     leagueoflegends, mastodon, paypal, playstation, reddit, riotgames, roblox, \
                     skype, spotify, steam, tiktok, twitch, twitter (or x), xbox, youtube",
        default = "",
        multiline
    )]
    connections: String,
    #[setting(
        key = "verified",
        title = "Verified tick",
        description = "Show them as verified, like a connection Discord checked",
        default = true
    )]
    verified: bool,
    #[setting(
        key = "replace",
        title = "Hide my real connections",
        description = "Show only the made-up ones on your profile",
        default = false
    )]
    replace: bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
    Profile,
}

thread_local! {
   static HOOK: RefCell<Option<Interceptor>> = const { RefCell::new(None) };
}

struct FakeConnections;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [discord_write],
   enabled: false,
   description: "Adds made-up connections to your own profile. Only you see them",
   version: "0.1.0",
   author: "HaloCord (from TestCord's FakeConnections)",
)]
impl Plugin for FakeConnections {
    async fn init() -> Result<(), String> {
        HOOK.set(Some(intercept_responses(
            Hook::Profile.into(),
            &Route {
                method: Some(Method::Get),
                endpoint: sunbird_sdk::Api::Profile.into(),
            },
        )));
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
        let options = Options::load();
        let made = logic::parse(&options.connections);
        if made.is_empty() && !options.replace {
            return None;
        }
        let json = Value::parse(&body.text()?)?;
        let mut entries: Vec<String> = made
            .iter()
            .map(|one| logic::entry(one, options.verified))
            .collect();
        if !options.replace {
            let real = json
                .get("connected_accounts")
                .map(|list| list.items())
                .unwrap_or_default();
            entries.extend(real.iter().map(Value::to_text));
        }
        json.set("connected_accounts", &format!("[{}]", entries.join(",")))
            .then(|| Response {
                status,
                body: json.to_text(),
            })
    }
}
