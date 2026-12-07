use crate::hub::HubEngine;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, OnceLock};

#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::sync::atomic::AtomicU32;
#[cfg(windows)]
use windows::{
    core::{GUID, HRESULT, PCWSTR},
    Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, RECT, WPARAM},
    Win32::Graphics::Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWINDOWATTRIBUTE},
    Win32::Graphics::Gdi::{CreateSolidBrush, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
    Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED},
    Win32::System::LibraryLoader::GetModuleHandleW,
    Win32::UI::Controls::MARGINS,
    Win32::UI::HiDpi::GetDpiForSystem,
    Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
        MOD_SHIFT,
    },
    Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
    },
    Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, GetClientRect, GetCursorPos, GetSystemMetrics, GetWindowPlacement,
        GetWindowRect, IsZoomed, KillTimer, LoadCursorW, LoadIconW, PostMessageW, PostQuitMessage,
        RegisterClassW, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPlacement,
        SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage, CS_HREDRAW, CS_VREDRAW,
        GWL_STYLE, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT, HTRIGHT, HTTOP,
        HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, IDI_APPLICATION,
        MF_SEPARATOR, MF_STRING, MINMAXINFO, MSG, NCCALCSIZE_PARAMS, SM_CXFRAME, SM_CXPADDEDBORDER,
        SM_CXSCREEN, SM_CYFRAME, SM_CYSCREEN, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
        SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_MAXIMIZE,
        SW_MINIMIZE, SW_RESTORE, SW_SHOW, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
        WINDOWPLACEMENT, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_DESTROY, WM_GETMINMAXINFO, WM_HOTKEY,
        WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_MOVE, WM_NCCALCSIZE, WM_NCHITTEST, WM_RBUTTONUP,
        WM_SIZE, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_TOPMOST, WS_MAXIMIZEBOX,
        WS_MINIMIZEBOX, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    },
};

pub const WM_APP_DRAG: u32 = 0x8001;
pub const WM_APP_MINIMIZE: u32 = 0x8002;
pub const WM_APP_MAXIMIZE: u32 = 0x8003;
pub const WM_APP_CLOSE: u32 = 0x8004;
pub const WM_APP_FULLSCREEN: u32 = 0x8005;
pub const WM_APP_STAGE_SHOW: u32 = 0x8006;
pub const WM_APP_STAGE_HIDE: u32 = 0x8007;
pub const WM_APP_QUIT_REAL: u32 = 0x8008;

#[cfg(windows)]
const WM_TRAYICON: u32 = 0x8010;
#[cfg(windows)]
const TRAY_ICON_ID: u32 = 1;
#[cfg(windows)]
const HOTKEY_ID_STAGE_PEEK: i32 = 0x4F44;
#[cfg(windows)]
const HOTKEY_ID_STAGE_QUIT: i32 = 0x4F51;

static GLOBAL_HUB: OnceLock<Arc<HubEngine>> = OnceLock::new();
static MAIN_HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static STAGE_HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static STAGE_WANT_VISIBLE: AtomicBool = AtomicBool::new(false);

pub fn post_window_cmd(cmd: u32, wparam: usize) {
    #[cfg(windows)]
    unsafe {
        let raw = MAIN_HWND_RAW.load(Ordering::SeqCst);
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            let _ = PostMessageW(hwnd, cmd, WPARAM(wparam), LPARAM(0));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (cmd, wparam);
    }
}

