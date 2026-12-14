#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeMap, error::Error, sync::Arc};
use zsui::ui_document::{UiBindingManifest, UiDocument, UiNode, UiNodeId, UiValueType};
use zsui::ui_document_runtime::ui_document_view_with;
use zsui::{live_view_runtime, native_window, AppCx, Dpi, Rect, ViewEvent, ViewNode};

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Entry {
    #[default]
    Minutes,
    Plan,
    Review,
}

#[derive(Default)]
struct State {
    selected: Entry,
    notes: BTreeMap<Entry, String>,
    reversed: bool,
    offset: f64,
}

#[derive(Clone)]
enum Msg {
    Choose(Entry),
    Edit(String),
    Reverse,
    Scroll(f64),
}

fn update(state: &mut State, msg: Msg, _: &mut AppCx) {
    match msg {
        Msg::Choose(entry) => state.selected = entry,
        Msg::Edit(note) => {
            state.notes.insert(state.selected, note);
        }
        Msg::Reverse => state.reversed = !state.reversed,
        Msg::Scroll(offset) => state.offset = offset,
    }
}

fn reverse_entries(node: &mut UiNode) -> bool {
    if node.id.as_str() == "entries" && node.component == "list" {
        node.children.reverse();
        true
    } else {
        node.children.iter_mut().any(reverse_entries)
    }
}

fn make_view() -> Result<impl Fn(&State) -> ViewNode<Msg> + Send, Box<dyn Error>> {
    let document = UiDocument::from_json(include_str!("ui-documents/entry-notes.json"))?;
    let mut reversed = document.clone();
    if !reverse_entries(&mut reversed.root) {
        return Err("missing entries list".into());
    }
    let mut manifest = UiBindingManifest::<State, Msg>::new();
    manifest.register_property("selected", UiValueType::String, |s| json!(s.selected))?;
    manifest.register_property("note", UiValueType::String, |s| {
        json!(s.notes.get(&s.selected).map_or("", String::as_str))
    })?;
    manifest.register_property("offset", UiValueType::Number, |s| json!(s.offset))?;
    manifest.register_action("choose", UiValueType::String, |v| {
        serde_json::from_value(v)
            .map(Msg::Choose)
            .map_err(|e| e.to_string())
    })?;
    manifest.register_action("edit", UiValueType::String, |v| {
        serde_json::from_value(v)
            .map(Msg::Edit)
            .map_err(|e| e.to_string())
    })?;
    manifest.register_action("scroll", UiValueType::Number, |v| {
        serde_json::from_value(v)
            .map(Msg::Scroll)
            .map_err(|e| e.to_string())
    })?;
    manifest.register_action("reverse", UiValueType::Null, |_| Ok(Msg::Reverse))?;
    let manifest = Arc::new(manifest);
    let schema = manifest.schema();
    if schema
        != serde_json::from_str::<zsui::ui_document::UiBindingSchema>(include_str!(
            "ui-documents/entry-notes.bindings.json"
        ))?
    {
        return Err("entry-notes bindings differ from the application manifest".into());
    }
    let docs = [document, reversed];
    Ok(move |state: &State| {
        let values = schema
            .properties
            .keys()
            .map(|k| {
                (
                    k.clone(),
                    manifest
                        .read_property(k, state)
                        .expect("registered property"),
                )
            })
            .collect();
        let bindings = manifest.clone();
        ui_document_view_with(
            &docs[usize::from(state.reversed)],
            &schema,
            &values,
            move |action| {
                bindings
                    .map_action(&action.binding, action.payload)
                    .expect("validated action")
            },
        )
        .expect("valid entry notes recipe")
    })
}

fn run(verify: bool) -> Result<(), Box<dyn Error>> {
    let view = make_view()?;
    if verify {
        let area = Rect {
            x: 0,
            y: 0,
            width: 420,
            height: 336,
        };
        let runtime = live_view_runtime(State::default(), view, update, area, Dpi::standard());
        #[cfg(all(windows, feature = "native-smoke"))]
        if let Some(dir) = std::env::var_os("ZSUI_LAYOUT_PROOF_DIR") {
            let _route = zsui::windows_win32_host::WindowsWin32ViewInputRoute::from_live_view(
                runtime.clone(),
            );
            let frame = zsui::windows_gdi_renderer::render_windows_offscreen(
                &runtime.draw_plan(),
                area.width as u32,
                area.height as u32,
                Dpi::standard(),
                false,
            )?;
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir)?;
            let mut png = png::Encoder::new(
                std::io::BufWriter::new(std::fs::File::create(dir.join("entry-notes.png"))?),
                frame.width,
                frame.height,
            );
            png.set_color(png::ColorType::Rgba);
            png.set_depth(png::BitDepth::Eight);
            png.write_header()?.write_image_data(&frame.rgba)?;
        }
        let id = |name: &str| UiNodeId::new(name).unwrap().widget_id();
        let click = |name| {
            assert_eq!(
                runtime
                    .dispatch_event(&ViewEvent::Click { widget: id(name) })
                    .message_count,
                1
            )
        };
        let edit = |note: &str| {
            assert_eq!(
                runtime
                    .dispatch_event(&ViewEvent::TextChanged {
                        widget: id("note"),
                        value: note.into()
                    })
                    .message_count,
                1
            )
        };
        edit("核对日期");
        click("plan");
        assert_eq!(runtime.widget_text_value(id("note")).as_deref(), Some(""));
        edit("周五完成");
        click("reverse");
        let selected: Vec<_> = runtime
            .interaction_plan()
            .accessibility_nodes
            .into_iter()
            .filter(|n| n.selected == Some(true))
            .collect();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].widget, id("plan"));
        click("minutes");
        assert_eq!(
            runtime.widget_text_value(id("note")).as_deref(),
            Some("核对日期")
        );
        println!("重排后，备注和选择仍对应同一条目。");
    } else {
        native_window("条目备注")
            .size(420, 336)
            .stateful_view(State::default(), view, update)
            .run()?;
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    run(std::env::args().any(|a| a == "--verify"))
}

