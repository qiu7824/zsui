//! Stable application-authoring API for the ZSUI 0.2 release line.
//!
//! Items in this module follow the compatibility policy documented in
//! `docs/api-stability.md`: patch releases in the 0.2 line may add APIs, but
//! do not remove or change existing signatures or serialized meanings.
//!
//! ```no_run
//! # #[cfg(all(feature = "button", feature = "label"))]
//! # fn main() -> Result<(), zsui::stable::Error> {
//! use zsui::stable::{button, column, text, window, Dp, Element, UpdateContext};
//!
//! #[derive(Clone)]
//! enum Message {
//!     Increment,
//! }
//!
//! struct State {
//!     count: u32,
//! }
//!
//! fn view(state: &State) -> Element<Message> {
//!     column([
//!         text(format!("Count: {}", state.count)),
//!         button("Increment").on_click(Message::Increment),
//!     ])
//!     .gap(Dp::new(12.0))
//!     .padding(Dp::new(20.0))
//! }
//!
//! fn update(state: &mut State, message: Message, _cx: &mut UpdateContext<'_>) {
//!     match message {
//!         Message::Increment => state.count += 1,
//!     }
//! }
//!
//! window("Stable ZSUI")
//!     .size(480, 320)
//!     .stateful(State { count: 0 }, view, update)
//!     .run()?;
//! # Ok(())
//! # }
//! # #[cfg(not(all(feature = "button", feature = "label")))]
//! # fn main() {}
//! ```

#![deny(missing_docs)]

use std::{fmt, path::PathBuf};

#[path = "stable_controls.rs"]
mod controls;
pub use controls::*;

#[cfg(any(
    feature = "button",
    feature = "label",
    feature = "textbox",
    feature = "toggle"
))]
#[path = "stable_typed.rs"]
pub mod typed;

#[cfg(any(feature = "grid", feature = "canvas", feature = "image-preview"))]
#[path = "stable_design.rs"]
mod design;
#[cfg(any(feature = "grid", feature = "canvas", feature = "image-preview"))]
pub use design::*;

#[cfg(feature = "path-icons")]
pub use crate::IconPathSegment;
/// Wrapping policy for labels and multiline text editors.
pub use crate::TextWrap;
/// Semantic colors resolved by the active native theme.
pub use crate::ThemeColorToken;
/// Application themes, typography and state styles layered over native defaults.
pub use crate::{
    AppTheme, Appearance, ControlDensity, ControlState, ControlStyle, FocusAppearance, FontSpec,
    StateStyles, TabAppearance, TextWeight,
};
/// Validated application vector icon resources.
#[cfg(feature = "static-icons")]
pub use crate::{IconAsset, IconAssetId, IconSource};

/// Typed native window commands, including show/hide and close-veto-aware close.
#[cfg(feature = "window-chrome")]
pub use crate::ZsWindowCommand as WindowCommand;
/// Native-window appearance, stacking and presentation policies.
pub use crate::{
    AlphaHitTest, NativeWindowEvent, WindowBackdrop, WindowLayer, WindowRenderer, WindowSurface,
};
/// Resolved system palette and its semantic colors.
pub use crate::{Color, PlatformPalette, ZsuiThemeMode as ThemeMode};
/// File transfers and native context-menu requests.
#[cfg(feature = "windows-shell")]
pub use crate::{
    DragEffects, DragOutcome, DragPayload, DropEffect, FilesDropped, ShellMenuOutcome,
    ShellMenuSpec,
};
/// Stable native child identities and declarative, handle-free provider sets.
#[cfg(feature = "native-host")]
pub use crate::{NativeChildSpec, NativeHostId, NativeHosts};

/// Declares a native child slot controlled by the owning window's provider set.
#[cfg(feature = "native-host")]
pub fn native_host<Message>(id: NativeHostId) -> Element<Message> {
    Element::from_raw(crate::native_host(id))
}

pub use crate::{
    DialogButtons, DialogLevel, DialogResponse, DirectoryDialogSpec, FileDialogFilter,
    FileDialogSpec, NativeDialogSpec, SaveFileDialogSpec,
};

/// A platform-independent logical length measured at 96 DPI.
#[derive(Debug, Clone, Copy, Default, PartialEq, PartialOrd)]
pub struct Dp(f32);

impl Dp {
    /// Creates a logical length from its scalar value.
    pub const fn new(value: f32) -> Self {
        Self(value)
    }

    /// Returns the scalar logical value.
    pub const fn get(self) -> f32 {
        self.0
    }
}

impl From<Dp> for crate::Dp {
    fn from(value: Dp) -> Self {
        Self::new(value.0)
    }
}

/// Distribution of children along a row or column's main axis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Justify {
    /// Places children at the start of the axis.
    #[default]
    Start,
    /// Centers children as one group.
    Center,
    /// Places children at the end of the axis.
    End,
    /// Distributes free space between children.
    SpaceBetween,
    /// Distributes free space around children.
    SpaceAround,
    /// Distributes equal free space before, between and after children.
    SpaceEvenly,
}

impl From<Justify> for crate::ViewJustify {
    fn from(value: Justify) -> Self {
        match value {
            Justify::Start => Self::Start,
            Justify::Center => Self::Center,
            Justify::End => Self::End,
            Justify::SpaceBetween => Self::SpaceBetween,
            Justify::SpaceAround => Self::SpaceAround,
            Justify::SpaceEvenly => Self::SpaceEvenly,
        }
    }
}

/// Placement of children along a row or column's cross axis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Align {
    /// Uses native intrinsic sizing and platform-appropriate placement.
    #[default]
    Auto,
    /// Places children at the start of the cross axis.
    Start,
    /// Centers children on the cross axis.
    Center,
    /// Places children at the end of the cross axis.
    End,
    /// Expands children without a fixed cross-axis size to fill the axis.
    Stretch,
}

