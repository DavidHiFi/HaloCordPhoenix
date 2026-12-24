mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler,
};
use logic::{
   Appearance,
   CODE_LANGUAGES,
   MARKDOWN,
   MARKS,
   Markdown,
   Rules,
   Style,
};
use sunbird::plugin::{
   host::current_user,
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Choice,
      Component,
      Mounted,
      Node,
      choose,
      composer,
      current_place,
      insert_composer,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Location {
   #[choice(value = "chatbar", label = "Beside the message box")]
   ChatBar,
   #[choice(value = "headerbar", label = "In the title bar")]
   HeaderBar,
   #[choice(value = "channeltoolbar", label = "In the channel header")]
   ChannelToolbar,
   #[choice(value = "disabled", label = "Nowhere")]
   Disabled,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "enableWrapperSyntax",
      title = "Marks change the text on send",
      description = "Off, marks like ^^ and %% go out as typed; the button still works",
      default = true
   )]
   wrapper_syntax: bool,
   #[setting(
      key = "superscript",
      title = "Superscript on send",
      description = "Send marked text in small raised letters",
      default = true
   )]
   superscript: bool,
   #[setting(
      key = "smallCaps",
      title = "Small capitals on send",
      description = "Send marked text in small capitals",
      default = true
   )]
   small_caps:  bool,
   #[setting(
      key = "fullwidth",
      title = "Fullwidth on send",
      description = "Send marked text in wide or spaced letters",
      default = true
   )]
   fullwidth:   bool,
   #[setting(
      key = "upsideDown",
      title = "Upside down on send",
      description = "Send marked text upside down",
      default = true
   )]
   upside_down: bool,
   #[setting(
      key = "mixed",
      title = "Mixed caps on send",
      description = "Send marked text in alternating capitals",
      default = true
   )]
   mixed:       bool,
   #[setting(
      key = "leet",
      title = "Leet on send",
      description = "Send marked text in leet speak",
      default = true
   )]
   leet:        bool,
   #[setting(
      key = "thick",
      title = "Thick on send",
      description = "Send marked text in thick strokes",
      default = true
   )]
   thick:       bool,
   #[setting(
      key = "firstCaps",
      title = "First Letters Big on send",
      description = "Capitalise the first letter of each marked word",
      default = true
   )]
   first_caps:  bool,
   #[setting(
      key = "upper",
      title = "Upper case on send",
      description = "Send marked text in capitals",
      default = true
   )]
   upper:       bool,
   #[setting(
      key = "lower",
      title = "Lower case on send",
      description = "Send marked text in lowercase",
      default = true
   )]
   lower:       bool,
   #[setting(
      key = "skipCode",
      title = "Leave code alone",
      description = "Marks inside backticks stay as typed",
      default = true
   )]
   skip_code:   bool,
   #[setting(
      key = "escapes",
      title = "Backslash keeps marks",
      description = "A backslash in front of a pair of marks sends the marks as typed",
      default = true
   )]
   escapes:     bool,
   #[setting(
      key = "showButton",
      title = "Message box button",
      description = "Show the button that opens the formatting menu",
      default = true
   )]
   show_button: bool,
   #[setting(
      key = "location",
      title = "Where the button goes",
      description = "Beside the message box, in the title bar, or in the channel header",
      default = Location::ChatBar
   )]
   location:    Location,
   #[setting(
      key = "markdownInMenu",
      title = "Bold, italic and the rest in the menu",
      description = "The button's menu also offers bold, italic, underline, strikethrough, spoiler, code, code block, quote and list",
      default = true
   )]
   markdown:    bool,
   #[setting(
      key = "placeholder",
      title = "Button's sample text",
      description = "Leave this blank to format selected text only",
      default = ""
   )]
   placeholder: String,
   #[setting(
      key = "useIcons",
      title = "Use an icon in the message box",
      description = "Turn off to show Aa on the formatting button",
      default = true
   )]
   use_icons: bool,
   #[setting(
      key = "fullWidthMap",
      title = "Use wide characters",
      description = "Turn off to put spaces between letters instead",
      default = true
   )]
   fullwidth_map: bool,
   #[setting(
      key = "reorderUpsidedown",
      title = "Reverse upside-down text",
      description = "Reverse the order of flipped letters",
      default = true
   )]
   reverse: bool,
   #[setting(
      key = "startCaps",
      title = "Start mixed caps with a capital",
      description = "Choose the case of the first letter in mixed caps",
      default = true
   )]
   start_caps: bool,
   #[setting(
      key = "chainFormats",
      title = "Combine nested formats",
      description = "Apply marks inside another pair before formatting the outer text",
      default = true
   )]
   chain: bool,
   #[setting(
      key = "boldButton",
      title = "Show Bold in menu",
      default = true
   )]
   show_bold: bool,
   #[setting(
      key = "italicButton",
      title = "Show Italic in menu",
      default = true
   )]
   show_italic: bool,
   #[setting(
      key = "underlineButton",
      title = "Show Underline in menu",
      default = true
   )]
   show_underline: bool,
   #[setting(
      key = "strikethroughButton",
      title = "Show Strikethrough in menu",
      default = true
   )]
   show_strikethrough: bool,
   #[setting(
      key = "spoilerButton",
      title = "Show Spoiler in menu",
      default = true
   )]
   show_spoiler: bool,
   #[setting(
      key = "codeButton",
      title = "Show Inline code in menu",
      default = true
   )]
   show_code: bool,
   #[setting(
      key = "codeblockButton",
      title = "Show Code block in menu",
      default = true
   )]
   show_code_block: bool,
   #[setting(
      key = "superscriptButton",
      title = "Show Superscript in menu",
      default = true
   )]
   show_superscript: bool,
   #[setting(
      key = "smallcapsButton",
      title = "Show Small capitals in menu",
      default = true
   )]
   show_small_caps: bool,
   #[setting(
      key = "fullwidthButton",
      title = "Show Fullwidth in menu",
      default = true
   )]
   show_fullwidth: bool,
   #[setting(
      key = "upsidedownButton",
      title = "Show Upside down in menu",
      default = true
   )]
   show_upside_down: bool,
   #[setting(
      key = "variedButton",
      title = "Show Mixed caps in menu",
      default = true
   )]
   show_mixed: bool,
   #[setting(
      key = "leetButton",
      title = "Show Leet in menu",
      default = true
   )]
   show_leet: bool,
   #[setting(
      key = "thiccButton",
      title = "Show Thick in menu",
      default = true
   )]
   show_thick: bool,
   #[setting(
      key = "firstcapsButton",
      title = "Show First Letters Big in menu",
      default = true
   )]
   show_first_caps: bool,
   #[setting(
      key = "uppercaseButton",
      title = "Show Upper case in menu",
      default = true
   )]
   show_upper: bool,
   #[setting(
      key = "lowercaseButton",
      title = "Show Lower case in menu",
      default = true
   )]
   show_lower: bool,
   #[setting(
      key = "superscriptWrapper",
      title = "Superscript marks",
      default = "^^"
   )]
   superscript_wrapper: String,
   #[setting(
      key = "smallcapsWrapper",
      title = "Small capitals marks",
      default = "%%"
   )]
   small_caps_wrapper: String,
   #[setting(
      key = "fullwidthWrapper",
      title = "Fullwidth marks",
      default = "##"
   )]
   fullwidth_wrapper: String,
   #[setting(
      key = "upsidedownWrapper",
      title = "Upside down marks",
      default = "&&"
   )]
   upside_down_wrapper: String,
   #[setting(
      key = "variedWrapper",
      title = "Mixed caps marks",
      default = "=="
   )]
   mixed_wrapper: String,
   #[setting(
      key = "leetWrapper",
      title = "Leet marks",
      default = "++"
   )]
   leet_wrapper: String,
   #[setting(
      key = "thiccWrapper",
      title = "Thick marks",
      default = "$$"
   )]
   thick_wrapper: String,
   #[setting(
      key = "firstcapsWrapper",
      title = "First Letters Big marks",
      default = "--"
   )]
   first_caps_wrapper: String,
   #[setting(
      key = "uppercaseWrapper",
      title = "Upper case marks",
      default = ">>"
   )]
   upper_wrapper: String,
   #[setting(
      key = "lowercaseWrapper",
      title = "Lower case marks",
      default = "<<"
   )]
   lower_wrapper: String,
}

