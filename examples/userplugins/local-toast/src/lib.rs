use sunbird::plugin::{
   settings::{
      Kind,
      Spec,
      define,
   },
   ui::toast,
};

const SHOW_TOAST: &str = "showToast";
const TOAST_TEXT: &str = "Your local plugin is working.";

struct LocalToast;

#[sunbird_sdk::plugin(
   grants: [],
   platform: "desktop",
   description: "Shows a local toast from a plugin settings button",
   version: "0.1.0",
   author: "HaloCord Phoenix contributors",
   enabled: false,
)]
impl Plugin for LocalToast {
   async fn init() -> Result<(), String> {
      define(&[Spec {
         key:         SHOW_TOAST.to_owned(),
         title:       "Show test toast".to_owned(),
         description: None,
         kind:        Kind::Button(None),
      }]);
      Ok(())
   }

   async fn setting_pressed(key: String) {
      if key == SHOW_TOAST {
         toast(TOAST_TEXT);
      }
   }
}