impl From<Align> for crate::ViewAlign {
    fn from(value: Align) -> Self {
        match value {
            Align::Auto => Self::Auto,
            Align::Start => Self::Start,
            Align::Center => Self::Center,
            Align::End => Self::End,
            Align::Stretch => Self::Stretch,
        }
    }
}

/// A deterministic application-level widget identity.
///
/// IDs are optional because ZSUI assigns structural IDs to interactive nodes.
/// Supply one when state, automation or another component must address the
/// same widget across tree insertion or reordering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WidgetId(u64);

impl WidgetId {
    /// Creates an explicit widget identity.
    pub const fn new(value: u64) -> Self {
        Self(value)
    }

    /// Returns the numeric identity chosen by the application.
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<WidgetId> for crate::WidgetId {
    fn from(value: WidgetId) -> Self {
        Self::new(value.0)
    }
}

/// A cloneable, thread-safe request handle for rebuilding a stateful window.
///
/// This is intended for worker-thread results, streaming responses and other
/// app-owned state changes that must become visible without a polling widget.
/// Native desktop hosts coalesce requests until the next draw callback. The
/// UI thread reads the latest state once. Updates published during that
/// rebuild request another frame. This does not set a timer or fixed FPS.
/// Attach each handle to exactly one window created with
/// [`WindowBuilder::stateful`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvalidationHandle {
    inner: crate::UiInvalidationHandle,
}

impl InvalidationHandle {
    /// Creates an invalidation handle that can be attached to a window.
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests one stateful View rebuild and repaint.
    ///
    /// Returns `true` when a new request was queued, or `false` when an
    /// earlier request is already waiting for the native UI thread.
    pub fn request_rebuild(&self) -> bool {
        self.inner.request_rebuild()
    }

    /// Replaces a shared display snapshot only when it differs. A changed
    /// snapshot requests a frame after unlocking, and returns true even if
    /// another worker has already requested that frame.
    pub fn publish_if_changed<T: PartialEq>(
        &self,
        state: &std::sync::Mutex<T>,
        next: T,
    ) -> Result<bool, Error> {
        self.inner.publish_if_changed(state, next).map_err(Error)
    }
}

/// An opaque retained UI element that carries messages of type `Message`.
///
/// The platform-specific render, input and accessibility objects remain
/// private. Applications compose elements and return them from one shared
/// `view` function on every desktop platform.
#[derive(Debug, Clone)]
pub struct Element<Message> {
    inner: crate::ViewNode<Message>,
}

