//! Duplicate files: files of 1 MB or more with the same content.
//!
//! Only files of the same size can be the same, so those are compared: first
//! a hash of their start, then of all of it. Hard links (one file under two
//! names) aren't copies, so they're left out: deleting one frees nothing.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver};

use rayon::prelude::*;
use ratatui::widgets::TableState;

use crate::scan::{Node, Progress};
use crate::types::FileRef;

pub const MIN_SIZE: u64 = 1 << 20;
/// How much of the start is read first: most files that differ, differ there.
const START: usize = 64 * 1024;

pub struct Copy {
    pub file: FileRef,
    pub ticked: bool,
}

/// Files with the same content.
pub struct Group {
    pub size: u64,
    pub copies: Vec<Copy>,
}

impl Group {
    /// Programs or libraries (.exe, .dll...): each copy may be needed where
    /// it is, so they're never ticked for you.
    pub fn programs(&self) -> bool {
        self.copies.first().is_some_and(|c| crate::types::is_program(&c.file.name))
    }

    /// What deleting all copies but one frees.
    pub fn extra(&self) -> u64 {
        self.size * (self.copies.len() as u64).saturating_sub(1)
    }
}

/// A line on the screen: a group, or one of its copies.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Line {
    Group(usize),
    Copy(usize, usize),
}

pub struct Dupes {
    /// The folder searched, as names from the root.
    pub base: Vec<String>,
    pub groups: Vec<Group>,
    pub lines: Vec<Line>,
    pub state: TableState,
    /// Files compared and bytes read, while searching.
    pub progress: Arc<Progress>,
    /// Files of the same size as another: those compared.
    pub candidates: u64,
    rx: Option<Receiver<Vec<Group>>>,
}

impl Dupes {
    /// Look for duplicates in the folder `node`, at `base` from the root,
    /// which is `root_path` on the disk.
    pub fn start(root_path: &Path, node: &Node, base: Vec<String>) -> Self {
        let mut by_size: HashMap<u64, Vec<FileRef>> = HashMap::new();
        collect(node, &mut base.clone(), &mut by_size);
        let same_size: Vec<(u64, Vec<FileRef>)> = by_size.into_iter().filter(|(_, files)| files.len() > 1).collect();
        let candidates = same_size.iter().map(|(_, f)| f.len() as u64).sum();
        let progress = Arc::new(Progress::default());
        let (tx, rx) = mpsc::channel();
        let shared = progress.clone();
        let root_path = root_path.to_owned();
        std::thread::spawn(move || {
            let mut groups: Vec<Group> =
                same_size.into_par_iter().flat_map_iter(|(size, files)| same_content(&root_path, size, files, &shared)).collect();
            groups.sort_by(|a, b| b.extra().cmp(&a.extra()).then_with(|| a.copies[0].file.name.cmp(&b.copies[0].file.name)));
            let _ = tx.send(groups);
        });
        Dupes {
            base,
            groups: Vec::new(),
            lines: Vec::new(),
            state: TableState::default().with_selected(Some(0)),
            progress,
            candidates,
            rx: Some(rx),
        }
    }

    pub fn searching(&self) -> bool {
        self.rx.is_some()
    }

    pub fn poll(&mut self) {
        if let Some(rx) = &self.rx
            && let Ok(groups) = rx.try_recv()
        {
            self.rx = None;
            self.groups = groups;
            self.relist();
        }
    }

    fn relist(&mut self) {
        self.groups.retain(|g| g.copies.len() > 1);
        self.lines.clear();
        for (g, group) in self.groups.iter().enumerate() {
            self.lines.push(Line::Group(g));
            self.lines.extend((0..group.copies.len()).map(|c| Line::Copy(g, c)));
        }
        let last = self.lines.len().saturating_sub(1);
        self.state.select(Some(self.state.selected().unwrap_or(0).min(last)));
    }

