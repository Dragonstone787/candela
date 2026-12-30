//! The bundled VS Code themes (docs/design/ui-plan.md, section 6.7): fourteen
//! MIT-licensed themes, as Candela theme files in `bundled/`. Each copyright line
//! and the MIT text are in THIRD-PARTY-NOTICES.md. A light and a dark theme that go
//! together name each other as their pair, under a family name ([`ORIGINS`]).
//!
//! The files are made from the extensions' own packages by
//! `scripts/bundle-themes.sh`, which downloads each package from Open VSX, checks
//! its SHA-256 against the one pinned here, and runs [`tests::bless`] through the
//! same import as any other package. Nothing is edited by hand.

/// Each bundled theme's id and file, in the order the gallery shows them.
pub const FILES: [(&str, &str); 14] = [
    ("dracula", include_str!("bundled/dracula.json")),
    ("catppuccin-mocha", include_str!("bundled/catppuccin-mocha.json")),
    ("catppuccin-latte", include_str!("bundled/catppuccin-latte.json")),
    ("github-light", include_str!("bundled/github-light.json")),
    ("github-dark", include_str!("bundled/github-dark.json")),
    ("one-dark-pro", include_str!("bundled/one-dark-pro.json")),
    ("nord", include_str!("bundled/nord.json")),
    ("tokyo-night", include_str!("bundled/tokyo-night.json")),
    ("solarized-dark", include_str!("bundled/solarized-dark.json")),
    ("solarized-light", include_str!("bundled/solarized-light.json")),
    ("rose-pine", include_str!("bundled/rose-pine.json")),
    ("rose-pine-dawn", include_str!("bundled/rose-pine-dawn.json")),
    ("gruvbox-dark", include_str!("bundled/gruvbox-dark.json")),
    ("gruvbox-light", include_str!("bundled/gruvbox-light.json")),
];

/// Where each bundled theme comes from: its id, the package (Open VSX namespace,
/// name, version, SHA-256), the theme's label in the package, the name Candela
/// shows, the licence when the package names it only in words, and the family
/// and pair when a theme of the other mode goes with it. Only the tests (and the
/// script) need them: each file carries its own source, family and pair.
#[cfg(test)]
pub struct Origin {
    pub id: &'static str,
    pub namespace: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub sha256: &'static str,
    pub label: &'static str,
    pub shown: &'static str,
    /// The licence, read by hand from the licence file, for packages whose
    /// manifest says "SEE LICENSE IN …" (VS Code's built-in themes).
    pub licence: Option<&'static str>,
    /// The name it shares with the theme of the other mode that goes with it.
    pub family: Option<&'static str>,
    /// That theme's id.
    pub pair: Option<&'static str>,
}

