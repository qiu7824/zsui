#[derive(Debug, Clone, Default)]
pub struct LiveViewUpdate {
    pub work: ViewWorkStats,
    #[cfg(feature = "windows-shell")]
    pub drop_response: Option<crate::DropResponse>,
    pub redraw: bool,
    pub message_count: usize,
    pub commands: Vec<Command>,
    pub ui_commands: Vec<UiCommand>,
    /// Native effects queued by `update` through [`AppCx`]. The native runtime
    /// always defers them; hosts execute each request outside the view lock
    /// and deliver its outcome back through `dispatch_app_effect`.
    pub effects: Vec<AppEffectRequest>,
    #[cfg(feature = "text-input-core")]
    pub text_edit_commands: Vec<ZsTextEditCommandRequest>,
    pub quit_requested: bool,
    pub focus_request: Option<WidgetId>,
    #[cfg(feature = "window-chrome")]
    pub window_commands: Vec<crate::ZsWindowCommand>,
    pub revision: u64,
}

trait LiveViewDriver: Send {
    fn widget_text_bounds(&self, widget: WidgetId) -> Option<(Rect, bool)>;
    fn widget_font(&self, widget: WidgetId) -> Option<Arc<crate::FontSpec>>;
    fn set_dispatch_allowance(&mut self, allowance: crate::dispatch_queue::DispatchAllowance);
    fn take_queue_rejections(&mut self) -> usize;
    #[allow(dead_code)]
    fn surface(&self) -> (Rect, Dpi);
    fn set_surface(&mut self, bounds: Rect, dpi: Dpi) -> bool;
    fn set_typography_scale(&mut self, scale: f32) -> bool;
    fn set_text_measurements(&mut self, measurements: Arc<ViewTextMeasurements>) -> bool;
    fn suspend(&mut self) -> bool;
    fn resume(&mut self) -> LiveViewUpdate;
    fn is_suspended(&self) -> bool;
    fn refresh(&mut self) -> LiveViewUpdate;
    fn background_poll_interval_ms(&self) -> Option<u64>;
    fn draw_plan(&self) -> NativeDrawPlan;
    fn interaction_plan(&self) -> ViewInteractionPlan;
    fn dispatch_event(&mut self, event: &ViewEvent) -> LiveViewUpdate;
    fn dispatch_app_command(&mut self, command: &Command) -> LiveViewUpdate;
    fn dispatch_app_effect(
        &mut self,
        request: AppEffectRequest,
        outcome: AppEffectOutcome,
    ) -> LiveViewUpdate;
    fn widget_text_value(&self, widget: WidgetId) -> Option<String>;
    #[cfg(feature = "text-input-core")]
    fn widget_editable_text_descriptor(
        &self,
        widget: WidgetId,
    ) -> Option<ViewEditableTextDescriptor>;
    #[cfg(feature = "text-input-core")]
    fn widget_text_wrap(&self, widget: WidgetId) -> Option<crate::TextWrap>;
    #[cfg(feature = "shortcuts")]
    fn has_shortcut(&self, accelerator: crate::ZsAccelerator) -> bool;
    #[cfg(feature = "window-chrome")]
    fn window_drag_region_at(&self, point: crate::Point) -> bool;
    #[cfg(feature = "canvas")]
    fn canvas_hover_region(&self, widget: WidgetId, point: crate::Point) -> Option<Option<u64>>;
    #[cfg(feature = "textbox")]
    fn widget_text_submits(&self, widget: WidgetId) -> Option<bool>;
    #[cfg(feature = "password-box")]
    fn widget_password_value(&self, widget: WidgetId) -> Option<crate::ZsPassword>;
    fn widget_checked_value(&self, widget: WidgetId) -> Option<bool>;
    #[cfg(feature = "radio")]
    fn widget_radio_is_tab_stop(&self, widget: WidgetId) -> Option<bool>;
    #[cfg(feature = "radio")]
    fn widget_radio_relative_widget(
        &self,
        widget: WidgetId,
        navigation: ViewStackDirection,
        offset: isize,
    ) -> Option<WidgetId>;
    #[cfg(feature = "slider")]
    fn widget_slider_state(&self, widget: WidgetId) -> Option<(f32, SliderRange)>;
    #[cfg(feature = "number-box")]
    fn widget_number_box_accessibility_state(
        &self,
        widget: WidgetId,
    ) -> Option<(Option<f64>, ZsNumberRange)>;
    #[cfg(feature = "scroll")]
    fn widget_scrollbar_layout(&self, widget: WidgetId) -> Option<ZsScrollbarLayout>;
    #[cfg(feature = "auto-suggest")]
    fn widget_auto_suggest_state(&self, widget: WidgetId) -> Option<crate::ZsAutoSuggestState>;
    #[cfg(feature = "tree")]
    fn widget_tree_view_state(&self, widget: WidgetId) -> Option<crate::ZsTreeViewState>;
    #[cfg(feature = "grid-view")]
    fn widget_grid_view_state(&self, widget: WidgetId) -> Option<crate::ZsGridViewState>;
    #[cfg(feature = "table")]
    fn widget_table_state(&self, widget: WidgetId) -> Option<crate::ZsTableViewState>;
    #[cfg(feature = "dialog")]
    fn widget_content_dialog_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsContentDialogState, crate::ZsContentDialogSpec)>;
    #[cfg(feature = "flyout")]
    fn widget_flyout_state(&self, widget: WidgetId) -> Option<crate::ZsFlyoutState>;
    #[cfg(feature = "menu-flyout")]
    fn widget_menu_flyout_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsMenuFlyoutState, crate::MenuSpec)>;
    #[cfg(feature = "command-palette")]
    fn widget_command_palette_state(
        &self,
        widget: WidgetId,
    ) -> Option<crate::ZsCommandPaletteState>;
    #[cfg(feature = "toast")]
    fn widget_toast_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsToastState, crate::ZsToastSpec)>;
    #[cfg(feature = "teaching-tip")]
    fn widget_teaching_tip_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsTeachingTipState, crate::ZsTeachingTipSpec)>;
    #[cfg(feature = "info-bar")]
    fn widget_info_bar_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsInfoBarState, crate::ZsInfoBarSpec)>;
    #[cfg(feature = "breadcrumb")]
    fn widget_breadcrumb_state(&self, widget: WidgetId) -> Option<crate::ZsBreadcrumbState>;
    #[cfg(feature = "combo")]
    fn widget_combo_state(&self, widget: WidgetId) -> Option<(Option<usize>, usize, bool)>;
    #[cfg(feature = "combo")]
    fn widget_combo_type_ahead_match(
        &self,
        widget: WidgetId,
        query: &str,
        start_after: Option<usize>,
    ) -> Option<usize>;
    #[cfg(feature = "date-picker")]
    fn widget_date_picker_state(&self, widget: WidgetId) -> Option<ZsDatePickerState>;
    #[cfg(feature = "time-picker")]
    fn widget_time_picker_state(&self, widget: WidgetId) -> Option<ZsTimePickerState>;
    #[cfg(feature = "color-picker")]
    fn widget_color_picker_state(&self, widget: WidgetId) -> Option<ZsColorPickerState>;
    #[cfg(feature = "tabs")]
    fn widget_tab_header_state(&self, widget: WidgetId) -> Option<ZsTabHeaderState>;
    #[cfg(all(test, feature = "tabs"))]
    fn widget_tab_view_state(&self, widget: WidgetId) -> Option<ZsTabViewState>;
    #[cfg(feature = "tabs")]
    fn widget_tab_cycle_target(
        &self,
        focused: WidgetId,
        offset: isize,
    ) -> Option<(WidgetId, ZsTabId)>;
    #[cfg(feature = "list")]
    fn list_row_scroll_deltas(&self, widget: WidgetId) -> Vec<(WidgetId, Dp)>;
    #[cfg(feature = "list")]
    fn widget_list_relative_widget(
        &self,
        widget: WidgetId,
        offset: isize,
    ) -> Option<(WidgetId, usize)>;
    #[cfg(feature = "list")]
    fn widget_list_index(&self, widget: WidgetId) -> Option<usize>;
    #[cfg(feature = "scroll")]
    fn widget_scroll_target(&self, widget: WidgetId) -> Option<WidgetId>;
    fn revision(&self) -> u64;
}

