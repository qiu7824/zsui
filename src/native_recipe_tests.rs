use super::*;
use crate::ui_document::{
    UiBindingSchema, UiDocument, UiDocumentReleaseArtifact, UiEmbeddedDocument, UiFeatureSet,
    UiNodeId,
};
use crate::ui_document_runtime::{ui_document_view, UiDocumentAction};
use crate::{ColorRole, NativeDrawCommand, NativeDrawFill, WidgetId, ZsAccessibilityRole};
use serde_json::Value;
use std::collections::BTreeMap;

fn id(name: &str) -> WidgetId {
    UiNodeId::new(name).unwrap().widget_id()
}

fn recipe() -> (UiDocument, UiBindingSchema) {
    let doc =
        UiDocument::from_json(include_str!("../examples/ui-documents/entry-notes.json")).unwrap();
    let schema = serde_json::from_str(include_str!(
        "../examples/ui-documents/entry-notes.bindings.json"
    ))
    .unwrap();
    let features = UiFeatureSet::compiled();
    let artifact = UiDocumentReleaseArtifact::compile(&doc, &features, &schema).unwrap();
    let embedded = UiEmbeddedDocument::decode(artifact.as_bytes(), &features, &schema).unwrap();
    (embedded.document, embedded.bindings)
}

fn runtime(dpi: u32) -> NativeViewInputRuntime {
    runtime_with(dpi, |doc, schema, values| {
        ui_document_view(doc, schema, values, |action| action).unwrap()
    })
}

fn runtime_with(
    dpi: u32,
    build: impl Fn(&UiDocument, &UiBindingSchema, &BTreeMap<String, Value>) -> ViewNode<UiDocumentAction>
        + Send
        + 'static,
) -> NativeViewInputRuntime {
    let (doc, schema) = recipe();
    let values: BTreeMap<String, Value> = serde_json::from_str(include_str!(
        "../examples/ui-documents/entry-notes.values.json"
    ))
    .unwrap();
    let mut reversed = doc.clone();
    let list = reversed
        .root
        .children
        .iter_mut()
        .find(|n| n.id.as_str() == "viewport")
        .unwrap()
        .children
        .first_mut()
        .unwrap();
    list.children.reverse();
    let mut input = native_window("Entry notes")
        .size(420, 336)
        .stateful_view(
            (values, false),
            move |(values, reverse)| {
                build(if *reverse { &reversed } else { &doc }, &schema, values)
            },
            |(values, reverse), action: UiDocumentAction, _| {
                if let Some(key) = action.property_binding {
                    values.insert(key, action.payload);
                } else {
                    assert_eq!(action.binding, "reverse");
                    *reverse = !*reverse;
                }
            },
        )
        .native_view_input_runtime();
    input.set_surface(
        Rect {
            x: 0,
            y: 0,
            width: (420 * dpi / 96) as i32,
            height: (336 * dpi / 96) as i32,
        },
        Dpi::new(dpi as f32),
    );
    #[cfg(all(windows, feature = "windows-host"))]
    input.set_text_shaping_backend(crate::windows_gdi_renderer::windows_gdi_text_shaping_backend());
    input
}

fn bounds(input: &NativeViewInputRuntime, name: &str) -> Rect {
    input
        .current_interaction_plan()
        .unwrap()
        .hit_target_for_widget(id(name))
        .unwrap()
        .bounds
}

fn center(b: Rect) -> Point {
    Point {
        x: b.x + b.width / 2,
        y: b.y + b.height / 2,
    }
}

fn selected(input: &NativeViewInputRuntime) -> Vec<WidgetId> {
    input
        .current_interaction_plan()
        .unwrap()
        .accessibility_nodes
        .into_iter()
        .filter(|n| n.role == ZsAccessibilityRole::ListItem && n.selected == Some(true))
        .map(|n| n.widget)
        .collect()
}

