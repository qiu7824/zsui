use super::*;
use std::sync::atomic::{AtomicIsize, AtomicUsize};

pub(super) fn on_ui(test: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        let _guard = windows_win32_view_input_route_test_lock();
        let _paint = crate::windows_gdi_renderer::WindowsBufferedPaintSession::new();
        test();
    })
    .join()
    .expect("native integration test UI thread");
}

#[cfg(feature = "label")]
#[test]
#[ignore = "requires a desktop session and a temporary non-activating window"]
fn win32_frame_rebuild_waits_for_paint_and_merges_the_final_plan() {
    use windows_sys::Win32::Graphics::Gdi::GetUpdateRect;
    use windows_sys::Win32::UI::WindowsAndMessaging::{PeekMessageW, PM_REMOVE};

    on_ui(|| {
        let handle = crate::UiInvalidationHandle::new();
        let builds = Arc::new(AtomicUsize::new(0));
        let value = Arc::new(AtomicUsize::new(0));
        let runtime = crate::native_window("Frame test")
            .invalidation_handle(handle.clone())
            .stateful_view(
                (),
                {
                    let builds = builds.clone();
                    let value = value.clone();
                    move |_| {
                        builds.fetch_add(1, Ordering::SeqCst);
                        crate::text(value.load(Ordering::SeqCst).to_string())
                    }
                },
                |_, (): (), _| {},
            )
            .native_view_input_runtime();
        let plan = runtime.current_composed_draw_plan();
        let route = WindowsWin32ViewInputRoute::from_shared_runtime(runtime);
        let windows = create_owned_windows_for_specs_with_draw_plans_and_input_routes(
            &[WindowSpec::new("ZSUI frame test")
                .size(260, 120)
                .visible(false)],
            &[plan],
            &[Some(route)],
        )
        .unwrap();
        let hwnd = windows[0].main();
        let dispatch = |message| unsafe {
            let mut event = zeroed();
            assert_ne!(
                PeekMessageW(&mut event, hwnd, message, message, PM_REMOVE),
                0,
                "missing message {message:#x}"
            );
            DispatchMessageW(&event);
        };
        unsafe {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            UpdateWindow(hwnd);
        }
        let before = builds.load(Ordering::SeqCst);
        assert!(handle.request_rebuild());
        dispatch(ZSUI_WIN32_INVALIDATE_VIEW_MESSAGE);
        for i in 1..=1_000 {
            value.store(i, Ordering::SeqCst);
            assert!(!handle.request_rebuild());
        }
        assert_eq!(builds.load(Ordering::SeqCst), before);
        dispatch(WM_PAINT);
        assert_eq!(builds.load(Ordering::SeqCst), before + 1);
        let final_plan = window_draw_plan(hwnd).unwrap();
        assert!(final_plan
            .commands
            .iter()
            .any(|c| matches!(c, crate::NativeDrawCommand::Text(t) if t.text == "1000")));
        assert_eq!(unsafe { GetUpdateRect(hwnd, null_mut(), 0) }, 0);

        // An intermediate change that reverts before paint has no damage.
        install_windows_win32_window_draw_plan(hwnd, NativeDrawPlan::default());
        install_windows_win32_window_draw_plan(hwnd, (*final_plan).clone());
        assert_eq!(unsafe { GetUpdateRect(hwnd, null_mut(), 0) }, 0);
        dispatch(WM_PAINT);
        assert!(take_window_damage_base(hwnd).is_none());
        assert_eq!(builds.load(Ordering::SeqCst), before + 1);
    });
}

