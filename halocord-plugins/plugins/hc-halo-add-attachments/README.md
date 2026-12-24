# Add Attachments (hc-halo-add-attachments)

AddAttachments for Discord Phoenix. `/addfiles` adds a file you pick to one of your own messages
that is already sent, keeping the files already on it (Discord's message edit with `attachments`).
It asks first ("Ask before adding", on), naming the message and the files. Ships off.

The editor's paperclip button from HaloCord is not ported: HaloCord has no way for a plugin to add a
button there.

## HaloCord builds and what is proven

Works on stock Sunbird. Loads on Sunbird 0.8.1 with Discord Phoenix
2.0.100825 on Linux with no plugin errors. Not yet tried on a real message.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-add-attachments/src/logic.rs --crate-name hc_halo_add_attachments --out-dir target/logic && target/logic/hc_halo_add_attachments`
