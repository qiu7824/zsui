use std::{
    cell::RefCell,
    ffi::OsString,
    mem::{size_of, zeroed},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicI32, Ordering},
        Arc, Mutex, OnceLock,
    },
};

use crate::native_file_dialog::{
    native_file_dialog_initial_directory, native_save_dialog_suggested_name,
};
use crate::view::SharedLiveViewRuntime;
use crate::windows_gdi_renderer::{
    rect_from_win, WindowsBufferedPaint, WindowsGdiDrawSink, WindowsGdiPalette, WindowsGdiRenderer,
    WindowsGdiResourceCache,
};
#[cfg(test)]
use crate::View;
use crate::{
    native_status_menu_command_from_menu, Color, Command, DialogButtonLabels, DialogButtons,
    DialogLevel, DialogResponse, FileDialogService, FileDialogSpec, HostCapabilities, MenuItemSpec,
    MenuSpec, NativeAppIconResource, NativeDialogService, NativeDialogSpec, NativeDrawPlan,
    NativeMainWindowHandles, NativeMainWindowHost, NativeMainWindowHostOperation,
    NativeMainWindowPresentMode, NativeMainWindowPresentation, NativeMainWindowRequest,
    NativeStatusItemHost, NativeStatusItemHostOperation, NativeStatusItemPresentation,
    NativeStatusItemRequest, NativeStatusMenuCommandHost, NativeStatusMenuCommandHostOperation,
    NativeStatusMenuCommandRequest, NativeStatusMenuCommandResult, NativeTransientWindowHost,
    NativeTransientWindowHostOperation, NativeTransientWindowPresentation,
    NativeTransientWindowRequest, NativeWindowOptions, NativeWindowResourcePolicy, Renderer,
    SaveFileDialogSpec, SharedAppCommandExecutor, SharedUiCommandExecutor, Size, TraySpec,
    UiCommand, UiRect, ViewInteractionPlan, ViewNode, WindowSpec, ZsAccelerator, ZsAcceleratorKey,
    ZsShellInteractionEvent, ZsShellInteractionUpdate, ZsShellRuntime, ZsuiError, ZsuiResult,
};
use windows_sys::Win32::{
    Foundation::{
        GetLastError, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT,
        WPARAM,
    },
    Graphics::{
        Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE},
        Gdi::{
            BeginPaint, EndPaint, GdiFlush, GetSysColor, InvalidateRect, ScreenToClient,
            UpdateWindow, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
            PAINTSTRUCT,
        },
    },
    System::Com::CoTaskMemFree,
    System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Controls::Dialogs::{
            CommDlgExtendedError, GetOpenFileNameW, GetSaveFileNameW, OFN_ALLOWMULTISELECT,
            OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
            OFN_PATHMUSTEXIST, OPENFILENAMEW,
        },
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow},
        Input::{
            Ime::{
                ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext, ImmSetCandidateWindow,
                CANDIDATEFORM, CFS_EXCLUDE, GCS_COMPSTR, GCS_CURSORPOS, GCS_RESULTSTR,
            },
            KeyboardAndMouse::{
                GetActiveWindow, GetKeyState, ReleaseCapture, SetCapture, SetFocus,
                TrackMouseEvent, TME_HOVER, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_CONTROL,
                VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_HOME, VK_LEFT, VK_LWIN, VK_MENU,
                VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
            },
        },
        Shell::{
            SHBrowseForFolderW, Shell_NotifyIconW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
            BROWSEINFOW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
            NOTIFYICONDATAW,
        },
        WindowsAndMessaging::{
            AppendMenuW, CallNextHookEx, CreateAcceleratorTableW, CreateMenu, CreatePopupMenu,
            CreateWindowExW, DefWindowProcW, DestroyAcceleratorTable, DestroyIcon, DestroyMenu,
            DestroyWindow, DispatchMessageW, DrawMenuBar, GetClientRect, GetCursorPos, GetDlgItem,
            GetMenu, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, GetWindowLongW,
            GetWindowRect, IsWindow, KillTimer, LoadCursorW, LoadImageW, MessageBoxW, PostMessageW,
            PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SendMessageW,
            SetForegroundWindow, SetMenu, SetTimer, SetWindowLongPtrW, SetWindowLongW,
            SetWindowPos, SetWindowTextW, SetWindowsHookExW, ShowWindow, SystemParametersInfoW,
            TrackPopupMenu, TranslateAcceleratorW, TranslateMessage, UnhookWindowsHookEx, ACCEL,
            CREATESTRUCTW, CS_DBLCLKS, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, FALT, FCONTROL,
            FSHIFT, FVIRTKEY, GWLP_USERDATA, GWL_EXSTYLE, GWL_STYLE, HACCEL, HCBT_ACTIVATE,
            HCURSOR, HHOOK, HICON, HMENU, HTCAPTION, HWND_TOPMOST, ICON_BIG, ICON_SMALL, IDCANCEL,
            IDC_ARROW, IDNO, IDOK, IDYES, IMAGE_ICON, LR_DEFAULTCOLOR, LR_LOADFROMFILE,
            MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_OKCANCEL, MB_TASKMODAL,
            MB_YESNO, MB_YESNOCANCEL, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
            MINMAXINFO, MSG, SC_MOVE, SIZE_MINIMIZED, SM_CXICON, SM_CXSMICON, SM_CYICON,
            SM_CYSMICON, SPI_GETHIGHCONTRAST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE,
            TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WH_CBT, WM_APP, WM_CAPTURECHANGED,
            WM_CHAR, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_DPICHANGED, WM_ERASEBKGND,
            WM_GETMINMAXINFO, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION, WM_IME_STARTCOMPOSITION,
            WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
            WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_NCDESTROY, WM_NULL, WM_PAINT,
            WM_PRINTCLIENT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETICON, WM_SETTINGCHANGE,
            WM_SHOWWINDOW, WM_SIZE, WM_SYSCHAR, WM_SYSCOLORCHANGE, WM_SYSCOMMAND, WM_SYSKEYDOWN,
            WM_THEMECHANGED, WM_TIMER, WM_XBUTTONDOWN, WM_XBUTTONUP, WNDCLASSEXW, WNDPROC,
            WS_CAPTION, WS_CLIPCHILDREN, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
            WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
        },
    },
};

