//! Native panel editor and its unsaved changes.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

use crate::{
    UiEvent, drawer,
    logic::{self, ColourSample, Inventory, Placement, Positions},
    options::{Control, Draft, Field, has_drawer, reset},
    sunbird::plugin::{
        settings::{self, Value},
        ui::{
            Align, Button, ButtonStyle, Component, Dialog, DialogSize, Input, InputStyle, Mounted,
            Node, Scroll, Select, SelectEntry, Slider, Space, Stack, Text, TextStyle, Toggle,
            UiError, open_dialog, toast,
        },
    },
};

const ROOT: u32 = 32;
const SELECT: u32 = 33;
const EARLIER: u32 = 34;
const LATER: u32 = 35;
const HIDE: u32 = 36;
const COLOUR: u32 = 37;
const PLUGIN_ID: u32 = 38;
const ADD: u32 = 39;
const RESET: u32 = 40;
const CANCEL: u32 = 41;
const SAVE: u32 = 42;
const ACTIVE_COLOUR: u32 = 43;
const INACTIVE_COLOUR: u32 = 44;
const RESET_ACTIVE_COLOUR: u32 = 45;
const RESET_INACTIVE_COLOUR: u32 = 46;
const SHORTCUT: u32 = 47;
const PLACEMENT: u32 = 48;
const UNDO: u32 = 49;
const REVERT: u32 = 50;
const CLEAR_KEY: &str = "none";

type ColourEdits = BTreeMap<Field, logic::ButtonColours>;

thread_local! {
   static EDITOR: RefCell<Option<Editor>> = const { RefCell::new(None) };
   static NEXT: Cell<u32> = const { Cell::new(64) };
}

struct Editor {
    _mounted: Mounted,
    scope: u32,
    root: Node,
    footer: Node,
    inventory: Inventory,
    saved: Draft,
    edit: Changes,
    before_reset: Option<Changes>,
    body: Body,
}

#[derive(Clone, Default)]
struct Changes {
    draft: Draft,
    selected: Option<String>,
    plugin_id: String,
    colour_edits: ColourEdits,
}

impl Changes {
    fn new(inventory: &Inventory, draft: Draft) -> Self {
        Self {
            selected: editable_buttons(inventory, &draft).into_iter().next(),
            draft,
            ..Self::default()
        }
    }

    fn prepare_save(&self, saved: &Draft) -> Result<Draft, String> {
        if !self.plugin_id.trim().is_empty() {
            return Err("Choose Add button or clear the custom button ID before saving.".into());
        }
        let mut draft = self.draft.clone();
        apply_colour_edits(&mut draft, &self.colour_edits)?;
        draft.retain(|key, value| saved.get(key).is_none_or(|old| !same_value(old, value)));
        for (field, value) in &draft {
            if let (Control::Colour(_), Value::Text(text)) = (field.control(), value)
                && !text.trim().is_empty()
                && logic::argb(text, 100.0).is_none()
            {
                return Err(format!(
                    "{} needs a hex colour such as #89b4fa.",
                    field.title()
                ));
            }
        }
        Ok(draft)
    }
}

fn same_value(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::None, Value::None) => true,
        (Value::Number(a), Value::Number(b)) => a.to_bits() == b.to_bits(),
        (Value::Switch(a), Value::Switch(b)) => a == b,
        (Value::Text(a), Value::Text(b)) => a == b,
        _ => false,
    }
}

fn snapshot() -> Draft {
    reset(true)
        .into_keys()
        .map(|field| (field, settings::get(field.key())))
        .collect()
}

fn next_scope() -> u32 {
    NEXT.with(|next| {
        let scope = next.get();
        next.set(scope.checked_add(64).unwrap_or(64));
        scope
    })
}

// A queued event names the controls it came from, even after an A → B → A
// selection, a reset, or reopening a dialog with the same title.
fn resolve_tag(raw: u32, dialog: u32, body: u32, buttons: u32) -> Option<u32> {
    let tag = raw % 64;
    let expected = match tag {
        ROOT => dialog,
        EARLIER
        | LATER
        | HIDE
        | COLOUR
        | ACTIVE_COLOUR
        | INACTIVE_COLOUR
        | RESET_ACTIVE_COLOUR
        | RESET_INACTIVE_COLOUR
        | SHORTCUT
        | PLACEMENT => buttons,
        _ => body,
    };
    (raw - tag == expected).then_some(tag)
}

struct Body {
    scope: u32,
    node: Node,
    preview: Preview,
    select: Node,
    buttons: ButtonControls,
    plugin_id: Node,
    content: Node,
    drawer: Option<(Node, Node)>,
    actions: Node,
}

struct ButtonControls {
    scope: u32,
    node: Node,
    selected: Option<String>,
    earlier: Node,
    later: Node,
    hide: Node,
    colourful: Node,
    active_colour: Node,
    inactive_colour: Node,
    shortcut: Option<(Node, Vec<String>)>,
    placement: Option<Node>,
}

struct Preview {
    scroll: Node,
    content: Option<(PreviewModel, Node)>,
}

#[derive(Debug, PartialEq, Eq)]
struct PreviewModel {
    summary: String,
    rows: Vec<PreviewRow>,
}

#[derive(Debug, PartialEq, Eq)]
struct PreviewRow {
    label: String,
    hidden: bool,
    active: ColourSample,
    inactive: ColourSample,
}

fn stack(gap: Space, align: Align, wrap: bool) -> Stack {
    Stack { gap, align, wrap }
}

fn column(tag: u32) -> Result<Node, UiError> {
    Node::create(
        tag,
        &Component::Column(stack(Space::Sm, Align::Stretch, false)),
    )
}

fn row(tag: u32) -> Result<Node, UiError> {
    Node::create(tag, &Component::Row(stack(Space::Sm, Align::Start, true)))
}

fn text(parent: &Node, label: &str, style: TextStyle) -> Result<Node, UiError> {
    let node = Node::create(
        0,
        &Component::Text(Text {
            value: label.to_owned(),
            style,
            color: None,
        }),
    )?;
    parent.insert(&node, None);
    Ok(node)
}

fn button(label: &str, style: ButtonStyle, disabled: bool) -> Component {
    Component::Button(Button {
        label: label.to_owned(),
        style,
        disabled,
        icon: None,
        active: false,
    })
}

fn input(initial: String, placeholder: &str) -> Component {
    Component::Input(Input {
        initial,
        placeholder: placeholder.to_owned(),
        style: InputStyle::Plain,
        multiline: false,
    })
}

fn native_choice(field: Field, value: &str) -> &str {
    match (field, value) {
        (Field::Style, "outlined" | "outlineold") => "default",
        (Field::Hover, "bright" | "scale") => "glow",
        _ => value,
    }
}

