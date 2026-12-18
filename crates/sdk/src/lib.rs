//! The one dependency a Sunbird wasm plugin needs. `sunbird_sdk::plugin` and
//! the derives expand to paths through this crate, so a plugin's
//! `wit-bindgen` and allocator always match the SDK's.
//!
//! The interface passes gateway events, tweaks, API endpoints, mount slots and
//! decoration places by name, so a new one never changes it and plugins built
//! before it keep loading. [`Event`], [`Tweak`], [`Api`], [`Slot`] and
//! [`Decoration`] type the names this SDK knows, and [`SendOp`] the opcodes.

pub use sunbird_sdk_macros::{
   Choice,
   FromJson,
   Settings,
   Tag,
   ToJson,
   plugin,
};
#[doc(hidden)]
pub use talc;
#[doc(hidden)]
pub use wit_bindgen;

macro_rules! names {
   ($(#[$meta:meta])* $name:ident { $($(#[$doc:meta])* $variant:ident = $text:literal,)* }) => {
      $(#[$meta])*
      #[derive(Clone, Copy, Debug, PartialEq, Eq)]
      #[non_exhaustive]
      pub enum $name {
         $($(#[$doc])* $variant,)*
      }

      impl $name {
         /// The name the host takes.
         #[must_use]
         pub const fn name(self) -> &'static str {
            match self {
               $(Self::$variant => $text,)*
            }
         }
      }

      impl std::str::FromStr for $name {
         type Err = ();

         fn from_str(name: &str) -> Result<Self, ()> {
            match name {
               $($text => Ok(Self::$variant),)*
               _ => Err(()),
            }
         }
      }
   };
}

names! {
   /// Gateway events by dispatch name, for `gateway.subscribe`, `rewrite.intercept` and
   /// `rewrite.enqueue`. Any other name in the running build's registry works too.
   ///
   /// The name `*` to `gateway.subscribe` alone subscribes to every registry event.
   Event {
      Ready = "READY",
      ReadySupplemental = "READY_SUPPLEMENTAL",
      UserUpdate = "USER_UPDATE",
      UserSettingsProtoUpdate = "USER_SETTINGS_PROTO_UPDATE",
      MessageCreate = "MESSAGE_CREATE",
      MessageUpdate = "MESSAGE_UPDATE",
      MessageDelete = "MESSAGE_DELETE",
      MessageDeleteBulk = "MESSAGE_DELETE_BULK",
      GuildCreate = "GUILD_CREATE",
      GuildDelete = "GUILD_DELETE",
      GuildMemberUpdate = "GUILD_MEMBER_UPDATE",
      GuildEmojisUpdate = "GUILD_EMOJIS_UPDATE",
      GuildStickersUpdate = "GUILD_STICKERS_UPDATE",
      ChannelCreate = "CHANNEL_CREATE",
      ChannelUpdate = "CHANNEL_UPDATE",
      ChannelDelete = "CHANNEL_DELETE",
      RelationshipAdd = "RELATIONSHIP_ADD",
      RelationshipUpdate = "RELATIONSHIP_UPDATE",
      RelationshipRemove = "RELATIONSHIP_REMOVE",
      /// `gateway.payload.presence` reads it typed.
      PresenceUpdate = "PRESENCE_UPDATE",
      TypingStart = "TYPING_START",
      VoiceStateUpdate = "VOICE_STATE_UPDATE",
      VoiceStateUpdateBatch = "VOICE_STATE_UPDATE_BATCH",
      PassiveUpdateV2 = "PASSIVE_UPDATE_V2",
      CallCreate = "CALL_CREATE",
      CallDelete = "CALL_DELETE",
   }
}

/// Opcodes of frames the client sends, for `gateway_send::intercept`. Any other
/// opcode works too, except Identify (2) and Resume (6), which carry the
/// session's credentials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SendOp {
   Heartbeat,
   PresenceUpdate,
   VoiceStateUpdate,
   RequestGuildMembers,
}

impl SendOp {
   /// The opcode the host takes.
   #[must_use]
   pub const fn op(self) -> u32 {
      match self {
         Self::Heartbeat => 1,
         Self::PresenceUpdate => 3,
         Self::VoiceStateUpdate => 4,
         Self::RequestGuildMembers => 8,
      }
   }
}

impl TryFrom<u32> for SendOp {
   type Error = u32;

   fn try_from(op: u32) -> Result<Self, u32> {
      match op {
         1 => Ok(Self::Heartbeat),
         3 => Ok(Self::PresenceUpdate),
         4 => Ok(Self::VoiceStateUpdate),
         8 => Ok(Self::RequestGuildMembers),
         other => Err(other),
      }
   }
}

names! {
   /// Switches that stay on while any plugin holds them, for `tweaks.take` and switch settings.
   /// Desktop has most of them, phones have `NoHaptics`.
   Tweak {
      HideFriendRequestCount = "hide-friend-request-count",
      HideMessageRequestCount = "hide-message-request-count",
      /// The solo DM call disconnect after 3 minutes.
      KeepDmCalls = "keep-dm-calls",
      /// The guild AFK move and disconnect.
      NoAfkMove = "no-afk-move",
      /// Avatars opened in the media viewer can be copied and saved.
      SaveAvatars = "save-avatars",
      /// Images, image links and videos offer Discord's native GIF favorite
      /// star: inline on Windows and x86-64 Linux, in the media viewer on
      /// Android.
      FavoriteMedia = "favorite-media",
      CollapseChannels = "collapse-channels",
      /// Profile popouts draw every role in their list, not just the ones that fit.
      ExpandProfileRoles = "expand-profile-roles",
      /// Forwarding to one destination keeps the current channel open.
      StayAfterForward = "stay-after-forward",
      /// Stops F1 from opening Discord's help page.
      NoF1 = "no-f1",
      /// A clicked mention of someone Discord has not loaded fetches their
      /// profile in place of "You don't have access to this link". Desktop
      /// opens the profile popout, which fetches it. Mobile fetches it and
      /// hands it to response hooks, so the mention can redraw.
      OpenUnloadedUsers = "open-unloaded-users",
      /// Every reaction you add is a super reaction. Desktop only.
      SuperReactions = "super-reactions",
      NoHaptics = "no-haptics",
      SpotifyKeepPlayingInVoice = "spotify-keep-playing-in-voice",
      SpotifyKeepActivityWhenIdle = "spotify-keep-activity-when-idle",
      /// Go Live offers its Nitro and boost tiers (1080p, 1440p, Source, 60 FPS).
      UnlockStreamQuality = "unlock-stream-quality",
      /// Wheel scrolling in the message and DM lists goes as far per line as in Settings,
      /// following Discord's zoom. Linux only.
      WheelLineHeight = "wheel-line-height",
      /// The compositor draws the window's titlebar and frame, and Discord drops its own window
      /// buttons. Applies to windows opened after it is taken, so from the next start. Linux only.
      NativeTitlebar = "native-titlebar",
      /// New and deleted messages appear and disappear without fading.
      /// x86-64 only.
      NoAnimationMessageFade = "no-animation-message-fade",
      /// The typing indicator's dots stay still instead of bouncing. Windows x86-64 only.
      NoAnimationTypingDots = "no-animation-typing-dots",
      /// In a message box Enter starts a new line and Ctrl+Enter (Command+Enter on macOS)
      /// sends. x86-64 and macOS.
      CtrlEnterSend = "ctrl-enter-send",
      /// A GIF chosen in the picker goes into the message box as its link instead of being
      /// sent. Desktop.
      GifPaste = "gif-paste",
      /// Changes nothing; taking it succeeds only where Discord's commands run inside its
      /// runtime, so a plugin can tell a network command is safe to run.
      CommandsInRuntime = "commands-in-runtime",
      /// Streamer Mode stays on while held, and goes back to what it was after. Desktop on
      /// Linux x86-64.
      StreamerMode = "streamer-mode",
      /// Changes nothing; taking it succeeds only where `open-url` takes music app and Steam
      /// store links and opens `discord.com/channels` links in Discord.
      AppLinks = "app-links",
      /// The User Volume slider goes to 400%.
      VolumeBoost = "volume-boost",
      /// Links open without the Leaving Discord prompt for untrusted domains and the
      /// suspicious download prompt (Windows).
      AlwaysTrust = "always-trust",
      /// Links open without the Leaving Discord prompt for untrusted domains (Windows).
      TrustDomains = "trust-domains",
      /// Links open without the suspicious download prompt (Windows).
      TrustDownloads = "trust-downloads",
      /// Chat images load at the size they were uploaded at instead of the size they are
      /// drawn at (Windows).
      OriginalImages = "original-images",
      /// Chat images load at the size they were uploaded at, scaled down to the area of a
      /// 2000 by 1200 picture when larger (Windows).
      FullImages = "full-images",
      /// The GIF picker opens on its Favorites category (Windows).
      GifFavoritesFirst = "gif-favorites-first",
      /// Krisp's noise suppression never loads, from Discord's next start (Windows).
      BlockKrisp = "block-krisp",
      /// The channel permissions page opens in its advanced view until the user picks a
      /// view with its toggle (Windows).
      AdvancedPermissions = "advanced-permissions",
      /// A click on the message bar's plus button opens the file picker, and a right
      /// click opens its menu (Windows).
      UploadButton = "upload-button",
      /// The mouse wheel zooms the picture in the media viewer, and Ctrl with the wheel
      /// pans it (Windows).
      ViewerWheelZoom = "viewer-wheel-zoom",
      /// The pictures of one message stand under each other at their own shape instead of
      /// in Discord's grid (Windows).
      NoMosaic = "no-mosaic",
      /// Discord's windows stay out of screenshots, screen recordings and screen shares, which
      /// show them black (Windows 10 2004 and later).
      HideFromCapture = "hide-from-capture",
      /// The menu on a message search result also shows the rows plugins add to the message
      /// menu (Windows and x86-64 Linux).
      SearchMessageActions = "search-message-actions",
   }
}

/// The `tweaks.take` name that shows `count` quick reactions (1 to 20) in
/// Desktop's message hover bar in place of 3.
#[must_use]
pub fn quick_reactions(count: u8) -> String {
   format!("quick-reactions-{count}")
}

/// The `tweaks.take` name that plays Discord's own sounds (notifications,
/// calls, mutes, not voice or video) at `percent` (0 to 100) of their volume
/// on Desktop. The lowest any plugin holds wins.
#[must_use]
pub fn sound_volume(percent: u8) -> String {
   format!("sound-volume-{percent}")
}

/// The `tweaks.take` name that has the GIF picker ask Discord for smaller GIFs
/// on Windows: Discord's `tiny` size at `level` 1, `nano` at 2. Uses less data
/// and memory. The smallest any plugin holds wins.
#[must_use]
pub fn gif_quality(level: u8) -> String {
   format!("gif-quality-{level}")
}

/// The `tweaks.take` name that has Windows run Discord on a chosen graphics
/// processor from its next start: `level` 0 lets Windows decide, 1 saves
/// power, 2 is the fastest. The choice stays after the plugin lets go.
#[must_use]
pub fn gpu_preference(level: u8) -> String {
   format!("gpu-preference-{level}")
}

/// The `tweaks.take` name that has the wheel zoom the media viewer at `percent` (-1000 to 1000,
/// not 0) of Discord's speed on Windows. Below zero the wheel zooms the other way round. It
/// covers Ctrl with the wheel, and the wheel alone while `viewer-wheel-zoom` is held. The last
/// one taken wins.
#[must_use]
pub fn viewer_zoom_speed(percent: i16) -> String {
   format!("viewer-zoom-speed-{percent}")
}

names! {
   /// API endpoints the host matches by name, for `discord.endpoint.named`.
   Api {
      /// `/channels/{channel}/messages`
      Messages = "messages",
      /// `/channels/{channel}/messages/{message}`
      Message = "message",
      /// `/channels/{channel}/messages/search` and `/guilds/{guild}/messages/search`, read with
      /// `GET`, and the `POST` `search/tabs` under those and `/users/@me/messages`.
      Search = "search",
      /// `/channels/{channel}/pins` and `/channels/{channel}/messages/pins`
      Pins = "pins",
      /// `/channels/{channel}/attachments`
      Attachments = "attachments",
      /// `/channels/{channel}/typing`
      Typing = "typing",
      /// `/users/{user}/profile`
      Profile = "profile",
      /// `/users/{user}/badges`
      Badges = "badges",
      /// `/users/@me/relationships`
      Relationships = "relationships",
      /// `/channels/{channel}/messages/{message}/reactions/{emoji}/@me`
      Reaction = "reaction",
   }
}

names! {
   /// Places `ui.mount` puts a node, by name.
   Slot {
      ComposerActions = "composer-actions",
      /// The account row at the foot of the channel list, ahead of Mute, on Desktop.
      AccountActions = "account-actions",
      HeaderActions = "header-actions",
      ServerList = "server-list",
      /// The title bar row over the window's content, at its right end, on Desktop. Hosts from
      /// before it refuse it as `not-found-in-this-build`.
      TitleBar = "title-bar",
      GifPicker = "gif-picker",
      SettingsPage = "settings-page",
   }
}

names! {
   /// Places `ui.decorate` draws, by name.
   Decoration {
      /// A line under a message's content. The id is the message's.
      MessageContent = "message-content",
      /// A line under a message's content, its text taken as Discord markup (mentions,
      /// emojis, timestamps and markdown) in the message's server and channel. Desktop draws it
      /// like a message, and phones as plain text with names. Hosts from before it refuse it as
      /// `not-found-in-this-build`.
      MessageContentMarkup = "message-content-markup",
      /// After a message's timestamp, on phones. Desktop draws it under the content.
      MessageHeader = "message-header",
      /// A message's body text, on Desktop. The id is the message's. Pieces are not drawn: the
      /// tint mixes into the text's own color with its alpha as the share, and the author's name
      /// keeps its color.
      MessageText = "message-text",
      /// After a name in the member and DM lists. The id is the user's.
      MemberName = "member-name",
      /// After the author's name in message headers, on Desktop. The id is the user's.
      /// A tint colors the name itself where the message has no tint of its own.
      AuthorName = "author-name",
      /// Before a channel's name in the channel list, on Desktop. The id is the channel's.
      ChannelStart = "channel-start",
      /// At the channel row's end, on Desktop.
      ChannelEnd = "channel-end",
      /// A row at the bottom of a server's tooltip, on Desktop. The id is the server's.
      ServerTooltip = "server-tooltip",
      /// At the top of Discord's settings page, on Desktop. The id is the page's
      /// number, which `platform::settings_page_name` names.
      SettingsPage = "settings-page",
      /// At the end of a person's row in a voice channel, on Windows. The id is the user's.
      VoiceUser = "voice-user",
      /// Over a person's tile in a call, on Windows. The id is the user's.
      CallTile = "call-tile",
      /// Over a screen share's tile in a call, on Windows. The id is the streamer's.
      StreamTile = "stream-tile",
   }
}
