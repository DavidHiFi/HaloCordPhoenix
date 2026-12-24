use std::collections::BTreeMap;

use crate::{
    logic,
    sunbird::plugin::{
        settings::{self, Choice, Kind, Select, Spec, SwitchSpec, Value},
        ui::AccountLayout,
    },
};

pub const EDIT: &str = "editPanelLayout";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Field {
    Position,
    ButtonSize,
    IconSize,
    Gap,
    Chevrons,
    Style,
    Radius,
    Fill,
    Hover,
    Glow,
    Panel,
    PanelOpacity,
    Active,
    Order,
    Hidden,
    Colourful,
    ButtonActiveColours,
    ButtonInactiveColours,
    PluginsCollapsed,
    Shortcuts,
    Beside,
    Above,
}

type Choices = &'static [(&'static str, &'static str)];

#[derive(Clone, Copy)]
pub enum Control {
    Choice(Choices, &'static str),
    Number(f64, f64, f64),
    Colour(&'static str),
    Switch(bool),
    Names(&'static str),
}

struct Setting(
    Field,
    &'static str,
    &'static str,
    Option<&'static str>,
    Control,
);

use Control::{Colour, Names, Number, Switch};
use Field as F;

const FIELDS: &[Setting] = &[
    Setting(
        F::Position,
        "userPanelLayout",
        "Button position",
        Some("Discord’s own buttons stay in the account row"),
        Control::Choice(
            &[
                ("default", "Beside account"),
                ("all_top", "All plugin buttons above account"),
                ("split_row", "Plugin buttons above account (row)"),
                ("split_grid2", "Plugin buttons above account (2 columns)"),
                ("split_grid3", "Plugin buttons above account (3 columns)"),
                ("split_grid4", "Plugin buttons above account (4 columns)"),
                ("grid2", "2-column grid"),
                ("grid3", "3-column grid"),
                ("vertical", "Vertical stack"),
                ("hidden", "Hide plugin buttons"),
            ],
            "all_top",
        ),
    ),
    Setting(
        F::ButtonSize,
        "buttonContainerSize",
        "Minimum button box size",
        Some("24 to 48 px"),
        Number(24.0, 48.0, 34.0),
    ),
    Setting(
        F::IconSize,
        "iconSize",
        "Icon size",
        Some("12 to 28 px"),
        Number(12.0, 28.0, 22.0),
    ),
    Setting(
        F::Gap,
        "buttonGap",
        "Gap between buttons",
        Some("0 to 12 px"),
        Number(0.0, 12.0, 10.0),
    ),
    Setting(
        F::Chevrons,
        "hideChevrons",
        "Hide mic and headset arrows",
        None,
        Switch(true),
    ),
    Setting(
        F::Style,
        "buttonStyle",
        "Button shape",
        None,
        Control::Choice(
            &[
                ("default", "No fill"),
                ("filled", "Rounded"),
                ("pill", "Round"),
                ("square", "Square"),
                ("outlined", "No fill (saved outline)"),
                ("outlineold", "No fill (saved old outline)"),
            ],
            "filled",
        ),
    ),
    Setting(
        F::Radius,
        "buttonRadius",
        "Rounded corners",
        Some("0 uses the default"),
        Number(0.0, 24.0, 8.0),
    ),
    Setting(
        F::Fill,
        "buttonColor",
        "Button fill",
        None,
        Colour("#313244"),
    ),
    Setting(
        F::Hover,
        "hoverEffect",
        "Button hover",
        None,
        Control::Choice(
            &[
                ("default", "Theme"),
                ("glow", "Custom colour"),
                ("none", "Off"),
                ("scale", "Custom colour (saved scale)"),
                ("bright", "Custom colour (saved bright)"),
            ],
            "glow",
        ),
    ),
    Setting(
        F::Glow,
        "glowColor",
        "Hover colour",
        None,
        Colour("#89B4FA"),
    ),
    Setting(
        F::Panel,
        "panelBackgroundColor",
        "Panel background",
        Some("Leave empty to use the theme"),
        Colour("#1e1e2e"),
    ),
    Setting(
        F::PanelOpacity,
        "panelBackgroundOpacity",
        "Panel background opacity",
        Some("0 to 100%"),
        Number(0.0, 100.0, 25.0),
    ),
    Setting(
        F::Active,
        "activeColor",
        "Active button colour",
        None,
        Colour("#5865f2"),
    ),
    Setting(
        F::Order,
        "buttonOrder",
        "Button order",
        Some("Button or plugin IDs separated by commas"),
        Names(
            "game-activity-toggle, hc-random-voice, hc-force-mono, hc-lyrics-status, hc-solo-audio, \
          hc-stereo-loader, hc-follow-user, hc-fake-voice, hc-better-user-tools, hc-stereo-guard, \
          hc-mic-spam-guard, hc-panel-layout",
        ),
    ),
    Setting(
        F::Hidden,
        "hiddenButtons",
        "Hidden buttons",
        Some("Button or plugin IDs separated by commas"),
        Names("hc-anti-move"),
    ),
    Setting(
        F::Colourful,
        "colorfulButtons",
        "Buttons that use the active colour",
        Some("Button or plugin IDs separated by commas"),
        Names(
            "hc-better-user-tools, hc-follow-user, hc-stereo-loader, hc-force-mono, hc-solo-audio, \
          hc-anti-move",
        ),
    ),
    Setting(
        F::ButtonActiveColours,
        "buttonActiveColors",
        "Individual active colours",
        Some("Comma-separated entries such as hc-fake-voice.mute=#abc"),
        Names(""),
    ),
    Setting(
        F::ButtonInactiveColours,
        "buttonInactiveColors",
        "Individual inactive colours",
        Some("Comma-separated entries such as hc-fake-voice.mute=#abc"),
        Names(""),
    ),
    Setting(
        F::PluginsCollapsed,
        "pluginsCollapsed",
        "Collapse plugin drawer",
        Some("Applies to split layouts with plugin buttons above the account"),
        Switch(false),
    ),
    Setting(
        F::Shortcuts,
        "buttonShortcuts",
        "Button shortcuts",
        Some("Use Edit panel layout to choose a shortcut for each button."),
        Names(""),
    ),
    Setting(
        F::Beside,
        "inlineButtons",
        "Buttons beside your account",
        Some("Use Edit panel layout to move buttons in split layouts."),
        Names(""),
    ),
    Setting(
        F::Above,
        "aboveButtons",
        "Buttons above your account",
        Some("Use Edit panel layout to move buttons in split layouts."),
        Names(""),
    ),
];

impl Field {
    fn setting(self) -> &'static Setting {
        &FIELDS[self as usize]
    }

    pub fn key(self) -> &'static str {
        self.setting().1
    }

    pub fn title(self) -> &'static str {
        self.setting().2
    }

