mod browser;
mod logic;

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

use browser::Browser;
use exports::sunbird::plugin::ui_handler::Event;
use logic::Session;
use sunbird::plugin::{
    commands::{Argument, Command, Outcome, Parameter, ParameterKind, Value, declare},
    discord::get,
    host::current_user,
    json::{Kind as JsonKind, Value as Json},
    log::{Level, write},
    storage,
    types::{Icon, Place},
    ui::{
        Action, Align, Button, ButtonStyle, Choice, Component, Decorator, Glyph, GlyphArt, Input,
        InputStyle, MenuAction, MenuTarget, Mounted, Node, Piece, Rendered, Space, Stack, Text,
        TextStyle, add_menu_action, copy, decorate, mount, open_page, toast,
    },
};
use sunbird_sdk::{Decoration, Slot};

#[derive(sunbird_sdk::Settings)]
struct Options {
    #[setting(
        key = "menu",
        title = "Notes in the right-click menu",
        description = "Add Notes to a person's right-click menu",
        default = true
    )]
    menu: bool,
    #[setting(
        key = "marker",
        title = "Mark people with notes",
        description = "Show a small note icon after the names of people you wrote a note about",
        default = true
    )]
    marker: bool,
    #[setting(
        key = "saveOnClose",
        title = "Save when the page closes",
        description = "Keep what you typed when you close the notes page without pressing Save",
        default = true
    )]
    save_close: bool,
    #[setting(
        key = "importOverwrite",
        title = "Import replaces notes",
        description = "Let /importnotes replace a note you already wrote here",
        default = false
    )]
    overwrite: bool,
    #[setting(
        key = "addNotesDataToolBar",
        title = "Notes Data in the toolbar",
        description = "Show the Notes Data button in the channel toolbar",
        default = true
    )]
    toolbar: bool,
    #[setting(
        key = "showAccountButton",
        title = "Notes Data in the account panel",
        description = "Show the Notes Data button beside the account controls",
        default = false
    )]
    account: bool,
}

const ROOT: u32 = 0;
const TOOLBAR: u32 = 1;
const ACCOUNT: u32 = 2;
const MARK: u32 = 5;
const FIRST_PAGE_TAG: u32 = 100;

const NOTE: u32 = 10;
const NOTES: u32 = 11;
const DROP: u32 = 12;
const IMPORT: u32 = 13;

const ADOPT: u32 = 14;
const LEGACY_NOTES: &str = "notes";
const LEGACY_OWNER: &str = "legacy-notes-owner";
const PENCIL: &str = concat!(
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">"#,
    r#"<path d="M5 3h10l4 4v14H5zM8 11h8v1.6H8zm0 3.4h8V16H8zm0-6.8h5v1.6H8z"/></svg>"#,
);

struct Edit {
    user: u64,
    original: Option<String>,
    draft: String,
}

impl Edit {
    fn new(user: u64, original: Option<String>) -> Self {
        let draft = original.clone().unwrap_or_default();
        Self {
            user,
            original,
            draft,
        }
    }

    fn input(&self, tag: u32) -> Result<Node, String> {
        Node::create(
            tag,
            &Component::Input(Input {
                initial: self.draft.clone(),
                placeholder: "Write a note".to_owned(),
                style: InputStyle::Plain,
                multiline: true,
            }),
        )
        .map_err(ui_error)
    }

    fn close(
        &mut self,
        session: Session,
        notes: &mut BTreeMap<u64, String>,
        decor: Option<&Decorator>,
    ) {
        if logic::save_draft(
            Options::load().save_close,
            self.original.as_deref(),
            &self.draft,
        ) {
            self.apply(session, notes, decor, false);
        }
    }

    fn apply(
        &mut self,
        session: Session,
        notes: &mut BTreeMap<u64, String>,
        decor: Option<&Decorator>,
        delete: bool,
    ) -> bool {
        let current = notes.get(&self.user).map(String::as_str);
        let draft = if delete { "" } else { &self.draft };
        let Ok(replacement) = logic::replacement(self.original.as_deref(), current, draft) else {
            toast("This note changed. Reopen it to see the latest version.");
            return false;
        };
        if !commit_note(session, notes, decor, self.user, replacement) {
            return false;
        }
        self.original = replacement.map(str::to_owned);
        if delete {
            self.draft.clear();
        }
        true
    }
}

struct Page {
    _mounted: Mounted,
    root_tag: u32,
    input: Node,
    input_tag: u32,
    save: u32,
    copy: u32,
    delete: u32,
    edit: Edit,
}

