//! Server Pinner, from TestCord: a row on a server's right-click menu pins or unpins it. The
//! original kept the list for a pinned servers category it never shipped, and so does this.

mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   settings::{
      self,
      Value as SettingValue,
   },
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      notify,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Server Pinner",
      description = "Enable Server Pinner plugin",
      default = true
   )]
   enabled: bool,
   #[setting(
      key = "showNotifications",
      title = "Notifications",
      description = "Show notifications for actions",
      default = true
   )]
   notices: bool,
   #[setting(
      key = "pinnedServers",
      title = "Pinned servers",
      description = "List of pinned servers (JSON format)",
      default = "[]"
   )]
   pinned:  String,
}

/// Two rows, each shown only when it applies, so the menu says "Pin" or "Unpin" as before:
/// a top-level row's words cannot change once it is added.
#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Pin,
   Unpin,
}

thread_local! {
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
}

fn pinned(options: &Options, guild: u64) -> bool {
   logic::parse(&options.pinned).contains(&guild.to_string())
}

struct ServerPinner;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [],
   enabled: false,
   description: "Allows pinning servers via context menu",
   version: "0.1.0",
   author: "HaloCord (from TestCord's Server Pinner by Bash and x2b)",
)]
impl Plugin for ServerPinner {
   async fn init() -> Result<(), String> {
      let mut rows = Vec::new();
      let labels = [(Hook::Pin, "📌 Pin this server"), (Hook::Unpin, "📌 Unpin this server")];
      for (tag, label) in labels {
         let row = MenuAction {
            row:         Choice { label: label.to_owned(), icon: None, danger: false },
            priority:    0,
            conditional: true,
            children:    Vec::new(),
         };
         match add_menu_action(tag.into(), MenuTarget::Guild, &row) {
            Ok(placed) => rows.push(placed),
            Err(err) => {
               write(Level::Info, &format!("server-pinner: no server menu row ({})", err.name()));
            },
         }
      }
      ROWS.set(rows);
      let options = Options::load();
      let count = logic::parse(&options.pinned).len();
      if count > 0 {
         write(Level::Info, &format!("server-pinner: {count} pinned server(s) loaded"));
      }
      if options.notices {
         notify("📌 Server Pinner enabled", Some("Right-click on a server to pin it"), false);
      }
      Ok(())
   }

   fn menu_action_visible(tag: Hook, _target: MenuTarget, id: u64) -> bool {
      let options = Options::load();
      options.enabled && (tag == Hook::Unpin) == pinned(&options, id)
   }

   async fn menu_action(tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let options = Options::load();
      let ids = logic::parse(&options.pinned);
      let guild = id.to_string();
      let (ids, title, body) = if tag == Hook::Unpin {
         let body = "Server has been removed from pinned servers";
         (logic::unpin(ids, &guild), "📌 Server unpinned", body)
      } else {
         let body = "Server has been added to pinned servers";
         (logic::pin(ids, &guild), "📌 Server pinned", body)
      };
      let _ = settings::set("pinnedServers", &SettingValue::Text(logic::render(&ids)));
      write(Level::Info, &format!("server-pinner: pinned servers saved: {} server(s)", ids.len()));
      if options.notices {
         notify(title, Some(body), false);
      }
   }
}