#[derive(Clone)]
pub struct SharedLiveViewRuntime {
    inner: Arc<Mutex<Box<dyn LiveViewDriver>>>,
}

impl SharedLiveViewRuntime {
    pub(crate) fn widget_text_bounds(&self, widget: WidgetId) -> Option<(Rect, bool)> {
        self.lock().widget_text_bounds(widget)
    }
    pub(crate) fn widget_font(&self, widget: WidgetId) -> Option<Arc<crate::FontSpec>> {
        self.lock().widget_font(widget)
    }
    #[allow(dead_code)]
    pub(crate) fn surface(&self) -> (Rect, Dpi) {
        self.lock().surface()
    }

    pub fn set_surface(&self, bounds: Rect, dpi: Dpi) -> bool {
        self.lock().set_surface(bounds, dpi)
    }

    pub(crate) fn set_typography_scale(&self, scale: f32) -> bool {
        self.lock().set_typography_scale(scale)
    }

    pub(crate) fn set_text_measurements(&self, measurements: Arc<ViewTextMeasurements>) -> bool {
        self.lock().set_text_measurements(measurements)
    }

    pub fn draw_plan(&self) -> NativeDrawPlan {
        self.lock().draw_plan()
    }

    /// Drops the current View tree while retaining application state, update
    /// functions and command routing for a later rebuild.
    pub fn suspend(&self) -> bool {
        self.lock().suspend()
    }

    /// Rebuilds a previously suspended View tree from the retained state.
    pub fn resume(&self) -> LiveViewUpdate {
        self.lock().resume()
    }

    pub fn is_suspended(&self) -> bool {
        self.lock().is_suspended()
    }

    pub fn refresh(&self) -> LiveViewUpdate {
        self.lock().refresh()
    }

    pub fn background_poll_interval_ms(&self) -> Option<u64> {
        self.lock().background_poll_interval_ms()
    }

    pub fn interaction_plan(&self) -> ViewInteractionPlan {
        self.lock().interaction_plan()
    }

    /// Rejected queue admissions since the previous call. Native hosts consume
    /// this counter into their structured dispatch error report.
    pub fn take_queue_rejections(&self) -> usize {
        self.lock().take_queue_rejections()
    }
    pub(crate) fn dispatch_event_with_allowance(
        &self,
        event: &ViewEvent,
        allowance: crate::dispatch_queue::DispatchAllowance,
    ) -> LiveViewUpdate {
        let mut driver = self.lock();
        driver.set_dispatch_allowance(allowance);
        driver.dispatch_event(event)
    }
    pub(crate) fn dispatch_command_with_allowance(
        &self,
        command: &Command,
        allowance: crate::dispatch_queue::DispatchAllowance,
    ) -> LiveViewUpdate {
        let mut driver = self.lock();
        driver.set_dispatch_allowance(allowance);
        driver.dispatch_app_command(command)
    }
    pub(crate) fn dispatch_effect_with_allowance(
        &self,
        request: AppEffectRequest,
        outcome: AppEffectOutcome,
        allowance: crate::dispatch_queue::DispatchAllowance,
    ) -> LiveViewUpdate {
        let mut driver = self.lock();
        driver.set_dispatch_allowance(allowance);
        driver.dispatch_app_effect(request, outcome)
    }
    pub fn dispatch_event(&self, event: &ViewEvent) -> LiveViewUpdate {
        self.lock().dispatch_event(event)
    }

    pub fn dispatch_app_command(&self, command: &Command) -> LiveViewUpdate {
        self.lock().dispatch_app_command(command)
    }