enum Screen {
    Person(Page),
    Browser(Browser),
}

#[derive(Default)]
struct State {
    session: Session,
    loaded: bool,
    notes: BTreeMap<u64, String>,
    rows: Vec<Action>,
    decor: Option<Decorator>,
    commands: Vec<Command>,
    toolbar: Option<Mounted>,
    account: Option<Mounted>,
    screen: Option<Screen>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static NEXT_TAG: Cell<u32> = const { Cell::new(FIRST_PAGE_TAG) };
}

// A queued event from a replaced page or results list cannot act on its successor.
fn next_tag() -> u32 {
    NEXT_TAG.with(|next| {
        let tag = next.get();
        next.set(tag.wrapping_add(1).max(FIRST_PAGE_TAG));
        tag
    })
}

fn read_notes(key: &str) -> Option<BTreeMap<u64, String>> {
    let Some(raw) = storage::get(key) else {
        return Some(BTreeMap::new());
    };
    let saved = Json::parse(&raw)?;
    if !matches!(saved.kind(), JsonKind::Object) {
        return None;
    }
    let mut notes = BTreeMap::new();
    for (key, value) in saved.entries() {
        let id = key.parse::<u64>().ok()?;
        let note = value.text()?;
        if id == 0 || key != id.to_string() {
            return None;
        }
        if !note.trim().is_empty() {
            notes.insert(id, note);
        }
    }
    Some(notes)
}

// The host coalesces switch notifications. Recheck the foreground account
// at every entry point and on both sides of any asynchronous request.
fn sync_account() -> Option<Session> {
    let front = current_user();
    STATE.with_borrow_mut(|state| {
        if state.session.switch(front) {
            state.screen = None;
            state.notes.clear();
            state.loaded = false;
            if let Some(decor) = &state.decor {
                decor.invalidate(None);
            }
        }
        if !state.loaded {
            let key = state.session.key()?;
            state.notes = read_notes(&key)?;
            state.loaded = true;
        }
        Some(state.session)
    })
}

fn active(ticket: Session) -> bool {
    sync_account().is_some_and(|session| ticket.accepts(session, current_user()))
}

fn save(session: Session, notes: &BTreeMap<u64, String>, decor: Option<&Decorator>) -> bool {
    let Some(key) = session.key() else {
        return false;
    };
    if session.account != current_user() {
        return false;
    }
    let before = storage::get(&key);
    let json = logic::encode(notes);
    if storage::set(&key, &json).is_err() {
        // A write-behind error may have updated the host's in-memory view.
        // Roll back only our value, never a concurrent replacement.
        if storage::get(&key).as_ref() == Some(&json) {
            if let Some(old) = before {
                let _ = storage::set(&key, &old);
            } else {
                storage::delete(&key);
            }
        }
        toast("Could not confirm the notes were saved. Try again.");
        return false;
    }
    if let Some(decor) = decor {
        decor.invalidate(None);
    }
    true
}

fn commit_note(
    session: Session,
    notes: &mut BTreeMap<u64, String>,
    decor: Option<&Decorator>,
    user: u64,
    replacement: Option<&str>,
) -> bool {
    logic::change(notes, user, replacement, |next| save(session, next, decor))
}

fn refresh_browser(state: &mut State) {
    if let Some(Screen::Browser(browser)) = &mut state.screen
        && browser.refresh(&state.notes).is_err()
    {
        toast("Could not refresh Notes Data");
    }
}

fn set_note(user: u64, note: &str) -> bool {
    STATE.with_borrow_mut(|state| {
        let saved = commit_note(
            state.session,
            &mut state.notes,
            state.decor.as_ref(),
            user,
            logic::nonempty(note),
        );
        if saved {
            refresh_browser(state);
        }
        saved
    })
}

fn shortcut(tag: u32, slot: Slot, show: bool) -> Option<Mounted> {
    if !show {
        return None;
    }
    let result = Node::create(
        tag,
        &Component::Button(Button {
            label: "Notes Data".to_owned(),
            icon: Some(Icon::Mana("Pencil".to_owned())),
            style: ButtonStyle::Icon,
            active: false,
            disabled: false,
        }),
    )
    .and_then(|node| mount(slot.name(), &node));
    match result {
        Ok(mounted) => Some(mounted),
        Err(err) => {
            write(
                Level::Warn,
                &format!("user-notes: Notes Data shortcut unavailable: {err:?}"),
            );
            None
        }
    }
}