    /// What freeing every group down to one copy would give.
    pub fn extra(&self) -> u64 {
        self.groups.iter().map(Group::extra).sum()
    }

    pub fn ticked(&self) -> impl Iterator<Item = &FileRef> {
        self.groups.iter().flat_map(|g| g.copies.iter().filter(|c| c.ticked).map(|c| &c.file))
    }

    pub fn ticked_size(&self) -> u64 {
        self.ticked().map(|f| f.size).sum()
    }

    pub fn selected(&self) -> Option<Line> {
        self.lines.get(self.state.selected()?).copied()
    }

    pub fn selected_file(&self) -> Option<&FileRef> {
        match self.selected()? {
            Line::Copy(g, c) => Some(&self.groups[g].copies[c].file),
            Line::Group(g) => Some(&self.groups[g].copies[0].file),
        }
    }

    /// Tick or untick the selected copy. One copy of each file always stays.
    pub fn toggle(&mut self) -> Result<(), &'static str> {
        let Some(Line::Copy(g, c)) = self.selected() else { return Err("Select a copy to tick (one line down)") };
        let group = &mut self.groups[g];
        let others_left = group.copies.iter().enumerate().any(|(i, copy)| i != c && !copy.ticked);
        let copy = &mut group.copies[c];
        if !copy.ticked && !others_left {
            return Err("One copy has to stay: untick another one first");
        }
        copy.ticked = !copy.ticked;
        Ok(())
    }

    /// Tick every copy but the first of each group, or untick all if that's
    /// done. Programs and libraries are left alone.
    pub fn tick_all_but_one(&mut self) {
        let done = self
            .groups
            .iter()
            .filter(|g| !g.programs())
            .all(|g| g.copies.iter().enumerate().all(|(i, c)| c.ticked == (i > 0)));
        for group in self.groups.iter_mut().filter(|g| !g.programs()) {
            for (i, copy) in group.copies.iter_mut().enumerate() {
                copy.ticked = !done && i > 0;
            }
        }
    }

    /// Take out the files deleted.
    pub fn remove(&mut self, gone: &[(Vec<String>, String)]) {
        for group in &mut self.groups {
            group.copies.retain(|c| !gone.iter().any(|(folder, name)| &c.file.folder == folder && &c.file.name == name));
        }
        self.relist();
    }
}

impl Drop for Dupes {
    fn drop(&mut self) {
        self.progress.cancel.store(true, Ordering::Relaxed);
    }
}

fn collect(node: &Node, folder: &mut Vec<String>, by_size: &mut HashMap<u64, Vec<FileRef>>) {
    for child in &node.children {
        if child.is_dir {
            folder.push(child.name.clone());
            collect(child, folder, by_size);
            folder.pop();
        } else if child.size >= MIN_SIZE {
            by_size.entry(child.size).or_default().push(FileRef { size: child.size, folder: folder.clone(), name: child.name.clone() });
        }
    }
}

pub fn full_path(root_path: &Path, file: &FileRef) -> PathBuf {
    let mut path = root_path.to_owned();
    path.extend(&file.folder);
    path.push(&file.name);
    path
}

