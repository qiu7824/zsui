use super::*;

#[test]
fn retained_layout_hits_do_not_allocate_text_or_font_keys() {
    let mut engine = ZsRustTextEngine::new();
    let style = TextStyle::line("sans-serif", 14.0, Color::rgb(0, 0, 0));
    let first = engine.layout("Retained 中文 العربية", &style, 640, 48, 1.0);
    let (_, stats) = crate::test_allocations::measure_retained(|| {
        for _ in 0..100 {
            let cached = engine.layout("Retained 中文 العربية", &style, 640, 48, 1.0);
            assert!(Arc::ptr_eq(&first, &cached));
        }
    });
    assert_eq!(
        stats.allocations, 0,
        "cache hits must borrow text and family names"
    );
    assert_eq!(stats.retained_bytes, 0);
}

#[cfg(windows)]
#[test]
fn shared_font_bytes_keep_window_dpi_caches_and_retained_layouts_independent() {
    let _sharing = font_files::SharingScope::for_windows(3);
    fn pixels(engine: &mut ZsRustTextEngine, layout: &ZsRustTextLayout) -> Vec<u8> {
        let mut pixels = vec![255; 640 * 160 * 4];
        engine
            .composite_bgra(
                layout,
                &mut pixels,
                640,
                160,
                640 * 4,
                Color::rgb(20, 30, 40),
                ZsTextRasterProfile::grayscale(),
            )
            .unwrap();
        pixels
    }
    let mut first =
        ZsRustTextEngine::new().with_line_metric_policy(ZsTextLineMetricPolicy::WindowsDirectWrite);
    let mut second =
        ZsRustTextEngine::new().with_line_metric_policy(ZsTextLineMetricPolicy::WindowsDirectWrite);
    let mut third =
        ZsRustTextEngine::new().with_line_metric_policy(ZsTextLineMetricPolicy::WindowsDirectWrite);
    assert!(Arc::ptr_eq(
        first._font_files.as_ref().unwrap(),
        second._font_files.as_ref().unwrap()
    ));
    assert!(Arc::ptr_eq(
        first._font_files.as_ref().unwrap(),
        third._font_files.as_ref().unwrap()
    ));
    let style = TextStyle::line("Segoe UI", 18.0, Color::rgb(20, 30, 40));
    let original = first.layout("Window 中文 العربية שלום 🦀", &style, 640, 160, 1.0);
    let expected = pixels(&mut first, &original);
    let second_layout = second.layout("Window 中文 العربية שלום 🦀", &style, 640, 160, 2.0);
    let third_layout = third.layout("Window 中文 العربية שלום 🦀", &style, 640, 160, 1.5);
    assert_ne!(expected, pixels(&mut second, &second_layout));
    assert_ne!(expected, pixels(&mut third, &third_layout));
    drop(second);
    drop(third);
    first.clear_layout_cache();
    first.clear_glyph_cache();
    assert_eq!(pixels(&mut first, &original), expected);
    assert!(!original.glyphs().is_empty());
}
