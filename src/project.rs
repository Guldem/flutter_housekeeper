use std::path::{Path, PathBuf};

/// A Flutter package found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Directory name, used as the display label.
    pub name: String,
    pub path: PathBuf,
    /// True when build artifacts are present and there is something to reclaim.
    pub dirty: bool,
    /// True when the project pins its SDK with fvm.
    pub uses_fvm: bool,
}

impl Project {
    pub fn new(path: PathBuf) -> Self {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());

        Self {
            dirty: has_artifacts(&path),
            uses_fvm: uses_fvm(&path),
            name,
            path,
        }
    }

    /// Path shown in the UI, relative to the scan root when possible.
    pub fn display_path(&self, root: &Path) -> String {
        self.path
            .strip_prefix(root)
            .unwrap_or(&self.path)
            .display()
            .to_string()
    }
}

fn has_artifacts(dir: &Path) -> bool {
    dir.join("build").is_dir() || dir.join(".dart_tool").is_dir()
}

fn uses_fvm(dir: &Path) -> bool {
    dir.join(".fvmrc").is_file() || dir.join(".fvm").is_dir()
}