pub fn is_main_maximized() -> bool {
    #[cfg(windows)]
    unsafe {
        let raw = MAIN_HWND_RAW.load(Ordering::SeqCst);
        if raw != 0 {
            return IsZoomed(HWND(raw as *mut c_void)).as_bool();
        }
        false
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn is_main_fullscreen() -> bool {
    #[cfg(windows)]
    unsafe {
        IS_FULLSCREEN_MAIN
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
#[cfg(windows)]
const IID_ENV_HANDLER: GUID = GUID::from_u128(0x4e8a3389_c9d8_4bd2_b6b5_124fee6cc14d);
#[cfg(windows)]
const IID_CTRL_HANDLER: GUID = GUID::from_u128(0x6c4819f3_c9b7_4260_8127_c9f5bde7f68c);
#[cfg(windows)]
const IID_CONTROLLER2: GUID = GUID::from_u128(0xc979903e_d4ca_4228_92eb_47ee3fa96eab);

#[cfg(windows)]
#[link(name = "WebView2LoaderStatic", kind = "static")]
extern "system" {
    fn CreateCoreWebView2EnvironmentWithOptions(
        browserexecutablefolder: PCWSTR,
        userdatafolder: PCWSTR,
        environmentoptions: *mut c_void,
        environmentcreatedhandler: *mut c_void,
    ) -> HRESULT;
}

#[cfg(windows)]
#[repr(C)]
struct IUnknownVtblRaw {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[cfg(windows)]
#[repr(C)]
struct CompletedHandlerVtbl {
    base: IUnknownVtblRaw,
    invoke: unsafe extern "system" fn(*mut c_void, HRESULT, *mut c_void) -> HRESULT,
}

#[cfg(windows)]
#[repr(C)]
struct ComCompletedHandler<F: FnMut(HRESULT, *mut c_void) + 'static> {
    vtbl: *const CompletedHandlerVtbl,
    refs: AtomicU32,
    iid: GUID,
    cb: F,
}

#[cfg(windows)]
impl<F: FnMut(HRESULT, *mut c_void) + 'static> ComCompletedHandler<F> {
    fn into_raw(iid: GUID, cb: F) -> *mut c_void {
        unsafe extern "system" fn qi<F: FnMut(HRESULT, *mut c_void) + 'static>(
            this: *mut c_void,
            riid: *const GUID,
            out: *mut *mut c_void,
        ) -> HRESULT {
            let me = &*(this as *const ComCompletedHandler<F>);
            let g = *riid;
            if g == IID_IUNKNOWN || g == me.iid {
                me.refs.fetch_add(1, Ordering::Relaxed);
                *out = this;
                HRESULT(0)
            } else {
                *out = std::ptr::null_mut();
                HRESULT(0x8000_4002u32 as i32)
            }
        }
        unsafe extern "system" fn add_ref<F: FnMut(HRESULT, *mut c_void) + 'static>(
            this: *mut c_void,
        ) -> u32 {
            let me = &*(this as *const ComCompletedHandler<F>);
            me.refs.fetch_add(1, Ordering::Relaxed) + 1
        }
        unsafe extern "system" fn release<F: FnMut(HRESULT, *mut c_void) + 'static>(
            this: *mut c_void,
        ) -> u32 {
            let me = &*(this as *const ComCompletedHandler<F>);
            let prev = me.refs.fetch_sub(1, Ordering::Release);
            if prev == 1 {
                std::sync::atomic::fence(Ordering::Acquire);
                drop(Box::from_raw(this as *mut ComCompletedHandler<F>));
                0
            } else {
                prev - 1
            }
        }
        unsafe extern "system" fn invoke<F: FnMut(HRESULT, *mut c_void) + 'static>(
            this: *mut c_void,
            hr: HRESULT,
            ptr: *mut c_void,
        ) -> HRESULT {
            let me = &mut *(this as *mut ComCompletedHandler<F>);
            (me.cb)(hr, ptr);
            HRESULT(0)
        }

        let vtbl = Box::leak(Box::new(CompletedHandlerVtbl {
            base: IUnknownVtblRaw {
                query_interface: qi::<F>,
                add_ref: add_ref::<F>,
                release: release::<F>,
            },
            invoke: invoke::<F>,
        }));
        let boxed = Box::new(Self {
            vtbl,
            refs: AtomicU32::new(1),
            iid,
            cb,
        });
        Box::into_raw(boxed) as *mut c_void
    }
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy)]
struct WebViewColor {
    a: u8,
    r: u8,
    g: u8,
    b: u8,
}

#[cfg(windows)]
unsafe fn com_add_ref(ptr: *mut c_void) {
    if !ptr.is_null() {
        let vtbl = *(ptr as *const *const usize);
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(1));
        f(ptr);
    }
}

#[cfg(windows)]
unsafe fn com_release(ptr: *mut c_void) {
    if !ptr.is_null() {
        let vtbl = *(ptr as *const *const usize);
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*vtbl.add(2));
        f(ptr);
    }
}

