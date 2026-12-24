#[path = "../../../plugins/hc-character-counter/src/logic.rs"] mod hc_character_counter;
#[path = "../../../plugins/hc-better-formatting/src/logic.rs"] mod hc_better_formatting;
#[path = "../../../plugins/hc-normalize-links/src/logic.rs"] mod hc_normalize_links;
#[path = "../../../plugins/hc-send-timestamps/src/logic.rs"] mod hc_send_timestamps;
#[path = "../../../plugins/hc-copy-media-link/src/logic.rs"] mod hc_copy_media_link;

#[test]
fn mixed_draft_preserves_emoji_formatting_and_link_target() {
   use hc_better_formatting::{Markdown, markdown};
   use hc_normalize_links::{Rules, normalize};

   let label = markdown(Markdown::Bold, "🎧");
   assert_eq!(hc_character_counter::count(&label), 6);
   let draft = format!("{label} `13:37` https://ptb.discord.com/channels/1/2/3");
   let stamped = hc_send_timestamps::stamp(&draft, |m| (m == 817).then_some(1234)).unwrap();
   let sent = normalize(&stamped, Rules { only_messages: true, old_domain: true });
   let link = hc_normalize_links::message_link(Some(1), 2, 3);
   assert_eq!(sent, format!("**🎧** <t:1234:t> {link}"));
   assert_eq!(hc_copy_media_link::standalone_link(&sent), None);
   assert_eq!(hc_copy_media_link::standalone_link(&link), Some(link.as_str()));
}

#[test]
fn each_markdown_picker_item_toggles_back() {
   use hc_better_formatting::{MARKDOWN, markdown};
   for item in MARKDOWN {
      assert_eq!(markdown(item, &markdown(item, "café 🎧")), "café 🎧");
   }
}
