mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::{Capped, Group, Repo, Sort};
use sunbird::plugin::{
   discord::get,
   host::defer,
   http::{
      FetchError,
      Method,
      Request,
      fetch,
      open_url,
   },
   json::{
      Kind,
      Value,
   },
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Decorator,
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
      UiError,
      add_menu_action,
      add_profile_section,
      add_profile_tab,
      copy,
      open_page,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "showStars", title = "Show repository stars", description = "Show repository stars", default = true)]
   stars:     bool,
   #[setting(key = "showLanguage", title = "Show repository language", description = "Show repository language", default = true)]
   language:  bool,
   #[setting(
      key = "languageIcons",
      title = "Language pictures",
      description = "Draw each repository's language logo, loaded from the devicon set on cdn.jsdelivr.net",
      default = true
   )]
   icons:     bool,
   #[setting(
      key = "showOrgs",
      title = "Organization repositories",
      description = "Also list the repositories of each GitHub organization the person belongs to, one tab each",
      default = true
   )]
   orgs:      bool,
   #[setting(
      key = "perPage",
      title = "Repositories per list",
      description = "How many repositories GitHub sends for each account, from 1 to 100",
      default = 30.0
   )]
   per_page:  f64,
   #[setting(
      key = "showOnModal",
      title = "GitHub tab on profiles",
      description = "A GitHub tab on full profiles. Desktop has no profile tabs, so HaloCord adds a message menu row that opens the author's repositories as a page",
      default = true
   )]
   tab:       bool,
   #[setting(
      key = "menuRow",
      title = "Row on a person's menu",
      description = "Show repositories from a person's right-click menu, where the original's profile card opened them",
      default = true
   )]
   row:       bool,
   #[setting(key = "menuLabel", title = "Menu row label", description = "The text of that row", default = "GitHub Repositories")]
   label:     String,
}

const TAB: u32 = 1;
const ROW: u32 = 2;
const PAGE: u32 = 3;
const SECTION: u32 = 4;
const SORT: u32 = 5;
/// Tags from here are the group tabs, by index.
const GROUP: u32 = 100;
/// Tags from here are the repository buttons, by index.
const REPO: u32 = 1000;

/// One person's repositories, grouped, or why there are none.
#[derive(Clone)]
enum Loaded {
   Groups(Vec<Group>),
   NoGitHub,
   Failed(String),
}

/// The open page: its nodes, which group shows, and how organisations are sorted.
struct Shown {
   _page:  Mounted,
   root:   Node,
   body:   Option<Node>,
   groups: Vec<Group>,
   active: String,
   sort:   Sort,
   links:  Vec<String>,
}

