# HaloCord for Discord Phoenix (Stream Deck plugin)

Stream Deck keys for Discord on HaloCord. It replaces the old HaloCord for Yapfast and Fake Voice plugins with one plugin, and keeps your own key pictures and titles.

It works with the HaloCord plugin in [`plugins/hc-deck`](../plugins/hc-deck/README.md). That plugin runs inside Discord; this one runs in Stream Deck and serves a small bridge between the two on `127.0.0.1:47830`.

## Keys

| Key | What it does |
|---|---|
| Mute, Deafen | Toggle your mic or your sound. |
| Camera | Turn your camera on or off in the call. |
| Share Screen | Share your main screen, or stop sharing. |
| Screen 1 to 4 | Share the left, main, right or top screen. A slot with no screen behind it says NONE. |
| Voice Mode | Switch between voice activity and push to talk. |
| Push to Talk, Push to Mute | Hold to talk. Push to Mute leaves your mic muted on release. |
| Leave Call | Leave the voice call. |
| Fake Voice | Switch Deck’s own fake indicators on or off. They update when Discord next sends voice or presence. |
| Fake Mute, Fake Deafen, Fake Camera | Others see you muted, deafened or on camera; you are not. |
| Cut Mic | Mute your real mic. Disarm Cut Mic before unmuting in Discord. |
| Fake Game | Others see you playing a game (name set in HaloCord). |
| Fake Stream | Shows N/A. Phoenix gives plugins no way to announce a stream without really sharing a screen. |

While Discord is closed or the HaloCord plugin is off, every key says OFFLINE. Your own pictures stay on the fake keys whenever they can act.

## Install

Close nothing by hand. From this folder:

```powershell
powershell -NoProfile -File install.ps1 -WaitForCallEnd
```

It copies the HaloCord plugin in, waits until you are out of any voice call, closes Stream Deck, moves the old Yapfast and Fake Voice plugins to `%APPDATA%\Elgato\StreamDeck\RetiredPlugins\<time>` (kept, not deleted), installs this plugin, points your keys at it with a backup of each profile page, and starts Stream Deck again in the tray. Its log is `%APPDATA%\HaloCord-Deck\install.log`.

To put everything back: `install.ps1 -Undo <time>`, with the time the install log printed.

`node repoint.js check` lists the keys it would change without touching anything.

## Settings

Select a HaloCord key in Stream Deck. Its settings apply to every HaloCord key. Choose **Save** to apply your changes or **Reset** to restore the defaults.

For a second window, check its number in **Clients** and turn on **Deck** there. Extra clients start with Deck off. Enter that number in **Client number** and save. The keys control one client at a time. If the selected client is closed, the keys stay offline. Release any held keys before switching clients. Use the current HaloCord runtime and Deck plugin together. Older releases only support Main.

Push to Mute only switches the mic off. Releasing it keeps the mic muted, even if you changed calls or reloaded HaloCord. Use Mute in the current call to switch it back on when you’re ready. If Discord can’t confirm the mic state, check it in Discord before speaking.

| Setting | Default | What it does |
|---|---|---|
| Client number | 1 | The window shown in Clients. Use 1 for Main. |
| Bridge port | 47830 | Where this plugin listens for HaloCord. Must match the HaloCord plugin. |
| Bridge header | `X-HaloCord-Deck: 1` | Header every request must carry. Must match the HaloCord plugin. |
| Key wait | 4000 ms | How long a press waits for HaloCord before the key shows an alert. |
| Offline after | 20000 ms | Time without word from HaloCord before the keys say OFFLINE. |
| Hold repeat | 1000 ms | How often a held push key repeats. 0 turns repeats off. |
| Redraw check | 1000 ms | How often the keys check whether HaloCord went away. |
| Alert on a failed press | on | Stream Deck's warning triangle when a press did not work. |
| Offline word | OFFLINE | What a key says while HaloCord is away. |
| Not available word | N/A | What a key says when Discord cannot do it. |
| Most waiting presses | 16 | Presses beyond this many are dropped. |

Settings live in Stream Deck's own store; the plugin log is `%APPDATA%\HaloCord-Deck\deck.log`.

## Safety

The bridge answers only `127.0.0.1` or `localhost`, only requests with the header, never a request that carries a web page's `Origin` or `Sec-Fetch` headers, and never a body over 1 MB. The command list HaloCord reports is saved with anything that looks like a token removed.

## Development

```powershell
node build.js          # write the manifest and default key pictures
node --test test/      # stand-in Stream Deck and HaloCord; no Discord needed
```

The tests run the real plugin under a stand-in Stream Deck host and the real `hc-deck.js` against a stand-in HaloCord. They press every key, check what Discord would be told, and save each key's picture to `test/out/`.
