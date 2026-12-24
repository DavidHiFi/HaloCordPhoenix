//! The letter styles Better formatting writes between a pair of marks, with no
//! Sunbird calls, so it tests on the host.

use std::ops::Range;
use std::sync::LazyLock;

/// The letters the styles below replace, in their order.
const PLAIN: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}";
const SUPERSCRIPT: &str = " !\"#$%&'⁽⁾*⁺,⁻./⁰¹²³⁴⁵⁶⁷⁸⁹:;<⁼>?@ᴬᴮᶜᴰᴱᶠᴳᴴᴵᴶᴷᴸᴹᴺᴼᴾQᴿˢᵀᵁνᵂˣʸᶻ[\\]^_`ᵃᵇᶜᵈᵉᶠᵍʰᶦʲᵏˡᵐⁿᵒᵖᑫʳˢᵗᵘᵛʷˣʸᶻ{|}";
const SMALL_CAPS: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`ᴀʙᴄᴅᴇꜰɢʜɪᴊᴋʟᴍɴᴏᴘǫʀꜱᴛᴜᴠᴡxʏᴢ{|}";
const FULLWIDTH: &str = "　！＂＃＄％＆＇（）＊＋，－．／０１２３４５６７８９：；＜＝＞？＠ＡＢＣＤＥＦＧＨＩＪＫＬＭＮＯＰＱＲＳＴＵＶＷＸＹＺ［＼］＾＿｀ａｂｃｄｅｆｇｈｉｊｋｌｍｎｏｐｑｒｓｔｕｖｗｘｙｚ｛｜｝";
const UPSIDE_DOWN: &str = " ¡\"#$%℘,)(*+'-˙/0Ɩ↊Ɛ߈ϛ9ㄥ86:;>=<¿@∀ᗺƆᗡƎℲꓨHIՐꓘꓶWNOԀꝹꓤSꓕꓵΛMX⅄Z]\\[^‾,ɐqɔpǝɟᵷɥᴉɾʞꞁɯuodbɹsʇnʌʍxʎz}|{";
const LEET: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@48CD3FG#IJK1MN0PQЯ57UVWXY2[\\]^_`48cd3fg#ijk1mn0pqЯ57uvwxy2{|}";
const THICK: &str = "　!\"#$%&'()*+,-./0123456789:;<=>?@卂乃匚刀乇下厶卄工丁长乚从ん口尸㔿尺丂丅凵リ山乂丫乙[\\]^_`卂乃匚刀乇下厶卄工丁长乚从ん口尸㔿尺丂丅凵リ山乂丫乙{|}";

type Alphabet = [char; PLAIN.len()];

static SUPERSCRIPT_MAP: LazyLock<Alphabet> = LazyLock::new(|| alphabet(SUPERSCRIPT));
static SMALL_CAPS_MAP: LazyLock<Alphabet> = LazyLock::new(|| alphabet(SMALL_CAPS));
static FULLWIDTH_MAP: LazyLock<Alphabet> = LazyLock::new(|| alphabet(FULLWIDTH));
static UPSIDE_DOWN_MAP: LazyLock<Alphabet> = LazyLock::new(|| alphabet(UPSIDE_DOWN));
static LEET_MAP: LazyLock<Alphabet> = LazyLock::new(|| alphabet(LEET));
static THICK_MAP: LazyLock<Alphabet> = LazyLock::new(|| alphabet(THICK));

/// One letter style, in the order of `MARKS`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
   Superscript,
   SmallCaps,
   Fullwidth,
   UpsideDown,
   Mixed,
   Leet,
   Thick,
   FirstCaps,
   Upper,
   Lower,
}

/// Each style and the pair of marks that asks for it.
pub const MARKS: [(Style, &str); 10] = [
   (Style::Superscript, "^^"),
   (Style::SmallCaps, "%%"),
   (Style::Fullwidth, "##"),
   (Style::UpsideDown, "&&"),
   (Style::Mixed, "=="),
   (Style::Leet, "++"),
   (Style::Thick, "$$"),
   (Style::FirstCaps, "--"),
   (Style::Upper, ">>"),
   (Style::Lower, "<<"),
];

/// What the rewrite may touch.
#[derive(Debug)]
pub struct Rules {
   /// Which styles are on, in the order of `MARKS`.
   pub on:        [bool; 10],
   /// Leave anything inside backticks as typed.
   pub skip_code: bool,
   /// A backslash in front of a pair keeps the marks as typed.
   pub escapes:   bool,
   pub wrappers:  [String; 10],
   pub chain:     bool,
   pub appearance: Appearance,
}

