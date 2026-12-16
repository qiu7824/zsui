/// Creates a noninteractive standalone semantic icon.
///
/// The application chooses only the semantic symbol, size role and color
/// role. Each desktop renderer resolves the actual WinUI glyph, SF Symbol or
/// Linux symbolic icon and the platform profile owns its logical dimensions.
pub fn icon<Msg>(icon: crate::ZsIcon) -> ViewNode<Msg> {
    ViewNode::new(ViewNodeKind::Icon {
        icon,
        size: crate::ZsIconSize::Standard,
        color: ColorRole::PrimaryText,
    })
    .flex(0.0)
}

impl<Msg> ViewNode<Msg> {
    /// Selects a semantic size for standalone icons and button artwork.
    pub fn icon_size(mut self, size: crate::ZsIconSize) -> Self {
        if let ViewNodeKind::Icon { size: current, .. } = &mut self.kind {
            *current = size;
            self.icon_role = None;
            return self;
        }
        self.icon_role(size.role())
    }

    /// Uses the platform's glyph metric for a semantic placement role.
    pub fn icon_role(mut self, role: crate::ZsIconRole) -> Self {
        let supported = match self.kind {
            ViewNodeKind::Icon { .. } => true,
            #[cfg(feature = "button")]
            ViewNodeKind::Button {
                presentation:
                    ZsButtonPresentation::Standard
                    | ZsButtonPresentation::Primary
                    | ZsButtonPresentation::Icon { .. }
                    | ZsButtonPresentation::Toolbar { .. },
                ..
            } => true,
            _ => false,
        };
        if supported {
            self.icon_role = Some(role);
        }
        self
    }

    /// Selects a theme-aware semantic color for a standalone icon.
    pub fn icon_color(mut self, color: ColorRole) -> Self {
        if let ViewNodeKind::Icon { color: current, .. } = &mut self.kind {
            *current = color;
        }
        self
    }
}
