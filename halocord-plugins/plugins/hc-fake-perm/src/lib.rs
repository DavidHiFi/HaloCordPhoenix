//! Pretend moderator rows. Nothing here talks to Discord: every action changes this screen only.
//!
//! The original also takes a kicked or disconnected person out of the member and voice lists by
//! hiding their elements. Phoenix has no hook to hide one person there, so those end with the
//! toast alone.

mod logic;

use std::{
   cell::RefCell,
   collections::{HashMap, HashSet},
};

use exports::sunbird::plugin::ui_handler;
use logic::{Names, Role, Voice};
use sunbird::plugin::{
   entities::Message,
   host::current_user,
   json::Value,
   log::{Level, write},
   rewrite::{LocalOverride, hide_message, rename_user},
   stores::{Cell, sql},
   types::{Icon, Place},
   ui::{
      Action, Align, Button, ButtonStyle, Choice, Component, Dialog, DialogSize, Input, InputStyle,
      MenuAction, MenuTarget, MessageAction, Mounted, Node, Scroll, Select, SelectEntry, Space,
      Stack, Text, TextStyle, UiError, add_menu_action, add_message_action, current_place,
      open_dialog, toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "enabled",
      title = "Enable fake permissions in right-click menu",
      description = "Adds the moderator rows to a person's and a message's menu in servers. Nothing is sent: every action only changes your own screen",
      default = false
   )]
   enabled: bool,
}

const DELETE: u32 = 1;
const DELETE_OWN: u32 = 2;
const RENAME: u32 = 10;
const MUTE: u32 = 11;
const DEAFEN: u32 = 12;
const DISCONNECT: u32 = 13;
const TIMEOUT: u32 = 14;
const KICK: u32 = 15;
const BAN: u32 = 16;
const ROLES: u32 = 17;
const MOVE: u32 = 18;

/// The original's rows, in its order.
const USER_ROWS: [(u32, &str, bool); 9] = [
   (RENAME, "Change Nickname", false),
   (ROLES, "Roles", false),
   (MOVE, "Move to", false),
   (MUTE, "Server Mute", true),
   (DEAFEN, "Server Deafen", true),
   (DISCONNECT, "Disconnect", true),
   (TIMEOUT, "Timeout", true),
   (KICK, "Kick", true),
   (BAN, "Ban", true),
];

const DIALOG: u32 = 20;
const NICKNAME: u32 = 21;
const REASON: u32 = 22;
const CANCEL: u32 = 23;
const CONFIRM: u32 = 24;
const BAN_REASON: u32 = 25;
const BAN_DELETE: u32 = 26;
const DURATION: u32 = 27;
const ROLE_SEARCH: u32 = 28;
const ROLE_PICK: u32 = 1000;

const ROLE_ROWS: &str = "SELECT json_extract(CAST(v AS TEXT), '$.roles') FROM guilds WHERE k = \
                         printf('%020d', ?1)";
const VOICE_ROWS: &str = "SELECT ltrim(substr(k, 22), '0'), json_extract(CAST(v AS TEXT), \
                          '$.name'), json_extract(CAST(v AS TEXT), '$.position') FROM channels \
                          WHERE k >= printf('%020d:', ?1) AND k < printf('%020d;', ?1) AND \
                          json_extract(CAST(v AS TEXT), '$.type') IN (2, 13)";
const MEMBER_ROLES: &str = "SELECT ltrim(substr(k, 22), '0'), json_extract(CAST(v AS TEXT), \
                            '$.roles') FROM members WHERE k >= printf('%020d:', ?1) AND k < \
                            printf('%020d;', ?1) LIMIT 5000";
const NAMES: &str = "SELECT json_extract(CAST(u.v AS TEXT), '$.username'), \
                     json_extract(CAST(u.v AS TEXT), '$.global_name'), (SELECT \
                     json_extract(CAST(m.v AS TEXT), '$.nick') FROM members m WHERE m.k = \
                     printf('%020d:%020d', ?2, ?1)) FROM users u WHERE u.k = printf('%020d', ?1)";

enum Kind {
   Rename {
      guild: u64,
   },
   Kick,
   Ban {
      reason: Option<usize>,
      /// The box "Other" opens, and whether it is on screen.
      other: Node,
      shown: bool,
      holder: Node,
   },
   Timeout {
      length: usize,
   },
   AddRole {
      list: Node,
      rows: Vec<Node>,
   },
}

