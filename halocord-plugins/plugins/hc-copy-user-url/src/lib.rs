use std::cell::RefCell;

use hcs_logic::LinkStyle;
use sunbird::plugin::ui::{
   Action,
   Choice,
   MenuAction,
   MenuTarget,
   add_menu_action,
   copy,
   toast,
};

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Style {
   #[choice(value = "web", label = "Web link (discord.com)")]
   Web,
   #[choice(value = "app", label = "App link (discord://)")]
   App,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a person's right-click menu",
      default = "Copy User URL"
   )]
   label: String,
   #[setting(
      key = "style",
      title = "Link style",
      description = "A web link opens anywhere; an app link opens straight in Discord",
      default = Style::Web
   )]
   style: Style,
   #[setting(
      key = "no_preview",
      title = "No preview card",
      description = "Wrap the link in < > so Discord shows it as a plain link when you paste it",
      default = true
   )]
   no_preview: bool,
   #[setting(
      key = "toast",
      title = "Say when copied",
      description = "Show a short note after the link is copied",
      default = false
   )]
   toast: bool,
}

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn add_row(label: String) -> Result<(), String> {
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

struct CopyUserUrl;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Adds Copy User URL to a person's right-click menu",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for CopyUserUrl {
   async fn init() -> Result<(), String> {
      add_row(Options::load().label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label) {
         let _ = add_row(settings.label);
      }
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let options = Options::load();
      let style = match options.style {
         Style::Web => LinkStyle::Web,
         Style::App => LinkStyle::App,
      };
      let url = hcs_logic::user_url(id, style);
      copy(&if options.no_preview { hcs_logic::no_preview(&url) } else { url });
      if options.toast {
         toast("Profile link copied");
      }
   }
}
