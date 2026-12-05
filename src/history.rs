//! What the last scan of a folder found, to show what grew since.
//!
//! After each scan, the files and folders of 1 MB or more are saved in
//! `%LOCALAPPDATA%\diskman\history` (`~/Library/Application Support/diskman/history`
//! on macOS), one file per scanned folder. The next
//! scan of the same folder compares with it.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::scan::Node;

/// Smaller ones aren't saved, to keep the file small.
pub const MIN: u64 = 1 << 20;
const HEADER: &str = "diskman history 1";

/// A saved file or folder, and what was in it.
#[derive(Debug, Default, PartialEq)]
pub struct Past {
    pub size: u64,
    pub children: HashMap<String, Past>,
}

pub struct History {
    pub when: SystemTime,
    pub root: Past,
}

impl History {
    /// The saved folder at `path` (names from the root).
    pub fn at(&self, path: &[String]) -> Option<&Past> {
        let mut past = &self.root;
        for name in path {
            past = past.children.get(name)?;
        }
        Some(past)
    }

    /// How much `node` changed, inside the folder `parent` at `path` from the
    /// root. None when too small to tell (under 1 MB then and now).
    pub fn change(&self, parent: Option<&Past>, node: &Node) -> Option<i64> {
        match parent.and_then(|p| p.children.get(&node.name)) {
            Some(past) => Some(node.size as i64 - past.size as i64),
            // Under 1 MB last time (or not there): it grew by about its size.
            None if node.size >= MIN => Some(node.size as i64),
            None => None,
        }
    }

    /// How much the folder at `path` changed.
    pub fn change_of(&self, path: &[String], node: &Node) -> Option<i64> {
        match path.split_last() {
            None => Some(node.size as i64 - self.root.size as i64),
            Some((_, parent)) => self.change(self.at(parent), node),
        }
    }
}

/// Where diskman keeps its files: `%LOCALAPPDATA%` on Windows,
/// `~/Library/Application Support` on macOS, `~/.local/share` elsewhere.
fn data_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        return std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    if cfg!(target_os = "macos") {
        Some(home.join("Library/Application Support"))
    } else {
        Some(std::env::var_os("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from))
    }
}

/// Where the history of the scans of `root` is kept.
fn file_for(root: &Path) -> Option<PathBuf> {
    let base = data_dir()?;
    // The same folder given as "." or "Projects": one history. Not on Windows,
    // where it would add \\?\ and rename the histories already saved.
    let root = if cfg!(windows) { root.to_path_buf() } else { fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf()) };
    let name: String = root
        .display()
        .to_string()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '.' { c } else { '_' })
        .collect();
    Some(base.join("diskman").join("history").join(format!("{name}.txt")))
}

pub fn load(root: &Path) -> Option<History> {
    read(&fs::read_to_string(file_for(root)?).ok()?)
}

/// Save what the scan found, in the background.
pub fn save(root: &Path, node: &Node, now: SystemTime) {
    let Some(file) = file_for(root) else { return };
    let text = write(node, now);
    std::thread::spawn(move || -> io::Result<()> {
        fs::create_dir_all(file.parent().expect("a folder"))?;
        // Written next to it first, so a crash never leaves half a file.
        let part = file.with_extension("part");
        fs::write(&part, text)?;
        fs::rename(&part, &file)
    });
}

/// One line per file or folder of 1 MB or more: "depth size name", parents first.
fn write(root: &Node, now: SystemTime) -> String {
    fn add(node: &Node, depth: usize, out: &mut String) {
        use std::fmt::Write;
        let _ = writeln!(out, "{depth} {} {}", node.size, node.name);
        for child in node.children.iter().filter(|c| c.size >= MIN) {
            add(child, depth + 1, out);
        }
    }
    let secs = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut out = format!("{HEADER}\n{secs}\n");
    add(root, 0, &mut out);
    out
}

fn read(text: &str) -> Option<History> {
    let mut lines = text.lines();
    if lines.next()? != HEADER {
        return None;
    }
    let when = UNIX_EPOCH + Duration::from_secs(lines.next()?.parse().ok()?);
    // The folders open on the way down: (name, what's in it).
    let mut open: Vec<(String, Past)> = Vec::new();
    let close = |open: &mut Vec<(String, Past)>| {
        let (name, past) = open.pop().expect("a folder open");
        open.last_mut().expect("a parent").1.children.insert(name, past);
    };
    for line in lines {
        let mut parts = line.splitn(3, ' ');
        let depth: usize = parts.next()?.parse().ok()?;
        let size = parts.next()?.parse().ok()?;
        let name = parts.next().unwrap_or_default().to_owned();
        if depth > open.len() || (depth == 0 && !open.is_empty()) {
            return None;
        }
        while open.len() > depth {
            close(&mut open);
        }
        open.push((name, Past { size, children: HashMap::new() }));
    }
    while open.len() > 1 {
        close(&mut open);
    }
    let (_, root) = open.pop()?;
    Some(History { when, root })
}

/// What a made-up earlier scan found, for the README's demo GIF.
#[cfg(feature = "demo")]
pub fn demo(node: &Node, when: SystemTime) -> History {
    read(&write(node, when)).expect("a history just written")
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;

    fn tree(games: u64) -> Node {
        Node::dir(
            r"C:\".into(),
            vec![
                Node::dir("Games".into(), vec![Node::file("big.pak".into(), games), Node::file("tiny.txt".into(), 10)]),
                Node::file("small".into(), 1000),
                Node::file("pagefile sys".into(), 8 * MB),
            ],
        )
    }

    #[test]
    fn saved_and_read_back() {
        let when = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let text = write(&tree(100 * MB), when);
        assert!(!text.contains("tiny.txt"), "under 1 MB isn't saved");
        let history = read(&text).unwrap();
        assert_eq!(history.when, when);
        assert_eq!(history.root.size, 108 * MB + 1010);
        assert_eq!(history.at(&["Games".into()]).unwrap().children["big.pak"].size, 100 * MB);
        assert_eq!(history.root.children["pagefile sys"].size, 8 * MB);
        assert!(read("not a history").is_none());
    }

    #[test]
    fn what_changed() {
        let history = read(&write(&tree(100 * MB), SystemTime::now())).unwrap();
        let now = tree(130 * MB);
        assert_eq!(history.change_of(&[], &now), Some(30 * MB as i64));
        let games = &now.children[0];
        assert_eq!(history.change_of(&["Games".into()], games), Some(30 * MB as i64));
        let parent = history.at(&["Games".into()]);
        assert_eq!(history.change(parent, &games.children[0]), Some(30 * MB as i64));
        // Too small to tell.
        assert_eq!(history.change(parent, &games.children[1]), None);
        // New, and 1 MB or more: grew by its size.
        assert_eq!(history.change(parent, &Node::file("new.iso".into(), 5 * MB)), Some(5 * MB as i64));
    }
}