#[test]
fn decorated_rows_own_their_hit_targets_names_and_selection_after_reorder_and_scroll() {
    let mut input = runtime(96);
    let interaction = input.current_interaction_plan().unwrap();
    let list = interaction
        .accessibility_nodes
        .iter()
        .find(|n| n.widget == id("entries"))
        .unwrap();
    assert_eq!(list.role, ZsAccessibilityRole::List);
    for part in ["plan-title", "plan-detail", "plan-icon", "plan-copy"] {
        assert!(interaction.hit_target_for_widget(id(part)).is_none());
        assert!(!interaction
            .accessibility_nodes
            .iter()
            .any(|n| n.widget == id(part)));
    }
    let row = interaction
        .accessibility_nodes
        .iter()
        .find(|n| n.widget == id("plan"))
        .unwrap();
    assert_eq!(row.parent, Some(list.widget));
    assert_eq!(row.label.as_deref(), Some("项目计划. 任务与日期"));
    let title = input
        .current_composed_draw_plan()
        .unwrap()
        .commands
        .into_iter()
        .find_map(|c| match c {
            NativeDrawCommand::Text(t) if t.text == "项目计划" => Some(t.bounds),
            _ => None,
        })
        .unwrap();
    assert_eq!(input.dispatch_pointer_click(center(title)).message_count, 1);
    assert_eq!(selected(&input), [id("plan")]);
    assert_eq!(input.dispatch_key(NativeViewKey::Up).message_count, 1);
    assert_eq!(selected(&input), [id("minutes")]);
    assert_eq!(
        input
            .dispatch_accessibility_invoke(id("reverse"))
            .message_count,
        1
    );
    assert_eq!(selected(&input), [id("minutes")]);
    input.set_surface(
        Rect {
            x: 0,
            y: 0,
            width: 420,
            height: 276,
        },
        Dpi::standard(),
    );
    let previous = bounds(&input, "plan");
    let scrolled = input.dispatch_pointer_scroll(center(previous), Dp::new(36.0));
    assert!(scrolled.handled && scrolled.message_count == 1);
    assert!(bounds(&input, "plan").y < previous.y);
    assert_eq!(
        input
            .dispatch_accessibility_invoke(id("plan"))
            .message_count,
        1
    );
    assert_eq!(selected(&input), [id("plan")]);
    let row = bounds(&input, "plan");
    let plan = input.current_composed_draw_plan().unwrap();
    assert!(plan.commands.iter().any(|c|matches!(c,NativeDrawCommand::StrokeRect{rect,stroke:NativeDrawFill::Role(ColorRole::Accent),..} if *rect==row)));
}

#[test]
fn repeated_document_reorders_release_the_previous_action_mapper() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex, Weak,
    };

    let current = Arc::new(Mutex::new(Weak::new()));
    let installed = current.clone();
    let mut input = runtime_with(96, move |doc, schema, values| {
        // The mapper belongs to one compiled tree. The probe holds only a
        // weak reference to its per-generation counter.
        let calls = Arc::new(AtomicUsize::new(0));
        *installed.lock().unwrap() = Arc::downgrade(&calls);
        crate::ui_document_runtime::ui_document_view_with(doc, schema, values, move |action| {
            calls.fetch_add(1, Ordering::Relaxed);
            action
        })
        .unwrap()
    });
    let reverse = id("reverse");
    let hit_count = input.hit_target_count();
    let mut command_counts = [None, None];
    for pass in 0..40 {
        let previous = current.lock().unwrap().clone();
        let counter = previous.upgrade().expect("active document mapper");
        let response = input.dispatch_accessibility_invoke(reverse);
        assert_eq!(counter.load(Ordering::Relaxed), 1);
        drop(counter);
        assert_eq!(response.message_count, 1);
        assert_eq!(input.hit_target_count(), hit_count);
        assert_eq!(selected(&input), [id("minutes")]);
        let count = response.redraw_plan.unwrap().commands.len();
        assert_eq!(*command_counts[pass % 2].get_or_insert(count), count);
        assert!(
            previous.upgrade().is_none(),
            "old mapper retained after reorder {pass}"
        );
    }
}

