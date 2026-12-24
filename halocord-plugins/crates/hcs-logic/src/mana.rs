//! The colour tokens Discord's native client paints with, and the Mocha colour
//! each takes. Sunbird replaces only the tokens a theme names, so every
//! surface left out keeps the base theme's colour, which on the light base is
//! white or light grey.

use crate::{
   MOCHA,
   MOCHA_STATES,
   Palette,
   States,
   colour_or,
};

/// One colour from the theme's palette or its state set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
   /// The darkest surface: the window frame, the server list and the tab bar.
   Lowest,
   /// A side panel, the channel list or a field.
   Lower,
   /// The main chat area.
   Low,
   /// A raised surface: buttons, banners, badges and small chips.
   High,
   /// A menu, pop-out, tooltip, modal or card: a surface over other content.
   /// It takes the glass's own colour so a menu reads as the blur behind it.
   Popout,
   /// Normal text and icons.
   Text,
   /// Muted text, placeholders and quiet icons.
   Muted,
   /// The accent: links, brand fills and selected marks.
   Accent,
   /// Text and icons drawn on the accent.
   OnAccent,
   /// Lines between panels, and the edge of a control at rest.
   Edge,
   /// A button's fill.
   Control,
   /// The edge of a control under the pointer.
   Hover,
   /// The edge of a control while pressed.
   Pressed,
   /// A ticked box, a chosen switch or a selected mark.
   Selected,
   /// The wash behind a row under the pointer.
   RowHover,
   /// The wash behind an open row.
   RowSelected,
   /// Delete, leave and block.
   Danger,
   /// Joined, saved and other good news.
   Success,
   /// Slow down and other in-between notices.
   Warning,
   /// The accent at a fifth strength, for a mention or a reacted message.
   AccentFaint,
   /// The danger colour at a fifth strength.
   DangerFaint,
   /// The success colour at a fifth strength.
   SuccessFaint,
   /// The warning colour at a fifth strength.
   WarningFaint,
   /// Nothing at all, for tokens that must stay transparent.
   Clear,
   /// The darkest surface over the page, for scrims and backdrops.
   Scrim,
}

/// `hex` with its alpha replaced by `alpha`, so a setting can carry an
/// eight-digit colour and the scrim still stays see-through.
fn with_alpha(hex: &str, alpha: &str) -> String {
   let digits = hex.trim_start_matches('#');
   match digits.len() {
      6 => format!("#{}{alpha}", digits.to_ascii_lowercase()),
      8 => format!("#{}{alpha}", digits[..6].to_ascii_lowercase()),
      _ => hex.to_owned(),
   }
}

/// A state colour, falling back to MochaCord's when the box is cleared.
fn state(states: Option<&States>, value: fn(&States) -> &str, fallback: usize) -> Option<String> {
   states.map(|states| colour_or(value(states), MOCHA_STATES[fallback].1))
}

impl Slot {
   /// The colour for this slot, or `None` when it needs the state colours and
   /// the user has turned them off.
   #[must_use]
   pub fn colour(self, palette: &Palette, states: Option<&States>) -> Option<String> {
      Some(match self {
         Self::Lowest => colour_or(&palette.bg_tertiary, MOCHA[0].1),
         Self::Lower => colour_or(&palette.bg_secondary, MOCHA[1].1),
         Self::Low => colour_or(&palette.bg_primary, MOCHA[2].1),
         Self::High => colour_or(&palette.bg_elevated, MOCHA[3].1),
         Self::Popout => colour_or(&palette.popout, MOCHA[8].1),
         Self::Text => colour_or(&palette.text, MOCHA[5].1),
         Self::Muted => colour_or(&palette.text_muted, MOCHA[6].1),
         Self::Accent => colour_or(&palette.accent, MOCHA[4].1),
         Self::OnAccent => colour_or(&palette.bg_primary, MOCHA[2].1),
         Self::Edge => colour_or(&palette.border, MOCHA[7].1),
         Self::Control => state(states, |s| s.control.as_str(), 0)?,
         Self::Hover => state(states, |s| s.hover_edge.as_str(), 2)?,
         Self::Pressed => state(states, |s| s.pressed_edge.as_str(), 3)?,
         Self::Selected => state(states, |s| s.selected.as_str(), 4)?,
         Self::RowHover => state(states, |s| s.row_hover.as_str(), 5)?,
         Self::RowSelected => state(states, |s| s.row_selected.as_str(), 6)?,
         Self::Danger => state(states, |s| s.danger.as_str(), 7)?,
         Self::Success => state(states, |s| s.success.as_str(), 8)?,
         Self::Warning => state(states, |s| s.warning.as_str(), 9)?,
         Self::AccentFaint => with_alpha(&colour_or(&palette.accent, MOCHA[4].1), "33"),
         Self::DangerFaint => with_alpha(&state(states, |s| s.danger.as_str(), 7)?, "33"),
         Self::SuccessFaint => with_alpha(&state(states, |s| s.success.as_str(), 8)?, "33"),
         Self::WarningFaint => with_alpha(&state(states, |s| s.warning.as_str(), 9)?, "33"),
         Self::Clear => "#00000000".to_owned(),
         Self::Scrim => with_alpha(&colour_or(&palette.bg_tertiary, MOCHA[0].1), "cc"),
      })
   }
}