    pub fn control(self) -> Control {
        self.setting().4
    }

    pub fn from_tag(tag: u32) -> Option<Self> {
        FIELDS.get(tag as usize).map(|setting| setting.0)
    }

    pub fn value(self, draft: &Draft) -> Value {
        match draft
            .get(&self)
            .cloned()
            .unwrap_or_else(|| settings::get(self.key()))
        {
            Value::None => self.control().default_value(),
            value => value,
        }
    }

    pub fn text(self, draft: &Draft) -> String {
        match self.value(draft) {
            Value::Text(text) => text,
            _ => String::new(),
        }
    }

    pub fn number(self, draft: &Draft) -> f64 {
        let Number(min, max, default) = self.control() else {
            unreachable!("only numeric options are read as numbers");
        };
        match self.value(draft) {
            Value::Number(value) => logic::bounded(value, min, max, default),
            _ => default,
        }
    }

    pub fn on(self, draft: &Draft) -> bool {
        matches!(self.value(draft), Value::Switch(true))
    }

    pub fn names(self, draft: &Draft) -> Vec<String> {
        logic::names(&self.text(draft))
    }
}

impl Control {
    fn default_value(self) -> Value {
        match self {
            Self::Choice(_, value) | Colour(value) | Names(value) => Value::Text(value.to_owned()),
            Number(_, _, value) => Value::Number(value),
            Switch(on) => Value::Switch(on),
        }
    }

    fn kind(self) -> Kind {
        match self {
            Self::Choice(choices, default) => Kind::Select(Select {
                options: choices
                    .iter()
                    .map(|(value, label)| Choice {
                        value: (*value).to_owned(),
                        label: (*label).to_owned(),
                    })
                    .collect(),
                default: default.to_owned(),
            }),
            Number(_, _, value) => Kind::Number(value),
            Colour(value) | Names(value) => Kind::Text(value.to_owned()),
            Switch(on) => Kind::Switch(SwitchSpec {
                default: on,
                holds: None,
            }),
        }
    }
}

