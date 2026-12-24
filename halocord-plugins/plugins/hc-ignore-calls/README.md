# Ignore Calls

Stops calls from people and group chats you pick from ringing. Ported from Vencord's IgnoreCalls.

This plugin is JavaScript, not Rust. HaloCord's script plugins can change a call before Phoenix sees it, which the Rust plugin interface cannot do yet.

## Install

Copy `hc-ignore-calls.js` into HaloCord's plugin folder (`%LOCALAPPDATA%\DiscordPhoenix\sunbird\plugins`) and start Discord.

## Use

Right click a person or a group chat and pick Temporarily Ignore Calls (until Discord restarts) or Permanently Ignore Calls. Their calls no longer pop up or ring. Pick Stop Temporarily Ignoring Calls or Stop Permanently Ignoring Calls on the same menu to undo it.

A call message in a chat (the "started a call" line) also has Ignore Calls Here and Stop Ignoring Calls Here on its menu.

The call still happens. You can join it from the chat, and the caller sees it ring as usual, because nothing is sent to Discord.

## Settings

| Setting | Default | What it does |
|---|---|---|
| Ignore calls | on | Turn off to let every call ring again without losing the list. |
| Ignore every call | off | No call rings at all. |
| Ignore group calls | off | Calls in group chats never ring. One to one calls still follow the list. |
| Permanently ignored ids | empty | Person or chat ids, one per line or separated by spaces. |
| Rows on right click menus | on | The Temporarily and Permanently Ignore Calls rows on people and chats. |
| Row on call messages | on | The rows on call messages. |
| Say when a call is ignored | off | A short note each time a call is kept from ringing. |
| Clear the menu list | button | Forgets everyone added from a menu. Typed ids stay. |

## What differs from Vencord

Vencord put an Ignore button on the incoming call popup, which ignored that one call until restart, and kept a list of people whose calls never ring. Phoenix gives plugins no button on the popup, so this plugin keeps one list, filled from right click menus, call messages or typed ids. Right click menus are desktop only; on phones use the call message row or the typed ids.

Not tried on a live call yet: the plugin clears the list of people a call rings as it arrives, which is what stops Phoenix ringing in Vencord's version too.
