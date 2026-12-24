//! GPU Binder (TestCord's GpuBinder): keeps Discord on the graphics card you pick.
//!
//! Sunbird's `gpu-preference-0` to `-2` switches write Windows' own "Graphics settings" choice for
//! this Discord's path. Windows reads it when Discord starts, so a change counts from the next
//! start. The choice is written again at every start, which is what survives updates.

use std::cell::RefCell;

use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   tweaks::{
      Held,
      take,
   },
   ui::{
      UiError,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Preference {
   #[choice(value = "2", label = "High Performance (Discrete GPU)")]
   High,
   #[choice(value = "1", label = "Power Saving (Integrated GPU)")]
   Saving,
   #[choice(value = "0", label = "System Default (Let Windows decide)")]
   System,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "gpuPreference",
      title = "Graphics card",
      description = "Choose which GPU Discord should prioritize. This fixes the issue where Windows 'forgets' your settings after a Discord update.",
      default = Preference::High
   )]
   preference: Preference,
}

thread_local! {
   static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

fn tweak(preference: Preference) -> &'static str {
   match preference {
      Preference::High => "gpu-preference-2",
      Preference::Saving => "gpu-preference-1",
      Preference::System => "gpu-preference-0",
   }
}

fn bind(preference: Preference) -> Result<(), String> {
   HELD.set(None);
   let held = take(tweak(preference)).map_err(|err| match err {
      UiError::NotFoundInThisBuild => "needs the newer HaloCord build".to_owned(),
      UiError::NotOnThisPlatform => "only works on Windows".to_owned(),
      _ => format!("HaloCord refused it ({})", err.name()),
   })?;
   HELD.set(Some(held));
   Ok(())
}

struct GpuBinder;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   enabled: false,
   description: "Forces Discord to stay bound to a specific GPU even after updates by managing Windows Registry keys.",
   version: "0.1.1",
   author: "HaloCord (from TestCord's GpuBinder by unclide)",
)]
impl Plugin for GpuBinder {
   async fn init() -> Result<(), String> {
      if let Err(why) = bind(Options::load().preference) {
         write(
            Level::Warn,
            &format!("gpu-binder: graphics card not set: {why}"),
         );
      }
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      match bind(options.preference) {
         Ok(()) => toast("GPU preference updated in Windows Registry!"),
         Err(why) => toast(&format!("GPU Binder: {why}")),
      }
   }
}
