//! Space by file type: what a scanned folder holds, added up by kind of file
//! (videos, archives, disk images...), with the biggest files of each kind.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use ratatui::widgets::TableState;

use crate::scan::Node;

/// The biggest files kept for each kind.
const BIGGEST: usize = 500;

const KINDS: [(&str, &[&str]); 12] = [
    ("Videos", &["mp4", "mkv", "avi", "mov", "wmv", "webm", "m4v", "flv", "mpg", "mpeg", "ts", "m2ts", "mts", "3gp", "vob"]),
    (
        "Pictures",
        &["jpg", "jpeg", "png", "gif", "bmp", "tif", "tiff", "webp", "heic", "heif", "raw", "cr2", "cr3", "nef", "arw", "dng", "psd", "svg", "ico", "avif"],
    ),
    ("Music and sound", &["mp3", "flac", "wav", "aac", "ogg", "m4a", "wma", "opus", "aiff", "aif", "mid", "midi"]),
    ("Archives", &["zip", "rar", "7z", "tar", "gz", "tgz", "bz2", "xz", "zst", "cab", "lz4"]),
    ("Disk images and VMs", &["iso", "img", "vhd", "vhdx", "vmdk", "vdi", "qcow2", "wim", "esd", "avhdx"]),
    ("Installers", &["msi", "msp", "msix", "msixbundle", "appx", "appxbundle"]),
    ("Programs and libraries", &["exe", "dll", "sys", "ocx", "so", "pdb", "lib", "a", "o", "obj", "node", "pyd", "jar", "rlib", "mui"]),
    ("Game data", &["pak", "vpk", "bsa", "ba2", "ucas", "utoc", "assets", "bundle", "resource", "forge", "rpf"]),
    (
        "Documents",
        &["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "txt", "rtf", "md", "csv", "epub", "pst", "ost"],
    ),
    (
        "Code",
        &[
            "rs", "c", "h", "cpp", "hpp", "cc", "cs", "java", "py", "js", "mjs", "cjs", "ts", "tsx", "jsx", "go", "rb", "php", "html", "css",
            "scss", "json", "xml", "yaml", "yml", "toml", "sql", "sh", "ps1", "bat", "kt", "swift", "lua", "map",
        ],
    ),
    ("Databases and logs", &["db", "sqlite", "sqlite3", "mdb", "accdb", "mdf", "ldf", "log", "etl", "evtx", "edb", "ldb"]),
    ("Other", &[]),
];

/// A file found in the scan: `folder` is the names from the root.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileRef {
    pub size: u64,
    pub folder: Vec<String>,
    pub name: String,
}

pub struct Kind {
    pub name: &'static str,
    pub size: u64,
    pub files: u64,
    /// Its extensions, biggest first.
    pub exts: Vec<(String, u64)>,
    /// Its biggest files, biggest first.
    pub biggest: Vec<FileRef>,
}

/// The screen: the kinds, and the biggest files of the kind opened.
pub struct Types {
    /// The folder added up, as names from the root.
    pub base: Vec<String>,
    pub total: u64,
    pub kinds: Vec<Kind>,
    pub state: TableState,
    /// The kind whose files are shown.
    pub open: Option<usize>,
    pub files_state: TableState,
}

fn kind_of(ext: &str) -> usize {
    // "ts" is a video stream or TypeScript: the first wins (video).
    KINDS.iter().position(|(_, exts)| exts.contains(&ext)).unwrap_or(KINDS.len() - 1)
}

/// A program or a library: deleting a copy can break the program using it.
pub fn is_program(name: &str) -> bool {
    KINDS[kind_of(&extension(name))].0 == "Programs and libraries"
}

fn extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && !ext.is_empty() && ext.len() <= 12 => ext.to_lowercase(),
        _ => String::new(),
    }
}

