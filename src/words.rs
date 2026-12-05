//! The words that differ between Windows and macOS, so every screen says
//! "Recycle Bin" or "Trash", "Explorer" or "Finder", the same way.

/// Where `d` sends things.
pub const TRASH: &str = if cfg!(windows) { "Recycle Bin" } else { "Trash" };
/// What `e` opens.
pub const FILES: &str = if cfg!(windows) { "Explorer" } else { "Finder" };
/// The `w` screen.
pub const SYSTEM_CLEANUP: &str = if cfg!(windows) { "Windows Update files" } else { "System files" };
/// The `p` screen, and one of its lines.
pub const PROGRAMS: &str = if cfg!(windows) { "Programs" } else { "Apps" };
pub const PROGRAM: &str = if cfg!(windows) { "program" } else { "app" };

/// In the key bars at the bottom.
pub const KEY_TRASH: &str = if cfg!(windows) { "recycle" } else { "trash" };
pub const KEY_FILES: &str = if cfg!(windows) { "explorer" } else { "finder" };
pub const KEY_SYSTEM: &str = if cfg!(windows) { "updates" } else { "system" };
pub const KEY_PROGRAMS: &str = if cfg!(windows) { "programs" } else { "apps" };
