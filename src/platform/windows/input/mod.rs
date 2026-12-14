#[derive(Debug, Clone, Default)]
struct WindowsDragState {
    text_moved: bool,
    #[cfg(feature = "canvas")]
    canvas_pointer: bool,
    #[cfg(feature = "canvas")]
    canvas_pointer_moved: bool,
    #[cfg(feature = "slider")]
    slider: bool,
    #[cfg(feature = "scroll")]
    scrollbar: bool,
    #[cfg(feature = "virtual-list")]
    items_repeater_scrollbar: bool,
    #[cfg(feature = "color-picker")]
    color_picker: bool,
}

#[derive(Debug, Clone)]
pub struct WindowsWin32ViewInputRoute {
    shared_runtime: crate::native::NativeViewInputRuntime,
    _invalidation_binding: Option<crate::native::UiInvalidationBinding>,
    drag: WindowsDragState,
    pending_utf16_high_surrogate: Option<u16>,
    pending_draw_plan: Option<NativeDrawPlan>,
    /// Renderer resources shared by text measurement and the window's
    /// painter, so both use one text engine.
    text_resources: WindowsGdiResourceCache,
    quit_requested: bool,
    #[cfg(feature = "window-chrome")]
    pending_window_commands: Vec<crate::ZsWindowCommand>,
    close_approved: bool,
    resource_policy: NativeWindowResourcePolicy,
    view_suspended: bool,
}

pub(crate) fn windows_win32_view_input_route(
    runtime: crate::native::NativeViewInputRuntime,
) -> Option<WindowsWin32ViewInputRoute> {
    runtime
        .into_backend_runtime()
        .map(WindowsWin32ViewInputRoute::from_shared_runtime)
}

pub(crate) fn resolve_windows_win32_view_smoke_input(
    hwnd: windows_sys::Win32::Foundation::HWND,
    input: &crate::NativeViewSmokeInput,
) -> ZsuiResult<crate::NativeViewSmokeInput> {
    use crate::NativeViewSmokeInput as Input;
    let (Input::ClickWidget(widget) | Input::DragWidget(widget)) = input else {
        return Ok(input.clone());
    };
    let (point, start, end) = window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd as isize)
        .and_then(|record| {
            record
                .route
                .shared_runtime
                .native_proof_widget_points(*widget)
        })
        .ok_or_else(|| {
            ZsuiError::host(
                "native_window_smoke_input",
                format!("no visible hit target for widget {}", widget.0),
            )
        })?;
    Ok(if matches!(input, Input::ClickWidget(_)) {
        Input::Click(point)
    } else {
        Input::Drag { start, end }
    })
}

impl WindowsWin32ViewInputRoute {
    pub fn new(
        interaction_plan: ViewInteractionPlan,
        ui_command_view: ViewNode<UiCommand>,
    ) -> Self {
        let surface = ui_command_view.bounds().unwrap_or_else(|| {
            let width = interaction_plan
                .hit_targets
                .iter()
                .map(|target| target.bounds.x.saturating_add(target.bounds.width))
                .max()
                .unwrap_or(1)
                .max(1);
            let height = interaction_plan
                .hit_targets
                .iter()
                .map(|target| target.bounds.y.saturating_add(target.bounds.height))
                .max()
                .unwrap_or(1)
                .max(1);
            crate::Rect {
                x: 0,
                y: 0,
                width,
                height,
            }
        });
        Self::from_shared_runtime(crate::native::NativeViewInputRuntime::new(
            surface,
            Some(interaction_plan),
            Some(ui_command_view),
            None,
            NativeWindowResourcePolicy::default(),
            None,
            None,
            None,
        ))
    }

    pub fn from_live_view(live_view: SharedLiveViewRuntime) -> Self {
        let (surface, dpi) = live_view.surface();
        let mut runtime = crate::native::NativeViewInputRuntime::new(
            surface,
            Some(live_view.interaction_plan()),
            None,
            Some(live_view),
            NativeWindowResourcePolicy::default(),
            None,
            None,
            None,
        );
        let _ = runtime.set_surface(surface, dpi);
        Self::from_shared_runtime(runtime)
    }

    fn from_shared_runtime(mut shared_runtime: crate::native::NativeViewInputRuntime) -> Self {
        let text_resources = WindowsGdiResourceCache::default();
        let measured = shared_runtime.set_text_shaping_backend(
            crate::windows_gdi_renderer::windows_gdi_text_shaping_backend_with_resources(
                text_resources.clone(),
            ),
        );
        #[cfg(feature = "tooltip")]
        shared_runtime.set_tooltip_timing(windows_tooltip_timing());
        #[cfg(feature = "menu-flyout")]
        shared_runtime.set_menu_flyout_open_delay(windows_menu_flyout_open_delay());
        shared_runtime.defer_app_command_execution();
        shared_runtime.defer_ui_command_execution();
        let pending_draw_plan = if measured {
            shared_runtime.current_composed_draw_plan()
        } else {
            None
        };
        Self {
            resource_policy: shared_runtime.resource_policy(),
            view_suspended: shared_runtime.is_view_suspended(),
            shared_runtime,
            _invalidation_binding: None,
            drag: WindowsDragState::default(),
            pending_utf16_high_surrogate: None,
            pending_draw_plan,
            text_resources,
            quit_requested: false,
            #[cfg(feature = "window-chrome")]
            pending_window_commands: Vec::new(),
            close_approved: false,
        }
    }

    pub fn app_command_executor(mut self, executor: SharedAppCommandExecutor) -> Self {
        self.shared_runtime.set_app_command_executor(executor);
        self
    }

    pub fn resource_policy(mut self, policy: NativeWindowResourcePolicy) -> Self {
        self.shared_runtime.set_resource_policy(policy);
        self.resource_policy = policy;
        self
    }

    pub fn window_close_request_command(mut self, command: Option<Command>) -> Self {
        self.shared_runtime
            .set_window_close_request_command(command);
        self
    }

    pub fn ui_command_executor(mut self, executor: SharedUiCommandExecutor) -> Self {
        self.shared_runtime.set_ui_command_executor(executor);
        self
    }

    fn bind_invalidation_target(&mut self, hwnd: HWND) {
        let hwnd = hwnd as isize;
        self._invalidation_binding = self
            .shared_runtime
            .bind_invalidation_target(move || unsafe {
                let _ = PostMessageW(hwnd as HWND, ZSUI_WIN32_INVALIDATE_VIEW_MESSAGE, 0, 0);
            });
    }
}

