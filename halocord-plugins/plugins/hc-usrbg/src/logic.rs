//! The USRBG banner address and the cache's age.

/// The banner picture for `user`, from the list USRBG serves.
pub fn image_url(endpoint: &str, bucket: &str, prefix: &str, user: u64, etag: &str) -> String {
    format!("{}/{}/{}{}?{}", endpoint.trim_end_matches('/'), bucket.trim_matches('/'), prefix, user, etag)
}

/// Whether a list read at `fetched_at` (milliseconds) is still young enough at `now`.
pub const fn fresh(fetched_at: u64, now: u64, minutes: u64) -> bool {
    now.saturating_sub(fetched_at) < minutes.saturating_mul(60_000)
}

/// A size setting as a whole number of pixels, kept sane.
pub fn pixels(value: f64, fallback: u32) -> u32 {
    if value.is_finite() && (1.0..=4096.0).contains(&value) {
        value as u32
    } else {
        fallback
    }
}

/// A web picture as a picture name Sunbird turns back into its address, none unless it is https.
pub fn picture(url: &str) -> Option<String> {
    (url.len() > "https://".len() && url.starts_with("https://")).then(|| {
        let mut name = String::from("phx_u_");
        for byte in url.bytes() {
            name.push_str(&format!("{byte:02x}"));
        }
        name
    })
}

/// The person whose profile `path` asks for.
pub fn profile_of(path: &str) -> Option<u64> {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    path.strip_prefix("/users/")?.strip_suffix("/profile")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_url_joins_its_parts() {
        assert_eq!(
            image_url("https://usrbg.is-hardly.online/", "usrbg", "banners/", 42, "abc"),
            "https://usrbg.is-hardly.online/usrbg/banners/42?abc"
        );
    }

    #[test]
    fn profiles_are_known_by_their_path() {
        assert_eq!(profile_of("/users/42/profile?with_mutual_guilds=true"), Some(42));
        assert_eq!(profile_of("/users/42"), None);
        assert_eq!(picture("https://a"), Some("phx_u_68747470733a2f2f61".to_owned()));
        assert_eq!(picture("http://a"), None);
    }

    #[test]
    fn age_follows_the_minutes() {
        assert!(fresh(1_000, 1_000, 30));
        assert!(fresh(1_000, 1_000 + 29 * 60_000, 30));
        assert!(!fresh(1_000, 1_000 + 30 * 60_000, 30));
        // A clock that went backwards keeps the list.
        assert!(fresh(2_000, 1_000, 30));
        assert!(!fresh(0, u64::MAX, 30));
    }

    #[test]
    fn sizes_stay_sane() {
        assert_eq!(pixels(600.0, 10), 600);
        assert_eq!(pixels(0.0, 10), 10);
        assert_eq!(pixels(-5.0, 10), 10);
        assert_eq!(pixels(f64::NAN, 10), 10);
        assert_eq!(pixels(9999.0, 10), 10);
    }
}
