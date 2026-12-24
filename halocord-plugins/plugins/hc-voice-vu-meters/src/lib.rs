mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   settings,
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Decorator,
      Mounted,
      Node,
      Piece,
      Rendered,
      decorate,
      mount,
   },
};
use sunbird_sdk::Slot;

const ROWS: u32 = 1;
const TILES: u32 = 2;
const STREAMS: u32 = 3;
/// The button by your name.
const SWITCH: u32 = 4;
/// The places by name: the SDK this builds against has no names for them yet.
const PLACES: [(u32, &str); 3] =
   [(ROWS, "voice-user"), (TILES, "call-tile"), (STREAMS, "stream-tile")];
/// The original's icon.
const METERS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g fill="currentColor"><rect x="5" y="3" width="5.5" height="18" rx="1.5" opacity=".3"/><rect x="13.5" y="3" width="5.5" height="18" rx="1.5" opacity=".3"/><rect x="5" y="11" width="5.5" height="10" rx="1.5"/><rect x="13.5" y="15" width="5.5" height="6" rx="1.5"/><rect x="5" y="7" width="5.5" height="2" rx="1"/><rect x="13.5" y="11" width="5.5" height="2" rx="1"/></g></svg>"#;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Surfaces {
   #[choice(value = "voice", label = "Voice profiles only")]
   Voice,
   #[choice(value = "streams", label = "Screen shares only")]
   Streams,
   #[choice(value = "both", label = "Both")]
   Both,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Users {
   #[choice(value = "all", label = "Everyone")]
   All,
   #[choice(value = "self", label = "Only you")]
   Me,
   #[choice(value = "others", label = "Only others")]
   Others,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Rate {
   #[choice(value = "15", label = "15 (lightest)")]
   Light,
   #[choice(value = "24", label = "24")]
   Film,
   #[choice(value = "30", label = "30")]
   Smooth,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Placement {
   #[choice(value = "background", label = "Background")]
   Background,
   #[choice(value = "avatar", label = "Profile picture")]
   Avatar,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Spot {
   #[choice(value = "top-left", label = "Top left")]
   TopLeft,
   #[choice(value = "top", label = "Top middle")]
   Top,
   #[choice(value = "top-right", label = "Top right")]
   TopRight,
   #[choice(value = "left", label = "Middle left")]
   Left,
   #[choice(value = "center", label = "Center")]
   Center,
   #[choice(value = "right", label = "Middle right")]
   Right,
   #[choice(value = "bottom-left", label = "Bottom left")]
   BottomLeft,
   #[choice(value = "bottom", label = "Bottom middle")]
   Bottom,
   #[choice(value = "bottom-right", label = "Bottom right")]
   BottomRight,
}

impl Spot {
   const fn name(self) -> &'static str {
      match self {
         Self::TopLeft => "top-left",
         Self::Top => "top",
         Self::TopRight => "top-right",
         Self::Left => "left",
         Self::Center => "center",
         Self::Right => "right",
         Self::BottomLeft => "bottom-left",
         Self::Bottom => "bottom",
         Self::BottomRight => "bottom-right",
      }
   }
}

impl Surfaces {
   /// Whether these take in `tag`'s place. Voice rows count as voice.
   fn cover(self, tag: u32) -> bool {
      match self {
         Self::Voice => tag != STREAMS,
         Self::Streams => tag == STREAMS,
         Self::Both => true,
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showMeters",
      title = "Show VU meters",
      description = "Draws left and right level meters next to everyone in your voice channel and on call tiles",
      default = true
   )]
   show:          bool,
   #[setting(
      key = "floorDb",
      title = "Meter floor",
      description = "Bottom of the meter scale in dB, from -80 to -20. -60 matches SonoBus; raise it to make quiet talkers move the meter more",
      default = -60.0
   )]
   floor:         f64,
   #[setting(
      key = "frameRate",
      title = "Readings per second",
      description = "How often levels are read. Bars move at your screen's refresh rate either way. Higher reacts sooner and costs a little more while meters are on screen",
      default = Rate::Smooth
   )]
   rate:          Rate,
   #[setting(
      key = "showUserAreaButton",
      title = "Button by your name",
      description = "Adds a button next to mute and deafen that turns VU meters on and off",
      default = false
   )]
   button:        bool,
   #[setting(
      key = "showPeak",
      title = "Peak hold",
      description = "Show the peak hold line on each bar",
      default = true
   )]
   peak:          bool,
   #[setting(
      key = "showPeakNumbers",
      title = "Peak numbers",
      description = "Shows the highest level in dB above each meter. Click a number to reset it. It turns red at 0 dB",
      default = true
   )]
   numbers:       bool,
   #[setting(
      key = "peakNumberUsers",
      title = "Peak numbers for",
      description = "Whose meters show a peak number",
      default = Users::All
   )]
   number_users:  Users,
   #[setting(
      key = "peakNumberSurfaces",
      title = "Peak numbers on",
      description = "Which meters show a peak number. Voice profiles covers the voice channel list and voice call tiles",
      default = Surfaces::Both
   )]
   number_places: Surfaces,
   #[setting(
      key = "showSelf",
      title = "Show your own meter",
      description = "Show a meter for your own microphone",
      default = true
   )]
   me:            bool,
   #[setting(
      key = "showWhileDeafened",
      title = "Show while deafened",
      description = "Show VU meters while you are deafened",
      default = false
   )]
   deafened:      bool,
   #[setting(
      key = "tileSurfaces",
      title = "Call tiles with meters",
      description = "Which call tiles show VU meters. Screen share tiles meter the stream's own audio and show nothing while it has none",
      default = Surfaces::Both
   )]
   surfaces:      Surfaces,
   #[setting(
      key = "tilePlacement",
      title = "Place on call tiles",
      description = "Where the meter sits on call tiles. Profile picture pins it inside the edge of the person's picture",
      default = Placement::Background
   )]
   placement:     Placement,
   #[setting(
      key = "tileMeterPosition",
      title = "Position on call tiles",
      description = "Where the meter sits on call tiles, or on the profile picture in profile picture mode",
      default = Spot::Right
   )]
   spot:          Spot,
   #[setting(
      key = "tileMeterHeight",
      title = "Height on call tiles",
      description = "Meter height as a percent of the tile height, or of the picture in profile picture mode, from 25 to 100. 50 is the default height",
      default = 50.0
   )]
   height:        f64,
}

