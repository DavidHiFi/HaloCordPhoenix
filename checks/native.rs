use phoenix_themes::{
    ThemeConfig, ThemeMode, import, list_themes, load_active_spec, load_config, save_config,
};
use std::{env, fs, path::PathBuf};

fn main() {
    let root = PathBuf::from(env::args_os().nth(1).expect("pack directory"));
    let scratch = PathBuf::from(env::args_os().nth(2).expect("new scratch directory"));
    fs::create_dir(&scratch).expect("use a fresh directory");
    let settings = scratch.join("settings.json");
    let dir = scratch.join("themes");
    let rows: Vec<Vec<String>> =
        serde_json::from_slice(&fs::read(root.join("palettes.json")).unwrap()).unwrap();
    let entries = list_themes(&root.join("themes"));
    assert_eq!(entries.len(), rows.len());
    for entry in &entries {
        let row = rows.iter().find(|r| r[0] == entry.meta.name).unwrap();
        let bytes = fs::read(root.join("themes").join(&entry.file)).unwrap();
        let item = import::prepare(&entry.file, &bytes).unwrap();
        let url = format!(
            "https://raw.githubusercontent.com/DavidHiFi/HaloCordPhoenix/community-themes/themes/{}",
            entry.file
        );
        assert_eq!(import::prepare(&url, &bytes).unwrap().file, entry.file);
        assert_eq!(item.file, entry.file);
        assert!(!import::save(&dir, &item).unwrap());
        assert!(import::save(&dir, &item).unwrap());
        let config = ThemeConfig {
            active: Some(entry.file.clone()),
            ..Default::default()
        };
        save_config(&settings, &config).unwrap();
        let config = load_config(&settings);
        let spec = load_active_spec(&dir, &config).unwrap();
        assert_eq!(spec.meta.name, row[0]);
        let dark = spec.resolve(ThemeMode::Dark);
        let light = spec.resolve(ThemeMode::Light);
        assert_eq!(dark, light);
        let tokens = dark.tokens;
        let keys = [
            "background-base-lowest",
            "background-base-lower",
            "chat-background-default",
            "background-surface-high",
            "text-default",
            "text-muted",
            "text-link",
            "text-danger",
        ];
        for (i, key) in keys.iter().enumerate() {
            assert!(
                tokens[*key].to_hex().eq_ignore_ascii_case(&row[i + 1]),
                "{} differs for {}",
                key,
                row[0]
            );
        }
        let is_dark = tokens["text-default"].relative_luminance()
            > tokens["chat-background-default"].relative_luminance();
        assert_eq!(dark.mode == ThemeMode::Dark, is_dark);
        for text in &keys[4..] {
            for bg in &keys[..4] {
                assert!(tokens[*text].contrast_ratio(tokens[*bg]) >= 4.5);
            }
        }
        for state in ["default", "hover", "active"] {
            for kind in ["primary", "secondary"] {
                let bg = tokens[&format!("control-{kind}-background-{state}")];
                for role in ["text", "icon"] {
                    let fg = tokens[&format!("control-{kind}-{role}-{state}")];
                    assert!(fg.contrast_ratio(bg) >= 4.5);
                }
            }
        }
        println!("{}: {} resolved tokens", row[0], tokens.len());
    }
    assert_eq!(list_themes(&dir).len(), entries.len());
    for entry in entries {
        import::delete(&dir, &entry.file).unwrap();
    }
    assert!(list_themes(&dir).is_empty());
    assert!(load_active_spec(&dir, &load_config(&settings)).is_none());
    println!(
        "{} themes passed import, update, switching, reload, contrast and removal",
        rows.len()
    );
}
