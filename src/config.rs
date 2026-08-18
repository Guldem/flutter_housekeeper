use std::path::{Path, PathBuf};

use serde::Deserialize;

/// User settings from `~/.config/flutter_housekeeper.toml`. Every key is
/// optional; CLI flags win over anything found here.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileConfig {
    #[serde(default)]
    pub roots: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub concurrency: Option<usize>,
    #[serde(default)]
    pub include_pub_cache: Option<bool>,
    #[serde(default)]
    pub include_xcode_archives: Option<bool>,
    #[serde(default)]
    pub flutter_bin: Option<String>,
    #[serde(default)]
    pub min_size: Option<String>,
}

/// Resolved settings used by the rest of the program.
#[derive(Debug, Clone)]
pub struct Config {
    /// Directory the project scan starts from.
    pub scan_root: PathBuf,
    /// Roots searched for `.fvmrc` files when judging which SDKs are in use.
    pub usage_roots: Vec<PathBuf>,
    /// True when `usage_roots` was guessed rather than configured.
    pub usage_roots_guessed: bool,
    pub exclude: Vec<String>,
    pub concurrency: usize,
    pub include_pub_cache: bool,
    pub include_xcode_archives: bool,
    pub min_size: Option<u64>,
}

/// Parses a human-readable size string (e.g., "100M", "1.5G", "500K", "1024B", "1048576") into bytes.
pub fn parse_size(raw: &str) -> Result<u64, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("empty size string".into());
    }

    let (num_part, unit_part) = if let Some(idx) = raw.find(|c: char| c.is_alphabetic()) {
        (&raw[..idx], &raw[idx..])
    } else {
        (raw, "")
    };

    let value: f64 = num_part
        .trim()
        .parse()
        .map_err(|_| format!("invalid number in size: `{raw}`"))?;

    if value < 0.0 {
        return Err(format!("size cannot be negative: `{raw}`"));
    }

    let multiplier: f64 = match unit_part.to_uppercase().as_str() {
        "" | "B" => 1.0,
        "K" | "KB" | "KIB" => 1024.0,
        "M" | "MB" | "MIB" => 1024.0 * 1024.0,
        "G" | "GB" | "GIB" => 1024.0 * 1024.0 * 1024.0,
        "T" | "TB" | "TIB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        other => return Err(format!("unknown size unit: `{other}` in `{raw}`")),
    };

    Ok((value * multiplier) as u64)
}

pub fn config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("flutter_housekeeper.toml"))
}

/// Reads the config file, treating absence as an empty config.
pub fn load_file() -> Result<FileConfig, String> {
    let Some(path) = config_path() else {
        return Ok(FileConfig::default());
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(FileConfig::default()),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };

    toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Expands a leading `~` so config files can stay portable.
pub fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    if raw == "~"
        && let Some(home) = dirs::home_dir()
    {
        return home;
    }
    PathBuf::from(raw)
}

/// Falls back to the scan root's parent when no roots are configured, so fvm
/// usage detection still covers sibling project trees.
pub fn resolve_usage_roots(configured: &[String], scan_root: &Path) -> (Vec<PathBuf>, bool) {
    if !configured.is_empty() {
        return (configured.iter().map(|r| expand_tilde(r)).collect(), false);
    }

    let guess = scan_root
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| scan_root.to_path_buf());

    (vec![guess], true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_full_config() {
        let parsed: FileConfig = toml::from_str(
            r#"
            roots = ["~/Projects"]
            exclude = ["archive"]
            concurrency = 8
            include_pub_cache = true
            "#,
        )
        .unwrap();

        assert_eq!(parsed.roots, ["~/Projects"]);
        assert_eq!(parsed.exclude, ["archive"]);
        assert_eq!(parsed.concurrency, Some(8));
        assert_eq!(parsed.include_pub_cache, Some(true));
    }

    #[test]
    fn an_empty_config_is_valid() {
        let parsed: FileConfig = toml::from_str("").unwrap();
        assert!(parsed.roots.is_empty());
        assert_eq!(parsed.concurrency, None);
    }

    #[test]
    fn rejects_unknown_keys_so_typos_surface() {
        assert!(toml::from_str::<FileConfig>("rootz = []").is_err());
    }

    #[test]
    fn expands_a_leading_tilde() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand_tilde("~/Projects"), home.join("Projects"));
        assert_eq!(expand_tilde("/abs/path"), PathBuf::from("/abs/path"));
    }

    #[test]
    fn guesses_the_parent_when_no_roots_are_configured() {
        let (roots, guessed) = resolve_usage_roots(&[], Path::new("/Users/x/Projects/Personal"));

        assert_eq!(roots, [PathBuf::from("/Users/x/Projects")]);
        assert!(guessed, "the UI must warn when roots were guessed");
    }

    #[test]
    fn uses_configured_roots_verbatim() {
        let (roots, guessed) =
            resolve_usage_roots(&["/work".to_string()], Path::new("/Users/x/Personal"));

        assert_eq!(roots, [PathBuf::from("/work")]);
        assert!(!guessed);
    }

    #[test]
    fn parses_human_sizes_correctly() {
        assert_eq!(parse_size("1024").unwrap(), 1024);
        assert_eq!(parse_size("1024B").unwrap(), 1024);
        assert_eq!(parse_size("500K").unwrap(), 500 * 1024);
        assert_eq!(parse_size("100M").unwrap(), 100 * 1024 * 1024);
        assert_eq!(
            parse_size("1.5G").unwrap(),
            (1.5 * 1024.0 * 1024.0 * 1024.0) as u64
        );
        assert_eq!(parse_size("2T").unwrap(), 2 * 1024 * 1024 * 1024 * 1024);

        assert!(parse_size("").is_err());
        assert!(parse_size("invalid").is_err());
        assert!(parse_size("-100M").is_err());
        assert!(parse_size("100XYZ").is_err());
    }

    #[test]
    fn parses_extended_config_options() {
        let parsed: FileConfig = toml::from_str(
            r#"
            include_xcode_archives = true
            flutter_bin = "/custom/bin/flutter"
            min_size = "50M"
            "#,
        )
        .unwrap();

        assert_eq!(parsed.include_xcode_archives, Some(true));
        assert_eq!(parsed.flutter_bin, Some("/custom/bin/flutter".into()));
        assert_eq!(parsed.min_size, Some("50M".into()));
    }
}
