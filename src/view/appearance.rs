#[cfg(feature = "button")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ButtonFace {
    #[default]
    Label,
    Content,
    UnstyledContent,
}

#[cfg(feature = "button")]
impl ZsButtonPresentation {
    fn has_visible_label(self) -> bool {
        matches!(
            self,
            Self::Standard
                | Self::Primary
                | Self::Toolbar {
                    show_label: true,
                    ..
                }
        )
    }
}

#[derive(Debug, Clone, Default)]
struct ViewMetadata {
    #[cfg(feature = "list")]
    list_item_content: bool,
    #[cfg(feature = "list")]
    selection_border: Option<ThemeColorToken>,
    #[cfg(feature = "button")]
    button_face: ButtonFace,
    // Only text buttons with an icon source need a retained label advance.
    #[cfg(all(feature = "button", feature = "static-icons"))]
    button_label_width: i32,
    #[cfg(feature = "button")]
    pressed_scale: Option<u16>,
    max_width: Option<Dp>,
    max_height: Option<Dp>,
    #[cfg(feature = "static-icons")]
    icon_source: Option<crate::IconSource>,
    #[cfg(feature = "tooltip")]
    tooltip: Option<crate::ZsTooltipSpec>,
    #[cfg(feature = "accessibility")]
    accessibility: Option<crate::ZsAccessibilitySpec>,
    theme: Option<crate::AppTheme>,
    appearance: Option<Arc<crate::Appearance>>,
    effective: Option<Arc<crate::Appearance>>,
    state: crate::ControlState,
}
impl ViewMetadata {
    const EMPTY: Self = Self {
        #[cfg(feature = "list")]
        list_item_content: false,
        #[cfg(feature = "list")]
        selection_border: None,
        #[cfg(feature = "button")]
        button_face: ButtonFace::Label,
        #[cfg(all(feature = "button", feature = "static-icons"))]
        button_label_width: 0,
        #[cfg(feature = "button")]
        pressed_scale: None,
        max_width: None,
        max_height: None,
        #[cfg(feature = "static-icons")]
        icon_source: None,
        #[cfg(feature = "tooltip")]
        tooltip: None,
        #[cfg(feature = "accessibility")]
        accessibility: None,
        theme: None,
        appearance: None,
        effective: None,
        state: crate::ControlState {
            hover: false,
            pressed: false,
            selected: false,
            focus_visible: false,
            disabled: false,
            invalid: false,
        },
    };
}
impl<Msg> ViewNode<Msg> {
    /// A decorative subtree cannot silently hide an editor, nested action,
    /// native child or another independent interaction. Check before mounting.
    #[cfg(any(feature = "button", feature = "list"))]
    pub(crate) fn is_decorative_content(&self, allow_row_label: bool) -> bool {
        if self.memo.is_some() {
            return false;
        }
        #[cfg(feature = "accessibility")]
        if !allow_row_label && self.metadata().accessibility.is_some() {
            return false;
        }
        #[cfg(not(feature = "accessibility"))]
        let _ = allow_row_label;
        #[cfg(feature = "scroll")]
        if self.style.overflow_y == ViewOverflow::Auto {
            return false;
        }
        #[cfg(feature = "tooltip")]
        if self.metadata().tooltip.is_some() {
            return false;
        }
        #[cfg(feature = "native-host")]
        if self.native_host.is_some() {
            return false;
        }
        #[cfg(feature = "native-window-events")]
        if self.native_window_handler.is_some() {
            return false;
        }
        #[cfg(feature = "windows-shell")]
        if self.file_drop_handler.is_some() {
            return false;
        }
        #[cfg(feature = "window-chrome")]
        if self.window_drag_region || self.window_state_message.is_some() {
            return false;
        }
        #[cfg(feature = "shortcuts")]
        if !self.shortcuts.is_empty() {
            return false;
        }
        match &self.kind {
            ViewNodeKind::Stack { .. } | ViewNodeKind::Spacer => {}
            #[cfg(feature = "grid")]
            ViewNodeKind::Grid { .. } | ViewNodeKind::ResponsiveGrid { .. } => {}
            #[cfg(feature = "label")]
            ViewNodeKind::Text { .. } => {}
            #[cfg(feature = "icon")]
            ViewNodeKind::Icon { .. } => {}
            #[cfg(feature = "image-preview")]
            ViewNodeKind::ImagePreview { .. } => {}
            #[cfg(feature = "canvas")]
            ViewNodeKind::Canvas {
                on_click: None,
                on_hover: None,
                on_pointer: None,
                ..
            } => {}
            _ => return false,
        }
        self.children
            .iter()
            .all(|child| child.is_decorative_content(false))
    }