/// Every token the theme colours, and the slot it takes: all 749 in Discord's
/// semantic colour table except the 90 the short names in `state_tokens`
/// already set. A token left out keeps Discord's own colour, which is right for
/// none of them on a light base theme.
const COLOURS: &[(&str, Slot)] = &[
   // Window and panel surfaces
   ("app-frame-background", Slot::Lowest),
   ("app-frame-border", Slot::Edge),
   ("background-base-low", Slot::Low),
   ("background-base-lower", Slot::Lower),
   ("background-base-lowest", Slot::Lowest),
   ("background-secondary-alt", Slot::Lower),
   ("background-surface-high", Slot::Popout),
   ("background-surface-higher", Slot::Popout),
   ("background-surface-highest", Slot::Popout),
   ("bg-surface-raised", Slot::Popout),
   ("background-accent", Slot::High),
   ("background-brand", Slot::Accent),
   ("background-app-launcher-card-default", Slot::High),
   ("background-app-launcher-row-default", Slot::High),
   ("background-mod-normal", Slot::High),
   ("background-mod-strong", Slot::Edge),
   ("background-mod-subtle", Slot::RowHover),
   ("background-mod-muted", Slot::RowHover),
   ("blur-fallback", Slot::Lower),
   ("blur-fallback-pressed", Slot::Lowest),
   ("theme-locked-blur-fallback", Slot::Lower),
   ("legacy-blur-fallback-default", Slot::Lower),
   ("legacy-blur-fallback-ultra-thin", Slot::Lower),
   ("legacy-android-blur-overlay-default", Slot::Scrim),
   ("legacy-android-blur-overlay-ultra-thin", Slot::Scrim),
   ("card-background-default", Slot::Popout),
   ("card-border-default", Slot::Edge),
   ("card-muted-bg", Slot::Lower),
   ("card-muted-pressed-bg", Slot::RowSelected),
   ("card-primary-pressed-bg", Slot::Lower),
   ("card-secondary-pressed-bg", Slot::Lower),
   ("card-secondary-background-active", Slot::RowSelected),
   ("card-secondary-background-default", Slot::Popout),
   ("card-secondary-bg", Slot::Popout),
   ("channel-background-default", Slot::Lower),
   ("panel-bg", Slot::Lower),
   ("standalone-channel-content-background", Slot::Lower),
   ("standalone-channel-header-border", Slot::Edge),
   ("tab-bar-background", Slot::Lowest),
   ("voice-channel-user-limit-background", Slot::Lowest),
   ("voice-channel-user-limit-accent-background", Slot::Edge),
   ("voice-channel-user-limit-icon", Slot::Muted),
   ("voice-channel-user-limit-text", Slot::Muted),
   ("home-background", Slot::Lower),
   ("navigator-header-tint", Slot::Lowest),
   ("guild-folder-background", Slot::Edge),

   // Scrims and backdrops
   ("background-scrim", Slot::Scrim),
   ("background-scrim-lightbox", Slot::Scrim),
   ("overlay-backdrop-lightbox", Slot::Scrim),
   ("context-menu-backdrop-background", Slot::Scrim),
   ("mobile-background-scrim-opaque", Slot::Lowest),
   ("mobile-floatingbar-background-scrim", Slot::Scrim),
   ("android-navigation-bar-background", Slot::Lowest),
   ("android-navigation-scrim-background", Slot::Lowest),
   ("mobile-keyboard-gap-background", Slot::Lowest),

   // Chat, composer and inputs
   ("chat-background", Slot::Lower),
   ("chat-background-default", Slot::Low),
   ("chat-banner-bg", Slot::High),
   ("chat-border", Slot::Edge),
   ("chat-input-action-button-background", Slot::Control),
   ("chat-input-action-button-icon-default-tint", Slot::Muted),
   ("chat-input-action-icon-active-tint", Slot::Text),
   ("chat-input-background", Slot::Lower),
   ("chat-input-icon-default-tint", Slot::Muted),
   ("chat-input-send-button-active-background", Slot::Accent),
   ("chat-input-send-button-icon-active-tint", Slot::OnAccent),
   ("chat-swipe-to-reply-background", Slot::Lower),
   ("chat-swipe-to-reply-gradient-background", Slot::AccentFaint),
   ("chat-text-muted", Slot::Muted),
   ("channel-text-area-placeholder", Slot::Muted),
   ("channel-icon", Slot::Muted),
   ("channels-default", Slot::Muted),
   ("channeltextarea-background", Slot::Lower),
   ("input-background-default", Slot::Lower),
   ("input-background-error-default", Slot::DangerFaint),
   ("input-border-error-default", Slot::Danger),
   ("input-border-readonly", Slot::Edge),
   ("input-icon-default", Slot::Muted),
   ("input-placeholder-text-default", Slot::Muted),
   ("input-text-default", Slot::Text),
   ("input-text-error-default", Slot::Text),
   ("share-chat-input-background", Slot::Lower),
   ("redesign-input-control-active-bg", Slot::Low),
   ("redesign-input-control-selected", Slot::Accent),
   ("redesign-chat-input-background", Slot::Lower),
   ("redesign-button-tertiary-background", Slot::Control),
   ("redesign-button-tertiary-text", Slot::Text),
   ("redesign-button-tertiary-pressed-text", Slot::Text),
   ("redesign-button-tertiary-pressed-background", Slot::RowSelected),
   ("redesign-image-button-pressed-background", Slot::RowSelected),
   ("redesign-channel-name-text", Slot::Text),
   ("redesign-channel-name-muted-text", Slot::Muted),
   ("messages-item-channel-text-default", Slot::Muted),
   ("textbox-markdown-syntax", Slot::Muted),

   // Cards, embeds, modals and profiles
   ("embed-background", Slot::High),
   ("embed-background-alternate", Slot::High),
   ("app-message-embed-secondary-text", Slot::Muted),
   ("modal-background", Slot::Popout),
   ("modal-footer-background", Slot::Popout),
   ("tablerow-background-default", Slot::Lower),
   ("tablerow-background-pressed", Slot::RowSelected),
   ("tablerow-icon-color-default", Slot::Muted),
   ("tab-label-text-focused", Slot::Text),
   ("tab-label-text-default", Slot::Muted),
   ("tabs-indicator-default", Slot::Accent),
   ("tabs-indicator-overlay", Slot::Text),
   ("custom-status-bubble-bg", Slot::Popout),
   ("guild-notifications-bottom-sheet-pill-background", Slot::High),
   ("guild-profile-banner-background-default", Slot::High),
   ("user-profile-activity-toolbar-background", Slot::High),
   ("user-profile-background-hover", Slot::RowHover),
   ("user-profile-border", Slot::Edge),
   ("user-profile-container-background", Slot::Lower),
   ("user-profile-gradient-background", Slot::Lower),
   ("user-profile-note-background-focus", Slot::Lower),
   ("user-profile-overlay-background", Slot::Popout),
   ("user-profile-overlay-background-hover", Slot::RowHover),
   ("user-profile-toolbar-background", Slot::High),
   ("user-profile-toolbar-border", Slot::Edge),
   ("user-profile-about-me-heading-text", Slot::Text),
   ("profile-gradient-note-background", Slot::High),
   ("profile-gradient-overlay", Slot::High),
   ("profile-gradient-overlay-synced-with-user-theme", Slot::High),
   ("profile-gradient-role-pill-background", Slot::High),
   ("profile-gradient-role-pill-border", Slot::Edge),
   ("profile-gradient-section-box", Slot::High),
   ("background-code", Slot::Lower),
   ("experimental-avatar-embed-bg", Slot::High),
   ("stage-card-pill-bg", Slot::High),

   // Text and icons
   ("text-default", Slot::Text),
   ("text-strong", Slot::Text),
   ("text-muted", Slot::Muted),
   ("text-subtle", Slot::Muted),
   ("text-invert", Slot::Low),
   ("text-link", Slot::Accent),
   ("text-brand", Slot::Accent),
   ("text-overlay-dark", Slot::Lowest),
   ("text-overlay-light", Slot::Text),
   ("text-feedback-critical", Slot::Danger),
   ("text-feedback-info", Slot::Accent),
   ("text-feedback-positive", Slot::Success),
   ("text-feedback-warning", Slot::Warning),
   ("text-status-dnd", Slot::Danger),
   ("text-status-idle", Slot::Warning),
   ("text-status-offline", Slot::Muted),
   ("text-status-online", Slot::Success),
   ("text-voice-connected", Slot::Success),
   ("text-voice-disconnected", Slot::Muted),
   ("text-voice-speaking", Slot::Success),
   ("icon-brand", Slot::Accent),
   ("icon-default", Slot::Text),
   ("icon-strong", Slot::Text),
   ("icon-muted", Slot::Muted),
   ("icon-subtle", Slot::Muted),
   ("icon-link", Slot::Accent),
   ("icon-invert", Slot::Low),
   ("icon-overlay-dark", Slot::Lowest),
   ("icon-overlay-light", Slot::Text),
   ("icon-transparent", Slot::Clear),
   ("icon-feedback-critical", Slot::Danger),
   ("icon-feedback-info", Slot::Accent),
   ("icon-feedback-notification", Slot::OnAccent),
   ("icon-feedback-positive", Slot::Success),
   ("icon-feedback-warning", Slot::Warning),
   ("icon-status-dnd", Slot::Danger),
   ("icon-status-idle", Slot::Warning),
   ("icon-status-offline", Slot::Muted),
   ("icon-status-online", Slot::Success),
   ("icon-voice-connected", Slot::Success),
   ("icon-voice-disconnected", Slot::Muted),
   ("icon-voice-muted", Slot::Text),
   ("icon-voice-speaking", Slot::Success),
   ("interactive-text-default", Slot::Text),
   ("interactive-text-active", Slot::Text),
   ("interactive-text-hover", Slot::Text),
   ("interactive-icon-default", Slot::Muted),
   ("interactive-icon-active", Slot::Text),
   ("interactive-icon-hover", Slot::Text),
   ("interactive-muted", Slot::Muted),
   ("interactive-accent-background-default", Slot::AccentFaint),
   ("interactive-accent-background-hover", Slot::AccentFaint),
   ("interactive-accent-background-active", Slot::Accent),
   ("interactive-accent-background-selected", Slot::Accent),
   ("redesign-activity-card-badge-icon", Slot::Text),
   ("redesign-button-premium-primary-pink-for-gradient", Slot::Pressed),
   ("redesign-button-premium-primary-purple-for-gradient", Slot::Selected),
   ("redesign-button-premium-primary-purple-for-gradient-2", Slot::Accent),
   ("redesign-button-premium-primary-pressed-background", Slot::Pressed),
   ("mention-foreground", Slot::Accent),
   ("spine-default", Slot::Muted),
   ("thread-channel-spine", Slot::Muted),

   // Code block text
   ("text-code", Slot::Text),
   ("text-code-addition", Slot::Success),
   ("text-code-attribute", Slot::Warning),
   ("text-code-builtin", Slot::Accent),
   ("text-code-bullet", Slot::Muted),
   ("text-code-comment", Slot::Muted),
   ("text-code-decorator", Slot::Pressed),
   ("text-code-deletion", Slot::Danger),
   ("text-code-error", Slot::Danger),
   ("text-code-escape", Slot::Warning),
   ("text-code-keyword", Slot::Pressed),
   ("text-code-link", Slot::Accent),
   ("text-code-namespace", Slot::Warning),
   ("text-code-number", Slot::Warning),
   ("text-code-operator", Slot::Text),
   ("text-code-property", Slot::Accent),
   ("text-code-regexp", Slot::Success),
   ("text-code-section", Slot::Pressed),
   ("text-code-string", Slot::Success),
   ("text-code-tag", Slot::Danger),
   ("text-code-title", Slot::Accent),
   ("text-code-type", Slot::Warning),
   ("text-code-variable", Slot::Text),

   // Buttons, badges, toggles and chips
   ("button-danger-background-disabled", Slot::DangerFaint),
   ("button-outline-brand-background-hover", Slot::RowHover),
   ("button-outline-brand-border-active", Slot::Pressed),
   ("button-outline-primary-text", Slot::Text),
   ("badge-common-background", Slot::High),
   ("badge-common-border", Slot::Edge),
   ("badge-common-text", Slot::Text),
   ("badge-critical-background", Slot::Danger),
   ("badge-critical-border", Slot::Danger),
   ("badge-critical-text", Slot::OnAccent),
   ("badge-epic-background", Slot::Pressed),
   ("badge-epic-border-gradient-start", Slot::Pressed),
   ("badge-epic-border-gradient-end", Slot::Selected),
   ("badge-epic-text", Slot::OnAccent),
   ("badge-expressive-background", Slot::Accent),
   ("badge-expressive-border", Slot::Accent),
   ("badge-expressive-text", Slot::OnAccent),
   ("badge-inverted-background", Slot::Text),
   ("badge-inverted-border", Slot::Text),
   ("badge-inverted-text", Slot::Low),
   ("badge-mythic-background", Slot::Danger),
   ("badge-mythic-border-gradient-start", Slot::Danger),
   ("badge-mythic-border-gradient-end", Slot::Pressed),
   ("badge-mythic-text", Slot::OnAccent),
   ("badge-notification-background", Slot::Accent),
   ("badge-notification-border", Slot::Accent),
   ("badge-notification-text", Slot::OnAccent),
   ("badge-premium-background-gradient-start", Slot::Pressed),
   ("badge-premium-background-gradient-mid", Slot::Selected),
   ("badge-premium-background-gradient-end", Slot::Accent),
   ("badge-premium-text", Slot::OnAccent),
   ("badge-primary-background", Slot::High),
   ("badge-primary-border", Slot::Edge),
   ("badge-primary-text", Slot::Text),
   ("badge-rare-background", Slot::Accent),
   ("badge-rare-border-gradient-start", Slot::Accent),
   ("badge-rare-border-gradient-end", Slot::Selected),
   ("badge-rare-text", Slot::OnAccent),
   ("badge-secondary-background", Slot::Edge),
   ("badge-secondary-border", Slot::Edge),
   ("badge-secondary-text", Slot::Text),
   ("badge-success-background", Slot::Success),
   ("badge-success-border", Slot::Success),
   ("badge-success-text", Slot::OnAccent),
   ("badge-warning-background", Slot::Warning),
   ("badge-warning-border", Slot::Warning),
   ("badge-warning-text", Slot::OnAccent),
   ("control-brand-foreground", Slot::Accent),
   ("control-brand-foreground-new", Slot::Accent),
   ("control-connected-background-default", Slot::Accent),
   ("control-connected-background-hover", Slot::Selected),
   ("control-connected-background-active", Slot::Pressed),
   ("control-connected-border-default", Slot::Edge),
   ("control-connected-border-hover", Slot::Edge),
   ("control-connected-border-active", Slot::Edge),
   ("control-connected-icon-default", Slot::OnAccent),
   ("control-connected-icon-hover", Slot::OnAccent),
   ("control-connected-icon-active", Slot::OnAccent),
   ("control-connected-text-default", Slot::OnAccent),
   ("control-connected-text-hover", Slot::OnAccent),
   ("control-connected-text-active", Slot::OnAccent),
   ("control-expressive-background-default", Slot::Accent),
   ("control-expressive-background-hover", Slot::Selected),
   ("control-expressive-background-active", Slot::Pressed),
   ("control-expressive-border-default", Slot::Edge),
   ("control-expressive-border-hover", Slot::Edge),
   ("control-expressive-border-active", Slot::Edge),
   ("control-expressive-icon-default", Slot::OnAccent),
   ("control-expressive-icon-hover", Slot::OnAccent),
   ("control-expressive-icon-active", Slot::OnAccent),
   ("control-expressive-text-default", Slot::OnAccent),
   ("control-expressive-text-hover", Slot::OnAccent),
   ("control-expressive-text-active", Slot::OnAccent),
   ("control-overlay-primary-background-default", Slot::High),
   ("control-overlay-primary-background-hover", Slot::High),
   ("control-overlay-primary-background-active", Slot::High),
   ("control-overlay-primary-border-default", Slot::Edge),
   ("control-overlay-primary-border-hover", Slot::Edge),
   ("control-overlay-primary-border-active", Slot::Edge),
   ("control-overlay-primary-icon-default", Slot::Text),
   ("control-overlay-primary-icon-hover", Slot::Text),
   ("control-overlay-primary-icon-active", Slot::Text),
   ("control-overlay-primary-text-default", Slot::Text),
   ("control-overlay-primary-text-hover", Slot::Text),
   ("control-overlay-primary-text-active", Slot::Text),
   ("control-overlay-secondary-background-default", Slot::Scrim),
   ("control-overlay-secondary-background-hover", Slot::Scrim),
   ("control-overlay-secondary-background-active", Slot::Scrim),
   ("control-overlay-secondary-border-default", Slot::Edge),
   ("control-overlay-secondary-border-hover", Slot::Edge),
   ("control-overlay-secondary-border-active", Slot::Edge),
   ("control-overlay-secondary-icon-default", Slot::Text),
   ("control-overlay-secondary-icon-hover", Slot::Text),
   ("control-overlay-secondary-icon-active", Slot::Text),
   ("control-overlay-secondary-text-default", Slot::Text),
   ("control-overlay-secondary-text-hover", Slot::Text),
   ("control-overlay-secondary-text-active", Slot::Text),
   ("control-icon-only-background-active", Slot::RowSelected),
   ("control-icon-only-background-hover", Slot::RowHover),
   ("control-icon-only-border-active", Slot::Edge),
   ("control-icon-only-border-hover", Slot::Edge),
   ("control-icon-only-icon-default", Slot::Muted),
   ("control-icon-only-icon-active", Slot::Text),
   ("control-icon-only-icon-hover", Slot::Text),
   ("checkbox-icon-active", Slot::OnAccent),
   ("radio-thumb-background-active", Slot::OnAccent),
   ("radio-foreground-default", Slot::OnAccent),
   ("radio-foreground-hover", Slot::OnAccent),
   ("radio-foreground-active", Slot::OnAccent),
   ("switch-thumb-background-default", Slot::Text),
   ("switch-thumb-background-selected-default", Slot::Text),
   ("switch-thumb-icon-default", Slot::Low),
   ("switch-thumb-icon-active", Slot::Low),
   ("togglebutton-background-selected", Slot::RowSelected),
   ("togglebutton-background-selected-hover", Slot::RowHover),
   ("togglebutton-background-selected-active", Slot::RowSelected),
   ("togglebutton-border-active", Slot::Edge),
   ("togglebutton-border-selected", Slot::Edge),
   ("togglebutton-critical-background-selected", Slot::DangerFaint),
   ("togglebutton-critical-background-selected-hover", Slot::DangerFaint),
   ("togglebutton-critical-border-active", Slot::Danger),
   ("togglebutton-critical-icon-default", Slot::Text),
   ("togglebutton-critical-icon-hover", Slot::Text),
   ("togglebutton-critical-icon-active", Slot::Text),
   ("togglebutton-critical-icon-selected", Slot::Text),
   ("togglebutton-critical-icon-selected-hover", Slot::Text),
   ("togglebutton-icon-default", Slot::Text),
   ("togglebutton-icon-hover", Slot::Text),
   ("togglebutton-icon-active", Slot::Text),
   ("togglebutton-icon-selected", Slot::Text),
   ("togglebutton-icon-selected-hover", Slot::Text),
   ("togglebutton-icon-only-icon-default", Slot::Text),
   ("togglebutton-icon-only-icon-hover", Slot::Text),
   ("togglebutton-icon-only-icon-active", Slot::Text),
   ("togglebutton-icon-only-icon-selected", Slot::Text),
   ("togglebutton-icon-only-icon-selected-hover", Slot::Text),
   ("chip-blurple-dark-background", Slot::Accent),
   ("chip-blurple-dark-text", Slot::OnAccent),
   ("chip-blurple-light-background", Slot::AccentFaint),
   ("chip-blurple-light-text", Slot::Accent),
   ("chip-gray-dark-background", Slot::High),
   ("chip-gray-dark-text", Slot::Text),
   ("chip-gray-light-background", Slot::Edge),
   ("chip-gray-light-text", Slot::Text),
   ("chip-gray-medium-background", Slot::Edge),
   ("chip-gray-medium-text", Slot::Text),
   ("chip-green-dark-background", Slot::Success),
   ("chip-green-dark-text", Slot::OnAccent),
   ("chip-green-light-background", Slot::SuccessFaint),
   ("chip-green-light-text", Slot::Success),
   ("chip-orange-light-background", Slot::WarningFaint),
   ("chip-orange-light-text", Slot::Warning),
   ("chip-red-dark-background", Slot::Danger),
   ("chip-red-dark-text", Slot::OnAccent),
   ("chip-red-light-background", Slot::DangerFaint),
   ("chip-red-light-text", Slot::Danger),
   ("chip-yellow-light-background", Slot::WarningFaint),
   ("chip-yellow-light-text", Slot::Warning),

   // Rows, reactions, sliders and marks
   ("reaction-background-active", Slot::RowSelected),
   ("reaction-background-default", Slot::RowHover),
   ("reaction-background-hover", Slot::RowSelected),
   ("reaction-background-reacted-default", Slot::AccentFaint),
   ("reaction-background-reacted-hover", Slot::AccentFaint),
   ("reaction-border-active", Slot::Edge),
   ("reaction-border-default", Slot::Edge),
   ("reaction-border-hover", Slot::Edge),
   ("reaction-border-reacted-default", Slot::Accent),
   ("reaction-text-active", Slot::Text),
   ("reaction-text-default", Slot::Muted),
   ("reaction-text-hover", Slot::Text),
   ("reaction-text-reacted-default", Slot::Accent),
   ("keyword-highlight-background", Slot::RowHover),
   ("message-background-hover", Slot::RowHover),
   ("message-highlight-background-default", Slot::RowHover),
   ("message-highlight-background-hover", Slot::RowSelected),
   ("message-mentioned-background-default", Slot::AccentFaint),
   ("message-mentioned-background-hover", Slot::AccentFaint),
   ("message-automod-background-default", Slot::DangerFaint),
   ("message-automod-background-hover", Slot::DangerFaint),
   ("spoiler-hidden-background", Slot::High),
   ("spoiler-hidden-background-hover", Slot::Edge),
   ("spoiler-revealed-background", Slot::Lower),
   ("slider-track-background", Slot::Edge),
   ("slider-indicator-background", Slot::Accent),
   ("progressbar-track-background", Slot::Edge),
   ("progressbar-indicator-background", Slot::Accent),
   ("gradient-progress-pill-background", Slot::Edge),
   ("polls-normal-image-background", Slot::Lower),
   ("polls-victor-fill", Slot::SuccessFaint),
   ("polls-voted-fill", Slot::AccentFaint),
   ("datepicker-range-background-default", Slot::RowHover),
   ("datepicker-range-background-hover", Slot::RowSelected),

   // Borders, feedback and notices
   ("border-muted", Slot::Edge),
   ("border-normal", Slot::Edge),
   ("border-strong", Slot::Edge),
   ("border-subtle", Slot::Edge),
   ("border-focus", Slot::Accent),
   ("border-feedback-critical", Slot::Danger),
   ("border-feedback-info", Slot::Accent),
   ("border-feedback-positive", Slot::Success),
   ("border-feedback-warning", Slot::Warning),
   ("border-voice-muted", Slot::Danger),
   ("inlinenotice-border-critical", Slot::Danger),
   ("inlinenotice-border-info", Slot::Accent),
   ("inlinenotice-border-positive", Slot::Success),
   ("inlinenotice-border-warning", Slot::Warning),
   ("background-feedback-critical", Slot::DangerFaint),
   ("background-feedback-info", Slot::AccentFaint),
   ("background-feedback-positive", Slot::SuccessFaint),
   ("background-feedback-warning", Slot::WarningFaint),
   ("background-feedback-notification", Slot::Accent),
   ("background-feedback-mod-critical", Slot::DangerFaint),
   ("background-feedback-mod-info", Slot::AccentFaint),
   ("background-feedback-mod-positive", Slot::SuccessFaint),
   ("background-feedback-mod-warning", Slot::WarningFaint),
   ("background-code-addition", Slot::SuccessFaint),
   ("background-code-deletion", Slot::DangerFaint),
   ("notice-background-critical", Slot::Danger),
   ("notice-background-info", Slot::Accent),
   ("notice-background-positive", Slot::Success),
   ("notice-background-warning", Slot::Warning),
   ("notice-text-critical", Slot::OnAccent),
   ("notice-text-info", Slot::OnAccent),
   ("notice-text-positive", Slot::OnAccent),
   ("notice-text-warning", Slot::OnAccent),
   ("toast-critical-background", Slot::Danger),
   ("toast-critical-border", Slot::Danger),
   ("toast-success-background", Slot::Success),
   ("toast-success-border", Slot::Success),

   // Status marks, voice and reviews
   ("status-danger", Slot::Danger),
   ("status-online", Slot::Success),
   ("status-positive", Slot::Success),
   ("status-positive-background", Slot::Success),
   ("status-positive-text", Slot::OnAccent),
   ("status-speaking", Slot::Success),
   ("status-warning", Slot::Warning),
   ("status-warning-background", Slot::Warning),
   ("status-warning-text", Slot::OnAccent),
   ("steam-review-text-positive", Slot::Success),
   ("steam-review-text-negative", Slot::Danger),
   ("steam-review-text-mixed", Slot::Warning),
   ("background-voice-muted", Slot::DangerFaint),
   ("voice-video-video-tile-background", Slot::Lowest),
   ("voice-video-video-tile-blur-fallback", Slot::Lower),

   // Mentions, brand and content
   ("mention-background", Slot::AccentFaint),
   ("activity-timebar-progress-background", Slot::Accent),
   ("content-inventory-media-seekbar-container", Slot::Lower),
   ("content-inventory-overlay-text-primary", Slot::Text),
   ("content-inventory-overlay-text-secondary", Slot::Muted),
   ("creator-revenue-icon-gradient-start", Slot::Accent),
   ("creator-revenue-icon-gradient-end", Slot::Pressed),
   ("creator-revenue-info-box-background", Slot::High),
   ("creator-revenue-info-box-border", Slot::Edge),
   ("creator-revenue-locked-channel-icon", Slot::Muted),
   ("creator-revenue-progress-bar", Slot::Accent),
   ("logo-primary", Slot::Accent),
   ("premium-nitro-pink-text", Slot::Pressed),
   ("white", Slot::Low),
   ("black", Slot::Lowest),

   // Mobile and platform surfaces
   ("mobile-actionsheet-background", Slot::High),
   ("mobile-actionsheet-gradient-background-default", Slot::High),
   ("mobile-alert-background-default", Slot::High),
   ("mobile-android-button-background-ripple", Slot::RowHover),
   ("mobile-channel-item-background-selected", Slot::RowSelected),
   ("mobile-chat-new-message-border", Slot::Accent),
   ("mobile-chat-new-message-text", Slot::Accent),
   ("mobile-chatinput-background-active", Slot::Lower),
   ("mobile-chatinput-background-default", Slot::Lower),
   ("mobile-chatinput-border-active", Slot::Hover),
   ("mobile-chatinput-border-default", Slot::Edge),
   ("mobile-coachmark-background-default", Slot::High),
   ("mobile-coachmark-border-default", Slot::Edge),
   ("mobile-command-bar-background", Slot::High),
   ("mobile-command-bar-divider", Slot::Edge),
   ("mobile-command-categories-background", Slot::Lower),
   ("mobile-embed-background-default", Slot::High),
   ("mobile-emoji-button-background", Slot::Control),
   ("mobile-expression-picker-background-default", Slot::High),
   ("mobile-floating-accessory-background", Slot::Popout),
   ("mobile-floating-accessory-border", Slot::Edge),
   ("mobile-floatingbar-background", Slot::Popout),
   ("mobile-floatingbar-background-higher", Slot::Popout),
   ("mobile-floatingbar-background-nameplate", Slot::Popout),
   ("mobile-guildbar-icon-background-default", Slot::Control),
   ("mobile-guildbar-icon-default", Slot::Muted),
   ("mobile-header-border", Slot::Edge),
   ("mobile-header-icon-default", Slot::Text),
   ("mobile-keyboard-panel-background", Slot::Lower),
   ("mobile-legacy-button-secondary-background-default", Slot::Control),
   ("mobile-legacy-button-secondary-border-default", Slot::Edge),
   ("mobile-legacy-button-secondary-text-default", Slot::Text),
   ("mobile-searchbar-gradient-background", Slot::High),
   ("mobile-segmented-control-background", Slot::Lower),
   ("mobile-segmented-control-indicator-background", Slot::High),
   ("mobile-text-heading-primary", Slot::Text),
   ("mobile-thread-embed-background", Slot::High),
   ("mobile-toast-background-default", Slot::High),
   ("mobile-typing-indicator-background-default", Slot::High),
   ("mobile-unreadbar-text-default", Slot::Text),
   ("mobile-voice-message-recording-lock-background-active", Slot::Danger),
   ("mobile-voice-message-recording-lock-background-default", Slot::High),
   ("mobile-voice-message-recording-lock-icon-active", Slot::OnAccent),
   ("mobile-voice-message-recording-lock-icon-default", Slot::Text),
   ("mobile-voice-message-recording-spinner-color", Slot::Accent),
   ("mobile-voice-message-recording-waveform-bar-background", Slot::Danger),
   ("mobile-voice-panel-background", Slot::High),
   ("mobile-voice-panel-badge-background", Slot::Accent),

   // Gradients and decorative art
   ("background-tile-gradient-pink-start", Slot::Accent),
   ("background-tile-gradient-pink-end", Slot::Pressed),
   ("collectibles-tab-gradient-center", Slot::Selected),
   ("collectibles-tab-gradient-inner", Slot::Accent),
   ("collectibles-tab-gradient-outer", Slot::High),
   ("collectibles-tab-gradient-orange-center", Slot::Warning),
   ("collectibles-tab-gradient-orange-inner", Slot::Warning),
   ("collectibles-tab-gradient-orange-outer", Slot::High),
   ("expressive-gradient-blue-start", Slot::Accent),
   ("expressive-gradient-blue-end", Slot::Selected),
   ("expressive-gradient-green-start", Slot::Success),
   ("expressive-gradient-green-end", Slot::Success),
   ("expressive-gradient-nitro-green-start", Slot::Success),
   ("expressive-gradient-nitro-green-end", Slot::Selected),
   ("expressive-gradient-nitro-pink-start", Slot::Pressed),
   ("expressive-gradient-nitro-pink-end", Slot::Danger),
   ("expressive-gradient-pink-start", Slot::Pressed),
   ("expressive-gradient-pink-end", Slot::Danger),
   ("expressive-gradient-purple-start", Slot::Pressed),
   ("expressive-gradient-purple-end", Slot::Selected),
   ("expressive-gradient-tenure-badge-bronze-start", Slot::Warning),
   ("expressive-gradient-tenure-badge-bronze-end", Slot::Pressed),
   ("expressive-gradient-tenure-badge-diamond-start", Slot::Selected),
   ("expressive-gradient-tenure-badge-diamond-end", Slot::Accent),
   ("expressive-gradient-tenure-badge-emerald-start", Slot::Success),
   ("expressive-gradient-tenure-badge-emerald-end", Slot::Selected),
   ("expressive-gradient-tenure-badge-gold-start", Slot::Warning),
   ("expressive-gradient-tenure-badge-gold-end", Slot::Pressed),
   ("expressive-gradient-tenure-badge-opal-start", Slot::Selected),
   ("expressive-gradient-tenure-badge-opal-end", Slot::Pressed),
   ("expressive-gradient-tenure-badge-platinum-start", Slot::Text),
   ("expressive-gradient-tenure-badge-platinum-end", Slot::Selected),
   ("expressive-gradient-tenure-badge-ruby-start", Slot::Danger),
   ("expressive-gradient-tenure-badge-ruby-end", Slot::Pressed),
   ("expressive-gradient-tenure-badge-silver-start", Slot::Muted),
   ("expressive-gradient-tenure-badge-silver-end", Slot::Text),
   ("global-banner-nitro-start", Slot::Pressed),
   ("global-banner-nitro-middle", Slot::Accent),
   ("global-banner-nitro-end", Slot::Selected),
   ("global-banner-nitro-icon", Slot::OnAccent),
   ("global-banner-nitro-text", Slot::OnAccent),
   ("hexagon-campaign-promo-gradient-1", Slot::Accent),
   ("hexagon-campaign-promo-gradient-2", Slot::Pressed),
   ("hexagon-campaign-promo-gradient-3", Slot::Selected),
   ("hexagon-campaign-promo-gradient-4", Slot::High),
   ("hexagon-campaign-promo-gradient-shade", Slot::Lowest),
   ("nitro-tab-gradient-center", Slot::Selected),
   ("nitro-tab-gradient-inner-ring", Slot::Accent),
   ("nitro-tab-gradient-outer-ring", Slot::High),
   ("standard-tab-gradient-center", Slot::Selected),
   ("standard-tab-gradient-inner-ring", Slot::Accent),
   ("standard-tab-gradient-outer-ring", Slot::High),
   ("quest-home-tab-gradient-blurple-center", Slot::Accent),
   ("quest-home-tab-gradient-blurple-inner", Slot::Accent),
   ("quest-home-tab-gradient-blurple-outer", Slot::High),
   ("quest-home-tab-gradient-bright-blue-center", Slot::Accent),
   ("quest-home-tab-gradient-bright-blue-inner", Slot::Accent),
   ("quest-home-tab-gradient-bright-blue-outer", Slot::High),
   ("quest-home-tab-gradient-burnt-orange-center", Slot::Warning),
   ("quest-home-tab-gradient-burnt-orange-inner", Slot::Warning),
   ("quest-home-tab-gradient-burnt-orange-outer", Slot::High),
   ("quest-home-tab-gradient-copper-center", Slot::Warning),
   ("quest-home-tab-gradient-copper-inner", Slot::Warning),
   ("quest-home-tab-gradient-copper-outer", Slot::High),
   ("quest-home-tab-gradient-crimson-center", Slot::Danger),
   ("quest-home-tab-gradient-crimson-inner", Slot::Danger),
   ("quest-home-tab-gradient-crimson-outer", Slot::High),
   ("quest-home-tab-gradient-forest-green-center", Slot::Success),
   ("quest-home-tab-gradient-forest-green-inner", Slot::Success),
   ("quest-home-tab-gradient-forest-green-outer", Slot::High),
   ("quest-home-tab-gradient-golden-center", Slot::Warning),
   ("quest-home-tab-gradient-golden-inner", Slot::Warning),
   ("quest-home-tab-gradient-golden-outer", Slot::High),
   ("quest-home-tab-gradient-indigo-center", Slot::Pressed),
   ("quest-home-tab-gradient-indigo-inner", Slot::Pressed),
   ("quest-home-tab-gradient-indigo-outer", Slot::High),
   ("quest-home-tab-gradient-lemon-drop-center", Slot::Warning),
   ("quest-home-tab-gradient-lemon-drop-inner", Slot::Warning),
   ("quest-home-tab-gradient-lemon-drop-outer", Slot::High),
   ("quest-home-tab-gradient-magenta-center", Slot::Pressed),
   ("quest-home-tab-gradient-magenta-inner", Slot::Pressed),
   ("quest-home-tab-gradient-magenta-outer", Slot::High),
   ("quest-home-tab-gradient-mint-center", Slot::Success),
   ("quest-home-tab-gradient-mint-inner", Slot::Success),
   ("quest-home-tab-gradient-mint-outer", Slot::High),
   ("quest-home-tab-gradient-silver-center", Slot::Muted),
   ("quest-home-tab-gradient-silver-inner", Slot::Muted),
   ("quest-home-tab-gradient-silver-outer", Slot::High),
   ("quest-home-tab-gradient-teal-center", Slot::Selected),
   ("quest-home-tab-gradient-teal-inner", Slot::Selected),
   ("quest-home-tab-gradient-teal-outer", Slot::High),
   ("quest-home-tab-gradient-violet-center", Slot::Pressed),
   ("quest-home-tab-gradient-violet-inner", Slot::Pressed),
   ("quest-home-tab-gradient-violet-outer", Slot::High),

   // Charts
   ("chart-brand", Slot::Accent),
   ("chart-categorical-1", Slot::Accent),
   ("chart-categorical-2", Slot::Pressed),
   ("chart-categorical-3", Slot::Success),
   ("chart-categorical-4", Slot::Warning),
   ("chart-categorical-5", Slot::Danger),
   ("chart-categorical-6", Slot::Selected),
   ("chart-categorical-7", Slot::Text),
   ("chart-categorical-8", Slot::Muted),
   ("chart-categorical-9", Slot::High),
   ("chart-categorical-10", Slot::Edge),
   ("chart-mono-1", Slot::Text),
   ("chart-mono-2", Slot::Text),
   ("chart-mono-3", Slot::Muted),
   ("chart-mono-4", Slot::Muted),
   ("chart-mono-5", Slot::Edge),
   ("chart-mono-6", Slot::Edge),
   ("chart-mono-7", Slot::High),
   ("chart-mono-text-1", Slot::Text),
   ("chart-mono-text-2", Slot::Text),
   ("chart-mono-text-3", Slot::Muted),
   ("chart-mono-text-4", Slot::Muted),
   ("chart-mono-text-5", Slot::Muted),
   ("chart-mono-text-6", Slot::Muted),
   ("chart-mono-text-7", Slot::Muted),
   ("chart-negative", Slot::Danger),
   ("chart-neutral", Slot::Muted),
   ("chart-positive", Slot::Success),

   // Terminal colours
   ("ansi-black", Slot::Edge),
   ("ansi-red", Slot::Danger),
   ("ansi-green", Slot::Success),
   ("ansi-yellow", Slot::Warning),
   ("ansi-blue", Slot::Accent),
   ("ansi-magenta", Slot::Pressed),
   ("ansi-cyan", Slot::Selected),
   ("ansi-white", Slot::Text),
   ("ansi-bright-black", Slot::High),
   ("ansi-bright-red", Slot::Danger),
   ("ansi-bright-green", Slot::Success),
   ("ansi-bright-yellow", Slot::Warning),
   ("ansi-bright-blue", Slot::Selected),
   ("ansi-bright-magenta", Slot::Pressed),
   ("ansi-bright-cyan", Slot::Selected),
   ("ansi-bright-white", Slot::Text),
];