/// Split files of the same size into groups with the same content.
fn same_content(root_path: &Path, size: u64, files: Vec<FileRef>, progress: &Progress) -> Vec<Group> {
    // One file under two names isn't a copy.
    let mut seen = Vec::new();
    let mut files: Vec<(FileRef, PathBuf)> = files
        .into_iter()
        .filter_map(|file| {
            let path = full_path(root_path, &file);
            let id = identity(&path)?;
            if seen.contains(&id) {
                return None;
            }
            seen.push(id);
            Some((file, path))
        })
        .collect();
    files.sort_by(|a, b| a.1.cmp(&b.1));

    let mut groups = vec![files];
    for whole in [false, true] {
        if whole && size <= START as u64 {
            break; // the start was all of it
        }
        let mut next = Vec::new();
        for group in groups.into_iter().filter(|g| g.len() > 1) {
            let mut by_hash: HashMap<[u8; 32], Vec<(FileRef, PathBuf)>> = HashMap::new();
            for (file, path) in group {
                if progress.cancel.load(Ordering::Relaxed) {
                    return Vec::new();
                }
                if !whole {
                    progress.files.fetch_add(1, Ordering::Relaxed);
                }
                if let Ok(hash) = hash(&path, whole, progress) {
                    by_hash.entry(hash).or_default().push((file, path));
                }
            }
            next.extend(by_hash.into_values());
        }
        groups = next;
    }
    groups
        .into_iter()
        .filter(|g| g.len() > 1)
        .map(|g| {
            let mut copies: Vec<Copy> = g.into_iter().map(|(file, _)| Copy { file, ticked: false }).collect();
            keeper_first(&mut copies);
            Group { size, copies }
        })
        .collect()
}

/// The copy to keep first: the one whose name doesn't look like a copy
/// ("photo - Copy.jpg", "photo (1).jpg"), then the shortest name and path.
fn keeper_first(copies: &mut [Copy]) {
    fn looks_like_copy(name: &str) -> bool {
        let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem).to_lowercase();
        let numbered = stem
            .strip_suffix(')')
            .and_then(|s| s.rsplit_once(" ("))
            .is_some_and(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        numbered || stem.ends_with(" - copy") || stem.ends_with(" copy") || stem.starts_with("copy of ")
    }
    copies.sort_by_cached_key(|c| {
        (looks_like_copy(&c.file.name), c.file.name.len(), c.file.folder.len(), c.file.folder.clone(), c.file.name.clone())
    });
}

fn hash(path: &Path, whole: bool, progress: &Progress) -> io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    if !whole {
        let mut start = Vec::with_capacity(START);
        (&mut file).take(START as u64).read_to_end(&mut start)?;
        progress.bytes.fetch_add(start.len() as u64, Ordering::Relaxed);
        return Ok(*hasher.update(&start).finalize().as_bytes());
    }
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        if progress.cancel.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        progress.bytes.fetch_add(n as u64, Ordering::Relaxed);
        hasher.update(&buffer[..n]);
    }
    Ok(*hasher.finalize().as_bytes())
}

/// What tells files apart on the disk: the same for two names of one file.
#[cfg(windows)]
fn identity(path: &Path) -> Option<(u32, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
    let file = File::open(path).ok()?;
    // SAFETY: the handle is open for the call; the struct is the right size.
    unsafe {
        let mut info: BY_HANDLE_FILE_INFORMATION = std::mem::zeroed();
        if GetFileInformationByHandle(file.as_raw_handle(), &mut info) == 0 {
            return None;
        }
        Some((info.dwVolumeSerialNumber, (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow)))
    }
}

#[cfg(not(windows))]
fn identity(path: &Path) -> Option<(u32, u64)> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.dev() as u32, meta.ino()))
}