    #[cfg(feature = "list")]
    pub(crate) fn with_list_item_content(mut self) -> Self {
        self.metadata_mut().list_item_content = true;
        #[cfg(feature = "accessibility")]
        if self
            .metadata()
            .accessibility
            .as_ref()
            .is_some_and(|spec| spec.label.is_none())
        {
            let name = self.accessibility_text_summary();
            if let Some(spec) = self.metadata_mut().accessibility.as_mut() {
                spec.label = name;
            }
        }
        self
    }

    #[cfg(all(feature = "ui-document-runtime", feature = "list"))]
    pub(crate) fn with_selection_border(mut self, color: ThemeColorToken) -> Self {
        self.metadata_mut().selection_border = Some(color);
        self
    }
    #[cfg(feature = "button")]
    pub(crate) fn with_button_content(mut self, content: ViewNode<Msg>) -> Self {
        self.style.min_height = self.style.height.take();
        self.metadata_mut().button_face = ButtonFace::Content;
        self.children.push(content);
        self
    }

    #[cfg(feature = "button")]
    pub(crate) fn without_button_chrome(mut self) -> Self {
        self.metadata_mut().button_face = ButtonFace::UnstyledContent;
        // Only the decorative subtree and explicit constraints determine size.
        self.style.min_width = None;
        self.style.min_height = None;
        self.typography_scaled_height = false;
        self
    }

    #[cfg(feature = "button")]
    fn has_button_content(&self) -> bool {
        self.metadata().button_face != ButtonFace::Label
    }

