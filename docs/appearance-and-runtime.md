# Application appearance and retained updates

ZSUI's native profile is the default appearance. Application code can change
palette, typography, density, tab treatment and state styles without replacing
standard control behavior with custom drawing.

## Appearance priority

`AppTheme::new(Appearance)` applies to a subtree. Nested themes inherit missing
properties from their parent. `Element::appearance` / `ViewNode::appearance`
override one element. Explicit instance layout dimensions and padding continue
to determine layout; theme defaults fill missing layout values.

`StateStyles` resolves normal, selected, hover, pressed, keyboard-visible focus,
invalid and disabled rules in that order. Disabled controls do not acquire
native pointer/focus state. Application state can supply `visual_state` and
`invalid`; these modify visuals, while enablement, actions and semantic state
remain owned by the existing control APIs.

Semantic palette overrides retain their role alongside the application color.
The native high-contrast palette takes precedence. Text, icon and vector tint
overrides follow the same high-contrast rule.

```rust,no_run
use zsui::prelude::*;
let theme = AppTheme::new(
    Appearance::default()
        .color(ColorRole::Accent, Color::rgb(120, 65, 185))
        .font(FontSpec::family("Microsoft YaHei UI")
            .fallback("Noto Sans CJK SC")
            .fallback("Segoe UI Emoji")
            .size(Dp::new(14.0))
            .line_height(Dp::new(22.0)))
        .tabs(TabAppearance::Pill)
        .focus(FocusAppearance::Outline)
);
```

`TabAppearance` supports the platform preset, underline, filled, pill and
segmented treatments. `FocusAppearance` supports the platform preset, outline,
underline or no focus chrome; it does not change focus routing. Applications
that remove focus chrome should provide an equivalent visible focus state.
`ControlDensity` changes default logical control extents. Explicit View dimensions
retain precedence.

## Typography

`FontSpec` declares an ordered family list, logical size, line height and weight.
An empty family list retains semantic `TextRole` family selection. Explicit
families retain the host's system fallback after the declared list. The Rust
shaper selects a declared face that supports each grapheme, keeps adjacent spans
together for shaping and includes the entire family list in layout cache keys.
Pango and AppKit use native family/cascade descriptors.

The same font declaration reaches native measurement, retained painting and the
text input shaper. Text measurement cache identity includes the font declaration.
Editable line geometry uses the resolved size and line height for caret,
selection, viewport and IME positioning. Placeholder text inherits the same
typography but remains outside the value and undo journal.
Line height is clamped to the resolved font size in layout, paint and input
geometry. Compact density reduces surrounding chrome without shrinking the
resolved text line.

No-wrap ellipsis is performed by the Rust text engine. It shapes the ellipsis
with the same family, weight, scale and raster policy, selects grapheme-safe
prefixes and maps visible clusters back to the original text. Overflow alone
does not switch the Windows paint path to another text renderer. Explicit native
failure fallbacks remain available.

## Icons

The semantic catalog includes display, window, camera, microphone, volume,
playback, recording, message and account symbols. Applications should select the
matching semantic identity instead of substituting an unrelated icon.