impl Options {
   fn look(&self, tag: u32) -> logic::Look {
      logic::Look {
         floor:    self.floor,
         peak:     self.peak,
         me:       self.me,
         deafened: self.deafened,
         avatar:   self.placement == Placement::Avatar,
         spot:     self.spot.name(),
         height:   self.height,
         number:   if self.numbers && self.number_places.cover(tag) {
            match self.number_users {
               Users::All => logic::Who::All,
               Users::Me => logic::Who::Me,
               Users::Others => logic::Who::Others,
            }
         } else {
            logic::Who::Nobody
         },
         fps:      match self.rate {
            Rate::Light => 15,
            Rate::Film => 24,
            Rate::Smooth => 30,
         },
      }
   }

   fn shows(&self, tag: u32) -> bool {
      self.show && (tag == ROWS || self.surfaces.cover(tag))
   }
}

thread_local! {
   static PLACED: RefCell<Vec<Decorator>> = const { RefCell::new(Vec::new()) };
   static BUTTON: RefCell<Option<(Node, Mounted)>> = const { RefCell::new(None) };
}

/// Shows, updates or takes down the button by your name.
fn place_button(options: &Options) {
   if !options.button {
      BUTTON.set(None);
      return;
   }
   let on = options.show;
   let look = Component::Button(Button {
      label:    if on { "Hide VU meters" } else { "Show VU meters" }.to_owned(),
      icon:     Some(Icon::Svg(METERS.to_owned())),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   });
   BUTTON.with_borrow_mut(|button| {
      if let Some((node, _)) = button {
         let _ = node.update(&look);
         return;
      }
      let placed = Node::create(SWITCH, &look)
         .and_then(|node| mount(Slot::AccountActions.name(), &node).map(|held| (node, held)));
      match placed {
         Ok(held) => *button = Some(held),
         Err(err) => write(Level::Warn, &format!("no button by your name: {}", err.name())),
      }
   });
}

struct VoiceVuMeters;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Adds live left and right voice meters to everyone in your voice channel and to call tiles",
   version: "0.4.2",
   author: "Kurtzon",
)]
impl Plugin for VoiceVuMeters {
   async fn init() -> Result<(), String> {
      let mut placed = Vec::with_capacity(PLACES.len());
      for (tag, place) in PLACES {
         placed.push(decorate(tag, place, 0).map_err(|err| {
            format!("Voice meters need a newer HaloCord: no {place} place ({})", err.name())
         })?);
      }
      PLACED.set(placed);
      place_button(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      redraw(&options);
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      if tag == SWITCH && matches!(event, UiEvent::Press) {
         let on = !Options::load().show;
         settings::set("showMeters", &settings::Value::Switch(on));
         redraw(&Options::load());
      }
   }

   fn render(tag: u32, _id: u64) -> Option<Rendered> {
      let options = Options::load();
      options.shows(tag).then(|| Rendered {
         pieces: vec![Piece {
            text:  logic::spec(options.look(tag)),
            color: None,
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }
}

fn redraw(options: &Options) {
   place_button(options);
   PLACED.with_borrow(|placed| placed.iter().for_each(|place| place.invalidate(None)));
}