#[derive(Clone, Copy, Debug)]
pub struct Appearance {
   pub fullwidth_map: bool,
   pub reverse:       bool,
   pub start_caps:    bool,
}

impl Default for Appearance {
   fn default() -> Self {
      Self { fullwidth_map: true, reverse: true, start_caps: true }
   }
}

impl Default for Rules {
   fn default() -> Self {
      Self {
         on:        [true; 10],
         skip_code: true,
         escapes:   true,
         wrappers:  MARKS.map(|(_, pair)| pair.to_owned()),
         chain:     true,
         appearance: Appearance::default(),
      }
   }
}

/// `text` with each run between a pair of marks restyled, or `None` when
/// nothing changed.
#[must_use]
pub fn rewrite(text: &str, rules: &Rules) -> Option<String> {
   let marks: Vec<(Style, &str)> = MARKS
      .iter()
      .zip(rules.on.iter().zip(&rules.wrappers))
      .filter_map(|(&(style, _), (&on, pair))| {
         (on && valid_wrapper(pair) && text.contains(pair)).then_some((style, pair.as_str()))
      })
      .collect();
   if marks.is_empty() {
      return None;
   }
   let mut done = String::with_capacity(text.len());
   let code = if rules.skip_code { code_spans(text) } else { Vec::new() };
   let mut line_start = 0;
   for line in text.split_inclusive(['\n', '\r']) {
      let spans = &code[code.partition_point(|span| span.end <= line_start)..];
      rewrite_line(line, line_start, rules, &marks, spans, &mut done);
      line_start += line.len();
   }
   (done != text).then_some(done)
}

fn valid_wrapper(pair: &str) -> bool {
   !pair.trim().is_empty() && !pair.contains(['\r', '\n'])
}

/// Finds pairs of equal-length backtick runs, skipping runs inside each span.
fn code_spans(text: &str) -> Vec<Range<usize>> {
   let mut runs: Vec<Range<usize>> = Vec::new();
   let mut previous_by_length: Vec<Option<usize>> = Vec::new();
   let mut offset = 0;
   while let Some(at) = text[offset..].find('`') {
      let start = offset + at;
      let length = text.as_bytes()[start..].iter().take_while(|&&byte| byte == b'`').count();
      let end = start + length;
      if previous_by_length.len() < length {
         previous_by_length.resize(length, None);
      }
      if let Some(previous) = previous_by_length[length - 1].replace(runs.len()) {
         runs[previous].end = end;
      }
      runs.push(start..start);
      offset = end;
   }
   let mut end = 0;
   runs.retain(|run| {
      if run.is_empty() || run.start < end || is_escaped(text, run.start) {
         return false;
      }
      end = run.end;
      true
   });
   runs
}

fn rewrite_line(
   line: &str,
   line_start: usize,
   rules: &Rules,
   marks: &[(Style, &str)],
   mut spans: &[Range<usize>],
   done: &mut String,
) {
   let mut rest = line;
   let mut copied = 0;
   while let Some(first) = rest.chars().next() {
      let offset = line.len() - rest.len();
      let at = line_start + offset;
      while spans.first().is_some_and(|span| span.end <= at) {
         spans = &spans[1..];
      }
      if let Some(span) = spans.first().filter(|span| span.start <= at) {
         rest = &line[(span.end - line_start).min(line.len())..];
         continue;
      }
      if first == '\\'
         && rules.escapes
         && let Some(&(_, pair)) = marks.iter().find(|&&(_, pair)| {
            rest[1..].starts_with(pair)
               && spans.first().is_none_or(|span| at + 1 + pair.len() <= span.start)
         })
         && !is_escaped(line, offset)
      {
         done.push_str(&line[copied..offset]);
         done.push_str(pair);
         rest = &rest[1 + pair.len()..];
         copied = line.len() - rest.len();
      } else if let Some((style, pair, inner)) = marks.iter().find_map(|&(style, pair)| {
         let after = rest.strip_prefix(pair)?;
         let start = at + pair.len();
         if spans.first().is_some_and(|span| span.start < start) {
            return None;
         }
         Some((style, pair, between(after, pair, rules.escapes, start, spans)?))
      }) {
         rest = &rest[pair.len() * 2 + inner.len()..];
         // Keep an enclosing pair intact when its content includes protected code.
         if spans.first().is_some_and(|span| span.start < line_start + line.len() - rest.len()) {
            continue;
         }
         done.push_str(&line[copied..offset]);
         if rules.chain && marks.iter().any(|&(_, pair)| inner.contains(pair)) {
            let mut nested = String::with_capacity(inner.len());
            rewrite_line(inner, 0, rules, marks, &[], &mut nested);
            done.push_str(&restyle(style, &nested, &rules.appearance));
         } else {
            done.push_str(&restyle(style, inner, &rules.appearance));
         }
         copied = line.len() - rest.len();
      } else {
         rest = &rest[first.len_utf8()..];
      }
   }
   done.push_str(&line[copied..]);
}

