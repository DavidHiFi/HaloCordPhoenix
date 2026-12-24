# Ignore Activities

Hides chosen games, streams, music and other activities from your status. You still see them; other people do not. Ported from Vencord's IgnoreActivities.

This plugin is JavaScript, not Rust. HaloCord's script plugins can change what the client sends to Discord's gateway (your presence), which the Rust plugin interface cannot do yet.

## Install

Copy `hc-ignore-activities.js` into HaloCord's plugin folder (`%LOCALAPPDATA%\DiscordPhoenix\sunbird\plugins`) and start Discord.

## Settings

| Setting | Default | What it does |
|---|---|---|
| List mode | Hide the listed ones | Or keep the listed ones even when their kind is hidden. |
| Activities | empty | App ids or names, separated by commas. |
| Hide all games | off | Playing activities. |
| Hide all streams | off | Streaming activities. |
| Hide all music | off | Listening activities, usually Spotify. |
| Hide all watching | off | Watching activities. |
| Hide all competing | off | Competing activities. |
| Log what is hidden | off | Writes each hidden name to the HaloCord console. |

Your custom status is never touched. A change shows the next time Discord sends your presence.

## What differs from Vencord

Vencord added an eye toggle to the Registered Games page. Phoenix has no such page for plugins, so you list the activities by name or app id instead.
