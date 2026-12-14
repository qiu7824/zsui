use serde::{Deserialize, Serialize};

#[cfg(feature = "combo")]
use std::time::{Duration, Instant};

#[cfg(feature = "resize")]
#[path = "native_resize.rs"]
mod resize_runtime;

use crate::native_input_visuals::{
    decorate_native_focus_ring, decorate_native_text_edit_visuals_in_viewport_with_backend,
    native_text_drag_viewport_for_point_with_backend,
    native_text_first_visible_row_for_caret_with_backend,
    native_text_horizontal_scroll_for_caret_with_backend,
    native_text_index_for_point_in_viewport_with_backend,
    native_text_scroll_visual_rows_with_backend,
    native_text_visual_geometry_in_viewport_with_backend, native_text_visual_target,
    native_text_wheel_row_delta,
};
#[cfg(any(
    feature = "auto-suggest",
    feature = "button",
    feature = "breadcrumb",
    feature = "color-picker",
    feature = "command-palette",
    feature = "date-picker",
    feature = "dialog",
    feature = "grid-view",
    feature = "info-bar",
    feature = "teaching-tip",
    feature = "password-box",
    feature = "tabs",
    feature = "time-picker",
    feature = "toast",
    feature = "toggle-button",
    feature = "table",
    feature = "tree"
))]
use crate::native_input_visuals::{
    decorate_native_pointer_visuals, native_pointer_visual_key, NativePointerVisualKey,
};
#[cfg(feature = "text-input-core")]
use crate::native_input_visuals::{
    move_native_text_selection_horizontally_with_backend,
    native_text_index_for_vertical_move_with_backend,
    native_text_index_for_vertical_page_move_with_backend, NativeTextVisualDirection,
    NativeTextVisualHorizontalDirection,
};
#[cfg(all(feature = "accessibility", feature = "text-input-core"))]
use crate::native_input_visuals::{
    native_text_first_visible_row_for_index_alignment_with_backend,
    native_text_visible_range_with_backend,
};
#[cfg(feature = "text-input-core")]
use crate::native_text_edit::{apply_text_edit_command, NativeTextHistory};
#[cfg(feature = "text-input-core")]
use crate::native_text_edit::{
    apply_text_input, move_selection, move_selection_to, NativeTextMovement,
};
use crate::native_text_edit::{
    char_to_byte_index, set_pointer_selection, snap_grapheme_index, NativeTextDragState,
    NativeTextEditState, NativeTextSelection,
};
use crate::{
    app::{app, ZsuiApp, ZsuiAppRuntime},
    app_command::{app_command_name, AppCommandExecutor, SharedAppCommandExecutor},
    capability::HostCapabilities,
    clipboard::ClipboardData,
    command_protocol::{SharedUiCommandExecutor, UiCommand, UiCommandExecutor},
    core::{
        AppEvent, Command, DialogResponse, FileDialogSpec, HotkeyId, NativeDialogSpec, TrayId,
        WindowId, ZsuiError, ZsuiResult,
    },
    geometry::{Dp, Dpi, Point, Rect, Size},
    host::{MemoryHost, TrayRecord, WindowRecord, ZsuiHost},
    hotkey::HotkeySpec,
    menu::{MenuItemSpec, MenuSpec},
    native_hosts::{
        native_status_menu_command_from_menu, NativeMainWindowHandles, NativeRuntimeDriver,
        NativeRuntimeStartupRequest, NativeRuntimeStartupResult, NativeSettingsItemUpdateHost,
        NativeSettingsItemUpdateRequest, NativeSettingsItemUpdateResult,
        NativeSettingsPageModelHost, NativeSettingsPageModelPresentation,
        NativeSettingsPageModelRequest, NativeStatusItemHost, NativeStatusItemPresentation,
        NativeStatusItemRequest, NativeStatusMenuCommandHost, NativeStatusMenuCommandRequest,
        NativeStatusMenuCommandResult,
    },
    render_protocol::{NativeDrawCommand, NativeDrawFill, NativeDrawPlan},
    settings::SettingsPageSpec,
    shell_layout::{ZsShellLayoutSpec, ZsShellRuntime},
    tray::TraySpec,
    view::{
        live_view_runtime, live_view_runtime_with_app_commands, AppCx, SharedLiveViewRuntime, View,
        ViewEvent, ViewEventCx, ViewInteractionPlan, ViewLayoutCx, ViewNode, ViewPaintCx,
        ViewTextMeasurements,
    },
    window::{Window, WindowSpec},
};

/// A backend-neutral pointer button used by retained View input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ZsPointerButton {
    Primary,
    Secondary,
    Middle,
    Auxiliary(u16),
}

/// Keyboard modifiers sampled with a pointer event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ZsPointerModifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub super_key: bool,
}

impl ZsPointerModifiers {
    pub const fn new(shift: bool, control: bool, alt: bool, super_key: bool) -> Self {
        Self {
            shift,
            control,
            alt,
            super_key,
        }
    }
}

pub fn native_window(title: impl Into<String>) -> NativeWindowBuilder {
    NativeWindowBuilder::new(title)
}

#[cfg(feature = "native-smoke")]
pub(crate) fn record_native_display_scale(backend: &str, event: &str, scale: f64) {
    use std::io::Write;
    let Some(path) = std::env::var_os("ZSUI_NATIVE_SCALE_TRACE") else {
        return;
    };
    let path = std::path::PathBuf::from(path);
    if !path.is_absolute() || !scale.is_finite() || scale <= 0.0 {
        return;
    }
    let result = (|| -> std::io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        writeln!(
            file,
            "{}",
            serde_json::json!({"schema":"zsui.native-display-scale/v1","backend":backend,"event":event,"scale":scale})
        )
    })();
    if let Err(error) = result {
        eprintln!("Could not record native display scale: {error}");
    }
}

/// A cloneable, thread-safe request handle for rebuilding one retained UI.
///
/// Applications can mutate app-owned shared state on a worker thread and then
/// call [`UiInvalidationHandle::request_rebuild`]. The selected native host
/// wakes its event loop and rebuilds the stateful View at its next native draw
/// callback. Requests up to the start of that rebuild share one frame. A new
/// request during the rebuild schedules the next frame. No idle polling or
/// application timer is required. Each handle belongs to one stateful window.
#[derive(Clone, Default)]
pub struct UiInvalidationHandle {
    inner: std::sync::Arc<UiInvalidationState>,
}

type UiInvalidationTarget = std::sync::Arc<dyn Fn() + Send + Sync + 'static>;

#[derive(Default)]
struct UiInvalidationState {
    closed: std::sync::atomic::AtomicBool,
    pending: std::sync::atomic::AtomicBool,
    next_binding: std::sync::atomic::AtomicU64,
    target: std::sync::Mutex<Option<(u64, UiInvalidationTarget)>>,
    commands: std::sync::Mutex<std::collections::VecDeque<Command>>,
}

impl std::fmt::Debug for UiInvalidationHandle {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UiInvalidationHandle")
            .field(
                "pending",
                &self
                    .inner
                    .pending
                    .load(std::sync::atomic::Ordering::Acquire),
            )
            .finish_non_exhaustive()
    }
}

impl PartialEq for UiInvalidationHandle {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for UiInvalidationHandle {}

impl UiInvalidationHandle {
    /// Creates an unbound invalidation handle.
    ///
    /// A request made before the native window starts remains pending and is
    /// delivered when the event loop binds the window.
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues an owned application command for delivery on the native UI thread.
    /// Up to 32 commands are retained, including before the window binds. A
    /// suspended view can receive commands that restore or close its window.
    pub fn request_app_command(&self, command: Command) -> crate::ZsuiResult<()> {
        if let Command::Custom { id, payload } = &command {
            if id.is_empty()
                || id.len() > 256
                || payload.as_ref().is_some_and(|value| value.len() > 65536)
            {
                return Err(crate::ZsuiError::invalid_spec(
                    "application_command",
                    "command identifier or payload exceeds its bound",
                ));
            }
        }
        let first_command = {
            let mut commands = self
                .inner
                .commands
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if self.inner.closed.load(std::sync::atomic::Ordering::Acquire) {
                return Err(crate::ZsuiError::host(
                    "queue_application_command",
                    "The window has been destroyed",
                ));
            }
            if commands.len() >= 32 {
                return Err(crate::ZsuiError::host(
                    "queue_application_command",
                    "the window command queue is full",
                ));
            }
            let first = commands.is_empty();
            commands.push_back(command);
            first
        };
        // A hidden window may retain a pending repaint indefinitely. The
        // command queue has an independent wake so restore is still delivered.
        if first_command {
            self.wake();
        }
        Ok(())
    }

    fn has_commands(&self) -> bool {
        !self
            .inner
            .commands
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty()
    }

    fn take_command(&self) -> Option<Command> {
        self.inner
            .commands
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pop_front()
    }

    /// Requests one stateful View rebuild and repaint.
    ///
    /// Returns `true` when this call changes the handle from idle to pending,
    /// or `false` when an earlier request is already waiting. This method is
    /// safe to call from any thread and never performs UI work on the caller.
    pub fn request_rebuild(&self) -> bool {
        if self.inner.closed.load(std::sync::atomic::Ordering::Acquire) {
            return false;
        }
        if self
            .inner
            .pending
            .swap(true, std::sync::atomic::Ordering::AcqRel)
        {
            return false;
        }
        self.wake();
        true
    }

    /// Publishes an application-owned display snapshot only when it changed.
    /// Returns whether the value changed, even if a previous frame is pending.
    /// The state lock is released before waking the host or dropping the old value.
    pub fn publish_if_changed<T: PartialEq>(
        &self,
        state: &std::sync::Mutex<T>,
        next: T,
    ) -> ZsuiResult<bool> {
        let previous = {
            let mut current = state.lock().map_err(|_| {
                ZsuiError::host("publish_view_state", "application state lock is poisoned")
            })?;
            if *current == next {
                return Ok(false);
            }
            std::mem::replace(&mut *current, next)
        };
        self.request_rebuild();
        drop(previous);
        Ok(true)
    }

    fn wake(&self) {
        let target = self
            .inner
            .target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|(_, target)| target.clone());
        if let Some(target) = target {
            target();
        }
    }

    pub(crate) fn take_request(&self) -> bool {
        self.inner
            .pending
            .swap(false, std::sync::atomic::Ordering::AcqRel)
    }

    pub(crate) fn bind(&self, target: impl Fn() + Send + Sync + 'static) -> UiInvalidationBinding {
        let id = self
            .inner
            .next_binding
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            .saturating_add(1);
        let target: UiInvalidationTarget = std::sync::Arc::new(target);
        {
            let mut slot = self
                .inner
                .target
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *slot = Some((id, target.clone()));
        }
        if self
            .inner
            .pending
            .load(std::sync::atomic::Ordering::Acquire)
            || self.has_commands()
        {
            target();
        }
        UiInvalidationBinding {
            lease: std::sync::Arc::new(UiInvalidationBindingLease {
                handle: self.clone(),
                id,
            }),
        }
    }

    fn unbind(&self, id: u64) {
        let mut target = self
            .inner
            .target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if target.as_ref().is_some_and(|(current, _)| *current == id) {
            *target = None;
        }
    }
}

#[derive(Clone)]
pub(crate) struct UiInvalidationBinding {
    #[allow(dead_code)]
    lease: std::sync::Arc<UiInvalidationBindingLease>,
}

impl std::fmt::Debug for UiInvalidationBinding {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UiInvalidationBinding")
            .finish_non_exhaustive()
    }
}

struct UiInvalidationBindingLease {
    handle: UiInvalidationHandle,
    id: u64,
}

impl Drop for UiInvalidationBindingLease {
    fn drop(&mut self) {
        self.handle.unbind(self.id);
    }
}

/// Starts the opt-in typestate builder. Content must be attached before
/// `build`, `run` or `run_smoke` becomes available.
///
/// ```compile_fail
/// zsui::typed_native_window("Missing content").run().unwrap();
/// ```
pub fn typed_native_window(
    title: impl Into<String>,
) -> TypedNativeWindowBuilder<NativeWindowContentMissing> {
    TypedNativeWindowBuilder::new(title)
}

pub fn run_native_window(title: impl Into<String>) -> ZsuiResult<ZsuiAppRuntime> {
    native_window(title).run()
}

pub fn run_native_window_smoke(
    title: impl Into<String>,
    options: NativeWindowSmokeRunOptions,
) -> ZsuiResult<NativeWindowSmokeRunReport> {
    native_window(title).run_smoke(options)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct NativeWindowRuntimeHandle(pub u64);

/// Controls how much state a native window retains while it cannot be seen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NativeWindowResourcePolicy {
    /// Keeps the stateful View tree and its transient input resources alive.
    #[default]
    RetainView,
    /// Drops the stateful View tree, draw/hit data and transient input caches
    /// while the window is hidden or minimized, then rebuilds it from retained
    /// application state when the window becomes visible again.
    ReleaseViewWhenHidden,
}

impl NativeWindowResourcePolicy {
    pub const fn releases_view_when_hidden(self) -> bool {
        matches!(self, Self::ReleaseViewWhenHidden)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NativeWindowRuntimeDriverReport {
    pub capabilities: HostCapabilities,
    pub started: bool,
    pub startup_request_count: usize,
    pub window_count: usize,
    pub status_item_count: usize,
    pub status_menu_entry_count: usize,
    pub settings_page_count: usize,
    pub status_item_handle_count: usize,
    pub settings_model_bound: bool,
    pub native_operation_names: Vec<&'static str>,
    pub command_ids: Vec<&'static str>,
    pub app_command_count: usize,
    pub app_command_names: Vec<&'static str>,
    pub pending_event_count: usize,
    pub shutdown_requested: bool,
    pub handles_created: bool,
}

#[derive(Debug, Clone)]
pub struct NativeWindowRuntimeDriver {
    capabilities: HostCapabilities,
    startup_requests: Vec<NativeRuntimeStartupRequest>,
    windows: Vec<WindowSpec>,
    status_items: Vec<TraySpec>,
    status_item_handles: Vec<NativeWindowRuntimeHandle>,
    settings_pages: Vec<SettingsPageSpec>,
    settings_model_bound: bool,
    native_operation_names: Vec<&'static str>,
    command_ids: Vec<&'static str>,
    app_commands: Vec<Command>,
    events: Vec<AppEvent>,
    handles: Option<NativeMainWindowHandles<NativeWindowRuntimeHandle>>,
    next_handle: u64,
    shutdown_requested: bool,
    main_window_visible: bool,
}

impl NativeWindowRuntimeDriver {
    pub fn new() -> Self {
        Self::with_capabilities(HostCapabilities::current_native_window_host())
    }

    pub fn with_capabilities(capabilities: HostCapabilities) -> Self {
        Self {
            capabilities,
            startup_requests: Vec::new(),
            windows: Vec::new(),
            status_items: Vec::new(),
            status_item_handles: Vec::new(),
            settings_pages: Vec::new(),
            settings_model_bound: false,
            native_operation_names: Vec::new(),
            command_ids: Vec::new(),
            app_commands: Vec::new(),
            events: Vec::new(),
            handles: None,
            next_handle: 1,
            shutdown_requested: false,
            main_window_visible: false,
        }
    }

    pub fn capabilities(&self) -> HostCapabilities {
        self.capabilities.clone()
    }

    pub fn startup_requests(&self) -> &[NativeRuntimeStartupRequest] {
        &self.startup_requests
    }

    pub fn window_specs(&self) -> &[WindowSpec] {
        &self.windows
    }

    pub fn status_item_specs(&self) -> &[TraySpec] {
        &self.status_items
    }

    pub fn settings_page_specs(&self) -> &[SettingsPageSpec] {
        &self.settings_pages
    }

    pub fn status_item_handles(&self) -> &[NativeWindowRuntimeHandle] {
        &self.status_item_handles
    }

    pub const fn settings_model_bound(&self) -> bool {
        self.settings_model_bound
    }

    pub fn native_operation_names(&self) -> &[&'static str] {
        &self.native_operation_names
    }

    pub fn command_ids(&self) -> &[&'static str] {
        &self.command_ids
    }

    pub fn app_commands(&self) -> &[Command] {
        &self.app_commands
    }

    pub const fn handles(&self) -> Option<NativeMainWindowHandles<NativeWindowRuntimeHandle>> {
        self.handles
    }

    pub const fn shutdown_requested(&self) -> bool {
        self.shutdown_requested
    }

    pub fn report(&self) -> NativeWindowRuntimeDriverReport {
        let handles_created = self.handles.is_some() || !self.startup_requests.is_empty();
        NativeWindowRuntimeDriverReport {
            capabilities: self.capabilities.clone(),
            started: !self.startup_requests.is_empty(),
            startup_request_count: self.startup_requests.len(),
            window_count: self.windows.len(),
            status_item_count: self.status_items.len(),
            status_menu_entry_count: self
                .status_items
                .iter()
                .map(|item| menu_entry_count(&item.menu))
                .sum(),
            settings_page_count: self.settings_pages.len(),
            status_item_handle_count: self.status_item_handles.len(),
            settings_model_bound: self.settings_model_bound,
            native_operation_names: self.native_operation_names.clone(),
            command_ids: self.command_ids.clone(),
            app_command_count: self.app_commands.len(),
            app_command_names: self.app_commands.iter().map(app_command_name).collect(),
            pending_event_count: self.events.len(),
            shutdown_requested: self.shutdown_requested,
            handles_created,
        }
    }

    pub fn run_started_window_smoke(
        &self,
        options: NativeWindowSmokeRunOptions,
    ) -> ZsuiResult<NativeWindowSmokeRunReport> {
        crate::desktop_runtime::run_smoke_event_loop(
            self.windows.clone(),
            Vec::new(),
            NativeViewInputRuntime::default(),
            None,
            options,
        )
    }
}

impl Default for NativeWindowRuntimeDriver {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeRuntimeDriver<UiCommand, AppEvent> for NativeWindowRuntimeDriver {
    type WindowHandle = NativeWindowRuntimeHandle;

    fn start_runtime(
        &mut self,
        request: NativeRuntimeStartupRequest,
    ) -> NativeRuntimeStartupResult<Self::WindowHandle> {
        let window = window_spec_from_startup_request(&request);
        let main_window_visible = window.visible;
        let status_item = request.status_item.clone();
        let settings_pages = request.settings_pages.clone();
        let handles = NativeMainWindowHandles {
            main: self.allocate_handle(),
            quick: self.allocate_handle(),
        };
        self.startup_requests.push(request);
        self.windows.push(window);
        if let Some(status_item) = status_item {
            let presentation =
                self.create_status_item(NativeStatusItemRequest::from_tray_spec(&status_item));
            if matches!(presentation, NativeStatusItemPresentation::Failed) {
                return NativeRuntimeStartupResult::Failed;
            }
        }
        if !settings_pages.is_empty() {
            let presentation =
                self.bind_settings_pages(NativeSettingsPageModelRequest::new(settings_pages));
            if matches!(presentation, NativeSettingsPageModelPresentation::Failed) {
                return NativeRuntimeStartupResult::Failed;
            }
        }
        self.handles = Some(handles);
        self.shutdown_requested = false;
        self.main_window_visible = main_window_visible;
        self.events.push(AppEvent::Started);
        self.events.push(AppEvent::WindowCreated {
            window: WindowId(handles.main.0),
        });
        NativeRuntimeStartupResult::Started(handles)
    }

    fn dispatch_ui_command(&mut self, command: UiCommand) {
        let command_id = command.id.0;
        self.command_ids.push(command_id);
        self.events.push(AppEvent::Custom {
            id: command_id.to_string(),
            payload: None,
        });
    }

    fn poll_application_event(&mut self) -> Option<AppEvent> {
        self.events.pop()
    }

    fn request_shutdown(&mut self) {
        self.shutdown_requested = true;
        self.handles = None;
        for handle in self.status_item_handles.clone() {
            self.destroy_status_item(handle);
        }
        self.clear_settings_pages();
        self.events.push(AppEvent::QuitRequested);
    }
}

impl AppCommandExecutor for NativeWindowRuntimeDriver {
    fn execute_app_command(&mut self, command: Command) -> ZsuiResult<Vec<AppEvent>> {
        self.app_commands.push(command.clone());
        let events = match command {
            Command::ShowMainWindow => {
                self.main_window_visible = true;
                vec![AppEvent::WindowShown {
                    window: self.main_window_id()?,
                }]
            }
            Command::HideMainWindow => {
                self.main_window_visible = false;
                vec![AppEvent::WindowHidden {
                    window: self.main_window_id()?,
                }]
            }
            Command::ToggleMainWindow => {
                self.main_window_visible = !self.main_window_visible;
                let window = self.main_window_id()?;
                if self.main_window_visible {
                    vec![AppEvent::WindowShown { window }]
                } else {
                    vec![AppEvent::WindowHidden { window }]
                }
            }
            Command::OpenQuickPanel => vec![AppEvent::WindowShown {
                window: self.quick_window_id()?,
            }],
            Command::Quit => {
                self.request_shutdown();
                return Ok(vec![AppEvent::QuitRequested]);
            }
            Command::Custom { id, payload } => vec![AppEvent::Custom { id, payload }],
            command => vec![AppEvent::Custom {
                id: format!("zsui.command.{}", app_command_name(&command)),
                payload: None,
            }],
        };
        self.events.extend(events.iter().cloned());
        Ok(events)
    }
}

impl UiCommandExecutor for NativeWindowRuntimeDriver {
    fn execute_ui_command(&mut self, command: UiCommand) -> ZsuiResult<Vec<AppEvent>> {
        let event = AppEvent::Custom {
            id: command.id.0.to_string(),
            payload: None,
        };
        <Self as NativeRuntimeDriver<UiCommand, AppEvent>>::dispatch_ui_command(self, command);
        Ok(vec![event])
    }
}

impl NativeWindowRuntimeDriver {
    fn allocate_handle(&mut self) -> NativeWindowRuntimeHandle {
        let handle = NativeWindowRuntimeHandle(self.next_handle);
        self.next_handle += 1;
        handle
    }

    fn record_native_operation(&mut self, operation_name: &'static str) {
        self.native_operation_names.push(operation_name);
    }

    fn main_window_id(&self) -> ZsuiResult<WindowId> {
        self.handles
            .map(|handles| WindowId(handles.main.0))
            .ok_or_else(|| ZsuiError::host("execute_app_command", "native runtime is not started"))
    }

    fn quick_window_id(&self) -> ZsuiResult<WindowId> {
        self.handles
            .map(|handles| WindowId(handles.quick.0))
            .ok_or_else(|| ZsuiError::host("execute_app_command", "native runtime is not started"))
    }
}

impl NativeStatusItemHost for NativeWindowRuntimeDriver {
    type Handle = NativeWindowRuntimeHandle;

    fn create_status_item(
        &mut self,
        request: NativeStatusItemRequest,
    ) -> NativeStatusItemPresentation<Self::Handle> {
        self.record_native_operation("create_status_item");
        let handle = self.allocate_handle();
        self.status_item_handles.push(handle);
        self.status_items.push(request.into_tray_spec());
        NativeStatusItemPresentation::Created(handle)
    }

    fn set_status_item_tooltip(&mut self, handle: Self::Handle, tooltip: Option<String>) {
        self.record_native_operation("set_status_item_tooltip");
        if let Some(index) = self
            .status_item_handles
            .iter()
            .position(|candidate| *candidate == handle)
        {
            self.status_items[index].tooltip = tooltip;
        }
    }

    fn set_status_item_menu(&mut self, handle: Self::Handle, menu: MenuSpec) {
        self.record_native_operation("set_status_item_menu");
        if let Some(index) = self
            .status_item_handles
            .iter()
            .position(|candidate| *candidate == handle)
        {
            self.status_items[index].menu = menu;
        }
    }

    fn destroy_status_item(&mut self, handle: Self::Handle) {
        self.record_native_operation("destroy_status_item");
        let _ = self
            .status_item_handles
            .iter()
            .position(|candidate| *candidate == handle);
    }
}

impl NativeSettingsPageModelHost for NativeWindowRuntimeDriver {
    fn bind_settings_pages(
        &mut self,
        request: NativeSettingsPageModelRequest,
    ) -> NativeSettingsPageModelPresentation {
        self.record_native_operation("bind_settings_pages");
        let page_count = request.page_count();
        let item_count = request.item_count();
        self.settings_pages = request.pages;
        self.settings_model_bound = true;
        NativeSettingsPageModelPresentation::Bound {
            page_count,
            item_count,
        }
    }

    fn update_settings_pages(&mut self, request: NativeSettingsPageModelRequest) {
        self.record_native_operation("update_settings_pages");
        self.settings_pages = request.pages;
        self.settings_model_bound = true;
    }

    fn clear_settings_pages(&mut self) {
        self.record_native_operation("clear_settings_pages");
        self.settings_model_bound = false;
    }
}

impl NativeStatusMenuCommandHost for NativeWindowRuntimeDriver {
    fn dispatch_status_menu_command(
        &mut self,
        request: NativeStatusMenuCommandRequest,
    ) -> NativeStatusMenuCommandResult {
        self.record_native_operation("dispatch_status_menu_command");
        let Some(status_item) = self.status_items.get(request.status_item_index) else {
            return NativeStatusMenuCommandResult::NotFound;
        };
        let result = native_status_menu_command_from_menu(&status_item.menu, &request);
        if let NativeStatusMenuCommandResult::Dispatched(command) = &result {
            self.events.push(AppEvent::TrayCommand {
                command: command.clone(),
            });
        }
        result
    }
}

impl NativeSettingsItemUpdateHost for NativeWindowRuntimeDriver {
    fn update_settings_item_value(
        &mut self,
        request: NativeSettingsItemUpdateRequest,
    ) -> NativeSettingsItemUpdateResult {
        self.record_native_operation("update_settings_item_value");
        if !self.settings_model_bound {
            return NativeSettingsItemUpdateResult::NotBound;
        }

        let page_id = request.page_id;
        let item_id = request.item_id;
        let value = request.value;
        let Some(page) = self
            .settings_pages
            .iter_mut()
            .find(|page| page.id == page_id.as_str())
        else {
            return NativeSettingsItemUpdateResult::PageNotFound;
        };
        let Some(item) = page
            .items
            .iter_mut()
            .find(|item| item.id == item_id.as_str())
        else {
            return NativeSettingsItemUpdateResult::ItemNotFound;
        };

        item.default_value = Some(value);
        self.events.push(AppEvent::SettingsChanged {
            page: page_id,
            item: item_id,
        });
        NativeSettingsItemUpdateResult::Updated
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum NativeViewKey {
    Enter,
    Escape,
    Tab,
    Space,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
}

/// Keys a focused text input owns even when the application binds them.
#[cfg(feature = "shortcuts")]
fn native_shortcut_yields_to_text_input(accelerator: crate::ZsAccelerator) -> bool {
    use crate::ZsAcceleratorKey as Key;
    let key = accelerator.key();
    if matches!(key, Key::Function(_) | Key::Escape) {
        return false;
    }
    let primary_only = accelerator.uses_primary() && !accelerator.uses_alt();
    if !accelerator.uses_primary() && !accelerator.uses_alt() && !accelerator.uses_super() {
        // Plain and Shift+ keys type, delete or move the caret.
        return true;
    }
    primary_only
        && match key {
            Key::Character(character) => {
                matches!(
                    character.to_ascii_uppercase(),
                    'A' | 'C' | 'V' | 'X' | 'Y' | 'Z'
                )
            }
            Key::Enter
            | Key::Backspace
            | Key::Delete
            | Key::Left
            | Key::Right
            | Key::Up
            | Key::Down
            | Key::Home
            | Key::End => true,
            _ => false,
        }
}

#[cfg(feature = "tabs")]
fn native_tab_cycle_offset(
    platform: crate::ZsTabPlatformStyle,
    key: NativeViewKey,
    shift: bool,
    control: bool,
) -> Option<isize> {
    use crate::platform_component_profile::PlatformTabCycleShortcut;

    if !control {
        return None;
    }
    let shortcut = crate::platform_component_profile::PlatformComponentProfile::for_style(platform)
        .tabs
        .cycle_shortcut;
    match (shortcut, key) {
        (PlatformTabCycleShortcut::ControlTab, NativeViewKey::Tab) => {
            Some(if shift { -1 } else { 1 })
        }
        (PlatformTabCycleShortcut::ControlPage, NativeViewKey::PageUp) => Some(-1),
        (PlatformTabCycleShortcut::ControlPage, NativeViewKey::PageDown) => Some(1),
        _ => None,
    }
}

#[cfg(feature = "combo")]
const NATIVE_COMBO_TYPE_AHEAD_TIMEOUT: Duration = Duration::from_millis(1_000);

#[cfg(feature = "combo")]
#[derive(Debug, Clone, Default)]
pub(crate) struct NativeComboTypeAheadState {
    widget: Option<crate::WidgetId>,
    query: String,
    last_input: Option<Instant>,
}

#[cfg(feature = "combo")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NativeComboTypeAheadQuery {
    pub(crate) text: String,
    cycle_from_selection: bool,
}

#[cfg(feature = "combo")]
impl NativeComboTypeAheadQuery {
    pub(crate) fn match_start_after(
        &self,
        selected: Option<usize>,
        option_count: usize,
    ) -> Option<usize> {
        if self.cycle_from_selection {
            return selected;
        }
        selected.filter(|index| *index < option_count).map(|index| {
            if index == 0 {
                option_count.saturating_sub(1)
            } else {
                index - 1
            }
        })
    }
}

#[cfg(feature = "combo")]
impl NativeComboTypeAheadState {
    pub(crate) fn push_text(
        &mut self,
        widget: crate::WidgetId,
        text: &str,
        now: Instant,
    ) -> Option<NativeComboTypeAheadQuery> {
        let normalized = text
            .chars()
            .filter(|character| !character.is_control() && !character.is_whitespace())
            .collect::<String>()
            .to_lowercase();
        if normalized.is_empty() {
            return None;
        }

        let continues = self.widget == Some(widget)
            && self.last_input.is_some_and(|last_input| {
                now.checked_duration_since(last_input)
                    .is_some_and(|elapsed| elapsed <= NATIVE_COMBO_TYPE_AHEAD_TIMEOUT)
            });
        let repeated_single_character = continues
            && normalized.chars().count() == 1
            && !self.query.is_empty()
            && self
                .query
                .chars()
                .all(|character| normalized.starts_with(character));
        let cycle_from_selection = !continues || repeated_single_character;
        if !cycle_from_selection {
            self.query.push_str(&normalized);
        } else {
            self.query = normalized;
        }
        self.widget = Some(widget);
        self.last_input = Some(now);
        Some(NativeComboTypeAheadQuery {
            text: self.query.clone(),
            cycle_from_selection,
        })
    }

    pub(crate) fn reset(&mut self) {
        self.widget = None;
        self.query.clear();
        self.last_input = None;
    }
}

impl NativeViewKey {
    pub const fn key_name(self) -> &'static str {
        match self {
            Self::Enter => "enter",
            Self::Escape => "escape",
            Self::Tab => "tab",
            Self::Space => "space",
            Self::Up => "up",
            Self::Down => "down",
            Self::Left => "left",
            Self::Right => "right",
            Self::Home => "home",
            Self::End => "end",
            Self::PageUp => "page_up",
            Self::PageDown => "page_down",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum NativeViewSmokeInput {
    Move(Point),
    Click(Point),
    /// Click the current bounds of a semantic widget after native layout.
    ///
    /// Native proof windows may be constrained by the runner's available
    /// desktop area, so points calculated before the platform creates the
    /// window can be stale. The platform host resolves this target against
    /// its live interaction plan immediately before dispatch.
    ClickWidget(crate::WidgetId),
    Drag {
        start: Point,
        end: Point,
    },
    /// Drag across the current bounds of a semantic widget after native
    /// layout. Text uses stable interior points; a resize divider grows its
    /// pane or column by 64 logical DP, subject to its declared limits.
    DragWidget(crate::WidgetId),
    PointerDrag {
        start: Point,
        end: Point,
        button: ZsPointerButton,
        modifiers: ZsPointerModifiers,
    },
    Text(String),
    /// Sends provisional IME composition text through the platform text-input path.
    ImePreedit {
        text: String,
        /// Scalar-index range selected inside the provisional string.
        selection: Option<(usize, usize)>,
    },
    /// Commits text through the platform IME path.
    ImeCommit(String),
    /// Cancels the active provisional IME composition.
    ImeCancel,
    KeyDown(NativeViewKey),
    Scroll {
        point: Point,
        delta_y: i32,
    },
    WindowCloseRequest,
}

/// Privacy-preserving metadata for one scripted native text input.
///
/// Proof reports intentionally omit the original text so password or product
/// content cannot leak through a generic host diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NativeTextInputScriptEvidence {
    pub scalar_count: usize,
    pub line_break_count: usize,
    pub contains_cjk: bool,
    pub contains_right_to_left: bool,
    pub contains_combining_mark: bool,
    pub contains_joiner: bool,
}

impl NativeTextInputScriptEvidence {
    fn from_text(text: &str) -> Self {
        Self {
            scalar_count: text.chars().count(),
            line_break_count: text.chars().filter(|character| *character == '\n').count(),
            contains_cjk: text.chars().any(native_proof_character_is_cjk),
            contains_right_to_left: text.chars().any(native_proof_character_is_right_to_left),
            contains_combining_mark: text.chars().any(native_proof_character_is_combining_mark),
            contains_joiner: text.chars().any(|character| character == '\u{200d}'),
        }
    }
}

const fn native_view_key_is_text_navigation(key: NativeViewKey) -> bool {
    matches!(
        key,
        NativeViewKey::Up
            | NativeViewKey::Down
            | NativeViewKey::Left
            | NativeViewKey::Right
            | NativeViewKey::Home
            | NativeViewKey::End
            | NativeViewKey::PageUp
            | NativeViewKey::PageDown
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NativeTextNavigationEvidence {
    pub backend: String,
    pub key: NativeViewKey,
    pub handled: bool,
    pub caret: Option<usize>,
    pub selection: Option<(usize, usize)>,
}

fn native_proof_character_is_cjk(character: char) -> bool {
    matches!(
        character as u32,
        0x3400..=0x4dbf
            | 0x4e00..=0x9fff
            | 0x20000..=0x323af
            | 0x3040..=0x30ff
            | 0x31f0..=0x31ff
            | 0xac00..=0xd7af
    )
}

fn native_proof_character_is_right_to_left(character: char) -> bool {
    matches!(
        character as u32,
        0x0590..=0x08ff | 0xfb1d..=0xfdff | 0xfe70..=0xfeff
    )
}

fn native_proof_character_is_combining_mark(character: char) -> bool {
    matches!(
        character as u32,
        0x0300..=0x036f
            | 0x1ab0..=0x1aff
            | 0x1dc0..=0x1dff
            | 0x20d0..=0x20ff
            | 0xfe20..=0xfe2f
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NativeWindowSmokeRunOptions {
    pub auto_close_after_ms: u64,
    pub require_visible_window: bool,
    pub screenshot_file: Option<String>,
    pub require_screenshot: bool,
    pub status_item: Option<TraySpec>,
    pub require_status_item: bool,
    pub native_window_resize: Option<Size>,
    pub require_native_window_resize: bool,
    pub native_view_click_points: Vec<Point>,
    pub native_view_text_inputs: Vec<String>,
    pub native_view_key_downs: Vec<NativeViewKey>,
    pub native_view_scroll_inputs: Vec<(Point, i32)>,
    pub native_view_inputs: Vec<NativeViewSmokeInput>,
}

impl NativeWindowSmokeRunOptions {
    pub const fn new(auto_close_after_ms: u64) -> Self {
        Self {
            auto_close_after_ms,
            require_visible_window: true,
            screenshot_file: None,
            require_screenshot: false,
            status_item: None,
            require_status_item: false,
            native_window_resize: None,
            require_native_window_resize: false,
            native_view_click_points: Vec::new(),
            native_view_text_inputs: Vec::new(),
            native_view_key_downs: Vec::new(),
            native_view_scroll_inputs: Vec::new(),
            native_view_inputs: Vec::new(),
        }
    }

    pub const fn quick() -> Self {
        Self::new(750)
    }

    pub const fn require_visible_window(mut self, require_visible_window: bool) -> Self {
        self.require_visible_window = require_visible_window;
        self
    }

    pub fn screenshot_file(mut self, screenshot_file: impl Into<String>) -> Self {
        self.screenshot_file = Some(screenshot_file.into());
        self
    }

    pub const fn require_screenshot(mut self, require_screenshot: bool) -> Self {
        self.require_screenshot = require_screenshot;
        self
    }

    pub fn status_item(mut self, status_item: TraySpec) -> Self {
        self.status_item = Some(status_item);
        self
    }

    pub const fn require_status_item(mut self, require_status_item: bool) -> Self {
        self.require_status_item = require_status_item;
        self
    }

    /// Requests one real native client-area resize during the smoke run.
    ///
    /// The selected desktop backend must resize its actual top-level window;
    /// directly changing the shared View surface does not satisfy this proof.
    pub const fn native_window_resize(mut self, size: Size) -> Self {
        self.native_window_resize = Some(Size {
            width: if size.width < 1 { 1 } else { size.width },
            height: if size.height < 1 { 1 } else { size.height },
        });
        self
    }

    pub const fn require_native_window_resize(mut self, required: bool) -> Self {
        self.require_native_window_resize = required;
        self
    }

    pub fn native_view_click(mut self, point: Point) -> Self {
        self.native_view_click_points.push(point);
        self.native_view_inputs
            .push(NativeViewSmokeInput::Click(point));
        self
    }

    pub fn native_view_click_widget(mut self, widget: crate::WidgetId) -> Self {
        self.native_view_inputs
            .push(NativeViewSmokeInput::ClickWidget(widget));
        self
    }

    pub fn native_view_pointer_move(mut self, point: Point) -> Self {
        self.native_view_inputs
            .push(NativeViewSmokeInput::Move(point));
        self
    }

    pub fn native_view_clicks(mut self, points: impl IntoIterator<Item = Point>) -> Self {
        for point in points {
            self = self.native_view_click(point);
        }
        self
    }

    pub fn native_view_drag(mut self, start: Point, end: Point) -> Self {
        self.native_view_inputs
            .push(NativeViewSmokeInput::Drag { start, end });
        self
    }

    pub fn native_view_drag_widget(mut self, widget: crate::WidgetId) -> Self {
        self.native_view_inputs
            .push(NativeViewSmokeInput::DragWidget(widget));
        self
    }

    pub fn native_view_pointer_drag(
        mut self,
        start: Point,
        end: Point,
        button: ZsPointerButton,
        modifiers: ZsPointerModifiers,
    ) -> Self {
        self.native_view_inputs
            .push(NativeViewSmokeInput::PointerDrag {
                start,
                end,
                button,
                modifiers,
            });
        self
    }

    pub fn native_view_text_input(mut self, text: impl Into<String>) -> Self {
        let text = text.into();
        self.native_view_text_inputs.push(text.clone());
        self.native_view_inputs
            .push(NativeViewSmokeInput::Text(text));
        self
    }

    pub fn native_view_text_inputs<I, S>(mut self, texts: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for text in texts {
            self = self.native_view_text_input(text);
        }
        self
    }

    pub fn native_view_ime_preedit(
        mut self,
        text: impl Into<String>,
        selection: Option<(usize, usize)>,
    ) -> Self {
        self.native_view_inputs
            .push(NativeViewSmokeInput::ImePreedit {
                text: text.into(),
                selection,
            });
        self
    }

    pub fn native_view_ime_commit(mut self, text: impl Into<String>) -> Self {
        self.native_view_inputs
            .push(NativeViewSmokeInput::ImeCommit(text.into()));
        self
    }

    pub fn native_view_ime_cancel(mut self) -> Self {
        self.native_view_inputs
            .push(NativeViewSmokeInput::ImeCancel);
        self
    }

    pub fn native_view_key_down(mut self, key: NativeViewKey) -> Self {
        self.native_view_key_downs.push(key);
        self.native_view_inputs
            .push(NativeViewSmokeInput::KeyDown(key));
        self
    }

    pub fn native_view_key_downs(mut self, keys: impl IntoIterator<Item = NativeViewKey>) -> Self {
        for key in keys {
            self = self.native_view_key_down(key);
        }
        self
    }

    pub fn native_view_scroll(mut self, point: Point, delta_y: i32) -> Self {
        self.native_view_scroll_inputs.push((point, delta_y));
        self.native_view_inputs
            .push(NativeViewSmokeInput::Scroll { point, delta_y });
        self
    }

    pub fn native_view_scrolls(mut self, inputs: impl IntoIterator<Item = (Point, i32)>) -> Self {
        for (point, delta_y) in inputs {
            self = self.native_view_scroll(point, delta_y);
        }
        self
    }

    pub fn native_window_close_request(mut self) -> Self {
        self.native_view_inputs
            .push(NativeViewSmokeInput::WindowCloseRequest);
        self
    }
}

impl Default for NativeWindowSmokeRunOptions {
    fn default() -> Self {
        Self::quick()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NativeViewCaptureEvidence {
    pub platform: &'static str,
    pub backend: &'static str,
    pub display_server: Option<&'static str>,
    pub logical_width: u32,
    pub logical_height: u32,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub scale_factor: f64,
    pub typography_scale: f32,
    pub typography: crate::NativeTypographyProfile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NativeWindowResizeEvidence {
    pub backend: &'static str,
    pub requested_size: Size,
    pub initial_size: Option<Size>,
    pub final_size: Option<Size>,
    pub native_event_count: usize,
    pub applied: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NativeWindowSmokeRunReport {
    pub requested_window_count: usize,
    pub created_window_count: usize,
    pub window_menu_requested_count: usize,
    pub window_menu_attached_count: usize,
    pub window_menu_native_command_count: usize,
    pub window_menu_command_routed: bool,
    pub window_menu_command_error: Option<String>,
    pub window_menu_surface_created: bool,
    pub window_menu_surface_height: u32,
    pub window_menu_surface_open_at_capture: bool,
    pub close_requested_count: usize,
    pub native_view_window_close_request_count: usize,
    pub native_view_window_close_veto_count: usize,
    pub auto_close_after_ms: u64,
    pub exited_by_auto_close: bool,
    pub startup_error: Option<String>,
    pub screenshot_file: Option<String>,
    pub screenshot_captured: bool,
    pub screenshot_error: Option<String>,
    pub native_view_capture: Option<NativeViewCaptureEvidence>,
    pub native_window_resize_required: bool,
    pub native_window_resize: Option<NativeWindowResizeEvidence>,
    pub native_window_resize_error: Option<String>,
    pub process_memory_during_runtime: Option<crate::NativeProofProcessMemoryEvidence>,
    pub native_accessibility_backend: Option<&'static str>,
    pub native_accessibility_node_count: usize,
    pub native_accessibility_action_count: usize,
    pub draw_plan_requested: bool,
    pub draw_plan_window_count: usize,
    pub high_contrast_draw_plan_window_count: usize,
    pub draw_command_count: usize,
    pub text_command_count: usize,
    pub native_view_hit_target_count: usize,
    pub native_view_click_count: usize,
    pub native_view_event_count: usize,
    pub native_view_message_count: usize,
    pub native_view_ui_command_count: usize,
    pub native_view_ui_command_executed_count: usize,
    pub native_view_ui_command_failed_count: usize,
    pub native_view_ui_command_unhandled_count: usize,
    pub native_view_ui_command_event_count: usize,
    pub native_view_ui_command_errors: Vec<String>,
    pub native_view_app_command_count: usize,
    pub native_view_app_command_executed_count: usize,
    pub native_view_app_command_failed_count: usize,
    pub native_view_app_command_unhandled_count: usize,
    pub native_view_app_command_event_count: usize,
    pub native_view_app_command_names: Vec<&'static str>,
    pub native_view_app_command_errors: Vec<String>,
    pub native_view_ui_command_ids: Vec<&'static str>,
    pub native_view_live_revision: u64,
    pub native_view_quit_requested: bool,
    pub native_view_unhandled_click_count: usize,
    pub native_view_focus_count: usize,
    pub native_view_focus_visual_count: usize,
    pub native_view_focus_traversal_count: usize,
    pub native_view_focused_widget: Option<u64>,
    pub native_view_text_input_count: usize,
    pub native_view_text_input_script_evidence: Vec<NativeTextInputScriptEvidence>,
    pub native_view_ime_preedit_update_count: usize,
    pub native_view_ime_commit_count: usize,
    pub native_view_ime_cancel_count: usize,
    pub native_view_ime_caret_rect_observation_count: usize,
    pub native_view_ime_preedit_active: bool,
    pub native_view_ime_selection: Option<(usize, usize)>,
    pub native_view_ime_caret_rect: Option<Rect>,
    pub native_view_ime_preedit_script_evidence: Vec<NativeTextInputScriptEvidence>,
    pub native_view_ime_commit_script_evidence: Vec<NativeTextInputScriptEvidence>,
    pub native_view_text_navigation_count: usize,
    pub native_view_text_navigation_evidence: Vec<NativeTextNavigationEvidence>,
    pub native_view_text_selection_change_count: usize,
    pub native_view_text_selection: Option<(usize, usize)>,
    pub native_view_text_caret: Option<usize>,
    pub native_view_text_edit_command_count: usize,
    pub native_view_text_clipboard_read_count: usize,
    pub native_view_text_clipboard_write_count: usize,
    pub native_view_text_undo_count: usize,
    pub native_view_text_redo_count: usize,
    pub native_view_text_edit_command_errors: Vec<String>,
    pub native_view_pointer_down_count: usize,
    pub native_view_pointer_move_count: usize,
    pub native_view_pointer_up_count: usize,
    pub native_view_canvas_pointer_event_count: usize,
    pub native_view_canvas_pointer_drag_count: usize,
    pub native_view_pointer_visual_change_count: usize,
    pub native_view_text_drag_count: usize,
    pub native_view_text_drag_scroll_count: usize,
    pub native_view_slider_value_change_count: usize,
    pub native_view_slider_keyboard_change_count: usize,
    pub native_view_slider_drag_count: usize,
    pub native_view_scrollbar_drag_count: usize,
    pub native_view_items_repeater_viewport_change_count: usize,
    pub native_view_items_repeater_scrollbar_drag_count: usize,
    pub native_view_color_picker_value_change_count: usize,
    pub native_view_color_picker_channel_change_count: usize,
    pub native_view_color_picker_expanded_change_count: usize,
    pub native_view_color_picker_drag_count: usize,
    pub native_view_radio_selection_count: usize,
    pub native_view_radio_keyboard_selection_count: usize,
    pub native_view_radio_keyboard_focus_only_count: usize,
    pub native_view_auto_suggest_expanded_change_count: usize,
    pub native_view_auto_suggest_highlight_change_count: usize,
    pub native_view_auto_suggest_submit_count: usize,
    pub native_view_auto_suggest_clear_count: usize,
    pub native_view_tree_expansion_change_count: usize,
    pub native_view_tree_selection_count: usize,
    pub native_view_tree_invoke_count: usize,
    pub native_view_grid_view_selection_count: usize,
    pub native_view_grid_view_invoke_count: usize,
    pub native_view_table_sort_count: usize,
    pub native_view_table_selection_count: usize,
    pub native_view_table_invoke_count: usize,
    pub native_view_content_dialog_focus_count: usize,
    pub native_view_content_dialog_response_count: usize,
    pub native_view_command_palette_query_change_count: usize,
    pub native_view_command_palette_highlight_change_count: usize,
    pub native_view_command_palette_invoke_count: usize,
    pub native_view_command_palette_open_change_count: usize,
    pub native_view_command_palette_clear_count: usize,
    pub native_view_menu_flyout_highlight_change_count: usize,
    pub native_view_menu_flyout_submenu_change_count: usize,
    pub native_view_menu_flyout_invoke_count: usize,
    pub native_view_menu_flyout_open_change_count: usize,
    pub native_view_toast_focus_count: usize,
    pub native_view_toast_response_count: usize,
    pub native_view_toast_timeout_count: usize,
    pub native_view_info_bar_focus_count: usize,
    pub native_view_info_bar_event_count: usize,
    pub native_view_teaching_tip_focus_count: usize,
    pub native_view_teaching_tip_response_count: usize,
    pub native_view_breadcrumb_focus_count: usize,
    pub native_view_breadcrumb_expanded_change_count: usize,
    pub native_view_breadcrumb_selection_count: usize,
    pub native_view_combo_expanded_change_count: usize,
    pub native_view_combo_selection_count: usize,
    pub native_view_combo_keyboard_selection_count: usize,
    pub native_view_combo_type_ahead_match_count: usize,
    pub native_view_combo_scroll_count: usize,
    pub native_view_tab_selection_count: usize,
    pub native_view_tab_keyboard_selection_count: usize,
    pub native_view_tab_keyboard_focus_only_count: usize,
    pub native_view_toggle_count: usize,
    pub native_view_selection_count: usize,
    pub native_view_keyboard_selection_count: usize,
    pub native_view_key_down_count: usize,
    pub native_view_keyboard_activation_count: usize,
    pub native_view_unhandled_key_count: usize,
    pub native_view_scroll_count: usize,
    pub native_view_unhandled_scroll_count: usize,
    pub status_item_requested: bool,
    pub status_item_required: bool,
    pub status_item_created: bool,
    pub status_item_menu_item_count: usize,
    pub status_item_error: Option<String>,
    pub status_menu_native_command_count: usize,
    pub status_menu_command_routed: bool,
    pub status_menu_command_error: Option<String>,
    pub status_menu_popup_created: bool,
    pub status_menu_popup_command_count: usize,
    pub status_menu_popup_destroyed: bool,
    pub status_menu_popup_error: Option<String>,
    pub events: Vec<String>,
}

impl NativeWindowSmokeRunReport {
    pub fn empty(options: NativeWindowSmokeRunOptions) -> Self {
        let status_item_requested = options.status_item.is_some();
        let status_item_menu_item_count = options
            .status_item
            .as_ref()
            .map(|status_item| status_item.menu.items.len())
            .unwrap_or(0);
        Self {
            requested_window_count: 0,
            created_window_count: 0,
            window_menu_requested_count: 0,
            window_menu_attached_count: 0,
            window_menu_native_command_count: 0,
            window_menu_command_routed: false,
            window_menu_command_error: None,
            window_menu_surface_created: false,
            window_menu_surface_height: 0,
            window_menu_surface_open_at_capture: false,
            close_requested_count: 0,
            native_view_window_close_request_count: 0,
            native_view_window_close_veto_count: 0,
            auto_close_after_ms: options.auto_close_after_ms,
            exited_by_auto_close: false,
            startup_error: None,
            screenshot_file: options.screenshot_file,
            screenshot_captured: false,
            screenshot_error: None,
            native_view_capture: None,
            native_window_resize_required: options.require_native_window_resize,
            native_window_resize: None,
            native_window_resize_error: None,
            process_memory_during_runtime: None,
            native_accessibility_backend: None,
            native_accessibility_node_count: 0,
            native_accessibility_action_count: 0,
            draw_plan_requested: false,
            draw_plan_window_count: 0,
            high_contrast_draw_plan_window_count: 0,
            draw_command_count: 0,
            text_command_count: 0,
            native_view_hit_target_count: 0,
            native_view_click_count: 0,
            native_view_event_count: 0,
            native_view_message_count: 0,
            native_view_ui_command_count: 0,
            native_view_ui_command_executed_count: 0,
            native_view_ui_command_failed_count: 0,
            native_view_ui_command_unhandled_count: 0,
            native_view_ui_command_event_count: 0,
            native_view_ui_command_errors: Vec::new(),
            native_view_app_command_count: 0,
            native_view_app_command_executed_count: 0,
            native_view_app_command_failed_count: 0,
            native_view_app_command_unhandled_count: 0,
            native_view_app_command_event_count: 0,
            native_view_app_command_names: Vec::new(),
            native_view_app_command_errors: Vec::new(),
            native_view_ui_command_ids: Vec::new(),
            native_view_live_revision: 0,
            native_view_quit_requested: false,
            native_view_unhandled_click_count: 0,
            native_view_focus_count: 0,
            native_view_focus_visual_count: 0,
            native_view_focus_traversal_count: 0,
            native_view_focused_widget: None,
            native_view_text_input_count: 0,
            native_view_text_input_script_evidence: Vec::new(),
            native_view_ime_preedit_update_count: 0,
            native_view_ime_commit_count: 0,
            native_view_ime_cancel_count: 0,
            native_view_ime_caret_rect_observation_count: 0,
            native_view_ime_preedit_active: false,
            native_view_ime_selection: None,
            native_view_ime_caret_rect: None,
            native_view_ime_preedit_script_evidence: Vec::new(),
            native_view_ime_commit_script_evidence: Vec::new(),
            native_view_text_navigation_count: 0,
            native_view_text_navigation_evidence: Vec::new(),
            native_view_text_selection_change_count: 0,
            native_view_text_selection: None,
            native_view_text_caret: None,
            native_view_text_edit_command_count: 0,
            native_view_text_clipboard_read_count: 0,
            native_view_text_clipboard_write_count: 0,
            native_view_text_undo_count: 0,
            native_view_text_redo_count: 0,
            native_view_text_edit_command_errors: Vec::new(),
            native_view_pointer_down_count: 0,
            native_view_pointer_move_count: 0,
            native_view_pointer_up_count: 0,
            native_view_canvas_pointer_event_count: 0,
            native_view_canvas_pointer_drag_count: 0,
            native_view_pointer_visual_change_count: 0,
            native_view_text_drag_count: 0,
            native_view_text_drag_scroll_count: 0,
            native_view_slider_value_change_count: 0,
            native_view_slider_keyboard_change_count: 0,
            native_view_slider_drag_count: 0,
            native_view_scrollbar_drag_count: 0,
            native_view_items_repeater_viewport_change_count: 0,
            native_view_items_repeater_scrollbar_drag_count: 0,
            native_view_color_picker_value_change_count: 0,
            native_view_color_picker_channel_change_count: 0,
            native_view_color_picker_expanded_change_count: 0,
            native_view_color_picker_drag_count: 0,
            native_view_radio_selection_count: 0,
            native_view_radio_keyboard_selection_count: 0,
            native_view_radio_keyboard_focus_only_count: 0,
            native_view_auto_suggest_expanded_change_count: 0,
            native_view_auto_suggest_highlight_change_count: 0,
            native_view_auto_suggest_submit_count: 0,
            native_view_auto_suggest_clear_count: 0,
            native_view_tree_expansion_change_count: 0,
            native_view_tree_selection_count: 0,
            native_view_tree_invoke_count: 0,
            native_view_grid_view_selection_count: 0,
            native_view_grid_view_invoke_count: 0,
            native_view_table_sort_count: 0,
            native_view_table_selection_count: 0,
            native_view_table_invoke_count: 0,
            native_view_content_dialog_focus_count: 0,
            native_view_content_dialog_response_count: 0,
            native_view_command_palette_query_change_count: 0,
            native_view_command_palette_highlight_change_count: 0,
            native_view_command_palette_invoke_count: 0,
            native_view_command_palette_open_change_count: 0,
            native_view_command_palette_clear_count: 0,
            native_view_menu_flyout_highlight_change_count: 0,
            native_view_menu_flyout_submenu_change_count: 0,
            native_view_menu_flyout_invoke_count: 0,
            native_view_menu_flyout_open_change_count: 0,
            native_view_toast_focus_count: 0,
            native_view_toast_response_count: 0,
            native_view_toast_timeout_count: 0,
            native_view_info_bar_focus_count: 0,
            native_view_info_bar_event_count: 0,
            native_view_teaching_tip_focus_count: 0,
            native_view_teaching_tip_response_count: 0,
            native_view_breadcrumb_focus_count: 0,
            native_view_breadcrumb_expanded_change_count: 0,
            native_view_breadcrumb_selection_count: 0,
            native_view_combo_expanded_change_count: 0,
            native_view_combo_selection_count: 0,
            native_view_combo_keyboard_selection_count: 0,
            native_view_combo_type_ahead_match_count: 0,
            native_view_combo_scroll_count: 0,
            native_view_tab_selection_count: 0,
            native_view_tab_keyboard_selection_count: 0,
            native_view_tab_keyboard_focus_only_count: 0,
            native_view_toggle_count: 0,
            native_view_selection_count: 0,
            native_view_keyboard_selection_count: 0,
            native_view_key_down_count: 0,
            native_view_keyboard_activation_count: 0,
            native_view_unhandled_key_count: 0,
            native_view_scroll_count: 0,
            native_view_unhandled_scroll_count: 0,
            status_item_requested,
            status_item_required: options.require_status_item,
            status_item_created: false,
            status_item_menu_item_count,
            status_item_error: None,
            status_menu_native_command_count: 0,
            status_menu_command_routed: false,
            status_menu_command_error: None,
            status_menu_popup_created: false,
            status_menu_popup_command_count: 0,
            status_menu_popup_destroyed: false,
            status_menu_popup_error: None,
            events: Vec::new(),
        }
    }

    pub fn visible_window_was_created(&self) -> bool {
        self.created_window_count > 0 && self.startup_error.is_none()
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub(crate) struct NativeViewInputRuntime {
    surface: Option<Rect>,
    dpi: Dpi,
    typography_scale_per_mille: u16,
    text_shaping: crate::native_input_visuals::NativeTextShapingBackend,
    text_measurements: std::sync::Arc<ViewTextMeasurements>,
    interaction_plan: Option<ViewInteractionPlan>,
    ui_command_view: Option<ViewNode<UiCommand>>,
    live_view: Option<SharedLiveViewRuntime>,
    invalidation_handle: Option<UiInvalidationHandle>,
    pointer_paint_pending: bool,
    resource_policy: NativeWindowResourcePolicy,
    view_suspended: bool,
    #[cfg(feature = "window-chrome")]
    window_state: Option<crate::ZsWindowState>,
    animation_epoch: Option<std::time::Instant>,
    focused_widget: Option<crate::WidgetId>,
    focus_outline_visible: bool,
    #[cfg(any(
        feature = "command-palette",
        feature = "dialog",
        feature = "flyout",
        feature = "menu-flyout"
    ))]
    modal_restore_focus: Option<crate::WidgetId>,
    #[cfg(feature = "tooltip")]
    tooltip: crate::tooltip::ZsTooltipRuntime,
    #[cfg(feature = "menu-flyout")]
    menu_flyout_hover: crate::menu_flyout::ZsMenuFlyoutHoverRuntime,
    #[cfg(feature = "toast")]
    toast: crate::toast::ZsToastRuntime,
    text_edit: Option<NativeTextEditState>,
    /// Numeric positions only. Never retain a value, IME buffer or password.
    #[cfg(feature = "textbox")]
    suspended_editor: Option<Box<(NativeTextEditState, bool)>>,
    /// Enter just submitted a text input; swallow the matching carriage-return
    /// character so a multiline editor does not gain a trailing line break.
    #[cfg(feature = "textbox")]
    submit_return_pending: bool,
    #[cfg(feature = "text-input-core")]
    text_history: NativeTextHistory,
    #[cfg(feature = "text-input-core")]
    processing_text_edit_commands: bool,
    text_drag: Option<NativeTextDragState>,
    #[cfg(feature = "resize")]
    resize_drag: Option<resize_runtime::NativeResizeDrag>,
    #[cfg(feature = "canvas")]
    canvas_pointer: Option<NativeCanvasPointerCapture>,
    #[cfg(feature = "combo")]
    combo_type_ahead: NativeComboTypeAheadState,
    #[cfg(feature = "slider")]
    slider_drag: Option<crate::WidgetId>,
    #[cfg(feature = "scroll")]
    scrollbar_drag: Option<NativeScrollbarDrag>,
    #[cfg(feature = "virtual-list")]
    items_repeater_scrollbar_drag: Option<NativeScrollbarDrag>,
    #[cfg(feature = "color-picker")]
    color_picker_drag: Option<(crate::WidgetId, crate::ViewHitTargetKind)>,
    #[cfg(feature = "canvas")]
    canvas_hover: Option<(crate::WidgetId, Option<u64>)>,
    #[cfg(any(
        feature = "auto-suggest",
        feature = "button",
        feature = "breadcrumb",
        feature = "color-picker",
        feature = "command-palette",
        feature = "date-picker",
        feature = "dialog",
        feature = "grid-view",
        feature = "info-bar",
        feature = "teaching-tip",
        feature = "password-box",
        feature = "tabs",
        feature = "time-picker",
        feature = "toast",
        feature = "toggle-button",
        feature = "table",
        feature = "tree"
    ))]
    pointer_hover: Option<NativePointerVisualKey>,
    #[cfg(any(
        feature = "auto-suggest",
        feature = "button",
        feature = "breadcrumb",
        feature = "color-picker",
        feature = "command-palette",
        feature = "date-picker",
        feature = "dialog",
        feature = "grid-view",
        feature = "info-bar",
        feature = "teaching-tip",
        feature = "password-box",
        feature = "tabs",
        feature = "time-picker",
        feature = "toast",
        feature = "toggle-button",
        feature = "table",
        feature = "tree"
    ))]
    pointer_pressed: Option<NativePointerVisualKey>,
    #[cfg(feature = "password-box")]
    password_peek: Option<crate::WidgetId>,
    ime_preedit: Option<NativeViewImePreedit>,
    window_close_request_command: Option<Command>,
    app_command_executor: Option<SharedAppCommandExecutor>,
    defer_app_command_execution: bool,
    pending_app_commands: crate::dispatch_queue::DeferredQueue<Command>,
    ui_command_executor: Option<SharedUiCommandExecutor>,
    defer_ui_command_execution: bool,
    pending_ui_commands: crate::dispatch_queue::DeferredQueue<UiCommand>,
    pending_app_effects: crate::dispatch_queue::DeferredQueue<crate::AppEffectRequest>,
    effect_window: crate::app_effect::EffectWindow,
}

#[derive(Clone, PartialEq, Eq)]
struct NativeViewImePreedit {
    widget: crate::WidgetId,
    text: NativeViewImeText,
    selection: Option<(usize, usize)>,
    replacement: NativeTextSelection,
}

#[derive(Clone, PartialEq, Eq)]
enum NativeViewImeText {
    Plain(String),
    #[cfg(feature = "password-box")]
    Secure(crate::ZsPassword),
}

#[cfg(feature = "canvas")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NativeCanvasPointerCapture {
    widget: crate::WidgetId,
    bounds: Rect,
    button: ZsPointerButton,
    last_point: Point,
}

#[cfg(feature = "scroll")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NativeScrollbarDrag {
    widget: crate::WidgetId,
    pointer_offset_in_thumb: i32,
}

impl NativeViewImeText {
    fn as_str(&self) -> &str {
        match self {
            Self::Plain(text) => text,
            #[cfg(feature = "password-box")]
            Self::Secure(text) => text.as_str(),
        }
    }

    fn report_text(&self) -> String {
        match self {
            Self::Plain(text) => text.clone(),
            #[cfg(feature = "password-box")]
            Self::Secure(text) => crate::mask_password(text.as_str()),
        }
    }

    #[cfg(feature = "password-box")]
    fn is_secure(&self) -> bool {
        matches!(self, Self::Secure(_))
    }
}

impl std::fmt::Debug for NativeViewImeText {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Plain(text) => formatter.debug_tuple("Plain").field(text).finish(),
            #[cfg(feature = "password-box")]
            Self::Secure(_) => formatter.write_str("Secure(<redacted>)"),
        }
    }
}

impl std::fmt::Debug for NativeViewImePreedit {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NativeViewImePreedit")
            .field("widget", &self.widget)
            .field("text", &self.text)
            .field("selection", &self.selection)
            .field("replacement", &self.replacement)
            .finish()
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct NativeViewInputDispatchReport {
    pub handled: bool,
    pub window_close_request_count: usize,
    pub window_close_veto_count: usize,
    pub surface_changed: bool,
    pub focus_visual_changed: bool,
    #[cfg(any(
        feature = "auto-suggest",
        feature = "button",
        feature = "breadcrumb",
        feature = "color-picker",
        feature = "command-palette",
        feature = "date-picker",
        feature = "dialog",
        feature = "grid-view",
        feature = "info-bar",
        feature = "teaching-tip",
        feature = "password-box",
        feature = "tabs",
        feature = "time-picker",
        feature = "toast",
        feature = "toggle-button",
        feature = "table",
        feature = "tree"
    ))]
    pub pointer_visual_changed: bool,
    pub hit_target_count: usize,
    pub view_event_count: usize,
    pub message_count: usize,
    pub app_command_count: usize,
    pub app_effect_count: usize,
    pub app_effect_outcome_count: usize,
    pub ui_command_count: usize,
    pub ui_command_ids: Vec<&'static str>,
    pub focused_widget: Option<u64>,
    pub text_selection: Option<(usize, usize)>,
    pub text_caret: Option<usize>,
    pub text_selection_changed: bool,
    #[cfg(feature = "text-input-core")]
    pub text_edit_command_count: usize,
    #[cfg(feature = "text-input-core")]
    pub text_clipboard_read_count: usize,
    #[cfg(feature = "text-input-core")]
    pub text_clipboard_write_count: usize,
    #[cfg(feature = "text-input-core")]
    pub text_undo_count: usize,
    #[cfg(feature = "text-input-core")]
    pub text_redo_count: usize,
    pub text_drag_active: bool,
    #[cfg(feature = "resize")]
    pub resize_drag_active: bool,
    #[cfg(feature = "resize")]
    pub resize_extent_changed: bool,
    pub text_drag_scroll_count: usize,
    #[cfg(feature = "canvas")]
    pub canvas_pointer_event_count: usize,
    #[cfg(feature = "canvas")]
    pub canvas_pointer_drag_active: bool,
    #[cfg(feature = "canvas")]
    pub canvas_pointer_button: Option<ZsPointerButton>,
    #[cfg(feature = "slider")]
    pub slider_value: Option<f32>,
    #[cfg(feature = "slider")]
    pub slider_value_changed: bool,
    #[cfg(feature = "slider")]
    pub slider_drag_active: bool,
    #[cfg(feature = "scroll")]
    pub scrollbar_drag_active: bool,
    #[cfg(feature = "virtual-list")]
    pub items_repeater_viewport_changed: bool,
    #[cfg(feature = "virtual-list")]
    pub items_repeater_scrollbar_drag_active: bool,
    #[cfg(feature = "color-picker")]
    pub color_picker_value: Option<crate::Color>,
    #[cfg(feature = "color-picker")]
    pub color_picker_value_changed: bool,
    #[cfg(feature = "color-picker")]
    pub color_picker_channel_changed: bool,
    #[cfg(feature = "color-picker")]
    pub color_picker_expanded_changed: bool,
    #[cfg(feature = "color-picker")]
    pub color_picker_drag_active: bool,
    #[cfg(feature = "radio")]
    pub radio_selection_changed: bool,
    #[cfg(feature = "radio")]
    pub radio_keyboard_selection_changed: bool,
    #[cfg(feature = "radio")]
    pub radio_keyboard_focus_only: bool,
    #[cfg(feature = "auto-suggest")]
    pub auto_suggest_expanded_changed: bool,
    #[cfg(feature = "auto-suggest")]
    pub auto_suggest_highlight_changed: bool,
    #[cfg(feature = "auto-suggest")]
    pub auto_suggest_submitted: bool,
    #[cfg(feature = "auto-suggest")]
    pub auto_suggest_cleared: bool,
    #[cfg(feature = "tree")]
    pub tree_expansion_changed: bool,
    #[cfg(feature = "tree")]
    pub tree_selection_changed: bool,
    #[cfg(feature = "tree")]
    pub tree_invoked: bool,
    #[cfg(feature = "grid-view")]
    pub grid_view_selection_changed: bool,
    #[cfg(feature = "grid-view")]
    pub grid_view_invoked: bool,
    #[cfg(feature = "table")]
    pub table_sort_changed: bool,
    #[cfg(feature = "table")]
    pub table_selection_changed: bool,
    #[cfg(feature = "table")]
    pub table_invoked: bool,
    #[cfg(feature = "dialog")]
    pub content_dialog_focus_changed: bool,
    #[cfg(feature = "dialog")]
    pub content_dialog_responded: bool,
    #[cfg(feature = "command-palette")]
    pub command_palette_query_changed: bool,
    #[cfg(feature = "command-palette")]
    pub command_palette_highlight_changed: bool,
    #[cfg(feature = "command-palette")]
    pub command_palette_invoked: bool,
    #[cfg(feature = "command-palette")]
    pub command_palette_open_changed: bool,
    #[cfg(feature = "command-palette")]
    pub command_palette_cleared: bool,
    #[cfg(feature = "menu-flyout")]
    pub menu_flyout_highlight_changed: bool,
    #[cfg(feature = "menu-flyout")]
    pub menu_flyout_submenu_changed: bool,
    #[cfg(feature = "menu-flyout")]
    pub menu_flyout_invoked: bool,
    #[cfg(feature = "menu-flyout")]
    pub menu_flyout_open_changed: bool,
    #[cfg(feature = "toast")]
    pub toast_focus_changed: bool,
    #[cfg(feature = "toast")]
    pub toast_responded: bool,
    #[cfg(feature = "info-bar")]
    pub info_bar_focus_changed: bool,
    #[cfg(feature = "info-bar")]
    pub info_bar_event: Option<crate::ZsInfoBarEvent>,
    #[cfg(feature = "teaching-tip")]
    pub teaching_tip_focus_changed: bool,
    #[cfg(feature = "teaching-tip")]
    pub teaching_tip_response: Option<crate::ZsTeachingTipResponse>,
    #[cfg(feature = "breadcrumb")]
    pub breadcrumb_focus_changed: bool,
    #[cfg(feature = "breadcrumb")]
    pub breadcrumb_expanded_changed: bool,
    #[cfg(feature = "breadcrumb")]
    pub breadcrumb_selection: Option<crate::ZsBreadcrumbId>,
    #[cfg(feature = "combo")]
    pub combo_expanded_changed: bool,
    #[cfg(feature = "combo")]
    pub combo_selection_changed: bool,
    #[cfg(feature = "combo")]
    pub combo_keyboard_selection_changed: bool,
    #[cfg(feature = "combo")]
    pub combo_type_ahead_matched: bool,
    #[cfg(feature = "combo")]
    pub combo_scrolled: bool,
    #[cfg(feature = "tabs")]
    pub tab_selection_changed: bool,
    #[cfg(feature = "tabs")]
    pub tab_keyboard_selection_changed: bool,
    #[cfg(feature = "tabs")]
    pub tab_keyboard_focus_only: bool,
    pub ime_preedit_text: Option<String>,
    pub ime_selection: Option<(usize, usize)>,
    pub ime_caret_rect: Option<Rect>,
    pub ime_preedit_updated: bool,
    pub ime_committed: bool,
    pub ime_cancelled: bool,
    pub redraw_plan: Option<NativeDrawPlan>,
    #[cfg(feature = "windows-shell")]
    pub drop_response: Option<crate::DropResponse>,
    pub quit_requested: bool,
    #[cfg(feature = "window-chrome")]
    pub window_commands: Vec<crate::ZsWindowCommand>,
    pub errors: Vec<String>,
}

#[allow(dead_code)]
impl NativeViewInputRuntime {
    pub(crate) fn new(
        surface: Rect,
        interaction_plan: Option<ViewInteractionPlan>,
        ui_command_view: Option<ViewNode<UiCommand>>,
        live_view: Option<SharedLiveViewRuntime>,
        resource_policy: NativeWindowResourcePolicy,
        window_close_request_command: Option<Command>,
        app_command_executor: Option<SharedAppCommandExecutor>,
        ui_command_executor: Option<SharedUiCommandExecutor>,
    ) -> Self {
        #[cfg(feature = "toast")]
        let now = std::time::Instant::now();
        #[allow(unused_mut)]
        let mut runtime = Self {
            surface: Some(surface),
            dpi: Dpi::standard(),
            typography_scale_per_mille: crate::render_protocol::default_typography_scale_per_mille(
            ),
            text_shaping: crate::native_input_visuals::NativeTextShapingBackend::default(),
            text_measurements: std::sync::Arc::new(ViewTextMeasurements::default()),
            interaction_plan,
            ui_command_view,
            live_view,
            invalidation_handle: None,
            pointer_paint_pending: false,
            resource_policy,
            view_suspended: false,
            #[cfg(feature = "window-chrome")]
            window_state: None,
            animation_epoch: Some(std::time::Instant::now()),
            focused_widget: None,
            focus_outline_visible: false,
            #[cfg(any(
                feature = "command-palette",
                feature = "dialog",
                feature = "flyout",
                feature = "menu-flyout"
            ))]
            modal_restore_focus: None,
            #[cfg(feature = "tooltip")]
            tooltip: crate::tooltip::ZsTooltipRuntime::default(),
            #[cfg(feature = "menu-flyout")]
            menu_flyout_hover: crate::menu_flyout::ZsMenuFlyoutHoverRuntime::default(),
            #[cfg(feature = "toast")]
            toast: crate::toast::ZsToastRuntime::default(),
            text_edit: None,
            #[cfg(feature = "textbox")]
            suspended_editor: None,
            #[cfg(feature = "textbox")]
            submit_return_pending: false,
            #[cfg(feature = "text-input-core")]
            text_history: NativeTextHistory::default(),
            #[cfg(feature = "text-input-core")]
            processing_text_edit_commands: false,
            text_drag: None,
            #[cfg(feature = "resize")]
            resize_drag: None,
            #[cfg(feature = "canvas")]
            canvas_pointer: None,
            #[cfg(feature = "combo")]
            combo_type_ahead: NativeComboTypeAheadState::default(),
            #[cfg(feature = "slider")]
            slider_drag: None,
            #[cfg(feature = "scroll")]
            scrollbar_drag: None,
            #[cfg(feature = "virtual-list")]
            items_repeater_scrollbar_drag: None,
            #[cfg(feature = "color-picker")]
            color_picker_drag: None,
            #[cfg(feature = "canvas")]
            canvas_hover: None,
            #[cfg(any(
                feature = "auto-suggest",
                feature = "button",
                feature = "breadcrumb",
                feature = "color-picker",
                feature = "command-palette",
                feature = "date-picker",
                feature = "dialog",
                feature = "grid-view",
                feature = "info-bar",
                feature = "teaching-tip",
                feature = "password-box",
                feature = "tabs",
                feature = "time-picker",
                feature = "toast",
                feature = "toggle-button",
                feature = "table",
                feature = "tree"
            ))]
            pointer_hover: None,
            #[cfg(any(
                feature = "auto-suggest",
                feature = "button",
                feature = "breadcrumb",
                feature = "color-picker",
                feature = "command-palette",
                feature = "date-picker",
                feature = "dialog",
                feature = "grid-view",
                feature = "info-bar",
                feature = "teaching-tip",
                feature = "password-box",
                feature = "tabs",
                feature = "time-picker",
                feature = "toast",
                feature = "toggle-button",
                feature = "table",
                feature = "tree"
            ))]
            pointer_pressed: None,
            #[cfg(feature = "password-box")]
            password_peek: None,
            ime_preedit: None,
            window_close_request_command,
            app_command_executor,
            defer_app_command_execution: false,
            pending_app_commands: Default::default(),
            ui_command_executor,
            defer_ui_command_execution: false,
            pending_ui_commands: Default::default(),
            pending_app_effects: Default::default(),
            effect_window: Default::default(),
        };
        runtime.reconcile_modal_focus(&mut NativeViewInputDispatchReport::default());
        #[cfg(feature = "toast")]
        runtime.sync_toast_runtime(now);
        runtime
    }

    pub(crate) fn suspend_view_when_hidden(&mut self) -> bool {
        if self.view_suspended || !self.resource_policy.releases_view_when_hidden() {
            return false;
        }
        let Some(runtime) = self.live_view.clone() else {
            return false;
        };
        #[cfg(feature = "textbox")]
        let editor = self.text_edit.and_then(|state| {
            if self.focused_widget != Some(state.widget) || !state.widget.has_stable_identity() {
                return None;
            }
            let descriptor = self.widget_editable_text_descriptor(state.widget)?;
            (!descriptor.secure
                && descriptor.change_kind == crate::view::ViewTextEditChangeKind::TextEdited)
                .then(|| Box::new((state, descriptor.multiline)))
        });
        if !runtime.suspend() {
            return false;
        }
        #[cfg(feature = "textbox")]
        {
            self.suspended_editor = editor;
        }
        self.view_suspended = true;
        self.pointer_paint_pending = false;
        self.interaction_plan = None;
        self.animation_epoch = None;
        #[cfg(feature = "canvas")]
        {
            self.canvas_pointer = None;
            self.canvas_hover = None;
        }
        #[cfg(feature = "textbox")]
        {
            self.submit_return_pending = false;
        }
        self.focused_widget = None;
        #[cfg(any(
            feature = "command-palette",
            feature = "dialog",
            feature = "flyout",
            feature = "menu-flyout"
        ))]
        {
            self.modal_restore_focus = None;
        }
        self.text_edit = None;
        self.text_drag = None;
        #[cfg(feature = "resize")]
        {
            self.resize_drag = None;
        }
        self.ime_preedit = None;
        #[cfg(feature = "text-input-core")]
        {
            self.text_history = NativeTextHistory::default();
            self.processing_text_edit_commands = false;
        }
        #[cfg(feature = "combo")]
        self.combo_type_ahead.reset();
        #[cfg(feature = "slider")]
        {
            self.slider_drag = None;
        }
        #[cfg(feature = "scroll")]
        {
            self.scrollbar_drag = None;
        }
        #[cfg(feature = "virtual-list")]
        {
            self.items_repeater_scrollbar_drag = None;
        }
        #[cfg(feature = "color-picker")]
        {
            self.color_picker_drag = None;
        }
        #[cfg(any(
            feature = "auto-suggest",
            feature = "button",
            feature = "breadcrumb",
            feature = "color-picker",
            feature = "command-palette",
            feature = "date-picker",
            feature = "dialog",
            feature = "grid-view",
            feature = "info-bar",
            feature = "teaching-tip",
            feature = "password-box",
            feature = "tabs",
            feature = "time-picker",
            feature = "toast",
            feature = "toggle-button",
            feature = "table",
            feature = "tree"
        ))]
        {
            self.pointer_hover = None;
            self.pointer_pressed = None;
        }
        #[cfg(feature = "password-box")]
        {
            self.password_peek = None;
        }
        #[cfg(feature = "tooltip")]
        {
            self.tooltip = crate::tooltip::ZsTooltipRuntime::default();
        }
        #[cfg(feature = "menu-flyout")]
        {
            self.menu_flyout_hover = crate::menu_flyout::ZsMenuFlyoutHoverRuntime::default();
        }
        #[cfg(feature = "toast")]
        {
            self.toast = crate::toast::ZsToastRuntime::default();
        }
        // Both the input runtime and the retained View own the last table.
        // Drop it after suspension so the replacement cannot trigger layout.
        self.clear_native_text_measurements();
        self.text_shaping.set_text_bounds(None);
        self.text_shaping.set_font(None);
        self.text_shaping.release_idle_memory();
        true
    }

    pub(crate) fn resume_view_when_visible(&mut self) -> Option<NativeDrawPlan> {
        if !self.view_suspended {
            return None;
        }
        let runtime = self.live_view.clone()?;
        // Claim the old frame before calling application code. A producer
        // publishing during resume must be able to schedule a subsequent frame.
        if let Some(handle) = &self.invalidation_handle {
            handle.take_request();
        }
        let update = runtime.resume();
        self.view_suspended = false;
        self.animation_epoch = Some(std::time::Instant::now());
        self.interaction_plan = Some(runtime.interaction_plan());
        self.reconcile_modal_focus(&mut NativeViewInputDispatchReport::default());
        #[cfg(feature = "toast")]
        self.sync_toast_runtime(std::time::Instant::now());
        if !update.redraw {
            return None;
        }
        let plan = self.stabilize_native_text_layout(runtime.draw_plan());
        #[cfg(feature = "textbox")]
        if let Some(saved) = self.suspended_editor.take() {
            let (state, multiline) = *saved;
            let compatible = self.widget_editable_text_descriptor(state.widget)
                == Some(crate::view::ViewEditableTextDescriptor::textbox(multiline));
            if compatible && self.focused_widget.is_none() {
                if let Some(target) = self
                    .current_interaction_plan()
                    .and_then(|plan| plan.focus_target_for_widget(state.widget))
                {
                    self.focused_widget = Some(state.widget);
                    self.text_edit = Some(state);
                    self.ensure_text_edit_for_target(target);
                }
            }
        }
        Some(self.compose_input_visuals(plan))
    }

    pub(crate) fn set_invalidation_handle(&mut self, handle: Option<UiInvalidationHandle>) {
        self.invalidation_handle = handle;
    }

    pub(crate) fn bind_invalidation_target(
        &self,
        target: impl Fn() + Send + Sync + 'static,
    ) -> Option<UiInvalidationBinding> {
        self.live_view.as_ref()?;
        self.invalidation_handle
            .as_ref()
            .map(|handle| handle.bind(target))
    }

    pub(crate) fn has_invalidation_command(&self) -> bool {
        !self.effect_window.is_closed()
            && self
                .invalidation_handle
                .as_ref()
                .is_some_and(UiInvalidationHandle::has_commands)
    }

    /// Commands must run even when the window cannot draw. Keep the frame
    /// request pending until the host actually prepares a frame.
    pub(crate) fn dispatch_invalidation_command(
        &mut self,
    ) -> Option<NativeViewInputDispatchReport> {
        if self.effect_window.is_closed() {
            return None;
        }
        let handle = self.invalidation_handle.clone()?;
        let command = handle.take_command()?;
        if handle.has_commands() {
            handle.wake();
        }
        Some(self.dispatch_app_command(command))
    }

    pub(crate) fn frame_rebuild_pending(&self) -> bool {
        !self.view_suspended
            && !self.effect_window.is_closed()
            && self.invalidation_handle.as_ref().is_some_and(|handle| {
                handle
                    .inner
                    .pending
                    .load(std::sync::atomic::Ordering::Acquire)
            })
    }

    /// Paint callbacks carry the current input state. A missing drag flag
    /// would otherwise look like a release to the host's event adapter.
    fn populate_frame_input(&self, report: &mut NativeViewInputDispatchReport) {
        report.hit_target_count = self.hit_target_count();
        report.focused_widget = self.focused_widget.map(|widget| widget.0);
        report.ime_caret_rect = self.text_input_caret_rect();
        report.ime_preedit_text = self
            .ime_preedit
            .as_ref()
            .map(|state| state.text.report_text());
        report.ime_selection = self.ime_preedit.as_ref().and_then(|state| state.selection);
        self.populate_text_report(report);
        self.populate_drag_state(report);
    }

    pub(crate) fn populate_drag_state(&self, report: &mut NativeViewInputDispatchReport) {
        report.text_drag_active = self.text_drag.is_some();
        #[cfg(feature = "resize")]
        {
            report.resize_drag_active = self.resize_drag.is_some();
        }
        #[cfg(feature = "canvas")]
        {
            report.canvas_pointer_drag_active = self.canvas_pointer.is_some();
            if let Some(capture) = self.canvas_pointer {
                report.canvas_pointer_button = Some(capture.button);
            }
        }
        #[cfg(feature = "slider")]
        {
            report.slider_drag_active = self.slider_drag.is_some();
        }
        #[cfg(feature = "scroll")]
        {
            report.scrollbar_drag_active = self.scrollbar_drag.is_some();
        }
        #[cfg(feature = "virtual-list")]
        {
            report.items_repeater_scrollbar_drag_active =
                self.items_repeater_scrollbar_drag.is_some();
        }
        #[cfg(feature = "color-picker")]
        {
            report.color_picker_drag_active = self.color_picker_drag.is_some();
        }
    }

    /// Claim one frame before reading application state. Never drain in a
    /// loop here: a continuous producer must not starve presentation.
    pub(crate) fn refresh_invalidated_frame(&mut self) -> Option<NativeViewInputDispatchReport> {
        if self.view_suspended || self.effect_window.is_closed() {
            return None;
        }
        let pointer_changed = std::mem::take(&mut self.pointer_paint_pending);
        if !self.frame_rebuild_pending() {
            return pointer_changed.then(|| {
                let mut report = NativeViewInputDispatchReport {
                    handled: true,
                    redraw_plan: self.current_composed_draw_plan(),
                    ..NativeViewInputDispatchReport::default()
                };
                self.populate_frame_input(&mut report);
                report
            });
        }
        let runtime = self.live_view.clone()?;
        if !self.invalidation_handle.as_ref()?.take_request() {
            return None;
        }

        let previous_interaction_plan = self.current_interaction_plan();
        let update = runtime.refresh();
        let stabilized_plan = update
            .redraw
            .then(|| self.stabilize_native_text_layout(runtime.draw_plan()));
        // Installing native measurements can relayout the rebuilt View, so
        // all state reconciliation must use the final measured geometry.
        self.interaction_plan = Some(runtime.interaction_plan());
        let mut report = NativeViewInputDispatchReport {
            handled: update.redraw,
            message_count: update.message_count,
            app_command_count: update.commands.len(),
            ui_command_count: update.ui_commands.len(),
            ..NativeViewInputDispatchReport::default()
        };
        self.pending_app_commands.extend(update.commands);
        self.pending_ui_commands.extend(update.ui_commands);
        self.enqueue_effects(update.effects);
        report.quit_requested = update.quit_requested;
        self.report_queue_rejections(&mut report);
        #[cfg(feature = "window-chrome")]
        report.window_commands.extend(update.window_commands);
        self.reconcile_live_view_state(previous_interaction_plan.as_ref(), &mut report);
        #[cfg(feature = "toast")]
        {
            report.handled |= self.sync_toast_runtime(std::time::Instant::now());
        }
        self.populate_frame_input(&mut report);
        if update.redraw || report.handled {
            report.redraw_plan = stabilized_plan
                .map(|plan| self.compose_input_visuals(plan))
                .or_else(|| self.current_composed_draw_plan());
        }
        Some(report)
    }

    /// Refreshes logical geometry after the host's physical backing scale changes.
    /// Host coordinates remain logical on AppKit/GTK/Wayland; do not scale DP twice.
    pub(crate) fn display_scale_changed(&mut self) -> NativeViewInputDispatchReport {
        let mut report = self.cancel_pointer_drag();
        self.clear_native_text_measurements();
        self.refresh_native_text_measurements();
        self.refresh_live_view_after_app_effect(&mut report);
        report.handled = true;
        report.ime_caret_rect = self.text_input_caret_rect();
        report
    }

    pub(crate) fn set_text_shaping_backend(
        &mut self,
        backend: crate::native_input_visuals::NativeTextShapingBackend,
    ) -> bool {
        self.clear_native_text_measurements();
        self.text_shaping = backend;
        self.text_shaping
            .set_context(self.dpi, self.typography_scale());
        self.refresh_native_text_measurements()
    }

    fn clear_native_text_measurements(&mut self) {
        let measurements = std::sync::Arc::new(ViewTextMeasurements::default());
        self.text_measurements = measurements.clone();
        if let Some(runtime) = &self.live_view {
            runtime.set_text_measurements(measurements);
        }
    }

    fn raw_view_draw_plan(&self) -> Option<NativeDrawPlan> {
        if self.view_suspended {
            return None;
        }
        if let Some(runtime) = &self.live_view {
            return Some(runtime.draw_plan());
        }
        let view = self.ui_command_view.as_ref()?;
        let elapsed = self
            .animation_epoch
            .map(|epoch| epoch.elapsed())
            .unwrap_or_default();
        let mut paint_cx = ViewPaintCx::with_animation_elapsed(self.dpi, elapsed);
        paint_cx.set_typography_scale(self.typography_scale());
        view.paint(&mut paint_cx);
        Some(paint_cx.into_plan())
    }

    fn refresh_native_text_measurements(&mut self) -> bool {
        let previous = self.text_measurements.clone();
        let Some(plan) = self.raw_view_draw_plan() else {
            return false;
        };
        let _ = self.stabilize_native_text_layout(plan);
        previous.as_ref() != self.text_measurements.as_ref()
    }

    fn install_native_text_measurements(
        &mut self,
        measurements: std::sync::Arc<ViewTextMeasurements>,
    ) -> bool {
        if measurements.as_ref() == self.text_measurements.as_ref() {
            return false;
        }
        self.text_measurements = measurements.clone();
        if let Some(runtime) = &self.live_view {
            runtime.set_text_measurements(measurements);
            self.interaction_plan = Some(runtime.interaction_plan());
            return true;
        }
        let surface = self.surface;
        let dpi = self.dpi;
        let typography_scale = self.typography_scale();
        if let (Some(surface), Some(view)) = (surface, self.ui_command_view.as_mut()) {
            let mut layout_cx = ViewLayoutCx::new(surface, dpi)
                .with_typography_scale(typography_scale)
                .with_text_measurements(measurements);
            view.layout(&mut layout_cx);
            self.interaction_plan = Some(view.interaction_plan());
        }
        true
    }

    fn stabilize_native_text_layout(&mut self, mut plan: NativeDrawPlan) -> NativeDrawPlan {
        for _ in 0..2 {
            let measurements = std::sync::Arc::new(self.text_shaping.measure_draw_plan_text(
                &plan,
                self.dpi,
                self.text_measurements.as_ref(),
            ));
            if !self.install_native_text_measurements(measurements) {
                break;
            }
            let Some(next) = self.raw_view_draw_plan() else {
                break;
            };
            plan = next;
        }
        plan
    }

    #[cfg(feature = "tooltip")]
    pub(crate) fn set_tooltip_timing(&mut self, timing: crate::tooltip::ZsTooltipTiming) {
        self.tooltip = crate::tooltip::ZsTooltipRuntime::new(timing);
    }

    #[cfg(feature = "menu-flyout")]
    pub(crate) fn set_menu_flyout_open_delay(&mut self, delay: std::time::Duration) {
        self.menu_flyout_hover = crate::menu_flyout::ZsMenuFlyoutHoverRuntime::new(delay);
    }

    pub(crate) fn hit_target_count(&self) -> usize {
        self.current_interaction_plan()
            .as_ref()
            .map(ViewInteractionPlan::hit_target_count)
            .unwrap_or(0)
    }

    pub(crate) fn native_proof_widget_points(
        &self,
        widget: crate::WidgetId,
    ) -> Option<(Point, Point, Point)> {
        let target = self
            .current_interaction_plan()?
            .hit_target_for_widget(widget)?;
        let bounds = target.bounds;
        if bounds.width <= 0 || bounds.height <= 0 {
            return None;
        }
        #[cfg(feature = "resize")]
        if let crate::ViewHitTargetKind::ResizeHandle(handle) = target.kind {
            let start = Point {
                x: bounds.x + bounds.width / 2,
                y: bounds.y + bounds.height / 2,
            };
            let delta = Dp::new(if handle.reversed { -64.0 } else { 64.0 })
                .to_px(self.dpi)
                .round_i32();
            let end = match handle.axis() {
                crate::ZsResizeAxis::Horizontal => Point {
                    x: start.x.saturating_add(delta),
                    y: start.y,
                },
                crate::ZsResizeAxis::Vertical => Point {
                    x: start.x,
                    y: start.y.saturating_add(delta),
                },
            };
            return Some((start, start, end));
        }
        let y = bounds.y.saturating_add(bounds.height / 2);
        // In a wide editor both quarter points can be past the last glyph.
        // Drag across the text even for a short value, staying in the cell.
        let inset = if self.target_accepts_text_input(target) {
            1
        } else {
            (bounds.width / 4).max(4)
        }
        .min((bounds.width - 1) / 2);
        let left = bounds.x.saturating_add(inset);
        let right = bounds.x.saturating_add(bounds.width - 1 - inset);
        Some((
            Point {
                x: bounds.x.saturating_add(bounds.width / 2),
                y,
            },
            Point { x: right, y },
            Point { x: left, y },
        ))
    }

    pub(crate) fn current_interaction_plan(&self) -> Option<ViewInteractionPlan> {
        self.live_view
            .as_ref()
            .map(SharedLiveViewRuntime::interaction_plan)
            .or_else(|| self.interaction_plan.clone())
    }

    /// Whether `point` is uncovered caption area of a custom title bar.
    /// Hosts call this from their non-client hit test, so live Views answer
    /// without building a full interaction plan for every pointer move.
    #[cfg(feature = "window-chrome")]
    pub(crate) fn window_drag_region_at(&self, point: crate::Point) -> bool {
        match &self.live_view {
            Some(live_view) => live_view.window_drag_region_at(point),
            None => self
                .interaction_plan
                .as_ref()
                .is_some_and(|plan| plan.window_drag_region_at(point)),
        }
    }

    pub(crate) const fn focused_widget(&self) -> Option<crate::WidgetId> {
        self.focused_widget
    }

    #[cfg(feature = "accessibility")]
    pub(crate) fn semantic_accessibility_focus(&self) -> Option<crate::WidgetId> {
        #[cfg(feature = "dialog")]
        if let Some(dialog) = self.focused_widget {
            if let Some((state, spec)) = self.widget_content_dialog_state(dialog) {
                if state.open && spec.has_button(state.focused_button) {
                    return Some(
                        crate::content_dialog::zs_content_dialog_button_accessibility_id(
                            dialog,
                            state.focused_button,
                        ),
                    );
                }
            }
        }
        self.focused_widget
    }

    #[cfg(all(feature = "accessibility", feature = "tabs"))]
    pub(crate) fn tab_accessibility_snapshots(
        &self,
        plan: &NativeDrawPlan,
    ) -> Vec<crate::native_tab_accessibility::NativeTabAccessibilitySnapshot> {
        let Some(interaction) = self.current_interaction_plan() else {
            return Vec::new();
        };
        crate::native_tab_accessibility::native_tab_accessibility_snapshots(
            plan,
            &interaction,
            self.focused_widget,
            self.dpi,
            |tab_view| {
                self.live_view
                    .as_ref()
                    .and_then(|runtime| runtime.widget_layout_bounds(tab_view))
                    .or_else(|| {
                        self.ui_command_view
                            .as_ref()
                            .and_then(|view| view.widget_layout_bounds(tab_view))
                    })
            },
            |widget| {
                self.widget_tab_header_state(widget)
                    .map(|state| state.selected)
            },
        )
    }

    #[cfg(test)]
    pub(crate) fn text_edit_selection(&self) -> Option<NativeTextSelection> {
        self.text_edit.map(|state| state.selection)
    }

    #[cfg(test)]
    pub(crate) fn text_edit_viewport(&self) -> Option<(usize, usize)> {
        self.text_edit
            .map(|state| (state.first_visible_visual_row, state.horizontal_scroll_px))
    }

    pub(crate) fn dispatch_accessibility_focus(
        &mut self,
        widget: crate::WidgetId,
    ) -> NativeViewInputDispatchReport {
        #[cfg(all(feature = "accessibility", feature = "dialog"))]
        if let Some(action) = self
            .current_interaction_plan()
            .and_then(|plan| plan.accessibility_action_for_widget(widget))
        {
            let (dialog, button) =
                crate::content_dialog::zs_content_dialog_accessibility_action_button(action);
            let Some((state, spec)) = self.widget_content_dialog_state(dialog) else {
                return NativeViewInputDispatchReport::default();
            };
            if !state.open || !spec.has_button(button) {
                return NativeViewInputDispatchReport::default();
            }
            let mut report = NativeViewInputDispatchReport {
                handled: true,
                hit_target_count: self.hit_target_count(),
                focused_widget: self.focused_widget.map(|focused| focused.0),
                content_dialog_focus_changed: state.focused_button != button,
                focus_visual_changed: state.focused_button != button,
                ..NativeViewInputDispatchReport::default()
            };
            if self.focused_widget != Some(dialog) {
                if let Some(target) = self
                    .current_interaction_plan()
                    .and_then(|plan| plan.focus_target_for_widget(dialog))
                {
                    self.focus_target(target, &mut report);
                }
            }
            return self.dispatch_view_event(
                ViewEvent::ContentDialogFocused {
                    widget: dialog,
                    button,
                },
                report,
            );
        }
        let mut report = NativeViewInputDispatchReport::default();
        let Some(target) = self
            .current_interaction_plan()
            .and_then(|plan| plan.focus_target_for_widget(widget))
        else {
            return report;
        };
        report.handled = true;
        self.focus_target(target, &mut report);
        report
    }

    #[cfg(feature = "native-window-events")]
    pub(crate) fn dispatch_native_window_event(
        &mut self,
        event: crate::NativeWindowEvent,
    ) -> NativeViewInputDispatchReport {
        self.dispatch_view_event(
            ViewEvent::NativeWindow { event },
            NativeViewInputDispatchReport {
                handled: true,
                ..Default::default()
            },
        )
    }

    #[cfg(feature = "windows-shell")]
    pub(crate) fn dispatch_files_dropped(
        &mut self,
        widget: crate::WidgetId,
        files: crate::FilesDropped,
    ) -> NativeViewInputDispatchReport {
        self.dispatch_view_event(
            ViewEvent::FilesDropped { widget, files },
            NativeViewInputDispatchReport {
                handled: true,
                ..Default::default()
            },
        )
    }

    #[cfg(feature = "accessibility")]
    pub(crate) fn dispatch_accessibility_invoke(
        &mut self,
        widget: crate::WidgetId,
    ) -> NativeViewInputDispatchReport {
        #[cfg(feature = "dialog")]
        if let Some(action) = self
            .current_interaction_plan()
            .and_then(|plan| plan.accessibility_action_for_widget(widget))
        {
            let (dialog, button) =
                crate::content_dialog::zs_content_dialog_accessibility_action_button(action);
            let Some((state, spec)) = self.widget_content_dialog_state(dialog) else {
                return NativeViewInputDispatchReport::default();
            };
            if !state.open || !spec.has_button(button) {
                return NativeViewInputDispatchReport::default();
            }
            return self.dispatch_view_event(
                ViewEvent::ContentDialogResponded {
                    widget: dialog,
                    button,
                },
                NativeViewInputDispatchReport {
                    handled: true,
                    hit_target_count: self.hit_target_count(),
                    focused_widget: self.focused_widget.map(|focused| focused.0),
                    content_dialog_responded: true,
                    ..NativeViewInputDispatchReport::default()
                },
            );
        }
        let Some(target) = self
            .current_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(widget))
        else {
            return NativeViewInputDispatchReport::default();
        };
        self.dispatch_pointer_click(Point {
            x: target
                .bounds
                .x
                .saturating_add(target.bounds.width.max(1) / 2),
            y: target
                .bounds
                .y
                .saturating_add(target.bounds.height.max(1) / 2),
        })
    }

    #[cfg(all(feature = "accessibility", feature = "menu-flyout"))]
    pub(crate) fn dispatch_accessibility_menu_flyout_focus(
        &mut self,
        path: crate::ZsMenuFlyoutPath,
    ) -> NativeViewInputDispatchReport {
        let mut report = NativeViewInputDispatchReport {
            hit_target_count: self.hit_target_count(),
            focused_widget: self.focused_widget.map(|widget| widget.0),
            ..NativeViewInputDispatchReport::default()
        };
        let Some(target) = self.current_interaction_plan().and_then(|plan| {
            plan.hit_targets.into_iter().find(|target| {
                matches!(
                    target.kind,
                    crate::ViewHitTargetKind::MenuFlyoutItem {
                        path: target_path,
                        ..
                    } if target_path == path
                )
            })
        }) else {
            return report;
        };
        self.menu_flyout_hover.cancel();
        report.handled = true;
        report.focused_widget = Some(target.widget.0);
        self.focused_widget = Some(target.widget);
        if self
            .widget_menu_flyout_state(target.widget)
            .is_some_and(|(state, _)| state.highlighted == Some(path))
        {
            return report;
        }
        report.menu_flyout_highlight_changed = true;
        self.dispatch_view_event(
            ViewEvent::MenuFlyoutHighlighted {
                widget: target.widget,
                path,
            },
            report,
        )
    }

    #[cfg(all(feature = "accessibility", feature = "menu-flyout"))]
    pub(crate) fn dispatch_accessibility_menu_flyout_invoke(
        &mut self,
        path: crate::ZsMenuFlyoutPath,
    ) -> NativeViewInputDispatchReport {
        let Some(target) = self.current_interaction_plan().and_then(|plan| {
            plan.hit_targets.into_iter().find(|target| {
                matches!(
                    target.kind,
                    crate::ViewHitTargetKind::MenuFlyoutItem {
                        path: target_path,
                        ..
                    } if target_path == path
                )
            })
        }) else {
            return NativeViewInputDispatchReport::default();
        };
        self.dispatch_pointer_click(Point {
            x: target
                .bounds
                .x
                .saturating_add(target.bounds.width.max(1) / 2),
            y: target
                .bounds
                .y
                .saturating_add(target.bounds.height.max(1) / 2),
        })
    }

    #[cfg(all(feature = "accessibility", feature = "menu-flyout"))]
    pub(crate) fn dispatch_accessibility_menu_flyout_expanded(
        &mut self,
        path: crate::ZsMenuFlyoutPath,
        expanded: bool,
    ) -> NativeViewInputDispatchReport {
        let Some(target) = self.current_interaction_plan().and_then(|plan| {
            plan.hit_targets.into_iter().find(|target| {
                matches!(
                    target.kind,
                    crate::ViewHitTargetKind::MenuFlyoutItem {
                        path: target_path,
                        row_kind: crate::ZsMenuFlyoutRowKind::Submenu,
                        ..
                    } if target_path == path
                )
            })
        }) else {
            return NativeViewInputDispatchReport::default();
        };
        let Some((state, _)) = self.widget_menu_flyout_state(target.widget) else {
            return NativeViewInputDispatchReport::default();
        };
        let currently_expanded = state.open_submenus.contains(&path);
        let mut report = self.dispatch_accessibility_menu_flyout_focus(path);
        if currently_expanded == expanded {
            return report;
        }
        report.handled = true;
        report.menu_flyout_submenu_changed = true;
        self.dispatch_view_event(
            ViewEvent::MenuFlyoutSubmenuChanged {
                widget: target.widget,
                submenu: if expanded { Some(path) } else { path.parent() },
            },
            report,
        )
    }

    #[cfg(feature = "text-input-core")]
    pub(crate) fn dispatch_accessibility_set_value(
        &mut self,
        widget: crate::WidgetId,
        value: &str,
    ) -> NativeViewInputDispatchReport {
        let _ = self.dispatch_accessibility_focus(widget);
        let Some(target) = self.focused_text_input_target() else {
            return NativeViewInputDispatchReport::default();
        };
        let current = self.widget_text_value(widget).unwrap_or_default();
        let mut state = NativeTextEditState::at_end(widget, &current);
        state.selection = NativeTextSelection {
            anchor: 0,
            caret: current.chars().count(),
        };
        self.text_edit = Some(state);
        // An empty input event is intentionally a no-op, but an accessibility
        // replacement with an empty value must delete the selected content.
        let mut report = self.dispatch_text_input(if value.is_empty() { "\u{8}" } else { value });
        report.handled = true;
        report.focused_widget = Some(target.widget.0);
        report
    }

    #[cfg(all(
        feature = "accessibility",
        any(feature = "slider", feature = "number-box", feature = "resize")
    ))]
    pub(crate) fn dispatch_accessibility_set_numeric_value(
        &mut self,
        widget: crate::WidgetId,
        value: f64,
    ) -> NativeViewInputDispatchReport {
        let mut report = self.dispatch_accessibility_focus(widget);
        if !value.is_finite() {
            return report;
        }
        #[cfg(feature = "resize")]
        if let Some(handle) = self.resize_handle_for_widget(widget) {
            let scale = f64::from(self.dpi.scale_factor());
            let extent = Dp::new(value.clamp(
                f64::from(handle.minimum_px) / scale,
                f64::from(handle.maximum_px) / scale,
            ) as f32);
            report.handled = true;
            report.resize_extent_changed = extent.to_px(self.dpi).round_i32() != handle.extent_px;
            return self.dispatch_view_event(
                ViewEvent::Resized {
                    widget: handle.owner(),
                    target: handle.target(),
                    extent,
                },
                report,
            );
        }
        #[cfg(feature = "slider")]
        if let Some((current, range)) = self.widget_slider_state(widget) {
            let value = range.snap(value as f32);
            report.handled = true;
            report.focused_widget = Some(widget.0);
            report.slider_value = Some(value);
            if (value - current).abs() <= f32::EPSILON {
                return report;
            }
            report.slider_value_changed = true;
            return self.dispatch_view_event(ViewEvent::SliderChanged { widget, value }, report);
        }

        #[cfg(feature = "number-box")]
        if let Some((current, range)) = self.widget_number_box_accessibility_state(widget) {
            let value = range.clamp(value);
            report.handled = true;
            report.focused_widget = Some(widget.0);
            if current == Some(value) {
                return report;
            }
            return self.dispatch_view_event(
                ViewEvent::NumberBoxValueChanged {
                    widget,
                    value: Some(value),
                },
                report,
            );
        }

        report
    }

    #[cfg(all(
        feature = "accessibility",
        any(feature = "slider", feature = "number-box", feature = "resize")
    ))]
    pub(crate) fn dispatch_accessibility_adjust_numeric_value(
        &mut self,
        widget: crate::WidgetId,
        steps: i32,
    ) -> NativeViewInputDispatchReport {
        #[cfg(feature = "resize")]
        if let Some(handle) = self.resize_handle_for_widget(widget) {
            let extent = handle.step(Dp::new(steps as f32 * 8.0), self.dpi);
            return self.dispatch_accessibility_set_numeric_value(widget, f64::from(extent.0));
        }
        #[cfg(feature = "slider")]
        if let Some((current, range)) = self.widget_slider_state(widget) {
            return self.dispatch_accessibility_set_numeric_value(
                widget,
                range.offset_steps(current, steps) as f64,
            );
        }

        #[cfg(feature = "number-box")]
        if self.widget_number_box_accessibility_state(widget).is_some() {
            let mut report = self.dispatch_accessibility_focus(widget);
            report.handled = true;
            report.focused_widget = Some(widget.0);
            return self.dispatch_view_event(
                ViewEvent::NumberBoxStep {
                    widget,
                    steps,
                    large: false,
                },
                report,
            );
        }

        NativeViewInputDispatchReport::default()
    }

    #[cfg(all(feature = "accessibility", feature = "text-input-core"))]
    pub(crate) fn dispatch_accessibility_set_selection(
        &mut self,
        selection: NativeTextSelection,
    ) -> NativeViewInputDispatchReport {
        let mut report = NativeViewInputDispatchReport::default();
        let Some(target) = self.focused_text_input_target() else {
            return report;
        };
        if self
            .widget_editable_text_descriptor(target.widget)
            .is_some_and(|descriptor| descriptor.secure)
        {
            return report;
        }
        let value = self.widget_text_value(target.widget).unwrap_or_default();
        let mut state = self
            .text_edit
            .filter(|state| state.widget == target.widget)
            .unwrap_or_else(|| NativeTextEditState::at_end(target.widget, &value));
        let previous = state.selection;
        state.selection = selection.clamp(&value);
        state.preferred_visual_x = None;
        let interaction = self.current_interaction_plan().unwrap_or_default();
        let visual_target = native_text_visual_target(target, &interaction);
        state.first_visible_visual_row = native_text_first_visible_row_for_caret_with_backend(
            visual_target,
            &value,
            state.selection.caret,
            state.first_visible_visual_row,
            self.widget_text_wrap(target.widget),
            self.dpi,
            &self.text_shaping,
        );
        state.horizontal_scroll_px = native_text_horizontal_scroll_for_caret_with_backend(
            visual_target,
            &value,
            state.selection.caret,
            state.horizontal_scroll_px,
            self.widget_text_wrap(target.widget),
            self.dpi,
            &self.text_shaping,
        );
        self.text_edit = Some(state);
        report.handled = true;
        report.text_selection_changed = previous != state.selection;
        report.text_caret = Some(state.selection.caret);
        #[cfg(feature = "textbox")]
        if report.text_selection_changed
            && self
                .widget_editable_text_descriptor(target.widget)
                .is_some_and(|descriptor| descriptor.emits_selection_event())
        {
            report = self.dispatch_view_event(
                ViewEvent::TextSelectionChanged {
                    widget: target.widget,
                    selection: state.selection.into(),
                },
                report,
            );
        }
        report
    }

    #[cfg(all(feature = "accessibility", feature = "text-input-core"))]
    pub(crate) fn dispatch_accessibility_scroll_text_range(
        &mut self,
        widget: crate::WidgetId,
        selection: NativeTextSelection,
        align_to_top: bool,
    ) -> NativeViewInputDispatchReport {
        let mut report = NativeViewInputDispatchReport::default();
        let Some(target) = self.focused_text_input_target() else {
            return report;
        };
        if target.widget != widget {
            return report;
        }
        if self
            .widget_editable_text_descriptor(target.widget)
            .is_some_and(|descriptor| descriptor.secure)
        {
            return report;
        }
        let value = self.widget_text_value(widget).unwrap_or_default();
        let mut state = self
            .text_edit
            .filter(|state| state.widget == widget)
            .unwrap_or_else(|| NativeTextEditState::at_end(widget, &value));
        let previous_row = state.first_visible_visual_row;
        let previous_horizontal_scroll = state.horizontal_scroll_px;
        let selection = selection.clamp(&value);
        let (start, end) = selection.ordered();
        let index = if align_to_top { start } else { end };
        let interaction = self.current_interaction_plan().unwrap_or_default();
        let visual_target = native_text_visual_target(target, &interaction);
        state.first_visible_visual_row =
            native_text_first_visible_row_for_index_alignment_with_backend(
                visual_target,
                &value,
                index,
                align_to_top,
                self.widget_text_wrap(widget),
                self.dpi,
                &self.text_shaping,
            );
        state.horizontal_scroll_px = native_text_horizontal_scroll_for_caret_with_backend(
            visual_target,
            &value,
            index,
            state.horizontal_scroll_px,
            self.widget_text_wrap(widget),
            self.dpi,
            &self.text_shaping,
        );
        self.text_edit = Some(state);
        report.handled = true;
        if state.first_visible_visual_row != previous_row
            || state.horizontal_scroll_px != previous_horizontal_scroll
        {
            report.redraw_plan = self.current_composed_draw_plan();
        }
        report
    }

    fn reconcile_modal_focus(&mut self, report: &mut NativeViewInputDispatchReport) {
        #[cfg(any(
            feature = "command-palette",
            feature = "dialog",
            feature = "flyout",
            feature = "menu-flyout"
        ))]
        {
            if let Some(modal) = self
                .current_interaction_plan()
                .and_then(|plan| plan.modal_focus_target())
            {
                if self.focused_widget.is_some_and(|widget| {
                    self.current_interaction_plan()
                        .and_then(|plan| plan.focus_target_for_widget(widget))
                        .is_some()
                }) {
                    return;
                }
                if self.modal_restore_focus.is_none() {
                    self.modal_restore_focus = self.focused_widget.filter(|widget| {
                        *widget != modal.widget
                            && self
                                .current_interaction_plan()
                                .is_some_and(|plan| plan.hit_target_for_widget(*widget).is_some())
                    });
                }
                self.focused_widget = Some(modal.widget);
                self.ime_preedit = None;
                self.text_drag = None;
                #[cfg(feature = "combo")]
                self.combo_type_ahead.reset();
                #[cfg(feature = "slider")]
                {
                    self.slider_drag = None;
                }
                #[cfg(feature = "scroll")]
                {
                    self.scrollbar_drag = None;
                }
                #[cfg(feature = "virtual-list")]
                {
                    self.items_repeater_scrollbar_drag = None;
                }
                #[cfg(feature = "color-picker")]
                {
                    self.color_picker_drag = None;
                }
                #[cfg(feature = "password-box")]
                {
                    self.password_peek = None;
                }
                report.focus_visual_changed = true;
                report.focused_widget = Some(modal.widget.0);
                return;
            }

            let Some(previous) = self.modal_restore_focus.take() else {
                return;
            };
            let restored = self
                .current_interaction_plan()
                .and_then(|plan| plan.focus_target_for_widget(previous));
            self.focused_widget = restored.map(|target| target.widget);
            self.ime_preedit = None;
            self.text_drag = None;
            report.focus_visual_changed = true;
            report.focused_widget = self.focused_widget.map(|widget| widget.0);
        }
        #[cfg(not(any(
            feature = "command-palette",
            feature = "dialog",
            feature = "flyout",
            feature = "menu-flyout"
        )))]
        let _ = report;
    }

    pub(crate) fn has_focused_text_input(&self) -> bool {
        self.focused_text_input_target().is_some()
    }

    pub(crate) fn accepts_committed_text_input(&self) -> bool {
        if self.has_focused_text_input() {
            return true;
        }
        #[cfg(feature = "combo")]
        {
            return self
                .focused_widget
                .and_then(|widget| {
                    self.current_interaction_plan()
                        .and_then(|plan| plan.hit_target_for_widget(widget))
                })
                .is_some_and(|target| target.kind == crate::ViewHitTargetKind::ComboBox);
        }
        #[cfg(not(feature = "combo"))]
        false
    }

    fn typography_scale(&self) -> f32 {
        f32::from(if self.typography_scale_per_mille == 0 {
            crate::render_protocol::default_typography_scale_per_mille()
        } else {
            self.typography_scale_per_mille
        }) / 1_000.0
    }

    pub(crate) fn set_typography_scale(&mut self, scale: f32) -> Option<NativeDrawPlan> {
        let scale_per_mille = crate::render_protocol::normalize_typography_scale_per_mille(scale);
        if self.typography_scale_per_mille == scale_per_mille {
            return None;
        }
        self.typography_scale_per_mille = scale_per_mille;
        self.text_shaping
            .set_context(self.dpi, self.typography_scale());
        self.text_shaping.release_idle_memory();
        self.clear_native_text_measurements();
        let scale = self.typography_scale();
        let plan = if let Some(runtime) = &self.live_view {
            runtime.set_typography_scale(scale);
            if self.view_suspended {
                return None;
            }
            self.interaction_plan = Some(runtime.interaction_plan());
            runtime.draw_plan()
        } else {
            let surface = self.surface?;
            let view = self.ui_command_view.as_mut()?;
            let mut layout_cx = ViewLayoutCx::new(surface, self.dpi)
                .with_typography_scale(scale)
                .with_text_measurements(self.text_measurements.clone());
            view.layout(&mut layout_cx);
            self.interaction_plan = Some(view.interaction_plan());
            let mut paint_cx = ViewPaintCx::new(self.dpi);
            paint_cx.set_typography_scale(scale);
            view.paint(&mut paint_cx);
            paint_cx.into_plan()
        };
        let plan = self.stabilize_native_text_layout(plan);
        Some(self.compose_input_visuals(plan))
    }

    pub(crate) fn synchronize_surface(
        &mut self,
        surface: Rect,
        dpi: Dpi,
    ) -> NativeViewInputDispatchReport {
        self.update_surface(surface, dpi, false)
    }

    pub(crate) fn set_surface(&mut self, surface: Rect, dpi: Dpi) -> NativeViewInputDispatchReport {
        self.update_surface(surface, dpi, true)
    }

    fn update_surface(
        &mut self,
        surface: Rect,
        dpi: Dpi,
        dismiss_transient_overlays: bool,
    ) -> NativeViewInputDispatchReport {
        let surface = Rect {
            x: surface.x,
            y: surface.y,
            width: surface.width.max(0),
            height: surface.height.max(0),
        };
        let mut report = NativeViewInputDispatchReport {
            hit_target_count: self.hit_target_count(),
            focused_widget: self.focused_widget.map(|widget| widget.0),
            ime_preedit_text: self
                .ime_preedit
                .as_ref()
                .map(|state| state.text.report_text()),
            ime_selection: self.ime_preedit.as_ref().and_then(|state| state.selection),
            ..NativeViewInputDispatchReport::default()
        };
        if self.dpi != dpi {
            self.text_shaping.set_context(dpi, self.typography_scale());
            self.clear_native_text_measurements();
        }
        if self.surface == Some(surface) && self.dpi == dpi {
            report.ime_caret_rect = self.text_input_caret_rect();
            self.populate_text_report(&mut report);
            return report;
        }

        #[cfg(feature = "resize")]
        {
            self.resize_drag = None;
        }

        #[cfg(not(any(feature = "flyout", feature = "menu-flyout")))]
        let _ = dismiss_transient_overlays;
        #[cfg(feature = "flyout")]
        if dismiss_transient_overlays {
            let open_flyout = self.current_interaction_plan().and_then(|plan| {
                plan.hit_targets
                    .iter()
                    .rev()
                    .copied()
                    .find(|target| target.kind == crate::ViewHitTargetKind::Flyout)
                    .filter(|target| {
                        self.widget_flyout_state(target.widget)
                            .is_some_and(|state| state.open)
                    })
            });
            if let Some(target) = open_flyout {
                report = self.dispatch_view_event(
                    ViewEvent::FlyoutDismissed {
                        widget: target.widget,
                        reason: crate::ZsFlyoutDismissReason::LightDismiss,
                    },
                    report,
                );
            }
        }
        #[cfg(feature = "menu-flyout")]
        if dismiss_transient_overlays {
            let open_menu_flyout = self.current_interaction_plan().and_then(|plan| {
                plan.hit_targets
                    .iter()
                    .rev()
                    .copied()
                    .find(|target| target.kind == crate::ViewHitTargetKind::MenuFlyout)
                    .filter(|target| {
                        self.widget_menu_flyout_state(target.widget)
                            .is_some_and(|(state, _)| state.open)
                    })
            });
            if let Some(target) = open_menu_flyout {
                report.menu_flyout_open_changed = true;
                report = self.dispatch_view_event(
                    ViewEvent::MenuFlyoutOpenChanged {
                        widget: target.widget,
                        open: false,
                    },
                    report,
                );
            }
        }

        self.surface = Some(surface);
        self.dpi = dpi;
        report.surface_changed = true;
        report.handled = true;
        let typography_scale = self.typography_scale();
        if let Some(runtime) = &self.live_view {
            runtime.set_surface(surface, dpi);
            if !self.view_suspended {
                self.interaction_plan = Some(runtime.interaction_plan());
                report.redraw_plan = Some(runtime.draw_plan());
            }
        } else if let Some(view) = &mut self.ui_command_view {
            let mut layout_cx = ViewLayoutCx::new(surface, dpi)
                .with_typography_scale(typography_scale)
                .with_text_measurements(self.text_measurements.clone());
            view.layout(&mut layout_cx);
            let interaction_plan = view.interaction_plan();
            report.hit_target_count = interaction_plan.hit_target_count();
            self.interaction_plan = Some(interaction_plan);
            let mut paint_cx = ViewPaintCx::new(dpi);
            paint_cx.set_typography_scale(typography_scale);
            view.paint(&mut paint_cx);
            report.redraw_plan = Some(paint_cx.into_plan());
        }

        self.report_queue_rejections(&mut report);
        self.reconcile_modal_focus(&mut report);
        if self.focused_widget.is_some_and(|widget| {
            self.current_interaction_plan()
                .map_or(true, |plan| plan.hit_target_for_widget(widget).is_none())
        }) {
            self.focused_widget = None;
            self.text_edit = None;
            self.text_drag = None;
            #[cfg(feature = "combo")]
            self.combo_type_ahead.reset();
            #[cfg(feature = "slider")]
            {
                self.slider_drag = None;
            }
            #[cfg(feature = "color-picker")]
            {
                self.color_picker_drag = None;
            }
            self.ime_preedit = None;
            report.focus_visual_changed = true;
        }
        self.sync_text_edit();
        #[cfg(feature = "toast")]
        self.sync_toast_runtime(std::time::Instant::now());
        if let Some(plan) = report.redraw_plan.take() {
            let plan = self.stabilize_native_text_layout(plan);
            report.redraw_plan = Some(self.compose_input_visuals(plan));
        }
        report.hit_target_count = self.hit_target_count();
        report.focused_widget = self.focused_widget.map(|widget| widget.0);
        report.ime_preedit_text = self
            .ime_preedit
            .as_ref()
            .map(|state| state.text.report_text());
        report.ime_selection = self.ime_preedit.as_ref().and_then(|state| state.selection);
        report.ime_caret_rect = self.text_input_caret_rect();
        self.populate_text_report(&mut report);
        report
    }

    pub(crate) fn focused_text_input_value(&self) -> Option<String> {
        let target = self.focused_text_input_target()?;
        self.widget_display_text_value(target.widget)
    }

    pub(crate) fn focused_text_input_snapshot(&self) -> Option<(String, NativeTextSelection)> {
        let target = self.focused_text_input_target()?;
        let value = self.widget_display_text_value(target.widget)?;
        let selection = self
            .text_edit
            .filter(|state| state.widget == target.widget)
            .map(|state| state.selection.clamp(&value))
            .unwrap_or_else(|| NativeTextSelection::collapsed(value.chars().count()));
        Some((value, selection))
    }

    #[cfg(all(feature = "accessibility", feature = "text-input-core"))]
    pub(crate) fn focused_text_accessibility_snapshot(
        &self,
    ) -> Option<crate::native_accessibility::NativeTextAccessibilitySnapshot> {
        let target = self.focused_text_input_target()?;
        let (value, selection) = self.focused_text_input_snapshot()?;
        let caret = self.text_input_caret_rect()?;
        crate::native_accessibility::NativeTextAccessibilitySnapshot::new(
            target, value, selection, caret,
        )
    }

    pub(crate) fn ime_replacement_selection(&self) -> Option<NativeTextSelection> {
        self.ime_preedit.as_ref().map(|preedit| preedit.replacement)
    }

    pub(crate) fn text_input_caret_rect(&self) -> Option<Rect> {
        let target = self.focused_text_input_target()?;
        let interaction = self.current_interaction_plan()?;
        let target = native_text_visual_target(target, &interaction);
        let (value, selection) = self.focused_text_input_snapshot()?;
        let first_visible_row = self
            .text_edit
            .filter(|state| state.widget == target.widget)
            .map(|state| state.first_visible_visual_row)
            .unwrap_or(0);
        let horizontal_scroll_px = self
            .text_edit
            .filter(|state| state.widget == target.widget)
            .map(|state| state.horizontal_scroll_px)
            .unwrap_or(0);
        Some(
            native_text_visual_geometry_in_viewport_with_backend(
                target,
                &value,
                selection,
                first_visible_row,
                horizontal_scroll_px,
                self.widget_text_wrap(target.widget),
                self.dpi,
                &self.text_shaping,
            )
            .caret,
        )
    }

    pub(crate) fn dispatch_pointer_click(&mut self, point: Point) -> NativeViewInputDispatchReport {
        let report = self.dispatch_pointer_down(point, false);
        if self.text_drag.take().is_some() {
            return report;
        }
        #[cfg(feature = "slider")]
        if self.slider_drag.take().is_some() {
            return report;
        }
        #[cfg(feature = "scroll")]
        if self.scrollbar_drag.is_some() {
            return self.dispatch_pointer_up(point);
        }
        #[cfg(feature = "virtual-list")]
        if self.items_repeater_scrollbar_drag.is_some() {
            return self.dispatch_pointer_up(point);
        }
        self.dispatch_pointer_up(point)
    }

    pub(crate) fn dispatch_pointer_down(
        &mut self,
        point: Point,
        shift: bool,
    ) -> NativeViewInputDispatchReport {
        self.dispatch_pointer_down_with_button(
            point,
            ZsPointerButton::Primary,
            ZsPointerModifiers {
                shift,
                ..ZsPointerModifiers::default()
            },
        )
    }

    pub(crate) fn dispatch_pointer_down_with_button(
        &mut self,
        point: Point,
        button: ZsPointerButton,
        modifiers: ZsPointerModifiers,
    ) -> NativeViewInputDispatchReport {
        let mut report = NativeViewInputDispatchReport {
            hit_target_count: self.hit_target_count(),
            ..NativeViewInputDispatchReport::default()
        };
        if button == ZsPointerButton::Primary {
            self.set_focus_outline_visible(false, &mut report);
        }
        #[cfg(feature = "resize")]
        if self.resize_drag.is_some() {
            report.handled = button == ZsPointerButton::Primary;
            report.resize_drag_active = true;
            return report;
        }
        #[cfg(feature = "canvas")]
        if let Some(capture) = self.canvas_pointer {
            report.handled = true;
            report.focused_widget = self.focused_widget.map(|widget| widget.0);
            report.canvas_pointer_drag_active = true;
            report.canvas_pointer_button = Some(capture.button);
            return report;
        }
        #[cfg(feature = "tooltip")]
        if self.tooltip.dismiss() {
            report.handled = true;
            report.redraw_plan = self.current_composed_draw_plan();
        }
        let interaction_plan = self.current_interaction_plan();
        let target = interaction_plan
            .as_ref()
            .and_then(|plan| plan.hit_target_at(point));
        #[cfg(feature = "context-menu")]
        let context_menu_target = interaction_plan.as_ref().and_then(|plan| {
            plan.hit_targets.iter().rev().copied().find(|candidate| {
                candidate.kind == crate::ViewHitTargetKind::ContextMenuRegion
                    && candidate.bounds.contains(point)
            })
        });
        #[cfg(feature = "flyout")]
        let dismiss_except = interaction_plan
            .as_ref()
            .and_then(|plan| {
                plan.hit_targets.iter().rev().copied().find(|candidate| {
                    candidate.kind == crate::ViewHitTargetKind::Flyout
                        && candidate.bounds.contains(point)
                })
            })
            .map(|target| target.widget)
            .or_else(|| target.map(|target| target.widget));
        #[cfg(not(feature = "flyout"))]
        let dismiss_except = target.map(|target| target.widget);
        report = self.dismiss_popup_overlays_except(dismiss_except, report);
        #[cfg(any(
            feature = "auto-suggest",
            feature = "button",
            feature = "breadcrumb",
            feature = "color-picker",
            feature = "command-palette",
            feature = "date-picker",
            feature = "dialog",
            feature = "grid-view",
            feature = "info-bar",
            feature = "teaching-tip",
            feature = "password-box",
            feature = "tabs",
            feature = "time-picker",
            feature = "toast",
            feature = "toggle-button",
            feature = "table",
            feature = "tree"
        ))]
        self.update_pointer_visual_state(
            target.and_then(native_pointer_visual_key),
            (button == ZsPointerButton::Primary)
                .then(|| target.and_then(native_pointer_visual_key))
                .flatten(),
            &mut report,
        );
        #[cfg(feature = "context-menu")]
        if button == ZsPointerButton::Secondary {
            if let Some(context_menu_target) = context_menu_target {
                report.handled = true;
                report.menu_flyout_open_changed = true;
                return self.dispatch_view_event(
                    ViewEvent::ContextMenuRequested {
                        widget: context_menu_target.widget,
                        anchor: point,
                    },
                    report,
                );
            }
        }
        let Some(target) = target else {
            return report;
        };
        #[cfg(feature = "canvas")]
        if target.kind == crate::ViewHitTargetKind::Canvas {
            self.text_drag = None;
            self.focus_target(target, &mut report);
            self.canvas_pointer = Some(NativeCanvasPointerCapture {
                widget: target.widget,
                bounds: target.bounds,
                button,
                last_point: point,
            });
            report.handled = true;
            report.canvas_pointer_event_count = 1;
            report.canvas_pointer_drag_active = true;
            report.canvas_pointer_button = Some(button);
            return self.dispatch_view_event(
                ViewEvent::CanvasPointer {
                    event: crate::canvas::zs_canvas_pointer_event(
                        target.widget,
                        target.bounds,
                        point,
                        self.dpi,
                        crate::ZsCanvasPointerPhase::Pressed,
                        button,
                        modifiers,
                    ),
                },
                report,
            );
        }
        if button != ZsPointerButton::Primary {
            return report;
        }
        #[cfg(feature = "resize")]
        if matches!(target.kind, crate::ViewHitTargetKind::ResizeHandle(_)) {
            return self.begin_resize_drag(target, point, report);
        }
        #[cfg(feature = "password-box")]
        if target.kind == crate::ViewHitTargetKind::PasswordBoxReveal {
            self.text_drag = None;
            self.password_peek = Some(target.widget);
            report.handled = true;
            report.redraw_plan = self.current_composed_draw_plan();
            return report;
        }
        #[cfg(feature = "slider")]
        if target.kind == crate::ViewHitTargetKind::Slider {
            self.text_drag = None;
            self.focus_target(target, &mut report);
            self.slider_drag = Some(target.widget);
            report.slider_drag_active = true;
            return self.dispatch_slider_pointer(target, point, report);
        }
        #[cfg(feature = "scroll")]
        if target.kind == crate::ViewHitTargetKind::ScrollbarThumb {
            self.text_drag = None;
            if let Some(layout) = self.widget_scrollbar_layout(target.widget) {
                self.scrollbar_drag = Some(NativeScrollbarDrag {
                    widget: target.widget,
                    pointer_offset_in_thumb: point.y.saturating_sub(layout.thumb.y),
                });
                report.handled = true;
                report.scrollbar_drag_active = true;
            }
            return report;
        }
        #[cfg(feature = "scroll")]
        if target.kind == crate::ViewHitTargetKind::ScrollbarTrack {
            self.text_drag = None;
            if let Some(layout) = self.widget_scrollbar_layout(target.widget) {
                let drag_range = layout
                    .track
                    .height
                    .saturating_sub(layout.thumb.height)
                    .max(1);
                let desired_top = point
                    .y
                    .saturating_sub(layout.thumb.height / 2)
                    .clamp(layout.track.y, layout.track.y.saturating_add(drag_range));
                let ratio = desired_top.saturating_sub(layout.track.y) as f32 / drag_range as f32;
                report.handled = true;
                return self.dispatch_view_event(
                    ViewEvent::ScrollToRatio {
                        widget: target.widget,
                        ratio,
                    },
                    report,
                );
            }
            return report;
        }
        #[cfg(feature = "virtual-list")]
        if target.kind == crate::ViewHitTargetKind::ItemsRepeaterScrollbarThumb {
            self.text_drag = None;
            self.items_repeater_scrollbar_drag = Some(NativeScrollbarDrag {
                widget: target.widget,
                pointer_offset_in_thumb: point.y.saturating_sub(target.bounds.y),
            });
            report.handled = true;
            report.items_repeater_scrollbar_drag_active = true;
            return report;
        }
        #[cfg(feature = "virtual-list")]
        if target.kind == crate::ViewHitTargetKind::ItemsRepeaterScrollbarTrack {
            let thumb = interaction_plan.as_ref().and_then(|plan| {
                plan.hit_targets.iter().copied().find(|candidate| {
                    candidate.widget == target.widget
                        && candidate.kind == crate::ViewHitTargetKind::ItemsRepeaterScrollbarThumb
                })
            });
            if let Some(thumb) = thumb {
                let drag_range = target
                    .bounds
                    .height
                    .saturating_sub(thumb.bounds.height)
                    .max(1);
                let desired_top = point
                    .y
                    .saturating_sub(thumb.bounds.height / 2)
                    .clamp(target.bounds.y, target.bounds.y.saturating_add(drag_range));
                let ratio = desired_top.saturating_sub(target.bounds.y) as f32 / drag_range as f32;
                report.handled = true;
                report.items_repeater_viewport_changed = true;
                return self.dispatch_view_event(
                    ViewEvent::ItemsRepeaterScrollToRatio {
                        widget: target.widget,
                        ratio,
                    },
                    report,
                );
            }
            return report;
        }
        #[cfg(feature = "color-picker")]
        if matches!(
            target.kind,
            crate::ViewHitTargetKind::ColorPickerSpectrum
                | crate::ViewHitTargetKind::ColorPickerHue
                | crate::ViewHitTargetKind::ColorPickerChannel { .. }
        ) {
            self.text_drag = None;
            self.focus_target(target, &mut report);
            self.color_picker_drag = Some((target.widget, target.kind));
            report.color_picker_drag_active = true;
            return self.dispatch_color_picker_pointer(target, point, report);
        }
        if !self.target_accepts_text_input(target) {
            self.text_drag = None;
            #[cfg(feature = "slider")]
            {
                self.slider_drag = None;
            }
            #[cfg(feature = "color-picker")]
            {
                self.color_picker_drag = None;
            }
            return report;
        }

        report.handled = true;
        self.ime_preedit = None;
        self.focus_target(target, &mut report);
        let value = self
            .widget_display_text_value(target.widget)
            .unwrap_or_default();
        let mut state = self
            .text_edit
            .filter(|state| state.widget == target.widget)
            .unwrap_or_else(|| NativeTextEditState::at_end(target.widget, &value));
        let visual_target = self
            .current_interaction_plan()
            .map(|interaction| native_text_visual_target(target, &interaction))
            .unwrap_or(target);
        let index = native_text_index_for_point_in_viewport_with_backend(
            visual_target,
            &value,
            point,
            state.first_visible_visual_row,
            state.horizontal_scroll_px,
            self.widget_text_wrap(target.widget),
            self.dpi,
            &self.text_shaping,
        );
        let anchor = if modifiers.shift {
            state.selection.anchor
        } else {
            index
        };
        let edit = set_pointer_selection(&value, &mut state.selection, anchor, index);
        state.preferred_visual_x = None;
        state.first_visible_visual_row = native_text_first_visible_row_for_caret_with_backend(
            visual_target,
            &value,
            state.selection.caret,
            state.first_visible_visual_row,
            self.widget_text_wrap(target.widget),
            self.dpi,
            &self.text_shaping,
        );
        state.horizontal_scroll_px = native_text_horizontal_scroll_for_caret_with_backend(
            visual_target,
            &value,
            state.selection.caret,
            state.horizontal_scroll_px,
            self.widget_text_wrap(target.widget),
            self.dpi,
            &self.text_shaping,
        );
        self.text_edit = Some(state);
        self.text_drag = Some(NativeTextDragState {
            widget: target.widget,
            anchor,
        });
        report.text_selection_changed = edit.selection_changed;
        report.text_drag_active = true;
        report.redraw_plan = self.current_composed_draw_plan();
        report.ime_caret_rect = self.text_input_caret_rect();
        self.populate_text_report(&mut report);
        #[cfg(feature = "textbox")]
        if edit.selection_changed
            && self
                .widget_editable_text_descriptor(target.widget)
                .is_some_and(|descriptor| descriptor.emits_selection_event())
        {
            return self.dispatch_view_event(
                ViewEvent::TextSelectionChanged {
                    widget: target.widget,
                    selection: state.selection.into(),
                },
                report,
            );
        }
        report
    }

    pub(crate) fn dispatch_pointer_move(&mut self, point: Point) -> NativeViewInputDispatchReport {
        self.dispatch_pointer_move_with_modifiers(point, ZsPointerModifiers::default())
    }

    pub(crate) fn dispatch_pointer_move_with_modifiers(
        &mut self,
        point: Point,
        modifiers: ZsPointerModifiers,
    ) -> NativeViewInputDispatchReport {
        self.dispatch_pointer_move_at_with_modifiers(
            point,
            std::time::Instant::now(),
            modifiers,
            false,
        )
    }

    /// Route every input event immediately. Pure hover changes only need the
    /// last visual state when the desktop host draws its next frame.
    pub(crate) fn dispatch_frame_pointer_move(
        &mut self,
        point: Point,
        modifiers: ZsPointerModifiers,
    ) -> (NativeViewInputDispatchReport, bool) {
        let was_pending = self.pointer_paint_pending;
        let report = self.dispatch_pointer_move_at_with_modifiers(
            point,
            std::time::Instant::now(),
            modifiers,
            true,
        );
        if report.redraw_plan.is_some() {
            self.pointer_paint_pending = false;
        }
        (report, !was_pending && self.pointer_paint_pending)
    }

    pub(crate) fn dispatch_pointer_move_at(
        &mut self,
        point: Point,
        now: std::time::Instant,
    ) -> NativeViewInputDispatchReport {
        self.dispatch_pointer_move_at_with_modifiers(
            point,
            now,
            ZsPointerModifiers::default(),
            false,
        )
    }

    fn dispatch_pointer_move_at_with_modifiers(
        &mut self,
        point: Point,
        now: std::time::Instant,
        modifiers: ZsPointerModifiers,
        defer_hover: bool,
    ) -> NativeViewInputDispatchReport {
        let _ = defer_hover;
        #[cfg(not(feature = "canvas"))]
        let _ = modifiers;
        let mut report = NativeViewInputDispatchReport {
            hit_target_count: self.hit_target_count(),
            focused_widget: self.focused_widget.map(|widget| widget.0),
            ..NativeViewInputDispatchReport::default()
        };
        #[cfg(feature = "resize")]
        if self.resize_drag.is_some() {
            return self.move_resize_drag(point, report);
        }
        #[cfg(feature = "tooltip")]
        if let Some(interaction) = self.current_interaction_plan() {
            if self.tooltip.pointer_moved(&interaction, point, now) {
                report.handled = true;
                report.redraw_plan = self.current_composed_draw_plan();
            }
        }
        #[cfg(not(feature = "tooltip"))]
        let _ = now;
        #[cfg(any(
            feature = "auto-suggest",
            feature = "button",
            feature = "breadcrumb",
            feature = "color-picker",
            feature = "command-palette",
            feature = "date-picker",
            feature = "dialog",
            feature = "grid-view",
            feature = "info-bar",
            feature = "teaching-tip",
            feature = "password-box",
            feature = "tabs",
            feature = "time-picker",
            feature = "toast",
            feature = "toggle-button",
            feature = "table",
            feature = "tree"
        ))]
        {
            let hovered = self
                .current_interaction_plan()
                .and_then(|plan| plan.hit_target_at(point))
                .and_then(native_pointer_visual_key);
            if defer_hover && report.redraw_plan.is_none() {
                if self.record_pointer_visual_state(hovered, self.pointer_pressed, &mut report) {
                    self.pointer_paint_pending = true;
                }
            } else {
                self.update_pointer_visual_state(hovered, self.pointer_pressed, &mut report);
            }
        }
        #[cfg(feature = "menu-flyout")]
        match self
            .current_interaction_plan()
            .and_then(|plan| plan.hit_target_at(point))
        {
            Some(target) => {
                if let crate::ViewHitTargetKind::MenuFlyoutItem { path, .. } = target.kind {
                    if let Some((state, menu)) = self.widget_menu_flyout_state(target.widget) {
                        self.menu_flyout_hover.pointer_moved(
                            target.widget,
                            path,
                            &state,
                            &menu,
                            now,
                        );
                        if state.highlighted == Some(path) {
                            return report;
                        }
                    }
                    report.handled = true;
                    report.menu_flyout_highlight_changed = true;
                    return self.dispatch_view_event(
                        ViewEvent::MenuFlyoutHighlighted {
                            widget: target.widget,
                            path,
                        },
                        report,
                    );
                } else {
                    self.menu_flyout_hover.cancel();
                }
            }
            None => self.menu_flyout_hover.cancel(),
        }
        #[cfg(feature = "canvas")]
        if let Some(mut capture) = self.canvas_pointer {
            let bounds = self
                .current_interaction_plan()
                .and_then(|plan| plan.hit_target_for_widget(capture.widget))
                .filter(|target| target.kind == crate::ViewHitTargetKind::Canvas)
                .map(|target| target.bounds)
                .unwrap_or(capture.bounds);
            capture.bounds = bounds;
            capture.last_point = point;
            self.canvas_pointer = Some(capture);
            report.handled = true;
            report.canvas_pointer_event_count = 1;
            report.canvas_pointer_drag_active = true;
            report.canvas_pointer_button = Some(capture.button);
            return self.dispatch_view_event(
                ViewEvent::CanvasPointer {
                    event: crate::canvas::zs_canvas_pointer_event(
                        capture.widget,
                        bounds,
                        point,
                        self.dpi,
                        crate::ZsCanvasPointerPhase::Moved,
                        capture.button,
                        modifiers,
                    ),
                },
                report,
            );
        }
        #[cfg(feature = "canvas")]
        {
            report = self.sync_canvas_hover(Some(point), report);
        }
        #[cfg(feature = "password-box")]
        if let Some(widget) = self.password_peek {
            let still_peeking = self
                .current_interaction_plan()
                .and_then(|plan| plan.hit_target_at(point))
                .is_some_and(|target| {
                    target.widget == widget
                        && target.kind == crate::ViewHitTargetKind::PasswordBoxReveal
                });
            if !still_peeking {
                self.password_peek = None;
                report.handled = true;
                report.redraw_plan = self.current_composed_draw_plan();
            }
            return report;
        }
        let Some(drag) = self.text_drag else {
            #[cfg(feature = "scroll")]
            if let Some(drag) = self.scrollbar_drag {
                if let Some(layout) = self.widget_scrollbar_layout(drag.widget) {
                    let drag_range = layout
                        .track
                        .height
                        .saturating_sub(layout.thumb.height)
                        .max(1);
                    let desired_top = point
                        .y
                        .saturating_sub(drag.pointer_offset_in_thumb)
                        .clamp(layout.track.y, layout.track.y.saturating_add(drag_range));
                    let ratio =
                        desired_top.saturating_sub(layout.track.y) as f32 / drag_range as f32;
                    report.handled = true;
                    report.scrollbar_drag_active = true;
                    return self.dispatch_view_event(
                        ViewEvent::ScrollToRatio {
                            widget: drag.widget,
                            ratio,
                        },
                        report,
                    );
                }
                self.scrollbar_drag = None;
            }
            #[cfg(feature = "virtual-list")]
            if let Some(drag) = self.items_repeater_scrollbar_drag {
                let geometry = self.current_interaction_plan().and_then(|plan| {
                    let track = plan.hit_targets.iter().copied().find(|target| {
                        target.widget == drag.widget
                            && target.kind == crate::ViewHitTargetKind::ItemsRepeaterScrollbarTrack
                    })?;
                    let thumb = plan.hit_targets.iter().copied().find(|target| {
                        target.widget == drag.widget
                            && target.kind == crate::ViewHitTargetKind::ItemsRepeaterScrollbarThumb
                    })?;
                    Some((track, thumb))
                });
                if let Some((track, thumb)) = geometry {
                    let drag_range = track
                        .bounds
                        .height
                        .saturating_sub(thumb.bounds.height)
                        .max(1);
                    let desired_top = point
                        .y
                        .saturating_sub(drag.pointer_offset_in_thumb)
                        .clamp(track.bounds.y, track.bounds.y.saturating_add(drag_range));
                    let ratio =
                        desired_top.saturating_sub(track.bounds.y) as f32 / drag_range as f32;
                    report.handled = true;
                    report.items_repeater_viewport_changed = true;
                    report.items_repeater_scrollbar_drag_active = true;
                    return self.dispatch_view_event(
                        ViewEvent::ItemsRepeaterScrollToRatio {
                            widget: drag.widget,
                            ratio,
                        },
                        report,
                    );
                }
                self.items_repeater_scrollbar_drag = None;
            }
            #[cfg(feature = "color-picker")]
            if let Some((widget, kind)) = self.color_picker_drag {
                if let Some(target) = self.current_interaction_plan().and_then(|plan| {
                    plan.hit_targets
                        .into_iter()
                        .find(|target| target.widget == widget && target.kind == kind)
                }) {
                    report.color_picker_drag_active = true;
                    return self.dispatch_color_picker_pointer(target, point, report);
                }
                self.color_picker_drag = None;
            }
            #[cfg(feature = "slider")]
            if let Some(widget) = self.slider_drag {
                if let Some(target) = self
                    .current_interaction_plan()
                    .and_then(|plan| plan.hit_target_for_widget(widget))
                {
                    report.slider_drag_active = true;
                    return self.dispatch_slider_pointer(target, point, report);
                }
                self.slider_drag = None;
            }
            return report;
        };
        let Some(target) = self
            .current_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(drag.widget))
        else {
            self.text_drag = None;
            return report;
        };
        let value = self
            .widget_display_text_value(drag.widget)
            .unwrap_or_default();
        let mut state = self
            .text_edit
            .filter(|state| state.widget == drag.widget)
            .unwrap_or_else(|| NativeTextEditState::at_end(drag.widget, &value));
        let visual_target = self
            .current_interaction_plan()
            .map(|interaction| native_text_visual_target(target, &interaction))
            .unwrap_or(target);
        let drag_viewport = native_text_drag_viewport_for_point_with_backend(
            visual_target,
            &value,
            point,
            state.first_visible_visual_row,
            state.horizontal_scroll_px,
            self.widget_text_wrap(target.widget),
            self.dpi,
            &self.text_shaping,
        );
        state.first_visible_visual_row = drag_viewport.first_visible_row;
        state.horizontal_scroll_px = drag_viewport.horizontal_scroll_px;
        let index = native_text_index_for_point_in_viewport_with_backend(
            visual_target,
            &value,
            drag_viewport.point,
            state.first_visible_visual_row,
            state.horizontal_scroll_px,
            self.widget_text_wrap(target.widget),
            self.dpi,
            &self.text_shaping,
        );
        let edit = set_pointer_selection(&value, &mut state.selection, drag.anchor, index);
        state.preferred_visual_x = None;
        state.first_visible_visual_row = native_text_first_visible_row_for_caret_with_backend(
            visual_target,
            &value,
            state.selection.caret,
            state.first_visible_visual_row,
            self.widget_text_wrap(target.widget),
            self.dpi,
            &self.text_shaping,
        );
        state.horizontal_scroll_px = native_text_horizontal_scroll_for_caret_with_backend(
            visual_target,
            &value,
            state.selection.caret,
            state.horizontal_scroll_px,
            self.widget_text_wrap(target.widget),
            self.dpi,
            &self.text_shaping,
        );
        self.text_edit = Some(state);
        report.handled = true;
        report.text_selection_changed = edit.selection_changed;
        report.text_drag_active = true;
        report.text_drag_scroll_count = usize::from(drag_viewport.scrolled);
        if edit.selection_changed || drag_viewport.scrolled {
            report.redraw_plan = self.current_composed_draw_plan();
        }
        report.ime_caret_rect = self.text_input_caret_rect();
        self.populate_text_report(&mut report);
        #[cfg(feature = "textbox")]
        if edit.selection_changed
            && self
                .widget_editable_text_descriptor(target.widget)
                .is_some_and(|descriptor| descriptor.emits_selection_event())
        {
            return self.dispatch_view_event(
                ViewEvent::TextSelectionChanged {
                    widget: drag.widget,
                    selection: state.selection.into(),
                },
                report,
            );
        }
        report
    }

    pub(crate) fn dispatch_pointer_up(&mut self, point: Point) -> NativeViewInputDispatchReport {
        self.dispatch_pointer_up_with_button(
            point,
            ZsPointerButton::Primary,
            ZsPointerModifiers::default(),
        )
    }

    pub(crate) fn dispatch_pointer_up_with_button(
        &mut self,
        point: Point,
        button: ZsPointerButton,
        modifiers: ZsPointerModifiers,
    ) -> NativeViewInputDispatchReport {
        #[cfg(feature = "resize")]
        if button == ZsPointerButton::Primary && self.resize_drag.is_some() {
            let mut report = self.move_resize_drag(point, NativeViewInputDispatchReport::default());
            self.resize_drag = None;
            report.handled = true;
            report.resize_drag_active = false;
            return report;
        }
        #[cfg(not(feature = "canvas"))]
        let _ = modifiers;
        #[cfg(feature = "canvas")]
        if let Some(capture) = self.canvas_pointer {
            if capture.button != button {
                return NativeViewInputDispatchReport {
                    hit_target_count: self.hit_target_count(),
                    focused_widget: self.focused_widget.map(|widget| widget.0),
                    canvas_pointer_drag_active: true,
                    canvas_pointer_button: Some(capture.button),
                    ..NativeViewInputDispatchReport::default()
                };
            }
            self.canvas_pointer = None;
            let target = self
                .current_interaction_plan()
                .and_then(|plan| plan.hit_target_for_widget(capture.widget))
                .filter(|target| target.kind == crate::ViewHitTargetKind::Canvas);
            let bounds = target.map(|target| target.bounds).unwrap_or(capture.bounds);
            let should_click = button == ZsPointerButton::Primary
                && target.is_some_and(|target| target.bounds.contains(point));
            #[allow(unused_mut)]
            let mut report = NativeViewInputDispatchReport {
                handled: true,
                hit_target_count: self.hit_target_count(),
                focused_widget: self.focused_widget.map(|widget| widget.0),
                canvas_pointer_event_count: 1,
                canvas_pointer_drag_active: false,
                canvas_pointer_button: Some(button),
                ..NativeViewInputDispatchReport::default()
            };
            #[cfg(any(
                feature = "auto-suggest",
                feature = "button",
                feature = "breadcrumb",
                feature = "color-picker",
                feature = "command-palette",
                feature = "date-picker",
                feature = "dialog",
                feature = "grid-view",
                feature = "info-bar",
                feature = "teaching-tip",
                feature = "password-box",
                feature = "tabs",
                feature = "time-picker",
                feature = "toast",
                feature = "toggle-button",
                feature = "table",
                feature = "tree"
            ))]
            self.update_pointer_visual_state(
                target.and_then(native_pointer_visual_key),
                None,
                &mut report,
            );
            let report = self.dispatch_view_event(
                ViewEvent::CanvasPointer {
                    event: crate::canvas::zs_canvas_pointer_event(
                        capture.widget,
                        bounds,
                        point,
                        self.dpi,
                        crate::ZsCanvasPointerPhase::Released,
                        button,
                        modifiers,
                    ),
                },
                report,
            );
            if should_click {
                return self.dispatch_view_event(
                    ViewEvent::Click {
                        widget: capture.widget,
                    },
                    report,
                );
            }
            return report;
        }
        if button != ZsPointerButton::Primary {
            return NativeViewInputDispatchReport {
                hit_target_count: self.hit_target_count(),
                focused_widget: self.focused_widget.map(|widget| widget.0),
                ..NativeViewInputDispatchReport::default()
            };
        }
        #[cfg(feature = "password-box")]
        if self.password_peek.take().is_some() {
            let mut report = NativeViewInputDispatchReport {
                handled: true,
                hit_target_count: self.hit_target_count(),
                focused_widget: self.focused_widget.map(|widget| widget.0),
                redraw_plan: self.current_composed_draw_plan(),
                ..NativeViewInputDispatchReport::default()
            };
            let hovered = self
                .current_interaction_plan()
                .and_then(|plan| plan.hit_target_at(point))
                .and_then(native_pointer_visual_key);
            self.update_pointer_visual_state(hovered, None, &mut report);
            return report;
        }
        if self.text_drag.is_some() {
            let mut report = self.dispatch_pointer_move(point);
            self.text_drag = None;
            report.handled = true;
            report.text_drag_active = false;
            #[cfg(any(
                feature = "auto-suggest",
                feature = "button",
                feature = "breadcrumb",
                feature = "color-picker",
                feature = "command-palette",
                feature = "date-picker",
                feature = "dialog",
                feature = "grid-view",
                feature = "info-bar",
                feature = "teaching-tip",
                feature = "password-box",
                feature = "tabs",
                feature = "time-picker",
                feature = "toast",
                feature = "toggle-button",
                feature = "table",
                feature = "tree"
            ))]
            self.update_pointer_visual_state(self.pointer_hover, None, &mut report);
            return report;
        }
        #[cfg(feature = "scroll")]
        if self.scrollbar_drag.is_some() {
            let mut report = self.dispatch_pointer_move(point);
            self.scrollbar_drag = None;
            report.handled = true;
            report.scrollbar_drag_active = false;
            return report;
        }
        #[cfg(feature = "virtual-list")]
        if self.items_repeater_scrollbar_drag.is_some() {
            let mut report = self.dispatch_pointer_move(point);
            self.items_repeater_scrollbar_drag = None;
            report.handled = true;
            report.items_repeater_scrollbar_drag_active = false;
            return report;
        }
        #[cfg(feature = "color-picker")]
        if self.color_picker_drag.is_some() {
            let mut report = self.dispatch_pointer_move(point);
            self.color_picker_drag = None;
            report.handled = true;
            report.color_picker_drag_active = false;
            #[cfg(any(
                feature = "auto-suggest",
                feature = "button",
                feature = "breadcrumb",
                feature = "color-picker",
                feature = "command-palette",
                feature = "date-picker",
                feature = "dialog",
                feature = "grid-view",
                feature = "info-bar",
                feature = "teaching-tip",
                feature = "password-box",
                feature = "tabs",
                feature = "time-picker",
                feature = "toast",
                feature = "toggle-button",
                feature = "table",
                feature = "tree"
            ))]
            self.update_pointer_visual_state(self.pointer_hover, None, &mut report);
            return report;
        }
        #[cfg(feature = "slider")]
        if self.slider_drag.is_some() {
            let mut report = self.dispatch_pointer_move(point);
            self.slider_drag = None;
            report.handled = true;
            report.slider_drag_active = false;
            #[cfg(any(
                feature = "auto-suggest",
                feature = "button",
                feature = "breadcrumb",
                feature = "color-picker",
                feature = "command-palette",
                feature = "date-picker",
                feature = "dialog",
                feature = "grid-view",
                feature = "info-bar",
                feature = "teaching-tip",
                feature = "password-box",
                feature = "tabs",
                feature = "time-picker",
                feature = "toast",
                feature = "toggle-button",
                feature = "table",
                feature = "tree"
            ))]
            self.update_pointer_visual_state(self.pointer_hover, None, &mut report);
            return report;
        }

        let mut report = NativeViewInputDispatchReport {
            hit_target_count: self.hit_target_count(),
            ..NativeViewInputDispatchReport::default()
        };
        let interaction_plan = self.current_interaction_plan();
        let target = interaction_plan.and_then(|plan| plan.hit_target_at(point));
        #[cfg(any(
            feature = "auto-suggest",
            feature = "button",
            feature = "breadcrumb",
            feature = "color-picker",
            feature = "command-palette",
            feature = "date-picker",
            feature = "dialog",
            feature = "grid-view",
            feature = "info-bar",
            feature = "teaching-tip",
            feature = "password-box",
            feature = "tabs",
            feature = "time-picker",
            feature = "toast",
            feature = "toggle-button",
            feature = "table",
            feature = "tree"
        ))]
        self.update_pointer_visual_state(
            target.and_then(native_pointer_visual_key),
            None,
            &mut report,
        );
        let Some(target) = target else {
            return report;
        };
        report.handled = true;
        #[cfg(feature = "menu-flyout")]
        match target.kind {
            crate::ViewHitTargetKind::MenuFlyoutItem { path, .. } => {
                self.menu_flyout_hover.cancel();
                if self
                    .widget_menu_flyout_state(target.widget)
                    .is_some_and(|(_, menu)| {
                        crate::menu_flyout::menu_flyout_submenu(&menu, path).is_some()
                    })
                {
                    report.menu_flyout_submenu_changed = true;
                    return self.dispatch_view_event(
                        ViewEvent::MenuFlyoutSubmenuChanged {
                            widget: target.widget,
                            submenu: Some(path),
                        },
                        report,
                    );
                }
                report.menu_flyout_invoked = true;
                report.menu_flyout_open_changed = true;
                return self.dispatch_view_event(
                    ViewEvent::MenuFlyoutInvoked {
                        widget: target.widget,
                        path,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::MenuFlyoutScrim => {
                report.menu_flyout_open_changed = true;
                return self.dispatch_view_event(
                    ViewEvent::MenuFlyoutOpenChanged {
                        widget: target.widget,
                        open: false,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::MenuFlyout => {
                self.focus_target(target, &mut report);
                return report;
            }
            _ => {}
        }
        #[cfg(feature = "flyout")]
        match target.kind {
            crate::ViewHitTargetKind::FlyoutScrim => {
                return self.dispatch_view_event(
                    ViewEvent::FlyoutDismissed {
                        widget: target.widget,
                        reason: crate::ZsFlyoutDismissReason::LightDismiss,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::Flyout => {
                self.focus_target(target, &mut report);
                return report;
            }
            _ => {}
        }
        #[cfg(feature = "combo")]
        if matches!(
            target.kind,
            crate::ViewHitTargetKind::ComboBox | crate::ViewHitTargetKind::ComboBoxOption { .. }
        ) {
            self.combo_type_ahead.reset();
        }
        self.focus_target(target, &mut report);
        if self.target_accepts_text_input(target) {
            return report;
        }

        #[cfg(feature = "tree")]
        match target.kind {
            crate::ViewHitTargetKind::TreeNodeExpander { node } => {
                let Some(row) = self
                    .widget_tree_view_state(target.widget)
                    .and_then(|state| state.row(node))
                else {
                    return report;
                };
                if row.expandable {
                    report.tree_expansion_changed = true;
                    return self.dispatch_view_event(
                        ViewEvent::TreeNodeExpandedChanged {
                            widget: target.widget,
                            node,
                            expanded: !row.expanded,
                        },
                        report,
                    );
                }
                return report;
            }
            crate::ViewHitTargetKind::TreeNode { node } => {
                let selected = self
                    .widget_tree_view_state(target.widget)
                    .and_then(|state| state.selected);
                report.tree_selection_changed = selected != Some(node);
                report.tree_invoked = true;
                let report = self.dispatch_view_event(
                    ViewEvent::TreeNodeSelected {
                        widget: target.widget,
                        node,
                    },
                    report,
                );
                return self.dispatch_view_event(
                    ViewEvent::TreeNodeInvoked {
                        widget: target.widget,
                        node,
                    },
                    report,
                );
            }
            _ => {}
        }

        #[cfg(feature = "grid-view")]
        match target.kind {
            crate::ViewHitTargetKind::GridViewItem { item } => {
                let selected = self
                    .widget_grid_view_state(target.widget)
                    .and_then(|state| state.selected);
                report.grid_view_selection_changed = selected != Some(item);
                report.grid_view_invoked = true;
                let report = self.dispatch_view_event(
                    ViewEvent::GridViewItemSelected {
                        widget: target.widget,
                        item,
                    },
                    report,
                );
                return self.dispatch_view_event(
                    ViewEvent::GridViewItemInvoked {
                        widget: target.widget,
                        item,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::GridView => return report,
            _ => {}
        }

        #[cfg(feature = "table")]
        match target.kind {
            crate::ViewHitTargetKind::TableHeader { column } => {
                report.table_sort_changed = true;
                return self.dispatch_view_event(
                    ViewEvent::TableSorted {
                        widget: target.widget,
                        column,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::TableRow { row } => {
                let selected = self
                    .widget_table_state(target.widget)
                    .and_then(|state| state.selected);
                report.table_selection_changed = selected != Some(row);
                report.table_invoked = true;
                let report = self.dispatch_view_event(
                    ViewEvent::TableRowSelected {
                        widget: target.widget,
                        row,
                    },
                    report,
                );
                return self.dispatch_view_event(
                    ViewEvent::TableRowInvoked {
                        widget: target.widget,
                        row,
                    },
                    report,
                );
            }
            _ => {}
        }

        #[cfg(feature = "command-palette")]
        match target.kind {
            crate::ViewHitTargetKind::CommandPaletteItem { item } => {
                report.command_palette_invoked = true;
                report.command_palette_open_changed = true;
                return self.dispatch_view_event(
                    ViewEvent::CommandPaletteInvoked {
                        widget: target.widget,
                        item,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::CommandPaletteClear => {
                report.command_palette_query_changed = true;
                report.command_palette_cleared = true;
                return self.dispatch_view_event(
                    ViewEvent::TextChanged {
                        widget: target.widget,
                        value: String::new(),
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::CommandPaletteScrim => {
                report.command_palette_open_changed = true;
                return self.dispatch_view_event(
                    ViewEvent::CommandPaletteOpenChanged {
                        widget: target.widget,
                        open: false,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::CommandPalette => return report,
            _ => {}
        }

        #[cfg(feature = "dialog")]
        match target.kind {
            crate::ViewHitTargetKind::ContentDialogButton { button } => {
                report.content_dialog_responded = true;
                return self.dispatch_view_event(
                    ViewEvent::ContentDialogResponded {
                        widget: target.widget,
                        button,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::ContentDialog
            | crate::ViewHitTargetKind::ContentDialogScrim => return report,
            _ => {}
        }

        #[cfg(feature = "toast")]
        match target.kind {
            crate::ViewHitTargetKind::ToastAction => {
                let Some((state, _)) = self.widget_toast_state(target.widget) else {
                    return report;
                };
                let Some(toast) = state.toast else {
                    return report;
                };
                report.toast_responded = true;
                return self.dispatch_view_event(
                    ViewEvent::ToastResponded {
                        widget: target.widget,
                        toast,
                        response: crate::ZsToastResponse::Action,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::ToastClose => {
                let Some((state, _)) = self.widget_toast_state(target.widget) else {
                    return report;
                };
                let Some(toast) = state.toast else {
                    return report;
                };
                report.toast_responded = true;
                return self.dispatch_view_event(
                    ViewEvent::ToastResponded {
                        widget: target.widget,
                        toast,
                        response: crate::ZsToastResponse::Dismissed(
                            crate::ZsToastDismissReason::CloseButton,
                        ),
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::Toast => return report,
            _ => {}
        }

        #[cfg(feature = "info-bar")]
        match target.kind {
            crate::ViewHitTargetKind::InfoBarAction => {
                report.info_bar_event = Some(crate::ZsInfoBarEvent::Action);
                return self.dispatch_view_event(
                    ViewEvent::InfoBarInvoked {
                        widget: target.widget,
                        event: crate::ZsInfoBarEvent::Action,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::InfoBarClose => {
                report.info_bar_event = Some(crate::ZsInfoBarEvent::Close);
                return self.dispatch_view_event(
                    ViewEvent::InfoBarInvoked {
                        widget: target.widget,
                        event: crate::ZsInfoBarEvent::Close,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::InfoBar => return report,
            _ => {}
        }

        #[cfg(feature = "teaching-tip")]
        match target.kind {
            crate::ViewHitTargetKind::TeachingTipAction => {
                report.teaching_tip_response = Some(crate::ZsTeachingTipResponse::Action);
                return self.dispatch_view_event(
                    ViewEvent::TeachingTipResponded {
                        widget: target.widget,
                        response: crate::ZsTeachingTipResponse::Action,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::TeachingTipClose => {
                let response = crate::ZsTeachingTipResponse::Dismissed(
                    crate::ZsTeachingTipDismissReason::CloseButton,
                );
                report.teaching_tip_response = Some(response);
                return self.dispatch_view_event(
                    ViewEvent::TeachingTipResponded {
                        widget: target.widget,
                        response,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::TeachingTip => return report,
            _ => {}
        }

        #[cfg(feature = "breadcrumb")]
        match target.kind {
            crate::ViewHitTargetKind::BreadcrumbOverflow => {
                let expanded = self
                    .widget_breadcrumb_state(target.widget)
                    .map_or(true, |state| !state.overflow_open);
                report.breadcrumb_expanded_changed = true;
                return self.dispatch_view_event(
                    ViewEvent::BreadcrumbExpandedChanged {
                        widget: target.widget,
                        expanded,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::BreadcrumbItem { item }
            | crate::ViewHitTargetKind::BreadcrumbOverflowItem { item } => {
                report.breadcrumb_selection = Some(item);
                report.breadcrumb_expanded_changed = self
                    .widget_breadcrumb_state(target.widget)
                    .is_some_and(|state| state.overflow_open);
                return self.dispatch_view_event(
                    ViewEvent::BreadcrumbSelected {
                        widget: target.widget,
                        item,
                    },
                    report,
                );
            }
            crate::ViewHitTargetKind::BreadcrumbBar => return report,
            _ => {}
        }

        let event = self.activation_event(target);

        #[cfg(feature = "radio")]
        if target.kind == crate::ViewHitTargetKind::RadioButton {
            report.radio_selection_changed = true;
        }
        #[cfg(feature = "auto-suggest")]
        match target.kind {
            crate::ViewHitTargetKind::AutoSuggestSuggestion { .. }
            | crate::ViewHitTargetKind::AutoSuggestSearch => {
                report.auto_suggest_submitted = true;
                report.auto_suggest_expanded_changed = self
                    .widget_auto_suggest_state(target.widget)
                    .is_some_and(|state| state.expanded);
            }
            crate::ViewHitTargetKind::AutoSuggestClear => {
                report.auto_suggest_cleared = true;
                report.auto_suggest_expanded_changed = self
                    .widget_auto_suggest_state(target.widget)
                    .is_some_and(|state| state.expanded);
            }
            _ => {}
        }
        #[cfg(feature = "combo")]
        match target.kind {
            crate::ViewHitTargetKind::ComboBox => report.combo_expanded_changed = true,
            crate::ViewHitTargetKind::ComboBoxOption { .. } => {
                report.combo_selection_changed = true;
                report.combo_expanded_changed = self
                    .widget_combo_state(target.widget)
                    .is_some_and(|(_, _, expanded)| expanded);
            }
            _ => {}
        }
        #[cfg(feature = "color-picker")]
        if target.kind == crate::ViewHitTargetKind::ColorPicker {
            report.color_picker_expanded_changed = true;
        }
        #[cfg(feature = "tabs")]
        if matches!(target.kind, crate::ViewHitTargetKind::Tab { .. }) {
            report.tab_selection_changed = self
                .widget_tab_header_state(target.widget)
                .is_some_and(|state| !state.selected);
        }

        self.dispatch_view_event(event, report)
    }

    pub(crate) fn cancel_pointer_drag(&mut self) -> NativeViewInputDispatchReport {
        #[cfg(feature = "canvas")]
        let canvas_pointer = self.canvas_pointer.take();
        let had_drag = self.text_drag.take().is_some();
        #[cfg(feature = "resize")]
        let had_drag = had_drag | self.resize_drag.take().is_some();
        #[cfg(feature = "canvas")]
        let had_drag = had_drag | canvas_pointer.is_some();
        #[cfg(feature = "password-box")]
        let had_drag = had_drag | self.password_peek.take().is_some();
        #[cfg(feature = "slider")]
        let had_drag = had_drag | self.slider_drag.take().is_some();
        #[cfg(feature = "scroll")]
        let had_drag = had_drag | self.scrollbar_drag.take().is_some();
        #[cfg(feature = "virtual-list")]
        let had_drag = had_drag | self.items_repeater_scrollbar_drag.take().is_some();
        #[cfg(feature = "color-picker")]
        let had_drag = had_drag | self.color_picker_drag.take().is_some();
        let mut report = NativeViewInputDispatchReport {
            handled: had_drag,
            hit_target_count: self.hit_target_count(),
            focused_widget: self.focused_widget.map(|widget| widget.0),
            text_drag_active: false,
            #[cfg(feature = "canvas")]
            canvas_pointer_event_count: usize::from(canvas_pointer.is_some()),
            #[cfg(feature = "canvas")]
            canvas_pointer_drag_active: false,
            #[cfg(feature = "canvas")]
            canvas_pointer_button: canvas_pointer.map(|capture| capture.button),
            #[cfg(feature = "slider")]
            slider_drag_active: false,
            #[cfg(feature = "scroll")]
            scrollbar_drag_active: false,
            #[cfg(feature = "virtual-list")]
            items_repeater_scrollbar_drag_active: false,
            #[cfg(feature = "color-picker")]
            color_picker_drag_active: false,
            ..NativeViewInputDispatchReport::default()
        };
        #[cfg(any(
            feature = "auto-suggest",
            feature = "button",
            feature = "breadcrumb",
            feature = "color-picker",
            feature = "command-palette",
            feature = "date-picker",
            feature = "dialog",
            feature = "grid-view",
            feature = "info-bar",
            feature = "teaching-tip",
            feature = "password-box",
            feature = "tabs",
            feature = "time-picker",
            feature = "toast",
            feature = "toggle-button",
            feature = "table",
            feature = "tree"
        ))]
        self.update_pointer_visual_state(self.pointer_hover, None, &mut report);
        self.populate_text_report(&mut report);
        #[cfg(feature = "canvas")]
        if let Some(capture) = canvas_pointer {
            let bounds = self
                .current_interaction_plan()
                .and_then(|plan| plan.hit_target_for_widget(capture.widget))
                .filter(|target| target.kind == crate::ViewHitTargetKind::Canvas)
                .map(|target| target.bounds)
                .unwrap_or(capture.bounds);
            return self.dispatch_view_event(
                ViewEvent::CanvasPointer {
                    event: crate::canvas::zs_canvas_pointer_event(
                        capture.widget,
                        bounds,
                        capture.last_point,
                        self.dpi,
                        crate::ZsCanvasPointerPhase::Cancelled,
                        capture.button,
                        ZsPointerModifiers::default(),
                    ),
                },
                report,
            );
        }
        report
    }

    pub(crate) fn dispatch_pointer_leave(&mut self) -> NativeViewInputDispatchReport {
        #[cfg(feature = "password-box")]
        let had_password_peek = self.password_peek.take().is_some();
        #[allow(unused_mut)]
        let mut report = NativeViewInputDispatchReport {
            #[cfg(feature = "password-box")]
            handled: had_password_peek,
            hit_target_count: self.hit_target_count(),
            focused_widget: self.focused_widget.map(|widget| widget.0),
            ..NativeViewInputDispatchReport::default()
        };
        #[cfg(feature = "canvas")]
        {
            report = self.sync_canvas_hover(None, report);
        }
        #[cfg(feature = "tooltip")]
        if self.tooltip.dismiss() {
            report.handled = true;
            report.redraw_plan = self.current_composed_draw_plan();
        }
        #[cfg(any(
            feature = "auto-suggest",
            feature = "button",
            feature = "breadcrumb",
            feature = "color-picker",
            feature = "command-palette",
            feature = "date-picker",
            feature = "dialog",
            feature = "grid-view",
            feature = "info-bar",
            feature = "teaching-tip",
            feature = "password-box",
            feature = "tabs",
            feature = "time-picker",
            feature = "toast",
            feature = "toggle-button",
            feature = "table",
            feature = "tree"
        ))]
        {
            self.update_pointer_visual_state(None, None, &mut report);
            report
        }
        #[cfg(not(any(
            feature = "auto-suggest",
            feature = "button",
            feature = "breadcrumb",
            feature = "color-picker",
            feature = "command-palette",
            feature = "date-picker",
            feature = "dialog",
            feature = "grid-view",
            feature = "info-bar",
            feature = "teaching-tip",
            feature = "password-box",
            feature = "tabs",
            feature = "time-picker",
            feature = "toast",
            feature = "toggle-button",
            feature = "table",
            feature = "tree"
        )))]
        {
            report
        }
    }

    /// Sends `CanvasHover` when the hover-aware Canvas region under `point`
    /// changes; `None` means the pointer left the window.
    #[cfg(feature = "canvas")]
    fn sync_canvas_hover(
        &mut self,
        point: Option<Point>,
        mut report: NativeViewInputDispatchReport,
    ) -> NativeViewInputDispatchReport {
        let next = point.and_then(|point| {
            let target = self.current_interaction_plan()?.hit_target_at(point)?;
            if target.kind != crate::ViewHitTargetKind::Canvas {
                return None;
            }
            let region = self
                .live_view
                .as_ref()?
                .canvas_hover_region(target.widget, point)?;
            Some((target.widget, region))
        });
        let previous = self.canvas_hover;
        if previous == next {
            return report;
        }
        self.canvas_hover = next;
        if let Some((widget, _)) = previous {
            if next.map(|(next_widget, _)| next_widget) != Some(widget) {
                report.handled = true;
                report = self.dispatch_view_event(
                    ViewEvent::CanvasHover {
                        widget,
                        region: None,
                    },
                    report,
                );
            }
        }
        if let Some((widget, region)) = next {
            report.handled = true;
            report = self.dispatch_view_event(ViewEvent::CanvasHover { widget, region }, report);
        }
        report
    }

    /// Dispatches an application shortcut. Unbound accelerators, and editing
    /// chords while a text input has focus, return an unhandled report so the
    /// host can continue with ordinary key handling.
    #[cfg(feature = "shortcuts")]
    pub(crate) fn dispatch_shortcut(
        &mut self,
        accelerator: crate::ZsAccelerator,
    ) -> NativeViewInputDispatchReport {
        let report = NativeViewInputDispatchReport {
            hit_target_count: self.hit_target_count(),
            focused_widget: self.focused_widget.map(|widget| widget.0),
            ..NativeViewInputDispatchReport::default()
        };
        let bound = self
            .live_view
            .as_ref()
            .is_some_and(|runtime| runtime.has_shortcut(accelerator))
            || self
                .ui_command_view
                .as_ref()
                .is_some_and(|view| view.shortcut_message(accelerator).is_some());
        if !bound {
            return report;
        }
        let text_focus = self
            .focused_widget
            .and_then(|widget| {
                self.current_interaction_plan()
                    .and_then(|plan| plan.focus_target_for_widget(widget))
            })
            .is_some_and(|target| self.target_accepts_text_input(target));
        if text_focus && native_shortcut_yields_to_text_input(accelerator) {
            return report;
        }
        let mut report = report;
        report.handled = true;
        self.dispatch_view_event(ViewEvent::Shortcut { accelerator }, report)
    }

    pub(crate) fn dispatch_key(&mut self, key: NativeViewKey) -> NativeViewInputDispatchReport {
        self.dispatch_key_with_modifiers(key, false, false)
    }

    pub(crate) fn dispatch_key_with_shift(
        &mut self,
        key: NativeViewKey,
        shift: bool,
    ) -> NativeViewInputDispatchReport {
        self.dispatch_key_with_modifiers(key, shift, false)
    }

    pub(crate) fn dispatch_key_with_modifiers(
        &mut self,
        key: NativeViewKey,
        shift: bool,
        control: bool,
    ) -> NativeViewInputDispatchReport {
        #[cfg(not(any(feature = "radio", feature = "tabs", feature = "textbox")))]
        let _ = control;
        let mut report = NativeViewInputDispatchReport {
            hit_target_count: self.hit_target_count(),
            focused_widget: self.focused_widget.map(|widget| widget.0),
            ..NativeViewInputDispatchReport::default()
        };
        if self.focused_widget.is_some() || key == NativeViewKey::Tab {
            self.set_focus_outline_visible(true, &mut report);
        }
        #[cfg(feature = "textbox")]
        {
            self.submit_return_pending = false;
            if key == NativeViewKey::Enter && !shift && !control {
                if let Some(widget) = self.focused_widget.filter(|widget| {
                    self.widget_text_submits(*widget)
                        && self
                            .current_interaction_plan()
                            .and_then(|plan| plan.focus_target_for_widget(*widget))
                            .is_some_and(|target| {
                                matches!(
                                    target.kind,
                                    crate::ViewHitTargetKind::Textbox
                                        | crate::ViewHitTargetKind::TextEditor
                                )
                            })
                }) {
                    let value = self.widget_text_value(widget).unwrap_or_default();
                    self.submit_return_pending = true;
                    report.handled = true;
                    return self
                        .dispatch_view_event(ViewEvent::TextSubmitted { widget, value }, report);
                }
            }
        }
        #[cfg(feature = "tooltip")]
        if self.tooltip.dismiss() {
            report.handled = true;
            report.redraw_plan = self.current_composed_draw_plan();
        }
        let Some(interaction_plan) = self.current_interaction_plan() else {
            return report;
        };
        #[cfg(feature = "resize")]
        if key == NativeViewKey::Escape && self.resize_drag.is_some() {
            return self.cancel_resize_with_restore(report);
        }
        #[cfg(feature = "label")]
        if key == NativeViewKey::Escape {
            if let Some(target) = interaction_plan
                .hit_targets
                .iter()
                .rev()
                .find(|target| target.kind == crate::ViewHitTargetKind::NavigationViewScrim)
            {
                report.handled = true;
                return self.dispatch_view_event(
                    ViewEvent::Click {
                        widget: target.widget,
                    },
                    report,
                );
            }
        }
        #[cfg(feature = "split-view")]
        if key == NativeViewKey::Escape {
            if let Some(target) = interaction_plan
                .hit_targets
                .iter()
                .rev()
                .copied()
                .find(|target| target.kind == crate::ViewHitTargetKind::SplitViewScrim)
            {
                report.handled = true;
                return self.dispatch_view_event(
                    ViewEvent::SplitViewOpenChanged {
                        widget: target.widget,
                        open: false,
                    },
                    report,
                );
            }
        }
        #[cfg(feature = "flyout")]
        if key == NativeViewKey::Escape {
            if let Some(target) = interaction_plan
                .hit_targets
                .iter()
                .rev()
                .copied()
                .find(|target| target.kind == crate::ViewHitTargetKind::Flyout)
            {
                report.handled = true;
                return self.dispatch_view_event(
                    ViewEvent::FlyoutDismissed {
                        widget: target.widget,
                        reason: crate::ZsFlyoutDismissReason::EscapeKey,
                    },
                    report,
                );
            }
        }
        #[cfg(feature = "toast")]
        if let Some(toast_target) = interaction_plan
            .hit_targets
            .iter()
            .rev()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::Toast)
        {
            let Some((state, spec)) = self.widget_toast_state(toast_target.widget) else {
                return report;
            };
            let Some(toast) = state.toast else {
                return report;
            };
            if key == NativeViewKey::Escape {
                report.handled = true;
                report.toast_responded = true;
                return self.dispatch_view_event(
                    ViewEvent::ToastResponded {
                        widget: toast_target.widget,
                        toast,
                        response: crate::ZsToastResponse::Dismissed(
                            crate::ZsToastDismissReason::EscapeKey,
                        ),
                    },
                    report,
                );
            }
            if self.focused_widget == Some(toast_target.widget) {
                let focus_offset = match key {
                    NativeViewKey::Left => Some(-1),
                    NativeViewKey::Right => Some(1),
                    _ => None,
                };
                if let Some(offset) = focus_offset {
                    let next = spec.relative_control(state.focused_control, offset);
                    report.handled = true;
                    report.toast_focus_changed = next != state.focused_control;
                    return self.dispatch_view_event(
                        ViewEvent::ToastFocused {
                            widget: toast_target.widget,
                            toast,
                            control: next,
                        },
                        report,
                    );
                }
                if matches!(key, NativeViewKey::Enter | NativeViewKey::Space) {
                    let response = match state.focused_control {
                        crate::ZsToastControl::Action if spec.action_label().is_some() => {
                            crate::ZsToastResponse::Action
                        }
                        _ => crate::ZsToastResponse::Dismissed(
                            crate::ZsToastDismissReason::CloseButton,
                        ),
                    };
                    report.handled = true;
                    report.toast_responded = true;
                    return self.dispatch_view_event(
                        ViewEvent::ToastResponded {
                            widget: toast_target.widget,
                            toast,
                            response,
                        },
                        report,
                    );
                }
            }
        }
        #[cfg(feature = "teaching-tip")]
        if let Some(tip_target) = interaction_plan
            .hit_targets
            .iter()
            .rev()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::TeachingTip)
        {
            let Some((state, spec)) = self.widget_teaching_tip_state(tip_target.widget) else {
                return report;
            };
            if key == NativeViewKey::Escape {
                let response = crate::ZsTeachingTipResponse::Dismissed(
                    crate::ZsTeachingTipDismissReason::EscapeKey,
                );
                report.handled = true;
                report.teaching_tip_response = Some(response);
                return self.dispatch_view_event(
                    ViewEvent::TeachingTipResponded {
                        widget: tip_target.widget,
                        response,
                    },
                    report,
                );
            }
            if self.focused_widget == Some(tip_target.widget) {
                let focus_offset = match key {
                    NativeViewKey::Left => Some(-1),
                    NativeViewKey::Right => Some(1),
                    _ => None,
                };
                if let Some(offset) = focus_offset {
                    let next = spec.relative_control(state.focused_control, offset);
                    report.handled = true;
                    report.teaching_tip_focus_changed = next != state.focused_control;
                    return self.dispatch_view_event(
                        ViewEvent::TeachingTipFocused {
                            widget: tip_target.widget,
                            control: next,
                        },
                        report,
                    );
                }
                if matches!(key, NativeViewKey::Enter | NativeViewKey::Space) {
                    let response = match state.focused_control {
                        crate::ZsTeachingTipControl::Action if spec.action_label().is_some() => {
                            crate::ZsTeachingTipResponse::Action
                        }
                        _ => crate::ZsTeachingTipResponse::Dismissed(
                            crate::ZsTeachingTipDismissReason::CloseButton,
                        ),
                    };
                    report.handled = true;
                    report.teaching_tip_response = Some(response);
                    return self.dispatch_view_event(
                        ViewEvent::TeachingTipResponded {
                            widget: tip_target.widget,
                            response,
                        },
                        report,
                    );
                }
            }
        }
        #[cfg(feature = "info-bar")]
        if let Some(widget) = self.focused_widget {
            if let Some((state, spec)) = self.widget_info_bar_state(widget) {
                if key == NativeViewKey::Escape && spec.is_closable() {
                    report.handled = true;
                    report.info_bar_event = Some(crate::ZsInfoBarEvent::Close);
                    return self.dispatch_view_event(
                        ViewEvent::InfoBarInvoked {
                            widget,
                            event: crate::ZsInfoBarEvent::Close,
                        },
                        report,
                    );
                }
                if let Some(current) = state.focused_control {
                    let focus_offset = match key {
                        NativeViewKey::Left => Some(-1),
                        NativeViewKey::Right => Some(1),
                        _ => None,
                    };
                    if let Some(offset) = focus_offset {
                        let next = spec.relative_control(current, offset);
                        report.handled = true;
                        report.info_bar_focus_changed = next != current;
                        return self.dispatch_view_event(
                            ViewEvent::InfoBarFocused {
                                widget,
                                control: next,
                            },
                            report,
                        );
                    }
                    if matches!(key, NativeViewKey::Enter | NativeViewKey::Space) {
                        let event = match current {
                            crate::ZsInfoBarControl::Action => crate::ZsInfoBarEvent::Action,
                            crate::ZsInfoBarControl::Close => crate::ZsInfoBarEvent::Close,
                        };
                        if spec.has_control(current) {
                            report.handled = true;
                            report.info_bar_event = Some(event);
                            return self.dispatch_view_event(
                                ViewEvent::InfoBarInvoked { widget, event },
                                report,
                            );
                        }
                    }
                }
            }
        }
        #[cfg(feature = "breadcrumb")]
        if let Some(widget) = self.focused_widget {
            if let Some(state) = self.widget_breadcrumb_state(widget) {
                let mut visible = interaction_plan
                    .hit_targets
                    .iter()
                    .filter_map(|target| match target.kind {
                        crate::ViewHitTargetKind::BreadcrumbOverflow if target.widget == widget => {
                            Some((target.bounds.x, crate::ZsBreadcrumbFocusTarget::Overflow))
                        }
                        crate::ViewHitTargetKind::BreadcrumbItem { item }
                            if target.widget == widget =>
                        {
                            Some((target.bounds.x, crate::ZsBreadcrumbFocusTarget::Item(item)))
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                visible.sort_by_key(|(x, _)| *x);
                let visible = visible
                    .into_iter()
                    .map(|(_, target)| target)
                    .collect::<Vec<_>>();
                let mut hidden = interaction_plan
                    .hit_targets
                    .iter()
                    .filter_map(|target| match target.kind {
                        crate::ViewHitTargetKind::BreadcrumbOverflowItem { item }
                            if target.widget == widget =>
                        {
                            Some((target.bounds.y, crate::ZsBreadcrumbFocusTarget::Item(item)))
                        }
                        _ => None,
                    })
                    .collect::<Vec<_>>();
                hidden.sort_by_key(|(y, _)| *y);
                let hidden = hidden
                    .into_iter()
                    .map(|(_, target)| target)
                    .collect::<Vec<_>>();

                if key == NativeViewKey::Escape && state.overflow_open {
                    report.handled = true;
                    report.breadcrumb_expanded_changed = true;
                    return self.dispatch_view_event(
                        ViewEvent::BreadcrumbExpandedChanged {
                            widget,
                            expanded: false,
                        },
                        report,
                    );
                }

                let focus_list = if state.overflow_open
                    && matches!(key, NativeViewKey::Up | NativeViewKey::Down)
                    && !hidden.is_empty()
                {
                    &hidden
                } else {
                    &visible
                };
                let focus_offset = match key {
                    NativeViewKey::Left | NativeViewKey::Up => Some(-1),
                    NativeViewKey::Right | NativeViewKey::Down => Some(1),
                    NativeViewKey::Home => Some(isize::MIN),
                    NativeViewKey::End => Some(isize::MAX),
                    _ => None,
                };
                if let Some(offset) = focus_offset.filter(|_| !focus_list.is_empty()) {
                    let current_index = state.focused.and_then(|current| {
                        focus_list.iter().position(|target| *target == current)
                    });
                    let next_index = if offset == isize::MIN {
                        0
                    } else if offset == isize::MAX {
                        focus_list.len() - 1
                    } else {
                        match current_index {
                            Some(index) => (index as isize + offset)
                                .clamp(0, focus_list.len().saturating_sub(1) as isize)
                                as usize,
                            None if offset < 0 => focus_list.len() - 1,
                            None => 0,
                        }
                    };
                    let next = focus_list[next_index];
                    report.handled = true;
                    report.breadcrumb_focus_changed = state.focused != Some(next);
                    return self.dispatch_view_event(
                        ViewEvent::BreadcrumbFocused {
                            widget,
                            target: next,
                        },
                        report,
                    );
                }
                if matches!(key, NativeViewKey::Enter | NativeViewKey::Space) {
                    let active = state
                        .focused
                        .or_else(|| visible.first().copied())
                        .or_else(|| state.current().map(crate::ZsBreadcrumbFocusTarget::Item));
                    match active {
                        Some(crate::ZsBreadcrumbFocusTarget::Overflow) => {
                            report.handled = true;
                            report.breadcrumb_expanded_changed = true;
                            return self.dispatch_view_event(
                                ViewEvent::BreadcrumbExpandedChanged {
                                    widget,
                                    expanded: !state.overflow_open,
                                },
                                report,
                            );
                        }
                        Some(crate::ZsBreadcrumbFocusTarget::Item(item)) => {
                            report.handled = true;
                            report.breadcrumb_selection = Some(item);
                            report.breadcrumb_expanded_changed = state.overflow_open;
                            return self.dispatch_view_event(
                                ViewEvent::BreadcrumbSelected { widget, item },
                                report,
                            );
                        }
                        None => {}
                    }
                }
            }
        }
        #[cfg(feature = "menu-flyout")]
        if let Some(menu_target) = interaction_plan
            .hit_targets
            .iter()
            .rev()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::MenuFlyout)
        {
            if self.focused_widget != Some(menu_target.widget) {
                self.focus_target(menu_target, &mut report);
            }
            let Some((state, menu)) = self.widget_menu_flyout_state(menu_target.widget) else {
                return report;
            };
            if !state.open {
                return report;
            }
            self.menu_flyout_hover.cancel();
            let next = match key {
                NativeViewKey::Up => state.relative_highlight(&menu, -1),
                NativeViewKey::Down => state.relative_highlight(&menu, 1),
                NativeViewKey::Home => state.first_enabled(&menu),
                NativeViewKey::End => state.last_enabled(&menu),
                _ => None,
            };
            if let Some(path) = next {
                report.handled = true;
                report.menu_flyout_highlight_changed = state.highlighted != Some(path);
                if report.menu_flyout_highlight_changed {
                    return self.dispatch_view_event(
                        ViewEvent::MenuFlyoutHighlighted {
                            widget: menu_target.widget,
                            path,
                        },
                        report,
                    );
                }
                return report;
            }
            let active = state.highlighted.or_else(|| state.first_enabled(&menu));
            match key {
                NativeViewKey::Right | NativeViewKey::Enter | NativeViewKey::Space => {
                    if let Some(path) = active {
                        if crate::menu_flyout::menu_flyout_submenu(&menu, path).is_some() {
                            report.handled = true;
                            report.menu_flyout_submenu_changed = true;
                            return self.dispatch_view_event(
                                ViewEvent::MenuFlyoutSubmenuChanged {
                                    widget: menu_target.widget,
                                    submenu: Some(path),
                                },
                                report,
                            );
                        }
                        if matches!(key, NativeViewKey::Enter | NativeViewKey::Space)
                            && crate::menu_flyout::menu_flyout_command(&menu, path).is_some()
                        {
                            report.handled = true;
                            report.menu_flyout_invoked = true;
                            report.menu_flyout_open_changed = true;
                            return self.dispatch_view_event(
                                ViewEvent::MenuFlyoutInvoked {
                                    widget: menu_target.widget,
                                    path,
                                },
                                report,
                            );
                        }
                    }
                }
                NativeViewKey::Left if !state.open_submenus.is_empty() => {
                    report.handled = true;
                    report.menu_flyout_submenu_changed = true;
                    return self.dispatch_view_event(
                        ViewEvent::MenuFlyoutSubmenuChanged {
                            widget: menu_target.widget,
                            submenu: state
                                .open_submenus
                                .len()
                                .checked_sub(2)
                                .and_then(|index| state.open_submenus.get(index))
                                .copied(),
                        },
                        report,
                    );
                }
                NativeViewKey::Escape => {
                    report.handled = true;
                    if !state.open_submenus.is_empty() {
                        report.menu_flyout_submenu_changed = true;
                        return self.dispatch_view_event(
                            ViewEvent::MenuFlyoutSubmenuChanged {
                                widget: menu_target.widget,
                                submenu: state
                                    .open_submenus
                                    .len()
                                    .checked_sub(2)
                                    .and_then(|index| state.open_submenus.get(index))
                                    .copied(),
                            },
                            report,
                        );
                    }
                    report.menu_flyout_open_changed = true;
                    return self.dispatch_view_event(
                        ViewEvent::MenuFlyoutOpenChanged {
                            widget: menu_target.widget,
                            open: false,
                        },
                        report,
                    );
                }
                NativeViewKey::Tab => {
                    report.handled = true;
                    return report;
                }
                _ => {}
            }
        }

        #[cfg(feature = "command-palette")]
        if let Some(palette_target) = interaction_plan
            .hit_targets
            .iter()
            .rev()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::CommandPalette)
        {
            if self.focused_widget != Some(palette_target.widget) {
                self.focus_target(palette_target, &mut report);
            }
            let Some(state) = self.widget_command_palette_state(palette_target.widget) else {
                return report;
            };
            if !state.open {
                return report;
            }
            let next = match key {
                NativeViewKey::Up => state.relative_highlight(-1),
                NativeViewKey::Down => state.relative_highlight(1),
                NativeViewKey::Home => state.first_enabled(),
                NativeViewKey::End => state.last_enabled(),
                _ => None,
            };
            if let Some(item) = next {
                report.handled = true;
                report.command_palette_highlight_changed = state.highlighted != Some(item);
                if report.command_palette_highlight_changed {
                    return self.dispatch_view_event(
                        ViewEvent::CommandPaletteHighlighted {
                            widget: palette_target.widget,
                            item,
                        },
                        report,
                    );
                }
                return report;
            }
            match key {
                NativeViewKey::Enter => {
                    if let Some(item) = state.highlighted.or_else(|| state.first_enabled()) {
                        report.handled = true;
                        report.command_palette_invoked = true;
                        report.command_palette_open_changed = true;
                        return self.dispatch_view_event(
                            ViewEvent::CommandPaletteInvoked {
                                widget: palette_target.widget,
                                item,
                            },
                            report,
                        );
                    }
                }
                NativeViewKey::Escape => {
                    report.handled = true;
                    report.command_palette_open_changed = true;
                    return self.dispatch_view_event(
                        ViewEvent::CommandPaletteOpenChanged {
                            widget: palette_target.widget,
                            open: false,
                        },
                        report,
                    );
                }
                NativeViewKey::Tab => {
                    report.handled = true;
                    return report;
                }
                _ => {}
            }
        }

        #[cfg(feature = "dialog")]
        if let Some(dialog_target) = interaction_plan
            .hit_targets
            .iter()
            .rev()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::ContentDialog)
        {
            if self.focused_widget != Some(dialog_target.widget) {
                self.focus_target(dialog_target, &mut report);
            }
            let Some((state, spec)) = self.widget_content_dialog_state(dialog_target.widget) else {
                return report;
            };
            if !state.open {
                return report;
            }
            let focus_offset = match key {
                NativeViewKey::Tab => Some(if shift { -1 } else { 1 }),
                NativeViewKey::Left => Some(-1),
                NativeViewKey::Right => Some(1),
                _ => None,
            };
            if let Some(offset) = focus_offset {
                let button = crate::platform_component_profile::PlatformComponentProfile::current()
                    .dialog
                    .relative_button(&spec, state.focused_button, offset);
                report.handled = true;
                report.content_dialog_focus_changed = button != state.focused_button;
                return self.dispatch_view_event(
                    ViewEvent::ContentDialogFocused {
                        widget: dialog_target.widget,
                        button,
                    },
                    report,
                );
            }
            let response = match key {
                NativeViewKey::Escape => Some(crate::ZsContentDialogButton::Close),
                NativeViewKey::Enter | NativeViewKey::Space => Some(state.focused_button),
                _ => None,
            };
            if let Some(button) = response.filter(|button| spec.has_button(*button)) {
                report.handled = true;
                report.content_dialog_responded = true;
                return self.dispatch_view_event(
                    ViewEvent::ContentDialogResponded {
                        widget: dialog_target.widget,
                        button,
                    },
                    report,
                );
            }
            return report;
        }
        if key == NativeViewKey::Tab && !control {
            let offset = if shift { -1 } else { 1 };
            if let Some(target) =
                interaction_plan.next_focus_target_where(self.focused_widget, offset, |target| {
                    self.widget_accepts_tab_focus(target)
                })
            {
                report.handled = true;
                report = self.dismiss_popup_overlays_except(Some(target.widget), report);
                self.focus_target(target, &mut report);
                #[cfg(feature = "tooltip")]
                self.show_keyboard_tooltip(target.widget, &mut report);
            }
            return report;
        }

        let Some(widget) = self.focused_widget else {
            return report;
        };

        #[cfg(feature = "tabs")]
        let tab_cycle_offset =
            native_tab_cycle_offset(crate::ZsTabPlatformStyle::current(), key, shift, control);
        #[cfg(feature = "tabs")]
        if let Some(offset) = tab_cycle_offset {
            let Some((tab_view, tab)) = self.widget_tab_cycle_target(widget, offset) else {
                return report;
            };
            report.handled = true;
            report.tab_selection_changed = true;
            report.tab_keyboard_selection_changed = true;
            if let Some(target) =
                interaction_plan.hit_target_for_widget(tab.header_widget_id(tab_view))
            {
                self.focus_target(target, &mut report);
                #[cfg(feature = "tooltip")]
                self.show_keyboard_tooltip(target.widget, &mut report);
            }
            return self.dispatch_view_event(
                ViewEvent::TabSelected {
                    widget: tab_view,
                    tab,
                },
                report,
            );
        }

        let Some(target) = interaction_plan.hit_target_for_widget(widget) else {
            self.focused_widget = None;
            self.text_edit = None;
            self.text_drag = None;
            #[cfg(feature = "combo")]
            self.combo_type_ahead.reset();
            #[cfg(feature = "slider")]
            {
                self.slider_drag = None;
            }
            #[cfg(feature = "color-picker")]
            {
                self.color_picker_drag = None;
            }
            report.focused_widget = None;
            return report;
        };

        #[cfg(feature = "resize")]
        if matches!(target.kind, crate::ViewHitTargetKind::ResizeHandle(_)) {
            return self.resize_key(target, key, shift, report);
        }

        #[cfg(feature = "text-input-core")]
        if let Some(descriptor) = self.widget_editable_text_descriptor(widget) {
            let movement = match key {
                NativeViewKey::Home => Some(NativeTextMovement::Home),
                NativeViewKey::End => Some(NativeTextMovement::End),
                _ => None,
            };
            let horizontal_navigation = match key {
                NativeViewKey::Left => Some(NativeTextVisualHorizontalDirection::Left),
                NativeViewKey::Right => Some(NativeTextVisualHorizontalDirection::Right),
                _ => None,
            };
            let visual_navigation = descriptor
                .multiline
                .then(|| match key {
                    NativeViewKey::Up => Some((NativeTextVisualDirection::Up, false)),
                    NativeViewKey::Down => Some((NativeTextVisualDirection::Down, false)),
                    NativeViewKey::PageUp => Some((NativeTextVisualDirection::Up, true)),
                    NativeViewKey::PageDown => Some((NativeTextVisualDirection::Down, true)),
                    _ => None,
                })
                .flatten();
            if movement.is_some() || horizontal_navigation.is_some() || visual_navigation.is_some()
            {
                let target = native_text_visual_target(target, &interaction_plan);
                let value = self.widget_display_text_value(widget).unwrap_or_default();
                let mut state = self
                    .text_edit
                    .filter(|state| state.widget == widget)
                    .unwrap_or_else(|| NativeTextEditState::at_end(widget, &value));
                let edit = if let Some((direction, page)) = visual_navigation {
                    let (target_index, preferred_x) = if page {
                        let (target_index, preferred_x, first_visible_row) =
                            native_text_index_for_vertical_page_move_with_backend(
                                target,
                                &value,
                                state.selection.caret,
                                direction,
                                state.preferred_visual_x,
                                state.first_visible_visual_row,
                                self.widget_text_wrap(widget),
                                self.dpi,
                                &self.text_shaping,
                            );
                        state.first_visible_visual_row = first_visible_row;
                        (target_index, preferred_x)
                    } else {
                        native_text_index_for_vertical_move_with_backend(
                            target,
                            &value,
                            state.selection.caret,
                            direction,
                            state.preferred_visual_x,
                            self.widget_text_wrap(widget),
                            self.dpi,
                            &self.text_shaping,
                        )
                    };
                    state.preferred_visual_x = Some(preferred_x);
                    move_selection_to(&value, &mut state.selection, target_index, shift)
                } else if let Some(direction) = horizontal_navigation {
                    state.preferred_visual_x = None;
                    move_native_text_selection_horizontally_with_backend(
                        target,
                        &value,
                        &mut state.selection,
                        direction,
                        shift,
                        self.widget_text_wrap(widget),
                        self.dpi,
                        &self.text_shaping,
                    )
                } else {
                    state.preferred_visual_x = None;
                    move_selection(
                        &value,
                        &mut state.selection,
                        movement.expect("text movement should be present"),
                        shift,
                        descriptor.multiline,
                    )
                };
                if !visual_navigation.is_some_and(|(_, page)| page) {
                    state.first_visible_visual_row =
                        native_text_first_visible_row_for_caret_with_backend(
                            target,
                            &value,
                            state.selection.caret,
                            state.first_visible_visual_row,
                            self.widget_text_wrap(widget),
                            self.dpi,
                            &self.text_shaping,
                        );
                }
                state.horizontal_scroll_px = native_text_horizontal_scroll_for_caret_with_backend(
                    target,
                    &value,
                    state.selection.caret,
                    state.horizontal_scroll_px,
                    self.widget_text_wrap(widget),
                    self.dpi,
                    &self.text_shaping,
                );
                self.text_edit = Some(state);
                report.handled = edit.handled;
                report.text_selection_changed = edit.selection_changed;
                report.redraw_plan = self.current_composed_draw_plan();
                self.populate_text_report(&mut report);
                #[cfg(feature = "textbox")]
                if edit.selection_changed && descriptor.emits_selection_event() {
                    return self.dispatch_view_event(
                        ViewEvent::TextSelectionChanged {
                            widget,
                            selection: state.selection.into(),
                        },
                        report,
                    );
                }
                report.ime_caret_rect = self.text_input_caret_rect();
                return report;
            }
        }

        #[cfg(feature = "auto-suggest")]
        if target.kind == crate::ViewHitTargetKind::AutoSuggestBox {
            let Some(state) = self.widget_auto_suggest_state(widget) else {
                return report;
            };
            match key {
                NativeViewKey::Up | NativeViewKey::Down if !state.suggestion_ids.is_empty() => {
                    let offset = if key == NativeViewKey::Up { -1 } else { 1 };
                    let Some(suggestion) = state.next_highlight(offset) else {
                        return report;
                    };
                    report.handled = true;
                    report.auto_suggest_highlight_changed = state.highlighted != Some(suggestion);
                    report.auto_suggest_expanded_changed = !state.expanded;
                    if !state.expanded {
                        report = self.dispatch_view_event(
                            ViewEvent::AutoSuggestExpandedChanged {
                                widget,
                                expanded: true,
                            },
                            report,
                        );
                    }
                    return self.dispatch_view_event(
                        ViewEvent::AutoSuggestHighlighted { widget, suggestion },
                        report,
                    );
                }
                NativeViewKey::Enter => {
                    report.handled = true;
                    report.auto_suggest_submitted = true;
                    report.auto_suggest_expanded_changed = state.expanded;
                    return self.dispatch_view_event(
                        ViewEvent::AutoSuggestSubmitted {
                            widget,
                            suggestion: state.highlighted,
                        },
                        report,
                    );
                }
                NativeViewKey::Escape if state.expanded => {
                    report.handled = true;
                    report.auto_suggest_expanded_changed = true;
                    return self.dispatch_view_event(
                        ViewEvent::AutoSuggestExpandedChanged {
                            widget,
                            expanded: false,
                        },
                        report,
                    );
                }
                _ => {}
            }
        }

        #[cfg(feature = "tree")]
        if target.kind == crate::ViewHitTargetKind::TreeView {
            let Some(state) = self.widget_tree_view_state(widget) else {
                return report;
            };
            let select = match key {
                NativeViewKey::Up => state.relative_visible(-1),
                NativeViewKey::Down => state.relative_visible(1),
                NativeViewKey::Home => state.first_visible(),
                NativeViewKey::End => state.last_visible(),
                NativeViewKey::Space => state.selected.or_else(|| state.first_visible()),
                _ => None,
            };
            if let Some(node) = select {
                report.handled = true;
                report.tree_selection_changed = state.selected != Some(node);
                if report.tree_selection_changed {
                    return self
                        .dispatch_view_event(ViewEvent::TreeNodeSelected { widget, node }, report);
                }
                return report;
            }

            if key == NativeViewKey::Left {
                let Some(node) = state.selected.or_else(|| state.first_visible()) else {
                    return report;
                };
                let Some(row) = state.row(node) else {
                    return report;
                };
                report.handled = true;
                if row.expandable && row.expanded {
                    report.tree_expansion_changed = true;
                    return self.dispatch_view_event(
                        ViewEvent::TreeNodeExpandedChanged {
                            widget,
                            node,
                            expanded: false,
                        },
                        report,
                    );
                }
                if let Some(parent) = row.parent {
                    report.tree_selection_changed = state.selected != Some(parent);
                    return self.dispatch_view_event(
                        ViewEvent::TreeNodeSelected {
                            widget,
                            node: parent,
                        },
                        report,
                    );
                }
                return report;
            }

            if key == NativeViewKey::Right {
                let Some(node) = state.selected.or_else(|| state.first_visible()) else {
                    return report;
                };
                let Some(row) = state.row(node) else {
                    return report;
                };
                report.handled = true;
                if row.expandable && !row.expanded {
                    report.tree_expansion_changed = true;
                    return self.dispatch_view_event(
                        ViewEvent::TreeNodeExpandedChanged {
                            widget,
                            node,
                            expanded: true,
                        },
                        report,
                    );
                }
                if let Some(child) = state.first_visible_child(node) {
                    report.tree_selection_changed = state.selected != Some(child);
                    return self.dispatch_view_event(
                        ViewEvent::TreeNodeSelected {
                            widget,
                            node: child,
                        },
                        report,
                    );
                }
                return report;
            }

            if key == NativeViewKey::Enter {
                let Some(node) = state
                    .selected
                    .filter(|selected| state.row(*selected).is_some())
                else {
                    return report;
                };
                report.handled = true;
                report.tree_invoked = true;
                return self
                    .dispatch_view_event(ViewEvent::TreeNodeInvoked { widget, node }, report);
            }
        }

        #[cfg(feature = "grid-view")]
        if target.kind == crate::ViewHitTargetKind::GridView {
            let Some(state) = self.widget_grid_view_state(widget) else {
                return report;
            };
            let select = match key {
                NativeViewKey::Left => state.relative_horizontal(-1),
                NativeViewKey::Right => state.relative_horizontal(1),
                NativeViewKey::Up => state.relative_vertical(-1),
                NativeViewKey::Down => state.relative_vertical(1),
                NativeViewKey::Home => state.first(),
                NativeViewKey::End => state.last(),
                NativeViewKey::Space => state.selected.or_else(|| state.first()),
                _ => None,
            };
            if let Some(item) = select {
                report.handled = true;
                report.grid_view_selection_changed = state.selected != Some(item);
                if report.grid_view_selection_changed {
                    return self.dispatch_view_event(
                        ViewEvent::GridViewItemSelected { widget, item },
                        report,
                    );
                }
                return report;
            }
            if key == NativeViewKey::Enter {
                let Some(item) = state
                    .selected
                    .filter(|selected| state.contains(*selected))
                    .or_else(|| state.first())
                else {
                    return report;
                };
                report.handled = true;
                report.grid_view_invoked = true;
                return self
                    .dispatch_view_event(ViewEvent::GridViewItemInvoked { widget, item }, report);
            }
        }

        #[cfg(feature = "table")]
        if target.kind == crate::ViewHitTargetKind::DataGrid {
            let Some(state) = self.widget_table_state(widget) else {
                return report;
            };
            let select = match key {
                NativeViewKey::Up => state.relative_row(-1),
                NativeViewKey::Down => state.relative_row(1),
                NativeViewKey::Home => state.first_row(),
                NativeViewKey::End => state.last_row(),
                NativeViewKey::Space => state.selected.or_else(|| state.first_row()),
                _ => None,
            };
            if let Some(row) = select {
                report.handled = true;
                report.table_selection_changed = state.selected != Some(row);
                if report.table_selection_changed {
                    return self
                        .dispatch_view_event(ViewEvent::TableRowSelected { widget, row }, report);
                }
                return report;
            }
            if key == NativeViewKey::Enter {
                let Some(row) = state.selected.filter(|row| state.contains_row(*row)) else {
                    return report;
                };
                report.handled = true;
                report.table_invoked = true;
                return self
                    .dispatch_view_event(ViewEvent::TableRowInvoked { widget, row }, report);
            }
        }

        #[cfg(feature = "slider")]
        if target.kind == crate::ViewHitTargetKind::Slider {
            let delta = if shift { 10 } else { 1 };
            let Some((current, range)) = self.widget_slider_state(widget) else {
                return report;
            };
            let value = match key {
                NativeViewKey::Left | NativeViewKey::Down => {
                    Some(range.offset_steps(current, -delta))
                }
                NativeViewKey::Right | NativeViewKey::Up => {
                    Some(range.offset_steps(current, delta))
                }
                NativeViewKey::Home => Some(range.min()),
                NativeViewKey::End => Some(range.max()),
                _ => None,
            };
            if let Some(value) = value {
                report.handled = true;
                report.slider_value = Some(value);
                if (value - current).abs() <= f32::EPSILON {
                    return report;
                }
                report.slider_value_changed = true;
                return self
                    .dispatch_view_event(ViewEvent::SliderChanged { widget, value }, report);
            }
        }

        #[cfg(feature = "number-box")]
        if target.kind == crate::ViewHitTargetKind::NumberBox {
            let event = match key {
                NativeViewKey::Down => Some(ViewEvent::NumberBoxStep {
                    widget,
                    steps: -1,
                    large: shift,
                }),
                NativeViewKey::Up => Some(ViewEvent::NumberBoxStep {
                    widget,
                    steps: 1,
                    large: shift,
                }),
                NativeViewKey::PageDown => Some(ViewEvent::NumberBoxStep {
                    widget,
                    steps: -1,
                    large: true,
                }),
                NativeViewKey::PageUp => Some(ViewEvent::NumberBoxStep {
                    widget,
                    steps: 1,
                    large: true,
                }),
                NativeViewKey::Enter => Some(ViewEvent::NumberBoxCommit { widget }),
                NativeViewKey::Escape => Some(ViewEvent::NumberBoxReset { widget }),
                _ => None,
            };
            if let Some(event) = event {
                report.handled = true;
                return self.dispatch_view_event(event, report);
            }
        }

        #[cfg(feature = "combo")]
        if target.kind == crate::ViewHitTargetKind::ComboBox {
            self.combo_type_ahead.reset();
            let Some((selected, option_count, expanded)) = self.widget_combo_state(widget) else {
                return report;
            };
            let expanded_event = match key {
                NativeViewKey::Enter | NativeViewKey::Space => Some(!expanded),
                NativeViewKey::Escape if expanded => Some(false),
                _ => None,
            };
            if let Some(next_expanded) = expanded_event {
                report.handled = true;
                report.combo_expanded_changed = true;
                return self.dispatch_view_event(
                    ViewEvent::ComboBoxExpandedChanged {
                        widget,
                        expanded: next_expanded,
                    },
                    report,
                );
            }

            let next_index = match key {
                NativeViewKey::Up if option_count > 0 => {
                    Some(selected.unwrap_or(option_count).saturating_sub(1))
                }
                NativeViewKey::Down if option_count > 0 => {
                    Some(selected.map_or(0, |index| index.saturating_add(1).min(option_count - 1)))
                }
                NativeViewKey::Home if option_count > 0 => Some(0),
                NativeViewKey::End if option_count > 0 => Some(option_count - 1),
                _ => None,
            };
            if let Some(index) = next_index {
                report.handled = true;
                if selected == Some(index) {
                    return report;
                }
                report.combo_selection_changed = true;
                report.combo_keyboard_selection_changed = true;
                report.combo_expanded_changed = expanded;
                return self
                    .dispatch_view_event(ViewEvent::ComboBoxSelected { widget, index }, report);
            }
        }

        #[cfg(feature = "color-picker")]
        if target.kind == crate::ViewHitTargetKind::ColorPicker {
            let Some(state) = self.widget_color_picker_state(widget) else {
                return report;
            };
            let next_expanded = match key {
                NativeViewKey::Enter | NativeViewKey::Space => Some(!state.expanded),
                NativeViewKey::Escape if state.expanded => Some(false),
                _ => None,
            };
            if let Some(expanded) = next_expanded {
                report.handled = true;
                report.color_picker_expanded_changed = true;
                return self.dispatch_view_event(
                    ViewEvent::ColorPickerExpandedChanged { widget, expanded },
                    report,
                );
            }
            if !state.expanded {
                return report;
            }

            let next_channel = match key {
                NativeViewKey::Up => Some(state.active_channel.previous(state.alpha_enabled)),
                NativeViewKey::Down => Some(state.active_channel.next(state.alpha_enabled)),
                _ => None,
            };
            if let Some(channel) = next_channel {
                report.handled = true;
                if channel == state.active_channel {
                    return report;
                }
                report.color_picker_channel_changed = true;
                return self.dispatch_view_event(
                    ViewEvent::ColorPickerChannelChanged { widget, channel },
                    report,
                );
            }

            let current = state.channel_value(state.active_channel);
            let delta = if shift { 10_i16 } else { 1_i16 };
            let next = match key {
                NativeViewKey::Left => Some((i16::from(current) - delta).clamp(0, 255) as u8),
                NativeViewKey::Right => Some((i16::from(current) + delta).clamp(0, 255) as u8),
                NativeViewKey::Home => Some(0),
                NativeViewKey::End => Some(255),
                _ => None,
            };
            if let Some(value) = next {
                report.handled = true;
                let color = state.active_channel.with_value(state.color, value);
                report.color_picker_value = Some(color);
                if color == state.color {
                    return report;
                }
                report.color_picker_value_changed = true;
                return self.dispatch_view_event(ViewEvent::ColorChanged { widget, color }, report);
            }
        }

        #[cfg(feature = "radio")]
        if target.kind == crate::ViewHitTargetKind::RadioButton {
            let navigation = match key {
                NativeViewKey::Up => Some((crate::ViewStackDirection::Column, -1)),
                NativeViewKey::Down => Some((crate::ViewStackDirection::Column, 1)),
                NativeViewKey::Left => Some((crate::ViewStackDirection::Row, -1)),
                NativeViewKey::Right => Some((crate::ViewStackDirection::Row, 1)),
                _ => None,
            };
            if let Some((navigation, offset)) = navigation {
                let Some(next_widget) =
                    self.widget_radio_relative_widget(widget, navigation, offset)
                else {
                    return report;
                };
                report.handled = true;
                if next_widget == widget {
                    return report;
                }
                let Some(next_target) = interaction_plan.hit_target_for_widget(next_widget) else {
                    return report;
                };
                self.focus_target(next_target, &mut report);
                #[cfg(feature = "tooltip")]
                self.show_keyboard_tooltip(next_target.widget, &mut report);
                if control {
                    report.radio_keyboard_focus_only = true;
                    return report;
                }
                report.radio_selection_changed = true;
                report.radio_keyboard_selection_changed = true;
                return self.dispatch_view_event(
                    ViewEvent::RadioSelected {
                        widget: next_widget,
                    },
                    report,
                );
            }
        }

        #[cfg(feature = "tabs")]
        if matches!(target.kind, crate::ViewHitTargetKind::Tab { .. }) {
            let Some(state) = self.widget_tab_header_state(widget) else {
                return report;
            };
            let tab_profile =
                crate::platform_component_profile::PlatformComponentProfile::current().tabs;
            let next_widget = match key {
                NativeViewKey::Left => state.previous,
                NativeViewKey::Right => state.next,
                NativeViewKey::Home if tab_profile.supports_home_end_focus => Some(state.first),
                NativeViewKey::End if tab_profile.supports_home_end_focus => Some(state.last),
                _ => None,
            };
            let navigation_key = matches!(key, NativeViewKey::Left | NativeViewKey::Right)
                || (tab_profile.supports_home_end_focus
                    && matches!(key, NativeViewKey::Home | NativeViewKey::End));
            if navigation_key {
                report.handled = true;
                let Some(next_widget) = next_widget else {
                    return report;
                };
                if next_widget == widget {
                    return report;
                }
                let Some(next_target) = interaction_plan.hit_target_for_widget(next_widget) else {
                    return report;
                };
                self.focus_target(next_target, &mut report);
                #[cfg(feature = "tooltip")]
                self.show_keyboard_tooltip(next_target.widget, &mut report);
                let Some(next_state) = self.widget_tab_header_state(next_widget) else {
                    return report;
                };
                if tab_profile.arrow_selects {
                    report.tab_selection_changed = !next_state.selected;
                    report.tab_keyboard_selection_changed = !next_state.selected;
                    if !next_state.selected {
                        return self.dispatch_view_event(
                            ViewEvent::TabSelected {
                                widget: next_state.tab_view,
                                tab: next_state.tab,
                            },
                            report,
                        );
                    }
                } else {
                    report.tab_keyboard_focus_only = true;
                }
                return report;
            }
        }

        #[cfg(feature = "date-picker")]
        if target.kind == crate::ViewHitTargetKind::DatePicker {
            let Some(state) = self.widget_date_picker_state(widget) else {
                return report;
            };
            let expanded = match key {
                NativeViewKey::Enter | NativeViewKey::Space => Some(!state.expanded),
                NativeViewKey::Escape if state.expanded => Some(false),
                _ => None,
            };
            if let Some(expanded) = expanded {
                report.handled = true;
                return self.dispatch_view_event(
                    ViewEvent::DatePickerExpandedChanged { widget, expanded },
                    report,
                );
            }
            let value = match key {
                NativeViewKey::Left => Some(state.value.add_days(-1)),
                NativeViewKey::Right => Some(state.value.add_days(1)),
                NativeViewKey::Up => Some(state.value.add_days(-7)),
                NativeViewKey::Down => Some(state.value.add_days(7)),
                NativeViewKey::Home => Some(state.value.first_day_of_month()),
                NativeViewKey::End => {
                    Some(state.value.first_day_of_month().add_months(1).add_days(-1))
                }
                _ => None,
            };
            if let Some(value) = value {
                let value = value.clamp(state.minimum, state.maximum);
                report.handled = true;
                if value == state.value {
                    return report;
                }
                return self.dispatch_view_event(ViewEvent::DateChanged { widget, value }, report);
            }
        }

        #[cfg(feature = "time-picker")]
        if target.kind == crate::ViewHitTargetKind::TimePicker {
            let Some(state) = self.widget_time_picker_state(widget) else {
                return report;
            };
            let expanded = match key {
                NativeViewKey::Enter | NativeViewKey::Space => Some(!state.expanded),
                NativeViewKey::Escape if state.expanded => Some(false),
                _ => None,
            };
            if let Some(expanded) = expanded {
                report.handled = true;
                return self.dispatch_view_event(
                    ViewEvent::TimePickerExpandedChanged { widget, expanded },
                    report,
                );
            }
            let minute_step = i32::from(state.minute_increment.get());
            let value = match key {
                NativeViewKey::Left => Some(state.value.add_minutes_wrapping(-60)),
                NativeViewKey::Right => Some(state.value.add_minutes_wrapping(60)),
                NativeViewKey::Up => Some(state.value.add_minutes_wrapping(-minute_step)),
                NativeViewKey::Down => Some(state.value.add_minutes_wrapping(minute_step)),
                NativeViewKey::Home => Some(crate::ZsTime::MIDNIGHT),
                NativeViewKey::End => {
                    crate::ZsTime::new(23, 60 - state.minute_increment.get()).ok()
                }
                _ => None,
            };
            if let Some(value) = value {
                report.handled = true;
                if value == state.value {
                    return report;
                }
                return self.dispatch_view_event(ViewEvent::TimeChanged { widget, value }, report);
            }
        }

        #[cfg(feature = "list")]
        if matches!(key, NativeViewKey::Up | NativeViewKey::Down) {
            let offset = if key == NativeViewKey::Up { -1 } else { 1 };
            if let Some((next_widget, _index)) = self.widget_list_relative_widget(widget, offset) {
                let mut scrolled = false;
                for (owner, mut delta_y) in self.list_row_scroll_deltas(next_widget) {
                    // An inner scroll can rebuild or remove the outer viewport.
                    if scrolled {
                        let Some((_, fresh)) = self
                            .list_row_scroll_deltas(next_widget)
                            .into_iter()
                            .find(|(id, _)| *id == owner)
                        else {
                            continue;
                        };
                        delta_y = fresh;
                    }
                    if delta_y.0 == 0.0 {
                        continue;
                    }
                    scrolled = true;
                    report.handled = true;
                    report = self.dispatch_view_event(
                        ViewEvent::ScrollBy {
                            widget: owner,
                            delta_y,
                        },
                        report,
                    );
                }
                let next_target = if !scrolled {
                    interaction_plan.hit_target_for_widget(next_widget)
                } else {
                    self.current_interaction_plan()
                        .and_then(|p| p.hit_target_for_widget(next_widget))
                };
                if let Some(next_target) = next_target {
                    report.handled = true;
                    self.focus_target(next_target, &mut report);
                    #[cfg(feature = "tooltip")]
                    self.show_keyboard_tooltip(next_target.widget, &mut report);
                    return self.dispatch_view_event(
                        ViewEvent::Click {
                            widget: next_widget,
                        },
                        report,
                    );
                }
                if scrolled {
                    return report;
                }
            }
        }

        let activates = matches!(
            (target.kind, key),
            (
                crate::ViewHitTargetKind::Button | crate::ViewHitTargetKind::Unknown,
                NativeViewKey::Enter | NativeViewKey::Space
            ) | (
                crate::ViewHitTargetKind::Checkbox | crate::ViewHitTargetKind::Toggle,
                NativeViewKey::Space
            )
        );
        #[cfg(feature = "canvas")]
        let activates = activates
            || matches!(
                (target.kind, key),
                (
                    crate::ViewHitTargetKind::Canvas,
                    NativeViewKey::Enter | NativeViewKey::Space
                )
            );
        #[cfg(feature = "label")]
        let activates = activates
            || matches!(
                (target.kind, key),
                (
                    crate::ViewHitTargetKind::NavigationViewToggle,
                    NativeViewKey::Enter | NativeViewKey::Space
                )
            );
        #[cfg(feature = "toggle-button")]
        let activates = activates
            || matches!(
                (target.kind, key),
                (crate::ViewHitTargetKind::ToggleButton, NativeViewKey::Space)
            );
        #[cfg(feature = "radio")]
        let activates = activates
            || matches!(
                (target.kind, key),
                (crate::ViewHitTargetKind::RadioButton, NativeViewKey::Space)
            );
        #[cfg(feature = "tabs")]
        let activates = activates
            || matches!(
                (target.kind, key),
                (
                    crate::ViewHitTargetKind::Tab { .. },
                    NativeViewKey::Enter | NativeViewKey::Space
                )
            );
        if activates {
            report.handled = true;
            #[cfg(feature = "radio")]
            if target.kind == crate::ViewHitTargetKind::RadioButton {
                report.radio_selection_changed = true;
            }
            #[cfg(feature = "tabs")]
            if matches!(target.kind, crate::ViewHitTargetKind::Tab { .. }) {
                let changed = self
                    .widget_tab_header_state(target.widget)
                    .is_some_and(|state| !state.selected);
                report.tab_selection_changed = changed;
                report.tab_keyboard_selection_changed = changed;
            }
            return self.dispatch_view_event(self.activation_event(target), report);
        }
        report
    }

    pub(crate) fn dispatch_text_input(&mut self, text: &str) -> NativeViewInputDispatchReport {
        self.dispatch_text_input_at(text, std::time::Instant::now())
    }

    pub(crate) fn dispatch_text_input_at(
        &mut self,
        text: &str,
        _now: std::time::Instant,
    ) -> NativeViewInputDispatchReport {
        self.ime_preedit = None;
        let mut report = NativeViewInputDispatchReport {
            hit_target_count: self.hit_target_count(),
            focused_widget: self.focused_widget.map(|widget| widget.0),
            ..NativeViewInputDispatchReport::default()
        };
        #[cfg(feature = "textbox")]
        if std::mem::take(&mut self.submit_return_pending) && text == "\r" {
            report.handled = true;
            return report;
        }
        let Some(widget) = self.focused_widget else {
            return report;
        };
        let Some(target) = self
            .current_interaction_plan()
            .and_then(|plan| plan.focus_target_for_widget(widget))
        else {
            self.focused_widget = None;
            self.text_edit = None;
            self.text_drag = None;
            #[cfg(feature = "combo")]
            self.combo_type_ahead.reset();
            #[cfg(feature = "slider")]
            {
                self.slider_drag = None;
            }
            #[cfg(feature = "color-picker")]
            {
                self.color_picker_drag = None;
            }
            report.focused_widget = None;
            return report;
        };
        #[cfg(feature = "dialog")]
        if self
            .widget_content_dialog_state(widget)
            .is_some_and(|(state, _)| state.open)
        {
            report.handled = true;
            return report;
        }
        #[cfg(feature = "toast")]
        if self.widget_toast_state(widget).is_some() {
            report.handled = true;
            return report;
        }
        #[cfg(feature = "info-bar")]
        if self.widget_info_bar_state(widget).is_some() {
            report.handled = true;
            return report;
        }
        #[cfg(feature = "teaching-tip")]
        if self.widget_teaching_tip_state(widget).is_some() {
            report.handled = true;
            return report;
        }
        #[cfg(feature = "combo")]
        if target.kind == crate::ViewHitTargetKind::ComboBox {
            let Some(query) = self.combo_type_ahead.push_text(widget, text, _now) else {
                return report;
            };
            report.handled = true;
            let Some((selected, option_count, expanded)) = self.widget_combo_state(widget) else {
                self.combo_type_ahead.reset();
                return report;
            };
            let start_after = query.match_start_after(selected, option_count);
            let Some(index) = self.widget_combo_type_ahead_match(widget, &query.text, start_after)
            else {
                return report;
            };
            report.combo_type_ahead_matched = true;
            if selected == Some(index) {
                return report;
            }
            report.combo_selection_changed = true;
            report.combo_keyboard_selection_changed = true;
            report.combo_expanded_changed = expanded;
            return self.dispatch_view_event(ViewEvent::ComboBoxSelected { widget, index }, report);
        }
        #[cfg(feature = "text-input-core")]
        {
            let Some(descriptor) = self.widget_editable_text_descriptor(widget) else {
                return report;
            };
            let target = self
                .current_interaction_plan()
                .map(|interaction| native_text_visual_target(target, &interaction))
                .unwrap_or(target);

            #[cfg(feature = "password-box")]
            let mut value = zeroize::Zeroizing::new(if descriptor.secure {
                self.widget_password_value(widget)
                    .unwrap_or_default()
                    .as_str()
                    .to_owned()
            } else {
                self.widget_text_value(widget).unwrap_or_default()
            });
            #[cfg(not(feature = "password-box"))]
            let mut value = self.widget_text_value(widget).unwrap_or_default();
            let mut state = self
                .text_edit
                .filter(|state| state.widget == widget)
                .unwrap_or_else(|| NativeTextEditState::at_end(widget, &value));
            state.clamp(&value);
            #[cfg(all(feature = "text-input-core", feature = "password-box"))]
            let history_before = descriptor.capabilities.supports_undo().then(|| {
                (
                    zeroize::Zeroizing::new(value.as_str().to_owned()),
                    state.selection,
                    descriptor.secure,
                )
            });
            #[cfg(all(feature = "text-input-core", not(feature = "password-box")))]
            let history_before = descriptor.capabilities.supports_undo().then(|| {
                (
                    value.as_str().to_owned(),
                    state.selection,
                    descriptor.secure,
                )
            });
            let edit =
                apply_text_input(&mut value, &mut state.selection, text, descriptor.multiline);
            if !edit.handled {
                return report;
            }
            state.preferred_visual_x = None;
            state.first_visible_visual_row = native_text_first_visible_row_for_caret_with_backend(
                target,
                &value,
                state.selection.caret,
                state.first_visible_visual_row,
                self.widget_text_wrap(widget),
                self.dpi,
                &self.text_shaping,
            );
            state.horizontal_scroll_px = native_text_horizontal_scroll_for_caret_with_backend(
                target,
                &value,
                state.selection.caret,
                state.horizontal_scroll_px,
                self.widget_text_wrap(widget),
                self.dpi,
                &self.text_shaping,
            );
            report.handled = true;
            report.text_selection_changed = edit.selection_changed;
            self.text_edit = Some(state);
            #[cfg(feature = "text-input-core")]
            if edit.text_changed {
                if let Some((before_value, before_selection, secure)) = history_before {
                    self.text_history.record_text_change(
                        widget,
                        &before_value,
                        before_selection,
                        value.as_str(),
                        state.selection,
                        secure,
                    );
                }
            }
            if edit.text_changed {
                #[cfg(feature = "command-palette")]
                if target.kind == crate::ViewHitTargetKind::CommandPalette {
                    report.command_palette_query_changed = true;
                }
                #[cfg(feature = "auto-suggest")]
                if target.kind == crate::ViewHitTargetKind::AutoSuggestBox {
                    report.auto_suggest_expanded_changed = self
                        .widget_auto_suggest_state(widget)
                        .is_some_and(|state| !state.expanded);
                }
                #[cfg(feature = "password-box")]
                if descriptor.change_kind == crate::view::ViewTextEditChangeKind::PasswordChanged {
                    let mut password = crate::ZsPassword::default();
                    *password.as_string_mut() = std::mem::take(&mut *value);
                    return self.dispatch_view_event(
                        ViewEvent::PasswordChanged {
                            widget,
                            value: password,
                        },
                        report,
                    );
                }
                #[cfg(feature = "password-box")]
                let value = std::mem::take(&mut *value);
                #[cfg(feature = "textbox")]
                if descriptor.change_kind == crate::view::ViewTextEditChangeKind::TextEdited {
                    return self.dispatch_view_event(
                        ViewEvent::TextEdited {
                            widget,
                            value,
                            selection: state.selection.into(),
                        },
                        report,
                    );
                }
                self.dispatch_view_event(ViewEvent::TextChanged { widget, value }, report)
            } else {
                #[cfg(feature = "textbox")]
                if edit.selection_changed && descriptor.emits_selection_event() {
                    return self.dispatch_view_event(
                        ViewEvent::TextSelectionChanged {
                            widget,
                            selection: state.selection.into(),
                        },
                        report,
                    );
                }
                report.redraw_plan = edit
                    .selection_changed
                    .then(|| self.current_composed_draw_plan())
                    .flatten();
                self.populate_text_report(&mut report);
                report
            }
        }
        #[cfg(not(feature = "text-input-core"))]
        {
            let _ = (target, text);
            report
        }
    }

    pub(crate) fn dispatch_ime_preedit(
        &mut self,
        text: &str,
        selection: Option<(usize, usize)>,
    ) -> NativeViewInputDispatchReport {
        let mut report = NativeViewInputDispatchReport {
            hit_target_count: self.hit_target_count(),
            focused_widget: self.focused_widget.map(|widget| widget.0),
            ime_caret_rect: self.text_input_caret_rect(),
            ..NativeViewInputDispatchReport::default()
        };
        let Some(target) = self.focused_text_input_target() else {
            self.ime_preedit = None;
            return report;
        };
        if text.is_empty() {
            return self.cancel_ime_preedit();
        }

        let selection = selection.map(|(start, end)| {
            let start = snap_grapheme_index(text, start);
            let end = snap_grapheme_index(text, end);
            (start.min(end), start.max(end))
        });
        let value = self
            .widget_display_text_value(target.widget)
            .unwrap_or_default();
        let mut edit_state = self
            .text_edit
            .filter(|state| state.widget == target.widget)
            .unwrap_or_else(|| NativeTextEditState::at_end(target.widget, &value));
        edit_state.clamp(&value);
        self.text_edit = Some(edit_state);
        let replacement = self
            .ime_preedit
            .as_ref()
            .filter(|preedit| preedit.widget == target.widget)
            .map(|preedit| preedit.replacement)
            .unwrap_or(edit_state.selection);
        #[cfg(feature = "password-box")]
        let preedit_text = if target.kind == crate::ViewHitTargetKind::PasswordBox {
            NativeViewImeText::Secure(crate::ZsPassword::from(text))
        } else {
            NativeViewImeText::Plain(text.to_string())
        };
        #[cfg(not(feature = "password-box"))]
        let preedit_text = NativeViewImeText::Plain(text.to_string());
        let report_text = preedit_text.report_text();
        self.ime_preedit = Some(NativeViewImePreedit {
            widget: target.widget,
            text: preedit_text,
            selection,
            replacement,
        });
        report.handled = true;
        report.ime_preedit_text = Some(report_text);
        report.ime_selection = selection;
        report.ime_preedit_updated = true;
        report.redraw_plan = self.current_composed_draw_plan();
        report
    }

    pub(crate) fn dispatch_ime_commit(&mut self, text: &str) -> NativeViewInputDispatchReport {
        let preedit = self.ime_preedit.take();
        let had_preedit = preedit.is_some();
        if let Some(preedit) = preedit {
            let first_visible_visual_row = self
                .text_edit
                .filter(|state| state.widget == preedit.widget)
                .map(|state| state.first_visible_visual_row)
                .unwrap_or(0);
            let horizontal_scroll_px = self
                .text_edit
                .filter(|state| state.widget == preedit.widget)
                .map(|state| state.horizontal_scroll_px)
                .unwrap_or(0);
            self.text_edit = Some(NativeTextEditState {
                widget: preedit.widget,
                selection: preedit.replacement,
                preferred_visual_x: None,
                first_visible_visual_row,
                horizontal_scroll_px,
            });
        }
        let mut report = self.dispatch_text_input(text);
        if had_preedit && !report.handled {
            report.handled = true;
            report.redraw_plan = self.current_composed_draw_plan();
        }
        report.ime_preedit_text = None;
        report.ime_selection = None;
        report.ime_caret_rect = self.text_input_caret_rect();
        report.ime_committed = report.handled;
        report
    }

    pub(crate) fn cancel_ime_preedit(&mut self) -> NativeViewInputDispatchReport {
        let had_preedit = self.ime_preedit.take().is_some();
        let mut report = NativeViewInputDispatchReport {
            handled: had_preedit,
            hit_target_count: self.hit_target_count(),
            focused_widget: self.focused_widget.map(|widget| widget.0),
            ime_caret_rect: self.text_input_caret_rect(),
            redraw_plan: had_preedit
                .then(|| self.current_composed_draw_plan())
                .flatten(),
            ..NativeViewInputDispatchReport::default()
        };
        self.populate_text_report(&mut report);
        report.ime_cancelled = had_preedit;
        report
    }

    pub(crate) fn blur_focus(&mut self) -> NativeViewInputDispatchReport {
        let pointer_report = self.cancel_pointer_drag();
        let mut report = self.dismiss_popup_overlays_except(None, pointer_report);
        #[cfg(feature = "tooltip")]
        if self.tooltip.dismiss() {
            report.handled = true;
            report.redraw_plan = self.current_composed_draw_plan();
        }
        #[cfg(feature = "number-box")]
        if let Some(widget) = self.focused_widget.filter(|widget| {
            self.current_interaction_plan()
                .and_then(|plan| plan.hit_target_for_widget(*widget))
                .is_some_and(|target| target.kind == crate::ViewHitTargetKind::NumberBox)
        }) {
            report = self.dispatch_view_event(ViewEvent::NumberBoxCommit { widget }, report);
        }
        let had_focus = self.focused_widget.take().is_some();
        self.focus_outline_visible = false;
        self.text_edit = None;
        self.text_drag = None;
        #[cfg(feature = "password-box")]
        let had_password_peek = self.password_peek.take().is_some();
        #[cfg(feature = "combo")]
        self.combo_type_ahead.reset();
        #[cfg(feature = "slider")]
        {
            self.slider_drag = None;
        }
        #[cfg(feature = "color-picker")]
        {
            self.color_picker_drag = None;
        }
        let had_preedit = self.ime_preedit.take().is_some();
        #[cfg(any(
            feature = "auto-suggest",
            feature = "button",
            feature = "breadcrumb",
            feature = "date-picker",
            feature = "dialog",
            feature = "grid-view",
            feature = "info-bar",
            feature = "teaching-tip",
            feature = "password-box",
            feature = "tabs",
            feature = "time-picker",
            feature = "toast",
            feature = "toggle-button",
            feature = "table",
            feature = "tree"
        ))]
        self.update_pointer_visual_state(None, None, &mut report);
        #[cfg(feature = "password-box")]
        let had_preedit = had_preedit | had_password_peek;
        report.handled |= had_focus || had_preedit;
        report.focus_visual_changed = had_focus;
        report.hit_target_count = self.hit_target_count();
        if report.handled {
            report.redraw_plan = self.current_composed_draw_plan();
        }
        report.focused_widget = None;
        report
    }

    pub(crate) fn dispatch_pointer_scroll(
        &mut self,
        point: Point,
        delta_y: Dp,
    ) -> NativeViewInputDispatchReport {
        #[allow(unused_mut)]
        let mut report = NativeViewInputDispatchReport {
            hit_target_count: self.hit_target_count(),
            ..NativeViewInputDispatchReport::default()
        };
        #[cfg(feature = "tooltip")]
        if self.tooltip.dismiss() {
            report.handled = true;
            report.redraw_plan = self.current_composed_draw_plan();
        }
        let interaction_plan = self
            .live_view
            .as_ref()
            .map(SharedLiveViewRuntime::interaction_plan)
            .or_else(|| self.interaction_plan.clone());
        let Some(interaction_plan) = interaction_plan else {
            return report;
        };
        let Some(target) = interaction_plan.hit_target_at(point) else {
            return report;
        };

        if target.kind == crate::ViewHitTargetKind::TextEditor
            && self.focused_widget == Some(target.widget)
            && delta_y.0 != 0.0
        {
            let value = self
                .widget_display_text_value(target.widget)
                .unwrap_or_default();
            let mut state = self
                .text_edit
                .filter(|state| state.widget == target.widget)
                .unwrap_or_else(|| NativeTextEditState::at_end(target.widget, &value));
            let previous = state.first_visible_visual_row;
            state.first_visible_visual_row = native_text_scroll_visual_rows_with_backend(
                target,
                &value,
                previous,
                native_text_wheel_row_delta(delta_y),
                self.widget_text_wrap(target.widget),
                self.dpi,
                &self.text_shaping,
            );
            self.text_edit = Some(state);
            report.handled = true;
            if state.first_visible_visual_row != previous {
                report.redraw_plan = self.current_composed_draw_plan();
            }
            return report;
        }

        #[cfg(feature = "combo")]
        if matches!(target.kind, crate::ViewHitTargetKind::ComboBoxOption { .. })
            && delta_y.0 != 0.0
        {
            let Some((_, option_count, true)) = self.widget_combo_state(target.widget) else {
                return report;
            };
            let Some(visible_range) = interaction_plan.combo_visible_option_range(target.widget)
            else {
                return report;
            };
            let visible_count = visible_range.len();
            let maximum_first = option_count.saturating_sub(visible_count);
            let next_first = if delta_y.0 > 0.0 {
                visible_range.start.saturating_add(1).min(maximum_first)
            } else {
                visible_range.start.saturating_sub(1)
            };
            let mut report = report;
            report.handled = true;
            if next_first == visible_range.start {
                return report;
            }
            report.combo_scrolled = true;
            return self.dispatch_view_event(
                ViewEvent::ComboBoxScrolled {
                    widget: target.widget,
                    first_visible_index: next_first,
                },
                report,
            );
        }

        #[cfg(feature = "scroll")]
        {
            let scroll_widget = self
                .live_view
                .as_ref()
                .and_then(|runtime| runtime.widget_scroll_target(target.widget))
                .or_else(|| {
                    self.ui_command_view
                        .as_ref()
                        .and_then(|view| view.widget_scroll_target(target.widget))
                });
            if let Some(widget) = scroll_widget {
                let mut report = report;
                report.handled = true;
                return self.dispatch_view_event(ViewEvent::ScrollBy { widget, delta_y }, report);
            }
        }

        let _ = (target, delta_y);
        report
    }

    fn focus_target(
        &mut self,
        target: crate::ViewHitTarget,
        report: &mut NativeViewInputDispatchReport,
    ) {
        if self.focused_widget == Some(target.widget) {
            self.ensure_text_edit_for_target(target);
            report.focused_widget = Some(target.widget.0);
            report.ime_caret_rect = self.text_input_caret_rect();
            self.populate_text_report(report);
            return;
        }
        #[cfg(feature = "number-box")]
        if let Some(widget) = self.focused_widget.filter(|widget| {
            self.current_interaction_plan()
                .and_then(|plan| plan.hit_target_for_widget(*widget))
                .is_some_and(|current| current.kind == crate::ViewHitTargetKind::NumberBox)
        }) {
            let current_report = std::mem::take(report);
            *report =
                self.dispatch_view_event(ViewEvent::NumberBoxCommit { widget }, current_report);
        }
        self.ime_preedit = None;
        self.text_drag = None;
        #[cfg(feature = "combo")]
        self.combo_type_ahead.reset();
        #[cfg(feature = "slider")]
        {
            self.slider_drag = None;
        }
        #[cfg(feature = "color-picker")]
        {
            self.color_picker_drag = None;
        }
        self.focused_widget = Some(target.widget);
        self.ensure_text_edit_for_target(target);
        report.focused_widget = Some(target.widget.0);
        report.ime_caret_rect = self.text_input_caret_rect();
        self.populate_text_report(report);
        report.focus_visual_changed = true;
        report.redraw_plan = self.current_composed_draw_plan();
    }

    fn set_focus_outline_visible(
        &mut self,
        visible: bool,
        report: &mut NativeViewInputDispatchReport,
    ) {
        if self.focus_outline_visible == visible {
            return;
        }
        self.focus_outline_visible = visible;
        report.focus_visual_changed = true;
        report.redraw_plan = self.current_composed_draw_plan();
    }

    #[cfg(feature = "tooltip")]
    fn show_keyboard_tooltip(
        &mut self,
        widget: crate::WidgetId,
        report: &mut NativeViewInputDispatchReport,
    ) {
        let Some(interaction) = self.current_interaction_plan() else {
            return;
        };
        if self
            .tooltip
            .focus_widget(&interaction, widget, std::time::Instant::now())
        {
            report.redraw_plan = self.current_composed_draw_plan();
        }
    }

    fn focused_text_input_target(&self) -> Option<crate::ViewHitTarget> {
        #[cfg(not(feature = "text-input-core"))]
        {
            return None;
        }
        #[cfg(feature = "text-input-core")]
        let widget = self.focused_widget?;
        #[cfg(feature = "text-input-core")]
        self.current_interaction_plan()
            .and_then(|plan| plan.focus_target_for_widget(widget))
            .filter(|target| {
                self.widget_editable_text_descriptor(target.widget)
                    .is_some()
            })
    }

    pub(crate) fn target_accepts_text_input(&self, target: crate::ViewHitTarget) -> bool {
        #[cfg(feature = "text-input-core")]
        {
            return target.focus_behavior().is_tab_stop()
                && self
                    .widget_editable_text_descriptor(target.widget)
                    .is_some();
        }
        #[cfg(not(feature = "text-input-core"))]
        {
            let _ = target;
            false
        }
    }

    pub(crate) fn current_composed_draw_plan(&self) -> Option<NativeDrawPlan> {
        if self.view_suspended {
            return None;
        }
        let plan = if let Some(runtime) = &self.live_view {
            runtime.draw_plan()
        } else {
            let view = self.ui_command_view.as_ref()?;
            let elapsed = self
                .animation_epoch
                .map(|epoch| epoch.elapsed())
                .unwrap_or_default();
            let mut paint_cx = ViewPaintCx::with_animation_elapsed(self.dpi, elapsed);
            paint_cx.set_typography_scale(self.typography_scale());
            view.paint(&mut paint_cx);
            paint_cx.into_plan()
        };
        Some(self.compose_input_visuals(plan))
    }

    fn compose_input_visuals(&self, plan: NativeDrawPlan) -> NativeDrawPlan {
        let mut plan = plan;
        #[cfg(any(
            feature = "auto-suggest",
            feature = "button",
            feature = "breadcrumb",
            feature = "color-picker",
            feature = "command-palette",
            feature = "date-picker",
            feature = "dialog",
            feature = "grid-view",
            feature = "info-bar",
            feature = "teaching-tip",
            feature = "password-box",
            feature = "tabs",
            feature = "time-picker",
            feature = "toast",
            feature = "toggle-button",
            feature = "table",
            feature = "tree"
        ))]
        if let Some(interaction_plan) = self.current_interaction_plan() {
            plan.apply_appearance_states(
                self.pointer_hover.map(|key| key.0),
                self.pointer_pressed.map(|key| key.0),
                self.focused_widget,
                self.focus_outline_visible,
                self.dpi,
            );
            decorate_native_pointer_visuals(
                &mut plan,
                &interaction_plan,
                self.pointer_hover,
                self.pointer_pressed,
                self.dpi,
            );
        }
        #[cfg(feature = "password-box")]
        self.compose_password_peek(&mut plan);
        if let (Some(target), Some((value, selection))) = (
            self.focused_text_input_target(),
            self.focused_text_input_snapshot(),
        ) {
            let target = self
                .current_interaction_plan()
                .map(|interaction| native_text_visual_target(target, &interaction))
                .unwrap_or(target);
            let first_visible_row = self
                .text_edit
                .filter(|state| state.widget == target.widget)
                .map(|state| state.first_visible_visual_row)
                .unwrap_or(0);
            let horizontal_scroll_px = self
                .text_edit
                .filter(|state| state.widget == target.widget)
                .map(|state| state.horizontal_scroll_px)
                .unwrap_or(0);
            decorate_native_text_edit_visuals_in_viewport_with_backend(
                &mut plan,
                target,
                &value,
                selection,
                first_visible_row,
                horizontal_scroll_px,
                self.widget_text_wrap(target.widget),
                self.dpi,
                &self.text_shaping,
            );
        }
        let mut plan = self.compose_ime_preedit(plan);
        if let Some(interaction_plan) = self.current_interaction_plan() {
            decorate_native_focus_ring(
                &mut plan,
                &interaction_plan,
                self.focused_widget,
                self.focus_outline_visible,
                self.dpi,
            );
        }
        #[cfg(feature = "tooltip")]
        self.compose_tooltip(&mut plan);
        plan
    }

    #[cfg(feature = "tooltip")]
    fn compose_tooltip(&self, plan: &mut NativeDrawPlan) {
        let (Some(surface), Some(interaction)) = (self.surface, self.current_interaction_plan())
        else {
            return;
        };
        let Some(target) = self.tooltip.visible_target(&interaction) else {
            return;
        };
        let render = crate::zs_tooltip_render_plan(
            &target.spec,
            target.bounds,
            self.tooltip.anchor(),
            surface,
            crate::ZsTooltipPlatformStyle::current(),
            self.dpi,
        );
        let overlay = crate::zs_tooltip_native_draw_plan(&render, &target.spec);
        plan.commands.extend(overlay.commands);
    }

    pub(crate) fn transient_poll_interval_ms(&self) -> Option<u64> {
        if self.has_pending_dispatch() && !self.effect_window.is_draining() {
            return Some(1);
        }
        let live_interval = self
            .live_view
            .as_ref()
            .and_then(SharedLiveViewRuntime::background_poll_interval_ms);
        let static_interval = self
            .ui_command_view
            .as_ref()
            .and_then(ViewNode::background_poll_interval_ms);
        let interval = live_interval.into_iter().chain(static_interval).min();
        #[cfg(feature = "tooltip")]
        let interval = interval
            .into_iter()
            .chain(self.tooltip.poll_interval_ms(std::time::Instant::now()))
            .min();
        #[cfg(feature = "menu-flyout")]
        let interval = interval
            .into_iter()
            .chain(
                self.menu_flyout_hover
                    .poll_interval_ms(std::time::Instant::now()),
            )
            .min();
        #[cfg(feature = "toast")]
        let interval = interval
            .into_iter()
            .chain(self.toast.poll_interval_ms(std::time::Instant::now()))
            .min();
        interval
    }

    pub(crate) fn refresh_transient_view(&mut self) -> NativeViewInputDispatchReport {
        self.refresh_transient_view_at(std::time::Instant::now())
    }

    pub(crate) fn refresh_transient_view_at(
        &mut self,
        now: std::time::Instant,
    ) -> NativeViewInputDispatchReport {
        #[cfg(not(any(feature = "tooltip", feature = "toast", feature = "menu-flyout")))]
        let _ = now;
        let mut changed = false;
        let previous_interaction_plan = self.current_interaction_plan();
        let mut reload_report = NativeViewInputDispatchReport::default();
        if self
            .live_view
            .as_ref()
            .and_then(SharedLiveViewRuntime::background_poll_interval_ms)
            .is_some()
        {
            if let Some(runtime) = &self.live_view {
                let update = runtime.refresh();
                self.interaction_plan = Some(runtime.interaction_plan());
                changed |= update.redraw;
            }
            self.reconcile_live_view_state(previous_interaction_plan.as_ref(), &mut reload_report);
            changed |= reload_report.handled;
        }
        changed |= self
            .ui_command_view
            .as_ref()
            .and_then(ViewNode::background_poll_interval_ms)
            .is_some();
        #[cfg(feature = "tooltip")]
        {
            changed |= self.tooltip.refresh(now);
        }
        #[cfg(feature = "menu-flyout")]
        if let Some((widget, submenu)) = self.menu_flyout_hover.take_due(now) {
            let mut report = reload_report;
            report.handled = true;
            report.menu_flyout_submenu_changed = true;
            report.hit_target_count = self.hit_target_count();
            report.focused_widget = self.focused_widget.map(|widget| widget.0);
            report.redraw_plan = changed.then(|| self.current_composed_draw_plan()).flatten();
            return self.dispatch_view_event(
                ViewEvent::MenuFlyoutSubmenuChanged { widget, submenu },
                report,
            );
        }
        #[cfg(feature = "toast")]
        if let Some((widget, toast)) = self.toast.take_expired(now) {
            let mut report = reload_report;
            report.handled = true;
            report.toast_responded = true;
            report.hit_target_count = self.hit_target_count();
            report.focused_widget = self.focused_widget.map(|widget| widget.0);
            if changed {
                report.redraw_plan = self.current_composed_draw_plan();
            }
            return self.dispatch_view_event(
                ViewEvent::ToastResponded {
                    widget,
                    toast,
                    response: crate::ZsToastResponse::Dismissed(
                        crate::ZsToastDismissReason::Timeout,
                    ),
                },
                report,
            );
        }
        let mut report = reload_report;
        report.handled |= changed || self.has_pending_dispatch();
        report.redraw_plan = changed.then(|| self.current_composed_draw_plan()).flatten();
        self.populate_frame_input(&mut report);
        #[cfg(feature = "toast")]
        self.sync_toast_runtime(now);
        report
    }

    #[cfg(any(
        feature = "auto-suggest",
        feature = "button",
        feature = "breadcrumb",
        feature = "color-picker",
        feature = "command-palette",
        feature = "date-picker",
        feature = "dialog",
        feature = "grid-view",
        feature = "info-bar",
        feature = "teaching-tip",
        feature = "password-box",
        feature = "tabs",
        feature = "time-picker",
        feature = "toast",
        feature = "toggle-button",
        feature = "table",
        feature = "tree"
    ))]
    fn update_pointer_visual_state(
        &mut self,
        hovered: Option<NativePointerVisualKey>,
        pressed: Option<NativePointerVisualKey>,
        report: &mut NativeViewInputDispatchReport,
    ) {
        if self.record_pointer_visual_state(hovered, pressed, report) {
            self.pointer_paint_pending = false;
            report.redraw_plan = self.current_composed_draw_plan();
        }
    }

    #[cfg(any(
        feature = "auto-suggest",
        feature = "button",
        feature = "breadcrumb",
        feature = "color-picker",
        feature = "command-palette",
        feature = "date-picker",
        feature = "dialog",
        feature = "grid-view",
        feature = "info-bar",
        feature = "teaching-tip",
        feature = "password-box",
        feature = "tabs",
        feature = "time-picker",
        feature = "toast",
        feature = "toggle-button",
        feature = "table",
        feature = "tree"
    ))]
    fn record_pointer_visual_state(
        &mut self,
        hovered: Option<NativePointerVisualKey>,
        pressed: Option<NativePointerVisualKey>,
        report: &mut NativeViewInputDispatchReport,
    ) -> bool {
        if self.pointer_hover == hovered && self.pointer_pressed == pressed {
            return false;
        }
        self.pointer_hover = hovered;
        self.pointer_pressed = pressed;
        report.handled = true;
        report.pointer_visual_changed = true;
        true
    }

    fn compose_ime_preedit(&self, mut plan: NativeDrawPlan) -> NativeDrawPlan {
        let Some(preedit) = &self.ime_preedit else {
            return plan;
        };
        let Some(target) = self
            .current_interaction_plan()
            .and_then(|interaction| interaction.hit_target_for_widget(preedit.widget))
        else {
            return plan;
        };
        #[cfg(feature = "password-box")]
        if preedit.text.is_secure() {
            let mut committed = self
                .widget_password_value(preedit.widget)
                .unwrap_or_default();
            let (start, end) = preedit.replacement.clamp(committed.as_str()).ordered();
            let start_byte = char_to_byte_index(committed.as_str(), start);
            let end_byte = char_to_byte_index(committed.as_str(), end);
            committed
                .as_string_mut()
                .replace_range(start_byte..end_byte, preedit.text.as_str());
            let masked = crate::mask_password(committed.as_str());
            let mut decorated = false;
            for command in plan.commands.iter_mut().rev() {
                match command {
                    // Horizontally scrolled single-line text is shifted left of
                    // the target bounds, so overlap is the containment signal.
                    NativeDrawCommand::SecureText(command)
                        if rects_overlap(target.bounds, command.bounds) =>
                    {
                        command.replace_value(committed.clone());
                        decorated = true;
                        break;
                    }
                    NativeDrawCommand::Text(text) if rects_overlap(target.bounds, text.bounds) => {
                        text.text = masked.clone();
                        text.style.color = crate::ColorRole::PrimaryText;
                        decorated = true;
                        break;
                    }
                    _ => {}
                }
            }
            if decorated {
                plan.push(NativeDrawCommand::StrokeRect {
                    rect: target.bounds,
                    stroke: NativeDrawFill::Role(crate::ColorRole::Accent),
                    width: 2,
                });
            }
            return plan;
        }
        let committed = self.widget_text_value(preedit.widget).unwrap_or_default();
        let (start, end) = preedit.replacement.clamp(&committed).ordered();
        let start_byte = char_to_byte_index(&committed, start);
        let end_byte = char_to_byte_index(&committed, end);
        let mut composed = committed.clone();
        composed.replace_range(start_byte..end_byte, preedit.text.as_str());
        let mut decorated = false;
        for command in plan.commands.iter_mut().rev() {
            let NativeDrawCommand::Text(text) = command else {
                continue;
            };
            // A horizontally scrolled single-line command is shifted left of
            // the target bounds; content equality plus overlap identifies it.
            let is_committed_text =
                text.text == committed && rects_overlap(target.bounds, text.bounds);
            if is_committed_text
                || (committed.is_empty() && rect_contains_rect(target.bounds, text.bounds))
            {
                text.text = composed.clone();
                text.style.color = crate::ColorRole::PrimaryText;
                decorated = true;
                break;
            }
        }
        if decorated {
            plan.push(NativeDrawCommand::StrokeRect {
                rect: target.bounds,
                stroke: NativeDrawFill::Role(crate::ColorRole::Accent),
                width: 2,
            });
        }
        plan
    }

    #[cfg(feature = "password-box")]
    fn compose_password_peek(&self, plan: &mut NativeDrawPlan) {
        let Some(widget) = self.password_peek else {
            return;
        };
        let Some(target) = self
            .current_interaction_plan()
            .and_then(|interaction| interaction.hit_target_for_widget(widget))
        else {
            return;
        };
        let Some(value) = self.widget_password_value(widget) else {
            return;
        };
        for command in plan.commands.iter_mut().rev() {
            let NativeDrawCommand::Text(text) = command else {
                continue;
            };
            if !rect_contains_rect(target.bounds, text.bounds) {
                continue;
            }
            let bounds = text.bounds;
            let style = text.style;
            let font = text.font.clone();
            let mut secure = crate::NativeDrawSecureTextCommand::new(value, bounds, style, true);
            secure.font = font;
            *command = NativeDrawCommand::SecureText(secure);
            break;
        }
    }

    fn ensure_text_edit_for_target(&mut self, target: crate::ViewHitTarget) {
        if !self.target_accepts_text_input(target) {
            self.text_drag = None;
            return;
        }
        let value = self
            .widget_display_text_value(target.widget)
            .unwrap_or_default();
        // A preserved state belongs to the same widget across view rebuilds
        // and DPI changes; a freshly created `at_end` state must keep the
        // unscrolled viewport so the first pointer hit still maps to the
        // coordinates the unfocused control actually displays.
        let preserved = self
            .text_edit
            .is_some_and(|state| state.widget == target.widget);
        let mut state = self
            .text_edit
            .filter(|state| state.widget == target.widget)
            .unwrap_or_else(|| NativeTextEditState::at_end(target.widget, &value));
        state.clamp(&value);
        let wrap = self.widget_text_wrap(target.widget);
        if wrap != crate::TextWrap::NoWrap {
            state.horizontal_scroll_px = 0;
        } else if preserved {
            // Single-line inputs and NoWrap editors share the same visible
            // text window: re-reveal the caret after view rebuilds, value
            // changes and DPI updates instead of jumping back to the start.
            let interaction = self.current_interaction_plan().unwrap_or_default();
            let visual_target = native_text_visual_target(target, &interaction);
            state.first_visible_visual_row = native_text_first_visible_row_for_caret_with_backend(
                visual_target,
                &value,
                state.selection.caret,
                state.first_visible_visual_row,
                wrap,
                self.dpi,
                &self.text_shaping,
            );
            state.horizontal_scroll_px = native_text_horizontal_scroll_for_caret_with_backend(
                visual_target,
                &value,
                state.selection.caret,
                state.horizontal_scroll_px,
                wrap,
                self.dpi,
                &self.text_shaping,
            );
        }
        self.text_edit = Some(state);
    }

    fn sync_text_edit(&mut self) {
        let Some(widget) = self.focused_widget else {
            self.text_edit = None;
            self.text_drag = None;
            #[cfg(feature = "slider")]
            {
                self.slider_drag = None;
            }
            return;
        };
        let Some(target) = self
            .current_interaction_plan()
            .and_then(|plan| plan.focus_target_for_widget(widget))
        else {
            self.text_edit = None;
            self.text_drag = None;
            #[cfg(feature = "slider")]
            {
                self.slider_drag = None;
            }
            return;
        };
        self.ensure_text_edit_for_target(target);
    }

    fn reconcile_live_view_state(
        &mut self,
        previous_plan: Option<&ViewInteractionPlan>,
        report: &mut NativeViewInputDispatchReport,
    ) {
        if let Some(widget) = self.focused_widget {
            let previous_target =
                previous_plan.and_then(|plan| plan.focus_target_for_widget(widget));
            let current_target = self
                .current_interaction_plan()
                .and_then(|plan| plan.focus_target_for_widget(widget));
            let compatible =
                previous_target
                    .zip(current_target)
                    .is_some_and(|(previous, current)| {
                        std::mem::discriminant(&previous.kind)
                            == std::mem::discriminant(&current.kind)
                    });
            if !compatible {
                let had_text_state = self.text_edit.is_some();
                self.focused_widget = None;
                self.text_edit = None;
                self.text_drag = None;
                self.ime_preedit = None;
                #[cfg(feature = "text-input-core")]
                {
                    self.text_history = NativeTextHistory::default();
                    self.processing_text_edit_commands = false;
                }
                #[cfg(feature = "canvas")]
                {
                    self.canvas_pointer = None;
                }
                #[cfg(feature = "combo")]
                self.combo_type_ahead.reset();
                #[cfg(feature = "slider")]
                {
                    self.slider_drag = None;
                }
                #[cfg(feature = "color-picker")]
                {
                    self.color_picker_drag = None;
                }
                #[cfg(feature = "password-box")]
                {
                    self.password_peek = None;
                }
                report.handled = true;
                report.focus_visual_changed = true;
                report.text_selection_changed |= had_text_state;
            }
        }
        self.reconcile_modal_focus(report);
        self.sync_text_edit();
        report.focused_widget = self.focused_widget.map(|widget| widget.0);
        self.populate_text_report(report);
    }

    fn populate_text_report(&self, report: &mut NativeViewInputDispatchReport) {
        let Some((_value, selection)) = self.focused_text_input_snapshot() else {
            report.text_selection = None;
            report.text_caret = None;
            return;
        };
        report.text_selection = Some(selection.ordered());
        report.text_caret = Some(selection.caret);
    }

    #[cfg(feature = "slider")]
    fn dispatch_slider_pointer(
        &mut self,
        target: crate::ViewHitTarget,
        point: Point,
        mut report: NativeViewInputDispatchReport,
    ) -> NativeViewInputDispatchReport {
        let Some((current, range)) = self.widget_slider_state(target.widget) else {
            self.slider_drag = None;
            return report;
        };
        let track = crate::zs_slider_render_plan(target.bounds, 0.0, self.dpi).track;
        let fraction = point.x.saturating_sub(track.x) as f32 / track.width.max(1) as f32;
        let value = range.value_at_fraction(fraction);
        report.handled = true;
        report.slider_value = Some(value);
        report.slider_drag_active = self.slider_drag.is_some();
        if (value - current).abs() <= f32::EPSILON {
            return report;
        }
        report.slider_value_changed = true;
        self.dispatch_view_event(
            ViewEvent::SliderChanged {
                widget: target.widget,
                value,
            },
            report,
        )
    }

    #[cfg(feature = "color-picker")]
    fn dispatch_color_picker_pointer(
        &mut self,
        target: crate::ViewHitTarget,
        point: Point,
        mut report: NativeViewInputDispatchReport,
    ) -> NativeViewInputDispatchReport {
        let Some(state) = self.widget_color_picker_state(target.widget) else {
            self.color_picker_drag = None;
            return report;
        };
        let root_bounds = self
            .current_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets.into_iter().find(|candidate| {
                    candidate.widget == target.widget
                        && candidate.kind == crate::ViewHitTargetKind::ColorPicker
                })
            })
            .map(|target| target.bounds)
            .unwrap_or(target.bounds);
        let plan = self.surface.map_or_else(
            || {
                crate::zs_color_picker_render_plan(
                    root_bounds,
                    state,
                    crate::ZsColorPickerPlatformStyle::current(),
                    self.dpi,
                )
            },
            |viewport| {
                crate::zs_color_picker_render_plan_in_viewport(
                    root_bounds,
                    state,
                    crate::ZsColorPickerPlatformStyle::current(),
                    self.dpi,
                    viewport,
                )
            },
        );
        let (color, channel) = match target.kind {
            crate::ViewHitTargetKind::ColorPickerSpectrum => {
                (plan.spectrum_color_at(state, point), None)
            }
            crate::ViewHitTargetKind::ColorPickerHue => (plan.hue_color_at(state, point), None),
            crate::ViewHitTargetKind::ColorPickerChannel { channel } => {
                let Some(row) = plan.channels.iter().find(|row| row.channel == channel) else {
                    self.color_picker_drag = None;
                    return report;
                };
                let fraction =
                    point.x.saturating_sub(row.track.x) as f32 / row.track.width.max(1) as f32;
                let value = (fraction.clamp(0.0, 1.0) * 255.0).round() as u8;
                (Some(channel.with_value(state.color, value)), Some(channel))
            }
            _ => (None, None),
        };
        let Some(color) = color else {
            self.color_picker_drag = None;
            return report;
        };
        report.handled = true;
        report.color_picker_value = Some(color);
        report.color_picker_drag_active = self.color_picker_drag.is_some();
        if let Some(channel) = channel.filter(|channel| state.active_channel != *channel) {
            report.color_picker_channel_changed = true;
            report = self.dispatch_view_event(
                ViewEvent::ColorPickerChannelChanged {
                    widget: target.widget,
                    channel,
                },
                report,
            );
        }
        if color == state.color {
            return report;
        }
        report.color_picker_value_changed = true;
        self.dispatch_view_event(
            ViewEvent::ColorChanged {
                widget: target.widget,
                color,
            },
            report,
        )
    }

    fn activation_event(&self, target: crate::ViewHitTarget) -> ViewEvent {
        #[cfg(feature = "color-picker")]
        if target.kind == crate::ViewHitTargetKind::ColorPicker {
            let expanded = self
                .widget_color_picker_state(target.widget)
                .is_none_or(|state| !state.expanded);
            return ViewEvent::ColorPickerExpandedChanged {
                widget: target.widget,
                expanded,
            };
        }
        #[cfg(feature = "dialog")]
        if let crate::ViewHitTargetKind::ContentDialogButton { button } = target.kind {
            return ViewEvent::ContentDialogResponded {
                widget: target.widget,
                button,
            };
        }
        #[cfg(feature = "auto-suggest")]
        match target.kind {
            crate::ViewHitTargetKind::AutoSuggestSuggestion { suggestion } => {
                return ViewEvent::AutoSuggestSubmitted {
                    widget: target.widget,
                    suggestion: Some(suggestion),
                };
            }
            crate::ViewHitTargetKind::AutoSuggestSearch => {
                return ViewEvent::AutoSuggestSubmitted {
                    widget: target.widget,
                    suggestion: self
                        .widget_auto_suggest_state(target.widget)
                        .and_then(|state| state.highlighted),
                };
            }
            crate::ViewHitTargetKind::AutoSuggestClear => {
                return ViewEvent::AutoSuggestCleared {
                    widget: target.widget,
                };
            }
            _ => {}
        }
        #[cfg(feature = "number-box")]
        match target.kind {
            crate::ViewHitTargetKind::NumberBoxDecrement => {
                return ViewEvent::NumberBoxStep {
                    widget: target.widget,
                    steps: -1,
                    large: false,
                };
            }
            crate::ViewHitTargetKind::NumberBoxIncrement => {
                return ViewEvent::NumberBoxStep {
                    widget: target.widget,
                    steps: 1,
                    large: false,
                };
            }
            _ => {}
        }
        #[cfg(feature = "time-picker")]
        match target.kind {
            crate::ViewHitTargetKind::TimePickerChoice { value } => {
                return ViewEvent::TimeChanged {
                    widget: target.widget,
                    value,
                };
            }
            crate::ViewHitTargetKind::TimePicker => {
                let expanded = self
                    .widget_time_picker_state(target.widget)
                    .is_some_and(|state| state.expanded);
                return ViewEvent::TimePickerExpandedChanged {
                    widget: target.widget,
                    expanded: !expanded,
                };
            }
            _ => {}
        }
        #[cfg(feature = "date-picker")]
        match target.kind {
            crate::ViewHitTargetKind::DatePickerDay { date } => {
                return ViewEvent::DateChanged {
                    widget: target.widget,
                    value: date,
                };
            }
            crate::ViewHitTargetKind::DatePickerPreviousMonth => {
                let month = self
                    .widget_date_picker_state(target.widget)
                    .map(|state| state.visible_month.add_months(-1))
                    .unwrap_or_else(|| {
                        crate::ZsDate::new(crate::ZsDate::MIN_YEAR, 1, 1)
                            .expect("minimum date is valid")
                    });
                return ViewEvent::DatePickerMonthChanged {
                    widget: target.widget,
                    month,
                };
            }
            crate::ViewHitTargetKind::DatePickerNextMonth => {
                let month = self
                    .widget_date_picker_state(target.widget)
                    .map(|state| state.visible_month.add_months(1))
                    .unwrap_or_else(|| {
                        crate::ZsDate::new(crate::ZsDate::MAX_YEAR, 12, 1)
                            .expect("maximum date is valid")
                    });
                return ViewEvent::DatePickerMonthChanged {
                    widget: target.widget,
                    month,
                };
            }
            crate::ViewHitTargetKind::DatePicker => {
                let expanded = self
                    .widget_date_picker_state(target.widget)
                    .is_some_and(|state| state.expanded);
                return ViewEvent::DatePickerExpandedChanged {
                    widget: target.widget,
                    expanded: !expanded,
                };
            }
            _ => {}
        }
        #[cfg(feature = "combo")]
        match target.kind {
            crate::ViewHitTargetKind::ComboBoxOption { index } => {
                return ViewEvent::ComboBoxSelected {
                    widget: target.widget,
                    index,
                };
            }
            crate::ViewHitTargetKind::ComboBox => {
                let expanded = self
                    .widget_combo_state(target.widget)
                    .is_some_and(|(_, _, expanded)| expanded);
                return ViewEvent::ComboBoxExpandedChanged {
                    widget: target.widget,
                    expanded: !expanded,
                };
            }
            _ => {}
        }
        #[cfg(feature = "radio")]
        if target.kind == crate::ViewHitTargetKind::RadioButton {
            return ViewEvent::RadioSelected {
                widget: target.widget,
            };
        }
        #[cfg(feature = "tabs")]
        if let crate::ViewHitTargetKind::Tab { tab_view, tab, .. } = target.kind {
            return ViewEvent::TabSelected {
                widget: tab_view,
                tab,
            };
        }
        let toggles = matches!(
            target.kind,
            crate::ViewHitTargetKind::Checkbox | crate::ViewHitTargetKind::Toggle
        );
        #[cfg(feature = "toggle-button")]
        let toggles = toggles || target.kind == crate::ViewHitTargetKind::ToggleButton;
        if toggles {
            ViewEvent::Toggled {
                widget: target.widget,
                checked: !self.widget_checked_value(target.widget).unwrap_or(false),
            }
        } else {
            ViewEvent::Click {
                widget: target.widget,
            }
        }
    }

    pub(crate) fn widget_text_value(&self, widget: crate::WidgetId) -> Option<String> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_text_value(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_text_value(widget).map(str::to_string))
            })
    }

    #[cfg(feature = "text-input-core")]
    fn widget_editable_text_descriptor(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::view::ViewEditableTextDescriptor> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_editable_text_descriptor(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_editable_text_descriptor(widget))
            })
    }

    #[cfg(feature = "textbox")]
    fn widget_text_submits(&self, widget: crate::WidgetId) -> bool {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_text_submits(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_text_submits(widget))
            })
            .unwrap_or(false)
    }

    fn widget_text_wrap(&self, widget: crate::WidgetId) -> crate::TextWrap {
        let bounds = self
            .live_view
            .as_ref()
            .and_then(|view| view.widget_text_bounds(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_text_bounds(widget))
            });
        self.text_shaping.set_text_bounds(bounds);
        let font = self
            .live_view
            .as_ref()
            .and_then(|view| view.widget_font(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_font(widget))
            });
        self.text_shaping.set_font(font);
        #[cfg(feature = "text-input-core")]
        {
            if let Some(wrap) = self
                .live_view
                .as_ref()
                .and_then(|runtime| runtime.widget_text_wrap(widget))
                .or_else(|| {
                    self.ui_command_view
                        .as_ref()
                        .and_then(|view| view.widget_text_wrap(widget))
                })
            {
                return wrap;
            }
        }
        let _ = widget;
        crate::TextWrap::NoWrap
    }

    #[cfg(feature = "password-box")]
    pub(crate) fn widget_password_value(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::ZsPassword> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_password_value(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_password_value(widget).cloned())
            })
    }

    fn widget_display_text_value(&self, widget: crate::WidgetId) -> Option<String> {
        #[cfg(feature = "password-box")]
        if let Some(password) = self.widget_password_value(widget) {
            return Some(crate::mask_password(password.as_str()));
        }
        self.widget_text_value(widget)
    }

    pub(crate) fn widget_checked_value(&self, widget: crate::WidgetId) -> Option<bool> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_checked_value(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_checked_value(widget))
            })
    }

    fn widget_accepts_tab_focus(&self, target: crate::ViewHitTarget) -> bool {
        #[cfg(not(any(feature = "radio", feature = "tabs")))]
        let _ = target;
        #[cfg(feature = "radio")]
        if target.kind == crate::ViewHitTargetKind::RadioButton {
            return self
                .live_view
                .as_ref()
                .and_then(|runtime| runtime.widget_radio_is_tab_stop(target.widget))
                .or_else(|| {
                    self.ui_command_view
                        .as_ref()
                        .and_then(|view| view.widget_radio_is_tab_stop(target.widget))
                })
                .unwrap_or(true);
        }
        #[cfg(feature = "tabs")]
        if matches!(target.kind, crate::ViewHitTargetKind::Tab { .. }) {
            return self
                .widget_tab_header_state(target.widget)
                .is_none_or(|state| state.selected);
        }
        true
    }

    #[cfg(feature = "radio")]
    fn widget_radio_relative_widget(
        &self,
        widget: crate::WidgetId,
        navigation: crate::ViewStackDirection,
        offset: isize,
    ) -> Option<crate::WidgetId> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_radio_relative_widget(widget, navigation, offset))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_radio_relative_widget(widget, navigation, offset))
            })
    }

    #[cfg(feature = "tabs")]
    fn widget_tab_header_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::view::ZsTabHeaderState> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_tab_header_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_tab_header_state(widget))
            })
    }

    #[cfg(feature = "tabs")]
    fn widget_tab_cycle_target(
        &self,
        focused: crate::WidgetId,
        offset: isize,
    ) -> Option<(crate::WidgetId, crate::ZsTabId)> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_tab_cycle_target(focused, offset))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_tab_cycle_target(focused, offset))
            })
    }

    #[cfg(feature = "slider")]
    pub(crate) fn widget_slider_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<(f32, crate::SliderRange)> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_slider_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_slider_state(widget))
            })
    }

    #[cfg(feature = "number-box")]
    pub(crate) fn widget_number_box_accessibility_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<(Option<f64>, crate::ZsNumberRange)> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_number_box_accessibility_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_number_box_accessibility_state(widget))
            })
    }

    #[cfg(feature = "scroll")]
    pub(crate) fn widget_scrollbar_layout(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::ZsScrollbarLayout> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_scrollbar_layout(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_scrollbar_layout(widget))
            })
    }

    #[cfg(feature = "auto-suggest")]
    pub(crate) fn widget_auto_suggest_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::ZsAutoSuggestState> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_auto_suggest_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_auto_suggest_state(widget))
            })
    }

    #[cfg(feature = "tree")]
    pub(crate) fn widget_tree_view_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::ZsTreeViewState> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_tree_view_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_tree_view_state(widget))
            })
    }

    #[cfg(feature = "grid-view")]
    pub(crate) fn widget_grid_view_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::ZsGridViewState> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_grid_view_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_grid_view_state(widget))
            })
    }

    #[cfg(feature = "table")]
    pub(crate) fn widget_table_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::ZsTableViewState> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_table_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_table_state(widget))
            })
    }

    #[cfg(feature = "dialog")]
    pub(crate) fn widget_content_dialog_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<(crate::ZsContentDialogState, crate::ZsContentDialogSpec)> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_content_dialog_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_content_dialog_state(widget))
            })
    }

    #[cfg(feature = "command-palette")]
    pub(crate) fn widget_command_palette_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::ZsCommandPaletteState> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_command_palette_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_command_palette_state(widget))
            })
    }

    #[cfg(feature = "toast")]
    pub(crate) fn widget_toast_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<(crate::ZsToastState, crate::ZsToastSpec)> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_toast_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_toast_state(widget))
            })
    }

    #[cfg(feature = "info-bar")]
    pub(crate) fn widget_info_bar_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<(crate::ZsInfoBarState, crate::ZsInfoBarSpec)> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_info_bar_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_info_bar_state(widget))
            })
    }

    #[cfg(feature = "breadcrumb")]
    fn widget_breadcrumb_state(&self, widget: crate::WidgetId) -> Option<crate::ZsBreadcrumbState> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_breadcrumb_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_breadcrumb_state(widget))
            })
    }

    #[cfg(feature = "teaching-tip")]
    pub(crate) fn widget_teaching_tip_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<(crate::ZsTeachingTipState, crate::ZsTeachingTipSpec)> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_teaching_tip_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_teaching_tip_state(widget))
            })
    }

    #[cfg(feature = "toast")]
    fn active_toast(&self) -> Option<(crate::WidgetId, crate::ZsToastSpec)> {
        let target = self
            .current_interaction_plan()?
            .hit_targets
            .into_iter()
            .rev()
            .find(|target| target.kind == crate::ViewHitTargetKind::Toast)?;
        self.widget_toast_state(target.widget)
            .map(|(_, spec)| (target.widget, spec))
    }

    #[cfg(feature = "toast")]
    fn sync_toast_runtime(&mut self, now: std::time::Instant) -> bool {
        let active = self.active_toast();
        self.toast
            .sync(active.as_ref().map(|(widget, spec)| (*widget, spec)), now)
    }

    #[cfg(feature = "combo")]
    pub(crate) fn widget_combo_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<(Option<usize>, usize, bool)> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_combo_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_combo_state(widget))
            })
    }

    #[cfg(feature = "combo")]
    fn widget_combo_type_ahead_match(
        &self,
        widget: crate::WidgetId,
        query: &str,
        start_after: Option<usize>,
    ) -> Option<usize> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_combo_type_ahead_match(widget, query, start_after))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_combo_type_ahead_match(widget, query, start_after))
            })
    }

    #[cfg(any(
        feature = "auto-suggest",
        feature = "color-picker",
        feature = "combo",
        feature = "date-picker",
        feature = "flyout",
        feature = "menu-flyout",
        feature = "time-picker"
    ))]
    fn dismiss_popup_overlays_except(
        &mut self,
        except: Option<crate::WidgetId>,
        mut report: NativeViewInputDispatchReport,
    ) -> NativeViewInputDispatchReport {
        let Some(interaction_plan) = self.current_interaction_plan() else {
            return report;
        };
        let should_dismiss = interaction_plan.hit_targets.iter().any(|target| {
            if Some(target.widget) == except {
                return false;
            }
            match target.kind {
                #[cfg(feature = "auto-suggest")]
                crate::ViewHitTargetKind::AutoSuggestBox => self
                    .widget_auto_suggest_state(target.widget)
                    .is_some_and(|state| state.expanded),
                #[cfg(feature = "combo")]
                crate::ViewHitTargetKind::ComboBox => self
                    .widget_combo_state(target.widget)
                    .is_some_and(|(_, _, expanded)| expanded),
                #[cfg(feature = "date-picker")]
                crate::ViewHitTargetKind::DatePicker => self
                    .widget_date_picker_state(target.widget)
                    .is_some_and(|state| state.expanded),
                #[cfg(feature = "time-picker")]
                crate::ViewHitTargetKind::TimePicker => self
                    .widget_time_picker_state(target.widget)
                    .is_some_and(|state| state.expanded),
                #[cfg(feature = "color-picker")]
                crate::ViewHitTargetKind::ColorPicker => self
                    .widget_color_picker_state(target.widget)
                    .is_some_and(|state| state.expanded),
                #[cfg(feature = "flyout")]
                crate::ViewHitTargetKind::Flyout => self
                    .widget_flyout_state(target.widget)
                    .is_some_and(|state| state.open),
                #[cfg(feature = "menu-flyout")]
                crate::ViewHitTargetKind::MenuFlyout => self
                    .widget_menu_flyout_state(target.widget)
                    .is_some_and(|(state, _)| state.open),
                _ => false,
            }
        });
        if !should_dismiss {
            return report;
        }
        #[cfg(feature = "auto-suggest")]
        {
            report.auto_suggest_expanded_changed |=
                interaction_plan.hit_targets.iter().any(|target| {
                    Some(target.widget) != except
                        && target.kind == crate::ViewHitTargetKind::AutoSuggestBox
                        && self
                            .widget_auto_suggest_state(target.widget)
                            .is_some_and(|state| state.expanded)
                });
        }
        #[cfg(feature = "combo")]
        {
            report.combo_expanded_changed |= interaction_plan.hit_targets.iter().any(|target| {
                Some(target.widget) != except
                    && target.kind == crate::ViewHitTargetKind::ComboBox
                    && self
                        .widget_combo_state(target.widget)
                        .is_some_and(|(_, _, expanded)| expanded)
            });
        }
        #[cfg(feature = "color-picker")]
        {
            report.color_picker_expanded_changed |=
                interaction_plan.hit_targets.iter().any(|target| {
                    Some(target.widget) != except
                        && target.kind == crate::ViewHitTargetKind::ColorPicker
                        && self
                            .widget_color_picker_state(target.widget)
                            .is_some_and(|state| state.expanded)
                });
        }
        #[cfg(feature = "menu-flyout")]
        {
            report.menu_flyout_open_changed |= interaction_plan.hit_targets.iter().any(|target| {
                Some(target.widget) != except
                    && target.kind == crate::ViewHitTargetKind::MenuFlyout
                    && self
                        .widget_menu_flyout_state(target.widget)
                        .is_some_and(|(state, _)| state.open)
            });
        }
        report.handled = true;
        self.dispatch_view_event(crate::ViewEvent::DismissPopupOverlays { except }, report)
    }

    #[cfg(not(any(
        feature = "auto-suggest",
        feature = "color-picker",
        feature = "combo",
        feature = "date-picker",
        feature = "flyout",
        feature = "menu-flyout",
        feature = "time-picker"
    )))]
    fn dismiss_popup_overlays_except(
        &mut self,
        _except: Option<crate::WidgetId>,
        report: NativeViewInputDispatchReport,
    ) -> NativeViewInputDispatchReport {
        report
    }

    #[cfg(feature = "flyout")]
    pub(crate) fn widget_flyout_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::ZsFlyoutState> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_flyout_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_flyout_state(widget))
            })
    }

    #[cfg(feature = "menu-flyout")]
    pub(crate) fn widget_menu_flyout_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<(crate::ZsMenuFlyoutState, crate::MenuSpec)> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_menu_flyout_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_menu_flyout_state(widget))
            })
    }

    #[cfg(feature = "date-picker")]
    pub(crate) fn widget_date_picker_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::ZsDatePickerState> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_date_picker_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_date_picker_state(widget))
            })
    }

    #[cfg(feature = "time-picker")]
    pub(crate) fn widget_time_picker_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::ZsTimePickerState> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_time_picker_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_time_picker_state(widget))
            })
    }

    #[cfg(feature = "color-picker")]
    pub(crate) fn widget_color_picker_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::ZsColorPickerState> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_color_picker_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_color_picker_state(widget))
            })
    }

    #[cfg(feature = "list")]
    fn list_row_scroll_deltas(&self, widget: crate::WidgetId) -> Vec<(crate::WidgetId, Dp)> {
        if let Some(runtime) = &self.live_view {
            runtime.list_row_scroll_deltas(widget)
        } else {
            self.ui_command_view
                .as_ref()
                .map(|v| v.list_row_scroll_deltas(widget))
                .unwrap_or_default()
        }
    }
    #[cfg(feature = "list")]
    fn widget_list_relative_widget(
        &self,
        widget: crate::WidgetId,
        offset: isize,
    ) -> Option<(crate::WidgetId, usize)> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_list_relative_widget(widget, offset))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_list_relative_widget(widget, offset))
            })
    }

    fn dispatch_view_event(
        &mut self,
        event: ViewEvent,
        mut report: NativeViewInputDispatchReport,
    ) -> NativeViewInputDispatchReport {
        #[cfg(feature = "menu-flyout")]
        if matches!(
            &event,
            ViewEvent::MenuFlyoutOpenChanged { open: false, .. }
                | ViewEvent::MenuFlyoutInvoked { .. }
                | ViewEvent::DismissPopupOverlays { .. }
        ) {
            self.menu_flyout_hover.cancel();
        }
        report.view_event_count += 1;
        #[cfg(feature = "text-input-core")]
        let mut text_edit_commands = Vec::new();
        let mut focus_request = None;
        let (commands, ui_commands, effects, quit_requested) = if let Some(live_view) =
            &self.live_view
        {
            let update = live_view.dispatch_event_with_allowance(&event, self.dispatch_allowance());
            report.message_count += update.message_count;
            #[cfg(feature = "windows-shell")]
            {
                report.drop_response = update.drop_response;
            }
            #[cfg(feature = "text-input-core")]
            text_edit_commands.extend(update.text_edit_commands.iter().copied());
            #[cfg(feature = "window-chrome")]
            report
                .window_commands
                .extend(update.window_commands.iter().copied());
            focus_request = update.focus_request;
            if update.redraw {
                report.redraw_plan = Some(live_view.draw_plan());
                report.hit_target_count = live_view.interaction_plan().hit_target_count();
            }
            (
                update.commands,
                update.ui_commands,
                update.effects,
                update.quit_requested,
            )
        } else {
            let mut event_cx = ViewEventCx::new();
            let typography_scale = self.typography_scale();
            if let Some(view) = &mut self.ui_command_view {
                view.event(&mut event_cx, &event);
                if let Some(surface) = self.surface {
                    let mut layout_cx = ViewLayoutCx::new(surface, self.dpi)
                        .with_typography_scale(typography_scale)
                        .with_text_measurements(self.text_measurements.clone());
                    view.layout(&mut layout_cx);
                    let interaction_plan = view.interaction_plan();
                    report.hit_target_count = interaction_plan.hit_target_count();
                    self.interaction_plan = Some(interaction_plan);
                }
                let mut paint_cx = ViewPaintCx::new(self.dpi);
                paint_cx.set_typography_scale(typography_scale);
                view.paint(&mut paint_cx);
                report.redraw_plan = Some(paint_cx.into_plan());
            }
            let messages = event_cx.into_messages();
            report.message_count += messages.len();
            (Vec::new(), messages, Vec::new(), false)
        };

        report.app_command_count += commands.len();
        report.ui_command_count += ui_commands.len();
        report.app_effect_count += effects.len();
        report.quit_requested |= quit_requested || commands.contains(&Command::Quit);
        let mut app_effect_executed = false;
        if self.defer_app_command_execution {
            self.pending_app_commands.extend(commands);
        } else {
            let app_executor = self.app_command_executor.clone();
            for command in commands {
                if let Some(executor) = &app_executor {
                    match executor.dispatch(command) {
                        Ok(_) => app_effect_executed = true,
                        Err(error) => report.errors.push(error.to_string()),
                    }
                }
            }
        }
        if self.defer_ui_command_execution {
            for command in ui_commands {
                report.ui_command_ids.push(command.id.0);
                self.pending_ui_commands.push(command);
            }
        } else {
            let ui_executor = self.ui_command_executor.clone();
            for command in ui_commands {
                report.ui_command_ids.push(command.id.0);
                if let Some(executor) = &ui_executor {
                    if let Err(error) = executor.dispatch(command) {
                        report.errors.push(error.to_string());
                    }
                }
            }
        }
        // Native effects never execute inside the update: hosts drain them
        // after releasing the route lock so a modal dialog cannot re-enter it.
        self.enqueue_effects(effects);
        if app_effect_executed {
            self.refresh_live_view_after_app_effect(&mut report);
        }
        self.report_queue_rejections(&mut report);
        self.reconcile_modal_focus(&mut report);
        if self.focused_widget.is_some_and(|widget| {
            self.current_interaction_plan()
                .map_or(true, |plan| plan.hit_target_for_widget(widget).is_none())
        }) {
            self.focused_widget = None;
            self.text_edit = None;
            self.text_drag = None;
            #[cfg(feature = "combo")]
            self.combo_type_ahead.reset();
            #[cfg(feature = "slider")]
            {
                self.slider_drag = None;
            }
            #[cfg(feature = "color-picker")]
            {
                self.color_picker_drag = None;
            }
            self.ime_preedit = None;
            report.focus_visual_changed = true;
        }
        self.sync_text_edit();
        self.finish_dispatch_with_edits(
            report,
            focus_request,
            #[cfg(feature = "text-input-core")]
            text_edit_commands,
        )
    }

    fn finish_dispatch_with_edits(
        &mut self,
        mut report: NativeViewInputDispatchReport,
        focus_request: Option<crate::WidgetId>,
        #[cfg(feature = "text-input-core")] text_edit_commands: Vec<
            crate::ZsTextEditCommandRequest,
        >,
    ) -> NativeViewInputDispatchReport {
        // Resolve requested focus against the measured geometry. A focus
        // change supplies a fully decorated plan and supersedes the raw one.
        let plan = report
            .redraw_plan
            .take()
            .map(|plan| self.stabilize_native_text_layout(plan));
        if let Some(target) = focus_request.and_then(|widget| {
            self.current_interaction_plan()
                .and_then(|plan| plan.focus_target_for_widget(widget))
        }) {
            self.focus_target(target, &mut report);
        }
        if report.redraw_plan.is_none() {
            report.redraw_plan = plan.map(|plan| self.compose_input_visuals(plan));
        }
        // An edit can dispatch another View event. Its returned plan already
        // includes the selection, caret and IME decorations.
        #[cfg(feature = "text-input-core")]
        self.dispatch_text_edit_commands(text_edit_commands, &mut report);
        report.focused_widget = self.focused_widget.map(|widget| widget.0);
        report.ime_preedit_text = self
            .ime_preedit
            .as_ref()
            .map(|state| state.text.report_text());
        report.ime_selection = self.ime_preedit.as_ref().and_then(|state| state.selection);
        report.ime_caret_rect = self.text_input_caret_rect();
        self.populate_text_report(&mut report);
        report
    }

    #[cfg(feature = "text-input-core")]
    fn dispatch_text_edit_commands(
        &mut self,
        commands: Vec<crate::ZsTextEditCommandRequest>,
        report: &mut NativeViewInputDispatchReport,
    ) {
        if commands.is_empty() {
            return;
        }
        if self.processing_text_edit_commands {
            report
                .errors
                .push("nested text edit commands are not supported".to_string());
            return;
        }

        self.processing_text_edit_commands = true;
        for request in commands {
            report.text_edit_command_count += 1;
            self.dispatch_text_edit_command(request, report);
        }
        self.processing_text_edit_commands = false;
    }

    #[cfg(feature = "text-input-core")]
    fn dispatch_text_edit_command(
        &mut self,
        request: crate::ZsTextEditCommandRequest,
        report: &mut NativeViewInputDispatchReport,
    ) {
        let target = match request.widget {
            Some(widget) => self
                .current_interaction_plan()
                .and_then(|plan| plan.hit_target_for_widget(widget)),
            None => self.focused_text_input_target(),
        };
        let Some(target) = target else {
            return;
        };
        let widget = target.widget;
        let Some(descriptor) = self.widget_editable_text_descriptor(widget) else {
            return;
        };
        let target = self
            .current_interaction_plan()
            .map(|interaction| native_text_visual_target(target, &interaction))
            .unwrap_or(target);

        #[cfg(feature = "password-box")]
        let mut value = zeroize::Zeroizing::new(if descriptor.secure {
            self.widget_password_value(widget)
                .unwrap_or_default()
                .as_str()
                .to_owned()
        } else {
            self.widget_text_value(widget).unwrap_or_default()
        });
        #[cfg(not(feature = "password-box"))]
        let mut value = self.widget_text_value(widget).unwrap_or_default();
        let mut state = self
            .text_edit
            .filter(|state| state.widget == widget)
            .unwrap_or_else(|| NativeTextEditState::at_end(widget, &value));
        state.clamp(&value);
        let mut clipboard = crate::desktop_runtime::editor_clipboard();
        let result = apply_text_edit_command(
            request.command,
            descriptor,
            widget,
            &mut value,
            &mut state.selection,
            &mut self.text_history,
            &mut clipboard,
        );
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                report.handled = true;
                report.errors.push(error.to_string());
                return;
            }
        };

        if result.selection_changed || result.text_changed {
            state.preferred_visual_x = None;
            state.first_visible_visual_row = native_text_first_visible_row_for_caret_with_backend(
                target,
                &value,
                state.selection.caret,
                state.first_visible_visual_row,
                self.widget_text_wrap(widget),
                self.dpi,
                &self.text_shaping,
            );
            state.horizontal_scroll_px = native_text_horizontal_scroll_for_caret_with_backend(
                target,
                &value,
                state.selection.caret,
                state.horizontal_scroll_px,
                self.widget_text_wrap(widget),
                self.dpi,
                &self.text_shaping,
            );
        }
        self.text_edit = Some(state);
        report.handled |= result.handled;
        report.text_selection_changed |= result.selection_changed;
        report.text_clipboard_read_count += usize::from(result.clipboard_read);
        report.text_clipboard_write_count += usize::from(result.clipboard_write);
        report.text_undo_count += usize::from(result.undo_applied);
        report.text_redo_count += usize::from(result.redo_applied);

        #[cfg(feature = "password-box")]
        let event = if result.text_changed
            && descriptor.change_kind == crate::view::ViewTextEditChangeKind::PasswordChanged
        {
            let mut password = crate::ZsPassword::default();
            *password.as_string_mut() = std::mem::take(&mut *value);
            Some(ViewEvent::PasswordChanged {
                widget,
                value: password,
            })
        } else {
            None
        };
        #[cfg(not(feature = "password-box"))]
        let event: Option<ViewEvent> = None;
        #[cfg(feature = "textbox")]
        let event = event.or_else(|| {
            (result.text_changed
                && descriptor.change_kind == crate::view::ViewTextEditChangeKind::TextEdited)
                .then(|| ViewEvent::TextEdited {
                    widget,
                    value: value.as_str().to_owned(),
                    selection: state.selection.into(),
                })
        });
        let event = event.or_else(|| {
            (result.text_changed
                && descriptor.change_kind == crate::view::ViewTextEditChangeKind::TextChanged)
                .then(|| ViewEvent::TextChanged {
                    widget,
                    value: value.as_str().to_owned(),
                })
        });
        #[cfg(feature = "textbox")]
        let event = event.or_else(|| {
            (result.selection_changed && descriptor.emits_selection_event()).then(|| {
                ViewEvent::TextSelectionChanged {
                    widget,
                    selection: state.selection.into(),
                }
            })
        });
        if let Some(event) = event {
            *report = self.dispatch_view_event(event, std::mem::take(report));
        } else if result.selection_changed {
            report.redraw_plan = self.current_composed_draw_plan();
            self.populate_text_report(report);
        }
    }

    #[cfg(feature = "text-input-core")]
    pub(crate) fn dispatch_text_edit_shortcut(
        &mut self,
        command: crate::ZsTextEditCommand,
    ) -> NativeViewInputDispatchReport {
        self.finish_dispatch_with_edits(
            NativeViewInputDispatchReport {
                hit_target_count: self.hit_target_count(),
                focused_widget: self.focused_widget.map(|widget| widget.0),
                ..NativeViewInputDispatchReport::default()
            },
            None,
            vec![crate::ZsTextEditCommandRequest::focused(command)],
        )
    }

    pub(crate) fn dispatch_app_command(
        &mut self,
        command: Command,
    ) -> NativeViewInputDispatchReport {
        if self.effect_window.is_closed() {
            return NativeViewInputDispatchReport::default();
        }
        let mut report = NativeViewInputDispatchReport {
            hit_target_count: self.hit_target_count(),
            focused_widget: self.focused_widget.map(|widget| widget.0),
            ..NativeViewInputDispatchReport::default()
        };
        #[cfg(feature = "text-input-core")]
        let mut text_edit_commands = Vec::new();

        let mut focus_request = None;
        let update = self.live_view.as_ref().map(|runtime| {
            runtime.dispatch_command_with_allowance(&command, self.dispatch_allowance())
        });
        let mut app_effect_executed = false;
        if let Some(update) = update.filter(|update| update.message_count > 0) {
            #[cfg(feature = "text-input-core")]
            text_edit_commands.extend(update.text_edit_commands.iter().copied());
            report.handled = true;
            report.message_count = update.message_count;
            focus_request = update.focus_request;
            report.app_command_count = update.commands.len();
            report.ui_command_count = update.ui_commands.len();
            report.quit_requested =
                update.quit_requested || update.commands.contains(&Command::Quit);
            #[cfg(feature = "window-chrome")]
            report
                .window_commands
                .extend(update.window_commands.iter().copied());

            if self.defer_app_command_execution {
                self.pending_app_commands.extend(update.commands);
            } else {
                let app_executor = self.app_command_executor.clone();
                for effect in update.commands {
                    if let Some(executor) = &app_executor {
                        match executor.dispatch(effect) {
                            Ok(_) => app_effect_executed = true,
                            Err(error) => report.errors.push(error.to_string()),
                        }
                    }
                }
            }
            if self.defer_ui_command_execution {
                for effect in update.ui_commands {
                    report.ui_command_ids.push(effect.id.0);
                    self.pending_ui_commands.push(effect);
                }
            } else {
                let ui_executor = self.ui_command_executor.clone();
                for effect in update.ui_commands {
                    report.ui_command_ids.push(effect.id.0);
                    if let Some(executor) = &ui_executor {
                        if let Err(error) = executor.dispatch(effect) {
                            report.errors.push(error.to_string());
                        }
                    }
                }
            }
            report.app_effect_count += update.effects.len();
            self.enqueue_effects(update.effects);
            if let Some(runtime) = &self.live_view {
                self.interaction_plan = Some(runtime.interaction_plan());
                if update.redraw {
                    report.redraw_plan = Some(runtime.draw_plan());
                }
            }
        } else if command == Command::Quit {
            report.handled = true;
            report.quit_requested = true;
        } else if self.defer_app_command_execution {
            report.app_command_count = 1;
            self.pending_app_commands.push(command);
        } else if let Some(executor) = self.app_command_executor.clone() {
            report.app_command_count = 1;
            match executor.dispatch(command) {
                Ok(_) => {
                    report.handled = true;
                    app_effect_executed = true;
                }
                Err(error) => report.errors.push(error.to_string()),
            }
        }

        if app_effect_executed {
            self.refresh_live_view_after_app_effect(&mut report);
        }

        self.report_queue_rejections(&mut report);
        self.reconcile_modal_focus(&mut report);
        if self.focused_widget.is_some_and(|widget| {
            self.current_interaction_plan()
                .map_or(true, |plan| plan.hit_target_for_widget(widget).is_none())
        }) {
            self.focused_widget = None;
            self.text_edit = None;
            self.text_drag = None;
            self.ime_preedit = None;
            report.focus_visual_changed = true;
        }
        self.sync_text_edit();
        self.finish_dispatch_with_edits(
            report,
            focus_request,
            #[cfg(feature = "text-input-core")]
            text_edit_commands,
        )
    }

    pub(crate) fn dispatch_window_close_requested(&mut self) -> NativeViewInputDispatchReport {
        let Some(command) = self.window_close_request_command.clone() else {
            return NativeViewInputDispatchReport {
                window_close_request_count: 1,
                hit_target_count: self.hit_target_count(),
                ..NativeViewInputDispatchReport::default()
            };
        };
        let mut report = self.dispatch_app_command(command);
        report.window_close_request_count = 1;
        if report.handled && !report.quit_requested {
            report.window_close_veto_count = 1;
        }
        report
    }

    #[cfg(feature = "window-chrome")]
    pub(crate) fn dispatch_window_state(
        &mut self,
        state: crate::ZsWindowState,
    ) -> NativeViewInputDispatchReport {
        if self.view_suspended || self.window_state == Some(state) || self.effect_window.is_closed()
        {
            return NativeViewInputDispatchReport::default();
        }
        self.window_state = Some(state);
        self.dispatch_view_event(
            ViewEvent::WindowStateChanged { state },
            NativeViewInputDispatchReport::default(),
        )
    }

    pub(crate) fn defer_app_command_execution(&mut self) {
        self.defer_app_command_execution = true;
    }

    #[cfg(all(test, feature = "tabs"))]
    pub(crate) fn widget_tab_view_state(
        &self,
        widget: crate::WidgetId,
    ) -> Option<crate::view::ZsTabViewState> {
        self.live_view
            .as_ref()
            .and_then(|runtime| runtime.widget_tab_view_state(widget))
            .or_else(|| {
                self.ui_command_view
                    .as_ref()
                    .and_then(|view| view.widget_tab_view_state(widget))
            })
    }

    pub(crate) const fn surface(&self) -> Option<(Rect, Dpi)> {
        match self.surface {
            Some(surface) => Some((surface, self.dpi)),
            None => None,
        }
    }

    pub(crate) fn defer_ui_command_execution(&mut self) {
        self.defer_ui_command_execution = true;
    }

    pub(crate) fn set_resource_policy(&mut self, policy: NativeWindowResourcePolicy) {
        self.resource_policy = policy;
    }

    pub(crate) const fn resource_policy(&self) -> NativeWindowResourcePolicy {
        self.resource_policy
    }

    pub(crate) const fn is_view_suspended(&self) -> bool {
        self.view_suspended
    }

    pub(crate) const fn has_live_view(&self) -> bool {
        self.live_view.is_some()
    }

    pub(crate) fn set_window_close_request_command(&mut self, command: Option<Command>) {
        self.window_close_request_command = command;
    }

    pub(crate) fn set_app_command_executor(&mut self, executor: SharedAppCommandExecutor) {
        self.app_command_executor = Some(executor);
    }

    pub(crate) fn set_ui_command_executor(&mut self, executor: SharedUiCommandExecutor) {
        self.ui_command_executor = Some(executor);
    }

    pub(crate) fn take_pending_app_command_dispatch(
        &mut self,
    ) -> (Option<SharedAppCommandExecutor>, Vec<Command>) {
        (
            self.app_command_executor.clone(),
            self.pending_app_commands.take_batch(),
        )
    }

    fn dispatch_allowance(&self) -> crate::dispatch_queue::DispatchAllowance {
        crate::dispatch_queue::DispatchAllowance {
            commands: self.pending_app_commands.remaining(),
            ui_commands: self.pending_ui_commands.remaining(),
            effects: self.pending_app_effects.remaining(),
        }
    }
    fn enqueue_effects(&mut self, effects: Vec<crate::AppEffectRequest>) {
        for mut request in effects {
            request.bind_window(&self.effect_window);
            if self.effect_window.is_closed() {
                request.cancellation().cancel();
            } else {
                self.pending_app_effects.push(request);
            }
        }
    }
    fn report_queue_rejections(&mut self, report: &mut NativeViewInputDispatchReport) {
        let count = self
            .pending_app_commands
            .take_rejected()
            .saturating_add(self.pending_ui_commands.take_rejected())
            .saturating_add(self.pending_app_effects.take_rejected())
            .saturating_add(
                self.live_view
                    .as_ref()
                    .map_or(0, SharedLiveViewRuntime::take_queue_rejections),
            );
        if count > 0 {
            report.errors.push(format!("dispatch queue rejected {count} actions; use try_* admission to handle backpressure"));
        }
    }
    pub(crate) fn begin_deferred_dispatch(&self) -> Option<crate::app_effect::EffectTurn> {
        self.effect_window.begin_turn()
    }
    pub(crate) fn pop_pending_app_effect(&mut self) -> Option<crate::AppEffectRequest> {
        self.pending_app_effects.pop()
    }
    pub(crate) fn has_pending_dispatch(&self) -> bool {
        !self.effect_window.is_closed()
            && (!self.pending_app_effects.is_empty()
                || !self.pending_app_commands.is_empty()
                || !self.pending_ui_commands.is_empty())
    }
    /// Closes the window's action scope. In-flight results cannot call update.
    pub(crate) fn shutdown_dispatch(&mut self) {
        self.effect_window.close();
        if let Some(handle) = &self.invalidation_handle {
            let mut commands = handle
                .inner
                .commands
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            handle
                .inner
                .closed
                .store(true, std::sync::atomic::Ordering::Release);
            commands.clear();
        }
        while let Some(request) = self.pending_app_effects.pop() {
            request.cancellation().cancel();
        }
        self.pending_app_commands.clear();
        self.pending_ui_commands.clear();
    }

    /// Delivers one executed native-effect outcome back to the live view as a
    /// typed message. Desktop hosts call this once per dispatched request after
    /// the effect finished outside the route lock; outcomes arriving after the
    /// window was destroyed are dropped by the host before this is reached.
    pub(crate) fn dispatch_app_effect_outcome(
        &mut self,
        request: crate::AppEffectRequest,
        outcome: crate::AppEffectOutcome,
    ) -> NativeViewInputDispatchReport {
        if self.effect_window.is_closed() {
            return NativeViewInputDispatchReport::default();
        }
        let mut report = NativeViewInputDispatchReport {
            hit_target_count: self.hit_target_count(),
            focused_widget: self.focused_widget.map(|widget| widget.0),
            ..NativeViewInputDispatchReport::default()
        };
        #[cfg(feature = "text-input-core")]
        let mut text_edit_commands = Vec::new();

        let update = self.live_view.as_ref().map(|runtime| {
            runtime.dispatch_effect_with_allowance(request, outcome, self.dispatch_allowance())
        });
        report.app_effect_outcome_count = usize::from(update.is_some());
        let mut focus_request = None;
        let mut app_effect_executed = false;
        if let Some(update) = update.filter(|update| update.message_count > 0) {
            #[cfg(feature = "text-input-core")]
            text_edit_commands.extend(update.text_edit_commands.iter().copied());
            focus_request = update.focus_request;
            #[cfg(feature = "window-chrome")]
            report
                .window_commands
                .extend(update.window_commands.iter().copied());
            report.handled = true;
            report.message_count = update.message_count;
            report.app_command_count = update.commands.len();
            report.ui_command_count = update.ui_commands.len();
            report.quit_requested =
                update.quit_requested || update.commands.contains(&Command::Quit);

            if self.defer_app_command_execution {
                self.pending_app_commands.extend(update.commands);
            } else {
                let app_executor = self.app_command_executor.clone();
                for effect in update.commands {
                    if let Some(executor) = &app_executor {
                        match executor.dispatch(effect) {
                            Ok(_) => app_effect_executed = true,
                            Err(error) => report.errors.push(error.to_string()),
                        }
                    }
                }
            }
            report.app_effect_count += update.effects.len();
            self.enqueue_effects(update.effects);
            if self.defer_ui_command_execution {
                for effect in update.ui_commands {
                    report.ui_command_ids.push(effect.id.0);
                    self.pending_ui_commands.push(effect);
                }
            } else {
                let ui_executor = self.ui_command_executor.clone();
                for effect in update.ui_commands {
                    report.ui_command_ids.push(effect.id.0);
                    if let Some(executor) = &ui_executor {
                        if let Err(error) = executor.dispatch(effect) {
                            report.errors.push(error.to_string());
                        }
                    }
                }
            }
            if let Some(runtime) = &self.live_view {
                self.interaction_plan = Some(runtime.interaction_plan());
                if update.redraw {
                    report.redraw_plan = Some(runtime.draw_plan());
                }
            }
        }

        if app_effect_executed {
            self.refresh_live_view_after_app_effect(&mut report);
        }

        self.report_queue_rejections(&mut report);
        self.reconcile_modal_focus(&mut report);
        if self.focused_widget.is_some_and(|widget| {
            self.current_interaction_plan()
                .map_or(true, |plan| plan.hit_target_for_widget(widget).is_none())
        }) {
            self.focused_widget = None;
            self.text_edit = None;
            self.text_drag = None;
            self.ime_preedit = None;
            report.focus_visual_changed = true;
        }
        self.sync_text_edit();
        self.finish_dispatch_with_edits(
            report,
            focus_request,
            #[cfg(feature = "text-input-core")]
            text_edit_commands,
        )
    }

    #[cfg(all(feature = "accessibility", feature = "text-input-core"))]
    pub(crate) fn text_accessibility_range_rectangles(
        &self,
        widget: crate::WidgetId,
        selection: NativeTextSelection,
    ) -> Option<Vec<Rect>> {
        let target = self.focused_text_input_target()?;
        if target.widget != widget {
            return None;
        }
        #[cfg(feature = "password-box")]
        if target.kind == crate::ViewHitTargetKind::PasswordBox {
            return None;
        }
        let value = self.widget_text_value(widget)?;
        let state = self
            .text_edit
            .filter(|state| state.widget == widget)
            .unwrap_or_else(|| NativeTextEditState::at_end(widget, &value));
        let interaction = self.current_interaction_plan()?;
        let visual_target = native_text_visual_target(target, &interaction);
        let selection = selection.clamp(&value);
        let geometry = native_text_visual_geometry_in_viewport_with_backend(
            visual_target,
            &value,
            selection,
            state.first_visible_visual_row,
            state.horizontal_scroll_px,
            self.widget_text_wrap(widget),
            self.dpi,
            &self.text_shaping,
        );
        if selection.is_collapsed() {
            Some(vec![geometry.caret])
        } else {
            Some(geometry.selections)
        }
    }

    #[cfg(all(feature = "accessibility", feature = "text-input-core"))]
    pub(crate) fn text_accessibility_visible_range(
        &self,
    ) -> Option<(crate::WidgetId, std::ops::Range<usize>)> {
        let target = self.focused_text_input_target()?;
        #[cfg(feature = "password-box")]
        if target.kind == crate::ViewHitTargetKind::PasswordBox {
            return None;
        }
        let value = self.widget_text_value(target.widget)?;
        let state = self
            .text_edit
            .filter(|state| state.widget == target.widget)
            .unwrap_or_else(|| NativeTextEditState::at_end(target.widget, &value));
        let interaction = self.current_interaction_plan()?;
        Some((
            target.widget,
            native_text_visible_range_with_backend(
                native_text_visual_target(target, &interaction),
                &value,
                state.first_visible_visual_row,
                state.horizontal_scroll_px,
                self.widget_text_wrap(target.widget),
                self.dpi,
                &self.text_shaping,
            ),
        ))
    }

    #[cfg(all(feature = "accessibility", feature = "text-input-core"))]
    pub(crate) fn text_accessibility_index_for_point(
        &self,
        point: Point,
    ) -> Option<(crate::WidgetId, usize)> {
        let target = self.focused_text_input_target()?;
        #[cfg(feature = "password-box")]
        if target.kind == crate::ViewHitTargetKind::PasswordBox {
            return None;
        }
        let value = self.widget_text_value(target.widget)?;
        let state = self
            .text_edit
            .filter(|state| state.widget == target.widget)
            .unwrap_or_else(|| NativeTextEditState::at_end(target.widget, &value));
        let interaction = self.current_interaction_plan()?;
        let visual_target = native_text_visual_target(target, &interaction);
        Some((
            target.widget,
            native_text_index_for_point_in_viewport_with_backend(
                visual_target,
                &value,
                point,
                state.first_visible_visual_row,
                state.horizontal_scroll_px,
                self.widget_text_wrap(target.widget),
                self.dpi,
                &self.text_shaping,
            ),
        ))
    }

    pub(crate) fn take_pending_ui_command_dispatch(
        &mut self,
    ) -> (Option<SharedUiCommandExecutor>, Vec<UiCommand>) {
        (
            self.ui_command_executor.clone(),
            self.pending_ui_commands.take_batch(),
        )
    }

    #[cfg(test)]
    pub(crate) fn pending_ui_command_count(&self) -> usize {
        self.pending_ui_commands.len()
    }

    pub(crate) fn live_view_revision(&self) -> u64 {
        self.live_view
            .as_ref()
            .map(SharedLiveViewRuntime::revision)
            .unwrap_or(0)
    }

    pub(crate) fn refresh_live_view_after_app_effect(
        &mut self,
        report: &mut NativeViewInputDispatchReport,
    ) {
        let Some(runtime) = &self.live_view else {
            return;
        };
        let update = runtime.refresh();
        if !update.redraw {
            return;
        }
        self.interaction_plan = Some(runtime.interaction_plan());
        report.hit_target_count = self.hit_target_count();
        report.redraw_plan = Some(runtime.draw_plan());
    }

    pub(crate) fn into_backend_runtime(self) -> Option<Self> {
        if self.live_view.is_none()
            && (self.interaction_plan.is_none() || self.ui_command_view.is_none())
        {
            return None;
        }
        Some(self)
    }
}

#[allow(dead_code)]
pub(crate) fn dispatch_deferred_native_view_app_commands(
    report: &mut NativeViewInputDispatchReport,
    executor: Option<SharedAppCommandExecutor>,
    commands: Vec<Command>,
    turn: Option<&crate::app_effect::EffectTurn>,
) -> bool {
    let Some(executor) = executor else {
        return false;
    };
    let mut executed = false;
    for command in commands {
        if turn.is_some_and(|turn| !turn.is_alive()) {
            break;
        }
        match executor.dispatch(command) {
            Ok(_) => {
                report.handled = true;
                executed = true;
            }
            Err(error) => report.errors.push(error.to_string()),
        }
    }
    executed
}

fn rect_contains_rect(outer: Rect, inner: Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x.saturating_add(inner.width) <= outer.x.saturating_add(outer.width)
        && inner.y.saturating_add(inner.height) <= outer.y.saturating_add(outer.height)
}

fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x.saturating_add(b.width)
        && b.x < a.x.saturating_add(a.width)
        && a.y < b.y.saturating_add(b.height)
        && b.y < a.y.saturating_add(a.height)
}

#[allow(dead_code)]
pub(crate) fn record_draw_plan_smoke(
    report: &mut NativeWindowSmokeRunReport,
    draw_plans: &[Option<NativeDrawPlan>],
) {
    report.draw_plan_window_count = draw_plans.iter().filter(|plan| plan.is_some()).count();
    report.high_contrast_draw_plan_window_count = draw_plans
        .iter()
        .filter_map(|plan| plan.as_ref())
        .filter(|plan| plan.theme_mode == crate::ZsuiThemeMode::HighContrast)
        .count();
    report.draw_plan_requested = report.draw_plan_window_count > 0;
    report.draw_command_count = draw_plans
        .iter()
        .filter_map(|plan| plan.as_ref())
        .map(NativeDrawPlan::command_count)
        .sum();
    report.text_command_count = draw_plans
        .iter()
        .filter_map(|plan| plan.as_ref())
        .map(NativeDrawPlan::text_count)
        .sum();
    if report.draw_plan_requested {
        report.events.push(format!(
            "draw_plan_attached:{}:{}",
            report.draw_plan_window_count, report.draw_command_count
        ));
    }
}

#[allow(dead_code)]
pub(crate) fn record_native_view_input_smoke(
    report: &mut NativeWindowSmokeRunReport,
    runtime: &mut NativeViewInputRuntime,
    options: &NativeWindowSmokeRunOptions,
) {
    report.native_view_hit_target_count = runtime.hit_target_count();
    let ui_command_executor = runtime.ui_command_executor.clone();
    if options.native_view_click_points.is_empty() {
        return;
    }

    for point in &options.native_view_click_points {
        report.native_view_click_count += 1;
        let Some(event) = runtime
            .interaction_plan
            .as_ref()
            .and_then(|plan| plan.click_event_at(*point))
        else {
            report.native_view_unhandled_click_count += 1;
            report
                .events
                .push(format!("native_view_click_missed:{}:{}", point.x, point.y));
            continue;
        };

        report.native_view_event_count += 1;
        if let ViewEvent::Click { widget } = &event {
            report
                .events
                .push(format!("native_view_click:{}", widget.0));
        }

        let Some(view) = &mut runtime.ui_command_view else {
            report
                .events
                .push("native_view_event_without_ui_command_view".to_string());
            continue;
        };

        let mut event_cx = ViewEventCx::new();
        view.event(&mut event_cx, &event);
        let commands = event_cx.into_messages();
        report.native_view_message_count += commands.len();
        report.native_view_ui_command_count += commands.len();
        for command in commands {
            report.native_view_ui_command_ids.push(command.id.0);
            report
                .events
                .push(format!("native_view_ui_command:{}", command.id.0));
            match &ui_command_executor {
                Some(executor) => match executor.dispatch(command) {
                    Ok(events) => {
                        report.native_view_ui_command_executed_count += 1;
                        report.native_view_ui_command_event_count += events.len();
                    }
                    Err(err) => {
                        report.native_view_ui_command_failed_count += 1;
                        report.native_view_ui_command_errors.push(err.to_string());
                    }
                },
                None => report.native_view_ui_command_unhandled_count += 1,
            }
        }
    }
}

#[allow(dead_code)]
pub(crate) fn record_native_view_text_input_script_evidence(
    report: &mut NativeWindowSmokeRunReport,
    inputs: &[NativeViewSmokeInput],
) {
    for input in inputs {
        match input {
            NativeViewSmokeInput::Text(text) => report
                .native_view_text_input_script_evidence
                .push(NativeTextInputScriptEvidence::from_text(text)),
            NativeViewSmokeInput::ImePreedit { text, .. } => report
                .native_view_ime_preedit_script_evidence
                .push(NativeTextInputScriptEvidence::from_text(text)),
            NativeViewSmokeInput::ImeCommit(text) => report
                .native_view_ime_commit_script_evidence
                .push(NativeTextInputScriptEvidence::from_text(text)),
            _ => {}
        }
    }
}

pub(crate) fn native_view_smoke_input_dispatch_count(inputs: &[NativeViewSmokeInput]) -> usize {
    inputs
        .iter()
        .map(|input| match input {
            NativeViewSmokeInput::Click(_) | NativeViewSmokeInput::ClickWidget(_) => 2,
            NativeViewSmokeInput::Drag { .. }
            | NativeViewSmokeInput::DragWidget(_)
            | NativeViewSmokeInput::PointerDrag { .. } => 3,
            _ => 1,
        })
        .sum()
}

#[allow(dead_code)]
pub(crate) fn record_native_view_input_reports(
    report: &mut NativeWindowSmokeRunReport,
    inputs: &[NativeViewSmokeInput],
    dispatches: &[NativeViewInputDispatchReport],
    backend: &str,
) {
    record_native_view_text_input_script_evidence(report, inputs);
    let mut dispatch_index: usize = 0;
    for input in inputs {
        let dispatch_count = match input {
            NativeViewSmokeInput::Click(_) | NativeViewSmokeInput::ClickWidget(_) => 2,
            NativeViewSmokeInput::Drag { .. }
            | NativeViewSmokeInput::DragWidget(_)
            | NativeViewSmokeInput::PointerDrag { .. } => 3,
            _ => 1,
        };
        let end = dispatch_index
            .saturating_add(dispatch_count)
            .min(dispatches.len());
        let input_dispatches = &dispatches[dispatch_index..end];
        dispatch_index = end;
        let handled = input_dispatches.iter().any(|dispatch| dispatch.handled);
        #[cfg(feature = "canvas")]
        {
            let event_count = input_dispatches
                .iter()
                .map(|dispatch| dispatch.canvas_pointer_event_count)
                .sum::<usize>();
            report.native_view_canvas_pointer_event_count += event_count;
            if event_count >= 3
                && matches!(
                    input,
                    NativeViewSmokeInput::Drag { .. }
                        | NativeViewSmokeInput::DragWidget(_)
                        | NativeViewSmokeInput::PointerDrag { .. }
                )
                && input_dispatches
                    .last()
                    .is_some_and(|dispatch| !dispatch.canvas_pointer_drag_active)
            {
                report.native_view_canvas_pointer_drag_count += 1;
            }
        }
        #[cfg(feature = "virtual-list")]
        if matches!(
            input,
            NativeViewSmokeInput::Drag { .. }
                | NativeViewSmokeInput::DragWidget(_)
                | NativeViewSmokeInput::PointerDrag { .. }
        ) && input_dispatches
            .iter()
            .any(|dispatch| dispatch.items_repeater_scrollbar_drag_active)
            && input_dispatches
                .iter()
                .any(|dispatch| dispatch.items_repeater_viewport_changed)
            && input_dispatches
                .last()
                .is_some_and(|dispatch| !dispatch.items_repeater_scrollbar_drag_active)
        {
            report.native_view_items_repeater_scrollbar_drag_count += 1;
        }
        #[cfg(feature = "scroll")]
        if matches!(
            input,
            NativeViewSmokeInput::Drag { .. }
                | NativeViewSmokeInput::DragWidget(_)
                | NativeViewSmokeInput::PointerDrag { .. }
        ) && input_dispatches
            .iter()
            .any(|dispatch| dispatch.scrollbar_drag_active)
            && input_dispatches
                .last()
                .is_some_and(|dispatch| !dispatch.scrollbar_drag_active)
        {
            report.native_view_scrollbar_drag_count += 1;
        }

        match input {
            NativeViewSmokeInput::Move(_) => report.native_view_pointer_move_count += 1,
            NativeViewSmokeInput::Click(_) | NativeViewSmokeInput::ClickWidget(_) => {
                report.native_view_click_count += 1;
                report.native_view_unhandled_click_count += usize::from(!handled);
                report.native_view_pointer_down_count += 1;
                report.native_view_pointer_up_count += 1;
            }
            NativeViewSmokeInput::Drag { .. } | NativeViewSmokeInput::DragWidget(_) => {
                report.native_view_pointer_down_count += 1;
                report.native_view_pointer_move_count += 1;
                report.native_view_pointer_up_count += 1;
                if input_dispatches.iter().any(|dispatch| {
                    dispatch.text_drag_active || dispatch.text_drag_scroll_count > 0
                }) {
                    report.native_view_text_drag_count += 1;
                }
            }
            NativeViewSmokeInput::PointerDrag { .. } => {
                report.native_view_pointer_down_count += 1;
                report.native_view_pointer_move_count += 1;
                report.native_view_pointer_up_count += 1;
            }
            NativeViewSmokeInput::Text(_) => {
                report.native_view_text_input_count += usize::from(handled);
            }
            NativeViewSmokeInput::ImePreedit { .. } => {
                report.native_view_ime_preedit_update_count += input_dispatches
                    .iter()
                    .filter(|dispatch| dispatch.ime_preedit_updated)
                    .count();
            }
            NativeViewSmokeInput::ImeCommit(_) => {
                report.native_view_ime_commit_count += input_dispatches
                    .iter()
                    .filter(|dispatch| dispatch.ime_committed)
                    .count();
            }
            NativeViewSmokeInput::ImeCancel => {
                report.native_view_ime_cancel_count += input_dispatches
                    .iter()
                    .filter(|dispatch| dispatch.ime_cancelled)
                    .count();
            }
            NativeViewSmokeInput::KeyDown(key) => {
                report.native_view_key_down_count += 1;
                if native_view_key_is_text_navigation(*key) {
                    let dispatch = input_dispatches.last();
                    report.native_view_text_navigation_evidence.push(
                        NativeTextNavigationEvidence {
                            backend: backend.to_string(),
                            key: *key,
                            handled,
                            caret: dispatch.and_then(|dispatch| dispatch.text_caret),
                            selection: dispatch.and_then(|dispatch| dispatch.text_selection),
                        },
                    );
                }
                if handled {
                    if native_view_key_is_text_navigation(*key) {
                        report.native_view_text_navigation_count += 1;
                    }
                    if matches!(key, NativeViewKey::Enter | NativeViewKey::Space) {
                        report.native_view_keyboard_activation_count += 1;
                    }
                    if *key == NativeViewKey::Tab {
                        report.native_view_focus_traversal_count += 1;
                    }
                } else {
                    report.native_view_unhandled_key_count += 1;
                }
            }
            NativeViewSmokeInput::Scroll { .. } => {
                if handled {
                    report.native_view_scroll_count += 1;
                } else {
                    report.native_view_unhandled_scroll_count += 1;
                }
            }
            NativeViewSmokeInput::WindowCloseRequest => {}
        }
        report.events.push(format!(
            "{backend}_proof_input:{}:{}",
            match input {
                NativeViewSmokeInput::Move(_) => "move",
                NativeViewSmokeInput::Click(_) | NativeViewSmokeInput::ClickWidget(_) => "click",
                NativeViewSmokeInput::Drag { .. } | NativeViewSmokeInput::DragWidget(_) => "drag",
                NativeViewSmokeInput::PointerDrag { .. } => "pointer_drag",
                NativeViewSmokeInput::Text(_) => "text",
                NativeViewSmokeInput::ImePreedit { .. } => "ime_preedit",
                NativeViewSmokeInput::ImeCommit(_) => "ime_commit",
                NativeViewSmokeInput::ImeCancel => "ime_cancel",
                NativeViewSmokeInput::KeyDown(_) => "key_down",
                NativeViewSmokeInput::Scroll { .. } => "scroll",
                NativeViewSmokeInput::WindowCloseRequest => "window_close_request",
            },
            if handled { "handled" } else { "unhandled" }
        ));
    }

    for dispatch in dispatches {
        report.native_view_event_count += usize::from(dispatch.handled);
        report.native_view_message_count += dispatch.message_count;
        report.native_view_app_command_count += dispatch.app_command_count;
        report.native_view_ui_command_count += dispatch.ui_command_count;
        report
            .native_view_ui_command_ids
            .extend(dispatch.ui_command_ids.iter().copied());
        report.native_view_window_close_request_count += dispatch.window_close_request_count;
        report.native_view_window_close_veto_count += dispatch.window_close_veto_count;
        report.native_view_hit_target_count = report
            .native_view_hit_target_count
            .max(dispatch.hit_target_count);
        report.native_view_focused_widget = dispatch.focused_widget;
        report.native_view_focus_count += usize::from(dispatch.focus_visual_changed);
        report.native_view_focus_visual_count += usize::from(dispatch.focus_visual_changed);
        report.native_view_text_selection_change_count +=
            usize::from(dispatch.text_selection_changed);
        report.native_view_text_selection = dispatch
            .text_selection
            .or(report.native_view_text_selection);
        report.native_view_text_caret = dispatch.text_caret.or(report.native_view_text_caret);
        if dispatch.ime_preedit_updated || dispatch.ime_committed || dispatch.ime_cancelled {
            report.native_view_ime_caret_rect_observation_count +=
                usize::from(dispatch.ime_caret_rect.is_some());
            report.native_view_ime_preedit_active = dispatch.ime_preedit_text.is_some();
            report.native_view_ime_selection = dispatch.ime_selection;
            report.native_view_ime_caret_rect = dispatch
                .ime_caret_rect
                .or(report.native_view_ime_caret_rect);
        }
        report.native_view_text_drag_scroll_count += dispatch.text_drag_scroll_count;
        report.native_view_quit_requested |= dispatch.quit_requested;
        report
            .native_view_app_command_errors
            .extend(dispatch.errors.iter().cloned());
        #[cfg(feature = "text-input-core")]
        {
            report.native_view_text_edit_command_count += dispatch.text_edit_command_count;
            report.native_view_text_clipboard_read_count += dispatch.text_clipboard_read_count;
            report.native_view_text_clipboard_write_count += dispatch.text_clipboard_write_count;
            report.native_view_text_undo_count += dispatch.text_undo_count;
            report.native_view_text_redo_count += dispatch.text_redo_count;
        }
        #[cfg(feature = "slider")]
        {
            report.native_view_slider_value_change_count +=
                usize::from(dispatch.slider_value_changed);
            report.native_view_slider_drag_count += usize::from(dispatch.slider_drag_active);
        }
        #[cfg(feature = "virtual-list")]
        {
            report.native_view_items_repeater_viewport_change_count +=
                usize::from(dispatch.items_repeater_viewport_changed);
        }
        #[cfg(feature = "color-picker")]
        {
            report.native_view_color_picker_value_change_count +=
                usize::from(dispatch.color_picker_value_changed);
            report.native_view_color_picker_channel_change_count +=
                usize::from(dispatch.color_picker_channel_changed);
            report.native_view_color_picker_expanded_change_count +=
                usize::from(dispatch.color_picker_expanded_changed);
            report.native_view_color_picker_drag_count +=
                usize::from(dispatch.color_picker_drag_active);
        }
        #[cfg(feature = "radio")]
        {
            report.native_view_radio_selection_count +=
                usize::from(dispatch.radio_selection_changed);
            report.native_view_radio_keyboard_selection_count +=
                usize::from(dispatch.radio_keyboard_selection_changed);
            report.native_view_radio_keyboard_focus_only_count +=
                usize::from(dispatch.radio_keyboard_focus_only);
        }
        #[cfg(feature = "auto-suggest")]
        {
            report.native_view_auto_suggest_expanded_change_count +=
                usize::from(dispatch.auto_suggest_expanded_changed);
            report.native_view_auto_suggest_highlight_change_count +=
                usize::from(dispatch.auto_suggest_highlight_changed);
            report.native_view_auto_suggest_submit_count +=
                usize::from(dispatch.auto_suggest_submitted);
            report.native_view_auto_suggest_clear_count +=
                usize::from(dispatch.auto_suggest_cleared);
        }
        #[cfg(feature = "tree")]
        {
            report.native_view_tree_expansion_change_count +=
                usize::from(dispatch.tree_expansion_changed);
            report.native_view_tree_selection_count += usize::from(dispatch.tree_selection_changed);
            report.native_view_tree_invoke_count += usize::from(dispatch.tree_invoked);
        }
        #[cfg(feature = "grid-view")]
        {
            report.native_view_grid_view_selection_count +=
                usize::from(dispatch.grid_view_selection_changed);
            report.native_view_grid_view_invoke_count += usize::from(dispatch.grid_view_invoked);
        }
        #[cfg(feature = "table")]
        {
            report.native_view_table_sort_count += usize::from(dispatch.table_sort_changed);
            report.native_view_table_selection_count +=
                usize::from(dispatch.table_selection_changed);
            report.native_view_table_invoke_count += usize::from(dispatch.table_invoked);
        }
        #[cfg(feature = "dialog")]
        {
            report.native_view_content_dialog_focus_count +=
                usize::from(dispatch.content_dialog_focus_changed);
            report.native_view_content_dialog_response_count +=
                usize::from(dispatch.content_dialog_responded);
        }
        #[cfg(feature = "command-palette")]
        {
            report.native_view_command_palette_query_change_count +=
                usize::from(dispatch.command_palette_query_changed);
            report.native_view_command_palette_highlight_change_count +=
                usize::from(dispatch.command_palette_highlight_changed);
            report.native_view_command_palette_invoke_count +=
                usize::from(dispatch.command_palette_invoked);
            report.native_view_command_palette_open_change_count +=
                usize::from(dispatch.command_palette_open_changed);
            report.native_view_command_palette_clear_count +=
                usize::from(dispatch.command_palette_cleared);
        }
        #[cfg(feature = "menu-flyout")]
        {
            report.native_view_menu_flyout_highlight_change_count +=
                usize::from(dispatch.menu_flyout_highlight_changed);
            report.native_view_menu_flyout_submenu_change_count +=
                usize::from(dispatch.menu_flyout_submenu_changed);
            report.native_view_menu_flyout_invoke_count +=
                usize::from(dispatch.menu_flyout_invoked);
            report.native_view_menu_flyout_open_change_count +=
                usize::from(dispatch.menu_flyout_open_changed);
        }
        #[cfg(feature = "toast")]
        {
            report.native_view_toast_focus_count += usize::from(dispatch.toast_focus_changed);
            report.native_view_toast_response_count += usize::from(dispatch.toast_responded);
        }
        #[cfg(feature = "info-bar")]
        {
            report.native_view_info_bar_focus_count += usize::from(dispatch.info_bar_focus_changed);
            report.native_view_info_bar_event_count +=
                usize::from(dispatch.info_bar_event.is_some());
        }
        #[cfg(feature = "teaching-tip")]
        {
            report.native_view_teaching_tip_focus_count +=
                usize::from(dispatch.teaching_tip_focus_changed);
            report.native_view_teaching_tip_response_count +=
                usize::from(dispatch.teaching_tip_response.is_some());
        }
        #[cfg(feature = "breadcrumb")]
        {
            report.native_view_breadcrumb_focus_count +=
                usize::from(dispatch.breadcrumb_focus_changed);
            report.native_view_breadcrumb_expanded_change_count +=
                usize::from(dispatch.breadcrumb_expanded_changed);
            report.native_view_breadcrumb_selection_count +=
                usize::from(dispatch.breadcrumb_selection.is_some());
        }
        #[cfg(feature = "combo")]
        {
            report.native_view_combo_expanded_change_count +=
                usize::from(dispatch.combo_expanded_changed);
            report.native_view_combo_selection_count +=
                usize::from(dispatch.combo_selection_changed);
            report.native_view_combo_keyboard_selection_count +=
                usize::from(dispatch.combo_keyboard_selection_changed);
            report.native_view_combo_type_ahead_match_count +=
                usize::from(dispatch.combo_type_ahead_matched);
            report.native_view_combo_scroll_count += usize::from(dispatch.combo_scrolled);
        }
        #[cfg(feature = "tabs")]
        {
            report.native_view_tab_selection_count += usize::from(dispatch.tab_selection_changed);
            report.native_view_tab_keyboard_selection_count +=
                usize::from(dispatch.tab_keyboard_selection_changed);
            report.native_view_tab_keyboard_focus_only_count +=
                usize::from(dispatch.tab_keyboard_focus_only);
        }
    }
}

#[derive(Debug, Clone)]
pub struct NativeWindowBuilder {
    app_name: String,
    window: WindowSpec,
    draw_plan: Option<NativeDrawPlan>,
    view_interaction_plan: Option<ViewInteractionPlan>,
    view_ui_command_tree: Option<ViewNode<UiCommand>>,
    view_layout_node_count: usize,
    shell_runtime: Option<ZsShellRuntime>,
    live_view_runtime: Option<SharedLiveViewRuntime>,
    invalidation_handle: Option<UiInvalidationHandle>,
    resource_policy: NativeWindowResourcePolicy,
    window_close_request_command: Option<Command>,
    app_command_executor: Option<SharedAppCommandExecutor>,
    ui_command_executor: Option<SharedUiCommandExecutor>,
}

impl PartialEq for NativeWindowBuilder {
    fn eq(&self, other: &Self) -> bool {
        self.app_name == other.app_name
            && self.window == other.window
            && self.draw_plan == other.draw_plan
            && self.view_interaction_plan == other.view_interaction_plan
            && self.view_ui_command_tree.is_some() == other.view_ui_command_tree.is_some()
            && self.view_layout_node_count == other.view_layout_node_count
            && self.shell_runtime == other.shell_runtime
            && self.live_view_runtime == other.live_view_runtime
            && self.invalidation_handle == other.invalidation_handle
            && self.resource_policy == other.resource_policy
            && self.window_close_request_command == other.window_close_request_command
            && self.app_command_executor == other.app_command_executor
            && self.ui_command_executor == other.ui_command_executor
    }
}

impl NativeWindowBuilder {
    /// Registers native child declarations without exposing platform handles.
    #[cfg(feature = "native-host")]
    pub fn native_hosts(mut self, hosts: crate::NativeHosts) -> Self {
        self.window.native_hosts = hosts;
        self
    }
    /// Uses system caption buttons above a View-owned title area.
    #[cfg(feature = "window-chrome")]
    pub fn integrated_title_bar(mut self, title_bar: crate::IntegratedTitleBar) -> Self {
        self.window.integration.title_bar = Some(title_bar);
        self.window.custom_title_bar = true;
        self
    }

    /// Chooses an opaque or per-pixel-alpha presentation surface.
    #[cfg(feature = "window-surface")]
    pub fn surface(mut self, surface: crate::WindowSurface) -> Self {
        self.window.integration.surface = surface;
        self.window.transparent = surface != crate::WindowSurface::Opaque;
        self
    }

    /// Chooses normal or non-activating desktop stacking.
    #[cfg(feature = "desktop-layer")]
    pub fn layer(mut self, layer: crate::WindowLayer) -> Self {
        self.window.integration.layer = layer;
        self
    }

    /// Selects the optional Windows raster backend.
    #[cfg(feature = "windows-direct2d")]
    pub fn renderer(mut self, renderer: crate::WindowRenderer) -> Self {
        self.window.integration.renderer = renderer;
        self
    }

    /// Registers a system-wide shortcut for this window's command handler.
    #[cfg(feature = "hotkey")]
    pub fn global_hotkey(mut self, spec: crate::HotkeySpec) -> Self {
        self.window.global_hotkeys.push(spec);
        self
    }

    pub fn new(title: impl Into<String>) -> Self {
        let title = title.into();
        Self {
            app_name: title.clone(),
            window: Window::new(title),
            draw_plan: None,
            view_interaction_plan: None,
            view_ui_command_tree: None,
            view_layout_node_count: 0,
            shell_runtime: None,
            live_view_runtime: None,
            invalidation_handle: None,
            resource_policy: NativeWindowResourcePolicy::default(),
            window_close_request_command: None,
            app_command_executor: None,
            ui_command_executor: None,
        }
    }

    pub fn app_name(mut self, app_name: impl Into<String>) -> Self {
        self.app_name = app_name.into();
        self
    }

    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.window = self.window.size(width, height);
        if let Some(runtime) = &mut self.shell_runtime {
            runtime.set_surface(
                Rect {
                    x: 0,
                    y: 0,
                    width: width as i32,
                    height: height as i32,
                },
                Dpi::standard(),
            );
            self.draw_plan = Some(runtime.draw_plan());
        }
        if let Some(runtime) = &self.live_view_runtime {
            runtime.set_surface(
                Rect {
                    x: 0,
                    y: 0,
                    width: width as i32,
                    height: height as i32,
                },
                Dpi::standard(),
            );
            self.view_interaction_plan = Some(runtime.interaction_plan());
            self.draw_plan = Some(runtime.draw_plan());
        }
        self
    }

    pub fn min_size(mut self, width: u32, height: u32) -> Self {
        self.window = self.window.min_size(width, height);
        self
    }

    pub fn visible(mut self, visible: bool) -> Self {
        self.window = self.window.visible(visible);
        self
    }

    pub fn resource_policy(mut self, policy: NativeWindowResourcePolicy) -> Self {
        self.resource_policy = policy;
        self
    }

    /// Connects a thread-safe, non-visual rebuild request handle to this
    /// window's stateful View runtime.
    ///
    /// Native hosts translate a pending request into one event-loop wake and
    /// repaint. The handle adds no timer and does not need a View node. Attach
    /// one distinct handle per stateful window; fixed Views and DrawPlans are
    /// rejected when the builder is finalized.
    pub fn invalidation_handle(mut self, handle: UiInvalidationHandle) -> Self {
        self.invalidation_handle = Some(handle);
        self
    }

    /// Releases a stateful View and transient UI caches while the native
    /// window is hidden or minimized. Application state, command routing and
    /// app-owned monitoring services stay alive.
    pub fn release_view_when_hidden(self) -> Self {
        self.resource_policy(NativeWindowResourcePolicy::ReleaseViewWhenHidden)
    }

    pub fn resizable(mut self, resizable: bool) -> Self {
        self.window = self.window.resizable(resizable);
        self
    }

    pub fn decorations(mut self, decorations: bool) -> Self {
        self.window = self.window.decorations(decorations);
        self
    }

    /// Draws the title bar in the View; see `WindowSpec::custom_title_bar`.
    #[cfg(feature = "window-chrome")]
    pub fn custom_title_bar(mut self, custom_title_bar: bool) -> Self {
        self.window = self.window.custom_title_bar(custom_title_bar);
        self
    }

    pub fn always_on_top(mut self, always_on_top: bool) -> Self {
        self.window = self.window.always_on_top(always_on_top);
        self
    }

    pub fn transparent(mut self, transparent: bool) -> Self {
        self.window = self.window.transparent(transparent);
        self
    }

    pub fn icon_path(mut self, icon_path: impl Into<String>) -> Self {
        self.window = self.window.icon_path(icon_path);
        self
    }

    pub fn menu(mut self, menu: MenuSpec) -> Self {
        self.window = self.window.menu(menu);
        self
    }

    /// Routes a native title-bar close request through the stateful view's
    /// typed application-command mapper. An unmapped command keeps normal OS
    /// behavior; a mapped update approves closing by calling [`AppCx::quit`]
    /// and otherwise vetoes the request.
    pub fn on_close_requested(mut self, command: Command) -> Self {
        self.window_close_request_command = Some(command);
        self
    }

    pub fn draw_plan(mut self, draw_plan: NativeDrawPlan) -> Self {
        self.draw_plan = Some(draw_plan);
        self.view_interaction_plan = None;
        self.view_ui_command_tree = None;
        self.view_layout_node_count = 0;
        self.shell_runtime = None;
        self.live_view_runtime = None;
        self
    }

    pub fn view<Msg: Clone>(mut self, mut view: ViewNode<Msg>) -> Self {
        let mut layout_cx = ViewLayoutCx::new(
            Rect {
                x: 0,
                y: 0,
                width: self.window.width as i32,
                height: self.window.height as i32,
            },
            Dpi::standard(),
        );
        let layout = view.layout(&mut layout_cx);
        let mut paint_cx = ViewPaintCx::new(Dpi::standard());
        view.paint(&mut paint_cx);
        self.view_interaction_plan = Some(view.interaction_plan());
        self.view_ui_command_tree = None;
        self.view_layout_node_count = layout.children.len();
        self.draw_plan = Some(paint_cx.into_plan());
        self.shell_runtime = None;
        self.live_view_runtime = None;
        self
    }

    pub fn ui_command_view(mut self, mut view: ViewNode<UiCommand>) -> Self {
        let mut layout_cx = ViewLayoutCx::new(
            Rect {
                x: 0,
                y: 0,
                width: self.window.width as i32,
                height: self.window.height as i32,
            },
            Dpi::standard(),
        );
        let layout = view.layout(&mut layout_cx);
        let mut paint_cx = ViewPaintCx::new(Dpi::standard());
        view.paint(&mut paint_cx);
        self.view_interaction_plan = Some(view.interaction_plan());
        self.view_layout_node_count = layout.children.len();
        self.draw_plan = Some(paint_cx.into_plan());
        self.view_ui_command_tree = Some(view);
        self.shell_runtime = None;
        self.live_view_runtime = None;
        self
    }

    pub fn stateful_view<State, Msg, ViewFn, UpdateFn>(
        mut self,
        state: State,
        view_fn: ViewFn,
        update_fn: UpdateFn,
    ) -> Self
    where
        State: Send + 'static,
        Msg: Clone + Send + 'static,
        ViewFn: Fn(&State) -> ViewNode<Msg> + Send + 'static,
        UpdateFn: Fn(&mut State, Msg, &mut AppCx) + Send + 'static,
    {
        let runtime = live_view_runtime(
            state,
            view_fn,
            update_fn,
            Rect {
                x: 0,
                y: 0,
                width: self.window.width as i32,
                height: self.window.height as i32,
            },
            Dpi::standard(),
        );
        let interaction_plan = runtime.interaction_plan();
        self.view_layout_node_count = interaction_plan.hit_target_count();
        self.view_interaction_plan = Some(interaction_plan);
        self.draw_plan = Some(runtime.draw_plan());
        self.view_ui_command_tree = None;
        self.shell_runtime = None;
        self.live_view_runtime = Some(runtime);
        self
    }

    /// Installs a stateful view whose typed update function also receives
    /// commands produced by the native window menu.
    pub fn stateful_view_with_app_commands<State, Msg, ViewFn, UpdateFn, CommandFn>(
        mut self,
        state: State,
        view_fn: ViewFn,
        update_fn: UpdateFn,
        command_fn: CommandFn,
    ) -> Self
    where
        State: Send + 'static,
        Msg: Clone + Send + 'static,
        ViewFn: Fn(&State) -> ViewNode<Msg> + Send + 'static,
        UpdateFn: Fn(&mut State, Msg, &mut AppCx) + Send + 'static,
        CommandFn: Fn(&Command) -> Option<Msg> + Send + 'static,
    {
        let runtime = live_view_runtime_with_app_commands(
            state,
            view_fn,
            update_fn,
            command_fn,
            Rect {
                x: 0,
                y: 0,
                width: self.window.width as i32,
                height: self.window.height as i32,
            },
            Dpi::standard(),
        );
        let interaction_plan = runtime.interaction_plan();
        self.view_layout_node_count = interaction_plan.hit_target_count();
        self.view_interaction_plan = Some(interaction_plan);
        self.draw_plan = Some(runtime.draw_plan());
        self.view_ui_command_tree = None;
        self.shell_runtime = None;
        self.live_view_runtime = Some(runtime);
        self
    }

    pub fn app_command_executor(mut self, executor: impl AppCommandExecutor + 'static) -> Self {
        self.app_command_executor = Some(SharedAppCommandExecutor::new(executor));
        self
    }

    pub fn shared_app_command_executor(mut self, executor: SharedAppCommandExecutor) -> Self {
        self.app_command_executor = Some(executor);
        self
    }

    pub fn ui_command_executor(mut self, executor: impl UiCommandExecutor + 'static) -> Self {
        self.ui_command_executor = Some(SharedUiCommandExecutor::new(executor));
        self
    }

    pub fn shared_ui_command_executor(mut self, executor: SharedUiCommandExecutor) -> Self {
        self.ui_command_executor = Some(executor);
        self
    }

    pub fn shell_layout(mut self, spec: ZsShellLayoutSpec) -> Self {
        let runtime = ZsShellRuntime::new(
            spec,
            Rect {
                x: 0,
                y: 0,
                width: self.window.width as i32,
                height: self.window.height as i32,
            },
            Dpi::standard(),
        );
        self.draw_plan = Some(runtime.draw_plan());
        self.view_interaction_plan = None;
        self.view_ui_command_tree = None;
        self.view_layout_node_count = 0;
        self.shell_runtime = Some(runtime);
        self.live_view_runtime = None;
        self
    }

    pub fn window_spec(&self) -> &WindowSpec {
        &self.window
    }

    #[allow(dead_code)] // Optional backend extension implementations.
    pub(crate) fn window_spec_mut(&mut self) -> &mut WindowSpec {
        &mut self.window
    }

    pub fn native_draw_plan(&self) -> Option<&NativeDrawPlan> {
        self.draw_plan.as_ref()
    }

    pub fn native_view_interaction_plan(&self) -> Option<&ViewInteractionPlan> {
        self.view_interaction_plan.as_ref()
    }

    pub const fn native_view_has_ui_command_routing(&self) -> bool {
        self.view_ui_command_tree.is_some()
    }

    pub const fn view_layout_node_count(&self) -> usize {
        self.view_layout_node_count
    }

    pub fn native_shell_runtime(&self) -> Option<&ZsShellRuntime> {
        self.shell_runtime.as_ref()
    }

    pub fn native_live_view_runtime(&self) -> Option<&SharedLiveViewRuntime> {
        self.live_view_runtime.as_ref()
    }

    pub const fn native_resource_policy(&self) -> NativeWindowResourcePolicy {
        self.resource_policy
    }

    pub fn native_window_close_request_command(&self) -> Option<&Command> {
        self.window_close_request_command.as_ref()
    }

    pub fn native_app_command_executor(&self) -> Option<&SharedAppCommandExecutor> {
        self.app_command_executor.as_ref()
    }

    pub fn native_ui_command_executor(&self) -> Option<&SharedUiCommandExecutor> {
        self.ui_command_executor.as_ref()
    }

    pub fn build(self) -> ZsuiResult<ZsuiApp> {
        self.window
            .integration
            .validate(self.window.decorations, self.window.always_on_top)?;
        if self.invalidation_handle.is_some() && self.live_view_runtime.is_none() {
            return Err(ZsuiError::invalid_spec(
                "invalidation_handle",
                "a non-visual invalidation handle requires stateful_view/stateful content; a fixed View or DrawPlan cannot be rebuilt",
            ));
        }
        app(self.app_name).window(self.window).build()
    }

    pub fn run(mut self) -> ZsuiResult<ZsuiAppRuntime> {
        let draw_plan = self.draw_plan.take();
        let view_runtime = self.native_view_input_runtime();
        let shell_runtime = self.shell_runtime.take();
        let app = self.build()?;
        let mut host = NativeWindowHost {
            consume_launch_state: true,
            ..NativeWindowHost::new()
        };
        host.set_next_window_draw_plan(draw_plan);
        host.set_next_window_view_runtime(view_runtime);
        host.set_next_window_shell_runtime(shell_runtime);
        app.run_with_host(&mut host)
    }

    pub fn run_smoke(
        mut self,
        options: NativeWindowSmokeRunOptions,
    ) -> ZsuiResult<NativeWindowSmokeRunReport> {
        let draw_plan = self.draw_plan.take();
        let view_runtime = self.native_view_input_runtime();
        let shell_runtime = self.shell_runtime.take();
        let app = self.build()?;
        let mut host = NativeWindowHost::new();
        for window in &app.windows {
            host.create_main_window(window)?;
        }
        host.set_window_draw_plan(0, draw_plan);
        crate::desktop_runtime::run_smoke_event_loop(
            host.windows,
            host.draw_plans,
            view_runtime,
            shell_runtime,
            options,
        )
    }

    pub(crate) fn native_view_input_runtime(&self) -> NativeViewInputRuntime {
        let mut runtime = NativeViewInputRuntime::new(
            Rect {
                x: 0,
                y: 0,
                width: self.window.width as i32,
                height: self.window.height as i32,
            },
            self.view_interaction_plan.clone(),
            self.view_ui_command_tree.clone(),
            self.live_view_runtime.clone(),
            self.resource_policy,
            self.window_close_request_command.clone(),
            self.app_command_executor.clone(),
            self.ui_command_executor.clone(),
        );
        runtime.set_invalidation_handle(self.invalidation_handle.clone());
        runtime
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NativeWindowContentMissing;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NativeWindowContentReady;

#[derive(Debug, Clone)]
pub struct TypedNativeWindowBuilder<ContentState> {
    inner: NativeWindowBuilder,
    content_state: std::marker::PhantomData<fn() -> ContentState>,
}

impl<ContentState> PartialEq for TypedNativeWindowBuilder<ContentState> {
    fn eq(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}

impl TypedNativeWindowBuilder<NativeWindowContentMissing> {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            inner: NativeWindowBuilder::new(title),
            content_state: std::marker::PhantomData,
        }
    }
}

impl<ContentState> TypedNativeWindowBuilder<ContentState> {
    /// Registers handle-free native child providers.
    #[cfg(feature = "native-host")]
    pub fn native_hosts(mut self, hosts: crate::NativeHosts) -> Self {
        self.inner = self.inner.native_hosts(hosts);
        self
    }
    /// Uses a system-integrated title area.
    #[cfg(feature = "window-chrome")]
    pub fn integrated_title_bar(mut self, title: crate::IntegratedTitleBar) -> Self {
        self.inner = self.inner.integrated_title_bar(title);
        self
    }
    /// Selects the native surface policy.
    #[cfg(feature = "window-surface")]
    pub fn surface(mut self, surface: crate::WindowSurface) -> Self {
        self.inner = self.inner.surface(surface);
        self
    }
    /// Selects the native window layer.
    #[cfg(feature = "desktop-layer")]
    pub fn layer(mut self, layer: crate::WindowLayer) -> Self {
        self.inner = self.inner.layer(layer);
        self
    }
    /// Selects the Windows renderer.
    #[cfg(feature = "windows-direct2d")]
    pub fn renderer(mut self, renderer: crate::WindowRenderer) -> Self {
        self.inner = self.inner.renderer(renderer);
        self
    }
    /// Registers a system-wide keyboard shortcut.
    #[cfg(feature = "hotkey")]
    pub fn global_hotkey(mut self, hotkey: crate::HotkeySpec) -> Self {
        self.inner = self.inner.global_hotkey(hotkey);
        self
    }
    pub fn app_name(mut self, app_name: impl Into<String>) -> Self {
        self.inner = self.inner.app_name(app_name);
        self
    }

    pub fn size(mut self, width: u32, height: u32) -> Self {
        self.inner = self.inner.size(width, height);
        self
    }

    pub fn min_size(mut self, width: u32, height: u32) -> Self {
        self.inner = self.inner.min_size(width, height);
        self
    }

    pub fn visible(mut self, visible: bool) -> Self {
        self.inner = self.inner.visible(visible);
        self
    }

    pub fn resource_policy(mut self, policy: NativeWindowResourcePolicy) -> Self {
        self.inner = self.inner.resource_policy(policy);
        self
    }

    pub fn release_view_when_hidden(mut self) -> Self {
        self.inner = self.inner.release_view_when_hidden();
        self
    }

    /// Attaches a coalescing, non-visual rebuild request handle.
    pub fn invalidation_handle(mut self, handle: UiInvalidationHandle) -> Self {
        self.inner = self.inner.invalidation_handle(handle);
        self
    }

    pub fn resizable(mut self, resizable: bool) -> Self {
        self.inner = self.inner.resizable(resizable);
        self
    }

    pub fn decorations(mut self, decorations: bool) -> Self {
        self.inner = self.inner.decorations(decorations);
        self
    }

    /// Draws the title bar in the View; see `WindowSpec::custom_title_bar`.
    #[cfg(feature = "window-chrome")]
    pub fn custom_title_bar(mut self, custom_title_bar: bool) -> Self {
        self.inner = self.inner.custom_title_bar(custom_title_bar);
        self
    }

    pub fn always_on_top(mut self, always_on_top: bool) -> Self {
        self.inner = self.inner.always_on_top(always_on_top);
        self
    }

    pub fn transparent(mut self, transparent: bool) -> Self {
        self.inner = self.inner.transparent(transparent);
        self
    }

    pub fn icon_path(mut self, icon_path: impl Into<String>) -> Self {
        self.inner = self.inner.icon_path(icon_path);
        self
    }

    pub fn menu(mut self, menu: MenuSpec) -> Self {
        self.inner = self.inner.menu(menu);
        self
    }

    pub fn on_close_requested(mut self, command: Command) -> Self {
        self.inner = self.inner.on_close_requested(command);
        self
    }

    pub fn app_command_executor(mut self, executor: impl AppCommandExecutor + 'static) -> Self {
        self.inner = self.inner.app_command_executor(executor);
        self
    }

    pub fn shared_app_command_executor(mut self, executor: SharedAppCommandExecutor) -> Self {
        self.inner = self.inner.shared_app_command_executor(executor);
        self
    }

    pub fn ui_command_executor(mut self, executor: impl UiCommandExecutor + 'static) -> Self {
        self.inner = self.inner.ui_command_executor(executor);
        self
    }

    pub fn shared_ui_command_executor(mut self, executor: SharedUiCommandExecutor) -> Self {
        self.inner = self.inner.shared_ui_command_executor(executor);
        self
    }

    pub fn draw_plan(
        self,
        draw_plan: NativeDrawPlan,
    ) -> TypedNativeWindowBuilder<NativeWindowContentReady> {
        TypedNativeWindowBuilder::ready(self.inner.draw_plan(draw_plan))
    }

    pub fn view<Msg: Clone>(
        self,
        view: ViewNode<Msg>,
    ) -> TypedNativeWindowBuilder<NativeWindowContentReady> {
        TypedNativeWindowBuilder::ready(self.inner.view(view))
    }

    pub fn ui_command_view(
        self,
        view: ViewNode<UiCommand>,
    ) -> TypedNativeWindowBuilder<NativeWindowContentReady> {
        TypedNativeWindowBuilder::ready(self.inner.ui_command_view(view))
    }

    pub fn stateful_view<State, Msg, ViewFn, UpdateFn>(
        self,
        state: State,
        view_fn: ViewFn,
        update_fn: UpdateFn,
    ) -> TypedNativeWindowBuilder<NativeWindowContentReady>
    where
        State: Send + 'static,
        Msg: Clone + Send + 'static,
        ViewFn: Fn(&State) -> ViewNode<Msg> + Send + 'static,
        UpdateFn: Fn(&mut State, Msg, &mut AppCx) + Send + 'static,
    {
        TypedNativeWindowBuilder::ready(self.inner.stateful_view(state, view_fn, update_fn))
    }

    pub fn stateful_view_with_app_commands<State, Msg, ViewFn, UpdateFn, CommandFn>(
        self,
        state: State,
        view_fn: ViewFn,
        update_fn: UpdateFn,
        command_fn: CommandFn,
    ) -> TypedNativeWindowBuilder<NativeWindowContentReady>
    where
        State: Send + 'static,
        Msg: Clone + Send + 'static,
        ViewFn: Fn(&State) -> ViewNode<Msg> + Send + 'static,
        UpdateFn: Fn(&mut State, Msg, &mut AppCx) + Send + 'static,
        CommandFn: Fn(&Command) -> Option<Msg> + Send + 'static,
    {
        TypedNativeWindowBuilder::ready(
            self.inner
                .stateful_view_with_app_commands(state, view_fn, update_fn, command_fn),
        )
    }

    pub fn shell_layout(
        self,
        spec: ZsShellLayoutSpec,
    ) -> TypedNativeWindowBuilder<NativeWindowContentReady> {
        TypedNativeWindowBuilder::ready(self.inner.shell_layout(spec))
    }

    pub fn window_spec(&self) -> &WindowSpec {
        self.inner.window_spec()
    }

    pub fn native_window_close_request_command(&self) -> Option<&Command> {
        self.inner.native_window_close_request_command()
    }

    pub const fn native_resource_policy(&self) -> NativeWindowResourcePolicy {
        self.inner.native_resource_policy()
    }
}

impl TypedNativeWindowBuilder<NativeWindowContentReady> {
    fn ready(inner: NativeWindowBuilder) -> Self {
        Self {
            inner,
            content_state: std::marker::PhantomData,
        }
    }

    pub fn build(self) -> ZsuiResult<ZsuiApp> {
        self.inner.build()
    }

    pub fn run(self) -> ZsuiResult<ZsuiAppRuntime> {
        self.inner.run()
    }

    pub fn run_smoke(
        self,
        options: NativeWindowSmokeRunOptions,
    ) -> ZsuiResult<NativeWindowSmokeRunReport> {
        self.inner.run_smoke(options)
    }

    pub fn into_builder(self) -> NativeWindowBuilder {
        self.inner
    }
}

#[derive(Debug, Clone)]
pub struct NativeWindowHost {
    inner: MemoryHost,
    // Explicit low-level hosts retain their inspectable launch records.
    // A consumed WindowBuilder never needs a second copy during the loop.
    consume_launch_state: bool,
    windows: Vec<WindowSpec>,
    trays: Vec<TraySpec>,
    draw_plans: Vec<Option<NativeDrawPlan>>,
    next_window_draw_plan: Option<NativeDrawPlan>,
    view_runtimes: Vec<NativeViewInputRuntime>,
    next_window_view_runtime: NativeViewInputRuntime,
    shell_runtimes: Vec<Option<ZsShellRuntime>>,
    next_window_shell_runtime: Option<ZsShellRuntime>,
}

impl NativeWindowHost {
    pub fn new() -> Self {
        Self {
            inner: MemoryHost::with_capabilities(HostCapabilities::current_native_window_host()),
            consume_launch_state: false,
            windows: Vec::new(),
            trays: Vec::new(),
            draw_plans: Vec::new(),
            next_window_draw_plan: None,
            view_runtimes: Vec::new(),
            next_window_view_runtime: NativeViewInputRuntime::default(),
            shell_runtimes: Vec::new(),
            next_window_shell_runtime: None,
        }
    }

    pub fn recorded_windows(&self) -> &[WindowRecord] {
        self.inner.windows()
    }

    pub fn recorded_trays(&self) -> &[TrayRecord] {
        self.inner.trays()
    }

    pub fn window_draw_plans(&self) -> &[Option<NativeDrawPlan>] {
        &self.draw_plans
    }

    pub fn set_next_window_draw_plan(&mut self, draw_plan: Option<NativeDrawPlan>) {
        self.next_window_draw_plan = draw_plan;
    }

    fn set_next_window_view_runtime(&mut self, runtime: NativeViewInputRuntime) {
        self.next_window_view_runtime = runtime;
    }

    fn set_next_window_shell_runtime(&mut self, runtime: Option<ZsShellRuntime>) {
        self.next_window_shell_runtime = runtime;
    }

    pub fn set_window_draw_plan(
        &mut self,
        window_index: usize,
        draw_plan: Option<NativeDrawPlan>,
    ) -> bool {
        let Some(slot) = self.draw_plans.get_mut(window_index) else {
            return false;
        };
        *slot = draw_plan;
        true
    }
}

impl Default for NativeWindowHost {
    fn default() -> Self {
        Self::new()
    }
}

fn window_spec_from_startup_request(request: &NativeRuntimeStartupRequest) -> WindowSpec {
    let main = &request.main_window;
    let options = &main.options;
    let mut window = Window::new(main.title.clone())
        .size(
            i32_to_u32_window_size(main.size.width),
            i32_to_u32_window_size(main.size.height),
        )
        .visible(main.main_visible)
        .resizable(options.resizable)
        .decorations(options.decorations)
        .always_on_top(options.always_on_top)
        .transparent(options.transparent);
    window.custom_title_bar = options.custom_title_bar;

    if let Some(min_size) = &options.min_size {
        window = window.min_size(
            i32_to_u32_window_size(min_size.width),
            i32_to_u32_window_size(min_size.height),
        );
    }
    if let Some(icon_path) = &main.icon_path {
        window = window.icon_path(icon_path.clone());
    }

    window
}

fn i32_to_u32_window_size(value: i32) -> u32 {
    value.max(1) as u32
}

fn menu_entry_count(menu: &MenuSpec) -> usize {
    menu.items
        .iter()
        .map(|item| match item {
            MenuItemSpec::Command { .. } | MenuItemSpec::Separator => 1,
            MenuItemSpec::Submenu { menu, .. } => 1 + menu_entry_count(menu),
        })
        .sum()
}

pub(crate) fn menu_command_count(menu: &MenuSpec) -> usize {
    menu.items
        .iter()
        .map(|item| match item {
            MenuItemSpec::Command { .. } => 1,
            MenuItemSpec::Separator => 0,
            MenuItemSpec::Submenu { menu, .. } => menu_command_count(menu),
        })
        .sum()
}

impl ZsuiHost for NativeWindowHost {
    fn capabilities(&self) -> HostCapabilities {
        self.inner.capabilities()
    }

    fn create_main_window(&mut self, spec: &WindowSpec) -> ZsuiResult<WindowId> {
        let id = self.inner.create_main_window(spec)?;
        let capabilities = self.capabilities();
        self.windows.push(spec.resolve_for(&capabilities).effective);
        self.draw_plans.push(self.next_window_draw_plan.take());
        self.view_runtimes
            .push(std::mem::take(&mut self.next_window_view_runtime));
        self.shell_runtimes
            .push(self.next_window_shell_runtime.take());
        Ok(id)
    }

    fn set_window_visible(&mut self, window: WindowId, visible: bool) -> ZsuiResult<()> {
        self.inner.set_window_visible(window, visible)
    }

    fn create_tray(&mut self, spec: &TraySpec) -> ZsuiResult<TrayId> {
        let id = self.inner.create_tray(spec)?;
        self.trays.push(spec.clone());
        Ok(id)
    }

    fn register_global_hotkey(&mut self, spec: &HotkeySpec) -> ZsuiResult<HotkeyId> {
        self.inner.register_global_hotkey(spec)
    }

    fn read_clipboard(&mut self) -> ZsuiResult<Option<ClipboardData>> {
        crate::desktop_runtime::read_clipboard()
    }

    fn write_clipboard(&mut self, data: &ClipboardData) -> ZsuiResult<()> {
        crate::desktop_runtime::write_clipboard(data)
    }

    fn open_file_picker(&mut self, spec: &FileDialogSpec) -> ZsuiResult<Option<Vec<String>>> {
        if let Some(result) = crate::desktop_runtime::open_file_dialog(spec) {
            return result.map(|selection| {
                selection.map(|paths| {
                    paths
                        .into_iter()
                        .map(|path| path.to_string_lossy().into_owned())
                        .collect()
                })
            });
        }
        self.inner.open_file_picker(spec)
    }

    fn show_native_dialog(&mut self, spec: &NativeDialogSpec) -> ZsuiResult<DialogResponse> {
        crate::desktop_runtime::show_native_dialog(spec)
    }

    fn poll_event(&mut self) -> ZsuiResult<Option<AppEvent>> {
        self.inner.poll_event()
    }

    fn run_event_loop(&mut self) -> ZsuiResult<()> {
        if let Some(window) = self.windows.first_mut() {
            window.global_hotkeys.extend(
                self.inner
                    .hotkeys()
                    .iter()
                    .map(|record| record.spec.clone()),
            );
        }
        if self.consume_launch_state {
            crate::desktop_runtime::run_event_loop(
                std::mem::take(&mut self.windows),
                std::mem::take(&mut self.trays),
                std::mem::take(&mut self.draw_plans),
                std::mem::take(&mut self.view_runtimes),
                std::mem::take(&mut self.shell_runtimes),
            )
        } else {
            crate::desktop_runtime::run_event_loop(
                self.windows.clone(),
                self.trays.clone(),
                self.draw_plans.clone(),
                self.view_runtimes.clone(),
                self.shell_runtimes.clone(),
            )
        }
    }
}

impl crate::ClipboardService for NativeWindowHost {
    fn read_clipboard(&mut self) -> ZsuiResult<Option<ClipboardData>> {
        <Self as ZsuiHost>::read_clipboard(self)
    }

    fn write_clipboard(&mut self, data: &ClipboardData) -> ZsuiResult<()> {
        <Self as ZsuiHost>::write_clipboard(self, data)
    }
}

impl crate::FileDialogService for NativeWindowHost {
    fn open_file_dialog(
        &mut self,
        spec: &FileDialogSpec,
    ) -> ZsuiResult<Option<Vec<std::path::PathBuf>>> {
        <Self as ZsuiHost>::open_file_picker(self, spec).map(|selection| {
            selection.map(|paths| paths.into_iter().map(std::path::PathBuf::from).collect())
        })
    }

    fn save_file_dialog(
        &mut self,
        spec: &crate::SaveFileDialogSpec,
    ) -> ZsuiResult<Option<std::path::PathBuf>> {
        crate::desktop_runtime::save_file_dialog(spec)
    }
}

impl crate::NativeDialogService for NativeWindowHost {
    fn show_native_dialog(&mut self, spec: &NativeDialogSpec) -> ZsuiResult<DialogResponse> {
        <Self as ZsuiHost>::show_native_dialog(self, spec)
    }
}

#[cfg(all(
    test,
    feature = "ui-document-runtime",
    feature = "textbox",
    feature = "list",
    feature = "button",
    feature = "label",
    feature = "icon",
    feature = "accessibility"
))]
#[path = "native_recipe_tests.rs"]
mod native_recipe_tests;

#[cfg(all(test, feature = "textbox"))]
#[path = "native_editor_tests.rs"]
mod native_editor_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "textbox")]
    fn editor_height_for_visible_rows(rows: u32) -> u32 {
        let line_height = crate::TextRole::Body
            .metrics_for(crate::ZsTypographyPlatformStyle::current())
            .line_height;
        16_u32.saturating_add((line_height * rows.max(1) as f32).round() as u32)
    }

    #[test]
    fn native_window_builder_declares_single_window_app() {
        let app = native_window("Example")
            .size(800, 520)
            .min_size(480, 320)
            .always_on_top(true)
            .build()
            .expect("native builder should create an app declaration");

        assert_eq!(app.name, "Example");
        assert_eq!(app.windows.len(), 1);
        assert_eq!(app.windows[0].title, "Example");
        assert_eq!(app.windows[0].width, 800);
        assert_eq!(app.windows[0].min_width, Some(480));
        assert!(app.windows[0].always_on_top);
    }

    #[test]
    fn publishing_an_unchanged_snapshot_never_wakes_the_host() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc, Mutex,
        };
        let wake = UiInvalidationHandle::new();
        let state = Arc::new(Mutex::new("offline".to_owned()));
        let calls = Arc::new(AtomicUsize::new(0));
        let (counter, published) = (calls.clone(), state.clone());
        let _binding = wake.bind(move || {
            assert!(
                published.try_lock().is_ok(),
                "state still locked during wake"
            );
            counter.fetch_add(1, Ordering::SeqCst);
        });
        for _ in 0..1_000 {
            assert!(!wake
                .publish_if_changed(&state, "offline".to_owned())
                .unwrap());
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(wake.publish_if_changed(&state, "opening".into()).unwrap());
        assert!(wake.publish_if_changed(&state, "online".into()).unwrap());
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(state.lock().unwrap().as_str(), "online");
        assert!(wake.take_request());
        assert!(!wake.publish_if_changed(&state, "online".into()).unwrap());
        assert!(!wake.take_request());
    }

    #[test]
    fn invalidation_handle_coalesces_a_request_made_before_binding() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        let handle = UiInvalidationHandle::new();
        assert!(handle.request_rebuild());
        assert!(!handle.request_rebuild());

        let wake_count = Arc::new(AtomicUsize::new(0));
        let wake_count_for_target = Arc::clone(&wake_count);
        let _binding = handle.bind(move || {
            wake_count_for_target.fetch_add(1, Ordering::SeqCst);
        });

        assert_eq!(wake_count.load(Ordering::SeqCst), 1);
        assert!(handle.take_request());
        assert!(!handle.take_request());
    }

    #[cfg(feature = "label")]
    #[test]
    fn application_feedback_startup_update_repaints_without_pointer_input_or_delay() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let value = Arc::new(AtomicUsize::new(0));
        let observed = value.clone();
        let handle = UiInvalidationHandle::new();
        let builder = native_window("Startup update")
            .invalidation_handle(handle.clone())
            .stateful_view(
                (),
                move |_| crate::text(observed.load(Ordering::SeqCst).to_string()),
                |_, _: (), _| {},
            );
        let mut runtime = builder.native_view_input_runtime();
        value.store(42, Ordering::SeqCst);
        assert!(handle.request_rebuild());
        let wakes = Arc::new(AtomicUsize::new(0));
        let count = wakes.clone();
        let _binding = runtime.bind_invalidation_target(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        let report = runtime.refresh_invalidated_frame().unwrap();
        assert!(report.handled);
        assert!(report
            .redraw_plan
            .unwrap()
            .commands
            .iter()
            .any(|command| matches!(command,
            NativeDrawCommand::Text(text) if text.text == "42")));
        value.store(43, Ordering::SeqCst);
        assert!(handle.request_rebuild());
        assert_eq!(wakes.load(Ordering::SeqCst), 2);
        let report = runtime.refresh_invalidated_frame().unwrap();
        assert!(report
            .redraw_plan
            .unwrap()
            .commands
            .iter()
            .any(|command| matches!(command,
            NativeDrawCommand::Text(text) if text.text == "43")));
    }

    #[cfg(feature = "button")]
    #[test]
    fn frame_rebuild_coalesces_hover_without_reducing_input_or_rebuilding_state() {
        let builder = native_window("Hover").size(160, 80).stateful_view(
            (),
            |_| {
                crate::column([
                    crate::button("One")
                        .id(crate::WidgetId::new(1))
                        .on_click(()),
                    crate::button("Two")
                        .id(crate::WidgetId::new(2))
                        .on_click(()),
                ])
            },
            |_, (), _| {},
        );
        let mut runtime = builder.native_view_input_runtime();
        let revision = runtime.live_view_revision();
        let targets = runtime.current_interaction_plan().unwrap().hit_targets;
        assert_eq!(targets.len(), 2);
        let points = targets
            .iter()
            .map(|target| Point {
                x: target.bounds.x + 1,
                y: target.bounds.y + 1,
            })
            .collect::<Vec<_>>();
        for index in 0..100 {
            let (report, request) = runtime
                .dispatch_frame_pointer_move(points[index % 2], ZsPointerModifiers::default());
            assert!(report.pointer_visual_changed);
            assert!(report.redraw_plan.is_none());
            assert_eq!(request, index == 0);
        }
        let mut reference = builder.native_view_input_runtime();
        let expected = reference
            .dispatch_pointer_move(points[1])
            .redraw_plan
            .unwrap();
        let frame = runtime.refresh_invalidated_frame().unwrap();
        assert_eq!(frame.redraw_plan.unwrap(), expected);
        assert_eq!(runtime.live_view_revision(), revision);
        assert!(runtime.refresh_invalidated_frame().is_none());
        assert_eq!(runtime.dispatch_pointer_click(points[1]).message_count, 1);
    }

    #[cfg(feature = "label")]
    #[test]
    fn frame_rebuild_coalesces_until_draw_and_preserves_requests_during_draw_and_resume() {
        use std::sync::{
            atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
            Arc,
        };

        let handle = UiInvalidationHandle::new();
        let value = Arc::new(AtomicUsize::new(0));
        let builds = Arc::new(AtomicUsize::new(0));
        let publish_during_build = Arc::new(AtomicBool::new(false));
        let mut runtime = native_window("Frame scheduling")
            .release_view_when_hidden()
            .invalidation_handle(handle.clone())
            .stateful_view(
                (),
                {
                    let handle = handle.clone();
                    let value = value.clone();
                    let builds = builds.clone();
                    let publish = publish_during_build.clone();
                    move |_| {
                        builds.fetch_add(1, SeqCst);
                        let current = value.load(SeqCst);
                        if publish.swap(false, SeqCst) {
                            value.fetch_add(1, SeqCst);
                            assert!(handle.request_rebuild());
                        }
                        crate::text(current.to_string())
                    }
                },
                |_, (): (), _| {},
            )
            .native_view_input_runtime();
        let wakes = Arc::new(AtomicUsize::new(0));
        let _binding = runtime.bind_invalidation_target({
            let wakes = wakes.clone();
            move || {
                wakes.fetch_add(1, SeqCst);
            }
        });
        let initial = builds.load(SeqCst);
        let shows = |plan: &NativeDrawPlan, expected: &str| {
            plan.commands
                .iter()
                .any(|c| matches!(c, NativeDrawCommand::Text(t) if t.text == expected))
        };
        assert!(handle.request_rebuild());
        assert!(runtime.dispatch_invalidation_command().is_none());
        assert!(runtime.frame_rebuild_pending());
        for i in 1..=1_000 {
            value.store(i, SeqCst);
            assert!(!handle.request_rebuild());
        }
        assert_eq!(wakes.load(SeqCst), 1);
        assert_eq!(builds.load(SeqCst), initial);
        publish_during_build.store(true, SeqCst);
        let frame = runtime.refresh_invalidated_frame().unwrap();
        assert!(shows(&frame.redraw_plan.unwrap(), "1000"));
        assert_eq!(builds.load(SeqCst), initial + 1);
        assert_eq!(wakes.load(SeqCst), 2);
        let frame = runtime.refresh_invalidated_frame().unwrap();
        assert!(shows(&frame.redraw_plan.unwrap(), "1001"));
        assert!(runtime.refresh_invalidated_frame().is_none());
        assert_eq!(builds.load(SeqCst), initial + 2);

        assert!(runtime.suspend_view_when_hidden());
        assert!(handle.request_rebuild());
        assert!(!runtime.frame_rebuild_pending());
        assert!(runtime.refresh_invalidated_frame().is_none());
        publish_during_build.store(true, SeqCst);
        assert!(shows(&runtime.resume_view_when_visible().unwrap(), "1001"));
        let frame = runtime.refresh_invalidated_frame().unwrap();
        assert!(shows(&frame.redraw_plan.unwrap(), "1002"));
        assert_eq!(builds.load(SeqCst), initial + 4);
        assert!(handle.request_rebuild());
        runtime.shutdown_dispatch();
        assert!(!runtime.frame_rebuild_pending());
        assert!(runtime.refresh_invalidated_frame().is_none());
        assert_eq!(builds.load(SeqCst), initial + 4);
    }

    #[test]
    fn queued_application_commands_preserve_order_and_reject_overflow() {
        let handle = UiInvalidationHandle::new();
        for index in 0..32 {
            handle
                .request_app_command(Command::custom(format!("command-{index}")))
                .unwrap();
        }
        assert!(handle.request_app_command(Command::Quit).is_err());
        assert!(handle
            .request_app_command(Command::custom_with_payload("large", "x".repeat(65537)))
            .is_err());
        for index in 0..32 {
            assert_eq!(
                handle.take_command(),
                Some(Command::custom(format!("command-{index}")))
            );
        }
        assert!(!handle.has_commands());
    }

    #[cfg(all(feature = "label", feature = "window-chrome"))]
    #[test]
    fn queued_commands_do_not_consume_redraw_and_reject_destroyed_window() {
        let handle = UiInvalidationHandle::new();
        let builder = native_window("Command lifetime")
            .invalidation_handle(handle.clone())
            .stateful_view_with_app_commands(
                (),
                |_| crate::text("State"),
                |_, (): (), _| {},
                |_| None,
            );
        let mut runtime = builder.native_view_input_runtime();
        handle.request_rebuild();
        handle
            .request_app_command(Command::custom("unmapped"))
            .unwrap();
        assert!(runtime.dispatch_invalidation_command().is_some());
        assert!(handle
            .inner
            .pending
            .load(std::sync::atomic::Ordering::Acquire));
        assert!(runtime.refresh_invalidated_frame().is_some());
        assert!(!handle
            .inner
            .pending
            .load(std::sync::atomic::Ordering::Acquire));
        runtime.shutdown_dispatch();
        assert!(handle
            .request_app_command(Command::custom("restore"))
            .is_err());
        assert!(!handle.request_rebuild());
    }

    #[cfg(all(feature = "label", feature = "window-chrome"))]
    #[test]
    fn native_window_state_changes_are_delivered_once() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let observed = seen.clone();
        let builder = native_window("Native window state").stateful_view(
            (),
            |_| crate::text("State").on_window_state_change(std::convert::identity),
            move |_, state: crate::ZsWindowState, _| observed.lock().unwrap().push(state.maximized),
        );
        let mut runtime = builder.native_view_input_runtime();
        for maximized in [false, false, true, true, false] {
            runtime.dispatch_window_state(crate::ZsWindowState { maximized });
        }
        assert_eq!(*seen.lock().unwrap(), [false, true, false]);
        let mut context = crate::AppCx::new();
        for _ in 0..crate::DISPATCH_BATCH_SIZE {
            context
                .try_window_command(crate::ZsWindowCommand::Show)
                .unwrap();
        }
        assert!(context
            .try_window_command(crate::ZsWindowCommand::Hide)
            .is_err());
        assert_eq!(context.rejected_count(), 1);
    }

    #[cfg(all(feature = "label", feature = "window-chrome"))]
    #[test]
    fn queued_restore_reaches_the_update_thread_while_the_view_is_suspended() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };
        let ui_thread = std::thread::current().id();
        let handled = Arc::new(AtomicUsize::new(0));
        let observed = handled.clone();
        let handle = UiInvalidationHandle::new();
        let builder = native_window("Queued restore")
            .release_view_when_hidden()
            .invalidation_handle(handle.clone())
            .stateful_view_with_app_commands(
                0usize,
                |count| crate::text(format!("{count}")),
                move |count, (), cx| {
                    assert_eq!(std::thread::current().id(), ui_thread);
                    *count += 1;
                    observed.fetch_add(1, Ordering::AcqRel);
                    cx.window_command(crate::ZsWindowCommand::Show);
                },
                |command| {
                    matches!(command, Command::Custom { id, .. } if id == "restore").then_some(())
                },
            );
        let mut runtime = builder.native_view_input_runtime();
        assert!(runtime.suspend_view_when_hidden());
        let wake_count = Arc::new(AtomicUsize::new(0));
        let target_count = wake_count.clone();
        let _binding = runtime.bind_invalidation_target(move || {
            target_count.fetch_add(1, Ordering::AcqRel);
        });
        handle.request_rebuild();
        assert!(runtime.refresh_invalidated_frame().is_none());
        let before_command = wake_count.load(Ordering::Acquire);
        std::thread::spawn(move || {
            handle
                .request_app_command(Command::custom("restore"))
                .unwrap()
        })
        .join()
        .unwrap();
        assert!(wake_count.load(Ordering::Acquire) > before_command);
        let report = runtime.dispatch_invalidation_command().unwrap();
        assert_eq!(handled.load(Ordering::Acquire), 1);
        assert_eq!(report.window_commands, [crate::ZsWindowCommand::Show]);
        assert!(runtime.resume_view_when_visible().is_some());
    }

    #[test]
    fn invalidation_handle_rebinding_ignores_old_leases_and_unbinds_on_last_release() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        let handle = UiInvalidationHandle::new();
        let first_count = Arc::new(AtomicUsize::new(0));
        let first_count_for_target = Arc::clone(&first_count);
        let first_binding = handle.bind(move || {
            first_count_for_target.fetch_add(1, Ordering::SeqCst);
        });

        assert!(handle.request_rebuild());
        assert_eq!(first_count.load(Ordering::SeqCst), 1);
        assert!(handle.take_request());

        let second_count = Arc::new(AtomicUsize::new(0));
        let second_count_for_target = Arc::clone(&second_count);
        let second_binding = handle.bind(move || {
            second_count_for_target.fetch_add(1, Ordering::SeqCst);
        });
        let second_binding_clone = second_binding.clone();
        drop(first_binding);

        assert!(handle.request_rebuild());
        assert_eq!(first_count.load(Ordering::SeqCst), 1);
        assert_eq!(second_count.load(Ordering::SeqCst), 1);
        assert!(handle.take_request());

        drop(second_binding);
        assert!(handle.request_rebuild());
        assert_eq!(second_count.load(Ordering::SeqCst), 2);
        assert!(handle.take_request());

        drop(second_binding_clone);
        assert!(handle.request_rebuild());
        assert_eq!(second_count.load(Ordering::SeqCst), 2);
        assert!(handle.take_request());
    }

    #[test]
    fn invalidation_handle_rejects_fixed_view_content() {
        let result = native_window("Fixed invalidation")
            .invalidation_handle(UiInvalidationHandle::new())
            .view(crate::spacer::<()>())
            .build();

        assert!(matches!(
            result,
            Err(ZsuiError::InvalidSpec { field, .. }) if field == "invalidation_handle"
        ));
    }

    #[cfg(feature = "label")]
    #[test]
    fn typed_native_window_builder_requires_content_transition() {
        let missing: TypedNativeWindowBuilder<NativeWindowContentMissing> =
            typed_native_window("Typed Window").size(640, 420);
        let ready: TypedNativeWindowBuilder<NativeWindowContentReady> =
            missing.view(crate::text::<()>("Ready"));

        assert_eq!(ready.window_spec().width, 640);
        let app = ready.build().unwrap();
        assert_eq!(app.windows.len(), 1);
        assert_eq!(app.windows[0].title, "Typed Window");
    }

    #[cfg(all(
        feature = "ui-document-runtime",
        feature = "button",
        feature = "icon",
        feature = "label",
        feature = "accessibility"
    ))]
    #[test]
    fn save_card_uses_one_native_action_and_scales_only_painted_content() {
        use crate::ui_document::{UiBindingSchema, UiDocument};
        use crate::ui_document_runtime::ui_document_view;
        let load = || {
            UiDocument::from_json(include_str!("../examples/ui-documents/save-card.json")).unwrap()
        };
        let bindings: UiBindingSchema = serde_json::from_str(include_str!(
            "../examples/ui-documents/save-card.bindings.json"
        ))
        .unwrap();
        let make = |enabled| {
            let mut doc = load();
            doc.root
                .properties
                .insert("enabled".into(), serde_json::Value::Bool(enabled));
            let view = ui_document_view(&doc, &bindings, &Default::default(), |action| {
                assert_eq!(
                    (action.binding.as_str(), action.node_id.as_str()),
                    ("save", "save")
                );
                assert!(action.payload.is_null());
            })
            .unwrap();
            native_window("Save")
                .size(300, 100)
                .stateful_view((), move |_| view.clone(), |_, (), _| {})
                .native_view_input_runtime()
        };
        let id = load().root.id.widget_id();
        let outline = |plan: &NativeDrawPlan| {
            plan.commands
                .iter()
                .find_map(|cmd| match cmd {
                    NativeDrawCommand::RoundRect { rect, .. } => Some(*rect),
                    _ => None,
                })
                .unwrap()
        };
        for dpi in [96.0, 144.0, 192.0] {
            let mut input = make(true);
            let area = Rect {
                x: 0,
                y: 0,
                width: 300,
                height: 100,
            };
            input.set_surface(area, Dpi::new(dpi));
            let interaction = input.current_interaction_plan().unwrap();
            assert_eq!(interaction.hit_targets.len(), 1);
            assert_eq!(interaction.accessibility_nodes.len(), 1);
            let node = &interaction.accessibility_nodes[0];
            assert_eq!(node.role, crate::ZsAccessibilityRole::Button);
            assert_eq!(node.label.as_deref(), Some("保存文档"));
            let center = Point { x: 150, y: 50 };
            let outside = Point { x: 350, y: 50 };
            let normal = input.current_composed_draw_plan().unwrap();
            input.dispatch_pointer_move(center);
            input.dispatch_pointer_down(center, false);
            let pressed = input.current_composed_draw_plan().unwrap();
            assert_eq!(outline(&normal), area);
            assert_eq!(
                outline(&pressed),
                Rect {
                    x: 3,
                    y: 1,
                    width: 294,
                    height: 98
                }
            );
            assert_eq!(
                input
                    .current_interaction_plan()
                    .unwrap()
                    .hit_target_for_widget(id)
                    .unwrap()
                    .bounds,
                area
            );
            assert!(pressed.commands.iter().any(|cmd| matches!(cmd, NativeDrawCommand::Text(t) if t.text == "保存文档" && t.size.is_some())));
            #[cfg(all(windows, feature = "windows-gdi", feature = "native-smoke"))]
            {
                use crate::windows_gdi_renderer::render_windows_offscreen;
                let raster = |plan| {
                    render_windows_offscreen(plan, 300, 100, Dpi::new(dpi), false)
                        .unwrap()
                        .rgba
                };
                assert!(raster(&normal) != raster(&pressed));
            }
            input.dispatch_pointer_move(outside);
            assert_eq!(outline(&input.current_composed_draw_plan().unwrap()), area);
            assert_eq!(input.dispatch_pointer_up(outside).message_count, 0);
            assert_eq!(input.dispatch_pointer_click(center).message_count, 1);
            assert_eq!(outline(&input.current_composed_draw_plan().unwrap()), area);
            let mut keyboard = make(true);
            assert_eq!(
                keyboard.dispatch_key(NativeViewKey::Tab).focused_widget,
                Some(id.0)
            );
            for key in [NativeViewKey::Space, NativeViewKey::Enter] {
                assert_eq!(keyboard.dispatch_key(key).message_count, 1);
            }
            assert_eq!(keyboard.dispatch_accessibility_invoke(id).message_count, 1);
        }
        let mut disabled = make(false);
        assert!(disabled
            .current_interaction_plan()
            .unwrap()
            .first_focus_target()
            .is_none());
        assert_eq!(
            disabled
                .dispatch_pointer_click(Point { x: 20, y: 20 })
                .message_count,
            0
        );
        assert_eq!(disabled.dispatch_accessibility_invoke(id).message_count, 0);
        assert_eq!(disabled.dispatch_key(NativeViewKey::Space).message_count, 0);
    }

    #[cfg(all(feature = "label", feature = "button"))]
    #[test]
    fn native_window_builder_projects_typed_view_into_draw_plan() {
        #[derive(Clone)]
        enum Msg {
            Save,
        }

        let builder = native_window("View Example")
            .size(360, 220)
            .view(crate::column(vec![
                crate::text::<Msg>("Settings"),
                crate::button("Save")
                    .id(crate::WidgetId::new(1))
                    .on_click(Msg::Save),
            ]));
        let draw_plan = builder
            .native_draw_plan()
            .expect("typed view should become a native draw plan");
        let interaction_plan = builder
            .native_view_interaction_plan()
            .expect("typed view should expose hit targets");

        assert_eq!(builder.view_layout_node_count(), 1);
        assert_eq!(interaction_plan.hit_target_count(), 1);
        assert!(draw_plan.command_count() >= 3);
        assert!(draw_plan.text_count() >= 2);
    }

    #[cfg(all(feature = "label", feature = "button"))]
    #[test]
    fn native_view_backend_runtime_is_platform_neutral() {
        #[derive(Clone)]
        enum Msg {
            Save,
        }

        let static_builder = native_window("Static Backend Attachment")
            .release_view_when_hidden()
            .ui_command_view(crate::button("Save").id(crate::WidgetId::new(41)));
        let static_runtime = static_builder
            .native_view_input_runtime()
            .into_backend_runtime()
            .expect("static typed View should expose a backend runtime");
        assert_eq!(
            static_runtime.resource_policy,
            NativeWindowResourcePolicy::ReleaseViewWhenHidden
        );
        assert_eq!(static_runtime.hit_target_count(), 1);
        assert!(static_runtime.live_view.is_none());
        assert!(static_runtime.ui_command_view.is_some());

        let live_builder = native_window("Live Backend Attachment").stateful_view(
            false,
            |saved| {
                crate::button(if *saved { "Saved" } else { "Save" })
                    .id(crate::WidgetId::new(42))
                    .on_click(Msg::Save)
            },
            |saved, message, _cx| match message {
                Msg::Save => *saved = true,
            },
        );
        let live_runtime = live_builder
            .native_view_input_runtime()
            .into_backend_runtime()
            .expect("stateful View should expose a backend runtime");
        assert_eq!(live_runtime.hit_target_count(), 1);
        assert!(live_runtime.live_view.is_some());
        assert!(live_runtime.ui_command_view.is_none());
    }

    #[cfg(all(feature = "label", feature = "button"))]
    #[test]
    fn native_window_builder_stateful_view_rebuilds_after_update() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        #[derive(Clone)]
        enum Msg {
            Increment,
        }
        struct State {
            count: u32,
        }

        let button_id = crate::WidgetId::new(70);
        let view_build_count = Arc::new(AtomicUsize::new(0));
        let build_counter = Arc::clone(&view_build_count);
        let builder = native_window("Stateful View").size(360, 220).stateful_view(
            State { count: 0 },
            move |state| {
                build_counter.fetch_add(1, Ordering::SeqCst);
                crate::column([
                    crate::text(format!("Count: {}", state.count)),
                    crate::button("Increment")
                        .id(button_id)
                        .on_click(Msg::Increment),
                ])
            },
            |state, message, _cx| match message {
                Msg::Increment => state.count += 1,
            },
        );
        let runtime = builder
            .native_live_view_runtime()
            .expect("stateful view should keep a live runtime");
        assert_eq!(view_build_count.load(Ordering::SeqCst), 1);

        assert!(runtime.set_surface(
            crate::Rect {
                x: 0,
                y: 0,
                width: 340,
                height: 200,
            },
            crate::Dpi::standard(),
        ));
        assert_eq!(
            view_build_count.load(Ordering::SeqCst),
            1,
            "surface-only relayout must reuse the existing tree"
        );

        let update = runtime.dispatch_event(&ViewEvent::Click { widget: button_id });

        assert!(update.redraw);
        assert_eq!(update.revision, 2);
        assert_eq!(view_build_count.load(Ordering::SeqCst), 2);
        assert!(runtime.draw_plan().commands.iter().any(|command| matches!(
            command,
            crate::NativeDrawCommand::Text(text) if text.text == "Count: 1"
        )));
    }

    #[cfg(all(feature = "label", feature = "button"))]
    #[test]
    fn hidden_window_resource_policy_releases_and_rebuilds_the_view() {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            Arc,
        };

        #[derive(Clone)]
        enum Msg {
            Increment,
        }

        let builds = Arc::new(AtomicUsize::new(0));
        let build_counter = Arc::clone(&builds);
        let builder = native_window("Hibernating View")
            .release_view_when_hidden()
            .stateful_view(
                0_u32,
                move |count| {
                    build_counter.fetch_add(1, Ordering::SeqCst);
                    crate::column([
                        crate::text(format!("Count: {count}")),
                        crate::button("Increment")
                            .id(crate::WidgetId::new(801))
                            .on_click(Msg::Increment),
                    ])
                },
                |count, message, _cx| match message {
                    Msg::Increment => *count += 1,
                },
            );
        let live_view = builder.native_live_view_runtime().unwrap().clone();
        let mut runtime = builder.native_view_input_runtime();

        assert_eq!(
            builder.native_resource_policy(),
            NativeWindowResourcePolicy::ReleaseViewWhenHidden
        );
        assert_eq!(builds.load(Ordering::SeqCst), 1);
        assert_eq!(runtime.hit_target_count(), 1);
        assert!(runtime.suspend_view_when_hidden());
        assert!(live_view.is_suspended());
        assert_eq!(live_view.draw_plan().command_count(), 0);
        assert_eq!(runtime.hit_target_count(), 0);
        assert!(!runtime.suspend_view_when_hidden());

        let plan = runtime
            .resume_view_when_visible()
            .expect("showing the window should rebuild the released view");
        assert!(!live_view.is_suspended());
        assert_eq!(builds.load(Ordering::SeqCst), 2);
        assert_eq!(runtime.hit_target_count(), 1);
        assert!(plan.command_count() > 0);
    }

    #[cfg(all(feature = "label", feature = "button"))]
    #[test]
    fn native_window_menu_command_reenters_typed_stateful_update() {
        #[derive(Clone)]
        enum Msg {
            Open,
        }
        struct State {
            status: &'static str,
        }

        let builder = native_window("Menu State")
            .size(360, 220)
            .stateful_view_with_app_commands(
                State { status: "Ready" },
                |state| crate::text::<Msg>(state.status),
                |state, message, _cx| match message {
                    Msg::Open => state.status = "Opened from menu",
                },
                |command| match command {
                    Command::Custom { id, .. } if id == "document.open" => Some(Msg::Open),
                    _ => None,
                },
            );
        let runtime = builder
            .native_live_view_runtime()
            .expect("stateful view should keep a live runtime")
            .clone();
        let mut input = builder.native_view_input_runtime();

        let report = input.dispatch_app_command(Command::custom("document.open"));

        assert!(report.handled);
        assert_eq!(report.message_count, 1);
        assert!(report.redraw_plan.is_some());
        assert_eq!(runtime.revision(), 1);
        assert!(runtime.draw_plan().commands.iter().any(|command| matches!(
            command,
            crate::NativeDrawCommand::Text(text) if text.text == "Opened from menu"
        )));
    }

    #[cfg(feature = "label")]
    #[test]
    fn native_window_close_request_uses_typed_update_to_veto_or_approve() {
        #[derive(Clone)]
        enum Msg {
            Close,
        }
        struct State {
            dirty: bool,
        }
        let close_command = Command::custom("document.close");
        let build = |dirty| {
            native_window("Close Request")
                .on_close_requested(close_command.clone())
                .stateful_view_with_app_commands(
                    State { dirty },
                    |_state| crate::text::<Msg>("Document"),
                    |state, message, cx| match message {
                        Msg::Close if !state.dirty => cx.quit(),
                        Msg::Close => {}
                    },
                    |command| (command == &Command::custom("document.close")).then_some(Msg::Close),
                )
        };

        let dirty = build(true);
        assert_eq!(
            dirty.native_window_close_request_command(),
            Some(&close_command)
        );
        let dirty_report = dirty
            .native_view_input_runtime()
            .dispatch_window_close_requested();
        assert!(dirty_report.handled);
        assert!(!dirty_report.quit_requested);
        assert_eq!(dirty_report.window_close_request_count, 1);
        assert_eq!(dirty_report.window_close_veto_count, 1);

        let clean_report = build(false)
            .native_view_input_runtime()
            .dispatch_window_close_requested();
        assert!(clean_report.handled);
        assert!(clean_report.quit_requested);
        assert_eq!(clean_report.window_close_request_count, 1);
        assert_eq!(clean_report.window_close_veto_count, 0);
    }

    #[cfg(all(feature = "dialog", feature = "textbox"))]
    #[test]
    fn content_dialog_opened_by_close_request_preserves_overlay_text_and_restores_focus() {
        #[derive(Clone)]
        enum Msg {
            Close,
            Responded(crate::ZsContentDialogResult),
        }
        struct State {
            pending: bool,
        }

        let editor = crate::WidgetId::new(970);
        let dialog = crate::WidgetId::new(971);
        let close_command = Command::custom("document.close-with-dialog");
        let builder = native_window("Dialog Focus")
            .size(640, 400)
            .on_close_requested(close_command.clone())
            .stateful_view_with_app_commands(
                State { pending: false },
                move |state| {
                    crate::content_dialog(
                        dialog,
                        state.pending,
                        crate::ZsContentDialogSpec::new(
                            "Save the document before closing?",
                            "Cancel",
                        )
                        .title("Unsaved changes")
                        .primary_button("Save")
                        .secondary_button("Discard")
                        .default_button(crate::ZsContentDialogButton::Primary),
                        crate::text_editor::<Msg>("Document body").id(editor),
                    )
                    .on_dialog_result(Msg::Responded)
                },
                |state, message, _cx| match message {
                    Msg::Close => state.pending = true,
                    Msg::Responded(_result) => state.pending = false,
                },
                move |command| (command == &close_command).then_some(Msg::Close),
            );
        let editor_target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(editor))
            .expect("editor hit target");
        let mut runtime = builder.native_view_input_runtime();
        let focused = runtime.dispatch_pointer_click(Point {
            x: editor_target.bounds.x + 12,
            y: editor_target.bounds.y + 12,
        });
        assert_eq!(focused.focused_widget, Some(editor.0));

        let opened = runtime.dispatch_window_close_requested();
        assert!(opened.handled);
        assert_eq!(opened.window_close_veto_count, 1);
        assert_eq!(opened.focused_widget, Some(dialog.0));
        let draw = opened.redraw_plan.expect("dialog redraw plan");
        for expected in [
            "Unsaved changes",
            "Save the document before closing?",
            "Save",
            "Discard",
            "Cancel",
        ] {
            assert!(
                draw.commands.iter().any(|command| {
                    matches!(command, crate::NativeDrawCommand::Text(text) if text.text == expected)
                }),
                "missing dialog text: {expected}"
            );
        }

        let closed = runtime.dispatch_key(NativeViewKey::Enter);
        assert!(closed.content_dialog_responded);
        assert_eq!(closed.focused_widget, Some(editor.0));
    }

    #[cfg(all(feature = "label", feature = "button"))]
    #[test]
    fn app_command_effect_refreshes_shared_state_after_executor_returns() {
        use std::sync::{Arc, Mutex};

        #[derive(Clone)]
        enum Msg {
            Save,
        }

        let state = Arc::new(Mutex::new("Ready".to_string()));
        let executor_state = state.clone();
        let builder = native_window("External Effect")
            .size(360, 220)
            .stateful_view_with_app_commands(
                state,
                |state| {
                    crate::text::<Msg>(
                        state
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .clone(),
                    )
                },
                |_state, message, cx| match message {
                    Msg::Save => cx.command(Command::custom("effect.save")),
                },
                |command| match command {
                    Command::Custom { id, .. } if id == "document.save" => Some(Msg::Save),
                    _ => None,
                },
            )
            .app_command_executor(move |command| {
                assert_eq!(command, Command::custom("effect.save"));
                *executor_state
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                    "Saved externally".to_string();
                Ok(Vec::new())
            });
        let runtime = builder
            .native_live_view_runtime()
            .expect("stateful view should keep a live runtime")
            .clone();
        let mut input = builder.native_view_input_runtime();

        let report = input.dispatch_app_command(Command::custom("document.save"));

        assert!(report.handled);
        assert_eq!(report.message_count, 1);
        assert_eq!(runtime.revision(), 2);
        assert!(report
            .redraw_plan
            .expect("external effect should request a refreshed draw plan")
            .commands
            .iter()
            .any(|command| matches!(
                command,
                crate::NativeDrawCommand::Text(text) if text.text == "Saved externally"
            )));
    }

    #[cfg(all(feature = "label", feature = "button"))]
    #[test]
    fn native_hosts_can_defer_modal_app_effects_until_runtime_borrow_is_released() {
        use std::sync::{Arc, Mutex};

        #[derive(Clone)]
        enum Msg {
            Open,
        }

        let state = Arc::new(Mutex::new("Ready".to_string()));
        let executor_state = state.clone();
        let executor = SharedAppCommandExecutor::new(move |command| {
            assert_eq!(command, Command::custom("effect.open"));
            *executor_state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = "Opened externally".to_string();
            Ok(Vec::new())
        });
        let builder = native_window("Deferred Effect")
            .size(360, 220)
            .stateful_view_with_app_commands(
                state.clone(),
                |state| {
                    crate::text::<Msg>(
                        state
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .clone(),
                    )
                },
                |_state, message, cx| match message {
                    Msg::Open => cx.command(Command::custom("effect.open")),
                },
                |command| match command {
                    Command::Custom { id, .. } if id == "document.open" => Some(Msg::Open),
                    _ => None,
                },
            )
            .shared_app_command_executor(executor.clone());
        let mut input = builder.native_view_input_runtime();
        input.defer_app_command_execution();

        let mut report = input.dispatch_app_command(Command::custom("document.open"));

        assert_eq!(*state.lock().unwrap(), "Ready");
        assert_eq!(executor.report().executed_count, 0);
        let (pending_executor, commands) = input.take_pending_app_command_dispatch();
        assert_eq!(commands, vec![Command::custom("effect.open")]);
        assert!(dispatch_deferred_native_view_app_commands(
            &mut report,
            pending_executor,
            commands,
            None,
        ));
        input.refresh_live_view_after_app_effect(&mut report);

        assert_eq!(executor.report().executed_count, 1);
        assert!(report
            .redraw_plan
            .expect("deferred effect should refresh after executor returns")
            .commands
            .iter()
            .any(|command| matches!(
                command,
                crate::NativeDrawCommand::Text(text) if text.text == "Opened externally"
            )));
    }

    #[cfg(all(feature = "tooltip", feature = "button"))]
    #[test]
    fn native_view_runtime_opens_delayed_tooltip_as_noninteractive_overlay() {
        let widget = crate::WidgetId::new(502);
        let builder = native_window("Tooltip runtime")
            .size(320, 180)
            .ui_command_view(
                crate::button("Save")
                    .id(widget)
                    .tooltip_spec(crate::ZsTooltipSpec::new("Save document").open_delay_ms(100)),
            );
        let target = builder
            .view_interaction_plan
            .as_ref()
            .and_then(|plan| plan.tooltip_for_widget(widget))
            .expect("tooltip owner should be present in interaction metadata");
        let point = Point {
            x: target.bounds.x + target.bounds.width / 2,
            y: target.bounds.y + target.bounds.height / 2,
        };
        let start = std::time::Instant::now();
        let mut runtime = builder.native_view_input_runtime();

        let hover = runtime.dispatch_pointer_move_at(point, start);
        let early = runtime.refresh_transient_view_at(start + std::time::Duration::from_millis(99));
        let shown =
            runtime.refresh_transient_view_at(start + std::time::Duration::from_millis(100));

        assert!(hover.handled);
        assert!(hover.pointer_visual_changed);
        assert!(early.redraw_plan.is_none());
        let shown = shown
            .redraw_plan
            .expect("hover deadline should draw tooltip");
        assert!(shown.commands.iter().any(|command| matches!(
            command,
            crate::NativeDrawCommand::Text(text) if text.text == "Save document"
        )));
        assert_eq!(runtime.hit_target_count(), 1);
    }

    #[cfg(all(feature = "label", feature = "button"))]
    #[test]
    fn native_window_builder_routes_ui_command_view_clicks_for_smoke() {
        let executor = SharedUiCommandExecutor::new(|command: UiCommand| {
            Ok(vec![AppEvent::Custom {
                id: command.id.0.to_string(),
                payload: None,
            }])
        });
        let builder = native_window("View Command Example")
            .size(360, 220)
            .ui_command_view(crate::column(vec![
                crate::text::<UiCommand>("Settings"),
                crate::button("Save")
                    .id(crate::WidgetId::new(7))
                    .on_click(UiCommand::app(crate::CommandId("zsui.test.save"))),
            ]))
            .shared_ui_command_executor(executor.clone());
        let mut report = NativeWindowSmokeRunReport::empty(
            NativeWindowSmokeRunOptions::quick().native_view_click(Point { x: 60, y: 36 }),
        );

        record_native_view_input_smoke(
            &mut report,
            &mut builder.native_view_input_runtime(),
            &NativeWindowSmokeRunOptions::quick().native_view_click(Point { x: 60, y: 36 }),
        );

        assert!(builder.native_view_has_ui_command_routing());
        assert_eq!(report.native_view_hit_target_count, 1);
        assert_eq!(report.native_view_click_count, 1);
        assert_eq!(report.native_view_event_count, 1);
        assert_eq!(report.native_view_message_count, 1);
        assert_eq!(report.native_view_ui_command_count, 1);
        assert_eq!(report.native_view_ui_command_executed_count, 1);
        assert_eq!(report.native_view_ui_command_event_count, 1);
        assert_eq!(executor.report().executed_count, 1);
        assert_eq!(report.native_view_ui_command_ids, vec!["zsui.test.save"]);
        assert_eq!(report.native_view_unhandled_click_count, 0);
    }

    #[cfg(all(feature = "label", feature = "button"))]
    #[test]
    fn native_view_runtime_dispatches_platform_click_and_returns_repaint() {
        #[derive(Clone)]
        enum Msg {
            Increment,
        }
        struct State {
            count: u32,
        }

        let button_id = crate::WidgetId::new(71);
        let builder = native_window("Platform Click")
            .size(360, 220)
            .stateful_view(
                State { count: 0 },
                move |state| {
                    crate::column([
                        crate::text(format!("Count: {}", state.count)),
                        crate::button("Increment")
                            .id(button_id)
                            .on_click(Msg::Increment),
                    ])
                },
                |state, message, _cx| match message {
                    Msg::Increment => state.count += 1,
                },
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(button_id))
            .expect("button should have a platform hit target");
        let mut runtime = builder.native_view_input_runtime();

        let report = runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + target.bounds.width / 2,
            y: target.bounds.y + target.bounds.height / 2,
        });

        assert!(report.handled);
        assert_eq!(report.message_count, 1);
        assert!(report.errors.is_empty());
        assert!(report.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(
                    command,
                    crate::NativeDrawCommand::Text(text) if text.text == "Count: 1"
                )
            })
        }));
    }

    #[cfg(feature = "canvas")]
    #[test]
    fn native_view_runtime_activates_canvas_by_pointer_and_keyboard() {
        #[derive(Clone)]
        enum Msg {
            Activate,
        }

        let canvas_id = crate::WidgetId::new(72);
        let builder = native_window("Canvas activation")
            .size(240, 120)
            .stateful_view(
                0_u32,
                move |count| {
                    crate::canvas(
                        crate::ZsCanvasScene::new().with(crate::ZsCanvasPrimitive::text(
                            format!("Canvas: {count}"),
                            crate::ZsCanvasRect::new(
                                crate::Dp::new(8.0),
                                crate::Dp::new(8.0),
                                crate::Dp::new(160.0),
                                crate::Dp::new(28.0),
                            ),
                            crate::SemanticTextStyle::body(),
                        )),
                    )
                    .id(canvas_id)
                    .height(crate::Dp::new(48.0))
                    .on_click(Msg::Activate)
                },
                |count, message, _cx| match message {
                    Msg::Activate => *count += 1,
                },
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(canvas_id))
            .expect("canvas should have a platform hit target");
        let mut runtime = builder.native_view_input_runtime();

        let pointer = runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + target.bounds.width / 2,
            y: target.bounds.y + target.bounds.height / 2,
        });
        let keyboard = runtime.dispatch_key(NativeViewKey::Space);

        assert!(pointer.handled);
        assert_eq!(pointer.message_count, 1);
        assert!(keyboard.handled);
        assert_eq!(keyboard.message_count, 1);
        assert!(keyboard.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(
                    command,
                    crate::NativeDrawCommand::Text(text) if text.text == "Canvas: 2"
                )
            })
        }));
    }

    #[cfg(feature = "canvas")]
    #[test]
    fn frame_rebuild_preserves_canvas_drag_until_the_view_is_suspended() {
        let wake = UiInvalidationHandle::new();
        let mut runtime = native_window("Canvas capture lifetime")
            .size(240, 120)
            .release_view_when_hidden()
            .invalidation_handle(wake.clone())
            .stateful_view(
                (),
                |_| {
                    crate::canvas(crate::ZsCanvasScene::new())
                        .height(crate::Dp::new(48.0))
                        .on_canvas_pointer(|_| ())
                },
                |_, (), _| {},
            )
            .native_view_input_runtime();
        let start = Point { x: 12, y: 12 };
        let pressed = runtime.dispatch_pointer_down(start, false);
        assert!(pressed.canvas_pointer_drag_active);
        assert!(wake.request_rebuild());
        let frame = runtime.refresh_invalidated_frame().unwrap();
        assert!(frame.canvas_pointer_drag_active);
        assert_eq!(frame.canvas_pointer_button, Some(ZsPointerButton::Primary));
        assert!(runtime.suspend_view_when_hidden());
        assert!(runtime.resume_view_when_visible().is_some());
        let moved = runtime.dispatch_pointer_move(start);
        assert!(!moved.canvas_pointer_drag_active);
        assert_eq!(moved.canvas_pointer_event_count, 0);
        assert_eq!(runtime.dispatch_pointer_up(start).message_count, 0);
    }

    #[cfg(feature = "canvas")]
    #[test]
    fn native_view_runtime_captures_typed_canvas_drag_buttons_and_cancellation() {
        #[derive(Clone, Copy)]
        struct State {
            pointer_events: usize,
            clicks: usize,
            last: Option<crate::ZsCanvasPointerEvent>,
        }

        #[derive(Clone)]
        enum Msg {
            Pointer(crate::ZsCanvasPointerEvent),
            Click,
        }

        let canvas_id = crate::WidgetId::new(720);
        let builder = native_window("Canvas pointer capture")
            .size(240, 120)
            .stateful_view(
                State {
                    pointer_events: 0,
                    clicks: 0,
                    last: None,
                },
                move |state| {
                    let last = state.last.map_or_else(
                        || "none".to_string(),
                        |event| {
                            format!(
                                "{:?} x={:.1} inside={}",
                                event.phase, event.position.x.0, event.inside
                            )
                        },
                    );
                    crate::canvas(
                        crate::ZsCanvasScene::new().with(crate::ZsCanvasPrimitive::text(
                            format!(
                                "events={} clicks={} {last}",
                                state.pointer_events, state.clicks
                            ),
                            crate::ZsCanvasRect::new(
                                crate::Dp::new(4.0),
                                crate::Dp::new(4.0),
                                crate::Dp::new(220.0),
                                crate::Dp::new(28.0),
                            ),
                            crate::SemanticTextStyle::body(),
                        )),
                    )
                    .id(canvas_id)
                    .height(crate::Dp::new(48.0))
                    .on_canvas_pointer(Msg::Pointer)
                    .on_click(Msg::Click)
                },
                |state, message, _cx| match message {
                    Msg::Pointer(event) => {
                        state.pointer_events += 1;
                        state.last = Some(event);
                    }
                    Msg::Click => state.clicks += 1,
                },
            );
        let mut runtime = builder.native_view_input_runtime();
        runtime.set_surface(
            Rect {
                x: 0,
                y: 0,
                width: 480,
                height: 240,
            },
            Dpi::new(192.0),
        );
        let target = runtime
            .current_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(canvas_id))
            .expect("canvas hit target at 200% DPI");
        let start = Point {
            x: target.bounds.x + 20,
            y: target.bounds.y + 16,
        };
        let outside = Point {
            x: target.bounds.x - 20,
            y: target.bounds.y + 16,
        };
        let modifiers = ZsPointerModifiers::new(true, false, true, false);

        let pressed =
            runtime.dispatch_pointer_down_with_button(start, ZsPointerButton::Secondary, modifiers);
        let competing = runtime.dispatch_pointer_down_with_button(
            start,
            ZsPointerButton::Primary,
            ZsPointerModifiers::default(),
        );
        let competing_up = runtime.dispatch_pointer_up_with_button(
            start,
            ZsPointerButton::Primary,
            ZsPointerModifiers::default(),
        );
        let moved = runtime.dispatch_pointer_move_with_modifiers(outside, modifiers);
        let released =
            runtime.dispatch_pointer_up_with_button(outside, ZsPointerButton::Secondary, modifiers);

        assert!(pressed.handled && pressed.canvas_pointer_drag_active);
        assert!(competing.handled && competing.canvas_pointer_drag_active);
        assert_eq!(
            competing.canvas_pointer_button,
            Some(ZsPointerButton::Secondary)
        );
        assert_eq!(competing.canvas_pointer_event_count, 0);
        assert!(!competing_up.handled && competing_up.canvas_pointer_drag_active);
        assert!(moved.handled && moved.canvas_pointer_drag_active);
        assert!(released.handled && !released.canvas_pointer_drag_active);
        assert_eq!(pressed.message_count, 1);
        assert_eq!(moved.message_count, 1);
        assert_eq!(released.message_count, 1);
        assert!(released.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(
                    command,
                    crate::NativeDrawCommand::Text(text)
                        if text.text.contains("events=3 clicks=0 Released x=-10.0 inside=false")
                )
            })
        }));

        runtime.dispatch_pointer_down_with_button(
            start,
            ZsPointerButton::Primary,
            ZsPointerModifiers::default(),
        );
        let clicked = runtime.dispatch_pointer_up_with_button(
            start,
            ZsPointerButton::Primary,
            ZsPointerModifiers::default(),
        );
        assert_eq!(clicked.message_count, 2);
        assert!(clicked.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(
                    command,
                    crate::NativeDrawCommand::Text(text)
                        if text.text.contains("events=5 clicks=1 Released x=10.0 inside=true")
                )
            })
        }));

        runtime.dispatch_pointer_down_with_button(
            start,
            ZsPointerButton::Middle,
            ZsPointerModifiers::default(),
        );
        let cancelled = runtime.cancel_pointer_drag();
        assert_eq!(cancelled.canvas_pointer_event_count, 1);
        assert!(!cancelled.canvas_pointer_drag_active);
        assert!(cancelled.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(
                    command,
                    crate::NativeDrawCommand::Text(text)
                        if text.text.contains("events=7 clicks=1 Cancelled")
                )
            })
        }));
    }

    #[cfg(feature = "button")]
    #[test]
    fn native_view_runtime_decorates_default_button_hover_and_pressed_states() {
        let button_id = crate::WidgetId::new(73);
        let builder = native_window("Button states").size(240, 100).stateful_view(
            false,
            move |_| crate::button("Save").id(button_id).on_click(true),
            |clicked, message, _cx| *clicked = message,
        );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(button_id))
            .expect("button should expose pointer geometry");
        let point = Point {
            x: target.bounds.x + target.bounds.width / 2,
            y: target.bounds.y + target.bounds.height / 2,
        };
        let mut runtime = builder.native_view_input_runtime();

        let hovered = runtime.dispatch_pointer_move(point);
        let pressed = runtime.dispatch_pointer_down(point, false);

        assert!(hovered.pointer_visual_changed);
        assert!(pressed.pointer_visual_changed);
        assert!(hovered
            .redraw_plan
            .is_some_and(|plan| plan.commands.iter().any(|command| matches!(
                command,
                crate::NativeDrawCommand::RoundFill {
                    fill: crate::NativeDrawFill::RoleWithAlpha {
                        role: crate::ColorRole::PrimaryText,
                        alpha: 14,
                    },
                    ..
                }
            ))));
        assert!(pressed
            .redraw_plan
            .is_some_and(|plan| plan.commands.iter().any(|command| matches!(
                command,
                crate::NativeDrawCommand::RoundFill {
                    fill: crate::NativeDrawFill::RoleWithAlpha {
                        role: crate::ColorRole::PrimaryText,
                        alpha: 28,
                    },
                    ..
                }
            ))));
    }

    #[cfg(feature = "toggle-button")]
    #[test]
    fn native_view_runtime_toggles_button_from_pointer_and_space() {
        let widget = crate::WidgetId::new(74);
        let builder = native_window("Toggle Button").size(240, 100).stateful_view(
            false,
            move |checked| {
                crate::toggle_button("Pin", *checked)
                    .id(widget)
                    .on_toggle(|checked| checked)
            },
            |state, checked, _cx| *state = checked,
        );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(widget))
            .expect("toggle button should have a platform hit target");
        let point = Point {
            x: target.bounds.x + target.bounds.width / 2,
            y: target.bounds.y + target.bounds.height / 2,
        };
        let mut runtime = builder.native_view_input_runtime();

        let hovered = runtime.dispatch_pointer_move(point);
        let pointer = runtime.dispatch_pointer_click(point);
        let keyboard = runtime.dispatch_key(NativeViewKey::Space);

        assert!(hovered.pointer_visual_changed);
        assert_eq!(pointer.message_count, 1);
        assert_eq!(runtime.widget_checked_value(widget), Some(false));
        assert!(keyboard.handled);
        assert_eq!(keyboard.message_count, 1);
        assert!(keyboard.redraw_plan.is_some());
    }

    #[cfg(all(feature = "label", feature = "button"))]
    #[test]
    fn native_view_runtime_dispatches_platform_click_to_shared_executor() {
        let executor = SharedUiCommandExecutor::new(|command: UiCommand| {
            Ok(vec![AppEvent::Custom {
                id: command.id.0.to_string(),
                payload: None,
            }])
        });
        let button_id = crate::WidgetId::new(72);
        let builder = native_window("Platform Command")
            .size(360, 220)
            .ui_command_view(crate::column([
                crate::text::<UiCommand>("Settings"),
                crate::button("Save")
                    .id(button_id)
                    .on_click(UiCommand::app(crate::CommandId("zsui.platform.save"))),
            ]))
            .shared_ui_command_executor(executor.clone());
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(button_id))
            .expect("button should have a platform hit target");
        let mut runtime = builder.native_view_input_runtime();

        let report = runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + target.bounds.width / 2,
            y: target.bounds.y + target.bounds.height / 2,
        });

        assert!(report.handled);
        assert_eq!(report.ui_command_count, 1);
        assert_eq!(report.ui_command_ids, vec!["zsui.platform.save"]);
        assert!(report.errors.is_empty());
        assert_eq!(executor.report().executed_count, 1);
    }

    #[cfg(all(feature = "label", feature = "scroll"))]
    #[test]
    fn native_view_runtime_dispatches_platform_scroll_and_repaints() {
        fn scrolled(_offset: Dp) -> UiCommand {
            UiCommand::app(crate::CommandId("zsui.platform.scrolled"))
        }

        let executor = SharedUiCommandExecutor::new(|command: UiCommand| {
            Ok(vec![AppEvent::Custom {
                id: command.id.0.to_string(),
                payload: None,
            }])
        });
        let scroll_id = crate::WidgetId::new(73);
        let builder = native_window("Platform Scroll")
            .size(360, 220)
            .ui_command_view(
                crate::scroll(crate::column([
                    crate::text::<UiCommand>("First"),
                    crate::text::<UiCommand>("Second"),
                    crate::text::<UiCommand>("Third"),
                ]))
                .id(scroll_id)
                .content_height(Dp::new(600.0))
                .on_scroll(scrolled),
            )
            .shared_ui_command_executor(executor.clone());
        let before = builder
            .native_draw_plan()
            .cloned()
            .expect("scroll view should have an initial draw plan");
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(scroll_id))
            .expect("scroll view should have a platform hit target");
        let mut runtime = builder.native_view_input_runtime();

        let report = runtime.dispatch_pointer_scroll(
            Point {
                x: target.bounds.x + target.bounds.width / 2,
                y: target.bounds.y + target.bounds.height / 2,
            },
            Dp::new(48.0),
        );

        assert!(report.handled);
        assert_eq!(report.ui_command_ids, vec!["zsui.platform.scrolled"]);
        assert!(report.errors.is_empty());
        assert!(report.redraw_plan.is_some_and(|plan| plan != before));
        assert_eq!(executor.report().executed_count, 1);
    }

    #[cfg(all(feature = "button", feature = "label"))]
    #[test]
    fn native_view_runtime_traverses_focus_and_activates_from_keyboard() {
        let executor = SharedUiCommandExecutor::new(|command: UiCommand| {
            Ok(vec![AppEvent::Custom {
                id: command.id.0.to_string(),
                payload: None,
            }])
        });
        let first = crate::WidgetId::new(74);
        let second = crate::WidgetId::new(75);
        let builder = native_window("Platform Keyboard")
            .size(360, 220)
            .ui_command_view(crate::column([
                crate::button("First")
                    .id(first)
                    .on_click(UiCommand::app(crate::CommandId("zsui.keyboard.first"))),
                crate::button("Second")
                    .id(second)
                    .on_click(UiCommand::app(crate::CommandId("zsui.keyboard.second"))),
            ]))
            .shared_ui_command_executor(executor.clone());
        let first_bounds = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(first))
            .expect("first button should have focus geometry")
            .bounds;
        let second_bounds = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(second))
            .expect("second button should have focus geometry")
            .bounds;
        let mut runtime = builder.native_view_input_runtime();

        let first_focus = runtime.dispatch_key(NativeViewKey::Tab);
        let second_focus = runtime.dispatch_key(NativeViewKey::Tab);
        let activated = runtime.dispatch_key(NativeViewKey::Enter);

        assert!(first_focus.handled);
        assert!(first_focus.focus_visual_changed);
        assert_eq!(first_focus.focused_widget, Some(first.0));
        assert!(first_focus.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(command, NativeDrawCommand::StrokeRect { rect, width: 2, .. }
                    if rect.x == first_bounds.x + 1 && rect.y == first_bounds.y + 1)
            })
        }));
        assert!(second_focus.focus_visual_changed);
        assert_eq!(second_focus.focused_widget, Some(second.0));
        assert!(second_focus.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(command, NativeDrawCommand::StrokeRect { rect, width: 2, .. }
                    if rect.x == second_bounds.x + 1 && rect.y == second_bounds.y + 1)
            }) && !plan.commands.iter().any(|command| {
                matches!(command, NativeDrawCommand::StrokeRect { rect, width: 2, .. }
                    if rect.x == first_bounds.x + 1 && rect.y == first_bounds.y + 1)
            })
        }));
        assert!(activated.handled);
        assert_eq!(activated.ui_command_ids, vec!["zsui.keyboard.second"]);
        assert_eq!(executor.report().executed_count, 1);

        let blurred = runtime.blur_focus();
        assert!(blurred.focus_visual_changed);
        assert_eq!(blurred.focused_widget, None);
        assert!(blurred.redraw_plan.as_ref().is_some_and(|plan| {
            !plan.commands.iter().any(|command| {
                matches!(command, NativeDrawCommand::StrokeRect { rect, width: 2, .. }
                    if rect.x == first_bounds.x + 1 || rect.x == second_bounds.x + 1)
            })
        }));
    }

    #[cfg(all(feature = "label", feature = "textbox"))]
    #[test]
    fn native_view_runtime_routes_unicode_selection_and_replacement() {
        #[derive(Clone)]
        enum Msg {
            Changed(String),
            SelectionChanged(crate::ZsTextSelection),
            Undo,
        }
        struct State {
            value: String,
            selection: crate::ZsTextSelection,
        }

        let textbox_id = crate::WidgetId::new(76);
        let builder = native_window("Platform Text")
            .size(360, 220)
            .stateful_view_with_app_commands(
                State {
                    value: String::new(),
                    selection: crate::ZsTextSelection::default(),
                },
                move |state| {
                    crate::column([
                        crate::textbox(&state.value)
                            .id(textbox_id)
                            .on_change(Msg::Changed)
                            .on_text_selection_change(Msg::SelectionChanged),
                        crate::text(format!("Caret: {}", state.selection.caret)),
                    ])
                },
                |state, message, cx| match message {
                    Msg::Changed(value) => state.value = value,
                    Msg::SelectionChanged(selection) => state.selection = selection,
                    Msg::Undo => cx.text_edit_command(crate::ZsTextEditCommand::Undo),
                },
                |command| (command == &Command::custom("edit.undo")).then_some(Msg::Undo),
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(textbox_id))
            .expect("textbox should have a platform hit target");
        let mut runtime = builder.native_view_input_runtime();

        let focus = runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + target.bounds.width / 2,
            y: target.bounds.y + target.bounds.height / 2,
        });
        let typed = runtime.dispatch_text_input("A中文Z");
        runtime.dispatch_key(NativeViewKey::Home);
        runtime.dispatch_key(NativeViewKey::Right);
        runtime.dispatch_key_with_shift(NativeViewKey::Right, true);
        let selected = runtime.dispatch_key_with_shift(NativeViewKey::Right, true);
        let replaced = runtime.dispatch_text_input("🙂");
        let undone = runtime.dispatch_app_command(Command::custom("edit.undo"));

        assert_eq!(focus.focused_widget, Some(textbox_id.0));
        assert!(typed.handled);
        assert_eq!(selected.text_selection, Some((1, 3)));
        assert_eq!(selected.text_caret, Some(3));
        assert!(selected.text_selection_changed);
        assert_eq!(selected.message_count, 1);
        assert!(selected.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(
                    command,
                    NativeDrawCommand::FillRect {
                        fill: NativeDrawFill::RoleWithAlpha {
                            role: crate::ColorRole::Accent,
                            alpha: 64,
                        },
                        ..
                    }
                )
            })
        }));
        assert!(replaced.handled);
        assert_eq!(replaced.text_selection, Some((2, 2)));
        assert_eq!(replaced.message_count, 2);
        assert!(replaced.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(
                    command, crate::NativeDrawCommand::Text(text) if text.text == "A🙂Z"
                )
            }) && plan.commands.iter().any(|command| {
                matches!(
                    command, crate::NativeDrawCommand::Text(text) if text.text == "Caret: 2"
                )
            })
        }));
        assert_eq!(undone.text_edit_command_count, 1);
        assert_eq!(undone.text_undo_count, 1);
        assert_eq!(undone.text_selection, Some((1, 3)));
        assert!(undone.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(command, crate::NativeDrawCommand::Text(text) if text.text == "A中文Z")
            })
        }));
    }

    #[cfg(feature = "textbox")]
    #[test]
    fn native_view_runtime_single_line_textbox_reveals_caret_horizontally() {
        let widget = crate::WidgetId::new(973);
        let value = "E:/very/long/path/that/overflows/the/single-line-textbox-window";
        let builder = native_window("Single line scroll")
            .size(160, 80)
            .ui_command_view(crate::textbox::<UiCommand>(value).id(widget));
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(widget))
            .expect("textbox should have a platform hit target");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + 4,
            y: target.bounds.y + target.bounds.height / 2,
        });
        assert_eq!(runtime.text_edit_viewport(), Some((0, 0)));

        let end = runtime.dispatch_key(NativeViewKey::End);
        let (_, scroll) = runtime.text_edit_viewport().expect("text edit viewport");
        assert!(scroll > 0);
        let caret = end.ime_caret_rect.expect("caret rect");
        assert!(caret.x >= target.bounds.x);
        assert!(caret.x < target.bounds.x.saturating_add(target.bounds.width));
        let plan = end.redraw_plan.as_ref().expect("redraw plan");
        assert!(plan
            .commands
            .iter()
            .any(|command| matches!(command, NativeDrawCommand::PushClip { .. })));
        assert!(plan.commands.iter().any(|command| matches!(
            command,
            NativeDrawCommand::Text(text)
                if text.text == value && text.bounds.x < target.bounds.x
        )));

        // Clicking the right edge of the scrolled input hit-tests through the
        // offset and keeps the caret inside the visible window.
        let click = runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + target.bounds.width - 2,
            y: target.bounds.y + target.bounds.height / 2,
        });
        assert!(click.text_caret.unwrap_or(0) > value.chars().count() / 2);
        let (_, scroll) = runtime.text_edit_viewport().expect("text edit viewport");
        assert!(scroll > 0);

        let home = runtime.dispatch_key(NativeViewKey::Home);
        assert_eq!(runtime.text_edit_viewport(), Some((0, 0)));
        let caret = home.ime_caret_rect.expect("caret rect");
        assert!(caret.x <= target.bounds.x.saturating_add(16));
    }

    #[cfg(feature = "password-box")]
    #[test]
    fn native_view_runtime_password_box_scrolls_masked_text_without_leaking() {
        let widget = crate::WidgetId::new(974);
        let builder = native_window("Password scroll")
            .size(120, 60)
            .ui_command_view(
                crate::password_box::<UiCommand>(crate::ZsPassword::from(
                    "very-long-password-value",
                ))
                .id(widget),
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(widget))
            .expect("password box should have a platform hit target");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + 4,
            y: target.bounds.y + target.bounds.height / 2,
        });

        let end = runtime.dispatch_key(NativeViewKey::End);
        let (_, scroll) = runtime.text_edit_viewport().expect("text edit viewport");
        assert!(scroll > 0);
        let plan = end.redraw_plan.as_ref().expect("redraw plan");
        assert!(plan.commands.iter().all(|command| !matches!(
            command,
            NativeDrawCommand::Text(text) if text.text.contains("very-long")
        )));
        // The masked value is drawn as a plain Text command (SecureText only
        // appears while peek is held); it must be shifted by the same offset.
        assert!(plan.commands.iter().any(|command| matches!(
            command,
            NativeDrawCommand::Text(text) if text.bounds.x < target.bounds.x
        )));
        assert!(plan
            .commands
            .iter()
            .any(|command| matches!(command, NativeDrawCommand::PushClip { .. })));
    }

    #[cfg(feature = "password-box")]
    #[test]
    fn native_view_runtime_applies_protected_shortcuts_through_shared_capabilities() {
        let widget = crate::WidgetId::new(770);
        let builder = native_window("Protected edit shortcuts")
            .size(320, 120)
            .ui_command_view(crate::password_box::<UiCommand>("vault中").id(widget));
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(widget))
            .expect("password should expose focus geometry");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + 8,
            y: target.bounds.y + target.bounds.height / 2,
        });

        let selected = runtime.dispatch_text_edit_shortcut(crate::ZsTextEditCommand::SelectAll);
        let replaced = runtime.dispatch_text_input("next🙂");
        let copied = runtime.dispatch_text_edit_shortcut(crate::ZsTextEditCommand::Copy);
        let undone = runtime.dispatch_text_edit_shortcut(crate::ZsTextEditCommand::Undo);

        assert!(selected.handled);
        assert_eq!(selected.text_selection, Some((0, 6)));
        assert!(replaced.handled);
        assert_eq!(
            runtime
                .widget_password_value(widget)
                .as_ref()
                .map(crate::ZsPassword::as_str),
            Some("next🙂")
        );
        assert!(copied.handled);
        assert_eq!(copied.text_clipboard_write_count, 0);
        assert_eq!(undone.text_undo_count, 0);
        assert!(undone.errors.is_empty());
    }

    #[cfg(feature = "number-box")]
    #[test]
    fn native_view_runtime_applies_shared_shortcuts_to_number_draft() {
        let widget = crate::WidgetId::new(771);
        let builder = native_window("Number edit shortcuts")
            .size(320, 120)
            .ui_command_view(
                crate::number_box::<UiCommand>(Some(12.0), crate::ZsNumberRange::new(0.0, 100.0))
                    .id(widget),
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(widget))
            .expect("number box should expose focus geometry");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + 8,
            y: target.bounds.y + target.bounds.height / 2,
        });

        runtime.dispatch_text_edit_shortcut(crate::ZsTextEditCommand::SelectAll);
        runtime.dispatch_text_input("9.5");
        assert_eq!(runtime.widget_text_value(widget).as_deref(), Some("9.5"));
        let undone = runtime.dispatch_text_edit_shortcut(crate::ZsTextEditCommand::Undo);
        assert_eq!(undone.text_undo_count, 1);
        assert_eq!(runtime.widget_text_value(widget).as_deref(), Some("12"));
    }

    #[cfg(feature = "auto-suggest")]
    #[test]
    fn native_view_runtime_applies_shared_shortcuts_to_suggestion_query() {
        let widget = crate::WidgetId::new(772);
        let builder = native_window("Suggestion edit shortcuts")
            .size(320, 160)
            .ui_command_view(
                crate::auto_suggest_box::<crate::ZsAutoSuggestion, UiCommand>("be", []).id(widget),
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(widget))
            .expect("auto suggest should expose focus geometry");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + 8,
            y: target.bounds.y + target.bounds.height / 2,
        });

        runtime.dispatch_text_edit_shortcut(crate::ZsTextEditCommand::SelectAll);
        runtime.dispatch_text_input("beta");
        assert_eq!(runtime.widget_text_value(widget).as_deref(), Some("beta"));
        let undone = runtime.dispatch_text_edit_shortcut(crate::ZsTextEditCommand::Undo);
        assert_eq!(undone.text_undo_count, 1);
        assert_eq!(runtime.widget_text_value(widget).as_deref(), Some("be"));
    }

    #[cfg(all(feature = "command-palette", feature = "label"))]
    #[test]
    fn native_view_runtime_applies_shared_shortcuts_to_palette_query() {
        let widget = crate::WidgetId::new(773);
        let builder = native_window("Palette edit shortcuts")
            .size(480, 240)
            .ui_command_view(crate::command_palette(
                widget,
                true,
                "op",
                Vec::<crate::ZsCommandPaletteItem>::new(),
                crate::text::<UiCommand>("page"),
            ));
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(widget))
            .expect("command palette should expose focus geometry");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + 8,
            y: target.bounds.y + 8,
        });

        runtime.dispatch_text_edit_shortcut(crate::ZsTextEditCommand::SelectAll);
        runtime.dispatch_text_input("save");
        assert_eq!(runtime.widget_text_value(widget).as_deref(), Some("save"));
        let undone = runtime.dispatch_text_edit_shortcut(crate::ZsTextEditCommand::Undo);
        assert_eq!(undone.text_undo_count, 1);
        assert_eq!(runtime.widget_text_value(widget).as_deref(), Some("op"));
    }

    #[cfg(feature = "textbox")]
    #[test]
    fn native_view_runtime_moves_wrapped_editor_caret_by_visual_row() {
        #[derive(Clone)]
        enum Msg {
            Selection(crate::ZsTextSelection),
        }

        let editor = crate::WidgetId::new(760);
        let builder = native_window("Wrapped keyboard navigation")
            .size(48, 140)
            .stateful_view(
                crate::ZsTextSelection::default(),
                move |_selection| {
                    crate::text_editor("abcdef\nx\nuvwxyz")
                        .id(editor)
                        .width(crate::Dp::new(48.0))
                        .height(crate::Dp::new(120.0))
                        .on_text_selection_change(Msg::Selection)
                },
                |selection, message, _cx| match message {
                    Msg::Selection(next) => *selection = next,
                },
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(editor))
            .expect("wrapped editor should expose keyboard geometry");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + 24,
            y: target.bounds.y + 10,
        });

        let second_visual_row = runtime.dispatch_key(NativeViewKey::Down);
        let short_hard_line = runtime.dispatch_key(NativeViewKey::Down);
        let next_wrapped_line = runtime.dispatch_key(NativeViewKey::Down);
        let extended = runtime.dispatch_key_with_shift(NativeViewKey::Up, true);

        assert_eq!(second_visual_row.text_caret, Some(6));
        assert_eq!(short_hard_line.text_caret, Some(8));
        assert_eq!(next_wrapped_line.text_caret, Some(11));
        assert_eq!(extended.text_selection, Some((8, 11)));
        assert!(extended.text_selection_changed);
        assert_eq!(extended.message_count, 1);
    }

    #[cfg(feature = "textbox")]
    #[test]
    fn native_view_runtime_scrolls_editor_rows_and_reveals_keyboard_caret() {
        let editor = crate::WidgetId::new(761);
        let value = "row0\nrow1\nrow2\nrow3\nrow4\nrow5";
        let builder = native_window("Editor viewport")
            .size(160, 80)
            .ui_command_view(
                crate::text_editor::<UiCommand>(value)
                    .id(editor)
                    .width(crate::Dp::new(120.0))
                    .height(crate::Dp::new(52.0))
                    .on_text_selection_change(|_| UiCommand::app(crate::CommandId("selection"))),
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(editor))
            .expect("editor should expose viewport geometry");
        let point = Point {
            x: target.bounds.x + 8,
            y: target.bounds.y + 10,
        };
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(point);

        let scrolled = runtime.dispatch_pointer_scroll(point, Dp::new(48.0));
        let scrolled_row = runtime
            .text_edit
            .map(|state| state.first_visible_visual_row);
        let revealed = runtime.dispatch_key(NativeViewKey::Right);

        assert!(scrolled.handled);
        assert!(
            scrolled.redraw_plan.is_some(),
            "scroll row {scrolled_row:?}, target {:?}",
            target.bounds
        );
        let scrolled_text = scrolled
            .redraw_plan
            .as_ref()
            .into_iter()
            .flat_map(|plan| &plan.commands)
            .filter_map(|command| match command {
                NativeDrawCommand::Text(text) => Some(text.text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(
            scrolled_text.contains(&"row3") && !scrolled_text.contains(&"row0"),
            "unexpected scrolled editor text: {scrolled_text:?}"
        );
        assert!(revealed.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(
                |command| matches!(command, NativeDrawCommand::Text(text) if text.text == "row0"),
            )
        }));
    }

    #[cfg(feature = "textbox")]
    #[test]
    fn native_view_runtime_reveals_no_wrap_columns_and_offsets_pointer_hits() {
        let editor = crate::WidgetId::new(762);
        let builder = native_window("Horizontal editor viewport")
            .size(48, 70)
            .ui_command_view(
                crate::text_editor::<UiCommand>("0123456789")
                    .id(editor)
                    .text_wrap(crate::TextWrap::NoWrap)
                    .width(crate::Dp::new(48.0))
                    .height(crate::Dp::new(52.0))
                    .on_text_selection_change(|_| UiCommand::app(crate::CommandId("selection"))),
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(editor))
            .expect("no-wrap editor should expose viewport geometry");
        let left = Point {
            x: target.bounds.x + 8,
            y: target.bounds.y + 10,
        };
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(left);

        let revealed = runtime.dispatch_key(NativeViewKey::End);
        let clicked = runtime.dispatch_pointer_click(left);

        assert_eq!(revealed.text_caret, Some(10));
        assert!(revealed.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(command, NativeDrawCommand::Text(text)
                    if text.text == "0123456789" && text.bounds.x < target.bounds.x + 8)
            })
        }));
        assert_eq!(clicked.text_caret, Some(6));
    }

    #[cfg(feature = "textbox")]
    #[test]
    fn native_view_runtime_pages_editor_by_visible_rows_with_shift_selection() {
        let editor = crate::WidgetId::new(763);
        let value = "a0\nb1\nc2\nd3\ne4\nf5\ng6";
        let editor_height = editor_height_for_visible_rows(3);
        let builder = native_window("Paged editor viewport")
            .size(160, editor_height)
            .ui_command_view(
                crate::text_editor::<UiCommand>(value)
                    .id(editor)
                    .text_wrap(crate::TextWrap::NoWrap)
                    .width(crate::Dp::new(160.0))
                    .height(crate::Dp::new(editor_height as f32))
                    .on_text_selection_change(|_| UiCommand::app(crate::CommandId("selection"))),
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(editor))
            .expect("editor should expose page viewport geometry");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + 16,
            y: target.bounds.y + 10,
        });

        let page_down = runtime.dispatch_key(NativeViewKey::PageDown);
        let shift_page_down = runtime.dispatch_key_with_shift(NativeViewKey::PageDown, true);
        let page_up = runtime.dispatch_key(NativeViewKey::PageUp);

        assert_eq!(page_down.text_caret, Some(10));
        assert!(page_down.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(
                |command| matches!(command, NativeDrawCommand::Text(text) if text.text == "d3"),
            )
        }));
        assert_eq!(shift_page_down.text_selection, Some((10, 19)));
        assert_eq!(page_up.text_selection, Some((10, 10)));
    }

    #[cfg(all(feature = "label", feature = "textbox"))]
    #[test]
    fn native_view_runtime_drags_unicode_text_selection_and_replaces_it() {
        #[derive(Clone)]
        enum Msg {
            Changed(String),
        }

        let textbox_id = crate::WidgetId::new(80);
        let builder = native_window("Platform Pointer Selection")
            .size(360, 220)
            .stateful_view(
                "A中文Z".to_string(),
                move |value| crate::textbox(value).id(textbox_id).on_change(Msg::Changed),
                |value, message, _cx| match message {
                    Msg::Changed(next) => *value = next,
                },
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(textbox_id))
            .expect("textbox should have pointer selection geometry");
        let mut runtime = builder.native_view_input_runtime();

        let pressed = runtime.dispatch_pointer_down(
            Point {
                x: target.bounds.x + 16,
                y: target.bounds.y + 12,
            },
            false,
        );
        let dragged = runtime.dispatch_pointer_move(Point {
            x: target.bounds.x + 32,
            y: target.bounds.y + 12,
        });
        let released = runtime.dispatch_pointer_up(Point {
            x: target.bounds.x + 32,
            y: target.bounds.y + 12,
        });

        assert_eq!(pressed.text_selection, Some((1, 1)));
        assert!(pressed.text_drag_active);
        assert_eq!(dragged.text_selection, Some((1, 3)));
        assert!(dragged.text_selection_changed);
        assert!(dragged.text_drag_active);
        assert_eq!(released.text_selection, Some((1, 3)));
        assert!(!released.text_drag_active);
        assert!(dragged.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(
                    command,
                    NativeDrawCommand::FillRect {
                        fill: NativeDrawFill::RoleWithAlpha {
                            role: crate::ColorRole::Accent,
                            alpha: 64,
                        },
                        ..
                    }
                )
            })
        }));

        let replaced = runtime.dispatch_text_input("🙂");

        assert_eq!(replaced.text_selection, Some((2, 2)));
        assert_eq!(runtime.focused_text_input_value().as_deref(), Some("A🙂Z"));
    }

    #[cfg(feature = "textbox")]
    #[test]
    fn native_view_runtime_scrolls_editor_viewport_during_edge_drag() {
        let editor = crate::WidgetId::new(764);
        let value = "a0\nb1\nc2\nd3\ne4\nf5\ng6";
        let editor_height = editor_height_for_visible_rows(3);
        let builder = native_window("Editor edge drag")
            .size(160, editor_height)
            .ui_command_view(
                crate::text_editor::<UiCommand>(value)
                    .id(editor)
                    .text_wrap(crate::TextWrap::NoWrap)
                    .height(crate::Dp::new(editor_height as f32))
                    .on_text_selection_change(|_| UiCommand::app(crate::CommandId("selection"))),
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(editor))
            .expect("editor should expose edge-drag geometry");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_down(
            Point {
                x: target.bounds.x + 16,
                y: target.bounds.y + 10,
            },
            false,
        );
        let outside = Point {
            x: target.bounds.x + 16,
            y: target.bounds.y + target.bounds.height + 40,
        };

        let first = runtime.dispatch_pointer_move(outside);
        let second = runtime.dispatch_pointer_move(outside);

        assert_eq!(first.text_drag_scroll_count, 1);
        assert_eq!(first.text_selection, Some((1, 10)));
        assert_eq!(second.text_drag_scroll_count, 1);
        assert_eq!(second.text_selection, Some((1, 13)));
        assert!(second.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(
                |command| matches!(command, NativeDrawCommand::Text(text) if text.text == "c2"),
            )
        }));
    }

    #[cfg(feature = "slider")]
    #[test]
    fn native_view_runtime_routes_slider_drag_and_keyboard_steps() {
        #[derive(Clone)]
        enum Msg {
            Changed(f32),
        }

        let slider_id = crate::WidgetId::new(81);
        let range = crate::SliderRange::new(0.0, 100.0).step(5.0);
        let builder = native_window("Platform Slider")
            .size(360, 220)
            .stateful_view(
                0.0_f32,
                move |value| {
                    crate::slider(*value, range)
                        .id(slider_id)
                        .on_slide(Msg::Changed)
                },
                |value, message, _cx| match message {
                    Msg::Changed(next) => *value = next,
                },
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(slider_id))
            .expect("slider should have pointer geometry");
        let track = crate::zs_slider_render_plan(target.bounds, 0.0, Dpi::standard()).track;
        let mut runtime = builder.native_view_input_runtime();

        let pressed = runtime.dispatch_pointer_down(
            Point {
                x: track.x + track.width / 4,
                y: target.bounds.y + target.bounds.height / 2,
            },
            false,
        );
        let dragged = runtime.dispatch_pointer_move(Point {
            x: track.x + track.width * 3 / 4,
            y: target.bounds.y + target.bounds.height / 2,
        });
        let released = runtime.dispatch_pointer_up(Point {
            x: track.x + track.width * 3 / 4,
            y: target.bounds.y + target.bounds.height / 2,
        });
        let left = runtime.dispatch_key(NativeViewKey::Left);
        let coarse_right = runtime.dispatch_key_with_shift(NativeViewKey::Right, true);

        assert!(pressed.handled);
        assert_eq!(pressed.slider_value, Some(25.0));
        assert!(pressed.slider_drag_active);
        assert_eq!(dragged.slider_value, Some(75.0));
        assert!(dragged.slider_value_changed);
        assert!(!released.slider_drag_active);
        assert_eq!(left.slider_value, Some(70.0));
        assert_eq!(coarse_right.slider_value, Some(100.0));
        assert_eq!(runtime.widget_slider_state(slider_id), Some((100.0, range)));

        #[cfg(feature = "accessibility")]
        {
            let set = runtime.dispatch_accessibility_set_numeric_value(slider_id, 33.0);
            assert!(set.handled);
            assert!(set.slider_value_changed);
            assert_eq!(set.slider_value, Some(35.0));
            let increment = runtime.dispatch_accessibility_adjust_numeric_value(slider_id, 1);
            assert_eq!(increment.slider_value, Some(40.0));
            let decrement = runtime.dispatch_accessibility_adjust_numeric_value(slider_id, -1);
            assert_eq!(decrement.slider_value, Some(35.0));
            assert_eq!(runtime.widget_slider_state(slider_id), Some((35.0, range)));
        }
    }

    #[cfg(all(feature = "scroll", feature = "label"))]
    #[test]
    fn native_view_runtime_routes_scrollbar_track_and_offset_preserving_thumb_drag() {
        #[derive(Clone)]
        enum Msg {
            Scrolled(crate::Dp),
        }

        let scroll_id = crate::WidgetId::new(811);
        let builder = native_window("Platform Scrollbar")
            .size(320, 160)
            .stateful_view(
                crate::Dp::new(0.0),
                move |offset| {
                    crate::scroll(
                        crate::column((0..12).map(|index| {
                            crate::text(format!("Row {index}")).height(crate::Dp::new(32.0))
                        }))
                        .gap(crate::Dp::new(4.0)),
                    )
                    .id(scroll_id)
                    .content_height(crate::Dp::new(428.0))
                    .scroll_y(*offset)
                    .on_scroll(Msg::Scrolled)
                },
                |offset, message, _cx| match message {
                    Msg::Scrolled(next) => *offset = next,
                },
            );
        let mut runtime = builder.native_view_input_runtime();
        let initial = runtime
            .widget_scrollbar_layout(scroll_id)
            .expect("overflowing Scroll should expose a scrollbar");

        let track_click = Point {
            x: initial.track_hit.x,
            y: initial.track.y + initial.track.height / 2,
        };
        let clicked = runtime.dispatch_pointer_down(track_click, false);
        assert!(clicked.handled);
        assert_eq!(clicked.message_count, 1);
        let after_click = runtime
            .widget_scrollbar_layout(scroll_id)
            .expect("track click should retain scrollbar geometry");
        assert!(after_click.offset_y.0 > 0.0);

        let thumb_press = Point {
            x: after_click.thumb_hit.x,
            y: after_click.thumb.y + after_click.thumb.height / 3,
        };
        let pressed = runtime.dispatch_pointer_down(thumb_press, false);
        let dragged = runtime.dispatch_pointer_move(Point {
            x: thumb_press.x,
            y: after_click.track.y + after_click.track.height,
        });
        let released = runtime.dispatch_pointer_up(Point {
            x: thumb_press.x,
            y: after_click.track.y + after_click.track.height,
        });

        assert!(pressed.handled);
        assert!(pressed.scrollbar_drag_active);
        assert!(dragged.handled);
        assert!(dragged.scrollbar_drag_active);
        assert_eq!(dragged.message_count, 1);
        assert!(!released.scrollbar_drag_active);
        let final_layout = runtime
            .widget_scrollbar_layout(scroll_id)
            .expect("drag should retain scrollbar geometry");
        assert_eq!(final_layout.offset_y, final_layout.maximum_offset);
    }

    #[cfg(all(feature = "virtual-list", feature = "label"))]
    #[test]
    fn native_view_runtime_drags_items_repeater_scrollbar_with_typed_viewport_updates() {
        #[derive(Default)]
        struct State {
            viewport: Option<crate::ZsItemsRepeaterViewport>,
        }

        #[derive(Clone)]
        enum Msg {
            Viewport(crate::ZsItemsRepeaterViewport),
        }

        let list_id = crate::WidgetId::new(812);
        let builder = native_window("Platform ItemsRepeater")
            .size(320, 180)
            .stateful_view(
                State::default(),
                move |state| {
                    let list = crate::items_repeater(
                        40,
                        (0..10)
                            .chain(30..40)
                            .map(|index| (index, format!("Row {index}"))),
                        |index, label| {
                            crate::text(label).id(crate::WidgetId::new(9_000 + index as u64))
                        },
                    )
                    .id(list_id)
                    .height(crate::Dp::new(160.0))
                    .item_height(crate::Dp::new(32.0))
                    .item_metrics([
                        crate::ZsItemsRepeaterItemMetric::new(1, crate::Dp::new(56.0)),
                        crate::ZsItemsRepeaterItemMetric::new(3, crate::Dp::new(24.0)),
                    ])
                    .scroll_y(
                        state
                            .viewport
                            .map(|viewport| viewport.offset_y)
                            .unwrap_or(crate::Dp::new(0.0)),
                    )
                    .on_viewport_changed(Msg::Viewport);
                    crate::column([crate::text("Virtual records"), list])
                        .padding(crate::Dp::new(8.0))
                        .gap(crate::Dp::new(8.0))
                },
                |state, message, _cx| match message {
                    Msg::Viewport(viewport) => state.viewport = Some(viewport),
                },
            );
        let interaction = builder
            .native_view_interaction_plan()
            .expect("items repeater should expose scrollbar geometry");
        let track = interaction
            .hit_targets
            .iter()
            .find(|target| {
                target.widget == list_id
                    && target.kind == crate::ViewHitTargetKind::ItemsRepeaterScrollbarTrack
            })
            .copied()
            .expect("items repeater should expose a scrollbar track");
        let thumb = interaction
            .hit_targets
            .iter()
            .find(|target| {
                target.widget == list_id
                    && target.kind == crate::ViewHitTargetKind::ItemsRepeaterScrollbarThumb
            })
            .copied()
            .expect("items repeater should expose a scrollbar thumb");
        let press = Point {
            x: thumb.bounds.x + thumb.bounds.width / 2,
            y: thumb.bounds.y + thumb.bounds.height / 2,
        };
        let end = Point {
            x: press.x,
            y: track.bounds.y + track.bounds.height - 1,
        };
        let mut runtime = builder.native_view_input_runtime();
        let title_bounds = builder
            .native_live_view_runtime()
            .expect("stateful view runtime")
            .draw_plan()
            .commands
            .iter()
            .find_map(|command| match command {
                crate::NativeDrawCommand::Text(command) if command.text == "Virtual records" => {
                    Some(command.bounds)
                }
                _ => None,
            })
            .expect("title text command");

        let pressed = runtime.dispatch_pointer_down(press, false);
        let dragged = runtime.dispatch_pointer_move(end);
        let released = runtime.dispatch_pointer_up(end);

        assert!(pressed.handled);
        assert!(pressed.items_repeater_scrollbar_drag_active);
        assert!(dragged.handled);
        assert!(dragged.items_repeater_viewport_changed);
        assert!(dragged.items_repeater_scrollbar_drag_active);
        assert_eq!(dragged.message_count, 1);
        let redraw = dragged.redraw_plan.as_ref().expect("drag redraw plan");
        assert_eq!(
            redraw.commands.iter().find_map(|command| match command {
                crate::NativeDrawCommand::Text(command) if command.text == "Virtual records" => {
                    Some(command.bounds)
                }
                _ => None,
            }),
            Some(title_bounds),
            "a controlled viewport rebuild must not move sibling content",
        );
        assert!(!released.items_repeater_scrollbar_drag_active);
        let moved_thumb = runtime
            .current_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets
                    .iter()
                    .find(|target| {
                        target.widget == list_id
                            && target.kind == crate::ViewHitTargetKind::ItemsRepeaterScrollbarThumb
                    })
                    .copied()
            })
            .expect("refreshed items repeater should retain scrollbar geometry");
        assert!(moved_thumb.bounds.y > thumb.bounds.y);
    }

    #[cfg(feature = "number-box")]
    #[test]
    fn native_view_runtime_edits_and_steps_number_box() {
        #[derive(Clone)]
        enum Msg {
            Changed(Option<f64>),
        }

        let number_id = crate::WidgetId::new(810);
        let range = crate::ZsNumberRange::new(-10.0, 10.0)
            .step(0.5)
            .large_step(5.0);
        let builder = native_window("Platform NumberBox")
            .size(360, 220)
            .stateful_view(
                Some(2.5_f64),
                move |value| {
                    crate::number_box(*value, range)
                        .id(number_id)
                        .height(Dp::new(36.0))
                        .fraction_digits(1)
                        .on_number_change(Msg::Changed)
                },
                |value, message, _cx| match message {
                    Msg::Changed(next) => *value = next,
                },
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(number_id))
            .expect("number box should have text geometry");
        let render = crate::zs_number_box_render_plan(
            target.bounds,
            crate::ZsNumberBoxPlatformStyle::current(),
            Dpi::standard(),
        );
        let mut runtime = builder.native_view_input_runtime();

        let incremented = runtime.dispatch_pointer_click(Point {
            x: render.increment_button.x + render.increment_button.width / 2,
            y: render.increment_button.y + render.increment_button.height / 2,
        });
        let stepped = runtime.dispatch_key(NativeViewKey::Up);
        let page_stepped = runtime.dispatch_key(NativeViewKey::PageUp);
        let cleared = runtime.dispatch_text_input("\u{8}\u{8}\u{8}");
        let typed = runtime.dispatch_text_input("-1.5");
        let committed = runtime.dispatch_key(NativeViewKey::Enter);

        assert!(incremented.handled);
        assert!(stepped.handled);
        assert!(page_stepped.handled);
        assert!(cleared.handled);
        assert!(typed.handled);
        assert!(committed.handled);
        assert_eq!(runtime.focused_text_input_value().as_deref(), Some("-1.5"));

        #[cfg(feature = "accessibility")]
        {
            let set = runtime.dispatch_accessibility_set_numeric_value(number_id, 7.25);
            assert!(set.handled);
            assert_eq!(set.message_count, 1);
            assert_eq!(
                runtime.widget_number_box_accessibility_state(number_id),
                Some((Some(7.2), range))
            );
            let increment = runtime.dispatch_accessibility_adjust_numeric_value(number_id, 1);
            assert!(increment.handled);
            assert_eq!(
                runtime.widget_number_box_accessibility_state(number_id),
                Some((Some(7.7), range))
            );
            let decrement = runtime.dispatch_accessibility_adjust_numeric_value(number_id, -1);
            assert!(decrement.handled);
            assert_eq!(
                runtime.widget_number_box_accessibility_state(number_id),
                Some((Some(7.2), range))
            );
        }
    }

    #[cfg(feature = "radio")]
    #[test]
    fn native_view_runtime_selects_radio_from_pointer_and_keyboard() {
        #[derive(Clone)]
        enum Msg {
            Choose(usize),
        }

        let first = crate::WidgetId::new(82);
        let second = crate::WidgetId::new(83);
        let builder = native_window("Platform Radio")
            .size(360, 220)
            .stateful_view(
                0usize,
                move |selected| {
                    crate::column([
                        crate::radio_button("Balanced", *selected == 0)
                            .id(first)
                            .height(Dp::new(36.0))
                            .on_choose(Msg::Choose(0)),
                        crate::radio_button("Performance", *selected == 1)
                            .id(second)
                            .height(Dp::new(36.0))
                            .on_choose(Msg::Choose(1)),
                    ])
                },
                |selected, message, _cx| match message {
                    Msg::Choose(index) => *selected = index,
                },
            );
        let second_bounds = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(second))
            .expect("second radio should have pointer geometry")
            .bounds;
        let mut runtime = builder.native_view_input_runtime();

        let selected = runtime.dispatch_pointer_click(Point {
            x: second_bounds.x + 8,
            y: second_bounds.y + second_bounds.height / 2,
        });
        let keyboard = runtime.dispatch_key(NativeViewKey::Space);
        let moved = runtime.dispatch_key(NativeViewKey::Up);
        let boundary = runtime.dispatch_key(NativeViewKey::Up);
        let horizontal = runtime.dispatch_key(NativeViewKey::Left);
        let focus_only = runtime.dispatch_key_with_modifiers(NativeViewKey::Down, false, true);
        let tabbed = runtime.dispatch_key(NativeViewKey::Tab);

        assert!(selected.handled);
        assert!(selected.radio_selection_changed);
        assert!(keyboard.handled);
        assert!(keyboard.radio_selection_changed);
        assert!(moved.handled);
        assert!(moved.radio_selection_changed);
        assert!(moved.radio_keyboard_selection_changed);
        assert_eq!(moved.focused_widget, Some(first.0));
        assert!(boundary.handled);
        assert!(!boundary.radio_selection_changed);
        assert!(horizontal.handled);
        assert!(!horizontal.radio_selection_changed);
        assert!(focus_only.handled);
        assert!(focus_only.radio_keyboard_focus_only);
        assert!(!focus_only.radio_selection_changed);
        assert_eq!(focus_only.focused_widget, Some(second.0));
        assert!(tabbed.handled);
        assert_eq!(tabbed.focused_widget, Some(first.0));
        assert_eq!(runtime.widget_checked_value(first), Some(true));
        assert_eq!(runtime.widget_checked_value(second), Some(false));
    }

    #[cfg(all(feature = "tabs", feature = "label"))]
    #[test]
    fn native_view_runtime_routes_platform_tab_pointer_focus_and_selection() {
        #[derive(Clone)]
        enum Msg {
            Selected(crate::ZsTabId),
        }

        let tab_view_id = crate::WidgetId::new(90);
        let general = crate::ZsTabId::new(91);
        let advanced = crate::ZsTabId::new(92);
        let builder = native_window("Platform Tabs").size(420, 260).stateful_view(
            general,
            move |selected| {
                crate::tab_view(
                    [
                        crate::ZsTabItem::new(general, "General", crate::text("General content")),
                        crate::ZsTabItem::new(
                            advanced,
                            "Advanced",
                            crate::text("Advanced content"),
                        ),
                    ],
                    Some(*selected),
                )
                .id(tab_view_id)
                .on_tab_select(Msg::Selected)
            },
            |selected, message, _cx| match message {
                Msg::Selected(tab) => *selected = tab,
            },
        );
        let interaction = builder
            .native_view_interaction_plan()
            .expect("tabs should expose header interaction geometry");
        let first = interaction
            .hit_target_for_widget(general.header_widget_id(tab_view_id))
            .expect("first tab should be interactive");
        let second = interaction
            .hit_target_for_widget(advanced.header_widget_id(tab_view_id))
            .expect("second tab should be interactive");
        let second_point = Point {
            x: second.bounds.x + second.bounds.width / 2,
            y: second.bounds.y + second.bounds.height / 2,
        };
        let mut runtime = builder.native_view_input_runtime();

        let hovered = runtime.dispatch_pointer_move(second_point);
        let pressed = runtime.dispatch_pointer_down(second_point, false);
        let selected = runtime.dispatch_pointer_up(second_point);

        assert!(hovered.pointer_visual_changed);
        assert!(pressed.pointer_visual_changed);
        assert!(selected.tab_selection_changed);
        assert_eq!(
            selected.focused_widget,
            Some(advanced.header_widget_id(tab_view_id).0)
        );
        assert_eq!(
            runtime
                .live_view
                .as_ref()
                .and_then(|view| {
                    view.widget_tab_header_state(advanced.header_widget_id(tab_view_id))
                })
                .map(|state| state.selected),
            Some(true)
        );
        runtime.dispatch_pointer_down(second_point, false);
        let reselected = runtime.dispatch_pointer_up(second_point);
        assert!(!reselected.tab_selection_changed);
        assert_eq!(reselected.message_count, 0);

        let left = runtime.dispatch_key(NativeViewKey::Left);
        assert!(left.handled);
        assert_eq!(
            left.focused_widget,
            Some(general.header_widget_id(tab_view_id).0)
        );

        match crate::ZsTabPlatformStyle::current() {
            crate::ZsTabPlatformStyle::Windows => {
                assert!(left.tab_keyboard_focus_only);
                assert!(!left.tab_selection_changed);
                let activated = runtime.dispatch_key(NativeViewKey::Space);
                assert!(activated.tab_selection_changed);
                assert!(activated.tab_keyboard_selection_changed);
                let cycled = runtime.dispatch_key_with_modifiers(NativeViewKey::Tab, false, true);
                assert!(cycled.handled);
                assert!(cycled.tab_selection_changed);
                assert_eq!(
                    cycled.focused_widget,
                    Some(advanced.header_widget_id(tab_view_id).0)
                );
            }
            crate::ZsTabPlatformStyle::Macos => {
                assert!(left.tab_selection_changed);
                assert!(left.tab_keyboard_selection_changed);
                let right = runtime.dispatch_key(NativeViewKey::Right);
                assert!(right.tab_selection_changed);
                assert_eq!(
                    right.focused_widget,
                    Some(advanced.header_widget_id(tab_view_id).0)
                );
            }
            crate::ZsTabPlatformStyle::Gtk => {
                assert!(left.tab_keyboard_focus_only);
                assert!(!left.tab_selection_changed);
                let activated = runtime.dispatch_key(NativeViewKey::Space);
                assert!(activated.tab_selection_changed);
                let cycled =
                    runtime.dispatch_key_with_modifiers(NativeViewKey::PageDown, false, true);
                assert!(cycled.handled);
                assert!(cycled.tab_selection_changed);
                assert_eq!(
                    cycled.focused_widget,
                    Some(advanced.header_widget_id(tab_view_id).0)
                );
            }
        }
        assert!(first.bounds.x < second.bounds.x);
    }

    #[cfg(feature = "tabs")]
    #[test]
    fn tab_cycle_shortcuts_follow_each_platform_contract() {
        assert_eq!(
            native_tab_cycle_offset(
                crate::ZsTabPlatformStyle::Windows,
                NativeViewKey::Tab,
                false,
                true,
            ),
            Some(1)
        );
        assert_eq!(
            native_tab_cycle_offset(
                crate::ZsTabPlatformStyle::Windows,
                NativeViewKey::Tab,
                true,
                true,
            ),
            Some(-1)
        );
        assert_eq!(
            native_tab_cycle_offset(
                crate::ZsTabPlatformStyle::Gtk,
                NativeViewKey::PageUp,
                false,
                true,
            ),
            Some(-1)
        );
        assert_eq!(
            native_tab_cycle_offset(
                crate::ZsTabPlatformStyle::Gtk,
                NativeViewKey::PageDown,
                false,
                true,
            ),
            Some(1)
        );
        assert_eq!(
            native_tab_cycle_offset(
                crate::ZsTabPlatformStyle::Gtk,
                NativeViewKey::Tab,
                false,
                true,
            ),
            None
        );
        assert_eq!(
            native_tab_cycle_offset(
                crate::ZsTabPlatformStyle::Macos,
                NativeViewKey::Tab,
                false,
                true,
            ),
            None
        );
    }

    #[cfg(feature = "auto-suggest")]
    #[test]
    fn native_view_runtime_routes_auto_suggest_text_keyboard_pointer_and_clear() {
        #[derive(Clone)]
        enum Msg {
            Text(crate::ZsAutoSuggestTextChange),
            Chosen(crate::ZsAutoSuggestionId),
            Submitted(crate::ZsAutoSuggestSubmission),
            Expanded(bool),
        }
        struct State {
            query: String,
            expanded: bool,
            chosen: Option<crate::ZsAutoSuggestionId>,
            submission: Option<crate::ZsAutoSuggestSubmission>,
        }

        let widget = crate::WidgetId::new(184);
        let chosen = crate::ZsAutoSuggestionId::new(2);
        let builder = native_window("Platform Auto Suggest")
            .size(360, 240)
            .stateful_view(
                State {
                    query: "B".into(),
                    expanded: true,
                    chosen: None,
                    submission: None,
                },
                move |state| {
                    crate::column([
                        crate::auto_suggest_box(
                            state.query.clone(),
                            [
                                crate::ZsAutoSuggestion::new(1_u64, "Alpha"),
                                crate::ZsAutoSuggestion::new(chosen, "Beta"),
                                crate::ZsAutoSuggestion::new(3_u64, "Bravo"),
                            ],
                        )
                        .id(widget)
                        .expanded(state.expanded)
                        .highlighted_suggestion(state.expanded.then_some(state.chosen).flatten())
                        .on_auto_suggest_text_change(Msg::Text)
                        .on_suggestion_chosen(Msg::Chosen)
                        .on_query_submit(Msg::Submitted)
                        .on_expanded_change(Msg::Expanded),
                        crate::spacer(),
                    ])
                },
                |state, message, _cx| match message {
                    Msg::Text(change) => {
                        state.query = change.text;
                        if change.reason == crate::ZsAutoSuggestTextChangeReason::UserInput {
                            state.chosen = None;
                        }
                    }
                    Msg::Chosen(chosen) => state.chosen = Some(chosen),
                    Msg::Submitted(submission) => state.submission = Some(submission),
                    Msg::Expanded(expanded) => state.expanded = expanded,
                },
            );
        let suggestion = builder
            .native_view_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets.iter().copied().find(|target| {
                    target.kind
                        == crate::ViewHitTargetKind::AutoSuggestSuggestion { suggestion: chosen }
                })
            })
            .expect("expanded auto-suggest should expose strong-id row geometry");
        let mut runtime = builder.native_view_input_runtime();

        let pointer = runtime.dispatch_pointer_click(Point {
            x: suggestion.bounds.x + 8,
            y: suggestion.bounds.y + suggestion.bounds.height / 2,
        });
        assert!(pointer.handled);
        assert!(pointer.auto_suggest_submitted);
        assert!(pointer.auto_suggest_expanded_changed);
        assert_eq!(
            runtime.widget_auto_suggest_state(widget),
            Some(crate::ZsAutoSuggestState {
                query: "Beta".into(),
                suggestion_ids: vec![1_u64.into(), chosen, 3_u64.into()],
                highlighted: None,
                expanded: false,
            })
        );

        let typed = runtime.dispatch_text_input("x");
        assert!(typed.handled);
        assert!(typed.auto_suggest_expanded_changed);
        assert_eq!(runtime.widget_text_value(widget).as_deref(), Some("Betax"));
        let highlighted = runtime.dispatch_key(NativeViewKey::Down);
        assert!(highlighted.handled);
        assert!(highlighted.auto_suggest_highlight_changed);
        assert_eq!(
            runtime
                .widget_auto_suggest_state(widget)
                .and_then(|state| state.highlighted),
            Some(1_u64.into())
        );
        let submitted = runtime.dispatch_key(NativeViewKey::Enter);
        assert!(submitted.handled);
        assert!(submitted.auto_suggest_submitted);
        assert!(runtime
            .widget_auto_suggest_state(widget)
            .is_some_and(|state| state.query == "Alpha" && !state.expanded));

        let clear = runtime
            .current_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets
                    .iter()
                    .copied()
                    .find(|target| target.kind == crate::ViewHitTargetKind::AutoSuggestClear)
            })
            .expect("non-empty query should expose clear button");
        let cleared = runtime.dispatch_pointer_click(Point {
            x: clear.bounds.x + clear.bounds.width / 2,
            y: clear.bounds.y + clear.bounds.height / 2,
        });
        assert!(cleared.auto_suggest_cleared);
        assert_eq!(runtime.widget_text_value(widget).as_deref(), Some(""));
    }

    #[cfg(feature = "command-palette")]
    #[test]
    fn native_view_runtime_routes_command_palette_query_navigation_and_invocation() {
        #[derive(Clone)]
        enum Msg {
            Query(String),
            Highlight(crate::ZsCommandPaletteItemId),
            Invoke(crate::ZsCommandPaletteItemId),
            Open(bool),
        }
        struct State {
            query: String,
            highlighted: Option<crate::ZsCommandPaletteItemId>,
            invoked: Option<crate::ZsCommandPaletteItemId>,
            open: bool,
        }

        let widget = crate::WidgetId::new(204);
        let settings = crate::ZsCommandPaletteItemId::new(2);
        let builder = native_window("Platform Command Palette")
            .size(900, 620)
            .stateful_view(
                State {
                    query: String::new(),
                    highlighted: Some(1_u64.into()),
                    invoked: None,
                    open: true,
                },
                move |state| {
                    crate::command_palette(
                        widget,
                        state.open,
                        state.query.clone(),
                        [
                            crate::ZsCommandPaletteItem::new(1_u64, "Open file")
                                .icon(crate::ZsIcon::File),
                            crate::ZsCommandPaletteItem::new(settings, "Open settings")
                                .keywords(["preferences"])
                                .shortcut("Ctrl+,"),
                            crate::ZsCommandPaletteItem::new(3_u64, "Unavailable").enabled(false),
                        ],
                        crate::spacer(),
                    )
                    .highlighted_command(state.highlighted)
                    .on_command_palette_query_change(Msg::Query)
                    .on_command_palette_highlight_change(Msg::Highlight)
                    .on_command_palette_invoke(Msg::Invoke)
                    .on_command_palette_open_change(Msg::Open)
                },
                |state, message, _cx| match message {
                    Msg::Query(query) => state.query = query,
                    Msg::Highlight(item) => state.highlighted = Some(item),
                    Msg::Invoke(item) => {
                        state.invoked = Some(item);
                        state.open = false;
                    }
                    Msg::Open(open) => state.open = open,
                },
            );
        let mut runtime = builder.native_view_input_runtime();

        let moved = runtime.dispatch_key(NativeViewKey::Down);
        assert!(moved.handled);
        assert!(moved.command_palette_highlight_changed);
        assert_eq!(
            runtime
                .widget_command_palette_state(widget)
                .and_then(|state| state.highlighted),
            Some(settings)
        );

        let typed = runtime.dispatch_text_input("settings");
        assert!(typed.handled);
        assert!(typed.command_palette_query_changed);
        assert!(runtime
            .widget_command_palette_state(widget)
            .is_some_and(
                |state| state.query == "settings" && state.visible_items == vec![settings]
            ));

        let invoked = runtime.dispatch_key(NativeViewKey::Enter);
        assert!(invoked.handled);
        assert!(invoked.command_palette_invoked);
        assert!(invoked.command_palette_open_changed);
        assert!(runtime
            .widget_command_palette_state(widget)
            .is_some_and(|state| !state.open));
    }

    #[cfg(feature = "tree")]
    #[test]
    fn native_view_runtime_routes_tree_pointer_and_hierarchical_keyboard_navigation() {
        #[derive(Clone)]
        enum Msg {
            Selected(crate::ZsTreeNodeId),
            Expanded(crate::ZsTreeExpansionChange),
            Invoked(crate::ZsTreeNodeId),
        }
        struct State {
            selected: Option<crate::ZsTreeNodeId>,
            expanded: std::collections::BTreeSet<crate::ZsTreeNodeId>,
            invoked: Option<crate::ZsTreeNodeId>,
        }

        let widget = crate::WidgetId::new(185);
        let root = crate::ZsTreeNodeId::new(1);
        let folder = crate::ZsTreeNodeId::new(2);
        let leaf = crate::ZsTreeNodeId::new(3);
        let builder = native_window("Platform Tree").size(360, 260).stateful_view(
            State {
                selected: Some(folder),
                expanded: std::collections::BTreeSet::from([root]),
                invoked: None,
            },
            move |state| {
                crate::tree_view([crate::ZsTreeNode::new(root, "Workspace")
                    .icon(crate::ZsIcon::Folder)
                    .children([
                        crate::ZsTreeNode::new(folder, "src")
                            .icon(crate::ZsIcon::Folder)
                            .children([crate::ZsTreeNode::new(leaf, "lib.rs")]),
                        crate::ZsTreeNode::new(4, "Cargo.toml"),
                    ])])
                .id(widget)
                .expanded_tree_nodes(state.expanded.iter().copied())
                .selected_tree_node(state.selected)
                .on_tree_select(Msg::Selected)
                .on_tree_expansion_change(Msg::Expanded)
                .on_tree_invoke(Msg::Invoked)
            },
            |state, message, _cx| match message {
                Msg::Selected(node) => state.selected = Some(node),
                Msg::Expanded(change) => {
                    if change.expanded {
                        state.expanded.insert(change.node);
                    } else {
                        state.expanded.remove(&change.node);
                    }
                }
                Msg::Invoked(node) => state.invoked = Some(node),
            },
        );
        let expander = builder
            .native_view_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets.iter().copied().find(|target| {
                    target.kind == crate::ViewHitTargetKind::TreeNodeExpander { node: folder }
                })
            })
            .expect("collapsed folder should expose disclosure geometry");
        let mut runtime = builder.native_view_input_runtime();

        let expanded = runtime.dispatch_pointer_click(Point {
            x: expander.bounds.x + expander.bounds.width / 2,
            y: expander.bounds.y + expander.bounds.height / 2,
        });
        assert!(expanded.tree_expansion_changed);
        assert!(runtime
            .widget_tree_view_state(widget)
            .is_some_and(|state| state.row(folder).is_some_and(|row| row.expanded)));

        let leaf_row = runtime
            .current_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets
                    .iter()
                    .copied()
                    .find(|target| target.kind == crate::ViewHitTargetKind::TreeNode { node: leaf })
            })
            .expect("expanded folder should expose its leaf row");
        let invoked = runtime.dispatch_pointer_click(Point {
            x: leaf_row.bounds.x + leaf_row.bounds.width / 2,
            y: leaf_row.bounds.y + leaf_row.bounds.height / 2,
        });
        assert!(invoked.tree_selection_changed);
        assert!(invoked.tree_invoked);
        assert_eq!(
            runtime
                .widget_tree_view_state(widget)
                .and_then(|state| state.selected),
            Some(leaf)
        );

        let parent = runtime.dispatch_key(NativeViewKey::Left);
        assert!(parent.tree_selection_changed);
        assert_eq!(
            runtime
                .widget_tree_view_state(widget)
                .and_then(|state| state.selected),
            Some(folder)
        );
        let collapsed = runtime.dispatch_key(NativeViewKey::Left);
        assert!(collapsed.tree_expansion_changed);
        let keyboard = runtime.dispatch_key(NativeViewKey::Enter);
        assert!(keyboard.tree_invoked);
    }

    #[cfg(feature = "grid-view")]
    #[test]
    fn native_view_runtime_routes_grid_view_pointer_and_two_axis_keyboard_navigation() {
        #[derive(Clone)]
        enum Msg {
            Selected(crate::ZsGridViewItemId),
            Invoked(crate::ZsGridViewItemId),
        }
        struct State {
            selected: Option<crate::ZsGridViewItemId>,
            invoked: Option<crate::ZsGridViewItemId>,
        }

        let widget = crate::WidgetId::new(198);
        let first = crate::ZsGridViewItemId::new(1);
        let fifth = crate::ZsGridViewItemId::new(5);
        let builder = native_window("Platform GridView")
            .size(420, 300)
            .stateful_view(
                State {
                    selected: Some(first),
                    invoked: None,
                },
                move |state| {
                    crate::grid_view([
                        crate::ZsGridViewItem::new(1, "One"),
                        crate::ZsGridViewItem::new(2, "Two"),
                        crate::ZsGridViewItem::new(3, "Three"),
                        crate::ZsGridViewItem::new(4, "Four"),
                        crate::ZsGridViewItem::new(5, "Five"),
                        crate::ZsGridViewItem::new(6, "Six"),
                    ])
                    .id(widget)
                    .selected_grid_view_item(state.selected)
                    .on_grid_view_select(Msg::Selected)
                    .on_grid_view_invoke(Msg::Invoked)
                },
                |state, message, _cx| match message {
                    Msg::Selected(item) => state.selected = Some(item),
                    Msg::Invoked(item) => state.invoked = Some(item),
                },
            );
        let fifth_tile = builder
            .native_view_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets.iter().copied().find(|target| {
                    target.kind == crate::ViewHitTargetKind::GridViewItem { item: fifth }
                })
            })
            .expect("grid view should expose item hit geometry");
        let mut runtime = builder.native_view_input_runtime();

        let pointer = runtime.dispatch_pointer_click(Point {
            x: fifth_tile.bounds.x + fifth_tile.bounds.width / 2,
            y: fifth_tile.bounds.y + fifth_tile.bounds.height / 2,
        });
        assert!(pointer.grid_view_selection_changed);
        assert!(pointer.grid_view_invoked);
        assert_eq!(
            runtime
                .widget_grid_view_state(widget)
                .and_then(|state| state.selected),
            Some(fifth)
        );

        assert!(
            runtime
                .dispatch_key(NativeViewKey::Home)
                .grid_view_selection_changed
        );
        assert!(
            runtime
                .dispatch_key(NativeViewKey::Right)
                .grid_view_selection_changed
        );
        let expected_after_down = runtime.widget_grid_view_state(widget).and_then(|state| {
            let selected_index = state
                .selected
                .and_then(|selected| state.items.iter().position(|item| *item == selected))?;
            let target = selected_index
                .saturating_add(state.column_count.max(1))
                .min(state.items.len().saturating_sub(1));
            state.items.get(target).copied()
        });
        assert!(
            runtime
                .dispatch_key(NativeViewKey::Down)
                .grid_view_selection_changed
        );
        assert_eq!(
            runtime
                .widget_grid_view_state(widget)
                .and_then(|state| state.selected),
            expected_after_down
        );
        assert!(runtime.dispatch_key(NativeViewKey::Enter).grid_view_invoked);
    }

    #[cfg(feature = "table")]
    #[test]
    fn native_view_runtime_routes_table_sort_row_pointer_and_keyboard_navigation() {
        #[derive(Clone)]
        enum Msg {
            Selected(crate::ZsTableRowId),
            Sorted(crate::ZsTableSort),
            Invoked(crate::ZsTableRowId),
        }
        struct State {
            selected: Option<crate::ZsTableRowId>,
            sort: Option<crate::ZsTableSort>,
            invoked: Option<crate::ZsTableRowId>,
        }

        let widget = crate::WidgetId::new(186);
        let name = crate::ZsTableColumnId::new(1);
        let first = crate::ZsTableRowId::new(10);
        let second = crate::ZsTableRowId::new(11);
        let builder = native_window("Platform Table")
            .size(360, 240)
            .stateful_view(
                State {
                    selected: Some(first),
                    sort: None,
                    invoked: None,
                },
                move |state| {
                    crate::data_grid(
                        [
                            crate::ZsTableColumn::new(name, "Name").sortable(true),
                            crate::ZsTableColumn::new(2, "Size").fixed_width(crate::Dp::new(80.0)),
                        ],
                        [
                            crate::ZsTableRow::new(first, ["Cargo.toml", "4 KB"]),
                            crate::ZsTableRow::new(second, ["src", "—"]),
                        ],
                    )
                    .id(widget)
                    .selected_table_row(state.selected)
                    .table_sort(state.sort)
                    .on_table_select(Msg::Selected)
                    .on_table_sort(Msg::Sorted)
                    .on_table_invoke(Msg::Invoked)
                },
                |state, message, _cx| match message {
                    Msg::Selected(row) => state.selected = Some(row),
                    Msg::Sorted(sort) => state.sort = Some(sort),
                    Msg::Invoked(row) => state.invoked = Some(row),
                },
            );
        let interaction = builder
            .native_view_interaction_plan()
            .expect("table interaction plan");
        let header = interaction
            .hit_targets
            .iter()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::TableHeader { column: name })
            .expect("sortable header");
        let second_row = interaction
            .hit_targets
            .iter()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::TableRow { row: second })
            .expect("second row");
        let mut runtime = builder.native_view_input_runtime();

        let sorted = runtime.dispatch_pointer_click(Point {
            x: header.bounds.x + header.bounds.width / 2,
            y: header.bounds.y + header.bounds.height / 2,
        });
        assert!(sorted.table_sort_changed);
        assert_eq!(
            runtime
                .widget_table_state(widget)
                .and_then(|state| state.sort),
            Some(crate::ZsTableSort::new(
                name,
                crate::ZsTableSortDirection::Ascending
            ))
        );

        let invoked = runtime.dispatch_pointer_click(Point {
            x: second_row.bounds.x + second_row.bounds.width / 2,
            y: second_row.bounds.y + second_row.bounds.height / 2,
        });
        assert!(invoked.table_selection_changed);
        assert!(invoked.table_invoked);
        assert_eq!(
            runtime
                .widget_table_state(widget)
                .and_then(|state| state.selected),
            Some(second)
        );

        let moved = runtime.dispatch_key(NativeViewKey::Up);
        assert!(moved.table_selection_changed);
        let keyboard = runtime.dispatch_key(NativeViewKey::Enter);
        assert!(keyboard.table_invoked);
    }

    #[cfg(feature = "dialog")]
    #[test]
    fn native_view_runtime_traps_modal_focus_and_routes_typed_dialog_response() {
        #[derive(Clone)]
        enum Msg {
            Responded(crate::ZsContentDialogResult),
        }
        struct State {
            open: bool,
            result: Option<crate::ZsContentDialogResult>,
        }

        let widget = crate::WidgetId::new(187);
        let background = crate::WidgetId::new(188);
        let dialog_spec =
            crate::ZsContentDialogSpec::new("Choose whether to continue or cancel.", "Cancel")
                .title("Continue operation?")
                .primary_button("Continue")
                .secondary_button("Review")
                .default_button(crate::ZsContentDialogButton::Primary);
        let expected_after_tab =
            crate::platform_component_profile::PlatformComponentProfile::current()
                .dialog
                .relative_button(&dialog_spec, crate::ZsContentDialogButton::Primary, 1);
        let build = || {
            let dialog_spec = dialog_spec.clone();
            native_window("Platform Dialog")
                .size(640, 400)
                .stateful_view(
                    State {
                        open: true,
                        result: None,
                    },
                    move |state| {
                        crate::content_dialog(
                            widget,
                            state.open,
                            dialog_spec.clone(),
                            crate::spacer().id(background),
                        )
                        .on_dialog_result(Msg::Responded)
                    },
                    |state, message, _cx| match message {
                        Msg::Responded(result) => {
                            state.open = false;
                            state.result = Some(result);
                        }
                    },
                )
        };
        let builder = build();
        let interaction = builder
            .native_view_interaction_plan()
            .expect("open dialog interaction plan");
        let scrim = interaction
            .hit_targets
            .iter()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::ContentDialogScrim)
            .expect("modal scrim");
        let mut runtime = builder.native_view_input_runtime();

        let caught = runtime.dispatch_pointer_click(Point {
            x: scrim.bounds.x + 2,
            y: scrim.bounds.y + 2,
        });
        assert!(caught.handled);
        assert!(!caught.content_dialog_responded);
        assert!(runtime
            .widget_content_dialog_state(widget)
            .is_some_and(|(state, _)| state.open));
        let suppressed = runtime.dispatch_text_input("x");
        assert!(suppressed.handled);
        assert_eq!(suppressed.message_count, 0);

        let focused = runtime.dispatch_key(NativeViewKey::Tab);
        assert!(focused.handled);
        assert!(focused.content_dialog_focus_changed);
        assert_eq!(focused.focused_widget, Some(widget.0));
        assert_eq!(
            runtime
                .widget_content_dialog_state(widget)
                .map(|(state, _)| state.focused_button),
            Some(expected_after_tab)
        );

        let responded = runtime.dispatch_key(NativeViewKey::Enter);
        assert!(responded.handled);
        assert!(responded.content_dialog_responded);
        assert_eq!(responded.message_count, 1);
        assert!(runtime
            .widget_content_dialog_state(widget)
            .is_some_and(|(state, _)| !state.open));
        assert_eq!(
            runtime
                .current_interaction_plan()
                .and_then(|plan| plan.first_focus_target())
                .map(|target| target.widget),
            Some(background)
        );

        #[cfg(feature = "accessibility")]
        {
            let mut accessibility_runtime = build().native_view_input_runtime();
            let secondary = crate::content_dialog::zs_content_dialog_button_accessibility_id(
                widget,
                crate::ZsContentDialogButton::Secondary,
            );
            let primary = crate::content_dialog::zs_content_dialog_button_accessibility_id(
                widget,
                crate::ZsContentDialogButton::Primary,
            );
            assert_eq!(
                accessibility_runtime.semantic_accessibility_focus(),
                Some(primary)
            );
            let focused = accessibility_runtime.dispatch_accessibility_focus(secondary);
            assert!(focused.handled);
            assert!(focused.content_dialog_focus_changed);
            assert_eq!(
                accessibility_runtime.semantic_accessibility_focus(),
                Some(secondary)
            );
            assert_eq!(
                accessibility_runtime
                    .widget_content_dialog_state(widget)
                    .map(|(state, _)| state.focused_button),
                Some(crate::ZsContentDialogButton::Secondary)
            );
            let invoked = accessibility_runtime.dispatch_accessibility_invoke(primary);
            assert!(invoked.handled);
            assert!(invoked.content_dialog_responded);
            assert_eq!(invoked.message_count, 1);
            assert!(accessibility_runtime
                .widget_content_dialog_state(widget)
                .is_some_and(|(state, _)| !state.open));
        }
    }

    #[cfg(all(feature = "button", feature = "flyout", feature = "label"))]
    #[test]
    fn native_view_runtime_traps_flyout_focus_and_closes_on_all_native_boundaries() {
        #[derive(Clone)]
        enum Msg {
            Action,
            Dismissed(crate::ZsFlyoutDismissReason),
        }
        struct State {
            open: bool,
            action_count: usize,
            dismiss_reason: Option<crate::ZsFlyoutDismissReason>,
        }

        let presenter = crate::WidgetId::new(201);
        let target = crate::WidgetId::new(202);
        let content_action = crate::WidgetId::new(203);
        let background = crate::WidgetId::new(204);
        let build = || {
            native_window("Platform Flyout")
                .size(640, 400)
                .stateful_view(
                    State {
                        open: true,
                        action_count: 0,
                        dismiss_reason: None,
                    },
                    move |state| {
                        crate::flyout(
                            presenter,
                            state.open,
                            target,
                            crate::ZsFlyoutSpec::new(Dp::new(220.0), Dp::new(96.0)),
                            crate::column(vec![
                                crate::text("Platform popover content"),
                                crate::button("Apply")
                                    .id(content_action)
                                    .on_click(Msg::Action),
                            ]),
                            crate::column(vec![
                                crate::button("Open details").id(target),
                                crate::button("Background action").id(background),
                            ]),
                        )
                        .on_flyout_dismiss(Msg::Dismissed)
                    },
                    |state, message, _cx| match message {
                        Msg::Action => state.action_count = state.action_count.saturating_add(1),
                        Msg::Dismissed(reason) => {
                            state.open = false;
                            state.dismiss_reason = Some(reason);
                        }
                    },
                )
        };

        let builder = build();
        let interaction = builder
            .native_view_interaction_plan()
            .expect("open flyout interaction plan");
        let action = interaction
            .hit_targets
            .iter()
            .copied()
            .find(|target| target.widget == content_action)
            .expect("arbitrary flyout content action");
        let scrim = interaction
            .hit_targets
            .iter()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::FlyoutScrim)
            .expect("flyout light-dismiss surface");
        let mut runtime = builder.native_view_input_runtime();
        assert_eq!(runtime.focused_widget(), Some(content_action));

        let invoked = runtime.dispatch_pointer_click(Point {
            x: action.bounds.x + action.bounds.width / 2,
            y: action.bounds.y + action.bounds.height / 2,
        });
        assert_eq!(invoked.message_count, 1);
        assert!(runtime
            .widget_flyout_state(presenter)
            .is_some_and(|state| state.open));
        let tabbed = runtime.dispatch_key(NativeViewKey::Tab);
        assert!(tabbed.handled);
        assert_ne!(runtime.focused_widget(), Some(background));
        let escaped = runtime.dispatch_key(NativeViewKey::Escape);
        assert!(escaped.handled);
        assert_eq!(escaped.message_count, 1);
        assert!(runtime
            .widget_flyout_state(presenter)
            .is_some_and(|state| !state.open));

        let mut outside_runtime = build().native_view_input_runtime();
        let outside = outside_runtime.dispatch_pointer_click(Point {
            x: scrim.bounds.x + 2,
            y: scrim.bounds.y + scrim.bounds.height - 2,
        });
        assert!(outside.handled);
        assert_eq!(outside.message_count, 1);
        assert!(outside_runtime
            .widget_flyout_state(presenter)
            .is_some_and(|state| !state.open));

        let mut attached_runtime = build().native_view_input_runtime();
        let attached = attached_runtime.synchronize_surface(
            Rect {
                x: 0,
                y: 0,
                width: 620,
                height: 380,
            },
            crate::Dpi::standard(),
        );
        assert!(attached.surface_changed);
        assert!(attached_runtime
            .widget_flyout_state(presenter)
            .is_some_and(|state| state.open));
        let attached_action = attached_runtime
            .current_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(content_action))
            .expect("attached flyout content action");
        let attached_invoked = attached_runtime.dispatch_pointer_click(Point {
            x: attached_action.bounds.x + attached_action.bounds.width / 2,
            y: attached_action.bounds.y + attached_action.bounds.height / 2,
        });
        assert_eq!(attached_invoked.message_count, 1);

        let mut resize_runtime = build().native_view_input_runtime();
        let resized = resize_runtime.set_surface(
            Rect {
                x: 0,
                y: 0,
                width: 720,
                height: 460,
            },
            Dpi::standard(),
        );
        assert!(resized.surface_changed);
        assert_eq!(resized.message_count, 1);
        assert!(resize_runtime
            .widget_flyout_state(presenter)
            .is_some_and(|state| !state.open));
    }

    #[cfg(all(feature = "button", feature = "split-view"))]
    #[test]
    fn native_view_runtime_closes_overlay_split_view_with_escape() {
        #[derive(Clone)]
        enum Msg {
            Open(bool),
        }
        struct State {
            open: bool,
        }

        let split = crate::WidgetId::new(211);
        let pane_action = crate::WidgetId::new(212);
        let content_action = crate::WidgetId::new(213);
        let builder = native_window("Platform SplitView")
            .size(560, 400)
            .stateful_view(
                State { open: true },
                move |state| {
                    crate::split_view(
                        split,
                        crate::ZsSplitViewSpec::new(state.open),
                        crate::button("Pane action").id(pane_action),
                        crate::button("Content action").id(content_action),
                    )
                    .on_split_view_open_change(Msg::Open)
                },
                |state, message, _cx| match message {
                    Msg::Open(open) => state.open = open,
                },
            );

        let mut runtime = builder.native_view_input_runtime();
        assert!(runtime.current_interaction_plan().is_some_and(|plan| plan
            .hit_targets
            .iter()
            .any(|target| { target.kind == crate::ViewHitTargetKind::SplitViewScrim })));
        let tabbed = runtime.dispatch_key(NativeViewKey::Tab);
        assert!(tabbed.handled);
        assert_eq!(runtime.focused_widget(), Some(pane_action));

        let escaped = runtime.dispatch_key(NativeViewKey::Escape);
        assert!(escaped.handled);
        assert_eq!(escaped.message_count, 1);
        let closed = runtime
            .current_interaction_plan()
            .expect("closed SplitView interaction plan");
        assert!(!closed
            .hit_targets
            .iter()
            .any(|target| { target.kind == crate::ViewHitTargetKind::SplitViewScrim }));
        assert!(closed
            .hit_targets
            .iter()
            .any(|target| target.widget == content_action));
    }

    #[cfg(all(feature = "button", feature = "menu-flyout"))]
    #[test]
    fn native_view_runtime_routes_menu_flyout_keyboard_submenus_and_commands() {
        #[derive(Clone)]
        enum Msg {
            Command(crate::Command),
            Open(bool),
        }
        struct State {
            open: bool,
            command: Option<crate::Command>,
        }

        let presenter = crate::WidgetId::new(205);
        let target = crate::WidgetId::new(206);
        let build = |initial_open| {
            native_window("Platform MenuFlyout")
                .size(640, 400)
                .stateful_view(
                    State {
                        open: initial_open,
                        command: None,
                    },
                    move |state| {
                        crate::menu_flyout(
                            presenter,
                            state.open,
                            target,
                            crate::MenuSpec::new()
                                .item("Open / 打开", crate::Command::custom("document.open"))
                                .separator()
                                .submenu(
                                    "Recent / 最近",
                                    crate::MenuSpec::new().submenu(
                                        "Projects / 项目",
                                        crate::MenuSpec::new()
                                            .item("One", crate::Command::custom("recent.one")),
                                    ),
                                ),
                            crate::button("Menu / 菜单")
                                .id(target)
                                .on_click(Msg::Open(true)),
                        )
                        .on_menu_flyout_command(Msg::Command)
                        .on_menu_flyout_open_change(Msg::Open)
                    },
                    |state, message, _cx| match message {
                        Msg::Command(command) => state.command = Some(command),
                        Msg::Open(open) => state.open = open,
                    },
                )
        };

        let mut runtime = build(true).native_view_input_runtime();
        assert_eq!(runtime.focused_widget(), Some(presenter));
        assert!(runtime
            .widget_menu_flyout_state(presenter)
            .is_some_and(|(state, _)| state.highlighted == Some(crate::ZsMenuFlyoutPath::root(0))));

        let submenu = runtime.dispatch_key(NativeViewKey::Down);
        assert!(submenu.handled);
        assert!(submenu.menu_flyout_highlight_changed);
        let opened = runtime.dispatch_key(NativeViewKey::Right);
        assert!(opened.handled);
        assert!(opened.menu_flyout_submenu_changed);
        assert!(runtime
            .widget_menu_flyout_state(presenter)
            .is_some_and(|(state, _)| state.open_submenus
                == vec![crate::ZsMenuFlyoutPath::root(2)]
                && state.highlighted == Some(crate::ZsMenuFlyoutPath::child(2, 0))));

        let opened_deep = runtime.dispatch_key(NativeViewKey::Right);
        assert!(opened_deep.handled);
        assert!(opened_deep.menu_flyout_submenu_changed);
        let project = crate::ZsMenuFlyoutPath::child(2, 0);
        let recent = project.descendant(0).expect("third MenuFlyout level");
        assert!(runtime
            .widget_menu_flyout_state(presenter)
            .is_some_and(|(state, _)| state.open_submenus
                == vec![crate::ZsMenuFlyoutPath::root(2), project]
                && state.highlighted == Some(recent)));

        let closed_deep = runtime.dispatch_key(NativeViewKey::Left);
        assert!(closed_deep.menu_flyout_submenu_changed);
        assert!(runtime
            .widget_menu_flyout_state(presenter)
            .is_some_and(|(state, _)| state.open_submenus
                == vec![crate::ZsMenuFlyoutPath::root(2)]
                && state.highlighted == Some(project)));
        let reopened_deep = runtime.dispatch_key(NativeViewKey::Right);
        assert!(reopened_deep.menu_flyout_submenu_changed);

        let invoked = runtime.dispatch_key(NativeViewKey::Enter);
        assert!(invoked.handled);
        assert!(invoked.menu_flyout_invoked);
        assert!(invoked.menu_flyout_open_changed);
        assert_eq!(invoked.message_count, 2);
        assert!(runtime
            .widget_menu_flyout_state(presenter)
            .is_some_and(|(state, _)| !state.open));

        let mut hover_runtime = build(true).native_view_input_runtime();
        hover_runtime.set_menu_flyout_open_delay(std::time::Duration::from_millis(40));
        let submenu_target = hover_runtime
            .current_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets.iter().copied().find(|target| {
                    matches!(
                        target.kind,
                        crate::ViewHitTargetKind::MenuFlyoutItem { path, .. }
                            if path == crate::ZsMenuFlyoutPath::root(2)
                    )
                })
            })
            .expect("root submenu target");
        let submenu_point = Point {
            x: submenu_target.bounds.x + submenu_target.bounds.width / 2,
            y: submenu_target.bounds.y + submenu_target.bounds.height / 2,
        };
        let now = std::time::Instant::now();
        let hovered = hover_runtime.dispatch_pointer_move_at(submenu_point, now);
        assert!(hovered.menu_flyout_highlight_changed);
        assert!(hover_runtime
            .transient_poll_interval_ms()
            .is_some_and(|delay| delay <= 40));
        let _ = hover_runtime.refresh_transient_view_at(now + std::time::Duration::from_millis(39));
        assert!(hover_runtime
            .widget_menu_flyout_state(presenter)
            .is_some_and(|(state, _)| state.open_submenus.is_empty()));
        let opened =
            hover_runtime.refresh_transient_view_at(now + std::time::Duration::from_millis(40));
        assert!(opened.menu_flyout_submenu_changed);
        assert!(hover_runtime
            .widget_menu_flyout_state(presenter)
            .is_some_and(
                |(state, _)| state.open_submenus == vec![crate::ZsMenuFlyoutPath::root(2)]
            ));

        let mut escaped_runtime = build(true).native_view_input_runtime();
        let escaped = escaped_runtime.dispatch_key(NativeViewKey::Escape);
        assert!(escaped.handled);
        assert!(escaped.menu_flyout_open_changed);
        assert_eq!(escaped.message_count, 1);
        assert!(escaped_runtime
            .widget_menu_flyout_state(presenter)
            .is_some_and(|(state, _)| !state.open));

        let mut restored_runtime = build(false).native_view_input_runtime();
        let target_bounds = restored_runtime
            .current_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(target))
            .expect("closed MenuFlyout target")
            .bounds;
        let opened = restored_runtime.dispatch_pointer_click(Point {
            x: target_bounds.x + target_bounds.width / 2,
            y: target_bounds.y + target_bounds.height / 2,
        });
        assert_eq!(opened.message_count, 1);
        assert_eq!(restored_runtime.focused_widget(), Some(presenter));
        let restored = restored_runtime.dispatch_key(NativeViewKey::Escape);
        assert!(restored.menu_flyout_open_changed);
        assert_eq!(restored_runtime.focused_widget(), Some(target));

        let mut resize_runtime = build(true).native_view_input_runtime();
        let resized = resize_runtime.set_surface(
            Rect {
                x: 0,
                y: 0,
                width: 720,
                height: 460,
            },
            Dpi::standard(),
        );
        assert!(resized.surface_changed);
        assert!(resized.menu_flyout_open_changed);
        assert_eq!(resized.message_count, 1);
        assert!(resize_runtime
            .widget_menu_flyout_state(presenter)
            .is_some_and(|(state, _)| !state.open));

        #[cfg(feature = "accessibility")]
        {
            let root_submenu = crate::ZsMenuFlyoutPath::root(2);
            let nested_submenu = crate::ZsMenuFlyoutPath::child(2, 0);
            let mut accessibility_runtime = build(true).native_view_input_runtime();
            let focused =
                accessibility_runtime.dispatch_accessibility_menu_flyout_focus(root_submenu);
            assert!(focused.handled);
            assert!(focused.menu_flyout_highlight_changed);
            let expanded = accessibility_runtime
                .dispatch_accessibility_menu_flyout_expanded(root_submenu, true);
            assert!(expanded.handled);
            assert!(expanded.menu_flyout_submenu_changed);
            let expanded_nested = accessibility_runtime
                .dispatch_accessibility_menu_flyout_expanded(nested_submenu, true);
            assert!(expanded_nested.menu_flyout_submenu_changed);
            assert!(accessibility_runtime
                .widget_menu_flyout_state(presenter)
                .is_some_and(
                    |(state, _)| state.open_submenus == vec![root_submenu, nested_submenu]
                ));
            let collapsed_nested = accessibility_runtime
                .dispatch_accessibility_menu_flyout_expanded(nested_submenu, false);
            assert!(collapsed_nested.menu_flyout_submenu_changed);
            assert!(accessibility_runtime
                .widget_menu_flyout_state(presenter)
                .is_some_and(|(state, _)| state.open_submenus == vec![root_submenu]));
            let invoked = accessibility_runtime
                .dispatch_accessibility_menu_flyout_invoke(crate::ZsMenuFlyoutPath::root(0));
            assert!(invoked.menu_flyout_invoked);
            assert!(invoked.menu_flyout_open_changed);
            assert!(accessibility_runtime
                .widget_menu_flyout_state(presenter)
                .is_some_and(|(state, _)| !state.open));
        }
    }

    #[cfg(feature = "context-menu")]
    #[test]
    fn native_view_runtime_opens_context_menu_from_secondary_click_without_app_listener() {
        #[derive(Clone)]
        enum Msg {
            Command(crate::Command),
        }
        struct State {
            command: Option<crate::Command>,
        }

        let presenter = crate::WidgetId::new(8_205);
        let mut runtime = native_window("Context Menu")
            .size(640, 400)
            .stateful_view(
                State { command: None },
                move |_state| {
                    crate::context_menu(
                        presenter,
                        crate::MenuSpec::new()
                            .item("Inspect", crate::Command::custom("row.inspect")),
                        crate::spacer(),
                    )
                    .on_menu_flyout_command(Msg::Command)
                },
                |state, message, _cx| match message {
                    Msg::Command(command) => state.command = Some(command),
                },
            )
            .native_view_input_runtime();

        let anchor = Point { x: 377, y: 211 };
        let opened = runtime.dispatch_pointer_down_with_button(
            anchor,
            ZsPointerButton::Secondary,
            ZsPointerModifiers::default(),
        );
        assert!(opened.handled);
        assert!(opened.menu_flyout_open_changed);
        assert_eq!(opened.message_count, 0);
        assert!(runtime
            .widget_menu_flyout_state(presenter)
            .is_some_and(|(state, _)| state.open));

        let command = runtime
            .current_interaction_plan()
            .expect("open context menu interaction plan")
            .hit_targets
            .iter()
            .copied()
            .find(|target| {
                matches!(
                    target.kind,
                    crate::ViewHitTargetKind::MenuFlyoutItem { path, .. }
                        if path == crate::ZsMenuFlyoutPath::root(0)
                )
            })
            .expect("context menu command target");
        let invoked = runtime.dispatch_pointer_click(Point {
            x: command.bounds.x + command.bounds.width / 2,
            y: command.bounds.y + command.bounds.height / 2,
        });
        assert!(invoked.handled);
        assert!(invoked.menu_flyout_invoked);
        assert!(invoked.menu_flyout_open_changed);
        assert_eq!(invoked.message_count, 1);
        assert!(runtime
            .widget_menu_flyout_state(presenter)
            .is_some_and(|(state, _)| !state.open));
    }

    #[cfg(feature = "toast")]
    #[test]
    fn native_view_runtime_routes_toast_action_and_timeout_as_typed_results() {
        #[derive(Clone)]
        enum Msg {
            Responded(crate::ZsToastResult),
        }
        struct State {
            toast: Option<crate::ZsToastSpec>,
            result: Option<crate::ZsToastResult>,
        }

        let widget = crate::WidgetId::new(197);
        let page = crate::WidgetId::new(198);
        let build = || {
            native_window("Platform Toast")
                .size(640, 400)
                .stateful_view(
                    State {
                        toast: Some(crate::ZsToastSpec::new(41, "File deleted").action("Undo")),
                        result: None,
                    },
                    move |state| {
                        crate::toast_presenter(
                            widget,
                            state.toast.clone(),
                            crate::spacer().id(page),
                        )
                        .on_toast_result(Msg::Responded)
                    },
                    |state, message, _cx| match message {
                        Msg::Responded(result) => {
                            state.toast = None;
                            state.result = Some(result);
                        }
                    },
                )
        };

        let builder = build();
        let action = builder
            .native_view_interaction_plan()
            .expect("toast interaction plan")
            .hit_targets
            .iter()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::ToastAction)
            .expect("toast action target");
        let mut runtime = builder.native_view_input_runtime();
        let action_report = runtime.dispatch_pointer_click(Point {
            x: action.bounds.x + action.bounds.width / 2,
            y: action.bounds.y + action.bounds.height / 2,
        });
        assert!(action_report.handled);
        assert!(action_report.toast_responded);
        assert_eq!(action_report.message_count, 1);
        assert!(runtime.widget_toast_state(widget).is_none());

        let mut timeout_runtime = build().native_view_input_runtime();
        let timeout = timeout_runtime.refresh_transient_view_at(
            std::time::Instant::now() + std::time::Duration::from_secs(6),
        );
        assert!(timeout.handled);
        assert!(timeout.toast_responded);
        assert_eq!(timeout.message_count, 1);
        assert!(timeout_runtime.widget_toast_state(widget).is_none());
    }

    #[cfg(feature = "toast")]
    #[test]
    fn native_view_runtime_does_not_restore_an_expired_controlled_toast() {
        #[derive(Clone)]
        enum Msg {
            Responded(crate::ZsToastResult),
        }
        struct State {
            toast: Option<crate::ZsToastSpec>,
            result: Option<crate::ZsToastResult>,
        }

        let widget = crate::WidgetId::new(8_197);
        let mut runtime = native_window("Retained Toast")
            .size(640, 400)
            .stateful_view(
                State {
                    toast: Some(crate::ZsToastSpec::new(41, "Saved")),
                    result: None,
                },
                move |state| {
                    crate::toast_presenter(widget, state.toast.clone(), crate::spacer())
                        .on_toast_result(Msg::Responded)
                },
                |state, message, _cx| match message {
                    // A result handler may record analytics without immediately
                    // clearing its controlled value. The expired toast must still
                    // remain dismissed until the declaration removes it.
                    Msg::Responded(result) => state.result = Some(result),
                },
            )
            .native_view_input_runtime();

        let timeout = runtime.refresh_transient_view_at(
            std::time::Instant::now() + std::time::Duration::from_secs(6),
        );
        assert!(timeout.handled);
        assert!(timeout.toast_responded);
        assert_eq!(timeout.message_count, 1);
        assert!(runtime.widget_toast_state(widget).is_none());
        assert!(runtime.transient_poll_interval_ms().is_none());

        let refresh = runtime.refresh_transient_view_at(
            std::time::Instant::now() + std::time::Duration::from_secs(12),
        );
        assert!(!refresh.toast_responded);
        assert!(runtime.widget_toast_state(widget).is_none());
    }

    #[cfg(feature = "info-bar")]
    #[test]
    fn native_view_runtime_routes_info_bar_pointer_and_keyboard_events() {
        #[derive(Clone)]
        enum Msg {
            Event(crate::ZsInfoBarEvent),
        }
        struct State {
            last: Option<crate::ZsInfoBarEvent>,
        }

        let widget = crate::WidgetId::new(199);
        let build = || {
            native_window("Platform InfoBar")
                .size(640, 240)
                .stateful_view(
                    State { last: None },
                    move |_state| {
                        crate::column([
                            crate::info_bar(
                                widget,
                                crate::ZsInfoBarSpec::new("Renew to keep all functionality.")
                                    .title("Subscription expires soon")
                                    .severity(crate::ZsInfoBarSeverity::Warning)
                                    .action("Renew"),
                            )
                            .on_info_bar_event(Msg::Event),
                            crate::spacer(),
                        ])
                    },
                    |state, message, _cx| match message {
                        Msg::Event(event) => state.last = Some(event),
                    },
                )
        };

        let builder = build();
        let action = builder
            .native_view_interaction_plan()
            .expect("info-bar interaction plan")
            .hit_targets
            .iter()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::InfoBarAction)
            .expect("info-bar action target");
        let mut pointer_runtime = builder.native_view_input_runtime();
        let action_report = pointer_runtime.dispatch_pointer_click(Point {
            x: action.bounds.x + action.bounds.width / 2,
            y: action.bounds.y + action.bounds.height / 2,
        });
        assert!(action_report.handled);
        assert_eq!(
            action_report.info_bar_event,
            Some(crate::ZsInfoBarEvent::Action)
        );
        assert_eq!(action_report.message_count, 1);

        let mut keyboard_runtime = build().native_view_input_runtime();
        let focus = keyboard_runtime.dispatch_key(NativeViewKey::Tab);
        assert!(focus.handled);
        assert_eq!(focus.focused_widget, Some(widget.0));
        let next = keyboard_runtime.dispatch_key(NativeViewKey::Right);
        assert!(next.handled);
        assert!(next.info_bar_focus_changed);
        let close = keyboard_runtime.dispatch_key(NativeViewKey::Enter);
        assert!(close.handled);
        assert_eq!(close.info_bar_event, Some(crate::ZsInfoBarEvent::Close));
        assert_eq!(close.message_count, 1);
    }

    #[cfg(feature = "teaching-tip")]
    #[test]
    fn native_view_runtime_routes_teaching_tip_pointer_and_keyboard_responses() {
        #[derive(Clone)]
        enum Msg {
            Result(crate::ZsTeachingTipResult),
        }
        struct State {
            open: bool,
            last: Option<crate::ZsTeachingTipResult>,
        }

        let tip = crate::WidgetId::new(201);
        let target = crate::WidgetId::new(202);
        let build = || {
            native_window("Platform TeachingTip")
                .size(640, 420)
                .stateful_view(
                    State {
                        open: true,
                        last: None,
                    },
                    move |state| {
                        crate::teaching_tip(
                            tip,
                            state.open,
                            target,
                            crate::ZsTeachingTipSpec::new(
                                "Save automatically",
                                "Your changes are saved as you work.",
                            )
                            .action("Review settings"),
                            crate::spacer().id(target),
                        )
                        .on_teaching_tip_result(Msg::Result)
                    },
                    |state, message, _cx| match message {
                        Msg::Result(result) => {
                            state.open = false;
                            state.last = Some(result);
                        }
                    },
                )
        };

        let builder = build();
        let action = builder
            .native_view_interaction_plan()
            .expect("teaching-tip interaction plan")
            .hit_targets
            .iter()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::TeachingTipAction)
            .expect("teaching-tip action target");
        let mut pointer_runtime = builder.native_view_input_runtime();
        let action_report = pointer_runtime.dispatch_pointer_click(Point {
            x: action.bounds.x + action.bounds.width / 2,
            y: action.bounds.y + action.bounds.height / 2,
        });
        assert!(action_report.handled);
        assert_eq!(
            action_report.teaching_tip_response,
            Some(crate::ZsTeachingTipResponse::Action)
        );
        assert_eq!(action_report.message_count, 1);

        let mut keyboard_runtime = build().native_view_input_runtime();
        let focus = keyboard_runtime.dispatch_key(NativeViewKey::Tab);
        assert!(focus.handled);
        assert_eq!(focus.focused_widget, Some(target.0));
        let focus = keyboard_runtime.dispatch_key(NativeViewKey::Tab);
        assert!(focus.handled);
        assert_eq!(focus.focused_widget, Some(tip.0));
        let next = keyboard_runtime.dispatch_key(NativeViewKey::Right);
        assert!(next.handled);
        assert!(next.teaching_tip_focus_changed);
        let close = keyboard_runtime.dispatch_key(NativeViewKey::Enter);
        assert!(close.handled);
        assert_eq!(
            close.teaching_tip_response,
            Some(crate::ZsTeachingTipResponse::Dismissed(
                crate::ZsTeachingTipDismissReason::CloseButton,
            ))
        );
        assert_eq!(close.message_count, 1);
    }

    #[cfg(feature = "breadcrumb")]
    #[test]
    fn native_view_runtime_routes_breadcrumb_overflow_focus_and_selection() {
        #[derive(Clone)]
        enum Msg {
            Expanded(bool),
            Selected(crate::ZsBreadcrumbId),
        }
        struct State {
            expanded: bool,
            selected: Option<crate::ZsBreadcrumbId>,
        }

        let widget = crate::WidgetId::new(203);
        let selected = crate::ZsBreadcrumbId::new(2);
        let build = || {
            native_window("Platform Breadcrumb")
                .size(320, 220)
                .stateful_view(
                    State {
                        expanded: false,
                        selected: None,
                    },
                    move |state| {
                        crate::breadcrumb_bar([
                            crate::ZsBreadcrumbItem::new(crate::ZsBreadcrumbId::new(1), "Home"),
                            crate::ZsBreadcrumbItem::new(selected, "Projects"),
                            crate::ZsBreadcrumbItem::new(
                                crate::ZsBreadcrumbId::new(3),
                                "ZSUI Framework",
                            ),
                            crate::ZsBreadcrumbItem::new(
                                crate::ZsBreadcrumbId::new(4),
                                "Documentation",
                            ),
                            crate::ZsBreadcrumbItem::new(
                                crate::ZsBreadcrumbId::new(5),
                                "BreadcrumbBar",
                            ),
                        ])
                        .id(widget)
                        .width(crate::Dp::new(240.0))
                        .expanded(state.expanded)
                        .on_expanded_change(Msg::Expanded)
                        .on_breadcrumb_select(Msg::Selected)
                    },
                    |state, message, _cx| match message {
                        Msg::Expanded(expanded) => state.expanded = expanded,
                        Msg::Selected(item) => state.selected = Some(item),
                    },
                )
        };

        let builder = build();
        let overflow = builder
            .native_view_interaction_plan()
            .expect("breadcrumb interaction plan")
            .hit_targets
            .iter()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::BreadcrumbOverflow)
            .expect("narrow breadcrumb should expose overflow");
        let mut pointer_runtime = builder.native_view_input_runtime();
        let opened = pointer_runtime.dispatch_pointer_click(Point {
            x: overflow.bounds.x + overflow.bounds.width / 2,
            y: overflow.bounds.y + overflow.bounds.height / 2,
        });
        assert!(opened.handled);
        assert!(opened.breadcrumb_expanded_changed);
        let row = pointer_runtime
            .current_interaction_plan()
            .expect("open breadcrumb interaction plan")
            .hit_targets
            .iter()
            .copied()
            .find(|target| {
                matches!(
                    target.kind,
                    crate::ViewHitTargetKind::BreadcrumbOverflowItem { .. }
                )
            })
            .expect("open overflow should expose hidden rows");
        let selected_report = pointer_runtime.dispatch_pointer_click(Point {
            x: row.bounds.x + row.bounds.width / 2,
            y: row.bounds.y + row.bounds.height / 2,
        });
        assert!(selected_report.handled);
        assert!(selected_report.breadcrumb_selection.is_some());
        assert!(selected_report.breadcrumb_expanded_changed);

        let mut keyboard_runtime = build().native_view_input_runtime();
        assert!(keyboard_runtime.dispatch_key(NativeViewKey::Tab).handled);
        let home = keyboard_runtime.dispatch_key(NativeViewKey::Home);
        assert!(home.handled);
        assert!(home.breadcrumb_focus_changed);
        for _ in 0..5 {
            if keyboard_runtime
                .widget_breadcrumb_state(widget)
                .is_some_and(|state| {
                    state.focused == Some(crate::ZsBreadcrumbFocusTarget::Overflow)
                })
            {
                break;
            }
            assert!(keyboard_runtime.dispatch_key(NativeViewKey::Right).handled);
        }
        assert!(keyboard_runtime
            .widget_breadcrumb_state(widget)
            .is_some_and(|state| {
                state.focused == Some(crate::ZsBreadcrumbFocusTarget::Overflow)
            }));
        let open = keyboard_runtime.dispatch_key(NativeViewKey::Enter);
        assert!(open.handled);
        assert!(open.breadcrumb_expanded_changed);
        let down = keyboard_runtime.dispatch_key(NativeViewKey::Down);
        assert!(down.handled);
        assert!(down.breadcrumb_focus_changed);
        let select = keyboard_runtime.dispatch_key(NativeViewKey::Enter);
        assert!(select.handled);
        assert!(select.breadcrumb_selection.is_some());
        assert!(select.breadcrumb_expanded_changed);
        assert!(keyboard_runtime
            .widget_breadcrumb_state(widget)
            .is_some_and(|state| !state.overflow_open));
    }

    #[cfg(feature = "combo")]
    #[test]
    fn native_view_runtime_selects_combo_overlay_and_routes_keyboard_state() {
        #[derive(Clone)]
        enum Msg {
            Selected(usize),
            Expanded(bool),
        }
        struct State {
            selected: Option<usize>,
            expanded: bool,
        }

        let combo_id = crate::WidgetId::new(84);
        let builder = native_window("Platform Combo")
            .size(360, 240)
            .stateful_view(
                State {
                    selected: Some(0),
                    expanded: true,
                },
                move |state| {
                    crate::column([
                        crate::combo_box(["Balanced", "Fast", "Quiet"], state.selected)
                            .id(combo_id)
                            .height(Dp::new(36.0))
                            .expanded(state.expanded)
                            .on_select(Msg::Selected)
                            .on_expanded_change(Msg::Expanded),
                        crate::spacer(),
                    ])
                },
                |state, message, _cx| match message {
                    Msg::Selected(index) => state.selected = Some(index),
                    Msg::Expanded(expanded) => state.expanded = expanded,
                },
            );
        let option = builder
            .native_view_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets.iter().copied().find(|target| {
                    target.kind == crate::ViewHitTargetKind::ComboBoxOption { index: 1 }
                })
            })
            .expect("expanded combo should expose option hit geometry");
        let header = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(combo_id))
            .expect("combo should expose header hit geometry");
        let mut runtime = builder.native_view_input_runtime();

        let dismissed = runtime.dispatch_pointer_down(Point { x: 340, y: 220 }, false);
        assert!(dismissed.handled);
        assert!(dismissed.combo_expanded_changed);
        assert_eq!(
            runtime.widget_combo_state(combo_id),
            Some((Some(0), 3, false))
        );
        runtime.dispatch_pointer_click(Point {
            x: header.bounds.x + 8,
            y: header.bounds.y + header.bounds.height / 2,
        });

        let pointer = runtime.dispatch_pointer_click(Point {
            x: option.bounds.x + 8,
            y: option.bounds.y + option.bounds.height / 2,
        });
        assert!(pointer.handled);
        assert!(pointer.combo_selection_changed);
        assert!(pointer.combo_expanded_changed);
        assert_eq!(
            runtime.widget_combo_state(combo_id),
            Some((Some(1), 3, false))
        );

        let opened = runtime.dispatch_key(NativeViewKey::Space);
        assert!(opened.handled);
        assert!(opened.combo_expanded_changed);
        assert_eq!(
            runtime.widget_combo_state(combo_id),
            Some((Some(1), 3, true))
        );

        let selected = runtime.dispatch_key(NativeViewKey::Down);
        assert!(selected.handled);
        assert!(selected.combo_selection_changed);
        assert!(selected.combo_keyboard_selection_changed);
        assert_eq!(
            runtime.widget_combo_state(combo_id),
            Some((Some(2), 3, false))
        );

        let typed = runtime.dispatch_text_input("B");
        assert!(typed.handled);
        assert!(typed.combo_type_ahead_matched);
        assert!(typed.combo_selection_changed);
        assert!(typed.combo_keyboard_selection_changed);
        assert_eq!(
            runtime.widget_combo_state(combo_id),
            Some((Some(0), 3, false))
        );

        runtime.dispatch_key(NativeViewKey::Space);
        let blurred = runtime.blur_focus();
        assert!(blurred.handled);
        assert_eq!(
            runtime.widget_combo_state(combo_id),
            Some((Some(0), 3, false))
        );
        runtime.dispatch_pointer_click(Point {
            x: header.bounds.x + 12,
            y: header.bounds.y + header.bounds.height / 2,
        });
        let closed = runtime.dispatch_key(NativeViewKey::Escape);
        assert!(closed.handled);
        assert!(closed.combo_expanded_changed);
        assert_eq!(
            runtime.widget_combo_state(combo_id),
            Some((Some(0), 3, false))
        );
    }

    #[cfg(feature = "combo")]
    #[test]
    fn native_view_runtime_routes_wheel_input_to_long_combo_popup() {
        let combo_id = crate::WidgetId::new(92);
        let options = (0..30)
            .map(|index| format!("Option {index}"))
            .collect::<Vec<_>>();
        let builder = native_window("Scrollable Combo")
            .size(320, 220)
            .ui_command_view(crate::column([
                crate::combo_box::<_, crate::UiCommand>(options, Some(0))
                    .id(combo_id)
                    .height(Dp::new(36.0))
                    .expanded(true),
                crate::spacer(),
            ]));
        let option = builder
            .native_view_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets.iter().copied().find(|target| {
                    target.kind == crate::ViewHitTargetKind::ComboBoxOption { index: 0 }
                })
            })
            .expect("long combo should expose its first visible option");
        let mut runtime = builder.native_view_input_runtime();

        let report = runtime.dispatch_pointer_scroll(
            Point {
                x: option.bounds.x + 8,
                y: option.bounds.y + option.bounds.height / 2,
            },
            Dp::new(48.0),
        );

        assert!(report.handled);
        assert!(report.combo_scrolled);
        assert!(report.redraw_plan.is_some());
        assert_eq!(
            runtime
                .current_interaction_plan()
                .and_then(|plan| plan.combo_visible_option_range(combo_id))
                .map(|range| range.start),
            Some(1)
        );

        let first_scrolled_row = runtime
            .current_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets.iter().copied().find(|target| {
                    target.kind == crate::ViewHitTargetKind::ComboBoxOption { index: 1 }
                })
            })
            .expect("scrolled combo should expose the next global option");
        let upward = runtime.dispatch_pointer_scroll(
            Point {
                x: first_scrolled_row.bounds.x + 8,
                y: first_scrolled_row.bounds.y + first_scrolled_row.bounds.height / 2,
            },
            Dp::new(-48.0),
        );
        assert!(upward.combo_scrolled);
        assert_eq!(
            runtime
                .current_interaction_plan()
                .and_then(|plan| plan.combo_visible_option_range(combo_id))
                .map(|range| range.start),
            Some(0)
        );
    }

    #[cfg(feature = "combo")]
    #[test]
    fn native_combo_type_ahead_accumulates_resets_and_cycles() {
        let widget = crate::WidgetId::new(90);
        let started = Instant::now();
        let mut state = NativeComboTypeAheadState::default();

        let first = state
            .push_text(widget, "Q", started)
            .expect("first printable character should start a query");
        assert_eq!(first.text, "q");
        assert_eq!(first.match_start_after(Some(2), 3), Some(2));

        let continued = state
            .push_text(widget, "u", started + Duration::from_millis(200))
            .expect("nearby characters should continue the query");
        assert_eq!(continued.text, "qu");
        assert_eq!(continued.match_start_after(Some(0), 3), Some(2));

        let longer = state
            .push_text(widget, "q", started + Duration::from_millis(400))
            .expect("different nearby characters should remain in the query");
        assert_eq!(longer.text, "quq");

        state.reset();
        state.push_text(widget, "q", started);
        let repeated = state
            .push_text(widget, "Q", started + Duration::from_millis(200))
            .expect("repeated characters should keep a cycling query");
        assert_eq!(repeated.text, "q");
        assert_eq!(repeated.match_start_after(Some(0), 3), Some(0));

        let restarted = state
            .push_text(widget, "B", started + Duration::from_millis(1_500))
            .expect("expired queries should restart");
        assert_eq!(restarted.text, "b");
        assert_eq!(restarted.match_start_after(Some(1), 3), Some(1));
        assert_eq!(
            state.push_text(widget, " \r\n", started + Duration::from_millis(1_600)),
            None
        );
    }

    #[cfg(feature = "date-picker")]
    #[test]
    fn native_view_runtime_opens_selects_and_navigates_date_picker() {
        #[derive(Clone)]
        enum Msg {
            Changed(crate::ZsDate),
        }

        let widget = crate::WidgetId::new(85);
        let initial = crate::ZsDate::new(2026, 7, 13).unwrap();
        let builder = native_window("Platform DatePicker")
            .size(520, 480)
            .stateful_view(
                initial,
                move |value| {
                    crate::date_picker(*value)
                        .id(widget)
                        .height(Dp::new(32.0))
                        .today(initial)
                        .on_date_change(Msg::Changed)
                },
                |value, message, _cx| match message {
                    Msg::Changed(next) => *value = next,
                },
            );
        let header = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(widget))
            .expect("date picker header should have hit geometry");
        let mut runtime = builder.native_view_input_runtime();

        let opened = runtime.dispatch_pointer_click(Point {
            x: header.bounds.x + 12,
            y: header.bounds.y + header.bounds.height / 2,
        });
        assert!(opened.handled);
        assert!(opened.redraw_plan.is_some());
        assert!(
            runtime
                .widget_date_picker_state(widget)
                .expect("date picker state")
                .expanded
        );

        let next = crate::ZsDate::new(2026, 7, 14).unwrap();
        let day = runtime
            .current_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets.into_iter().find(|target| {
                    target.kind == crate::ViewHitTargetKind::DatePickerDay { date: next }
                })
            })
            .expect("expanded date picker should expose day hit geometry");
        let day_point = Point {
            x: day.bounds.x + day.bounds.width / 2,
            y: day.bounds.y + day.bounds.height / 2,
        };
        let hovered = runtime.dispatch_pointer_move(day_point);
        assert!(hovered.handled);
        assert!(hovered.pointer_visual_changed);
        assert!(hovered
            .redraw_plan
            .is_some_and(|plan| plan.commands.iter().any(|command| matches!(
                command,
                NativeDrawCommand::RoundFill {
                    fill: NativeDrawFill::RoleWithAlpha {
                        role: crate::ColorRole::PrimaryText,
                        alpha: 14,
                    },
                    ..
                }
            ))));
        let pressed = runtime.dispatch_pointer_down(day_point, false);
        assert!(pressed.pointer_visual_changed);
        assert!(pressed
            .redraw_plan
            .is_some_and(|plan| plan.commands.iter().any(|command| matches!(
                command,
                NativeDrawCommand::RoundFill {
                    fill: NativeDrawFill::RoleWithAlpha {
                        role: crate::ColorRole::PrimaryText,
                        alpha: 28,
                    },
                    ..
                }
            ))));
        let left = runtime.dispatch_pointer_leave();
        assert!(left.pointer_visual_changed);
        assert!(left.redraw_plan.is_some());

        let selected = runtime.dispatch_pointer_click(day_point);
        assert!(selected.handled);
        assert_eq!(selected.message_count, 1);
        assert_eq!(
            runtime
                .widget_date_picker_state(widget)
                .map(|state| state.value),
            Some(next)
        );

        runtime.dispatch_key(NativeViewKey::Space);
        let blurred = runtime.blur_focus();
        assert!(blurred.handled);
        assert!(
            !runtime
                .widget_date_picker_state(widget)
                .expect("date picker state")
                .expanded
        );
        runtime.dispatch_pointer_click(Point {
            x: header.bounds.x + 12,
            y: header.bounds.y + header.bounds.height / 2,
        });
        let closed = runtime.dispatch_key(NativeViewKey::Escape);
        assert!(closed.handled);
        assert!(
            !runtime
                .widget_date_picker_state(widget)
                .expect("date picker state")
                .expanded
        );
        let moved = runtime.dispatch_key(NativeViewKey::Right);
        assert!(moved.handled);
        assert_eq!(
            runtime
                .widget_date_picker_state(widget)
                .map(|state| state.value),
            Some(crate::ZsDate::new(2026, 7, 15).unwrap())
        );
    }

    #[cfg(feature = "time-picker")]
    #[test]
    fn native_view_runtime_opens_selects_and_navigates_time_picker() {
        #[derive(Clone)]
        enum Msg {
            Changed(crate::ZsTime),
            Expanded(bool),
        }
        struct State {
            value: crate::ZsTime,
            expanded: bool,
        }

        let widget = crate::WidgetId::new(86);
        let initial = crate::ZsTime::new(9, 30).unwrap();
        let builder = native_window("Platform TimePicker")
            .size(420, 320)
            .stateful_view(
                State {
                    value: initial,
                    expanded: false,
                },
                move |state| {
                    crate::time_picker(state.value)
                        .id(widget)
                        .height(Dp::new(32.0))
                        .minute_increment(crate::ZsMinuteIncrement::FIFTEEN)
                        .clock_format(crate::ZsClockFormat::TwentyFourHour)
                        .expanded(state.expanded)
                        .on_time_change(Msg::Changed)
                        .on_expanded_change(Msg::Expanded)
                },
                |state, message, _cx| match message {
                    Msg::Changed(next) => state.value = next,
                    Msg::Expanded(expanded) => state.expanded = expanded,
                },
            );
        let header = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(widget))
            .expect("time picker header should have hit geometry");
        let mut runtime = builder.native_view_input_runtime();

        let opened = runtime.dispatch_pointer_click(Point {
            x: header.bounds.x + 12,
            y: header.bounds.y + header.bounds.height / 2,
        });
        assert!(opened.handled);
        assert!(
            runtime
                .widget_time_picker_state(widget)
                .expect("time picker state")
                .expanded
        );

        let selected = crate::ZsTime::new(9, 45).unwrap();
        let choice = runtime
            .current_interaction_plan()
            .and_then(|plan| {
                plan.hit_targets.into_iter().find(|target| {
                    target.kind == crate::ViewHitTargetKind::TimePickerChoice { value: selected }
                })
            })
            .expect("expanded time picker should expose minute choice geometry");
        let changed = runtime.dispatch_pointer_click(Point {
            x: choice.bounds.x + choice.bounds.width / 2,
            y: choice.bounds.y + choice.bounds.height / 2,
        });
        assert!(changed.handled);
        assert_eq!(changed.message_count, 1);
        assert_eq!(
            runtime
                .widget_time_picker_state(widget)
                .map(|state| (state.value, state.expanded)),
            Some((selected, true))
        );

        let closed = runtime.dispatch_key(NativeViewKey::Escape);
        assert!(closed.handled);
        assert_eq!(
            runtime
                .widget_time_picker_state(widget)
                .map(|state| state.expanded),
            Some(false)
        );
        let minute = runtime.dispatch_key(NativeViewKey::Down);
        assert!(minute.handled);
        assert_eq!(
            runtime
                .widget_time_picker_state(widget)
                .map(|state| state.value),
            Some(crate::ZsTime::new(10, 0).unwrap())
        );
        let hour = runtime.dispatch_key(NativeViewKey::Right);
        assert!(hour.handled);
        assert_eq!(
            runtime
                .widget_time_picker_state(widget)
                .map(|state| state.value),
            Some(crate::ZsTime::new(11, 0).unwrap())
        );
    }

    #[cfg(all(feature = "label", feature = "textbox"))]
    #[test]
    fn native_view_runtime_keeps_ime_preedit_provisional_until_commit() {
        #[derive(Clone)]
        enum Msg {
            Changed(String),
        }
        struct State {
            value: String,
        }

        let textbox_id = crate::WidgetId::new(77);
        let builder = native_window("Platform IME").size(360, 220).stateful_view(
            State {
                value: "A".to_string(),
            },
            move |state| {
                crate::textbox(&state.value)
                    .id(textbox_id)
                    .on_change(Msg::Changed)
            },
            |state, message, _cx| match message {
                Msg::Changed(value) => state.value = value,
            },
        );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(textbox_id))
            .expect("textbox should have an IME target");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + target.bounds.width / 2,
            y: target.bounds.y + target.bounds.height / 2,
        });

        let preedit = runtime.dispatch_ime_preedit("中文", Some((1, 1)));

        assert!(preedit.handled);
        assert_eq!(preedit.message_count, 0);
        assert_eq!(preedit.ime_preedit_text.as_deref(), Some("中文"));
        assert_eq!(preedit.ime_selection, Some((1, 1)));
        assert!(preedit.ime_caret_rect.is_some());
        assert_eq!(runtime.focused_text_input_value().as_deref(), Some("A"));
        assert!(preedit.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(command, NativeDrawCommand::Text(text) if text.text == "A中文")
            }) && plan.commands.iter().any(|command| {
                matches!(command, NativeDrawCommand::StrokeRect { rect, width: 2, .. } if *rect == target.bounds)
            })
        }));

        let committed = runtime.dispatch_ime_commit("中文");

        assert!(committed.handled);
        assert_eq!(committed.message_count, 1);
        assert_eq!(committed.ime_preedit_text, None);
        assert_eq!(runtime.focused_text_input_value().as_deref(), Some("A中文"));
        assert!(committed.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(command, NativeDrawCommand::Text(text) if text.text == "A中文")
            }) && !plan.commands.iter().any(|command| {
                matches!(command, NativeDrawCommand::StrokeRect { rect, width: 2, .. } if *rect == target.bounds)
            })
        }));
    }

    #[cfg(feature = "textbox")]
    #[test]
    fn native_view_runtime_replaces_placeholder_during_ime_preedit_and_commit() {
        let widget = crate::WidgetId::new(778);
        let builder = native_window("Placeholder IME")
            .size(360, 120)
            .ui_command_view(
                crate::textbox::<UiCommand>("")
                    .id(widget)
                    .placeholder("Name"),
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(widget))
            .expect("textbox should expose an input target");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + 12,
            y: target.bounds.y + target.bounds.height / 2,
        });

        let preedit = runtime.dispatch_ime_preedit("中文", Some((2, 2)));
        assert!(preedit.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(
                    command,
                    NativeDrawCommand::Text(text)
                        if text.text == "中文" && text.style.color == crate::ColorRole::PrimaryText
                )
            }) && !plan.commands.iter().any(|command| {
                matches!(
                    command,
                    NativeDrawCommand::Text(text) if text.text == "Name"
                )
            })
        }));

        let committed = runtime.dispatch_ime_commit("中文");
        assert!(committed.handled);
        assert_eq!(runtime.focused_text_input_value().as_deref(), Some("中文"));
        assert!(committed.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(|command| {
                matches!(
                    command,
                    NativeDrawCommand::Text(text)
                        if text.text == "中文" && text.style.color == crate::ColorRole::PrimaryText
                )
            })
        }));
    }

    #[cfg(all(feature = "textbox", feature = "text-input-core"))]
    #[test]
    fn native_view_runtime_keeps_committed_and_preedit_selection_on_grapheme_boundaries() {
        let widget = crate::WidgetId::new(769);
        let builder = native_window("Platform grapheme input")
            .size(360, 220)
            .ui_command_view(crate::textbox::<UiCommand>("").id(widget));
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(widget))
            .expect("textbox should expose grapheme input geometry");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(Point {
            x: target.bounds.x + 12,
            y: target.bounds.y + 12,
        });

        let typed = runtime.dispatch_text_input("A\u{65}\u{301}👩🏽‍💻Z");
        assert!(typed.handled);
        assert_eq!(typed.text_selection, Some((8, 8)));
        let left = runtime.dispatch_key(NativeViewKey::Left);
        assert_eq!(left.text_selection, Some((7, 7)));
        let left = runtime.dispatch_key(NativeViewKey::Left);
        assert_eq!(left.text_selection, Some((3, 3)));
        let deleted = runtime.dispatch_text_input("\u{8}");
        assert_eq!(deleted.text_selection, Some((1, 1)));
        assert_eq!(runtime.focused_text_input_value().as_deref(), Some("A👩🏽‍💻Z"));

        let preedit = runtime.dispatch_ime_preedit("\u{65}\u{301}", Some((1, 1)));
        assert_eq!(preedit.ime_selection, Some((0, 0)));
        let committed = runtime.dispatch_ime_commit("\u{65}\u{301}");
        assert_eq!(committed.text_selection, Some((3, 3)));
        assert_eq!(
            runtime.focused_text_input_value().as_deref(),
            Some("Ae\u{301}👩🏽‍💻Z")
        );
    }

    #[cfg(feature = "password-box")]
    #[test]
    fn native_view_runtime_keeps_password_input_ime_and_peek_redacted() {
        #[derive(Clone)]
        enum Msg {
            Changed(crate::ZsPassword),
        }

        let widget = crate::WidgetId::new(780);
        let initial_secret = "vault🙂";
        let builder = native_window("Secure input").size(360, 120).stateful_view(
            crate::ZsPassword::from(initial_secret),
            move |value| {
                crate::password_box(value)
                    .id(widget)
                    .height(crate::Dp::new(36.0))
                    .reveal_mode(crate::ZsPasswordRevealMode::Peek)
                    .on_password_change(Msg::Changed)
            },
            |value, message, _cx| match message {
                Msg::Changed(next) => *value = next,
            },
        );
        let interaction = builder
            .native_view_interaction_plan()
            .expect("password box should expose interaction geometry");
        let input = interaction
            .hit_targets
            .iter()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::PasswordBox)
            .expect("password box should expose an input target");
        let reveal = interaction
            .hit_targets
            .iter()
            .copied()
            .find(|target| target.kind == crate::ViewHitTargetKind::PasswordBoxReveal)
            .expect("peek mode should expose a reveal target");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(Point {
            x: reveal.bounds.x - 4,
            y: input.bounds.y + input.bounds.height / 2,
        });

        let typed = runtime.dispatch_text_input("中");
        let typed_secret = "vault🙂中";
        assert!(typed.handled);
        assert_eq!(typed.message_count, 1);
        assert_eq!(
            runtime
                .widget_password_value(widget)
                .map(|value| value.as_str().to_owned())
                .as_deref(),
            Some(typed_secret)
        );
        assert_eq!(
            runtime.focused_text_input_value().as_deref(),
            Some("•••••••")
        );
        assert!(!format!("{typed:?}").contains(typed_secret));
        assert!(!serde_json::to_string(
            typed
                .redraw_plan
                .as_ref()
                .expect("typing should redraw the password box")
        )
        .expect("password redraw should serialize redacted")
        .contains(typed_secret));

        let preedit = runtime.dispatch_ime_preedit("文", Some((1, 1)));
        assert_eq!(preedit.ime_preedit_text.as_deref(), Some("•"));
        assert!(!format!("{preedit:?}").contains('文'));
        assert!(preedit.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(
                |command| matches!(command, NativeDrawCommand::Text(text) if text.text == "••••••••"),
            )
        }));
        let committed = runtime.dispatch_ime_commit("文");
        let committed_secret = "vault🙂中文";
        assert!(committed.handled);
        assert_eq!(committed.message_count, 1);
        assert_eq!(
            runtime.focused_text_input_value().as_deref(),
            Some("••••••••")
        );

        let reveal_point = Point {
            x: reveal.bounds.x + reveal.bounds.width / 2,
            y: reveal.bounds.y + reveal.bounds.height / 2,
        };
        let pressed = runtime.dispatch_pointer_down(reveal_point, false);
        let pressed_plan = pressed
            .redraw_plan
            .as_ref()
            .expect("pressing reveal should redraw clear text at the renderer boundary");
        assert!(pressed_plan.commands.iter().any(|command| matches!(
            command,
            NativeDrawCommand::SecureText(command) if command.character_count() == 8
        )));
        assert!(!format!("{pressed_plan:?}").contains(committed_secret));
        assert!(!serde_json::to_string(pressed_plan)
            .expect("peek draw plan should serialize redacted")
            .contains(committed_secret));

        let released = runtime.dispatch_pointer_up(reveal_point);
        let released_plan = released
            .redraw_plan
            .as_ref()
            .expect("releasing reveal should restore the mask");
        assert!(released_plan.commands.iter().any(|command| matches!(
            command,
            NativeDrawCommand::Text(text) if text.text == "••••••••"
        )));
        assert!(!released_plan
            .commands
            .iter()
            .any(|command| matches!(command, NativeDrawCommand::SecureText(_))));
    }

    #[cfg(all(feature = "label", feature = "textbox"))]
    #[test]
    fn native_view_runtime_ime_commit_replaces_preserved_selection() {
        #[derive(Clone)]
        enum Msg {
            Changed(String),
        }

        let textbox_id = crate::WidgetId::new(79);
        let builder = native_window("Platform IME Selection")
            .size(360, 220)
            .stateful_view(
                "A中文Z".to_string(),
                move |value| crate::textbox(value).id(textbox_id).on_change(Msg::Changed),
                |value, message, _cx| match message {
                    Msg::Changed(next) => *value = next,
                },
            );
        let target = builder
            .native_view_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(textbox_id))
            .expect("textbox should have an IME selection target");
        let mut runtime = builder.native_view_input_runtime();
        runtime.dispatch_pointer_click(crate::Point {
            x: target.bounds.x + 1,
            y: target.bounds.y + 1,
        });
        runtime.dispatch_key(NativeViewKey::Home);
        runtime.dispatch_key(NativeViewKey::Right);
        runtime.dispatch_key_with_shift(NativeViewKey::Right, true);
        runtime.dispatch_key_with_shift(NativeViewKey::Right, true);

        let preedit = runtime.dispatch_ime_preedit("🙂", Some((1, 1)));

        assert_eq!(
            runtime.focused_text_input_value().as_deref(),
            Some("A中文Z")
        );
        assert!(preedit.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(
                |command| matches!(command, NativeDrawCommand::Text(text) if text.text == "A🙂Z"),
            )
        }));

        let committed = runtime.dispatch_ime_commit("🙂");

        assert_eq!(committed.text_selection, Some((2, 2)));
        assert_eq!(runtime.focused_text_input_value().as_deref(), Some("A🙂Z"));
    }

    #[cfg(all(feature = "label", feature = "textbox"))]
    #[test]
    fn native_view_runtime_relayouts_live_view_and_input_geometry_on_resize() {
        #[derive(Clone)]
        enum Msg {
            Changed(String),
        }

        let textbox_id = crate::WidgetId::new(78);
        let builder = native_window("Platform Resize")
            .size(240, 120)
            .stateful_view(
                String::new(),
                move |value| crate::textbox(value).id(textbox_id).on_change(Msg::Changed),
                |value, message, _cx| match message {
                    Msg::Changed(next) => *value = next,
                },
            );
        let mut runtime = builder.native_view_input_runtime();
        let initial = runtime
            .current_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(textbox_id))
            .expect("textbox should have initial resize geometry");
        runtime.dispatch_pointer_click(Point {
            x: initial.bounds.x + 1,
            y: initial.bounds.y + 1,
        });
        runtime.dispatch_ime_preedit("中", Some((1, 1)));

        let resized = runtime.set_surface(
            Rect {
                x: 0,
                y: 0,
                width: 640,
                height: 360,
            },
            Dpi::standard(),
        );
        let resized_target = runtime
            .current_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(textbox_id))
            .expect("textbox should have resized geometry");

        assert!(resized.handled);
        assert!(resized.surface_changed);
        assert_ne!(initial.bounds, resized_target.bounds);
        assert_eq!(resized.ime_preedit_text.as_deref(), Some("中"));
        assert_eq!(resized.focused_widget, Some(textbox_id.0));
        assert!(resized.redraw_plan.as_ref().is_some_and(|plan| {
            plan.commands.iter().any(
                |command| matches!(command, NativeDrawCommand::Text(text) if text.text == "中"),
            )
        }));

        let unchanged = runtime.set_surface(
            Rect {
                x: 0,
                y: 0,
                width: 640,
                height: 360,
            },
            Dpi::standard(),
        );
        assert!(!unchanged.surface_changed);
        assert!(unchanged.redraw_plan.is_none());
    }

    #[cfg(all(feature = "button", feature = "label"))]
    #[test]
    fn native_view_runtime_relayouts_static_command_view_on_resize() {
        let button_id = crate::WidgetId::new(79);
        let builder = native_window("Static Resize")
            .size(200, 100)
            .ui_command_view(
                crate::button("Resize")
                    .id(button_id)
                    .on_click(UiCommand::app(crate::CommandId("zsui.resize.static"))),
            );
        let mut runtime = builder.native_view_input_runtime();
        let initial = runtime
            .current_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(button_id))
            .expect("button should have initial static geometry");

        let report = runtime.set_surface(
            Rect {
                x: 0,
                y: 0,
                width: 520,
                height: 240,
            },
            Dpi::standard(),
        );
        let resized = runtime
            .current_interaction_plan()
            .and_then(|plan| plan.hit_target_for_widget(button_id))
            .expect("button should have resized static geometry");

        assert!(report.surface_changed);
        assert!(report.redraw_plan.is_some());
        assert_ne!(initial.bounds, resized.bounds);
    }

    #[cfg(all(
        windows,
        feature = "label",
        feature = "text-input-core",
        feature = "windows-host"
    ))]
    #[test]
    fn native_runtime_installs_windows_system_text_measurements_before_paint() {
        let value = "中文 proportional text / 平台真实测量";
        let style = crate::SemanticTextStyle::body();
        let builder = native_window("Native Text Measurement")
            .size(320, 120)
            .stateful_view(
                (),
                move |_| crate::styled_text(value, style),
                |_state, _message: (), _cx| {},
            );
        let mut runtime = builder.native_view_input_runtime();

        runtime.set_text_shaping_backend(
            crate::windows_gdi_renderer::windows_gdi_text_shaping_backend(),
        );

        let measured = runtime
            .text_measurements
            .measure(value, style, 0)
            .expect("Windows system text measurement should be retained for View layout");
        assert!(measured.width > 0);
        assert!(measured.height > 0);
    }

    #[test]
    fn native_window_smoke_options_have_short_default_runtime() {
        let options = NativeWindowSmokeRunOptions::quick();
        let report = NativeWindowSmokeRunReport::empty(options.clone());

        assert_eq!(options.auto_close_after_ms, 750);
        assert!(options.require_visible_window);
        assert_eq!(options.screenshot_file, None);
        assert!(!options.require_screenshot);
        assert_eq!(options.status_item, None);
        assert!(!options.require_status_item);
        assert_eq!(options.native_window_resize, None);
        assert!(!options.require_native_window_resize);
        assert_eq!(report.created_window_count, 0);
        assert_eq!(report.native_view_window_close_request_count, 0);
        assert_eq!(report.native_view_window_close_veto_count, 0);
        assert!(!report.status_item_requested);
        assert_eq!(report.status_menu_native_command_count, 0);
        assert!(!report.status_menu_command_routed);
        assert!(!report.status_menu_popup_created);
        assert!(!report.status_menu_popup_destroyed);
        assert!(!report.draw_plan_requested);
        assert_eq!(report.draw_plan_window_count, 0);
        assert_eq!(report.draw_command_count, 0);
        assert_eq!(report.text_command_count, 0);
        assert!(options.native_view_click_points.is_empty());
        assert_eq!(report.native_view_hit_target_count, 0);
        assert_eq!(report.native_view_click_count, 0);
        assert_eq!(report.native_view_event_count, 0);
        assert_eq!(report.native_view_message_count, 0);
        assert_eq!(report.native_view_ui_command_count, 0);
        assert!(report.native_view_ui_command_ids.is_empty());
        assert_eq!(report.native_view_unhandled_click_count, 0);
        assert!(options.native_view_text_inputs.is_empty());
        assert!(options.native_view_key_downs.is_empty());
        assert!(options.native_view_scroll_inputs.is_empty());
        assert!(options.native_view_inputs.is_empty());
        assert_eq!(report.native_view_focus_count, 0);
        assert_eq!(report.native_view_focus_visual_count, 0);
        assert_eq!(report.native_view_focus_traversal_count, 0);
        assert_eq!(report.native_view_focused_widget, None);
        assert_eq!(report.native_view_capture, None);
        assert!(!report.native_window_resize_required);
        assert_eq!(report.native_window_resize, None);
        assert_eq!(report.native_window_resize_error, None);
        assert_eq!(report.native_view_text_input_count, 0);
        assert!(report.native_view_text_input_script_evidence.is_empty());
        assert_eq!(report.native_view_text_navigation_count, 0);
        assert!(report.native_view_text_navigation_evidence.is_empty());
        assert_eq!(report.native_view_text_selection_change_count, 0);
        assert_eq!(report.native_view_text_selection, None);
        assert_eq!(report.native_view_text_caret, None);
        assert_eq!(report.native_view_pointer_down_count, 0);
        assert_eq!(report.native_view_pointer_move_count, 0);
        assert_eq!(report.native_view_pointer_up_count, 0);
        assert_eq!(report.native_view_text_drag_count, 0);
        assert_eq!(report.native_view_slider_value_change_count, 0);
        assert_eq!(report.native_view_slider_keyboard_change_count, 0);
        assert_eq!(report.native_view_slider_drag_count, 0);
        assert_eq!(report.native_view_radio_selection_count, 0);
        assert_eq!(report.native_view_radio_keyboard_selection_count, 0);
        assert_eq!(report.native_view_radio_keyboard_focus_only_count, 0);
        assert_eq!(report.native_view_combo_scroll_count, 0);
        assert_eq!(report.native_view_toggle_count, 0);
        assert_eq!(report.native_view_selection_count, 0);
        assert_eq!(report.native_view_keyboard_selection_count, 0);
        assert_eq!(report.native_view_key_down_count, 0);
        assert_eq!(report.native_view_keyboard_activation_count, 0);
        assert_eq!(report.native_view_unhandled_key_count, 0);
        assert_eq!(report.native_view_scroll_count, 0);
        assert_eq!(report.native_view_unhandled_scroll_count, 0);
        assert!(!report.visible_window_was_created());
    }

    #[test]
    fn native_window_smoke_resize_is_typed_clamped_and_explicitly_required() {
        let options = NativeWindowSmokeRunOptions::quick()
            .native_window_resize(Size {
                width: 0,
                height: -20,
            })
            .require_native_window_resize(true);
        let report = NativeWindowSmokeRunReport::empty(options.clone());

        assert_eq!(
            options.native_window_resize,
            Some(Size {
                width: 1,
                height: 1,
            })
        );
        assert!(options.require_native_window_resize);
        assert!(report.native_window_resize_required);
    }

    #[test]
    fn native_view_capture_evidence_serializes_native_geometry_and_scale() {
        let evidence = NativeViewCaptureEvidence {
            platform: "macos",
            backend: "appkit_nsview_bitmap_cache",
            display_server: None,
            logical_width: 960,
            logical_height: 640,
            pixel_width: 1920,
            pixel_height: 1280,
            scale_factor: 2.0,
            typography_scale: 1.0,
            typography: crate::NativeTypographyProfile::fallback(
                crate::ZsTypographyPlatformStyle::Macos,
                1.0,
            ),
        };

        let json = serde_json::to_value(&evidence).expect("capture evidence should serialize");
        assert_eq!(json["platform"], "macos");
        assert_eq!(json["backend"], "appkit_nsview_bitmap_cache");
        assert_eq!(json["logical_width"], 960);
        assert_eq!(json["pixel_width"], 1920);
        assert_eq!(json["scale_factor"], 2.0);
        assert_eq!(json["typography_scale"], 1.0);
        assert_eq!(json["typography"]["platform"], "Macos");
    }

    #[test]
    fn native_window_smoke_options_preserve_pointer_drag_sequence() {
        let start = Point { x: 16, y: 24 };
        let end = Point { x: 48, y: 24 };

        let options = NativeWindowSmokeRunOptions::quick().native_view_drag(start, end);

        assert_eq!(
            options.native_view_inputs,
            vec![NativeViewSmokeInput::Drag { start, end }]
        );
    }

    #[test]
    fn native_proof_counts_only_clicks_with_no_handled_pointer_event_as_misses() {
        let point = Point { x: 1, y: 1 };
        let inputs = [
            NativeViewSmokeInput::Click(point),
            NativeViewSmokeInput::ClickWidget(crate::WidgetId::new(2)),
            NativeViewSmokeInput::Click(point),
        ];
        let mut dispatches = [(); 6].map(|_| NativeViewInputDispatchReport::default());
        dispatches[0].handled = true;
        dispatches[3].handled = true;
        let mut report = NativeWindowSmokeRunReport::empty(NativeWindowSmokeRunOptions::quick());
        record_native_view_input_reports(&mut report, &inputs, &dispatches, "test");
        assert_eq!(report.native_view_click_count, 3);
        assert_eq!(report.native_view_unhandled_click_count, 1);
    }

    #[test]
    fn native_proof_records_script_and_visual_navigation_without_text_payloads() {
        let secret_probe = "中文\nאב-e\u{301}-👩🏽‍💻";
        let inputs = [
            NativeViewSmokeInput::Text(secret_probe.to_string()),
            NativeViewSmokeInput::KeyDown(NativeViewKey::Home),
            NativeViewSmokeInput::KeyDown(NativeViewKey::Right),
        ];
        let dispatches = [
            NativeViewInputDispatchReport {
                handled: true,
                text_selection: Some((12, 12)),
                text_caret: Some(12),
                ..NativeViewInputDispatchReport::default()
            },
            NativeViewInputDispatchReport {
                handled: true,
                text_selection: Some((8, 8)),
                text_caret: Some(8),
                text_selection_changed: true,
                ..NativeViewInputDispatchReport::default()
            },
            NativeViewInputDispatchReport {
                handled: true,
                text_selection: Some((9, 9)),
                text_caret: Some(9),
                text_selection_changed: true,
                ..NativeViewInputDispatchReport::default()
            },
        ];
        let mut report = NativeWindowSmokeRunReport::empty(NativeWindowSmokeRunOptions::quick());

        record_native_view_input_reports(&mut report, &inputs, &dispatches, "test_shaper");

        let script = report
            .native_view_text_input_script_evidence
            .first()
            .expect("text script evidence should exist");
        assert!(script.contains_cjk);
        assert!(script.contains_right_to_left);
        assert!(script.contains_combining_mark);
        assert!(script.contains_joiner);
        assert_eq!(script.line_break_count, 1);
        assert_eq!(report.native_view_text_navigation_count, 2);
        assert_eq!(report.native_view_text_selection, Some((9, 9)));
        assert_eq!(report.native_view_text_caret, Some(9));
        assert_eq!(
            report
                .native_view_text_navigation_evidence
                .iter()
                .map(|evidence| (evidence.key, evidence.caret))
                .collect::<Vec<_>>(),
            vec![
                (NativeViewKey::Home, Some(8)),
                (NativeViewKey::Right, Some(9)),
            ]
        );
        assert!(report
            .native_view_text_navigation_evidence
            .iter()
            .all(|evidence| evidence.backend == "test_shaper" && evidence.handled));
        let json = serde_json::to_string(&report).expect("proof report should serialize");
        assert!(!json.contains(secret_probe));
    }

    #[test]
    fn native_proof_records_ime_protocol_without_serializing_composition_text() {
        let preedit = "临时🙂";
        let committed = "输入🙂";
        let inputs = [
            NativeViewSmokeInput::ImePreedit {
                text: preedit.to_string(),
                selection: Some((2, 2)),
            },
            NativeViewSmokeInput::ImeCancel,
            NativeViewSmokeInput::ImePreedit {
                text: committed.to_string(),
                selection: Some((2, 2)),
            },
            NativeViewSmokeInput::ImeCommit(committed.to_string()),
        ];
        let caret = Rect {
            x: 12,
            y: 18,
            width: 1,
            height: 20,
        };
        let dispatches = [
            NativeViewInputDispatchReport {
                handled: true,
                ime_preedit_text: Some(preedit.to_string()),
                ime_selection: Some((2, 2)),
                ime_caret_rect: Some(caret),
                ime_preedit_updated: true,
                ..NativeViewInputDispatchReport::default()
            },
            NativeViewInputDispatchReport {
                handled: true,
                ime_caret_rect: Some(caret),
                ime_cancelled: true,
                ..NativeViewInputDispatchReport::default()
            },
            NativeViewInputDispatchReport {
                handled: true,
                ime_preedit_text: Some(committed.to_string()),
                ime_selection: Some((2, 2)),
                ime_caret_rect: Some(caret),
                ime_preedit_updated: true,
                ..NativeViewInputDispatchReport::default()
            },
            NativeViewInputDispatchReport {
                handled: true,
                ime_caret_rect: Some(caret),
                ime_committed: true,
                ..NativeViewInputDispatchReport::default()
            },
        ];
        let mut report = NativeWindowSmokeRunReport::empty(NativeWindowSmokeRunOptions::quick());

        record_native_view_input_reports(&mut report, &inputs, &dispatches, "test_ime");

        assert_eq!(report.native_view_ime_preedit_update_count, 2);
        assert_eq!(report.native_view_ime_cancel_count, 1);
        assert_eq!(report.native_view_ime_commit_count, 1);
        assert_eq!(report.native_view_ime_caret_rect_observation_count, 4);
        assert!(!report.native_view_ime_preedit_active);
        assert_eq!(report.native_view_ime_caret_rect, Some(caret));
        assert_eq!(report.native_view_ime_preedit_script_evidence.len(), 2);
        assert_eq!(report.native_view_ime_commit_script_evidence.len(), 1);
        assert!(report
            .native_view_ime_preedit_script_evidence
            .iter()
            .all(|evidence| evidence.contains_cjk));
        let json = serde_json::to_string(&report).expect("IME proof report should serialize");
        assert!(!json.contains(preedit));
        assert!(!json.contains(committed));
    }

    #[test]
    fn native_window_smoke_options_preserve_button_and_pointer_modifiers() {
        let start = Point { x: 16, y: 24 };
        let end = Point { x: 48, y: 40 };
        let modifiers = ZsPointerModifiers::new(true, false, true, false);

        let options = NativeWindowSmokeRunOptions::quick().native_view_pointer_drag(
            start,
            end,
            ZsPointerButton::Secondary,
            modifiers,
        );

        assert_eq!(
            options.native_view_inputs,
            vec![NativeViewSmokeInput::PointerDrag {
                start,
                end,
                button: ZsPointerButton::Secondary,
                modifiers,
            }]
        );
    }

    #[cfg(feature = "canvas")]
    #[test]
    fn native_proof_report_counts_canvas_pointer_events_and_drag_sequences() {
        let input = NativeViewSmokeInput::PointerDrag {
            start: Point { x: 8, y: 8 },
            end: Point { x: 24, y: 16 },
            button: ZsPointerButton::Secondary,
            modifiers: ZsPointerModifiers::default(),
        };
        let dispatches = [
            NativeViewInputDispatchReport {
                handled: true,
                canvas_pointer_event_count: 1,
                canvas_pointer_drag_active: true,
                ..NativeViewInputDispatchReport::default()
            },
            NativeViewInputDispatchReport {
                handled: true,
                canvas_pointer_event_count: 1,
                canvas_pointer_drag_active: true,
                ..NativeViewInputDispatchReport::default()
            },
            NativeViewInputDispatchReport {
                handled: true,
                canvas_pointer_event_count: 1,
                ..NativeViewInputDispatchReport::default()
            },
        ];
        let mut report = NativeWindowSmokeRunReport::empty(NativeWindowSmokeRunOptions::quick());

        record_native_view_input_reports(&mut report, &[input], &dispatches, "test");

        assert_eq!(report.native_view_canvas_pointer_event_count, 3);
        assert_eq!(report.native_view_canvas_pointer_drag_count, 1);
        assert_eq!(report.native_view_pointer_down_count, 1);
        assert_eq!(report.native_view_pointer_move_count, 1);
        assert_eq!(report.native_view_pointer_up_count, 1);
    }

    #[cfg(feature = "virtual-list")]
    #[test]
    fn native_proof_report_counts_one_completed_items_repeater_drag_sequence() {
        let input = NativeViewSmokeInput::Drag {
            start: Point { x: 220, y: 16 },
            end: Point { x: 220, y: 112 },
        };
        let dispatches = [
            NativeViewInputDispatchReport {
                handled: true,
                items_repeater_scrollbar_drag_active: true,
                ..NativeViewInputDispatchReport::default()
            },
            NativeViewInputDispatchReport {
                handled: true,
                items_repeater_viewport_changed: true,
                items_repeater_scrollbar_drag_active: true,
                ..NativeViewInputDispatchReport::default()
            },
            NativeViewInputDispatchReport {
                handled: true,
                items_repeater_viewport_changed: true,
                ..NativeViewInputDispatchReport::default()
            },
        ];
        let mut report = NativeWindowSmokeRunReport::empty(NativeWindowSmokeRunOptions::quick());

        record_native_view_input_reports(&mut report, &[input], &dispatches, "test");

        assert_eq!(report.native_view_items_repeater_viewport_change_count, 2);
        assert_eq!(report.native_view_items_repeater_scrollbar_drag_count, 1);
        assert_eq!(report.native_view_pointer_down_count, 1);
        assert_eq!(report.native_view_pointer_move_count, 1);
        assert_eq!(report.native_view_pointer_up_count, 1);
    }

    #[test]
    fn native_window_smoke_options_preserve_close_request_sequence() {
        let options = NativeWindowSmokeRunOptions::quick().native_window_close_request();

        assert_eq!(
            options.native_view_inputs,
            vec![NativeViewSmokeInput::WindowCloseRequest]
        );
    }

    #[test]
    fn native_window_smoke_options_can_request_status_item() {
        let status_item = crate::TraySpec::new()
            .tooltip("ZSUI Smoke")
            .item("Open", crate::Command::ShowMainWindow)
            .item("Quit", crate::Command::Quit);
        let options = NativeWindowSmokeRunOptions::quick()
            .status_item(status_item)
            .require_status_item(true);
        let report = NativeWindowSmokeRunReport::empty(options.clone());

        assert!(options.status_item.is_some());
        assert!(options.require_status_item);
        assert!(report.status_item_requested);
        assert!(report.status_item_required);
        assert_eq!(report.status_item_menu_item_count, 2);
        assert_eq!(report.status_menu_native_command_count, 0);
        assert_eq!(report.status_menu_popup_command_count, 0);
        assert!(!report.status_item_created);
    }

    #[test]
    fn native_window_runtime_driver_maps_startup_request_to_window_spec() {
        let mut driver = NativeWindowRuntimeDriver::with_capabilities(
            HostCapabilities::windows_native_window_host(),
        );
        let startup = NativeRuntimeStartupRequest {
            app_name: "Example".to_string(),
            main_window: crate::NativeMainWindowRequest::from_zsui_window(
                &Window::new("Example")
                    .size(640, 420)
                    .min_size(320, 240)
                    .icon_path("assets/app.ico")
                    .decorations(false),
            ),
            status_item_tooltip: Some("Example".to_string()),
            status_item: Some(
                TraySpec::new()
                    .tooltip("Example")
                    .item("Quit", crate::Command::Quit),
            ),
            settings_pages: vec![SettingsPageSpec::new("general", "General")],
        };

        let handles = driver.start_runtime(startup);

        assert!(matches!(handles, NativeRuntimeStartupResult::Started(_)));
        assert_eq!(driver.startup_requests().len(), 1);
        assert_eq!(driver.window_specs()[0].title, "Example");
        assert_eq!(driver.window_specs()[0].width, 640);
        assert_eq!(driver.window_specs()[0].min_width, Some(320));
        assert_eq!(
            driver.window_specs()[0].icon_path.as_deref(),
            Some("assets/app.ico")
        );
        assert!(!driver.window_specs()[0].decorations);
        assert_eq!(driver.status_item_specs().len(), 1);
        assert_eq!(driver.status_item_specs()[0].menu.items.len(), 1);
        assert_eq!(driver.settings_page_specs().len(), 1);
        assert_eq!(driver.report().status_item_count, 1);
        assert_eq!(driver.report().status_menu_entry_count, 1);
        assert_eq!(driver.report().settings_page_count, 1);
        assert_eq!(driver.report().status_item_handle_count, 1);
        assert!(driver.report().settings_model_bound);
        assert_eq!(
            driver.native_operation_names(),
            &["create_status_item", "bind_settings_pages"]
        );
        assert_eq!(
            driver.poll_application_event(),
            Some(AppEvent::WindowCreated {
                window: WindowId(1)
            })
        );
        assert_eq!(driver.poll_application_event(), Some(AppEvent::Started));
    }

    #[test]
    fn native_window_runtime_driver_records_commands_and_shutdown() {
        let mut driver = NativeWindowRuntimeDriver::new();
        driver.dispatch_ui_command(UiCommand::app(crate::CommandId("example.refresh")));

        assert_eq!(driver.command_ids(), &["example.refresh"]);
        assert_eq!(
            driver.poll_application_event(),
            Some(AppEvent::Custom {
                id: "example.refresh".to_string(),
                payload: None
            })
        );

        driver.request_shutdown();
        assert!(driver.shutdown_requested());
        assert!(driver
            .native_operation_names()
            .contains(&"clear_settings_pages"));
        assert_eq!(
            driver.poll_application_event(),
            Some(AppEvent::QuitRequested)
        );
    }

    #[test]
    fn native_window_runtime_driver_executes_typed_app_commands() {
        let mut driver = NativeWindowRuntimeDriver::new();
        let startup = NativeRuntimeStartupRequest {
            app_name: "Command Example".to_string(),
            main_window: crate::NativeMainWindowRequest::from_zsui_window(&Window::new(
                "Command Example",
            )),
            status_item_tooltip: None,
            status_item: None,
            settings_pages: Vec::new(),
        };
        assert!(matches!(
            driver.start_runtime(startup),
            NativeRuntimeStartupResult::Started(_)
        ));

        let events = driver.execute_app_command(Command::HideMainWindow).unwrap();

        assert_eq!(
            events,
            vec![AppEvent::WindowHidden {
                window: WindowId(1)
            }]
        );
        assert_eq!(driver.app_commands(), &[Command::HideMainWindow]);
        assert_eq!(driver.report().app_command_count, 1);
        assert_eq!(driver.report().app_command_names, vec!["hide_main_window"]);
    }

    #[test]
    fn native_window_runtime_driver_dispatches_status_menu_commands() {
        let mut driver = NativeWindowRuntimeDriver::new();
        let presentation = driver.create_status_item(NativeStatusItemRequest {
            tooltip: Some("Example".to_string()),
            icon_path: None,
            menu: MenuSpec::new()
                .item("Open", crate::Command::ShowMainWindow)
                .separator()
                .item("Quit", crate::Command::Quit),
        });

        assert!(matches!(
            presentation,
            NativeStatusItemPresentation::Created(_)
        ));
        assert_eq!(
            driver
                .dispatch_status_menu_command(NativeStatusMenuCommandRequest::by_label(0, "Open")),
            NativeStatusMenuCommandResult::Dispatched(crate::Command::ShowMainWindow)
        );
        assert_eq!(
            driver.poll_application_event(),
            Some(AppEvent::TrayCommand {
                command: crate::Command::ShowMainWindow
            })
        );
        assert_eq!(
            driver.dispatch_status_menu_command(NativeStatusMenuCommandRequest::by_label(
                0, "Missing"
            )),
            NativeStatusMenuCommandResult::NotFound
        );
        assert!(driver
            .native_operation_names()
            .contains(&"dispatch_status_menu_command"));
    }

    #[test]
    fn native_window_runtime_driver_updates_bound_settings_items() {
        let mut driver = NativeWindowRuntimeDriver::new();
        assert_eq!(
            driver.update_settings_item_value(NativeSettingsItemUpdateRequest::new(
                "general",
                "capture",
                crate::SettingsValue::Bool(false),
            )),
            NativeSettingsItemUpdateResult::NotBound
        );

        driver.bind_settings_pages(NativeSettingsPageModelRequest::new(vec![
            SettingsPageSpec::new("general", "General")
                .item(crate::SettingsItemSpec::toggle("capture", "Capture", true)),
        ]));
        assert_eq!(
            driver.update_settings_item_value(NativeSettingsItemUpdateRequest::new(
                "general",
                "capture",
                crate::SettingsValue::Bool(false),
            )),
            NativeSettingsItemUpdateResult::Updated
        );
        assert_eq!(
            driver.settings_page_specs()[0].items[0].default_value,
            Some(crate::SettingsValue::Bool(false))
        );
        assert_eq!(
            driver.poll_application_event(),
            Some(AppEvent::SettingsChanged {
                page: "general".to_string(),
                item: "capture".to_string()
            })
        );
        assert!(driver
            .native_operation_names()
            .contains(&"update_settings_item_value"));
    }

    #[cfg(feature = "color-picker")]
    #[test]
    fn native_view_runtime_routes_color_picker_drag_and_keyboard_channels() {
        #[derive(Clone, Copy)]
        enum Msg {
            Color(crate::Color),
            Expanded(bool),
            Channel(crate::ZsColorChannel),
        }

        struct State {
            picker: crate::ZsColorPickerState,
        }

        let widget = crate::WidgetId::new(219);
        let build = || {
            native_window("Platform ColorPicker")
                .size(480, 680)
                .stateful_view(
                    State {
                        picker: crate::ZsColorPickerState::new(crate::Color::rgba(
                            32, 96, 160, 224,
                        ))
                        .with_expanded(true),
                    },
                    move |state| {
                        crate::column([
                            crate::color_picker(state.picker)
                                .id(widget)
                                .height(Dp::new(32.0))
                                .on_color_change(Msg::Color)
                                .on_expanded_change(Msg::Expanded)
                                .on_color_channel_change(Msg::Channel),
                            crate::spacer(),
                        ])
                        .padding(Dp::new(24.0))
                        .gap(Dp::new(12.0))
                    },
                    |state, message, _cx| match message {
                        Msg::Color(color) => state.picker.color = color,
                        Msg::Expanded(expanded) => state.picker.expanded = expanded,
                        Msg::Channel(channel) => state.picker.active_channel = channel,
                    },
                )
        };

        let builder = build();
        let interaction = builder
            .native_view_interaction_plan()
            .expect("color picker interaction plan");
        let root = interaction
            .hit_targets
            .iter()
            .copied()
            .find(|target| {
                target.widget == widget && target.kind == crate::ViewHitTargetKind::ColorPicker
            })
            .expect("color picker root target");
        let red = interaction
            .hit_targets
            .iter()
            .copied()
            .find(|target| {
                target.kind
                    == (crate::ViewHitTargetKind::ColorPickerChannel {
                        channel: crate::ZsColorChannel::Red,
                    })
            })
            .expect("red channel target");
        let plan = crate::zs_color_picker_render_plan_in_viewport(
            root.bounds,
            crate::ZsColorPickerState::new(crate::Color::rgba(32, 96, 160, 224))
                .with_expanded(true),
            crate::ZsColorPickerPlatformStyle::current(),
            Dpi::standard(),
            Rect {
                x: 0,
                y: 0,
                width: 480,
                height: 680,
            },
        );
        let red_track = plan
            .channels
            .iter()
            .find(|row| row.channel == crate::ZsColorChannel::Red)
            .expect("red channel geometry")
            .track;
        assert!(red.bounds.contains(Point {
            x: red_track.x,
            y: red_track.y,
        }));

        let mut runtime = builder.native_view_input_runtime();
        let pressed = runtime.dispatch_pointer_down(
            Point {
                x: red_track.x + red_track.width / 4,
                y: red_track.y + red_track.height / 2,
            },
            false,
        );
        assert!(pressed.handled);
        assert!(pressed.color_picker_drag_active);
        assert!(pressed.color_picker_value_changed);
        let moved = runtime.dispatch_pointer_move(Point {
            x: red_track.x + red_track.width * 9 / 10,
            y: red_track.y + red_track.height / 2,
        });
        assert!(moved.handled);
        assert!(moved.color_picker_drag_active);
        let released = runtime.dispatch_pointer_up(Point {
            x: red_track.x + red_track.width * 9 / 10,
            y: red_track.y + red_track.height / 2,
        });
        assert!(released.handled);
        assert!(!released.color_picker_drag_active);
        assert!(runtime
            .widget_color_picker_state(widget)
            .is_some_and(|state| state.color.r > 220));

        let mut keyboard = build().native_view_input_runtime();
        let focused = keyboard.dispatch_key(NativeViewKey::Tab);
        assert!(focused.handled);
        assert_eq!(focused.focused_widget, Some(widget.0));
        let channel = keyboard.dispatch_key(NativeViewKey::Down);
        assert!(channel.handled);
        assert!(channel.color_picker_channel_changed);
        assert_eq!(
            keyboard
                .widget_color_picker_state(widget)
                .map(|state| state.active_channel),
            Some(crate::ZsColorChannel::Green)
        );
        let maximum = keyboard.dispatch_key(NativeViewKey::End);
        assert!(maximum.handled);
        assert!(maximum.color_picker_value_changed);
        assert_eq!(
            keyboard
                .widget_color_picker_state(widget)
                .map(|state| state.color.g),
            Some(255)
        );
        let closed = keyboard.dispatch_key(NativeViewKey::Escape);
        assert!(closed.color_picker_expanded_changed);
        assert!(keyboard
            .widget_color_picker_state(widget)
            .is_some_and(|state| !state.expanded));
        let reopened = keyboard.dispatch_key(NativeViewKey::Space);
        assert!(reopened.color_picker_expanded_changed);
        assert!(keyboard
            .widget_color_picker_state(widget)
            .is_some_and(|state| state.expanded));
    }
}

#[cfg(test)]
#[path = "native_dispatch_tests.rs"]
mod deferred_dispatch_tests;