fn control_value(field: Field, event: UiEvent) -> Option<Value> {
    match (field.control(), event) {
        (Control::Choice(choices, _), UiEvent::Input(value))
            if choices.iter().any(|(choice, _)| *choice == value) =>
        {
            Some(Value::Text(value))
        }
        (Control::Number(min, max, _), UiEvent::Input(value)) => {
            let value = value.parse::<f64>().ok()?;
            value
                .is_finite()
                .then(|| Value::Number(value.clamp(min, max)))
        }
        (Control::Colour(_), UiEvent::Input(value) | UiEvent::Submit(value)) => {
            Some(Value::Text(value))
        }
        (Control::Switch(_), UiEvent::Toggled(on)) => Some(Value::Switch(on)),
        _ => None,
    }
}

fn choice_picker(field: Field, value: &str) -> Select {
    let Control::Choice(choices, default) = field.control() else {
        unreachable!("only choice fields have a choice picker");
    };
    let selected = native_choice(field, value);
    let entries: Vec<_> = choices
        .iter()
        .filter(|(value, _)| native_choice(field, value) == *value)
        .map(|&(value, label)| SelectEntry {
            value: value.to_owned(),
            label: label.to_owned(),
        })
        .collect();
    let selected = if entries.iter().any(|entry| entry.value == selected) {
        selected
    } else {
        default
    };
    Select {
        entries,
        selected: Some(selected.to_owned()),
    }
}

fn toggle(field: Field, draft: &Draft) -> Component {
    Component::Toggle(Toggle {
        label: field.title().to_owned(),
        on: field.on(draft),
    })
}

fn insert_field(into: &Node, scope: u32, field: Field, draft: &Draft) -> Result<(), UiError> {
    let tag = scope + field as u32;
    let label = field.title();
    let node = match field.control() {
        Control::Choice(..) => {
            text(into, label, TextStyle::Label)?;
            Node::create_select(tag, &choice_picker(field, &field.text(draft)))?
        }
        Control::Number(min, max, _) => {
            let unit = if field == Field::PanelOpacity {
                "%"
            } else {
                "px"
            };
            text(into, &format!("{label} ({unit})"), TextStyle::Label)?;
            Node::create_slider(
                tag,
                &Slider {
                    min: min as f32,
                    max: max as f32,
                    step: 1.0,
                    value: field.number(draft) as f32,
                    marks: Vec::new(),
                },
            )?
        }
        Control::Colour(_) => {
            text(into, label, TextStyle::Label)?;
            Node::create(tag, &input(field.text(draft), "#rrggbb or empty"))?
        }
        Control::Switch(_) => Node::create(tag, &toggle(field, draft))?,
        Control::Names(_) => unreachable!("button lists are edited together"),
    };
    into.insert(&node, None);
    Ok(())
}

fn button_order(inventory: &Inventory, draft: &Draft, saved: &[String]) -> Vec<String> {
    let colour_ids = [Field::ButtonActiveColours, Field::ButtonInactiveColours]
        .into_iter()
        .flat_map(|field| logic::button_colours(&field.text(draft)).into_keys());
    let shortcuts = Field::Shortcuts.text(draft);
    let assigned = Field::Hidden
        .names(draft)
        .into_iter()
        .chain(Field::Colourful.names(draft))
        .chain(Field::Beside.names(draft))
        .chain(Field::Above.names(draft))
        .chain(shortcuts.split([',', '\n']).filter_map(|entry| {
            let id = entry.split_once('=')?.0.trim();
            logic::valid_plugin_id(id).then(|| logic::canonical_plugin_id(id).to_owned())
        }))
        .chain(colour_ids);
    inventory.order(saved, assigned)
}

fn editable_buttons(inventory: &Inventory, draft: &Draft) -> Vec<String> {
    inventory.editable(&button_order(inventory, draft, &Field::Order.names(draft)))
}

fn button_picker(inventory: &Inventory, names: &[String], selected: Option<&str>) -> Select {
    Select {
        entries: names
            .iter()
            .map(|name| SelectEntry {
                value: name.clone(),
                label: inventory.label(name),
            })
            .collect(),
        selected: selected.map(str::to_owned),
    }
}

fn positions(draft: &Draft) -> Positions {
    Positions {
        beside: Field::Beside.names(draft),
        above: Field::Above.names(draft),
    }
}

fn position_picker(draft: &Draft, selected: Option<&str>) -> Select {
    let Some(id) = selected else {
        return key_hint("Choose a button first");
    };
    if !has_drawer(draft) {
        return key_hint("Choose a split layout first");
    }
    let places = positions(draft);
    let current = places.get(id);
    let mut picker = Select {
        entries: Vec::new(),
        selected: None,
    };
    let group = logic::is_button_group(id);
    let inherited = match (current, places.effective(id)) {
        (Placement::Inherit, Placement::Beside) => "Use plugin setting (beside account)",
        (Placement::Inherit, Placement::Above) => "Use plugin setting (above account)",
        _ if group => "Reset all to profile defaults",
        _ => "Use default position",
    };
    for (place, key, label) in [
        (Placement::Inherit, "inherit", inherited),
        (
            Placement::Beside,
            "beside",
            if group {
                "All beside account"
            } else {
                "Beside account"
            },
        ),
        (
            Placement::Above,
            "above",
            if group {
                "All above account"
            } else {
                "Above account"
            },
        ),
        (Placement::Mixed, "mixed", "Individual positions"),
    ] {
        if place == Placement::Mixed && current != place {
            continue;
        }
        let value = format!("{id}={key}");
        if current == place {
            picker.selected = Some(value.clone());
        }
        picker.entries.push(SelectEntry {
            label: label.to_owned(),
            value,
        });
    }
    picker
}

fn change_position(draft: &mut Draft, selected: &str, input: &str) -> bool {
    let Some((id, key)) = input.split_once('=') else {
        return false;
    };
    if selected != id || !has_drawer(draft) {
        return false;
    }
    let mut places = positions(draft);
    let next = match key {
        "inherit" => Placement::Inherit,
        "beside" => Placement::Beside,
        "above" => Placement::Above,
        "mixed" => return places.get(id) == Placement::Mixed,
        _ => return false,
    };
    if !places.set(id, next) {
        return false;
    }
    draft.insert(Field::Beside, Value::Text(places.beside.join(", ")));
    draft.insert(Field::Above, Value::Text(places.above.join(", ")));
    true
}