    #[cfg(feature = "button")]
    pub(crate) fn with_pressed_scale(mut self, per_mille: u16) -> Self {
        self.metadata_mut().pressed_scale = Some(per_mille);
        self
    }
    fn paints_own_surface(&self) -> bool {
        match self.kind {
            #[cfg(feature = "button")]
            ViewNodeKind::Button { presentation, .. } => {
                !matches!(presentation, ZsButtonPresentation::Toolbar { .. })
            }
            #[cfg(feature = "textbox")]
            ViewNodeKind::Textbox { .. } => true,
            #[cfg(feature = "password-box")]
            ViewNodeKind::PasswordBox { .. } => true,
            #[cfg(feature = "number-box")]
            ViewNodeKind::NumberBox { .. } => true,
            #[cfg(feature = "combo")]
            ViewNodeKind::ComboBox { .. } => true,
            #[cfg(feature = "auto-suggest")]
            ViewNodeKind::AutoSuggestBox { .. } => true,
            _ => false,
        }
    }
    /// Sets artwork size. Icon-only buttons keep their hit slot, while a
    /// leading icon participates in the button's natural content size.
    pub fn glyph_size(mut self, size: Dp) -> Self {
        let mut style = self
            .metadata()
            .appearance
            .as_ref()
            .map(|style| (**style).clone())
            .unwrap_or_default();
        style.icon_size = Some(crate::ZsFontSize::from_dip(size.0));
        self.metadata_mut().appearance = Some(Arc::new(style));
        self
    }
    /// Assigns an application vector or semantic icon to a standard icon/button.
    #[cfg(feature = "static-icons")]
    pub fn icon_source(mut self, source: impl Into<crate::IconSource>) -> Self {
        let source = source.into();
        let symbol = match &source {
            crate::IconSource::Semantic(icon) => *icon,
            crate::IconSource::Vector(_) => crate::ZsIcon::Error,
        };
        match &mut self.kind {
            ViewNodeKind::Icon { icon, .. } => *icon = symbol,
            #[cfg(feature = "button")]
            ViewNodeKind::Button { presentation, .. } => match presentation {
                ZsButtonPresentation::Icon { icon }
                | ZsButtonPresentation::Toolbar { icon, .. }
                | ZsButtonPresentation::NavigationItem { icon, .. } => *icon = symbol,
                _ => {}
            },
            _ => {}
        }
        self.metadata_mut().icon_source = Some(source);
        self
    }
    #[cfg(feature = "button")]
    fn button_art_size_px(&self, dpi: Dpi) -> i32 {
        let platform = self.resolved_platform_style();
        self.effective_appearance()
            .and_then(|style| style.icon_size)
            .map(|size| Dp::new(size.dip()))
            .unwrap_or_else(|| {
                #[cfg(feature = "icon")]
                if let Some(role) = self.icon_role {
                    return role.logical_size(platform);
                }
                let profile =
                    crate::platform_component_profile::PlatformButtonProfile::for_platform(
                        platform,
                    );
                match self.kind {
                    ViewNodeKind::Button {
                        presentation: ZsButtonPresentation::Toolbar { .. },
                        ..
                    } => ZsToolbarMetrics::for_platform(platform).icon_size,
                    ViewNodeKind::Button {
                        presentation: ZsButtonPresentation::Icon { .. },
                        ..
                    } => profile.icon_only_size,
                    _ => profile.leading_icon_size,
                }
            })
            .to_px(dpi)
            .round_i32()
            .max(1)
    }
    #[cfg(feature = "button")]
    fn button_leading_icon(&self) -> Option<crate::ZsIcon> {
        if let ViewNodeKind::Button {
            presentation:
                ZsButtonPresentation::Toolbar {
                    icon,
                    show_label: true,
                },
            ..
        } = self.kind
        {
            return Some(icon);
        }
        #[cfg(feature = "static-icons")]
        if let Some(source) = &self.metadata().icon_source {
            return Some(match source {
                crate::IconSource::Semantic(icon) => *icon,
                crate::IconSource::Vector(_) => crate::ZsIcon::Error,
            });
        }
        None
    }

    #[cfg(feature = "button")]
    fn button_label_gap_px(&self, label: &str, dpi: Dpi) -> i32 {
        if label.is_empty() {
            return 0;
        }
        self.resolved_gap()
            .unwrap_or_else(|| {
                let platform = self.resolved_platform_style();
                if matches!(
                    self.kind,
                    ViewNodeKind::Button {
                        presentation: ZsButtonPresentation::Toolbar { .. },
                        ..
                    }
                ) {
                    ZsToolbarMetrics::for_platform(platform).content_gap
                } else {
                    crate::platform_component_profile::PlatformButtonProfile::for_platform(platform)
                        .leading_icon_gap
                }
            })
            .to_px(dpi)
            .round_i32()
            .max(0)
    }

    #[cfg(feature = "button")]
    fn button_label_style(
        &self,
        presentation: ZsButtonPresentation,
        enabled: bool,
    ) -> SemanticTextStyle {
        let mut style = if matches!(presentation, ZsButtonPresentation::Toolbar { .. }) {
            SemanticTextStyle::for_role(
                ZsToolbarMetrics::for_platform(self.resolved_platform_style()).label_role,
            )
        } else {
            let mut style = SemanticTextStyle::for_role(TextRole::Button);
            if self.button_leading_icon().is_none() {
                style.horizontal_align = crate::HorizontalAlign::Center;
            }
            style
        };
        if !enabled {
            style.color = ColorRole::DisabledText;
        } else if presentation == ZsButtonPresentation::Primary {
            style.color = ColorRole::AccentText;
        }
        style
    }