    /// Delivers one executed [`AppEffect`](crate::AppEffect) outcome back to
    /// the typed update. Desktop hosts call this once per dispatched request,
    /// after the effect finished outside the live-view lock.
    pub fn dispatch_app_effect(
        &self,
        request: AppEffectRequest,
        outcome: AppEffectOutcome,
    ) -> LiveViewUpdate {
        self.lock().dispatch_app_effect(request, outcome)
    }

    pub fn widget_text_value(&self, widget: WidgetId) -> Option<String> {
        self.lock().widget_text_value(widget)
    }

    #[cfg(feature = "text-input-core")]
    pub(crate) fn widget_editable_text_descriptor(
        &self,
        widget: WidgetId,
    ) -> Option<ViewEditableTextDescriptor> {
        self.lock().widget_editable_text_descriptor(widget)
    }

    #[cfg(feature = "text-input-core")]
    pub fn widget_text_wrap(&self, widget: WidgetId) -> Option<crate::TextWrap> {
        self.lock().widget_text_wrap(widget)
    }

    #[cfg(feature = "shortcuts")]
    pub fn has_shortcut(&self, accelerator: crate::ZsAccelerator) -> bool {
        self.lock().has_shortcut(accelerator)
    }

    #[cfg(feature = "window-chrome")]
    pub fn window_drag_region_at(&self, point: crate::Point) -> bool {
        self.lock().window_drag_region_at(point)
    }

    #[cfg(feature = "canvas")]
    pub fn canvas_hover_region(
        &self,
        widget: WidgetId,
        point: crate::Point,
    ) -> Option<Option<u64>> {
        self.lock().canvas_hover_region(widget, point)
    }

    #[cfg(feature = "textbox")]
    pub fn widget_text_submits(&self, widget: WidgetId) -> Option<bool> {
        self.lock().widget_text_submits(widget)
    }

    #[cfg(feature = "password-box")]
    pub fn widget_password_value(&self, widget: WidgetId) -> Option<crate::ZsPassword> {
        self.lock().widget_password_value(widget)
    }

    pub fn widget_checked_value(&self, widget: WidgetId) -> Option<bool> {
        self.lock().widget_checked_value(widget)
    }

    #[cfg(feature = "auto-suggest")]
    pub fn widget_auto_suggest_state(&self, widget: WidgetId) -> Option<crate::ZsAutoSuggestState> {
        self.lock().widget_auto_suggest_state(widget)
    }

    #[cfg(feature = "tree")]
    pub fn widget_tree_view_state(&self, widget: WidgetId) -> Option<crate::ZsTreeViewState> {
        self.lock().widget_tree_view_state(widget)
    }

    #[cfg(feature = "grid-view")]
    pub fn widget_grid_view_state(&self, widget: WidgetId) -> Option<crate::ZsGridViewState> {
        self.lock().widget_grid_view_state(widget)
    }

    #[cfg(feature = "table")]
    pub fn widget_table_state(&self, widget: WidgetId) -> Option<crate::ZsTableViewState> {
        self.lock().widget_table_state(widget)
    }