fn shortcuts(options: &Options) {
    STATE.with_borrow_mut(|state| {
        state.toolbar = None;
        state.account = None;
        state.toolbar = shortcut(TOOLBAR, Slot::HeaderActions, options.toolbar);
        state.account = shortcut(ACCOUNT, Slot::AccountActions, options.account);
    });
}

fn ui_error(err: impl std::fmt::Debug) -> String {
    format!("{err:?}")
}

fn hooks(options: &Options) -> Result<(), String> {
    let mut rows = Vec::new();
    if options.menu {
        let row = MenuAction {
            row: Choice {
                label: "Notes".to_owned(),
                icon: Some(Icon::Svg(PENCIL.to_owned())),
                danger: false,
            },
            priority: 0,
            conditional: false,
            children: Vec::new(),
        };
        rows.push(add_menu_action(ROOT, MenuTarget::User, &row).map_err(ui_error)?);
    }
    let decor = if options.marker {
        Some(decorate(MARK, Decoration::AuthorName.name(), 2).map_err(ui_error)?)
    } else {
        None
    };
    STATE.with_borrow_mut(|state| {
        state.rows = rows;
        state.decor = decor;
    });
    Ok(())
}

fn button(label: &str, tag: u32, style: ButtonStyle) -> Result<Node, String> {
    let button = Button {
        label: label.to_owned(),
        icon: None,
        style,
        active: false,
        disabled: false,
    };
    Node::create(tag, &Component::Button(button)).map_err(ui_error)
}

fn show(user: u64, name: &str) -> Result<(), String> {
    let edit = STATE.with_borrow(|state| Edit::new(user, state.notes.get(&user).cloned()));
    let root_tag = next_tag();
    let column = Stack {
        gap: Space::Md,
        align: Align::Stretch,
        wrap: false,
    };
    let root = Node::create(root_tag, &Component::Column(column)).map_err(ui_error)?;
    let hint = Text {
        value: "Only you can see these notes. They stay on this computer.".to_owned(),
        style: TextStyle::Muted,
        color: None,
    };
    root.insert(
        &Node::create(ROOT, &Component::Text(hint)).map_err(ui_error)?,
        None,
    );
    let input_tag = next_tag();
    let input = edit.input(input_tag)?;
    root.insert(&input, None);
    let row = Stack {
        gap: Space::Sm,
        align: Align::Center,
        wrap: true,
    };
    let actions = Node::create(ROOT, &Component::Row(row)).map_err(ui_error)?;
    let save = next_tag();
    let copy = next_tag();
    let delete = next_tag();
    actions.insert(&button("Save", save, ButtonStyle::Primary)?, None);
    actions.insert(&button("Copy", copy, ButtonStyle::Secondary)?, None);
    actions.insert(&button("Delete note", delete, ButtonStyle::Danger)?, None);
    root.insert(&actions, None);
    let mounted = open_page(&format!("Notes: {name}"), &root).map_err(ui_error)?;
    STATE.with_borrow_mut(|state| {
        state.screen = Some(Screen::Person(Page {
            _mounted: mounted,
            root_tag,
            input,
            input_tag,
            save,
            copy,
            delete,
            edit,
        }));
    });
    Ok(())
}

fn show_browser(query: String) -> Result<(), String> {
    STATE.with_borrow_mut(|state| {
        state.screen = Some(Screen::Browser(Browser::open(&state.notes, query)?));
        Ok(())
    })
}

impl Page {
    fn event(
        &mut self,
        tag: u32,
        event: Event,
        session: Session,
        notes: &mut BTreeMap<u64, String>,
        decor: Option<&Decorator>,
    ) -> bool {
        match event {
            Event::Input(text) | Event::Submit(text) if tag == self.input_tag => {
                self.edit.draft = text;
            }
            Event::Dismissed if tag == self.root_tag => {
                self.edit.close(session, notes, decor);
                return true;
            }
            Event::Press if tag == self.save => {
                if self.edit.apply(session, notes, decor, false) {
                    toast("Note saved");
                }
            }
            Event::Press if tag == self.copy => {
                copy(&self.edit.draft);
                toast("Copied the note");
            }
            Event::Press if tag == self.delete => {
                let saved = self.edit.apply(session, notes, decor, true);
                if self.edit.draft.is_empty() {
                    self.input.set_input("");
                }
                if saved {
                    toast("Note deleted");
                }
            }
            _ => {}
        }
        false
    }
}

