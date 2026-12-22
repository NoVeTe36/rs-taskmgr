# Rust skills

The skills `rust-port`, `rust-best-practices` and `rust-review` in `.claude/skills/` are
unmodified copies from https://github.com/morganlinton/BeautifulRust (MIT), version 1.6.0,
commit `355776404b0a115df476401f86e3cbe2bc9cd15d`. The upstream `evals/` folders, lint
config and MCP server are left out on purpose. To update them, read the upstream diff
first, then copy the new version and change the commit above.

Where the skills and this project disagree, the project wins:

- Production code uses neither `.unwrap()` nor `.expect()`. The skills allow
  `.expect("reason")` and `.lock().expect("lock poisoned")`; this project does not. Return
  an error with context instead: `thiserror` in library crates, `anyhow` in binary crates.
- Keep the lints in the workspace `Cargo.toml`. Do not replace them with the
  BeautifulRust `lints.toml`, which allows `expect`.