#[cfg(feature = "accessibility")]
use windows_sys::Win32::UI::WindowsAndMessaging::WM_GETOBJECT;

#[cfg(feature = "menu-flyout")]
use windows_sys::Win32::UI::WindowsAndMessaging::SPI_GETMENUSHOWDELAY;
#[cfg(feature = "tooltip")]
use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETMESSAGEDURATION, SPI_GETMOUSEHOVERTIME};
#[cfg(feature = "window-chrome")]
use windows_sys::Win32::UI::{
    HiDpi::GetSystemMetricsForDpi,
    WindowsAndMessaging::{
        IsZoomed, HTCLIENT, HTTOP, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, SM_CXPADDEDBORDER,
        SM_CYSIZEFRAME, WM_NCCALCSIZE, WM_NCHITTEST,
    },
};

static ACTIVE_MAIN_WINDOW_COUNT: AtomicI32 = AtomicI32::new(0);
static WINDOW_DRAW_PLANS: OnceLock<Mutex<Vec<WindowsWindowDrawPlanRecord>>> = OnceLock::new();
static WINDOW_VIEW_INPUT_ROUTES: OnceLock<Mutex<Vec<WindowsWindowViewInputRouteRecord>>> =
    OnceLock::new();
static WINDOW_COMPLETED_VIEW_INPUT_REPORTS: OnceLock<
    Mutex<Vec<WindowsCompletedViewInputReportRecord>>,
> = OnceLock::new();
static WINDOW_SHELL_INPUT_ROUTES: OnceLock<Mutex<Vec<WindowsWindowShellInputRouteRecord>>> =
    OnceLock::new();
static WINDOW_MENU_COMMAND_TABLES: OnceLock<Mutex<Vec<WindowsWindowMenuCommandTableRecord>>> =
    OnceLock::new();

const HOVER_DEFAULT: u32 = u32::MAX;
const WM_MOUSELEAVE: u32 = 0x02A3;

