# trellis-reader

The PDF reader in Trellis's tabs, on [Rune](https://github.com/anomalyco/rune).

- **Pages** are drawn on worker threads by Rune's `PdfPreview` on macOS
  (CoreGraphics) and by hayro through `trellis-pdfdoc` elsewhere, or when
  CoreGraphics refuses a file (password-protected, or over 64 MiB). Only the
  pages in view and one either side are kept, as GPU-only images.
- **Text** comes from hayro's glyph positions and lies over each page as a
  Rune `positioned_text` layer, so it selects and copies like any text.
- **Highlights** are anchored by their quote and which occurrence of it on the
  page they are, matched without regard to case or whitespace.
- **Search, outline and links** read the same text and the document's
  outline and link annotations.

`PdfReader` is plain state: its slow work comes out as `Job`s for the app to
run off the UI thread, and what the app must act on comes out as
`ReaderEvent`s.

## Origin

The text-layer (`page_text.rs`) and outline and link (`outline.rs`) code
began in [gpui-pdf](https://github.com/packetThrower/gpui-pdf) 0.8.3 by
packetThrower, under the MIT licence in `LICENSE`. The viewer itself was
rewritten for Rune.