fn key_picker(draft: &Draft, selected: Option<&str>, keys: &[String], taken: &[String]) -> Select {
    let Some(id) = selected else {
        return key_hint("Choose one button first");
    };
    let Some(bindings) = logic::ButtonShortcuts::read(&Field::Shortcuts.text(draft), keys) else {
        return key_hint("Check your saved shortcuts");
    };
    let current = bindings.selected(id);
    let group = logic::is_button_group(id);
    if group && current.is_none() {
        return key_hint("Choose one button first");
    }
    let mut picker = Select {
        entries: vec![SelectEntry {
            label: "No shortcut".to_owned(),
            value: format!("{id}="),
        }],
        selected: Some(format!("{id}={}", current.unwrap_or_default())),
    };
    for key in keys {
        let selected = current == Some(key.as_str());
        let held = taken.contains(key);
        if !selected && (group || held || !bindings.available(id, key)) {
            continue;
        }
        let label = if held {
            format!("{key} (used by another plugin)")
        } else if group {
            format!("{key} (choose a single button)")
        } else {
            key.clone()
        };
        picker.entries.push(SelectEntry {
            label,
            value: format!("{id}={key}"),
        });
    }
    picker
}

fn key_hint(label: &str) -> Select {
    Select {
        entries: vec![SelectEntry {
            label: label.to_owned(),
            value: CLEAR_KEY.to_owned(),
        }],
        selected: Some(CLEAR_KEY.to_owned()),
    }
}

fn assign_key(
    draft: &mut Draft,
    id: &str,
    choice: &str,
    keys: &[String],
    taken: &[String],
) -> bool {
    let field = Field::Shortcuts;
    let Some(mut bindings) = logic::ButtonShortcuts::read(&field.text(draft), keys) else {
        return false;
    };
    if !bindings.choose(id, choice, keys, taken) {
        return false;
    }
    draft.insert(field, Value::Text(bindings.encode()));
    true
}

fn button_colour(field: Field, draft: &Draft, edits: &ColourEdits, id: &str) -> String {
    edits
        .get(&field)
        .and_then(|colours| colours.get(id))
        .cloned()
        .or_else(|| logic::button_colours(&field.text(draft)).remove(id))
        .unwrap_or_default()
}

fn apply_colour_edits(draft: &mut Draft, edits: &ColourEdits) -> Result<(), String> {
    for (&field, edits) in edits {
        let edited =
            logic::edited_button_colours(&field.text(draft), edits).map_err(|err| match err {
                logic::ButtonColourError::InvalidButton(id) => {
                    format!("{id} is not a valid button ID.")
                }
                logic::ButtonColourError::InvalidColour(id) => format!(
                    "{} for {} need a hex colour such as #aabbcc.",
                    field.title(),
                    logic::button_label(id),
                ),
                logic::ButtonColourError::TooMany => {
                    "Remove a custom colour before adding another.".to_owned()
                }
            })?;
        draft.insert(field, Value::Text(edited));
    }
    Ok(())
}

impl PreviewModel {
    fn read(
        inventory: &Inventory,
        draft: &Draft,
        edits: &ColourEdits,
        selected: Option<&str>,
    ) -> Self {
        let order = button_order(inventory, draft, &Field::Order.names(draft));
        let page = inventory.preview_window(&order, selected);
        let summary = if page.total == 0 {
            "No plugin buttons to preview".to_owned()
        } else {
            let source = if inventory.count().is_none() {
                "Estimated order · "
            } else {
                ""
            };
            format!(
                "{source}{}–{} of {}",
                page.start + 1,
                page.start + page.buttons.len(),
                page.total
            )
        };

        let hidden = Field::Hidden.names(draft);
        let hide_all = Field::Position.text(draft) == "hidden";
        let positions = has_drawer(draft).then(|| positions(draft));
        let colourful = Field::Colourful.names(draft);
        let active = logic::button_colours(&Field::ButtonActiveColours.text(draft));
        let inactive = logic::button_colours(&Field::ButtonInactiveColours.text(draft));
        let active_edits = edits.get(&Field::ButtonActiveColours);
        let inactive_edits = edits.get(&Field::ButtonInactiveColours);
        let base_fill = if logic::filled(&Field::Style.text(draft)) {
            ColourSample::from_hex(&Field::Fill.text(draft))
        } else {
            ColourSample::Default
        };
        let active_fill = ColourSample::from_hex(&Field::Active.text(draft));

        let rows = page
            .buttons
            .iter()
            .enumerate()
            .map(|(index, id)| {
                // Keep even custom action IDs within the width of the preview row.
                let name = logic::button_label(id);
                let name = if let Some((cut, _)) = name.char_indices().nth(40) {
                    format!("{}…", &name[..cut])
                } else {
                    name.to_owned()
                };
                let hidden = hide_all || logic::assigned(&hidden, id);
                let position = page.start + index + 1;
                let marker = if hidden {
                    " (hidden)"
                } else {
                    match positions.as_ref().map(|places| places.effective(id)) {
                        Some(Placement::Beside) => " (beside)",
                        Some(Placement::Above) => " (above)",
                        _ => "",
                    }
                };
                let label = format!("{position}. {name}{marker}");
                let active_default =
                    if active_fill != ColourSample::Default && logic::assigned(&colourful, id) {
                        active_fill
                    } else {
                        base_fill
                    };
                PreviewRow {
                    label,
                    hidden,
                    active: logic::button_colour_sample(id, &active, active_edits, active_default),
                    inactive: logic::button_colour_sample(id, &inactive, inactive_edits, base_fill),
                }
            })
            .collect();
        Self { summary, rows }
    }
}

fn colour_sample(parent: &Node, label: &str, sample: ColourSample) -> Result<(), UiError> {
    let sample_row = Node::create(0, &Component::Row(stack(Space::Xs, Align::Center, false)))?;
    let value = match sample {
        ColourSample::Default => format!("{label} default"),
        ColourSample::Invalid => format!("{label} invalid hex"),
        ColourSample::Rgb(rgb) => {
            let swatch = Node::create(
                0,
                &Component::Text(Text {
                    value: "■".to_owned(),
                    style: TextStyle::Body,
                    color: Some(rgb),
                }),
            )?;
            sample_row.insert(&swatch, None);
            format!("{label} #{rgb:06X}")
        }
    };
    text(&sample_row, &value, TextStyle::Label)?;
    parent.insert(&sample_row, None);
    Ok(())
}

impl Preview {
    fn update(&mut self, model: PreviewModel) -> Result<(), UiError> {
        if self
            .content
            .as_ref()
            .is_some_and(|(current, _)| current == &model)
        {
            return Ok(());
        }

        let content = column(0)?;
        text(&content, &model.summary, TextStyle::Label)?;
        for item in &model.rows {
            let line = row(0)?;
            let style = if item.hidden {
                TextStyle::Muted
            } else {
                TextStyle::Body
            };
            text(&line, &item.label, style)?;
            colour_sample(&line, "Active", item.active)?;
            colour_sample(&line, "Inactive", item.inactive)?;
            content.insert(&line, None);
        }
        if let Some((_, old)) = self.content.take() {
            self.scroll.remove(&old);
        }
        self.scroll.insert(&content, None);
        self.content = Some((model, content));
        Ok(())
    }
}

