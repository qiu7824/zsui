/// Work performed while preparing a retained View update.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ViewWorkStats {
    pub rebuilt_nodes: usize,
    pub reused_subtrees: usize,
    pub layout_nodes: usize,
    pub reused_layout_nodes: usize,
}

#[derive(Debug, Clone, Default)]
struct LayoutWork {
    visited: Arc<std::sync::atomic::AtomicUsize>,
    reused: Arc<std::sync::atomic::AtomicUsize>,
}
impl PartialEq for LayoutWork {
    fn eq(&self, other: &Self) -> bool {
        self.snapshot() == other.snapshot()
    }
}
impl LayoutWork {
    fn snapshot(&self) -> (usize, usize) {
        use std::sync::atomic::Ordering;
        (
            self.visited.load(Ordering::Relaxed),
            self.reused.load(Ordering::Relaxed),
        )
    }
    fn visit(&self) {
        self.visited
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    fn reuse(&self, count: usize) {
        self.reused
            .fetch_add(count, std::sync::atomic::Ordering::Relaxed);
    }
}

#[derive(Clone)]
struct MemoView<Msg> {
    recipe: Arc<dyn MemoRecipe<Msg>>,
    materialized: bool,
    layout: Option<MemoLayout>,
    intrinsic: MemoIntrinsic,
    inherited: Option<Arc<crate::Appearance>>,
    restore: Option<Box<ViewNode<Msg>>>,
}
impl<Msg> fmt::Debug for MemoView<Msg> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoView")
            .field("materialized", &self.materialized)
            .finish()
    }
}

trait MemoRecipe<Msg>: Send + Sync {
    fn dependencies(&self) -> &dyn std::any::Any;
    fn matches(&self, previous: &dyn std::any::Any) -> bool;
    fn build(&self) -> ViewNode<Msg>;
}

struct DependentView<D, F> {
    dependencies: D,
    build: F,
}

impl<Msg, D, F> MemoRecipe<Msg> for DependentView<D, F>
where
    D: Eq + Send + Sync + 'static,
    F: Fn(&D) -> ViewNode<Msg> + Send + Sync,
{
    fn dependencies(&self) -> &dyn std::any::Any {
        &self.dependencies
    }
    fn matches(&self, previous: &dyn std::any::Any) -> bool {
        previous.downcast_ref::<D>() == Some(&self.dependencies)
    }
    fn build(&self) -> ViewNode<Msg> {
        (self.build)(&self.dependencies)
    }
}
#[derive(Debug, Clone)]
struct MemoLayout {
    bounds: Rect,
    dpi: Dpi,
    scale: u16,
    style: ViewStyle,
    appearance: Option<Arc<crate::Appearance>>,
    measurements: Arc<ViewTextMeasurements>,
    node_count: usize,
    collected_nodes: bool,
    output: LayoutOutput,
}

/// Intrinsic queries can precede layout (for example while distributing a
/// row). Cache them too, so an unchanged subtree does not remeasure its leaves.
#[derive(Default)]
struct MemoIntrinsic(Mutex<Option<IntrinsicMeasurements>>);

impl Clone for MemoIntrinsic {
    fn clone(&self) -> Self {
        Self::default()
    }
}

