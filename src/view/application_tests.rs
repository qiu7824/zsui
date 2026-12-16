use super::*;

#[cfg(feature = "grid")]
#[test]
fn responsive_grid_reflows_at_the_inner_width_and_reports_the_same_natural_height() {
    for dpi in [Dpi::standard(), Dpi::new(144.0), Dpi::new(192.0)] {
        let px = |v: f32| Dp::new(v).to_px(dpi).round_i32();
        let mut view: ViewNode<()> = column([
            responsive_grid(
                Dp::new(100.0),
                [30., 44., 20., 28.].map(|h| spacer().height(Dp::new(h))),
            )
            .max_columns(3)
            .padding(Dp::new(4.0))
            .column_gap(Dp::new(8.0))
            .row_gap(Dp::new(6.0)),
            spacer().height(Dp::new(10.0)),
        ]);
        for (width, columns, height) in [
            (px(600.), 3, px(86.)),
            (px(324.), 3, px(86.)),
            (px(324.) - 1, 2, px(86.)),
            (px(80.), 1, px(148.)),
            (px(324.), 3, px(86.)),
        ] {
            let bounds = Rect {
                x: 7,
                y: 11,
                width,
                height: px(300.),
            };
            view.layout(&mut ViewLayoutCx::new(bounds, dpi));
            let grid = &view.children[0];
            let cells: Vec<_> = grid.children.iter().map(|c| c.bounds().unwrap()).collect();
            assert_eq!(
                cells.iter().take_while(|c| c.y == cells[0].y).count(),
                columns
            );
            assert_eq!(cells[0].x, bounds.x + px(4.));
            assert_eq!(
                cells[columns - 1].x + cells[columns - 1].width,
                bounds.x + width - px(4.)
            );
            assert_eq!(cells[columns].x, cells[0].x);
            assert_eq!(
                cells[columns].y,
                cells[0].y + px(if columns == 1 { 36. } else { 50. })
            );
            assert_eq!(grid.bounds().unwrap().height, height);
            assert_eq!(view.children[1].bounds().unwrap().y, bounds.y + height);
            assert_eq!(cells[3].y + cells[3].height + px(4.), bounds.y + height);
        }
    }
}

#[cfg(all(feature = "grid", feature = "button"))]
#[test]
fn responsive_grid_uses_control_minimums_and_keeps_hit_targets_on_resize() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let builds = Arc::new(AtomicUsize::new(0));
    let observed = builds.clone();
    let bounds = Rect {
        x: 0,
        y: 0,
        width: 328,
        height: 160,
    };
    let runtime = live_view_runtime(
        (),
        move |_| {
            observed.fetch_add(1, Ordering::Relaxed);
            responsive_grid(
                Dp::new(80.),
                [1, 2].map(|id| {
                    button("Go")
                        .id(WidgetId(id))
                        .min_width(Dp::new(160.))
                        .on_click(id)
                }),
            )
            .gap(Dp::new(8.))
        },
        |_, _, cx| cx.skip_rebuild(),
        bounds,
        Dpi::standard(),
    );
    let second = || {
        runtime
            .interaction_plan()
            .hit_target_for_widget(WidgetId(2))
            .unwrap()
            .bounds
    };
    assert_eq!((second().x, second().y, second().width), (168, 0, 160));
    assert!(runtime.set_surface(
        Rect {
            width: 327,
            ..bounds
        },
        Dpi::standard()
    ));
    assert_eq!((second().x, second().width), (0, 327));
    assert!(second().y > 8);
    assert_eq!(
        runtime
            .dispatch_event(&ViewEvent::Click {
                widget: WidgetId(2)
            })
            .message_count,
        1
    );
    assert_eq!(builds.load(Ordering::Relaxed), 1);
}

