use std::path::PathBuf;

use serde::Serialize;

/// How a target is reclaimed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// `flutter clean` in the target's directory, preferring fvm when pinned.
    FlutterClean { uses_fvm: bool },
    /// `fvm remove <version>`.
    FvmRemove { version: String },
    /// An official cleanup command run in the given directory.
    Command {
        program: String,
        args: Vec<String>,
        cwd: PathBuf,
    },
    /// Direct removal, gated by [`crate::safety`].
    Delete,
}

/// Whether a target may be selected.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", content = "detail", rename_all = "snake_case")]
pub enum Safety {
    Safe,
    /// Something still depends on this; selection is refused.
    InUse(String),
    /// Reclaimable, but only when the named flag is set.
    OptIn(&'static str),
}

impl Safety {
    pub fn selectable(&self) -> bool {
        matches!(self, Safety::Safe)
    }
}

/// Size of a target, filled in by the background sizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "bytes", rename_all = "snake_case")]
pub enum SizeState {
    Pending,
    Known(u64),
    Failed,
}

impl SizeState {
    pub fn bytes(&self) -> u64 {
        match self {
            SizeState::Known(b) => *b,
            _ => 0,
        }
    }
}

/// Where a target came from, used to group and colour the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Project,
    Orphan,
    Global,
}

/// A reclaimable thing on disk.
#[derive(Debug, Clone, Serialize)]
pub struct Target {
    /// Group heading, e.g. a project name or "Xcode DerivedData".
    pub group: String,
    /// Row label within the group, e.g. "ios/Pods".
    pub label: String,
    /// Directory the action operates on.
    pub path: PathBuf,
    /// Paths measured to produce this target's size.
    pub size_paths: Vec<PathBuf>,
    pub action: Action,
    pub safety: Safety,
    pub scope: Scope,
    pub size: SizeState,
    /// Preselected when the UI opens, used for obviously dead artifacts.
    pub default_selected: bool,
}

impl Target {
    pub fn new(
        group: impl Into<String>,
        label: impl Into<String>,
        path: PathBuf,
        action: Action,
        scope: Scope,
    ) -> Self {
        Self {
            group: group.into(),
            label: label.into(),
            size_paths: vec![path.clone()],
            path,
            action,
            safety: Safety::Safe,
            scope,
            size: SizeState::Pending,
            default_selected: false,
        }
    }

    pub fn with_size_paths(mut self, paths: Vec<PathBuf>) -> Self {
        self.size_paths = paths;
        self
    }

    pub fn with_safety(mut self, safety: Safety) -> Self {
        self.safety = safety;
        self
    }

    pub fn preselected(mut self) -> Self {
        self.default_selected = true;
        self
    }
}

/// Renders a byte count the way `du -h` would.
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "K", "M", "G", "T"];
    let mut value = bytes as f64;
    let mut unit = 0;

    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    if unit == 0 {
        format!("{bytes} B")
    } else if value >= 10.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes_like_du() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(999), "999 B");
        assert_eq!(human_bytes(1024), "1.0 K");
        assert_eq!(human_bytes(15 * 1024), "15 K");
        assert_eq!(human_bytes(1536 * 1024), "1.5 M");
        assert_eq!(human_bytes(42 * 1024 * 1024 * 1024), "42 G");
    }

    #[test]
    fn only_safe_targets_are_selectable() {
        assert!(Safety::Safe.selectable());
        assert!(!Safety::InUse("pinned".into()).selectable());
        assert!(!Safety::OptIn("--include-pub-cache").selectable());
    }

    #[test]
    fn unknown_sizes_count_as_zero() {
        assert_eq!(SizeState::Pending.bytes(), 0);
        assert_eq!(SizeState::Failed.bytes(), 0);
        assert_eq!(SizeState::Known(7).bytes(), 7);
    }
}
