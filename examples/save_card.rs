#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use std::sync::Arc;
use zsui::ui_document::{UiBindingManifest, UiDocument, UiValueType};
use zsui::ui_document_runtime::ui_document_view_with;
use zsui::{
    column, live_view_runtime, memoized_by, native_window, text, AppCx, Dp, Dpi, NativeDrawCommand,
    Point, Rect, WidgetId,
};

#[derive(Clone)]
enum Msg {
    Save,
}

fn update(count: &mut u32, Msg::Save: Msg, _: &mut AppCx) {
    *count = count.saturating_add(1);
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    run(std::env::args().any(|arg| arg == "--verify"))
}

fn run(verify: bool) -> Result<(), Box<dyn std::error::Error>> {
    let document = UiDocument::from_json(include_str!("ui-documents/save-card.json"))?;
    let mut bindings = UiBindingManifest::<u32, Msg>::default();
    bindings.register_action("save", UiValueType::Null, |_| Ok(Msg::Save))?;
    let button = document.root.id.widget_id();
    let face = Arc::new(ui_document_view_with(
        &document,
        &bindings.schema(),
        &Default::default(),
        move |action| {
            bindings
                .map_action(&action.binding, action.payload)
                .expect("the validated button emits a registered unit action")
        },
    )?);
    let view = move |count: &u32| {
        let face = face.clone();
        column([
            memoized_by(WidgetId(1), (), move |_| (*face).clone()).flex(0.0),
            memoized_by(WidgetId(2), *count, |n| text(format!("已保存 {n} 次"))).flex(0.0),
        ])
        .padding(Dp::new(16.0))
        .gap(Dp::new(12.0))
    };
    if verify {
        let runtime = live_view_runtime(
            0,
            view,
            update,
            Rect {
                x: 0,
                y: 0,
                width: 360,
                height: 180,
            },
            Dpi::standard(),
        );
        #[cfg(all(windows, feature = "native-smoke"))]
        verify_rendered_copy(&runtime)?;
        let plan = runtime.draw_plan();
        let content: Vec<_> = plan
            .commands
            .iter()
            .filter_map(|command| match command {
                NativeDrawCommand::Text(t)
                    if matches!(t.text.as_str(), "保存文档" | "保留当前修改") =>
                {
                    Some(t.bounds)
                }
                NativeDrawCommand::Icon(i) if i.icon == zsui::ZsIcon::Save => Some(i.bounds),
                _ => None,
            })
            .collect();
        assert_eq!(content.len(), 3);
        for bounds in content {
            assert!(bounds.width > 0 && bounds.height > 0);
            let point = Point {
                x: bounds.x + bounds.width / 2,
                y: bounds.y + bounds.height / 2,
            };
            let interaction = runtime.interaction_plan();
            assert_eq!(interaction.hit_target_at(point).unwrap().widget, button);
            let result = runtime.dispatch_event(&interaction.click_event_at(point).unwrap());
            assert_eq!(result.message_count, 1);
            assert_eq!(result.work.reused_subtrees, 1);
            assert!(result.work.reused_layout_nodes > 0);
        }
        assert!(runtime.draw_plan().commands.iter().any(
            |command| matches!(command, NativeDrawCommand::Text(t) if t.text == "已保存 3 次")
        ));
        println!("三个内容区域分别触发一次保存；按钮子树及其布局均已复用。");
    } else {
        native_window("保存文档")
            .size(360, 180)
            .stateful_view(0, view, update)
            .run()?;
    }
    Ok(())
}

#[cfg(all(windows, feature = "native-smoke"))]
fn verify_rendered_copy(
    runtime: &zsui::SharedLiveViewRuntime,
) -> Result<(), Box<dyn std::error::Error>> {
    use zsui::windows_gdi_renderer::render_windows_offscreen;
    use zsui::windows_win32_host::WindowsWin32ViewInputRoute;
    for dpi in [96, 144, 192] {
        let (width, height) = (360 * dpi / 96, 180 * dpi / 96);
        let scale = Dpi::new(dpi as f32);
        runtime.set_surface(
            Rect {
                x: 0,
                y: 0,
                width,
                height,
            },
            scale,
        );
        let _route = WindowsWin32ViewInputRoute::from_live_view(runtime.clone());
        let plan = runtime.draw_plan();
        let raster = |plan: &zsui::NativeDrawPlan| {
            render_windows_offscreen(plan, width as u32, height as u32, scale, false)
        };
        let actual = raster(&plan)?;
        if let Some(dir) = std::env::var_os("ZSUI_LAYOUT_PROOF_DIR") {
            std::fs::create_dir_all(&dir)?;
            let path = std::path::PathBuf::from(dir).join(format!("save-card-{dpi}.png"));
            let mut encoder = png::Encoder::new(
                std::io::BufWriter::new(std::fs::File::create(path)?),
                actual.width,
                actual.height,
            );
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header()?.write_image_data(&actual.rgba)?;
        }
        for label in ["保存文档", "保留当前修改"] {
            let mut reference = plan.clone();
            // Paint the complete string at the original origin. Removing
            // ancestor clips from the reference also detects clipped glyphs.
            reference.commands.retain(|cmd| {
                !matches!(
                    cmd,
                    NativeDrawCommand::PushClip { .. } | NativeDrawCommand::PopClip
                )
            });
            let line = reference
                .commands
                .iter_mut()
                .find_map(|cmd| match cmd {
                    NativeDrawCommand::Text(t) if t.text == label => Some(t),
                    _ => None,
                })
                .expect("card text in draw plan");
            let bounds = line.bounds;
            line.bounds.width = width - line.bounds.x;
            line.style.ellipsis = false;
            let expected = raster(&reference)?;
            let differing = actual
                .rgba
                .chunks_exact(4)
                .zip(expected.rgba.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            if differing != 0 {
                let index = actual
                    .rgba
                    .chunks_exact(4)
                    .zip(expected.rgba.chunks_exact(4))
                    .position(|(a, b)| a != b)
                    .unwrap();
                return Err(format!("{label}, {dpi} DPI, allocated {bounds:?}: {differing} different pixels, first at ({}, {}), {:?} versus {:?}",
                    index % width as usize, index / width as usize, &actual.rgba[4*index..4*index+4], &expected.rgba[4*index..4*index+4]).into());
            }
        }
    }
    Ok(())
}

#[test]
fn save_card_layout_and_activation() {
    run(true).unwrap();
}
