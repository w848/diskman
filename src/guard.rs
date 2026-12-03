//! Before a delete: does it take away an installed program, or a part of one?
//! Deleting a program's folder leaves its uninstaller entry and startup entry
//! behind, so diskman names the program and offers its uninstaller instead.

use std::path::Path;

use crate::programs;

/// How what's deleted relates to a program.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Relation {
    /// It's the program's own folder.
    Is,
    /// The program is somewhere inside it.
    Contains,
    /// It's a file or folder inside the program's folder.
    PartOf,
}

/// A program the delete would break.
#[derive(Clone, Debug, PartialEq)]
pub struct Owner {
    pub name: String,
    pub relation: Relation,
    /// None for a program known only because it starts with Windows.
    pub uninstall: Option<String>,
}

/// An installed program and its folder.
pub struct Installed {
    pub name: String,
    pub folder: String,
    pub uninstall: String,
}

/// A program that starts with Windows: its file.
pub struct Startup {
    pub name: String,
    pub exe: String,
}

/// The programs that deleting `targets` would break, from what Windows knows now.
pub fn check<'a>(targets: impl IntoIterator<Item = &'a Path>) -> Vec<Owner> {
    let targets: Vec<String> = targets.into_iter().map(|t| t.to_string_lossy().into_owned()).collect();
    owners(&targets, &programs::folders(), &programs::startup())
}

fn owners(targets: &[String], installed: &[Installed], startup: &[Startup]) -> Vec<Owner> {
    let installed: Vec<(String, &Installed)> = installed.iter().map(|p| (normal(&p.folder), p)).collect();
    let startup: Vec<(String, &Startup)> = startup.iter().map(|s| (normal(&s.exe), s)).collect();
    let mut found: Vec<Owner> = Vec::new();
    let mut add = |name: &str, relation, uninstall: Option<&str>| {
        // The same program from two targets or two registry entries: once.
        if !found.iter().any(|o| o.name == name) {
            found.push(Owner { name: name.to_owned(), relation, uninstall: uninstall.map(str::to_owned) });
        }
    };
    for target in targets {
        let target = normal(target);
        // A game inside its launcher's folder is the game, not the launcher:
        // of the programs around the target, only the closest counts.
        let closest = installed.iter().filter(|(folder, _)| inside(&target, folder)).map(|(folder, _)| folder.len()).max();
        let is_program = installed.iter().any(|(folder, _)| *folder == target);
        for (folder, program) in &installed {
            let relation = if *folder == target {
                Relation::Is
            } else if inside(folder, &target) {
                Relation::Contains
            } else if !is_program && inside(&target, folder) && Some(folder.len()) == closest {
                Relation::PartOf
            } else {
                continue;
            };
            add(&program.name, relation, Some(&program.uninstall));
        }
        for (exe, entry) in &startup {
            let known = installed.iter().any(|(folder, _)| inside(exe, folder));
            if !known && *exe == target {
                add(&entry.name, Relation::PartOf, None);
            } else if !known && inside(exe, &target) {
                add(&entry.name, Relation::Contains, None);
            }
        }
    }
    found
}

/// Windows paths compare without case; both slashes are the same.
fn normal(path: &str) -> String {
    let path = path.replace('/', "\\").to_lowercase();
    path.strip_prefix(r"\\?\").unwrap_or(&path).trim_end_matches('\\').to_owned()
}

/// `path` is somewhere under `folder` (both normal). "C:\FlowOther" isn't under "C:\Flow".
fn inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('\\'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(name: &str, folder: &str) -> Installed {
        Installed { name: name.into(), folder: folder.into(), uninstall: format!(r"{folder}\Update.exe --uninstall") }
    }

    fn find(target: &str) -> Vec<(String, Relation)> {
        let installed = [
            program("Flow Launcher", r"C:\Users\me\AppData\Local\FlowLauncher\"),
            program("Steam", r"C:\Games\Steam"),
            program("Some Game", r"C:\Games\Steam\steamapps\common\Some Game"),
        ];
        let startup = [
            Startup { name: "Flow.Launcher".into(), exe: r"C:\Users\me\AppData\Local\FlowLauncher\app-2.1.4\Flow.Launcher.exe".into() },
            Startup { name: "Clock".into(), exe: r"H:\Tools\Clock\clock.exe".into() },
        ];
        owners(&[target.to_owned()], &installed, &startup).into_iter().map(|o| (o.name, o.relation)).collect()
    }

    fn one(name: &str, relation: Relation) -> Vec<(String, Relation)> {
        vec![(name.to_owned(), relation)]
    }

    #[test]
    fn the_folder_of_a_program_any_case_and_slash() {
        for path in [r"C:\Users\me\AppData\Local\FlowLauncher", r"c:\users\ME\appdata\local\flowlauncher", "C:/Users/me/AppData/Local/FlowLauncher/", r"\\?\C:\Users\me\AppData\Local\FlowLauncher"] {
            assert_eq!(find(path), one("Flow Launcher", Relation::Is), "{path}");
        }
    }

    #[test]
    fn a_part_of_a_program() {
        assert_eq!(find(r"C:\Users\me\AppData\Local\FlowLauncher\app-2.1.4"), one("Flow Launcher", Relation::PartOf));
    }

    #[test]
    fn a_folder_around_programs() {
        assert_eq!(find(r"C:\Users\me\AppData"), one("Flow Launcher", Relation::Contains));
        let all = find(r"C:\");
        assert_eq!(all.len(), 3, "{all:?}");
    }

    #[test]
    fn similar_names_and_other_folders_are_fine() {
        for path in [r"C:\Users\me\AppData\Local\Flow", r"C:\Users\me\AppData\Local\FlowLauncherOther", r"C:\Users\me\AppData\Roaming\FlowLauncher", r"D:\Photos"] {
            assert_eq!(find(path), [], "{path}");
        }
    }

    #[test]
    fn only_the_closest_program() {
        assert_eq!(find(r"C:\Games\Steam\steamapps\common\Some Game\data"), one("Some Game", Relation::PartOf));
        assert_eq!(find(r"C:\Games\Steam\steamapps\common\Some Game"), one("Some Game", Relation::Is));
        assert_eq!(find(r"C:\Games\Steam\logs"), one("Steam", Relation::PartOf));
    }

    #[test]
    fn programs_known_only_from_startup() {
        assert_eq!(find(r"H:\Tools\Clock"), one("Clock", Relation::Contains));
        assert_eq!(find(r"H:\Tools\Clock\clock.exe"), one("Clock", Relation::PartOf));
        assert_eq!(find(r"H:\Tools\Clock\notes.txt"), []);
    }
}
