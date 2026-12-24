mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
    gateway::{Filter, Payload, Subscription, subscribe},
    host::{current_user, now},
    json::Value,
    log::{Level as LogLevel, write},
    types::Place,
    ui::{Panel, PanelProgress, UserPanel, add_user_panel},
    voice::{self, Level, LevelWatch},
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
    #[setting(key = "ping", title = "Show the ping", description = "Your call's ping in milliseconds", default = false)]
    ping: bool,
    #[setting(key = "level", title = "Show the mic level", description = "A bar filling with your microphone's loudness", default = true)]
    level: bool,
    #[setting(key = "speaking", title = "Count who is speaking", description = "How many people are talking right now", default = false)]
    speaking: bool,
    #[setting(key = "fps", title = "Readings a second", description = "How often the levels are read, 1 to 30", default = 5.0)]
    fps: f64,
}

const fn any_shown(options: &Options) -> bool {
    options.ping || options.level || options.speaking
}

const WATCH: u32 = 1;
const VOICE: u32 = 2;
/// The ping is read this often, in milliseconds: the voice state call is heavier than a level.
const PING_EVERY_MS: u64 = 5_000;

struct Shown {
    panel: UserPanel,
    _watch: Option<LevelWatch>,
    ping: Option<u32>,
    ping_at: u64,
}

thread_local! {
    static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
    static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

fn fps(value: f64) -> u32 {
    value.clamp(1.0, 30.0) as u32
}

fn panel(ping: Option<u32>, speaking: usize, mine: f32, options: &Options) -> Panel {
    Panel {
        image: None,
        title: "Voice quality".to_owned(),
        subtitle: logic::subtitle(ping, speaking, options.ping, options.speaking),
        progress: options.level.then(|| PanelProgress {
            value: logic::loudness(mine),
            start: "Mic".to_owned(),
            end: format!("{mine:.0} dB"),
        }),
        buttons: Vec::new(),
    }
}

fn draw(ping: Option<u32>, speaking: usize, mine: f32) {
    let options = Options::load();
    if !any_shown(&options) {
        stop();
        return;
    }
    SHOWN.with_borrow(|shown| {
        if let Some(shown) = shown {
            shown.panel.update(Some(&panel(ping, speaking, mine, &options)));
        }
    });
}

/// Whether the account is in a voice channel, or still joining one.
fn in_call(state: &voice::VoiceState) -> bool {
    state.connected || state.channel.is_some()
}

/// Starts the panel if a call is already running. A level watch opens outside a call too, so
/// the voice state decides.
async fn start_if_in_call() {
    if voice::state().await.is_ok_and(|state| in_call(&state)) {
        start();
    }
}

/// Starts the panel and the level watch. The account must be in a call.
fn start() {
    if SHOWN.with_borrow(Option::is_some) {
        return;
    }
    let options = Options::load();
    if !any_shown(&options) {
        return;
    }
    let watch = match voice::watch_levels(WATCH, fps(options.fps), false) {
        Ok(watch) => watch,
        Err(err) => {
            write(LogLevel::Info, &format!("hc-voice-quality-readout: not in a call ({})", err.name()));
            return;
        }
    };
    match add_user_panel(Some(&panel(None, 0, -100.0, &options))) {
        Ok(panel) => SHOWN.with_borrow_mut(|shown| {
            *shown = Some(Shown { panel, _watch: Some(watch), ping: None, ping_at: 0 });
        }),
        Err(err) => write(LogLevel::Info, &format!("hc-voice-quality-readout: no account row panel: {}", err.name())),
    }
}

/// Takes the panel down and stops the watch.
fn stop() {
    SHOWN.with_borrow_mut(|shown| *shown = None);
}

/// A voice state update: starts watching when the account joins a call and stops when it leaves.
fn voice_moved(json: &Value) {
    let id = |field: &str| {
        json
            .get(field)
            .and_then(|value| value.unsigned().or_else(|| value.text()?.parse().ok()))
    };
    if id("user_id") != current_user() {
        return;
    }
    if id("channel_id").is_some() {
        start();
    } else {
        stop();
    }
}

struct VoiceQualityReadout;

#[sunbird_sdk::plugin(
    platform: "desktop",
    settings: Options,
    grants: [voice, gateway],
    description: "Shows your call's ping, who is speaking and your mic level above the account row",
    version: "0.1.1",
    author: "DavidHiFi",
)]
impl Plugin for VoiceQualityReadout {
    async fn init() -> Result<(), String> {
        let filter = Filter { channel: None, guild: None, author: None };
        match subscribe(VOICE, Event::VoiceStateUpdate.name(), filter) {
            Ok(hook) => HOOKS.with_borrow_mut(|hooks| hooks.push(hook)),
            Err(err) => write(LogLevel::Info, &format!("hc-voice-quality-readout: no voice state updates: {}", err.name())),
        }
        start_if_in_call().await;
        Ok(())
    }

    async fn setting_changed(key: OptionsKey, options: Options) {
        if !any_shown(&options) {
            stop();
            return;
        }
        if matches!(key, OptionsKey::Fps) || SHOWN.with_borrow(Option::is_none) {
            stop();
            start_if_in_call().await;
            return;
        }
        if SHOWN.with_borrow(Option::is_some) {
            draw(None, 0, -100.0);
        }
    }

    async fn gateway_event(tag: u32, payload: &Payload) {
        if tag == VOICE {
            voice_moved(&payload.json());
        }
    }

    async fn voice_levels(tag: u32, levels: Vec<Level>) {
        if tag != WATCH {
            return;
        }
        if levels.is_empty() {
            stop();
            return;
        }
        let mine = levels.iter().find(|level| level.mine).map_or(-100.0, |level| level.db);
        let speaking = levels.iter().filter(|level| level.speaking).count();
        let at = now();
        let read = SHOWN.with_borrow(|shown| shown.as_ref().map(|shown| (shown.ping, shown.ping_at)));
        let ping = match read {
            Some((ping, ping_at)) if at.saturating_sub(ping_at) < PING_EVERY_MS => ping,
            _ => match voice::state().await {
                Ok(state) if !in_call(&state) => {
                    stop();
                    return;
                },
                Ok(state) => state.ping_ms,
                Err(err) => {
                    write(LogLevel::Info, &format!("hc-voice-quality-readout: no voice state ({})", err.name()));
                    None
                },
            },
        };
        SHOWN.with_borrow_mut(|shown| {
            if let Some(shown) = shown {
                shown.ping = ping;
                shown.ping_at = at;
            }
        });
        draw(ping, speaking, mine);
    }

    async fn ui_event(_tag: u32, _event: exports::sunbird::plugin::ui_handler::Event, _place: Place) {}
}