impl Options {
   fn rules(&self) -> Rules {
      Rules {
         on:        [
            self.superscript,
            self.small_caps,
            self.fullwidth,
            self.upside_down,
            self.mixed,
            self.leet,
            self.thick,
            self.first_caps,
            self.upper,
            self.lower,
         ].map(|on| self.wrapper_syntax && on),
         skip_code: self.skip_code,
         escapes:   self.escapes,
         wrappers:  [
            self.superscript_wrapper.clone(),
            self.small_caps_wrapper.clone(),
            self.fullwidth_wrapper.clone(),
            self.upside_down_wrapper.clone(),
            self.mixed_wrapper.clone(),
            self.leet_wrapper.clone(),
            self.thick_wrapper.clone(),
            self.first_caps_wrapper.clone(),
            self.upper_wrapper.clone(),
            self.lower_wrapper.clone(),
         ],
         chain: self.chain,
         appearance: Appearance {
            fullwidth_map: self.fullwidth_map,
            reverse: self.reverse,
            start_caps: self.start_caps,
         },
      }
   }

   fn markdown_buttons(&self) -> [bool; 9] {
      [
         self.show_bold,
         self.show_italic,
         self.show_underline,
         self.show_strikethrough,
         self.show_spoiler,
         self.show_code,
         self.show_code_block,
         true,
         true,
      ]
   }