/// Aggregate input counters with bounded first/recent diagnostic histories.
/// Truncation is explicit in `events`; it never changes dispatch or counters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindowsWin32ViewInputDispatchReport {
    pub handled: bool,
    pub window_close_request_count: usize,
    pub window_close_veto_count: usize,
    pub hit_target_count: usize,
    pub click_count: usize,
    pub pointer_down_count: usize,
    pub pointer_move_count: usize,
    pub pointer_up_count: usize,
    pub canvas_pointer_event_count: usize,
    pub canvas_pointer_drag_count: usize,
    pub canvas_pointer_drag_active: bool,
    pub pointer_visual_change_count: usize,
    pub event_count: usize,
    pub message_count: usize,
    #[cfg(feature = "windows-shell")]
    pub drop_response: Option<crate::DropResponse>,
    pub ui_command_count: usize,
    pub ui_command_executed_count: usize,
    pub ui_command_failed_count: usize,
    pub ui_command_unhandled_count: usize,
    pub ui_command_event_count: usize,
    pub ui_command_errors: Vec<String>,
    pub app_command_count: usize,
    pub app_command_executed_count: usize,
    pub app_command_failed_count: usize,
    pub app_command_unhandled_count: usize,
    pub app_command_event_count: usize,
    pub app_command_names: Vec<&'static str>,
    pub app_command_errors: Vec<String>,
    pub ui_command_ids: Vec<&'static str>,
    pub live_view_revision: u64,
    pub background_refresh_count: usize,
    pub surface_change_count: usize,
    pub quit_requested: bool,
    #[cfg(feature = "window-chrome")]
    pub window_commands: Vec<crate::ZsWindowCommand>,
    pub unhandled_click_count: usize,
    pub focus_count: usize,
    pub focus_visual_count: usize,
    pub focused_widget: Option<u64>,
    pub focus_traversal_count: usize,
    pub text_input_count: usize,
    pub text_navigation_count: usize,
    pub text_navigation_evidence: Vec<crate::NativeTextNavigationEvidence>,
    pub text_selection_change_count: usize,
    pub text_selection: Option<(usize, usize)>,
    pub text_caret: Option<usize>,
    pub ime_preedit_update_count: usize,
    pub ime_commit_count: usize,
    pub ime_cancel_count: usize,
    pub ime_caret_rect_observation_count: usize,
    pub ime_preedit_active: bool,
    pub ime_selection: Option<(usize, usize)>,
    pub ime_caret_rect: Option<crate::Rect>,
    #[cfg(feature = "text-input-core")]
    pub text_edit_command_count: usize,
    #[cfg(feature = "text-input-core")]
    pub text_clipboard_read_count: usize,
    #[cfg(feature = "text-input-core")]
    pub text_clipboard_write_count: usize,
    #[cfg(feature = "text-input-core")]
    pub text_undo_count: usize,
    #[cfg(feature = "text-input-core")]
    pub text_edit_command_errors: Vec<String>,
    pub text_drag_count: usize,
    pub text_drag_scroll_count: usize,
    pub text_drag_active: bool,
    pub slider_value_change_count: usize,
    pub slider_keyboard_change_count: usize,
    pub slider_drag_count: usize,
    pub slider_drag_active: bool,
    pub scrollbar_drag_count: usize,
    pub scrollbar_drag_active: bool,
    pub items_repeater_viewport_change_count: usize,
    pub items_repeater_scrollbar_drag_count: usize,
    pub items_repeater_scrollbar_drag_active: bool,
    pub color_picker_value_change_count: usize,
    pub color_picker_channel_change_count: usize,
    pub color_picker_expanded_change_count: usize,
    pub color_picker_drag_count: usize,
    pub color_picker_drag_active: bool,
    pub radio_selection_count: usize,
    pub radio_keyboard_selection_count: usize,
    pub radio_keyboard_focus_only_count: usize,
    pub auto_suggest_expanded_change_count: usize,
    pub auto_suggest_highlight_change_count: usize,
    pub auto_suggest_submit_count: usize,
    pub auto_suggest_clear_count: usize,
    pub tree_expansion_change_count: usize,
    pub tree_selection_count: usize,
    pub tree_invoke_count: usize,
    pub grid_view_selection_count: usize,
    pub grid_view_invoke_count: usize,
    pub table_sort_count: usize,
    pub table_selection_count: usize,
    pub table_invoke_count: usize,
    pub content_dialog_focus_change_count: usize,
    pub content_dialog_response_count: usize,
    pub command_palette_query_change_count: usize,
    pub command_palette_highlight_change_count: usize,
    pub command_palette_invoke_count: usize,
    pub command_palette_open_change_count: usize,
    pub command_palette_clear_count: usize,
    pub menu_flyout_highlight_change_count: usize,
    pub menu_flyout_submenu_change_count: usize,
    pub menu_flyout_invoke_count: usize,
    pub menu_flyout_open_change_count: usize,
    pub toast_focus_change_count: usize,
    pub toast_response_count: usize,
    pub toast_timeout_count: usize,
    pub info_bar_focus_change_count: usize,
    pub info_bar_event_count: usize,
    pub teaching_tip_focus_change_count: usize,
    pub teaching_tip_response_count: usize,
    pub breadcrumb_focus_change_count: usize,
    pub breadcrumb_expanded_change_count: usize,
    pub breadcrumb_selection_count: usize,
    pub combo_expanded_change_count: usize,
    pub combo_selection_count: usize,
    pub combo_keyboard_selection_count: usize,
    pub combo_type_ahead_match_count: usize,
    pub combo_scroll_count: usize,
    pub tab_selection_count: usize,
    pub tab_keyboard_selection_count: usize,
    pub tab_keyboard_focus_only_count: usize,
    pub toggle_count: usize,
    pub selection_count: usize,
    pub keyboard_selection_count: usize,
    pub key_down_count: usize,
    pub keyboard_activation_count: usize,
    pub unhandled_key_count: usize,
    pub scroll_count: usize,
    pub unhandled_scroll_count: usize,
    /// Bounded first/recent diagnostics; aggregate counters retain all input.
    pub events: Vec<String>,
}

const WINDOWS_DIAGNOSTIC_HISTORY_LIMIT: usize = 256;
const WINDOWS_DIAGNOSTIC_ERROR_LIMIT: usize = 64;
const WINDOWS_DIAGNOSTIC_TEXT_BYTES: usize = 512;
const WINDOWS_DIAGNOSTIC_ERROR_BYTES: usize = 4096;
const WINDOWS_DIAGNOSTIC_TRUNCATED: &str = "win32_diagnostics:history_truncated";

fn retain_windows_diagnostic_history<T>(
    history: &mut Vec<T>,
    incoming: impl IntoIterator<Item = T>,
    limit: usize,
) -> bool {
    let mut truncated = false;
    let prefix = (limit / 4).min(32);
    for value in incoming {
        if history.len() >= limit {
            let excess = history.len() + 1 - limit;
            history.drain(prefix..prefix + excess);
            truncated = true;
        }
        history.push(value);
    }
    truncated
}

fn retain_windows_text_history(
    history: &mut Vec<String>,
    incoming: impl IntoIterator<Item = String>,
    limit: usize,
    byte_limit: usize,
) -> bool {
    const SUFFIX: &str = "… [truncated]";
    let mut shortened = false;
    let truncated = retain_windows_diagnostic_history(
        history,
        incoming.into_iter().map(|text| {
            if text.len() <= byte_limit {
                return text;
            }
            let mut end = byte_limit.saturating_sub(SUFFIX.len());
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            // A new bounded allocation drops the original capacity as well as the
            // excess text; String::truncate alone would retain the large buffer.
            let mut bounded = String::with_capacity(end + SUFFIX.len());
            bounded.push_str(&text[..end]);
            bounded.push_str(SUFFIX);
            shortened = true;
            bounded
        }),
        limit,
    );
    truncated || shortened
}

impl WindowsWin32ViewInputDispatchReport {
    fn mark_history_truncated(&mut self) {
        if self
            .events
            .first()
            .is_some_and(|event| event == WINDOWS_DIAGNOSTIC_TRUNCATED)
        {
            return;
        }
        if self.events.len() >= WINDOWS_DIAGNOSTIC_HISTORY_LIMIT {
            self.events.remove(32);
        }
        self.events
            .insert(0, WINDOWS_DIAGNOSTIC_TRUNCATED.to_owned());
    }

    fn push_trace(&mut self, event: String) {
        if retain_windows_text_history(
            &mut self.events,
            [event],
            WINDOWS_DIAGNOSTIC_HISTORY_LIMIT,
            WINDOWS_DIAGNOSTIC_TEXT_BYTES,
        ) {
            self.mark_history_truncated();
        }
    }

