use super::*;

#[derive(Default)]
struct Endpoint {
   local: Option<Real>,
   fake:  Option<Fake>,
   peer:  Option<Real>,
}

impl Endpoint {
   fn connected(real: Real, fake: Fake) -> Self {
      Self { local: Some(real), fake: Some(fake), peer: None }
   }

   // Separate local changes, preparing an update and actually receiving it.
   // This fixture has no connection to Discord and never produces audio.
   fn prepare(&self) -> Option<Real> {
      let channel = if self.local.is_some() { r#""2""# } else { "null" };
      let real = self.local.unwrap_or_default();
      let update = format!(r#"{{"channel_id":{channel},"self_mute":{},"self_deaf":{},"self_video":{}}}"#, real.mute, real.deaf, real.video);
      let advertised = self.fake.and_then(|fake| rewrite(&update, fake)).unwrap_or(update);
      if self.local.is_none() {
         assert_eq!(read(&advertised, "self_mute"), Some(false));
         assert_eq!(read(&advertised, "self_deaf"), Some(false));
         return None;
      }
      Some(Real {
         mute: read(&advertised, "self_mute").unwrap(),
         deaf: read(&advertised, "self_deaf").unwrap(),
         video: read(&advertised, "self_video").unwrap(),
      })
   }

   fn publish(&self, recipient: &mut Self) {
      recipient.peer = self.prepare();
   }

   // Stand-in audio rules. Only real controls determine whether audio can pass.
   fn can_transmit(&self) -> bool {
      self.local.is_some_and(|real| !real.mute && !real.deaf)
   }

   fn can_receive(&self) -> bool {
      self.local.is_some_and(|real| !real.deaf)
   }
}

#[test]
fn the_peer_sees_only_delivered_states_in_each_direction() {
   let open = Real::default();
   let mut first = Endpoint::connected(open, Fake::default());
   let mut second = Endpoint::connected(open, Fake::default());
   first.publish(&mut second);
   second.publish(&mut first);
   first.fake = Some(Fake { mute: true, ..Fake::default() });
   second.fake = Some(Fake { deaf: true, auto_mute: true, ..Fake::default() });
   let delayed_mute = first.prepare();
   let dropped_deaf = second.prepare();
   assert_ne!(delayed_mute, second.peer);
   assert_ne!(dropped_deaf, first.peer);
   first.fake = None;
   assert_eq!(second.peer, Some(open));
   second.peer = delayed_mute;
   assert_eq!(second.peer, Some(Real { mute: true, ..open }));
   assert_eq!(first.peer, Some(open));
   let recovered = second.prepare();
   first.peer = recovered;
   first.publish(&mut second);
   assert_eq!(first.peer, Some(Real { mute: true, deaf: true, ..open }));
   assert_eq!(second.peer, Some(open));
   assert_eq!((first.local, second.local), (Some(open), Some(open)));
}

#[test]
fn all_combinations_of_manual_controls_and_display_switches_preserve_real_controls() {
   for bits in 0..64 {
      let enabled = |bit: u8| bits & (1_i32 << bit) != 0;
      let local = Real { mute: enabled(0), deaf: enabled(1), video: enabled(2) };
      let switches = Fake {
         mute: enabled(3),
         deaf: enabled(4),
         auto_mute: enabled(5),
         ..Fake::default()
      };
      let mut sender = Endpoint::connected(local, switches);
      let mut receiver = Endpoint::connected(Real::default(), Fake::default());
      sender.publish(&mut receiver);
      assert_eq!(receiver.peer, Some(Real {
         mute: local.mute || switches.mute || (switches.deaf && switches.auto_mute),
         deaf: local.deaf || switches.deaf,
         video: local.video,
      }), "combination {bits}");
      assert_eq!(sender.local, Some(local));
      sender.fake = None;
      sender.publish(&mut receiver);
      assert_eq!(receiver.peer, Some(local));
   }
}

#[test]
fn both_endpoints_keep_local_audio_separate_from_advertised_status() {
   for auto_mute in [false, true] {
      let open = Real::default();
      let mut first = Endpoint::connected(open, Fake { mute: true, ..Fake::default() });
      let mut second = Endpoint::connected(open, Fake { deaf: true, auto_mute, ..Fake::default() });
      first.publish(&mut second);
      second.publish(&mut first);
      assert_eq!(second.peer, Some(Real { mute: true, ..open }));
      assert_eq!(first.peer, Some(Real { mute: auto_mute, deaf: true, ..open }));
      assert!(first.can_transmit() && first.can_receive());
      assert!(second.can_transmit() && second.can_receive());
      assert!(audio_label(first.fake.unwrap(), false).contains("mic can still transmit"));
      assert!(audio_label(second.fake.unwrap(), true).contains("Audio can still play"));
   }
}

#[test]
fn real_mute_and_deafen_stay_in_force_in_both_directions() {
   let open = Real::default();
   let closed = Real { mute: true, deaf: true, ..open };
   let mut first = Endpoint::connected(Real { mute: true, ..open }, Fake { cut_mic: true, ..Fake::default() });
   let mut second = Endpoint::connected(closed, Fake { mute: true, deaf: true, ..Fake::default() });
   first.publish(&mut second);
   second.publish(&mut first);
   assert_eq!(second.peer, first.local);
   assert_eq!(first.peer, second.local);
   assert!(!first.can_transmit() && first.can_receive());
   assert!(!second.can_transmit() && !second.can_receive());

   first.fake = Some(Fake::default());
   second.fake = None;
   first.publish(&mut second);
   second.publish(&mut first);
   assert_eq!(second.peer, Some(Real { mute: true, ..open }));
   assert_eq!(first.peer, Some(closed));
   assert!(!first.can_transmit() && !second.can_receive());
}

#[test]
fn turning_off_fake_deafen_preserves_explicit_fake_mute() {
   let open = Real::default();
   let fake = Fake { mute: true, deaf: true, auto_mute: true, ..Fake::default() };
   let mut first = Endpoint::connected(open, fake);
   let mut second = Endpoint::connected(open, Fake::default());
   first.publish(&mut second);
   assert_eq!(second.peer, Some(Real { mute: true, deaf: true, ..open }));

   first.fake = Some(apply_deck(fake, DeckAsk { deafen: Some(false), ..DeckAsk::default() }));
   assert!(second.peer.unwrap().deaf, "a local switch is not a remote acknowledgement");
   first.publish(&mut second);
   assert_eq!(second.peer, Some(Real { mute: true, ..open }));
   assert_eq!(stamp(first.fake.unwrap()), r#"{"mute":true,"deafen":false}"#);

   first.fake = Some(apply_deck(first.fake.unwrap(), DeckAsk { mute: Some(false), ..DeckAsk::default() }));
   first.publish(&mut second);
   assert_eq!(second.peer, Some(open));
}

#[test]
fn disconnect_clears_peer_status_before_reconnect() {
   let open = Real::default();
   let fake = Fake { deaf: true, auto_mute: true, ..Fake::default() };
   let mut first = Endpoint::connected(open, fake);
   let mut second = Endpoint::connected(open, Fake::default());
   first.publish(&mut second);
   assert_eq!(second.peer, Some(Real { mute: true, deaf: true, ..open }));

   first.local = None;
   first.publish(&mut second);
   assert!(second.peer.is_none());
   assert!(!first.can_transmit() && !first.can_receive());
   assert!(!should_cut_mic(true, first.local));

   first.local = Some(open);
   first.publish(&mut second);
   assert_eq!(second.peer, Some(Real { mute: true, deaf: true, ..open }));
   first.fake = None;
   assert_eq!(second.peer, Some(Real { mute: true, deaf: true, ..open }));
   first.publish(&mut second);
   assert_eq!(second.peer, Some(open));
   second.publish(&mut first);
   assert_eq!(first.peer, Some(open));
}

#[test]
fn cut_mic_requests_are_one_way_and_require_current_opt_in() {
   let open = Real::default();
   let muted = Real { mute: true, ..open };
   let deafened = Real { deaf: true, ..open };
   assert!(should_cut_mic(true, Some(open)));
   assert!(!should_cut_mic(false, Some(open)));
   assert!(!should_cut_mic(false, Some(muted)));
   assert!(!should_cut_mic(true, Some(muted)));
   assert!(!should_cut_mic(true, Some(deafened)));
   assert!(!should_cut_mic(true, None));
}

#[test]
fn local_notice_explains_auto_mute_and_the_pending_voice_update() {
   let fake = Fake { deaf: true, auto_mute: true, ..Fake::default() };
   let label = audio_label(fake, false);
   assert!(label.contains("Fake deafen can still show mute") && label.contains("mic can still transmit"));
   let connected = voice_note(label, Some(Call { guild: None, channel: 2 }));
   assert!(connected.contains("next Discord voice update"));
   let disconnected = voice_note(label, None);
   assert!(disconnected.contains("connected voice update"));
   assert!(!connected.contains("see it now") && !disconnected.contains("see it now"));
}
