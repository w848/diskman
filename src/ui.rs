//! Drawing the screens.

use std::sync::atomic::Ordering;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Cell, Clear, Paragraph, Row, Table, Wrap};

use crate::app::{self, App, Dialog, Doomed, Screen, Sort};
use crate::cleanup::{Action, Kind};
use crate::dupes;
use crate::guard::{Owner, Relation};
use crate::history;
use crate::scan;
use crate::programs::{self, UNUSED_DAYS};
use crate::size;
use crate::types;
use crate::words;

const ACCENT: Color = Color::Rgb(0xf0, 0x7a, 0x3a);
const DIR: Color = Color::Rgb(0x61, 0xaf, 0xef);
const DIM: Color = Color::Rgb(0x80, 0x86, 0x90);
const SELECTED: Color = Color::Rgb(0x3e, 0x44, 0x51);
const RED: Color = Color::Rgb(0xe0, 0x6c, 0x75);
const YELLOW: Color = Color::Rgb(0xe5, 0xc0, 0x7b);
const GREEN: Color = Color::Rgb(0x98, 0xc3, 0x79);
const TRACK: Color = Color::Rgb(0x2c, 0x31, 0x3a);

pub fn draw(frame: &mut Frame, app: &mut App) {
    let [title, summary, list, status, keys] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    app.list_area = list;
    match app.screen {
        Screen::Drives => draw_drives(frame, app, title, summary, list, keys),
        Screen::Tree => draw_tree(frame, app, title, summary, list, keys),
        Screen::Cleanup => draw_cleanup(frame, app, title, summary, list, keys),
        Screen::Programs => draw_programs(frame, app, title, summary, list, keys),
        Screen::Types => draw_types(frame, app, title, summary, list, keys),
        Screen::Dupes => draw_dupes(frame, app, title, summary, list, keys),
    }
    frame.render_widget(Paragraph::new(app.status.as_str()).fg(Color::Yellow), status);
    match &app.dialog {
        Some(Dialog::Delete { permanent, items, owners }) => draw_delete(frame, items, owners, *permanent),
        Some(Dialog::Clean) => draw_clean(frame, app),
        Some(Dialog::Uninstall) => draw_uninstall(frame, app),
        Some(Dialog::Help) => draw_help(frame),
        None => {}
    }
}

fn title_line(text: String) -> Line<'static> {
    Line::from(vec![Span::from(" diskman ").bold().fg(Color::Black).bg(ACCENT), Span::from(format!(" {text}")).bold()])
}

fn keys_line(keys: &[(&str, &str)]) -> Line<'static> {
    let mut spans = Vec::new();
    for (key, what) in keys {
        spans.push(Span::from(format!(" {key} ")).fg(Color::Black).bg(DIM));
        spans.push(Span::from(format!(" {what} ")).fg(DIM));
    }
    Line::from(spans)
}

/// Red when it's most of it, yellow for a good part, green otherwise.
fn bar_color(fraction: f64) -> Color {
    if fraction >= 0.5 {
        Color::Rgb(0xe0, 0x6c, 0x75)
    } else if fraction >= 0.2 {
        Color::Rgb(0xe5, 0xc0, 0x7b)
    } else {
        Color::Rgb(0x98, 0xc3, 0x79)
    }
}

fn draw_drives(frame: &mut Frame, app: &mut App, title: Rect, summary: Rect, list: Rect, keys: Rect) {
    frame.render_widget(title_line("Drives".into()), title);
    frame.render_widget(Paragraph::new("Pick a drive to see what takes its space.").fg(DIM), summary);
    let rows = app.drives.iter().map(|d| {
        let fraction = if d.total == 0 { 0.0 } else { d.used() as f64 / d.total as f64 };
        Row::new(vec![
            Cell::from(d.title()).bold(),
            Cell::from(size::bar(fraction, 24)).fg(bar_color(fraction)).bg(Color::Rgb(0x2c, 0x31, 0x3a)),
            Cell::from(format!("{:>3.0}%", fraction * 100.0)),
            Cell::from(format!("{:>9} free", size::format(d.free))),
            Cell::from(format!("{:>9} total", size::format(d.total))).fg(DIM),
            Cell::from(d.kind).fg(DIM),
        ])
    });
    let table = Table::new(
        rows,
        [
            Constraint::Length(20),
            Constraint::Length(24),
            Constraint::Length(5),
            Constraint::Length(15),
            Constraint::Length(16),
            Constraint::Fill(1),
        ],
    )
    .header(Row::new(["Drive", "Used", "", "", "", ""]).fg(DIM))
    .column_spacing(2)
    .row_highlight_style(Style::new().bg(SELECTED))
    .highlight_symbol("▶ ");
    frame.render_stateful_widget(table, list, &mut app.drive_state);
    frame.render_widget(
        keys_line(&[("Enter", "scan"), ("c", "dev caches"), ("w", words::KEY_SYSTEM), ("p", words::KEY_PROGRAMS), ("r", "refresh"), ("?", "help"), ("q", "quit")]),
        keys,
    );
}

