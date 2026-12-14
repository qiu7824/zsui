# ZSUI AI Bootstrap

This is the only document an AI agent should read before it knows the task.
Do not recursively read `src/`, `docs/`, `examples/`, generated artifacts or
the full readiness report during bootstrap.

## Minimal-Context Contract

1. Read this file only.
2. Match the task to one context pack below.
3. Run `scripts/ai-context.ps1 -Pack <id>`.
4. Read `docs/ai/project-memory.md` for durable decisions that must survive
   across tasks; do not use it as implementation-status evidence.
5. Read the returned `required` files and search inside them with `rg`.
6. Read `optional` files only when a concrete question remains unanswered.
7. Add a second pack only when the task genuinely crosses ownership boundaries.
8. Run the verification commands returned by the selected pack.

The routing source of truth is `docs/ai/context-packs.json`. This file stays
small on purpose; detailed readiness material lives in `docs/ai/reference.md`
and is not part of normal task context.

```powershell
.\scripts\ai-context.ps1 -List
.\scripts\ai-context.ps1 -Pack quickstart
.\scripts\ai-context.ps1 -Pack calculator -Format Json
.\scripts\ai-context.ps1 -Pack windows-renderer -IncludeOptional
```

## Baseline Facts

- ZSUI is a Rust-first native UI framework, not a browser shell.
- Composition, traits, typed messages and explicit state are preferred over
  inheritance, reflection and string event buses.
- Public APIs stay safe; raw platform handles and `unsafe` stay in backends.
- Product data, persistence, sync and business behavior stay in the product.
- Cargo defaults remain small; advanced controls, services and backends are
  explicit features or optional dependencies.
- Win32, AppKit, Linux Direct and the optional GTK4 compatibility host satisfy
  the v0.2 desktop runtime gate with fixed target proof. Their post-v0.2 feature
  breadth may still differ.
- The component catalog currently tracks 47 families: all 47 have runtime
  surfaces, with none contract-only or not started. WebView is intentionally outside the
  v0.2 product boundary; composite shells do not change the catalog count.

## Task Router

| Pack | Use it for |
| --- | --- |
| `quickstart` | Stable public entry points and one-line windows |
| `app-authoring` | Choose a design-led or platform-controls route from the product brief |
| `html-to-rust` | Reconstruct an HTML design as native Rust using capability mapping and visual acceptance |
| `features` | Cargo features, optional dependencies, compile trimming |
| `ui-document` | Versioned UI documents, typed bindings, validation, handoff and feature-pruned release compilation |
| `ui-viewer` | Prebuilt native UI document Viewer, stable IDs and source reload |
| `view-widgets` | `View<Msg>`, state/update, basic controls, input routing |
| `long-list` | Virtual rows, background pagination, prefetch and LRU caching |
| `image-preview` | Retained raster frames, background PNG decode and no-flicker presentation |
| `navigation-shell` | Left navigation, grouped cards, settings rows, scroll |
| `document-shell` | Document chrome, text lifecycle, native editor inset, notepad example |
| `performance` | Equal-complexity Minimal/Common/Full/Viewer release matrix and framework comparisons |
| `calculator` | Decimal engine, keypad shell, calculator example/measurement |
| `windows-renderer` | Win32/GDI+, no-flicker paint, DPI, icons, pointer input |
| `icons` | Semantic icons, native platform sources and licensed SVG fallback |
| `desktop-hosts` | Windows/macOS/Linux host and capability boundaries |
| `mobile-hosts` | Android Activity contracts/proof |
| `product-adapter` | Product boundary, runtime harness, command executors |
| `maintenance` | ZSUI maintenance plan, progress and explicitly requested continuation (持续维护、查看进度、继续维护) |
| `completion-audit` | Full progress, component count, platform evidence |
| `release` | Formatting, tests, feature matrix, docs and release checks |

Do not load `completion-audit` just to implement a control. Do not load
platform backends for a pure layout or engine task.

