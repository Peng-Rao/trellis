# Trellis

A reference manager for macOS, Linux and Windows, in Rust on GPUI. README.md
describes the features; its Architecture section maps the crates.

## Rules

- **Safe Rust only.** Don't add `unsafe` blocks, `unsafe impl`,
  `#[allow(unsafe_code)]`, or dependencies whose use from Trellis needs them.
  Choose a pure-Rust crate over a C binding (PDFs are read and rendered by
  `hayro` for this reason). Every crate root has `#![forbid(unsafe_code)]`;
  new crates start with it too. If a task seems to need `unsafe`, stop and ask.
- **Exact pins for pre-1.0 UI and PDF crates** (`gpui-kit`, `gpui-component`,
  `hayro`). Upgrade them on purpose, together with every crate that shares
  their types.
- **GPUI Fast only.** `gpui-kit` runs with `default-features = false` and the
  `gpui-fast` feature; nothing may enable its default `gpui-pre` backend (the
  official GPUI crates), or two GPUI runtimes end up in the build. The viewer
  in `vendor/gpui-pdf` reaches GPUI through `gpui-kit` the same way.
- **Rust 1.100 or later** (`rust-version` in the workspace `Cargo.toml`).
- **Vendored crates** (`vendor/*`) are wired in through `[patch.crates-io]` in
  the workspace `Cargo.toml`. Mark every change with a `Trellis patch` comment
  and describe it in that crate's `TRELLIS-PATCH.md`.
- Keep network and PDF work off GPUI's executor: run it on the `blocking` pool.
- `trellis-core` stays free of GPUI. Anything that is not drawing belongs there
  or in `trellis-pdf` / `trellis-pdfdoc`.

## Before committing

```sh
cargo fmt --all
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

CI runs the same on macOS, Linux and Windows, with `--profile ci`.

## Conventions

- Commit subjects use Conventional Commits, as in the history: `feat:`,
  `fix(pdf):`, `refactor:`, `perf:`, `release: X.Y.Z`.
- Note user-visible changes in `CHANGELOG.md`, under Added, Changed or Fixed.
  Write the entries for readers, not developers.
- The README has an English and a Chinese version (`README.zh-CN.md`). Change
  both together.