#[cfg(all(feature = "textbox", feature = "button", feature = "label"))]
#[test]
#[ignore = "requires a desktop session and two temporary non-activating windows"]
fn win32_frame_rebuild_isolates_windows_and_keeps_ordered_input_and_restore() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PeekMessageW, PM_NOREMOVE, PM_REMOVE, SW_HIDE,
    };

    on_ui(|| {
        let handles = [
            crate::UiInvalidationHandle::new(),
            crate::UiInvalidationHandle::new(),
        ];
        let builds = [Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0))];
        let values = [Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0))];
        let mut plans = Vec::new();
        let mut routes = Vec::new();
        let mut specs = Vec::new();
        #[derive(Clone)]
        enum Msg {
            Edited(String),
            Push(char),
        }
        for i in 0..2 {
            let n = builds[i].clone();
            let value = values[i].clone();
            let title = format!("ZSUI isolated frame {i}");
            let runtime = crate::native_window(&title)
                .size(320, 160)
                .release_view_when_hidden()
                .invalidation_handle(handles[i].clone())
                .stateful_view_with_app_commands(
                    String::new(),
                    move |state| {
                        n.fetch_add(1, Ordering::SeqCst);
                        crate::column([
                            crate::textbox(state)
                                .id(crate::WidgetId::new(1))
                                .on_change(Msg::Edited),
                            crate::button("A")
                                .id(crate::WidgetId::new(2))
                                .on_click(Msg::Push('A')),
                            crate::text(format!("window-{i}-{}", value.load(Ordering::SeqCst))),
                        ])
                    },
                    |state, message, _| match message {
                        Msg::Edited(value) => *state = value,
                        Msg::Push(ch) => state.push(ch),
                    },
                    |command| match command {
                        Command::Custom { id, .. } if id == "first" => Some(Msg::Push('1')),
                        Command::Custom { id, .. } if id == "second" => Some(Msg::Push('2')),
                        _ => None,
                    },
                )
                .native_view_input_runtime();
            let spec = WindowSpec::new(title).size(320, 160).visible(false);
            #[cfg(feature = "window-surface")]
            let spec = if i == 1 {
                let mut spec = spec.decorations(false);
                spec.transparent = true;
                spec.integration.surface = crate::WindowSurface::PerPixelAlpha {
                    hit_test: crate::AlphaHitTest::TransparentPixels,
                };
                spec
            } else {
                spec
            };
            specs.push(spec);
            plans.push(runtime.current_composed_draw_plan());
            routes.push(Some(WindowsWin32ViewInputRoute::from_shared_runtime(
                runtime,
            )));
        }
        let windows = create_owned_windows_for_specs_with_draw_plans_and_input_routes(
            &specs, &plans, &routes,
        )
        .unwrap();
        drop(routes);
        let a = windows[0].main();
        let b = windows[1].main();
        let dispatch = |hwnd, message| unsafe {
            let mut event = zeroed();
            assert_ne!(
                PeekMessageW(&mut event, hwnd, message, message, PM_REMOVE),
                0,
                "missing {message:#x} for window {hwnd:?}"
            );
            DispatchMessageW(&event);
        };
        let idle = |hwnd| unsafe {
            let mut event = zeroed();
            for message in [ZSUI_WIN32_INVALIDATE_VIEW_MESSAGE, WM_PAINT] {
                assert_eq!(
                    PeekMessageW(&mut event, hwnd, message, message, PM_NOREMOVE),
                    0,
                    "unexpected {message:#x} for idle window {hwnd:?}"
                );
            }
        };
        let shows = |hwnd, text: &str| {
            window_draw_plan(hwnd)
                .unwrap()
                .commands
                .iter()
                .any(|cmd| matches!(cmd, crate::NativeDrawCommand::Text(t) if t.text == text))
        };
        for hwnd in [a, b] {
            unsafe {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                UpdateWindow(hwnd);
            }
        }
        let b_before = builds[1].load(Ordering::SeqCst);
        let point = |widget| {
            let routes = window_view_input_routes().lock().unwrap();
            let record = routes
                .iter()
                .find(|record| record.hwnd == a as isize)
                .unwrap();
            let bounds = record
                .route
                .interaction_plan()
                .unwrap()
                .hit_target_for_widget(crate::WidgetId::new(widget))
                .unwrap()
                .bounds;
            crate::Point {
                x: bounds.x + 2,
                y: bounds.y + bounds.height / 2,
            }
        };
        dispatch_windows_win32_window_view_click(a, point(1)).unwrap();
        let external = handles[0].clone();
        let published = values[0].clone();
        std::thread::spawn(move || {
            for value in 1..=1_000 {
                published.store(value, Ordering::SeqCst);
                assert_eq!(external.request_rebuild(), value == 1);
            }
        })
        .join()
        .unwrap();
        dispatch(a, ZSUI_WIN32_INVALIDATE_VIEW_MESSAGE);
        for text in ["中", "文"] {
            assert_eq!(
                dispatch_windows_win32_window_view_text_input(a, text)
                    .unwrap()
                    .message_count,
                1
            );
        }
        let hover = point(2);
        let before = builds[0].load(Ordering::SeqCst);
        dispatch_windows_frame_pointer_move(a, hover, crate::ZsPointerModifiers::default())
            .unwrap();
        dispatch(a, WM_PAINT);
        assert_eq!(builds[0].load(Ordering::SeqCst), before + 1);
        assert!(shows(a, "中文") && shows(a, "window-0-1000"));
        assert_eq!(builds[1].load(Ordering::SeqCst), b_before);
        assert!(shows(b, "window-1-0"));
        idle(a);
        idle(b);

        // The first window stays suspended while commands and a second
        // window's frame proceed. Restore reads the latest values just once.
        unsafe {
            ShowWindow(a, SW_HIDE);
        }
        assert!(window_draw_plan(a).is_none());
        values[0].store(1001, Ordering::SeqCst);
        assert!(handles[0].request_rebuild());
        handles[0]
            .request_app_command(Command::custom("first"))
            .unwrap();
        handles[0]
            .request_app_command(Command::custom("second"))
            .unwrap();
        dispatch(a, ZSUI_WIN32_INVALIDATE_VIEW_MESSAGE);
        dispatch(a, ZSUI_WIN32_INVALIDATE_VIEW_MESSAGE);
        assert!(window_draw_plan(a).is_none());
        for value in 1..=1_000 {
            values[1].store(value, Ordering::SeqCst);
            assert_eq!(handles[1].request_rebuild(), value == 1);
        }
        dispatch(b, ZSUI_WIN32_INVALIDATE_VIEW_MESSAGE);
        assert_eq!(builds[1].load(Ordering::SeqCst), b_before);
        dispatch(b, WM_PAINT);
        assert_eq!(builds[1].load(Ordering::SeqCst), b_before + 1);
        assert!(shows(b, "window-1-1000"));
        idle(b);
        let suspended = builds[0].load(Ordering::SeqCst);
        unsafe {
            ShowWindow(a, SW_SHOWNOACTIVATE);
            UpdateWindow(a);
        }
        assert_eq!(builds[0].load(Ordering::SeqCst), suspended + 1);
        assert!(shows(a, "中文12") && shows(a, "window-0-1001"));
        assert_eq!(
            windows_win32_window_view_input_report(a)
                .unwrap()
                .message_count,
            4
        );
        assert_eq!(
            windows_win32_window_view_input_report(b)
                .unwrap()
                .message_count,
            0
        );
        #[cfg(feature = "window-surface")]
        {
            let services = windows[1].services.as_ref().unwrap();
            assert!(services.direct2d.borrow().is_some());
            unsafe {
                ShowWindow(b, SW_HIDE);
            }
            assert!(window_draw_plan(b).is_none());
            assert!(
                services.direct2d.borrow().is_none(),
                "hidden surface still owns its DIB"
            );
            // A stale paint or a hidden resize must neither resurrect the
            // renderer nor consume the pending external update.
            values[1].store(8, Ordering::SeqCst);
            assert!(handles[1].request_rebuild());
            dispatch(b, ZSUI_WIN32_INVALIDATE_VIEW_MESSAGE);
            let before = builds[1].load(Ordering::SeqCst);
            unsafe {
                SendMessageW(b, WM_PAINT, 0, 0);
                SendMessageW(b, WM_SIZE, 0, 0);
            }
            assert!(services.direct2d.borrow().is_none());
            assert_eq!(builds[1].load(Ordering::SeqCst), before);
            unsafe {
                ShowWindow(b, SW_SHOWNOACTIVATE);
                UpdateWindow(b);
            }
            assert!(services.direct2d.borrow().is_some());
            assert_eq!(builds[1].load(Ordering::SeqCst), before + 1);
            assert!(shows(b, "window-1-8"));
        }
        drop(windows);
        for handle in handles {
            assert!(!handle.request_rebuild());
            assert!(handle.request_app_command(Command::Quit).is_err());
        }
    });
}