fn draw_tree(frame: &mut Frame, app: &mut App, title: Rect, summary: Rect, list: Rect, keys: Rect) {
    frame.render_widget(title_line(app.full_path(&app.path).display().to_string()), title);

    let Some(current) = app.current() else {
        draw_scanning(frame, app, list);
        frame.render_widget(keys_line(&[("Esc", "stop"), ("q", "quit")]), keys);
        return;
    };

    // What's here, and how full the drive is.
    let mut text = vec![
        Span::from(size::format(current.size)).bold(),
        Span::from(format!(" in {}", size::counted(current.files, "file"))),
    ];
    if let Some(drive) = app.drive() {
        text.push(Span::from(format!("   drive {} {} free of {}", drive.name(), size::format(drive.free), size::format(drive.total))).fg(DIM));
        // At the root of a drive: what the scan couldn't see (protected system folders).
        if app.path.is_empty() && app.root_path.as_os_str().len() <= 3 && app.scan.is_none() {
            let unseen = drive.used().saturating_sub(current.size);
            if unseen > 1 << 30 {
                text.push(Span::from(format!("   {} unreadable (system)", size::format(unseen))).fg(DIM));
            }
        }
    }
    if let Some(history) = &app.history
        && let Some(change) = history.change_of(&app.path, current)
        && change.unsigned_abs() >= history::MIN
    {
        let when = programs::ago(history.when, std::time::SystemTime::now());
        text.push(Span::from(format!("   {} since the last scan ({when})", app::change_text(change))).fg(change_color(change)));
    }
    let unreadable = current.unreadable_count();
    if unreadable > 0 {
        text.push(Span::from(format!("   {} not readable", size::counted(unreadable as u64, "folder"))).fg(DIM));
    }
    if let Some(job) = &app.scan {
        text.push(Span::from(format!("   rescanning... {} files", size::count(job.progress.files.load(Ordering::Relaxed)))).fg(Color::Yellow));
    }
    frame.render_widget(Line::from(text), summary);

    let total = current.size.max(1) as f64;
    let history = app.history.as_ref();
    let past = history.and_then(|h| h.at(&app.path));
    // The date only when the names still have room.
    let dated = list.width >= 90;
    let rows: Vec<Row> = current
        .children
        .iter()
        .map(|node| {
            let fraction = node.size as f64 / total;
            let name = if node.is_dir {
                let mut spans = vec![Span::from(format!("{}{}", node.name, std::path::MAIN_SEPARATOR)).fg(DIR).bold()];
                if node.unreadable {
                    spans.push(Span::from("  (not readable)").fg(Color::Rgb(0xe0, 0x6c, 0x75)));
                } else {
                    spans.push(Span::from(format!("  {}", size::counted(node.files, "file"))).fg(DIM));
                }
                Line::from(spans)
            } else {
                Line::from(node.name.clone())
            };
            let mut cells = vec![
                Cell::from(Line::from(size::format(node.size)).alignment(Alignment::Right)),
                Cell::from(size::bar(fraction, 20)).fg(bar_color(fraction)).bg(TRACK),
                Cell::from(Line::from(format!("{:.1}%", fraction * 100.0)).alignment(Alignment::Right)).fg(DIM),
            ];
            if let Some(history) = history {
                cells.push(change_cell(history.change(past, node)));
            }
            if dated {
                cells.push(Cell::from(scan::created_date(node.created)).fg(DIM));
            }
            cells.push(Cell::from(name));
            Row::new(cells)
        })
        .collect();
    let empty = rows.is_empty();
    let sort = if app.sort == Sort::Size { "Size ▼" } else { "Size" };
    let name = if app.sort == Sort::Name { "Name ▲" } else { "Name" };
    let mut widths = vec![Constraint::Length(9), Constraint::Length(20), Constraint::Length(6)];
    let mut header = vec![Cell::from(Line::from(sort).alignment(Alignment::Right)), Cell::from(""), Cell::from("")];
    if history.is_some() {
        widths.push(Constraint::Length(9));
        let change = if app.sort == Sort::Change { "Change ▼" } else { "Change" };
        header.push(Cell::from(Line::from(change).alignment(Alignment::Right)));
    }
    if dated {
        widths.push(Constraint::Length(10));
        header.push(Cell::from("Created"));
    }
    widths.push(Constraint::Fill(1));
    header.push(Cell::from(name));
    let table = Table::new(rows, widths)
        .header(Row::new(header).fg(DIM))
        .column_spacing(1)
        .row_highlight_style(Style::new().bg(SELECTED).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ");
    frame.render_stateful_widget(table, list, &mut app.state);
    if empty {
        let area = Rect { y: list.y + 2, height: 1, ..list };
        frame.render_widget(Paragraph::new("(empty)").fg(DIM).alignment(Alignment::Center), area);
    }

    frame.render_widget(
        keys_line(&[
            ("Enter", "open"),
            ("d", words::KEY_TRASH),
            ("s", "sort"),
            ("t", "types"),
            ("f", "dupes"),
            ("c", "caches"),
            ("w", words::KEY_SYSTEM),
            ("p", words::KEY_PROGRAMS),
            ("?", "help"),
        ]),
        keys,
    );
}

fn draw_scanning(frame: &mut Frame, app: &App, area: Rect) {
    let Some(job) = &app.scan else { return };
    let current = job.progress.current.lock().map(|c| c.clone()).unwrap_or_default();
    let width = area.width.saturating_sub(10).min(80);
    let text = vec![
        Line::from(format!("Scanning {}", job.full.display())).bold(),
        Line::from(""),
        Line::from(format!(
            "{} files   {}   {:.0} s",
            size::count(job.progress.files.load(Ordering::Relaxed)),
            size::format(job.progress.bytes.load(Ordering::Relaxed)),
            job.started.elapsed().as_secs_f64()
        )),
        Line::from(""),
        Line::from(shorten(&current, width.saturating_sub(4) as usize)).fg(DIM),
    ];
    let popup = centered(area, width, 7);
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(text).alignment(Alignment::Center).block(Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(ACCENT))),
        popup,
    );
}

