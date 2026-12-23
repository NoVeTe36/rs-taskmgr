# rs-taskmgr

A native task manager for Windows 11, written in Rust.

- It opens no network connection of its own and has no telemetry or automatic update.
- It runs with the rights of the signed-in user.
- Third-party crates are locked in `Cargo.lock` and checked by `cargo deny check` (`deny.toml`).

The window shows every process with its icon, as apps, as a tree or as a flat list, with a filter,
sorting, the load of the whole machine with its last minute, and the path and command line of the
selected process. It can close, end, suspend, resume and prioritise a process, and end a whole app or
tree after a question. When Windows refuses, it offers to do that one action as administrator. The
window itself has no such rights, unless you choose in the menu to open it again with them. It does not show startup apps yet.

```
cargo run --release -p tm-app
```

Ctrl+F goes to the filter, Esc empties it and then goes back to the list. Tab reaches every button. In
the list, the arrow keys, Page Up, Page Down, Home and End move the selection, Left and Right close
and open a line. Delete asks the selected program to close, Shift+Delete ends it at
once, and the menu key or a right click shows every action.

| Crate | What it does |
|---|---|
| `tm-core` | Works out rates, changes, the tree, groups, filter and sort. No Windows calls. |
| `tm-collector` | Samples on a background thread and hands out the newest snapshot. No Windows calls. |
| `tm-win` | Reads processes, processors, memory, disks, network and icons from Windows, and acts on processes. |
| `tm-ui` | The window, on GPUI. No Windows calls of its own. |
| `tm-app` | `rs-taskmgr.exe`: gives the window what `tm-win` reads. |
| `tm-bench` | Measures the parts and the window, and prints what is read as text. |

`docs/decisions` records what was measured and decided, `docs/ui-checklist.md` what only a person can
check.

## Checks

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo deny check
```

`ci/measure.ps1` measures the window. It needs `rs-taskmgr.exe`, `tm-bench.exe` and a second build of
the app with `--features measure`, named `rs-taskmgr-measure.exe`, in one folder.