    #[cfg(feature = "dialog")]
    pub fn widget_content_dialog_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsContentDialogState, crate::ZsContentDialogSpec)> {
        self.lock().widget_content_dialog_state(widget)
    }

    #[cfg(feature = "flyout")]
    pub fn widget_flyout_state(&self, widget: WidgetId) -> Option<crate::ZsFlyoutState> {
        self.lock().widget_flyout_state(widget)
    }

    #[cfg(feature = "menu-flyout")]
    pub fn widget_menu_flyout_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsMenuFlyoutState, crate::MenuSpec)> {
        self.lock().widget_menu_flyout_state(widget)
    }

    #[cfg(feature = "command-palette")]
    pub fn widget_command_palette_state(
        &self,
        widget: WidgetId,
    ) -> Option<crate::ZsCommandPaletteState> {
        self.lock().widget_command_palette_state(widget)
    }

    #[cfg(feature = "toast")]
    pub fn widget_toast_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsToastState, crate::ZsToastSpec)> {
        self.lock().widget_toast_state(widget)
    }

    #[cfg(feature = "teaching-tip")]
    pub fn widget_teaching_tip_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsTeachingTipState, crate::ZsTeachingTipSpec)> {
        self.lock().widget_teaching_tip_state(widget)
    }

    #[cfg(feature = "info-bar")]
    pub fn widget_info_bar_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsInfoBarState, crate::ZsInfoBarSpec)> {
        self.lock().widget_info_bar_state(widget)
    }

    #[cfg(feature = "breadcrumb")]
    pub fn widget_breadcrumb_state(&self, widget: WidgetId) -> Option<crate::ZsBreadcrumbState> {
        self.lock().widget_breadcrumb_state(widget)
    }

    #[cfg(feature = "radio")]
    pub(crate) fn widget_radio_is_tab_stop(&self, widget: WidgetId) -> Option<bool> {
        self.lock().widget_radio_is_tab_stop(widget)
    }

    #[cfg(feature = "radio")]
    pub(crate) fn widget_radio_relative_widget(
        &self,
        widget: WidgetId,
        navigation: ViewStackDirection,
        offset: isize,
    ) -> Option<WidgetId> {
        self.lock()
            .widget_radio_relative_widget(widget, navigation, offset)
    }

    #[cfg(feature = "slider")]
    pub fn widget_slider_state(&self, widget: WidgetId) -> Option<(f32, SliderRange)> {
        self.lock().widget_slider_state(widget)
    }

    #[cfg(feature = "number-box")]
    pub(crate) fn widget_number_box_accessibility_state(
        &self,
        widget: WidgetId,
    ) -> Option<(Option<f64>, ZsNumberRange)> {
        self.lock().widget_number_box_accessibility_state(widget)
    }

    #[cfg(feature = "scroll")]
    pub fn widget_scrollbar_layout(&self, widget: WidgetId) -> Option<ZsScrollbarLayout> {
        self.lock().widget_scrollbar_layout(widget)
    }

    #[cfg(feature = "combo")]
    pub fn widget_combo_state(&self, widget: WidgetId) -> Option<(Option<usize>, usize, bool)> {
        self.lock().widget_combo_state(widget)
    }

    #[cfg(feature = "combo")]
    pub(crate) fn widget_combo_type_ahead_match(
        &self,
        widget: WidgetId,
        query: &str,
        start_after: Option<usize>,
    ) -> Option<usize> {
        self.lock()
            .widget_combo_type_ahead_match(widget, query, start_after)
    }

    #[cfg(feature = "date-picker")]
    pub fn widget_date_picker_state(&self, widget: WidgetId) -> Option<ZsDatePickerState> {
        self.lock().widget_date_picker_state(widget)
    }

    #[cfg(feature = "time-picker")]
    pub fn widget_time_picker_state(&self, widget: WidgetId) -> Option<ZsTimePickerState> {
        self.lock().widget_time_picker_state(widget)
    }

    #[cfg(feature = "color-picker")]
    pub fn widget_color_picker_state(&self, widget: WidgetId) -> Option<ZsColorPickerState> {
        self.lock().widget_color_picker_state(widget)
    }

    #[cfg(feature = "tabs")]
    pub(crate) fn widget_tab_header_state(&self, widget: WidgetId) -> Option<ZsTabHeaderState> {
        self.lock().widget_tab_header_state(widget)
    }

    #[cfg(feature = "tabs")]
    #[allow(dead_code)]
    pub(crate) fn widget_layout_bounds(&self, widget: WidgetId) -> Option<Rect> {
        self.lock()
            .interaction_plan()
            .hit_target_for_widget(widget)
            .map(|target| target.bounds)
    }

    #[cfg(all(test, feature = "tabs"))]
    pub(crate) fn widget_tab_view_state(&self, widget: WidgetId) -> Option<ZsTabViewState> {
        self.lock().widget_tab_view_state(widget)
    }

    #[cfg(feature = "tabs")]
    pub(crate) fn widget_tab_cycle_target(
        &self,
        focused: WidgetId,
        offset: isize,
    ) -> Option<(WidgetId, ZsTabId)> {
        self.lock().widget_tab_cycle_target(focused, offset)
    }

    #[cfg(feature = "list")]
    pub(crate) fn list_row_scroll_deltas(&self, widget: WidgetId) -> Vec<(WidgetId, Dp)> {
        self.lock().list_row_scroll_deltas(widget)
    }
    #[cfg(feature = "list")]
    pub fn widget_list_relative_widget(
        &self,
        widget: WidgetId,
        offset: isize,
    ) -> Option<(WidgetId, usize)> {
        self.lock().widget_list_relative_widget(widget, offset)
    }

    #[cfg(feature = "list")]
    pub fn widget_list_index(&self, widget: WidgetId) -> Option<usize> {
        self.lock().widget_list_index(widget)
    }

    #[cfg(feature = "scroll")]
    pub fn widget_scroll_target(&self, widget: WidgetId) -> Option<WidgetId> {
        self.lock().widget_scroll_target(widget)
    }

    pub fn revision(&self) -> u64 {
        self.lock().revision()
    }

    fn lock(&self) -> MutexGuard<'_, Box<dyn LiveViewDriver>> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl fmt::Debug for SharedLiveViewRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedLiveViewRuntime")
            .field("revision", &self.revision())
            .finish_non_exhaustive()
    }
}

impl PartialEq for SharedLiveViewRuntime {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

#[cfg(feature = "scroll")]
type SuspendedScrolls<Msg> =
    std::collections::BTreeMap<WidgetId, (std::mem::Discriminant<ViewNodeKind<Msg>>, Dp)>;

#[cfg(feature = "scroll")]
impl<Msg> ViewNode<Msg> {
    fn save_scroll_positions(&self, positions: &mut SuspendedScrolls<Msg>) {
        if let Some(id) = self.id.filter(|id| id.has_stable_identity()) {
            let offset = match &self.kind {
                ViewNodeKind::Scroll { offset_y, .. } if !self.scroll_offset_controlled => {
                    *offset_y
                }
                _ if self.style.overflow_y == ViewOverflow::Auto => self.adaptive_scroll_offset_y,
                _ => Dp::new(0.0),
            };
            if offset.0 > 0.0 {
                positions.insert(id, (std::mem::discriminant(&self.kind), offset));
            }
        }
        for child in &self.children {
            child.save_scroll_positions(positions);
        }
    }