pub type Draft = BTreeMap<Field, Value>;

pub fn has_drawer(draft: &Draft) -> bool {
    matches!(
        F::Position.text(draft).as_str(),
        "split_row" | "split_grid2" | "split_grid3" | "split_grid4"
    )
}

fn fields(include_drawer: bool) -> impl Iterator<Item = &'static Setting> {
    FIELDS
        .iter()
        .filter(move |setting| include_drawer || setting.0 != F::PluginsCollapsed)
}

pub fn shortcut_choices() -> Vec<String> {
    shortcut_list("panelShortcutChoices")
}

pub fn supports_placement() -> bool {
    matches!(settings::get("panelButtonPlacement"), Value::Switch(true))
}

pub fn taken_shortcuts() -> Vec<String> {
    shortcut_list("panelShortcutConflicts")
}

fn shortcut_list(key: &str) -> Vec<String> {
    match settings::get(key) {
        Value::Text(keys) => keys
            .lines()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

pub fn define(include_drawer: bool) {
    let mut specs = vec![Spec {
        key: EDIT.to_owned(),
        title: "Edit panel layout".to_owned(),
        description: None,
        kind: Kind::Button(None),
    }];
    let shortcuts = !shortcut_choices().is_empty();
    let placement = supports_placement();
    specs.extend(
        fields(include_drawer)
            .filter(|setting| shortcuts || setting.0 != F::Shortcuts)
            .filter(|setting| placement || !matches!(setting.0, F::Beside | F::Above))
            .map(|setting| Spec {
                key: setting.0.key().to_owned(),
                title: setting.0.title().to_owned(),
                description: setting.3.map(str::to_owned),
                kind: setting.4.kind(),
            }),
    );
    settings::define(&specs);
}

pub fn reset(include_drawer: bool) -> Draft {
    fields(include_drawer)
        .map(|setting| (setting.0, Value::None))
        .collect()
}

pub fn layout(draft: &Draft) -> AccountLayout {
    let style = F::Style.text(draft);
    let hover = F::Hover.text(draft);
    let icon = F::IconSize.number(draft) as f32;
    let button = logic::fit_box(F::ButtonSize.number(draft) as f32, icon);
    let radius = F::Radius.number(draft) as f32;
    let colour = |field: Field| logic::argb(&field.text(draft), 100.0);
    AccountLayout {
        above: logic::above(&F::Position.text(draft)),
        hidden: F::Hidden.names(draft),
        order: F::Order.names(draft),
        icon_size: Some(icon),
        button_size: Some(button),
        gap: Some(F::Gap.number(draft) as f32),
        radius: logic::radius(&style, radius, button),
        fill: logic::filled(&style).then(|| colour(F::Fill)).flatten(),
        active_fill: colour(F::Active),
        colorful: F::Colourful.names(draft),
        hover: logic::hover(&hover, &F::Glow.text(draft)),
        hide_chevrons: Some(F::Chevrons.on(draft)),
        panel_background: logic::argb(&F::Panel.text(draft), F::PanelOpacity.number(draft)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reset_uses_the_released_plugin_defaults() {
        let defaults = reset(true);
        let config = layout(&defaults);
        assert_eq!(defaults.len(), 22);
        assert_eq!(F::Shortcuts.text(&defaults), "");
        assert!(F::Beside.names(&defaults).is_empty());
        assert!(F::Above.names(&defaults).is_empty());
        assert_eq!(F::ButtonActiveColours.text(&defaults), "");
        assert_eq!(F::ButtonInactiveColours.text(&defaults), "");
        assert_eq!(config.above, Some(true));
        assert_eq!(config.button_size, Some(34.0));
        assert_eq!(config.icon_size, Some(22.0));
        assert_eq!(config.gap, Some(10.0));
        assert_eq!(config.radius, Some(8.0));
        assert_eq!(config.hidden, ["hc-anti-move"]);
        assert_eq!(
            config.order.last().map(String::as_str),
            Some("hc-panel-layout")
        );
        assert_eq!(config.panel_background, Some(0x401E_1E2E));
        assert_eq!(config.hide_chevrons, Some(true));
    }

    #[test]
    fn drawer_uses_the_original_setting_and_resets_open() {
        let mut draft = reset(true);
        let field = F::PluginsCollapsed;
        assert_eq!(field.key(), "pluginsCollapsed");
        assert!(Field::from_tag(field as u32) == Some(field));
        assert!(!field.on(&draft));
        assert!(!reset(false).contains_key(&field));
        assert!(!fields(false).any(|setting| setting.0 == field));

        draft.insert(field, Value::Switch(true));
        assert!(field.on(&draft));

        for position in ["split_row", "split_grid2", "split_grid3", "split_grid4"] {
            draft.insert(F::Position, Value::Text(position.to_owned()));
            assert!(has_drawer(&draft), "{position}");
        }
        for position in [
            "default",
            "all_top",
            "grid2",
            "grid3",
            "vertical",
            "hidden",
            "split_future",
        ] {
            draft.insert(F::Position, Value::Text(position.to_owned()));
            assert!(!has_drawer(&draft), "{position}");
            assert!(field.on(&draft), "{position}");
        }
        assert!(!field.on(&reset(true)));
    }

    #[test]
    fn native_host_payload_reflects_edits_and_keeps_custom_ids() {
        let mut draft = reset(true);
        for (field, value) in [
            (F::Position, Value::Text("default".to_owned())),
            (F::ButtonSize, Value::Number(24.0)),
            (F::IconSize, Value::Number(28.0)),
            (F::Gap, Value::Number(6.0)),
            (F::Style, Value::Text("pill".to_owned())),
            (
                F::Order,
                Value::Text(
                    "custom-inside, hc-stereo-mode, hc-panel-layout, hc-stereo-loader".to_owned(),
                ),
            ),
            (
                F::Hidden,
                Value::Text("custom-hidden, hc-stereo-mode, hc-stereo-loader".to_owned()),
            ),
            (
                F::Colourful,
                Value::Text("hc-stereo-mode, custom-inside, hc-stereo-loader".to_owned()),
            ),
            (F::Hover, Value::Text("none".to_owned())),
            (F::Chevrons, Value::Switch(false)),
        ] {
            draft.insert(field, value);
        }
        let config = layout(&draft);
        assert_eq!(config.above, Some(false));
        assert_eq!(config.icon_size, Some(28.0));
        assert_eq!(config.button_size, Some(36.0));
        assert_eq!(config.gap, Some(6.0));
        assert_eq!(config.radius, Some(18.0));
        assert_eq!(
            config.order,
            ["custom-inside", "hc-stereo-loader", "hc-panel-layout"]
        );
        assert_eq!(config.hidden, ["custom-hidden", "hc-stereo-loader"]);
        assert_eq!(config.colorful, ["hc-stereo-loader", "custom-inside"]);
        assert_eq!(config.hover, Some(0));
        assert_eq!(config.hide_chevrons, Some(false));
    }

    #[test]
    fn native_host_payload_preserves_individual_and_legacy_group_ids() {
        let mut draft = reset(true);
        for (field, ids) in [
            (
                F::Order,
                "custom.order, hc-fake-voice, hc-fake-voice.camera, hc-fake-voice.camera, \
             hc-better-user-tools, hc-better-user-tools.radar",
            ),
            (
                F::Hidden,
                "custom.hidden, hc-fake-voice.mute, hc-better-user-tools.mic",
            ),
            (
                F::Colourful,
                "custom.colour, hc-fake-voice, hc-fake-voice.menu, hc-better-user-tools",
            ),
        ] {
            draft.insert(field, Value::Text(ids.to_owned()));
        }
        let config = layout(&draft);
        assert_eq!(
            config.order,
            [
                "custom.order",
                "hc-fake-voice",
                "hc-fake-voice.camera",
                "hc-better-user-tools",
                "hc-better-user-tools.radar"
            ]
        );
        assert_eq!(
            config.hidden,
            [
                "custom.hidden",
                "hc-fake-voice.mute",
                "hc-better-user-tools.mic"
            ]
        );
        assert_eq!(
            config.colorful,
            [
                "custom.colour",
                "hc-fake-voice",
                "hc-fake-voice.menu",
                "hc-better-user-tools"
            ]
        );
    }
}