/// The `--token: colour` pairs for every token in [`COLOURS`], in table order.
#[must_use]
pub fn tokens(palette: &Palette, states: Option<&States>) -> Vec<(String, String)> {
   COLOURS
      .iter()
      .filter_map(|(name, slot)| Some(((*name).to_owned(), slot.colour(palette, states)?)))
      .collect()
}

#[cfg(test)]
mod tests {
   use super::{
      COLOURS,
      tokens,
   };
   use crate::{
      MOCHA_RADIUS,
      States,
      mocha_palette,
      state_tokens,
   };

   /// Every Mana token in Discord's semantic colour table, from the client's
   /// own theme manifest, one per line (names only).
   const PHOENIX_TOKENS: &str = include_str!("mana-tokens.txt");

   fn is_phoenix_token(name: &str) -> bool {
      PHOENIX_TOKENS.lines().any(|line| line == name)
   }

   #[test]
   fn every_token_is_a_real_phoenix_token() {
      for (name, _) in COLOURS {
         assert!(is_phoenix_token(name), "{name} is not a Discord token");
      }
   }

   #[test]
   fn tokens_are_listed_once() {
      for (i, (name, _)) in COLOURS.iter().enumerate() {
         assert!(
            !COLOURS[..i].iter().any(|(seen, _)| seen == name),
            "{name} is listed twice"
         );
      }
   }