#[cfg(all(feature = "button", feature = "static-icons"))]
#[test]
fn mixed_button_labels_share_measured_text_artwork_and_insets_with_paint() {
    let label = "导出 / Save WMWM 已完成";
    for dpi in [Dpi::standard(), Dpi::new(144.)] {
        let px = |dp: f32| Dp::new(dp).to_px(dpi).round_i32();
        for action in [
            button::<()>(label).icon_source(crate::ZsIcon::Save),
            primary_button(label).icon_source(crate::ZsIcon::Save),
            toolbar_button(label, crate::ZsIcon::Save),
        ] {
            let mut view = row([action
                .glyph_size(Dp::new(36.))
                .gap(Dp::new(10.))
                .padding_sides(Dp::new(4.), Dp::new(6.), Dp::new(12.), Dp::new(8.))]);
            let bounds = Rect {
                x: 0,
                y: 0,
                width: px(600.),
                height: px(100.),
            };
            view.layout(&mut ViewLayoutCx::new(bounds, dpi));
            let paint = |view: &ViewNode<()>| {
                let mut cx = ViewPaintCx::new(dpi);
                view.paint(&mut cx);
                cx.into_plan()
            };
            let style = paint(&view)
                .commands
                .iter()
                .find_map(|command| match command {
                    NativeDrawCommand::Text(t) => Some(t.style),
                    _ => None,
                })
                .unwrap();
            let mut measured = ViewTextMeasurements::default();
            measured.insert(
                label,
                style,
                0,
                crate::Size {
                    width: px(210.),
                    height: px(26.),
                },
            );
            view.layout(
                &mut ViewLayoutCx::new(bounds, dpi).with_text_measurements(Arc::new(measured)),
            );
            let control = view.children[0].bounds().unwrap();
            assert_eq!(control.width, px(4. + 36. + 10. + 210. + 12.));
            assert_eq!(control.height, px(6. + 36. + 8.));
            let plan = paint(&view);
            let icon = plan
                .commands
                .iter()
                .find_map(|cmd| match cmd {
                    NativeDrawCommand::Icon(i) => Some(i.bounds),
                    _ => None,
                })
                .unwrap();
            let text = plan
                .commands
                .iter()
                .find_map(|cmd| match cmd {
                    NativeDrawCommand::Text(t) => Some(t.bounds),
                    _ => None,
                })
                .unwrap();
            assert_eq!((icon.x, icon.width), (control.x + px(4.), px(36.)));
            assert_eq!(text.x, icon.x + icon.width + px(10.));
            assert_eq!(text.width, px(210.));
            assert!(text.height >= px(26.));
        }
    }
}

#[cfg(all(feature = "button", feature = "label"))]
#[test]
fn accessible_name_does_not_size_a_button_with_decorative_content() {
    let mut tree: ViewNode<()> = row([button("Very long accessible name ".repeat(20))
        .with_button_content(spacer().width(Dp::new(180.)).height(Dp::new(42.)))]);
    let dpi = Dpi::standard();
    tree.layout(&mut ViewLayoutCx::new(
        Rect {
            x: 0,
            y: 0,
            width: 400,
            height: 120,
        },
        dpi,
    ));
    let action = &tree.children[0];
    let outer = action.bounds().unwrap();
    let inner = action.children[0].bounds().unwrap();
    assert_eq!((inner.width, inner.height), (180, 42));
    assert_eq!(outer.width, 180 + action.padding_extent_px(dpi, false));
    assert_eq!(outer.height, 42 + action.padding_extent_px(dpi, true));
}

#[test]
fn skipping_a_message_preserves_side_effects_and_never_cancels_a_batch_rebuild() {
    let mut driver = TypedLiveViewDriver::new(
        0,
        |_| spacer::<u8>(),
        |state, msg, cx| match msg {
            0 => {
                cx.skip_rebuild();
                cx.focus(WidgetId(1));
                cx.command(Command::ShowMainWindow);
                cx.quit();
            }
            1 => *state += 1,
            _ => {
                cx.invalidate_subtree(WidgetId(1));
                cx.skip_rebuild();
            }
        },
        None,
        Rect {
            x: 0,
            y: 0,
            width: 240,
            height: 80,
        },
        Dpi::standard(),
    );
    let unchanged = driver.apply_messages(vec![0]);
    assert_eq!(unchanged.message_count, 1);
    assert_eq!(unchanged.work, ViewWorkStats::default());
    assert_eq!(unchanged.revision, 0);
    assert!(!unchanged.redraw);
    assert_eq!(unchanged.commands, vec![Command::ShowMainWindow]);
    assert_eq!(unchanged.focus_request, Some(WidgetId(1)));
    assert!(unchanged.quit_requested);
    for (i, messages) in [vec![0, 1], vec![1, 0], vec![2]].into_iter().enumerate() {
        let changed = driver.apply_messages(messages);
        assert!(changed.redraw);
        assert_eq!(changed.revision, i as u64 + 1);
        assert_eq!(changed.work.layout_nodes, 1);
    }
    assert_eq!(driver.state, 2);
}

