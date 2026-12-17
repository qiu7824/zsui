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
fn labelled_buttons_center_the_whole_group_and_keep_the_gap_on_resize() {
    let label = "保存 Save";
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let dpi = Dpi::new(96.0 * scale);
        let px = |v| Dp::new(v).to_px(dpi).round_i32();
        for action in [button::<()>(label), primary_button(label).enabled(false)] {
            let mut view = action
                .icon_source(crate::ZsIcon::Save)
                .with_platform_style_override(crate::ZsPlatformStyle::Windows);
            let style = SemanticTextStyle::for_role(TextRole::Button);
            let mut measures = ViewTextMeasurements::default();
            measures.insert(
                label,
                style,
                0,
                crate::Size {
                    width: px(64.0),
                    height: px(20.0),
                },
            );
            let measures = Arc::new(measures);
            for width in [120., 246., 280., 62., 120.] {
                let bounds = Rect {
                    x: 19,
                    y: 8,
                    width: px(width),
                    height: px(32.),
                };
                view.layout(
                    &mut ViewLayoutCx::new(bounds, dpi).with_text_measurements(measures.clone()),
                );
                let mut paint = ViewPaintCx::new(dpi);
                view.paint(&mut paint);
                let plan = paint.into_plan();
                let icon = plan
                    .commands
                    .iter()
                    .find_map(|cmd| match cmd {
                        NativeDrawCommand::Icon(icon) => Some(icon.bounds),
                        _ => None,
                    })
                    .unwrap();
                let text = plan
                    .commands
                    .iter()
                    .find_map(|cmd| match cmd {
                        NativeDrawCommand::Text(text) => Some(text),
                        _ => None,
                    })
                    .unwrap();
                assert_eq!(icon.width, px(16.));
                assert_eq!(text.style.horizontal_align, crate::HorizontalAlign::Start);
                assert_eq!(text.bounds.x - icon.x - icon.width, px(6.));
                let inset_top = bounds.y + px(5.);
                let inset_bottom = bounds.y + bounds.height - px(6.);
                assert!(icon.y >= inset_top && icon.y + icon.height <= inset_bottom);
                let center_delta =
                    (icon.y * 2 + icon.height - inset_top - inset_bottom) as f32 / 2.;
                assert!((center_delta - 1.5 * scale).abs() <= 0.5);
                let left = icon.x - bounds.x;
                let right = bounds.x + bounds.width - text.bounds.x - text.bounds.width;
                assert!(left.abs_diff(right) <= 1);
                assert!(left >= px(11.) && right >= px(11.));
                assert_eq!(
                    text.bounds.width,
                    px(64.).min(bounds.width - 2 * px(11.) - px(16.) - px(6.))
                );
            }
        }
    }
}

#[cfg(feature = "icon")]
#[test]
fn explicit_icon_size_centers_in_the_original_slot_at_fractional_dpi() {
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0] {
        let dpi = Dpi::new(96.0 * scale);
        let px = |dp| Dp::new(dp).to_px(dpi).round_i32();
        let slot = Rect {
            x: 7,
            y: 13,
            width: px(24.),
            height: px(32.),
        };
        let expected = Rect {
            x: slot.x + px(4.),
            y: slot.y + px(8.),
            width: px(16.),
            height: px(16.),
        };
        let symbol = crate::ZsIcon::Search;
        for node in [
            icon::<()>(symbol).icon_size(crate::ZsIconSize::Small),
            icon(symbol).glyph_size(Dp::new(16.)),
        ] {
            let mut view = node.with_platform_style_override(crate::ZsPlatformStyle::Windows);
            view.layout(&mut ViewLayoutCx::new(slot, dpi));
            let mut paint = ViewPaintCx::new(dpi);
            view.paint(&mut paint);
            let [NativeDrawCommand::Icon(glyph)] = paint.plan().commands.as_slice() else {
                panic!("expected one icon");
            };
            assert_eq!(glyph.bounds, expected, "scale {scale}");
        }
    }
}