impl ButtonControls {
    fn create(edit: &Changes) -> Result<Self, UiError> {
        let scope = next_scope();
        let content = column(0)?;
        let selected = edit.selected.as_deref();
        let draft = &edit.draft;
        let actions = row(0)?;
        let earlier = Node::create(
            scope + EARLIER,
            &button("Move earlier", ButtonStyle::Secondary, true),
        )?;
        let later = Node::create(
            scope + LATER,
            &button("Move later", ButtonStyle::Secondary, true),
        )?;
        let hide = Node::create(
            scope + HIDE,
            &button("Hide button", ButtonStyle::Secondary, true),
        )?;
        let colourful = Node::create(
            scope + COLOUR,
            &button("Use active colour", ButtonStyle::Secondary, true),
        )?;
        for action in [&earlier, &later, &hide, &colourful] {
            actions.insert(action, None);
        }
        content.insert(&actions, None);

        let placement = if crate::options::supports_placement() {
            text(&content, "Position in split layouts", TextStyle::Label)?;
            let control =
                Node::create_select(scope + PLACEMENT, &position_picker(draft, selected))?;
            content.insert(&control, None);
            Some(control)
        } else {
            None
        };
        let keys = crate::options::shortcut_choices();
        let shortcut = if keys.is_empty() {
            None
        } else {
            text(&content, "Shortcut in this client", TextStyle::Label)?;
            let control = Node::create_select(
                scope + SHORTCUT,
                &key_picker(draft, selected, &keys, &crate::options::taken_shortcuts()),
            )?;
            content.insert(&control, None);
            text(
                &content,
                "Shortcuts still work when you hide a button. Other plugin shortcuts take priority.",
                TextStyle::Label,
            )?;
            Some((control, keys))
        };

        let colour = |tag, label, field| {
            text(&content, label, TextStyle::Label)?;
            let initial = selected
                .map(|id| button_colour(field, draft, &edit.colour_edits, id))
                .unwrap_or_default();
            let node = Node::create(
                scope + tag,
                &input(initial, "Hex colour or empty for default"),
            )?;
            content.insert(&node, None);
            Ok::<_, UiError>(node)
        };
        let active_colour = colour(
            ACTIVE_COLOUR,
            "Colour when active",
            Field::ButtonActiveColours,
        )?;
        let inactive_colour = colour(
            INACTIVE_COLOUR,
            "Colour when inactive",
            Field::ButtonInactiveColours,
        )?;
        let resets = row(0)?;
        for (tag, label) in [
            (RESET_ACTIVE_COLOUR, "Reset active colour"),
            (RESET_INACTIVE_COLOUR, "Reset inactive colour"),
        ] {
            let node = Node::create(scope + tag, &button(label, ButtonStyle::Secondary, false))?;
            resets.insert(&node, None);
        }
        content.insert(&resets, None);

        Ok(Self {
            scope,
            node: content,
            selected: edit.selected.clone(),
            earlier,
            later,
            hide,
            colourful,
            active_colour,
            inactive_colour,
            shortcut,
            placement,
        })
    }

    fn update(&self, order: &[String], draft: &Draft) -> Result<(), UiError> {
        let selected = self.selected.as_deref();
        let saved = Field::Order.names(draft);
        if let Some(control) = &self.placement {
            control.update_select(&position_picker(draft, selected))?;
        }
        if let Some((control, keys)) = &self.shortcut {
            control.update_select(&key_picker(
                draft,
                selected,
                keys,
                &crate::options::taken_shortcuts(),
            ))?;
        }
        let can_move = |earlier| {
            selected.is_some_and(|id| {
                logic::reorder_buttons(order.to_vec(), &saved, id, earlier).is_some()
            })
        };
        self.earlier.update(&button(
            "Move earlier",
            ButtonStyle::Secondary,
            !can_move(true),
        ))?;
        self.later.update(&button(
            "Move later",
            ButtonStyle::Secondary,
            !can_move(false),
        ))?;
        let has =
            |field: Field| selected.is_some_and(|id| logic::assigned(&field.names(draft), id));
        let group = selected.is_some_and(logic::is_button_group);
        let visibility = match (group, has(Field::Hidden)) {
            (true, true) => "Show all",
            (true, false) => "Hide all",
            (false, true) => "Show button",
            (false, false) => "Hide button",
        };
        let colour = if has(Field::Colourful) {
            "Use theme colour"
        } else {
            "Use active colour"
        };
        self.hide.update(&button(
            visibility,
            ButtonStyle::Secondary,
            selected.is_none(),
        ))?;
        self.colourful
            .update(&button(colour, ButtonStyle::Secondary, selected.is_none()))?;
        Ok(())
    }
}

impl Body {
    fn create(inventory: &Inventory, edit: &Changes, can_undo: bool) -> Result<Self, UiError> {
        let scope = next_scope();
        let draft = &edit.draft;
        let selected = edit.selected.as_deref();
        let content = column(0)?;
        text(&content, "Layout", TextStyle::Heading)?;
        insert_field(&content, scope, Field::Position, draft)?;
        let hint = text(
            &content,
            "Discord controls stay in place. In split layouts you can keep individual plugin buttons beside your account.",
            TextStyle::Label,
        )?;
        let drawer = if drawer::available() {
            let field = Field::PluginsCollapsed;
            let control = Node::create(scope + field as u32, &toggle(field, draft))?;
            Some((hint, control))
        } else {
            None
        };
        for field in [
            Field::ButtonSize,
            Field::IconSize,
            Field::Gap,
            Field::Chevrons,
        ] {
            insert_field(&content, scope, field, draft)?;
        }
        text(&content, "Appearance", TextStyle::Heading)?;
        for field in [
            Field::Style,
            Field::Radius,
            Field::Fill,
            Field::Hover,
            Field::Glow,
            Field::Panel,
            Field::PanelOpacity,
            Field::Active,
        ] {
            insert_field(&content, scope, field, draft)?;
        }
        text(&content, "Buttons", TextStyle::Heading)?;
        let select = Node::create_select(
            scope + SELECT,
            &button_picker(inventory, &editable_buttons(inventory, draft), selected),
        )?;
        content.insert(&select, None);

        let buttons = ButtonControls::create(edit)?;
        content.insert(&buttons.node, None);
        let plugin_id = Node::create(
            scope + PLUGIN_ID,
            &input(edit.plugin_id.clone(), "Custom button ID"),
        )?;
        content.insert(&plugin_id, None);
        content.insert(
            &Node::create(
                scope + ADD,
                &button("Add button", ButtonStyle::Secondary, false),
            )?,
            None,
        );

        let controls = Node::create(
            0,
            &Component::Scroll(Scroll {
                columns: 1,
                max_height: Some(312),
            }),
        )?;
        controls.insert(&content, None);

        let node = column(0)?;
        text(&node, "Button order", TextStyle::Heading)?;
        text(
            &node,
            "Changes apply when you save. Buttons that don’t fit move above your account.",
            TextStyle::Label,
        )?;
        let preview = Preview {
            scroll: Node::create(
                0,
                &Component::Scroll(Scroll {
                    columns: 1,
                    max_height: Some(132),
                }),
            )?,
            content: None,
        };
        node.insert(&preview.scroll, None);
        node.insert(&controls, None);

        let actions = row(0)?;
        let defaults = if can_undo {
            (UNDO, "Undo reset")
        } else {
            (RESET, "Reset defaults")
        };
        for (id, label, style) in [
            (defaults.0, defaults.1, ButtonStyle::Secondary),
            (REVERT, "Revert", ButtonStyle::Secondary),
            (CANCEL, "Cancel", ButtonStyle::Secondary),
            (SAVE, "Save", ButtonStyle::Primary),
        ] {
            actions.insert(
                &Node::create(scope + id, &button(label, style, false))?,
                None,
            );
        }
        let mut body = Self {
            scope,
            node,
            preview,
            select,
            buttons,
            plugin_id,
            content,
            drawer,
            actions,
        };
        body.update_drawer(draft)?;
        body.buttons.update(
            &button_order(inventory, draft, &Field::Order.names(draft)),
            draft,
        )?;
        body.preview.update(PreviewModel::read(
            inventory,
            draft,
            &edit.colour_edits,
            selected,
        ))?;
        Ok(body)
    }

