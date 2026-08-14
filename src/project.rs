use std::path::{Path, PathBuf};

/// A Flutter package found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Directory name, used as the display label.
    pub name: String,
    pub path: PathBuf,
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
            uses_fvm: uses_fvm(&path),
            name,
            path,
        }
    }
}

fn uses_fvm(dir: &Path) -> bool {
    dir.join(".fvmrc").is_file() || dir.join(".fvm").is_dir()
}
