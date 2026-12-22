# rs-taskmgr

A native task manager for Windows 11, written in Rust.

- It opens no network connection of its own and has no telemetry or automatic update.
- It runs with the rights of the signed-in user.
- Third-party crates are locked in `Cargo.lock` and checked by `cargo deny check` (`deny.toml`).

There is no window yet: the parts below read and arrange the data, and `tm-bench` shows it as text.

| Crate | What it does |
|---|---|
| `tm-core` | Works out rates, changes, the tree, groups, filter and sort. No Windows calls. |
| `tm-collector` | Samples on a background thread and hands out the newest snapshot. No Windows calls. |
| `tm-win` | Reads processes, processors, memory, disks and network from Windows. |
| `tm-bench` | `snapshot`, `collect`, `views` and `watch`: prints what is read, and what it costs. |

```
cargo run --release -p tm-bench -- snapshot --sort memory --top 20
```

## Checks

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo deny check
```

`spikes/` holds throwaway programs, each a Cargo project of its own.