#[cfg(feature = "demo")]
impl Dupes {
    /// Made-up groups, for the README's demo GIF.
    pub fn demo(base: Vec<String>, mut groups: Vec<Group>) -> Self {
        for group in &mut groups {
            keeper_first(&mut group.copies);
        }
        let mut dupes = Dupes {
            base,
            groups,
            lines: Vec::new(),
            state: TableState::default().with_selected(Some(0)),
            progress: Arc::default(),
            candidates: 0,
            rx: None,
        };
        dupes.relist();
        dupes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan;
    use std::fs;

    #[test]
    fn keeps_the_copy_with_the_original_name() {
        let copy = |folder: &str, name: &str| Copy { file: FileRef { size: 1, folder: vec![folder.into()], name: name.into() }, ticked: false };
        let mut copies = vec![copy("Desktop", "holiday - Copy.mp4"), copy("Backup", "Copy of holiday.mp4"), copy("Videos", "holiday.mp4")];
        keeper_first(&mut copies);
        assert_eq!(copies[0].file.name, "holiday.mp4");
        let mut copies = vec![copy("a", "drivers (1).zip"), copy("a", "drivers (2).zip"), copy("a", "drivers.zip")];
        keeper_first(&mut copies);
        assert_eq!(copies[0].file.name, "drivers.zip");
        // "(2024)" is part of the name, not a copy number... but still digits: shortest wins then.
        let mut copies = vec![copy("Films", "Film (2024).mkv"), copy("Old", "Film (2024) (1).mkv")];
        keeper_first(&mut copies);
        assert_eq!(copies[0].file.name, "Film (2024).mkv");
    }

    #[test]
    fn program_files_are_never_ticked_for_you() {
        let copy = |folder: &str, name: &str| Copy { file: FileRef { size: 5, folder: vec![folder.into()], name: name.into() }, ticked: false };
        let mut dupes = Dupes {
            base: Vec::new(),
            groups: vec![
                Group { size: 5, copies: vec![copy("app1", "Qt6Core.dll"), copy("app2", "Qt6Core.dll")] },
                Group { size: 5, copies: vec![copy("a", "film.mkv"), copy("b", "film.mkv")] },
            ],
            lines: Vec::new(),
            state: TableState::default(),
            progress: Arc::default(),
            candidates: 0,
            rx: None,
        };
        dupes.relist();
        assert!(dupes.groups[0].programs() && !dupes.groups[1].programs());
        dupes.tick_all_but_one();
        let ticked: Vec<&str> = dupes.ticked().map(|f| f.name.as_str()).collect();
        assert_eq!(ticked, ["film.mkv"]);
        dupes.tick_all_but_one();
        assert_eq!(dupes.ticked().count(), 0);
    }

    #[test]
    fn finds_copies_but_not_hard_links() {
        let dir = std::env::temp_dir().join(format!("diskman_dupes_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("a")).unwrap();
        let big: Vec<u8> = (0..2_000_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(dir.join("a/one.bin"), &big).unwrap();
        fs::write(dir.join("two.bin"), &big).unwrap();
        // Same size, same start, different end.
        let mut other = big.clone();
        *other.last_mut().unwrap() ^= 1;
        fs::write(dir.join("other.bin"), &other).unwrap();
        // A hard link to one.bin: not a copy.
        fs::hard_link(dir.join("a/one.bin"), dir.join("link.bin")).unwrap();
        // Small files aren't looked at.
        fs::write(dir.join("s1"), b"same").unwrap();
        fs::write(dir.join("s2"), b"same").unwrap();

        let root = scan::scan(&dir, &Progress::default());
        let mut dupes = Dupes::start(&dir, &root, Vec::new());
        while dupes.searching() {
            std::thread::sleep(std::time::Duration::from_millis(20));
            dupes.poll();
        }
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(dupes.groups.len(), 1);
        let group = &dupes.groups[0];
        assert_eq!(group.copies.len(), 2, "one.bin or link.bin, and two.bin");
        assert!(group.copies.iter().any(|c| c.file.name == "two.bin"));
        assert_eq!(group.extra(), big.len() as u64);
        assert_eq!(dupes.lines, [Line::Group(0), Line::Copy(0, 0), Line::Copy(0, 1)]);

        // One copy always stays.
        dupes.state.select(Some(1));
        assert!(dupes.toggle().is_ok());
        dupes.state.select(Some(2));
        assert!(dupes.toggle().is_err());
        dupes.tick_all_but_one();
        assert_eq!(dupes.ticked().count(), 1);
        let gone: Vec<(Vec<String>, String)> = dupes.ticked().map(|f| (f.folder.clone(), f.name.clone())).collect();
        dupes.remove(&gone);
        assert!(dupes.groups.is_empty(), "a single copy left isn't a duplicate");
    }
}