fn is_escaped(text: &str, at: usize) -> bool {
   text.as_bytes()[..at].iter().rev().take_while(|&&byte| byte == b'\\').count() % 2 != 0
}

/// The words before the next `pair` on the same line, when there are some.
fn between<'a>(
   after: &'a str,
   pair: &str,
   escapes: bool,
   start: usize,
   spans: &[Range<usize>],
) -> Option<&'a str> {
   let (end, _) = after.match_indices(pair).find(|&(index, _)| {
      let at = start + index;
      let next = spans.get(spans.partition_point(|span| span.end <= at));
      next.is_none_or(|span| at + pair.len() <= span.start) && (!escapes || !is_escaped(after, index))
   })?;
   let inner = &after[..end];
   (!inner.is_empty()).then_some(inner)
}

/// Returns a valid editor selection, including an empty range at the cursor.
#[must_use]
pub fn selection(text: &str, start: u32, end: u32) -> Option<Range<usize>> {
   let (start, end) = (usize::try_from(start).ok()?, usize::try_from(end).ok()?);
   let range = start.min(end)..start.max(end);
   text.get(range.clone())?;
   Some(range)
}

/// Uses draft marks when the send hook can read them outside skipped code.
#[must_use]
pub fn style_selection(
   index: usize,
   draft: &str,
   range: Range<usize>,
   text: &str,
   rules: &Rules,
) -> String {
   let (style, _) = MARKS[index];
   let styled = restyle(style, text, &rules.appearance);
   let pair = &rules.wrappers[index];
   if !rules.on[index]
      || !valid_wrapper(pair)
      || text.contains(pair)
      || text.contains(['\r', '\n'])
      || (rules.skip_code
         && code_spans(draft)
            .iter()
            .any(|code| range.start < code.end && range.end > code.start))
   {
      return styled;
   }
   let wrapped = format!("{pair}{text}{pair}");
   let (left, right) = (&draft[..range.start], &draft[range.end..]);
   let candidate = format!("{left}{wrapped}{right}");
   // Nearby marks or escapes can consume a delimiter that works in isolation.
   let rewritten_left = rewrite(left, rules);
   let rewritten_right = rewrite(right, rules);
   let expected = format!(
      "{}{styled}{}",
      rewritten_left.as_deref().unwrap_or(left),
      rewritten_right.as_deref().unwrap_or(right),
   );
   if rewrite(&candidate, rules).as_deref() == Some(expected.as_str()) { wrapped } else { styled }
}

/// A Markdown format the menu puts around the selection.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Markdown {
   Bold,
   Italic,
   Underline,
   Strikethrough,
   Spoiler,
   Code,
   CodeBlock,
   Quote,
   List,
}

/// Every Markdown format, in menu order.
pub const MARKDOWN: [Markdown; 9] = [
   Markdown::Bold,
   Markdown::Italic,
   Markdown::Underline,
   Markdown::Strikethrough,
   Markdown::Spoiler,
   Markdown::Code,
   Markdown::CodeBlock,
   Markdown::Quote,
   Markdown::List,
];