/// An open moderation box, for one person.
struct Form {
   user: u64,
   names: Names,
   kind: Kind,
   text: String,
   _dialog: Mounted,
}

#[derive(Default)]
struct State {
   enabled: bool,
   rows: Vec<Action>,
   form: Option<Form>,
   /// The server `roles`, `voices` and `members` are about.
   guild: Option<u64>,
   roles: Vec<Role>,
   voices: Vec<Voice>,
   /// Which roles each cached member has.
   members: HashMap<u64, HashSet<u64>>,
   /// Fake nicknames, each kept on screen by its override.
   nicks: HashMap<u64, (String, LocalOverride)>,
   /// Fake deleted messages.
   deleted: Vec<LocalOverride>,
   muted: HashSet<u64>,
   deafened: HashSet<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn choice(label: &str, danger: bool) -> Choice {
   Choice {
      label: label.to_owned(),
      icon: None,
      danger,
   }
}

fn cell_text(cell: &Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
   .filter(|text| !text.is_empty())
}

async fn cached(query: &str, args: Vec<String>) -> Vec<Vec<Option<String>>> {
   match sql(query.to_owned(), args).await {
      Ok(found) => found
         .rows
         .iter()
         .map(|row| row.iter().map(cell_text).collect())
         .collect(),
      Err(err) => {
         write(Level::Warn, &format!("hc-fake-perm: cache: {err}"));
         Vec::new()
      }
   }
}

fn id_of(value: &Value) -> Option<u64> {
   value
      .text()
      .and_then(|text| text.parse().ok())
      .or_else(|| value.unsigned())
}

/// A server's roles from the highest down, without @everyone.
fn read_roles(guild: u64, list: &Value) -> Vec<Role> {
   let mut roles: Vec<(i64, Role)> = list
      .items()
      .iter()
      .filter_map(|role| {
         let id = role
            .get("id")
            .as_ref()
            .and_then(id_of)
            .filter(|id| *id != guild)?;
         let color = role
            .get("color")
            .and_then(|color| color.unsigned())
            .unwrap_or(0);
         Some((
            role
               .get("position")
               .and_then(|at| at.integer())
               .unwrap_or(0),
            Role {
               id,
               name: role.get("name")?.text()?,
               color: u32::try_from(color).unwrap_or(0),
            },
         ))
      })
      .collect();
   roles.sort_by_key(|(position, role)| (std::cmp::Reverse(*position), role.id));
   roles.into_iter().map(|(_, role)| role).collect()
}

/// Learns the open server's roles, voice channels and who has which role, then lists them in the
/// submenus. A submenu's length is fixed when its row is added, so each server adds the rows again.
async fn learn(guild: Option<u64>) {
   let known = STATE.with_borrow(|state| !state.enabled || state.guild == guild);
   if known {
      return;
   }
   let Some(id) = guild else {
      STATE.with_borrow_mut(|state| state.guild = None);
      return;
   };
   let key = vec![id.to_string()];
   let roles = cached(ROLE_ROWS, key.clone())
      .await
      .into_iter()
      .next()
      .and_then(|mut row| row.pop().flatten())
      .and_then(|text| Value::parse(&text))
      .map(|list| read_roles(id, &list))
      .unwrap_or_default();
   let voices = cached(VOICE_ROWS, key.clone())
      .await
      .into_iter()
      .filter_map(|row| {
         let mut cells = row.into_iter();
         Some(Voice {
            id: cells.next()??.parse().ok()?,
            name: cells.next()??,
            position: cells
               .next()
               .flatten()
               .and_then(|at| at.parse().ok())
               .unwrap_or(0),
         })
      })
      .collect();
   let members = cached(MEMBER_ROLES, key)
      .await
      .into_iter()
      .filter_map(|row| {
         let mut cells = row.into_iter();
         let user = cells.next()??.parse().ok()?;
         let list = Value::parse(&cells.next()??)?;
         Some((user, list.items().iter().filter_map(id_of).collect()))
      })
      .collect();
   if current_place().guild != guild {
      return;
   }
   let ready = STATE.with_borrow_mut(|state| {
      state.guild = guild;
      state.roles = roles;
      state.voices = logic::in_order(voices);
      state.members = members;
      state.enabled
   });
   if ready {
      place_rows();
   }
}

/// The Roles submenu for `user`: each role with a filled dot when they have it.
fn role_rows(state: &State, user: u64) -> Vec<Choice> {
   if state.roles.is_empty() {
      return vec![choice("No roles", false)];
   }
   let has = state.members.get(&user);
   state
      .roles
      .iter()
      .map(|role| Choice {
         label: role.name.clone(),
         icon: Some(Icon::Svg(logic::role_svg(
            role.color,
            has.is_some_and(|roles| roles.contains(&role.id)),
         ))),
         danger: false,
      })
      .chain([choice("+ Add a role", false)])
      .collect()
}

fn voice_rows(state: &State) -> Vec<Choice> {
   if state.voices.is_empty() {
      return vec![choice("No voice channels", false)];
   }
   state
      .voices
      .iter()
      .map(|channel| choice(&channel.name, false))
      .collect()
}

/// Adds every row again.
fn place_rows() {
   STATE.with_borrow_mut(|state| state.rows.clear());
   let mut rows = Vec::new();
   for (tag, label) in [
      (DELETE, "Delete message"),
      (DELETE_OWN, "Delete for me (fake)"),
   ] {
      let row = MessageAction {
         row: choice(label, true),
         priority: 0,
         conditional: true,
         children: Vec::new(),
      };
      match add_message_action(tag, &row) {
         Ok(action) => rows.push(action),
         Err(err) => write(
            Level::Warn,
            &format!("hc-fake-perm: no {label} row: {}", err.name()),
         ),
      }
   }
   for (tag, label, danger) in USER_ROWS {
      let children = STATE.with_borrow(|state| match tag {
         ROLES => role_rows(state, 0),
         MOVE => voice_rows(state),
         _ => Vec::new(),
      });
      let row = MenuAction {
         row: choice(label, danger),
         priority: 0,
         conditional: true,
         children,
      };
      match add_menu_action(tag, MenuTarget::User, &row) {
         Ok(action) => rows.push(action),
         Err(err) => write(
            Level::Warn,
            &format!("hc-fake-perm: no {label} row: {}", err.name()),
         ),
      }
   }
   STATE.with_borrow_mut(|state| state.rows = rows);
}

/// Adds the rows while the setting is on, and takes them and every fake change down while it is off.
async fn switch(enabled: bool) {
   let old = STATE.with_borrow_mut(|state| {
      std::mem::replace(
         state,
         State {
            enabled,
            ..State::default()
         },
      )
   });
   drop(old);
   if enabled {
      place_rows();
      learn(current_place().guild).await;
   }
}

fn text(value: &str, style: TextStyle) -> Result<Node, UiError> {
   Node::create(
      DIALOG,
      &Component::Text(Text {
         value: value.to_owned(),
         style,
         color: None,
      }),
   )
}

fn button(tag: u32, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(
      tag,
      &Component::Button(Button {
         label: label.to_owned(),
         icon: None,
         style,
         active: false,
         disabled: false,
      }),
   )
}

fn input(tag: u32, initial: &str, placeholder: &str, multiline: bool) -> Result<Node, UiError> {
   Node::create(
      tag,
      &Component::Input(Input {
         initial: initial.to_owned(),
         placeholder: placeholder.to_owned(),
         style: InputStyle::Plain,
         multiline,
      }),
   )
}

fn column() -> Result<Node, UiError> {
   Node::create(
      DIALOG,
      &Component::Column(Stack {
         gap: Space::Sm,
         align: Align::Stretch,
         wrap: false,
      }),
   )
}

/// A fixed list to pick from, whose values are the places in it.
fn entries(list: &[&str], selected: Option<usize>) -> Select {
   Select {
      entries: list
         .iter()
         .enumerate()
         .map(|(at, label)| SelectEntry {
            value: at.to_string(),
            label: (*label).to_owned(),
         })
         .collect(),
      selected: selected.map(|at| at.to_string()),
   }
}

/// Fills the Add a role list with the roles matching `search`.
fn list_roles(
   list: &Node,
   roles: &[Role],
   has: Option<&HashSet<u64>>,
   search: &str,
) -> Result<Vec<Node>, UiError> {
   let mut rows = Vec::new();
   for at in logic::matching(roles, search) {
      let role = &roles[at];
      let has = has.is_some_and(|roles| roles.contains(&role.id));
      let row = Node::create(
         ROLE_PICK.saturating_add(u32::try_from(at).unwrap_or(u32::MAX)),
         &Component::Button(Button {
            label: role.name.clone(),
            icon: Some(Icon::Svg(logic::role_svg(role.color, has))),
            style: ButtonStyle::Ghost,
            active: false,
            disabled: false,
         }),
      )?;
      list.insert(&row, None);
      rows.push(row);
   }
   Ok(rows)
}

/// A box's title, its confirm button and what it holds.
type Built = (String, Option<(&'static str, ButtonStyle)>, Kind);

fn build(root: &Node, user: u64, guild: u64, tag: u32, names: &Names) -> Result<Built, UiError> {
   Ok(match tag {
      RENAME => {
         root.insert(&text("Nickname", TextStyle::Label)?, None);
         root.insert(&input(NICKNAME, names.start(), "", false)?, None);
         (
            "Change Nickname".to_owned(),
            Some(("Apply", ButtonStyle::Primary)),
            Kind::Rename { guild },
         )
      }
      KICK => {
         let ask = format!(
            "Are you sure you want to kick {} from the server? They will be able to return with a \
             new invitation.",
            names.tag()
         );
         root.insert(&text(&ask, TextStyle::Body)?, None);
         root.insert(&text("Reason for kick", TextStyle::Label)?, None);
         root.insert(&input(REASON, "", "", true)?, None);
         (
            format!("Kick {} from server", names.shown()),
            Some(("Kick", ButtonStyle::Danger)),
            Kind::Kick,
         )
      }
      BAN => {
         root.insert(&text("Reason", TextStyle::Label)?, None);
         let holder = column()?;
         holder.insert(
            &Node::create_radio(BAN_REASON, &entries(&logic::BAN_REASONS, None))?,
            None,
         );
         root.insert(&holder, None);
         root.insert(&text("Delete messages", TextStyle::Label)?, None);
         let delete = entries(&logic::DELETE_OPTIONS, Some(logic::DELETE_DEFAULT));
         root.insert(&Node::create_select(BAN_DELETE, &delete)?, None);
         (
            format!("Ban {}?", names.tag()),
            Some(("Ban", ButtonStyle::Danger)),
            Kind::Ban {
               reason: None,
               other: input(REASON, "", "", true)?,
               shown: false,
               holder,
            },
         )
      }
      ROLES => {
         root.insert(&input(ROLE_SEARCH, "", "Role", false)?, None);
         let list = Node::create(
            DIALOG,
            &Component::Scroll(Scroll {
               max_height: Some(300),
               columns: 1,
            }),
         )?;
         let rows = STATE
            .with_borrow(|state| list_roles(&list, &state.roles, state.members.get(&user), ""))?;
         root.insert(&list, None);
         ("Add a role".to_owned(), None, Kind::AddRole { list, rows })
      }
      _ => {
         root.insert(
            &text(
               "Temporarily timed out members cannot send messages or react in text channels. \
                They are also not allowed to join voice or conference channels.",
               TextStyle::Body,
            )?,
            None,
         );
         root.insert(&text("Duration", TextStyle::Label)?, None);
         let lengths = entries(&logic::TIMEOUTS, Some(0));
         root.insert(&Node::create_segmented(DURATION, &lengths)?, None);
         root.insert(&text("Reason", TextStyle::Label)?, None);
         let hint = "Enter a reason. It will only be visible in server logs and this member won't \
                     be able to see it.";
         root.insert(&input(REASON, "", hint, true)?, None);
         (
            format!("Timeout {}", names.shown()),
            Some(("Timeout", ButtonStyle::Primary)),
            Kind::Timeout { length: 0 },
         )
      }
   })
}

async fn open_form(user: u64, tag: u32) {
   let Some(guild) = current_place().guild else {
      return;
   };
   if STATE.with_borrow(|state| state.form.is_some()) {
      return;
   }
   let mut row = cached(NAMES, vec![user.to_string(), guild.to_string()])
      .await
      .into_iter()
      .next()
      .unwrap_or_default()
      .into_iter();
   let mut names = Names {
      username: row.next().flatten(),
      global: row.next().flatten(),
      nick: row.next().flatten(),
   };
   STATE.with_borrow(|state| {
      if let Some((nick, _)) = state.nicks.get(&user) {
         names.nick = Some(nick.clone());
      }
   });
   let built = (|| -> Result<Form, UiError> {
      let root = column()?;
      let (title, confirm, kind) = build(&root, user, guild, tag, &names)?;
      let footer = Node::create(
         DIALOG,
         &Component::Row(Stack {
            gap: Space::Sm,
            align: Align::End,
            wrap: false,
         }),
      )?;
      footer.insert(&button(CANCEL, "Cancel", ButtonStyle::Secondary)?, None);
      if let Some((label, style)) = confirm {
         footer.insert(&button(CONFIRM, label, style)?, None);
      }
      let dialog = Dialog {
         title,
         subtitle: None,
         size: DialogSize::Small,
      };
      let mounted = open_dialog(&dialog, &root, Some(&footer))?;
      let text = if tag == RENAME {
         names.start().to_owned()
      } else {
         String::new()
      };
      Ok(Form {
         user,
         names: names.clone(),
         kind,
         text,
         _dialog: mounted,
      })
   })();
   match built {
      Ok(form) => STATE.with_borrow_mut(|state| state.form = Some(form)),
      Err(err) => toast(&format!("Fake Perm: could not open ({})", err.name())),
   }
}

fn close() {
   let form = STATE.with_borrow_mut(|state| state.form.take());
   drop(form);
}

/// Shows `user` under a fake nickname, or takes it off when `nick` is empty.
async fn rename(user: u64, guild: u64, nick: String) {
   let old = STATE.with_borrow_mut(|state| state.nicks.remove(&user));
   drop(old);
   if !nick.is_empty() {
      match rename_user(user, Some(guild), nick.clone()).await {
         Ok(kept) => {
            STATE.with_borrow_mut(|state| state.nicks.insert(user, (nick.clone(), kept)));
         }
         Err(err) => {
            toast(&format!("Could not change the nickname: {err}"));
            return;
         }
      }
   }
   toast(&logic::renamed(&nick));
}

/// What the confirm button does: changes this screen only, then closes the box.
async fn confirm() {
   let Some(form) = STATE.with_borrow_mut(|state| state.form.take()) else {
      return;
   };
   let tag = form.names.tag();
   match &form.kind {
      Kind::Rename { guild } => rename(form.user, *guild, logic::clip_nick(&form.text)).await,
      Kind::Kick => toast(&format!("{tag} kicked (local)")),
      Kind::Ban { reason: None, .. } => {
         toast("Select a reason");
         STATE.with_borrow_mut(|state| state.form = Some(form));
      }
      Kind::Ban { .. } => toast(&format!("{tag} banned (local)")),
      Kind::Timeout { length } => {
         toast(&format!(
            "{tag} timed out for {} (local)",
            logic::TIMEOUTS[*length]
         ));
      }
      Kind::AddRole { .. } => {}
   }
}

/// A pick in one of the lists, by its place.
fn picked(tag: u32, value: &str) {
   let Ok(at) = value.parse::<usize>() else {
      return;
   };
   STATE.with_borrow_mut(
      |state| match state.form.as_mut().map(|form| &mut form.kind) {
         Some(Kind::Ban {
            reason,
            other,
            shown,
            holder,
         }) if tag == BAN_REASON && at < logic::BAN_REASONS.len() => {
            *reason = Some(at);
            let wanted = at == logic::OTHER;
            if wanted && !*shown {
               holder.insert(other, None);
            } else if !wanted && *shown {
               holder.remove(other);
            }
            *shown = wanted;
         }
         Some(Kind::Timeout { length }) if tag == DURATION && at < logic::TIMEOUTS.len() => {
            *length = at;
         }
         _ => {}
      },
   );
}

/// Narrows the Add a role list to `search`.
fn search_roles(search: &str) {
   STATE.with_borrow_mut(|state| {
      let Some(form) = state.form.as_mut() else {
         return;
      };
      let has = state.members.get(&form.user);
      let Kind::AddRole { list, rows } = &mut form.kind else {
         return;
      };
      for row in rows.drain(..) {
         list.remove(&row);
      }
      match list_roles(list, &state.roles, has, search) {
         Ok(new) => *rows = new,
         Err(err) => write(Level::Warn, &format!("hc-fake-perm: roles: {}", err.name())),
      }
   });
}

fn pick_role(tag: u32) {
   let at = usize::try_from(tag - ROLE_PICK).unwrap_or(usize::MAX);
   if let Some(name) = STATE.with_borrow(|state| state.roles.get(at).map(|role| role.name.clone()))
   {
      toast(&format!("Role {name} (simulation)"));
      close();
   }
}

fn flip(set: fn(&mut State) -> &mut HashSet<u64>, user: u64, on: &str, off: &str) {
   let now_on = STATE.with_borrow_mut(|state| {
      let set = set(state);
      if set.remove(&user) {
         false
      } else {
         set.insert(user);
         true
      }
   });
   toast(if now_on { on } else { off });
}

struct FakePerm;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, rewrite],
   enabled: false,
   description: "Visually simulates moderation options in the right-click menu. No real action",
   version: "0.3.0",
   author: "HaloCord (from TestCord's FakePerm)",
)]
impl Plugin for FakePerm {
   async fn init() -> Result<(), String> {
      switch(Options::load().enabled).await;
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Enabled) {
         switch(options.enabled).await;
         toast(if options.enabled {
            "FakePerm enabled"
         } else {
            "FakePerm disabled"
         });
      }
   }

   async fn place_changed(place: Place) {
      learn(place.guild).await;
   }

   fn menu_action_visible(_tag: u32, target: MenuTarget, _id: u64) -> bool {
      matches!(target, MenuTarget::User) && current_place().guild.is_some()
   }

   fn menu_children(tag: u32, _target: MenuTarget, id: u64) -> Vec<Choice> {
      STATE.with_borrow(|state| match tag {
         ROLES => role_rows(state, id),
         MOVE => voice_rows(state),
         _ => Vec::new(),
      })
   }

   /// Your own messages already have Delete, so theirs is named apart as the original does.
   fn action_visible(tag: u32, message: &Message) -> bool {
      let me = current_user();
      let own = me.is_some() && message.author().and_then(|author| author.id()) == me;
      current_place().guild.is_some() && own == (tag == DELETE_OWN)
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
         toast("This message has no id to delete");
         return;
      };
      match hide_message(channel, id).await {
         Ok(kept) => {
            STATE.with_borrow_mut(|state| state.deleted.push(kept));
            toast("Message deleted (local)");
         }
         Err(err) => toast(&format!("Could not delete it: {err}")),
      }
   }

   async fn menu_action(tag: u32, child: Option<u32>, target: MenuTarget, id: u64) {
      if !matches!(target, MenuTarget::User) {
         return;
      }
      let child = child.and_then(|child| usize::try_from(child).ok());
      match tag {
         MUTE => flip(
            |state| &mut state.muted,
            id,
            "Server muted (local)",
            "Server mute removed (local)",
         ),
         DEAFEN => flip(
            |state| &mut state.deafened,
            id,
            "Server deafened (local)",
            "Server deafen removed (local)",
         ),
         DISCONNECT => {
            let names = cached(NAMES, vec![id.to_string(), "0".to_owned()]).await;
            let username = names
               .into_iter()
               .next()
               .and_then(|row| row.into_iter().next())
               .flatten();
            let names = Names {
               username,
               ..Names::default()
            };
            toast(&format!("{} disconnected from voice (local)", names.tag()));
         }
         MOVE => {
            let name = STATE.with_borrow(|state| {
               child
                  .and_then(|at| state.voices.get(at))
                  .map(|channel| channel.name.clone())
            });
            if let Some(name) = name {
               toast(&format!("Moved to #{name} (simulation)"));
            }
         }
         // The roles themselves do nothing in the original. The last row opens the box.
         ROLES => {
            let count = STATE.with_borrow(|state| state.roles.len());
            if count > 0 && child == Some(count) {
               open_form(id, ROLES).await;
            }
         }
         RENAME | TIMEOUT | KICK | BAN => open_form(id, tag).await,
         _ => {}
      }
   }

   async fn ui_event(tag: u32, event: ui_handler::Event, _place: Place) {
      match (tag, event) {
         (NICKNAME | REASON, ui_handler::Event::Input(value)) => STATE.with_borrow_mut(|state| {
            if let Some(form) = state.form.as_mut() {
               form.text = value;
            }
         }),
         (NICKNAME, ui_handler::Event::Submit(value)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(form) = state.form.as_mut() {
                  form.text = value;
               }
            });
            confirm().await;
         }
         (CONFIRM, ui_handler::Event::Press) => confirm().await,
         (CANCEL, ui_handler::Event::Press) | (DIALOG, ui_handler::Event::Dismissed) => close(),
         (BAN_REASON | DURATION, ui_handler::Event::Input(value)) => picked(tag, &value),
         (ROLE_SEARCH, ui_handler::Event::Input(value)) => search_roles(&value),
         (ROLE_PICK.., ui_handler::Event::Press) => pick_role(tag),
         _ => {}
      }
   }
}