fn placement(id: crate::NativeHostId) -> crate::NativeHostPlacement {
    crate::NativeHostPlacement {
        id,
        widget: crate::WidgetId(id.get()),
        bounds: crate::Rect {
            x: 12,
            y: 18,
            width: 220,
            height: 80,
        },
        clip: crate::Rect {
            x: 32,
            y: 18,
            width: 180,
            height: 80,
        },
        focusable: true,
    }
}

#[test]
fn native_child_identity_clipping_overlay_and_destruction_follow_view_lifetime() {
    on_ui(|| {
        struct Child {
            window: interop::NativeChildWindow,
            destroyed: Arc<AtomicUsize>,
        }
        impl interop::WindowsNativeChild for Child {
            fn window(&self) -> &interop::NativeChildWindow {
                &self.window
            }
        }
        impl Drop for Child {
            fn drop(&mut self) {
                self.destroyed.fetch_add(1, Ordering::SeqCst);
            }
        }
        let created = Arc::new(AtomicUsize::new(0));
        let destroyed = Arc::new(AtomicUsize::new(0));
        let handle = Arc::new(AtomicIsize::new(0));
        let id = crate::NativeHostId::new(801);
        let hooks = interop::WindowsWindowHooks::new()
            .child(id, {
                let created = created.clone();
                let destroyed = destroyed.clone();
                let handle = handle.clone();
                move |parent| {
                    let window = parent.edit("native", false)?;
                    handle.store(window.hwnd() as isize, Ordering::SeqCst);
                    created.fetch_add(1, Ordering::SeqCst);
                    Ok(Box::new(Child {
                        window,
                        destroyed: destroyed.clone(),
                    }))
                }
            })
            .unwrap();
        let mut spec = WindowSpec::new("Native slot lifetime")
            .size(320, 200)
            .visible(false);
        spec.windows_hooks = Some(hooks);
        let mut plan = NativeDrawPlan::default();
        plan.native_hosts.push(placement(id));
        let windows =
            create_owned_windows_for_specs_with_draw_plans(&[spec], &[Some(plan.clone())]).unwrap();
        let child = handle.load(Ordering::SeqCst) as HWND;
        assert_eq!(created.load(Ordering::SeqCst), 1);
        assert_ne!(unsafe { IsWindow(child) }, 0);
        plan.native_occlusions
            .push(crate::native_host::NativeSurfaceOcclusion {
                bounds: crate::Rect {
                    x: 60,
                    y: 20,
                    width: 30,
                    height: 30,
                },
                hosts_before: 1,
                drops_before: 0,
            });
        assert!(set_windows_win32_window_draw_plan(windows[0].main(), plan));
        assert_eq!(created.load(Ordering::SeqCst), 1);
        unsafe {
            use windows_sys::Win32::Graphics::Gdi::{
                CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion,
            };
            let region = CreateRectRgn(0, 0, 0, 0);
            assert!(!region.is_null());
            assert_ne!(GetWindowRgn(child, region), 0);
            assert_eq!(PtInRegion(region, 0, 5), 0);
            assert_ne!(PtInRegion(region, 28, 7), 0);
            assert_eq!(PtInRegion(region, 50, 7), 0);
            DeleteObject(region);
        }
        set_windows_win32_window_draw_plan(windows[0].main(), NativeDrawPlan::default());
        assert_eq!(destroyed.load(Ordering::SeqCst), 1);
        assert_eq!(unsafe { IsWindow(child) }, 0);
        let mut plan = NativeDrawPlan::default();
        plan.native_hosts.push(placement(id));
        set_windows_win32_window_draw_plan(windows[0].main(), plan);
        assert_eq!(created.load(Ordering::SeqCst), 2);
        drop(windows);
        assert_eq!(destroyed.load(Ordering::SeqCst), 2);
    });
}

