//! The account panel editor for HaloCord, ported from TestCord's Panel Layout.

mod drawer;
mod editor;
mod logic;
mod options;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
    log::{Level as LogLevel, write},
    types::{Icon, Place},
    ui::{
        Button, ButtonStyle, Component, Mounted, Node, UiError, mount, open_sunbird_settings,
        set_account_layout, toast,
    },
};
use sunbird_sdk::Slot;

const NAME: &str = "hc-panel-layout";
const OPEN: u32 = 1;

const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><rect x="3" y="3" width="8" height="10" rx="2" fill="currentColor"/><rect x="3" y="15" width="8" height="6" rx="2" fill="currentColor"/><rect x="13" y="3" width="8" height="6" rx="2" fill="currentColor"/><rect x="13" y="11" width="8" height="10" rx="2" fill="currentColor"/></svg>"#;

thread_local! {
   static HELD: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   static BUTTON: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

fn apply() -> Result<(), UiError> {
    let mounted = set_account_layout(&options::layout(&options::Draft::new()))?;
    // The newest registration wins, so replacing the old handle leaves no gap
    // between layouts.
    HELD.with_borrow_mut(|held| *held = Some(mounted));
    Ok(())
}

fn place_button() -> Result<(), UiError> {
    let face = Component::Button(Button {
        label: "Panel Layout".to_owned(),
        icon: Some(Icon::Svg(ICON.to_owned())),
        style: ButtonStyle::Icon,
        active: false,
        disabled: false,
    });
    let node = Node::create(OPEN, &face)?;
    let mounted = mount(Slot::AccountActions.name(), &node)?;
    BUTTON.with_borrow_mut(|button| *button = Some(mounted));
    Ok(())
}

fn open_editor() {
    if let Err(err) = editor::open() {
        write(
            LogLevel::Warn,
            &format!("Panel Layout editor: {}", err.name()),
        );
        if open_sunbird_settings(Some(NAME)).is_err() {
            toast("Panel Layout settings could not open.");
        }
    }
}

struct PanelLayout;

#[sunbird_sdk::plugin(
   platform: "desktop",
   description: "Edit the account panel layout, spacing, colours and button order",
   version: "0.2.0",
   author: "deracul (from TestCord's PanelLayout)",
   enabled: false,
)]
impl Plugin for PanelLayout {
    async fn init() -> Result<(), String> {
        if let Err(err) = drawer::attach() {
            write(
                LogLevel::Info,
                &format!("Panel Layout drawer: {}", err.name()),
            );
        }
        options::define(drawer::available());
        if let Err(err) = apply() {
            write(LogLevel::Warn, &format!("Panel Layout: {}", err.name()));
        }
        if let Err(err) = place_button() {
            write(
                LogLevel::Info,
                &format!("Panel Layout shortcut: {}", err.name()),
            );
        }
        Ok(())
    }

    async fn setting_changed(_key: String, _value: sunbird::plugin::settings::Value) {
        if let Err(err) = apply() {
            write(LogLevel::Warn, &format!("Panel Layout: {}", err.name()));
        }
    }

    async fn setting_pressed(key: String) {
        if key == options::EDIT {
            open_editor();
        }
    }

    async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
        if tag == OPEN && matches!(event, UiEvent::Press) {
            open_editor();
        } else if tag == drawer::TOGGLE {
            if matches!(event, UiEvent::Press) {
                drawer::press();
            }
        } else {
            editor::event(tag, event);
        }
    }
}
