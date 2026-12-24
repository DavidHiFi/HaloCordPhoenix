//! Which files count as pictures, how big each tile is and the links a tile opens, with no Sunbird
//! calls, so it tests on the host.

/// One picture found in a channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
   /// The full picture.
   pub url:     String,
   /// A Discord media proxy link, which the gallery may load.
   pub thumb:   String,
   pub name:    String,
   pub width:   u32,
   pub height:  u32,
   pub message: u64,
}

const STILLS: [&str; 6] = ["png", "jpg", "jpeg", "webp", "avif", "bmp"];

fn extension(name: &str) -> String {
   let name = name.split(['?', '#']).next().unwrap_or(name);
   name.rsplit_once('.').map(|(_, ext)| ext.to_ascii_lowercase()).unwrap_or_default()
}

/// Whether an attachment named `name`, with Discord's `content_type` when it gave one, is a
/// picture the gallery shows.
#[must_use]
pub fn is_picture(name: &str, content_type: Option<&str>, gifs: bool) -> bool {
   let ext = extension(name);
   let gif = ext == "gif" || content_type == Some("image/gif");
   if gif {
      return gifs;
   }
   content_type.is_some_and(|kind| kind.starts_with("image/")) || STILLS.contains(&ext.as_str())
}

/// A tile no larger than `size` square, keeping the picture's shape. Unknown sizes get a square.
#[must_use]
pub fn fit(width: u32, height: u32, size: u32) -> (u32, u32) {
   if width == 0 || height == 0 {
      return (size, size);
   }
   let scale = |side: u32, by: u32, of: u32| {
      u32::try_from(u64::from(side) * u64::from(by) / u64::from(of)).unwrap_or(size).max(1)
   };
   if width >= height {
      (size.min(width), scale(height, size.min(width), width))
   } else {
      (scale(width, size.min(height), height), size.min(height))
   }
}

/// The proxy link sized for a tile, so a big picture loads small.
#[must_use]
pub fn sized(url: &str, width: u32, height: u32) -> String {
   if !url.contains("media.discordapp.net") && !url.contains("images-ext") {
      return url.to_owned();
   }
   let joiner = if url.contains('?') { '&' } else { '?' };
   format!("{url}{joiner}width={width}&height={height}")
}

/// The link that opens a message in the Discord app.
#[must_use]
pub fn jump(guild: Option<u64>, channel: u64, message: u64) -> String {
   let guild = guild.map_or_else(|| "@me".to_owned(), |id| id.to_string());
   format!("discord://-/channels/{guild}/{channel}/{message}")
}

/// `list` with each picture's url seen only once, first copy kept.
#[must_use]
pub fn unique(list: Vec<Picture>) -> Vec<Picture> {
   let mut out: Vec<Picture> = Vec::with_capacity(list.len());
   for picture in list {
      if !out.iter().any(|old| old.url == picture.url) {
         out.push(picture);
      }
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn picks_pictures() {
      assert!(is_picture("cat.PNG", None, false));
      assert!(is_picture("x", Some("image/webp"), false));
      assert!(!is_picture("song.mp3", Some("audio/mpeg"), true));
      assert!(!is_picture("dance.gif", None, false));
      assert!(is_picture("dance.gif?ex=1", None, true));
   }

   #[test]
   fn tiles_keep_their_shape() {
      assert_eq!(fit(1000, 500, 200), (200, 100));
      assert_eq!(fit(500, 1000, 200), (100, 200));
      assert_eq!(fit(50, 40, 200), (50, 40));
      assert_eq!(fit(0, 0, 120), (120, 120));
   }

   #[test]
   fn links() {
      assert_eq!(jump(None, 2, 3), "discord://-/channels/@me/2/3");
      assert_eq!(jump(Some(1), 2, 3), "discord://-/channels/1/2/3");
      assert_eq!(
         sized("https://media.discordapp.net/a.png?ex=1", 10, 20),
         "https://media.discordapp.net/a.png?ex=1&width=10&height=20"
      );
      assert_eq!(sized("https://cdn.discordapp.com/a.png", 10, 20), "https://cdn.discordapp.com/a.png");
   }

   #[test]
   fn drops_repeats() {
      let one = Picture {
         url:     "a".to_owned(),
         thumb:   "a".to_owned(),
         name:    String::new(),
         width:   1,
         height:  1,
         message: 1,
      };
      assert_eq!(unique(vec![one.clone(), one]).len(), 1);
   }
}