   fn style_buttons(&self) -> [bool; 10] {
      [
         self.show_superscript,
         self.show_small_caps,
         self.show_fullwidth,
         self.show_upside_down,
         self.show_mixed,
         self.show_leet,
         self.show_thick,
         self.show_first_caps,
         self.show_upper,
         self.show_lower,
      ]
   }
}

struct State {
   rules:  Rules,
   _send:  SendHook,
   place:  Option<(Slot, bool)>,
   button: Option<Mounted>,
   use_icons: bool,
}

thread_local! {
   static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Where the button goes and whether the title bar is wanted, or none.
fn place(options: &Options) -> Option<(Slot, bool)> {
   if !options.show_button {
      return None;
   }
   match options.location {
      Location::ChatBar => Some((Slot::ComposerActions, false)),
      Location::HeaderBar => Some((Slot::HeaderActions, true)),
      Location::ChannelToolbar => Some((Slot::HeaderActions, false)),
      Location::Disabled => None,
   }
}

/// The title bar is where HaloCord put header buttons. A Sunbird without that row has the channel
/// header.
fn attach(slot: Slot, title_bar: bool, node: &Node) -> Result<Mounted, sunbird::plugin::ui::UiError> {
   if title_bar && let Ok(mounted) = mount("title-bar", node) {
      return Ok(mounted);
   }
   mount(slot.name(), node)
}

fn button(place: Option<(Slot, bool)>, use_icons: bool) -> Option<Mounted> {
   let (slot, title_bar) = place?;
   let icon = if slot == Slot::HeaderActions {
      Some(Icon::Mana("Text".to_owned()))
   } else if use_icons {
      // The original toolbar's small-cap glyph also reads at composer size.
      Some(Icon::Svg(
         r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2.5 4v3h5v12h3V7h5V4h-13zm19 5h-9v3h3v7h3v-7h3V9z"/></svg>"#
            .to_owned(),
      ))
   } else {
      None
   };
   let made = Node::create(0, &Component::Button(Button {
      label:    if icon.is_some() { "Better formatting" } else { "Aa" }.to_owned(),
      icon,
      style:    ButtonStyle::Ghost,
      active:   false,
      disabled: false,
   }))
   .and_then(|node| attach(slot, title_bar, &node));
   made
      .inspect_err(|err| {
         write(Level::Info, &format!("hc-better-formatting: no button: {}", err.name()));
      })
      .ok()
}

fn label(style: Style) -> &'static str {
   match style {
      Style::Superscript => "Superscript",
      Style::SmallCaps => "Small capitals",
      Style::Fullwidth => "Fullwidth",
      Style::UpsideDown => "Upside down",
      Style::Mixed => "Mixed caps",
      Style::Leet => "Leet",
      Style::Thick => "Thick",
      Style::FirstCaps => "First Letters Big",
      Style::Upper => "Upper case",
      Style::Lower => "Lower case",
   }
}

fn markdown_label(format: Markdown) -> &'static str {
   match format {
      Markdown::Bold => "Bold",
      Markdown::Italic => "Italic",
      Markdown::Underline => "Underline",
      Markdown::Strikethrough => "Strikethrough",
      Markdown::Spoiler => "Spoiler",
      Markdown::Code => "Code",
      Markdown::CodeBlock => "Code block",
      Markdown::Quote => "Quote",
      Markdown::List => "List",
   }
}

/// One row of the button's menu.
#[derive(Clone, Copy)]
enum Pick {
   Markdown(Markdown),
   CodeLanguage,
   Style(usize, Style),
}