/// Also read by `scripts/bundle-themes.sh` (one line per theme, as written here).
#[cfg(test)]
pub const ORIGINS: [Origin; 14] = [
    Origin { id: "dracula", namespace: "dracula-theme", name: "theme-dracula", version: "2.25.1", sha256: "f4d8c28fc64874b1b959cc90dbd39c84d5d35c9cf203e32b7a758dc9abf5b1cb", label: "Dracula Theme", shown: "Dracula", licence: None, family: None, pair: None },
    Origin { id: "catppuccin-mocha", namespace: "Catppuccin", name: "catppuccin-vsc", version: "3.19.0", sha256: "ebf347664837edbe91c9920ff3d14c96d4a28beeec0b95137c76058326329780", label: "Catppuccin Mocha", shown: "Catppuccin Mocha", licence: None, family: Some("Catppuccin"), pair: Some("catppuccin-latte") },
    Origin { id: "catppuccin-latte", namespace: "Catppuccin", name: "catppuccin-vsc", version: "3.19.0", sha256: "ebf347664837edbe91c9920ff3d14c96d4a28beeec0b95137c76058326329780", label: "Catppuccin Latte", shown: "Catppuccin Latte", licence: None, family: Some("Catppuccin"), pair: Some("catppuccin-mocha") },
    Origin { id: "github-light", namespace: "GitHub", name: "github-vscode-theme", version: "6.6.1", sha256: "0f6efa42ec7e097f9d430ac59290016cfaf61b8916840861ecb137570d016faf", label: "GitHub Light Default", shown: "GitHub Light", licence: None, family: Some("GitHub"), pair: Some("github-dark") },
    Origin { id: "github-dark", namespace: "GitHub", name: "github-vscode-theme", version: "6.6.1", sha256: "0f6efa42ec7e097f9d430ac59290016cfaf61b8916840861ecb137570d016faf", label: "GitHub Dark Default", shown: "GitHub Dark", licence: None, family: Some("GitHub"), pair: Some("github-light") },
    Origin { id: "one-dark-pro", namespace: "zhuangtongfa", name: "material-theme", version: "3.20.7", sha256: "7d672be680049324c68b333065b370ecc001d0df0d233eba2b80fb301cdfbf05", label: "One Dark Pro", shown: "One Dark Pro", licence: None, family: None, pair: None },
    Origin { id: "nord", namespace: "arcticicestudio", name: "nord-visual-studio-code", version: "0.19.0", sha256: "7f0b03922471232b07b14e0b46dcfa6f8c67dfd4293b167e4ccec608cc6fbe1d", label: "Nord", shown: "Nord", licence: None, family: None, pair: None },
    Origin { id: "tokyo-night", namespace: "enkia", name: "tokyo-night", version: "1.1.2", sha256: "79aaf590d5ad65ef1aac809b0e1981aa72e4992bf6a4e54bf9087e70f8aad264", label: "Tokyo Night", shown: "Tokyo Night", licence: None, family: None, pair: None },
    Origin { id: "solarized-dark", namespace: "vscode", name: "theme-solarized-dark", version: "1.95.3", sha256: "0dc33529a7dceb5b971a582e671f6285008483fb3283a197461714e43ac3b68a", label: "Solarized Dark", shown: "Solarized Dark", licence: Some("MIT"), family: Some("Solarized"), pair: Some("solarized-light") },
    Origin { id: "solarized-light", namespace: "vscode", name: "theme-solarized-light", version: "1.95.3", sha256: "77ab803b50be8f85adf176b1e21cdb2410485658b4d7e040de517bc59cf94ecd", label: "Solarized Light", shown: "Solarized Light", licence: Some("MIT"), family: Some("Solarized"), pair: Some("solarized-dark") },
    Origin { id: "rose-pine", namespace: "mvllow", name: "rose-pine", version: "2.15.2", sha256: "cd0b96b878258a0ec49aefb67a55e6a3d1b9304355b91582c0c73b3d9c4478ae", label: "Rosé Pine", shown: "Rosé Pine", licence: None, family: Some("Rosé Pine"), pair: Some("rose-pine-dawn") },
    Origin { id: "rose-pine-dawn", namespace: "mvllow", name: "rose-pine", version: "2.15.2", sha256: "cd0b96b878258a0ec49aefb67a55e6a3d1b9304355b91582c0c73b3d9c4478ae", label: "Rosé Pine Dawn", shown: "Rosé Pine Dawn", licence: None, family: Some("Rosé Pine"), pair: Some("rose-pine") },
    Origin { id: "gruvbox-dark", namespace: "jdinhlife", name: "gruvbox", version: "1.29.2", sha256: "9961716a5636b6f4c5725bd9c01873dded8c2f667ccb2227e8d11e12dc964d7b", label: "Gruvbox Dark Medium", shown: "Gruvbox Dark", licence: None, family: Some("Gruvbox"), pair: Some("gruvbox-light") },
    Origin { id: "gruvbox-light", namespace: "jdinhlife", name: "gruvbox", version: "1.29.2", sha256: "9961716a5636b6f4c5725bd9c01873dded8c2f667ccb2227e8d11e12dc964d7b", label: "Gruvbox Light Medium", shown: "Gruvbox Light", licence: None, family: Some("Gruvbox"), pair: Some("gruvbox-dark") },
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::{Theme, ThemeFile, import};

    #[test]
    fn every_bundled_theme_has_an_origin_and_reads_as_it_was_written() {
        for ((id, text), origin) in FILES.iter().zip(ORIGINS.iter()) {
            assert_eq!(*id, origin.id);
            let theme: Theme = serde_json::from_str(text).unwrap();
            assert_eq!(theme.name, origin.shown, "{id}");
            let src = theme.source.as_ref().unwrap();
            assert_eq!(src.sha256.as_deref(), Some(origin.sha256), "{id}");
            assert_eq!(src.version.as_deref(), Some(origin.version), "{id}");
            assert_eq!((theme.family.as_deref(), theme.pair.as_deref()), (origin.family, origin.pair), "{id}");
            // A pair is two themes of the other mode that name each other.
            if let Some(pair) = origin.pair {
                let other = ORIGINS.iter().find(|o| o.id == pair).unwrap_or_else(|| panic!("{id}: no theme {pair}"));
                assert_eq!((other.pair, other.family), (Some(origin.id), origin.family), "{id}");
                let other: Theme = serde_json::from_str(FILES.iter().find(|(i, _)| *i == pair).unwrap().1).unwrap();
                assert_ne!(theme.kind.is_dark(), other.kind.is_dark(), "{id}");
            }
            // Written by the import: checking it again changes nothing.
            let again = serde_json::to_string_pretty(&ThemeFile::new(&theme.clone().checked().unwrap())).unwrap();
            assert_eq!(format!("{again}\n"), *text, "{id}");
        }
    }

    #[test]
    fn the_notices_name_every_bundled_package_and_its_copyright_lines() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../THIRD-PARTY-NOTICES.md");
        let notices = std::fs::read_to_string(path).unwrap();
        for ((id, text), o) in FILES.iter().zip(ORIGINS.iter()) {
            let package = format!("`{}.{}`", o.namespace, o.name);
            assert!(notices.contains(&package) && notices.contains(o.version), "{id}: {package} {} is not in the notices", o.version);
            let theme: Theme = serde_json::from_str(text).unwrap();
            for line in theme.copyright.as_deref().unwrap_or_default().split("; ") {
                assert!(notices.contains(&format!("\n{line}\n")), "{id}: {line:?} is not in the notices");
            }
        }
    }

    /// Writes `bundled/*.json` from the packages in `$CANDELA_THEME_PACKAGES`
    /// (`scripts/bundle-themes.sh` downloads them), when `CANDELA_BLESS_THEMES=1`.
    #[test]
    #[ignore = "run by scripts/bundle-themes.sh"]
    fn bless() {
        use sha2::{Digest, Sha256};
        if std::env::var("CANDELA_BLESS_THEMES").as_deref() != Ok("1") {
            return;
        }
        let dir = std::path::PathBuf::from(std::env::var("CANDELA_THEME_PACKAGES").expect("CANDELA_THEME_PACKAGES"));
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/themes/bundled");
        for o in &ORIGINS {
            let file = dir.join(format!("{}.{}-{}.vsix", o.namespace, o.name, o.version));
            let bytes = std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
            let sha: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(sha, o.sha256, "{} is not the pinned package", file.display());
            let found = import::from_package(bytes, None).unwrap_or_else(|e| panic!("{}: {e}", o.id));
            let names: Vec<&str> = found.themes.iter().map(|f| f.theme.name.as_str()).collect();
            let mut theme = found
                .themes
                .iter()
                .find(|f| f.theme.name == o.label)
                .unwrap_or_else(|| panic!("{}: no theme {:?} in {names:?}", o.id, o.label))
                .theme
                .clone();
            theme.name = o.shown.to_string();
            theme.family = o.family.map(str::to_string);
            theme.pair = o.pair.map(str::to_string);
            if let Some(src) = theme.source.as_mut() {
                src.url = Some(format!("https://open-vsx.org/extension/{}/{}", o.namespace, o.name));
            }
            match (o.licence, theme.licence.as_deref()) {
                (Some(by_hand), _) => theme.licence = Some(by_hand.to_string()),
                (None, Some("MIT")) => {}
                (None, other) => panic!("{}: the package's licence is {other:?}", o.id),
            }
            assert!(theme.copyright.is_some(), "{}: no copyright line", o.id);
            let theme = theme.checked().unwrap();
            let text = serde_json::to_string_pretty(&ThemeFile::new(&theme)).unwrap() + "\n";
            std::fs::write(out.join(format!("{}.json", o.id)), text).unwrap();
        }
    }
}