   #[test]
   fn every_phoenix_token_is_themed() {
      let palette = mocha_palette(MOCHA_RADIUS);
      let states = States::mocha();
      let mut themed: Vec<String> = COLOURS.iter().map(|(name, _)| (*name).to_owned()).collect();
      themed.extend(state_tokens(&palette, &states).into_iter().map(|(name, _)| name));
      let missing: Vec<&str> = PHOENIX_TOKENS
         .lines()
         .filter(|name| !themed.iter().any(|seen| seen == name))
         .collect();
      assert!(missing.is_empty(), "not themed: {missing:?}");
      // The four button-filled-brand names are older Discord builds' and not in the list.
      let real = themed.iter().filter(|name| is_phoenix_token(name)).count();
      assert_eq!(real, PHOENIX_TOKENS.lines().count());
   }

   #[test]
   fn surfaces_are_never_white() {
      let palette = mocha_palette(MOCHA_RADIUS);
      let all = tokens(&palette, Some(&States::mocha()));
      for (name, colour) in &all {
         assert!(
            !matches!(colour.as_str(), "#fff" | "#ffffff" | "#ffffffff"),
            "{name} is white"
         );
      }
      let popout = all.iter().find(|(name, _)| name == "modal-background").map(|(_, c)| c);
      assert_eq!(popout.map(String::as_str), Some("#1e1e2e"));
   }

