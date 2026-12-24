# Pin DMs

Right-click someone you have a DM with to pin or unpin their chat. Set **Pinned DM order** to
**Custom** to move pins up and down within their category. **Most recent message** uses the latest
message Discord has cached for each chat. Switching back to Custom restores your saved order.

Run `/pinned` to see links to your pins. Use `action: browse` to open the Pins page, expand or
collapse categories, and open a chat. Each account keeps its own categories, collapse state and pins.
Existing pins appear under **Uncategorised** in their saved custom order.

| `/pinned` action | Fields and behaviour |
| --- | --- |
| `create` | Enter `category` to make a category. |
| `rename` | Enter the current `category` and the new `name`. |
| `category-up` / `category-down` | Enter `category` to move the entire group. |
| `delete` | Enter `category` to remove it and unpin its chats. |
| `pin` | In an open DM or group chat, optionally enter `category` to pin it there. |
| `move` | In an open DM or group chat, enter `category` or `Uncategorised`. |
| `unpin` / `up` / `down` | Use in the open DM or group chat. `up` and `down` use Custom order. |

The original TestCord plugin places categories at the top of Discord's DM sidebar. Phoenix's current
plugin interface leaves the native sidebar under Discord's control. Sidebar categories and colours,
collapse of the ordinary DM section, and keyboard scrolling through pinned rows depend on a native
DM list hook. The Friends sidebar and group DM right-click menu likewise require a host hook.

The package keeps the existing pin mark and `/pinned` settings. The host-side logic tests cover the
legacy pin array, category assignment, order and collapsed replies. Run from the repository root.

```sh
rustc --edition 2024 --test plugins/hc-halo-pin-dms/src/logic.rs -o pin-dms-tests
./pin-dms-tests
```