The optional `static-icons` feature provides `IconAsset`, `IconAssetId` and
`IconSource` with [precompiled masks](native-icons.md#precompiled-application-icons).
`path-icons` adds typed paths through tiny-skia. `custom-icons` also accepts
SVG strings and files. All constructors return typed errors.
Resources must include a license or ownership declaration. SVG input is limited
to self-contained vector geometry; text, embedded images, scripting, animation,
filters and external references are rejected. Parsing occurs once per resource.
Raster caches are local to the resource and bounded to 16 entries and 1 MiB.

Use `icon_source` on a standard icon or button. `MenuSpec::command_icon` associates
resources with typed commands in framework-rendered menu flyouts. Native system
menu surfaces retain their platform menu contract.

Standard and primary buttons center the leading icon and label together.
Extra width stays outside that group. The label uses its native advance at
the current font and scale. On Windows, a 16 DP leading icon and a 6 DP gap
pair with the 14 DP label in a 32 DP button. Use `gap` for a different
spacing or `icon_role(IconRole::Standard)` for a 20 DP Windows glyph.
The taller of the label and icon sets the content height. Explicit padding
replaces the platform insets on both axes.

Icon-only buttons keep their square hit area. Toolbar actions remain
start-aligned and use the platform command-bar metrics. Use the same
button family for peer actions that should share a baseline and type size.
For `button_with_content`, the decorative subtree determines the content size
and the accessible name is independent of that measurement. Optical ink bounds
are measured separately: equal allocation sizes do not imply identical visible
contours, internal whitespace or stroke weight.

## Responsive layout

With the `grid` feature, `responsive_grid` computes the column count from its
own inner width on each layout, including nested layouts and DPI changes.
Children keep their order and IDs. A single column can shrink below the
requested wrapping threshold as far as the children's minimums permit.

```rust
use zsui::prelude::*;

let actions = responsive_grid(Dp::new(148.0), [
    button::<()>("保存 Save"),
    button("Preview"),
    button("Export"),
])
.gap(Dp::new(8.0))
.row_gap(Dp::new(12.0))
.max_columns(3);
```

The columns share the available width. Each row uses its tallest child after
text wrapping. Shorter buttons are centered vertically in their row by
default. Other children start at the top. Use `align` to choose an explicit
start, center or end alignment. Fixed child sizes and maximum dimensions still apply. Use
`column_gap` or `row_gap` to override either axis independently.

## Skipping unchanged updates

`window(...).stateful_by(state, key, view, update)` compares the key before and
after each message. Choose a small value covering all inputs to the view,
including callbacks. For example, a repeated selection can keep the same UI
while recording the activation in application state.

```rust
use zsui::prelude::*;

let window = window("Selection").stateful_by(
    (false, 0_u64),
    |state| state.0,
    |state| button(if state.0 { "Selected" } else { "Select" }).on_click(()),
    |state, (), _| {
        state.0 = true;
        state.1 += 1;
    },
);
```

Existing `stateful` and `stateful_with_commands` callbacks rebuild by default.
Call `cx.skip_rebuild()` for a message that leaves the view inputs unchanged.
Commands, focus requests and effects are still delivered. A changed message
in the same batch or an explicit `invalidate_subtree` forces a rebuild.
Retained controls can still repaint or relayout, for example after scrolling.
Explicit background refreshes and restoration of released views remain independent.

## Retained subtrees

`memoized(id, revision, build)` makes subtree construction conditional on a strong
identity and an explicit revision. All captured data and callback dependencies
must participate in that revision. `UpdateContext::invalidate_subtree` forces a
rebuild independently of the revision.

`memoized_by(id, dependencies, |deps| ...)` compares an owned value or tuple
by type and equality. Its builder receives the same value used for comparison.
Include inputs to message handlers in that value. An unchanged branch reuses
its intrinsic size measurements and layout when its environment and constraints
match. The [save card](../examples/save_card.rs) keeps its button separate
from the count that changes on activation.

Unchanged subtrees retain their existing controls and layout output. Bounds, DPI,
typography, style and relevant native text measurements invalidate cached layout.
Measurements for unrelated text do not invalidate a subtree. Normal View
construction remains the unconditional fallback. `LiveViewUpdate::work` reports
rebuilding and layout work; it is distinct from native frame time and process
memory.

Live updates retain node bounds directly. Explicit layout queries return a
flattened geometry snapshot. Memoized subtrees reuse their geometry and scroll
state across ordinary rebuilds and check the retained scene when native text
measurements change.

Tooltip and explicit accessibility metadata are allocated only when used.
Memory comparisons include strings, child vectors, memo state and optional
metadata, rather than reporting only the inline node size.

## Frame scheduling

Attach one `InvalidationHandle` to a stateful window. A worker publishes its
state and calls `request_rebuild()`. The first pending request wakes that
window. Subsequent calls share the request until the UI thread starts building
the frame. A request made while the builder runs schedules a later frame.
Suspended views claim their old request before rebuilding on restore.
Application commands have an independent wake so a hidden window can still
receive a restore or close command.

For repeated worker results, `handle.publish_if_changed(&snapshot, next)?`
compares an application-owned `Mutex<T>` with a new `T: PartialEq` snapshot.
Unchanged values do not wake the host. A changed snapshot is visible before
the wake, and the lock is released before calling the host. The return value
reports a change even when another worker already requested the next frame.

The frame boundary is the host draw callback (`WM_PAINT`, AppKit `drawRect:`,
Winit `RedrawRequested` or the GTK drawing area). This is demand-driven. There
is no fixed frame rate, display synchronization guarantee or idle polling.
Pointer movement still updates hit testing immediately. Pure hover changes
share one drawing plan using the last target. A pending worker rebuild includes
that target in the same plan. Clicks, text edits, IME transactions and other
typed messages retain their order and can require synchronous layout or plans.
Painting keeps an active drag and IME preedit intact. A notification between
pointer events does not end a drag. Suspending a view clears its pointer
capture so a later move cannot finish an old gesture.

Win32 keeps the plan from the first change and the most recent plan for each
window. At paint time it computes their damage once, then adds the result to
the system update region before buffered painting. A change that reverts before
paint contributes no damage. Exposed pixels and resized surfaces still repaint.
Per-pixel alpha windows present the final Direct2D surface as a whole, even
when the internal paint has no GDI update rectangle. Initial setup still prepares
the surface before showing it. The synchronous low-level host refresh remains
available to manual host drivers.

Use `release_view_when_hidden()` on a stateful window when the application can
rebuild its interface from retained state. The regular and smoke launchers
transfer the initial scene to the window. Suspending the view releases its
drawing plan, text measurements and transient editing state, including undo
history. Win32 also releases the hidden layered surface. Restoration rebuilds
from the latest application state. Explicit widget IDs preserve uncontrolled
scroll offsets and the logical selection and viewport of a still-focused,
compatible plain editor. Controlled offsets take precedence. A changed
editor kind, password, capture or preedit never inherits an editing session.
This policy does not activate a background application. The default policy keeps the view alive.
An explicitly managed `NativeWindowHost` retains its inspectable launch records
until its owner replaces or drops them.

## Damage regions

Damage calculation compares ordered visible commands and their effective clips.
Separate edits retain separate rectangles, including both the old and new
positions of moved content. The default Win32 CPU path reads the paint DC's
update region and replays each visible rectangle into a buffer. Integrated
captions also apply the DWM alpha mask to each updated buffer.
Insertions, deletions and changed middle spans invalidate their previous and next
footprints. The native buffered renderer replays intersecting content in scene
order, preserving overlap and alpha composition. Theme/typography changes,
native surface changes, malformed clips and exceptionally large command streams
retain a full repaint fallback. Identical plans take an allocation-free fast path.

## Text input and clipboard

A text or password field fills its column under automatic alignment. In rows,
explicit flex weights take precedence. Otherwise unconstrained editors share
the spare width. Fixed widths and maximums still apply. Use explicit start,
center or end alignment for a compact field in a column. The current value
never sets the field width. Long single-line values use the editing viewport.
Drawing, native pointer hits, caret and IME placement use the same insets,
including the platform's asymmetric default padding. While padding leaves no
room for text, the field retains its value and selection and hides the caret.
Rounded controls include the full border inside their layout rectangle. The
stroke path moves inward by half the pen width, including half-pixel offsets
for odd widths. Clipping an editor to its cell preserves all four edges.

Desktop editors handle select all, copy, paste, cut and undo through the
platform's primary modifier with A, C, V, X and Z. The modifier is Ctrl on
Windows and Linux and Command on macOS. Password input allows select all
and paste, and blocks copy, cut and history. Plain-text editing remains
available with `default-features = false` when the native host and editor
are enabled. The default `clipboard` feature also provides the direct system
clipboard service for text and images. File lists require `clipboard-files`.

Editor paste requests plain text only. Single-line fields discard line breaks,
tabs and other control characters. Multiline fields preserve tabs and normalize
CRLF, CR, LF, NEL and Unicode line and paragraph separators to LF. Clipboard
control characters never execute editing commands. If no usable text remains,
the current selection, value and undo history stay intact. A paste replacing
a selection can be undone in one step, including the selection direction.

## Undo and redo

Editable plain text uses a grapheme-span delta journal, bounded to 100 transactions
and 1 MiB of journal data. One current-value mirror detects external controlled
replacements exactly; its size is proportional to the current document and is
reported separately from journal growth. Oversized replacements clear older
history instead of retaining an unbounded snapshot.

Each native input transaction, including an IME commit or paste, is one undo
unit; unrelated transactions are not time-merged. Undo and redo restore both
content and selection. A new edit clears redo, and an external replacement or
widget change clears incompatible history. Primary+Y and Primary+Shift+Z request
redo. Sensitive inputs retain no undo/redo history and do not expose copy/cut.

## Examples and verification

`appearance_styles` uses standard stable controls for three appearances sharing
one update function. It is an interactive example intended for a user to launch.

`appearance_offscreen_proof <absolute-output-directory>` uses memory DCs and
creates no UI window. It writes control images and icon grids at 16, 18, 20, 24
and 32 DP and 100%, 125%, 150% and 200% scale. Reports identify the actual icon
source, allocation, ink extent and centroid. The existing text geometry proof
compares fixed fonts, sizes, weights and scales against DirectWrite. Pixel
differences and geometric/font-selection differences remain separate evidence.

Model and offscreen tests cover theme priority, control states, focus semantics,
font-aware measurement, memo invalidation, delta history and damage bounds.
Native interactive verification remains a separate target evidence layer.

### Allocation and work measurements

The Windows x64 measurement uses Rust 1.99.0, `full`, and the test profile with
debug information disabled. The comparison keeps identical payload types,
strings and child-vector capacities; the baseline retains tooltip and
accessibility fields inline. Ordinary nodes occupy 736 inline bytes versus
872 in that baseline representation.

| Scene | Nodes | Baseline owned bytes | Current owned bytes |
| --- | ---: | ---: | ---: |
| Labels | 1,001 | 894,000 | 758,000 |
| Buttons | 1,001 | 886,000 | 750,000 |
| Mixed form with sparse tooltip/accessibility metadata | 801 | 878,220 | 746,220 |

These allocation measurements include indirect storage. Baseline conversion
allocation counts are recorded separately from current construction counts.
The offscreen executable reports process memory independently.

The nested memo regression rebuilds four of six nodes and reuses two layout
nodes when one nested subtree is invalidated; the unaffected sibling keeps its
geometry. Revision changes preserve scroll offsets. The generated work report
records model update/layout time separately from native frame time.

### Windows release update workloads

Twelve alternating process pairs ran 32 warm-up updates followed by 256 timed
updates per process on Windows 11 x64. The list workload dispatches a typed
event and lays out a changing counter beside 1,000 retained labels with
explicit IDs. Common regenerates the invoice shell's draw plan. The large-text
case refreshes the multilingual page and regenerates its draw plan. The two
page cases produced byte-identical 96 DPI offscreen RGBA images across versions.

| Workload | Private Bytes (KiB), baseline → candidate | Allocations or growths per update | Median update (µs) | p95 update (µs) |
| --- | ---: | ---: | ---: | ---: |
| Memoized list | 1,130 → 992 | 356 → 18 | 945.15 → 795.65 | 1,061.55 → 888.85 |
| Common | 1,750 → 1,720 | 152 → 152 | 23.90 → 24.50 | 26.25 → 27.35 |
| Large text | 1,862 → 1,728 | 44 → 40 | 35.75 → 35.20 | 43.15 → 42.05 |

The list's live Rust allocations fell from 381,898 to 268,104 bytes. Its paired
95% interval for the median update was −170.7 to −139.8 µs. The interval for
p95 included zero, as did the interval for Common private memory. Neither page
reached the 512 KiB savings target. Native presentation, first frame and
compositor latency require a separate windowed measurement. The
[raw pairs, build identities and confidence intervals](quality/authoring-update-performance-windows.json)
record the workload-specific measurement boundaries.

The icon proof covers 4,380 cases across 73 semantic icons, five logical sizes,
four scales and three sources. The measured Windows run has no blank or
out-of-allocation ink. Font geometry remains a separate matrix: 61 of 66 cases
meet the strict geometry threshold, with the five remaining cases described in
[Text rendering](text-rendering.md#acceptance-order).
