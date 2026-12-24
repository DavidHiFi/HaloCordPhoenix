mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   entities::{
      Message,
      MessageFlags,
   },
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      copy,
      open_url,
      toast,
   },
};

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Does {
   #[choice(value = "open", label = "Open it in the browser to save")]
   Open,
   #[choice(value = "copy", label = "Copy its link")]
   Copy,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a voice message's menu",
      default = "Download Voice Message"
   )]
   label:     String,
   #[setting(
      key = "does",
      title = "What the row does",
      description = "Open the file in the browser, where it saves, or copy its link",
      default = Does::Open
   )]
   does:      Does,
   #[setting(
      key = "allAudio",
      title = "Every audio file too",
      description = "Show the row on any message with an audio file, not only voice messages",
      default = false
   )]
   all_audio: bool,
}

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn add_row(label: String) -> Result<(), String> {
   ROW.set(None);
   let action = add_message_action(0, &MessageAction {
      row:         Choice {
         label,
         icon: None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   })
   .map_err(|err| format!("message action: {}", err.name()))?;
   ROW.set(Some(action));
   Ok(())
}

/// Links of the audio on `message` the row acts on.
fn audio(message: &Message, all_audio: bool) -> Vec<String> {
   let voice = message.flags().contains(MessageFlags::IS_VOICE_MESSAGE);
   if !voice && !all_audio {
      return Vec::new();
   }
   message
      .attachments()
      .into_iter()
      .filter(|file| {
         logic::is_audio(file.filename().as_deref(), file.content_type().as_deref())
      })
      .filter_map(|file| file.url().or_else(|| file.proxy_url()))
      .collect()
}

struct VoiceDownload;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Adds Download Voice Message to voice messages",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for VoiceDownload {
   async fn init() -> Result<(), String> {
      add_row(Options::load().label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label) {
         let _ = add_row(settings.label);
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      !audio(message, Options::load().all_audio).is_empty()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let options = Options::load();
      let links = audio(message, options.all_audio);
      if links.is_empty() {
         toast("No voice message here");
         return;
      }
      match options.does {
         Does::Copy => {
            copy(&links.join("\n"));
            toast("Copied the voice message link");
         },
         Does::Open => {
            for link in links {
               if let Err(err) = open_url(&link) {
                  toast(&format!("Could not open it: {}", err.name()));
               }
            }
         },
      }
   }
}