impl<Message> Element<Message> {
    /// Applies a shared theme to this subtree.
    pub fn theme(mut self, theme: AppTheme) -> Self {
        self.inner = self.inner.theme(theme);
        self
    }
    /// Applies this element's state and appearance overrides.
    pub fn appearance(mut self, appearance: Appearance) -> Self {
        self.inner = self.inner.appearance(appearance);
        self
    }
    /// Applies inherited typography to this subtree.
    pub fn font(mut self, font: FontSpec) -> Self {
        self.inner = self.inner.font(font);
        self
    }
    /// Adds explicit selected, disabled or validation appearance state.
    pub fn visual_state(mut self, state: ControlState) -> Self {
        self.inner = self.inner.visual_state(state);
        self
    }
    /// Marks an input as visually invalid without modifying its value.
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.inner = self.inner.invalid(invalid);
        self
    }
    /// Sets artwork size. Icon-only buttons keep their hit area. Standalone
    /// icons and labelled buttons can grow to fit larger artwork.
    pub fn glyph_size(mut self, size: Dp) -> Self {
        self.inner = self.inner.glyph_size(size.into());
        self
    }
    /// Assigns a semantic or custom vector icon to an icon or button.
    #[cfg(feature = "static-icons")]
    pub fn icon_source(mut self, source: impl Into<IconSource>) -> Self {
        self.inner = self.inner.icon_source(source);
        self
    }
    /// Selects a semantic appearance for this subtree and its native window.
    pub fn theme_mode(mut self, mode: ThemeMode) -> Self {
        self.inner = self.inner.theme_mode(mode);
        self
    }
    /// Marks noninteractive parts of an integrated title area as draggable.
    #[cfg(feature = "window-chrome")]
    pub fn window_drag_region(mut self) -> Self
    where
        Message: Clone,
    {
        self.inner = self.inner.window_drag_region();
        self
    }
    /// Controls Tab/F6 traversal into a native child slot.
    #[cfg(feature = "native-host")]
    pub fn native_focusable(mut self, focusable: bool) -> Self {
        self.inner = self.inner.native_focusable(focusable);
        self
    }

    /// Maps native window notifications into the application's typed message.
    #[cfg(feature = "native-window-events")]
    pub fn on_native_window_event(
        mut self,
        handler: impl Fn(NativeWindowEvent) -> Message + Send + Sync + 'static,
    ) -> Self {
        self.inner = self.inner.on_native_window_event(handler);
        self
    }

    /// Receives file copies dropped inside this element's visible bounds.
    #[cfg(feature = "windows-shell")]
    pub fn on_drop_files(
        mut self,
        handler: impl Fn(FilesDropped) -> Message + Send + Sync + 'static,
    ) -> Self {
        self.inner = self.inner.on_drop_files(handler);
        self
    }

    /// Receives explicitly permitted file transfer operations.
    #[cfg(feature = "windows-shell")]
    pub fn on_drop_files_with(
        mut self,
        effects: DragEffects,
        handler: impl Fn(FilesDropped) -> Message + Send + Sync + 'static,
    ) -> Self {
        self.inner = self.inner.on_drop_files_with(effects, handler);
        self
    }
    fn from_raw(inner: crate::ViewNode<Message>) -> Self {
        Self { inner }
    }

    fn into_raw(self) -> crate::ViewNode<Message> {
        self.inner
    }

    /// Assigns an explicit identity to the element.
    pub fn id(mut self, id: WidgetId) -> Self {
        self.inner = self.inner.id(id.into());
        self
    }

    /// Sets uniform inner padding.
    pub fn padding(mut self, padding: Dp) -> Self {
        self.inner = self.inner.padding(padding.into());
        self
    }

    /// Sets independent horizontal and vertical inner padding.
    pub fn padding_xy(mut self, horizontal: Dp, vertical: Dp) -> Self {
        self.inner = self.inner.padding_xy(horizontal.into(), vertical.into());
        self
    }

    /// Sets left, top, right and bottom inner padding.
    pub fn padding_sides(mut self, left: Dp, top: Dp, right: Dp, bottom: Dp) -> Self {
        self.inner = self
            .inner
            .padding_sides(left.into(), top.into(), right.into(), bottom.into());
        self
    }

    /// Draws a theme-resolved one-physical-pixel outline without changing layout.
    pub fn border(mut self, color: ThemeColorToken) -> Self {
        self.inner = self.inner.border(color);
        self
    }

    /// Fills the element's surface with a semantic theme color.
    pub fn background(mut self, color: ThemeColorToken) -> Self {
        self.inner = self.inner.bg(color);
        self
    }

    /// Sets the logical corner radius of a supported surface or border.
    /// Descendants keep their rectangular clip.
    pub fn radius(mut self, radius: Dp) -> Self {
        self.inner = self.inner.radius(radius.into());
        self
    }

    /// Sets wrapping for labels and multiline text editors.
    #[cfg(any(feature = "label", feature = "textbox"))]
    pub fn text_wrap(mut self, wrap: TextWrap) -> Self {
        self.inner = self.inner.text_wrap(wrap);
        self
    }

    /// Sets the spacing between children in a row or column.
    pub fn gap(mut self, gap: Dp) -> Self {
        self.inner = self.inner.gap(gap.into());
        self
    }

    /// Sets a fixed logical width.
    pub fn width(mut self, width: Dp) -> Self {
        self.inner = self.inner.width(width.into());
        self
    }

    /// Sets a fixed logical height.
    pub fn height(mut self, height: Dp) -> Self {
        self.inner = self.inner.height(height.into());
        self
    }

    /// Sets the minimum logical width used by intrinsic layout.
    pub fn min_width(mut self, width: Dp) -> Self {
        self.inner = self.inner.min_width(width.into());
        self
    }

    /// Sets the minimum logical height used by intrinsic layout.
    pub fn min_height(mut self, height: Dp) -> Self {
        self.inner = self.inner.min_height(height.into());
        self
    }

    /// Sets the non-negative share of remaining space assigned by its parent.
    pub fn flex(mut self, factor: f32) -> Self {
        self.inner = self.inner.flex(factor);
        self
    }

    /// Distributes this container's children along its main axis.
    pub fn justify(mut self, justify: Justify) -> Self {
        self.inner = self.inner.justify(justify.into());
        self
    }

    /// Places this container's children along its cross axis.
    pub fn align(mut self, align: Align) -> Self {
        self.inner = self.inner.align(align.into());
        self
    }

    /// Enables vertical scrolling when width-aware intrinsic content exceeds
    /// this element's viewport.
    #[cfg(feature = "scroll")]
    pub fn auto_scroll_y(mut self) -> Self {
        self.inner = self.inner.auto_scroll_y();
        self
    }

    /// Caps the outer width, including padding, in logical pixels.
    pub fn max_width(mut self, width: Dp) -> Self {
        self.inner = self.inner.max_width(width.into());
        self
    }

    /// Caps the outer height, including padding, in logical pixels.
    pub fn max_height(mut self, height: Dp) -> Self {
        self.inner = self.inner.max_height(height.into());
        self
    }

    /// Sets a semantic accessibility label without exposing platform APIs.
    #[cfg(feature = "accessibility")]
    pub fn accessibility_label(mut self, label: impl Into<String>) -> Self {
        self.inner = self.inner.accessibility_label(label);
        self
    }

    /// Attaches a native-style tooltip to the element.
    #[cfg(feature = "tooltip")]
    pub fn tooltip(mut self, label: impl Into<String>) -> Self {
        self.inner = self.inner.tooltip(label);
        self
    }
}

impl<Message: Clone> Element<Message> {
    /// Emits `message` when a button or clickable canvas is activated.
    #[cfg(any(feature = "button", feature = "canvas"))]
    pub fn on_click(mut self, message: Message) -> Self {
        self.inner = self.inner.on_click(message);
        self
    }

    /// Emits a mapped message when editable text changes.
    #[cfg(feature = "textbox")]
    pub fn on_change(mut self, map: fn(String) -> Message) -> Self {
        self.inner = self.inner.on_change(map);
        self
    }

    /// Emits a mapped message when a toggle changes value.
    #[cfg(feature = "toggle")]
    pub fn on_toggle(mut self, map: fn(bool) -> Message) -> Self {
        self.inner = self.inner.on_toggle(map);
        self
    }

    /// Controls whether a button can receive focus and activation.
    #[cfg(feature = "button")]
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.inner = self.inner.enabled(enabled);
        self
    }
}

/// Creates a vertical stack from child elements.
pub fn column<Message>(children: impl IntoIterator<Item = Element<Message>>) -> Element<Message> {
    Element::from_raw(crate::column(children.into_iter().map(Element::into_raw)))
}

/// Builds a stable subtree only when its revision changes; all captured data
/// and handler dependencies must be represented by that revision.
pub fn memoized<Message>(
    id: WidgetId,
    revision: u64,
    build: impl Fn() -> Element<Message> + Send + Sync + 'static,
) -> Element<Message> {
    Element::from_raw(crate::memoized(id.into(), revision, move || {
        build().into_raw()
    }))
}

/// Creates a horizontal stack from child elements.
pub fn row<Message>(children: impl IntoIterator<Item = Element<Message>>) -> Element<Message> {
    Element::from_raw(crate::row(children.into_iter().map(Element::into_raw)))
}

