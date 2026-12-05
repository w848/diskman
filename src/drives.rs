//! The drives of the PC, with their size and free space.

pub struct Drive {
    /// "C:\" on Windows, where it's mounted elsewhere ("/", "/Volumes/USB").
    pub root: String,
    pub label: String,
    pub kind: &'static str,
    pub total: u64,
    pub free: u64,
}

impl Drive {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    /// The drive in a few letters: "C:" on Windows, its name elsewhere.
    pub fn name(&self) -> &str {
        if cfg!(windows) {
            self.root.get(..2).unwrap_or(&self.root)
        } else if self.label.is_empty() {
            &self.root
        } else {
            &self.label
        }
    }

    /// The drive in the list of drives: "C: Data" on Windows, its name elsewhere.
    pub fn title(&self) -> String {
        if cfg!(windows) { format!("{} {}", self.name(), self.label) } else { self.name().to_owned() }
    }
}

#[cfg(windows)]
pub fn list() -> Vec<Drive> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();
    for i in 0..26 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i) as char);
        let root_w = wide(&root);
        let kind = match unsafe { GetDriveTypeW(root_w.as_ptr()) } {
            2 => "removable",
            3 => "local disk",
            4 => "network",
            5 => "CD/DVD",
            6 => "RAM disk",
            _ => continue,
        };
        let (mut free, mut total, mut total_free) = (0u64, 0u64, 0u64);
        // Fails for an empty card reader or DVD drive: not listed.
        if unsafe { GetDiskFreeSpaceExW(root_w.as_ptr(), &mut free, &mut total, &mut total_free) } == 0 {
            continue;
        }
        let mut name = [0u16; 261];
        let ok = unsafe {
            GetVolumeInformationW(
                root_w.as_ptr(),
                name.as_mut_ptr(),
                name.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        let label = if ok != 0 {
            let len = name.iter().position(|&c| c == 0).unwrap_or(0);
            String::from_utf16_lossy(&name[..len])
        } else {
            String::new()
        };
        drives.push(Drive { root, label, kind, total, free: total_free });
    }
    drives
}

/// The disks mounted where Finder shows them: the startup disk and those in
/// /Volumes. macOS's own volumes (/System/Volumes/...) are left out.
#[cfg(target_os = "macos")]
pub fn list() -> Vec<Drive> {
    use std::ffi::CStr;
    // Not in every libc version: the values from <sys/mount.h>.
    const MNT_LOCAL: u32 = 0x0000_1000;
    const MNT_DONTBROWSE: u32 = 0x0010_0000;

    let mut mounts: *mut libc::statfs = std::ptr::null_mut();
    // SAFETY: getmntinfo points `mounts` at `count` statfs it owns, which stay
    // valid until the next call; they're copied out before.
    let count = unsafe { libc::getmntinfo(&mut mounts, libc::MNT_NOWAIT) };
    if count <= 0 || mounts.is_null() {
        return Vec::new();
    }
    let mounts = unsafe { std::slice::from_raw_parts(mounts, count as usize) };
    let mut drives: Vec<Drive> = mounts
        .iter()
        .filter(|m| m.f_flags & MNT_DONTBROWSE == 0 && m.f_blocks > 0)
        .filter_map(|m| {
            // SAFETY: a NUL-terminated array filled by the system.
            let root = unsafe { CStr::from_ptr(m.f_mntonname.as_ptr()) }.to_string_lossy().into_owned();
            if root != "/" && !root.starts_with("/Volumes/") {
                return None;
            }
            let label = if root == "/" { startup_disk_name() } else { root["/Volumes/".len()..].to_owned() };
            let kind = if m.f_flags & MNT_LOCAL != 0 { "local disk" } else { "network" };
            let block = u64::from(m.f_bsize);
            Some(Drive { root, label, kind, total: m.f_blocks * block, free: m.f_bavail * block })
        })
        .collect();
    // The startup disk first, then by name.
    drives.sort_by_key(|d| (d.root != "/", d.label.to_lowercase()));
    drives
}

/// "Macintosh HD", unless renamed: /Volumes has a link with its name to "/".
#[cfg(target_os = "macos")]
fn startup_disk_name() -> String {
    std::fs::read_dir("/Volumes")
        .into_iter()
        .flatten()
        .flatten()
        .find(|e| std::fs::read_link(e.path()).is_ok_and(|to| to == std::path::Path::new("/")))
        .map_or_else(|| "Macintosh HD".into(), |e| e.file_name().to_string_lossy().into_owned())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn list() -> Vec<Drive> {
    vec![Drive { root: "/".into(), label: String::new(), kind: "disk", total: 0, free: 0 }]
}

/// The drive a path is on.
#[cfg(windows)]
pub fn of<'a>(drives: &'a [Drive], path: &std::path::Path) -> Option<&'a Drive> {
    let path = path.to_string_lossy().to_uppercase();
    drives.iter().find(|d| path.starts_with(&d.root.to_uppercase()) || path.starts_with(d.name()))
}

/// The drive a path is on: the one mounted closest to it.
#[cfg(not(windows))]
pub fn of<'a>(drives: &'a [Drive], path: &std::path::Path) -> Option<&'a Drive> {
    // A folder given as "Projects" or "../x" on the command line.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    drives.iter().filter(|d| path.starts_with(&d.root)).max_by_key(|d| d.root.len())
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(windows)]
    fn finds_the_system_drive() {
        let drives = super::list();
        let windir = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let drive = super::of(&drives, std::path::Path::new(&windir)).expect("the Windows drive");
        assert!(drive.total > 0 && drive.free <= drive.total);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn finds_the_startup_disk() {
        let drives = super::list();
        assert_eq!(drives[0].root, "/", "the startup disk comes first");
        assert!(!drives[0].label.is_empty());
        assert!(drives.iter().all(|d| !d.root.starts_with("/System/")), "macOS's own volumes stay hidden");
        let home = std::env::var("HOME").unwrap();
        let drive = super::of(&drives, std::path::Path::new(&home)).expect("the drive of the home folder");
        assert!(drive.total > 0 && drive.free <= drive.total);
    }

    #[test]
    #[cfg(not(windows))]
    fn the_closest_mount_wins() {
        use super::Drive;
        let drive = |root: &str| Drive { root: root.into(), label: String::new(), kind: "local disk", total: 1, free: 0 };
        let drives = [drive("/"), drive("/Volumes/USB")];
        let of = |p: &str| super::of(&drives, std::path::Path::new(p)).map(|d| d.root.as_str());
        assert_eq!(of("/Volumes/USB/photos"), Some("/Volumes/USB"));
        assert_eq!(of("/Volumes/USBother"), Some("/"));
        assert_eq!(of("/Users"), Some("/"));
    }
}
