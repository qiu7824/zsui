use super::*;
use crate::{Dp, NativeDrawCommand, WidgetId};

const FIELD: WidgetId = WidgetId::new(4801);

#[test]
fn released_view_restores_only_compatible_editor_positions_without_ime_content() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let mode = Arc::new(AtomicUsize::new(0));
    let render_mode = mode.clone();
    let mut runtime = native_window("Resume editor")
        .size(240, 72)
        .release_view_when_hidden()
        .stateful_view(
            (),
            move |_| match render_mode.load(Ordering::Relaxed) {
                0 => crate::textbox("A中文Z").id(FIELD),
                1 => crate::textbox("中").id(FIELD),
                _ => crate::text_editor("changed class").id(FIELD),
            },
            |_, (): (), _| {},
        )
        .native_view_input_runtime();
    install_shaper(&mut runtime);
    runtime.dispatch_pointer_click(Point { x: 12, y: 14 });
    runtime.dispatch_text_edit_shortcut(crate::ZsTextEditCommand::SelectAll);
    runtime.dispatch_ime_preedit("拼音", Some((1, 1)));
    assert!(runtime.suspend_view_when_hidden());
    assert!(runtime.text_edit.is_none() && runtime.ime_preedit.is_none());
    assert!(runtime.focused_widget().is_none());
    assert!(runtime.resume_view_when_visible().is_some());
    assert_eq!(runtime.focused_widget(), Some(FIELD));
    assert_eq!(runtime.text_edit.unwrap().selection.ordered(), (0, 4));
    assert!(runtime.ime_preedit.is_none());
    for next in [1, 2] {
        assert!(runtime.suspend_view_when_hidden());
        mode.store(next, Ordering::Relaxed);
        assert!(runtime.resume_view_when_visible().is_some());
        if next == 1 {
            assert_eq!(runtime.text_edit.unwrap().selection.ordered(), (0, 1));
        } else {
            assert!(runtime.focused_widget().is_none() && runtime.text_edit.is_none());
        }
    }
}

#[test]
fn editor_requested_focus_paints_one_caret_and_preserves_preedit_across_a_frame() {
    let wake = UiInvalidationHandle::new();
    let mut runtime = native_window("Requested editor focus")
        .size(240, 60)
        .invalidation_handle(wake.clone())
        .stateful_view_with_app_commands(
            (),
            |_| crate::textbox("编辑").id(FIELD),
            |_, (), cx| cx.focus(FIELD),
            |_| Some(()),
        )
        .native_view_input_runtime();
    install_shaper(&mut runtime);
    let focused = runtime.dispatch_app_command(Command::custom("focus"));
    assert_eq!(focused.focused_widget, Some(FIELD.0));
    let drawn = focused.redraw_plan.unwrap();
    let expected = runtime.current_composed_draw_plan().unwrap();
    assert_eq!(drawn.commands.len(), expected.commands.len());
    assert_eq!(drawn.commands, expected.commands);
    let preedit = runtime.dispatch_ime_preedit("中文", Some((1, 1)));
    assert!(preedit.ime_caret_rect.is_some());
    assert!(wake.request_rebuild());
    let frame = runtime.refresh_invalidated_frame().unwrap();
    assert_eq!(frame.ime_preedit_text.as_deref(), Some("中文"));
    assert_eq!(frame.ime_selection, preedit.ime_selection);
    assert_eq!(frame.ime_caret_rect, preedit.ime_caret_rect);
    assert_eq!(frame.message_count, 0);
    assert_eq!(runtime.widget_text_value(FIELD).as_deref(), Some("编辑"));
}