Application-building tasks select `app-authoring`; HTML design conversions
select `html-to-rust`. Begin with the brief's visual intent and functional scope,
not a component catalog or sample window. Native execution does not require a
platform-styled appearance. Platform-controls composition is opt-in when the
brief requests system conventions or standard controls. Use verified public
Rust APIs; the capability map distinguishes stable and compatibility surfaces.
Select `navigation-shell` or `document-shell` only when the brief
explicitly requires that composition's defining regions. Words such as
“manager”, “console”, “service”, “task”, “status” and “log” do not select a
shell. Do not add regions, actions, example data or window dimensions that are
absent from the product brief. The full decision contract is
`docs/ai/app-authoring.md`.

## Non-Negotiable Engineering Rules

- Reuse existing module patterns and keep edits within the selected ownership
  boundary.
- Do not add a global mutable widget/control registry.
- Keep every heavy dependency optional and every new public feature in
  `scripts/check-feature-matrix.ps1`.
- Use `Dp`/`Px`/`Dpi`, theme tokens and semantic `ZsIcon` values in built-in UI.
- Keep functionality faithful to the brief while allowing visual customization
  through shared themes, typography, state styles and typed icon resources.
  Platform appearance is a default preset, not an exclusive application design.
- HTML/CSS may be design-time input only for `html-to-rust` work. Deliver Rust
  layout, drawing and typed behavior without a shipping HTML/CSS runtime or
  WebView. See `docs/ai/html-to-rust.md`; do not load its details for other tasks.
- Do not place private icon-font code points or local palettes in components.
- Preserve buffered no-flicker Windows painting and background-erase
  suppression when changing self-drawn surfaces.
- Keep the root package native-only. `scripts/check-native-boundary.ps1` must
  reject WebView/browser-shell packages and API entry points; the isolated
  Tauri comparison is not part of the ZSUI dependency graph.
- Do not introduce an unrelated reactive runtime layer. Use platform APIs only
  for a concrete backend need.
- Return `Result<T, ZsuiError>` for recoverable failures; do not expose raw
  handle cleanup to users.
- Treat code-level, target-smoke and system-complete as different statuses.
  Never claim a platform complete from declarations or scaffolds alone.
- Do not rewrite a stable native solution inside an example when a reusable
  framework service already owns the requested behavior. This rule does not
  authorize replacing a small View composition with an unrelated composite
  shell.

## Reading Discipline

Use `rg` before opening a large source file:

```powershell
rg -n "NativeWindowBuilder|stateful_view" src\native.rs
rg -n "ZsCalculatorEngine|ZsCalculatorShellSpec" src\calculator.rs
```

Read focused ranges around matches rather than dumping entire files. Skip
`target/`, package output and comparison build directories unless a measurement
pack explicitly names an artifact. Prefer public exports in `src/lib.rs` over
reading every implementation module.

When a task is complete, update only the context pack whose required paths or
verification commands changed. Do not grow this bootstrap with implementation
history.

## Verification Rule

Documentation-only authoring/routing edits require context-manifest validation,
local-link checks and `git diff --check`. The compilation and runtime commands
below apply to code changes; UI control additionally requires explicit user
authorization. Offscreen rendering is distinct from native interaction proof.

For code changes, run the selected pack's focused checks first. Run the full gate
only for shared protocols, public feature changes, renderer/host changes or
release work:

```powershell
cargo fmt --all -- --check
cargo test --no-default-features --quiet
cargo test --features full --quiet
.\scripts\check-feature-matrix.ps1 -Locked
```

Target-specific completion additionally requires the artifact rules in
`docs/native-host-smoke.md`.

## Optional Deep References

Load these only when the selected pack requests them:

- `docs/ai/reference.md`: full readiness and public-surface reference
- `src/agent_context.rs`: machine-readable readiness model
- `docs/skills/zsui-native-ui/`: detailed native-host workflow
- `docs/architecture.md`: ownership and layering
- `docs/framework-goals.md`: long-range Rust-first direction

For ordinary feature work, this bootstrap plus one context pack is sufficient.