/// Retains a subtree by comparing the values it reads. Include handler inputs
/// in the dependency value. Resizing and typography changes can still require layout.
pub fn memoized_by<Message, D: Eq + Send + Sync + 'static>(
    id: WidgetId,
    dependencies: D,
    build: impl Fn(&D) -> Element<Message> + Send + Sync + 'static,
) -> Element<Message> {
    Element::from_raw(crate::memoized_by(id.into(), dependencies, move |deps| {
        build(deps).into_raw()
    }))
}

/// Creates a flexible empty layout element.
pub fn spacer<Message>() -> Element<Message> {
    Element::from_raw(crate::spacer())
}

/// Creates body text resolved through the current platform's native type ramp.
#[cfg(feature = "label")]
pub fn text<Message>(value: impl Into<String>) -> Element<Message> {
    Element::from_raw(crate::text(value))
}

/// Creates a native-style push button.
#[cfg(feature = "button")]
pub fn button<Message>(label: impl Into<String>) -> Element<Message> {
    Element::from_raw(crate::button(label))
}

/// Creates a native button with a custom visual subtree and one accessible name.
///
/// Layout, text, icons, images and passive canvases can be combined freely.
/// Nested actions, editors, scrolling, memo builders and independent semantics
/// are rejected. Attach events, tooltips and accessibility to the button itself.
/// Use [`pressable`] to omit the platform button surface.
#[cfg(feature = "button")]
pub fn button_with_content<Message>(
    name: impl Into<String>,
    content: Element<Message>,
) -> Result<Element<Message>, Error> {
    let name = name.into();
    if name.trim().is_empty() {
        return Err(Error(crate::ZsuiError::invalid_spec(
            "button.name",
            "an accessible name is required",
        )));
    }
    if !content.inner.is_decorative_content(false) {
        return Err(Error(crate::ZsuiError::invalid_spec(
            "button.content",
            "expected decorative layout, text, icons, images or passive canvas content",
        )));
    }
    Ok(Element::from_raw(
        crate::button(name).with_button_content(content.into_raw()),
    ))
}

/// Gives decorative content button behavior without a default bezel or minimum size.
///
/// The parent owns the hit target, keyboard focus, enabled state, activation
/// and accessible name. Size the target with layout and padding. Apply an
/// [`Appearance`] to the parent for custom hover, press and focus styles.
/// The content rules match [`button_with_content`].
///
/// ```
/// # #[cfg(all(feature = "button", feature = "label"))]
/// # fn example() -> Result<(), zsui::stable::Error> {
/// use zsui::prelude::*;
/// let save = pressable("Save", column([text("Save"), text("Keep current changes")]))?
///     .padding(Dp::new(12.0))
///     .on_click(());
/// # Ok(())
/// # }
/// ```
#[cfg(feature = "button")]
pub fn pressable<Message>(
    name: impl Into<String>,
    content: Element<Message>,
) -> Result<Element<Message>, Error> {
    let button = button_with_content(name, content)?;
    Ok(Element::from_raw(button.into_raw().without_button_chrome()))
}

/// Creates a controlled single-selection list with arbitrary decorative rows.
///
/// Give every direct row a unique [`WidgetId`] using [`Element::id`]. The
/// callback receives that same ID even after a reorder. Missing or duplicate
/// IDs, an unknown selection, and interactive row content are errors. With
/// accessibility enabled, row text supplies its name unless a label is set.
#[cfg(feature = "list")]
pub fn selectable_list<Message: Clone>(
    rows: impl IntoIterator<Item = Element<Message>>,
    selected: Option<WidgetId>,
    on_select: impl Fn(WidgetId) -> Message + Send + Sync + 'static,
) -> Result<Element<Message>, Error> {
    let mut ids = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut content = Vec::new();
    for (index, row) in rows.into_iter().enumerate() {
        let row = row.into_raw();
        let error = |reason| {
            Error(crate::ZsuiError::invalid_spec(
                format!("list.rows[{index}]"),
                reason,
            ))
        };
        let id = row
            .id
            .ok_or_else(|| error("an explicit row ID is required"))?;
        if !seen.insert(id.0) {
            return Err(error("duplicate row ID"));
        }
        if !row.is_decorative_content(true) {
            return Err(error("row content must be decorative"));
        }
        ids.push(WidgetId::new(id.0));
        #[cfg(feature = "accessibility")]
        let row = row.accessibility_role(crate::ZsAccessibilityRole::ListItem);
        content.push(row.with_list_item_content());
    }
    let selected_index = selected
        .map(|id| {
            ids.iter().position(|row| *row == id).ok_or_else(|| {
                Error(crate::ZsuiError::invalid_spec(
                    "list.selected",
                    "selection must identify a direct row",
                ))
            })
        })
        .transpose()?;
    let list = crate::list(content, std::convert::identity)
        .selected_index(selected_index)
        .on_list_select_with(move |index| on_select(ids[index]));
    #[cfg(feature = "accessibility")]
    let list = list.accessibility_role(crate::ZsAccessibilityRole::List);
    Ok(Element::from_raw(list))
}

/// Creates a single-line editable text field.
#[cfg(feature = "textbox")]
pub fn textbox<Message>(value: impl Into<String>) -> Element<Message> {
    Element::from_raw(crate::textbox(value))
}

/// Creates a platform-native toggle surface.
#[cfg(feature = "toggle")]
pub fn toggle<Message>(checked: bool) -> Element<Message> {
    Element::from_raw(crate::toggle(checked))
}

/// A cancellation token shared by one native effect and all its clones.
pub type EffectCancellation = crate::AppEffectCancellation;
/// A request rejected before admission to a bounded application queue.
pub type QueueFull = crate::QueueFull;

/// Mutable commands available while reducing a typed application message.
pub struct UpdateContext<'a> {
    inner: &'a mut crate::AppCx,
}

