use std::path::{Path, PathBuf};

/// Directory names we are willing to delete inside a scan root.
const ALLOWED_NAMES: &[&str] = &[
    "build",
    ".dart_tool",
    "Pods",
    ".symlinks",
    ".gradle",
    ".cxx",
    "ephemeral",
];

/// Why a deletion was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    NotFound,
    NotADirectory,
    Symlink,
    TooShallow,
    HomeOrRoot,
    OutsideRoots,
    NameNotAllowed(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::NotFound => write!(f, "path no longer exists"),
            Refusal::NotADirectory => write!(f, "not a directory"),
            Refusal::Symlink => write!(f, "refusing to follow a symlink"),
            Refusal::TooShallow => write!(f, "path is dangerously shallow"),
            Refusal::HomeOrRoot => write!(f, "refusing to delete a home or volume root"),
            Refusal::OutsideRoots => write!(f, "outside every permitted root"),
            Refusal::NameNotAllowed(name) => {
                write!(f, "`{name}` is not a known artifact directory")
            }
        }
    }
}

/// The roots under which deletion is permitted. Anything else is refused,
/// regardless of how a target was constructed.
#[derive(Debug, Clone, Default)]
pub struct Guard {
    /// Roots that were scanned for projects. Allowlisted names only.
    pub scan_roots: Vec<PathBuf>,
    /// Containers whose immediate children are disposable by construction.
    pub container_roots: Vec<PathBuf>,
    /// Individual directories that may be removed whole.
    pub exact_paths: Vec<PathBuf>,
}

impl Guard {
    pub fn with_scan_root(mut self, root: impl Into<PathBuf>) -> Self {
        self.scan_roots.push(root.into());
        self
    }

    pub fn with_container(mut self, root: impl Into<PathBuf>) -> Self {
        self.container_roots.push(root.into());
        self
    }

    pub fn with_exact(mut self, path: impl Into<PathBuf>) -> Self {
        self.exact_paths.push(path.into());
        self
    }

    /// Decides whether `path` may be deleted. Called immediately before every
    /// direct removal, never cached.
    pub fn check(&self, path: &Path) -> Result<PathBuf, Refusal> {
        let meta = std::fs::symlink_metadata(path).map_err(|_| Refusal::NotFound)?;

        if meta.file_type().is_symlink() {
            return Err(Refusal::Symlink);
        }
        if !meta.is_dir() {
            return Err(Refusal::NotADirectory);
        }

        // Canonicalize only after the symlink check, so a symlinked target
        // cannot smuggle us outside the roots.
        let real = path.canonicalize().map_err(|_| Refusal::NotFound)?;

        if is_home_or_root(&real) {
            return Err(Refusal::HomeOrRoot);
        }
        if real.components().count() < 4 {
            return Err(Refusal::TooShallow);
        }

        if self.exact_paths.iter().any(|p| canon_eq(p, &real)) {
            return Ok(real);
        }

        if let Some(parent) = real.parent()
            && self.container_roots.iter().any(|c| canon_eq(c, parent))
        {
            return Ok(real);
        }

        let inside_scan_root = self.scan_roots.iter().any(|r| {
            r.canonicalize()
                .map(|r| real.starts_with(r))
                .unwrap_or(false)
        });

        if !inside_scan_root {
            return Err(Refusal::OutsideRoots);
        }

        let name = real
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();

        if ALLOWED_NAMES.contains(&name.as_str()) {
            Ok(real)
        } else {
            Err(Refusal::NameNotAllowed(name))
        }
    }
}

pub fn canon_eq(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn is_home_or_root(path: &Path) -> bool {
    if path.parent().is_none() {
        return true;
    }
    if let Some(home) = dirs::home_dir()
        && canon_eq(&home, path)
    {
        return true;
    }
    // /Users/<name> and /Volumes/<name> are two components deep.
    matches!(path.components().count(), 0..=2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn dir(root: &Path, rel: &str) -> PathBuf {
        let p = root.join(rel);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn accepts_an_allowlisted_dir_inside_the_scan_root() {
        let tmp = TempDir::new().unwrap();
        let build = dir(tmp.path(), "app/build");
        let guard = Guard::default().with_scan_root(tmp.path());

        assert!(guard.check(&build).is_ok());
    }

    #[test]
    fn refuses_an_unknown_name_inside_the_scan_root() {
        let tmp = TempDir::new().unwrap();
        let src = dir(tmp.path(), "app/src");
        let guard = Guard::default().with_scan_root(tmp.path());

        assert_eq!(
            guard.check(&src),
            Err(Refusal::NameNotAllowed("src".into()))
        );
    }

    #[test]
    fn refuses_an_allowlisted_name_outside_every_root() {
        let tmp = TempDir::new().unwrap();
        let other = TempDir::new().unwrap();
        let build = dir(other.path(), "elsewhere/build");
        let guard = Guard::default().with_scan_root(tmp.path());

        assert_eq!(guard.check(&build), Err(Refusal::OutsideRoots));
    }

    #[test]
    fn refuses_symlinks_even_when_they_point_somewhere_allowed() {
        let tmp = TempDir::new().unwrap();
        let real = dir(tmp.path(), "app/build");
        let link = tmp.path().join("app/build_link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let guard = Guard::default().with_scan_root(tmp.path());

        assert_eq!(guard.check(&link), Err(Refusal::Symlink));
    }

    #[test]
    fn refuses_files() {
        let tmp = TempDir::new().unwrap();
        let file = tmp.path().join("build");
        fs::write(&file, "x").unwrap();
        let guard = Guard::default().with_scan_root(tmp.path());

        assert_eq!(guard.check(&file), Err(Refusal::NotADirectory));
    }

    #[test]
    fn refuses_missing_paths() {
        let tmp = TempDir::new().unwrap();
        let guard = Guard::default().with_scan_root(tmp.path());

        assert_eq!(
            guard.check(&tmp.path().join("nope")),
            Err(Refusal::NotFound)
        );
    }

    #[test]
    fn refuses_the_home_directory() {
        let home = dirs::home_dir().unwrap();
        let guard = Guard::default().with_scan_root(&home).with_exact(&home);

        assert_eq!(guard.check(&home), Err(Refusal::HomeOrRoot));
    }

    #[test]
    fn refuses_the_volume_root() {
        let guard = Guard::default().with_scan_root("/").with_exact("/");

        assert!(matches!(
            guard.check(Path::new("/")),
            Err(Refusal::TooShallow) | Err(Refusal::HomeOrRoot)
        ));
    }

    #[test]
    fn accepts_any_immediate_child_of_a_container_root() {
        let tmp = TempDir::new().unwrap();
        let container = dir(tmp.path(), "DerivedData");
        let entry = dir(&container, "Runner-abcdef");
        let guard = Guard::default().with_container(&container);

        assert!(guard.check(&entry).is_ok(), "arbitrary names are fine here");
    }

    #[test]
    fn refuses_a_grandchild_of_a_container_root() {
        let tmp = TempDir::new().unwrap();
        let container = dir(tmp.path(), "DerivedData");
        let deep = dir(&container, "Runner-abcdef/Build");
        let guard = Guard::default().with_container(&container);

        assert_eq!(guard.check(&deep), Err(Refusal::OutsideRoots));
    }

    #[test]
    fn accepts_an_exact_path() {
        let tmp = TempDir::new().unwrap();
        let cache = dir(tmp.path(), "some/swiftpm");
        let guard = Guard::default().with_exact(&cache);

        assert!(guard.check(&cache).is_ok());
    }
}
