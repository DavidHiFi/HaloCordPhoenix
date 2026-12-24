mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   entities::Message,
   http::{
      Method,
      Request,
      fetch,
   },
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      choose,
      copy,
      toast,
   },
};

const EXTENSIONS: &str = "txt, md, log, json, jsonc, yaml, yml, toml, ini, cfg, conf, csv, tsv, xml, html, css, js, mjs, cjs, ts, tsx, jsx, rs, py, lua, c, h, cpp, hpp, cs, java, kt, go, rb, php, sh, ps1, bat, cmd, sql, diff, patch, gsc, csc";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a message's menu",
      default = "Copy File Contents"
   )]
   label:      String,
   #[setting(
      key = "extensions",
      title = "Text file types",
      description = "File endings to treat as text, separated by commas. Files Discord marks as text always count",
      default = "txt, md, log, json, jsonc, yaml, yml, toml, ini, cfg, conf, csv, tsv, xml, html, css, js, mjs, cjs, ts, tsx, jsx, rs, py, lua, c, h, cpp, hpp, cs, java, kt, go, rb, php, sh, ps1, bat, cmd, sql, diff, patch, gsc, csc"
   )]
   extensions: String,
   #[setting(
      key = "maxKb",
      title = "Largest file (KB)",
      description = "Copy at most this much of a file. Longer files are cut",
      default = 512.0
   )]
   max_kb:     f64,
   #[setting(
      key = "toast",
      title = "Say when copied",
      description = "Show a short note with how much was copied",
      default = true
   )]
   toast:      bool,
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

/// Name and URL of each text attachment on `message`.
fn text_files(message: &Message, extensions: &str) -> Vec<(String, String)> {
   let extensions = if extensions.trim().is_empty() {
      EXTENSIONS
   } else {
      extensions
   };
   message
      .attachments()
      .into_iter()
      .filter(|file| {
         logic::is_text(
            file.filename().as_deref(),
            file.content_type().as_deref(),
            extensions,
         )
      })
      .filter_map(|file| {
         let url = file.url().or_else(|| file.proxy_url())?;
         Some((file.filename().unwrap_or_else(|| "file".to_owned()), url))
      })
      .collect()
}

async fn copy_file(name: &str, url: String, options: &Options) {
   let response = fetch(Request {
      method:  Method::Get,
      url,
      headers: Vec::new(),
      body:    None,
   })
   .await;
   let body = match response {
      Ok(response) if response.status == 200 => response.body,
      Ok(response) => {
         toast(&format!("{name}: HTTP {}", response.status));
         return;
      },
      Err(err) => {
         toast(&format!("{name}: {err:?}"));
         return;
      },
   };
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped to 16 MB"
   )]
   let limit = (options.max_kb.clamp(1.0, 16_384.0) * 1024.0) as usize;
   let (text, cut) = logic::text(&body, limit);
   copy(&text);
   if options.toast {
      let lines = text.lines().count();
      let note = if cut { ", cut short" } else { "" };
      toast(&format!("Copied {name} ({lines} lines{note})"));
   }
}

struct CopyFileContents;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Adds Copy File Contents to messages with text files, copying the file's text to paste anywhere",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for CopyFileContents {
   async fn init() -> Result<(), String> {
      add_row(Options::load().label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label) {
         let _ = add_row(settings.label);
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      !text_files(message, &Options::load().extensions).is_empty()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let options = Options::load();
      let mut files = text_files(message, &options.extensions);
      let picked = match files.len() {
         0 => {
            toast("No text file in this message");
            return;
         },
         1 => 0,
         _ => {
            let rows: Vec<Choice> = files
               .iter()
               .map(|(name, _)| {
                  Choice {
                     label:  name.clone(),
                     icon:   None,
                     danger: false,
                  }
               })
               .collect();
            let Some(picked) = choose(Some("Copy which file?".to_owned()), None, rows).await else {
               return;
            };
            picked as usize
         },
      };
      if picked < files.len() {
         let (name, url) = files.swap_remove(picked);
         copy_file(&name, url, &options).await;
      }
   }
}
