#![cfg(all(
    windows,
    feature = "windows-host",
    feature = "native-smoke",
    feature = "button",
    feature = "label",
    feature = "grid",
    feature = "list",
    feature = "checkbox",
    feature = "radio",
    feature = "toggle-button"
))]

use zsui::windows_gdi_renderer::render_windows_offscreen;
use zsui::windows_win32_host::WindowsWin32ViewInputRoute;
use zsui::{
    button, checkbox, column, grid, list, live_view_runtime, primary_button, radio_button, row,
    text, toggle_button, toolbar_button, Dp, Dpi, HorizontalAlign, NativeDrawCommand,
    NativeDrawPlan, Rect, ViewNode, ZsGridCell, ZsGridTrack, ZsIcon,
};

#[test]
fn roomy_compact_controls_give_every_label_its_full_ink_width() {
    let names = [
        "行",
        "列",
        "按钮",
        "主按钮",
        "复选",
        "单选",
        "切换",
        "工具栏",
        "网格",
        "列表",
    ];
    let labels = names.map(|name| format!("{name} WWWWWWWWWWWW 保留修改"));
    let build = |labels: &[String; 10]| -> ViewNode<()> {
        column([
            row([text(&labels[0])]),
            column([text(&labels[1])]),
            button(&labels[2]),
            primary_button(&labels[3]),
            checkbox(&labels[4], false),
            radio_button(&labels[5], true),
            toggle_button(&labels[6], true),
            toolbar_button(&labels[7], ZsIcon::Save),
            row([grid(
                [ZsGridTrack::fixed(Dp::new(40.0)), ZsGridTrack::FLEX],
                [ZsGridTrack::FLEX],
                [ZsGridCell::new(0, 1, text(&labels[8]))],
            )
            .gap(Dp::new(8.0))]),
            row([list([&labels[9]], text)]),
        ])
    };
    let mut failures = Vec::new();
    for dpi in [96, 144, 192] {
        let scale = Dpi::new(dpi as f32);
        let width = 1000 * dpi / 96;
        let runtime = live_view_runtime(
            labels.clone(),
            build,
            |_, (), _| {},
            Rect {
                x: 0,
                y: 0,
                width,
                height: 800 * dpi / 96,
            },
            scale,
        );
        let _route = WindowsWin32ViewInputRoute::from_live_view(runtime.clone());
        let scene = runtime.draw_plan();
        let mut actual = NativeDrawPlan::default();
        let mut reference = NativeDrawPlan::default();
        let band = 64 * dpi / 96;
        for (i, label) in labels.iter().enumerate() {
            let mut t = scene
                .commands
                .iter()
                .find_map(|cmd| match cmd {
                    NativeDrawCommand::Text(t) if &t.text == label => Some(t.clone()),
                    _ => None,
                })
                .unwrap();
            // Compare the allocated text slot against unbounded ink at the
            // same origin, independently of centered button presentations.
            t.style.horizontal_align = HorizontalAlign::Start;
            t.bounds.x = 2;
            t.bounds.y = i as i32 * band;
            actual.push(NativeDrawCommand::Text(t.clone()));
            t.bounds.width = width - 4;
            t.style.ellipsis = false;
            reference.push(NativeDrawCommand::Text(t));
        }
        let render = |plan| {
            render_windows_offscreen(plan, width as u32, (band * 10) as u32, scale, false)
                .unwrap()
                .rgba
        };
        let left = render(&actual);
        let right = render(&reference);
        for (i, (a, b)) in left
            .chunks_exact((band * width * 4) as usize)
            .zip(right.chunks_exact((band * width * 4) as usize))
            .enumerate()
        {
            if a != b {
                let NativeDrawCommand::Text(t) = &actual.commands[i] else {
                    unreachable!()
                };
                failures.push((dpi, names[i], t.bounds.width));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "truncated labels (DPI, case, bounds): {failures:?}"
    );
}