    fn merge(&mut self, next: WindowsWin32ViewInputDispatchReport) {
        #[cfg(feature = "windows-shell")]
        if next.drop_response.is_some() {
            self.drop_response = next.drop_response;
        }
        let mut history_truncated = false;
        self.handled |= next.handled;
        self.window_close_request_count += next.window_close_request_count;
        self.window_close_veto_count += next.window_close_veto_count;
        self.hit_target_count = next.hit_target_count;
        self.click_count += next.click_count;
        self.pointer_down_count += next.pointer_down_count;
        self.pointer_move_count += next.pointer_move_count;
        self.pointer_up_count += next.pointer_up_count;
        self.canvas_pointer_event_count += next.canvas_pointer_event_count;
        self.canvas_pointer_drag_count += next.canvas_pointer_drag_count;
        self.canvas_pointer_drag_active = next.canvas_pointer_drag_active;
        self.pointer_visual_change_count += next.pointer_visual_change_count;
        self.event_count += next.event_count;
        self.message_count += next.message_count;
        self.ui_command_count += next.ui_command_count;
        self.ui_command_executed_count += next.ui_command_executed_count;
        self.ui_command_failed_count += next.ui_command_failed_count;
        self.ui_command_unhandled_count += next.ui_command_unhandled_count;
        self.ui_command_event_count += next.ui_command_event_count;
        history_truncated |= retain_windows_text_history(
            &mut self.ui_command_errors,
            next.ui_command_errors,
            WINDOWS_DIAGNOSTIC_ERROR_LIMIT,
            WINDOWS_DIAGNOSTIC_ERROR_BYTES,
        );
        self.app_command_count += next.app_command_count;
        self.app_command_executed_count += next.app_command_executed_count;
        self.app_command_failed_count += next.app_command_failed_count;
        self.app_command_unhandled_count += next.app_command_unhandled_count;
        self.app_command_event_count += next.app_command_event_count;
        history_truncated |= retain_windows_diagnostic_history(
            &mut self.app_command_names,
            next.app_command_names,
            WINDOWS_DIAGNOSTIC_HISTORY_LIMIT,
        );
        history_truncated |= retain_windows_text_history(
            &mut self.app_command_errors,
            next.app_command_errors,
            WINDOWS_DIAGNOSTIC_ERROR_LIMIT,
            WINDOWS_DIAGNOSTIC_ERROR_BYTES,
        );
        history_truncated |= retain_windows_diagnostic_history(
            &mut self.ui_command_ids,
            next.ui_command_ids,
            WINDOWS_DIAGNOSTIC_HISTORY_LIMIT,
        );
        self.live_view_revision = self.live_view_revision.max(next.live_view_revision);
        self.background_refresh_count += next.background_refresh_count;
        self.surface_change_count += next.surface_change_count;
        self.quit_requested |= next.quit_requested;
        #[cfg(feature = "window-chrome")]
        {
            history_truncated |= retain_windows_diagnostic_history(
                &mut self.window_commands,
                next.window_commands,
                WINDOWS_DIAGNOSTIC_HISTORY_LIMIT,
            );
        }
        self.unhandled_click_count += next.unhandled_click_count;
        self.focus_count += next.focus_count;
        self.focus_visual_count += next.focus_visual_count;
        self.focused_widget = next.focused_widget.or(self.focused_widget);
        self.focus_traversal_count += next.focus_traversal_count;
        self.text_input_count += next.text_input_count;
        self.text_navigation_count += next.text_navigation_count;
        history_truncated |= retain_windows_diagnostic_history(
            &mut self.text_navigation_evidence,
            next.text_navigation_evidence,
            WINDOWS_DIAGNOSTIC_HISTORY_LIMIT,
        );
        self.text_selection_change_count += next.text_selection_change_count;
        self.text_selection = next.text_selection.or(self.text_selection);
        self.text_caret = next.text_caret.or(self.text_caret);
        self.ime_preedit_update_count += next.ime_preedit_update_count;
        self.ime_commit_count += next.ime_commit_count;
        self.ime_cancel_count += next.ime_cancel_count;
        self.ime_caret_rect_observation_count += next.ime_caret_rect_observation_count;
        self.ime_preedit_active = next.ime_preedit_active;
        self.ime_selection = next.ime_selection;
        self.ime_caret_rect = next.ime_caret_rect.or(self.ime_caret_rect);
        #[cfg(feature = "text-input-core")]
        {
            self.text_edit_command_count += next.text_edit_command_count;
            self.text_clipboard_read_count += next.text_clipboard_read_count;
            self.text_clipboard_write_count += next.text_clipboard_write_count;
            self.text_undo_count += next.text_undo_count;
            history_truncated |= retain_windows_text_history(
                &mut self.text_edit_command_errors,
                next.text_edit_command_errors,
                WINDOWS_DIAGNOSTIC_ERROR_LIMIT,
                WINDOWS_DIAGNOSTIC_ERROR_BYTES,
            );
        }
        self.text_drag_count += next.text_drag_count;
        self.text_drag_scroll_count += next.text_drag_scroll_count;
        self.text_drag_active = next.text_drag_active;
        self.slider_value_change_count += next.slider_value_change_count;
        self.slider_keyboard_change_count += next.slider_keyboard_change_count;
        self.slider_drag_count += next.slider_drag_count;
        self.slider_drag_active = next.slider_drag_active;
        self.scrollbar_drag_count += next.scrollbar_drag_count;
        self.scrollbar_drag_active = next.scrollbar_drag_active;
        self.items_repeater_viewport_change_count += next.items_repeater_viewport_change_count;
        self.items_repeater_scrollbar_drag_count += next.items_repeater_scrollbar_drag_count;
        self.items_repeater_scrollbar_drag_active = next.items_repeater_scrollbar_drag_active;
        self.color_picker_value_change_count += next.color_picker_value_change_count;
        self.color_picker_channel_change_count += next.color_picker_channel_change_count;
        self.color_picker_expanded_change_count += next.color_picker_expanded_change_count;
        self.color_picker_drag_count += next.color_picker_drag_count;
        self.color_picker_drag_active = next.color_picker_drag_active;
        self.radio_selection_count += next.radio_selection_count;
        self.radio_keyboard_selection_count += next.radio_keyboard_selection_count;
        self.radio_keyboard_focus_only_count += next.radio_keyboard_focus_only_count;
        self.auto_suggest_expanded_change_count += next.auto_suggest_expanded_change_count;
        self.auto_suggest_highlight_change_count += next.auto_suggest_highlight_change_count;
        self.auto_suggest_submit_count += next.auto_suggest_submit_count;
        self.auto_suggest_clear_count += next.auto_suggest_clear_count;
        self.tree_expansion_change_count += next.tree_expansion_change_count;
        self.tree_selection_count += next.tree_selection_count;
        self.tree_invoke_count += next.tree_invoke_count;
        self.grid_view_selection_count += next.grid_view_selection_count;
        self.grid_view_invoke_count += next.grid_view_invoke_count;
        self.table_sort_count += next.table_sort_count;
        self.table_selection_count += next.table_selection_count;
        self.table_invoke_count += next.table_invoke_count;
        self.content_dialog_focus_change_count += next.content_dialog_focus_change_count;
        self.content_dialog_response_count += next.content_dialog_response_count;
        self.command_palette_query_change_count += next.command_palette_query_change_count;
        self.command_palette_highlight_change_count += next.command_palette_highlight_change_count;
        self.command_palette_invoke_count += next.command_palette_invoke_count;
        self.command_palette_open_change_count += next.command_palette_open_change_count;
        self.command_palette_clear_count += next.command_palette_clear_count;
        self.menu_flyout_highlight_change_count += next.menu_flyout_highlight_change_count;
        self.menu_flyout_submenu_change_count += next.menu_flyout_submenu_change_count;
        self.menu_flyout_invoke_count += next.menu_flyout_invoke_count;
        self.menu_flyout_open_change_count += next.menu_flyout_open_change_count;
        self.toast_focus_change_count += next.toast_focus_change_count;
        self.toast_response_count += next.toast_response_count;
        self.toast_timeout_count += next.toast_timeout_count;
        self.info_bar_focus_change_count += next.info_bar_focus_change_count;
        self.info_bar_event_count += next.info_bar_event_count;
        self.teaching_tip_focus_change_count += next.teaching_tip_focus_change_count;
        self.teaching_tip_response_count += next.teaching_tip_response_count;
        self.breadcrumb_focus_change_count += next.breadcrumb_focus_change_count;
        self.breadcrumb_expanded_change_count += next.breadcrumb_expanded_change_count;
        self.breadcrumb_selection_count += next.breadcrumb_selection_count;
        self.combo_expanded_change_count += next.combo_expanded_change_count;
        self.combo_selection_count += next.combo_selection_count;
        self.combo_keyboard_selection_count += next.combo_keyboard_selection_count;
        self.combo_type_ahead_match_count += next.combo_type_ahead_match_count;
        self.combo_scroll_count += next.combo_scroll_count;
        self.tab_selection_count += next.tab_selection_count;
        self.tab_keyboard_selection_count += next.tab_keyboard_selection_count;
        self.tab_keyboard_focus_only_count += next.tab_keyboard_focus_only_count;
        self.toggle_count += next.toggle_count;
        self.selection_count += next.selection_count;
        self.keyboard_selection_count += next.keyboard_selection_count;
        self.key_down_count += next.key_down_count;
        self.keyboard_activation_count += next.keyboard_activation_count;
        self.unhandled_key_count += next.unhandled_key_count;
        self.scroll_count += next.scroll_count;
        self.unhandled_scroll_count += next.unhandled_scroll_count;
        for event in next.events {
            self.push_trace(event);
        }
        if history_truncated {
            self.mark_history_truncated();
        }
    }
}
pub fn set_windows_win32_window_view_input_route(
    hwnd: HWND,
    mut route: WindowsWin32ViewInputRoute,
) -> bool {
    if hwnd.is_null() {
        return false;
    }
    if let Some((bounds, dpi)) = windows_win32_shell_surface(hwnd) {
        route.set_surface(bounds, dpi);
    }
    route.bind_invalidation_target(hwnd);
    let draw_plan = route.take_pending_draw_plan();
    let poll_interval_ms = route.background_poll_interval_ms();
    let text_resources = route.text_resources.clone();
    let hwnd_value = hwnd as isize;
    completed_window_view_input_reports()
        .lock()
        .expect("completed window view input report registry should not be poisoned")
        .retain(|record| record.hwnd != hwnd_value);
    let mut routes = window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned");
    if let Some(record) = routes.iter_mut().find(|record| record.hwnd == hwnd_value) {
        record.route = route;
        record.report = WindowsWin32ViewInputDispatchReport::default();
        record.handled_pointer_events = 0;
    } else {
        let report = WindowsWin32ViewInputDispatchReport {
            hit_target_count: route.hit_target_count(),
            ..WindowsWin32ViewInputDispatchReport::default()
        };
        routes.push(WindowsWindowViewInputRouteRecord {
            hwnd: hwnd_value,
            route,
            report,
            handled_pointer_events: 0,
        });
    }
    drop(routes);
    adopt_windows_win32_window_renderer_resources(hwnd, text_resources);
    if let Some(draw_plan) = draw_plan {
        install_windows_win32_window_draw_plan(hwnd, draw_plan);
    }
    sync_windows_win32_live_view_poll_timer(hwnd, poll_interval_ms);
    true
}

