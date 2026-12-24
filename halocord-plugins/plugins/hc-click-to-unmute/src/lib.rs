mod logic;

use std::cell::RefCell;

use logic::Row;
use sunbird::plugin::{
    log::{
        Level,
        write,
    },
    stores::{
        Cell,
        sql,
    },
    ui::{
        Action,
        Choice,
        MenuAction,
        MenuTarget,
        add_menu_action,
        toast,
    },
    voice,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
    #[setting(key = "unmute", title = "Unmute row", description = "A row on a person's right-click menu that makes them heard again for you", default = true)]
    unmute:       bool,
    #[setting(key = "mute", title = "Mute row", description = "A row that mutes them for you", default = true)]
    mute:         bool,
    #[setting(key = "unmuteLabel", title = "Unmute row text", description = "What the unmute row says", default = "Unmute for me")]
    unmute_label: String,
    #[setting(key = "muteLabel", title = "Mute row text", description = "What the mute row says", default = "Mute for me")]
    mute_label:   String,
    #[setting(key = "announce", title = "Say what changed", description = "A small note after each change", default = true)]
    announce:     bool,
}

thread_local! {
    static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
}

fn place(options: &Options) {
    let rows: Vec<Action> = logic::rows(options.unmute, options.mute, &options.unmute_label, &options.mute_label)
        .into_iter()
        .filter_map(|Row { tag, label, .. }| {
            let row = MenuAction {
                row:         Choice { label, icon: None, danger: false },
                priority:    0,
                conditional: false,
                children:    Vec::new(),
            };
            add_menu_action(tag, MenuTarget::User, &row)
                .inspect_err(|err| write(Level::Info, &format!("hc-click-to-unmute: no menu row: {}", err.name())))
                .ok()
        })
        .collect();
    ROWS.with_borrow_mut(|held| *held = rows);
}

fn problem(err: &voice::VoiceError) -> &'static str {
    match err {
        voice::VoiceError::NotOnThisPlatform => "Voice is desktop only",
        voice::VoiceError::NotConnected => "Join a voice channel first",
        voice::VoiceError::BadArgument => "Discord refused that",
        voice::VoiceError::Failed => "The voice engine said no",
    }
}

/// A person's display name from the client's own store, for the note.
async fn person_name(user: u64) -> Option<String> {
    let rows = sql(
        "SELECT COALESCE(json_extract(CAST(v AS TEXT), '$.global_name'), json_extract(CAST(v AS TEXT), '$.username')) FROM users WHERE k = ? LIMIT 1".to_owned(),
        vec![format!("{user:020}")],
    )
    .await
    .ok()?;
    match rows.rows.into_iter().next()?.pop()? {
        Cell::Text(text) => Some(text),
        _ => None,
    }
}

async fn change(user: u64, muted: bool) {
    match voice::set_local_mute(user, muted).await {
        Ok(()) => {
            if Options::load().announce {
                let name = person_name(user).await;
                toast(&logic::named_note(muted, name.as_deref()));
            }
        },
        Err(err) => toast(&format!("{}: {}", logic::failed(muted), problem(&err))),
    }
}

struct ClickToUnmute;

#[sunbird_sdk::plugin(
    platform: "desktop",
    settings: Options,
    grants: [gateway, voice],
    description: "Mute or unmute someone in your call for yourself from their right-click menu",
    version: "0.1.1",
    author: "DavidHiFi",
    enabled: false,
)]
impl Plugin for ClickToUnmute {
    async fn init() -> Result<(), String> {
        place(&Options::load());
        Ok(())
    }

    async fn setting_changed(key: OptionsKey, options: Options) {
        if matches!(
            key,
            OptionsKey::Unmute | OptionsKey::Mute | OptionsKey::UnmuteLabel | OptionsKey::MuteLabel
        ) {
            place(&options);
        }
    }

    async fn menu_action(tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
        match tag {
            1 => change(id, false).await,
            2 => change(id, true).await,
            _ => {},
        }
    }

    fn menu_action_visible(tag: u32, target: MenuTarget, _id: u64) -> bool {
        if !matches!(target, MenuTarget::User) {
            return false;
        }
        let options = Options::load();
        match tag {
            1 => options.unmute,
            2 => options.mute,
            _ => false,
        }
    }
}
