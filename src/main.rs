//! diskman: see what takes the space on your drives, and free it.
//!
//! `diskman` starts on the list of drives; `diskman <folder>` scans that folder.

mod app;
mod cleanup;
#[cfg(feature = "demo")]
mod demo;
mod devcache;
mod drives;
mod dupes;
mod guard;
mod history;
mod programs;
mod scan;
mod size;
mod types;
mod ui;
mod words;

use std::path::PathBuf;
use std::time::Duration;

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind};
use ratatui::crossterm::execute;

use app::App;

const HELP: &str = concat!(
    "diskman ",
    env!("CARGO_PKG_VERSION"),
    ": see what takes the space on your drives, and free it.

Usage:
  diskman            start on the list of drives
  diskman <folder>   scan that folder right away

Options:
  -h, --help         show this help
  -V, --version      show the version

In the app, press ? for the keys. After a scan: t shows the space by
file type, f finds duplicate files, s sorts by what grew since the
last scan. c cleans developer caches.
"
);

#[cfg(windows)]
const HELP_SYSTEM: &str = "\
w cleans Windows Update files, and p lists the programs you don't use.
Run as administrator to scan system folders and to clean Windows Update files.
";

#[cfg(not(windows))]
const HELP_SYSTEM: &str = "\
w cleans system caches, logs and leftovers, and p lists the apps you
don't use. Give your terminal Full Disk Access (System Settings, Privacy
& Security) to scan the folders macOS protects.
";

fn main() -> std::io::Result<()> {
    #[cfg(feature = "demo")]
    if std::env::args().nth(1).as_deref() == Some("--demo-gif") {
        let out = std::env::args_os().nth(2).map_or_else(|| PathBuf::from("docs/demo.gif"), PathBuf::from);
        return demo::record(&out);
    }
    match std::env::args().nth(1).as_deref() {
        Some("-h" | "--help" | "/?") => {
            print!("{HELP}{HELP_SYSTEM}");
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("diskman {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some(flag) if flag.starts_with('-') && !std::path::Path::new(flag).is_dir() => {
            eprintln!("Unknown option: {flag}\nTry: diskman --help");
            std::process::exit(2);
        }
        _ => {}
    }
    let start = std::env::args_os().nth(1).map(PathBuf::from);
    if let Some(path) = &start
        && !path.is_dir()
    {
        eprintln!("Not a folder: {}", path.display());
        std::process::exit(1);
    }
    let start = start.map(|p| std::path::absolute(&p).unwrap_or(p));
    let mut app = App::new(start);
    give_back_mouse_on_crash();
    execute!(std::io::stdout(), EnableMouseCapture)?;
    let result = ratatui::run(|terminal| run(terminal, &mut app));
    execute!(std::io::stdout(), DisableMouseCapture)?;
    result
}

/// If diskman crashes, the terminal must get the mouse back: otherwise
/// clicks stay captured and the mouse seems dead until the terminal is closed.
/// (ratatui puts the screen back by itself, not the mouse.)
fn give_back_mouse_on_crash() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // A background scan or delete that fails doesn't end diskman: keep the mouse then.
        if std::thread::current().name() == Some("main") {
            let _ = execute!(std::io::stdout(), DisableMouseCapture);
        }
        previous(info);
    }));
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    while !app.quit {
        app.poll();
        terminal.draw(|frame| ui::draw(frame, app))?;
        // While something runs in the background, redraw often to show it.
        let wait = if app.busy() { Duration::from_millis(100) } else { Duration::from_millis(500) };
        if event::poll(wait)? {
            match event::read()? {
                // Windows also reports key releases.
                Event::Key(key) if key.kind != KeyEventKind::Release => app.key(key),
                Event::Mouse(mouse) => app.mouse(mouse),
                _ => {}
            }
        }
    }
    Ok(())
}