    fn update_drawer(&self, draft: &Draft) -> Result<(), UiError> {
        if let Some((hint, control)) = &self.drawer {
            if has_drawer(draft) {
                control.update(&toggle(Field::PluginsCollapsed, draft))?;
                self.content.insert(control, Some(hint));
            } else {
                self.content.remove(control);
            }
        }
        Ok(())
    }

    fn update_buttons(&mut self, inventory: &Inventory, edit: &Changes) -> Result<(), UiError> {
        let draft = &edit.draft;
        let order = button_order(inventory, draft, &Field::Order.names(draft));
        let names = inventory.editable(&order);
        let picker = button_picker(inventory, &names, edit.selected.as_deref());
        if self.buttons.selected == edit.selected {
            self.buttons.update(&order, draft)?;
            self.select.update_select(&picker)?;
        } else {
            let next = ButtonControls::create(edit)?;
            next.update(&order, draft)?;
            self.select.update_select(&picker)?;
            self.content.remove(&self.buttons.node);
            self.content.insert(&next.node, Some(&self.plugin_id));
            self.buttons = next;
        }
        Ok(())
    }
}

fn inventory() -> Inventory {
    match settings::get("registeredPanelButtons") {
        Value::Text(ids) => Inventory::from_host(&ids),
        _ => Inventory::default(),
    }
}

pub fn open() -> Result<(), UiError> {
    EDITOR.with_borrow_mut(|editor| {
        if editor.is_some() {
            return Ok(());
        }
        let scope = next_scope();
        let root = column(scope + ROOT)?;
        let inventory = inventory();
        let saved = snapshot();
        let edit = Changes::new(&inventory, saved.clone());
        let body = Body::create(&inventory, &edit, false)?;
        root.insert(&body.node, None);
        let footer = row(0)?;
        footer.insert(&body.actions, None);
        let dialog = Dialog {
            title: "Panel Layout".to_owned(),
            subtitle: inventory.count().map(|count| match count {
                0 => "No plugin buttons loaded".to_owned(),
                1 => "1 plugin button loaded".to_owned(),
                _ => format!("{count} plugin buttons loaded"),
            }),
            size: DialogSize::Large,
        };
        let mounted = open_dialog(&dialog, &root, Some(&footer))?;
        *editor = Some(Editor {
            _mounted: mounted,
            scope,
            root,
            footer,
            inventory,
            saved,
            edit,
            before_reset: None,
            body,
        });
        Ok(())
    })
}

impl Editor {
    fn replace_body(&mut self, body: Body) {
        self.root.remove(&self.body.node);
        self.root.insert(&body.node, None);
        self.footer.remove(&self.body.actions);
        self.footer.insert(&body.actions, None);
        self.body = body;
    }

    fn reset(&mut self) -> Result<(), UiError> {
        let mut defaults = reset(drawer::available());
        if self.body.buttons.shortcut.is_none() {
            defaults.remove(&Field::Shortcuts);
        }
        if self.body.buttons.placement.is_none() {
            defaults.remove(&Field::Beside);
            defaults.remove(&Field::Above);
        }
        let next = Changes::new(&self.inventory, defaults);
        let body = Body::create(&self.inventory, &next, true)?;
        self.replace_body(body);
        self.before_reset = Some(std::mem::replace(&mut self.edit, next));
        Ok(())
    }

    fn undo(&mut self) -> Result<(), UiError> {
        if let Some(previous) = &self.before_reset {
            let body = Body::create(&self.inventory, previous, false)?;
            self.replace_body(body);
            if let Some(previous) = self.before_reset.take() {
                self.edit = previous;
            }
        }
        Ok(())
    }

    fn revert(&mut self) -> Result<(), UiError> {
        let saved = snapshot();
        let next = Changes::new(&self.inventory, saved.clone());
        let body = Body::create(&self.inventory, &next, false)?;
        self.replace_body(body);
        self.edit = next;
        self.saved = saved;
        self.before_reset = None;
        Ok(())
    }

    fn set_names(&mut self, field: Field, names: &[String]) {
        self.edit.draft.insert(field, Value::Text(names.join(", ")));
    }

    fn add(&mut self) -> Result<(), UiError> {
        let name = self.edit.plugin_id.trim();
        if !logic::valid_plugin_id(name) {
            toast("Enter a button ID such as hc-panel-layout.");
            return Ok(());
        }
        let name = logic::canonical_plugin_id(name).to_owned();
        if !editable_buttons(&self.inventory, &self.edit.draft).contains(&name) {
            let mut order = Field::Order.names(&self.edit.draft);
            order.push(name.clone());
            self.set_names(Field::Order, &order);
        }
        self.edit.selected = Some(name);
        self.edit.plugin_id.clear();
        self.body.plugin_id.set_input("");
        self.refresh_buttons()?;

        Ok(())
    }

    fn refresh_buttons(&mut self) -> Result<(), UiError> {
        let names = editable_buttons(&self.inventory, &self.edit.draft);
        if !self
            .edit
            .selected
            .as_ref()
            .is_some_and(|selected| names.contains(selected))
        {
            self.edit.selected = names.into_iter().next();
        }
        self.body.update_buttons(&self.inventory, &self.edit)?;
        self.refresh_preview()
    }

    fn refresh_preview(&mut self) -> Result<(), UiError> {
        self.body.preview.update(PreviewModel::read(
            &self.inventory,
            &self.edit.draft,
            &self.edit.colour_edits,
            self.edit.selected.as_deref(),
        ))
    }