struct IntrinsicMeasurements {
    dpi: Dpi,
    typography: f32,
    text: ViewTextMeasurements,
    style: ViewStyle,
    limits: [Option<Dp>; 2],
    appearance: Option<Arc<crate::Appearance>>,
    values: Vec<(IntrinsicQuery, i32)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum IntrinsicQuery {
    Width(WidthMeasurement),
    Height(i32, HeightMeasurement),
}

impl<Msg> ViewNode<Msg> {
    fn measure_memo(
        &self,
        query: IntrinsicQuery,
        dpi: Dpi,
        typography: f32,
        text: &ViewTextMeasurements,
        measure: impl FnOnce() -> i32,
    ) -> i32 {
        let Some(memo) = &self.memo else {
            return measure();
        };
        let limits = [self.metadata().max_width, self.metadata().max_height];
        let valid = |c: &IntrinsicMeasurements| {
            c.dpi == dpi
                && c.typography == typography
                && Arc::ptr_eq(&c.text.entries, &text.entries)
                && c.style == self.style
                && c.limits == limits
                && c.appearance.as_ref() == self.effective_appearance()
        };
        if let Some(value) = memo
            .intrinsic
            .0
            .lock()
            .unwrap()
            .as_ref()
            .filter(|c| valid(c))
            .and_then(|c| {
                c.values
                    .iter()
                    .find(|(key, _)| *key == query)
                    .map(|(_, v)| *v)
            })
        {
            return value;
        }
        // Leaf measurement may call application drawing code. Never hold
        // the cache lock across it or across a nested layout query.
        let result = measure();
        let mut slot = memo.intrinsic.0.lock().unwrap();
        if !slot.as_ref().is_some_and(valid) {
            *slot = Some(IntrinsicMeasurements {
                dpi,
                typography,
                text: text.clone(),
                style: self.style.clone(),
                limits,
                appearance: self.effective_appearance().cloned(),
                values: Vec::new(),
            });
        }
        let cache = slot.as_mut().unwrap();
        if cache.values.len() == 8 {
            cache.values.remove(0);
        }
        cache.values.push((query, result));
        result
    }
}

/// Lazily constructs a stable subtree only when its revision changes.
///
/// Every state dependency and captured callback dependency must participate in
/// `revision`. Changing bounds, DPI, typography or relevant measurements still
/// invalidates layout. A normal View remains the unconditional rebuild fallback.
pub fn memoized<Msg>(
    id: WidgetId,
    revision: u64,
    build: impl Fn() -> ViewNode<Msg> + Send + Sync + 'static,
) -> ViewNode<Msg> {
    #[derive(PartialEq, Eq)]
    struct Revision(u64);
    memoized_by(id, Revision(revision), move |_| build())
}

/// Retains a subtree while its explicit data dependencies compare equal.
/// Use an owned value or tuple containing every input to layout, paint and handlers.
/// Parent constraints, font measurements and explicit invalidations still apply.
pub fn memoized_by<Msg, D: Eq + Send + Sync + 'static>(
    id: WidgetId,
    dependencies: D,
    build: impl Fn(&D) -> ViewNode<Msg> + Send + Sync + 'static,
) -> ViewNode<Msg> {
    let mut node = column([]).id(id);
    node.memo = Some(Box::new(MemoView {
        recipe: Arc::new(DependentView {
            dependencies,
            build,
        }),
        materialized: false,
        layout: None,
        intrinsic: MemoIntrinsic::default(),
        inherited: None,
        restore: None,
    }));
    node
}

