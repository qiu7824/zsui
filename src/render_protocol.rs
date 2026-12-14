use serde::{Deserialize, Serialize};
use std::{fmt, sync::Arc};

use crate::{
    geometry::{Rect, Size},
    style::ZsuiThemeMode,
    ZsIcon,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// Parses the canonical platform-independent `#RRGGBBAA` representation.
    ///
    /// Lowercase, shorthand and RGB-only forms are intentionally rejected so
    /// serialized UI state has one deterministic spelling.
    pub fn parse_hex_rgba(value: &str) -> Option<Self> {
        fn nibble(value: u8) -> Option<u8> {
            match value {
                b'0'..=b'9' => Some(value - b'0'),
                b'A'..=b'F' => Some(value - b'A' + 10),
                _ => None,
            }
        }

        let bytes = value.as_bytes();
        if bytes.len() != 9 || bytes[0] != b'#' {
            return None;
        }
        let channel =
            |offset: usize| Some((nibble(bytes[offset])? << 4) | nibble(bytes[offset + 1])?);
        Some(Self::rgba(
            channel(1)?,
            channel(3)?,
            channel(5)?,
            channel(7)?,
        ))
    }

    /// Returns the canonical uppercase `#RRGGBBAA` representation.
    pub fn hex_rgba(self) -> String {
        format!("#{:02X}{:02X}{:02X}{:02X}", self.r, self.g, self.b, self.a)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextWeight {
    /// Resolve the role's native default weight in the active backend.
    Automatic,
    Regular,
    Medium,
    Semibold,
    Bold,
}

/// Native desktop typography family used to resolve semantic text roles.
///
/// Applications keep using [`TextRole`]. The active backend selects this
/// profile so a semantic body, caption or title does not inherit Windows
/// Fluent point sizes on AppKit or GTK.
pub type ZsTypographyPlatformStyle = crate::ZsPlatformStyle;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HorizontalAlign {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VerticalAlign {
    Start,
    Center,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextWrap {
    NoWrap,
    Word,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextRole {
    Body,
    Caption,
    BodyLarge,
    Subtitle,
    /// Native application/window title used by framework chrome.
    ///
    /// This is intentionally separate from content `Title`: desktop shells
    /// commonly use a compact title ramp (ZSClip uses a 24/32 Windows title)
    /// while document content may legitimately request a larger heading.
    WindowTitle,
    Title,
    TitleLarge,
    Display,
    Button,
    Icon,
    Monospace,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ZsTypographyMetrics {
    pub size: f32,
    pub line_height: f32,
    pub default_weight: TextWeight,
}

impl ZsTypographyMetrics {
    pub const fn new(size: f32, line_height: f32, default_weight: TextWeight) -> Self {
        Self {
            size,
            line_height,
            default_weight,
        }
    }
}

/// Resolved metrics for the platform UI font used by native proof and paint.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NativeFontMetrics {
    pub size: f32,
    pub line_height: f32,
    pub ascent: Option<f32>,
    pub descent: Option<f32>,
    pub leading: Option<f32>,
}

impl NativeFontMetrics {
    pub const fn from_typography(metrics: ZsTypographyMetrics) -> Self {
        Self {
            size: metrics.size,
            line_height: metrics.line_height,
            ascent: None,
            descent: None,
            leading: None,
        }
    }

    pub const fn with_vertical_metrics(mut self, ascent: f32, descent: f32, leading: f32) -> Self {
        self.ascent = Some(ascent);
        self.descent = Some(descent);
        self.leading = Some(leading);
        self
    }
}

/// Backend-resolved typography profile shared by native layout, paint and proof.
///
/// Applications keep declaring semantic [`TextRole`] values. Each backend owns
/// the actual system families and text rasterizer recorded here, while the
/// framework keeps the role ramp and the live accessibility scale consistent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NativeTypographyProfile {
    pub platform: ZsTypographyPlatformStyle,
    pub source: String,
    pub configured_ui_font: Option<String>,
    pub ui_font_family: String,
    pub small_font_family: String,
    pub display_font_family: String,
    pub monospace_font_family: String,
    pub icon_font_family: String,
    pub typography_scale: f32,
    pub body_metrics: NativeFontMetrics,
    pub rasterization: String,
}

impl NativeTypographyProfile {
    pub fn new(
        platform: ZsTypographyPlatformStyle,
        source: impl Into<String>,
        ui_font_family: impl Into<String>,
        monospace_font_family: impl Into<String>,
        icon_font_family: impl Into<String>,
        typography_scale: f32,
        rasterization: impl Into<String>,
    ) -> Self {
        let ui_font_family = ui_font_family.into();
        let typography_scale = normalized_typography_scale(typography_scale);
        Self {
            platform,
            source: source.into(),
            configured_ui_font: None,
            small_font_family: ui_font_family.clone(),
            display_font_family: ui_font_family.clone(),
            ui_font_family,
            monospace_font_family: monospace_font_family.into(),
            icon_font_family: icon_font_family.into(),
            typography_scale,
            body_metrics: NativeFontMetrics::from_typography(scaled_typography_metrics(
                TextRole::Body.metrics_for(platform),
                typography_scale,
            )),
            rasterization: rasterization.into(),
        }
    }

    pub fn fallback(platform: ZsTypographyPlatformStyle, typography_scale: f32) -> Self {
        let fallback =
            crate::platform_component_profile::PlatformTypographyProfile::for_platform(platform)
                .fallback();
        Self::new(
            platform,
            fallback.source,
            fallback.ui_font_family,
            fallback.monospace_font_family,
            fallback.icon_font_family,
            typography_scale,
            fallback.rasterization,
        )
        .with_role_families(fallback.small_font_family, fallback.display_font_family)
    }

    pub fn with_configured_ui_font(mut self, configured_ui_font: impl Into<String>) -> Self {
        self.configured_ui_font = Some(configured_ui_font.into());
        self
    }

    pub fn with_role_families(
        mut self,
        small_font_family: impl Into<String>,
        display_font_family: impl Into<String>,
    ) -> Self {
        self.small_font_family = small_font_family.into();
        self.display_font_family = display_font_family.into();
        self
    }

    pub fn with_typography_scale(mut self, typography_scale: f32) -> Self {
        let typography_scale = normalized_typography_scale(typography_scale);
        let previous_scale = self.typography_scale.max(0.001);
        let vertical_scale = typography_scale / previous_scale;
        self.typography_scale = typography_scale;
        self.body_metrics = NativeFontMetrics {
            size: TextRole::Body.metrics_for(self.platform).size * typography_scale,
            line_height: TextRole::Body.metrics_for(self.platform).line_height * typography_scale,
            ascent: self.body_metrics.ascent.map(|value| value * vertical_scale),
            descent: self
                .body_metrics
                .descent
                .map(|value| value * vertical_scale),
            leading: self
                .body_metrics
                .leading
                .map(|value| value * vertical_scale),
        };
        self
    }

    pub fn with_body_vertical_metrics(mut self, ascent: f32, descent: f32, leading: f32) -> Self {
        self.body_metrics = self
            .body_metrics
            .with_vertical_metrics(ascent, descent, leading);
        self
    }

    pub fn metrics_for(&self, role: TextRole) -> ZsTypographyMetrics {
        scaled_typography_metrics(role.metrics_for(self.platform), self.typography_scale)
    }

    pub fn font_family_for(&self, role: TextRole) -> &str {
        semantic_font_family_for_role(
            role,
            &self.ui_font_family,
            &self.small_font_family,
            &self.display_font_family,
            &self.monospace_font_family,
            &self.icon_font_family,
        )
    }
}

pub(crate) fn semantic_font_family_for_role<'a>(
    role: TextRole,
    ui_font_family: &'a str,
    small_font_family: &'a str,
    display_font_family: &'a str,
    monospace_font_family: &'a str,
    icon_font_family: &'a str,
) -> &'a str {
    match role {
        TextRole::Monospace => monospace_font_family,
        TextRole::Icon => icon_font_family,
        TextRole::Caption => small_font_family,
        TextRole::Subtitle
        | TextRole::WindowTitle
        | TextRole::Title
        | TextRole::TitleLarge
        | TextRole::Display => display_font_family,
        _ => ui_font_family,
    }
}

fn normalized_typography_scale(scale: f32) -> f32 {
    f32::from(normalize_typography_scale_per_mille(scale)) / 1_000.0
}

fn scaled_typography_metrics(
    metrics: ZsTypographyMetrics,
    typography_scale: f32,
) -> ZsTypographyMetrics {
    ZsTypographyMetrics::new(
        metrics.size * typography_scale,
        metrics.line_height * typography_scale,
        metrics.default_weight,
    )
}

impl TextRole {
    /// Returns the Windows Fluent fallback size in device-independent pixels.
    ///
    /// Native framework layout and render code should use [`Self::metrics_for`]
    /// so AppKit and GTK do not inherit this Windows type ramp.
    pub const fn size(self) -> f32 {
        match self {
            Self::Caption => 12.0,
            Self::Body | Self::Button => 14.0,
            Self::Icon => 16.0,
            Self::Monospace => 13.0,
            Self::BodyLarge => 18.0,
            Self::Subtitle => 20.0,
            Self::WindowTitle => 24.0,
            Self::Title => 28.0,
            Self::TitleLarge => 40.0,
            Self::Display => 68.0,
        }
    }

    /// Returns the Windows Fluent fallback line box in device-independent pixels.
    ///
    /// Native framework layout and render code should use [`Self::metrics_for`].
    pub const fn line_height(self) -> f32 {
        match self {
            Self::Caption => 16.0,
            Self::Body | Self::Button | Self::Icon => 20.0,
            Self::Monospace => 18.0,
            Self::BodyLarge => 24.0,
            Self::Subtitle => 28.0,
            Self::WindowTitle => 32.0,
            Self::Title => 36.0,
            Self::TitleLarge => 52.0,
            Self::Display => 92.0,
        }
    }

    pub const fn default_weight(self) -> TextWeight {
        match self {
            Self::Subtitle | Self::WindowTitle | Self::Title | Self::TitleLarge | Self::Display => {
                TextWeight::Semibold
            }
            _ => TextWeight::Regular,
        }
    }

    /// Resolves one semantic role through the native desktop type system.
    ///
    /// The macOS values are the AppKit text-style sizes and line heights from
    /// Apple's macOS typography table. GTK values follow the documented
    /// libadwaita relative type classes over the standard 14-logical-pixel UI
    /// base; the GTK renderer can still select the actual configured family.
    pub const fn metrics_for(self, platform: ZsTypographyPlatformStyle) -> ZsTypographyMetrics {
        crate::platform_component_profile::PlatformTypographyProfile::for_platform(platform)
            .metrics(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorRole {
    PrimaryText,
    SecondaryText,
    DisabledText,
    Accent,
    AccentText,
    Surface,
    SurfaceRaised,
    Control,
    Border,
    StrongStroke,
    Success,
    Warning,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SemanticTextStyle {
    pub role: TextRole,
    pub color: ColorRole,
    pub weight: TextWeight,
    pub horizontal_align: HorizontalAlign,
    pub vertical_align: VerticalAlign,
    pub wrap: TextWrap,
    pub ellipsis: bool,
}

impl SemanticTextStyle {
    pub const fn for_role(role: TextRole) -> Self {
        Self {
            role,
            color: ColorRole::PrimaryText,
            weight: TextWeight::Automatic,
            horizontal_align: HorizontalAlign::Start,
            vertical_align: VerticalAlign::Center,
            wrap: TextWrap::NoWrap,
            ellipsis: true,
        }
    }

    pub const fn body() -> Self {
        Self::for_role(TextRole::Body)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    pub font_family: String,
    #[serde(default)]
    pub fallback_families: Vec<String>,
    pub size: f32,
    #[serde(default)]
    pub line_height: f32,
    /// Original semantic role retained for native text-style APIs.
    #[serde(default)]
    pub semantic_role: Option<TextRole>,
    pub weight: TextWeight,
    pub color: Color,
    pub horizontal_align: HorizontalAlign,
    pub vertical_align: VerticalAlign,
    pub wrap: TextWrap,
    pub ellipsis: bool,
}

impl TextStyle {
    /// A native family-list representation used by Pango and similar backends.
    pub fn family_list(&self) -> String {
        std::iter::once(self.font_family.as_str())
            .chain(self.fallback_families.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(",")
    }
    pub fn line(font_family: impl Into<String>, size: f32, color: Color) -> Self {
        Self {
            font_family: font_family.into(),
            fallback_families: Vec::new(),
            size,
            line_height: 0.0,
            semantic_role: None,
            weight: TextWeight::Regular,
            color,
            horizontal_align: HorizontalAlign::Start,
            vertical_align: VerticalAlign::Center,
            wrap: TextWrap::NoWrap,
            ellipsis: true,
        }
    }
}

pub trait NativeStyleResolver {
    fn resolve_text_style(&self, style: SemanticTextStyle) -> TextStyle;
}

/// Resolve semantic text through the host's typography profile.
///
/// Backends own their native color surface, but share family selection,
/// role metrics, weight and layout flags. Applications therefore stay on
/// `TextRole` values while each host supplies the system font it discovered.
#[allow(dead_code)]
pub(crate) fn resolve_semantic_text_style(
    metrics: ZsTypographyMetrics,
    font_family: &str,
    color: Color,
    style: SemanticTextStyle,
) -> TextStyle {
    let weight = if style.weight == TextWeight::Automatic {
        metrics.default_weight
    } else {
        style.weight
    };
    TextStyle {
        fallback_families: Vec::new(),
        font_family: font_family.to_string(),
        size: metrics.size,
        line_height: metrics.line_height,
        semantic_role: Some(style.role),
        weight,
        color,
        horizontal_align: style.horizontal_align,
        vertical_align: style.vertical_align,
        wrap: style.wrap,
        ellipsis: style.ellipsis,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeStyleHostOperation {
    ResolveTextStyle,
}

impl NativeStyleHostOperation {
    pub const fn operation_name(self) -> &'static str {
        match self {
            Self::ResolveTextStyle => "resolve_text_style",
        }
    }
}

pub const REQUIRED_NATIVE_STYLE_HOST_OPERATIONS: [NativeStyleHostOperation; 1] =
    [NativeStyleHostOperation::ResolveTextStyle];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextRun {
    pub text: String,
    pub bounds: Rect,
}

pub trait TextLayout {
    fn measure(&self, text: &str, style: &TextStyle, max_width: i32) -> Size;
    fn layout_runs(&self, text: &str, style: &TextStyle, bounds: Rect) -> Vec<TextRun>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextLayoutHostOperation {
    Measure,
    LayoutRuns,
}

impl TextLayoutHostOperation {
    pub const fn operation_name(self) -> &'static str {
        match self {
            Self::Measure => "measure",
            Self::LayoutRuns => "layout_runs",
        }
    }
}

pub const REQUIRED_TEXT_LAYOUT_HOST_OPERATIONS: [TextLayoutHostOperation; 2] = [
    TextLayoutHostOperation::Measure,
    TextLayoutHostOperation::LayoutRuns,
];

pub trait Renderer {
    fn fill_rect(&mut self, rect: Rect, color: Color);
    fn stroke_rect(&mut self, rect: Rect, color: Color, width: i32);
    fn stroke_arc(
        &mut self,
        rect: Rect,
        color: Color,
        width: i32,
        start_degrees: i16,
        sweep_degrees: i16,
    );
    fn draw_text(&mut self, run: &TextRun, style: &TextStyle);
    fn push_clip(&mut self, rect: Rect);
    fn pop_clip(&mut self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RendererHostOperation {
    FillRect,
    StrokeRect,
    StrokeArc,
    DrawText,
    PushClip,
    PopClip,
}

impl RendererHostOperation {
    pub const fn operation_name(self) -> &'static str {
        match self {
            Self::FillRect => "fill_rect",
            Self::StrokeRect => "stroke_rect",
            Self::StrokeArc => "stroke_arc",
            Self::DrawText => "draw_text",
            Self::PushClip => "push_clip",
            Self::PopClip => "pop_clip",
        }
    }
}

pub const REQUIRED_RENDERER_HOST_OPERATIONS: [RendererHostOperation; 6] = [
    RendererHostOperation::FillRect,
    RendererHostOperation::StrokeRect,
    RendererHostOperation::StrokeArc,
    RendererHostOperation::DrawText,
    RendererHostOperation::PushClip,
    RendererHostOperation::PopClip,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeDrawFill {
    Color(Color),
    /// Application override with a semantic high-contrast fallback.
    RoleOverride {
        role: ColorRole,
        color: Color,
        alpha: u8,
    },
    Role(ColorRole),
    RoleWithAlpha {
        role: ColorRole,
        alpha: u8,
    },
}

impl NativeDrawFill {
    pub const fn role(role: ColorRole) -> Self {
        Self::Role(role)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeDrawTextCommand {
    pub text: String,
    pub bounds: Rect,
    pub style: SemanticTextStyle,
    /// Explicit brand color that replaces `style.color`. Renderers ignore it
    /// while the system high-contrast appearance is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// Explicit font size in DIPs that replaces the role size, keeping the
    /// role's line-height ratio; used for icon-font glyphs and badges.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<ZsFontSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font: Option<Arc<crate::FontSpec>>,
}

/// A font size in DIPs kept at 1/100 precision so draw commands stay `Eq`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ZsFontSize(u32);

impl ZsFontSize {
    pub fn from_dip(dip: f32) -> Self {
        let dip = if dip.is_finite() {
            dip.clamp(0.0, 4096.0)
        } else {
            0.0
        };
        Self((dip * 100.0).round() as u32)
    }

    pub fn dip(self) -> f32 {
        self.0 as f32 / 100.0
    }
}

#[cfg(feature = "password-box")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeDrawSecureTextCommand {
    #[serde(default)]
    pub(crate) font: Option<Arc<crate::FontSpec>>,
    #[serde(skip, default)]
    value: crate::ZsPassword,
    pub bounds: Rect,
    pub style: SemanticTextStyle,
    pub revealed: bool,
}

#[cfg(feature = "password-box")]
impl NativeDrawSecureTextCommand {
    pub fn new(
        value: crate::ZsPassword,
        bounds: Rect,
        style: SemanticTextStyle,
        revealed: bool,
    ) -> Self {
        Self {
            font: None,
            value,
            bounds,
            style,
            revealed,
        }
    }

    pub fn character_count(&self) -> usize {
        self.value.char_count()
    }

    #[allow(dead_code)]
    pub(crate) fn rendered_text(&self) -> zeroize::Zeroizing<String> {
        zeroize::Zeroizing::new(if self.revealed {
            self.value.as_str().to_owned()
        } else {
            crate::mask_password(self.value.as_str())
        })
    }

    pub(crate) fn replace_value(&mut self, value: crate::ZsPassword) {
        self.value = value;
    }
}

impl NativeDrawTextCommand {
    /// Sets resolved typography while retaining semantic high-contrast color.
    pub fn with_font_override(mut self, font: Option<Arc<crate::FontSpec>>) -> Self {
        self.font = font;
        self
    }
    pub fn new(text: impl Into<String>, bounds: Rect, style: SemanticTextStyle) -> Self {
        Self {
            font: None,
            text: text.into(),
            bounds,
            style,
            color: None,
            size: None,
        }
    }

    /// Draws the text at an explicit DIP font size.
    pub fn with_size(mut self, size: f32) -> Self {
        self.size = Some(ZsFontSize::from_dip(size));
        self
    }

    /// Applies the explicit font size to a resolved style, keeping the
    /// role's line-height ratio. Non-finite or non-positive sizes are ignored.
    pub fn apply_size_override(&self, style: &mut TextStyle) {
        if let Some(size) = self.size.map(ZsFontSize::dip).filter(|size| *size > 0.0) {
            let ratio = if style.size > 0.0 && style.line_height > 0.0 {
                style.line_height / style.size
            } else {
                1.25
            };
            style.size = size;
            style.line_height = size * ratio;
        }
        if let Some(font) = &self.font {
            font.apply(style);
        }
    }

    pub(crate) fn effective_font_override(&self) -> Option<Arc<crate::FontSpec>> {
        if let Some(size) = self.size {
            let mut font = self.font.as_deref().cloned().unwrap_or_default();
            if font.size.is_none() {
                font.size = Some(size);
            }
            Some(Arc::new(font))
        } else {
            self.font.clone()
        }
    }

    /// Draws the text in an explicit color outside high-contrast mode.
    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    /// The explicit color to use, or `None` to resolve `style.color`.
    pub fn color_override(&self, high_contrast: bool) -> Option<Color> {
        self.color.filter(|_| !high_contrast)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeIconColorMode {
    ThemeAware,
    Original,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeDrawIconCommand {
    pub icon: ZsIcon,
    pub bounds: Rect,
    pub color_mode: NativeIconColorMode,
    pub color: ColorRole,
    /// Explicit brand color for theme-aware icons. Renderers ignore it while
    /// the system high-contrast appearance is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_color: Option<Color>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ZsImageFrameId(pub u64);

impl ZsImageFrameId {
    pub const fn new(value: u64) -> Self {
        Self(value)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZsImageFrame {
    id: ZsImageFrameId,
    width: u32,
    height: u32,
    #[serde(with = "arc_bytes")]
    premultiplied_bgra8: Arc<[u8]>,
}

impl fmt::Debug for ZsImageFrame {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ZsImageFrame")
            .field("id", &self.id)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("decoded_bytes", &self.premultiplied_bgra8.len())
            .finish()
    }
}

impl ZsImageFrame {
    pub fn from_rgba8(
        id: ZsImageFrameId,
        width: u32,
        height: u32,
        rgba8: impl Into<Vec<u8>>,
    ) -> crate::ZsuiResult<Self> {
        let mut bgra = rgba8.into();
        validate_image_buffer(width, height, bgra.len())?;
        for pixel in bgra.chunks_exact_mut(4) {
            let alpha = u16::from(pixel[3]);
            let premultiply = |channel: u8| ((u16::from(channel) * alpha + 127) / 255) as u8;
            pixel.swap(0, 2);
            for value in &mut pixel[..3] {
                *value = premultiply(*value);
            }
        }
        Ok(Self {
            id,
            width,
            height,
            premultiplied_bgra8: Arc::from(bgra),
        })
    }

    pub fn from_premultiplied_bgra8(
        id: ZsImageFrameId,
        width: u32,
        height: u32,
        premultiplied_bgra8: impl Into<Vec<u8>>,
    ) -> crate::ZsuiResult<Self> {
        let pixels = premultiplied_bgra8.into();
        validate_image_buffer(width, height, pixels.len())?;
        Ok(Self {
            id,
            width,
            height,
            premultiplied_bgra8: Arc::from(pixels),
        })
    }

    pub const fn id(&self) -> ZsImageFrameId {
        self.id
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub fn premultiplied_bgra8(&self) -> &[u8] {
        &self.premultiplied_bgra8
    }

    pub fn decoded_bytes(&self) -> usize {
        self.premultiplied_bgra8.len()
    }
}

fn validate_image_buffer(width: u32, height: u32, actual: usize) -> crate::ZsuiResult<()> {
    let expected = usize::try_from(width)
        .ok()
        .and_then(|width| {
            usize::try_from(height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| {
            crate::ZsuiError::invalid_spec("image_frame.dimensions", "image dimensions overflow")
        })?;
    if width == 0 || height == 0 || actual != expected {
        return Err(crate::ZsuiError::invalid_spec(
            "image_frame.pixels",
            format!("expected {expected} BGRA/RGBA bytes for {width}x{height}, received {actual}"),
        ));
    }
    Ok(())
}

mod arc_bytes {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::sync::Arc;

    pub fn serialize<S>(bytes: &Arc<[u8]>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_bytes(bytes)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Arc<[u8]>, D::Error>
    where
        D: Deserializer<'de>,
    {
        Vec::<u8>::deserialize(deserializer).map(Arc::from)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeImageInterpolation {
    Nearest,
    Smooth,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeDrawImageCommand {
    pub frame: ZsImageFrame,
    pub source: Rect,
    pub bounds: Rect,
    pub interpolation: NativeImageInterpolation,
}

impl NativeDrawImageCommand {
    pub const fn new(frame: ZsImageFrame, source: Rect, bounds: Rect) -> Self {
        Self {
            frame,
            source,
            bounds,
            interpolation: NativeImageInterpolation::Smooth,
        }
    }

    pub const fn interpolation(mut self, interpolation: NativeImageInterpolation) -> Self {
        self.interpolation = interpolation;
        self
    }
}

impl NativeDrawIconCommand {
    /// Resolves a glyph inside an independently sized layout or hit-test slot.
    pub fn in_slot(
        icon: ZsIcon,
        slot: Rect,
        role: crate::ZsIconRole,
        dpi: crate::Dpi,
        color_mode: NativeIconColorMode,
    ) -> Self {
        Self::in_slot_for_platform(
            icon,
            slot,
            role,
            crate::ZsPlatformStyle::current(),
            dpi,
            color_mode,
        )
    }

    pub(crate) fn in_slot_for_platform(
        icon: ZsIcon,
        slot: Rect,
        role: crate::ZsIconRole,
        platform: crate::ZsPlatformStyle,
        dpi: crate::Dpi,
        color_mode: NativeIconColorMode,
    ) -> Self {
        let size = role
            .logical_size(platform)
            .to_px(dpi)
            .round_i32()
            .max(0)
            .min(slot.width.max(0))
            .min(slot.height.max(0));
        Self::new(
            icon,
            Rect {
                x: slot.x.saturating_add((slot.width.max(0) - size) / 2),
                y: slot.y.saturating_add((slot.height.max(0) - size) / 2),
                width: size,
                height: size,
            },
            color_mode,
        )
    }

    /// Fits a native image's aspect ratio without stretching its glyph.
    pub fn fitted_bounds(&self, source: crate::Size) -> Rect {
        let b = self.bounds;
        if b.width <= 0 || b.height <= 0 || source.width <= 0 || source.height <= 0 {
            return Rect {
                x: b.x,
                y: b.y,
                width: 0,
                height: 0,
            };
        }
        let (width, height) = if i64::from(b.width) * i64::from(source.height)
            <= i64::from(b.height) * i64::from(source.width)
        {
            (
                b.width,
                (i64::from(source.height) * i64::from(b.width) / i64::from(source.width)).max(1)
                    as i32,
            )
        } else {
            (
                (i64::from(source.width) * i64::from(b.height) / i64::from(source.height)).max(1)
                    as i32,
                b.height,
            )
        };
        Rect {
            x: b.x.saturating_add((b.width - width) / 2),
            y: b.y.saturating_add((b.height - height) / 2),
            width,
            height,
        }
    }

    pub const fn new(icon: ZsIcon, bounds: Rect, color_mode: NativeIconColorMode) -> Self {
        Self {
            icon,
            bounds,
            color_mode,
            color: ColorRole::PrimaryText,
            custom_color: None,
        }
    }

    pub const fn with_color(mut self, color: ColorRole) -> Self {
        self.color = color;
        self
    }

    /// Tints a theme-aware icon with an explicit color outside high contrast.
    pub const fn with_custom_color(mut self, color: Color) -> Self {
        self.custom_color = Some(color);
        self
    }

    /// The explicit tint to use, or `None` to resolve `color`.
    pub fn color_override(&self, high_contrast: bool) -> Option<Color> {
        self.custom_color.filter(|_| !high_contrast)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeDrawCommand {
    FillRect {
        rect: Rect,
        fill: NativeDrawFill,
    },
    StrokeRect {
        rect: Rect,
        stroke: NativeDrawFill,
        width: i32,
    },
    StrokeArc {
        rect: Rect,
        stroke: NativeDrawFill,
        width: i32,
        start_degrees: i16,
        sweep_degrees: i16,
    },
    FillTriangle {
        points: [crate::Point; 3],
        fill: NativeDrawFill,
    },
    /// The rectangle includes the entire one-pixel border, if present.
    RoundRect {
        rect: Rect,
        fill: NativeDrawFill,
        stroke: Option<NativeDrawFill>,
        radius: i32,
    },
    RoundFill {
        rect: Rect,
        fill: NativeDrawFill,
        radius: i32,
    },
    /// The stroke is inside `rect`. The radius is measured at the outer edge.
    StyledRoundRect {
        rect: Rect,
        fill: NativeDrawFill,
        stroke: NativeDrawFill,
        width: i32,
        radius: i32,
    },
    Text(NativeDrawTextCommand),
    #[cfg(feature = "password-box")]
    SecureText(NativeDrawSecureTextCommand),
    Icon(NativeDrawIconCommand),
    #[cfg(feature = "static-icons")]
    VectorIcon(crate::NativeDrawVectorIcon),
    Image(NativeDrawImageCommand),
    PushClip {
        rect: Rect,
    },
    PopClip,
}

/// One path in layout coordinates, before any host-specific scale or origin.
/// Backend pens straddle this path. Preserve half pixels for odd pen widths.
#[derive(Debug, Clone, Copy)]
#[allow(dead_code)]
pub(crate) struct RoundedRectPaint {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub radius: f64,
    pub fill: NativeDrawFill,
    pub stroke: Option<(NativeDrawFill, i32)>,
}

impl NativeDrawCommand {
    #[allow(dead_code)]
    pub(crate) fn rounded_rect_paint(&self) -> Option<RoundedRectPaint> {
        let (rect, radius, mut fill, stroke) = match *self {
            Self::RoundRect {
                rect,
                radius,
                fill,
                stroke,
            } => (rect, radius, fill, stroke.map(|color| (color, 1))),
            Self::StyledRoundRect {
                rect,
                radius,
                fill,
                stroke,
                width,
            } => (rect, radius, fill, Some((stroke, width.max(1)))),
            Self::RoundFill { rect, radius, fill } => (rect, radius, fill, None),
            _ => return None,
        };
        let short = rect.width.min(rect.height);
        if short <= 0 {
            return None;
        }
        let stroke = stroke.filter(|(color, _)| {
            *color != fill
                && !matches!(
                    color,
                    NativeDrawFill::Color(Color { a: 0, .. })
                        | NativeDrawFill::RoleWithAlpha { alpha: 0, .. }
                        | NativeDrawFill::RoleOverride { alpha: 0, .. }
                )
        });
        // A border that consumes the whole interior is a solid silhouette.
        // A zero-width path would otherwise disappear on some backends.
        let stroke = match stroke {
            Some((color, width)) if width.saturating_mul(2) >= short => {
                fill = color;
                None
            }
            other => other,
        };
        let inset = stroke.map_or(0.0, |(_, w)| f64::from(w) * 0.5);
        let radius = f64::from(radius.max(0)).min(f64::from(short) * 0.5);
        Some(RoundedRectPaint {
            x: f64::from(rect.x) + inset,
            y: f64::from(rect.y) + inset,
            width: f64::from(rect.width) - 2.0 * inset,
            height: f64::from(rect.height) - 2.0 * inset,
            radius: (radius - inset).max(0.0),
            fill,
            stroke,
        })
    }

    pub const fn operation(&self) -> NativeDrawCommandOperation {
        match self {
            Self::FillRect { .. } => NativeDrawCommandOperation::FillRect,
            Self::StrokeRect { .. } => NativeDrawCommandOperation::StrokeRect,
            Self::StrokeArc { .. } => NativeDrawCommandOperation::StrokeArc,
            Self::FillTriangle { .. } => NativeDrawCommandOperation::FillTriangle,
            Self::RoundRect { .. } => NativeDrawCommandOperation::RoundRect,
            Self::StyledRoundRect { .. } => NativeDrawCommandOperation::RoundRect,
            Self::RoundFill { .. } => NativeDrawCommandOperation::RoundFill,
            Self::Text(_) => NativeDrawCommandOperation::DrawText,
            #[cfg(feature = "password-box")]
            Self::SecureText(_) => NativeDrawCommandOperation::DrawText,
            Self::Icon(_) => NativeDrawCommandOperation::DrawIcon,
            #[cfg(feature = "static-icons")]
            Self::VectorIcon(_) => NativeDrawCommandOperation::DrawIcon,
            Self::Image(_) => NativeDrawCommandOperation::DrawImage,
            Self::PushClip { .. } => NativeDrawCommandOperation::PushClip,
            Self::PopClip => NativeDrawCommandOperation::PopClip,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NativeDrawCommandOperation {
    FillRect,
    StrokeRect,
    StrokeArc,
    FillTriangle,
    RoundRect,
    RoundFill,
    DrawText,
    DrawIcon,
    DrawImage,
    PushClip,
    PopClip,
}

impl NativeDrawCommandOperation {
    pub const fn operation_name(self) -> &'static str {
        match self {
            Self::FillRect => "draw_fill_rect",
            Self::StrokeRect => "draw_stroke_rect",
            Self::StrokeArc => "draw_stroke_arc",
            Self::FillTriangle => "draw_fill_triangle",
            Self::RoundRect => "draw_round_rect",
            Self::RoundFill => "draw_round_fill",
            Self::DrawText => "draw_text",
            Self::DrawIcon => "draw_icon",
            Self::DrawImage => "draw_image",
            Self::PushClip => "push_clip",
            Self::PopClip => "pop_clip",
        }
    }
}

pub const REQUIRED_NATIVE_DRAW_COMMAND_OPERATIONS: [NativeDrawCommandOperation; 11] = [
    NativeDrawCommandOperation::FillRect,
    NativeDrawCommandOperation::StrokeRect,
    NativeDrawCommandOperation::StrokeArc,
    NativeDrawCommandOperation::FillTriangle,
    NativeDrawCommandOperation::RoundRect,
    NativeDrawCommandOperation::RoundFill,
    NativeDrawCommandOperation::DrawText,
    NativeDrawCommandOperation::DrawIcon,
    NativeDrawCommandOperation::DrawImage,
    NativeDrawCommandOperation::PushClip,
    NativeDrawCommandOperation::PopClip,
];

pub fn required_native_draw_command_operation_names() -> Vec<&'static str> {
    REQUIRED_NATIVE_DRAW_COMMAND_OPERATIONS
        .iter()
        .map(|operation| operation.operation_name())
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeDrawPlan {
    #[serde(skip)]
    pub(crate) appearance: Vec<crate::appearance::PaintAppearance>,
    #[cfg(feature = "native-host")]
    #[serde(default)]
    pub(crate) native_occlusions: Vec<crate::native_host::NativeSurfaceOcclusion>,
    #[cfg(feature = "windows-shell")]
    #[serde(default)]
    pub(crate) file_drop_targets: Vec<crate::shell_integration::FileDropPlacement>,
    /// Native child placement metadata; it contains no platform handles.
    #[cfg(feature = "native-host")]
    #[serde(default)]
    pub native_hosts: Vec<crate::NativeHostPlacement>,
    pub commands: Vec<NativeDrawCommand>,
    pub theme_mode: ZsuiThemeMode,
    /// Per-mille scale resolved from the target desktop's configured UI font.
    ///
    /// Integer storage keeps draw plans deterministic and comparable while
    /// allowing AppKit and GTK to feed their runtime font setting into both
    /// layout and final native text shaping.
    #[serde(default = "default_typography_scale_per_mille")]
    typography_scale_per_mille: u16,
}

pub(crate) const fn default_typography_scale_per_mille() -> u16 {
    1_000
}

pub(crate) fn normalize_typography_scale_per_mille(scale: f32) -> u16 {
    if !scale.is_finite() {
        return default_typography_scale_per_mille();
    }
    (scale.clamp(0.75, 3.0) * 1_000.0).round() as u16
}

impl Default for NativeDrawPlan {
    fn default() -> Self {
        Self {
            appearance: Vec::new(),
            #[cfg(feature = "native-host")]
            native_occlusions: Vec::new(),
            #[cfg(feature = "windows-shell")]
            file_drop_targets: Vec::new(),
            #[cfg(feature = "native-host")]
            native_hosts: Vec::new(),
            commands: Vec::new(),
            theme_mode: ZsuiThemeMode::System,
            typography_scale_per_mille: default_typography_scale_per_mille(),
        }
    }
}

impl NativeDrawPlan {
    pub fn new(commands: impl IntoIterator<Item = NativeDrawCommand>) -> Self {
        Self {
            appearance: Vec::new(),
            #[cfg(feature = "native-host")]
            native_occlusions: Vec::new(),
            #[cfg(feature = "windows-shell")]
            file_drop_targets: Vec::new(),
            #[cfg(feature = "native-host")]
            native_hosts: Vec::new(),
            commands: commands.into_iter().collect(),
            theme_mode: ZsuiThemeMode::System,
            typography_scale_per_mille: default_typography_scale_per_mille(),
        }
    }

    pub fn theme_mode(mut self, theme_mode: ZsuiThemeMode) -> Self {
        self.theme_mode = theme_mode;
        self
    }

    pub fn typography_scale(&self) -> f32 {
        f32::from(if self.typography_scale_per_mille == 0 {
            default_typography_scale_per_mille()
        } else {
            self.typography_scale_per_mille
        }) / 1_000.0
    }

    pub(crate) fn set_typography_scale(&mut self, scale: f32) {
        self.typography_scale_per_mille = normalize_typography_scale_per_mille(scale);
    }

    pub fn push(&mut self, command: NativeDrawCommand) {
        self.commands.push(command);
    }

    pub fn command_count(&self) -> usize {
        self.commands.len()
    }

    pub fn text_count(&self) -> usize {
        self.commands
            .iter()
            .filter(|command| matches!(command, NativeDrawCommand::Text(_)))
            .count()
    }

    pub fn icon_count(&self) -> usize {
        self.commands
            .iter()
            .filter(|command| matches!(command, NativeDrawCommand::Icon(_)))
            .count()
    }

    pub fn image_count(&self) -> usize {
        self.commands
            .iter()
            .filter(|command| matches!(command, NativeDrawCommand::Image(_)))
            .count()
    }
}

pub trait NativeDrawCommandSink {
    fn draw_command(&mut self, command: &NativeDrawCommand);

    fn draw_plan(&mut self, plan: &NativeDrawPlan) {
        for command in &plan.commands {
            self.draw_command(command);
        }
    }
}

impl NativeDrawCommand {
    /// A conservative rectangle containing every pixel this command can
    /// touch, or `None` for clip changes, which affect all later commands.
    #[cfg_attr(not(all(windows, feature = "windows-host")), allow(dead_code))]
    pub(crate) fn paint_bounds(&self) -> Option<Rect> {
        let bounds = match self {
            Self::FillRect { rect, .. } => *rect,
            Self::StrokeRect { rect, width, .. } => inflate_rect(*rect, (*width).max(1)),
            Self::StrokeArc { rect, width, .. } => inflate_rect(*rect, (*width).max(1) + 1),
            Self::FillTriangle { points, .. } => {
                let left = points.iter().map(|point| point.x).min().unwrap_or(0);
                let top = points.iter().map(|point| point.y).min().unwrap_or(0);
                let right = points.iter().map(|point| point.x).max().unwrap_or(0);
                let bottom = points.iter().map(|point| point.y).max().unwrap_or(0);
                inflate_rect(
                    Rect {
                        x: left,
                        y: top,
                        width: right.saturating_sub(left),
                        height: bottom.saturating_sub(top),
                    },
                    1,
                )
            }
            Self::RoundRect { rect, .. } | Self::RoundFill { rect, .. } => inflate_rect(*rect, 1),
            Self::StyledRoundRect { rect, width, .. } => inflate_rect(*rect, (*width).max(1)),
            Self::Text(command) => inflate_rect(command.bounds, 1),
            #[cfg(feature = "password-box")]
            Self::SecureText(command) => inflate_rect(command.bounds, 1),
            Self::Icon(command) => inflate_rect(command.bounds, 1),
            #[cfg(feature = "static-icons")]
            Self::VectorIcon(command) => inflate_rect(command.bounds, 1),
            Self::Image(command) => command.bounds,
            Self::PushClip { .. } | Self::PopClip => return None,
        };
        Some(bounds)
    }

    /// Whether two commands produce the same pixels. Image frames compare by
    /// identity, never by decoded content, so equal-looking frames from
    /// different decodes count as a change.
    #[cfg_attr(not(all(windows, feature = "windows-host")), allow(dead_code))]
    fn paints_same_as(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Image(left), Self::Image(right)) => {
                left.source == right.source
                    && left.bounds == right.bounds
                    && left.interpolation == right.interpolation
                    && left.frame.is_same_frame(&right.frame)
            }
            _ => self == other,
        }
    }
}

impl ZsImageFrame {
    #[cfg_attr(not(all(windows, feature = "windows-host")), allow(dead_code))]
    pub(crate) fn is_same_frame(&self, other: &Self) -> bool {
        self.id == other.id
            && self.width == other.width
            && self.height == other.height
            && Arc::ptr_eq(&self.premultiplied_bgra8, &other.premultiplied_bgra8)
    }
}

/// The surface area whose pixels can differ after replacing one plan with
/// another.
#[cfg_attr(not(all(windows, feature = "windows-host")), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NativeDrawPlanDamage {
    Unchanged,
    Areas(Vec<Rect>),
    Full,
}

/// Compares ordered visible commands after resolving their clip rectangles.
/// Insertions and removals damage their old/new footprints. A changed middle
/// span is repainted in scene order, including unchanged intersecting content.
/// Theme, typography, native surfaces and malformed clips retain full repaint.
#[cfg_attr(not(all(windows, feature = "windows-host")), allow(dead_code))]
pub(crate) fn native_draw_plan_damage(
    previous: &NativeDrawPlan,
    next: &NativeDrawPlan,
) -> NativeDrawPlanDamage {
    #[cfg(feature = "native-host")]
    if previous.native_hosts != next.native_hosts
        || previous.native_occlusions != next.native_occlusions
    {
        return NativeDrawPlanDamage::Full;
    }
    if previous.theme_mode != next.theme_mode
        || previous.typography_scale_per_mille != next.typography_scale_per_mille
    {
        return NativeDrawPlanDamage::Full;
    }
    if previous.commands.len() == next.commands.len()
        && previous
            .commands
            .iter()
            .zip(&next.commands)
            .all(|(before, after)| before.paints_same_as(after))
    {
        return NativeDrawPlanDamage::Unchanged;
    }
    if previous.commands.len().max(next.commands.len()) > 65_536 {
        return NativeDrawPlanDamage::Full;
    }
    let (Some(before), Some(after)) = (damage_commands(previous), damage_commands(next)) else {
        return NativeDrawPlanDamage::Full;
    };
    let same = |left: &DamageCommand<'_>, right: &DamageCommand<'_>| {
        left.bounds == right.bounds && left.command.paints_same_as(right.command)
    };
    let prefix = before
        .iter()
        .zip(&after)
        .take_while(|(a, b)| same(a, b))
        .count();
    let suffix = before[prefix..]
        .iter()
        .rev()
        .zip(after[prefix..].iter().rev())
        .take_while(|(a, b)| same(a, b))
        .count();
    let mut before = &before[prefix..before.len() - suffix];
    let mut after = &after[prefix..after.len() - suffix];
    let mut areas = Vec::new();
    while let (Some(old), Some(new)) = (before.first(), after.first()) {
        if !same(old, new) {
            // Resynchronize around local insertions/deletions. Every skipped
            // command contributes its own footprint, including on reorders.
            const LOOKAHEAD: usize = 8;
            if before.len() != after.len() {
                if let Some(i) = after
                    .iter()
                    .take(LOOKAHEAD)
                    .position(|candidate| same(old, candidate))
                {
                    areas.extend(after[..i].iter().map(|record| record.bounds));
                    after = &after[i..];
                    continue;
                }
                if let Some(i) = before
                    .iter()
                    .take(LOOKAHEAD)
                    .position(|candidate| same(candidate, new))
                {
                    areas.extend(before[..i].iter().map(|record| record.bounds));
                    before = &before[i..];
                    continue;
                }
            }
            areas.extend([old.bounds, new.bounds]);
        }
        before = &before[1..];
        after = &after[1..];
    }
    areas.extend(before.iter().chain(after).map(|record| record.bounds));
    areas.sort_unstable_by_key(|r| (r.y, r.x, r.height, r.width));
    areas.dedup();
    if areas.is_empty() {
        NativeDrawPlanDamage::Unchanged
    } else {
        NativeDrawPlanDamage::Areas(areas)
    }
}

struct DamageCommand<'a> {
    command: &'a NativeDrawCommand,
    bounds: Rect,
}

fn damage_commands(plan: &NativeDrawPlan) -> Option<Vec<DamageCommand<'_>>> {
    let mut clips: Vec<Rect> = Vec::new();
    let mut visible = Vec::with_capacity(plan.commands.len());
    let intersection = |a: Rect, b: Rect| {
        let x = a.x.max(b.x);
        let y = a.y.max(b.y);
        Rect {
            x,
            y,
            width: a
                .x
                .saturating_add(a.width)
                .min(b.x.saturating_add(b.width))
                .saturating_sub(x)
                .max(0),
            height: a
                .y
                .saturating_add(a.height)
                .min(b.y.saturating_add(b.height))
                .saturating_sub(y)
                .max(0),
        }
    };
    for command in &plan.commands {
        match command {
            NativeDrawCommand::PushClip { rect } => {
                if clips.len() >= 256 || rect.width < 0 || rect.height < 0 {
                    return None;
                }
                clips.push(
                    clips
                        .last()
                        .map_or(*rect, |parent| intersection(*parent, *rect)),
                );
            }
            NativeDrawCommand::PopClip => {
                clips.pop()?;
            }
            _ => {
                let bounds = command.paint_bounds()?;
                let bounds = clips
                    .last()
                    .map_or(bounds, |clip| intersection(bounds, *clip));
                if bounds.width > 0 && bounds.height > 0 {
                    visible.push(DamageCommand { command, bounds });
                }
            }
        }
    }
    clips.is_empty().then_some(visible)
}

#[cfg_attr(not(all(windows, feature = "windows-host")), allow(dead_code))]
pub(crate) const fn rects_intersect(left: Rect, right: Rect) -> bool {
    left.x < right.x.saturating_add(right.width)
        && right.x < left.x.saturating_add(left.width)
        && left.y < right.y.saturating_add(right.height)
        && right.y < left.y.saturating_add(left.height)
}

#[cfg_attr(not(all(windows, feature = "windows-host")), allow(dead_code))]
fn inflate_rect(rect: Rect, amount: i32) -> Rect {
    Rect {
        x: rect.x.saturating_sub(amount),
        y: rect.y.saturating_sub(amount),
        width: rect.width.saturating_add(amount.saturating_mul(2)),
        height: rect.height.saturating_add(amount.saturating_mul(2)),
    }
}

#[cfg(test)]
mod draw_command_tests {
    use super::*;

    #[test]
    fn rounded_border_path_preserves_half_pixels_and_collapsed_controls() {
        let rect = Rect {
            x: -5,
            y: 3,
            width: 33,
            height: 15,
        };
        let fill = NativeDrawFill::Role(ColorRole::Control);
        let stroke = NativeDrawFill::Role(ColorRole::Accent);
        let outline = |rect, width| {
            NativeDrawCommand::StyledRoundRect {
                rect,
                fill,
                stroke,
                radius: 100,
                width,
            }
            .rounded_rect_paint()
        };
        for width in [1, 2, 3, 4] {
            let shape = outline(rect, width).unwrap();
            let half = f64::from(width) / 2.0;
            assert_eq!(shape.stroke, Some((stroke, width)));
            assert_eq!((shape.x - half, shape.y - half), (-5.0, 3.0));
            assert_eq!(shape.x + shape.width + half, 28.0);
            assert_eq!(shape.y + shape.height + half, 18.0);
            assert_eq!(shape.radius + half, 7.5);
        }
        let tiny = outline(Rect { width: 1, ..rect }, i32::MAX).unwrap();
        assert_eq!(tiny.stroke, None);
        assert_eq!(tiny.fill, stroke);
        assert_eq!((tiny.width, tiny.radius), (1.0, 0.5));
        assert!(outline(Rect { width: 0, ..rect }, 1).is_none());
        assert!(outline(Rect { height: -1, ..rect }, 1).is_none());
        let empty_border = NativeDrawCommand::RoundRect {
            rect,
            fill,
            stroke: Some(NativeDrawFill::RoleWithAlpha {
                role: ColorRole::Accent,
                alpha: 0,
            }),
            radius: 0,
        }
        .rounded_rect_paint()
        .unwrap();
        assert!(empty_border.stroke.is_none());
        assert_eq!(
            (empty_border.x, empty_border.width, empty_border.radius),
            (-5.0, 33.0, 0.0)
        );
    }

    #[derive(Default)]
    struct RecordingDrawSink {
        commands: Vec<NativeDrawCommandOperation>,
    }

    impl NativeDrawCommandSink for RecordingDrawSink {
        fn draw_command(&mut self, command: &NativeDrawCommand) {
            self.commands.push(command.operation());
        }
    }

    fn text_at(value: &str, x: i32, y: i32) -> NativeDrawCommand {
        NativeDrawCommand::Text(NativeDrawTextCommand::new(
            value,
            Rect {
                x,
                y,
                width: 80,
                height: 20,
            },
            SemanticTextStyle::body(),
        ))
    }

    fn background() -> NativeDrawCommand {
        NativeDrawCommand::FillRect {
            rect: Rect {
                x: 0,
                y: 0,
                width: 400,
                height: 300,
            },
            fill: NativeDrawFill::Role(ColorRole::Surface),
        }
    }

    #[test]
    fn plan_damage_covers_old_and_new_bounds_of_changed_commands_only() {
        let previous = NativeDrawPlan::new([
            background(),
            text_at("1.2 MB/s", 20, 40),
            text_at("Title", 20, 10),
        ]);
        let next = NativeDrawPlan::new([
            background(),
            text_at("1.9 MB/s", 30, 60),
            text_at("Title", 20, 10),
        ]);

        assert_eq!(
            native_draw_plan_damage(&previous, &previous.clone()),
            NativeDrawPlanDamage::Unchanged
        );
        assert_eq!(
            native_draw_plan_damage(&previous, &next),
            NativeDrawPlanDamage::Areas(vec![
                Rect {
                    x: 19,
                    y: 39,
                    width: 82,
                    height: 22,
                },
                Rect {
                    x: 29,
                    y: 59,
                    width: 82,
                    height: 22
                }
            ])
        );
    }

    #[test]
    fn sparse_edits_leave_the_unchanged_space_between_them_clean() {
        let middle = background();
        let before =
            NativeDrawPlan::new([text_at("A", 2, 5), middle.clone(), text_at("B", 300, 200)]);
        let after = NativeDrawPlan::new([
            text_at("a", 2, 5),
            text_at("+", 2, 30),
            middle,
            text_at("b", 300, 200),
        ]);
        let NativeDrawPlanDamage::Areas(dirty) = native_draw_plan_damage(&before, &after) else {
            panic!("expected sparse damage")
        };
        assert_eq!(dirty.len(), 3);
        assert!(!dirty
            .iter()
            .any(|r| r.contains(crate::Point { x: 190, y: 100 })));
    }

    #[test]
    fn structural_plan_changes_damage_the_whole_surface() {
        let previous = NativeDrawPlan::new([background(), text_at("A", 0, 0)]);
        let longer = NativeDrawPlan::new([background(), text_at("A", 0, 0), text_at("B", 0, 30)]);
        let clipped = NativeDrawPlan::new([
            NativeDrawCommand::PushClip {
                rect: Rect {
                    x: 0,
                    y: 0,
                    width: 10,
                    height: 10,
                },
            },
            NativeDrawCommand::PopClip,
        ]);
        let reclipped = NativeDrawPlan::new([
            NativeDrawCommand::PushClip {
                rect: Rect {
                    x: 0,
                    y: 0,
                    width: 20,
                    height: 10,
                },
            },
            NativeDrawCommand::PopClip,
        ]);
        let mut rethemed = previous.clone();
        rethemed.theme_mode = crate::ZsuiThemeMode::Dark;

        assert!(matches!(
            native_draw_plan_damage(&previous, &longer),
            NativeDrawPlanDamage::Areas(_)
        ));
        assert_eq!(
            native_draw_plan_damage(&previous, &rethemed),
            NativeDrawPlanDamage::Full
        );
        assert_eq!(
            native_draw_plan_damage(&clipped, &reclipped),
            NativeDrawPlanDamage::Unchanged
        );
    }

    #[test]
    fn insertion_deletion_and_clip_changes_repaint_visible_footprints() {
        let mark = NativeDrawCommand::FillRect {
            rect: Rect {
                x: 20,
                y: 20,
                width: 10,
                height: 10,
            },
            fill: NativeDrawFill::Color(Color::rgba(255, 0, 0, 120)),
        };
        let before = NativeDrawPlan::new([background()]);
        let after = NativeDrawPlan::new([background(), mark.clone()]);
        let expected = NativeDrawPlanDamage::Areas(vec![Rect {
            x: 20,
            y: 20,
            width: 10,
            height: 10,
        }]);
        assert_eq!(native_draw_plan_damage(&before, &after), expected);
        assert_eq!(native_draw_plan_damage(&after, &before), expected);
        let clipped = NativeDrawPlan::new([
            NativeDrawCommand::PushClip {
                rect: Rect {
                    x: 22,
                    y: 22,
                    width: 3,
                    height: 3,
                },
            },
            mark,
            NativeDrawCommand::PopClip,
        ]);
        assert_eq!(
            native_draw_plan_damage(&NativeDrawPlan::default(), &clipped),
            NativeDrawPlanDamage::Areas(vec![Rect {
                x: 22,
                y: 22,
                width: 3,
                height: 3
            }])
        );
        assert_eq!(
            native_draw_plan_damage(&before, &NativeDrawPlan::new([NativeDrawCommand::PopClip])),
            NativeDrawPlanDamage::Full
        );
    }

    #[test]
    fn image_damage_uses_frame_identity_not_decoded_content() {
        let rect = Rect {
            x: 4,
            y: 4,
            width: 2,
            height: 2,
        };
        let image = |frame: ZsImageFrame| {
            NativeDrawPlan::new([NativeDrawCommand::Image(NativeDrawImageCommand::new(
                frame,
                Rect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
                rect,
            ))])
        };
        let frame = ZsImageFrame::from_rgba8(ZsImageFrameId::new(1), 1, 1, vec![9, 9, 9, 255])
            .expect("valid frame");
        let redecoded = ZsImageFrame::from_rgba8(ZsImageFrameId::new(1), 1, 1, vec![9, 9, 9, 255])
            .expect("valid frame");

        assert_eq!(
            native_draw_plan_damage(&image(frame.clone()), &image(frame.clone())),
            NativeDrawPlanDamage::Unchanged
        );
        assert_eq!(
            native_draw_plan_damage(&image(frame), &image(redecoded)),
            NativeDrawPlanDamage::Areas(vec![rect])
        );
    }

    #[test]
    fn paint_bounds_cull_only_drawing_commands() {
        let band = Rect {
            x: 0,
            y: 100,
            width: 400,
            height: 50,
        };
        let above = text_at("Above", 20, 10);
        let inside = text_at("Inside", 20, 120);

        assert!(!rects_intersect(above.paint_bounds().unwrap(), band));
        assert!(rects_intersect(inside.paint_bounds().unwrap(), band));
        assert_eq!(NativeDrawCommand::PopClip.paint_bounds(), None);
    }

    #[test]
    fn color_rgba_text_has_one_canonical_representation() {
        let color = Color::rgba(32, 96, 160, 224);
        assert_eq!(color.hex_rgba(), "#2060A0E0");
        assert_eq!(Color::parse_hex_rgba("#2060A0E0"), Some(color));
        assert_eq!(Color::parse_hex_rgba("#2060a0e0"), None);
        assert_eq!(Color::parse_hex_rgba("#2060A0"), None);
    }

    #[test]
    fn native_draw_plan_keeps_self_draw_command_shape() {
        let rect = Rect {
            x: 8,
            y: 12,
            width: 120,
            height: 32,
        };
        let plan = NativeDrawPlan::new([
            NativeDrawCommand::FillRect {
                rect,
                fill: NativeDrawFill::Role(ColorRole::Surface),
            },
            NativeDrawCommand::RoundRect {
                rect,
                fill: NativeDrawFill::Role(ColorRole::Control),
                stroke: Some(NativeDrawFill::Role(ColorRole::Accent)),
                radius: 8,
            },
            NativeDrawCommand::Text(NativeDrawTextCommand::new(
                "Search",
                rect,
                SemanticTextStyle::body(),
            )),
            NativeDrawCommand::Icon(NativeDrawIconCommand::new(
                ZsIcon::Search,
                rect,
                NativeIconColorMode::ThemeAware,
            )),
            NativeDrawCommand::Image(NativeDrawImageCommand::new(
                ZsImageFrame::from_rgba8(ZsImageFrameId::new(7), 1, 1, vec![255, 0, 0, 255])
                    .unwrap(),
                Rect {
                    x: 0,
                    y: 0,
                    width: 1,
                    height: 1,
                },
                rect,
            )),
        ]);

        assert_eq!(plan.command_count(), 5);
        assert_eq!(plan.text_count(), 1);
        assert_eq!(plan.icon_count(), 1);
        assert_eq!(plan.image_count(), 1);

        let mut sink = RecordingDrawSink::default();
        sink.draw_plan(&plan);
        assert_eq!(
            sink.commands,
            vec![
                NativeDrawCommandOperation::FillRect,
                NativeDrawCommandOperation::RoundRect,
                NativeDrawCommandOperation::DrawText,
                NativeDrawCommandOperation::DrawIcon,
                NativeDrawCommandOperation::DrawImage,
            ]
        );
    }

    #[test]
    fn native_draw_command_operation_names_are_stable() {
        assert_eq!(
            required_native_draw_command_operation_names(),
            vec![
                "draw_fill_rect",
                "draw_stroke_rect",
                "draw_stroke_arc",
                "draw_fill_triangle",
                "draw_round_rect",
                "draw_round_fill",
                "draw_text",
                "draw_icon",
                "draw_image",
                "push_clip",
                "pop_clip",
            ]
        );
    }

    #[test]
    fn image_frame_is_premultiplied_once_and_clones_share_storage() {
        let frame =
            ZsImageFrame::from_rgba8(ZsImageFrameId::new(11), 1, 1, vec![255, 64, 0, 128]).unwrap();
        assert_eq!(frame.premultiplied_bgra8(), &[0, 32, 128, 128]);
        let clone = frame.clone();
        assert_eq!(
            frame.premultiplied_bgra8().as_ptr(),
            clone.premultiplied_bgra8().as_ptr()
        );
        let json = serde_json::to_string(&frame).unwrap();
        let restored: ZsImageFrame = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, frame);
    }

    #[test]
    fn semantic_roles_follow_the_fluent_type_ramp() {
        assert_eq!(
            (TextRole::Caption.size(), TextRole::Caption.line_height()),
            (12.0, 16.0)
        );
        assert_eq!(
            (TextRole::Body.size(), TextRole::Body.line_height()),
            (14.0, 20.0)
        );
        assert_eq!(
            (
                TextRole::BodyLarge.size(),
                TextRole::BodyLarge.line_height()
            ),
            (18.0, 24.0)
        );
        assert_eq!(
            (TextRole::Subtitle.size(), TextRole::Subtitle.line_height()),
            (20.0, 28.0)
        );
        assert_eq!(
            (
                TextRole::WindowTitle.size(),
                TextRole::WindowTitle.line_height()
            ),
            (24.0, 32.0)
        );
        assert_eq!(
            (TextRole::Title.size(), TextRole::Title.line_height()),
            (28.0, 36.0)
        );
        assert_eq!(
            (
                TextRole::TitleLarge.size(),
                TextRole::TitleLarge.line_height()
            ),
            (40.0, 52.0)
        );
        assert_eq!(
            (TextRole::Display.size(), TextRole::Display.line_height()),
            (68.0, 92.0)
        );
        assert_eq!(
            SemanticTextStyle::for_role(TextRole::Title).weight,
            TextWeight::Automatic
        );
    }

    #[test]
    fn semantic_roles_resolve_through_native_desktop_type_ramps() {
        let windows = TextRole::Body.metrics_for(ZsTypographyPlatformStyle::Windows);
        let macos_body = TextRole::Body.metrics_for(ZsTypographyPlatformStyle::Macos);
        let macos_caption = TextRole::Caption.metrics_for(ZsTypographyPlatformStyle::Macos);
        let macos_title = TextRole::Title.metrics_for(ZsTypographyPlatformStyle::Macos);
        let windows_title = TextRole::WindowTitle.metrics_for(ZsTypographyPlatformStyle::Windows);
        let gtk_caption = TextRole::Caption.metrics_for(ZsTypographyPlatformStyle::Gtk);

        assert_eq!((windows.size, windows.line_height), (14.0, 20.0));
        assert_eq!(
            (
                macos_body.size,
                macos_body.line_height,
                macos_body.default_weight
            ),
            (13.0, 16.0, TextWeight::Regular)
        );
        assert_eq!(
            (macos_caption.size, macos_caption.line_height),
            (10.0, 13.0)
        );
        assert_eq!(
            (
                macos_title.size,
                macos_title.line_height,
                macos_title.default_weight
            ),
            (22.0, 26.0, TextWeight::Regular)
        );
        assert_eq!(
            (
                windows_title.size,
                windows_title.line_height,
                windows_title.default_weight
            ),
            (24.0, 32.0, TextWeight::Semibold)
        );
        assert_eq!((gtk_caption.size, gtk_caption.line_height), (11.5, 16.0));
    }

    #[test]
    fn native_typography_profile_owns_role_families_scale_and_vertical_metrics() {
        let profile = NativeTypographyProfile::new(
            ZsTypographyPlatformStyle::Macos,
            "appkit",
            ".AppleSystemUIFont",
            "Menlo",
            ".AppleSystemUIFont",
            1.25,
            "coretext",
        )
        .with_role_families("System Small", "System Display")
        .with_body_vertical_metrics(12.0, 3.0, 1.0);

        assert_eq!(profile.font_family_for(TextRole::Caption), "System Small");
        assert_eq!(profile.font_family_for(TextRole::Title), "System Display");
        assert_eq!(profile.font_family_for(TextRole::Monospace), "Menlo");
        assert_eq!(profile.metrics_for(TextRole::Body).size, 16.25);
        assert_eq!(profile.body_metrics.line_height, 20.0);
        assert_eq!(profile.body_metrics.ascent, Some(12.0));

        let scaled = profile.with_typography_scale(1.5);
        assert_eq!(scaled.body_metrics.size, 19.5);
        assert!((scaled.body_metrics.ascent.expect("ascent") - 14.4).abs() < 0.0001);
    }

    #[test]
    fn native_draw_plan_typography_scale_is_deterministic_and_backward_compatible() {
        let legacy: NativeDrawPlan =
            serde_json::from_str(r#"{"commands":[],"theme_mode":"System"}"#).unwrap();
        assert_eq!(legacy.typography_scale(), 1.0);

        let mut plan = NativeDrawPlan::default();
        plan.set_typography_scale(1.375);
        assert_eq!(plan.typography_scale_per_mille, 1_375);
        assert_eq!(plan.typography_scale(), 1.375);
        plan.set_typography_scale(f32::NAN);
        assert_eq!(plan.typography_scale(), 1.0);
    }
}

#[cfg(test)]
mod icon_geometry_tests {
    use super::*;

    #[test]
    fn icon_glyph_size_does_not_resize_the_interactive_slot() {
        let slot = Rect {
            x: 10,
            y: 20,
            width: 80,
            height: 64,
        };
        for (dpi, expected) in [(96.0, 20), (144.0, 30), (192.0, 40)] {
            let icon = NativeDrawIconCommand::in_slot_for_platform(
                ZsIcon::Save,
                slot,
                crate::ZsIconRole::Toolbar,
                crate::ZsPlatformStyle::Windows,
                crate::Dpi::new(dpi),
                NativeIconColorMode::ThemeAware,
            );
            assert_eq!(icon.bounds.width, expected);
            assert_eq!(icon.bounds.height, expected);
            assert_eq!(icon.bounds.x, slot.x + (slot.width - expected) / 2);
            assert_eq!(icon.bounds.y, slot.y + (slot.height - expected) / 2);
        }
    }

    #[test]
    fn icon_native_images_preserve_aspect_and_center_in_existing_commands() {
        let icon = NativeDrawIconCommand {
            icon: ZsIcon::ChevronRight,
            bounds: Rect {
                x: 0,
                y: 0,
                width: 40,
                height: 40,
            },
            color_mode: NativeIconColorMode::ThemeAware,
            color: ColorRole::PrimaryText,
            custom_color: None,
        };
        assert_eq!(
            icon.fitted_bounds(crate::Size {
                width: 20,
                height: 10
            }),
            Rect {
                x: 0,
                y: 10,
                width: 40,
                height: 20
            }
        );
        assert_eq!(
            icon.fitted_bounds(crate::Size {
                width: 10,
                height: 20
            }),
            Rect {
                x: 10,
                y: 0,
                width: 20,
                height: 40
            }
        );
        assert_eq!(
            icon.fitted_bounds(crate::Size {
                width: 0,
                height: 20
            })
            .width,
            0
        );
    }
}