   #[test]
   fn popup_surfaces_follow_the_popout_setting() {
      let mut palette = mocha_palette(MOCHA_RADIUS);
      palette.popout = "#123456".into();
      let all = tokens(&palette, Some(&States::mocha()));
      let colour = |name: &str| {
         all.iter().find(|(n, _)| n == name).map(|(_, c)| c.as_str()).unwrap_or("missing")
      };
      for name in [
         "background-surface-high",
         "background-surface-highest",
         "bg-surface-raised",
         "modal-background",
         "modal-footer-background",
         "card-background-default",
         "card-secondary-bg",
         "user-profile-overlay-background",
         "custom-status-bubble-bg",
      ] {
         assert_eq!(colour(name), "#123456", "{name} ignores the popout colour");
      }
      // A surface that is not a pop-up keeps the raised colour.
      assert_eq!(colour("background-accent"), "#313244");
      // A bad popout colour falls back to MochaCord's acrylic fill.
      palette.popout = "not a colour".into();
      let all = tokens(&palette, Some(&States::mocha()));
      let modal = all.iter().find(|(n, _)| n == "modal-background").map(|(_, c)| c);
      assert_eq!(modal.map(String::as_str), Some("#1e1e2e"));
   }

   #[test]
   fn state_slots_follow_the_state_switch() {
      let palette = mocha_palette(MOCHA_RADIUS);
      let off = tokens(&palette, None);
      let on = tokens(&palette, Some(&States::mocha()));
      assert!(off.iter().any(|(name, _)| name == "modal-background"));
      assert!(!off.iter().any(|(name, _)| name == "control-expressive-background-hover"));
      assert!(on.iter().any(|(name, _)| name == "control-expressive-background-hover"));
   }

