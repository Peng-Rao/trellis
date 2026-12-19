# Trellis

A reference manager for macOS, Linux and Windows, in Rust on Rune. README.md
describes the features; its Architecture section maps the crates.

## Rules

- **Safe Rust only.** Don't add `unsafe` blocks, `unsafe impl`,
  `#[allow(unsafe_code)]`, or dependencies whose use from Trellis needs them.
  Prefer a pure-Rust crate over a C binding. Every crate root has
  `#![forbid(unsafe_code)]`; new crates start with it too. If a task seems to
  need `unsafe`, stop and ask.
- **Rune** (github.com/anomalyco/rune) is the UI framework. It is pre-release
  and published only as git revisions of its `dev` branch: `rune` and
  `rune-kit` name the same URL and the same `rev` in the workspace
  `Cargo.toml`, or two copies get built. Bump them together, on purpose.
- **Exact pins for pre-1.0 PDF crates** (`hayro`). Upgrade on purpose.
- **PDFs:** pages in the reader are drawn by Rune's `PdfPreview` on macOS
  (CoreGraphics) and by hayro elsewhere; text, outline, links, metadata and
  annotations always come from hayro through `trellis-pdfdoc`.
- **Rust 1.100 or later** (`rust-version` in the workspace `Cargo.toml`).
- **The reader** (`crates/reader`) keeps its text-layer and outline code from
  gpui-pdf 0.8.3 (MIT): keep its `LICENSE`.
- The UI thread never blocks: slow work (network, PDFs) runs on Rune's task
  pool (`Trellis::spawn`, the reader's `Job`s) and hands results back.
- `trellis-core` stays free of the UI. Anything that is not drawing belongs
  there or in `trellis-pdf` / `trellis-pdfdoc`.
- Check views headlessly: debug builds take `--snap out.png --scene <name>`
  and use a throwaway sample library (`TRELLIS_SAMPLE_PDF` attaches a PDF,
  `TRELLIS_SAMPLE_PAGE` a reading position, `TRELLIS_SNAP_WINDOW=settings`
  draws the Settings window), never the user's; or the library at
  `TRELLIS_DATA_DIR`. The README's screenshots come from a library made with
  `trellis seed-demo`, with `TRELLIS_SNAP_PAPER` naming the paper scenes
  select and `TRELLIS_SNAP_LIGHTS=1` drawing the window buttons.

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