#[test]
fn notes_follow_the_selected_id() {
    run(true).unwrap();
}

/// Exercise the actual example's bindings through the native host. Keep the
/// fixture out of the production executable and leave all window ownership to
/// the smoke driver.
#[cfg(all(test, windows, feature = "native-smoke"))]
#[test]
#[ignore = "requires a Windows desktop and an absolute ZSUI_LAYOUT_PROOF_DIR"]
fn entry_notes_native_reorder_scroll_and_edit() -> Result<(), Box<dyn Error>> {
    use std::{path::PathBuf, sync::Mutex};
    use zsui::{NativeViewKey, NativeWindowSmokeRunOptions, Point};

    let output =
        PathBuf::from(std::env::var_os("ZSUI_LAYOUT_PROOF_DIR").ok_or("missing proof directory")?);
    assert!(output.is_absolute());
    std::fs::create_dir_all(&output)?;
    let ids = |name| UiNodeId::new(name).unwrap().widget_id();
    let events = Arc::new(Mutex::new(Vec::new()));
    let observed = events.clone();
    let builder = native_window("条目备注").size(420, 276).stateful_view(
        State::default(),
        make_view()?,
        move |state, message, cx| {
            update(state, message, cx);
            observed.lock().unwrap().push((
                state.selected,
                state
                    .notes
                    .get(&state.selected)
                    .cloned()
                    .unwrap_or_default(),
                state.reversed,
                state.offset,
            ));
        },
    );
    let view = builder.native_live_view_runtime().unwrap().clone();
    let report = builder.run_smoke(
        NativeWindowSmokeRunOptions::new(1600)
            .screenshot_file(output.join("entry-notes-native.png").to_string_lossy())
            .require_screenshot(true)
            .native_view_click_widget(ids("note"))
            .native_view_ime_preedit("核对日期", Some((4, 4)))
            .native_view_ime_commit("核对日期")
            .native_view_click_widget(ids("plan"))
            .native_view_click_widget(ids("note"))
            .native_view_text_input("周五完成")
            .native_view_click_widget(ids("reverse"))
            .native_view_scroll(Point { x: 88, y: 128 }, 48)
            .native_view_click_widget(ids("minutes"))
            .native_view_key_down(NativeViewKey::Up)
            .native_view_key_down(NativeViewKey::Down),
    )?;
    let events = events.lock().unwrap();
    std::fs::write(
        output.join("entry-notes-native.json"),
        serde_json::to_vec_pretty(&json!({"events": *events, "host": report}))?,
    )?;
    assert!(report.screenshot_captured);
    assert_eq!(report.native_view_click_count, 5);
    assert_eq!(report.native_view_pointer_down_count, 5);
    assert_eq!(report.native_view_pointer_up_count, 5);
    assert_eq!(report.native_view_keyboard_selection_count, 2);
    assert_eq!(report.native_view_unhandled_click_count, 0);
    assert_eq!(report.native_view_unhandled_scroll_count, 0);
    assert_eq!(report.native_view_scroll_count, 1);
    assert_eq!(report.native_view_ime_commit_count, 1);
    assert_eq!(events.len(), report.native_view_message_count);
    let selected: Vec<_> = events
        .iter()
        .filter(|(_, _, reversed, offset)| *reversed && *offset > 0.0)
        .map(|(entry, value, _, _)| (*entry, value.as_str()))
        .collect();
    assert!(
        selected.ends_with(&[
            (Entry::Minutes, "核对日期"),
            (Entry::Plan, "周五完成"),
            (Entry::Minutes, "核对日期"),
        ]),
        "unexpected selection history: {}",
        serde_json::to_string(&selected)?
    );
    assert_eq!(
        view.widget_text_value(ids("note")).as_deref(),
        Some("核对日期")
    );
    let selected_rows: Vec<_> = view
        .interaction_plan()
        .accessibility_nodes
        .into_iter()
        .filter(|node| node.selected == Some(true))
        .map(|node| node.widget)
        .collect();
    assert_eq!(selected_rows, [ids("minutes")]);
    Ok(())
}