#[cfg(all(feature = "button", feature = "icon"))]
#[test]
fn collapsed_icon_slots_have_no_visible_artwork() {
    let dpi = Dpi::standard();
    let symbol = crate::ZsIcon::Search;
    for mut view in [
        icon::<()>(symbol).glyph_size(Dp::new(16.)),
        icon_button("Search", symbol),
    ] {
        for (width, height) in [(0, 32), (32, 0)] {
            let slot = Rect {
                x: 5,
                y: 7,
                width,
                height,
            };
            view.layout(&mut ViewLayoutCx::new(slot, dpi));
            let mut paint = ViewPaintCx::new(dpi);
            view.paint(&mut paint);
            for cmd in &paint.plan().commands {
                if let NativeDrawCommand::Icon(icon) = cmd {
                    assert_eq!((icon.bounds.width, icon.bounds.height), (0, 0));
                }
            }
        }
    }
}

#[cfg(all(feature = "button", feature = "icon"))]
#[test]
fn standalone_and_button_artwork_respect_role_overrides_and_icon_button_hit_slots() {
    let symbol = crate::ZsIcon::Settings;
    let windows = crate::ZsPlatformStyle::Windows;
    let square = || icon_button::<()>("Settings", symbol);
    for (node, slot, art) in [
        (icon(symbol).glyph_size(Dp::new(28.)), 28, 28),
        (icon(symbol).glyph_size(Dp::new(16.)), 20, 16),
        (icon(symbol).icon_role(crate::ZsIconRole::Small), 16, 16),
        (
            icon(symbol)
                .glyph_size(Dp::new(32.))
                .max_width(Dp::new(24.))
                .max_height(Dp::new(24.)),
            24,
            24,
        ),
        (square(), 32, 20),
        (square().icon_role(crate::ZsIconRole::Small), 32, 16),
        (square().icon_size(crate::ZsIconSize::Large), 32, 32),
        (
            square()
                .icon_role(crate::ZsIconRole::Small)
                .glyph_size(Dp::new(24.)),
            32,
            24,
        ),
    ] {
        // Use an explicit square for the button constructors on other host platforms.
        let node = if matches!(node.kind, ViewNodeKind::Button { .. }) {
            node.width(Dp::new(32.)).height(Dp::new(32.))
        } else {
            node
        };
        let mut view = row([node.with_platform_style_override(windows)]);
        view.layout(&mut ViewLayoutCx::new(
            Rect {
                x: 0,
                y: 0,
                width: 300,
                height: 80,
            },
            Dpi::standard(),
        ));
        let outer = view.children[0].bounds().unwrap();
        let mut paint = ViewPaintCx::new(Dpi::standard());
        view.paint(&mut paint);
        let glyph = paint
            .plan()
            .commands
            .iter()
            .find_map(|cmd| match cmd {
                NativeDrawCommand::Icon(icon) => Some(icon.bounds),
                _ => None,
            })
            .unwrap();
        assert_eq!((outer.width, outer.height), (slot, slot));
        assert_eq!((glyph.width, glyph.height), (art, art));
        assert_eq!(
            (glyph.x - outer.x, glyph.y - outer.y),
            ((slot - art) / 2, (slot - art) / 2)
        );
    }
}

#[cfg(all(feature = "grid", feature = "button", feature = "static-icons"))]
#[test]
fn responsive_grid_centers_mixed_height_actions_with_matching_hit_targets() {
    let id = WidgetId(823);
    for (align, offset) in [
        (ViewAlign::Auto, 8),
        (ViewAlign::Start, 0),
        (ViewAlign::End, 16),
    ] {
        let mut grid = responsive_grid(
            Dp::new(140.),
            [
                button("Save")
                    .icon_source(crate::ZsIcon::Save)
                    .height(Dp::new(32.))
                    .id(id)
                    .on_click(()),
                toolbar_button("Settings", crate::ZsIcon::Settings).height(Dp::new(48.)),
            ],
        )
        .align(align);
        grid.layout(&mut ViewLayoutCx::new(
            Rect {
                x: 0,
                y: 10,
                width: 480,
                height: 80,
            },
            Dpi::standard(),
        ));
        let first = grid.children[0].bounds().unwrap();
        assert_eq!(first.y, 10 + offset);
        assert_eq!(
            grid.interaction_plan()
                .hit_target_for_widget(id)
                .unwrap()
                .bounds,
            first
        );
    }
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