/// The text resources of the View route registered for `hwnd`, if any. A
/// busy registry yields `None`; the painter then keeps its own resources.
fn windows_win32_window_view_text_resources(hwnd: HWND) -> Option<WindowsGdiResourceCache> {
    let hwnd_value = hwnd as isize;
    let routes = window_view_input_routes().try_lock().ok()?;
    routes
        .iter()
        .find(|record| record.hwnd == hwnd_value)
        .map(|record| record.route.text_resources.clone())
}

pub fn clear_windows_win32_window_view_input_route(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        KillTimer(hwnd, ZSUI_WIN32_LIVE_VIEW_POLL_TIMER_ID);
    }
    let hwnd = hwnd as isize;
    let mut routes = window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned");
    for record in routes.iter_mut().filter(|record| record.hwnd == hwnd) {
        record.route.shared_runtime.shutdown_dispatch();
    }
    routes.retain(|record| record.hwnd != hwnd);
    completed_window_view_input_reports()
        .lock()
        .expect("completed window view input report registry should not be poisoned")
        .retain(|record| record.hwnd != hwnd);
}

fn archive_windows_win32_window_view_input_report(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    let hwnd = hwnd as isize;
    let mut routes = window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned");
    let Some(index) = routes.iter().position(|record| record.hwnd == hwnd) else {
        return;
    };
    let mut record = routes.remove(index);
    record.route.shared_runtime.shutdown_dispatch();
    drop(routes);
    let mut completed = completed_window_view_input_reports()
        .lock()
        .expect("completed window view input report registry should not be poisoned");
    completed.retain(|record| record.hwnd != hwnd);
    completed.push(WindowsCompletedViewInputReportRecord {
        hwnd,
        report: record.report,
    });
}

pub fn clear_windows_win32_window_view_input_routes() {
    let mut routes = window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned");
    for record in routes.iter_mut() {
        record.route.shared_runtime.shutdown_dispatch();
    }
    routes.clear();
    completed_window_view_input_reports()
        .lock()
        .expect("completed window view input report registry should not be poisoned")
        .clear();
}

/// The cumulative report's handled bit also includes unrelated messages.
/// Compare only accepted down/up events around a synchronous scripted click.
pub(crate) fn handled_pointer_events(hwnd: HWND) -> usize {
    window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd as isize)
        .map_or(0, |record| record.handled_pointer_events)
}

pub fn windows_win32_window_view_input_report(
    hwnd: HWND,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    if hwnd.is_null() {
        return None;
    }
    let hwnd = hwnd as isize;
    let routes = window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned");
    if let Some(report) = routes
        .iter()
        .find(|record| record.hwnd == hwnd)
        .map(|record| record.report.clone())
    {
        return Some(report);
    }
    drop(routes);
    completed_window_view_input_reports()
        .lock()
        .expect("completed window view input report registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd)
        .map(|record| record.report.clone())
}

#[cfg(all(feature = "accessibility", feature = "text-input-core"))]
pub(crate) fn windows_win32_window_text_accessibility_snapshot(
    hwnd: HWND,
) -> Option<crate::native_accessibility::NativeTextAccessibilitySnapshot> {
    if hwnd.is_null() {
        return None;
    }
    let hwnd = hwnd as isize;
    window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd)
        .and_then(|record| record.route.focused_text_accessibility_snapshot())
}

#[cfg(feature = "accessibility")]
pub(crate) fn windows_win32_window_semantic_accessibility_nodes(
    hwnd: HWND,
) -> Vec<crate::ZsAccessibilityNode> {
    if hwnd.is_null() {
        return Vec::new();
    }
    window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd as isize)
        .and_then(|record| record.route.shared_runtime.current_interaction_plan())
        .map(|interaction| interaction.accessibility_nodes)
        .unwrap_or_default()
}

