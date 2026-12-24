//! Turning voice levels and ping into a short readout.

/// How much of the bar `db` dBFS fills, 0 (silence) to 1 (the loudest).
pub fn loudness(db: f32) -> f32 {
    if db.is_finite() {
        ((db.clamp(-100.0, 0.0) + 100.0) / 100.0).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// How a ping reads.
pub const fn ping_word(ms: u32) -> &'static str {
    if ms <= 60 {
        "good"
    } else if ms <= 150 {
        "ok"
    } else {
        "bad"
    }
}

/// The panel's second line, like `42 ms · good · 2 speaking`, with each part only when asked.
pub fn subtitle(ping: Option<u32>, speaking: usize, show_ping: bool, show_speaking: bool) -> String {
    let mut parts = Vec::new();
    if show_ping && let Some(ms) = ping {
        parts.push(format!("{ms} ms · {}", ping_word(ms)));
    }
    if show_speaking && speaking > 0 {
        parts.push(format!("{speaking} speaking"));
    }
    if parts.is_empty() { "In a call".to_owned() } else { parts.join(" · ") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loudness_is_a_share() {
        assert!((loudness(-100.0) - 0.0).abs() < f32::EPSILON);
        assert!((loudness(0.0) - 1.0).abs() < f32::EPSILON);
        assert!((loudness(-50.0) - 0.5).abs() < f32::EPSILON);
        assert!((loudness(-200.0) - 0.0).abs() < f32::EPSILON);
        assert!((loudness(f32::NAN) - 0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn ping_words() {
        assert_eq!(ping_word(0), "good");
        assert_eq!(ping_word(60), "good");
        assert_eq!(ping_word(61), "ok");
        assert_eq!(ping_word(150), "ok");
        assert_eq!(ping_word(151), "bad");
    }

    #[test]
    fn the_subtitle_follows_the_settings() {
        assert_eq!(subtitle(Some(42), 2, true, true), "42 ms · good · 2 speaking");
        assert_eq!(subtitle(Some(42), 2, false, true), "2 speaking");
        assert_eq!(subtitle(Some(42), 0, true, true), "42 ms · good");
        assert_eq!(subtitle(None, 1, true, true), "1 speaking");
        assert_eq!(subtitle(None, 0, true, true), "In a call");
        assert_eq!(subtitle(Some(42), 0, false, false), "In a call");
    }
}
