mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::{Capped, Connection, Target};
use sunbird::plugin::{
   discord::get,
   host::defer,
   http::{
      Method,
      Request,
      fetch,
      open_url,
   },
   json::Value,
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Decorator,
      UiError,
      Image,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Piece,
      ProfileTab,
      Rendered,
      Space,
      Stack,
      Text,
      TextStyle,
      add_menu_action,
      add_profile_section,
      add_profile_tab,
      copy,
      open_page,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Spacing {
   #[choice(value = "compact", label = "Compact")]
   Compact,
   #[choice(value = "cozy", label = "Cozy")]
   Cozy,
   #[choice(value = "roomy", label = "Roomy")]
   Roomy,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "iconSize",
      title = "Icon size (px)",
      description = "How big each platform logo is drawn, from 1 to 256",
      default = 32.0
   )]
   icon_size:        f64,
   #[setting(
      key = "iconSpacing",
      title = "Icon margin",
      description = "The space between connections",
      default = Spacing::Cozy
   )]
   icon_spacing:     Spacing,
   #[setting(
      key = "showGithubOrgs",
      title = "Show GitHub organizations",
      description = "List the GitHub organizations a person belongs to. Asks api.github.com (free, no key)",
      default = true
   )]
   show_github_orgs: bool,
   #[setting(
      key = "showOnModal",
      title = "Connections tab on profiles",
      description = "A Connections tab on full profiles. Desktop has no profile tabs, so HaloCord adds a message menu row that opens the author's connections as a page",
      default = true
   )]
   show_on_modal:    bool,
   #[setting(
      key = "menuRow",
      title = "Row on a person's menu",
      description = "Show connections from a person's right-click menu, where the old popout showed them",
      default = true
   )]
   menu_row:         bool,
   #[setting(
      key = "menuLabel",
      title = "Menu row label",
      description = "The text of that row",
      default = "Show Connections"
   )]
   menu_label:       String,
   #[setting(
      key = "showIcons",
      title = "Platform logos",
      description = "Draw each platform's logo, loaded from the Simple Icons set on cdn.jsdelivr.net",
      default = true
   )]
   show_icons:       bool,
   #[setting(
      key = "showPlatform",
      title = "Name the platform",
      description = "Write the platform before each account name, like GitHub: name",
      default = true
   )]
   show_platform:    bool,
}

const TAB: u32 = 1;
const ROW: u32 = 2;
const PAGE: u32 = 3;
const SECTION: u32 = 4;
/// Tags from here up are the connection buttons on the page, by index.
const LINK: u32 = 100;
/// The most connections and organizations a page lists.
const MOST: usize = 200;
const ORGS_SHOWN: usize = 30;

