//! Versioned monochrome icon data. Each layer is a little-endian u16 side
//! followed by side² bytes of row-major alpha. No file or decoder at paint time.
use super::*;

const MAGIC: &[u8] = b"ZIM\x01";
const MAX_LAYERS: usize = 16;
const MAX_BYTES: usize = 1024 * 1024;

fn invalid(message: &str) -> ZsuiError {
    ZsuiError::invalid_spec("icon.mask", message)
}

fn area(side: u16) -> ZsuiResult<usize> {
    if !(1..=512).contains(&side) {
        return Err(invalid("each mask side must be between 1 and 512 pixels"));
    }
    Ok(usize::from(side).pow(2))
}

/// Validate the entire pack, including unused layers. Prefer the first layer
/// large enough to avoid enlargement, or the largest available layer.
fn select(data: &[u8], requested: usize) -> ZsuiResult<(usize, &[u8])> {
    if data.len() > MAX_BYTES {
        return Err(invalid("mask data exceeds 1 MiB"));
    }
    let mut remaining = data
        .strip_prefix(MAGIC)
        .ok_or_else(|| invalid("bad mask header or version"))?;
    let mut best = None;
    let mut previous = 0;
    let mut count = 0;
    while !remaining.is_empty() {
        let [lo, hi, rest @ ..] = remaining else {
            return Err(invalid("truncated mask size"));
        };
        let side = u16::from_le_bytes([*lo, *hi]);
        count += 1;
        if side <= previous || count > MAX_LAYERS {
            return Err(invalid(
                "expected at most 16 strictly increasing mask sizes",
            ));
        }
        let len = area(side)?;
        let pixels = rest
            .get(..len)
            .ok_or_else(|| invalid("truncated mask pixels"))?;
        if best.is_none() || usize::from(previous) < requested {
            best = Some((usize::from(side), pixels));
        }
        previous = side;
        remaining = &rest[len..];
    }
    best.ok_or_else(|| invalid("a mask pack needs at least one layer"))
}

impl IconAsset {
    /// Creates an icon from one square, row-major, 8-bit coverage mask.
    pub fn from_alpha_mask(
        id: IconAssetId,
        side: u16,
        alpha: &[u8],
        license: impl Into<String>,
    ) -> ZsuiResult<Self> {
        if alpha.len() != area(side)? {
            return Err(invalid("mask length does not match its side"));
        }
        let mut data = Vec::with_capacity(MAGIC.len() + 2 + alpha.len());
        data.extend_from_slice(MAGIC);
        data.extend_from_slice(&side.to_le_bytes());
        data.extend_from_slice(alpha);
        Self::from_mask_pack(id, data, license)
    }

    /// Loads precompiled monochrome artwork, e.g. `include_bytes!("save.zim").as_slice()`.
    /// Static source bytes are borrowed and all layers are validated at load time.
    pub fn from_mask_pack(
        id: IconAssetId,
        bytes: impl Into<Cow<'static, [u8]>>,
        license: impl Into<String>,
    ) -> ZsuiResult<Self> {
        let bytes = bytes.into();
        select(&bytes, 0)?;
        Self::build(
            id,
            license.into(),
            IconData::Masks(bytes),
            PreparedIcon::Masks,
        )
    }

    /// Compiles 1–16 physical sizes into a portable alpha-only asset.
    /// Use from a build script with `custom-icons` or `path-icons`. Each layer
    /// keeps the original antialiasing and opacity, discarding RGB colors.
    #[cfg(feature = "path-icons")]
    pub fn to_mask_pack(&self, sizes: &[u16]) -> ZsuiResult<Vec<u8>> {
        if sizes.is_empty() || sizes.len() > MAX_LAYERS {
            return Err(invalid("expected between 1 and 16 mask sizes"));
        }
        let mut sizes = sizes.to_vec();
        sizes.sort_unstable();
        if sizes.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(invalid("duplicate mask size"));
        }
        let mut bytes = MAGIC.len();
        for &side in &sizes {
            bytes += 2 + area(side)?;
        }
        if bytes > MAX_BYTES {
            return Err(invalid("mask data exceeds 1 MiB"));
        }
        let mut data = Vec::with_capacity(bytes);
        data.extend_from_slice(MAGIC);
        for side in sizes {
            let px = u32::from(side);
            let frame = self.rasterize(px, px, Color::rgb(255, 255, 255), false)?;
            data.extend_from_slice(&side.to_le_bytes());
            data.extend(
                frame
                    .premultiplied_bgra8()
                    .chunks_exact(4)
                    .map(|pixel| pixel[3]),
            );
        }
        Ok(data)
    }
}