#[cfg(feature = "accessibility")]
pub(crate) fn windows_win32_window_semantic_accessibility_focus(
    hwnd: HWND,
) -> Option<crate::WidgetId> {
    if hwnd.is_null() {
        return None;
    }
    window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd as isize)
        .and_then(|record| record.route.shared_runtime.semantic_accessibility_focus())
}

#[cfg(feature = "accessibility")]
pub(crate) fn focus_windows_win32_window_accessible_semantic_node(
    hwnd: HWND,
    widget: crate::WidgetId,
) -> bool {
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_accessibility_focus(widget)
    })
    .is_some_and(|report| report.handled)
}

#[cfg(feature = "accessibility")]
pub(crate) fn invoke_windows_win32_window_accessible_semantic_node(
    hwnd: HWND,
    widget: crate::WidgetId,
) -> bool {
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_accessibility_invoke(widget)
    })
    .is_some_and(|report| report.handled)
}

#[cfg(all(
    feature = "accessibility",
    any(feature = "slider", feature = "number-box", feature = "resize")
))]
pub(crate) fn set_windows_win32_window_accessible_semantic_numeric_value(
    hwnd: HWND,
    widget: crate::WidgetId,
    value: f64,
) -> bool {
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_accessibility_set_numeric_value(widget, value)
    })
    .is_some_and(|report| report.handled)
}

#[cfg(all(feature = "accessibility", feature = "menu-flyout"))]
pub(crate) fn windows_win32_window_menu_flyout_accessibility_snapshot(
    hwnd: HWND,
) -> Option<crate::native_menu_accessibility::NativeMenuFlyoutAccessibilitySnapshot> {
    if hwnd.is_null() {
        return None;
    }
    let (interaction, menu) = {
        let routes = window_view_input_routes()
            .lock()
            .expect("window view input route registry should not be poisoned");
        let record = routes.iter().find(|record| record.hwnd == hwnd as isize)?;
        let interaction = record.route.shared_runtime.current_interaction_plan()?;
        let widget = interaction.hit_targets.iter().find_map(|target| {
            matches!(target.kind, crate::ViewHitTargetKind::MenuFlyoutItem { .. })
                .then_some(target.widget)
        })?;
        let (_, menu) = record
            .route
            .shared_runtime
            .widget_menu_flyout_state(widget)?;
        (interaction, menu)
    };
    let plan = window_draw_plan(hwnd)?;
    crate::native_menu_accessibility::native_menu_flyout_accessibility_snapshot(
        &plan,
        &interaction,
        Some(&menu),
    )
}

#[cfg(all(feature = "accessibility", feature = "tabs"))]
pub(crate) fn windows_win32_window_tab_accessibility_snapshots(
    hwnd: HWND,
) -> Vec<crate::native_tab_accessibility::NativeTabAccessibilitySnapshot> {
    if hwnd.is_null() {
        return Vec::new();
    }
    let Some(plan) = window_draw_plan(hwnd) else {
        return Vec::new();
    };
    window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd as isize)
        .map(|record| {
            record
                .route
                .shared_runtime
                .tab_accessibility_snapshots(&plan)
        })
        .unwrap_or_default()
}

#[cfg(all(feature = "accessibility", feature = "tabs"))]
pub(crate) fn focus_windows_win32_window_accessible_tab(hwnd: HWND, tab: crate::ZsTabId) -> bool {
    let widget = windows_win32_window_tab_accessibility_snapshots(hwnd)
        .into_iter()
        .flat_map(|snapshot| snapshot.items)
        .find(|item| item.tab() == tab)
        .map(|item| item.target.widget);
    let Some(widget) = widget else {
        return false;
    };
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_accessibility_tab_focus(widget)
    })
    .is_some_and(|report| report.handled)
}

#[cfg(all(feature = "accessibility", feature = "tabs"))]
pub(crate) fn select_windows_win32_window_accessible_tab(hwnd: HWND, tab: crate::ZsTabId) -> bool {
    let target = windows_win32_window_tab_accessibility_snapshots(hwnd)
        .into_iter()
        .flat_map(|snapshot| snapshot.items)
        .find(|item| item.tab() == tab)
        .map(|item| item.target);
    let Some(target) = target else {
        return false;
    };
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_click(crate::Point {
            x: target
                .bounds
                .x
                .saturating_add(target.bounds.width.max(1) / 2),
            y: target
                .bounds
                .y
                .saturating_add(target.bounds.height.max(1) / 2),
        })
    })
    .is_some_and(|report| report.handled)
}

#[cfg(all(feature = "accessibility", feature = "menu-flyout"))]
pub(crate) fn focus_windows_win32_window_accessible_menu_flyout_item(
    hwnd: HWND,
    path: crate::ZsMenuFlyoutPath,
) -> bool {
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_accessibility_menu_flyout_focus(path)
    })
    .is_some_and(|report| report.handled)
}

#[cfg(all(feature = "accessibility", feature = "menu-flyout"))]
pub(crate) fn invoke_windows_win32_window_accessible_menu_flyout_item(
    hwnd: HWND,
    path: crate::ZsMenuFlyoutPath,
) -> bool {
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_accessibility_menu_flyout_invoke(path)
    })
    .is_some_and(|report| report.handled)
}

#[cfg(all(feature = "accessibility", feature = "menu-flyout"))]
pub(crate) fn set_windows_win32_window_accessible_menu_flyout_item_expanded(
    hwnd: HWND,
    path: crate::ZsMenuFlyoutPath,
    expanded: bool,
) -> bool {
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_accessibility_menu_flyout_expanded(path, expanded)
    })
    .is_some_and(|report| report.handled)
}

pub fn refresh_windows_win32_window_live_view_surface(hwnd: HWND) -> bool {
    let Some((bounds, dpi)) = windows_win32_shell_surface(hwnd) else {
        return false;
    };
    let hwnd_value = hwnd as isize;
    let draw_plan = {
        let mut routes = window_view_input_routes()
            .lock()
            .expect("window view input route registry should not be poisoned");
        let Some(record) = routes.iter_mut().find(|record| record.hwnd == hwnd_value) else {
            return false;
        };
        if !record.route.set_surface(bounds, dpi) {
            return true;
        }
        record.report.surface_change_count = record.report.surface_change_count.saturating_add(1);
        record.report.push_trace(format!(
            "win32_native_surface_resized:{}x{}",
            bounds.width, bounds.height
        ));
        record.route.take_pending_draw_plan()
    };
    if let Some(draw_plan) = draw_plan {
        // A resized surface repaints in full; exposed edges are not in the plan diff.
        set_windows_win32_window_draw_plan(hwnd, draw_plan);
        unsafe {
            InvalidateRect(hwnd, null(), 0);
        }
    }
    true
}

pub fn sync_windows_win32_window_view_visibility(hwnd: HWND, visible: bool) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let hwnd_value = hwnd as isize;
    let (eligible, released, draw_plan, poll_interval_ms) = {
        let mut routes = window_view_input_routes()
            .lock()
            .expect("window view input route registry should not be poisoned");
        let Some(record) = routes.iter_mut().find(|record| record.hwnd == hwnd_value) else {
            return false;
        };
        let eligible = record.route.has_live_view()
            && record.route.resource_policy.releases_view_when_hidden();
        if !eligible {
            return false;
        }
        if visible {
            record.route.resume_view_when_visible();
        } else {
            record.route.suspend_view_when_hidden();
        }
        (
            true,
            record.route.view_suspended,
            record.route.take_pending_draw_plan(),
            record.route.background_poll_interval_ms(),
        )
    };
    #[cfg(feature = "windows-direct2d")]
    if let Some(services) = window_services(hwnd) {
        services.suspend_renderer(released);
    }
    if released {
        clear_windows_win32_window_draw_plan(hwnd);
    } else if let Some(draw_plan) = draw_plan {
        install_windows_win32_window_draw_plan(hwnd, draw_plan);
    }
    sync_windows_win32_live_view_poll_timer(hwnd, poll_interval_ms);
    eligible
}

