# Platform-native icons

ZSUI components use `ZsIcon` semantic values. Components do not contain font
code points, platform object pointers or file paths. The selected desktop host
resolves each value through `IconService` and keeps platform-specific lookup in
the backend.

Windows glyph identifiers follow Microsoft's
[Segoe Fluent Icons catalog](https://learn.microsoft.com/en-us/windows/apps/design/iconography/segoe-fluent-icons-font).
`Window` uses the application-window symbol; `Volume` and `Volume2` use distinct
one-wave and two-wave symbols, matching the portable vector variants.

## Resolution order

| Platform | Primary source | Secondary source | Portable fallback |
| --- | --- | --- | --- |
| Windows 11 | Segoe Fluent Icons installed by Windows | Segoe MDL2 Assets | Built-in symbolic vectors; optional MIT SVG catalog |
| Windows 10 | Segoe Fluent Icons when installed | Segoe MDL2 Assets installed by Windows | Built-in symbolic vectors; optional MIT SVG catalog |
| macOS | SF Symbols through AppKit | - | Built-in symbolic vectors; optional MIT SVG catalog |
| Linux `linux-direct` | Built-in Cairo symbolic vectors | Optional freedesktop theme through `linux-system-icons` | Built-in symbolic vectors; optional MIT SVG catalog |
| Linux `linux-gtk` | Current GTK icon theme symbolic icon | - | Built-in symbolic vectors; optional MIT SVG catalog |

No Microsoft or Apple icon font is distributed with ZSUI. Windows checks both the selected GDI font and the requested glyph instead of
assuming that a font family contains every semantic symbol. The
live Windows renderer uses Segoe Fluent Icons first and Segoe MDL2 Assets when
the Fluent family or glyph is unavailable; complete symbolic vectors cover
missing native glyphs without a replacement-character box. DirectWrite uses
grayscale antialiasing for icon runs and restores the previous text mode on
the shared bitmap target. The GDI fallback and optional Rust compositor also
separate icon coverage from subpixel text. Content dismissals use the regular
Cancel glyph. Windows retains control of its native title-bar close button.

On a macOS target, `macos-appkit` includes SF Symbol names plus the portable
fallback catalog. On Linux, the lightweight `linux-direct` profile draws a
complete 16-unit symbolic vector set directly with Cairo. Applications that
require the exact active desktop icon theme opt into `linux-system-icons`,
which adds freedesktop lookup and GdkPixbuf decoding. `linux-gtk` retains GTK
theme lookup for the compatibility backend. The `fluent-icons` feature can
enable the SVG catalog explicitly on any target. This gating keeps SVG loaders
and their dynamic libraries out of an ordinary lightweight Linux process.

## Precompiled application icons

The same `IconAsset` and `icon_source` APIs support three dependency profiles.

| Feature | Input | Runtime dependencies added for drawing the icon |
| --- | --- | --- |
| `static-icons` | A square 8-bit coverage mask or multiple precompiled sizes | None beyond the semantic icon feature |
| `path-icons` | Static masks and typed `IconPathSegment` paths | tiny-skia |
| `custom-icons` | Both of the above and runtime SVG | tiny-skia, resvg, usvg and XML support |

For fixed, single-color artwork, compile the actual SVG once during asset
preparation. From the repository root, this example creates a new file in an
existing output directory. The tool refuses to overwrite an existing file.

```powershell
cargo run --locked --no-default-features --features custom-icons --bin zsui-iconc -- assets/fluent-system-icons/regular/save.svg save.zim "MIT / Microsoft Fluent System Icons" 24,30,36,42,48
```

Enable `static-icons` in the application. The following snippet assumes the
result is beside the Rust source. Retain the license and attribution with the
application's assets. The pack stores only alpha coverage.

```rust
let save = zsui::IconAsset::from_mask_pack(
    zsui::IconAssetId(7),
    include_bytes!("save.zim").as_slice(),
    "MIT / Microsoft Fluent System Icons",
)?;
let control = zsui::button::<()>("Save").icon_source(save).on_click(());
```

For a Cargo build script, use `custom-icons` on the build dependency and
`static-icons` on the application dependency with Cargo resolver 2 or later.
Disable default features on the build dependency. Keep the same source and
version of ZSUI for both dependencies. A minimal `build.rs` can use this code.

```rust
fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=assets/save.svg");
    let icon = zsui::IconAsset::from_svg_file(
        zsui::IconAssetId(7), "assets/save.svg", "MIT / Microsoft Fluent System Icons",
    )?;
    let output = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(output.join("save.zim"), icon.to_mask_pack(&[24, 30, 36, 42, 48])?)?;
    Ok(())
}
```

Pass `include_bytes!(concat!(env!("OUT_DIR"), "/save.zim")).as_slice()`
to `from_mask_pack` at runtime. Keep runtime SVG out of other normal
dependencies when building a parser-free binary.

For a 24 DP icon the listed sizes cover 100%, 125%, 150%, 175% and 200%.
Exact layers are used without resampling. Other sizes use bilinear coverage
from the next larger available layer, falling back to the largest. The
renderer applies the requested tint and opacity and respects high contrast.
For multicolor artwork or files supplied at runtime, keep `custom-icons`.
Use `from_alpha_mask` for one square layer. Packs accept 1–16 distinct sizes
from 1 to 512 pixels and at most 1 MiB in total. Each asset limits decoded
variants to 16 entries and 1 MiB. `clear_raster_cache()` drops those variants.

## Semantic catalog

```toml
[dependencies]
zsui = { git = "https://github.com/qiu7824/zsui", default-features = false, features = [
    "window",
    "button",
    "fluent-icons",
] }
```

Framework and backend code can inspect ordered candidates or use an
availability callback:

```rust
use zsui::{native_icon_candidates, resolve_native_icon, PlatformName, ZsIcon};

let candidates = native_icon_candidates(&PlatformName::Macos, ZsIcon::Save);
assert_eq!(candidates[0].identifier, "square.and.arrow.down");

let source = resolve_native_icon(&PlatformName::Linux, ZsIcon::Copy, &|source| {
    source.identifier == "edit-copy-symbolic"
})?;
# Ok::<(), zsui::ZsuiError>(())
```

Built-in controls also use semantic values. For example, ComboBox requests
`ZsIcon::ChevronDown`, which resolves to Segoe Fluent/MDL2, `chevron.down`, or
`pan-down-symbolic` before using the MIT SVG fallback.
Component profiles keep the interactive slot separate from the visible glyph:
Windows TreeView uses an 8-DP disclosure glyph, while ComboBox and Accordion
use 12-DP trailing chevrons. Accordion uses down/up states in a dedicated
expander header instead of inheriting command-bar icon placement.

Navigation shells use the same typed contract, so application code does not
select a platform glyph or maintain a parallel string icon catalog:

```rust
use zsui::{ZsIcon, ZsNavItemSpec};

let rename = ZsNavItemSpec::new("rename", "Rename")
    .semantic_icon(ZsIcon::Edit);
```

InfoBar uses the semantic `Info`, `Success`, `Warning` and `Error` values rather
than embedding status glyphs in the component. They resolve to the documented
Segoe Fluent Icons code points on Windows, `info.circle`, `checkmark.circle`,
`exclamationmark.triangle` and `exclamationmark.circle` SF Symbols on macOS,
the corresponding GTK `dialog-*`/`emblem-ok-symbolic` names on Linux, or four
selected MIT Fluent System Icons SVG fallbacks.

## Metrics and rendering

`ZsIconRole` selects small/standard/large, navigation, toolbar, status, disclosure
and tree metrics from the current platform profile. `NativeDrawIconCommand::in_slot`
centers the glyph in its independent layout slot. Aspect fitting never stretches
an icon to fill a non-square slot, and role changes do not move its hit target.
View builders accept `icon_role` and `icon_size` for standalone icons and
the artwork in standard, primary, icon-only and toolbar buttons. An explicit
`glyph_size` takes precedence. Standalone icons reserve at least their role
size and grow for larger artwork when unconstrained. Icon-only buttons fit
artwork within their hit area. Labelled buttons include the icon and gap when
measuring the group. On Windows the default leading icon is 16 DP, while
icon-only and toolbar buttons use 20 DP.

UI documents accept `icon_role` or `size`,
with mutually exclusive validation. The stable facade exposes `Icon`, `IconRole`,
`IconSize`, `icon`, `icon_button` and `toolbar_button` without native font details.

Windows composites original RGBA icons with premultiplied alpha. AppKit requests
SF Symbols at the resolved point size and applies semantic tint in an isolated
compositing layer. GTK checks theme availability, loads at physical DPI and
applies symbolic alpha tint. The Linux Direct cache includes the resolved RGBA
color, invalidates on theme changes and is limited to 4 MiB and 512-pixel rasters.
All native renderers have the complete built-in vector fallback.

## Runtime evidence

The Windows fallback paint test checks all 73 semantic icons for nonempty GDI+
pixels; the native layout example exercises light, dark and high-contrast
rendering, including differently tinted instances of one icon. Native target
captures cover all 45 icons in light, dark and high-contrast scenes on
[Win32, AppKit, Linux Direct, Direct Lite and GTK](https://github.com/qiu7824/zsui/actions/runs/39750838016)
at `45f2c6b0d34bcff2d362119a5a26fb4666a11ac5`. AppKit and GTK paint the
framework background behind semantic glyphs, and every scene rejects blank RGB
captures, including transparent glyph-only images. These fixed scenes establish
target rendering evidence; they do not replace manual optical review at every
OS font setting or display scale.

## Licensing

The portable SVG files are a selected subset of Microsoft Fluent UI System
Icons and are licensed under MIT. See
[`THIRD_PARTY_NOTICES.md`](../THIRD_PARTY_NOTICES.md) and the preserved
upstream license files under `third_party/fluentui-system-icons/`.

SF Symbols and GTK theme icons are requested from the operating system at
runtime and are not redistributed by this repository. SF Symbols must remain
on Apple platforms.