#[test]
fn frame_rebuild_keeps_the_live_drag_and_releases_hidden_measurements() {
    let handle = UiInvalidationHandle::new();
    let mut runtime = native_window("Editor lifetime")
        .size(260, 80)
        .release_view_when_hidden()
        .invalidation_handle(handle.clone())
        .stateful_view(
            (),
            |_| crate::textbox("中文及选区").id(FIELD),
            |_, (): (), _| {},
        )
        .native_view_input_runtime();
    install_shaper(&mut runtime);
    let point = Point { x: 12, y: 12 };
    assert!(runtime.dispatch_pointer_down(point, false).text_drag_active);
    assert!(handle.request_rebuild());
    let frame = runtime.refresh_invalidated_frame().unwrap();
    assert!(frame.text_drag_active, "a draw is not a pointer release");
    let right = Point { x: 152, y: 12 };
    assert!(runtime.dispatch_pointer_move(right).text_drag_active);
    assert!(!runtime.dispatch_pointer_up(right).text_drag_active);
    assert_eq!(
        runtime.focused_text_input_snapshot().unwrap().1.ordered(),
        (0, 5)
    );

    #[cfg(all(windows, feature = "windows-host"))]
    let measured = {
        assert_ne!(
            runtime.text_measurements.as_ref(),
            &ViewTextMeasurements::default()
        );
        std::sync::Arc::downgrade(&runtime.text_measurements)
    };
    assert!(runtime.suspend_view_when_hidden());
    #[cfg(all(windows, feature = "windows-host"))]
    assert!(
        measured.upgrade().is_none(),
        "old measurement table retained by a hidden window"
    );
    assert!(handle.request_rebuild());
    assert!(runtime.refresh_invalidated_frame().is_none());
    assert!(runtime.resume_view_when_visible().is_some());
    assert!(runtime.refresh_invalidated_frame().is_none());
    assert_eq!(
        runtime.widget_text_value(FIELD).as_deref(),
        Some("中文及选区")
    );
    assert!(runtime.transient_poll_interval_ms().is_none());
}

#[test]
fn editor_shortcuts_decorate_the_selected_text_only_once() {
    let mut runtime = native_window("Selection paint")
        .size(180, 48)
        .stateful_view(
            "编辑中文".to_owned(),
            |value| {
                crate::textbox(value)
                    .id(FIELD)
                    .on_change(std::convert::identity)
            },
            |value, next, _| *value = next,
        )
        .native_view_input_runtime();
    install_shaper(&mut runtime);
    runtime.dispatch_pointer_click(Point { x: 16, y: 16 });
    let selected = runtime.dispatch_text_edit_shortcut(crate::ZsTextEditCommand::SelectAll);
    assert_eq!(selected.text_selection, Some((0, 4)));
    let painted = selected.redraw_plan.unwrap();
    let expected = runtime.current_composed_draw_plan().unwrap();
    assert_eq!(painted.commands.len(), expected.commands.len());
    assert_eq!(painted.commands, expected.commands);
    let composing = runtime.dispatch_ime_preedit("你好", Some((2, 2)));
    assert_eq!(composing.message_count, 0);
    assert_eq!(
        runtime.widget_text_value(FIELD).as_deref(),
        Some("编辑中文")
    );
    let commit = runtime.dispatch_ime_commit("你好");
    assert_eq!(commit.message_count, 1);
    assert_eq!(runtime.widget_text_value(FIELD).as_deref(), Some("你好"));
    let undo = runtime.dispatch_text_edit_shortcut(crate::ZsTextEditCommand::Undo);
    assert_eq!(undo.text_undo_count, 1);
    assert_eq!(undo.text_selection, Some((0, 4)));
    assert_eq!(
        runtime.widget_text_value(FIELD).as_deref(),
        Some("编辑中文")
    );
    assert_eq!(
        undo.redraw_plan.unwrap().commands,
        runtime.current_composed_draw_plan().unwrap().commands
    );
}

