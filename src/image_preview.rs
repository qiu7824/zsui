use std::{
    io::Cursor,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crate::{
    NativeDrawImageCommand, NativeImageInterpolation, Rect, ZsImageFrame, ZsImageFrameId,
    ZsuiError, ZsuiResult,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZsImagePreviewConfig {
    pub max_decoded_bytes: usize,
}

impl Default for ZsImagePreviewConfig {
    fn default() -> Self {
        Self {
            max_decoded_bytes: 128 * 1024 * 1024,
        }
    }
}

impl ZsImagePreviewConfig {
    pub fn max_decoded_bytes(mut self, bytes: usize) -> Self {
        self.max_decoded_bytes = bytes.max(4);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZsImagePreviewSnapshot {
    pub generation: u64,
    pub frame: Option<ZsImageFrame>,
    pub loading: bool,
    pub last_error: Option<ZsuiError>,
}

#[derive(Debug)]
struct DecodeJob {
    generation: u64,
    frame_id: ZsImageFrameId,
    png: Arc<[u8]>,
    target: Option<(u32, u32)>,
}

#[derive(Debug)]
struct PreviewInner {
    config: ZsImagePreviewConfig,
    generation: u64,
    frame: Option<ZsImageFrame>,
    loading: bool,
    last_error: Option<ZsuiError>,
    pending: Option<DecodeJob>,
    shutdown: bool,
}

#[derive(Debug)]
struct PreviewShared {
    inner: Mutex<PreviewInner>,
    wake: Condvar,
}

pub struct ZsImagePreviewState {
    shared: Arc<PreviewShared>,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for ZsImagePreviewState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.lock();
        formatter
            .debug_struct("ZsImagePreviewState")
            .field("generation", &inner.generation)
            .field("frame", &inner.frame)
            .field("loading", &inner.loading)
            .field("last_error", &inner.last_error)
            .finish_non_exhaustive()
    }
}

impl ZsImagePreviewState {
    pub fn new(config: ZsImagePreviewConfig) -> ZsuiResult<Self> {
        let shared = Arc::new(PreviewShared {
            inner: Mutex::new(PreviewInner {
                config,
                generation: 0,
                frame: None,
                loading: false,
                last_error: None,
                pending: None,
                shutdown: false,
            }),
            wake: Condvar::new(),
        });
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("zsui-image-preview".to_string())
            .spawn(move || image_preview_worker(worker_shared))
            .map_err(|error| ZsuiError::host("spawn_image_preview_worker", error.to_string()))?;
        Ok(Self {
            shared,
            worker: Some(worker),
        })
    }

    pub fn set_png(&mut self, frame_id: ZsImageFrameId, png: impl Into<Arc<[u8]>>) -> u64 {
        self.queue_png(frame_id, png.into(), None)
    }

    /// Queues a proportional thumbnail bounded by the given physical pixels.
    /// Invalid dimensions and decode failures are reported by the snapshot.
    pub fn set_png_sized(
        &mut self,
        frame_id: ZsImageFrameId,
        png: impl Into<Arc<[u8]>>,
        max_width: u32,
        max_height: u32,
    ) -> u64 {
        self.queue_png(frame_id, png.into(), Some((max_width, max_height)))
    }

    fn queue_png(
        &mut self,
        frame_id: ZsImageFrameId,
        png: Arc<[u8]>,
        target: Option<(u32, u32)>,
    ) -> u64 {
        let mut inner = self.lock();
        inner.generation = inner.generation.saturating_add(1);
        let generation = inner.generation;
        inner.pending = Some(DecodeJob {
            generation,
            frame_id,
            png,
            target,
        });
        inner.loading = true;
        inner.last_error = None;
        drop(inner);
        self.shared.wake.notify_one();
        generation
    }

    pub fn clear(&mut self) {
        let mut inner = self.lock();
        inner.generation = inner.generation.saturating_add(1);
        inner.frame = None;
        inner.loading = false;
        inner.last_error = None;
        inner.pending = None;
    }

    pub fn snapshot(&self) -> ZsImagePreviewSnapshot {
        let inner = self.lock();
        ZsImagePreviewSnapshot {
            generation: inner.generation,
            frame: inner.frame.clone(),
            loading: inner.loading,
            last_error: inner.last_error.clone(),
        }
    }

    pub fn wait_for_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if !self.snapshot().loading {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn lock(&self) -> MutexGuard<'_, PreviewInner> {
        self.shared
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Default for ZsImagePreviewState {
    fn default() -> Self {
        Self::new(ZsImagePreviewConfig::default())
            .expect("the image preview decoder worker should start")
    }
}

impl Drop for ZsImagePreviewState {
    fn drop(&mut self) {
        {
            let mut inner = self.lock();
            inner.shutdown = true;
            inner.pending = None;
        }
        self.shared.wake.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn image_preview_worker(shared: Arc<PreviewShared>) {
    loop {
        let (job, max_decoded_bytes) = {
            let mut inner = shared
                .inner
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            while inner.pending.is_none() && !inner.shutdown {
                inner = shared
                    .wake
                    .wait(inner)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
            if inner.shutdown {
                return;
            }
            (
                inner.pending.take().expect("pending decode job"),
                inner.config.max_decoded_bytes,
            )
        };

        let result = decode_png(job.frame_id, &job.png, max_decoded_bytes, job.target);
        let mut inner = shared
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if job.generation != inner.generation {
            continue;
        }
        match result {
            Ok(frame) => {
                inner.frame = Some(frame);
                inner.last_error = None;
            }
            Err(error) => inner.last_error = Some(error),
        }
        inner.loading = inner.pending.is_some();
    }
}

pub(crate) fn decode_png_frame(
    frame_id: ZsImageFrameId,
    png: &[u8],
    max_decoded_bytes: usize,
) -> ZsuiResult<ZsImageFrame> {
    decode_png(frame_id, png, max_decoded_bytes, None)
}

impl ZsImageFrame {
    /// Decodes the first PNG frame to fit a physical-pixel box, without
    /// upscaling. The byte limit still guards the source RGBA dimensions.
    pub fn from_png_sized(
        id: ZsImageFrameId,
        bytes: &[u8],
        max_width: u32,
        max_height: u32,
        max_decoded_bytes: usize,
    ) -> ZsuiResult<Self> {
        decode_png(id, bytes, max_decoded_bytes, Some((max_width, max_height)))
    }
}

fn decode_png(
    frame_id: ZsImageFrameId,
    png: &[u8],
    max_decoded_bytes: usize,
    target: Option<(u32, u32)>,
) -> ZsuiResult<ZsImageFrame> {
    if matches!(target, Some((0, _) | (_, 0))) {
        return Err(ZsuiError::invalid_spec(
            "image_preview.target",
            "target dimensions must be positive",
        ));
    }
    let mut decoder = png::Decoder::new(Cursor::new(png));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|error| ZsuiError::invalid_spec("image_preview.png", error.to_string()))?;
    let header = reader.info();
    let decoded_bytes = usize::try_from(header.width)
        .ok()
        .and_then(|width| {
            usize::try_from(header.height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| {
            ZsuiError::invalid_spec("image_preview.png", "decoded dimensions overflow")
        })?;
    if decoded_bytes > max_decoded_bytes {
        return Err(ZsuiError::invalid_spec(
            "image_preview.png",
            format!("decoded image requires {decoded_bytes} bytes; limit is {max_decoded_bytes}"),
        ));
    }

    let channels = match reader.output_color_type().0 {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        png::ColorType::Indexed => {
            return Err(ZsuiError::invalid_spec(
                "image_preview.png",
                "indexed PNG data was not expanded by the decoder",
            ))
        }
    };
    let decode_error =
        |error: png::DecodingError| ZsuiError::invalid_spec("image_preview.png", error.to_string());
    // Ordinary PNGs can be reduced one scanline at a time. Adam7 passes
    // and APNG subframes need the decoder's reconstruction step first.
    if !header.interlaced && header.frame_control.is_none() {
        let source = (header.width, header.height);
        if let Some(size) = thumbnail_size(source, target) {
            let frame = reduce_png_rows(frame_id, source, size, channels, |row| {
                reader.read_row(row).map_err(decode_error)?.ok_or_else(|| {
                    ZsuiError::invalid_spec("image_preview.png", "incomplete PNG frame")
                })?;
                Ok(())
            })?;
            // Consume the end of the compressed stream and check for errors.
            reader.next_row().map_err(decode_error)?;
            return Ok(frame);
        }
    }
    let output_size = reader.output_buffer_size().ok_or_else(|| {
        ZsuiError::invalid_spec("image_preview.png", "PNG output size is unavailable")
    })?;
    let mut decoded = vec![0; output_size];
    let info = reader.next_frame(&mut decoded).map_err(decode_error)?;
    decoded.truncate(info.buffer_size());
    let source = (info.width, info.height);
    if let Some(size) = thumbnail_size(source, target) {
        let mut rows = decoded.chunks_exact(info.line_size);
        return reduce_png_rows(frame_id, source, size, channels, |row| {
            row.copy_from_slice(rows.next().ok_or_else(|| {
                ZsuiError::invalid_spec("image_preview.png", "incomplete PNG frame")
            })?);
            Ok(())
        });
    }
    if channels < 4 {
        // Expand back to front in the decoder buffer so unread source pixels
        // survive. The header check above already bounds the RGBA allocation.
        let pixels = decoded.len() / channels;
        decoded.resize(pixels * 4, 0);
        for i in (0..pixels).rev() {
            let src = i * channels;
            let first = decoded[src];
            let pixel = match channels {
                1 => [first, first, first, 255],
                2 => [first, first, first, decoded[src + 1]],
                _ => [first, decoded[src + 1], decoded[src + 2], 255],
            };
            decoded[i * 4..i * 4 + 4].copy_from_slice(&pixel);
        }
    }
    ZsImageFrame::from_rgba8(frame_id, info.width, info.height, decoded)
}

fn thumbnail_size((w, h): (u32, u32), target: Option<(u32, u32)>) -> Option<(u32, u32)> {
    let (max_w, max_h) = target?;
    if w <= max_w && h <= max_h {
        return None;
    }
    let scaled = |value: u32, limit: u32, basis: u32| {
        ((u64::from(value) * u64::from(limit) + u64::from(basis / 2)) / u64::from(basis)).max(1)
            as u32
    };
    if u64::from(max_w) * u64::from(h) <= u64::from(max_h) * u64::from(w) {
        Some((max_w, scaled(h, max_w, w)))
    } else {
        Some((scaled(w, max_h, h), max_h))
    }
}

// Average source pixels in premultiplied space so transparent colors cannot
// bleed into the icon. Each source row is consumed once, including odd edges.
fn reduce_png_rows(
    id: ZsImageFrameId,
    (width, height): (u32, u32),
    (out_w, out_h): (u32, u32),
    channels: usize,
    mut read: impl FnMut(&mut [u8]) -> ZsuiResult<()>,
) -> ZsuiResult<ZsImageFrame> {
    // All dimensions are bounded by the checked source RGBA size.
    let mut row = vec![0; width as usize * channels];
    let mut sums = vec![[0u64; 4]; out_w as usize];
    let mut pixels = Vec::with_capacity(out_w as usize * out_h as usize * 4);
    let edge = |i: u32, src: u32, dst: u32| (u64::from(i) * u64::from(src) / u64::from(dst)) as u32;
    let mut top = 0;
    for y in 1..=out_h {
        let bottom = edge(y, height, out_h);
        sums.fill([0; 4]);
        for _ in top..bottom {
            read(&mut row)?;
            let mut start = 0;
            for (column, sum) in sums.iter_mut().enumerate() {
                let end = edge(column as u32 + 1, width, out_w) as usize * channels;
                for p in row[start..end].chunks_exact(channels) {
                    let [r, g, b, a] = match p {
                        [v] => [*v, *v, *v, 255],
                        [v, a] => [*v, *v, *v, *a],
                        [r, g, b] => [*r, *g, *b, 255],
                        [r, g, b, a] => [*r, *g, *b, *a],
                        _ => unreachable!(),
                    };
                    for (total, value) in sum.iter_mut().zip([b, g, r, 255]) {
                        *total += u64::from(value) * u64::from(a);
                    }
                }
                start = end;
            }
        }
        let mut left = 0;
        for (column, sum) in sums.iter().enumerate() {
            let right = edge(column as u32 + 1, width, out_w);
            let divisor = u64::from(bottom - top) * u64::from(right - left) * 255;
            pixels.extend(sum.map(|total| ((total + divisor / 2) / divisor) as u8));
            left = right;
        }
        top = bottom;
    }
    ZsImageFrame::from_premultiplied_bgra8(id, out_w, out_h, pixels)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZsImageFit {
    Contain,
    Cover,
    Stretch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZsImageRenderGeometry {
    pub source: Rect,
    pub bounds: Rect,
}

pub fn zs_image_render_geometry(
    frame: &ZsImageFrame,
    bounds: Rect,
    fit: ZsImageFit,
) -> Option<ZsImageRenderGeometry> {
    if bounds.width <= 0 || bounds.height <= 0 || frame.width() == 0 || frame.height() == 0 {
        return None;
    }
    let source_width = i32::try_from(frame.width()).ok()?;
    let source_height = i32::try_from(frame.height()).ok()?;
    let full_source = Rect {
        x: 0,
        y: 0,
        width: source_width,
        height: source_height,
    };
    match fit {
        ZsImageFit::Stretch => Some(ZsImageRenderGeometry {
            source: full_source,
            bounds,
        }),
        ZsImageFit::Contain => {
            let scale = (f64::from(bounds.width) / f64::from(source_width))
                .min(f64::from(bounds.height) / f64::from(source_height));
            let width = (f64::from(source_width) * scale).round().max(1.0) as i32;
            let height = (f64::from(source_height) * scale).round().max(1.0) as i32;
            Some(ZsImageRenderGeometry {
                source: full_source,
                bounds: Rect {
                    x: bounds.x + (bounds.width - width) / 2,
                    y: bounds.y + (bounds.height - height) / 2,
                    width,
                    height,
                },
            })
        }
        ZsImageFit::Cover => {
            let destination_ratio = f64::from(bounds.width) / f64::from(bounds.height);
            let source_ratio = f64::from(source_width) / f64::from(source_height);
            let source = if source_ratio > destination_ratio {
                let width = (f64::from(source_height) * destination_ratio)
                    .round()
                    .clamp(1.0, f64::from(source_width)) as i32;
                Rect {
                    x: (source_width - width) / 2,
                    y: 0,
                    width,
                    height: source_height,
                }
            } else {
                let height = (f64::from(source_width) / destination_ratio)
                    .round()
                    .clamp(1.0, f64::from(source_height)) as i32;
                Rect {
                    x: 0,
                    y: (source_height - height) / 2,
                    width: source_width,
                    height,
                }
            };
            Some(ZsImageRenderGeometry { source, bounds })
        }
    }
}

pub fn zs_image_native_draw_command(
    frame: ZsImageFrame,
    bounds: Rect,
    fit: ZsImageFit,
    interpolation: NativeImageInterpolation,
) -> Option<NativeDrawImageCommand> {
    let geometry = zs_image_render_geometry(&frame, bounds, fit)?;
    Some(
        NativeDrawImageCommand::new(frame, geometry.source, geometry.bounds)
            .interpolation(interpolation),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32, rgba: &[u8]) -> Arc<[u8]> {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(rgba).unwrap();
        }
        Arc::from(bytes)
    }

    #[test]
    fn png_channel_expansion_and_premultiplication_preserve_all_pixels() {
        for (kind, input, expected) in [
            (
                png::ColorType::Grayscale,
                vec![32, 200],
                [32, 32, 32, 255, 200, 200, 200, 255],
            ),
            (
                png::ColorType::GrayscaleAlpha,
                vec![32, 128, 200, 0],
                [16, 16, 16, 128, 0, 0, 0, 0],
            ),
            (
                png::ColorType::Rgb,
                vec![255, 0, 7, 10, 20, 30],
                [7, 0, 255, 255, 30, 20, 10, 255],
            ),
            (
                png::ColorType::Rgba,
                vec![255, 0, 7, 128, 10, 20, 30, 255],
                [4, 0, 128, 128, 30, 20, 10, 255],
            ),
        ] {
            let mut bytes = Vec::new();
            {
                let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
                encoder.set_color(kind);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(&input)
                    .unwrap();
            }
            assert!(decode_png_frame(ZsImageFrameId(11), &bytes, 7).is_err());
            let frame = decode_png_frame(ZsImageFrameId(11), &bytes, 8).unwrap();
            assert_eq!(frame.premultiplied_bgra8(), expected, "{kind:?}");
        }
    }

    #[test]
    fn loading_snapshot_never_exposes_a_partial_frame_during_atomic_swap() {
        let mut preview = ZsImagePreviewState::default();
        preview.set_png(ZsImageFrameId::new(1), png(1, 1, &[255, 0, 0, 255]));
        assert!(preview.wait_for_idle(Duration::from_secs(1)));
        assert_eq!(
            preview.snapshot().frame.unwrap().id(),
            ZsImageFrameId::new(1)
        );

        preview.set_png(ZsImageFrameId::new(2), png(1, 1, &[0, 255, 0, 255]));
        let transition = preview.snapshot();
        // The decoder is intentionally asynchronous. A one-pixel PNG can
        // finish before this thread reacquires the mutex, so scheduling is
        // not part of the contract: while loading we retain frame 1, and if
        // the atomic swap already completed we expose the complete frame 2.
        assert_eq!(
            transition.frame.unwrap().id(),
            if transition.loading {
                ZsImageFrameId::new(1)
            } else {
                ZsImageFrameId::new(2)
            }
        );
        assert!(transition.last_error.is_none());
        assert!(preview.wait_for_idle(Duration::from_secs(1)));
        assert_eq!(
            preview.snapshot().frame.unwrap().id(),
            ZsImageFrameId::new(2)
        );
    }

    #[test]
    fn cover_and_contain_geometry_preserve_aspect_ratio() {
        let frame =
            ZsImageFrame::from_rgba8(ZsImageFrameId::new(1), 400, 200, vec![255; 400 * 200 * 4])
                .unwrap();
        let bounds = Rect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        };
        let contain = zs_image_render_geometry(&frame, bounds, ZsImageFit::Contain).unwrap();
        assert_eq!(contain.bounds.height, 50);
        assert_eq!(contain.bounds.y, 25);
        let cover = zs_image_render_geometry(&frame, bounds, ZsImageFit::Cover).unwrap();
        assert_eq!(cover.source.width, 200);
        assert_eq!(cover.source.x, 100);
    }

    #[test]
    fn sized_png_retains_only_the_requested_icon_and_guards_source_dimensions() {
        let bytes = png(1024, 1024, &[255, 64, 0, 128].repeat(1024 * 1024));
        let limit = 1024 * 1024 * 4;
        let frame = crate::stable::ImageFrame::from_png_sized(8, &bytes, 16, 16, limit).unwrap();
        assert_eq!(
            (frame.width(), frame.height(), frame.decoded_bytes()),
            (16, 16, 1024)
        );
        assert!(crate::stable::ImageFrame::from_png_sized(8, &bytes, 16, 16, limit - 1).is_err());
        assert!(crate::stable::ImageFrame::from_png_sized(8, &bytes, 0, 16, limit).is_err());
        assert!(crate::stable::ImageFrame::from_png_sized(
            8,
            &bytes[..bytes.len() / 2],
            16,
            16,
            limit
        )
        .is_err());
    }

    #[test]
    fn sized_png_filters_transparency_and_includes_odd_edges_without_upscaling() {
        let bytes = png(3, 1, &[255, 0, 0, 255, 0, 255, 0, 0, 0, 0, 255, 255]);
        let id = ZsImageFrameId::new(7);
        let frame = ZsImageFrame::from_png_sized(id, &bytes, 1, 1, 12).unwrap();
        assert_eq!(frame.premultiplied_bgra8(), &[85, 0, 85, 170]);
        let original = ZsImageFrame::from_png_sized(id, &bytes, 128, 128, 12).unwrap();
        assert_eq!((original.width(), original.height()), (3, 1));
        assert_eq!(
            original.premultiplied_bgra8(),
            decode_png_frame(id, &bytes, 12)
                .unwrap()
                .premultiplied_bgra8()
        );
    }

    #[test]
    fn preview_applies_target_per_generation_and_keeps_last_frame_on_failure() {
        let bytes = png(4, 8, &[64; 4 * 8 * 4]);
        let mut preview = ZsImagePreviewState::default();
        preview.set_png_sized(ZsImageFrameId(1), bytes.clone(), 4, 4);
        assert!(preview.wait_for_idle(Duration::from_secs(2)));
        let small = preview.snapshot().frame.unwrap();
        assert_eq!((small.width(), small.height()), (2, 4));
        preview.set_png_sized(ZsImageFrameId(2), bytes.clone(), 1, 0);
        assert!(preview.wait_for_idle(Duration::from_secs(2)));
        let failed = preview.snapshot();
        assert!(failed.last_error.is_some());
        assert_eq!(failed.frame.unwrap().id(), small.id());
        preview.set_png(ZsImageFrameId(3), bytes);
        assert!(preview.wait_for_idle(Duration::from_secs(2)));
        let full = preview.snapshot().frame.unwrap();
        assert_eq!((full.width(), full.height()), (4, 8));
    }

    #[test]
    fn decoded_byte_limit_rejects_large_frames_before_allocation() {
        let bytes = png(2, 2, &[255; 16]);
        let error = decode_png_frame(ZsImageFrameId::new(1), &bytes, 8).unwrap_err();
        assert!(matches!(error, ZsuiError::InvalidSpec { .. }));
    }
}
