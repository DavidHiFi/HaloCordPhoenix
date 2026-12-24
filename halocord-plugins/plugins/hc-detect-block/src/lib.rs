//! Detect Block: guesses who has blocked you, from what Discord leaves out of their profile.
//!
//! Discord sends the account of someone who blocked you but not their profile. Every profile
//! Discord loads for you is read for that, at no extra cost. A menu row asks on demand, and
//! people who join your voice channel or a new group chat are checked too. It is a guess:
//! Discord never says so outright.

mod logic;

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
};

use logic::Verdict;
use sunbird::plugin::{
    discord::{Endpoint, Interceptor, Method, Request, Route, get, observe},
    entities::Body,
    gateway::{Filter, GatewayError, Payload, Subscription, subscribe},
    host::{current_user, defer, now, sleep},
    json::Value,
    ui::{
        Action, Choice, Decorator, MenuAction, MenuTarget, Piece, Rendered, add_menu_action,
        decorate, notify, toast,
    },
};
use sunbird_sdk::{Api, Decoration, Event};

#[derive(sunbird_sdk::Settings)]
struct Options {
    #[setting(
        key = "markNames",
        title = "Mark names",
        description = "Show a note beside the names of people who seem to have blocked you",
        default = true
    )]
    mark_names: bool,
    #[setting(
        key = "label",
        title = "Note",
        description = "The note beside their names",
        default = "Blocked you"
    )]
    label: String,
    #[setting(
        key = "checkNames",
        title = "Check names in chat",
        description = "Also ask Discord about each person whose name shows in chat, one every few seconds",
        default = false
    )]
    check_names: bool,
    #[setting(
        key = "voiceWarn",
        title = "Voice warning",
        description = "Warn when someone who blocked you joins your voice channel",
        default = true
    )]
    voice_warn: bool,
    #[setting(
        key = "groupWarn",
        title = "Group chat warning",
        description = "Warn when a new group chat has someone who blocked you",
        default = true
    )]
    group_warn: bool,
    #[setting(
        key = "menuRow",
        title = "Menu row",
        description = "Add a check row to the menu on a person",
        default = true
    )]
    menu_row: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
    Profile,
    Names,
    Voice,
    Channel,
    Row,
}

/// The gap between checks made for names in chat.
const NAME_GAP_MS: u32 = 3_000;
const MAX_QUEUE: usize = 50;
const RED: u32 = 0xFFED_4245;

#[derive(Default)]
struct State {
    known: HashMap<u64, (Verdict, u64)>,
    asking: HashSet<u64>,
    queue: VecDeque<u64>,
    draining: bool,
    voice: Option<u64>,
    watch: Option<Interceptor>,
    hooks: Vec<Subscription>,
    names: Vec<Decorator>,
    row: Option<Action>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn known(user: u64) -> Option<Verdict> {
    STATE.with_borrow(|state| {
        let (verdict, at) = *state.known.get(&user)?;
        logic::fresh(at, verdict, now()).then_some(verdict)
    })
}

fn remember(user: u64, verdict: Verdict) {
    let changed = STATE.with_borrow_mut(|state| {
        let before = state
            .known
            .insert(user, (verdict, now()))
            .map(|(old, _)| old);
        before != Some(verdict)
    });
    if changed {
        STATE.with_borrow(|state| {
            for names in &state.names {
                names.invalidate(Some(user));
            }
        });
    }
}

/// Asks Discord about `user` unless a recent guess still holds.
async fn check(user: u64) -> Verdict {
    if let Some(verdict) = known(user) {
        return verdict;
    }
    if !STATE.with_borrow_mut(|state| state.asking.insert(user)) {
        return Verdict::Unknown;
    }
    let verdict = match get(logic::profile_path(user)).await {
        Ok(response) => logic::verdict(response.status, &response.body),
        Err(_) => Verdict::Unknown,
    };
    STATE.with_borrow_mut(|state| state.asking.remove(&user));
    remember(user, verdict);
    verdict
}

async fn drain() {
    if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.draining, true)) {
        return;
    }
    while let Some(user) = STATE.with_borrow_mut(|state| state.queue.pop_front()) {
        if !Options::load().check_names {
            STATE.with_borrow_mut(|state| state.queue.clear());
            break;
        }
        check(user).await;
        sleep(NAME_GAP_MS).await;
    }
    STATE.with_borrow_mut(|state| state.draining = false);
}

fn snowflake(json: &Value, key: &str) -> Option<u64> {
    let value = json.get(key)?;
    value
        .text()
        .and_then(|text| text.parse().ok())
        .or_else(|| value.unsigned())
}

fn name_of(user: u64, json: Option<&Value>) -> String {
    json.and_then(|user| {
        user.get("global_name")?
            .text()
            .or_else(|| user.get("username")?.text())
    })
    .unwrap_or_else(|| format!("User {user}"))
}

async fn warn_if_blocked(user: u64, name: String, place: &str) {
    if check(user).await == Verdict::Blocked {
        notify(
            "Detect Block",
            Some(&format!("{name} {place}, and seems to have blocked you")),
            false,
        );
    }
}

async fn voice_state(json: &Value) {
    let (Some(me), Some(user)) = (current_user(), snowflake(json, "user_id")) else {
        return;
    };
    let channel = snowflake(json, "channel_id");
    if user == me {
        STATE.with_borrow_mut(|state| state.voice = channel);
        return;
    }
    let mine = STATE.with_borrow(|state| state.voice);
    if channel.is_some() && channel == mine && Options::load().voice_warn {
        let member = json.get("member").and_then(|member| member.get("user"));
        warn_if_blocked(
            user,
            name_of(user, member.as_ref()),
            "joined your voice channel",
        )
        .await;
    }
}