   #[test]
   fn status_and_badge_colours_follow_their_settings() {
      let palette = mocha_palette(MOCHA_RADIUS);
      let states = States {
         success: "#123456".into(),
         warning: "#654321".into(),
         ..States::mocha()
      };
      let all = tokens(&palette, Some(&states));
      let colour = |name: &str| {
         all.iter().find(|(n, _)| n == name).map(|(_, c)| c.as_str()).unwrap_or("missing")
      };
      assert_eq!(colour("status-online"), "#123456");
      assert_eq!(colour("icon-status-idle"), "#654321");
      assert_eq!(colour("text-status-dnd"), "#f38ba8");
      assert_eq!(colour("badge-success-background"), "#123456");
      assert_eq!(colour("badge-warning-background"), "#654321");
   }

   #[test]
   fn faint_and_scrim_colours_keep_the_setting_and_an_alpha() {
      let mut palette = mocha_palette(MOCHA_RADIUS);
      palette.accent = "#abcdef".into();
      palette.bg_tertiary = "#010203".into();
      let all = tokens(&palette, Some(&States::mocha()));
      let colour = |name: &str| {
         all.iter().find(|(n, _)| n == name).map(|(_, c)| c.as_str()).unwrap_or("missing")
      };
      assert_eq!(colour("mention-background"), "#abcdef33");
      assert_eq!(colour("background-scrim"), "#010203cc");
      assert_eq!(colour("icon-transparent"), "#00000000");
   }
}
