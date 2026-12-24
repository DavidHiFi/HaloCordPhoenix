//! Compile the actual plugin's pure display logic into a tiny offline fixture.
//! No Discord connection, account state, audio input, or network calls.
#[allow(dead_code)]
#[path = "../../plugins/hc-fake-voice/src/logic.rs"]
mod logic;

fn main() {
    let mut rows = Vec::new();
    for seed in 0..4 {
        let fake = logic::Fake { mute: seed & 1 == 1, deaf: seed & 2 == 2,
                                 auto_mute: true, ..Default::default() };
        let shown = logic::signs(fake, Some(logic::Real::default()));
        let next = logic::deafen_switched(fake, !fake.deaf);
        rows.push(format!(
            r#"{{"mute":{},"deaf":{},"toggleMute":{},"toggleDeaf":{}}}"#,
            shown.mute, shown.deaf, seed ^ 1, u8::from(next.mute) + 2*u8::from(next.deaf)
        ));
    }
    let body = include_str!("voice.html");
    let start = body.find("const states = ").expect("states");
    let end = start + body[start..].find(';').expect("end of states");
    let generated = format!("const states = [{}]", rows.join(","));
    if std::env::args().any(|s| s == "--check") {
        assert_eq!(&body[start..end], generated, "Regenerate voice.html from the plugin");
    } else {
        println!("{generated};");
    }
}