impl Types {
    /// Add up the folder `node`, which is at `base` from the root.
    pub fn new(node: &Node, base: Vec<String>) -> Self {
        struct Sum {
            size: u64,
            files: u64,
            exts: HashMap<String, u64>,
            biggest: BinaryHeap<Reverse<FileRef>>,
        }
        fn walk(node: &Node, folder: &mut Vec<String>, sums: &mut [Sum]) {
            for child in &node.children {
                if child.is_dir {
                    folder.push(child.name.clone());
                    walk(child, folder, sums);
                    folder.pop();
                    continue;
                }
                let ext = extension(&child.name);
                let sum = &mut sums[kind_of(&ext)];
                sum.size += child.size;
                sum.files += 1;
                *sum.exts.entry(ext).or_default() += child.size;
                // Keep the biggest only: a heap with the smallest on top.
                if sum.biggest.len() < BIGGEST || sum.biggest.peek().is_some_and(|Reverse(f)| f.size < child.size) {
                    sum.biggest.push(Reverse(FileRef { size: child.size, folder: folder.clone(), name: child.name.clone() }));
                    if sum.biggest.len() > BIGGEST {
                        sum.biggest.pop();
                    }
                }
            }
        }
        let mut sums: Vec<Sum> =
            KINDS.iter().map(|_| Sum { size: 0, files: 0, exts: HashMap::new(), biggest: BinaryHeap::new() }).collect();
        let mut folder = base.clone();
        walk(node, &mut folder, &mut sums);

        let mut kinds: Vec<Kind> = sums
            .into_iter()
            .zip(KINDS)
            .filter(|(sum, _)| sum.files > 0)
            .map(|(sum, (name, _))| {
                let mut exts: Vec<(String, u64)> = sum.exts.into_iter().collect();
                exts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                let mut biggest: Vec<FileRef> = sum.biggest.into_iter().map(|Reverse(f)| f).collect();
                biggest.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
                Kind { name, size: sum.size, files: sum.files, exts, biggest }
            })
            .collect();
        kinds.sort_by_key(|k| Reverse(k.size));
        Types {
            base,
            total: node.size,
            kinds,
            state: TableState::default().with_selected(Some(0)),
            open: None,
            files_state: TableState::default().with_selected(Some(0)),
        }
    }

    pub fn opened(&self) -> Option<&Kind> {
        self.kinds.get(self.open?)
    }

    pub fn selected_file(&self) -> Option<&FileRef> {
        self.opened()?.biggest.get(self.files_state.selected()?)
    }

    /// Add up again after a delete, staying on the same kind and row.
    pub fn refresh(&mut self, node: &Node) {
        let open = self.opened().map(|k| k.name);
        let (row, file_row) = (self.state.selected(), self.files_state.selected());
        *self = Types::new(node, std::mem::take(&mut self.base));
        self.open = open.and_then(|name| self.kinds.iter().position(|k| k.name == name));
        self.state.select(self.open.or(row).map(|r| r.min(self.kinds.len().saturating_sub(1))));
        let len = self.opened().map_or(0, |k| k.biggest.len());
        self.files_state.select(file_row.map(|r| r.min(len.saturating_sub(1))));
    }
}

/// The path of `file` from the folder `base`: "Games\Old RPG\data.pak".
pub fn relative(file: &FileRef, base: &[String]) -> String {
    let mut parts: Vec<&str> = file.folder.iter().skip(base.len()).map(String::as_str).collect();
    parts.push(&file.name);
    parts.join(std::path::MAIN_SEPARATOR_STR)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_up_by_kind() {
        let root = Node::dir(
            "root".into(),
            vec![
                Node::dir("Films".into(), vec![Node::file("a.MKV".into(), 700), Node::file("b.mp4".into(), 300)]),
                Node::file("setup.iso".into(), 600),
                Node::file("notes.txt".into(), 5),
                Node::file("README".into(), 2),
                Node::file(".gitignore".into(), 1),
            ],
        );
        let types = Types::new(&root, Vec::new());
        let names: Vec<&str> = types.kinds.iter().map(|k| k.name).collect();
        assert_eq!(names, ["Videos", "Disk images and VMs", "Documents", "Other"]);
        let videos = &types.kinds[0];
        assert_eq!((videos.size, videos.files), (1000, 2));
        assert_eq!(videos.exts, [("mkv".to_owned(), 700), ("mp4".to_owned(), 300)]);
        assert_eq!(videos.biggest[0].name, "a.MKV");
        assert_eq!(relative(&videos.biggest[0], &[]), format!("Films{}a.MKV", std::path::MAIN_SEPARATOR));
        // No extension: "README" and ".gitignore".
        assert_eq!(types.kinds[3].files, 2);
    }

    #[test]
    fn keeps_only_the_biggest() {
        let files = (0..BIGGEST as u64 + 50).map(|i| Node::file(format!("{i}.zip"), i)).collect();
        let types = Types::new(&Node::dir("root".into(), files), Vec::new());
        let archives = &types.kinds[0];
        assert_eq!(archives.biggest.len(), BIGGEST);
        assert_eq!(archives.biggest[0].size, BIGGEST as u64 + 49);
        assert_eq!(archives.biggest.last().unwrap().size, 50);
    }
}
