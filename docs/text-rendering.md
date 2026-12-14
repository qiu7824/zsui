# Text rendering

ZSUI owns the text contract and its retained resources; a platform backend owns
the final native experience. Font discovery, fallback, shaping, line breaking,
layout geometry, glyph rasterization and platform presentation are separate
stages, but measure, paint, caret, selection, IME and accessibility must consume
the same retained layout result. A renderer is not considered correct because
one font or one Latin sentence looks acceptable.

## Production text mechanism

Windows uses DirectWrite by default. The same native layout settings drive
measurement, rasterization, caret positions, selection and IME geometry.
The editor translates UTF-16 positions at grapheme boundaries to the shared
Rust scalar indices. DirectWrite uses a per-window scratch bitmap of at most
512 × 64 BGRA pixels (128 KiB) on the production path. Each text run keeps
one layout across tiles. The window still presents one buffered update.

The portable `ZsRustTextEngine` remains available through `windows-rust-text`
and Linux Lite. Each renderer owns its text context. Its pipeline follows.

```text
TextStyle + text + constraints + DPI
                 |
                 v
      family/weight/fallback resolution
                 |
                 v
       HarfRust shaping and line layout
                 |
                 v
       Arc<ZsRustTextLayout> geometry
          |                     |
          v                     v
 measure/caret/IME      hinted glyph raster
                                |
                                v
                  native buffered compositor
```

The production layout contains intrinsic size, overflow flags, line geometry
and compact glyph IDs, UTF-8 cluster ranges, direction, origins and advances.
Visual lines receive unique indices even when several wrapped lines originate
from one source paragraph. Exact shaper positions are retained for hit testing,
caret/selection and vector geometry; separately quantized raster-cache origins
are private implementation data and never replace the layout geometry.
The Windows metric policy derives GPOS pair corrections from the selected
OpenType face instead of font-name exceptions, preserves one baseline phase for
all visual lines of a source paragraph, and retains wrap-separating ASCII spaces
as zero-ink glyphs so caret and selection geometry still cover every source
byte. When a semibold-or-heavier request has neither a suitable family face nor
a `wght` axis, visible glyphs retain a bounded synthetic-bold strength in both
their advances and raster-cache key; whitespace and zero-advance marks are not
artificially widened.
Resolved font-family/PostScript strings, JSON schemas, SVG paths and
pixel-difference buffers are absent from retained production layouts unless the
development-only proof feature is enabled. The requested family remains part of
the layout-cache key. Paint color is deliberately excluded from that key, so
theme changes reuse geometry and only change composition.

The context retains two independently bounded LRU caches:

| Cache | Default entry limit | Default byte limit | Ownership |
| --- | ---: | ---: | --- |
| Layout | 256 | 2 MiB | `Arc<ZsRustTextLayout>` shared by measure and paint |
| Glyph image | 2,048 | 4 MiB | `Arc<Image>`; cache hits do not clone pixel buffers |

Both entry limits and retained-payload byte budgets are enforceable at runtime;
the byte counters are cache accounting, not a promise about allocator or font
database RSS. Oversized entries are not retained, eviction is
least-recently-used, clearing glyph images does not invalidate an owned layout,
and `ZsTextCacheStats` exposes hit/miss/eviction counters for framework
diagnostics. The Win32 adapter initializes this context on first measure or
draw, and `WindowsGdiRenderer::text_layout()` returns a facade backed by the
same per-window resource cache. View layout measurement uses that same
per-window cache: the window's View route owns it and the painter adopts it,
so one `FontSystem` serves measuring and painting for the window's lifetime.
Measurement resolves the installed UI and icon families (probed once through a
memory DC), the same faces the painter draws with. Linux Direct Lite also owns one shared context
for menu measurement, final-surface drawing, typography metrics and text-input
caret/selection geometry; it no longer constructs a second `FontSystem`,
`Buffer` or `SwashCache` path beside the ZSUI engine.

## Windows paths