/// Grown: yellow, red from 1 GB. Shrunk: green.
fn change_color(change: i64) -> Color {
    if change >= 1 << 30 {
        RED
    } else if change > 0 {
        YELLOW
    } else {
        GREEN
    }
}

fn change_cell(change: Option<i64>) -> Cell<'static> {
    match change {
        Some(change) if change.unsigned_abs() >= history::MIN => {
            Cell::from(Line::from(app::change_text(change)).alignment(Alignment::Right)).fg(change_color(change))
        }
        _ => Cell::from(""),
    }
}

fn describe(item: &Doomed) -> String {
    if item.is_dir {
        format!("{}{}  ({}, {})", item.name, std::path::MAIN_SEPARATOR, size::format(item.size), size::counted(item.files, "file"))
    } else {
        format!("{}  ({})", item.name, size::format(item.size))
    }
}

/// The programs a delete would break, and what to do instead.
fn warning(items: &[Doomed], owners: &[Owner]) -> Vec<Line<'static>> {
    let one = items.len() == 1;
    let mut lines = vec![Line::from("")];
    for owner in owners.iter().take(4) {
        let name = shorten(&owner.name, 40);
        lines.push(Line::from(match (owner.relation, one) {
            (Relation::Is, true) => format!("This is {name}, an installed program."),
            (Relation::Contains, true) => format!("This contains {name}, a program."),
            (Relation::PartOf, true) => format!("This is part of {name}, a program."),
            (_, false) => format!("Some of this belongs to {name}, a program."),
        }).bold().fg(RED));
    }
    if owners.len() > 4 {
        lines.push(Line::from(format!("and {} more programs", owners.len() - 4)).bold().fg(RED));
    }
    lines.push(Line::from("Deleting it may break the program and leave parts behind.").fg(DIM));
    lines
}

