# StreamProof (hc-halo-stream-proof)

StreamProof from HaloCord Yapfast, on Phoenix.

- **Shield in the title bar** (on at first): HaloCord's StreamProof shield. Pressed, it holds
  HaloCord's `streamer-mode` switch, so Discord's own Streamer Mode is on (with whatever that page
  hides: invite links, personal details, sounds, notifications). Pressed again, it lets go, and
  Streamer Mode goes back off unless another plugin still holds it (Streamer Mode on Go Live) or
  you changed Streamer Mode by hand since, in which case your change stays. The shield is lit while
  it holds Streamer Mode. It does not stay pressed over a restart of Discord or the plugin.
- **StreamProof in the account panel** (off at first): moves the toggle beside the account
  controls. The crossed-out eye shows when StreamProof is on. Turning this shortcut off restores
  your title bar visibility choice.
- **Hide your stream's preview** (off at first): Phoenix's `POST /streams/{key}/preview`
  is dropped before it leaves, so no still of the stream is uploaded. Wins over StreamEnhancer's
  custom preview. A still already uploaded stays until the stream ends.

The rest of StreamProof is Phoenix's own, in User Settings (Phoenix's settings keys are
`streaming_show_stream_previews`, `streaming_enable_streamer_mode`, `streaming_auto_streamer_mode`
and `streamer_mode_*`; the labels below are their meaning, the on-screen wording may differ):

| HaloCord's StreamProof | On Phoenix |
|---|---|
| Hide your stream's preview | Also Voice & Video, Streaming, "Show Stream Previews" off: Phoenix then makes no still at all |
| Streamer mode: invite links hidden | Streamer Mode, "Hide Invite Links" |
| Streamer mode: profiles leave out connections and personal details | Streamer Mode, "Hide Personal Information" |
| Streamer mode: no message sounds or notifications | Streamer Mode, "Disable Sounds", "Disable Notifications" |
| "Blacken the client for viewers" (did nothing on Linux in Yapfast) | Streamer Mode, "Hide Discord window from screen capture" |
| The shield button in the header bar | The title bar shield above |
| Streamer mode "while you're live" | Streamer Mode on Go Live (`hc-halo-streamer-live`), on the same HaloCord switch |
| Hide every message ("Hidden by StreamProof.") with a key, `/stream-privacy` or a shield button | Not ported: message rows are drawn by Phoenix; rewriting their text would also change what Phoenix caches. |

## HaloCord builds and what is proven

The preview switch works on stock HaloCord: it only drops one outgoing request. Loads and runs on
Sunbird 0.8.1 with Discord Phoenix 2.0.100825 on Linux with no plugin errors. Not yet tried with
the switch on during a real Go Live.

The shield needs a HaloCord with the `streamer-mode` tweak (a desktop loader patch that holds
Phoenix's Streamer Mode the way its own "Automatically enable" does). Elsewhere `tweaks.take`
answers `not-found-in-this-build` and a press says the shield needs the newer build; the button
and the preview switch still load.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-stream-proof/src/logic.rs --crate-name hc_halo_stream_proof --out-dir target/logic && target/logic/hc_halo_stream_proof`