#[derive(Default)]
struct State {
   row:     Option<Action>,
   tab:     Option<ProfileTab>,
   section: Option<Decorator>,
   shown:   Option<Shown>,
   kept:    Option<Capped<u64, Loaded>>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn ui(err: UiError) -> String {
   err.name().to_owned()
}

fn place_ui(options: &Options) {
   let row = options
      .row
      .then(|| {
         let row = MenuAction {
            row:         Choice { label: options.label.clone(), icon: None, danger: false },
            priority:    0,
            conditional: false,
            children:    Vec::new(),
         };
         add_menu_action(ROW, MenuTarget::User, &row).ok()
      })
      .flatten();
   let tab = options.tab.then(|| add_profile_tab(TAB, "GitHub", 0).ok()).flatten();
   let section = add_profile_section(SECTION, "GitHub Repositories", 0).ok();
   STATE.with_borrow_mut(|state| {
      state.row = row;
      state.tab = tab;
      state.section = section;
   });
}

/// Asks GitHub's public API, with a plain client name and nothing about the user.
async fn github(path: &str) -> Result<Value, String> {
   let request = Request {
      method:  Method::Get,
      url:     format!("https://api.github.com{path}"),
      headers: vec![
         ("Accept".to_owned(), "application/vnd.github+json".to_owned()),
         ("User-Agent".to_owned(), "HaloCord-Sunbird".to_owned()),
      ],
      body:    None,
   };
   match fetch(request).await {
      Ok(response) if response.status == 200 => {
         Value::parse(&String::from_utf8_lossy(&response.body)).ok_or_else(|| "GitHub's answer was not readable".to_owned())
      },
      Ok(response) if response.status == 403 || response.status == 429 => Err("GitHub is limiting requests, try again later".to_owned()),
      Ok(response) => Err(format!("GitHub answered {}", response.status)),
      Err(err) => Err(format!("could not reach GitHub ({})", match err {
         FetchError::BadUrl => "bad address".to_owned(),
         FetchError::Timeout => "timed out".to_owned(),
         FetchError::TooLarge => "answer too large".to_owned(),
         FetchError::Network(why) => why,
      })),
   }
}

fn repos(list: &Value) -> Vec<Repo> {
   if list.kind() != Kind::Array {
      return Vec::new();
   }
   let mut out: Vec<Repo> = list
      .items()
      .iter()
      .filter_map(|repo| {
         let text = |key: &str| repo.get(key).and_then(|v| v.text()).unwrap_or_default();
         Some(Repo {
            name:        repo.get("name")?.text()?,
            url:         text("html_url"),
            description: text("description"),
            stars:       repo.get("stargazers_count").and_then(|v| v.unsigned()).unwrap_or(0),
            language:    text("language"),
         })
      })
      .collect();
   logic::by_stars(&mut out);
   out
}

/// The person's GitHub account from their Discord profile, as (login, account id).
async fn account(user: u64) -> Result<Option<(String, String)>, String> {
   let response = get(format!("/users/{user}/profile")).await.map_err(|err| err.name().to_owned())?;
   if response.status != 200 {
      return Err(format!("Discord answered {}", response.status));
   }
   let profile = Value::parse(&response.body).ok_or("the profile was not readable")?;
   Ok(profile.get("connected_accounts").map(|list| list.items()).unwrap_or_default().iter().find_map(|account| {
      (account.get("type")?.text()? == "github").then_some(())?;
      Some((account.get("name")?.text()?, account.get("id").and_then(|v| v.text()).unwrap_or_default()))
   }))
}

async fn load_fresh(user: u64, options: &Options) -> Loaded {
   let (name, id) = match account(user).await {
      Ok(Some(found)) => found,
      Ok(None) => return Loaded::NoGitHub,
      Err(why) => return Loaded::Failed(why),
   };
   let Some(name) = logic::login(&name) else { return Loaded::Failed("the GitHub name looks wrong".to_owned()) };
   let per = logic::per_page(options.per_page);
   let info = github(&format!("/users/{name}")).await.ok();
   let shown_name = info.as_ref().and_then(|i| i.get("login")?.text()).unwrap_or_else(|| name.clone());
   let avatar = info.as_ref().and_then(|i| i.get("avatar_url")?.text());
   // By account id first, so a renamed account still works, then by name.
   let by_id = if id.chars().all(|c| c.is_ascii_digit()) && !id.is_empty() {
      github(&format!("/user/{id}/repos?sort=stars&direction=desc&per_page={per}")).await.ok()
   } else {
      None
   };
   let personal = match by_id {
      Some(list) => repos(&list),
      None => match github(&format!("/users/{name}/repos?sort=stars&direction=desc&per_page={per}")).await {
         Ok(list) => repos(&list),
         Err(why) => return Loaded::Failed(why),
      },
   };
   let mut orgs = Vec::new();
   if options.orgs {
      let list = github(&format!("/users/{name}/orgs")).await.map(|l| l.items()).unwrap_or_default();
      for org in list.iter().take(logic::MOST_ORGS) {
         let Some(login) = org.get("login").and_then(|l| l.text()).and_then(|l| logic::login(&l)) else { continue };
         let found = github(&format!("/orgs/{login}/repos?sort=stars&direction=desc&per_page={per}")).await.map(|l| repos(&l)).unwrap_or_default();
         orgs.push((login, org.get("avatar_url").and_then(|a| a.text()), found));
      }
   }
   Loaded::Groups(logic::groups(&shown_name, avatar, personal, orgs))
}

async fn load(user: u64) -> Loaded {
   if let Some(kept) = STATE.with_borrow(|state| state.kept.as_ref().and_then(|k| k.get(&user).cloned())) {
      return kept;
   }
   let loaded = load_fresh(user, &Options::load()).await;
   STATE.with_borrow_mut(|state| state.kept.get_or_insert_with(|| Capped::new(logic::MOST_KEPT)).put(user, loaded.clone()));
   loaded
}

fn node(tag: u32, component: &Component) -> Result<Node, String> {
   Node::create(tag, component).map_err(ui)
}

fn text(value: String, style: TextStyle, color: Option<u32>) -> Component {
   Component::Text(Text { value, style, color })
}

fn button(label: String, style: ButtonStyle, active: bool) -> Component {
   Component::Button(Button { label, icon: None, style, active, disabled: false })
}

/// The tabs and the active group's repositories, and the link behind each repository button.
fn body(shown: &Shown, options: &Options) -> Result<(Node, Vec<String>), String> {
   let column = |gap| Component::Column(Stack { gap, align: Align::Stretch, wrap: false });
   let row = |gap, wrap| Component::Row(Stack { gap, align: Align::Center, wrap });
   let body = node(PAGE, &column(Space::Md))?;
   let can_sort = shown.groups.len() > 2;
   if shown.groups.len() > 1 || can_sort {
      let tabs = node(PAGE, &row(Space::Sm, true))?;
      for (i, group) in shown.groups.iter().enumerate() {
         let tag = GROUP + u32::try_from(i).unwrap_or(0);
         if let Some(url) = group.avatar.clone().filter(|_| options.icons)
            && let Ok(image) = Node::create(tag, &Component::Image(Image { url, width: 20, height: 20 })) {
               tabs.insert(&image, None);
            }
         let label = format!("{} {}", group.label, group.repos.len());
         tabs.insert(&node(tag, &button(label, ButtonStyle::Pill, group.key == shown.active))?, None);
      }
      if can_sort {
         tabs.insert(&node(SORT, &button(shown.sort.label().to_owned(), ButtonStyle::Ghost, false))?, None);
      }
      body.insert(&tabs, None);
   }
   let mut links = Vec::new();
   let group = shown.groups.iter().find(|g| g.key == shown.active).or_else(|| shown.groups.first());
   for repo in group.map(|g| g.repos.as_slice()).unwrap_or_default().iter().take(logic::MOST_SHOWN) {
      let tag = REPO + u32::try_from(links.len()).unwrap_or(0);
      let card = node(PAGE, &row(Space::Sm, false))?;
      if options.icons
         && let Ok(image) = Node::create(tag, &Component::Image(Image { url: logic::language_icon(&repo.language), width: 32, height: 32 })) {
            card.insert(&image, None);
         }
      let info = node(PAGE, &column(Space::Xs))?;
      info.insert(&node(tag, &button(repo.name.clone(), ButtonStyle::Secondary, false))?, None);
      if !repo.description.is_empty() {
         info.insert(&node(PAGE, &text(repo.description.clone(), TextStyle::Muted, None))?, None);
      }
      let meta = logic::meta(repo, options.language, options.stars);
      if !meta.is_empty() {
         let color = (options.language && !repo.language.is_empty()).then(|| logic::language_color(&repo.language));
         info.insert(&node(PAGE, &text(meta, TextStyle::Muted, color))?, None);
      }
      card.insert(&info, None);
      body.insert(&card, None);
      links.push(repo.url.clone());
   }
   Ok((body, links))
}

/// Swaps the page's tabs and list for fresh ones after a tab or sort change.
fn redraw(state: &mut State) {
   let options = Options::load();
   let Some(shown) = state.shown.as_mut() else { return };
   logic::sort_groups(&mut shown.groups, shown.sort);
   match body(shown, &options) {
      Ok((fresh, links)) => {
         if let Some(old) = shown.body.take() {
            shown.root.remove(&old);
         }
         shown.root.insert(&fresh, None);
         shown.body = Some(fresh);
         shown.links = links;
      },
      Err(err) => toast(&format!("GitHub Repos: could not draw ({err})")),
   }
}

/// Opens `user`'s repositories on a page, or in the profile tab when `tab` is set.
async fn show(user: u64, tab: bool) {
   let loaded = load(user).await;
   let root = match node(PAGE, &Component::Column(Stack { gap: Space::Md, align: Align::Stretch, wrap: false })) {
      Ok(root) => root,
      Err(err) => return toast(&format!("GitHub Repos: {err}")),
   };
   let (groups, empty) = match loaded {
      Loaded::Groups(groups) => (groups, "No public GitHub repositories".to_owned()),
      Loaded::NoGitHub => (Vec::new(), "No GitHub account connected".to_owned()),
      Loaded::Failed(why) => (Vec::new(), format!("Error: {why}")),
   };
   if groups.is_empty()
      && let Ok(line) = node(PAGE, &text(empty, TextStyle::Muted, None)) {
         root.insert(&line, None);
      }
   let mounted = if tab {
      STATE.with_borrow(|state| state.tab.as_ref().map(|t| t.show(user, &root).map_err(ui)))
   } else {
      Some(open_page("GitHub Repositories", &root).map_err(ui))
   };
   match mounted {
      Some(Ok(page)) => STATE.with_borrow_mut(|state| {
         let active = groups.first().map(|g| g.key.clone()).unwrap_or_default();
         state.shown = Some(Shown { _page: page, root, body: None, groups, active, sort: Sort::Count, links: Vec::new() });
         redraw(state);
      }),
      Some(Err(err)) => toast(&format!("GitHub Repos: could not open ({err})")),
      None => {},
   }
}

fn press(index: usize) {
   let url = STATE.with_borrow(|state| state.shown.as_ref().and_then(|s| s.links.get(index).cloned()));
   if let Some(url) = url.filter(|u| !u.is_empty())
      && open_url(&url).is_err() {
         copy(&url);
         toast("Link copied");
      }
}

struct GitHubRepos;

#[sunbird_sdk::plugin(
   platform: ["desktop", "android", "ios"],
   settings: Options,
   grants: [discord_read, http],
   description: "Displays a user's public GitHub repositories in their profile",
   version: "0.1.1",
   author: "DavidHiFi",
   enabled: false,
   warning: "Asks api.github.com (free, no key) for a person's public repositories when you open them",
)]
impl Plugin for GitHubRepos {
   async fn init() -> Result<(), String> {
      place_ui(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Row | OptionsKey::Label | OptionsKey::Tab => place_ui(&settings),
         OptionsKey::Orgs | OptionsKey::PerPage => STATE.with_borrow_mut(|state| state.kept = None),
         _ => STATE.with_borrow_mut(redraw),
      }
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      show(id, false).await;
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (TAB, Event::Opened(user)) => show(user, true).await,
         (PAGE, Event::Dismissed) => STATE.with_borrow_mut(|state| state.shown = None),
         (SORT, Event::Press) => STATE.with_borrow_mut(|state| {
            if let Some(shown) = state.shown.as_mut() {
               shown.sort = shown.sort.flip();
            }
            redraw(state);
         }),
         (tag, Event::Press) if (GROUP..REPO).contains(&tag) => STATE.with_borrow_mut(|state| {
            if let Some(shown) = state.shown.as_mut()
               && let Some(group) = shown.groups.get((tag - GROUP) as usize) {
                  shown.active = group.key.clone();
               }
            redraw(state);
         }),
         (tag, Event::Press) if tag >= REPO => press((tag - REPO) as usize),
         _ => {},
      }
   }

   fn render(tag: u32, id: u64) -> Option<Rendered> {
      if tag != SECTION {
         return None;
      }
      let kept = STATE.with_borrow(|state| state.kept.as_ref().and_then(|k| k.get(&id).cloned()));
      let Some(loaded) = kept else {
         defer(SECTION, id);
         return None;
      };
      let Loaded::Groups(groups) = loaded else { return None };
      let personal = groups.iter().find(|g| g.key == logic::PERSONAL)?;
      Some(Rendered { pieces: vec![Piece { text: logic::summary(&personal.repos), color: None, icons: Vec::new() }], tint: None })
   }

   async fn deferred(tag: u32, id: u64) {
      if tag != SECTION {
         return;
      }
      load(id).await;
      STATE.with_borrow(|state| {
         if let Some(section) = &state.section {
            section.invalidate(Some(id));
         }
      });
   }
}