    // Use the same measurement as intrinsic layout. Retain just one scalar
    // in the existing icon metadata, including on a root or stretched button.
    #[cfg(all(feature = "button", feature = "static-icons"))]
    fn layout_button_label(&mut self, cx: &ViewLayoutCx) {
        let ViewNodeKind::Button {
            label,
            presentation,
            enabled,
            ..
        } = &self.kind
        else {
            return;
        };
        if !matches!(
            presentation,
            ZsButtonPresentation::Standard | ZsButtonPresentation::Primary
        ) || self.has_button_content()
            || self.metadata().icon_source.is_none()
        {
            return;
        }
        let width = measured_text_natural_width_px(
            label,
            self.button_label_style(*presentation, *enabled),
            cx.dpi,
            cx.typography_scale(),
            &cx.text_measurements.with_font(self.effective_font()),
        );
        self.metadata_mut().button_label_width = width;
    }

    #[cfg(feature = "button")]
    fn paint_button_icon(
        &self,
        cx: &mut ViewPaintCx,
        bounds: Rect,
        icon: crate::ZsIcon,
        enabled: bool,
    ) {
        let side = self
            .button_art_size_px(cx.dpi)
            .min(bounds.width.min(bounds.height).max(1));
        cx.draw(NativeDrawCommand::Icon(
            crate::NativeDrawIconCommand::new(
                icon,
                Rect {
                    x: bounds
                        .x
                        .saturating_add(bounds.width.saturating_sub(side) / 2),
                    y: bounds
                        .y
                        .saturating_add(bounds.height.saturating_sub(side) / 2),
                    width: side,
                    height: side,
                },
                crate::NativeIconColorMode::ThemeAware,
            )
            .with_color(if enabled {
                ColorRole::PrimaryText
            } else {
                ColorRole::DisabledText
            }),
        ));
    }