pub const CODE_LANGUAGES: &[(&str, &str)] = &[
   ("Ada", "ada"),
   ("Awk", "awk"),
   ("Bash", "bash"),
   ("C", "c"),
   ("Clojure", "clj"),
   ("CoffeeScript", "coffeescript"),
   ("C++", "cpp"),
   ("Crystal", "crystal"),
   ("C#", "csharp"),
   ("CSS", "css"),
   ("D", "d"),
   ("Dart", "dart"),
   ("Delphi", "delphi"),
   ("Dockerfile", "dockerfile"),
   ("Elixir", "elixir"),
   ("Elm", "elm"),
   ("Erlang", "erl"),
   ("F#", "fs"),
   ("Go", "go"),
   ("GraphQL", "graphql"),
   ("Groovy", "groovy"),
   ("Haskell", "hs"),
   ("HTML/XML", "html"),
   ("Java", "java"),
   ("JavaScript", "js"),
   ("JSON", "json"),
   ("Julia", "julia"),
   ("Kotlin", "kt"),
   ("LaTeX", "latex"),
   ("Less", "less"),
   ("Lisp", "lisp"),
   ("Lua", "lua"),
   ("Markdown", "markdown"),
   ("Matlab", "matlab"),
   ("Makefile", "mk"),
   ("Nginx", "nginx"),
   ("Nim", "nim"),
   ("OCaml", "ml"),
   ("Perl", "perl"),
   ("PHP", "php"),
   ("PowerShell", "powershell"),
   ("Prolog", "prolog"),
   ("Python", "py"),
   ("Raku", "pl"),
   ("R", "r"),
   ("Rust", "rs"),
   ("Ruby", "ruby"),
   ("SAS", "sas"),
   ("Scala", "scala"),
   ("Scheme", "scheme"),
   ("SCSS", "scss"),
   ("SQL", "sql"),
   ("Swift", "swift"),
   ("Tcl", "tcl"),
   ("TypeScript", "ts"),
   ("VB.NET", "vbnet"),
   ("VHDL", "vhdl"),
   ("Zsh", "zsh"),
];

impl Markdown {
   /// The marks put on each side, for the formats that wrap.
   const fn wrapper(self) -> Option<(&'static str, &'static str)> {
      match self {
         Self::Bold => Some(("**", "**")),
         Self::Italic => Some(("*", "*")),
         Self::Underline => Some(("__", "__")),
         Self::Strikethrough => Some(("~~", "~~")),
         Self::Spoiler => Some(("||", "||")),
         Self::Code => Some(("`", "`")),
         Self::CodeBlock | Self::Quote | Self::List => None,
      }
   }

   /// The mark put at the start of each line, for the formats that prefix.
   const fn prefix(self) -> Option<&'static str> {
      match self {
         Self::Quote => Some("> "),
         Self::List => Some("- "),
         _ => None,
      }
   }
}

/// `text` with `format` put on, or taken off when it already has it.
#[must_use]
pub fn markdown(format: Markdown, text: &str) -> String {
   if format == Markdown::CodeBlock {
      return code_body(text).map_or_else(|| code_block(text, ""), str::to_owned);
   }
   if let Some((open, close)) = format.wrapper() {
      return match text
         .strip_prefix(open)
         .and_then(|rest| rest.strip_suffix(close))
      {
         Some(inner) if text.len() >= open.len() + close.len() => inner.to_owned(),
         _ => format!("{open}{text}{close}"),
      };
   }
   let prefix = format.prefix().unwrap_or_default();
   text.split('\n')
      .map(|line| {
         line.strip_prefix(prefix)
            .map_or_else(|| format!("{prefix}{line}"), str::to_owned)
      })
      .collect::<Vec<_>>()
      .join("\n")
}

fn code_body(text: &str) -> Option<&str> {
   let fenced = text.strip_prefix("```")?.strip_suffix("```")?;
   let Some((language, body)) = fenced.split_once('\n') else {
      return (!fenced.contains('`')).then_some(fenced);
   };
   if !language.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '+' | '-')) {
      return None;
   }
   body.strip_suffix('\n')
}

/// Wraps code or changes the language of an already fenced selection.
#[must_use]
pub fn code_block(text: &str, language: &str) -> String {
   let body = code_body(text).unwrap_or(text);
   format!("```{language}\n{body}\n```")
}

