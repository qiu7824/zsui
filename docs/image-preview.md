# Retained image preview

The optional `image-preview` feature provides an application-owned PNG decoder
and a self-drawn preview node:

```toml
zsui = { git = "https://github.com/qiu7824/zsui", default-features = false, features = [
    "window", "button", "label", "image-preview"
] }
```

```rust
let mut preview = ZsImagePreviewState::new(ZsImagePreviewConfig::default())?;
preview.set_png(ZsImageFrameId::new(revision), png_bytes);

let snapshot = preview.snapshot();
let content = image_preview(&snapshot)
    .image_fit(ZsImageFit::Contain)
    .image_interpolation(NativeImageInterpolation::Smooth);
```

For an already decoded immutable frame, use `image(frame)` directly. This is
the semantic `Image` constructor used by ordinary View code; `image_preview`
adds the application-owned asynchronous PNG decode snapshot without creating a
second renderer or component tree.

## Thumbnails and icons

`ImageFrame::from_png_sized` takes a bounding box in **physical pixels**.
Both dimensions must be positive. The first frame keeps its aspect ratio
and smaller images keep their original size. For example, a 1024 × 1024
source displayed as a 16 × 16 icon retains 1,024 bytes of pixel data.

```rust
use zsui::stable::ImageFrame;

let icon = ImageFrame::from_png_sized(id, png_bytes, 16, 16, 4 * 1024 * 1024)?;
let size = (icon.width(), icon.height(), icon.decoded_bytes());
```

The byte limit checks the source RGBA dimensions before reduction. Ordinary
PNGs are processed by scanline with alpha-weighted color averaging. Interlaced
images and animation subframes may require a full temporary decode. Only the
reduced pixels are retained. For background decoding, use
`preview.set_png_sized(frame_id, png_bytes, width, height)`. The last successful
frame stays visible on failure. Include the target pixel dimensions in cache
keys when one source can appear at multiple sizes or display scales.

## Decoded image cache

Use `stable::ImageFrameCache` with `image-preview` for lists of avatars or
thumbnails. Keep the cache in application state across rebuilds. Decode on
demand in the worker that owns the cache.

```rust
use zsui::stable::{ImageFrame, ImageFrameCache};

let mut frames = ImageFrameCache::new(8 * 1024 * 1024, 256);
let frame = frames.get_or_try_insert_with((id, revision), || {
    ImageFrame::from_png(id, png_bytes, 512 * 1024)
})?;
```

The example limits a single decode to 512 KiB. Total retained pixels are
limited to 8 MiB and 256 entries, evicting the least recently used first.
A larger successful decode can still be displayed without entering the cache.
`set_byte_budget` trims immediately and `clear` releases the cache's references.
The low-level `image` feature exposes `ZsImageFrameCache` for `ZsImageFrame`.
Views can keep displaying shared frames after eviction. Compressed files,
shared buffers held elsewhere and allocator overhead have separate lifetimes.
Services that only need PNG bytes can read the encoded file directly.

## Frame lifecycle

- PNG parsing and pixel conversion run on one owned decoder thread.
- A pending request is replaced by the newest generation before decoding starts.
- A result is published only when its generation is still current.
- The last complete frame remains visible while the next frame is loading.
- Draw-plan clones share immutable premultiplied pixel storage through `Arc`.
- Decoded dimensions are checked against `max_decoded_bytes` before frame
  allocation.

This lifecycle avoids empty intermediate frames. On Win32, the published frame
is drawn into the existing buffered-paint target and presented with the rest of
the draw plan in one update. `WM_ERASEBKGND` remains suppressed.

`ZsImageFit` supports `Contain`, `Cover` and `Stretch`. Geometry is calculated
once in the shared View paint path, so source cropping and destination bounds
are explicit in `NativeDrawImageCommand`.

Win32 consumes premultiplied frames through GDI+, AppKit through Core Graphics
and GTK4 through Cairo. Windows has local compile and smoke coverage; AppKit and
GTK4 raster output still require target screenshots and interaction evidence.

## Verification

```powershell
cargo test --lib --no-default-features --features image-preview
cargo check --example image_preview --no-default-features --features window,button,label,image-preview
cargo run --example image_preview --no-default-features --features window,button,label,image-preview -- --smoke
```
