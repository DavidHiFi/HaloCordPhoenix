# Show Message Embeds (hc-halo-show-message-embeds)

ShowMessageEmbeds for Discord Phoenix. **Show Embed** in a message's menu asks Discord for the
link previews of the message's links that show none (Discord's `/unfurler` answer), and adds them
to the message for you alone; **Remove Embed** takes them off again. Links that already have a
preview are left out, and at most "Links per message" are asked about at once. Nothing is changed
for anyone else.

## HaloCord builds and what is proven

Works on stock Sunbird. Loads and runs on Sunbird 0.8.1 with
Discord Phoenix 2.0.100825 on Linux with no plugin errors. Not yet pressed by a person.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-show-message-embeds/src/logic.rs --crate-name hc_halo_show_message_embeds --out-dir target/logic && target/logic/hc_halo_show_message_embeds`