    #[cfg(feature = "button")]
    fn paint_button_label(
        &self,
        cx: &mut ViewPaintCx,
        bounds: Rect,
        label: &str,
        style: SemanticTextStyle,
    ) {
        if self.has_button_content() {
            return;
        }
        let mut content = inset_bounds(bounds, self.resolved_padding(), cx.dpi);
        if let Some(icon) = self.button_leading_icon() {
            let side = self
                .button_art_size_px(cx.dpi)
                .min(content.width.min(content.height).max(0));
            let offset = side
                .saturating_add(self.button_label_gap_px(label, cx.dpi))
                .min(content.width);
            #[cfg(feature = "static-icons")]
            if matches!(
                self.kind,
                ViewNodeKind::Button {
                    presentation: ZsButtonPresentation::Standard | ZsButtonPresentation::Primary,
                    ..
                }
            ) {
                let group_width = offset
                    .saturating_add(self.metadata().button_label_width)
                    .min(content.width);
                content.x = content.x.saturating_add((content.width - group_width) / 2);
                content.width = group_width;
            }
            let slack = (content.height - side).max(0);
            let offset_y = if label.is_empty() {
                slack / 2
            } else {
                let profile =
                    crate::platform_component_profile::PlatformButtonProfile::for_platform(
                        self.resolved_platform_style(),
                    );
                // Round once at the final physical position. Large artwork
                // must never cross even an asymmetric content inset.
                let adjustment = profile.leading_icon_offset_y.to_px(cx.dpi).0;
                ((slack as f32 * 0.5 + adjustment).round() as i32).clamp(0, slack)
            };
            let icon_bounds = Rect {
                x: content.x,
                y: content.y.saturating_add(offset_y),
                width: side,
                height: side,
            };
            cx.draw(NativeDrawCommand::Icon(
                crate::NativeDrawIconCommand::new(
                    icon,
                    icon_bounds,
                    crate::NativeIconColorMode::ThemeAware,
                )
                .with_color(style.color),
            ));
            content.x = content.x.saturating_add(offset);
            content.width -= offset;
            if label.is_empty() {
                return;
            }
        }
        cx.draw(NativeDrawCommand::Text(NativeDrawTextCommand::new(
            label, content, style,
        )));
    }
    fn metadata(&self) -> &ViewMetadata {
        self.metadata.as_deref().unwrap_or(&ViewMetadata::EMPTY)
    }
    fn metadata_mut(&mut self) -> &mut ViewMetadata {
        self.metadata
            .get_or_insert_with(|| Box::new(ViewMetadata::default()))
    }
    /// Assigns a shared theme to this subtree while preserving native behavior.
    pub fn theme(mut self, theme: crate::AppTheme) -> Self {
        self.metadata_mut().theme = Some(theme);
        self
    }
    /// Overrides this element's appearance, after inherited theme values.
    pub fn appearance(mut self, appearance: crate::Appearance) -> Self {
        self.metadata_mut().appearance = Some(Arc::new(appearance));
        self
    }
    /// Assigns typography to this element and its descendants.
    pub fn font(mut self, font: crate::FontSpec) -> Self {
        let mut appearance = self
            .metadata()
            .theme
            .as_ref()
            .map(|theme| (*theme.0).clone())
            .unwrap_or_default();
        appearance.font = font;
        self.metadata_mut().theme = Some(crate::AppTheme::new(appearance));
        self
    }
    /// Adds application state without replacing native focus, press or hover.
    pub fn visual_state(mut self, state: crate::ControlState) -> Self {
        self.metadata_mut().state = state;
        self
    }
    /// Marks validation failure for the invalid appearance state.
    pub fn invalid(mut self, invalid: bool) -> Self {
        self.metadata_mut().state.invalid = invalid;
        self
    }
    fn effective_appearance(&self) -> Option<&Arc<crate::Appearance>> {
        self.metadata().effective.as_ref()
    }
    fn effective_font(&self) -> Option<Arc<crate::FontSpec>> {
        self.effective_appearance()
            .filter(|style| style.font != crate::FontSpec::default())
            .map(|style| Arc::new(style.font.clone()))
    }
    fn resolved_padding(&self) -> Option<[Dp; 4]> {
        let padding = self.style.resolved_padding().or_else(|| {
            self.effective_appearance()
                .and_then(|style| style.padding)
                .map(|sides| sides.map(|side| Dp::new(side.dip())))
        });
        #[cfg(feature = "button")]
        if padding.is_none() && self.metadata().button_face != ButtonFace::UnstyledContent {
            if let ViewNodeKind::Button { presentation, .. } = self.kind {
                let metrics =
                    crate::ZsBaseControlMetrics::for_platform(self.resolved_platform_style());
                let (top, bottom) = match presentation {
                    ZsButtonPresentation::Standard | ZsButtonPresentation::Primary => {
                        (metrics.button_padding_top, metrics.button_padding_bottom)
                    }
                    ZsButtonPresentation::Toolbar {
                        show_label: true, ..
                    } => (Dp::new(0.0), Dp::new(0.0)),
                    _ => return None,
                };
                return Some([
                    metrics.button_padding_left,
                    top,
                    metrics.button_padding_right,
                    bottom,
                ]);
            }
        }
        padding
    }
    fn padding_extent_px(&self, dpi: Dpi, vertical: bool) -> i32 {
        let sides = self.resolved_padding().unwrap_or([Dp::new(0.0); 4]);
        let axis = usize::from(vertical);
        sides[axis]
            .to_px(dpi)
            .round_i32()
            .max(0)
            .saturating_add(sides[axis + 2].to_px(dpi).round_i32().max(0))
    }
    fn intrinsic_horizontal_padding_px(&self, dpi: Dpi) -> i32 {
        let padding = self.padding_extent_px(dpi, false);
        #[cfg(feature = "list")]
        if let Some(inset) = self.list_item_horizontal_inset {
            // Layout insets a row's children; plain labels apply it at paint.
            #[cfg(feature = "label")]
            let label = matches!(self.kind, ViewNodeKind::Text { .. });
            #[cfg(not(feature = "label"))]
            let label = false;
            if label || !self.children.is_empty() {
                return padding
                    .saturating_add(inset.to_px(dpi).round_i32().max(0).saturating_mul(2));
            }
        }
        padding
    }
    fn resolved_gap(&self) -> Option<Dp> {
        self.style.gap.or_else(|| {
            self.effective_appearance()
                .and_then(|style| style.gap)
                .map(|gap| Dp::new(gap.dip()))
        })
    }
    fn native_height_px(&self, value: Dp, dpi: Dpi, scale: f32) -> i32 {
        if !self.typography_scaled_height {
            return value.to_px(dpi).round_i32().max(0);
        }
        let mut height = value.0 * scale;
        let mut minimum_height = 0;
        if let Some(appearance) = self.effective_appearance() {
            let role = crate::TextRole::Body;
            #[cfg(feature = "label")]
            let role = if let ViewNodeKind::Text { style, .. } = &self.kind {
                style.role
            } else {
                role
            };
            let metrics = role.metrics_for(crate::ZsTypographyPlatformStyle::current());
            let (_, line) = appearance
                .font
                .resolved_metrics(metrics.size * scale, metrics.line_height * scale);
            if appearance.font.size.is_some() || appearance.font.line_height.is_some() {
                height = (height - metrics.line_height * scale).max(0.0) + line;
            }
            let is_label = matches!(&self.kind, ViewNodeKind::Spacer);
            #[cfg(feature = "label")]
            let is_label = is_label || matches!(&self.kind, ViewNodeKind::Text { .. });
            if !is_label {
                let density = match appearance.density {
                    Some(crate::ControlDensity::Compact) => 0.875,
                    Some(crate::ControlDensity::Touch) => 1.375,
                    _ => 1.0,
                };
                height = height.min(line) + (height - line).max(0.0) * density;
            }
            if appearance.font.size.is_some()
                || appearance.font.line_height.is_some()
                || appearance.density.is_some()
            {
                let padding = if self.resolved_padding().is_some() {
                    self.padding_extent_px(dpi, true)
                } else {
                    #[allow(unused_variables)]
                    let base = crate::ZsBaseControlMetrics::for_platform(
                        crate::ZsBaseControlPlatformStyle::current(),
                    );
                    let (top, bottom) = match self.kind {
                        #[cfg(feature = "button")]
                        ViewNodeKind::Button { .. } => {
                            (base.button_padding_top, base.button_padding_bottom)
                        }
                        #[cfg(feature = "textbox")]
                        ViewNodeKind::Textbox { .. } => {
                            (base.text_input_padding_top, base.text_input_padding_bottom)
                        }
                        #[cfg(feature = "password-box")]
                        ViewNodeKind::PasswordBox { .. } => {
                            (base.text_input_padding_top, base.text_input_padding_bottom)
                        }
                        #[cfg(feature = "number-box")]
                        ViewNodeKind::NumberBox { .. } => {
                            (base.text_input_padding_top, base.text_input_padding_bottom)
                        }
                        #[cfg(feature = "combo")]
                        ViewNodeKind::ComboBox { .. } => {
                            (base.text_input_padding_top, base.text_input_padding_bottom)
                        }
                        #[cfg(feature = "auto-suggest")]
                        ViewNodeKind::AutoSuggestBox { .. } => {
                            (base.text_input_padding_top, base.text_input_padding_bottom)
                        }
                        _ => (Dp::new(0.0), Dp::new(0.0)),
                    };
                    top.to_px(dpi)
                        .round_i32()
                        .max(0)
                        .saturating_add(bottom.to_px(dpi).round_i32().max(0))
                };
                minimum_height = Dp::new(line)
                    .to_px(dpi)
                    .round_i32()
                    .max(1)
                    .saturating_add(padding);
            }
        }
        Dp::new(height).to_px(dpi).round_i32().max(minimum_height)
    }
    pub(crate) fn widget_font(&self, widget: WidgetId) -> Option<Arc<crate::FontSpec>> {
        if self.id == Some(widget) {
            return self.effective_font();
        }
        self.children
            .iter()
            .find_map(|child| child.widget_font(widget))
    }
    pub(crate) fn widget_text_bounds(&self, widget: WidgetId) -> Option<(Rect, bool)> {
        #[cfg(feature = "textbox")]
        if self.id == Some(widget) {
            if let (Some(bounds), ViewNodeKind::Textbox { multiline, .. }) =
                (self.bounds, &self.kind)
            {
                // The platform preset may have asymmetric insets even when
                // the application has supplied neither padding nor a font.
                return Some((
                    text_input_content_bounds(bounds, self.resolved_padding(), self.layout_dpi),
                    *multiline,
                ));
            }
        }
        self.children
            .iter()
            .find_map(|child| child.widget_text_bounds(widget))
    }
    fn resolve_appearance_tree(&mut self, parent: Option<&Arc<crate::Appearance>>) {
        let inherited = match (&self.metadata().theme, parent) {
            (Some(theme), Some(parent)) => Some(Arc::new(parent.cascade(&theme.0))),
            (Some(theme), None) => Some(theme.0.clone()),
            (None, parent) => parent.cloned(),
        };
        let effective = match (&self.metadata().appearance, &inherited) {
            (Some(local), Some(parent)) => Some(Arc::new(parent.cascade(local))),
            (Some(local), None) => Some(local.clone()),
            (None, parent) => parent.clone(),
        };
        if let Some(memo) = self.memo.as_mut() {
            if memo.inherited != inherited {
                memo.layout = None;
                memo.intrinsic = MemoIntrinsic::default();
                memo.inherited = inherited.clone();
            }
        }
        if self.metadata().effective != effective {
            self.metadata_mut().effective = effective;
        }
        for child in &mut self.children {
            child.resolve_appearance_tree(inherited.as_ref());
        }
    }
    fn appearance_state(&self) -> crate::ControlState {
        #[allow(unused_mut)]
        let mut state = self.metadata().state;
        match &self.kind {
            #[cfg(feature = "button")]
            ViewNodeKind::Button { enabled, .. } => state.disabled |= !*enabled,
            #[cfg(feature = "toggle-button")]
            ViewNodeKind::ToggleButton { checked, .. } => state.selected |= *checked,
            #[cfg(feature = "checkbox")]
            ViewNodeKind::Checkbox { checked, .. } => state.selected |= *checked,
            #[cfg(feature = "toggle")]
            ViewNodeKind::Toggle { checked, .. } => state.selected |= *checked,
            _ => {}
        }
        state
    }
}