fn draw_delete(frame: &mut Frame, items: &[Doomed], owners: &[Owner], permanent: bool) {
    let mut what: Vec<Line> = items.iter().take(6).map(|i| Line::from(describe(i)).fg(DIR)).collect();
    if items.len() > 6 {
        what.push(Line::from(format!("and {} more", items.len() - 6)).fg(DIR));
    }
    if items.len() > 1 {
        let total: u64 = items.iter().map(|i| i.size).sum();
        what.push(Line::from(format!("{} in all", size::format(total))).bold());
    }
    let (question, note, color) = if permanent {
        ("Delete permanently?", "This can't be undone.", Color::Rgb(0xe0, 0x6c, 0x75))
    } else {
        (
            if cfg!(windows) { "Move to the Recycle Bin?" } else { "Move to the Trash?" },
            if cfg!(windows) { "The space comes back once the Recycle Bin is emptied." } else { "The space comes back once the Trash is emptied." },
            Color::Rgb(0xe5, 0xc0, 0x7b),
        )
    };
    let mut text = vec![Line::from(question).bold(), Line::from("")];
    text.extend(what);
    if !owners.is_empty() {
        text.extend(warning(items, owners));
    }
    let mut keys = Vec::new();
    if app::uninstall_instead(items, owners).is_some() {
        keys.extend([Span::from(" u ").fg(Color::Black).bg(GREEN), Span::from(" uninstall    ")]);
    }
    let (yes, no) = if owners.is_empty() { (" yes    ", " no") } else { (" delete anyway    ", " cancel (Enter)") };
    keys.extend([
        Span::from(" y ").fg(Color::Black).bg(color),
        Span::from(yes),
        Span::from(" n ").fg(Color::Black).bg(DIM),
        Span::from(no),
    ]);
    text.extend([Line::from(""), Line::from(note).fg(DIM), Line::from(""), Line::from(keys)]);
    let popup = centered(frame.area(), 72, text.len() as u16 + 2);
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(text)
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true })
            .block(Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(color))),
        popup,
    );
}

fn draw_cleanup(frame: &mut Frame, app: &mut App, title: Rect, summary: Rect, list: Rect, keys: Rect) {
    let scanned = app.root.is_some();
    let Some(cleanup) = &mut app.cleanup else { return };
    let dev = cleanup.kind == Kind::Dev;
    frame.render_widget(title_line(if dev { "Developer caches" } else { words::SYSTEM_CLEANUP }.into()), title);

    let text = if cleanup.cleaning() {
        let current = cleanup.progress.current.lock().map(|c| c.clone()).unwrap_or_default();
        Line::from(vec![
            Span::from(format!(
                "Cleaning... {} deleted ({})",
                size::counted(cleanup.progress.files.load(Ordering::Relaxed), "file"),
                size::format(cleanup.progress.bytes.load(Ordering::Relaxed)),
            ))
            .fg(Color::Yellow),
            Span::from(format!("   {}", shorten(&current, 60))).fg(DIM),
        ])
    } else {
        let mut spans = vec![
            Span::from(size::format(cleanup.ticked_size())).bold(),
            Span::from(format!(" to free in {} ticked", cleanup.ticked().count())),
        ];
        if cleanup.dism_ticked() {
            spans.push(Span::from(", plus what DISM frees"));
        }
        if cleanup.measuring() {
            spans.push(Span::from("   measuring...").fg(Color::Yellow));
        }
        if cfg!(windows) && !cleanup.elevated && !dev {
            spans.push(Span::from("   not administrator: restart diskman as administrator to delete").fg(RED));
        }
        if dev && !scanned {
            spans.push(Span::from("   scan your projects folder to also find node_modules and build folders").fg(DIM));
        }
        Line::from(spans)
    };
    frame.render_widget(text, summary);

    let rows: Vec<Row> = cleanup
        .items
        .iter()
        .map(|item| {
            let size = match item.size {
                _ if item.target.action == Action::Dism => "DISM".into(),
                Some(bytes) => size::format(bytes),
                None => "...".into(),
            };
            let mut name = vec![
                Span::from(item.target.label.clone()).bold().fg(if item.target.safe || dev { DIR } else { YELLOW }),
                Span::from(format!("  {}", item.target.path.display())).fg(DIM),
            ];
            if item.unreadable {
                name.push(Span::from("  (not all readable)").fg(RED));
            }
            Row::new(vec![
                Cell::from(if item.ticked { "[x]" } else { "[ ]" }).fg(if item.ticked { ACCENT } else { DIM }),
                Cell::from(Line::from(size).alignment(Alignment::Right)),
                Cell::from(Line::from(name)),
            ])
        })
        .collect();
    let empty = rows.is_empty();
    let table = Table::new(rows, [Constraint::Length(3), Constraint::Length(9), Constraint::Fill(1)])
        .header(Row::new(["", "Size", "What"]).fg(DIM))
        .column_spacing(1)
        .row_highlight_style(Style::new().bg(SELECTED).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ");
    frame.render_stateful_widget(table, list, &mut cleanup.state);
    if empty {
        let area = Rect { y: list.y + 2, height: 1, ..list };
        let none = if dev { "No developer caches found" } else if cfg!(windows) { "No Windows Update files to clean" } else { "No system files to clean" };
        frame.render_widget(Paragraph::new(none).fg(DIM).alignment(Alignment::Center), area);
    }

    frame.render_widget(
        keys_line(&[
            ("Space", "tick"),
            ("a", if dev { "suggested" } else { "all safe" }),
            ("D", "delete ticked"),
            ("e", words::KEY_FILES),
            ("r", "measure"),
            ("Esc", "back"),
        ]),
        keys,
    );
}

fn draw_clean(frame: &mut Frame, app: &App) {
    let Some(cleanup) = &app.cleanup else { return };
    let dev = cleanup.kind == Kind::Dev;
    let question = if dev { "Delete the ticked developer caches?" } else if cfg!(windows) { "Delete the ticked Windows Update files?" } else { "Delete the ticked system files?" };
    let mut text = vec![Line::from(question).bold(), Line::from("")];
    let ticked: Vec<_> = cleanup.ticked().collect();
    for item in ticked.iter().take(8) {
        let size = if item.target.action == Action::Dism { "DISM".into() } else { size::format(item.size.unwrap_or(0)) };
        let what = if dev { item.target.path.display().to_string() } else { item.target.label.clone() };
        text.push(Line::from(vec![
            Span::from(format!("{size:>9}  ")),
            Span::from(shorten(&what, 60)).fg(if item.target.safe || dev { DIR } else { YELLOW }),
        ]));
    }
    if ticked.len() > 8 {
        text.push(Line::from(format!("and {} more", ticked.len() - 8)).fg(DIR));
    }
    text.push(Line::from(""));
    text.push(Line::from(format!("{} deleted permanently (not to the {}).", size::format(cleanup.ticked_size()), words::TRASH)).fg(DIM));
    if dev {
        text.push(Line::from("Package managers download them again, and builds make them again.").fg(DIM));
    } else if cfg!(windows) {
        text.push(Line::from("Windows downloads updates again if it needs them.").fg(DIM));
    } else {
        text.push(Line::from("Caches and logs are made again; the yellow lines aren't.").fg(DIM));
    }
    if cleanup.dism_ticked() {
        text.push(Line::from("DISM cleans WinSxS the way Windows does; it can take 5 to 30 minutes.").fg(DIM));
    }
    if !dev && cleanup.ticked().any(|i| !i.target.safe) {
        text.push(Line::from(""));
        text.push(
            Line::from(if cfg!(windows) {
                "Windows.old ticked: you can no longer go back to the previous Windows."
            } else {
                "A yellow line is ticked: what's in it can't be made again."
            })
            .fg(RED),
        );
    }
    text.push(Line::from(""));
    text.push(Line::from(vec![
        Span::from(" y ").fg(Color::Black).bg(RED),
        Span::from(" yes    "),
        Span::from(" n ").fg(Color::Black).bg(DIM),
        Span::from(" no"),
    ]));
    let popup = centered(frame.area(), 76, text.len() as u16 + 2);
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(text)
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true })
            .block(Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(RED))),
        popup,
    );
}