#[test]
fn message_filters_are_ordered_scoped_and_released_after_reentrant_destroy() {
    on_ui(|| {
        struct Filter {
            log: Arc<Mutex<Vec<u8>>>,
            id: u8,
            consume: bool,
            destroy: bool,
            drops: Arc<AtomicUsize>,
        }
        impl interop::NativeMessageFilter for Filter {
            fn pre_translate(&mut self, message: &MSG) -> bool {
                self.log.lock().unwrap().push(self.id);
                if self.destroy {
                    unsafe {
                        DestroyWindow(message.hwnd);
                    }
                }
                self.consume
            }
        }
        impl Drop for Filter {
            fn drop(&mut self) {
                self.drops.fetch_add(1, Ordering::SeqCst);
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let drops = Arc::new(AtomicUsize::new(0));
        let mut hooks = interop::WindowsWindowHooks::new();
        for id in 1..=3 {
            let log = log.clone();
            let drops = drops.clone();
            hooks = hooks.message_filter(move || {
                Box::new(Filter {
                    log: log.clone(),
                    id,
                    consume: id == 2,
                    destroy: id == 2,
                    drops: drops.clone(),
                })
            });
        }
        let mut spec = WindowSpec::new("Scoped message filters").visible(false);
        spec.windows_hooks = Some(hooks);
        let windows = create_owned_windows_for_specs(&[spec]).unwrap();
        let services = windows[0].services.as_ref().unwrap().clone();
        let message = MSG {
            hwnd: windows[0].main(),
            message: WM_KEYDOWN,
            wParam: 0x41,
            ..unsafe { zeroed() }
        };
        assert!(services.pre_translate(&message));
        assert_eq!(*log.lock().unwrap(), vec![1, 2]);
        assert_eq!(drops.load(Ordering::SeqCst), 3);
        assert!(!services.pre_translate(&message));
        drop(windows);
    });
}

#[test]
fn missing_native_provider_is_an_error_before_showing_the_window() {
    on_ui(|| {
        let mut plan = NativeDrawPlan::default();
        plan.native_hosts
            .push(placement(crate::NativeHostId::new(99)));
        let result = create_owned_windows_for_specs_with_draw_plans(
            &[WindowSpec::new("Missing provider").visible(false)],
            &[Some(plan)],
        );
        assert!(
            matches!(result, Err(ZsuiError::InvalidSpec { field, .. }) if field == "native_host.provider")
        );
    });
}

#[cfg(feature = "window-chrome")]
#[test]
fn integrated_title_bar_reserves_real_system_buttons_and_native_hit_codes() {
    on_ui(|| {
        let mut spec = WindowSpec::new("Integrated caption")
            .size(480, 240)
            .visible(false);
        spec.custom_title_bar = true;
        spec.integration.title_bar = Some(crate::IntegratedTitleBar::default());
        let windows = create_owned_windows_for_specs(&[spec]).unwrap();
        let hwnd = windows[0].main();
        let metrics = windows[0]
            .services
            .as_ref()
            .unwrap()
            .caption_metrics
            .get()
            .unwrap();
        assert!(metrics.buttons.width > 0 && metrics.dpi >= 96);
        let mut point = POINT {
            x: metrics.buttons.x + metrics.buttons.width / 2,
            y: metrics.buttons.y + metrics.buttons.height / 2,
        };
        unsafe {
            windows_sys::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut point);
            let packed = ((point.y as u16 as u32) << 16) | point.x as u16 as u32;
            assert_eq!(
                SendMessageW(hwnd, WM_NCHITTEST, 0, packed as isize),
                windows_sys::Win32::UI::WindowsAndMessaging::HTMAXBUTTON as isize
            );
        }
    });
}

#[cfg(feature = "hotkey")]
#[test]
fn global_hotkey_conflicts_are_reported_and_ownership_is_released() {
    on_ui(|| {
        let windows = create_owned_windows_for_specs(&[
            WindowSpec::new("Hotkey owner").visible(false),
            WindowSpec::new("Hotkey contender").visible(false),
        ])
        .unwrap();
        let binding =
            crate::HotkeySpec::new("Ctrl+Alt+Shift+F24", Command::custom("native.hotkey"));
        let first =
            WindowsGlobalHotkeys::register(windows[0].main(), std::slice::from_ref(&binding))
                .unwrap();
        assert!(
            WindowsGlobalHotkeys::register(windows[1].main(), std::slice::from_ref(&binding))
                .is_err()
        );
        drop(first);
        let second = WindowsGlobalHotkeys::register(windows[1].main(), &[binding]).unwrap();
        assert_eq!(second.commands.len(), 1);
        drop(second);
    });
}

#[test]
fn native_palette_queries_match_window_paint_in_dark_and_high_contrast_modes() {
    on_ui(|| {
        for mode in [
            crate::ZsuiThemeMode::Light,
            crate::ZsuiThemeMode::Dark,
            crate::ZsuiThemeMode::HighContrast,
        ] {
            let palette = crate::PlatformPalette::current(mode).unwrap();
            let plan = NativeDrawPlan::default().theme_mode(mode);
            let renderer = windows_palette_for_draw_plan(Some(&plan));
            for role in [
                crate::ColorRole::Surface,
                crate::ColorRole::PrimaryText,
                crate::ColorRole::Accent,
                crate::ColorRole::StrongStroke,
            ] {
                assert_eq!(palette.resolve(role), renderer.resolve(role));
            }
        }
    });
}

#[cfg(all(feature = "window-surface", feature = "native-smoke"))]
#[test]
#[ignore = "requires a desktop session and a temporary non-activating window"]
fn win32_frame_rebuild_layered_surface_presents_only_the_last_plan() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{PeekMessageW, PM_REMOVE};

    on_ui(|| {
        let mut spec = WindowSpec::new("ZSUI layered frame")
            .size(80, 60)
            .decorations(false)
            .visible(false);
        spec.transparent = true;
        spec.integration.surface = crate::WindowSurface::PerPixelAlpha {
            hit_test: crate::AlphaHitTest::TransparentPixels,
        };
        let plan = |color| {
            NativeDrawPlan::new([crate::NativeDrawCommand::FillRect {
                rect: crate::Rect {
                    x: 0,
                    y: 0,
                    width: 80,
                    height: 60,
                },
                fill: crate::NativeDrawFill::Color(color),
            }])
        };
        let windows = create_owned_windows_for_specs_with_draw_plans(
            &[spec],
            &[Some(plan(Color::rgba(200, 0, 0, 180)))],
        )
        .unwrap();
        let hwnd = windows[0].main();
        let pixel = || {
            windows[0]
                .services
                .as_ref()
                .unwrap()
                .direct2d
                .borrow()
                .as_ref()
                .unwrap()
                .proof_pixel(10, 10)
                .unwrap()
        };
        unsafe {
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            UpdateWindow(hwnd);
        }
        let initial = pixel();
        assert!(initial[2] > initial[1]);
        install_windows_win32_window_draw_plan(hwnd, plan(Color::rgba(0, 0, 200, 180)));
        assert_eq!(pixel(), initial);
        install_windows_win32_window_draw_plan(hwnd, plan(Color::rgba(0, 200, 0, 180)));
        assert_eq!(pixel(), initial);
        unsafe {
            let mut event = zeroed();
            assert_ne!(
                PeekMessageW(&mut event, hwnd, WM_PAINT, WM_PAINT, PM_REMOVE),
                0
            );
            DispatchMessageW(&event);
        }
        let final_pixel = pixel();
        assert!(
            final_pixel[1] > final_pixel[2] && final_pixel[1] > final_pixel[0],
            "expected green after paint, initial BGRA {initial:?}, got {final_pixel:?}"
        );
        assert_eq!(final_pixel[3], initial[3]);
    });
}

