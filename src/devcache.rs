//! Developer caches: what package managers download and builds make, which
//! they make again when needed.
//!
//! Two sorts: the package managers' own caches in the user's folder, and the
//! build folders of projects (node_modules, target...) found in the last scan.
//! A project's build folder starts ticked only if the project wasn't touched
//! in 90 days. Folders of installed programs and apps are never listed: their
//! node_modules is part of the program.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::cleanup::{Action, Target};
use crate::programs;
use crate::scan::Node;

/// A project not touched in this many days is old: its build folder starts ticked.
pub const OLD_DAYS: u64 = 90;

/// The package managers' caches: (label, folder, ticked when the screen opens).
/// Stores that offline builds rely on (Maven, NuGet packages, Go modules)
/// start unticked.
pub fn caches() -> Vec<Target> {
    known_caches()
        .into_iter()
        .filter(|(_, path, _)| path.is_dir())
        .map(|(label, path, safe)| Target { label: label.into(), path, action: Action::Empty, safe })
        .collect()
}

#[cfg(windows)]
fn known_caches() -> Vec<(&'static str, PathBuf, bool)> {
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let (Some(local), Some(home)) = (env("LOCALAPPDATA"), env("USERPROFILE")) else { return Vec::new() };
    vec![
        ("npm cache", local.join("npm-cache"), true),
        ("Yarn cache", local.join(r"Yarn\Cache"), true),
        ("pip cache", local.join(r"pip\Cache"), true),
        ("uv cache", local.join(r"uv\cache"), true),
        ("Cargo downloaded crates", home.join(r".cargo\registry\cache"), true),
        ("Cargo unpacked crates", home.join(r".cargo\registry\src"), true),
        ("Gradle cache", home.join(r".gradle\caches"), true),
        ("NuGet download cache", local.join(r"NuGet\v3-cache"), true),
        ("Go build cache", local.join("go-build"), true),
        ("Maven packages (downloaded again at the next build)", home.join(r".m2\repository"), false),
        ("NuGet packages (restored again at the next build)", home.join(r".nuget\packages"), false),
        ("Go modules (downloaded again at the next build)", home.join(r"go\pkg\mod"), false),
        ("Composer cache", local.join(r"Composer\cache"), true),
    ]
}

/// The same tools keep their caches in ~/Library/Caches or in dot folders.
#[cfg(not(windows))]
fn known_caches() -> Vec<(&'static str, PathBuf, bool)> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else { return Vec::new() };
    let caches = home.join("Library/Caches");
    vec![
        ("npm cache", home.join(".npm/_cacache"), true),
        ("Yarn cache", caches.join("Yarn"), true),
        ("pip cache", caches.join("pip"), true),
        ("uv cache", home.join(".cache/uv"), true),
        ("Cargo downloaded crates", home.join(".cargo/registry/cache"), true),
        ("Cargo unpacked crates", home.join(".cargo/registry/src"), true),
        ("Gradle cache", home.join(".gradle/caches"), true),
        ("NuGet download cache", home.join(".local/share/NuGet/http-cache"), true),
        ("Go build cache", caches.join("go-build"), true),
        ("Homebrew downloads", caches.join("Homebrew"), true),
        ("CocoaPods cache", caches.join("CocoaPods"), true),
        ("Xcode builds (DerivedData)", home.join("Library/Developer/Xcode/DerivedData"), true),
        ("Maven packages (downloaded again at the next build)", home.join(".m2/repository"), false),
        ("NuGet packages (restored again at the next build)", home.join(".nuget/packages"), false),
        ("Go modules (downloaded again at the next build)", home.join("go/pkg/mod"), false),
        ("Composer cache", caches.join("composer"), true),
    ]
}

/// A build folder found: its target, and its size and files from the scan.
pub struct Found {
    pub target: Target,
    pub size: u64,
    pub files: u64,
}

/// What a build folder is, from its name and what's next to it.
fn build_folder(name: &str, project: &Node, folder: &Node) -> Option<&'static str> {
    let has = |file: &str| project.children.iter().any(|c| c.name.eq_ignore_ascii_case(file));
    let has_ext = |ext: &str| {
        project.children.iter().any(|c| !c.is_dir && c.name.rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case(ext)))
    };
    // A real project, not an app shipping its node_modules: a lock file or git.
    let node_project = has("package.json")
        && ["package-lock.json", "yarn.lock", "pnpm-lock.yaml", "bun.lockb", "bun.lock", ".git"].iter().any(|f| has(f));
    let dotnet = has_ext("csproj") || has_ext("fsproj") || has_ext("vbproj");
    match name.to_ascii_lowercase().as_str() {
        "node_modules" if node_project => Some("Node.js packages"),
        ".next" if node_project => Some("Next.js build"),
        ".parcel-cache" | ".turbo" | ".angular" if node_project => Some("JavaScript build cache"),
        "target" if has("Cargo.toml") => Some("Rust build"),
        "target" if has("pom.xml") => Some("Maven build"),
        "build" | ".gradle" if has("build.gradle") || has("build.gradle.kts") || has("settings.gradle") || has("settings.gradle.kts") => {
            Some("Gradle build")
        }
        "bin" | "obj" if dotnet => Some(".NET build"),
        ".venv" | "venv" if folder.children.iter().any(|c| c.name.eq_ignore_ascii_case("pyvenv.cfg")) => {
            Some("Python virtual environment")
        }
        _ => None,
    }
}