fn draw_programs(frame: &mut Frame, app: &mut App, title: Rect, summary: Rect, list: Rect, keys: Rect) {
    frame.render_widget(title_line(words::PROGRAMS.into()), title);
    let Some(state) = &mut app.programs else { return };
    let now = std::time::SystemTime::now();

    let (unused, unused_size) = state.unused(now);
    let mut text = vec![
        Span::from(format!("{} installed", size::counted(state.list.len() as u64, words::PROGRAM))),
        Span::from(format!("   {unused} not used in {UNUSED_DAYS}+ days ({})", size::format(unused_size))).bold().fg(YELLOW),
    ];
    if state.checking() {
        text.push(Span::from("   checking when each was last used...").fg(Color::Yellow));
    } else if cfg!(windows) && !state.elevated {
        text.push(Span::from("   as administrator, diskman sees more of what you run").fg(DIM));
    }
    frame.render_widget(Line::from(text), summary);

    let rows: Vec<Row> = state
        .list
        .iter()
        .map(|p| {
            let last = match p.last_used {
                _ if state.checking() => "...".into(),
                Some(time) => programs::ago(time, now),
                None => "no record".into(),
            };
            let old = !state.checking() && p.unused(now);
            let mut name = vec![Span::from(p.name.clone()).bold().fg(if old { YELLOW } else { Color::Reset })];
            if !p.publisher.is_empty() {
                name.push(Span::from(format!("  {}", p.publisher)).fg(DIM));
            }
            if let Some(installed) = p.installed {
                name.push(Span::from(format!("  installed {}", programs::date(installed))).fg(DIM));
            }
            Row::new(vec![
                Cell::from(last).fg(if old { YELLOW } else { DIM }),
                Cell::from(Line::from(p.size.map(size::format).unwrap_or_default()).alignment(Alignment::Right)),
                Cell::from(Line::from(name)),
            ])
        })
        .collect();
    let empty = rows.is_empty();
    let header = |label: &'static str, sort: programs::Sort| if state.sort == sort { format!("{label} ▲") } else { label.into() };
    let size_header = if state.sort == programs::Sort::Size { "Size ▼".to_owned() } else { "Size".into() };
    let table = Table::new(rows, [Constraint::Length(14), Constraint::Length(9), Constraint::Fill(1)])
        .header(
            Row::new([
                Cell::from(header("Last used", programs::Sort::LastUsed)),
                Cell::from(Line::from(size_header).alignment(Alignment::Right)),
                Cell::from(header(if cfg!(windows) { "Program" } else { "App" }, programs::Sort::Name)),
            ])
            .fg(DIM),
        )
        .column_spacing(1)
        .row_highlight_style(Style::new().bg(SELECTED).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ");
    frame.render_stateful_widget(table, list, &mut state.state);
    if empty {
        let area = Rect { y: list.y + 2, height: 1, ..list };
        frame.render_widget(Paragraph::new(if cfg!(windows) { "No installed programs found" } else { "No apps found" }).fg(DIM).alignment(Alignment::Center), area);
    }

    frame.render_widget(
        keys_line(&[
            ("Enter", if cfg!(windows) { "uninstall" } else { "move to Trash" }),
            ("x", "save list"),
            ("e", if cfg!(windows) { "folder" } else { "finder" }),
            ("s", "sort"),
            ("r", "refresh"),
            ("Esc", "back"),
        ]),
        keys,
    );
}

fn draw_uninstall(frame: &mut Frame, app: &App) {
    let Some(program) = app.programs.as_ref().and_then(|p| p.selected()) else { return };
    let now = std::time::SystemTime::now();
    let last = program.last_used.map_or_else(|| "no record of use".into(), |t| format!("last used {}", programs::ago(t, now)));
    let size = program.size.map(|s| format!(", {}", size::format(s))).unwrap_or_default();
    let text = vec![
        Line::from(if cfg!(windows) { format!("Uninstall {}?", program.name) } else { format!("Move {} to the Trash?", program.name) }).bold(),
        Line::from(""),
        Line::from(format!("{last}{size}")).fg(DIR),
        Line::from(""),
        Line::from(program.uninstall.clone()).fg(DIM),
        Line::from(""),
        Line::from(if cfg!(windows) {
            "Its own uninstaller opens: follow its steps."
        } else {
            "Its settings in ~/Library stay: delete them from a scan if you want."
        })
        .fg(DIM),
        Line::from(""),
        Line::from(vec![
            Span::from(" y ").fg(Color::Black).bg(YELLOW),
            Span::from(" yes    "),
            Span::from(" n ").fg(Color::Black).bg(DIM),
            Span::from(" no"),
        ]),
    ];
    let popup = centered(frame.area(), 76, 12);
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(text)
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true })
            .block(Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(YELLOW))),
        popup,
    );
}