    fn restore_scroll_positions(&mut self, positions: &SuspendedScrolls<Msg>) {
        if let Some((kind, offset)) = self.id.and_then(|id| positions.get(&id)) {
            if *kind == std::mem::discriminant(&self.kind) {
                match &mut self.kind {
                    ViewNodeKind::Scroll { offset_y, .. } if !self.scroll_offset_controlled => {
                        *offset_y = *offset
                    }
                    _ if self.style.overflow_y == ViewOverflow::Auto => {
                        self.adaptive_scroll_offset_y = *offset
                    }
                    _ => {}
                }
            }
        }
        for child in &mut self.children {
            child.restore_scroll_positions(positions);
        }
    }
}

struct TypedLiveViewDriver<State, Msg, ViewFn, UpdateFn>
where
    Msg: Clone,
    ViewFn: Fn(&State) -> ViewNode<Msg>,
    UpdateFn: Fn(&mut State, Msg, &mut AppCx),
{
    dispatch_allowance: crate::dispatch_queue::DispatchAllowance,
    queue_rejections: usize,
    state: State,
    view_fn: ViewFn,
    update_fn: UpdateFn,
    app_command_mapper: Option<Box<dyn Fn(&Command) -> Option<Msg> + Send>>,
    view: ViewNode<Msg>,
    bounds: Rect,
    dpi: Dpi,
    typography_scale_per_mille: u16,
    text_measurements: Arc<ViewTextMeasurements>,
    revision: u64,
    animation_epoch: std::time::Instant,
    suspended: bool,
    #[cfg(feature = "scroll")]
    suspended_scrolls: SuspendedScrolls<Msg>,
    work: ViewWorkStats,
    invalidated_subtrees: BTreeSet<WidgetId>,
    #[cfg(feature = "toast")]
    dismissed_toasts: Vec<(WidgetId, crate::ZsToastId)>,
}

impl<State, Msg, ViewFn, UpdateFn> TypedLiveViewDriver<State, Msg, ViewFn, UpdateFn>
where
    Msg: Clone,
    ViewFn: Fn(&State) -> ViewNode<Msg>,
    UpdateFn: Fn(&mut State, Msg, &mut AppCx),
{
    fn new(
        state: State,
        view_fn: ViewFn,
        update_fn: UpdateFn,
        app_command_mapper: Option<Box<dyn Fn(&Command) -> Option<Msg> + Send>>,
        bounds: Rect,
        dpi: Dpi,
    ) -> Self {
        let view = view_fn(&state);
        let mut driver = Self {
            dispatch_allowance: Default::default(),
            queue_rejections: 0,
            state,
            view_fn,
            update_fn,
            app_command_mapper,
            view,
            bounds,
            dpi,
            typography_scale_per_mille: crate::render_protocol::default_typography_scale_per_mille(
            ),
            text_measurements: Arc::new(ViewTextMeasurements::default()),
            revision: 0,
            animation_epoch: std::time::Instant::now(),
            suspended: false,
            #[cfg(feature = "scroll")]
            suspended_scrolls: Default::default(),
            work: ViewWorkStats::default(),
            invalidated_subtrees: BTreeSet::new(),
            #[cfg(feature = "toast")]
            dismissed_toasts: Vec::new(),
        };
        driver.layout_current_view();
        driver
    }

    fn rebuild_and_layout(&mut self) {
        if self.suspended {
            return;
        }
        let mut next_view = (self.view_fn)(&self.state);
        self.work = ViewWorkStats::default();
        let mut previous = std::collections::BTreeMap::new();
        self.view.collect_memos(&mut previous);
        next_view.resolve_memos(&mut previous, &self.invalidated_subtrees, &mut self.work);
        self.invalidated_subtrees.clear();
        #[cfg(any(feature = "toast", feature = "context-menu"))]
        let mut next_view = next_view;
        #[cfg(feature = "toast")]
        {
            let mut declared_toasts = Vec::new();
            next_view.collect_active_toasts(&mut declared_toasts);
            self.dismissed_toasts
                .retain(|dismissed| declared_toasts.contains(dismissed));
            for (widget, toast) in &self.dismissed_toasts {
                next_view.dismiss_toast(*widget, *toast);
            }
        }
        #[cfg(feature = "context-menu")]
        {
            let mut context_menu_states = Vec::new();
            self.view
                .collect_context_menu_states(&mut context_menu_states);
            next_view.restore_context_menu_states(&context_menu_states);
        }
        #[cfg(any(feature = "scroll", feature = "label"))]
        let mut next_view = next_view;
        #[cfg(any(feature = "scroll", feature = "label"))]
        next_view.assign_automatic_ids();
        #[cfg(feature = "label")]
        next_view.restore_navigation_state(&self.view);
        #[cfg(feature = "scroll")]
        next_view.restore_adaptive_scroll_state(&self.view);
        #[cfg(feature = "scroll")]
        if !self.suspended_scrolls.is_empty() {
            next_view.restore_scroll_positions(&self.suspended_scrolls);
            self.suspended_scrolls.clear();
        }
        self.view = next_view;
        self.layout_current_view();
    }

    fn layout_current_view(&mut self) {
        let mut cx = ViewLayoutCx::new(self.bounds, self.dpi)
            .with_typography_scale(self.typography_scale())
            .with_text_measurements(self.text_measurements.clone());
        // Input, accessibility and drawing use retained node bounds. Only external
        // layout callers need a second, flattened copy of the geometry.
        cx.collect_nodes = false;
        self.view.layout(&mut cx);
        let (visited, reused) = cx.work.snapshot();
        self.work.layout_nodes = visited;
        self.work.reused_layout_nodes = reused;
    }

    fn typography_scale(&self) -> f32 {
        f32::from(self.typography_scale_per_mille) / 1_000.0
    }

    fn apply_messages(&mut self, messages: Vec<Msg>) -> LiveViewUpdate {
        let message_count = messages.len();
        let mut app_cx = AppCx::with_allowance(std::mem::take(&mut self.dispatch_allowance));
        let mut rebuild = false;
        for message in messages {
            app_cx.skip_rebuild = false;
            (self.update_fn)(&mut self.state, message, &mut app_cx);
            rebuild |= !app_cx.skip_rebuild;
        }
        self.queue_rejections = self
            .queue_rejections
            .saturating_add(app_cx.rejected_count());
        rebuild |= !app_cx.invalidated_subtrees.is_empty();
        self.work = ViewWorkStats::default();
        if rebuild {
            self.invalidated_subtrees
                .append(&mut app_cx.invalidated_subtrees);
            self.rebuild_and_layout();
            self.revision = self.revision.saturating_add(1);
        }
        LiveViewUpdate {
            redraw: rebuild && !self.suspended,
            work: self.work,
            #[cfg(feature = "windows-shell")]
            drop_response: app_cx.drop_response(),
            message_count,
            commands: app_cx.commands().to_vec(),
            ui_commands: app_cx.ui_commands().to_vec(),
            effects: app_cx.effects().to_vec(),
            #[cfg(feature = "text-input-core")]
            text_edit_commands: app_cx.text_edit_commands().to_vec(),
            quit_requested: app_cx.quit_requested(),
            focus_request: app_cx.focus_request(),
            #[cfg(feature = "window-chrome")]
            window_commands: app_cx.window_commands().to_vec(),
            revision: self.revision,
        }
    }
}

impl<State, Msg, ViewFn, UpdateFn> LiveViewDriver
    for TypedLiveViewDriver<State, Msg, ViewFn, UpdateFn>
where
    State: Send + 'static,
    Msg: Clone + Send + 'static,
    ViewFn: Fn(&State) -> ViewNode<Msg> + Send + 'static,
    UpdateFn: Fn(&mut State, Msg, &mut AppCx) + Send + 'static,
{
    fn widget_font(&self, widget: WidgetId) -> Option<Arc<crate::FontSpec>> {
        self.view.widget_font(widget)
    }
    fn widget_text_bounds(&self, widget: WidgetId) -> Option<(Rect, bool)> {
        self.view.widget_text_bounds(widget)
    }
    fn set_dispatch_allowance(&mut self, allowance: crate::dispatch_queue::DispatchAllowance) {
        self.dispatch_allowance = allowance;
    }
    fn take_queue_rejections(&mut self) -> usize {
        std::mem::take(&mut self.queue_rejections)
    }
    fn surface(&self) -> (Rect, Dpi) {
        (self.bounds, self.dpi)
    }

    fn set_surface(&mut self, bounds: Rect, dpi: Dpi) -> bool {
        if self.bounds == bounds && self.dpi == dpi {
            return false;
        }
        self.bounds = bounds;
        self.dpi = dpi;
        if !self.suspended {
            self.layout_current_view();
        }
        self.revision = self.revision.saturating_add(1);
        true
    }

    fn set_typography_scale(&mut self, scale: f32) -> bool {
        let scale = crate::render_protocol::normalize_typography_scale_per_mille(scale);
        if self.typography_scale_per_mille == scale {
            return false;
        }
        self.typography_scale_per_mille = scale;
        if !self.suspended {
            self.layout_current_view();
        }
        self.revision = self.revision.saturating_add(1);
        true
    }

    fn set_text_measurements(&mut self, measurements: Arc<ViewTextMeasurements>) -> bool {
        if self.text_measurements.as_ref() == measurements.as_ref() {
            return false;
        }
        self.text_measurements = measurements;
        if !self.suspended {
            self.layout_current_view();
        }
        true
    }

    fn suspend(&mut self) -> bool {
        if self.suspended {
            return false;
        }
        #[cfg(feature = "scroll")]
        self.view.save_scroll_positions(&mut self.suspended_scrolls);
        self.view = ViewNode::new(ViewNodeKind::Spacer);
        self.text_measurements = Arc::new(ViewTextMeasurements::default());
        self.suspended = true;
        self.revision = self.revision.saturating_add(1);
        true
    }

    fn resume(&mut self) -> LiveViewUpdate {
        if !self.suspended {
            return LiveViewUpdate {
                revision: self.revision,
                ..LiveViewUpdate::default()
            };
        }
        self.suspended = false;
        self.animation_epoch = std::time::Instant::now();
        self.rebuild_and_layout();
        self.revision = self.revision.saturating_add(1);
        LiveViewUpdate {
            redraw: true,
            work: self.work,
            revision: self.revision,
            ..LiveViewUpdate::default()
        }
    }

    fn is_suspended(&self) -> bool {
        self.suspended
    }

    fn refresh(&mut self) -> LiveViewUpdate {
        if self.suspended {
            return LiveViewUpdate {
                revision: self.revision,
                ..LiveViewUpdate::default()
            };
        }
        self.rebuild_and_layout();
        self.revision = self.revision.saturating_add(1);
        LiveViewUpdate {
            redraw: true,
            work: self.work,
            revision: self.revision,
            ..LiveViewUpdate::default()
        }
    }

    fn background_poll_interval_ms(&self) -> Option<u64> {
        (!self.suspended)
            .then(|| self.view.background_poll_interval_ms())
            .flatten()
    }

    fn draw_plan(&self) -> NativeDrawPlan {
        if self.suspended {
            return NativeDrawPlan::default();
        }
        let mut cx = ViewPaintCx::with_animation_elapsed(self.dpi, self.animation_epoch.elapsed());
        cx.set_typography_scale(self.typography_scale());
        self.view.paint(&mut cx);
        cx.into_plan()
    }

    fn interaction_plan(&self) -> ViewInteractionPlan {
        if self.suspended {
            ViewInteractionPlan::default()
        } else {
            self.view.interaction_plan()
        }
    }

    fn dispatch_event(&mut self, event: &ViewEvent) -> LiveViewUpdate {
        if self.suspended {
            return LiveViewUpdate {
                revision: self.revision,
                ..LiveViewUpdate::default()
            };
        }
        #[cfg(feature = "toast")]
        if let ViewEvent::ToastResponded { widget, toast, .. } = event {
            if self
                .view
                .widget_toast_state(*widget)
                .is_some_and(|(state, _)| state.toast == Some(*toast))
                && !self.dismissed_toasts.contains(&(*widget, *toast))
            {
                self.dismissed_toasts.push((*widget, *toast));
            }
        }
        let mut event_cx = ViewEventCx::new();
        self.view.event(&mut event_cx, event);
        let messages = event_cx.into_messages();
        let mut update = if messages.is_empty() {
            LiveViewUpdate::default()
        } else {
            let update = self.apply_messages(messages);
            if update.redraw {
                return update;
            }
            // Pure notifications have no retained visual state of their own.
            match event {
                #[cfg(feature = "button")]
                ViewEvent::Click { widget } if self.view.is_stateless_button_path(*widget) => {
                    return update
                }
                #[cfg(feature = "canvas")]
                ViewEvent::CanvasPointer { .. } | ViewEvent::CanvasHover { .. } => return update,
                #[cfg(feature = "native-window-events")]
                ViewEvent::NativeWindow { .. } => return update,
                #[cfg(feature = "window-chrome")]
                ViewEvent::WindowStateChanged { .. } => return update,
                #[cfg(feature = "shortcuts")]
                ViewEvent::Shortcut { .. } => return update,
                _ => {}
            }
            update
        };
        // Retained controls can mutate before update, even when the application
        // skips rebuilding (for example, a scroll notification used for logging).
        let retained_geometry_changed = match event {
            #[cfg(feature = "label")]
            ViewEvent::Click { widget } => self.view.widget_navigation_open(*widget).is_some(),
            #[cfg(feature = "scroll")]
            ViewEvent::ScrollBy { .. } | ViewEvent::ScrollToRatio { .. } => true,
            #[cfg(feature = "virtual-list")]
            ViewEvent::ItemsRepeaterScrollToRatio { .. } => true,
            #[cfg(feature = "tabs")]
            ViewEvent::TabSelected { .. } => true,
            _ => false,
        };
        if retained_geometry_changed {
            self.work = ViewWorkStats::default();
            self.layout_current_view();
            update.work = self.work;
        }
        self.revision = self.revision.saturating_add(1);
        update.redraw = true;
        update.revision = self.revision;
        update
    }

    fn dispatch_app_command(&mut self, command: &Command) -> LiveViewUpdate {
        let Some(message) = self
            .app_command_mapper
            .as_ref()
            .and_then(|mapper| mapper(command))
        else {
            return LiveViewUpdate {
                revision: self.revision,
                ..LiveViewUpdate::default()
            };
        };
        self.apply_messages(vec![message])
    }

    fn dispatch_app_effect(
        &mut self,
        request: AppEffectRequest,
        outcome: AppEffectOutcome,
    ) -> LiveViewUpdate {
        // The responder was written inside `update`, so its boxed message is
        // always this driver's `Msg`; a `None` result means the request had no
        // responder or the host produced a mismatched outcome kind.
        let Some(message) = request
            .respond(outcome)
            .and_then(|message| message.downcast::<Msg>().ok())
            .map(|message| *message)
        else {
            return LiveViewUpdate {
                revision: self.revision,
                ..LiveViewUpdate::default()
            };
        };
        // A suspended (hidden) view still applies the outcome to application
        // state; `apply_messages` reports `redraw: false` while suspended.
        self.apply_messages(vec![message])
    }

    fn widget_text_value(&self, widget: WidgetId) -> Option<String> {
        self.view.widget_text_value(widget).map(str::to_string)
    }

    #[cfg(feature = "text-input-core")]
    fn widget_editable_text_descriptor(
        &self,
        widget: WidgetId,
    ) -> Option<ViewEditableTextDescriptor> {
        self.view.widget_editable_text_descriptor(widget)
    }

    #[cfg(feature = "text-input-core")]
    fn widget_text_wrap(&self, widget: WidgetId) -> Option<crate::TextWrap> {
        self.view.widget_text_wrap(widget)
    }

    #[cfg(feature = "shortcuts")]
    fn has_shortcut(&self, accelerator: crate::ZsAccelerator) -> bool {
        self.view.shortcut_message(accelerator).is_some()
    }

    #[cfg(feature = "window-chrome")]
    fn window_drag_region_at(&self, point: crate::Point) -> bool {
        !self.suspended && self.view.window_drag_region_at(point)
    }

    #[cfg(feature = "canvas")]
    fn canvas_hover_region(&self, widget: WidgetId, point: crate::Point) -> Option<Option<u64>> {
        if self.suspended {
            None
        } else {
            self.view.canvas_hover_region(widget, point)
        }
    }

    #[cfg(feature = "textbox")]
    fn widget_text_submits(&self, widget: WidgetId) -> Option<bool> {
        self.view.widget_text_submits(widget)
    }

    #[cfg(feature = "password-box")]
    fn widget_password_value(&self, widget: WidgetId) -> Option<crate::ZsPassword> {
        self.view.widget_password_value(widget).cloned()
    }

    fn widget_checked_value(&self, widget: WidgetId) -> Option<bool> {
        self.view.widget_checked_value(widget)
    }

    #[cfg(feature = "radio")]
    fn widget_radio_is_tab_stop(&self, widget: WidgetId) -> Option<bool> {
        self.view.widget_radio_is_tab_stop(widget)
    }

    #[cfg(feature = "radio")]
    fn widget_radio_relative_widget(
        &self,
        widget: WidgetId,
        navigation: ViewStackDirection,
        offset: isize,
    ) -> Option<WidgetId> {
        self.view
            .widget_radio_relative_widget(widget, navigation, offset)
    }

    #[cfg(feature = "slider")]
    fn widget_slider_state(&self, widget: WidgetId) -> Option<(f32, SliderRange)> {
        self.view.widget_slider_state(widget)
    }

    #[cfg(feature = "number-box")]
    fn widget_number_box_accessibility_state(
        &self,
        widget: WidgetId,
    ) -> Option<(Option<f64>, ZsNumberRange)> {
        self.view.widget_number_box_accessibility_state(widget)
    }

    #[cfg(feature = "scroll")]
    fn widget_scrollbar_layout(&self, widget: WidgetId) -> Option<ZsScrollbarLayout> {
        self.view.widget_scrollbar_layout(widget)
    }

    #[cfg(feature = "combo")]
    fn widget_combo_state(&self, widget: WidgetId) -> Option<(Option<usize>, usize, bool)> {
        self.view.widget_combo_state(widget)
    }

    #[cfg(feature = "auto-suggest")]
    fn widget_auto_suggest_state(&self, widget: WidgetId) -> Option<crate::ZsAutoSuggestState> {
        self.view.widget_auto_suggest_state(widget)
    }

    #[cfg(feature = "tree")]
    fn widget_tree_view_state(&self, widget: WidgetId) -> Option<crate::ZsTreeViewState> {
        self.view.widget_tree_view_state(widget)
    }

    #[cfg(feature = "grid-view")]
    fn widget_grid_view_state(&self, widget: WidgetId) -> Option<crate::ZsGridViewState> {
        self.view.widget_grid_view_state(widget)
    }

    #[cfg(feature = "table")]
    fn widget_table_state(&self, widget: WidgetId) -> Option<crate::ZsTableViewState> {
        self.view.widget_table_state(widget)
    }

    #[cfg(feature = "dialog")]
    fn widget_content_dialog_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsContentDialogState, crate::ZsContentDialogSpec)> {
        self.view.widget_content_dialog_state(widget)
    }