| Cargo feature | Layout and raster source | Presentation |
| --- | --- | --- |
| `windows-gdi` | Bounded GDI fallback | Existing buffered Win32 DIB |
| `windows-host` | Win32 host and GDI fallback without an additional text engine | Existing buffered Win32 DIB |
| `windows-win32` | `windows-host` plus `windows-directwrite`, selected by `window` and `desktop-native` | Existing buffered Win32 DIB |
| `windows-directwrite` | Windows system text implementation and comparison reference | Existing buffered Win32 DIB |
| `windows-rust-text` | Optional ZSUI Rust pipeline using HarfRust, skrifa and Swash | Existing buffered Win32 DIB |
| `windows-font-sharing` | Experimental read-only font mappings shared across windows on one UI thread | Opt-in addition to `windows-rust-text`; not part of defaults or `full` |
| `linux-direct-lite` | The same retained ZSUI Rust pipeline | Final tiny-skia/Softbuffer surface |
| `rust-text-proof` | Development-only proof data/functions on top of `rust-text` | No application presentation |
| `windows-text-proof` | DirectWrite reference plus `rust-text-proof` | PNG, JSON and SVG evidence |

Cargo features are additive. If both renderers are selected, an explicit
`windows-rust-text` takes priority, followed by DirectWrite and GDI.
For a Windows Rust-only build use `default-features = false` and
`features = ["windows-host", "windows-rust-text", "button", "label"]`.
The `windows-host` switch by itself provides the GDI/Uniscribe fallback.
Use `window` for the usual portable application and `windows-win32` for
an explicitly Windows-only application with DirectWrite.

The optional Rust renderer borrows the final buffered
DIB for direct Rust text composition; other DCs and complex clips use a
scratch tile capped at 128 KiB. GDI remains the fallback for unsupported
overflowing ellipsis behavior. The platform adapter selects the Windows
line-metric policy; other platforms must not inherit Windows typography
conventions merely because they reuse the portable engine.

Windows `release_view_when_hidden()` also drops renderer text and GDI caches;
they initialize lazily after restoration. Whole-frame buffered presentation
remains intact. [Memory ownership](memory-ownership.md) describes the measured
lifecycle, per-window ownership and constraints on further cache sharing.

Backends may composite a retained layout directly into a larger BGRA software
surface with a physical origin and clip. This path reuses the glyph cache and
does not allocate a temporary text bitmap for every draw command. Windows
follows the user's font-smoothing settings: ClearType selects subpixel RGB or
BGR from the configured stripe order, while standard or disabled smoothing
(common in remote sessions) selects grayscale; icon glyphs are always
grayscale. Linux Lite deliberately selects grayscale while retaining its GTK
typography metrics and native window/input/service behavior.

## Glyph rasterization

Monochrome outlines are hinted through skrifa and rasterized by zeno; color
glyph layers and bitmaps, and the rare synthetic-bold glyph, keep swash's
renderer. Hinting uses the smooth LCD target with linear metrics, so advances
never change. The remaining choice is the TrueType `GETINFO` symmetric
smoothing bit, which tells bytecode whether the rasterizer also antialiases
vertically. When it is set, ClearType-era faces keep fractional horizontal
stems, and an area rasterizer paints a soft second row under every stroke.
FreeType reports it unconditionally, and Linux Lite keeps that convention. The
Windows line-metric policy follows DirectWrite instead: the face's `gasp` range
for the current ppem decides. Microsoft YaHei UI therefore draws whole-pixel
horizontal strokes up to 21 ppem, exactly as DirectWrite's natural ClearType
mode does, while Segoe UI above 19 ppem and Segoe UI Variable from 8 to 50
ppem request symmetric smoothing on both renderers.

Subpixel masks measure each channel at its physical stripe: on an RGB panel the
red channel samples the left third of a pixel and blue the right third. The
mask is widened by that third of a pixel so the outer stripes of a glyph's
first and last stems are not clipped.

`rust-text` is a production capability. `rust-text-proof` and
`windows-text-proof` are framework-development features used by examples, tools
and CI only. Applications and release feature bundles must not enable proof,
and proof output must never be presented as an alternative runtime renderer or
serialized UI format.

## Multi-font proof matrix

This section describes framework development and CI, not an application build
mode.

Run the Windows oracle suite with:

```powershell
cargo run --example text_geometry_proof `
  --no-default-features `
  --features windows-text-proof `
  -- target/text-proof
```

The suite currently combines 11 corpora with six size, line-height, weight and
DPI variants, producing 66 cases. It covers:

- Segoe UI Latin, kerning, ligatures, punctuation and numerals;
- Microsoft YaHei UI simplified Chinese;
- Yu Gothic UI Japanese and Malgun Gothic Korean;
- Segoe UI Arabic and Hebrew bidirectional runs;
- Nirmala UI Devanagari and Leelawadee UI Thai shaping;
- Segoe UI Emoji color/ZWJ and variation-selector sequences;
- Consolas code and punctuation;
- mixed fallback, bidirectional text and constrained wrapping.

The six variants exercise caption, body, title and display sizes; regular,
semibold and bold requests; 100%, 125%, 150% and 200% scale factors; and fixed
line heights. Every case fixes text, box dimensions, wrapping, weight and DPI.

Each case emits:

- `directwrite.json` and `rust.json` for lines, resolved font faces, glyph IDs,
  clusters, origins and advances;
- `geometry-diff.json` and `geometry-overlay.svg` for structural comparison;
- `directwrite.png`, `rust-subpixel.png` and `pixel-difference.png` for final
  raster comparison;
- `rust-outlines.svg` for outline inspection independent of antialiasing.

`summary.json` aggregates the entire matrix. The reference PNG is rendered by
DirectWrite into a real Windows DIB; it is not produced from the Rust draw
plan.

## Acceptance order

Text changes are evaluated in this order:

1. requested family resolves to the intended physical face for every run;
2. fallback face, glyph ID, cluster range, direction and line break agree;
3. baselines, glyph origins and advances satisfy the scale-aware tolerance;
4. critical glyph regions satisfy calibrated pixel thresholds;
5. the complete line image satisfies a looser antialiasing tolerance.

Pixel similarity cannot excuse a different font, glyph sequence or line break.
Conversely, a subpixel edge difference does not invalidate otherwise identical
geometry. Animated content, carets and time-dependent text must be frozen or
masked before comparison.

Geometry comparison pairs glyphs by visual line, UTF-8 cluster, glyph ID and
physical face before measuring origins. One backend omitting a trailing wrap
space therefore remains a local count/line-break failure instead of shifting
every later pair. A geometry pass also requires exact glyph and face identity;
the tolerance applies only to placement of already matched glyphs.

The Rust candidate is experimental until the complete matrix is stable. A
single passing UI font, script, size or DPI is only path evidence and must not
be reported as renderer parity.

The 2026-11-16 66-case Windows run passes geometry tolerance in 61 cases and has
exact resolved faces and glyph IDs in 62 cases. All Latin, Chinese, Japanese,
Korean, Arabic, Hebrew, Devanagari, Thai and Consolas cases pass. The retained
rules now cover mixed-script Kana GPOS pairs, DirectWrite-compatible RTL pair
placement, visible-glyph synthetic bold, wrap-separating spaces and paragraph
baseline phase. Four remaining weighted emoji and mixed semibold cases select
different CJK/fallback physical faces. A fifth, bold emoji case matches the
faces and glyph IDs but retains an origin difference of 1.116 px. Matched
advances differ by at most 0.0011 px. Maximum pixel
difference is 8.47%, and the largest matched-origin delta is 5.342 px after the
different fallback face changes earlier advances. These numbers are development
evidence. The five differences remain tracked for the optional Rust backend.
The reference always draws to a single DirectWrite bitmap, independent of
the production tile size.

## Font matching rule

Font weight is resolved inside the requested family before shaping. This is
required for families without an exact semibold face: a 600 request for
Consolas or Microsoft YaHei UI must choose the closest face in that family,
not silently switch the Latin portion to an unrelated family. The resolved
PostScript name and face index remain in every glyph proof so fallback changes
are visible.

Variable-font axes are honored before synthesis. Visible-glyph synthetic bold
is retained when no semibold face or weight axis exists; optical sizing and
platform fallback ordering remain explicit compatibility work. They must be
added to the proof schema and matrix rather than hidden behind appearance-only
tuning.