fn draw_help(frame: &mut Frame) {
    let keys = [
        ("↑ ↓  j k", "move"),
        ("PgUp PgDn  Home End", "move faster"),
        ("Enter  →  l", "open the folder (or scan the drive)"),
        ("Backspace  ←  h", "back to the folder above"),
        ("d  Delete", if cfg!(windows) { "move to the Recycle Bin" } else { "move to the Trash" }),
        ("D  Shift+Delete", "delete permanently"),
        ("e", if cfg!(windows) { "show in Explorer" } else { "show in Finder" }),
        ("s", "sort by size / change since last scan / name"),
        ("r", "scan this folder again"),
        ("t", "space by file type in this folder"),
        ("f", "duplicate files in this folder"),
        ("c", "developer caches and old build folders"),
        ("w", if cfg!(windows) { "Windows Update files safe to delete" } else { "system caches, logs and leftovers" }),
        ("p", if cfg!(windows) { "programs, least recently used first" } else { "apps, least recently used first" }),
        ("Esc", "stop a scan, or go back"),
        ("mouse", "click to select, double-click to open,"),
        ("", "right-click to go back, wheel to scroll"),
        ("q  Ctrl+C", "quit"),
    ];
    let mut lines = vec![Line::from("Keys").bold(), Line::from("")];
    for (key, what) in keys {
        lines.push(Line::from(vec![Span::from(format!("{key:>20}  ")).fg(ACCENT), Span::from(what)]));
    }
    let popup = centered(frame.area(), 72, lines.len() as u16 + 2);
    frame.render_widget(Clear, popup);
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(ACCENT))),
        popup,
    );
}