impl UpdateContext<'_> {
    /// Keeps the existing UI when this message did not change view inputs.
    /// Commands, effects, focus and retained control changes still take effect.
    /// Explicit subtree invalidation or another changed message takes priority.
    pub fn skip_rebuild(&mut self) {
        self.inner.skip_rebuild();
    }

    /// Requests rebuilding a memoized subtree despite an unchanged revision.
    pub fn invalidate_subtree(&mut self, widget: WidgetId) {
        self.inner.invalidate_subtree(widget.into());
    }
    /// Requests a native window action without exposing a platform handle.
    #[cfg(feature = "window-chrome")]
    pub fn window_command(&mut self, command: WindowCommand) {
        self.inner.window_command(command);
    }
    /// Moves keyboard focus after the next layout.
    pub fn focus(&mut self, widget: WidgetId) {
        self.inner.focus(widget.into());
    }
    /// Acknowledges a completed native drop; move/link operations require it.
    #[cfg(feature = "windows-shell")]
    pub fn accept_drop(&mut self, effect: DropEffect) {
        self.inner.accept_drop(effect);
    }
    /// Declines the current native drop.
    #[cfg(feature = "windows-shell")]
    pub fn reject_drop(&mut self) {
        self.inner.reject_drop();
    }
    /// Starts a Shell drag outside the application update lock.
    #[cfg(feature = "windows-shell")]
    pub fn start_drag<Message: Send + 'static>(
        &mut self,
        payload: DragPayload,
        effects: DragEffects,
        respond: impl Fn(Result<DragOutcome, Error>) -> Message + Send + Sync + 'static,
    ) -> Result<EffectCancellation, QueueFull> {
        self.inner.start_drag(payload, effects, move |result| {
            respond(result.map_err(Error))
        })
    }

    /// Opens a native Shell/application menu outside the update lock.
    #[cfg(feature = "windows-shell")]
    pub fn shell_menu<Message: Send + 'static>(
        &mut self,
        spec: ShellMenuSpec,
        respond: impl Fn(Result<ShellMenuOutcome, Error>) -> Message + Send + Sync + 'static,
    ) -> Result<EffectCancellation, QueueFull> {
        self.inner
            .shell_menu(spec, move |result| respond(result.map_err(Error)))
    }
    /// Requests orderly shutdown after the current update completes.
    pub fn quit(&mut self) {
        self.inner.quit();
    }

    /// Queues a native service or returns backpressure; the token cancels pending delivery.
    pub fn try_open_file_dialog<Message: Send + 'static>(
        &mut self,
        spec: FileDialogSpec,
        respond: impl Fn(Result<Option<Vec<PathBuf>>, Error>) -> Message + Send + Sync + 'static,
    ) -> Result<EffectCancellation, QueueFull> {
        self.inner
            .try_open_file_dialog(spec, move |result| respond(result.map_err(Error)))
    }

    /// Queues a native service or returns backpressure; the token cancels pending delivery.
    pub fn try_save_file_dialog<Message: Send + 'static>(
        &mut self,
        spec: SaveFileDialogSpec,
        respond: impl Fn(Result<Option<PathBuf>, Error>) -> Message + Send + Sync + 'static,
    ) -> Result<EffectCancellation, QueueFull> {
        self.inner
            .try_save_file_dialog(spec, move |result| respond(result.map_err(Error)))
    }

    /// Queues a native service or returns backpressure; the token cancels pending delivery.
    pub fn try_pick_directory<Message: Send + 'static>(
        &mut self,
        spec: DirectoryDialogSpec,
        respond: impl Fn(Result<Option<PathBuf>, Error>) -> Message + Send + Sync + 'static,
    ) -> Result<EffectCancellation, QueueFull> {
        self.inner
            .try_pick_directory(spec, move |result| respond(result.map_err(Error)))
    }

    /// Queues a native service or returns backpressure; the token cancels pending delivery.
    pub fn try_show_dialog<Message: Send + 'static>(
        &mut self,
        spec: NativeDialogSpec,
        respond: impl Fn(Result<DialogResponse, Error>) -> Message + Send + Sync + 'static,
    ) -> Result<EffectCancellation, QueueFull> {
        self.inner
            .try_show_dialog(spec, move |result| respond(result.map_err(Error)))
    }

    /// Opens the native file-open dialog outside the update lock.
    ///
    /// The dialog runs after the current update finishes, so it cannot
    /// re-enter the event loop while application state is being reduced.
    /// `respond` receives `Ok(None)` when the user cancels and produces the
    /// message delivered back to `update` exactly once; the outcome is
    /// dropped if the window is destroyed before the dialog finishes.
    pub fn open_file_dialog<Message>(
        &mut self,
        spec: FileDialogSpec,
        respond: impl Fn(Result<Option<Vec<PathBuf>>, Error>) -> Message + Send + Sync + 'static,
    ) where
        Message: Send + 'static,
    {
        self.inner
            .open_file_dialog(spec, move |result| respond(result.map_err(Error)));
    }

    /// Opens the native save dialog outside the update lock. `Ok(None)` means
    /// the user cancelled.
    pub fn save_file_dialog<Message>(
        &mut self,
        spec: SaveFileDialogSpec,
        respond: impl Fn(Result<Option<PathBuf>, Error>) -> Message + Send + Sync + 'static,
    ) where
        Message: Send + 'static,
    {
        self.inner
            .save_file_dialog(spec, move |result| respond(result.map_err(Error)));
    }

    /// Opens a native directory picker outside the update lock. `Ok(None)`
    /// means the user cancelled.
    pub fn pick_directory<Message>(
        &mut self,
        spec: DirectoryDialogSpec,
        respond: impl Fn(Result<Option<PathBuf>, Error>) -> Message + Send + Sync + 'static,
    ) where
        Message: Send + 'static,
    {
        self.inner
            .pick_directory(spec, move |result| respond(result.map_err(Error)));
    }

    /// Shows a native message or confirmation dialog outside the update lock
    /// and delivers the typed [`DialogResponse`] back through `respond`.
    pub fn show_dialog<Message>(
        &mut self,
        spec: NativeDialogSpec,
        respond: impl Fn(Result<DialogResponse, Error>) -> Message + Send + Sync + 'static,
    ) where
        Message: Send + 'static,
    {
        self.inner
            .show_dialog(spec, move |result| respond(result.map_err(Error)));
    }
}

