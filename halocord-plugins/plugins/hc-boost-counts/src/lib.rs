mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Booster,
   Order,
};
use sunbird::plugin::{
   discord::get,
   json::Value,
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Image,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      copy,
      open_dialog,
      toast,
   },
};

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Sort {
   #[choice(value = "most", label = "Most boosts first")]
   Most,
   #[choice(value = "name", label = "By name")]
   Name,
}

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Click {
   #[choice(value = "mention", label = "Copy a mention")]
   Mention,
   #[choice(value = "id", label = "Copy their ID")]
   Id,
   #[choice(value = "name", label = "Copy their name")]
   Name,
   #[choice(value = "nothing", label = "Do nothing")]
   Nothing,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a server's right-click menu",
      default = "View Boosters"
   )]
   label:   String,
   #[setting(
      key = "sort",
      title = "Order",
      description = "How the list of boosters is sorted",
      default = Sort::Most
   )]
   sort:    Sort,
   #[setting(
      key = "showTotal",
      title = "Show the total",
      description = "Say how many boosts and people there are above the list",
      default = true
   )]
   total:   bool,
   #[setting(
      key = "showAvatars",
      title = "Show profile pictures",
      description = "Show each booster's profile picture beside their name",
      default = true
   )]
   avatars: bool,
   #[setting(
      key = "avatarSize",
      title = "Picture size",
      description = "How big each profile picture is, in pixels",
      default = 32.0
   )]
   size:    f64,
   #[setting(
      key = "listHeight",
      title = "List height",
      description = "The tallest the list grows before it scrolls, in pixels",
      default = 420.0
   )]
   height:  f64,
   #[setting(
      key = "onClick",
      title = "Clicking a name",
      description = "What clicking a booster's name does",
      default = Click::Mention
   )]
   click:   Click,
}

const MENU: u32 = 0;
const ROOT: u32 = 1;
const CLOSE: u32 = 2;
/// Name buttons are tagged from here, one per booster in list order.
const PERSON: u32 = 1000;

#[derive(Default)]
struct State {
   row:    Option<Action>,
   dialog: Option<Mounted>,
   shown:  Vec<Booster>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn add_row(label: String) -> Result<(), String> {
   STATE.with_borrow_mut(|state| state.row = None);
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
      add_menu_action(MENU, MenuTarget::Guild, &row).map_err(|err| format!("menu row: {}", err.name()))?;
   STATE.with_borrow_mut(|state| state.row = Some(action));
   Ok(())
}

/// One entry per boost. The body is a list, or an object holding it under `subscriptions`.
fn boosts(body: &Value) -> Vec<(u64, String, Option<String>)> {
   let list = match body.get("subscriptions") {
      Some(inner) => inner.items(),
      None => body.items(),
   };
   list.iter()
      .filter_map(|boost| {
         let user = boost.get("user")?;
         let id = user.get("id")?.text()?.parse::<u64>().ok()?;
         let name = user
            .get("global_name")
            .and_then(|name| name.text())
            .filter(|name| !name.is_empty())
            .or_else(|| user.get("username")?.text())
            .unwrap_or_else(|| id.to_string());
         let avatar = user.get("avatar").and_then(|hash| hash.text());
         Some((id, name, avatar))
      })
      .collect()
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text {
      value,
      style,
      color: None,
   })
}

fn build(people: &[Booster], options: &Options) -> Result<(Node, Node), UiError> {
   let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   if options.total {
      root.insert(&Node::create(ROOT, &text(logic::summary(people), TextStyle::Muted))?, None);
   }
   if people.is_empty() {
      root.insert(&Node::create(ROOT, &text("Nobody boosts this server.".to_owned(), TextStyle::Body))?, None);
   } else {
      let list = Node::create(ROOT, &Component::Scroll(Scroll {
         max_height: Some(options.height.clamp(120.0, 2000.0) as u32),
         columns:    1,
      }))?;
      let size = options.size.clamp(16.0, 128.0) as u32;
      for (at, person) in people.iter().enumerate() {
         let row = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center)))?;
         if options.avatars {
            let image = Component::Image(Image {
               url:    logic::avatar_url(person.id, person.avatar.as_deref(), size * 2),
               width:  size,
               height: size,
            });
            // A refused picture leaves the name on its own.
            if let Ok(picture) = Node::create(ROOT, &image) {
               row.insert(&picture, None);
            }
         }
         let name = if matches!(options.click, Click::Nothing) {
            Node::create(ROOT, &text(logic::line(person), TextStyle::Body))?
         } else {
            Node::create(PERSON + at as u32, &Component::Button(Button {
               label:    logic::line(person),
               icon:     None,
               style:    ButtonStyle::Ghost,
               active:   false,
               disabled: false,
            }))?
         };
         row.insert(&name, None);
         list.insert(&row, None);
      }
      root.insert(&list, None);
   }
   let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
   footer.insert(
      &Node::create(CLOSE, &Component::Button(Button {
         label:    "Close".to_owned(),
         icon:     None,
         style:    ButtonStyle::Primary,
         active:   false,
         disabled: false,
      }))?,
      None,
   );
   Ok((root, footer))
}

fn show(guild_name: Option<String>, people: Vec<Booster>) {
   let options = Options::load();
   let opened = build(&people, &options).and_then(|(root, footer)| {
      open_dialog(
         &Dialog {
            title:    "Boosters".to_owned(),
            subtitle: guild_name,
            size:     DialogSize::Small,
         },
         &root,
         Some(&footer),
      )
   });
   match opened {
      Ok(dialog) => STATE.with_borrow_mut(|state| {
         state.dialog = Some(dialog);
         state.shown = people;
      }),
      Err(err) => toast(&format!("Boosters: could not open the list ({})", err.name())),
   }
}

async fn guild_name(guild: u64) -> Option<String> {
   let response = get(format!("/guilds/{guild}")).await.ok()?;
   if response.status != 200 {
      return None;
   }
   Value::parse(&response.body)?.get("name")?.text()
}

struct BoostCounts;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read],
   description: "Adds View Boosters to a server's right-click menu, listing who boosts it and how many times",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for BoostCounts {
   async fn init() -> Result<(), String> {
      add_row(Options::load().label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label) {
         let _ = add_row(settings.label);
      }
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      // The same read Discord makes for the server's boost page.
      let response = match get(format!("/guilds/{id}/premium/subscriptions")).await {
         Ok(response) => response,
         Err(err) => {
            toast(&format!("Boosters: could not load them ({})", err.name()));
            return;
         },
      };
      if response.status != 200 {
         toast(&format!("Boosters: could not load them (HTTP {})", response.status));
         return;
      }
      let Some(body) = Value::parse(&response.body) else {
         toast("Boosters: Discord sent something unreadable");
         return;
      };
      let order = match Options::load().sort {
         Sort::Most => Order::Most,
         Sort::Name => Order::Name,
      };
      let people = logic::tally(boosts(&body), order);
      show(guild_name(id).await, people);
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (ROOT, Event::Dismissed) | (CLOSE, Event::Press) => {
            STATE.with_borrow_mut(|state| {
               state.dialog = None;
               state.shown.clear();
            });
         },
         (at, Event::Press) if at >= PERSON => {
            let Some(person) = STATE.with_borrow(|state| state.shown.get((at - PERSON) as usize).cloned())
            else {
               return;
            };
            let what = match Options::load().click {
               Click::Mention => format!("<@{}>", person.id),
               Click::Id => person.id.to_string(),
               Click::Name => person.name,
               Click::Nothing => return,
            };
            copy(&what);
            toast("Copied");
         },
         _ => {},
      }
   }
}