    #[cfg(feature = "flyout")]
    fn widget_flyout_state(&self, widget: WidgetId) -> Option<crate::ZsFlyoutState> {
        self.view.widget_flyout_state(widget)
    }

    #[cfg(feature = "menu-flyout")]
    fn widget_menu_flyout_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsMenuFlyoutState, crate::MenuSpec)> {
        self.view.widget_menu_flyout_state(widget)
    }

    #[cfg(feature = "command-palette")]
    fn widget_command_palette_state(
        &self,
        widget: WidgetId,
    ) -> Option<crate::ZsCommandPaletteState> {
        self.view.widget_command_palette_state(widget)
    }

    #[cfg(feature = "toast")]
    fn widget_toast_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsToastState, crate::ZsToastSpec)> {
        self.view.widget_toast_state(widget)
    }

    #[cfg(feature = "teaching-tip")]
    fn widget_teaching_tip_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsTeachingTipState, crate::ZsTeachingTipSpec)> {
        self.view.widget_teaching_tip_state(widget)
    }

    #[cfg(feature = "info-bar")]
    fn widget_info_bar_state(
        &self,
        widget: WidgetId,
    ) -> Option<(crate::ZsInfoBarState, crate::ZsInfoBarSpec)> {
        self.view.widget_info_bar_state(widget)
    }

    #[cfg(feature = "breadcrumb")]
    fn widget_breadcrumb_state(&self, widget: WidgetId) -> Option<crate::ZsBreadcrumbState> {
        self.view.widget_breadcrumb_state(widget)
    }

    #[cfg(feature = "combo")]
    fn widget_combo_type_ahead_match(
        &self,
        widget: WidgetId,
        query: &str,
        start_after: Option<usize>,
    ) -> Option<usize> {
        self.view
            .widget_combo_type_ahead_match(widget, query, start_after)
    }

    #[cfg(feature = "date-picker")]
    fn widget_date_picker_state(&self, widget: WidgetId) -> Option<ZsDatePickerState> {
        self.view.widget_date_picker_state(widget)
    }

    #[cfg(feature = "time-picker")]
    fn widget_time_picker_state(&self, widget: WidgetId) -> Option<ZsTimePickerState> {
        self.view.widget_time_picker_state(widget)
    }

    #[cfg(feature = "color-picker")]
    fn widget_color_picker_state(&self, widget: WidgetId) -> Option<ZsColorPickerState> {
        self.view.widget_color_picker_state(widget)
    }

    #[cfg(feature = "tabs")]
    fn widget_tab_header_state(&self, widget: WidgetId) -> Option<ZsTabHeaderState> {
        self.view.widget_tab_header_state(widget)
    }

    #[cfg(all(test, feature = "tabs"))]
    fn widget_tab_view_state(&self, widget: WidgetId) -> Option<ZsTabViewState> {
        self.view.widget_tab_view_state(widget)
    }

    #[cfg(feature = "tabs")]
    fn widget_tab_cycle_target(
        &self,
        focused: WidgetId,
        offset: isize,
    ) -> Option<(WidgetId, ZsTabId)> {
        self.view.widget_tab_cycle_target(focused, offset)
    }

    #[cfg(feature = "list")]
    fn list_row_scroll_deltas(&self, widget: WidgetId) -> Vec<(WidgetId, Dp)> {
        self.view.list_row_scroll_deltas(widget)
    }
    #[cfg(feature = "list")]
    fn widget_list_relative_widget(
        &self,
        widget: WidgetId,
        offset: isize,
    ) -> Option<(WidgetId, usize)> {
        self.view.widget_list_relative_widget(widget, offset)
    }

    #[cfg(feature = "list")]
    fn widget_list_index(&self, widget: WidgetId) -> Option<usize> {
        self.view.widget_list_index(widget)
    }

    #[cfg(feature = "scroll")]
    fn widget_scroll_target(&self, widget: WidgetId) -> Option<WidgetId> {
        self.view.widget_scroll_target(widget)
    }

    fn revision(&self) -> u64 {
        self.revision
    }
}