    fn change_buttons(&mut self, tag: u32) -> Result<(), UiError> {
        let Some(selected) = self.edit.selected.as_deref() else {
            return Ok(());
        };
        match tag {
            EARLIER | LATER => {
                let saved = Field::Order.names(&self.edit.draft);
                let order = button_order(&self.inventory, &self.edit.draft, &saved);
                if let Some(order) = logic::reorder_buttons(order, &saved, selected, tag == EARLIER)
                {
                    self.set_names(Field::Order, &order);
                }
            }
            HIDE | COLOUR => {
                let field = if tag == HIDE {
                    Field::Hidden
                } else {
                    Field::Colourful
                };
                let mut names = field.names(&self.edit.draft);
                logic::toggle_button(&mut names, selected);
                self.set_names(field, &names);
            }
            _ => {}
        }
        self.refresh_buttons()
    }

    fn edit_button_colour(&mut self, field: Field, value: String) {
        if let Some(id) = &self.edit.selected {
            self.edit
                .colour_edits
                .entry(field)
                .or_default()
                .insert(id.clone(), value);
        }
    }

    fn select_button(&mut self, value: String) -> Result<(), UiError> {
        if self.edit.selected.as_ref() != Some(&value)
            && editable_buttons(&self.inventory, &self.edit.draft).contains(&value)
        {
            self.edit.selected = Some(value);
        }
        self.refresh_buttons()
    }

    fn save(&self) -> Result<(), String> {
        let draft = self.edit.prepare_save(&self.saved)?;
        if draft.is_empty() {
            return Ok(());
        }
        let mut previous = Vec::new();
        let save = draft.iter().try_for_each(|(field, value)| {
            let key = field.key();
            let old = settings::get(key);
            if self
                .saved
                .get(field)
                .is_some_and(|initial| !same_value(initial, &old))
            {
                return Err(format!(
                    "{} changed elsewhere. Choose Revert to reload it.",
                    field.title()
                ));
            }
            if !settings::set(key, value) {
                return Err(format!("{} could not be saved.", field.title()));
            }
            previous.push((key, old));
            Ok(())
        });
        let result = save.and_then(|()| {
            crate::apply().map_err(|_| "The account panel did not take the layout.".to_owned())
        });
        if result.is_err() {
            for (key, old) in previous.into_iter().rev() {
                settings::set(key, &old);
            }
        }
        result
    }
}