async fn pick_language() -> Option<&'static str> {
   let groups = [('A', 'D'), ('E', 'J'), ('K', 'N'), ('O', 'R'), ('S', 'Z')];
   let rows = groups
      .iter()
      .map(|(first, last)| Choice {
         label: format!("{first}–{last}"),
         icon: None,
         danger: false,
      })
      .collect();
   let index = choose(Some("Code block language".to_owned()), None, rows).await?;
   let &(first, last) = groups.get(usize::try_from(index).ok()?)?;
   let languages: Vec<_> = CODE_LANGUAGES
      .iter()
      .copied()
      .filter(|(name, _)| name.starts_with(|ch| (first..=last).contains(&ch)))
      .collect();
   let rows = languages
      .iter()
      .map(|(label, _)| Choice { label: (*label).to_owned(), icon: None, danger: false })
      .collect();
   let title = format!("Code block language ({first}–{last})");
   let index = choose(Some(title), None, rows).await?;
   languages.get(usize::try_from(index).ok()?).map(|&(_, language)| language)
}

/// Asks which format to use, then puts it on the selected text, or on the
/// sample word when nothing is selected.
async fn pick_style() {
   let options = Options::load();
   let place = current_place();
   let user = current_user();
   let Some(before) = composer() else {
      return;
   };
   let Some(range) = logic::selection(&before.text, before.start, before.end) else {
      return;
   };
   let selected = &before.text[range.clone()];
   let rules = options.rules();
   let mut offered: Vec<Pick> = Vec::new();
   if options.markdown {
      for (format, show) in MARKDOWN.into_iter().zip(options.markdown_buttons()) {
         if show {
            offered.push(Pick::Markdown(format));
            if format == Markdown::CodeBlock {
               offered.push(Pick::CodeLanguage);
            }
         }
      }
   }
   offered.extend(
      MARKS
         .into_iter()
         .zip(options.style_buttons())
         .enumerate()
         .filter_map(|(index, ((style, _), show))| show.then_some(Pick::Style(index, style))),
   );
   if offered.is_empty() {
      return;
   }
   let rows = offered
      .iter()
      .map(|pick| Choice {
         label:  match pick {
            Pick::Markdown(format) => markdown_label(*format).to_owned(),
            Pick::CodeLanguage => "Code block with language".to_owned(),
            Pick::Style(_, style) => logic::restyle(*style, label(*style), &rules.appearance),
         },
         icon:   None,
         danger: false,
      })
      .collect();
   let Some(picked) = choose(Some("Better formatting".to_owned()), None, rows).await else {
      return;
   };
   let Some(&pick) = usize::try_from(picked).ok().and_then(|at| offered.get(at)) else {
      return;
   };
   if selected.is_empty() && options.placeholder.is_empty() {
      toast("Select the text you want to format first.");
      return;
   }
   let text = if selected.is_empty() { options.placeholder.as_str() } else { selected };
   let replacement = match pick {
      Pick::Markdown(format) => logic::markdown(format, text),
      Pick::CodeLanguage => {
         let Some(language) = pick_language().await else {
            return;
         };
         logic::code_block(text, language)
      },
      Pick::Style(index, _) => {
         logic::style_selection(index, &before.text, range.clone(), text, &rules)
      },
   };
   // The picker is asynchronous. Avoid replacing a different draft or range.
   let now = current_place();
   if now.channel != place.channel || now.guild != place.guild || current_user() != user {
      return;
   }
   let Some(after) = composer() else {
      return;
   };
   if before.text != after.text
      || logic::selection(&after.text, after.start, after.end).as_ref() != Some(&range)
   {
      return;
   }
   if replacement != selected && let Err(err) = insert_composer(&replacement) {
      toast(&format!("Could not format the selection: {}", err.name()));
   }
}

struct BetterFormatting;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [messages],
   description: "Write ^^small^^, %%caps%%, ##wide##, &&flip&& and more, or pick a format from the button for the selected text",
   version: "0.3.1",
   author: "DavidHiFi",
)]
impl Plugin for BetterFormatting {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let place = place(&options);
      STATE.set(Some(State {
         rules:  options.rules(),
         _send:  hook_send(0),
         place,
         button: button(place, options.use_icons),
         use_icons: options.use_icons,
      }));
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      STATE
         .with_borrow(|state| logic::rewrite(&text, &state.as_ref()?.rules))
         .map_or(Verdict::Keep, Verdict::Replace)
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, _place: Place) {
      if matches!(event, ui_handler::Event::Press) {
         pick_style().await;
      }
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| {
         if let Some(state) = state {
            state.rules = options.rules();
            let place = place(&options);
            if place != state.place || options.use_icons != state.use_icons {
               state.button = None;
               state.place = place;
               state.use_icons = options.use_icons;
               state.button = button(place, options.use_icons);
            }
         }
      });
   }
}