/// Folders where node_modules and the like belong to installed programs, or
/// that hold tools rather than projects: never looked into.
fn skipped(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with('.')
        || lower.starts_with('$')
        // A macOS app: its node_modules is part of it.
        || lower.ends_with(".app")
        || ["appdata", "program files", "program files (x86)", "programdata", "windows", "scoop", "node_modules", "steamapps"]
            .contains(&lower.as_str())
        // Apps' own files on macOS. Only there: on Windows "Library" can be a projects folder.
        || (cfg!(target_os = "macos") && ["library", "applications", "system"].contains(&lower.as_str()))
}

/// The build folders in the scanned folder `root` (at `root_path` on the disk).
pub fn find(root_path: &Path, root: &Node, now: SystemTime) -> Vec<Found> {
    fn walk(node: &Node, path: &Path, now: SystemTime, out: &mut Vec<Found>) {
        for child in node.children.iter().filter(|c| c.is_dir) {
            let child_path = path.join(&child.name);
            if let Some(what) = build_folder(&child.name, node, child) {
                if child.size > 0 {
                    let days = last_change(path, &child_path).map(|t| programs::days_between(t, now));
                    let old = days.is_some_and(|d| d >= OLD_DAYS);
                    let when = days.map_or_else(String::new, |d| match d {
                        0 => ", touched today".into(),
                        1 => ", touched yesterday".into(),
                        d => format!(", not touched in {d} days"),
                    });
                    // Python environments hold what was installed by hand: never ticked first.
                    let safe = old && what != "Python virtual environment";
                    out.push(Found {
                        target: Target { label: format!("{what}{when}"), path: child_path, action: Action::Remove, safe },
                        size: child.size,
                        files: child.files,
                    });
                }
                continue;
            }
            if !skipped(&child.name) {
                walk(child, &child_path, now, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root_path, now, &mut out);
    out.sort_by_key(|f| std::cmp::Reverse(f.size));
    out
}

/// When the project was last worked on: the newest of the project folder and
/// its build folder (both change when files come and go in them).
fn last_change(project: &Path, build: &Path) -> Option<SystemTime> {
    [project, build].iter().filter_map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()).max()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str, children: Vec<Node>) -> Node {
        Node::dir(name.into(), children)
    }

    fn file(name: &str) -> Node {
        Node::file(name.into(), 10)
    }

    #[test]
    fn finds_build_folders_of_projects_only() {
        let root = dir(
            "root",
            vec![
                dir("web", vec![file("package.json"), file("package-lock.json"), dir("node_modules", vec![file("x.js")])]),
                // An app shipping its packages: no lock file, no git.
                dir("SomeApp", vec![dir("resources", vec![file("package.json"), dir("node_modules", vec![file("y.js")])])]),
                dir("tool", vec![file("Cargo.toml"), dir("target", vec![file("tool.exe")]), dir("src", vec![file("main.rs")])]),
                // "target" without Cargo.toml or pom.xml: not a build.
                dir("photos", vec![dir("target", vec![file("a.jpg")])]),
                dir("AppData", vec![dir("ext", vec![file("package.json"), file("yarn.lock"), dir("node_modules", vec![file("z.js")])])]),
                dir("api", vec![file("Api.csproj"), dir("bin", vec![file("Api.dll")]), dir("obj", vec![file("a")])]),
                dir("ml", vec![dir(".venv", vec![file("pyvenv.cfg")])]),
            ],
        );
        let base = Path::new("Z:\\nowhere");
        let found = find(base, &root, SystemTime::now());
        let mut paths: Vec<PathBuf> = found.iter().map(|f| f.target.path.clone()).collect();
        paths.sort();
        // Built with join: \ on Windows, / elsewhere.
        let expected: Vec<PathBuf> =
            ["api/bin", "api/obj", "ml/.venv", "tool/target", "web/node_modules"].iter().map(|p| base.join(p.split('/').collect::<PathBuf>())).collect();
        assert_eq!(paths, expected);
        // Not on the disk, so the age is unknown: not ticked.
        assert!(found.iter().all(|f| !f.target.safe));
        assert!(found.iter().all(|f| f.target.action == Action::Remove));
    }
}
