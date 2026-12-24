mod logic;

use std::cell::RefCell;

use logic::{
   File,
   plural,
};
use sunbird::plugin::{
   entities::Message,
   host::sleep,
   http::{
      FetchError,
      Method,
      Request,
      fetch,
   },
   log::{
      Level,
      write,
   },
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      copy,
      open_url,
      save_file,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Mode {
   #[choice(value = "save", label = "Save each one")]
   Save,
   #[choice(value = "open", label = "Open each one (your browser saves or shows it)")]
   Open,
   #[choice(value = "copy", label = "Copy all the links")]
   Copy,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "rowLabel",
      title = "Menu row label",
      description = "The text of the row on a message's menu",
      default = "Download All Attachments"
   )]
   label:     String,
   #[setting(
      key = "mode",
      title = "What the row does",
      description = "Save asks where to put each file. Open hands them to your browser. Copy \
                     copies the links",
      default = Mode::Save
   )]
   mode:      Mode,
   #[setting(
      key = "downloadAllFileTypes",
      title = "All file types",
      description = "Also download non-media attachments. Only enable this if you trust what \
                     people send you.",
      default = false
   )]
   all_types: bool,
   #[setting(
      key = "useProxy",
      title = "Use Discord's media proxy",
      description = "Take media.discordapp.net links in place of the original file links",
      default = true
   )]
   proxy:     bool,
   #[setting(
      key = "openDelayMs",
      title = "Wait between files (ms)",
      description = "A short pause so the browser keeps up when a message has many files",
      default = 250.0
   )]
   delay_ms:  f64,
}

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn add_row(label: String) -> Result<(), String> {
   ROW.set(None);
   let row = MessageAction {
      row:         Choice {
         label,
         icon: None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let action = add_message_action(0, &row).map_err(|err| format!("message row: {}", err.name()))?;
   ROW.set(Some(action));
   Ok(())
}

fn files(message: &Message) -> Vec<File> {
   message
      .attachments()
      .into_iter()
      .map(|attachment| File {
         name:  attachment.filename().unwrap_or_default(),
         kind:  attachment.content_type(),
         url:   attachment.url(),
         proxy: attachment.proxy_url(),
      })
      .collect()
}

fn found(message: &Message, options: &Options) -> Vec<String> {
   logic::links(&files(message), options.all_types, options.proxy)
}

/// The first of `sources` that answers, as the file's bytes.
async fn download(sources: &[String]) -> Result<Vec<u8>, String> {
   let mut last = String::from("no link");
   for source in sources {
      let request = Request {
         method:  Method::Get,
         url:     source.clone(),
         headers: Vec::new(),
         body:    None,
      };
      match fetch(request).await {
         Ok(response) if (200..300).contains(&response.status) => return Ok(response.body),
         Ok(response) => last = format!("HTTP {}", response.status),
         Err(FetchError::TooLarge) => last = "too large".to_owned(),
         Err(FetchError::Timeout) => last = "timed out".to_owned(),
         Err(FetchError::BadUrl) => last = "bad link".to_owned(),
         Err(FetchError::Network(why)) => last = why,
      }
   }
   Err(last)
}

/// Downloads each file and asks where to save it, like the original's download links.
async fn save_all(options: &Options, message: &Message) {
   let saves = logic::saves(&files(message), options.all_types, options.proxy);
   let mut results = logic::SaveResults::default();
   for save in saves {
      let result = match download(&save.sources).await {
         Ok(body) => save_file(save.name, body).await.map_err(|err| err.name().to_owned()),
         Err(err) => Err(err),
      };
      if let Err(err) = &result {
         write(Level::Warn, &format!("hc-download-all-attachments: save: {err}"));
      }
      results.record(result);
   }
   toast(&results.summary());
}

struct DownloadAllAttachments;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Adds a button to download all attachments in a message at once",
   version: "0.1.2",
   author: "DavidHiFi",
)]
impl Plugin for DownloadAllAttachments {
   async fn init() -> Result<(), String> {
      add_row(Options::load().label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label) {
         let _ = add_row(settings.label);
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      !found(message, &Options::load()).is_empty()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let options = Options::load();
      let links = found(message, &options);
      if links.is_empty() {
         toast("This message has no attachments to download");
         return;
      }
      if options.mode == Mode::Save {
         save_all(&options, message).await;
         return;
      }
      if options.mode == Mode::Copy {
         copy(&links.join("\n"));
         toast(&format!("Copied {} links", links.len()));
         return;
      }
      let delay = logic::delay(options.delay_ms);
      let total = links.len();
      let mut failed = 0;
      for (at, link) in links.iter().enumerate() {
         if let Err(err) = open_url(link) {
            write(Level::Warn, &format!("hc-download-all-attachments: open: {}", err.name()));
            failed += 1;
         }
         if delay > 0 && at + 1 < total {
            sleep(delay).await;
         }
      }
      if failed == 0 {
         toast(&format!("Sent {} to your browser", plural(total, "attachment")));
      } else {
         toast(&format!("Sent {} of {total} attachments, {failed} failed", total - failed));
      }
   }
}