#[test]
fn skinned_textbox_keeps_preedit_selection_caret_and_commit_on_the_editor() {
    for dpi in [96, 120, 144, 192] {
        let mut input = runtime(dpi);
        let editor = id("note");
        let box_bounds = bounds(&input, "note");
        let viewport = bounds(&input, "viewport");
        assert_eq!(
            (box_bounds.x, box_bounds.width),
            (viewport.x, viewport.width)
        );
        let plan = input.current_composed_draw_plan().unwrap();
        #[cfg(all(windows, feature = "native-smoke", feature = "windows-gdi"))]
        {
            let width = 420 * dpi / 96;
            let mut untruncated = plan.clone();
            let hint = untruncated
                .commands
                .iter_mut()
                .find_map(|c| match c {
                    NativeDrawCommand::Text(t) if t.text == "填写所选条目的备注" => {
                        Some(t)
                    }
                    _ => None,
                })
                .unwrap();
            hint.bounds.width = width as i32 - hint.bounds.x;
            hint.style.ellipsis = false;
            let raster = |p| {
                crate::windows_gdi_renderer::render_windows_offscreen(
                    p,
                    width,
                    336 * dpi / 96,
                    Dpi::new(dpi as f32),
                    false,
                )
                .unwrap()
                .rgba
            };
            let pixels = raster(&plan);
            assert!(
                pixels == raster(&untruncated),
                "placeholder ink clipped at {dpi} DPI"
            );
            let border = crate::windows_gdi_renderer::WindowsGdiPalette::default().secondary_text;
            let mid = center(box_bounds);
            for (x, y) in [
                (box_bounds.x, mid.y),
                (box_bounds.x + box_bounds.width - 1, mid.y),
                (mid.x, box_bounds.y),
                (mid.x, box_bounds.y + box_bounds.height - 1),
            ] {
                let offset = (y as usize * width as usize + x as usize) * 4;
                assert_eq!(
                    &pixels[offset..offset + 3],
                    [border.r, border.g, border.b],
                    "missing editor edge at {x},{y}, {dpi} DPI"
                );
            }
        }
        let stroke = |plan: &NativeDrawPlan, role| {
            plan.commands.iter().any(|cmd| {
                matches!(cmd,NativeDrawCommand::RoundRect {
            rect,stroke:Some(NativeDrawFill::Role(r)),radius,..
        } if *rect==box_bounds && *r==role && *radius==(8*dpi/96) as i32)
            })
        };
        assert!(stroke(&plan, ColorRole::SecondaryText));
        for _ in 0..=input.hit_target_count() {
            if input.dispatch_key(NativeViewKey::Tab).focused_widget == Some(editor.0) {
                break;
            }
        }
        assert!(stroke(
            &input.current_composed_draw_plan().unwrap(),
            ColorRole::Accent
        ));
        let initial = input.text_input_caret_rect().unwrap();
        #[cfg(all(windows, feature = "windows-host"))]
        assert_eq!(
            initial.x,
            box_bounds.x + Dp::new(10.0).to_px(Dpi::new(dpi as f32)).round_i32()
        );
        assert!(box_bounds.contains(center(initial)));
        assert_eq!(input.dispatch_text_input("A中文Z").message_count, 1);
        assert!(
            input
                .dispatch_accessibility_set_selection(NativeTextSelection {
                    anchor: 1,
                    caret: 3
                })
                .handled
        );
        let preedit = input.dispatch_ime_preedit("计划", Some((2, 2)));
        assert!(preedit.handled && preedit.ime_preedit_updated);
        assert_eq!(preedit.message_count, 0);
        assert_eq!(input.widget_text_value(editor).as_deref(), Some("A中文Z"));
        assert!(box_bounds.contains(center(preedit.ime_caret_rect.unwrap())));
        assert_eq!(input.dispatch_ime_commit("计划").message_count, 1);
        assert_eq!(input.widget_text_value(editor).as_deref(), Some("A计划Z"));
        assert!(input.text_input_caret_rect().unwrap().x > initial.x);
    }
}

#[test]
fn keyboard_selection_reveals_decorative_rows_outside_the_viewport() {
    let mut input = runtime(96);
    input.set_surface(
        Rect {
            x: 0,
            y: 0,
            width: 420,
            height: 230,
        },
        Dpi::standard(),
    );
    input.dispatch_accessibility_invoke(id("minutes"));
    for (key, name) in [
        (NativeViewKey::Down, "plan"),
        (NativeViewKey::Down, "review"),
        (NativeViewKey::Up, "plan"),
        (NativeViewKey::Up, "minutes"),
    ] {
        let update = input.dispatch_key(key);
        assert_eq!(update.focused_widget, Some(id(name).0), "{name}");
        assert_eq!(selected(&input), [id(name)]);
        let target = bounds(&input, name);
        let viewport = bounds(&input, "viewport");
        assert!(target.height >= 40);
        assert!(target.y >= viewport.y && target.y + target.height <= viewport.y + viewport.height);
    }
}
