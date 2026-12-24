# Ping Under Name

Shows the call ping directly underneath your name in the bottom left
corner. Discord's signal icon beside "Voice Connected" stays where it is
unless you turn on the switch that hides it.

## Why a script plugin

Hiding a named Discord view exists only on the JavaScript side
(`phoenix.ui.patchView`). The Rust plugin interface cannot hide Discord's
own ping view. Drawing the reading underneath the account row is done by
the client's own user panel instead: rows drawn around
`discord_desktop::ui::user_panel_view::PanelView` land at that view's root
(top-left of the sidebar), not under the name, so the client draws the
text and this plugin only handles the icon.

## How it works

- The client's user panel polls its own `voice_state` command and draws
  `Ping <n> ms` as plain text under the account row while you are in a
  call. Outside a call there is no row.
- With the switch on, hides Discord's ping chip (`PingChip`, the signal
  icon in the call panel) with a view patch.

## Settings

- **Hide the signal icon in the call panel** (off): hides the voice
  connection icon beside "Voice Connected". The ping under your name shows
  either way. It was on before 1.2.0, and the hide did not hold on
  every redraw, so the icon came and went.