impl ViewPaintCx {
    fn begin_appearance<Msg>(&mut self, node: &ViewNode<Msg>) {
        let mut appearance = node.effective_appearance().cloned();
        #[cfg(feature = "button")]
        if node.metadata().pressed_scale.is_some() && appearance.is_none() {
            appearance = Some(Arc::new(crate::Appearance::default()));
        }
        if node.style.background.is_some()
            || node.style.border.is_some()
            || node.style.radius.is_some()
        {
            let mut local = appearance
                .as_ref()
                .map(|style| (**style).clone())
                .unwrap_or_default();
            local.states.normal.background_role = node
                .style
                .background
                .map(color_role_for_token)
                .or(local.states.normal.background_role);
            local.states.normal.border_role = node
                .style
                .border
                .map(color_role_for_token)
                .or(local.states.normal.border_role);
            local.states.normal.radius = node
                .style
                .radius
                .map(|value| crate::ZsFontSize::from_dip(value.0))
                .or(local.states.normal.radius);
            appearance = Some(Arc::new(local));
        }
        #[cfg(feature = "static-icons")]
        let appearance = appearance.or_else(|| {
            node.metadata()
                .icon_source
                .as_ref()
                .map(|_| Arc::new(crate::Appearance::default()))
        });
        let record = if let (Some(appearance), Some(bounds)) = (appearance, node.bounds) {
            #[allow(unused_mut)]
            let mut fixed_icon_slots = true;
            #[cfg(feature = "icon")]
            if matches!(node.kind, ViewNodeKind::Icon { .. }) {
                fixed_icon_slots = false;
            }
            let index = self.plan.appearance.len();
            self.plan
                .appearance
                .push(crate::appearance::PaintAppearance {
                    widget: node.id,
                    bounds,
                    fixed_icon_slots,
                    #[cfg(feature = "button")]
                    press_transform: node
                        .metadata()
                        .pressed_scale
                        .map(|scale| (scale, self.plan.commands.len()..self.plan.commands.len())),
                    style: appearance.clone(),
                    state: node.appearance_state(),
                    commands: Vec::new(),
                    #[cfg(feature = "static-icons")]
                    icon_source: node.metadata().icon_source.clone(),
                });
            Some(index)
        } else {
            None
        };
        self.appearance_stack.push(record);
    }
    fn end_appearance(&mut self) {
        let _record = self.appearance_stack.pop().flatten();
        #[cfg(feature = "button")]
        if let Some((_, range)) =
            _record.and_then(|index| self.plan.appearance[index].press_transform.as_mut())
        {
            range.end = self.plan.commands.len();
        }
    }