#[cfg(feature = "scroll")]
#[test]
fn skipped_scroll_notification_still_moves_retained_content() {
    let id = WidgetId(71);
    let mut driver = TypedLiveViewDriver::new(
        (),
        move |_| {
            scroll(spacer().height(Dp::new(400.0)))
                .id(id)
                .on_scroll(|_| ())
        },
        |_, (), cx| cx.skip_rebuild(),
        None,
        Rect {
            x: 0,
            y: 0,
            width: 200,
            height: 80,
        },
        Dpi::standard(),
    );
    let update = driver.dispatch_event(&ViewEvent::ScrollBy {
        widget: id,
        delta_y: Dp::new(44.0),
    });
    assert_eq!(update.message_count, 1);
    assert_eq!(update.work.rebuilt_nodes, 0);
    assert!(update.work.layout_nodes > 0);
    assert!(update.redraw);
    assert_eq!(driver.view.children[0].bounds().unwrap().y, -44);
}

#[test]
fn application_feedback_asymmetric_padding_matches_layout_and_measurement() {
    for dpi in [Dpi::standard(), Dpi::new(144.0), Dpi::new(192.0)] {
        let mut view: ViewNode<()> = column([spacer().flex(1.0)])
            .padding_sides(Dp::new(4.0), Dp::new(6.0), Dp::new(10.0), Dp::new(12.0))
            .align(ViewAlign::Stretch);
        let bounds = Rect {
            x: 20,
            y: 30,
            width: 200,
            height: 100,
        };
        view.layout(&mut ViewLayoutCx::new(bounds, dpi));
        let px = |value: f32| Dp::new(value).to_px(dpi).round_i32();
        assert_eq!(
            view.children[0].bounds(),
            Some(Rect {
                x: 20 + px(4.0),
                y: 30 + px(6.0),
                width: 200 - px(4.0) - px(10.0),
                height: 100 - px(6.0) - px(12.0),
            })
        );
        let measured: ViewNode<()> = column([spacer().width(Dp::new(20.0)).height(Dp::new(30.0))])
            .padding_xy(Dp::new(7.0), Dp::new(9.0));
        let measurements = ViewTextMeasurements::default();
        assert_eq!(
            intrinsic_width_px(
                &measured,
                dpi,
                1.0,
                &measurements,
                WidthMeasurement::Minimum
            ),
            px(20.0) + 2 * px(7.0)
        );
        assert_eq!(
            intrinsic_min_height_px(&measured, 200, dpi, 1.0, &measurements),
            px(30.0) + 2 * px(9.0)
        );
    }
}

#[test]
fn application_feedback_padding_last_modifier_wins() {
    let node: ViewNode<()> = spacer()
        .padding_xy(Dp::new(8.0), Dp::new(2.0))
        .padding(Dp::new(3.0));
    assert_eq!(node.style.resolved_padding(), Some([Dp::new(3.0); 4]));
    let node = node.padding_xy(Dp::new(5.0), Dp::new(1.0));
    assert_eq!(
        node.style.resolved_padding(),
        Some([Dp::new(5.0), Dp::new(1.0), Dp::new(5.0), Dp::new(1.0)])
    );
}

#[test]
fn application_feedback_border_preserves_content_and_uses_theme_color() {
    let mut node: ViewNode<()> = column([spacer().bg(ThemeColorToken::Accent).flex(1.0)])
        .radius(Dp::new(8.0))
        .border(ThemeColorToken::Border);
    let bounds = Rect {
        x: 0,
        y: 0,
        width: 120,
        height: 60,
    };
    node.layout(&mut ViewLayoutCx::new(bounds, Dpi::standard()));
    assert_eq!(node.children[0].bounds(), Some(bounds));
    let mut cx = ViewPaintCx::new(Dpi::standard());
    node.paint(&mut cx);
    let commands = &cx.plan().commands;
    assert!(matches!(
        commands[0],
        NativeDrawCommand::FillRect {
            fill: NativeDrawFill::Role(ColorRole::Accent),
            ..
        }
    ));
    assert!(commands.iter().any(|command| matches!(command,
        NativeDrawCommand::RoundRect {
            rect, fill: NativeDrawFill::RoleWithAlpha { alpha: 0, .. },
            stroke: Some(NativeDrawFill::Role(ColorRole::Border)), radius: 8,
        } if *rect == bounds)));
}

