# rs-taskmgr

A native task manager for Windows 11, written in Rust.

- It opens no network connection of its own and has no telemetry or automatic update.
- It runs with the rights of the signed-in user.
- Third-party crates are locked in `Cargo.lock` and checked by `cargo deny check` (`deny.toml`).

## Checks

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo deny check
```

`spikes/` holds throwaway programs, each a Cargo project of its own.