impl<Msg: Clone> ViewNode<Msg> {
    fn node_count(&self) -> usize {
        1 + self.children.iter().map(Self::node_count).sum::<usize>()
    }
    fn collect_memos(&mut self, into: &mut std::collections::BTreeMap<WidgetId, ViewNode<Msg>>) {
        if self.memo.is_some() {
            if let Some(id) = self.id {
                let old = std::mem::replace(self, ViewNode::new(ViewNodeKind::Spacer));
                into.entry(id).or_insert(old);
                return;
            }
        }
        for child in &mut self.children {
            child.collect_memos(into);
        }
    }
    fn resolve_memos(
        &mut self,
        previous: &mut std::collections::BTreeMap<WidgetId, ViewNode<Msg>>,
        invalidated: &BTreeSet<WidgetId>,
        stats: &mut ViewWorkStats,
    ) {
        if let Some(memo) = self.memo.as_mut() {
            if !memo.materialized {
                let mut old = self.id.and_then(|id| previous.remove(&id));
                let reuse = old.as_ref().is_some_and(|old| {
                    old.memo
                        .as_ref()
                        .is_some_and(|old| memo.recipe.matches(old.recipe.dependencies()))
                        && (invalidated.is_empty() || !old.contains_invalidated(invalidated))
                });
                if reuse {
                    let mut old = old.take().unwrap();
                    // Cached layout is usable only together with its retained geometry.
                    self.bounds = old.bounds;
                    self.layout_dpi = old.layout_dpi;
                    #[cfg(feature = "scroll")]
                    if self.style.overflow_y == ViewOverflow::Auto
                        && old.style.overflow_y == ViewOverflow::Auto
                    {
                        self.adaptive_scroll_offset_y = old.adaptive_scroll_offset_y;
                        self.resolved_scroll_content_height = old.resolved_scroll_content_height;
                    }
                    self.children = std::mem::take(&mut old.children);
                    #[cfg(feature = "list")]
                    if self.list_item_horizontal_inset != old.list_item_horizontal_inset {
                        let old_memo = old.memo.as_mut().unwrap();
                        old_memo.layout = None;
                        old_memo.intrinsic = MemoIntrinsic::default();
                    }
                    let old = old.memo.as_mut().unwrap();
                    memo.layout = old.layout.take();
                    memo.intrinsic = std::mem::take(&mut old.intrinsic);
                    memo.inherited = old.inherited.take();
                    stats.reused_subtrees += 1;
                    memo.materialized = true;
                    return;
                } else {
                    if let Some(old) = old.as_mut() {
                        for child in &mut old.children {
                            child.collect_memos(previous);
                        }
                    }
                    self.children = vec![memo.recipe.build()];
                    memo.restore = old.map(Box::new);
                    stats.rebuilt_nodes += 1;
                }
                memo.materialized = true;
            }
        } else {
            stats.rebuilt_nodes += 1;
        }
        for child in &mut self.children {
            child.resolve_memos(previous, invalidated, stats);
        }
    }
    fn prepare_lazy(&mut self) {
        self.resolve_memos(
            &mut std::collections::BTreeMap::new(),
            &BTreeSet::new(),
            &mut ViewWorkStats::default(),
        );
    }
    fn restore_memo_state(&mut self) {
        #[allow(unused_variables)]
        if let Some(previous) = self.memo.as_mut().and_then(|memo| memo.restore.take()) {
            #[cfg(feature = "scroll")]
            self.restore_adaptive_scroll_state(&previous);
            #[cfg(feature = "label")]
            self.restore_navigation_state(&previous);
            #[cfg(feature = "context-menu")]
            {
                let mut state = Vec::new();
                previous.collect_context_menu_states(&mut state);
                self.restore_context_menu_states(&state);
            }
        }
        for child in &mut self.children {
            child.restore_memo_state();
        }
    }
    fn subtree_targets_event(&self, event: &ViewEvent) -> bool {
        self.event_targets_self(event)
            || self
                .children
                .iter()
                .any(|child| child.subtree_targets_event(event))
    }
    fn invalidate_memo_for_event(&mut self, event: &ViewEvent) {
        if self.memo.is_none() {
            return;
        }
        #[cfg(feature = "button")]
        if let ViewEvent::Click { widget } = event {
            if self.is_stateless_button_path(*widget) {
                return;
            }
        }
        #[allow(unused_variables)]
        let global = false;
        #[cfg(any(
            feature = "flyout",
            feature = "menu-flyout",
            feature = "combo",
            feature = "date-picker",
            feature = "time-picker",
            feature = "color-picker",
            feature = "auto-suggest",
            feature = "breadcrumb"
        ))]
        let global = matches!(event, ViewEvent::DismissPopupOverlays { .. });
        if global || self.subtree_targets_event(event) {
            let memo = self.memo.as_mut().unwrap();
            memo.layout = None;
            memo.intrinsic = MemoIntrinsic::default();
        }
    }

    /// Clicking a plain button emits its message without mutating layout.
    /// Collection and popup ancestors can change local state on the same event.
    #[cfg(feature = "button")]
    fn is_stateless_button_path(&self, target: WidgetId) -> bool {
        match self.kind {
            ViewNodeKind::Button { .. } => self.id == Some(target),
            ViewNodeKind::Stack { .. } => self
                .children
                .iter()
                .any(|c| c.is_stateless_button_path(target)),
            #[cfg(feature = "grid")]
            ViewNodeKind::Grid { .. } | ViewNodeKind::ResponsiveGrid { .. } => self
                .children
                .iter()
                .any(|c| c.is_stateless_button_path(target)),
            _ => false,
        }
    }
    fn contains_invalidated(&self, ids: &BTreeSet<WidgetId>) -> bool {
        self.id.is_some_and(|id| ids.contains(&id))
            || self
                .children
                .iter()
                .any(|child| child.contains_invalidated(ids))
    }

    fn cached_memo_layout(&self, cx: &ViewLayoutCx) -> Option<&MemoLayout> {
        let cached = self.memo.as_ref()?.layout.as_ref()?;
        if self.bounds != Some(cx.bounds)
            || (cx.collect_nodes && !cached.collected_nodes)
            || cached.bounds != cx.bounds
            || cached.dpi != cx.dpi
            || cached.scale != cx.typography_scale_per_mille
            || cached.style != self.style
            || cached.appearance.as_ref() != self.effective_appearance()
        {
            return None;
        }
        if !Arc::ptr_eq(&cached.measurements, &cx.text_measurements) {
            // Native measurement revisions are infrequent. Consult the retained
            // scene on demand instead of owning every painted string twice.
            let mut paint = ViewPaintCx::new(cx.dpi);
            self.paint(&mut paint);
            for command in paint.into_plan().commands {
                let NativeDrawCommand::Text(text) = command else {
                    continue;
                };
                for width in [0, text.bounds.width] {
                    if cached
                        .measurements
                        .with_font(text.font.clone())
                        .measure(&text.text, text.style, width)
                        != cx
                            .text_measurements
                            .with_font(text.font.clone())
                            .measure(&text.text, text.style, width)
                    {
                        return None;
                    }
                }
            }
        }
        Some(cached)
    }
    fn store_memo_layout(&mut self, cx: &ViewLayoutCx, output: &LayoutOutput) {
        if self.memo.is_none() {
            return;
        }
        let node_count = self.node_count();
        let appearance = self.effective_appearance().cloned();
        self.memo.as_mut().unwrap().layout = Some(MemoLayout {
            bounds: cx.bounds,
            dpi: cx.dpi,
            scale: cx.typography_scale_per_mille,
            style: self.style,
            appearance,
            measurements: cx.text_measurements.clone(),
            node_count,
            collected_nodes: cx.collect_nodes,
            output: output.clone(),
        });
    }
}