/// A native window declaration that does not yet contain a view.
#[derive(Debug, Clone)]
pub struct WindowBuilder {
    inner: crate::NativeWindowBuilder,
}

/// Creates a native window declaration.
pub fn window(title: impl Into<String>) -> WindowBuilder {
    WindowBuilder {
        inner: crate::NativeWindowBuilder::new(title),
    }
}

impl WindowBuilder {
    /// Installs typed application command delivery independently of the View's
    /// lifetime, so global shortcuts remain usable while a hidden View is released.
    pub fn stateful_with_commands<State, Message, ViewFn, UpdateFn, CommandFn>(
        mut self,
        state: State,
        view: ViewFn,
        update: UpdateFn,
        command: CommandFn,
    ) -> RunnableWindow
    where
        State: Send + 'static,
        Message: Clone + Send + 'static,
        ViewFn: Fn(&State) -> Element<Message> + Send + 'static,
        UpdateFn: for<'a> Fn(&mut State, Message, &mut UpdateContext<'a>) + Send + 'static,
        CommandFn: Fn(&crate::Command) -> Option<Message> + Send + 'static,
    {
        self.inner = self.inner.stateful_view_with_app_commands(
            state,
            move |state| view(state).into_raw(),
            move |state, message, context| {
                update(state, message, &mut UpdateContext { inner: context })
            },
            command,
        );
        RunnableWindow { inner: self.inner }
    }
    /// Registers safe native child providers for this window.
    #[cfg(feature = "native-host")]
    pub fn native_hosts(mut self, providers: NativeHosts) -> Self {
        self.inner = self.inner.native_hosts(providers);
        self
    }

    /// Uses system caption buttons and reserves the requested logical title height.
    #[cfg(feature = "window-chrome")]
    pub fn integrated_title_bar(
        mut self,
        height: Dp,
        backdrop: WindowBackdrop,
    ) -> Result<Self, Error> {
        let title = crate::IntegratedTitleBar::new(crate::Dp::new(height.0))
            .map_err(Error)?
            .backdrop(backdrop);
        self.inner = self.inner.integrated_title_bar(title);
        Ok(self)
    }

    /// Selects an opaque or per-pixel-alpha surface for an undecorated window.
    #[cfg(feature = "window-surface")]
    pub fn surface(mut self, surface: WindowSurface) -> Self {
        self.inner = self.inner.surface(surface);
        self
    }

    /// Selects normal or non-activating desktop stacking.
    #[cfg(feature = "desktop-layer")]
    pub fn layer(mut self, layer: WindowLayer) -> Self {
        self.inner = self.inner.layer(layer);
        self
    }

    /// Selects the optional Windows raster backend.
    #[cfg(feature = "windows-direct2d")]
    pub fn renderer(mut self, renderer: WindowRenderer) -> Self {
        self.inner = self.inner.renderer(renderer);
        self
    }

    /// Registers a system-wide shortcut; notifications arrive as NativeWindowEvent.
    #[cfg(feature = "hotkey")]
    pub fn global_hotkey(mut self, shortcut: crate::HotkeySpec) -> Self {
        self.inner = self.inner.global_hotkey(shortcut);
        self
    }
    /// Sets the application identity used by desktop services.
    pub fn app_name(mut self, name: impl Into<String>) -> Self {
        self.inner = self.inner.app_name(name);
        self
    }

    /// Sets the initial client size in logical pixels.
    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.inner = self.inner.size(width, height);
        self
    }

    /// Sets the minimum client size in logical pixels.
    pub fn min_size(mut self, width: u32, height: u32) -> Self {
        self.inner = self.inner.min_size(width, height);
        self
    }

    /// Controls whether the user can resize the native window.
    pub fn resizable(mut self, resizable: bool) -> Self {
        self.inner = self.inner.resizable(resizable);
        self
    }

    /// Controls whether the platform draws standard window decorations.
    pub fn decorations(mut self, decorations: bool) -> Self {
        self.inner = self.inner.decorations(decorations);
        self
    }

    /// Lets the View draw the title bar while the platform keeps the frame.
    #[cfg(feature = "window-chrome")]
    pub fn custom_title_bar(mut self, custom_title_bar: bool) -> Self {
        self.inner = self.inner.custom_title_bar(custom_title_bar);
        self
    }

    /// Keeps the native window above ordinary windows when supported.
    pub fn always_on_top(mut self, always_on_top: bool) -> Self {
        self.inner = self.inner.always_on_top(always_on_top);
        self
    }

    /// Uses a transparent host surface when supported by the platform.
    pub fn transparent(mut self, transparent: bool) -> Self {
        self.inner = self.inner.transparent(transparent);
        self
    }

    /// Loads the platform window icon from an application-owned path.
    pub fn icon_path(mut self, path: impl Into<String>) -> Self {
        self.inner = self.inner.icon_path(path);
        self
    }

    /// Releases the retained view and transient caches while hidden, keeping
    /// application state and command routing alive.
    pub fn release_view_when_hidden(mut self) -> Self {
        self.inner = self.inner.release_view_when_hidden();
        self
    }

    /// Attaches a non-visual rebuild handle to the window's stateful View.
    ///
    /// Clone the handle into background work, update application-owned shared
    /// state there, then call [`InvalidationHandle::request_rebuild`]. No
    /// timer, animation or visible placeholder control is required. A handle
    /// belongs to one window and this method must be followed by
    /// [`WindowBuilder::stateful`]; fixed [`WindowBuilder::view`] content
    /// cannot be rebuilt.
    pub fn invalidation_handle(mut self, handle: InvalidationHandle) -> Self {
        self.inner = self.inner.invalidation_handle(handle.inner);
        self
    }

    /// Installs a fixed view and makes the window runnable.
    pub fn view<Message: Clone>(mut self, view: Element<Message>) -> RunnableWindow {
        self.inner = self.inner.view(view.into_raw());
        RunnableWindow { inner: self.inner }
    }

    /// Rebuilds after an update only when the selected view inputs change.
    ///
    /// Return a small comparable key covering everything read by `view`, such
    /// as a revision or a tuple of visible values. It is sampled before and
    /// after each message. Explicit subtree invalidations still take priority.
    pub fn stateful_by<State, Message, Key: PartialEq>(
        self,
        state: State,
        key: impl Fn(&State) -> Key + Send + 'static,
        view: impl Fn(&State) -> Element<Message> + Send + 'static,
        update: impl Fn(&mut State, Message, &mut UpdateContext<'_>) + Send + 'static,
    ) -> RunnableWindow
    where
        State: Send + 'static,
        Message: Clone + Send + 'static,
    {
        self.stateful(state, view, move |state, message, cx| {
            let before = key(state);
            update(state, message, cx);
            if before == key(state) {
                cx.skip_rebuild();
            }
        })
    }

    /// Installs the shared typed `State`/`Message`/`view`/`update` loop.
    /// Updates rebuild by default. Use [`UpdateContext::skip_rebuild`] for
    /// individual no-ops or [`Self::stateful_by`] to compare visible inputs.
    pub fn stateful<State, Message, ViewFn, UpdateFn>(
        mut self,
        state: State,
        view: ViewFn,
        update: UpdateFn,
    ) -> RunnableWindow
    where
        State: Send + 'static,
        Message: Clone + Send + 'static,
        ViewFn: Fn(&State) -> Element<Message> + Send + 'static,
        UpdateFn: for<'a> Fn(&mut State, Message, &mut UpdateContext<'a>) + Send + 'static,
    {
        self.inner = self.inner.stateful_view(
            state,
            move |state| view(state).into_raw(),
            move |state, message, context| {
                update(state, message, &mut UpdateContext { inner: context });
            },
        );
        RunnableWindow { inner: self.inner }
    }
}