pub fn dispatch_windows_win32_window_view_click(
    hwnd: HWND,
    point: crate::Point,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| route.dispatch_click(point))
}

pub fn dispatch_windows_win32_window_view_pointer_down(
    hwnd: HWND,
    point: crate::Point,
    shift: bool,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_pointer_down(point, shift)
    })
}

pub fn dispatch_windows_win32_window_view_pointer_down_with_button(
    hwnd: HWND,
    point: crate::Point,
    button: crate::ZsPointerButton,
    modifiers: crate::ZsPointerModifiers,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_pointer_down_with_button(point, button, modifiers)
    })
}

pub fn dispatch_windows_win32_window_view_pointer_move(
    hwnd: HWND,
    point: crate::Point,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    track_windows_win32_shell_pointer_leave(hwnd);
    dispatch_windows_win32_window_view_input(hwnd, |route| route.dispatch_pointer_move(point))
}

pub fn dispatch_windows_win32_window_view_pointer_move_with_modifiers(
    hwnd: HWND,
    point: crate::Point,
    modifiers: crate::ZsPointerModifiers,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    track_windows_win32_shell_pointer_leave(hwnd);
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_pointer_move_with_modifiers(point, modifiers)
    })
}

fn dispatch_windows_frame_pointer_move(
    hwnd: HWND,
    point: crate::Point,
    modifiers: crate::ZsPointerModifiers,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    track_windows_win32_shell_pointer_leave(hwnd);
    let mut request_frame = false;
    let report = dispatch_windows_win32_window_view_input(hwnd, |route| {
        let (report, pending) = route
            .shared_runtime
            .dispatch_frame_pointer_move(point, modifiers);
        request_frame = pending;
        #[cfg(feature = "resize")]
        route.update_resize_cursor(point);
        route.adapt_shared_report(report, WindowsSharedInputKind::PointerMove)
    });
    if request_frame {
        request_windows_frame(hwnd);
    }
    report
}

pub fn dispatch_windows_win32_window_view_pointer_leave(
    hwnd: HWND,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| route.dispatch_pointer_leave())
}

pub fn dispatch_windows_win32_window_view_pointer_up(
    hwnd: HWND,
    point: crate::Point,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| route.dispatch_pointer_up(point))
}

pub fn dispatch_windows_win32_window_view_pointer_up_with_button(
    hwnd: HWND,
    point: crate::Point,
    button: crate::ZsPointerButton,
    modifiers: crate::ZsPointerModifiers,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_pointer_up_with_button(point, button, modifiers)
    })
}

pub fn cancel_windows_win32_window_view_pointer_drag(
    hwnd: HWND,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| route.cancel_pointer_drag())
}

pub fn dispatch_windows_win32_window_view_text_input(
    hwnd: HWND,
    text: &str,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| route.dispatch_text_input(text))
}

pub fn dispatch_windows_win32_window_view_ime_preedit(
    hwnd: HWND,
    text: &str,
    selection: Option<(usize, usize)>,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_ime_preedit(text, selection)
    })
}

pub fn dispatch_windows_win32_window_view_ime_commit(
    hwnd: HWND,
    text: &str,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| route.dispatch_ime_commit(text))
}

pub fn dispatch_windows_win32_window_view_ime_cancel(
    hwnd: HWND,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, WindowsWin32ViewInputRoute::dispatch_ime_cancel)
}

#[cfg(all(feature = "accessibility", feature = "text-input-core"))]
pub(crate) fn set_windows_win32_window_accessible_text_value(hwnd: HWND, value: &str) -> bool {
    if windows_win32_window_text_accessibility_snapshot(hwnd)
        .is_none_or(|snapshot| snapshot.kind().is_protected())
    {
        return false;
    }
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_accessibility_set_text_value(value)
    })
    .is_some()
}

#[cfg(all(feature = "accessibility", feature = "text-input-core"))]
pub(crate) fn set_windows_win32_window_accessible_text_selection(
    hwnd: HWND,
    widget: crate::WidgetId,
    selection: crate::native_text_edit::NativeTextSelection,
) -> bool {
    if windows_win32_window_text_accessibility_snapshot(hwnd)
        .is_none_or(|snapshot| snapshot.widget() != widget || snapshot.kind().is_protected())
    {
        return false;
    }
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_accessibility_set_text_selection(selection)
    })
    .is_some()
}

#[cfg(all(feature = "accessibility", feature = "text-input-core"))]
pub(crate) fn scroll_windows_win32_window_accessible_text_range(
    hwnd: HWND,
    widget: crate::WidgetId,
    selection: crate::native_text_edit::NativeTextSelection,
    align_to_top: bool,
) -> bool {
    if windows_win32_window_text_accessibility_snapshot(hwnd)
        .is_none_or(|snapshot| snapshot.widget() != widget || snapshot.kind().is_protected())
    {
        return false;
    }
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_accessibility_scroll_text_range(widget, selection, align_to_top)
    })
    .is_some()
}

#[cfg(all(feature = "accessibility", feature = "text-input-core"))]
pub(crate) fn windows_win32_window_text_accessibility_range_rectangles(
    hwnd: HWND,
    widget: crate::WidgetId,
    selection: crate::native_text_edit::NativeTextSelection,
) -> Option<Vec<crate::Rect>> {
    if hwnd.is_null() {
        return None;
    }
    let hwnd = hwnd as isize;
    window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd)
        .and_then(|record| {
            record
                .route
                .text_accessibility_range_rectangles(widget, selection)
        })
}

#[cfg(all(feature = "accessibility", feature = "text-input-core"))]
pub(crate) fn windows_win32_window_text_accessibility_visible_range(
    hwnd: HWND,
) -> Option<(crate::WidgetId, std::ops::Range<usize>)> {
    if hwnd.is_null() {
        return None;
    }
    let hwnd = hwnd as isize;
    window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd)
        .and_then(|record| record.route.text_accessibility_visible_range())
}

#[cfg(all(feature = "accessibility", feature = "text-input-core"))]
pub(crate) fn windows_win32_window_text_accessibility_index_for_screen_point(
    hwnd: HWND,
    x: f64,
    y: f64,
) -> Option<(crate::WidgetId, usize)> {
    if hwnd.is_null() || !x.is_finite() || !y.is_finite() {
        return None;
    }
    let mut point = POINT {
        x: x.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32,
        y: y.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32,
    };
    if unsafe { ScreenToClient(hwnd, &mut point) } == 0 {
        return None;
    }
    let hwnd_key = hwnd as isize;
    window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd_key)
        .and_then(|record| {
            record
                .route
                .text_accessibility_index_for_point(crate::Point {
                    x: point.x,
                    y: point.y,
                })
        })
}

fn dispatch_windows_win32_window_view_utf16_input_unit(
    hwnd: HWND,
    unit: u16,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| route.dispatch_utf16_input_unit(unit))
}

pub fn dispatch_windows_win32_window_view_key_down(
    hwnd: HWND,
    virtual_key: u32,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| route.dispatch_key_down(virtual_key))
}

pub fn dispatch_windows_win32_window_view_key_down_with_shift(
    hwnd: HWND,
    virtual_key: u32,
    shift: bool,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_key_down_with_shift(virtual_key, shift)
    })
}