pub(super) fn render(data: &[u8], width: u32, height: u32) -> ZsuiResult<Vec<u8>> {
    let (w, h) = (width as usize, height as usize);
    let side = w.min(h);
    let (src, pixels) = select(data, side)?;
    let mut output = vec![0; w * h * 4];
    let (x0, y0) = ((w - side) / 2, (h - side) / 2);
    for y in 0..side {
        for x in 0..side {
            let alpha = if src == side {
                pixels[y * src + x]
            } else {
                // Sample coverage at pixel centres before tinting. Never
                // interpolate premultiplied foreground from another theme.
                let coordinate = |p: usize| {
                    let f = ((p as f32 + 0.5) * src as f32 / side as f32 - 0.5)
                        .clamp(0.0, (src - 1) as f32);
                    (f as usize, (f as usize + 1).min(src - 1), f.fract())
                };
                let (left, right, dx) = coordinate(x);
                let (top, bottom, dy) = coordinate(y);
                let row = |i: usize| {
                    f32::from(pixels[i * src + left]) * (1.0 - dx)
                        + f32::from(pixels[i * src + right]) * dx
                };
                (row(top) * (1.0 - dy) + row(bottom) * dy).round() as u8
            };
            output[((y0 + y) * w + x0 + x) * 4 + 3] = alpha;
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_variants_track_backing_scale_without_changing_layout_or_high_contrast() {
        let data: &'static [u8] = b"ZIM\x01\x01\x00\x10\x02\x00\xff\xff\xff\xff";
        let icon = NativeDrawVectorIcon {
            asset: IconAsset::from_mask_pack(IconAssetId(11), data, "Owned").unwrap(),
            bounds: Rect {
                x: 4,
                y: 6,
                width: 1,
                height: 1,
            },
            color: crate::ColorRole::PrimaryText,
            custom_color: Some(Color::rgb(255, 0, 0)),
            color_mode: NativeIconColorMode::Original,
        };
        let normal = icon
            .image_at_scale(Color::rgb(0, 255, 0), false, 1.0)
            .unwrap();
        let retina = icon
            .image_at_scale(Color::rgb(0, 255, 0), true, 2.0)
            .unwrap();
        assert_eq!(normal.frame.premultiplied_bgra8(), &[0, 0, 16, 16]);
        assert_eq!(retina.bounds, normal.bounds);
        assert_eq!(retina.source.width, 2);
        assert_eq!(&retina.frame.premultiplied_bgra8()[..4], &[0, 255, 0, 255]);
    }

    #[test]
    fn static_masks_validate_every_layer_and_tint_at_native_size() {
        let id = IconAssetId(90);
        let pack: &'static [u8] = b"ZIM\x01\x01\x00\x20\x02\x00\x00\xff\x7f\x80";
        let asset = IconAsset::from_mask_pack(id, pack, "Owned").unwrap();
        let tint = Color::rgba(200, 80, 40, 128);
        let frame = asset.rasterize(2, 2, tint, true).unwrap();
        assert_eq!(&frame.premultiplied_bgra8()[4..8], &[20, 40, 100, 128]);
        assert_eq!(
            asset
                .rasterize(1, 1, tint, false)
                .unwrap()
                .premultiplied_bgra8()[3],
            16
        );
        assert_eq!(
            asset
                .rasterize(3, 3, tint, false)
                .unwrap()
                .premultiplied_bgra8()[19],
            64
        );
        assert!(asset
            .rasterize(2, 2, tint, false)
            .unwrap()
            .is_same_frame(&frame));
        asset.clear_raster_cache();
        assert!(!asset
            .rasterize(2, 2, tint, false)
            .unwrap()
            .is_same_frame(&frame));
        let wire = serde_json::to_string(&asset).unwrap();
        assert_eq!(asset, serde_json::from_str::<IconAsset>(&wire).unwrap());
        assert!(IconAsset::from_alpha_mask(id, 2, &[255], "Owned").is_err());
        assert!(IconAsset::from_alpha_mask(id, 1, &[255], " ").is_err());
        for bad in [
            b"ZIM\x01".as_slice(),
            b"ZIM\x02\x01\0\xff",
            b"ZIM\x01\x01\0\xff\x01\0\xff",
            b"ZIM\x01\x01\0\xff\x02",
            &pack[..pack.len() - 1],
        ] {
            assert!(IconAsset::from_mask_pack(id, bad.to_vec(), "Owned").is_err());
        }
        assert!(
            serde_json::from_str::<IconAsset>(r#"{"id":1,"masks":[0],"license":"Owned"}"#).is_err()
        );
    }

    #[cfg(feature = "custom-icons")]
    #[test]
    fn precompiled_masks_match_svg_coverage_at_each_dpi_and_keep_legacy_json() {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path d="M1 12 L8 1 L15 12 Z" opacity="0.8"/></svg>"#;
        let original = IconAsset::from_svg(IconAssetId(7), svg, "Owned").unwrap();
        let legacy = serde_json::json!({"id":7,"svg":svg,"license":"Owned"});
        assert_eq!(serde_json::to_value(&original).unwrap(), legacy);
        assert_eq!(
            serde_json::from_value::<IconAsset>(legacy).unwrap(),
            original
        );
        let sizes = [16, 20, 24, 32, 40, 48];
        let data = original.to_mask_pack(&sizes).unwrap();
        let packed = IconAsset::from_mask_pack(original.id(), data, "Owned").unwrap();
        for side in sizes.map(u32::from) {
            for tint in [Color::rgb(255, 255, 255), Color::rgba(10, 60, 90, 176)] {
                let a = original.rasterize(side, side, tint, false).unwrap();
                let b = packed.rasterize(side, side, tint, false).unwrap();
                assert_eq!(a.premultiplied_bgra8(), b.premultiplied_bgra8());
            }
        }
        assert!(original.to_mask_pack(&[12, 12]).is_err());
        assert!(original.to_mask_pack(&[510, 511, 512, 509, 508]).is_err());
    }
}