async fn new_channel(json: &Value) {
    if json.get("type").and_then(|kind| kind.unsigned()) != Some(3) || !Options::load().group_warn {
        return;
    }
    let me = current_user();
    for person in json
        .get("recipients")
        .map(|list| list.items())
        .unwrap_or_default()
    {
        let Some(user) = snowflake(&person, "id").filter(|user| Some(*user) != me) else {
            continue;
        };
        warn_if_blocked(
            user,
            name_of(user, Some(&person)),
            "is in a new group chat with you",
        )
        .await;
    }
}

fn place_names(on: bool) {
    let mut names = Vec::new();
    if on {
        for place in [Decoration::AuthorName, Decoration::MemberName] {
            if let Ok(decorator) = decorate(Hook::Names.into(), place.name(), 0) {
                names.push(decorator);
            }
        }
    }
    STATE.with_borrow_mut(|state| state.names = names);
}

fn place_row(on: bool) {
    STATE.with_borrow_mut(|state| state.row = None);
    if !on {
        return;
    }
    let row = MenuAction {
        row: Choice {
            label: "Did they block me?".to_owned(),
            icon: None,
            danger: false,
        },
        priority: 0,
        conditional: true,
        children: Vec::new(),
    };
    if let Ok(action) = add_menu_action(Hook::Row.into(), MenuTarget::User, &row) {
        STATE.with_borrow_mut(|state| state.row = Some(action));
    }
}

struct DetectBlock;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read],
   enabled: false,
   description: "Guesses who has blocked you from what Discord leaves out of their profile",
   version: "0.1.0",
   author: "HaloCord (from TestCord's DetectBlock)",
)]
impl Plugin for DetectBlock {
    async fn init() -> Result<(), String> {
        let all = || Filter {
            channel: None,
            guild: None,
            author: None,
        };
        let gateway = |err: GatewayError| err.name().to_owned();
        let hooks = vec![
            subscribe(Hook::Voice.into(), Event::VoiceStateUpdate.name(), all())
                .map_err(gateway)?,
            subscribe(Hook::Channel.into(), Event::ChannelCreate.name(), all()).map_err(gateway)?,
        ];
        let watch = observe(
            Hook::Profile.into(),
            &Route {
                method: Some(Method::Get),
                endpoint: Endpoint::Named(Api::Profile.name().to_owned()),
            },
        );
        STATE.with_borrow_mut(|state| {
            state.hooks = hooks;
            state.watch = Some(watch);
        });
        let options = Options::load();
        place_names(options.mark_names);
        place_row(options.menu_row);
        Ok(())
    }

    async fn setting_changed(key: OptionsKey, settings: Options) {
        match key {
            OptionsKey::MarkNames => place_names(settings.mark_names),
            OptionsKey::MenuRow => place_row(settings.menu_row),
            _ => STATE.with_borrow(|state| {
                for names in &state.names {
                    names.invalidate(None);
                }
            }),
        }
    }

    async fn discord_response(_tag: Hook, request: Request, status: u16, body: &Body) {
        let (Some(user), Some(text)) = (request.user, body.text()) else {
            return;
        };
        if Some(user) == current_user() {
            return;
        }
        let verdict = logic::verdict(status, &text);
        if verdict != Verdict::Unknown {
            remember(user, verdict);
        }
    }

    async fn gateway_event(tag: Hook, payload: &Payload) {
        let json = payload.json();
        match tag {
            Hook::Voice => voice_state(&json).await,
            Hook::Channel => new_channel(&json).await,
            _ => {}
        }
    }

    fn render(_tag: Hook, id: u64) -> Option<Rendered> {
        let options = Options::load();
        if Some(id) == current_user() {
            return None;
        }
        match known(id) {
            Some(Verdict::Blocked) => Some(Rendered {
                pieces: vec![Piece {
                    text: format!(" {}", options.label.trim()),
                    color: Some(RED),
                    icons: vec![],
                }],
                tint: None,
            }),
            None if options.check_names => {
                let queued = STATE.with_borrow_mut(|state| {
                    let fresh = state.queue.len() < MAX_QUEUE && !state.queue.contains(&id);
                    if fresh {
                        state.queue.push_back(id);
                    }
                    fresh
                });
                if queued {
                    defer(Hook::Names.into(), id);
                }
                None
            }
            _ => None,
        }
    }

    async fn deferred(_tag: Hook, _id: u64) {
        drain().await;
    }

    fn menu_action_visible(_tag: Hook, target: MenuTarget, id: u64) -> bool {
        target == MenuTarget::User && Some(id) != current_user()
    }

    fn menu_children(_tag: Hook, _target: MenuTarget, _id: u64) -> Vec<Choice> {
        Vec::new()
    }

    async fn menu_action(_tag: Hook, _child: Option<u32>, target: MenuTarget, id: u64) {
        if target != MenuTarget::User {
            return;
        }
        toast(match check(id).await {
            Verdict::Blocked => "Looks like they blocked you: Discord left out their profile",
            Verdict::Clear => "No sign they blocked you",
            Verdict::Unknown => "Could not tell. Try again in a moment",
        });
    }
}