/// `text` in `style`.
#[must_use]
pub fn restyle(style: Style, text: &str, appearance: &Appearance) -> String {
   match style {
      Style::Superscript => swap(&SUPERSCRIPT_MAP, text.chars()),
      Style::SmallCaps => swap(&SMALL_CAPS_MAP, text.chars()),
      Style::Fullwidth if appearance.fullwidth_map => swap(&FULLWIDTH_MAP, text.chars()),
      Style::Fullwidth => {
         let mut output = String::with_capacity(text.len());
         let mut letters = text.chars().peekable();
         while let Some(letter) = letters.next() {
            output.push(letter.to_ascii_uppercase());
            if alphabet_index(letter).is_some() && letters.peek().is_some() {
               output.push(' ');
            }
         }
         output
      },
      Style::UpsideDown if appearance.reverse => swap(&UPSIDE_DOWN_MAP, text.chars().rev()),
      Style::UpsideDown => swap(&UPSIDE_DOWN_MAP, text.chars()),
      Style::Mixed => {
         let mut output = String::with_capacity(text.len());
         let mut upper = appearance.start_caps;
         for letter in text.chars() {
            if !letter.is_lowercase() && !letter.is_uppercase() {
               output.push(letter);
               continue;
            }
            if upper {
               output.extend(letter.to_uppercase());
            } else {
               output.extend(letter.to_lowercase());
            }
            upper = !upper;
         }
         output
      },
      Style::Leet => swap(&LEET_MAP, text.chars()),
      Style::Thick => swap(&THICK_MAP, text.chars()),
      Style::FirstCaps => {
         let mut output = String::with_capacity(text.len());
         let mut first = true;
         for letter in text.chars() {
            if first {
               output.extend(letter.to_uppercase());
            } else {
               output.push(letter);
            }
            first = letter == ' ';
         }
         output
      },
      Style::Upper => text.to_uppercase(),
      Style::Lower => text.to_lowercase(),
   }
}

fn alphabet(style: &str) -> Alphabet {
   let mut letters = style.chars();
   std::array::from_fn(|_| letters.next().expect("every style maps the same ASCII range"))
}

fn alphabet_index(letter: char) -> Option<usize> {
   (letter as usize).checked_sub(b' ' as usize).filter(|&index| index < PLAIN.len())
}

