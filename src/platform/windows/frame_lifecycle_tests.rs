//! Run in a standalone test process. Never switch the user's desktop.
use super::*;
use std::sync::atomic::AtomicUsize;
use windows_sys::Win32::{
    System::{
        Memory::{GetProcessHeap, HeapSummary, HEAP_SUMMARY},
        StationsAndDesktops::*,
        Threading::*,
    },
    UI::WindowsAndMessaging::{
        IsWindowVisible, PeekMessageW, TranslateMessage, PM_REMOVE, WM_QUIT,
    },
};

fn on_private_desktop(test: impl FnOnce()) {
    use std::os::windows::process::CommandExt;

    const OWNER: &str = "ZSUI_PRIVATE_FRAME_DESKTOP_OWNER";
    const ACCESS: u32 =
        DESKTOP_CREATEWINDOW | DESKTOP_CREATEMENU | DESKTOP_READOBJECTS | DESKTOP_WRITEOBJECTS;
    let desktop_name = |pid: u32| wide_null(&format!("ZSUIFrameLifecycle{pid}"));
    if let Some(owner) = std::env::var_os(OWNER) {
        let pid = owner.to_str().unwrap().parse::<u32>().unwrap();
        let name = desktop_name(pid);
        // The OS input method can keep helper windows on the desktop for
        // the lifetime of the process. Only this isolated child joins it.
        let desktop = unsafe { OpenDesktopW(name.as_ptr(), 0, 0, ACCESS) };
        assert!(!desktop.is_null(), "OpenDesktopW failed: {}", unsafe {
            GetLastError()
        });
        assert_ne!(
            unsafe { SetThreadDesktop(desktop) },
            0,
            "SetThreadDesktop failed: {}",
            unsafe { GetLastError() }
        );
        assert_eq!(unsafe { GetThreadDesktop(GetCurrentThreadId()) }, desktop);
        test();
        return;
    }

    let _guard = windows_win32_view_input_route_test_lock();
    let thread = std::thread::current();
    let test_name = thread.name().expect("named libtest thread");
    assert!(test_name.starts_with("windows_win32_host::frame_lifecycle_tests::"));
    let exe = std::env::current_exe().unwrap();
    let pid = std::process::id();
    let name = desktop_name(pid);
    let original = unsafe { GetThreadDesktop(GetCurrentThreadId()) };
    assert!(!original.is_null());
    let desktop = unsafe { CreateDesktopW(name.as_ptr(), null(), null(), 0, ACCESS, null()) };
    assert!(!desktop.is_null(), "CreateDesktopW failed: {}", unsafe {
        GetLastError()
    });
    if unsafe { GetThreadDesktop(GetCurrentThreadId()) } != original {
        assert_ne!(unsafe { SetThreadDesktop(original) }, 0);
    }
    let child = std::process::Command::new(exe)
        .args([
            "--exact",
            test_name,
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(OWNER, pid.to_string())
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    // No thread in either process now uses the desktop. Close the owning
    // handle even if the child failed or an assertion in it panicked.
    assert_ne!(
        unsafe { CloseDesktop(desktop) },
        0,
        "CloseDesktop failed: {}",
        unsafe { GetLastError() }
    );
    let output = child.unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    print!("{stdout}");
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "private desktop test failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "requires a private Win32 desktop and an isolated test process"]
fn win32_frame_lifecycle_releases_windows_and_hidden_plans() {
    let rounds = std::env::var("ZSUI_WINDOW_LIFECYCLE_ROUNDS")
        .map(|value| value.parse::<usize>().expect("invalid lifecycle count"))
        .unwrap_or(100);
    assert!(rounds >= 100 && rounds % 20 == 0);
    on_private_desktop(move || {
        let paint = crate::windows_gdi_renderer::WindowsBufferedPaintSession::new().unwrap();
        for _ in 0..20 {
            cycle();
        }
        let baseline = sample(0, 0, 0);
        let mut after = baseline;
        for batch in 1..=rounds / 20 {
            let (_, heap) = crate::test_allocations::measure_retained(|| {
                for _ in 0..20 {
                    cycle();
                }
            });
            after = sample(batch * 20, heap.allocations, heap.retained_bytes);
        }
        drop(paint);
        pump_teardown();
        let (released_gdi, released_user) = gui_objects();
        println!("after_session gdi={released_gdi} user={released_user}");
        assert!(
            after.gdi <= baseline.gdi && after.user <= baseline.user
                && released_gdi <= baseline.gdi && released_user <= baseline.user,
            "GDI/USER objects increased: {baseline:?} -> {after:?}, after release {released_gdi}/{released_user}"
        );
        assert!(
            after.handles <= baseline.handles,
            "kernel handles increased: {baseline:?} -> {after:?}"
        );
        let delta = i128::from(after.private) - i128::from(baseline.private);
        let limit = (baseline.private * 3 / 100).max(512 * 1024);
        // Report the independent memory budget even when the lifetime
        // assertions pass. A single process is not a paired performance run.
        println!(
            "private_delta_bytes={delta} limit_bytes={limit} within_budget={}",
            delta <= i128::from(limit)
        );
    });
}

fn gui_objects() -> (u32, u32) {
    unsafe {
        GdiFlush();
        let process = GetCurrentProcess();
        (
            GetGuiResources(process, GR_GDIOBJECTS),
            GetGuiResources(process, GR_USEROBJECTS),
        )
    }
}

#[cfg(feature = "window-chrome")]
#[test]
#[ignore = "requires a private Win32 desktop"]
fn win32_frame_rebuild_releases_the_startup_snapshot_in_both_loops() {
    // An appearance unique to the initial View is a non-owning probe for
    // stale copies of the scene, including the launcher's draw-plan clones.
    on_private_desktop(|| {
        for smoke in [false, true] {
            let wake = crate::UiInvalidationHandle::new();
            let initial = Arc::new(Mutex::new(std::sync::Weak::<crate::Appearance>::new()));
            let inspect = initial.clone();
            let retained = Arc::new(AtomicUsize::new(usize::MAX));
            let count = retained.clone();
            let builder = crate::native_window("Initial frame lifetime")
                .size(220, 80)
                .release_view_when_hidden()
                .invalidation_handle(wake.clone())
                .stateful_view_with_app_commands(
                    (),
                    |_| crate::text("首帧").appearance(crate::Appearance::default()),
                    move |_, hide, cx| {
                        if hide {
                            cx.window_command(crate::ZsWindowCommand::Hide);
                        } else {
                            count.store(inspect.lock().unwrap().strong_count(), Ordering::SeqCst);
                            cx.quit();
                        }
                    },
                    |command| match command {
                        Command::Custom { id, .. } if id == "hide" => Some(true),
                        Command::Custom { id, .. } if id == "inspect" => Some(false),
                        _ => None,
                    },
                );
            *initial.lock().unwrap() =
                Arc::downgrade(&builder.native_draw_plan().unwrap().appearance[0].style);
            assert!(initial.lock().unwrap().strong_count() > 0);
            wake.request_app_command(Command::custom("hide")).unwrap();
            wake.request_app_command(Command::custom("inspect"))
                .unwrap();
            if smoke {
                builder
                    .run_smoke(crate::NativeWindowSmokeRunOptions::quick())
                    .unwrap();
            } else {
                builder.run().unwrap();
            }
            assert_eq!(retained.load(Ordering::SeqCst), 0, "smoke={smoke}");
        }
    });
}

#[test]
#[ignore = "requires a private Win32 desktop"]
fn win32_smoke_counts_a_missed_click_separately_from_the_previous_editor_input() {
    on_private_desktop(|| {
        let field = crate::WidgetId::new(71);
        let report = crate::native_window("Click accounting")
            .size(320, 160)
            .stateful_view(
                "A中文Z".to_owned(),
                move |value| {
                    crate::column([
                        crate::textbox(value)
                            .id(field)
                            .height(crate::Dp::new(36.0))
                            .on_change(std::convert::identity),
                        crate::spacer().flex(1.0),
                    ])
                },
                |value, next, _| *value = next,
            )
            .run_smoke(
                crate::NativeWindowSmokeRunOptions::quick()
                    .native_view_click_widget(field)
                    .native_view_drag_widget(field)
                    .native_view_text_input("新")
                    .native_view_click(crate::Point { x: 180, y: 110 }),
            )
            .unwrap();
        assert_eq!(report.native_view_click_count, 2);
        assert_eq!(report.native_view_unhandled_click_count, 1);
        assert_eq!(report.native_view_text_input_count, 1);
        assert_eq!(report.native_view_text_drag_count, 1);
        assert!(report.native_view_text_selection_change_count > 0);
        assert_eq!(report.native_view_message_count, 1);
    });
}

fn cycle() {
    let wake = crate::UiInvalidationHandle::new();
    let value = Arc::new(AtomicUsize::new(0));
    let published = value.clone();
    let runtime = crate::native_window("Resource lifetime")
        .size(320, 120)
        .release_view_when_hidden()
        .invalidation_handle(wake.clone())
        .stateful_view(
            (),
            move |_| {
                crate::column([
                    crate::text(format!("已恢复 {}", published.load(Ordering::SeqCst))),
                    crate::textbox("中文窗口 · Mixed text"),
                ])
            },
            |_, (): (), _| {},
        )
        .native_view_input_runtime();
    let plan = runtime.current_composed_draw_plan();
    let windows = create_owned_windows_for_launch(
        &[WindowSpec::new("Frame lifecycle")
            .size(320, 120)
            .visible(false)],
        crate::desktop_runtime::DesktopLaunchViews::new(vec![plan], vec![runtime]),
        [None],
    )
    .unwrap();
    let hwnd = windows[0].main();
    let quick = windows[0].quick();
    unsafe {
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        UpdateWindow(hwnd);
    }
    let resources = windows_win32_window_view_text_resources(hwnd).unwrap();
    for iteration in 1..=2 {
        assert_ne!(unsafe { IsWindowVisible(hwnd) }, 0);
        let old_plan = Arc::downgrade(&window_draw_plan(hwnd).unwrap());
        unsafe {
            ShowWindow(hwnd, SW_HIDE);
        }
        assert_eq!(unsafe { IsWindowVisible(hwnd) }, 0);
        assert!(window_draw_plan(hwnd).is_none() && old_plan.upgrade().is_none());
        assert!(!resources.has_retained_text_resources());
        value.store(iteration, Ordering::SeqCst);
        assert!(wake.request_rebuild());
        unsafe {
            let mut msg = zeroed();
            let key = ZSUI_WIN32_INVALIDATE_VIEW_MESSAGE;
            assert_ne!(PeekMessageW(&mut msg, hwnd, key, key, PM_REMOVE), 0);
            assert_eq!(msg.message, key);
            DispatchMessageW(&msg);
            assert!(window_draw_plan(hwnd).is_none());
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            UpdateWindow(hwnd);
        }
        assert_ne!(unsafe { IsWindowVisible(hwnd) }, 0);
        let expected = format!("已恢复 {iteration}");
        assert!(window_draw_plan(hwnd)
            .unwrap()
            .commands
            .iter()
            .any(|cmd| matches!(cmd, crate::NativeDrawCommand::Text(t) if t.text == expected)));
        assert!(resources.has_retained_text_resources());
    }
    let last_plan = Arc::downgrade(&window_draw_plan(hwnd).unwrap());
    drop(windows);
    assert!(last_plan.upgrade().is_none() && !wake.request_rebuild());
    assert!(windows_win32_window_view_text_resources(hwnd).is_none());
    unsafe {
        assert_eq!(IsWindow(hwnd), 0);
        assert_eq!(IsWindow(quick), 0);
    }
    pump_teardown();
}

// Keep this private test desktop's queue responsive during idle samples.
// Filtering only WM_QUIT would prevent native teardown timers from running.
fn pump_teardown() {
    unsafe {
        let mut msg = zeroed();
        for _ in 0..128 {
            if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                break;
            }
            if msg.message != WM_QUIT {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

#[derive(Debug, Copy, Clone)]
struct Sample {
    gdi: u32,
    user: u32,
    handles: u32,
    private: u64,
}

fn sample(round: usize, allocations: usize, retained: usize) -> Sample {
    // Process memory includes OS caches and heap capacity. Report it
    // separately from net Rust allocations on the test thread.
    let (immediate_gdi, immediate_user) = gui_objects();
    let mut private = [0u64; 20];
    for bytes in &mut private {
        std::thread::sleep(std::time::Duration::from_millis(100));
        pump_teardown();
        *bytes = crate::native_smoke::capture_native_process_memory("closed")
            .unwrap()
            .private_bytes
            .unwrap();
    }
    private.sort_unstable();
    let median = (private[9] + private[10]) / 2;
    let (early_gdi, early_user) = gui_objects();
    let memory = crate::native_smoke::capture_native_process_memory("closed").unwrap();
    let heap = unsafe {
        let mut summary: HEAP_SUMMARY = zeroed();
        summary.cb = std::mem::size_of::<HEAP_SUMMARY>() as u32;
        assert_ne!(HeapSummary(GetProcessHeap(), 0, &mut summary), 0);
        summary
    };
    // BufferedPaint can keep GUI resources until its idle callback.
    // Two seconds can land on that callback. Keep the original memory
    // sample window and compare GUI counts at a fixed later checkpoint,
    // with the same paint session still alive in every batch.
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        pump_teardown();
    }
    let (gdi, user) = gui_objects();
    let mut handles = 0;
    assert_ne!(
        unsafe { GetProcessHandleCount(GetCurrentProcess(), &mut handles) },
        0
    );
    println!(
        "round={round} gdi={gdi} user={user} handles={handles} private_bytes={median} rss_bytes={} peak_rss_bytes={} batch_allocations={allocations} batch_retained_bytes={retained} heap_allocated={} heap_committed={} heap_reserved={} gui_at_close={immediate_gdi}/{immediate_user} gui_at_2s={early_gdi}/{early_user}",
        memory.resident_bytes,
        memory.peak_resident_bytes,
        heap.cbAllocated,
        heap.cbCommitted,
        heap.cbReserved,
    );
    Sample {
        gdi,
        user,
        handles,
        private: median,
    }
}
