//! Pure helpers for Voice Server Info, kept apart so they can be tested without the host.

const SUFFIXES: [&str; 2] = ["discord.gg", "discord.media"];

/// The bare host name of a voice endpoint like `c-abc1-2.discord.media:443`, or `None` when it is
/// not one of Discord's voice hosts.
pub fn hostname(endpoint: &str) -> Option<String> {
   let rest = endpoint.trim().split("://").last()?;
   let host = rest.split(['/', ':']).next()?.trim_end_matches('.').to_ascii_lowercase();
   let ok = !host.is_empty()
      && host.len() <= 253
      && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
      && SUFFIXES.iter().any(|suffix| host == *suffix || host.ends_with(&format!(".{suffix}")));
   ok.then_some(host)
}

pub fn dns_url(host: &str) -> String {
   format!("https://dns.google/resolve?name={host}&type=A")
}

pub fn lookup_url(ip: &str) -> String {
   let ip: String = ip.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
   format!("https://free.freeipapi.com/api/json/{ip}")
}

#[derive(Default, Debug, PartialEq)]
pub struct Info {
   pub ip:           String,
   pub city:         String,
   pub region:       String,
   pub country:      String,
   pub organization: String,
   pub timezone:     String,
   pub coordinates:  Option<(f64, f64)>,
}

fn or_unknown(text: &str) -> &str {
   if text.trim().is_empty() { "Unknown" } else { text }
}

pub fn location(info: &Info) -> String {
   let parts: Vec<&str> = [info.city.as_str(), info.region.as_str(), info.country.as_str()]
      .into_iter()
      .filter(|part| !part.trim().is_empty())
      .collect();
   if parts.is_empty() { "Unknown".to_owned() } else { parts.join(", ") }
}

pub fn card(host: &str, addresses: &[String], info: &Info) -> String {
   let coordinates = info
      .coordinates
      .map_or_else(|| "Unknown".to_owned(), |(lat, lon)| format!("{lat}, {lon}"));
   [
      "```txt".to_owned(),
      "[VOICE SERVER]".to_owned(),
      format!("Hostname     : {host}"),
      format!("IPv4         : {}", addresses.join(", ")),
      format!("Location     : {}", location(info)),
      format!("Organization : {}", or_unknown(&info.organization)),
      format!("Timezone     : {}", or_unknown(&info.timezone)),
      format!("Coordinates  : {coordinates}"),
      "```".to_owned(),
   ]
   .join("\n")
}

pub fn notice(info: &Info) -> String {
   let organization =
      if info.organization.trim().is_empty() { "Organization unknown" } else { &info.organization };
   format!("{} in {}. {organization}.", info.ip, location(info))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn takes_only_voice_hosts() {
      let host = Some("c-xyz1-2.discord.media".to_owned());
      assert_eq!(hostname("c-xyz1-2.discord.media:443"), host);
      let host = Some("rotterdam1.discord.gg".to_owned());
      assert_eq!(hostname("wss://Rotterdam1.Discord.gg/"), host);
      assert_eq!(hostname("evil.example.com"), None);
      assert_eq!(hostname("notdiscord.media"), None);
      assert_eq!(lookup_url("10.0.0.1;x"), "https://free.freeipapi.com/api/json/10.0.0.1");
   }

   #[test]
   fn writes_card() {
      let info = Info {
         ip: "10.0.0.1".to_owned(),
         city: "Testville".to_owned(),
         country: "Nowhere".to_owned(),
         ..Info::default()
      };
      let text = card("c-1.discord.media", &["10.0.0.1".to_owned()], &info);
      assert!(text.contains("Location     : Testville, Nowhere"));
      assert!(text.contains("Organization : Unknown"));
      assert_eq!(notice(&info), "10.0.0.1 in Testville, Nowhere. Organization unknown.");
   }
}