#[cfg(windows)]
unsafe fn controller_set_bounds(ctrl: *mut c_void, rect: RECT) {
    if ctrl.is_null() {
        return;
    }
    let vtbl = *(ctrl as *const *const usize);
    // Slot 4: SetIsVisible, Slot 6: SetBounds
    let set_vis: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT =
        std::mem::transmute(*vtbl.add(4));
    let set_bounds: unsafe extern "system" fn(*mut c_void, RECT) -> HRESULT =
        std::mem::transmute(*vtbl.add(6));
    let _ = set_bounds(ctrl, rect);
    let _ = set_vis(ctrl, BOOL(1));
}

#[cfg(windows)]
unsafe fn controller_notify_move(ctrl: *mut c_void) {
    if ctrl.is_null() {
        return;
    }
    let vtbl = *(ctrl as *const *const usize);
    // Slot 23: NotifyParentWindowPositionChanged
    let notify: unsafe extern "system" fn(*mut c_void) -> HRESULT =
        std::mem::transmute(*vtbl.add(23));
    let _ = notify(ctrl);
}

#[cfg(windows)]
unsafe fn configure_and_navigate_controller(ctrl: *mut c_void, hwnd: HWND, url: &str, dark_bg: bool) {
    com_add_ref(ctrl);

    // Optional: set seamless background color via ICoreWebView2Controller2 (slot 27)
    let vtbl = *(ctrl as *const *const usize);
    let qi: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT =
        std::mem::transmute(*vtbl.add(0));
    let mut ctrl2: *mut c_void = std::ptr::null_mut();
    if qi(ctrl, &IID_CONTROLLER2, &mut ctrl2).0 >= 0 && !ctrl2.is_null() {
        let vtbl2 = *(ctrl2 as *const *const usize);
        let set_bg: unsafe extern "system" fn(*mut c_void, WebViewColor) -> HRESULT =
            std::mem::transmute(*vtbl2.add(27));
        let col = if dark_bg {
            WebViewColor { a: 255, r: 0, g: 0, b: 0 }
        } else {
            WebViewColor { a: 255, r: 245, g: 245, b: 247 }
        };
        let _ = set_bg(ctrl2, col);
        com_release(ctrl2);
    }

    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    controller_set_bounds(ctrl, rc);

    // Slot 25: CoreWebView2 getter
    let get_wv: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
        std::mem::transmute(*vtbl.add(25));
    let mut wv: *mut c_void = std::ptr::null_mut();
    if get_wv(ctrl, &mut wv).0 >= 0 && !wv.is_null() {
        let wv_vtbl = *(wv as *const *const usize);
        // Slot 3: Settings
        let get_settings: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT =
            std::mem::transmute(*wv_vtbl.add(3));
        let mut settings: *mut c_void = std::ptr::null_mut();
        if get_settings(wv, &mut settings).0 >= 0 && !settings.is_null() {
            let st_vtbl = *(settings as *const *const usize);
            // Slot 10: SetIsStatusBarEnabled(FALSE), Slot 14: SetAreDefaultContextMenusEnabled(FALSE), Slot 18: SetIsZoomControlEnabled(FALSE)
            let set_status: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT =
                std::mem::transmute(*st_vtbl.add(10));
            let set_ctx_menu: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT =
                std::mem::transmute(*st_vtbl.add(14));
            let set_zoom_ctrl: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT =
                std::mem::transmute(*st_vtbl.add(18));
            let _ = set_status(settings, BOOL(0));
            let _ = set_ctx_menu(settings, BOOL(0));
            let _ = set_zoom_ctrl(settings, BOOL(0));
            com_release(settings);
        }

        // Slot 5: Navigate(PCWSTR)
        let nav: unsafe extern "system" fn(*mut c_void, PCWSTR) -> HRESULT =
            std::mem::transmute(*wv_vtbl.add(5));
        let mut url_w: Vec<u16> = url.encode_utf16().collect();
        url_w.push(0);
        let _ = nav(wv, PCWSTR(url_w.as_ptr()));
        com_release(wv);
    }
}