fn draw_types(frame: &mut Frame, app: &mut App, title: Rect, summary: Rect, list: Rect, keys: Rect) {
    let Some(base) = app.types.as_ref().map(|t| t.base.clone()) else { return };
    let folder = app.full_path(&base).display().to_string();
    let Some(types) = &mut app.types else { return };

    if let Some(open) = types.open {
        let kind = &types.kinds[open];
        frame.render_widget(title_line(format!("{}: {folder}", kind.name)), title);
        let shown = kind.biggest.len() as u64;
        let mut text = vec![
            Span::from(size::format(kind.size)).bold(),
            Span::from(format!(" in {}", size::counted(kind.files, "file"))),
        ];
        if shown < kind.files {
            text.push(Span::from(format!("   the {shown} biggest:")).fg(DIM));
        }
        frame.render_widget(Line::from(text), summary);
        let total = kind.size.max(1) as f64;
        let rows: Vec<Row> = kind
            .biggest
            .iter()
            .map(|file| {
                let fraction = file.size as f64 / total;
                Row::new(vec![
                    Cell::from(Line::from(size::format(file.size)).alignment(Alignment::Right)),
                    Cell::from(size::bar(fraction, 12)).fg(bar_color(fraction)).bg(TRACK),
                    Cell::from(types::relative(file, &types.base)),
                ])
            })
            .collect();
        let table = Table::new(rows, [Constraint::Length(9), Constraint::Length(12), Constraint::Fill(1)])
            .header(Row::new([Cell::from(Line::from("Size ▼").alignment(Alignment::Right)), Cell::from(""), Cell::from("File")]).fg(DIM))
            .column_spacing(1)
            .row_highlight_style(Style::new().bg(SELECTED).add_modifier(Modifier::BOLD))
            .highlight_symbol("▶ ");
        frame.render_stateful_widget(table, list, &mut types.files_state);
        frame.render_widget(keys_line(&[("e", words::KEY_FILES), ("d", words::KEY_TRASH), ("D", "delete"), ("Esc", "back")]), keys);
        return;
    }

    frame.render_widget(title_line(format!("Space by file type: {folder}")), title);
    let files: u64 = types.kinds.iter().map(|k| k.files).sum();
    frame.render_widget(
        Line::from(vec![Span::from(size::format(types.total)).bold(), Span::from(format!(" in {}", size::counted(files, "file")))]),
        summary,
    );
    let total = types.total.max(1) as f64;
    let rows: Vec<Row> = types
        .kinds
        .iter()
        .map(|kind| {
            let fraction = kind.size as f64 / total;
            let exts: Vec<String> = kind
                .exts
                .iter()
                .take(4)
                .map(|(ext, bytes)| format!("{} {}", if ext.is_empty() { "(none)" } else { ext }, size::format(*bytes)))
                .collect();
            Row::new(vec![
                Cell::from(Line::from(size::format(kind.size)).alignment(Alignment::Right)),
                Cell::from(size::bar(fraction, 20)).fg(bar_color(fraction)).bg(TRACK),
                Cell::from(Line::from(format!("{:.1}%", fraction * 100.0)).alignment(Alignment::Right)).fg(DIM),
                Cell::from(Line::from(size::count(kind.files)).alignment(Alignment::Right)).fg(DIM),
                Cell::from(Line::from(vec![Span::from(kind.name).bold().fg(DIR), Span::from(format!("  {}", exts.join(", "))).fg(DIM)])),
            ])
        })
        .collect();
    let empty = rows.is_empty();
    let table = Table::new(
        rows,
        [Constraint::Length(9), Constraint::Length(20), Constraint::Length(6), Constraint::Length(10), Constraint::Fill(1)],
    )
    .header(
        Row::new([
            Cell::from(Line::from("Size ▼").alignment(Alignment::Right)),
            Cell::from(""),
            Cell::from(""),
            Cell::from(Line::from("Files").alignment(Alignment::Right)),
            Cell::from("Kind"),
        ])
        .fg(DIM),
    )
    .column_spacing(1)
    .row_highlight_style(Style::new().bg(SELECTED).add_modifier(Modifier::BOLD))
    .highlight_symbol("▶ ");
    frame.render_stateful_widget(table, list, &mut types.state);
    if empty {
        let area = Rect { y: list.y + 2, height: 1, ..list };
        frame.render_widget(Paragraph::new("No files here").fg(DIM).alignment(Alignment::Center), area);
    }
    frame.render_widget(keys_line(&[("Enter", "biggest files"), ("Esc", "back")]), keys);
}

