//! Account panel settings and sizing independent of the host.

use std::collections::{BTreeMap, HashSet};

const FAKE_VOICE: &str = "hc-fake-voice";
const BETTER_USER_TOOLS: &str = "hc-better-user-tools";
const HALO_CLIPS: &str = "hc-halo-clips";
const PREVIEW_LIMIT: usize = 4;
const MAX_BUTTON_ID_LEN: usize = 128;
const MAX_BUTTON_COLOURS: usize = 128;
const MAX_BUTTON_COLOUR_LIST_LEN: usize = MAX_BUTTON_COLOURS * (MAX_BUTTON_ID_LEN + 1 + 7 + 2);

// Keep in sync with the account panel's fallback provider list in the native
// host.
const PROVIDERS: &[(&str, &str)] = &[
    ("game-activity-toggle", "Game Activity Toggle"),
    ("hc-anti-move", "Voice Move Alerts"),
    (BETTER_USER_TOOLS, "Better User Tools (all buttons)"),
    ("hc-bulk-friend-remove", "Bulk Friend Remove"),
    ("hc-custom-status-timeouts", "Custom Status Timeouts"),
    ("hc-direct-message-opener", "Direct Message Opener"),
    (FAKE_VOICE, "Fake Voice (all buttons)"),
    ("hc-follow-user", "Follow User"),
    ("hc-force-mono", "Force Mono"),
    ("hc-halo-account-panel-server-profile", "Server Profile"),
    (HALO_CLIPS, "Halo Clips (all buttons)"),
    ("hc-halo-stream", "Halo Stream (all buttons)"),
    ("hc-halo-stream-proof", "Halo Stream Proof"),
    ("hc-lyrics-status", "Lyrics Status"),
    ("hc-mic-spam-guard", "Mic Spam Guard"),
    ("hc-modes", "Modes"),
    ("hc-mute-alert", "Mute Alert"),
    ("hc-panel-layout", "Panel Layout"),
    ("hc-plugins-shortcut", "Plugins Shortcut"),
    ("hc-profile-copy-button", "Profile Copy Button"),
    ("hc-random-voice", "Random Voice"),
    ("hc-solo-audio", "Solo Audio"),
    ("hc-spotify-activity-toggle", "Spotify Activity Toggle"),
    ("hc-stereo-guard", "Stereo Guard"),
    ("hc-stereo-loader", "Stereo Loader"),
    ("hc-user-notes", "Open Notes Data"),
    ("hc-voice-vu-meters", "Voice VU Meters"),
];

type ButtonLabels = &'static [(&'static str, &'static str)];

// Within each group the list follows the native host's tag order.
const FAKE_VOICE_BUTTONS: ButtonLabels = &[
    ("hc-fake-voice.mute", "Fake Mute"),
    ("hc-fake-voice.deafen", "Fake Deafen"),
    ("hc-fake-voice.camera", "Fake Camera"),
    ("hc-fake-voice.stream", "Fake Screen Share"),
    ("hc-fake-voice.game", "Fake Game Activity"),
    ("hc-fake-voice.menu", "Fake Voice Menu"),
];

const BETTER_USER_TOOLS_BUTTONS: ButtonLabels = &[
    ("hc-better-user-tools.mic", "Mic Test Loopback"),
    ("hc-better-user-tools.radar", "Off the Radar"),
];

const CLIP_BUTTONS: ButtonLabels = &[
    ("hc-halo-clips.clip", "Clip the last 30 seconds"),
    ("hc-halo-clips.record", "Record"),
];

const STREAM_BUTTONS: ButtonLabels = &[
    ("hc-halo-stream.settings", "Stream Settings"),
    ("hc-halo-stream.preview", "Custom Stream Preview"),
];

const BUTTON_GROUPS: &[(&str, ButtonLabels)] = &[
    (FAKE_VOICE, FAKE_VOICE_BUTTONS),
    (BETTER_USER_TOOLS, BETTER_USER_TOOLS_BUTTONS),
    (HALO_CLIPS, CLIP_BUTTONS),
    ("hc-halo-stream", STREAM_BUTTONS),
];

fn group_members(group: &str) -> Option<ButtonLabels> {
    BUTTON_GROUPS
        .iter()
        .find_map(|&(owner, members)| (owner == group).then_some(members))
}

fn button_group(id: &str) -> Option<&'static str> {
    BUTTON_GROUPS
        .iter()
        .find_map(|&(owner, members)| members.iter().any(|&(key, _)| key == id).then_some(owner))
}

#[must_use]
pub fn is_button_group(id: &str) -> bool {
    group_members(id).is_some()
}

#[must_use]
pub fn button_label(id: &str) -> &str {
    PROVIDERS
        .iter()
        .chain(BUTTON_GROUPS.iter().flat_map(|&(_, members)| members))
        .find_map(|&(key, label)| (key == id).then_some(label))
        .unwrap_or(id)
}

#[must_use]
pub fn button_order(saved: &[String], assigned: impl IntoIterator<Item = String>) -> Vec<String> {
    let assigned = assigned.into_iter().filter(|id| button_group(id).is_none());
    let providers = PROVIDERS.iter().map(|&(id, _)| id.to_owned());
    merge_names([saved.to_vec(), assigned.chain(providers).collect()])
}

fn expand_group(order: &[String], group: &str, members: ButtonLabels) -> Vec<String> {
    let mut expanded = Vec::new();
    for id in order {
        if id == group {
            expanded.extend(
                members
                    .iter()
                    .map(|&(key, _)| key)
                    .filter(|&member| !order.iter().any(|id| id == member))
                    .map(str::to_owned),
            );
        } else {
            expanded.push(id.clone());
        }
    }
    expanded
}

#[must_use]
pub fn editable_buttons(order: &[String]) -> Vec<String> {
    let mut buttons = order.to_vec();
    for &(group, members) in BUTTON_GROUPS {
        buttons = expand_group(&buttons, group, members);
        let Some(first) = buttons
            .iter()
            .position(|id| button_group(id) == Some(group))
        else {
            continue;
        };
        buttons.insert(first, group.to_owned());
    }
    buttons
}