#[derive(Default)]
struct State {
   row:      Option<Action>,
   tab:      Option<ProfileTab>,
   section:  Option<Decorator>,
   /// The open page or tab, and what each of its buttons does.
   page:     Option<Mounted>,
   links:    Vec<Target>,
   profiles: Option<Capped<u64, Vec<Connection>>>,
   orgs:     Option<Capped<String, Vec<String>>>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn ui(err: UiError) -> String {
   err.name().to_owned()
}

fn place_ui(options: &Options) {
   let row = if options.menu_row {
      let row = MenuAction {
         row:         Choice {
            label:  options.menu_label.clone(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    Vec::new(),
      };
      add_menu_action(ROW, MenuTarget::User, &row).ok()
   } else {
      None
   };
   let tab = options.show_on_modal.then(|| add_profile_tab(TAB, "Connections", 0).ok()).flatten();
   let section = add_profile_section(SECTION, "Connections", 0).ok();
   STATE.with_borrow_mut(|state| {
      state.row = row;
      state.tab = tab;
      state.section = section;
   });
}

/// The connected accounts on `user`'s profile, read once and kept.
async fn connections(user: u64) -> Result<Vec<Connection>, String> {
   let kept = STATE.with_borrow(|state| state.profiles.as_ref().and_then(|cache| cache.get(&user).cloned()));
   if let Some(kept) = kept {
      return Ok(kept);
   }
   let response = get(format!("/users/{user}/profile")).await.map_err(|err| err.name().to_owned())?;
   if response.status != 200 {
      return Err(format!("Discord answered {}", response.status));
   }
   let profile = Value::parse(&response.body).ok_or("the profile was not JSON")?;
   let list: Vec<Connection> = profile
      .get("connected_accounts")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .take(MOST)
      .filter_map(|account| {
         let text = |key: &str| account.get(key).and_then(|value| value.text());
         Some(Connection {
            kind:     text("type")?,
            id:       text("id").unwrap_or_default(),
            name:     text("name")?,
            verified: account.get("verified").and_then(|value| value.boolean()).unwrap_or(false),
         })
      })
      .collect();
   STATE.with_borrow_mut(|state| {
      state.profiles.get_or_insert_with(|| Capped::new(128)).put(user, list.clone());
   });
   Ok(list)
}

/// The GitHub organizations `name` belongs to, or none when GitHub says no.
async fn orgs(name: &str) -> Vec<String> {
   let key = name.to_lowercase();
   let kept = STATE.with_borrow(|state| state.orgs.as_ref().and_then(|cache| cache.get(&key).cloned()));
   if let Some(kept) = kept {
      return kept;
   }
   let request = Request {
      method:  Method::Get,
      url:     format!("https://api.github.com/users/{}/orgs", logic::encode(name)),
      headers: vec![
         ("Accept".to_owned(), "application/vnd.github+json".to_owned()),
         ("User-Agent".to_owned(), "HaloCord-Sunbird".to_owned()),
      ],
      body:    None,
   };
   let found = match fetch(request).await {
      Ok(response) if response.status == 200 => {
         Value::parse(&String::from_utf8_lossy(&response.body))
            .map(|list| {
               list
                  .items()
                  .iter()
                  .filter_map(|org| org.get("login").and_then(|login| login.text()))
                  .take(ORGS_SHOWN)
                  .collect()
            })
            .unwrap_or_default()
      },
      _ => Vec::new(),
   };
   STATE.with_borrow_mut(|state| {
      state.orgs.get_or_insert_with(|| Capped::new(64)).put(key, found.clone());
   });
   found
}

fn node(tag: u32, component: &Component) -> Result<Node, String> {
   Node::create(tag, component).map_err(ui)
}

fn line(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

/// The page for `list`, and what each button on it does.
async fn page(list: &[Connection], options: &Options) -> Result<(Node, Vec<Target>), String> {
   let gap = match options.icon_spacing {
      Spacing::Compact => Space::Xs,
      Spacing::Cozy => Space::Sm,
      Spacing::Roomy => Space::Md,
   };
   let stack = |wrap| Stack { gap, align: Align::Center, wrap };
   let root = node(PAGE, &Component::Column(Stack { gap, align: Align::Stretch, wrap: false }))?;
   if list.is_empty() {
      root.insert(&node(PAGE, &line("No connected accounts".to_owned(), TextStyle::Muted))?, None);
      return Ok((root, Vec::new()));
   }
   let size = logic::icon_size(options.icon_size);
   let mut links = Vec::new();
   let mut add = |row: &Node, icon: Option<String>, label: String, target: Target| -> Result<(), String> {
      let tag = LINK + u32::try_from(links.len()).unwrap_or(u32::MAX - LINK);
      if let Some(url) = icon.filter(|_| options.show_icons)
         && let Ok(image) = Node::create(tag, &Component::Image(Image { url, width: size, height: size })) {
            row.insert(&image, None);
         }
      row.insert(
         &node(tag, &Component::Button(Button {
            label,
            icon: None,
            style: ButtonStyle::Secondary,
            active: false,
            disabled: false,
         }))?,
         None,
      );
      links.push(target);
      Ok(())
   };
   let row = node(PAGE, &Component::Row(stack(true)))?;
   for connection in list {
      let label = logic::label(connection, options.show_platform);
      add(&row, logic::icon_url(&connection.kind), label, logic::target(connection))?;
   }
   root.insert(&row, None);
   if options.show_github_orgs {
      for github in list.iter().filter(|connection| connection.kind == "github") {
         let found = orgs(&github.name).await;
         if found.is_empty() {
            continue;
         }
         root.insert(&node(PAGE, &line(format!("{}'s GitHub organizations", github.name), TextStyle::Label))?, None);
         let row = node(PAGE, &Component::Row(stack(true)))?;
         for login in found {
            let url = format!("https://github.com/{}", logic::encode(&login));
            add(&row, logic::icon_url("github"), login, Target::Open(url))?;
         }
         root.insert(&row, None);
      }
   }
   Ok((root, links))
}

/// Shows `user`'s connections on a page, or in the profile tab when `tab` is set.
async fn show(user: u64, tab: bool) {
   let options = Options::load();
   let list = match connections(user).await {
      Ok(list) => list,
      Err(err) => {
         toast(&format!("Could not read connections: {err}"));
         return;
      },
   };
   let built = match page(&list, &options).await {
      Ok(built) => built,
      Err(err) => {
         toast(&format!("Could not draw connections: {err}"));
         return;
      },
   };
   let (root, links) = built;
   let mounted = if tab {
      STATE.with_borrow(|state| state.tab.as_ref().map(|tab| tab.show(user, &root).map_err(ui)))
   } else {
      Some(open_page("Connections", &root).map_err(ui))
   };
   match mounted {
      Some(Ok(mounted)) => {
         STATE.with_borrow_mut(|state| {
            state.page = Some(mounted);
            state.links = links;
         });
      },
      Some(Err(err)) => toast(&format!("Could not open connections: {err}")),
      None => {},
   }
}

fn press(index: usize) {
   let target = STATE.with_borrow(|state| state.links.get(index).cloned());
   match target {
      Some(Target::Open(url)) => {
         if open_url(&url).is_err() {
            copy(&url);
            toast("Link copied");
         }
      },
      Some(Target::Copy(name)) => {
         copy(&name);
         toast("Copied to clipboard");
      },
      None => {},
   }
}

struct ShowConnections;

#[sunbird_sdk::plugin(
   platform: ["desktop", "android", "ios"],
   settings: Options,
   grants: [discord_read, http],
   description: "Shows a person's connected accounts, each opening its page or copying its name, with GitHub organizations on request",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for ShowConnections {
   async fn init() -> Result<(), String> {
      place_ui(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::MenuRow | OptionsKey::MenuLabel | OptionsKey::ShowOnModal) {
         place_ui(&settings);
      }
      if matches!(key, OptionsKey::ShowGithubOrgs) {
         STATE.with_borrow_mut(|state| state.orgs = None);
      }
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      show(id, false).await;
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (TAB, Event::Opened(user)) => show(user, true).await,
         (PAGE, Event::Dismissed) => {
            STATE.with_borrow_mut(|state| {
               state.page = None;
               state.links.clear();
            });
         },
         (tag, Event::Press) if tag >= LINK => press((tag - LINK) as usize),
         _ => {},
      }
   }

   fn render(tag: u32, id: u64) -> Option<Rendered> {
      if tag != SECTION {
         return None;
      }
      let kept = STATE.with_borrow(|state| state.profiles.as_ref().and_then(|cache| cache.get(&id).cloned()));
      let Some(list) = kept else {
         defer(SECTION, id);
         return None;
      };
      (!list.is_empty()).then(|| {
         Rendered {
            pieces: vec![Piece { text: logic::summary(&list), color: None, icons: Vec::new() }],
            tint:   None,
         }
      })
   }

   async fn deferred(tag: u32, id: u64) {
      if tag != SECTION {
         return;
      }
      if connections(id).await.is_err() {
         // Keep an empty list so a broken read is not retried on every draw.
         STATE.with_borrow_mut(|state| {
            state.profiles.get_or_insert_with(|| Capped::new(128)).put(id, Vec::new());
         });
      }
      STATE.with_borrow(|state| {
         if let Some(section) = &state.section {
            section.invalidate(Some(id));
         }
      });
   }
}
