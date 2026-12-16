#[cfg(any(feature = "grid", feature = "canvas"))]
use super::Dp;
use super::Element;

/// A fixed logical dimension or a positive fractional weight.
#[cfg(feature = "grid")]
#[derive(Clone, Copy)]
pub enum GridTrack {
    /// A track with an explicit length.
    Fixed(Dp),
    /// A share of available space.
    Fraction(std::num::NonZeroU16),
}

#[cfg(feature = "grid")]
impl GridTrack {
    /// One flexible share.
    pub const FLEX: Self = Self::Fraction(std::num::NonZeroU16::MIN);
    fn into_raw(self) -> crate::ZsGridTrack {
        match self {
            Self::Fixed(size) => crate::ZsGridTrack::fixed(size.into()),
            Self::Fraction(weight) => crate::ZsGridTrack::fraction(
                crate::ZsGridFraction::new(weight.get()).expect("positive grid fraction"),
            ),
        }
    }
}

/// Arranges elements in explicit zero-based (row, column, element) cells.
#[cfg(feature = "grid")]
pub fn grid<M>(
    columns: impl IntoIterator<Item = GridTrack>,
    rows: impl IntoIterator<Item = GridTrack>,
    cells: impl IntoIterator<Item = (usize, usize, Element<M>)>,
) -> Element<M> {
    Element::from_raw(crate::grid(
        columns.into_iter().map(GridTrack::into_raw),
        rows.into_iter().map(GridTrack::into_raw),
        cells
            .into_iter()
            .map(|(row, column, element)| crate::ZsGridCell::new(row, column, element.into_raw())),
    ))
}

/// Fits equal-width columns to the container's current inner width. Children
/// flow in declaration order and each row is as tall as its tallest child.
/// The requested width is a wrapping threshold. A single column may shrink
/// further, subject to child minimums. Resizing preserves child identity.
#[cfg(feature = "grid")]
pub fn responsive_grid<M>(
    min_column_width: Dp,
    children: impl IntoIterator<Item = Element<M>>,
) -> Element<M> {
    Element::from_raw(crate::responsive_grid(
        min_column_width.into(),
        children.into_iter().map(Element::into_raw),
    ))
}

#[cfg(feature = "grid")]
impl<M> Element<M> {
    /// Limits a responsive grid to at least one and at most `count` columns.
    pub fn max_columns(mut self, count: usize) -> Self {
        self.inner = self.inner.max_columns(count);
        self
    }

    /// Overrides horizontal spacing between grid cells.
    pub fn column_gap(mut self, gap: Dp) -> Self {
        self.inner = self.inner.column_gap(gap.into());
        self
    }

    /// Overrides vertical spacing between grid cells.
    pub fn row_gap(mut self, gap: Dp) -> Self {
        self.inner = self.inner.row_gap(gap.into());
        self
    }
}

/// An immutable decoded image. Cloning shares the pixel storage.
#[cfg(feature = "image-preview")]
#[derive(Clone)]
pub struct ImageFrame(crate::ZsImageFrame);

#[cfg(feature = "image-preview")]
impl ImageFrame {
    /// Fits a PNG into positive physical-pixel bounds while preserving its
    /// aspect ratio. Smaller images are never enlarged. The byte limit guards
    /// the original RGBA dimensions even when the retained image is smaller.
    pub fn from_png_sized(
        id: u64,
        bytes: &[u8],
        max_width: u32,
        max_height: u32,
        max_decoded_bytes: usize,
    ) -> Result<Self, super::Error> {
        crate::ZsImageFrame::from_png_sized(
            crate::ZsImageFrameId::new(id),
            bytes,
            max_width,
            max_height,
            max_decoded_bytes,
        )
        .map(Self)
        .map_err(super::Error)
    }

    /// Width of the decoded frame in physical pixels.
    pub fn width(&self) -> u32 {
        self.0.width()
    }

    /// Height of the decoded frame in physical pixels.
    pub fn height(&self) -> u32 {
        self.0.height()
    }

    /// Decodes a PNG within the given RGBA byte budget; the ID identifies this frame.
    pub fn from_png(id: u64, bytes: &[u8], max_decoded_bytes: usize) -> Result<Self, super::Error> {
        crate::image_preview::decode_png_frame(
            crate::ZsImageFrameId::new(id),
            bytes,
            max_decoded_bytes,
        )
        .map(Self)
        .map_err(super::Error)
    }

    /// Size of the shared decoded pixels in bytes.
    pub fn decoded_bytes(&self) -> usize {
        self.0.decoded_bytes()
    }
}

/// A byte-bounded, application-owned cache for images loaded on demand.
/// Include the image revision in the key, or remove the key when its source changes.
#[cfg(feature = "image-preview")]
pub struct ImageFrameCache<K>(crate::ZsImageFrameCache<K>);