fn dispatch_windows_win32_window_view_key_down_with_modifiers(
    hwnd: HWND,
    virtual_key: u32,
    shift: bool,
    control: bool,
    alt: bool,
    super_key: bool,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| {
        route.dispatch_key_down_with_all_modifiers(virtual_key, shift, control, alt, super_key)
    })
}

pub fn dispatch_windows_win32_window_view_blur(
    hwnd: HWND,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, WindowsWin32ViewInputRoute::dispatch_blur)
}

pub fn dispatch_windows_win32_window_view_scroll(
    hwnd: HWND,
    point: crate::Point,
    delta_y: crate::Dp,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| route.dispatch_scroll(point, delta_y))
}

pub fn refresh_windows_win32_window_background_view(
    hwnd: HWND,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| route.refresh_background_view())
}

fn windows_win32_window_focused_target(hwnd: HWND) -> Option<crate::ViewHitTarget> {
    if hwnd.is_null() {
        return None;
    }
    window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd as isize)
        .and_then(|record| record.route.focused_target())
}

fn windows_win32_window_focused_target_accepts_text_input(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd as isize)
        .is_some_and(|record| record.route.focused_target_accepts_text_input())
}

fn handle_windows_view_wake(hwnd: HWND) {
    let (command, pending) = {
        let routes = window_view_input_routes()
            .lock()
            .expect("window view input route registry should not be poisoned");
        let Some(record) = routes.iter().find(|record| record.hwnd == hwnd as isize) else {
            return;
        };
        let runtime = &record.route.shared_runtime;
        (
            runtime.has_invalidation_command(),
            runtime.frame_rebuild_pending(),
        )
    };
    if pending {
        request_windows_frame(hwnd);
    }
    if command {
        dispatch_windows_win32_window_view_input(hwnd, |route| {
            let report = route
                .shared_runtime
                .dispatch_invalidation_command()
                .unwrap_or_default();
            route.adapt_shared_report(report, WindowsSharedInputKind::AppCommand)
        });
    }
}

/// Do not run command executors or modal services inside WM_PAINT.
fn take_windows_view_frame(hwnd: HWND) -> Option<NativeDrawPlan> {
    let (plan, interval) = {
        let mut routes = window_view_input_routes()
            .lock()
            .expect("window view input route registry should not be poisoned");
        let record = routes
            .iter_mut()
            .find(|record| record.hwnd == hwnd as isize)?;
        let shared = record.route.shared_runtime.refresh_invalidated_frame()?;
        let report = record
            .route
            .adapt_shared_report(shared, WindowsSharedInputKind::Background);
        record.report.merge(report);
        (
            record.route.take_pending_draw_plan(),
            record.route.background_poll_interval_ms(),
        )
    };
    sync_windows_win32_live_view_poll_timer(hwnd, interval);
    plan
}

/// Explicit synchronous refresh for callers that drive the host manually.
pub fn refresh_windows_win32_window_invalidated_view(
    hwnd: HWND,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input(hwnd, |route| route.refresh_invalidated_view())
}

fn windows_win32_window_ime_caret_rect(hwnd: HWND) -> Option<crate::Rect> {
    if hwnd.is_null() {
        return None;
    }
    window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter()
        .find(|record| record.hwnd == hwnd as isize)
        .and_then(|record| record.route.ime_caret_rect())
}

fn dispatch_windows_win32_window_view_input(
    hwnd: HWND,
    dispatch: impl FnOnce(&mut WindowsWin32ViewInputRoute) -> WindowsWin32ViewInputDispatchReport,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    dispatch_windows_win32_window_view_input_with_quit_policy(hwnd, dispatch, true)
}