fn draw_dupes(frame: &mut Frame, app: &mut App, title: Rect, summary: Rect, list: Rect, keys: Rect) {
    let Some(base) = app.dupes.as_ref().map(|d| d.base.clone()) else { return };
    let folder = app.full_path(&base).display().to_string();
    let Some(dupes) = &mut app.dupes else { return };
    frame.render_widget(title_line(format!("Duplicate files: {folder}")), title);

    let text = if dupes.searching() {
        Line::from(
            Span::from(format!(
                "Comparing {} of the same size... {} checked, {} read",
                size::counted(dupes.candidates, "file"),
                size::count(dupes.progress.files.load(Ordering::Relaxed)),
                size::format(dupes.progress.bytes.load(Ordering::Relaxed)),
            ))
            .fg(Color::Yellow),
        )
    } else {
        let mut spans = vec![
            Span::from(size::format(dupes.extra())).bold(),
            Span::from(format!(
                " to free by keeping one copy of each ({} with copies, of 1 MB or more)",
                size::counted(dupes.groups.len() as u64, "file")
            )),
        ];
        let ticked = dupes.ticked().count() as u64;
        if ticked > 0 {
            spans.push(Span::from(format!("   {} ticked ({})", ticked, size::format(dupes.ticked_size()))).fg(ACCENT));
        }
        Line::from(spans)
    };
    frame.render_widget(text, summary);

    let rows: Vec<Row> = dupes
        .lines
        .iter()
        .map(|line| match *line {
            dupes::Line::Group(g) => {
                let group = &dupes.groups[g];
                let mut text = vec![
                    Span::from(format!("{} copies", group.copies.len())).bold().fg(DIR),
                    Span::from(format!("  {} to free", size::format(group.extra()))).fg(DIM),
                ];
                if group.programs() {
                    text.push(Span::from("  program files: each program may need its own copy").fg(YELLOW));
                }
                Row::new(vec![
                    Cell::from(""),
                    Cell::from(Line::from(size::format(group.size)).alignment(Alignment::Right)).bold(),
                    Cell::from(Line::from(text)),
                ])
            }
            dupes::Line::Copy(g, c) => {
                let copy = &dupes.groups[g].copies[c];
                Row::new(vec![
                    Cell::from(if copy.ticked { "[x]" } else { "[ ]" }).fg(if copy.ticked { ACCENT } else { DIM }),
                    Cell::from(""),
                    Cell::from(types::relative(&copy.file, &dupes.base)).fg(if copy.ticked { ACCENT } else { Color::Reset }),
                ])
            }
        })
        .collect();
    let empty = rows.is_empty();
    let table = Table::new(rows, [Constraint::Length(3), Constraint::Length(9), Constraint::Fill(1)])
        .header(Row::new(["", "Each", "Copies"]).fg(DIM))
        .column_spacing(1)
        .row_highlight_style(Style::new().bg(SELECTED).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ");
    frame.render_stateful_widget(table, list, &mut dupes.state);
    if empty && !dupes.searching() {
        let area = Rect { y: list.y + 2, height: 1, ..list };
        frame.render_widget(Paragraph::new("No duplicate files of 1 MB or more here").fg(DIM).alignment(Alignment::Center), area);
    }
    frame.render_widget(
        keys_line(&[
            ("Space", "tick"),
            ("a", "all but one"),
            ("d", "recycle ticked"),
            ("D", "delete ticked"),
            ("e", words::KEY_FILES),
            ("Esc", "back"),
        ]),
        keys,
    );
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let [area] = Layout::horizontal([Constraint::Length(width.min(area.width))]).flex(Flex::Center).areas(area);
    let [area] = Layout::vertical([Constraint::Length(height.min(area.height))]).flex(Flex::Center).areas(area);
    area
}

/// Keep the end of a long path: "...\folder\inner".
fn shorten(path: &str, width: usize) -> String {
    let count = path.chars().count();
    if count <= width {
        return path.to_owned();
    }
    let tail: String = path.chars().skip(count - width.saturating_sub(3)).collect();
    format!("...{tail}")
}
