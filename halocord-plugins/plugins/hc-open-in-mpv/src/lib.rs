//! Equicord's OpenInMpv. The original also had a button on the video and could open on a click;
//! Phoenix tells plugins which message was clicked but not which of its videos, so this is the menu
//! row alone.

mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   entities::Message,
   types::Icon,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      choose,
      launch_program,
      toast,
   },
};

const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="M4 5a1 1 0 0 1 1-1h6a1 1 0 1 0 0-2H5a3 3 0 0 0-3 3v14a3 3 0 0 0 3 3h14a3 3 0 0 0 3-3v-6a1 1 0 1 0-2 0v6a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5Z"/><path fill="currentColor" d="M15 2a1 1 0 1 0 0 2h3.59l-5.3 5.3a1 1 0 0 0 1.42 1.4L20 5.42V9a1 1 0 1 0 2 0V3a1 1 0 0 0-1-1h-6ZM8 9.27v6.46a.75.75 0 0 0 1.14.64l5.24-3.23a.75.75 0 0 0 0-1.28L9.14 8.63A.75.75 0 0 0 8 9.27Z"/></svg>"#;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "mpvPath",
      title = "Where mpv is",
      description = "The full path of mpv.exe. mpv.net's mpvnet.exe works too",
      default = "C:\\Program Files\\mpv\\mpv.exe"
   )]
   path: String,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Open,
}

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct Video {
   name: String,
   url:  String,
}

/// The videos in `message` and in what it forwards that Discord itself hosts.
fn videos(message: &Message) -> Vec<Video> {
   let mut found = Vec::new();
   for file in message.attachments() {
      let Some(url) = file.url() else { continue };
      let video = file.content_type().is_some_and(|kind| kind.starts_with("video/"));
      if logic::hosted(&url) && (video || logic::video_name(&url)) {
         found.push(Video {
            name: file.filename().unwrap_or_else(|| "Video".to_owned()),
            url,
         });
      }
   }
   for embed in message.embeds() {
      // A GIF from Tenor is a looping video too, and the original left those alone.
      if embed.kind().as_deref() == Some("gifv") {
         continue;
      }
      let Some(video) = embed.video() else { continue };
      let hosted = [video.url(), video.proxy_url()]
         .into_iter()
         .flatten()
         .find(|url| logic::hosted(url) && logic::video_name(url));
      if let Some(url) = hosted {
         found.push(Video {
            name: embed.title().unwrap_or_else(|| "Embedded video".to_owned()),
            url,
         });
      }
   }
   for forwarded in message.snapshots() {
      found.extend(videos(&forwarded));
   }
   found
}

struct OpenInMpv;

#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [],
   description: "Opens video attachments and embeds in mpv.",
   version: "0.1.0",
   author: "HaloCord (from Equicord's OpenInMpv by greyxp1)",
   enabled: false,
)]
impl Plugin for OpenInMpv {
   async fn init() -> Result<(), String> {
      let row = add_message_action(Hook::Open.into(), &MessageAction {
         row:         Choice {
            label:  "Open in mpv".to_owned(),
            icon:   Some(Icon::Svg(ICON.to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      })
      .map_err(|err| err.name().to_owned())?;
      ROW.set(Some(row));
      Ok(())
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      !videos(message).is_empty()
   }

   async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
      let mut videos = videos(message);
      let picked = if videos.len() > 1 {
         let rows = videos
            .iter()
            .map(|video| Choice {
               label:  video.name.clone(),
               icon:   None,
               danger: false,
            })
            .collect();
         match choose(Some("Open in mpv".to_owned()), None, rows).await {
            Some(at) => at as usize,
            None => return,
         }
      } else {
         0
      };
      if picked >= videos.len() {
         return;
      }
      let video = videos.swap_remove(picked);
      if let Err(err) = launch_program(Options::load().path.trim(), &video.url) {
         toast(&format!("Failed to open mpv: {}. Check the path in its settings", err.name()));
      }
   }
}