pub fn event(tag: u32, event: UiEvent) {
    EDITOR.with_borrow_mut(|state| {
        let Some(editor) = state.as_mut() else { return };
        let Some(tag) = resolve_tag(
            tag,
            editor.scope,
            editor.body.scope,
            editor.body.buttons.scope,
        ) else {
            return;
        };
        let result = match (tag, event) {
            (ROOT, UiEvent::Dismissed) | (CANCEL, UiEvent::Press) => {
                *state = None;
                return;
            }
            (SAVE, UiEvent::Press) => {
                match editor.save() {
                    Ok(()) => *state = None,
                    Err(message) => toast(&message),
                }
                return;
            }
            (RESET, UiEvent::Press) => editor.reset(),
            (UNDO, UiEvent::Press) => editor.undo(),
            (REVERT, UiEvent::Press) => editor.revert(),
            (SELECT, UiEvent::Input(value)) => editor.select_button(value),
            (PLACEMENT, UiEvent::Input(value)) => {
                if let Some(id) = &editor.edit.selected
                    && editor.body.buttons.placement.is_some()
                    && value != CLEAR_KEY
                    && !change_position(&mut editor.edit.draft, id, &value)
                {
                    toast("Couldn’t change the position. Check your selected button and layout.");
                }
                editor.refresh_buttons()
            }
            (SHORTCUT, UiEvent::Input(key)) => {
                if let (Some(id), Some((_, keys))) =
                    (&editor.edit.selected, &editor.body.buttons.shortcut)
                    && key != CLEAR_KEY
                    && !assign_key(
                        &mut editor.edit.draft,
                        id,
                        &key,
                        keys,
                        &crate::options::taken_shortcuts(),
                    )
                {
                    toast("That shortcut is unavailable. Check the saved shortcuts.");
                }
                editor.refresh_buttons()
            }
            (PLUGIN_ID, UiEvent::Input(value)) => {
                editor.edit.plugin_id = value;
                Ok(())
            }
            (PLUGIN_ID, UiEvent::Submit(value)) => {
                editor.edit.plugin_id = value;
                editor.add()
            }
            (ADD, UiEvent::Press) => editor.add(),
            (EARLIER | LATER | HIDE | COLOUR, UiEvent::Press) => editor.change_buttons(tag),
            (ACTIVE_COLOUR, UiEvent::Input(value) | UiEvent::Submit(value)) => {
                editor.edit_button_colour(Field::ButtonActiveColours, value);
                editor.refresh_preview()
            }
            (INACTIVE_COLOUR, UiEvent::Input(value) | UiEvent::Submit(value)) => {
                editor.edit_button_colour(Field::ButtonInactiveColours, value);
                editor.refresh_preview()
            }
            (RESET_ACTIVE_COLOUR, UiEvent::Press) => {
                editor.edit_button_colour(Field::ButtonActiveColours, String::new());
                editor.body.buttons.active_colour.set_input("");
                editor.refresh_preview()
            }
            (RESET_INACTIVE_COLOUR, UiEvent::Press) => {
                editor.edit_button_colour(Field::ButtonInactiveColours, String::new());
                editor.body.buttons.inactive_colour.set_input("");
                editor.refresh_preview()
            }
            (tag, event) => {
                if let Some(field) = Field::from_tag(tag)
                    && !matches!(field, Field::Shortcuts | Field::Beside | Field::Above)
                    && (field != Field::PluginsCollapsed
                        || (drawer::available() && has_drawer(&editor.edit.draft)))
                    && let Some(value) = control_value(field, event)
                {
                    editor.edit.draft.insert(field, value);
                    if matches!(field, Field::Position | Field::PluginsCollapsed) {
                        editor
                            .body
                            .update_drawer(&editor.edit.draft)
                            .and_then(|()| editor.refresh_buttons())
                    } else if matches!(field, Field::Style | Field::Fill | Field::Active) {
                        editor.refresh_preview()
                    } else {
                        Ok(())
                    }
                } else {
                    Ok(())
                }
            }
        };
        if let Err(err) = result {
            crate::write(
                crate::LogLevel::Warn,
                &format!("Panel Layout editor: {}", err.name()),
            );
            toast("The panel editor could not update.");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_edits_belong_to_one_selection_and_one_form() {
        let dialog = next_scope();
        let initial = next_scope();
        let first = next_scope();
        let other = next_scope();
        let again = next_scope();
        let after_reset = next_scope();
        for tag in [
            ACTIVE_COLOUR,
            INACTIVE_COLOUR,
            HIDE,
            COLOUR,
            EARLIER,
            LATER,
            SHORTCUT,
            PLACEMENT,
            RESET_INACTIVE_COLOUR,
        ] {
            assert_eq!(resolve_tag(first + tag, dialog, initial, first), Some(tag));
            assert_eq!(resolve_tag(first + tag, dialog, initial, other), None);
            assert_eq!(resolve_tag(first + tag, dialog, initial, again), None);
        }
        for tag in [
            SELECT,
            PLUGIN_ID,
            ADD,
            CANCEL,
            SAVE,
            RESET,
            REVERT,
            UNDO,
            Field::Gap as u32,
        ] {
            assert_eq!(
                resolve_tag(initial + tag, dialog, initial, other),
                Some(tag)
            );
            assert_eq!(resolve_tag(initial + tag, dialog, after_reset, other), None);
        }
        assert_eq!(
            resolve_tag(dialog + ROOT, dialog, after_reset, other),
            Some(ROOT)
        );
        assert_eq!(
            resolve_tag(dialog + ROOT, next_scope(), after_reset, other),
            None
        );
    }

    #[test]
    fn undo_restores_colour_edits_and_revert_does_not_write_defaults() {
        let inventory = Inventory::from_host("hc-fake-voice.mute\nhc-fake-voice.deafen");
        let mut stored = reset(true);
        stored.insert(Field::ButtonSize, Value::Number(30.0));
        let mut draft = Changes::new(&inventory, stored.clone());
        draft.selected = Some("hc-fake-voice.deafen".into());
        draft
            .colour_edits
            .entry(Field::ButtonActiveColours)
            .or_default()
            .insert("hc-fake-voice.deafen".to_owned(), "#123abc".to_owned());
        draft.draft.insert(Field::Gap, Value::Number(5.0));
        let previous = std::mem::replace(&mut draft, Changes::new(&inventory, reset(true)));
        let defaults = draft.prepare_save(&stored).unwrap();
        assert!(matches!(
            defaults.get(&Field::ButtonSize),
            Some(Value::None)
        ));
        draft = previous;
        assert_eq!(draft.selected.as_deref(), Some("hc-fake-voice.deafen"));
        let changed = draft.prepare_save(&stored).unwrap();
        assert_eq!(changed.len(), 2);
        assert!(
            Field::ButtonActiveColours
                .text(&changed)
                .to_lowercase()
                .contains("#123abc")
        );
        draft = Changes::new(&inventory, stored.clone());
        assert!(draft.prepare_save(&stored).unwrap().is_empty());
    }

    #[test]
    fn unapplied_custom_id_and_invalid_colours_keep_editor_open() {
        let stored = reset(true);
        let mut edit = Changes {
            draft: stored.clone(),
            plugin_id: "hc-user-notes".to_owned(),
            ..Changes::default()
        };
        assert!(
            edit.prepare_save(&stored)
                .unwrap_err()
                .contains("Add button")
        );
        edit.plugin_id.clear();
        edit.draft
            .insert(Field::Fill, Value::Text("#xyz".to_owned()));
        assert!(edit.prepare_save(&stored).is_err());
        edit.draft
            .insert(Field::Fill, Value::Text("#123".to_owned()));
        assert_eq!(edit.prepare_save(&stored).unwrap().len(), 1);
    }

    #[test]
    fn shortcuts_are_drafted_per_button_and_omitted_when_in_use() {
        let keys = ["Alt+R".to_owned(), "Ctrl+Shift+L".to_owned()];
        let saved = reset(true);
        let mut draft = saved.clone();
        let target = "hc-random-voice";
        let other = "hc-stereo-loader";
        assert!(assign_key(
            &mut draft,
            target,
            "hc-random-voice=Alt+R",
            &keys,
            &[]
        ));
        let selected = key_picker(&draft, Some(target), &keys, &keys);
        assert_eq!(selected.selected.as_deref(), Some("hc-random-voice=Alt+R"));
        assert!(
            selected
                .entries
                .iter()
                .any(|entry| entry.label.contains("used by another"))
        );
        let second = key_picker(&draft, Some(other), &keys, &[]);
        assert!(!second.entries.iter().any(|entry| entry.label == "Alt+R"));
        assert!(!assign_key(
            &mut draft,
            other,
            "hc-stereo-loader=Alt+R",
            &keys,
            &[]
        ));
        assert!(!assign_key(
            &mut draft,
            target,
            "hc-stereo-loader=",
            &keys,
            &[]
        ));
        assert_eq!(Field::Shortcuts.text(&saved), "");
        assert!(assign_key(
            &mut draft,
            target,
            "hc-random-voice=",
            &keys,
            &keys
        ));
        assert!(assign_key(
            &mut draft,
            other,
            "hc-stereo-loader=Alt+R",
            &keys,
            &[]
        ));
        assert_eq!(Field::Shortcuts.text(&draft), "hc-stereo-loader=Alt+R");
        assert_eq!(
            key_picker(&draft, Some("hc-fake-voice"), &keys, &[])
                .entries
                .len(),
            1
        );
        assert_eq!(Field::Shortcuts.text(&reset(true)), "");
    }

    #[test]
    fn drawer_switch_accepts_only_a_toggle_event() {
        let field = Field::PluginsCollapsed;
        assert!(matches!(
            control_value(field, UiEvent::Toggled(true)),
            Some(Value::Switch(true))
        ));
        assert!(matches!(
            control_value(field, UiEvent::Toggled(false)),
            Some(Value::Switch(false))
        ));
        assert!(control_value(field, UiEvent::Press).is_none());
    }

    #[test]
    fn every_position_is_available_and_round_trips_unchanged() {
        let positions = [
            "default",
            "all_top",
            "split_row",
            "split_grid2",
            "split_grid3",
            "split_grid4",
            "grid2",
            "grid3",
            "vertical",
            "hidden",
        ];
        let mut draft = reset(true);
        assert_eq!(Field::Position.text(&draft), "all_top");
        for position in positions {
            let event = UiEvent::Input(position.to_owned());
            let value = control_value(Field::Position, event).expect("valid position");
            draft.insert(Field::Position, value);
            assert_eq!(Field::Position.text(&draft), position);
            let picker = choice_picker(Field::Position, &Field::Position.text(&draft));
            assert_eq!(picker.selected.as_deref(), Some(position));
            assert!(
                picker
                    .entries
                    .iter()
                    .map(|entry| entry.value.as_str())
                    .eq(positions)
            );
        }
        let picker = choice_picker(Field::Position, "future-layout");
        assert_eq!(picker.selected.as_deref(), Some("all_top"));
    }

    #[test]
    fn button_picker_uses_labels_and_keeps_stable_values() {
        let mut draft = reset(true);
        draft.insert(Field::Order, Value::Text("custom.button".to_owned()));
        let names = editable_buttons(&Inventory::default(), &draft);
        let picker = button_picker(&Inventory::default(), &names, Some("hc-fake-voice.menu"));
        assert_eq!(picker.selected.as_deref(), Some("hc-fake-voice.menu"));
        for (id, label) in [
            ("hc-fake-voice.menu", "Fake Voice Menu"),
            ("hc-better-user-tools.mic", "Mic Test Loopback"),
            ("hc-better-user-tools.radar", "Off the Radar"),
            ("hc-mute-alert", "Mute Alert"),
            ("custom.button", "custom.button"),
        ] {
            let entry = picker
                .entries
                .iter()
                .find(|entry| entry.value == id)
                .unwrap();
            assert_eq!(entry.label, label);
        }
    }

    #[test]
    fn button_colour_edits_keep_other_buttons_and_the_other_state() {
        const MIC: &str = "hc-better-user-tools.mic";
        const RADAR: &str = "hc-better-user-tools.radar";
        let active = Field::ButtonActiveColours;
        let inactive = Field::ButtonInactiveColours;
        let mut draft = reset(true);
        draft.insert(
            inactive,
            Value::Text(format!("custom.button=#ffeedd, {MIC}=#555")),
        );
        let edits = ColourEdits::from([
            (
                active,
                logic::ButtonColours::from([
                    (MIC.to_owned(), "#abc".to_owned()),
                    (RADAR.to_owned(), "#456789".to_owned()),
                ]),
            ),
            (
                inactive,
                logic::ButtonColours::from([(MIC.to_owned(), String::new())]),
            ),
        ]);
        assert!(
            editable_buttons(&Inventory::default(), &draft).contains(&"custom.button".to_owned())
        );
        assert_eq!(button_colour(active, &draft, &edits, MIC), "#abc");
        assert_eq!(button_colour(active, &draft, &edits, RADAR), "#456789");
        assert_eq!(button_colour(inactive, &draft, &edits, MIC), "");

        apply_colour_edits(&mut draft, &edits).unwrap();
        assert_eq!(active.text(&draft), format!("{MIC}=#abc, {RADAR}=#456789"));
        assert_eq!(inactive.text(&draft), "custom.button=#ffeedd");
    }

    #[test]
    fn placement_edits_are_scoped_to_the_selected_button_and_split_layout() {
        let mut draft = reset(true);
        let mic = "hc-better-user-tools.mic";
        let radar = "hc-better-user-tools.radar";
        draft.insert(Field::Position, Value::Text("all_top".into()));
        assert!(!change_position(&mut draft, mic, &format!("{mic}=beside")));
        assert_eq!(position_picker(&draft, Some(mic)).entries.len(), 1);
        draft.insert(Field::Position, Value::Text("split_row".into()));
        assert!(!change_position(
            &mut draft,
            radar,
            &format!("{mic}=beside")
        ));
        assert!(!change_position(&mut draft, mic, &format!("{mic}=mixed")));
        assert!(change_position(&mut draft, mic, &format!("{mic}=beside")));
        assert!(change_position(
            &mut draft,
            radar,
            &format!("{radar}=above")
        ));
        assert_eq!(Field::Beside.names(&draft), [mic]);
        assert_eq!(Field::Above.names(&draft), [radar]);
        let picker = position_picker(&draft, Some(mic));
        assert_eq!(picker.selected, Some(format!("{mic}=beside")));
        let inventory = Inventory::from_host(&format!("{mic}\n{radar}"));
        let preview = PreviewModel::read(&inventory, &draft, &ColourEdits::new(), Some(mic));
        assert!(
            preview
                .rows
                .iter()
                .any(|row| row.label.ends_with("(beside)"))
        );
        assert!(
            preview
                .rows
                .iter()
                .any(|row| row.label.ends_with("(above)"))
        );
        assert!(change_position(&mut draft, mic, &format!("{mic}=inherit")));
        assert_eq!(Field::Above.names(&draft), [radar]);
        assert!(Field::Beside.names(&draft).is_empty());
    }

    #[test]
    fn preview_uses_draft_order_visibility_and_colours_until_draft_is_discarded() {
        let inventory = Inventory::from_host("hc-halo-clips.clip\nhc-halo-clips.record");
        let mut saved = reset(true);
        saved.insert(Field::Order, Value::Text("hc-halo-clips".to_owned()));
        saved.insert(Field::Colourful, Value::Text("hc-halo-clips".to_owned()));
        saved.insert(Field::Active, Value::Text("#123".to_owned()));
        let empty = ColourEdits::new();
        let initial = PreviewModel::read(&inventory, &saved, &empty, None);
        assert_eq!(initial.rows[0].label, "1. Clip the last 30 seconds");
        assert_eq!(initial.rows[0].active, ColourSample::Rgb(0x11_2233));

        let mut draft = saved.clone();
        draft.insert(Field::Order, Value::Text("hc-halo-clips.record".to_owned()));
        draft.insert(Field::Hidden, Value::Text("hc-halo-clips.clip".to_owned()));
        let edits = ColourEdits::from([(
            Field::ButtonInactiveColours,
            logic::ButtonColours::from([("hc-halo-clips.record".to_owned(), "#456".to_owned())]),
        )]);
        let preview = PreviewModel::read(&inventory, &draft, &edits, Some("hc-halo-clips.record"));
        assert_eq!(preview.rows[0].label, "1. Record");
        assert_eq!(preview.rows[0].inactive, ColourSample::Rgb(0x44_5566));
        assert!(!preview.rows[0].hidden);
        assert!(preview.rows[1].hidden);

        draft.insert(Field::Position, Value::Text("hidden".to_owned()));
        let hidden = PreviewModel::read(&inventory, &draft, &edits, None);
        assert!(hidden.rows.iter().all(|row| row.hidden));

        drop((draft, edits));
        assert_eq!(
            PreviewModel::read(&inventory, &saved, &empty, None),
            initial
        );
    }

    #[test]
    fn native_control_events_change_layout_payload_values() {
        let mut draft = reset(true);
        for (field, event) in [
            (Field::Position, UiEvent::Input("default".to_owned())),
            (Field::Gap, UiEvent::Input("6".to_owned())),
            (Field::Chevrons, UiEvent::Toggled(false)),
            (Field::Fill, UiEvent::Submit("#123".to_owned())),
        ] {
            let tag = field as u32;
            let field = Field::from_tag(tag).expect("editor field tag");
            draft.insert(field, control_value(field, event).expect("editor event"));
        }
        let payload = crate::options::layout(&draft);
        assert_eq!(payload.above, Some(false));
        assert_eq!(payload.gap, Some(6.0));
        assert_eq!(payload.hide_chevrons, Some(false));
        assert_eq!(payload.fill, Some(0xFF11_2233));
        assert!(control_value(Field::Gap, UiEvent::Input("NaN".to_owned())).is_none());
        assert!(control_value(Field::Position, UiEvent::Input("invalid".to_owned())).is_none());
    }
}
