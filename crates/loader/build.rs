#[path = "winres.rs"] mod winres;

fn main() {
   winres::embed(
      winres::Kind::Dll,
      "phoenix.dll",
      "HaloCord Phoenix runtime for Discord Phoenix",
      None,
   );
}