#[cfg(feature = "label")]
#[test]
fn application_feedback_label_wrap_changes_measurement_and_paint() {
    let content = "A long label that wraps across several lines in a narrow column";
    let make = |wrap| {
        column([
            text::<()>(content).text_wrap(wrap),
            spacer().height(Dp::new(10.0)),
        ])
        .align(ViewAlign::Stretch)
    };
    let bounds = Rect {
        x: 0,
        y: 0,
        width: 120,
        height: 400,
    };
    let mut wrapped = make(crate::TextWrap::Word);
    let mut single = make(crate::TextWrap::NoWrap);
    wrapped.layout(&mut ViewLayoutCx::new(bounds, Dpi::standard()));
    single.layout(&mut ViewLayoutCx::new(bounds, Dpi::standard()));
    assert!(wrapped.children[1].bounds().unwrap().y > single.children[1].bounds().unwrap().y);
    let mut cx = ViewPaintCx::new(Dpi::standard());
    wrapped.paint(&mut cx);
    assert!(cx.plan().commands.iter().any(|command| matches!(command,
        NativeDrawCommand::Text(text) if text.text == content && text.style.wrap == crate::TextWrap::Word)));
}

#[cfg(feature = "textbox")]
#[test]
fn application_feedback_wrap_keeps_single_line_input_contract() {
    let input: ViewNode<()> = textbox("A line").text_wrap(crate::TextWrap::Word);
    assert!(matches!(
        input.kind,
        ViewNodeKind::Textbox {
            multiline: false,
            wrap: crate::TextWrap::NoWrap,
            ..
        }
    ));
    let editor: ViewNode<()> = text_editor("Two lines").text_wrap(crate::TextWrap::NoWrap);
    assert!(matches!(
        editor.kind,
        ViewNodeKind::Textbox {
            multiline: true,
            wrap: crate::TextWrap::NoWrap,
            ..
        }
    ));
}

#[cfg(all(feature = "scroll", feature = "label"))]
#[test]
fn application_feedback_scroll_survives_rebuild_and_respects_controlled_reset() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let mode = Arc::new(AtomicUsize::new(0));
    let state = mode.clone();
    let id = WidgetId::new(71001);
    let runtime = live_view_runtime(
        (),
        move |_| {
            let mode = state.load(Ordering::SeqCst);
            let mut node =
                scroll(text("Top").height(Dp::new(if mode == 2 { 20.0 } else { 400.0 }))).id(id);
            if mode == 1 {
                node = node.scroll_y(Dp::new(0.0));
            }
            node
        },
        |_, _: (), _| {},
        Rect {
            x: 0,
            y: 0,
            width: 200,
            height: 80,
        },
        Dpi::standard(),
    );
    let text_y = || {
        runtime
            .draw_plan()
            .commands
            .into_iter()
            .find_map(|command| match command {
                NativeDrawCommand::Text(text) if text.text == "Top" => Some(text.bounds.y),
                _ => None,
            })
            .unwrap()
    };
    runtime.dispatch_event(&ViewEvent::ScrollBy {
        widget: id,
        delta_y: Dp::new(44.0),
    });
    assert_eq!(text_y(), -44);
    runtime.refresh();
    assert_eq!(text_y(), -44);
    assert!(runtime.suspend());
    assert!(runtime.draw_plan().commands.is_empty());
    assert!(runtime.resume().redraw);
    assert_eq!(text_y(), -44);
    assert!(runtime.suspend());
    mode.store(1, Ordering::SeqCst);
    assert!(runtime.resume().redraw);
    assert_eq!(text_y(), 0);
    mode.store(0, Ordering::SeqCst);
    runtime.dispatch_event(&ViewEvent::ScrollBy {
        widget: id,
        delta_y: Dp::new(44.0),
    });
    runtime.refresh();
    assert_eq!(text_y(), -44);
    assert!(runtime.suspend());
    mode.store(2, Ordering::SeqCst);
    assert!(runtime.resume().redraw);
    assert_eq!(text_y(), 0);
}

#[cfg(feature = "scroll")]
#[test]
fn application_feedback_scroll_does_not_transfer_between_different_ids() {
    let mut previous: ViewNode<()> = scroll(spacer())
        .id(WidgetId::new(71002))
        .scroll_y(Dp::new(40.0));
    let mut next: ViewNode<()> = scroll(spacer()).id(WidgetId::new(71003));
    next.restore_adaptive_scroll_state(&previous);
    assert!(matches!(next.kind, ViewNodeKind::Scroll { offset_y, .. } if offset_y == Dp::new(0.0)));
    previous.id = next.id;
    next.restore_adaptive_scroll_state(&previous);
    assert!(
        matches!(next.kind, ViewNodeKind::Scroll { offset_y, .. } if offset_y == Dp::new(40.0))
    );
}