/// Substitutes mapped ASCII letters and keeps the remaining characters.
fn swap(style: &Alphabet, letters: impl Iterator<Item = char>) -> String {
   letters.map(|letter| alphabet_index(letter).map_or(letter, |index| style[index])).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   fn all(text: &str) -> String {
      rewrite(text, &Rules::default()).unwrap_or_else(|| text.to_owned())
   }

   #[test]
   fn every_style_lines_up_with_the_plain_letters() {
      let plain = PLAIN.chars().count();
      for style in [SUPERSCRIPT, SMALL_CAPS, FULLWIDTH, UPSIDE_DOWN, LEET, THICK] {
         assert_eq!(style.chars().count(), plain);
      }
   }

   #[test]
   fn each_pair_of_marks_restyles_what_is_between() {
      assert_eq!(all("a ^^2^^ b"), "a ² b");
      assert_eq!(all("%%abc%%"), "ᴀʙᴄ");
      assert_eq!(all("##Hi##"), "Ｈｉ");
      assert_eq!(all("&&abc&&"), "ɔqɐ");
      assert_eq!(all("==hello=="), "HeLlO");
      assert_eq!(all("++leet++"), "1337");
      assert_eq!(all("$$ab$$"), "卂乃");
      assert_eq!(all("--the big dog--"), "The Big Dog");
      assert_eq!(all(">>loud>>"), "LOUD");
      assert_eq!(all("<<QUIET<<"), "quiet");
   }

   #[test]
   fn original_alphabets_and_appearance_switches() {
      assert_eq!(all("^^iV^^ %%AbfS%% &&ABC&&"), "ᶦν AʙꜰS Ɔᗺ∀");
      assert_eq!(all("==hi, world!=="), "Hi, WoRlD!");
      assert_eq!(all("==éabc=="), "ÉaBc");
      let rules = Rules {
         appearance: Appearance {
            fullwidth_map: false,
            reverse: false,
            start_caps: false,
         },
         ..Rules::default()
      };
      assert_eq!(
         rewrite("##Hi## &&ABC&& ==hi, world!==", &rules).as_deref(),
         Some("H I ∀ᗺƆ hI, wOrLd!")
      );
   }

   #[test]
   fn custom_marks_and_chaining() {
      let mut rules = Rules::default();
      rules.wrappers[8] = "✨".to_owned();
      assert_eq!(rewrite("✨hi✨ >>hi>>", &rules).as_deref(), Some("HI >>hi>>"));
      assert_eq!(rewrite("##✨hi✨##", &rules).as_deref(), Some("ＨＩ"));
      rules.chain = false;
      assert_eq!(rewrite("##✨hi✨##", &rules).as_deref(), Some("✨ｈｉ✨"));
      rules.wrappers[8].clear();
      assert_eq!(rewrite("hi", &rules), None);
   }

   #[test]
   fn toolbar_marks_round_trip_and_direct_styles_survive_when_send_marks_are_off() {
      let mut rules = Rules::default();
      rules.wrappers[8] = "✨".to_owned();
      let draft = "prefix é😀 suffix";
      let range = selection(draft, 13, 7).unwrap();
      let select_upper = |rules: &Rules| {
         style_selection(8, draft, range.clone(), &draft[range.clone()], rules)
      };
      assert_eq!(select_upper(&rules), "✨é😀✨");
      assert_eq!(rewrite("prefix ✨é😀✨ suffix", &rules).as_deref(), Some("prefix É😀 suffix"));
      assert_eq!(style_selection(8, "a✨b", 0..6, "a✨b", &rules), "A✨B");
      assert_eq!(style_selection(8, "a\nb", 0..3, "a\nb", &rules), "A\nB");
      rules.wrappers[0] = "✨".to_owned();
      assert_eq!(select_upper(&rules), "É😀");
      rules.on[8] = false;
      assert_eq!(select_upper(&rules), "É😀");
   }

   #[test]
   fn toolbar_styles_inline_and_fenced_code_directly_when_code_is_skipped() {
      let mut rules = Rules::default();
      assert_eq!(style_selection(8, "é `hi`", 4..6, "hi", &rules), "HI");
      assert_eq!(style_selection(8, "```rs\nhi\n```", 6..8, "hi", &rules), "HI");
      assert_eq!(style_selection(8, "`code`", 3..3, "hi", &rules), "HI");
      assert_eq!(style_selection(8, "`code`hi", 6..8, "hi", &rules), ">>hi>>");
      assert_eq!(style_selection(8, "` hi", 2..4, "hi", &rules), ">>hi>>");
      rules.skip_code = false;
      assert_eq!(style_selection(8, "`hi`", 1..3, "hi", &rules), ">>hi>>");
   }

   #[test]
   fn toolbar_checks_marks_against_the_draft_that_will_be_sent() {
      let rules = Rules::default();
      let draft = "😀 \\éclair";
      let range = selection(draft, 13, 6).unwrap();
      assert_eq!(style_selection(8, draft, range.clone(), &draft[range], &rules), "ÉCLAIR");
      assert_eq!(style_selection(8, ">>before hi", 9..11, "hi", &rules), "HI");
      assert_eq!(style_selection(8, ">>before>> hi", 11..13, "hi", &rules), ">>hi>>");
      assert_eq!(style_selection(8, ">>before ", 9..9, "sample", &rules), "SAMPLE");
      assert_eq!(style_selection(8, "hello ", 6..6, "sample", &rules), ">>sample>>");
   }

   #[test]
   fn code_boundaries_and_escapes_survive_mixed_input() {
      assert_eq!(all(">>left `>>code>>` right>> >>outside>>"), ">>left `>>code>>` right>> OUTSIDE");
      assert_eq!(all(">>left\rright>>\r\n>>next>>"), ">>left\rright>>\r\nNEXT");
      assert_eq!(all(r"\\>>hi>>"), r"\\HI");
      assert_eq!(all(r"\\\>>hi>>"), r"\\>>hi>>");
      assert_eq!(all(r">>hi\\>>"), r"HI\\");
      assert_eq!(all(r">>hi\>>"), r">>hi>>");
      assert_eq!(all(r"\`>>x>>` then >>y>>"), r"\`X` then Y");
   }

   #[test]
   fn unicode_transforms_keep_unmapped_scalars_and_handle_case_expansion() {
      assert_eq!(all("==é🙂Ü-ß=="), "É🙂ü-SS");
      assert_eq!(all("==e\u{0301}CLAIR=="), "E\u{0301}cLaIr");
      assert_eq!(all("--  élan  ßeta --"), "  Élan  SSeta ");
      assert_eq!(all("&&a🙂界&&"), "界🙂ɐ");
      assert_eq!(all("##a🙂界~##"), "ａ🙂界~");
      assert_eq!(all("<<İ😀<<"), "i\u{0307}😀");
   }

   #[test]
   fn repeated_marks_preserve_surrounding_text() {
      let source = "before >>étude>> ".repeat(220) + "after";
      let expected = "before ÉTUDE ".repeat(220) + "after";
      assert_eq!(all(&source), expected);
   }

   #[test]
   fn code_escapes_and_unfinished_marks_stay_as_written() {
      assert_eq!(all("`^^x^^` and ^^x^^"), "`^^x^^` and ˣ");
      assert_eq!(all("```\n>>x>>\n```"), "```\n>>x>>\n```");
      assert_eq!(all("\\^^x^^"), "^^x^^");
      assert_eq!(all("^^no end"), "^^no end");
      assert_eq!(all("^^across\nlines^^"), "^^across\nlines^^");
      assert_eq!(all("^^^^"), "^^^^");
      assert_eq!(all("a ``` b"), "a ``` b");
   }

   #[test]
   fn unmatched_backticks_leave_later_marks_and_matched_code_independent() {
      assert_eq!(all("` then ^^hi^^"), "` then ʰᶦ");
      assert_eq!(all("``` then ^^hi^^"), "``` then ʰᶦ");
      assert_eq!(all("` ``^^hi^^`` then ^^hi^^"), "` ``^^hi^^`` then ʰᶦ");
      assert_eq!(all("``a ` ^^hi^^`` then ^^hi^^"), "``a ` ^^hi^^`` then ʰᶦ");
   }

   #[test]
   fn unchanged_text_gives_none() {
      assert_eq!(rewrite("plain words", &Rules::default()), None);
   }

   #[test]
   fn switched_off_styles_and_rules_are_left_alone() {
      let mut rules = Rules::default();
      rules.on[0] = false;
      assert_eq!(rewrite("^^x^^", &rules), None);
      assert_eq!(rewrite("^^x^^ >>y>>", &rules).as_deref(), Some("^^x^^ Y"));
      let rules = Rules {
         skip_code: false,
         ..Rules::default()
      };
      assert_eq!(rewrite("`>>x>>`", &rules).as_deref(), Some("`X`"));
      let rules = Rules {
         escapes: false,
         ..Rules::default()
      };
      assert_eq!(rewrite("\\>>x>>", &rules).as_deref(), Some("\\X"));
      let rules = Rules {
         on: [false; 10],
         ..Rules::default()
      };
      assert_eq!(rewrite(">>x>>", &rules), None);
   }

   #[test]
   fn selection_handles_utf8_and_distinguishes_empty_and_invalid_ranges() {
      assert_eq!(selection("a😀b", 1, 5), Some(1..5));
      assert_eq!(selection("a😀b", 1, 4), None);
      assert_eq!(selection("a😀b", 5, 5), Some(5..5));
      assert_eq!(selection("a😀b", 4, 4), None);
      assert_eq!(selection("a😀b", 5, 1), Some(1..5));
   }

   #[test]
   fn markdown_wraps_and_unwraps() {
      assert_eq!(markdown(Markdown::Bold, "hi"), "**hi**");
      assert_eq!(markdown(Markdown::Bold, "**hi**"), "hi");
      assert_eq!(markdown(Markdown::Italic, "*"), "***");
      assert_eq!(markdown(Markdown::Spoiler, "x"), "||x||");
      assert_eq!(markdown(Markdown::CodeBlock, "a\nb"), "```\na\nb\n```");
      assert_eq!(markdown(Markdown::CodeBlock, "```\na\n```"), "a");
      assert_eq!(markdown(Markdown::Quote, "a\nb"), "> a\n> b");
      assert_eq!(markdown(Markdown::Quote, "> a\n> b"), "a\nb");
      assert_eq!(markdown(Markdown::Quote, "> a\nb"), "a\n> b");
      assert_eq!(markdown(Markdown::CodeBlock, "```\n    line  \n```"), "    line  ");
      assert_eq!(markdown(Markdown::List, "a\n- b"), "- a\nb");
      assert_eq!(markdown(Markdown::Underline, ""), "____");
   }

   #[test]
   fn code_languages_keep_indentation_and_can_replace_a_language() {
      let code = "    if true {\n        println!(\"😀\");\n    }\n";
      let rust = code_block(code, "rs");
      assert_eq!(rust, format!("```rs\n{code}\n```"));
      assert_eq!(code_block(&rust, "py"), format!("```py\n{code}\n```"));
      assert_eq!(markdown(Markdown::CodeBlock, &rust), code);
      for &(label, language) in CODE_LANGUAGES {
         assert!(!label.is_empty());
         assert_eq!(markdown(Markdown::CodeBlock, &code_block(code, language)), code);
      }
   }
}