fn install_shaper(runtime: &mut NativeViewInputRuntime) {
    #[cfg(all(windows, feature = "windows-host"))]
    runtime
        .set_text_shaping_backend(crate::windows_gdi_renderer::windows_gdi_text_shaping_backend());
    #[cfg(not(all(windows, feature = "windows-host")))]
    {
        // Use the platform context (including the actual field bounds) with
        // deterministic fallback advances when no native window is available.
        struct Cells;
        impl crate::native_input_visuals::NativeTextShaper for Cells {
            fn debug_name(&self) -> &'static str {
                "test-cells"
            }
        }
        runtime.set_text_shaping_backend(
            crate::native_input_visuals::NativeTextShapingBackend::platform(Cells),
        );
    }
}

fn field_bounds(runtime: &NativeViewInputRuntime) -> Rect {
    runtime
        .current_interaction_plan()
        .unwrap()
        .hit_target_for_widget(FIELD)
        .unwrap()
        .bounds
}

fn text_bounds(runtime: &NativeViewInputRuntime) -> Rect {
    runtime
        .current_composed_draw_plan()
        .unwrap()
        .commands
        .iter()
        .find_map(|cmd| match cmd {
            NativeDrawCommand::Text(text) => Some(text.bounds),
            _ => None,
        })
        .unwrap()
}

fn click_at(runtime: &mut NativeViewInputRuntime, caret: Rect) -> usize {
    runtime
        .dispatch_pointer_click(Point {
            x: caret.x,
            y: caret.y + caret.height / 2,
        })
        .text_caret
        .unwrap()
}

#[test]
fn editor_geometry_tracks_paint_across_resize_dpi_and_grapheme_hits() {
    let value = "Wi中文👩‍💻e\u{301}混合排版与输入位置 123456";
    let mut runtime = native_window("Editor geometry")
        .size(520, 360)
        .stateful_view(
            (),
            move |_| {
                crate::column([crate::textbox(value).id(FIELD)])
                    .padding_xy(Dp::new(20.0), Dp::new(12.0))
            },
            |_, (): (), _| {},
        )
        .native_view_input_runtime();
    install_shaper(&mut runtime);
    for dpi in [96, 120, 144, 192, 96] {
        let px = |dp| dp * dpi / 96;
        for width in [520, 156, 520] {
            runtime.set_surface(
                Rect {
                    x: 0,
                    y: 0,
                    width: px(width),
                    height: px(360),
                },
                Dpi::new(dpi as f32),
            );
            let field = field_bounds(&runtime);
            assert_eq!((field.x, field.width), (px(20), px(width - 40)));
            if runtime.focused_widget().is_none() {
                runtime.dispatch_pointer_click(Point {
                    x: field.x + 1,
                    y: field.y + field.height / 2,
                });
            } else if width == 520 {
                assert_eq!(
                    runtime.text_edit_viewport(),
                    Some((0, 0)),
                    "stale offset at {dpi} DPI"
                );
            }
            let home = runtime
                .dispatch_key(NativeViewKey::Home)
                .ime_caret_rect
                .unwrap();
            assert_eq!(Some(home), runtime.text_input_caret_rect());
            let paint = text_bounds(&runtime);
            assert_eq!(
                home.x, paint.x,
                "caret and text left edge disagree at {dpi} DPI"
            );
            assert_eq!(click_at(&mut runtime, home), 0);
            // Each Right movement and the hit test at its resulting caret
            // must agree, including the joined emoji and combining accent.
            for index in [1, 2, 3, 4, 7, 9] {
                let next = runtime.dispatch_key(NativeViewKey::Right);
                assert_eq!(next.text_caret, Some(index));
                assert_eq!(click_at(&mut runtime, next.ime_caret_rect.unwrap()), index);
            }
            let end = runtime
                .dispatch_key(NativeViewKey::End)
                .ime_caret_rect
                .unwrap();
            assert_eq!(runtime.text_edit_viewport().unwrap().1 > 0, width == 156);
            assert!(
                end.x >= paint.x && end.x + end.width <= paint.x + paint.width,
                "caret {end:?} outside {paint:?} at {dpi} DPI"
            );
            assert_eq!(click_at(&mut runtime, end), value.chars().count());
        }
    }
}