fn dispatch_windows_win32_window_view_input_with_quit_policy(
    hwnd: HWND,
    dispatch: impl FnOnce(&mut WindowsWin32ViewInputRoute) -> WindowsWin32ViewInputDispatchReport,
    post_close_on_quit: bool,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    if hwnd.is_null() {
        return None;
    }
    let hwnd_value = hwnd as isize;
    #[cfg(feature = "window-chrome")]
    let mut window_commands: Vec<crate::ZsWindowCommand>;
    let (
        mut report,
        mut draw_plan,
        mut quit_requested,
        app_executor,
        app_commands,
        ui_executor,
        ui_commands,
        dispatch_turn,
        mut poll_interval_ms,
    ) = {
        let mut routes = window_view_input_routes()
            .lock()
            .expect("window view input route registry should not be poisoned");
        let record = routes.iter_mut().find(|record| record.hwnd == hwnd_value)?;
        let report = dispatch(&mut record.route);
        if report.handled && (report.pointer_down_count > 0 || report.pointer_up_count > 0) {
            record.handled_pointer_events = record.handled_pointer_events.wrapping_add(1);
        }
        let draw_plan = record.route.take_pending_draw_plan();
        let quit_requested = record.route.take_quit_requested();
        #[cfg(feature = "window-chrome")]
        {
            window_commands = record.route.take_pending_window_commands();
        }
        let dispatch_turn = record.route.begin_deferred_dispatch();
        let (app_executor, app_commands) = if dispatch_turn.is_some() {
            record.route.take_pending_app_command_dispatch()
        } else {
            (None, Vec::new())
        };
        let (ui_executor, ui_commands) = if dispatch_turn.is_some() {
            record.route.take_pending_ui_command_dispatch()
        } else {
            (None, Vec::new())
        };
        let poll_interval_ms = record.route.background_poll_interval_ms();
        (
            report,
            draw_plan,
            quit_requested,
            app_executor,
            app_commands,
            ui_executor,
            ui_commands,
            dispatch_turn,
            poll_interval_ms,
        )
    };

    let app_effect_executed = dispatch_windows_win32_app_commands(
        &mut report,
        app_executor,
        app_commands,
        dispatch_turn.as_ref(),
    );
    dispatch_windows_win32_ui_commands(
        &mut report,
        ui_executor,
        ui_commands,
        dispatch_turn.as_ref(),
    );

    // Pop only when a turn has budget; nested modal loops cannot start a
    // second dispatcher, and each result is delivered before the next request.
    if dispatch_turn.is_some() {
        let mut budget = crate::dispatch_queue::DispatchTurnBudget::new();
        while budget.take() {
            let request = {
                let mut routes = window_view_input_routes()
                    .lock()
                    .expect("window view input route registry should not be poisoned");
                routes
                    .iter_mut()
                    .find(|record| record.hwnd == hwnd_value)
                    .and_then(|record| record.route.pop_pending_app_effect())
            };
            let Some(request) = request else {
                break;
            };
            if !request.try_begin() {
                continue;
            }
            #[cfg(feature = "windows-shell")]
            let outcome = shell::execute_effect(hwnd, request.effect());
            #[cfg(not(feature = "windows-shell"))]
            let outcome = crate::app_effect::execute_native_app_effect(request.effect());
            let mut routes = window_view_input_routes()
                .lock()
                .expect("window view input route registry should not be poisoned");
            let Some(record) = routes.iter_mut().find(|record| record.hwnd == hwnd_value) else {
                break;
            };
            report.merge(record.route.dispatch_app_effect_outcome(request, outcome));
            quit_requested |= record.route.take_quit_requested();
            if let Some(plan) = record.route.take_pending_draw_plan() {
                draw_plan = Some(plan);
            }
        }
    }
    drop(dispatch_turn);
    if let Some(record) = window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter_mut()
        .find(|record| record.hwnd == hwnd_value)
    {
        if app_effect_executed {
            if let Some(revision) = record.route.refresh_live_view_after_app_effect() {
                report.live_view_revision = revision;
                report.hit_target_count = record.route.hit_target_count();
                report
                    .events
                    .push(format!("win32_live_view_app_effect_refresh:{revision}"));
                if let Some(refreshed_plan) = record.route.take_pending_draw_plan() {
                    draw_plan = Some(refreshed_plan);
                }
            }
        }
        #[cfg(feature = "window-chrome")]
        window_commands.extend(record.route.take_pending_window_commands());
        poll_interval_ms = record.route.background_poll_interval_ms();
        record.report.merge(report.clone());
    }

    if let Some(draw_plan) = draw_plan {
        install_windows_win32_window_draw_plan(hwnd, draw_plan);
    }
    if quit_requested && post_close_on_quit {
        approve_windows_win32_window_close(hwnd);
        unsafe {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }
    #[cfg(feature = "window-chrome")]
    post_windows_win32_window_commands(hwnd, &window_commands);
    if let Some(services) = window_services(hwnd) {
        services.sync_native_focus();
    }
    sync_windows_win32_live_view_poll_timer(hwnd, poll_interval_ms);
    Some(report)
}

/// Posts View window commands as system commands, so they animate, respect
/// Aero Snap and go through the same close path as the system menu.
#[cfg(feature = "window-chrome")]
fn post_windows_win32_window_commands(hwnd: HWND, commands: &[crate::ZsWindowCommand]) {
    if commands.is_empty() || unsafe { IsWindow(hwnd) } == 0 {
        return;
    }
    for command in commands {
        let system_command = match command {
            crate::ZsWindowCommand::Minimize => SC_MINIMIZE,
            crate::ZsWindowCommand::ToggleMaximize if unsafe { IsZoomed(hwnd) } != 0 => SC_RESTORE,
            crate::ZsWindowCommand::ToggleMaximize => SC_MAXIMIZE,
            crate::ZsWindowCommand::Close => {
                unsafe {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
                continue;
            }
            crate::ZsWindowCommand::Hide => {
                #[cfg(feature = "desktop-layer")]
                if set_desktop_window_visibility(hwnd, false) {
                    continue;
                }
                unsafe {
                    ShowWindow(hwnd, windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE);
                }
                continue;
            }
            crate::ZsWindowCommand::Show => {
                #[cfg(feature = "desktop-layer")]
                if set_desktop_window_visibility(hwnd, true) {
                    continue;
                }
                unsafe {
                    use windows_sys::Win32::UI::WindowsAndMessaging::{
                        IsIconic, SetForegroundWindow, SW_RESTORE, SW_SHOW,
                    };
                    ShowWindow(
                        hwnd,
                        if IsIconic(hwnd) != 0 {
                            SW_RESTORE
                        } else {
                            SW_SHOW
                        },
                    );
                    SetForegroundWindow(hwnd);
                }
                continue;
            }
        };
        unsafe {
            PostMessageW(hwnd, WM_SYSCOMMAND, system_command as WPARAM, 0);
        }
    }
}

/// Whether `point` (client pixels) is uncovered caption area of the View
/// registered for `hwnd`.
#[cfg(feature = "window-chrome")]
pub fn windows_win32_window_view_drag_region_at(hwnd: HWND, point: crate::Point) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let hwnd_value = hwnd as isize;
    // WM_NCHITTEST can arrive while a dispatch holds the registry, for
    // example from a nested modal loop; a busy registry means client area.
    let Ok(routes) = window_view_input_routes().try_lock() else {
        return false;
    };
    routes
        .iter()
        .find(|record| record.hwnd == hwnd_value)
        .is_some_and(|record| record.route.window_drag_region_at(point))
}

pub fn approve_windows_win32_window_close(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let hwnd_value = hwnd as isize;
    let mut routes = window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned");
    let Some(record) = routes.iter_mut().find(|record| record.hwnd == hwnd_value) else {
        return false;
    };
    record.route.approve_next_close();
    true
}

fn take_windows_win32_window_close_approval(hwnd: HWND) -> bool {
    if hwnd.is_null() {
        return false;
    }
    let hwnd_value = hwnd as isize;
    window_view_input_routes()
        .lock()
        .expect("window view input route registry should not be poisoned")
        .iter_mut()
        .find(|record| record.hwnd == hwnd_value)
        .is_some_and(|record| record.route.take_close_approved())
}

fn dispatch_windows_win32_window_close_requested(
    hwnd: HWND,
) -> Option<WindowsWin32ViewInputDispatchReport> {
    let mut report = dispatch_windows_win32_window_view_input_with_quit_policy(
        hwnd,
        WindowsWin32ViewInputRoute::dispatch_window_close_requested,
        false,
    )?;
    if report.handled && !report.quit_requested {
        report.window_close_veto_count = 1;
        report.push_trace("win32_window_close_vetoed".to_string());
        let hwnd_value = hwnd as isize;
        if let Some(record) = window_view_input_routes()
            .lock()
            .expect("window view input route registry should not be poisoned")
            .iter_mut()
            .find(|record| record.hwnd == hwnd_value)
        {
            record.report.window_close_veto_count += 1;
            record
                .report
                .events
                .push("win32_window_close_vetoed".to_string());
        }
    }
    Some(report)
}

fn dispatch_windows_win32_app_commands(
    report: &mut WindowsWin32ViewInputDispatchReport,
    executor: Option<SharedAppCommandExecutor>,
    commands: Vec<Command>,
    turn: Option<&crate::app_effect::EffectTurn>,
) -> bool {
    report
        .app_command_names
        .extend(commands.iter().map(crate::app_command_name));
    let Some(executor) = executor else {
        report.app_command_unhandled_count += commands.len();
        return false;
    };
    let mut executed = false;
    for command in commands {
        if turn.is_some_and(|turn| !turn.is_alive()) {
            break;
        }
        match executor.dispatch(command) {
            Ok(events) => {
                executed = true;
                report.app_command_executed_count += 1;
                report.app_command_event_count += events.len();
            }
            Err(err) => {
                report.app_command_failed_count += 1;
                report.app_command_errors.push(err.to_string());
            }
        }
    }
    executed
}

fn dispatch_windows_win32_ui_commands(
    report: &mut WindowsWin32ViewInputDispatchReport,
    executor: Option<SharedUiCommandExecutor>,
    commands: Vec<UiCommand>,
    turn: Option<&crate::app_effect::EffectTurn>,
) {
    let Some(executor) = executor else {
        report.ui_command_unhandled_count += commands.len();
        return;
    };
    for command in commands {
        if turn.is_some_and(|turn| !turn.is_alive()) {
            break;
        }
        match executor.dispatch(command) {
            Ok(events) => {
                report.ui_command_executed_count += 1;
                report.ui_command_event_count += events.len();
            }
            Err(err) => {
                report.ui_command_failed_count += 1;
                report.ui_command_errors.push(err.to_string());
            }
        }
    }
}

fn window_view_input_routes() -> &'static Mutex<Vec<WindowsWindowViewInputRouteRecord>> {
    WINDOW_VIEW_INPUT_ROUTES.get_or_init(|| Mutex::new(Vec::new()))
}

#[cfg(test)]
pub(crate) fn windows_win32_view_input_route_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static VIEW_INPUT_ROUTE_TEST_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    VIEW_INPUT_ROUTE_TEST_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn completed_window_view_input_reports(
) -> &'static Mutex<Vec<WindowsCompletedViewInputReportRecord>> {
    WINDOW_COMPLETED_VIEW_INPUT_REPORTS.get_or_init(|| Mutex::new(Vec::new()))
}
