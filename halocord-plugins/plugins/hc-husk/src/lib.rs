mod logic;

use std::cell::RefCell;

use logic::Emoji;
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   stores::{
      Cell,
      sql,
   },
   types::Icon,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "findInServer", title = "Use this server's emoji first", description = "Look for an emoji with the same name in the server before using the id below, which helps without Nitro", default = true)]
   find_in_server: bool,
   #[setting(key = "emojiName", title = "Emoji name", description = "The emoji's name, or a plain emoji character such as 💀", default = "husk")]
   name:           String,
   #[setting(key = "emojiID", title = "Emoji id", description = "The custom emoji's id, used when the server has none by that name. The default is the husk from the Vencord server", default = "1026532993923293184")]
   id:             String,
   #[setting(key = "label", title = "Menu row name", description = "What the row on the message menu says", default = "Husk")]
   label:          String,
}

/// The husk face from the original plugin, as an icon.
const FACE: &str = "M12,2C6.47,2 2,6.47 2,12C2,17.53 6.47,22 12,22A10,10 0 0,0 22,12C22,6.47 17.5,2 12,2M12,20A8,8 0 0,1 4,12A8,8 0 0,1 12,4A8,8 0 0,1 20,12A8,8 0 0,1 12,20M16.18,7.76L15.12,8.82L14.06,7.76L13,8.82L14.06,9.88L13,10.94L14.06,12L15.12,10.94L16.18,12L17.24,10.94L16.18,9.88L17.24,8.82L16.18,7.76M7.82,12L8.88,10.94L9.94,12L11,10.94L9.94,9.88L11,8.82L9.94,7.76L8.88,8.82L7.82,7.76L6.76,8.82L7.82,9.88L6.76,10.94L7.82,12M12,14C9.67,14 7.69,15.46 6.89,17.5H17.11C16.31,15.46 14.33,14 12,14Z";

thread_local! {
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn add_row() -> Result<(), String> {
   let label = Options::load().label.trim().to_owned();
   ACTION.set(None);
   let action = add_message_action(0, &MessageAction {
      row:         Choice {
         label:  if label.is_empty() { "Husk".to_owned() } else { label },
         icon:   Some(Icon::Svg(format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="{FACE}"/></svg>"##
         ))),
         danger: false,
      },
      priority:    0,
      conditional: false,
      children:    vec![],
   })
   .map_err(|err| err.name().to_owned())?;
   ACTION.set(Some(action));
   Ok(())
}

/// The id of the server's emoji called `name`, from the cache.
async fn server_emoji(guild: u64, name: &str) -> Option<u64> {
   let rows = sql(
      "SELECT json_extract(e.value, '$.id') FROM guild_emojis g, json_each(CAST(g.v AS TEXT)) e \
       WHERE g.k = ?1 AND json_extract(e.value, '$.name') = ?2 LIMIT 1"
         .to_owned(),
      vec![logic::key(guild), name.to_owned()],
   )
   .await
   .ok()?;
   match rows.rows.first()?.first()? {
      Cell::Text(id) => id.parse().ok(),
      Cell::Integer(id) => u64::try_from(*id).ok(),
      _ => None,
   }
}

struct Husk;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [discord_write, gateway],
   description: "A message menu row that reacts with the husk emoji, or any emoji you pick",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for Husk {
   async fn init() -> Result<(), String> {
      add_row()
   }

   async fn setting_changed(key: OptionsKey, _settings: Options) {
      if matches!(key, OptionsKey::Label)
         && let Err(err) = add_row()
      {
         toast(&format!("Husk: {err}"));
      }
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
         toast("Husk: could not tell which message this is");
         return;
      };
      let options = Options::load();
      let name = options.name.trim().trim_matches(':').to_owned();
      let found = match message.guild() {
         Some(guild) if options.find_in_server => server_emoji(guild, &name).await,
         _ => None,
      };
      let Some(emoji) = logic::choose(&name, &options.id, found) else {
         toast("Husk: set an emoji name and id in the plugin's settings");
         return;
      };
      let request = Write {
         method: WriteMethod::Put,
         path:   logic::reaction_path(channel, id, &emoji),
         body:   None,
      };
      match send(request).await {
         Ok(response) if (200..300).contains(&response.status) => {},
         Ok(response) => {
            let what = match emoji {
               Emoji::Custom { .. } => "Discord refused the emoji (Nitro may be needed for it here)",
               Emoji::Unicode(_) => "Discord refused the emoji",
            };
            toast(&format!("Husk: {what}, HTTP {}", response.status));
         },
         Err(err) => toast(&format!("Husk: {err:?}")),
      }
   }
}