#[cfg(windows)]
static MAIN_WV_CTRL: AtomicIsize = AtomicIsize::new(0);
#[cfg(windows)]
static STAGE_WV_CTRL: AtomicIsize = AtomicIsize::new(0);
#[cfg(windows)]
static WV_ENV_PTR: AtomicIsize = AtomicIsize::new(0);
#[cfg(windows)]
static LOCAL_UI_PORT: AtomicU32 = AtomicU32::new(0);
#[cfg(windows)]
static mut SAVED_PLACEMENT: WINDOWPLACEMENT = WINDOWPLACEMENT {
    length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
    flags: windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT_FLAGS(0),
    showCmd: 0,
    ptMinPosition: windows::Win32::Foundation::POINT { x: 0, y: 0 },
    ptMaxPosition: windows::Win32::Foundation::POINT { x: 0, y: 0 },
    rcNormalPosition: RECT { left: 0, top: 0, right: 0, bottom: 0 },
};
#[cfg(windows)]
static mut IS_FULLSCREEN_MAIN: bool = false;
#[cfg(windows)]
static mut DRAG_ACTIVE: bool = false;
#[cfg(windows)]
static mut DRAG_START_CURSOR: windows::Win32::Foundation::POINT =
    windows::Win32::Foundation::POINT { x: 0, y: 0 };
#[cfg(windows)]
static mut DRAG_START_WIN: windows::Win32::Foundation::POINT =
    windows::Win32::Foundation::POINT { x: 0, y: 0 };
#[cfg(windows)]
const DRAG_TIMER_ID: usize = 0x4F47;

#[cfg(windows)]
unsafe fn attach_webview_to_window(
    hwnd: HWND,
    url: String,
    is_stage: bool,
) {
    let env = WV_ENV_PTR.load(Ordering::SeqCst) as *mut c_void;
    if env.is_null() {
        return;
    }
    let env_vtbl = *(env as *const *const usize);
    // Slot 3: CreateCoreWebView2Controller(HWND, handler)
    let create_ctrl: unsafe extern "system" fn(*mut c_void, HWND, *mut c_void) -> HRESULT =
        std::mem::transmute(*env_vtbl.add(3));

    let hwnd_raw = hwnd.0 as isize;
    let handler = ComCompletedHandler::into_raw(IID_CTRL_HANDLER, move |hr, ctrl_ptr| {
        if hr.0 >= 0 && !ctrl_ptr.is_null() {
            let target_hwnd = HWND(hwnd_raw as *mut c_void);
            configure_and_navigate_controller(ctrl_ptr, target_hwnd, &url, is_stage);
            if is_stage {
                STAGE_WV_CTRL.store(ctrl_ptr as isize, Ordering::SeqCst);
                if !STAGE_WANT_VISIBLE.load(Ordering::SeqCst) {
                    let vtbl = *(ctrl_ptr as *const *const usize);
                    let set_vis: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT =
                        std::mem::transmute(*vtbl.add(4));
                    let _ = set_vis(ctrl_ptr, BOOL(0));
                    let _ = ShowWindow(target_hwnd, SW_HIDE);
                }
            } else {
                MAIN_WV_CTRL.store(ctrl_ptr as isize, Ordering::SeqCst);
            }
        }
    });
    let _ = create_ctrl(env, hwnd, handler);
    com_release(handler);
}

#[cfg(windows)]
unsafe fn apply_dwm_frameless_polish(hwnd: HWND) {
    // DWMWA_WINDOW_CORNER_PREFERENCE = 33, DWMWCP_ROUND = 2
    let round_pref: u32 = 2;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWINDOWATTRIBUTE(33),
        &round_pref as *const u32 as *const c_void,
        4,
    );
    let margins = MARGINS {
        cxLeftWidth: 0,
        cxRightWidth: 0,
        cyTopHeight: 1,
        cyBottomHeight: 0,
    };
    let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
}