/// The host reports stable action keys at editor open. An explicit empty list
/// means no buttons are mounted. Only legacy hosts need the provider fallback.
#[derive(Default)]
pub struct Inventory {
    mounted: Option<Vec<String>>,
}

pub struct PreviewWindow {
    pub start: usize,
    pub total: usize,
    pub buttons: Vec<String>,
}

impl Inventory {
    /// Use the editor order, but leave unloaded IDs and synthetic group entries
    /// in the picker. Follow the selection, including the first member of a group.
    pub fn preview_window(&self, order: &[String], selected: Option<&str>) -> PreviewWindow {
        let buttons: Vec<_> = if let Some(mounted) = &self.mounted {
            let mounted: HashSet<_> = mounted.iter().map(String::as_str).collect();
            order
                .iter()
                .filter(|id| mounted.contains(id.as_str()))
                .cloned()
                .collect()
        } else {
            editable_buttons(order)
                .into_iter()
                .filter(|id| valid_plugin_id(id) && !is_button_group(id))
                .collect()
        };
        let total = buttons.len();
        let focus = selected.and_then(|selected| {
            buttons
                .iter()
                .position(|id| id == selected || button_group(id) == Some(selected))
        });
        let start = focus
            .unwrap_or_default()
            .saturating_sub(PREVIEW_LIMIT / 2)
            .min(total.saturating_sub(PREVIEW_LIMIT));
        PreviewWindow {
            start,
            total,
            buttons: buttons
                .into_iter()
                .skip(start)
                .take(PREVIEW_LIMIT)
                .collect(),
        }
    }

    #[must_use]
    pub fn from_host(ids: &str) -> Self {
        Self {
            mounted: Some(
                ids.lines()
                    .filter(|id| valid_plugin_id(id))
                    .map(str::to_owned)
                    .collect(),
            ),
        }
    }

    #[must_use]
    pub fn count(&self) -> Option<usize> {
        self.mounted.as_ref().map(Vec::len)
    }

    #[must_use]
    pub fn label(&self, id: &str) -> String {
        let title = button_label(id);
        if self.mounted.as_ref().is_some_and(|mounted| {
            !mounted
                .iter()
                .any(|key| key == id || button_group(key) == Some(id))
        }) {
            format!("{title} (not loaded)")
        } else {
            title.to_owned()
        }
    }

    /// Saved keys keep their slots, including buttons from unloaded plugins.
    /// Explicit action positions beat a group position in the native renderer.
    #[must_use]
    pub fn order(
        &self,
        saved: &[String],
        assigned: impl IntoIterator<Item = String>,
    ) -> Vec<String> {
        let Some(mounted) = &self.mounted else {
            return button_order(saved, assigned);
        };
        let mut order = merge_names([
            saved.to_vec(),
            mounted.clone(),
            assigned.into_iter().collect(),
        ]);
        let positions: BTreeMap<_, _> = saved
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        order.sort_by_key(|id| {
            positions
                .get(id.as_str())
                .or_else(|| button_group(id).and_then(|group| positions.get(group)))
                .copied()
                .unwrap_or(usize::MAX)
        });
        // The group itself is a shortcut in the picker, not an extra slot.
        for &(group, _) in BUTTON_GROUPS {
            if order.iter().any(|id| button_group(id) == Some(group)) {
                order.retain(|id| id != group);
            }
        }
        order
    }

    #[must_use]
    pub fn editable(&self, order: &[String]) -> Vec<String> {
        if self.mounted.is_none() {
            return editable_buttons(order);
        }
        let mut names = order.to_vec();
        for &(group, _) in BUTTON_GROUPS {
            if let Some(index) = names.iter().position(|id| button_group(id) == Some(group)) {
                names.insert(index, group.to_owned());
            }
        }
        names
    }
}