async fn name_of(user: u64) -> String {
    let Ok(response) = get(format!("/users/{user}")).await else {
        return user.to_string();
    };
    Json::parse(&response.body)
        .and_then(|found| {
            ["global_name", "username"]
                .iter()
                .find_map(|key| found.get(key)?.text())
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| user.to_string())
}

fn add_notes(session: Session, found: Vec<(u64, String)>, overwrite: bool) -> Option<usize> {
    if !active(session) {
        return None;
    }
    STATE.with_borrow_mut(|state| {
        let mut next = state.notes.clone();
        let changed = logic::merge(&mut next, found, overwrite);
        if changed != 0 {
            if !save(session, &next, state.decor.as_ref()) {
                return None;
            }
            state.notes = next;
            refresh_browser(state);
        }
        Some(changed)
    })
}

fn adopt_local(session: Session, confirmation: &str) -> String {
    let Some(user) = session.account else {
        return String::new();
    };
    let previous = storage::get(LEGACY_OWNER);
    if !logic::claim_allowed(user, confirmation, previous.as_deref()) {
        return "Use the original account and enter IMPORT to copy its older local notes."
            .to_owned();
    }
    let Some(notes) = read_notes(LEGACY_NOTES) else {
        return "Could not read the older local notes. They have not been changed.".to_owned();
    };
    if notes.is_empty() {
        return "No older local notes were found.".to_owned();
    }
    if !active(session) {
        return String::new();
    }
    // Claim before copying. On failure this account alone can retry.
    if previous.is_none() && storage::set(LEGACY_OWNER, &user.to_string()).is_err() {
        return "Could not confirm the account for the older local notes. Try again.".to_owned();
    }
    add_notes(session, notes.into_iter().collect(), false)
        .map(|count| format!("Copied {count} local notes. Existing notes were kept."))
        .unwrap_or_default()
}

async fn import(session: Session) -> String {
    let response = match get("/users/@me/notes".to_owned()).await {
        Ok(response) if response.status == 200 => response,
        Ok(response) => {
            return format!("Discord said {} when asked for its notes.", response.status);
        }
        Err(err) => return format!("Could not reach Discord ({}).", err.name()),
    };
    if !active(session) {
        return String::new();
    }
    let Some(found) = Json::parse(&response.body) else {
        return "Discord sent something that is not JSON.".to_owned();
    };
    let found: Vec<(u64, String)> = found
        .entries()
        .into_iter()
        .filter_map(|(id, note)| Some((id.parse().ok()?, note.text()?)))
        .collect();
    let total = found.len();
    let overwrite = Options::load().overwrite;
    if let Some(changed) = add_notes(session, found, overwrite) {
        format!("Discord had {total} notes. Added or changed {changed}.")
    } else {
        String::new()
    }
}

fn parameter(name: &str, description: &str, kind: ParameterKind, required: bool) -> Parameter {
    Parameter {
        name: name.to_owned(),
        description: description.to_owned(),
        kind,
        required,
    }
}

async fn run(tag: u32, arguments: Vec<Argument>) -> String {
    let Some(session) = sync_account() else {
        return "Could not open notes for the current account.".to_owned();
    };
    let (mut user, mut text) = (None, None);
    for argument in arguments {
        match (argument.name.as_str(), argument.value) {
            ("user", Value::User(id)) => user = Some(id),
            ("text" | "search" | "confirm", Value::Text(value)) => text = Some(value),
            _ => {}
        }
    }
    match (tag, user) {
        (NOTE, Some(user)) => match text {
            Some(text) if !text.trim().is_empty() => {
                if set_note(user, &text) {
                    "Note saved".to_owned()
                } else {
                    String::new()
                }
            }
            // Command replies go through the host's toast log, so reading opens a local page.
            _ => {
                if show(user, &user.to_string()).is_err() {
                    "Could not open the note".to_owned()
                } else {
                    String::new()
                }
            }
        },
        (DROP, Some(user)) => {
            let had = STATE.with_borrow(|state| state.notes.contains_key(&user));
            if had && set_note(user, "") {
                "Note deleted".to_owned()
            } else if had {
                String::new()
            } else {
                "No note to delete.".to_owned()
            }
        }
        (NOTES, _) => {
            if show_browser(text.unwrap_or_default()).is_err() {
                "Could not open Notes Data".to_owned()
            } else {
                String::new()
            }
        }
        (IMPORT, _) => import(session).await,
        (ADOPT, _) => adopt_local(session, text.as_deref().unwrap_or_default()),
        _ => "Pick someone.".to_owned(),
    }
}

struct UserNotes;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read],
   description: "Search and edit private notes from the toolbar, account panel or /notes",
   version: "0.2.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for UserNotes {
    async fn init() -> Result<(), String> {
        sync_account();
        let user = |what: &str| parameter("user", what, ParameterKind::User, true);
        let commands = vec![
            declare(
                NOTE,
                "note",
                "Show or write your note on someone",
                None,
                &[
                    user("Who the note is about"),
                    parameter(
                        "text",
                        "The new note; leave out to show it",
                        ParameterKind::Text,
                        false,
                    ),
                ],
            ),
            declare(
                NOTES,
                "notes",
                "List or search your notes",
                None,
                &[parameter(
                    "search",
                    "Words to look for",
                    ParameterKind::Text,
                    false,
                )],
            ),
            declare(
                DROP,
                "deletenote",
                "Delete your note on someone",
                None,
                &[user("Whose note to delete")],
            ),
            declare(
                ADOPT,
                "claimlocalnotes",
                "Copy older local notes to this account",
                None,
                &[parameter(
                    "confirm",
                    "Enter IMPORT on the account that owns the old notes",
                    ParameterKind::Text,
                    true,
                )],
            ),
            declare(
                IMPORT,
                "importnotes",
                "Copy your Discord notes in here",
                None,
                &[],
            ),
        ]
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .map_err(ui_error)?;
        STATE.with_borrow_mut(|state| {
            state.commands = commands;
        });
        let options = Options::load();
        hooks(&options)?;
        shortcuts(&options);
        Ok(())
    }

    async fn setting_changed(key: OptionsKey, options: Options) {
        match key {
            OptionsKey::Toolbar | OptionsKey::Account => shortcuts(&options),
            OptionsKey::Menu | OptionsKey::Marker => {
                STATE.with_borrow_mut(|state| {
                    state.rows.clear();
                    state.decor = None;
                });
                if let Err(err) = hooks(&options) {
                    write(Level::Warn, &format!("user-notes: {err}"));
                }
            }
            _ => {}
        }
    }

    async fn account_switched(_user: u64) {
        sync_account();
    }

    async fn command_with(tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
        let reply = run(tag, arguments).await;
        if reply.is_empty() {
            Outcome::None
        } else {
            Outcome::Reply(reply)
        }
    }

    async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
        let Some(session) = sync_account() else {
            return;
        };
        let name = name_of(id).await;
        if !active(session) {
            return;
        }
        if let Err(err) = show(id, &name) {
            toast(&format!("User Notes: {err}"));
        }
    }

    async fn ui_event(tag: u32, event: Event, _place: Place) {
        let Some(session) = sync_account() else {
            if matches!(tag, TOOLBAR | ACCOUNT) && matches!(event, Event::Press) {
                toast("Could not open notes for the current account.");
            }
            return;
        };
        if matches!(tag, TOOLBAR | ACCOUNT) && matches!(event, Event::Press) {
            let active = STATE.with_borrow(|state| match tag {
                TOOLBAR => state.toolbar.is_some(),
                _ => state.account.is_some(),
            });
            if active && show_browser(String::new()).is_err() {
                toast("Could not open Notes Data");
            }
            return;
        }
        STATE.with_borrow_mut(|state| {
            let State {
                notes,
                decor,
                screen,
                ..
            } = state;
            let closed = match screen {
                Some(Screen::Person(page)) => {
                    page.event(tag, event, session, notes, decor.as_ref())
                }
                Some(Screen::Browser(browser)) => {
                    match browser.event(tag, event, session, notes, decor.as_ref()) {
                        Ok(closed) => closed,
                        Err(_) => {
                            toast("Could not update Notes Data");
                            false
                        }
                    }
                }
                None => false,
            };
            if closed {
                *screen = None;
            }
        });
    }

    fn render(_tag: u32, id: u64) -> Option<Rendered> {
        if !STATE.with_borrow(|state| {
            state.notes.contains_key(&id) && state.session.account == current_user()
        }) {
            return None;
        }
        let glyph = Glyph {
            art: GlyphArt::Svg(PENCIL.to_owned()),
            color: Some(0xFF94_9BA4),
            uri: None,
        };
        Some(Rendered {
            pieces: vec![Piece {
                text: String::new(),
                color: None,
                icons: vec![glyph],
            }],
            tint: None,
        })
    }
}
