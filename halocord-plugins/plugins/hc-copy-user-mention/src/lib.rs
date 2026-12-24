use std::cell::RefCell;

use sunbird::plugin::ui::{
   Action,
   Choice,
   MenuAction,
   MenuTarget,
   add_menu_action,
   copy,
   toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a person's right-click menu",
      default = "Copy User Mention"
   )]
   label: String,
   #[setting(
      key = "toast",
      title = "Say when copied",
      description = "Show a short note after the mention is copied",
      default = false
   )]
   toast: bool,
}

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn add_row(label: String) -> Result<(), String> {
   // The old row goes first, so a relabel never shows two.
   ROW.set(None);
   let row = MenuAction {
      row:         Choice {
         label,
         icon: None,
         danger: false,
      },
      priority:    0,
      conditional: false,
      children:    Vec::new(),
   };
   let action =
      add_menu_action(0, MenuTarget::User, &row).map_err(|err| format!("menu row: {}", err.name()))?;
   ROW.set(Some(action));
   Ok(())
}

struct CopyUserMention;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Adds Copy User Mention to a person's right-click menu, copying <@id> to paste anywhere",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for CopyUserMention {
   async fn init() -> Result<(), String> {
      add_row(Options::load().label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label) {
         let _ = add_row(settings.label);
      }
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      copy(&hcs_logic::mention(id));
      if Options::load().toast {
         toast("Mention copied");
      }
   }
}