#[cfg(windows)]
unsafe extern "system" fn main_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCALCSIZE => {
            if wparam.0 != 0 {
                if IsZoomed(hwnd).as_bool() {
                    let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                    let fx = GetSystemMetrics(SM_CXFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER);
                    let fy = GetSystemMetrics(SM_CYFRAME) + GetSystemMetrics(SM_CXPADDEDBORDER);
                    params.rgrc[0].left += fx;
                    params.rgrc[0].top += fy;
                    params.rgrc[0].right -= fx;
                    params.rgrc[0].bottom -= fy;
                }
                return LRESULT(0);
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_NCHITTEST => {
            if IsZoomed(hwnd).as_bool() || IS_FULLSCREEN_MAIN {
                return LRESULT(HTCLIENT as isize);
            }
            let mut pt = windows::Win32::Foundation::POINT::default();
            let _ = GetCursorPos(&mut pt);
            let mut wr = RECT::default();
            let _ = GetWindowRect(hwnd, &mut wr);
            let border = 6;
            let left = pt.x < wr.left + border;
            let right = pt.x >= wr.right - border;
            let top = pt.y < wr.top + border;
            let bottom = pt.y >= wr.bottom - border;
            let hit = match (left, right, top, bottom) {
                (true, _, true, _) => HTTOPLEFT,
                (_, true, true, _) => HTTOPRIGHT,
                (true, _, _, true) => HTBOTTOMLEFT,
                (_, true, _, true) => HTBOTTOMRIGHT,
                (true, _, _, _) => HTLEFT,
                (_, true, _, _) => HTRIGHT,
                (_, _, true, _) => HTTOP,
                (_, _, _, true) => HTBOTTOM,
                _ => HTCLIENT,
            };
            LRESULT(hit as isize)
        }
        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
            let dpi = GetDpiForSystem().max(96) as i32;
            mmi.ptMinTrackSize.x = (620 * dpi) / 96;
            mmi.ptMinTrackSize.y = (460 * dpi) / 96;
            LRESULT(0)
        }
        WM_SIZE => {
            let ctrl = MAIN_WV_CTRL.load(Ordering::SeqCst) as *mut c_void;
            if !ctrl.is_null() {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                controller_set_bounds(ctrl, rc);
            }
            LRESULT(0)
        }
        WM_MOVE => {
            let ctrl = MAIN_WV_CTRL.load(Ordering::SeqCst) as *mut c_void;
            if !ctrl.is_null() {
                controller_notify_move(ctrl);
            }
            LRESULT(0)
        }
        WM_APP_DRAG => {
            if !IS_FULLSCREEN_MAIN && (GetAsyncKeyState(0x01) as u16 & 0x8000) != 0 {
                let mut cur = windows::Win32::Foundation::POINT::default();
                let _ = GetCursorPos(&mut cur);
                if IsZoomed(hwnd).as_bool() {
                    let mut max_rc = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut max_rc);
                    let max_w = (max_rc.right - max_rc.left).max(1) as f64;
                    let ratio = ((cur.x - max_rc.left) as f64 / max_w).clamp(0.1, 0.9);
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    let mut norm_rc = RECT::default();
                    let _ = GetWindowRect(hwnd, &mut norm_rc);
                    let norm_w = (norm_rc.right - norm_rc.left).max(200);
                    let nx = cur.x - (norm_w as f64 * ratio) as i32;
                    let ny = (cur.y - 18).max(0);
                    let _ = SetWindowPos(
                        hwnd,
                        HWND::default(),
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                let mut wr = RECT::default();
                let _ = GetWindowRect(hwnd, &mut wr);
                DRAG_START_CURSOR = cur;
                DRAG_START_WIN = windows::Win32::Foundation::POINT {
                    x: wr.left,
                    y: wr.top,
                };
                DRAG_ACTIVE = true;
                let _ = SetTimer(hwnd, DRAG_TIMER_ID, 8, None);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == DRAG_TIMER_ID {
                if !DRAG_ACTIVE || (GetAsyncKeyState(0x01) as u16 & 0x8000) == 0 {
                    DRAG_ACTIVE = false;
                    let _ = KillTimer(hwnd, DRAG_TIMER_ID);
                } else {
                    let mut cur = windows::Win32::Foundation::POINT::default();
                    let _ = GetCursorPos(&mut cur);
                    let nx = DRAG_START_WIN.x + (cur.x - DRAG_START_CURSOR.x);
                    let ny = DRAG_START_WIN.y + (cur.y - DRAG_START_CURSOR.y);
                    let _ = SetWindowPos(
                        hwnd,
                        HWND::default(),
                        nx,
                        ny,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            LRESULT(0)
        }
        WM_APP_MINIMIZE => {
            let _ = ShowWindow(hwnd, SW_MINIMIZE);
            LRESULT(0)
        }
        WM_APP_MAXIMIZE => {
            if IsZoomed(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
            LRESULT(0)
        }
        WM_APP_CLOSE | WM_CLOSE => {
            // Hide main window into system tray so Display Host stays ready in background
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        WM_APP_QUIT_REAL => {
            remove_tray_icon(hwnd);
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID_STAGE_PEEK);
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID_STAGE_QUIT);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_HOTKEY => {
            if let Some(hub) = GLOBAL_HUB.get() {
                let hk_id = wparam.0 as i32;
                if hk_id == HOTKEY_ID_STAGE_PEEK {
                    hub.toggle_stage_peek();
                } else if hk_id == HOTKEY_ID_STAGE_QUIT {
                    hub.pop_host_top(None);
                }
            }
            LRESULT(0)
        }
        WM_TRAYICON => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            } else if ev == WM_RBUTTONUP {
                show_tray_context_menu(hwnd);
            }
            LRESULT(0)
        }
        WM_APP_FULLSCREEN => {
            toggle_main_fullscreen(hwnd);
            LRESULT(0)
        }
        WM_APP_STAGE_SHOW => {
            STAGE_WANT_VISIBLE.store(true, Ordering::SeqCst);
            show_or_move_stage_window(wparam.0);
            LRESULT(0)
        }
        WM_APP_STAGE_HIDE => {
            STAGE_WANT_VISIBLE.store(false, Ordering::SeqCst);
            let ctrl = STAGE_WV_CTRL.load(Ordering::SeqCst) as *mut c_void;
            if !ctrl.is_null() {
                let vtbl = *(ctrl as *const *const usize);
                let set_vis: unsafe extern "system" fn(*mut c_void, BOOL) -> HRESULT =
                    std::mem::transmute(*vtbl.add(4));
                let _ = set_vis(ctrl, BOOL(0));
            }
            let raw = STAGE_HWND_RAW.load(Ordering::SeqCst);
            if raw != 0 {
                let _ = ShowWindow(HWND(raw as *mut c_void), SW_HIDE);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            remove_tray_icon(hwnd);
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID_STAGE_PEEK);
            let _ = UnregisterHotKey(hwnd, HOTKEY_ID_STAGE_QUIT);
            let raw_st = STAGE_HWND_RAW.swap(0, Ordering::SeqCst);
            if raw_st != 0 {
                let _ = DestroyWindow(HWND(raw_st as *mut c_void));
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => {
            let _ = WM_APP;
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

#[cfg(windows)]
unsafe extern "system" fn stage_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_SIZE => {
            let ctrl = STAGE_WV_CTRL.load(Ordering::SeqCst) as *mut c_void;
            if !ctrl.is_null() {
                let mut rc = RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                controller_set_bounds(ctrl, rc);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

#[cfg(windows)]
unsafe fn toggle_main_fullscreen(hwnd: HWND) {
    if !IS_FULLSCREEN_MAIN {
        SAVED_PLACEMENT.length = std::mem::size_of::<WINDOWPLACEMENT>() as u32;
        let _ = GetWindowPlacement(hwnd, &raw mut SAVED_PLACEMENT);
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, WS_POPUP.0 as isize);
            let r = mi.rcMonitor;
            let _ = SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOOWNERZORDER | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
            );
            IS_FULLSCREEN_MAIN = true;
        }
    } else {
        let style = WS_POPUP | WS_THICKFRAME | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
        let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, style.0 as isize);
        let _ = SetWindowPlacement(hwnd, &raw const SAVED_PLACEMENT);
        let _ = SetWindowPos(
            hwnd,
            HWND_NOTOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
        );
        IS_FULLSCREEN_MAIN = false;
    }
}

#[cfg(windows)]
unsafe fn show_or_move_stage_window(mon_id_num: usize) {
    ensure_stage_window(true, mon_id_num);
}

#[cfg(windows)]
unsafe fn ensure_stage_window(show_now: bool, mon_id_num: usize) {
    let mon_id = mon_id_num.max(1).to_string();
    let (_, rect) = crate::capture_wgc::resolve_monitor_handle(&mon_id).unwrap_or((
        windows::Win32::Graphics::Gdi::HMONITOR::default(),
        RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        },
    ));
    let w = (rect.right - rect.left).max(640);
    let h = (rect.bottom - rect.top).max(480);

    let existing = STAGE_HWND_RAW.load(Ordering::SeqCst);
    if existing != 0 {
        if show_now {
            let shwnd = HWND(existing as *mut c_void);
            let _ = SetWindowPos(
                shwnd,
                HWND_TOPMOST,
                rect.left,
                rect.top,
                w,
                h,
                SWP_SHOWWINDOW,
            );
            let ctrl = STAGE_WV_CTRL.load(Ordering::SeqCst) as *mut c_void;
            if !ctrl.is_null() {
                let mut rc = RECT::default();
                let _ = GetClientRect(shwnd, &mut rc);
                controller_set_bounds(ctrl, rc);
            }
            let _ = SetForegroundWindow(shwnd);
        }
        return;
    }

    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let cls_name: Vec<u16> = "OneGlassStageCls\0".encode_utf16().collect();
    let wc = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(stage_wnd_proc),
        hInstance: hinst.into(),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        hbrBackground: CreateSolidBrush(windows::Win32::Foundation::COLORREF(0)),
        lpszClassName: PCWSTR(cls_name.as_ptr()),
        ..Default::default()
    };
    let _ = RegisterClassW(&wc);

    let title: Vec<u16> = "OneGlass Display\0".encode_utf16().collect();
    let Ok(shwnd) = CreateWindowExW(
        WS_EX_TOPMOST,
        PCWSTR(cls_name.as_ptr()),
        PCWSTR(title.as_ptr()),
        WS_POPUP,
        rect.left,
        rect.top,
        w,
        h,
        HWND::default(),
        None,
        hinst,
        None,
    ) else {
        return;
    };

    STAGE_HWND_RAW.store(shwnd.0 as isize, Ordering::SeqCst);
    let _ = ShowWindow(shwnd, if show_now { SW_SHOW } else { SW_HIDE });
    let port = LOCAL_UI_PORT.load(Ordering::SeqCst);
    attach_webview_to_window(
        shwnd,
        format!("http://127.0.0.1:{}/stage.html", port),
        true,
    );
}

#[cfg(windows)]
unsafe fn install_tray_icon(hwnd: HWND, hicon: windows::Win32::UI::WindowsAndMessaging::HICON) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAYICON,
        hIcon: hicon,
        ..Default::default()
    };
    for (i, ch) in "OneGlass".encode_utf16().enumerate() {
        if i + 1 < nid.szTip.len() {
            nid.szTip[i] = ch;
        }
    }
    let _ = Shell_NotifyIconW(NIM_ADD, &nid);
}

#[cfg(windows)]
unsafe fn remove_tray_icon(hwnd: HWND) {
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        ..Default::default()
    };
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
}

#[cfg(windows)]
unsafe fn show_tray_context_menu(hwnd: HWND) {
    let Ok(hmenu) = CreatePopupMenu() else {
        return;
    };
    let loc = GLOBAL_HUB
        .get()
        .map(|h| {
            let l = h.config.read().language;
            if l == "auto" || l == "system" {
                "zh-Hans".to_string()
            } else {
                l
            }
        })
        .unwrap_or_else(|| "en".into());

    let to_w = |s: &str| -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() };
    let open_lbl = to_w(&crate::generated_i18n::tr(&loc, "menuOpenMain", &[]));
    let _ = AppendMenuW(hmenu, MF_STRING, 1001, PCWSTR(open_lbl.as_ptr()));

    if let Some(hub) = GLOBAL_HUB.get() {
        if hub.stage_session_hash.load(Ordering::Relaxed) != 0 {
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
            let is_peeked = hub.stage_peeked.load(Ordering::Relaxed);
            let peek_key = if is_peeked {
                "resumeExtendBtn"
            } else {
                "stagePeekDesktop"
            };
            let peek_lbl = to_w(&crate::generated_i18n::tr(&loc, peek_key, &[]));
            let disc_lbl = to_w(&crate::generated_i18n::tr(&loc, "stageDisconnect", &[]));
            let _ = AppendMenuW(hmenu, MF_STRING, 1002, PCWSTR(peek_lbl.as_ptr()));
            let _ = AppendMenuW(hmenu, MF_STRING, 1003, PCWSTR(disc_lbl.as_ptr()));
        }
    }

    let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, PCWSTR::null());
    let quit_lbl = to_w(&crate::generated_i18n::tr(&loc, "menuQuitApp", &[]));
    let _ = AppendMenuW(hmenu, MF_STRING, 1009, PCWSTR(quit_lbl.as_ptr()));

    let mut pt = windows::Win32::Foundation::POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        hmenu,
        TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
        pt.x,
        pt.y,
        0,
        hwnd,
        None,
    );
    let _ = DestroyMenu(hmenu);

    match cmd.0 {
        1001 => {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
        1002 => {
            if let Some(hub) = GLOBAL_HUB.get() {
                hub.toggle_stage_peek();
            }
        }
        1003 => {
            if let Some(hub) = GLOBAL_HUB.get() {
                hub.pop_host_top(None);
            }
        }
        1009 => {
            let _ = PostMessageW(hwnd, WM_APP_QUIT_REAL, WPARAM(0), LPARAM(0));
        }
        _ => {}
    }
}