/// A native window with content that can enter the platform event loop.
#[derive(Debug, Clone)]
pub struct RunnableWindow {
    inner: crate::NativeWindowBuilder,
}

impl RunnableWindow {
    /// Creates the native host and runs its platform event loop until exit.
    pub fn run(self) -> Result<(), Error> {
        self.inner.run().map(|_| ()).map_err(Error)
    }
}

/// Error returned by the stable application-authoring API.
#[derive(Debug)]
pub struct Error(crate::ZsuiError);

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.source()
    }
}

#[cfg(all(test, feature = "button", feature = "label"))]
mod tests {
    use super::*;

    #[derive(Clone)]
    enum Message {
        Increment,
    }

    struct State(u32);

    #[test]
    fn stateful_by_ignores_invisible_changes_and_refreshes_visible_ones() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let builds = Arc::new(AtomicUsize::new(0));
        let observed = builds.clone();
        let id = WidgetId::new(51);
        let runnable = window("Keyed state").stateful_by(
            (0, 0),
            |s| s.0,
            move |s| {
                observed.fetch_add(1, Ordering::Relaxed);
                button(s.0.to_string()).id(id).on_click(())
            },
            |s, (), _| {
                s.1 += 1;
                s.0 = s.1 / 2;
            },
        );
        let runtime = runnable.inner.native_live_view_runtime().unwrap();
        let event = crate::ViewEvent::Click { widget: id.into() };
        let unchanged = runtime.dispatch_event(&event);
        assert_eq!(unchanged.message_count, 1);
        assert!(!unchanged.redraw);
        assert_eq!(unchanged.revision, 0);
        assert_eq!(unchanged.work, crate::ViewWorkStats::default());
        let changed = runtime.dispatch_event(&event);
        assert!(changed.redraw);
        assert_eq!(changed.revision, 1);
        assert_eq!(builds.load(Ordering::Relaxed), 2);
        assert!(runtime.refresh().redraw);
        assert_eq!(builds.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn stable_pressable_has_one_action_and_no_platform_bezel() {
        let owner = WidgetId::new(125);
        let child = WidgetId::new(126);
        let app = window("Decorative button").size(320, 96).stateful(
            true,
            move |enabled| {
                let content = column([text("Save"), text("Keep changes").id(child)]);
                let action: Element<_> = typed::pressable("Save document", content)
                    .unwrap()
                    .pressed_scale(0.95)
                    .unwrap()
                    .enabled(*enabled)
                    .on_click(())
                    .into();
                action.id(owner).padding(Dp::new(8.0))
            },
            |enabled, (), _| *enabled = false,
        );
        let mut runtime = app.inner.native_view_input_runtime();
        let interaction = runtime.current_interaction_plan().unwrap();
        assert_eq!(interaction.hit_targets.len(), 1);
        let target = interaction.hit_target_for_widget(owner.into()).unwrap();
        assert!(interaction.hit_target_for_widget(child.into()).is_none());
        #[cfg(feature = "accessibility")]
        {
            assert_eq!(interaction.accessibility_nodes.len(), 1);
            assert_eq!(
                interaction.accessibility_nodes[0].label.as_deref(),
                Some("Save document")
            );
            assert_eq!(
                interaction.accessibility_nodes[0].role,
                crate::ZsAccessibilityRole::Button
            );
        }
        let plan = runtime.current_composed_draw_plan().unwrap();
        assert!(matches!(
            plan.commands.first(),
            Some(crate::NativeDrawCommand::RoundRect {
                fill: crate::NativeDrawFill::RoleWithAlpha { alpha: 0, .. },
                stroke: None,
                ..
            })
        ));
        let subtitle = plan
            .commands
            .iter()
            .find_map(|cmd| match cmd {
                crate::NativeDrawCommand::Text(text) if text.text == "Keep changes" => {
                    Some(text.bounds)
                }
                _ => None,
            })
            .unwrap();
        let point = crate::Point {
            x: subtitle.x + 2,
            y: subtitle.y + 2,
        };
        let down = runtime.dispatch_pointer_down(point, false);
        assert!(down.redraw_plan.unwrap().commands.iter().any(|cmd| matches!(
            cmd, crate::NativeDrawCommand::RoundRect { rect, .. } if rect.width < target.bounds.width
        )));
        assert_eq!(
            runtime
                .current_interaction_plan()
                .unwrap()
                .hit_target_for_widget(owner.into()),
            Some(target)
        );
        assert_eq!(runtime.dispatch_pointer_up(point).message_count, 1);
        assert_eq!(runtime.dispatch_pointer_click(point).message_count, 0);
        assert!(runtime
            .current_interaction_plan()
            .unwrap()
            .first_focus_target()
            .is_none());
        #[cfg(feature = "accessibility")]
        assert_eq!(
            runtime
                .dispatch_accessibility_invoke(owner.into())
                .message_count,
            0
        );
    }

    #[test]
    fn stable_content_button_routes_keyboard_and_keeps_outline_above_content_transparent() {
        let app = window("Custom button").size(240, 80).stateful(
            (),
            |_| {
                button_with_content("Confirm", text("Continue"))
                    .unwrap()
                    .id(WidgetId::new(7))
                    .background(ThemeColorToken::SurfaceRaised)
                    .radius(Dp::new(8.0))
                    .border(ThemeColorToken::Border)
                    .on_click(())
            },
            |_, (), _| {},
        );
        let mut runtime = app.inner.native_view_input_runtime();
        runtime.dispatch_key(crate::NativeViewKey::Tab);
        for key in [crate::NativeViewKey::Enter, crate::NativeViewKey::Space] {
            assert_eq!(runtime.dispatch_key(key).message_count, 1);
        }
        #[cfg(feature = "accessibility")]
        assert_eq!(
            runtime
                .dispatch_accessibility_invoke(crate::WidgetId::new(7))
                .message_count,
            1
        );
        let commands = runtime.current_composed_draw_plan().unwrap().commands;
        let text = commands.iter().position(|command| matches!(command, crate::NativeDrawCommand::Text(t) if t.text == "Continue")).unwrap();
        assert!(commands[..text].iter().any(|command| matches!(
            command,
            crate::NativeDrawCommand::RoundRect {
                fill: crate::NativeDrawFill::Role(crate::ColorRole::SurfaceRaised),
                ..
            }
        )));
        assert!(commands[text + 1..].iter().any(|command| matches!(
            command,
            crate::NativeDrawCommand::RoundRect {
                fill: crate::NativeDrawFill::RoleWithAlpha { alpha: 0, .. },
                stroke: Some(_),
                ..
            }
        )));
    }

    #[test]
    fn stable_decorative_content_rejects_nested_behavior() {
        assert!(pressable::<()>(" ", text("unnamed")).is_err());
        assert!(pressable("Outer", row([button("Inner").on_click(())])).is_err());
        assert!(typed::button::<()>("A").pressed_scale(f32::NAN).is_err());
        assert!(typed::button::<()>("A").pressed_scale(1.1).is_err());
        #[cfg(feature = "textbox")]
        assert!(button_with_content::<()>("Outer", column([textbox("edit")])).is_err());
        #[cfg(feature = "scroll")]
        assert!(pressable::<()>("Outer", column([text("Body")]).auto_scroll_y()).is_err());
    }

    #[cfg(feature = "list")]
    #[test]
    fn stable_selectable_list_maps_reordered_rows_by_id() {
        let a = WidgetId::new(42);
        let b = WidgetId::new(51);
        let row = |id| column([text("Title"), text("Detail")]).id(id);
        assert!(selectable_list([text("Missing")], None, std::convert::identity).is_err());
        assert!(selectable_list([row(a), row(a)], None, std::convert::identity).is_err());
        assert!(selectable_list([row(a)], Some(b), std::convert::identity).is_err());
        assert!(selectable_list([button("Action").id(b)], None, std::convert::identity).is_err());
        let app = window("Rows").size(300, 150).stateful(
            (false, None),
            move |(reverse, selected)| {
                let ids = if *reverse { [b, a] } else { [a, b] };
                selectable_list(ids.map(row), *selected, std::convert::identity).unwrap()
            },
            move |state, id, _| {
                assert_eq!(id, b);
                *state = (!state.0, Some(id));
            },
        );
        let mut runtime = app.inner.native_view_input_runtime();
        for _ in 0..2 {
            let target = runtime
                .current_interaction_plan()
                .unwrap()
                .hit_target_for_widget(b.into())
                .unwrap();
            assert_eq!(
                runtime
                    .dispatch_pointer_click(crate::Point {
                        x: target.bounds.x + 2,
                        y: target.bounds.y + 2,
                    })
                    .message_count,
                1
            );
            #[cfg(feature = "accessibility")]
            {
                let interaction = runtime.current_interaction_plan().unwrap();
                let selected = interaction
                    .accessibility_nodes
                    .iter()
                    .find(|n| n.selected == Some(true))
                    .unwrap();
                assert_eq!(selected.widget, b.into());
                assert_eq!(selected.label.as_deref(), Some("Title. Detail"));
            }
        }
    }

    #[test]
    fn stable_stateful_window_uses_the_shared_live_runtime() {
        let runnable = window("Stable API").size(360, 240).stateful(
            State(0),
            |state| {
                column([
                    text(format!("Count: {}", state.0)),
                    button("Increment").on_click(Message::Increment),
                ])
            },
            |state, message, _context| match message {
                Message::Increment => state.0 += 1,
            },
        );

        assert!(runnable.inner.native_live_view_runtime().is_some());
    }
}
