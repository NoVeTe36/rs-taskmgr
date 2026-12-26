# rs-taskmgr

A native task manager for Windows 11, written in Rust.

- It opens no network connection of its own and has no telemetry or automatic update.
- It runs with the rights of the signed-in user, and as administrator only when asked to.
- Third-party crates are locked in `Cargo.lock` and checked by `cargo deny check` (`deny.toml`).

Everything is in one window. At the top, a tile for each part of the machine shows its last minute:
processors, memory, disks, network and graphics adapters. Below is the list of the processes, and at the
right one panel, for whatever was chosen last: a process, a part of the machine, or the startup apps.

The list shows every process with its icon, as apps, as a tree or as a flat list, with a filter,
sorting, colours for what uses most, and the path and command line of the selected process. It can close, end, suspend, resume and prioritise a process, and end a whole app or
tree after a question. It opens with the rights of the user and asks for no more. When Windows refuses
an action, or in the row at the bottom at any time, it offers to open again as administrator: Windows
asks once, the new window comes up with the same kind of panel and takes the place of the old one, and from then on nothing
asks again until it is closed. The refused action is not repeated by itself. It never stops several background
services at once, such as every `svchost.exe`; for a single one it warns first, and Enter then cancels.

A press on a tile opens its part in large, with each disk and each graphics adapter by itself, and a second
press closes it. How often the numbers are read is chosen in the row at the bottom.

"Khởi động" at the top opens the apps that start with Windows: those in the registry (`Run`) and in the Startup
folders, of this user and of everyone. It turns them on and off the way Windows does, by the value below
`StartupApproved`, and never changes or deletes the entry, the file or the shortcut. An entry of everyone
needs the window with administrator rights. Apps from Microsoft Store and scheduled tasks are
not in the list.

```
cargo run --release -p tm-app
```

Ctrl+F goes to the filter, Esc empties it and then goes back to the list. Tab reaches every button. In
the list, the arrow keys, Page Up, Page Down, Home and End move the selection, Left and Right close
and open a line. Delete asks the selected program to close, Shift+Delete ends it at
once, and the menu key or a right click shows every action. Among the startup apps, Space turns
the selected one on or off, and F5 reads the list again.

| Crate | What it does |
|---|---|
| `tm-core` | Works out rates, changes, the tree, groups, filter and sort. No Windows calls. |
| `tm-collector` | Samples on a background thread and hands out the newest snapshot. No Windows calls. |
| `tm-win` | Reads processes, processors, memory, disks, network, graphics adapters, icons and startup apps from Windows, and acts on processes and startup apps. |
| `tm-ui` | The window, on GPUI. No Windows calls of its own. |
| `tm-app` | `rs-taskmgr.exe`: gives the window what `tm-win` reads. |
| `tm-bench` | Measures the parts and the window, and prints what is read as text. |

`docs/decisions` records what was measured and decided, `docs/ui-checklist.md` what only a person can
check.

## Setup program

`installer/` makes `rs-taskmgr-<version>-setup.exe` with Inno Setup 6. It installs in Program Files, since the program can start itself again as an administrator, and
other programs must not be able to replace it. An open
program is never closed by it, and an older version never replaces a newer one. It goes online for nothing.

To release, set the version in `Cargo.toml`, then push the tag `v<version>`. GitHub builds, installs,
updates and removes it, and puts the setup program and its SHA-256 in a draft release to publish by hand.

The setup program is not signed yet, so Windows warns about an unknown publisher. With a certificate for
signing code in the certificate store of the person:

```
cargo build --locked --release -p tm-app
cargo about generate --locked --fail -m crates/tm-app/Cargo.toml -c installer/about.toml -o THIRD-PARTY-NOTICES.html installer/about.hbs
installer/build.ps1 -Exe target/release/rs-taskmgr.exe -Notices THIRD-PARTY-NOTICES.html -Out out -Thumbprint <thumbprint>
```

## Checks

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo deny check
```

`ci/measure.ps1` measures the window. It needs `rs-taskmgr.exe`, `tm-bench.exe` and a second build of
the app with `--features measure`, named `rs-taskmgr-measure.exe`, in one folder.

## License

Copyright 2026 Nguyen Viet Tung. Licensed under the [Apache License 2.0](LICENSE).

- `crates/tm-ui/src/input.rs` is adapted from GPUI, copyright Zed Industries, Inc., Apache-2.0.
- `installer/Vietnamese.isl` is a translation for Inno Setup by Memecoder, under the
  [Inno Setup License](https://github.com/jrsoftware/issrc/blob/main/license.txt).
- The skills in `.claude/skills/` come from [BeautifulRust](https://github.com/morganlinton/BeautifulRust),
  copyright Morgan Linton, MIT. Each folder has its license.

Weaknesses are reported as [SECURITY.md](SECURITY.md) says.