/// Hex colour with opacity from 0 to 100, as 0xAARRGGBB.
#[must_use]
pub fn argb(hex: &str, opacity: f64) -> Option<u32> {
    let digits = hex.trim().strip_prefix('#')?;
    if !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = match digits.len() {
        6 => u32::from_str_radix(digits, 16).ok()?,
        3 => {
            let short = u32::from_str_radix(digits, 16).ok()?;
            let (r, g, b) = ((short >> 8) & 0xF, (short >> 4) & 0xF, short & 0xF);
            ((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11)
        }
        _ => return None,
    };
    let alpha = (opacity.clamp(0.0, 100.0) / 100.0 * 255.0).round() as u32;
    Some((alpha << 24) | rgb)
}

#[must_use]
pub fn names(text: &str) -> Vec<String> {
    merge_names([text
        .split([',', '\n'])
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(canonical_plugin_id)
        .map(str::to_owned)])
}

#[must_use]
pub fn canonical_plugin_id(id: &str) -> &str {
    if id == "hc-stereo-mode" {
        "hc-stereo-loader"
    } else {
        id
    }
}

#[must_use]
pub fn merge_names(
    lists: impl IntoIterator<Item = impl IntoIterator<Item = String>>,
) -> Vec<String> {
    let mut seen = HashSet::new();
    lists
        .into_iter()
        .flatten()
        .filter(|name| seen.insert(name.clone()))
        .collect()
}

#[must_use]
pub fn valid_plugin_id(id: &str) -> bool {
    id.len() <= MAX_BUTTON_ID_LEN
        && id.bytes().any(|byte| byte.is_ascii_alphabetic())
        && id.split('.').all(|part| !part.is_empty())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}

pub type ButtonColours = BTreeMap<String, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourSample {
    Default,
    Rgb(u32),
    Invalid,
}

impl ColourSample {
    pub fn from_hex(value: &str) -> Self {
        if value.trim().is_empty() {
            Self::Default
        } else {
            argb(value, 100.0).map_or(Self::Invalid, |argb| Self::Rgb(argb & 0xFF_FFFF))
        }
    }
}

/// Match the host's action-before-owner precedence. A blank edit removes only
/// that override, so the action can still inherit from its owner.
pub fn button_colour_sample(
    id: &str,
    saved: &ButtonColours,
    edits: Option<&ButtonColours>,
    fallback: ColourSample,
) -> ColourSample {
    let value = |id: &str| {
        edits
            .and_then(|edits| edits.get(id))
            .or_else(|| saved.get(id))
            .filter(|colour| !colour.trim().is_empty())
    };
    value(id)
        .or_else(|| button_group(id).and_then(value))
        .map_or(fallback, |colour| ColourSample::from_hex(colour))
}

/// The desktop host owns the list of supported key combinations. No input
/// recording is needed, and older hosts don't offer a non-working control.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct ButtonShortcuts(BTreeMap<String, String>);

impl ButtonShortcuts {
    pub fn read(text: &str, choices: &[String]) -> Option<Self> {
        if text.len() > 128 * (MAX_BUTTON_ID_LEN + 66) {
            return None;
        }
        let mut result = Self::default();
        for item in text
            .split([',', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let (name, key) = item.split_once('=')?;
            let id = canonical_plugin_id(name.trim());
            let key = saved_shortcut(key, choices)?;
            if !valid_plugin_id(id)
                || result.0.len() >= 128
                || !result.available(id, key)
                || result.0.insert(id.to_owned(), key.to_owned()).is_some()
            {
                return None;
            }
        }
        Some(result)
    }

    pub fn selected(&self, id: &str) -> Option<&str> {
        self.0.get(id).map(String::as_str)
    }

    pub fn available(&self, id: &str, key: &str) -> bool {
        !self
            .0
            .iter()
            .any(|(other, assigned)| other != id && assigned == key)
    }

    pub fn set(&mut self, id: &str, key: &str, choices: &[String]) -> bool {
        if !valid_plugin_id(id) || (is_button_group(id) && !key.is_empty()) {
            return false;
        }
        if key.is_empty() {
            self.0.remove(id);
        } else {
            if !choices.iter().any(|choice| choice == key)
                || !self.available(id, key)
                || (self.0.len() >= 128 && !self.0.contains_key(id))
            {
                return false;
            }
            self.0.insert(id.to_owned(), key.to_owned());
        }
        true
    }

    /// Each menu row is tied to its action. A late selection from a replaced
    /// dropdown cannot bind or clear a different action.
    pub fn choose(&mut self, id: &str, value: &str, keys: &[String], taken: &[String]) -> bool {
        let Some((target, key)) = value.split_once('=') else {
            return false;
        };
        if target != id || taken.iter().any(|held| held == key) {
            return false;
        }
        self.set(id, key, keys)
    }

    pub fn encode(&self) -> String {
        self.0
            .iter()
            .map(|(id, key)| format!("{id}={key}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

// Accept the same legacy case, modifier order and Control alias as the
// desktop parser. The host's own list still decides which keys are safe.
fn saved_shortcut<'a>(input: &str, keys: &'a [String]) -> Option<&'a str> {
    let input = input.trim();
    if let Some(key) = keys.iter().find(|v| v.eq_ignore_ascii_case(input)) {
        return Some(key);
    }
    let (prefix, key) = input.rsplit_once('+')?;
    let mut modifiers = 0;
    for part in prefix.split('+').map(str::trim) {
        let bit = if part.eq_ignore_ascii_case("ctrl") || part.eq_ignore_ascii_case("control") {
            1
        } else if part.eq_ignore_ascii_case("shift") {
            2
        } else if part.eq_ignore_ascii_case("alt") {
            4
        } else {
            return None;
        };
        if modifiers & bit != 0 {
            return None;
        }
        modifiers |= bit;
    }
    let modifier = match modifiers {
        1 => "Ctrl",
        3 => "Ctrl+Shift",
        4 => "Alt",
        _ => return None,
    };
    let canonical = format!("{modifier}+{}", key.trim().to_ascii_uppercase());
    keys.iter().find(|v| **v == canonical).map(String::as_str)
}

#[cfg(test)]
mod shortcut_tests {
    use super::ButtonShortcuts;

    #[test]
    fn clear_one_button_without_moving_another_or_stealing_its_key() {
        let keys = ["Alt+R".to_owned(), "Ctrl+Shift+L".to_owned()];
        let mut saved =
            ButtonShortcuts::read("hc-random-voice=Alt+R, hc-stereo-mode=Ctrl+Shift+L", &keys)
                .unwrap();
        assert_eq!(saved.selected("hc-stereo-loader"), Some("Ctrl+Shift+L"));
        assert!(!saved.set("hc-random-voice", "Ctrl+Shift+L", &keys));
        assert!(!saved.set("hc-random-voice", "Ctrl+C", &keys));
        assert_eq!(saved.selected("hc-random-voice"), Some("Alt+R"));
        assert!(saved.set("hc-random-voice", "", &keys));
        assert_eq!(saved.encode(), "hc-stereo-loader=Ctrl+Shift+L");
        assert!(saved.set("hc-fake-voice.mute", "Alt+R", &keys));
        assert_eq!(ButtonShortcuts::read(&saved.encode(), &keys), Some(saved));
    }

    #[test]
    fn old_group_keys_can_be_cleared_and_other_actions_remain_editable() {
        let keys = [
            "Alt+T".to_owned(),
            "Ctrl+Shift+L".to_owned(),
            "Alt+R".to_owned(),
        ];
        let mut group =
            ButtonShortcuts::read("hc-fake-voice=alt+t, hc-stereo-mode=shift+CONTROL+l", &keys)
                .unwrap();
        assert_eq!(group.selected("hc-stereo-loader"), Some("Ctrl+Shift+L"));
        assert!(group.choose("other", "other=Alt+R", &keys, &[]));
        assert!(group.choose("hc-fake-voice", "hc-fake-voice=", &keys, &[]));
        assert!(!group.choose("hc-fake-voice", "hc-fake-voice=Alt+T", &keys, &[]));
        assert_eq!(group.encode(), "hc-stereo-loader=Ctrl+Shift+L, other=Alt+R");
    }

    #[test]
    fn delayed_and_reserved_selections_do_not_change_another_button() {
        let keys = ["Alt+M".to_owned(), "Alt+D".to_owned()];
        let mut saved = ButtonShortcuts::read("hc-fake-voice.mute=Alt+M", &keys).unwrap();
        let before = saved.clone();
        assert!(!saved.choose(
            "hc-fake-voice.deafen",
            "hc-fake-voice.mute=Alt+D",
            &keys,
            &[]
        ));
        assert!(!saved.choose("hc-fake-voice.mute", "hc-fake-voice.deafen=", &keys, &[]));
        assert!(!saved.choose(
            "hc-fake-voice.deafen",
            "hc-fake-voice.deafen=Alt+D",
            &keys,
            &keys
        ));
        assert_eq!(saved, before);
        assert!(saved.choose(
            "hc-fake-voice.deafen",
            "hc-fake-voice.deafen=Alt+D",
            &keys,
            &[]
        ));
    }

    #[test]
    fn invalid_input_never_silently_drops_an_assignment() {
        let keys = ["Alt+R".to_owned(), "Alt+T".to_owned()];
        for text in [
            "a=Alt+R, b=Alt+R",
            "a=Alt+R, a=Alt+T",
            "a=",
            "a=Alt+Z",
            "bad/id=Alt+R",
            "old",
        ] {
            assert!(ButtonShortcuts::read(text, &keys).is_none(), "{text}");
        }
        assert_eq!(
            ButtonShortcuts::read("", &keys),
            Some(ButtonShortcuts::default())
        );
    }
}

#[must_use]
pub fn button_colours(text: &str) -> ButtonColours {
    let mut colours = ButtonColours::new();
    if text.len() > MAX_BUTTON_COLOUR_LIST_LEN {
        return colours;
    }
    for (id, colour) in text
        .split([',', '\n'])
        .filter_map(|entry| entry.split_once('='))
    {
        let id = canonical_plugin_id(id.trim());
        let colour = colour.trim();
        if valid_plugin_id(id) && argb(colour, 100.0).is_some() {
            colours
                .entry(id.to_owned())
                .or_insert_with(|| colour.to_owned());
            if colours.len() == MAX_BUTTON_COLOURS {
                break;
            }
        }
    }
    colours
}

#[derive(Debug, PartialEq, Eq)]
pub enum ButtonColourError<'a> {
    InvalidButton(&'a str),
    InvalidColour(&'a str),
    TooMany,
}

pub fn edited_button_colours<'a>(
    text: &str,
    edits: &'a ButtonColours,
) -> Result<String, ButtonColourError<'a>> {
    let mut colours = button_colours(text);
    for (id, colour) in edits {
        if !valid_plugin_id(id) {
            return Err(ButtonColourError::InvalidButton(id));
        }
        let id = canonical_plugin_id(id);
        let colour = colour.trim();
        if colour.is_empty() {
            colours.remove(id);
        } else if argb(colour, 100.0).is_some() {
            colours.insert(id.to_owned(), colour.to_owned());
        } else {
            return Err(ButtonColourError::InvalidColour(id));
        }
    }
    if colours.len() > MAX_BUTTON_COLOURS {
        return Err(ButtonColourError::TooMany);
    }
    Ok(colours
        .into_iter()
        .map(|(id, colour)| format!("{id}={colour}"))
        .collect::<Vec<_>>()
        .join(", "))
}

/// Moves one button and returns the prefix needed to keep its new position.
fn move_button(order: &mut [String], name: &str, earlier: bool) -> Option<usize> {
    let index = order.iter().position(|id| id == name)?;
    let neighbour = if earlier {
        index.checked_sub(1)
    } else {
        Some(index + 1)
    };
    let neighbour = neighbour.filter(|&i| i < order.len())?;
    order.swap(index, neighbour);
    Some(index.max(neighbour) + 1)
}

/// Returns the saved order after moving a button or a whole group.
#[must_use]
pub fn reorder_buttons(
    mut order: Vec<String>,
    saved: &[String],
    name: &str,
    earlier: bool,
) -> Option<Vec<String>> {
    let mut moving_members = Vec::new();
    for &(group, members) in BUTTON_GROUPS {
        let belongs = |id: &str| button_group(id) == Some(group);
        let individual_saved = saved.iter().any(|id| belongs(id));
        if individual_saved || belongs(name) {
            order = expand_group(&order, group, members);
        }
        if name == group && order.iter().any(|id| belongs(id)) {
            let first = order.iter().position(|id| belongs(id))?;
            (moving_members, order) = order.into_iter().partition(|id| belongs(id));
            order.insert(first, group.to_owned());
        }
    }

    let moved = move_button(&mut order, name, earlier)?;
    let retained = order
        .iter()
        .rposition(|id| {
            saved.contains(id)
                || button_group(id).is_some_and(|group| saved.iter().any(|id| id == group))
        })
        .map_or(0, |last| last + 1);
    order.truncate(moved.max(retained));

    if !moving_members.is_empty() {
        let group = order.iter().position(|id| id == name)?;
        order.splice(group + 1..group + 1, moving_members);
    }
    for &(group, _) in BUTTON_GROUPS {
        if saved.iter().any(|id| id == group)
            && !order.iter().any(|id| id == group)
            && let Some(first) = order.iter().position(|id| button_group(id) == Some(group))
        {
            // Keep the owner entry for hosts which only understand whole groups.
            order.insert(first, group.to_owned());
        }
    }
    Some(order)
}

#[must_use]
pub fn assigned(names: &[String], name: &str) -> bool {
    let has = |key: &str| names.iter().any(|id| id == key);
    has(name)
        || button_group(name).is_some_and(has)
        || group_members(name).is_some_and(|members| members.iter().all(|&(key, _)| has(key)))
}

/// An action can override its owner. Clearing that action goes back to the
/// group preference, then to the profile's existing layout file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    Inherit,
    Beside,
    Above,
    Mixed,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Positions {
    pub beside: Vec<String>,
    pub above: Vec<String>,
}

impl Positions {
    pub fn get(&self, id: &str) -> Placement {
        let contains = |keys: &[String]| keys.iter().any(|s| s == id);
        if let Some(members) = group_members(id)
            && members
                .iter()
                .any(|&(key, _)| self.beside.iter().chain(&self.above).any(|s| s == key))
        {
            Placement::Mixed
        } else if contains(&self.above) {
            Placement::Above
        } else if contains(&self.beside) {
            Placement::Beside
        } else {
            Placement::Inherit
        }
    }

    pub fn effective(&self, id: &str) -> Placement {
        match self.get(id) {
            Placement::Inherit => {
                if let Some(owner) = button_group(id) {
                    if self.above.iter().any(|s| s == owner) {
                        return Placement::Above;
                    }
                    if self.beside.iter().any(|s| s == owner) {
                        return Placement::Beside;
                    }
                }
                Placement::Inherit
            }
            other => other,
        }
    }

    pub fn set(&mut self, id: &str, place: Placement) -> bool {
        if !valid_plugin_id(id) || place == Placement::Mixed {
            return false;
        }
        let keep = |s: &String| s != id && button_group(s) != Some(id);
        let mut next = Self {
            beside: self.beside.iter().filter(|s| keep(s)).cloned().collect(),
            above: self.above.iter().filter(|s| keep(s)).cloned().collect(),
        };
        match place {
            Placement::Beside => next.beside.push(id.to_owned()),
            Placement::Above => next.above.push(id.to_owned()),
            Placement::Inherit => (),
            Placement::Mixed => return false,
        }
        if [&next.above, &next.beside]
            .into_iter()
            .any(|list| list.len() > 128 || list.iter().any(|s| !valid_plugin_id(s)))
        {
            return false;
        }
        *self = next;
        true
    }
}

pub fn toggle_button(names: &mut Vec<String>, name: &str) {
    if is_button_group(name) && assigned(names, name) {
        names.retain(|id| id != name && button_group(id) != Some(name));
        return;
    }
    if let Some(owner) = button_group(name)
        && let Some(members) = group_members(owner)
        && let Some(group) = names.iter().position(|id| id == owner)
    {
        // Expand an inherited assignment when a single button opts out.
        let others: Vec<_> = members
            .iter()
            .map(|&(key, _)| key)
            .filter(|&id| id != name && !names.iter().any(|present| present == id))
            .map(str::to_owned)
            .collect();
        names.splice(group..=group, others);
        names.retain(|id| id != name);
        return;
    }
    if let Some(index) = names.iter().position(|id| id == name) {
        names.remove(index);
    } else {
        names.push(name.to_owned());
    }
}

#[must_use]
pub fn above(layout: &str) -> Option<bool> {
    match layout {
        "default" => Some(false),
        "all_top" | "split_row" | "split_grid2" | "split_grid3" | "split_grid4" => Some(true),
        _ => None,
    }
}

#[must_use]
pub fn bounded(value: f64, min: f64, max: f64, default: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}

/// Gives an icon at least 4 px of room on each side.
#[must_use]
pub fn fit_box(button: f32, icon: f32) -> f32 {
    button.max(icon + 8.0)
}

#[must_use]
pub fn radius(style: &str, custom: f32, button: f32) -> Option<f32> {
    let half = button / 2.0;
    match style {
        "pill" => Some(half),
        "square" => Some(2.0),
        _ if custom > 0.0 => Some(custom.min(half)),
        "filled" | "outlined" | "outlineold" => Some(8.0),
        _ => None,
    }
}

#[must_use]
pub fn filled(style: &str) -> bool {
    matches!(style, "filled" | "pill" | "square")
}

#[must_use]
pub fn hover(effect: &str, color: &str) -> Option<u32> {
    match effect {
        "glow" | "bright" | "scale" => argb(color, 35.0),
        "none" => Some(0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_inventory_distinguishes_legacy_from_empty_and_preserves_unloaded_ids() {
        let old = Inventory::default();
        assert!(old.order(&[], []).contains(&FAKE_VOICE.to_owned()));
        assert_eq!(old.count(), None);
        let empty = Inventory::from_host("");
        assert!(empty.order(&[], []).is_empty());
        assert_eq!(empty.count(), Some(0));
        let live = Inventory::from_host(
            "custom.button\ncustom.button\nbad,id\nhc-fake-voice.mute\nhc-fake-voice.deafen",
        );
        assert_eq!(live.count(), Some(4));
        let saved = names("hc-fake-voice,missing.plugin");
        let order = live.order(&saved, ["hidden.item".to_owned()]);
        assert_eq!(
            live.editable(&order),
            names(
                "hc-fake-voice,hc-fake-voice.mute,hc-fake-voice.deafen,missing.plugin,custom.button,hidden.item"
            )
        );
        assert_eq!(live.label("hc-fake-voice.mute"), "Fake Mute");
        assert_eq!(live.label(FAKE_VOICE), "Fake Voice (all buttons)");
        assert_eq!(live.label("hidden.item"), "hidden.item (not loaded)");
        let moved = reorder_buttons(order, &saved, "hc-fake-voice.deafen", true).unwrap();
        assert_eq!(
            moved,
            names("hc-fake-voice,hc-fake-voice.deafen,hc-fake-voice.mute,missing.plugin")
        );
        let regrouped = reorder_buttons(live.order(&moved, []), &moved, FAKE_VOICE, false).unwrap();
        assert_eq!(
            regrouped,
            names("missing.plugin,hc-fake-voice,hc-fake-voice.deafen,hc-fake-voice.mute")
        );
    }

    #[test]
    fn preview_follows_selection_and_trims_unloaded_entries() {
        let mounted = (0..40)
            .map(|index| format!("custom.button{index}"))
            .collect::<Vec<_>>();
        let inventory = Inventory::from_host(&mounted.join("\n"));
        let order = inventory.order(&names("unloaded.button, custom.button10"), []);
        let preview = inventory.preview_window(&order, Some("custom.button39"));
        assert_eq!(preview.total, 40);
        assert_eq!(preview.start, 36);
        assert_eq!(preview.buttons.as_slice(), &mounted[36..]);
        let first = inventory.preview_window(&order, Some("unloaded.button"));
        assert_eq!(first.start, 0);
        assert_eq!(
            first.buttons,
            names("custom.button10, custom.button0, custom.button1, custom.button2")
        );
        assert!(
            Inventory::from_host("")
                .preview_window(&order, None)
                .buttons
                .is_empty()
        );
    }

    #[test]
    fn preview_shows_individual_actions_for_groups_on_both_hosts() {
        let saved = names("hc-halo-clips.record, hc-halo-clips, custom.action");
        let legacy = Inventory::default().preview_window(&saved, Some(HALO_CLIPS));
        assert_eq!(
            legacy.buttons,
            names("hc-halo-clips.record, hc-halo-clips.clip, custom.action"),
        );

        let inventory = Inventory::from_host("custom.action\nhc-halo-clips.record");
        let order = inventory.order(&saved, []);
        let moved = reorder_buttons(order, &saved, "hc-halo-clips.record", false).unwrap();
        let preview = inventory.preview_window(&inventory.order(&moved, []), Some(HALO_CLIPS));
        assert_eq!(
            preview.buttons,
            names("custom.action, hc-halo-clips.record")
        );
    }

    #[test]
    fn preview_colours_apply_dirty_values_and_inherit_after_reset() {
        const ACTION: &str = "hc-fake-voice.mute";
        let saved = button_colours("hc-fake-voice=#abc, hc-fake-voice.mute=#123");
        let mut edits = ButtonColours::from([(ACTION.to_owned(), " #def ".to_owned())]);
        let sample = |edits: &ButtonColours| {
            button_colour_sample(ACTION, &saved, Some(edits), ColourSample::Rgb(0xFF_FFFF))
        };
        assert_eq!(sample(&edits), ColourSample::Rgb(0xDD_EEFF));
        edits.insert(ACTION.to_owned(), String::new());
        assert_eq!(sample(&edits), ColourSample::Rgb(0xAA_BBCC));
        edits.insert(FAKE_VOICE.to_owned(), String::new());
        assert_eq!(sample(&edits), ColourSample::Rgb(0xFF_FFFF));
        edits.insert(ACTION.to_owned(), "#abcd".to_owned());
        assert_eq!(sample(&edits), ColourSample::Invalid);
        assert_eq!(
            button_colour_sample(ACTION, &saved, None, ColourSample::Default),
            ColourSample::Rgb(0x11_2233),
        );
    }

    #[test]
    fn clip_and_record_keep_inherited_visibility_until_one_is_restored() {
        let mut hidden = names(HALO_CLIPS);
        toggle_button(&mut hidden, "hc-halo-clips.record");
        assert_eq!(hidden, names("hc-halo-clips.clip"));
        assert_eq!(button_label("hc-halo-clips.record"), "Record");
    }

    #[test]
    fn mounted_group_moves_even_without_saved_order() {
        let live = Inventory::from_host("hc-fake-voice.deafen\nhc-fake-voice.mute\nthird.party");
        let moved = reorder_buttons(live.order(&[], []), &[], FAKE_VOICE, false).unwrap();
        assert_eq!(
            moved,
            names("third.party,hc-fake-voice,hc-fake-voice.deafen,hc-fake-voice.mute")
        );
        assert_eq!(
            live.order(&moved, []),
            names("third.party,hc-fake-voice.deafen,hc-fake-voice.mute")
        );
    }

    #[test]
    fn colours_take_opacity_and_reject_invalid_hex() {
        assert_eq!(argb("#1e1e2e", 25.0), Some(0x401E_1E2E));
        assert_eq!(argb("#fff", 100.0), Some(0xFFFF_FFFF));
        assert_eq!(argb("#5865f2", 100.0), Some(0xFF58_65F2));
        assert_eq!(argb("var(--x)", 100.0), None);
        assert_eq!(argb("#+ab", 100.0), None);
    }

    #[test]
    fn lists_keep_custom_ids_and_first_occurrence() {
        let order = names("third-party, hc-panel-layout,\n, custom, third-party");
        assert_eq!(order, ["third-party", "hc-panel-layout", "custom"]);
        assert_eq!(
            merge_names([order, names("custom, another-plugin")]),
            ["third-party", "hc-panel-layout", "custom", "another-plugin"],
        );
        assert!(valid_plugin_id("An-owner.2_custom"));
        assert!(!valid_plugin_id("a, b"));
        assert!(!valid_plugin_id("custom..action"));
        assert!(!valid_plugin_id("_12-"));
        assert!(!valid_plugin_id(&"a".repeat(MAX_BUTTON_ID_LEN + 1)));
    }

    #[test]
    fn the_stereo_alias_keeps_its_first_saved_position() {
        assert_eq!(
            names("first, hc-stereo-mode, another, hc-stereo-loader"),
            ["first", "hc-stereo-loader", "another"],
        );
        assert_eq!(
            names("hc-stereo-loader, fourth, hc-stereo-mode"),
            ["hc-stereo-loader", "fourth"]
        );
    }

    #[test]
    fn order_and_visibility_edits_keep_other_buttons() {
        let mut order = names("a, b, c");
        assert_eq!(move_button(&mut order, "a", true), None);
        assert_eq!(move_button(&mut order, "c", false), None);
        assert_eq!(move_button(&mut order, "missing", false), None);
        assert_eq!(move_button(&mut order, "b", true), Some(2));
        assert_eq!(move_button(&mut order, "c", true), Some(3));
        assert_eq!(order, ["b", "c", "a"]);
        let mut hidden = names("a");
        toggle_button(&mut hidden, "b");
        toggle_button(&mut hidden, "a");
        assert_eq!(hidden, ["b"]);
    }

    #[test]
    fn provider_picker_adds_unsaved_and_hidden_only_buttons_once() {
        let saved = names("custom.order, hc-stereo-mode, hc-panel-layout, hc-stereo-loader");
        let order = button_order(
            &saved,
            names(
                "custom.hidden, hc-fake-voice.camera, hc-mute-alert, custom.hidden, custom.colour, \
             hc-fake-voice.mute, hc-better-user-tools.radar",
            ),
        );
        let picker = editable_buttons(&order);
        assert!(picker.starts_with(&saved));
        let known = PROVIDERS
            .iter()
            .chain(BUTTON_GROUPS.iter().flat_map(|&(_, members)| members));
        assert_eq!(picker.len(), known.clone().count() + 3);
        for &(id, label) in known {
            assert_eq!(
                picker.iter().filter(|entry| *entry == id).count(),
                1,
                "{id}"
            );
            assert_ne!(button_label(id), id);
            assert_eq!(button_label(id), label);
        }
        assert!(picker.contains(&"custom.hidden".to_owned()));
        assert!(picker.contains(&"custom.colour".to_owned()));
        assert_eq!(button_label("custom.hidden"), "custom.hidden");
        for &(owner, members) in BUTTON_GROUPS {
            let group = picker.iter().position(|id| id == owner).unwrap();
            assert!(
                picker[group + 1..]
                    .iter()
                    .map(String::as_str)
                    .take(members.len())
                    .eq(members.iter().map(|&(id, _)| id))
            );
        }
    }

    #[test]
    fn editing_a_partial_order_only_adds_groups_with_members() {
        assert!(editable_buttons(&[]).is_empty());
        let custom = names("one.custom, another.custom");
        assert_eq!(editable_buttons(&custom), custom);
        let tools = names("custom, hc-better-user-tools.mic");
        assert_eq!(
            editable_buttons(&tools),
            ["custom", BETTER_USER_TOOLS, "hc-better-user-tools.mic"]
        );
    }

    #[test]
    fn moving_one_fake_button_keeps_its_siblings_and_custom_order() {
        let saved = names("custom.start, hc-fake-voice, custom.end");
        let order = button_order(&saved, []);
        let moved = reorder_buttons(order, &saved, "hc-fake-voice.deafen", true).unwrap();
        assert_eq!(
            moved,
            [
                "custom.start",
                FAKE_VOICE,
                "hc-fake-voice.deafen",
                "hc-fake-voice.mute",
                "hc-fake-voice.camera",
                "hc-fake-voice.stream",
                "hc-fake-voice.game",
                "hc-fake-voice.menu",
                "custom.end",
            ]
        );
        let order = button_order(&moved, []);
        let moved = reorder_buttons(order, &moved, "hc-fake-voice.deafen", true).unwrap();
        assert_eq!(
            &expand_group(&moved, FAKE_VOICE, FAKE_VOICE_BUTTONS)[..3],
            ["hc-fake-voice.deafen", "custom.start", "hc-fake-voice.mute",]
        );
        assert_eq!(editable_buttons(&moved).len(), moved.len());
    }

    #[test]
    fn moving_the_whole_group_keeps_the_existing_button_order() {
        let legacy = names("custom.start, hc-fake-voice, custom.end");
        let order = button_order(&legacy, []);
        assert_eq!(
            reorder_buttons(order, &legacy, FAKE_VOICE, false).unwrap(),
            ["custom.start", "custom.end", FAKE_VOICE,]
        );

        let saved = names("hc-fake-voice.deafen, custom.start, hc-fake-voice, custom.end");
        let order = button_order(&saved, []);
        let moved = reorder_buttons(order, &saved, FAKE_VOICE, false).unwrap();
        let buttons = expand_group(&moved, FAKE_VOICE, FAKE_VOICE_BUTTONS);
        assert_eq!(
            &buttons[..3],
            ["custom.start", "hc-fake-voice.deafen", "hc-fake-voice.mute"]
        );
        assert_eq!(buttons.last().map(String::as_str), Some("custom.end"));
        assert!(moved.contains(&FAKE_VOICE.to_owned()));
    }

    #[test]
    fn changing_one_position_keeps_other_actions_and_resets_to_the_group() {
        let mut slots = Positions::default();
        assert!(slots.set("custom", Placement::Above));
        assert!(slots.set(BETTER_USER_TOOLS, Placement::Beside));
        assert!(slots.set("hc-better-user-tools.radar", Placement::Above));
        assert_eq!(
            slots.effective("hc-better-user-tools.mic"),
            Placement::Beside
        );
        assert_eq!(
            slots.effective("hc-better-user-tools.radar"),
            Placement::Above
        );
        assert_eq!(slots.get(BETTER_USER_TOOLS), Placement::Mixed);
        assert!(slots.set("hc-better-user-tools.radar", Placement::Inherit));
        assert_eq!(slots.get(BETTER_USER_TOOLS), Placement::Beside);
        assert_eq!(
            slots.effective("hc-better-user-tools.radar"),
            Placement::Beside
        );
        assert!(slots.set("hc-better-user-tools.mic", Placement::Above));
        assert!(slots.set(BETTER_USER_TOOLS, Placement::Inherit));
        assert_eq!(
            slots.effective("hc-better-user-tools.mic"),
            Placement::Inherit
        );
        assert_eq!(slots.above, ["custom"]);
        assert!(slots.beside.is_empty());
    }

    #[test]
    fn invalid_positions_do_not_discard_existing_choices() {
        let mut slots = Positions {
            beside: vec!["custom".into()],
            above: (0..128).map(|i| format!("mod-{i}")).collect(),
        };
        assert!(!slots.set("custom", Placement::Above));
        assert!(!slots.set("invalid name", Placement::Beside));
        assert!(!slots.set("custom", Placement::Mixed));
        assert_eq!(slots.beside, ["custom"]);
        assert_eq!(slots.above.len(), 128);
    }

    #[test]
    fn toggling_an_inherited_assignment_changes_only_the_selected_fake_button() {
        let mut assignments = names("custom.on, hc-fake-voice, hc-fake-voice.mute, custom.other");
        assert!(assigned(&assignments, "hc-fake-voice.deafen"));
        toggle_button(&mut assignments, "hc-fake-voice.deafen");
        assert!(!assigned(&assignments, "hc-fake-voice.deafen"));
        assert!(!assigned(&assignments, FAKE_VOICE));
        assert!(
            FAKE_VOICE_BUTTONS
                .iter()
                .filter(|&&(id, _)| id != "hc-fake-voice.deafen")
                .all(|&(id, _)| assignments.iter().filter(|entry| *entry == id).count() == 1)
        );

        toggle_button(&mut assignments, "hc-fake-voice.deafen");
        assert!(assigned(&assignments, FAKE_VOICE));
        toggle_button(&mut assignments, FAKE_VOICE);
        assert_eq!(assignments, ["custom.on", "custom.other"]);
        toggle_button(&mut assignments, FAKE_VOICE);
        assert!(
            FAKE_VOICE_BUTTONS
                .iter()
                .all(|&(id, _)| assigned(&assignments, id))
        );
        toggle_button(&mut assignments, FAKE_VOICE);
        assert_eq!(assignments, ["custom.on", "custom.other"]);
    }

    #[test]
    fn better_user_tools_individual_order_preserves_both_legacy_groups() {
        const MIC: &str = "hc-better-user-tools.mic";
        const RADAR: &str = "hc-better-user-tools.radar";
        let saved = names("custom.start, hc-fake-voice, hc-better-user-tools, custom.end");
        let order = button_order(&saved, []);
        let moved = reorder_buttons(order, &saved, RADAR, true).unwrap();
        assert_eq!(
            moved,
            [
                "custom.start",
                FAKE_VOICE,
                BETTER_USER_TOOLS,
                RADAR,
                MIC,
                "custom.end"
            ]
        );

        let order = button_order(&moved, []);
        let moved = reorder_buttons(order, &moved, BETTER_USER_TOOLS, false).unwrap();
        assert_eq!(
            moved,
            [
                "custom.start",
                FAKE_VOICE,
                "custom.end",
                BETTER_USER_TOOLS,
                RADAR,
                MIC
            ]
        );
    }

    #[test]
    fn better_user_tools_sibling_can_opt_out_of_legacy_assignment() {
        const MIC: &str = "hc-better-user-tools.mic";
        const RADAR: &str = "hc-better-user-tools.radar";
        let mut entries = names("hc-fake-voice, hc-better-user-tools, hc-better-user-tools.mic");
        assert!(assigned(&entries, MIC));
        assert!(assigned(&entries, RADAR));
        toggle_button(&mut entries, RADAR);
        assert_eq!(entries, [FAKE_VOICE, MIC]);
        assert!(assigned(&entries, MIC));
        assert!(!assigned(&entries, RADAR));
        toggle_button(&mut entries, BETTER_USER_TOOLS);
        assert!(assigned(&entries, RADAR));
        toggle_button(&mut entries, BETTER_USER_TOOLS);
        assert_eq!(entries, [FAKE_VOICE]);
    }

    #[test]
    fn button_colours_keep_first_valid_entry_and_normalise_the_stereo_alias() {
        let saved = "hc-fake-voice.mute=#abcd, hc-fake-voice.mute = #abc,\n\
                   hc-fake-voice.mute=#123, hc-fake-voice.deafen=#128aed, \
                   hc-stereo-mode=#DEF, hc-stereo-loader=#fff, \
                   custom..action=#fff, custom+button=#fff, bad=blue";
        let colours = button_colours(saved);
        assert_eq!(colours.len(), 3);
        assert_eq!(colours["hc-fake-voice.mute"], "#abc");
        assert_eq!(colours["hc-fake-voice.deafen"], "#128aed");
        assert_eq!(colours["hc-stereo-loader"], "#DEF");
    }

    #[test]
    fn clearing_one_button_colour_preserves_the_other_entries() {
        let edits = ButtonColours::from([
            ("hc-better-user-tools.mic".to_owned(), String::new()),
            ("hc-better-user-tools.radar".to_owned(), " #abc ".to_owned()),
        ]);
        let saved = "hc-better-user-tools.mic=#456, hc-fake-voice.mute=#123456";
        let updated = edited_button_colours(saved, &edits).unwrap();
        assert_eq!(
            updated,
            "hc-better-user-tools.radar=#abc, hc-fake-voice.mute=#123456"
        );
        let invalid = ButtonColours::from([("custom.action".to_owned(), "#abcd".to_owned())]);
        assert_eq!(
            edited_button_colours(saved, &invalid),
            Err(ButtonColourError::InvalidColour("custom.action")),
        );
    }

    #[test]
    fn button_colour_lists_are_bounded() {
        let full: Vec<_> = (0..MAX_BUTTON_COLOURS)
            .map(|index| format!("custom.button{index}=#abc"))
            .collect();
        let saved = full.join(", ");
        let edits = ButtonColours::from([("custom.extra".to_owned(), "#123".to_owned())]);
        assert_eq!(button_colours(&saved).len(), MAX_BUTTON_COLOURS);
        assert_eq!(
            edited_button_colours(&saved, &edits),
            Err(ButtonColourError::TooMany),
        );
        assert!(
            !button_colours(&format!("{saved}, custom.extra=#123")).contains_key("custom.extra")
        );
        assert!(button_colours(&"a".repeat(MAX_BUTTON_COLOUR_LIST_LEN + 1)).is_empty());
    }

    #[test]
    fn narrow_boxes_keep_even_padding_and_bounded_corners() {
        assert_eq!(fit_box(24.0, 28.0), 36.0);
        assert_eq!(fit_box(34.0, 22.0), 34.0);
        assert_eq!(bounded(f64::NAN, 24.0, 48.0, 34.0), 34.0);
        assert_eq!(bounded(-3.0, 0.0, 12.0, 10.0), 0.0);
        assert_eq!(bounded(1.0e9, 0.0, 12.0, 10.0), 12.0);
        assert_eq!(radius("pill", 8.0, 48.0), Some(24.0));
        assert_eq!(radius("square", 8.0, 48.0), Some(2.0));
        assert_eq!(radius("filled", 24.0, 24.0), Some(12.0));
    }

    #[test]
    fn old_layout_and_hover_values_have_native_meanings() {
        assert_eq!(above("all_top"), Some(true));
        assert_eq!(above("split_grid2"), Some(true));
        assert_eq!(above("default"), Some(false));
        assert!(filled("filled"));
        assert!(!filled("outlined"));
        assert_eq!(hover("glow", "#89b4fa"), Some(0x5989_B4FA));
        assert_eq!(hover("scale", "#89b4fa"), Some(0x5989_B4FA));
        assert_eq!(hover("default", "#89b4fa"), None);
        assert_eq!(hover("none", "#89b4fa"), Some(0));
    }
}