#[test]
fn editor_geometry_handles_padding_that_consumes_the_entire_text_area() {
    let mut runtime = native_window("No room for text")
        .size(100, 60)
        .stateful_view(
            (),
            |_| {
                crate::column([crate::textbox("中")
                    .id(FIELD)
                    .max_width(Dp::new(60.0))
                    .padding_xy(Dp::new(40.0), Dp::new(4.0))])
            },
            |_, (): (), _| {},
        )
        .native_view_input_runtime();
    install_shaper(&mut runtime);
    let field = field_bounds(&runtime);
    assert_eq!(text_bounds(&runtime).width, 0);
    runtime.dispatch_pointer_click(Point {
        x: field.x + 1,
        y: field.y + 1,
    });
    let caret = runtime
        .dispatch_key(NativeViewKey::End)
        .ime_caret_rect
        .unwrap();
    assert_eq!((caret.width, caret.height), (0, 0));
    assert!(caret.x >= field.x && caret.x + caret.width <= field.x + field.width);
    assert_eq!(runtime.widget_text_value(FIELD).as_deref(), Some("中"));
}

#[cfg(feature = "button")]
#[test]
fn editor_geometry_keeps_the_action_visible_when_the_hint_or_value_overflows() {
    const SAVE: WidgetId = WidgetId::new(4802);
    let hint = "填写要保存的内容，包括项目名称、日期和备注";
    let mut runtime = native_window("Constrained row")
        .size(520, 100)
        .stateful_view(
            String::new(),
            move |value| {
                crate::row([
                    crate::textbox(value)
                        .id(FIELD)
                        .placeholder(hint)
                        .on_change(std::convert::identity),
                    crate::button("保存").id(SAVE).on_click(String::new()),
                ])
                .gap(Dp::new(8.0))
                .padding(Dp::new(12.0))
            },
            |value, next, _| *value = next,
        )
        .native_view_input_runtime();
    install_shaper(&mut runtime);
    for dpi in [96, 120, 144, 192] {
        for width in [520, 244, 520] {
            let px = |dp| dp * dpi / 96;
            runtime.set_surface(
                Rect {
                    x: 0,
                    y: 0,
                    width: px(width),
                    height: px(100),
                },
                Dpi::new(dpi as f32),
            );
            let field = field_bounds(&runtime);
            let action = runtime
                .current_interaction_plan()
                .unwrap()
                .hit_target_for_widget(SAVE)
                .unwrap()
                .bounds;
            assert_eq!(field.x + field.width + px(8), action.x);
            assert_eq!(action.x + action.width, px(width - 12));
            assert!(action.width > 0);
            assert!(runtime.current_composed_draw_plan().unwrap().commands.iter().any(
                |cmd| matches!(cmd, NativeDrawCommand::Text(t) if t.text == hint && t.style.ellipsis)
            ));
            runtime.dispatch_pointer_click(Point {
                x: field.x + 1,
                y: field.y + field.height / 2,
            });
            let edit = runtime
                .dispatch_text_input("中文与表情👩‍💻不能推开旁边的操作按钮".repeat(3).as_str());
            assert_eq!(edit.message_count, 1);
            assert_eq!(field_bounds(&runtime), field);
            assert_eq!(
                runtime
                    .current_interaction_plan()
                    .unwrap()
                    .hit_target_for_widget(SAVE)
                    .unwrap()
                    .bounds,
                action
            );
            assert_eq!(
                runtime
                    .dispatch_pointer_click(Point {
                        x: action.x + action.width / 2,
                        y: action.y + action.height / 2
                    })
                    .message_count,
                1
            );
            assert_eq!(runtime.widget_text_value(FIELD).as_deref(), Some(""));
        }
    }
}