#[cfg(feature = "tooltip")]
fn windows_tooltip_timing() -> crate::tooltip::ZsTooltipTiming {
    let mut hover_ms = 500u32;
    let mut message_seconds = 5u32;
    unsafe {
        let mut value = 0u32;
        if SystemParametersInfoW(SPI_GETMOUSEHOVERTIME, 0, (&mut value as *mut u32).cast(), 0) != 0
            && value > 0
        {
            hover_ms = value;
        }
        value = 0;
        if SystemParametersInfoW(
            SPI_GETMESSAGEDURATION,
            0,
            (&mut value as *mut u32).cast(),
            0,
        ) != 0
            && value > 0
        {
            message_seconds = value;
        }
    }
    crate::tooltip::ZsTooltipTiming {
        open_delay: std::time::Duration::from_millis(u64::from(hover_ms)),
        visible_duration: std::time::Duration::from_secs(u64::from(message_seconds)),
    }
}

#[cfg(feature = "menu-flyout")]
fn windows_menu_flyout_open_delay() -> std::time::Duration {
    let fallback = crate::ZsMenuFlyoutMetrics::for_platform(crate::ZsPlatformStyle::Windows)
        .submenu_open_delay_ms;
    let mut delay_ms = fallback.clamp(1, u64::from(u32::MAX)) as u32;
    unsafe {
        let mut value = 0u32;
        if SystemParametersInfoW(SPI_GETMENUSHOWDELAY, 0, (&mut value as *mut u32).cast(), 0) != 0
            && value > 0
        {
            delay_ms = value;
        }
    }
    std::time::Duration::from_millis(u64::from(delay_ms))
}
const DEFAULT_MAIN_CLASS_NAME: &str = "ZsuiMainWindow";
const DEFAULT_QUICK_CLASS_NAME: &str = "ZsuiQuickWindow";
const DEFAULT_TRANSIENT_CLASS_NAME: &str = "ZsuiTransientWindow";
pub const ZSUI_WIN32_TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 0x0551;
const ZSUI_WIN32_INVALIDATE_VIEW_MESSAGE: u32 = WM_APP + 0x0552;
pub const ZSUI_WIN32_STATUS_MENU_TRACK_FLAGS: u32 = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
const ZSUI_WIN32_VK_RETURN: u32 = 0x0d;
const ZSUI_WIN32_VK_TAB: u32 = 0x09;
const ZSUI_WIN32_VK_SPACE: u32 = 0x20;
#[cfg(test)]
const ZSUI_WIN32_VK_UP: u32 = 0x26;
const ZSUI_WIN32_LIVE_VIEW_POLL_TIMER_ID: usize = 0x5a51;

#[cfg(feature = "native-host")]
pub mod interop;
#[cfg(feature = "windows-shell")]
pub mod menu_bridge;
#[cfg(feature = "windows-shell")]
mod shell;
include!("integration.rs");
include!("native_theme.rs");
#[cfg(feature = "desktop-layer")]
include!("desktop_layer.rs");
#[cfg(feature = "windows-direct2d")]
mod direct2d;
#[cfg(feature = "window-chrome")]
include!("chrome.rs");

include!("application.rs");
include!("services/menu.rs");
include!("popup.rs");
include!("services/hotkey.rs");
include!("services/dialog.rs");
include!("services/tray.rs");
include!("services/clipboard.rs");
include!("window.rs");
include!("input/mod.rs");
include!("input/pointer.rs");
include!("input/ime.rs");
include!("input/keyboard.rs");
include!("input/focus.rs");
include!("input/runtime.rs");
include!("window_proc.rs");
include!("text/composition.rs");
include!("timer.rs");
include!("dpi.rs");
include!("tests.rs");
#[cfg(all(test, feature = "native-smoke", feature = "textbox", feature = "label"))]
mod frame_lifecycle_tests;
#[cfg(all(
    test,
    feature = "windows-shell",
    feature = "native-smoke",
    feature = "window-chrome",
    feature = "window-surface",
    feature = "desktop-layer",
    feature = "hotkey",
    feature = "clipboard",
    feature = "icon",
    feature = "label"
))]
mod integration_proof;
#[cfg(all(test, feature = "native-host"))]
mod integration_tests;