    #[cfg(feature = "tabs")]
    fn custom_tabs<Msg>(
        &mut self,
        node: &ViewNode<Msg>,
        plan: &crate::ZsTabViewRenderPlan,
        tabs: &[crate::ZsTabSpec],
    ) -> bool {
        let Some(appearance) = node
            .effective_appearance()
            .filter(|style| {
                style
                    .tabs
                    .is_some_and(|tabs| tabs != crate::TabAppearance::Platform)
            })
            .cloned()
        else {
            return false;
        };
        let mode = appearance.tabs.unwrap();
        self.draw(NativeDrawCommand::PushClip {
            rect: plan.strip_bounds,
        });
        for (header, tab) in plan.headers.iter().zip(tabs) {
            let widget = node.id.map(|owner| tab.id.header_widget_id(owner));
            let index = self.plan.appearance.len();
            let state = crate::ControlState {
                selected: header.selected,
                ..node.appearance_state()
            };
            self.plan
                .appearance
                .push(crate::appearance::PaintAppearance {
                    widget,
                    bounds: header.bounds,
                    fixed_icon_slots: true,
                    #[cfg(feature = "button")]
                    press_transform: None,
                    style: appearance.clone(),
                    state,
                    commands: Vec::new(),
                    #[cfg(feature = "static-icons")]
                    icon_source: None,
                });
            self.appearance_stack.push(Some(index));
            let filled = header.selected && mode != crate::TabAppearance::Underline;
            let fill = if filled {
                NativeDrawFill::Role(ColorRole::Accent)
            } else if mode == crate::TabAppearance::Segmented {
                NativeDrawFill::Role(ColorRole::Control)
            } else {
                NativeDrawFill::RoleWithAlpha {
                    role: ColorRole::Control,
                    alpha: 0,
                }
            };
            let radius = match mode {
                crate::TabAppearance::Pill => header.bounds.height / 2,
                crate::TabAppearance::Filled => Dp::new(4.0).to_px(self.dpi).round_i32(),
                _ => 0,
            };
            self.draw(NativeDrawCommand::RoundRect {
                rect: header.bounds,
                fill,
                stroke: None,
                radius,
            });
            if header.selected && mode == crate::TabAppearance::Underline {
                let thickness = Dp::new(2.0).to_px(self.dpi).round_i32().max(1);
                self.draw(NativeDrawCommand::FillRect {
                    rect: Rect {
                        x: header.bounds.x,
                        y: header.bounds.y + header.bounds.height - thickness,
                        width: header.bounds.width,
                        height: thickness,
                    },
                    fill: NativeDrawFill::Role(ColorRole::Accent),
                });
            }
            let role = if filled {
                ColorRole::AccentText
            } else {
                ColorRole::PrimaryText
            };
            if let (Some(icon), Some(bounds)) = (tab.icon, header.icon_bounds) {
                self.draw(NativeDrawCommand::Icon(
                    crate::NativeDrawIconCommand::new(
                        icon,
                        bounds,
                        crate::NativeIconColorMode::ThemeAware,
                    )
                    .with_color(role),
                ));
            }
            let mut style = crate::SemanticTextStyle::for_role(crate::TextRole::Button);
            style.color = role;
            style.horizontal_align = crate::HorizontalAlign::Center;
            self.draw(NativeDrawCommand::Text(crate::NativeDrawTextCommand::new(
                &tab.label,
                header.text_bounds,
                style,
            )));
            self.appearance_stack.pop();
        }
        self.draw(NativeDrawCommand::PopClip);
        true
    }
}