pub fn live_view_runtime<State, Msg, ViewFn, UpdateFn>(
    state: State,
    view_fn: ViewFn,
    update_fn: UpdateFn,
    bounds: Rect,
    dpi: Dpi,
) -> SharedLiveViewRuntime
where
    State: Send + 'static,
    Msg: Clone + Send + 'static,
    ViewFn: Fn(&State) -> ViewNode<Msg> + Send + 'static,
    UpdateFn: Fn(&mut State, Msg, &mut AppCx) + Send + 'static,
{
    SharedLiveViewRuntime {
        inner: Arc::new(Mutex::new(Box::new(TypedLiveViewDriver::new(
            state, view_fn, update_fn, None, bounds, dpi,
        )))),
    }
}

pub fn live_view_runtime_with_app_commands<State, Msg, ViewFn, UpdateFn, CommandFn>(
    state: State,
    view_fn: ViewFn,
    update_fn: UpdateFn,
    command_fn: CommandFn,
    bounds: Rect,
    dpi: Dpi,
) -> SharedLiveViewRuntime
where
    State: Send + 'static,
    Msg: Clone + Send + 'static,
    ViewFn: Fn(&State) -> ViewNode<Msg> + Send + 'static,
    UpdateFn: Fn(&mut State, Msg, &mut AppCx) + Send + 'static,
    CommandFn: Fn(&Command) -> Option<Msg> + Send + 'static,
{
    SharedLiveViewRuntime {
        inner: Arc::new(Mutex::new(Box::new(TypedLiveViewDriver::new(
            state,
            view_fn,
            update_fn,
            Some(Box::new(command_fn)),
            bounds,
            dpi,
        )))),
    }
}
