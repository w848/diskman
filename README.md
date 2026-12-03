# <img src="assets/diskman.png" width="40" alt=""> diskman

See what takes the space on your drives, and free it.

diskman is a terminal app for Windows. It lists your drives and scans a drive or folder on all CPU cores. You can then browse the folder tree biggest first and send what you don't need to the Recycle Bin, or delete it.

After a scan, diskman can also:

- show what grew since the last scan
- add up the space by file type
- find duplicate files
- clean developer caches and old build folders (`node_modules`, `target`...)
- clean the Windows Update files that are safe to delete
- list the programs you haven't used in a long time

![diskman: drives, a scan, what grew, space by file type, duplicates, developer caches, the Windows Update cleanup and the programs list](docs/demo.gif)

*The demo uses made-up drives, folders and programs.*

## Install

With [Scoop](https://scoop.sh):

```sh
scoop bucket add w848 https://github.com/w848/scoop-bucket
scoop install diskman
```

Or download the zip from the [latest release](https://github.com/w848/diskman/releases/latest) and run `diskman.exe`. Windows SmartScreen may warn you the first time, because the program isn't signed.

## Build and run

You need [Rust](https://rustup.rs) 1.88 or newer.

```sh
cargo build --release
```

The program is built as `target\release\diskman.exe`. Run it like this:

```sh
diskman            # start on the list of drives
diskman D:\Games   # scan that folder right away
diskman --help     # short help (-h)
diskman --version  # the version (-V)
```

Run it as administrator to scan protected system folders and to use the Windows Update cleanup.

## Keys

| Key | What it does |
| --- | --- |
| `↑` `↓` or `j` `k` | Move |
| `PgUp` `PgDn` `Home` `End` | Move faster |
| `Enter`, `→` or `l` | Open the folder, or scan the drive |
| `Backspace`, `←` or `h` | Back to the folder above |
| `d` or `Delete` | Move to the Recycle Bin |
| `D` or `Shift+Delete` | Delete permanently |
| `e` | Show in Explorer |
| `s` | Sort by size, by what grew since the last scan, or by name |
| `r` | Scan this folder again |
| `t` | Space by file type in this folder |
| `f` | Duplicate files in this folder |
| `c` | Developer caches and old build folders |
| `w` | Windows Update cleanup |
| `p` | Programs, least recently used first |
| `Esc` | Stop a scan, or go back |
| `?` | Help |
| `q` or `Ctrl+C` | Quit |

You can also use the mouse. Click to select, double-click to open, right-click to go back, and scroll with the wheel.

Each file and folder also shows the day it was created, as day/month/year. In a narrow window, this column is hidden to leave room for the names.

Every delete asks you to confirm first. If what you delete is an installed program, contains one or is part of one, diskman names it and can open its uninstaller instead (`u`). Programs that Windows doesn't list, such as most portable apps, aren't recognized unless they're in the registry's startup list. After a delete, the folder sizes update without a rescan.

## What grew since the last scan

diskman remembers each scan: the files and folders of 1 MB or more, in `%LOCALAPPDATA%\diskman\history`. The next time you scan the same drive or folder, a **Change** column shows how much each item grew or shrank since then, and `s` sorts by it. Growth is yellow, red from 1 GB, and green when something shrank.

An item that was under 1 MB last time shows its whole size as growth.

## Space by file type

Press `t` to add up the folder shown by kind of file: videos, pictures, music, archives, disk images and VMs, installers, programs, game data, documents, code, databases and logs. Each line shows its biggest extensions.

`Enter` lists the biggest files of a kind, wherever they are in the folder. From there, `d` sends one to the Recycle Bin, `D` deletes it, and `e` shows it in Explorer. This uses the scan, so it takes no time.

## Duplicate files

Press `f` to find files of 1 MB or more with the same content in the folder shown. Only files of the same size are read: first their start, then all of them. A file with two names (a hard link) isn't counted as a copy, because deleting one frees nothing.

| Key | What it does |
| --- | --- |
| `Space` | Tick or untick a copy |
| `a` | Tick all copies but one in each group |
| `d` | Move the ticked copies to the Recycle Bin |
| `D` | Delete the ticked copies permanently |
| `e` | Show in Explorer |

One copy of each file always stays: you can't tick them all. `a` keeps the copy whose name looks like the original (not `photo - Copy.jpg` or `photo (1).jpg`). It leaves programs and libraries (`.exe`, `.dll`...) unticked, because each program may need its own copy.

## Developer caches

Press `c` to see what package managers download and builds make. All of it comes back when needed, so it's safe to delete, but a build may take longer the next time.

- **Package caches:** npm, Yarn, pip, uv, Cargo, Gradle, NuGet, Go and Composer. They start ticked. The stores that builds read from (Maven packages, NuGet packages, Go modules) start unticked.
- **Build folders in the last scan:** `node_modules`, Rust and Maven `target`, Gradle `build`, .NET `bin` and `obj`, `.next`, and Python virtual environments. Those of projects not touched in 90 days start ticked.

A folder counts only next to its project file: `target` next to `Cargo.toml`, `node_modules` next to `package.json` with a lock file or `.git`, and so on. Folders of installed programs (`Program Files`, `AppData`...) are never listed, because their `node_modules` is part of the program. Python virtual environments never start ticked, since they hold what you installed by hand.

Scan your projects folder first to see its build folders. This screen doesn't need administrator rights.

## Windows Update cleanup

Press `w` to open the cleanup screen. It lists the Windows Update files that are safe to delete, with their sizes. `Space` ticks or unticks a line, `a` ticks all the safe ones, and `D` deletes everything ticked after you confirm.

| What | Ticked when the screen opens | What diskman does |
| --- | --- | --- |
| Downloaded updates (`Windows\SoftwareDistribution\Download`) | Yes | Empties it. Windows downloads updates again if it needs them. |
| Delivery Optimization cache | Yes | Empties it. |
| Upgrade leftovers (`$Windows.~BT`, `$Windows.~WS`) | Yes | Deletes them. |
| Old versions of updated components (`WinSxS`) | Yes | Runs `DISM /Online /Cleanup-Image /StartComponentCleanup`. This can take 5 to 30 minutes. |
| Previous Windows (`Windows.old`) | No | Deletes it. After that, you can no longer go back to the previous Windows. |

Things to know:

- **Administrator rights:** you need them to delete. Without them, the screen only shows the sizes.
- **Deleted permanently:** these files don't go to the Recycle Bin.
- **Files in use:** files that Windows is using are skipped, and you can delete them after a restart.
- **WinSxS:** its size isn't shown. Most of its files are shared with Windows itself, so adding them up would show far more than it really takes. diskman reports what DISM freed from how much free space the drive gains.
- **No `/ResetBase`:** DISM runs without it, so you can still uninstall updates you've already installed.
- **Never touched:** the rest of `WinSxS` (except through DISM), `Windows\Installer` and `SoftwareDistribution\DataStore`. Windows needs them, and DataStore holds your update history.

## Programs you don't use

Press `p` to see your installed programs, the ones used longest ago first, with their sizes. Programs not used in 90 days or more are shown in yellow.

| Key | What it does |
| --- | --- |
| `Enter` or `u` | Run the program's own uninstaller, after you confirm |
| `x` | Save the list as a CSV file in Documents, with each uninstall command |
| `e` | Open the program's folder |
| `s` | Sort by last use, by size or by name |
| `r` | Read the list again, after an uninstall |

How diskman knows when a program was last used:

- **Launch history:** Windows records the programs you start from the Start menu, the taskbar or Explorer. diskman can always read this.
- **Prefetch:** when diskman runs as administrator, it also reads Prefetch, which notes every program run lately. This includes games started from a launcher and tools run from a terminal.

"No record" means neither of these saw the program start. It doesn't prove the program is never used, so run diskman as administrator for the best picture.

Store apps don't appear in the list, because Windows keeps them elsewhere.

## Tests

```sh
cargo test
```

To make the demo GIF again after changing the screens (this needs ffmpeg):

```sh
cargo run --release --features demo -- --demo-gif docs/demo.gif
```

## License

MIT. See [LICENSE](LICENSE).