#[cfg(feature = "window-surface")]
#[test]
fn layered_surface_is_prepared_before_show_without_a_paint_message() {
    on_ui(|| {
        let mut spec = WindowSpec::new("Prepared alpha surface")
            .size(80, 60)
            .decorations(false)
            .visible(false);
        spec.transparent = true;
        spec.integration.surface = crate::WindowSurface::PerPixelAlpha {
            hit_test: crate::AlphaHitTest::TransparentPixels,
        };
        let plan = NativeDrawPlan::new([crate::NativeDrawCommand::FillRect {
            rect: crate::Rect {
                x: 0,
                y: 0,
                width: 80,
                height: 60,
            },
            fill: crate::NativeDrawFill::Color(Color::rgba(180, 60, 20, 128)),
        }]);
        let windows =
            create_owned_windows_for_specs_with_draw_plans(&[spec], &[Some(plan)]).unwrap();
        assert_eq!(
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(windows[0].main())
            },
            0
        );
        assert!(windows[0]
            .services
            .as_ref()
            .unwrap()
            .direct2d
            .borrow()
            .is_some());
    });
}

#[cfg(feature = "desktop-layer")]
#[test]
fn explicit_desktop_hiding_survives_shell_recovery() {
    on_ui(|| {
        let mut spec = WindowSpec::new("Desktop visibility policy")
            .size(80, 60)
            .decorations(false)
            .visible(false);
        spec.integration.layer = crate::WindowLayer::Desktop {
            follow_show_desktop: true,
        };
        let windows = create_owned_windows_for_specs(&[spec]).unwrap();
        let hwnd = windows[0].main();
        assert!(set_desktop_window_visibility(hwnd, true));
        assert!(set_desktop_window_visibility(hwnd, false));
        unsafe {
            SendMessageW(hwnd, windows_win32_taskbar_created_message(), 0, 0);
        }
        assert_eq!(
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) },
            0
        );
        assert!(!windows[0]
            .services
            .as_ref()
            .unwrap()
            .desktop_layer()
            .unwrap()
            .visible
            .get());
    });
}
