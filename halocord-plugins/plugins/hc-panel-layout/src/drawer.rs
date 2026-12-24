//! The account-row shortcut for the split plugin drawer.

use std::cell::RefCell;

use crate::{
    LogLevel, apply,
    options::{Draft, Field, has_drawer},
    sunbird::plugin::{
        settings::{self, Value},
        ui::{Button, ButtonStyle, Component, Mounted, Node, UiError, mount, toast},
    },
    write,
};

pub const TOGGLE: u32 = 2;
const SLOT: &str = "account-drawer-toggle";

thread_local! {
   static MOUNTED: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

pub fn attach() -> Result<(), UiError> {
    let face = Component::Button(Button {
        label: "Toggle plugin drawer".to_owned(),
        icon: None,
        style: ButtonStyle::Icon,
        active: false,
        disabled: false,
    });
    let node = Node::create(TOGGLE, &face)?;
    let mounted = mount(SLOT, &node)?;
    MOUNTED.with_borrow_mut(|held| *held = Some(mounted));
    Ok(())
}

pub fn available() -> bool {
    MOUNTED.with_borrow(Option::is_some)
}

pub fn press() {
    let draft = Draft::new();
    if !available() || !has_drawer(&draft) {
        return;
    }
    let field = Field::PluginsCollapsed;
    let previous = field.on(&draft);
    if !settings::set(field.key(), &Value::Switch(!previous)) {
        toast("The plugin drawer setting could not be saved.");
        return;
    }
    // Guest writes do not send setting_changed back to the plugin.
    if let Err(err) = apply() {
        settings::set(field.key(), &Value::Switch(previous));
        write(
            LogLevel::Warn,
            &format!("Panel Layout drawer: {}", err.name()),
        );
        toast("The plugin drawer could not be updated.");
    }
}