pub fn run_native_webview_app(
    ui_port: u16,
    hub: Arc<HubEngine>,
    start_hidden: bool,
) -> Result<(), String> {
    let _ = GLOBAL_HUB.set(hub);
    #[cfg(windows)]
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        LOCAL_UI_PORT.store(ui_port as u32, Ordering::SeqCst);

        let hinst = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let cls_name: Vec<u16> = "OneGlassMainCls\0".encode_utf16().collect();
        let app_icon = LoadIconW(hinst, PCWSTR(1 as *const u16))
            .or_else(|_| LoadIconW(None, IDI_APPLICATION))
            .unwrap_or_default();
        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(main_wnd_proc),
            hInstance: hinst.into(),
            hIcon: app_icon,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00F7_F5F5)),
            lpszClassName: PCWSTR(cls_name.as_ptr()),
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let dpi = GetDpiForSystem().max(96) as i32;
        let win_w = (760 * dpi) / 96;
        let win_h = (520 * dpi) / 96;
        let scr_w = GetSystemMetrics(SM_CXSCREEN);
        let scr_h = GetSystemMetrics(SM_CYSCREEN);
        let pos_x = ((scr_w - win_w) / 2).max(20);
        let pos_y = ((scr_h - win_h) / 2).max(20);

        let style: WINDOW_STYLE = WS_OVERLAPPEDWINDOW;
        let title: Vec<u16> = "OneGlass\0".encode_utf16().collect();
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            PCWSTR(cls_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            style,
            pos_x,
            pos_y,
            win_w,
            win_h,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .map_err(|e| e.to_string())?;

        MAIN_HWND_RAW.store(hwnd.0 as isize, Ordering::SeqCst);
        apply_dwm_frameless_polish(hwnd);
        install_tray_icon(hwnd, app_icon);
        let hk_mods = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
        let _ = RegisterHotKey(hwnd, HOTKEY_ID_STAGE_PEEK, hk_mods, 0x44); // Ctrl+Alt+Shift+D
        let _ = RegisterHotKey(hwnd, HOTKEY_ID_STAGE_QUIT, hk_mods, 0x51); // Ctrl+Alt+Shift+Q

        // Trigger WM_NCCALCSIZE immediately so initial paint has zero white titlebar strip
        let _ = SetWindowPos(
            hwnd,
            HWND::default(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
        if !start_hidden {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }

        let user_data_dir = std::env::var("LOCALAPPDATA")
            .or_else(|_| std::env::var("APPDATA"))
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir())
            .join("OneGlass")
            .join("WebView2");
        let _ = std::fs::create_dir_all(&user_data_dir);
        let mut udf_w: Vec<u16> = user_data_dir.to_string_lossy().encode_utf16().collect();
        udf_w.push(0);

        let hwnd_raw = hwnd.0 as isize;
        let main_url = format!("http://127.0.0.1:{}/index.html", ui_port);

        let env_handler = ComCompletedHandler::into_raw(IID_ENV_HANDLER, move |hr, env_ptr| {
            if hr.0 >= 0 && !env_ptr.is_null() {
                com_add_ref(env_ptr);
                WV_ENV_PTR.store(env_ptr as isize, Ordering::SeqCst);
                let target_hwnd = HWND(hwnd_raw as *mut c_void);
                attach_webview_to_window(target_hwnd, main_url.clone(), false);
                ensure_stage_window(false, 1);
            }
        });

        let hr = CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            PCWSTR(udf_w.as_ptr()),
            std::ptr::null_mut(),
            env_handler,
        );
        com_release(env_handler);
        if hr.0 < 0 {
            return Err(format!("WebView2 init failed: 0x{:08x}", hr.0 as u32));
        }

        let mut msg = MSG::default();
        while windows::Win32::UI::WindowsAndMessaging::GetMessageW(&mut msg, HWND::default(), 0, 0)
            .as_bool()
        {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (ui_port, start_hidden);
        Ok(())
    }
}