#[cfg(feature = "image-preview")]
impl<K: Clone + Eq + std::hash::Hash> ImageFrameCache<K> {
    /// Sets separate limits for total decoded bytes and number of entries.
    pub fn new(max_decoded_bytes: usize, max_entries: usize) -> Self {
        Self(crate::ZsImageFrameCache::with_limits(
            max_decoded_bytes,
            max_entries,
        ))
    }
    /// Returns a shared frame and updates its recency.
    pub fn get(&mut self, key: &K) -> Option<ImageFrame> {
        self.0.get(key).map(ImageFrame)
    }
    /// Retains a decoded frame when it fits the configured limits.
    pub fn insert(&mut self, key: K, frame: ImageFrame) -> bool {
        self.0.insert(key, frame.0)
    }
    /// Number of retained entries.
    pub fn len(&self) -> usize {
        self.0.len()
    }
    /// Whether there are no retained entries.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// Calls the decoder only on a miss. Oversized frames are returned uncached.
    pub fn get_or_try_insert_with<E>(
        &mut self,
        key: K,
        decode: impl FnOnce() -> Result<ImageFrame, E>,
    ) -> Result<ImageFrame, E> {
        self.0
            .get_or_try_insert_with(key, || decode().map(|frame| frame.0))
            .map(ImageFrame)
    }
    /// Evicts an old source revision.
    pub fn remove(&mut self, key: &K) -> Option<ImageFrame> {
        self.0.remove(key).map(ImageFrame)
    }
    /// Changes the cache budget and evicts immediately when needed.
    pub fn set_byte_budget(&mut self, bytes: usize) {
        self.0.set_byte_budget(bytes);
    }
    /// Returns the total decoded bytes charged to this cache.
    pub fn decoded_bytes(&self) -> usize {
        self.0.decoded_bytes()
    }
    /// Drops all cache-owned frames without invalidating images in a current View.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// How the decoded image fits its allocated rectangle.
#[cfg(feature = "image-preview")]
pub use crate::ZsImageFit as ImageFit;

/// Displays an immutable image using a specified fit.
#[cfg(feature = "image-preview")]
pub fn image<M: Clone>(frame: ImageFrame, fit: ImageFit) -> Element<M> {
    Element::from_raw(crate::image(frame.0).image_fit(fit))
}

/// A semantic drawing color resolved by the current theme.
#[cfg(feature = "canvas")]
pub use crate::ColorRole as CanvasColor;

/// A native drawing scene in local logical coordinates.
#[cfg(feature = "canvas")]
#[derive(Default)]
pub struct CanvasScene(crate::ZsCanvasScene);

#[cfg(feature = "canvas")]
impl CanvasScene {
    /// Fills a rectangle with a palette role in declaration order.
    pub fn fill_rect(self, x: Dp, y: Dp, width: Dp, height: Dp, color: CanvasColor) -> Self {
        let rect = crate::ZsCanvasRect::new(x.into(), y.into(), width.into(), height.into());
        Self(self.0.with(crate::ZsCanvasPrimitive::fill_rect(
            rect,
            crate::NativeDrawFill::role(color),
        )))
    }
}

/// Creates a drawing surface from its allocated logical width and height.
#[cfg(feature = "canvas")]
pub fn canvas_with<M>(build: impl Fn(Dp, Dp) -> CanvasScene + Send + Sync + 'static) -> Element<M> {
    Element::from_raw(crate::canvas_with(move |cx| {
        let size = cx.size();
        build(Dp::new(size.width.0), Dp::new(size.height.0)).0
    }))
}

#[cfg(all(test, feature = "image-preview", feature = "grid", feature = "canvas"))]
mod tests {
    use super::*;
    use crate::{Dpi, NativeDrawCommand, Rect, View, ViewLayoutCx, ViewPaintCx};

    #[test]
    fn stable_grid_composes_a_png_and_size_aware_native_drawing() {
        let mut png = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png, 2, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[255; 8])
                .unwrap();
        }
        assert!(ImageFrame::from_png(1, &png, 7).is_err());
        let frame = ImageFrame::from_png(1, &png, 8).unwrap();
        let drawing = canvas_with(|width, height| {
            CanvasScene::default().fill_rect(
                Dp::new(0.0),
                Dp::new(0.0),
                width,
                height,
                CanvasColor::Accent,
            )
        });
        let mut widget = grid::<()>(
            [GridTrack::Fixed(Dp::new(64.0)), GridTrack::FLEX],
            [GridTrack::FLEX],
            [(0, 0, image(frame, ImageFit::Contain)), (0, 1, drawing)],
        )
        .into_raw();
        let dpi = Dpi::standard();
        widget.layout(&mut ViewLayoutCx::new(
            Rect {
                x: 0,
                y: 0,
                width: 160,
                height: 80,
            },
            dpi,
        ));
        let mut paint = ViewPaintCx::new(dpi);
        widget.paint(&mut paint);
        assert!(paint.plan().commands.iter().any(|c| matches!(c,
            NativeDrawCommand::Image(i) if i.bounds.width == 64 && i.bounds.height == 32)));
        assert!(paint.plan().commands.iter().any(|c| matches!(c,
            NativeDrawCommand::FillRect{rect,fill:crate::NativeDrawFill::Role(CanvasColor::Accent)}
                if *rect == Rect{x:64,y:0,width:96,height:80})));
    }
}
