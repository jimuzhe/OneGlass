#[cfg(windows)]
use windows::{
    core::PCWSTR,
    Win32::Foundation::{HANDLE, HGLOBAL, HWND},
    Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
    },
    Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
    Win32::System::Power::{
        SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
    },
    Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    },
    Win32::UI::Input::KeyboardAndMouse::{
        MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
        KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSEEVENTF_ABSOLUTE,
        MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
        MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
        MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, VIRTUAL_KEY,
    },
    Win32::UI::Shell::ShellExecuteW,
    Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN, SW_SHOWNORMAL,
    },
};

pub fn enable_per_monitor_dpi_v2() {
    #[cfg(windows)]
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy)]
struct RawGuid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

// GUID_SYSTEM_BUTTON_SUBGROUP: 4f971e89-eebd-4455-a8de-9e59040e7347
#[cfg(windows)]
const GUID_SUB_BUTTONS: RawGuid = RawGuid {
    data1: 0x4f97_1e89,
    data2: 0xeebd,
    data3: 0x4455,
    data4: [0xa8, 0xde, 0x9e, 0x59, 0x04, 0x0e, 0x73, 0x47],
};

// GUID_LIDCLOSE_ACTION: 5ca83367-6e45-459f-a27b-476b1d01c936
// 0 = Do Nothing, 1 = Sleep, 2 = Hibernate, 3 = Shut down
#[cfg(windows)]
const GUID_LIDCLOSE_ACTION: RawGuid = RawGuid {
    data1: 0x5ca8_3367,
    data2: 0x6e45,
    data3: 0x459f,
    data4: [0xa2, 0x7b, 0x47, 0x6b, 0x1d, 0x01, 0xc9, 0x36],
};

#[cfg(windows)]
#[link(name = "powrprof")]
extern "system" {
    fn PowerGetActiveScheme(
        user_root_power_key: *mut core::ffi::c_void,
        active_policy_guid: *mut *mut RawGuid,
    ) -> u32;
    fn PowerReadACValueIndex(
        root_power_key: *mut core::ffi::c_void,
        scheme_guid: *const RawGuid,
        subgroup_guid: *const RawGuid,
        power_setting_guid: *const RawGuid,
        ac_value_index: *mut u32,
    ) -> u32;
    fn PowerReadDCValueIndex(
        root_power_key: *mut core::ffi::c_void,
        scheme_guid: *const RawGuid,
        subgroup_guid: *const RawGuid,
        power_setting_guid: *const RawGuid,
        dc_value_index: *mut u32,
    ) -> u32;
    fn PowerWriteACValueIndex(
        root_power_key: *mut core::ffi::c_void,
        scheme_guid: *const RawGuid,
        subgroup_guid: *const RawGuid,
        power_setting_guid: *const RawGuid,
        ac_value_index: u32,
    ) -> u32;
    fn PowerWriteDCValueIndex(
        root_power_key: *mut core::ffi::c_void,
        scheme_guid: *const RawGuid,
        subgroup_guid: *const RawGuid,
        power_setting_guid: *const RawGuid,
        dc_value_index: u32,
    ) -> u32;
    fn PowerSetActiveScheme(
        user_root_power_key: *mut core::ffi::c_void,
        scheme_guid: *const RawGuid,
    ) -> u32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(hmem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    fn AttachConsole(dw_process_id: u32) -> i32;
    fn GlobalSize(hmem: *mut core::ffi::c_void) -> usize;
}

#[cfg(windows)]
#[link(name = "ole32")]
extern "system" {
    fn CreateStreamOnHGlobal(
        hglobal: *mut core::ffi::c_void,
        f_delete_on_release: i32,
        ppstm: *mut *mut core::ffi::c_void,
    ) -> i32;
    fn GetHGlobalFromStream(
        pstm: *mut core::ffi::c_void,
        phglobal: *mut *mut core::ffi::c_void,
    ) -> i32;
}

#[cfg(windows)]
#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(
        token: *mut usize,
        input: *const GdiplusStartupInput,
        output: *mut core::ffi::c_void,
    ) -> i32;
    fn GdipCreateBitmapFromHBITMAP(
        hbm: *mut core::ffi::c_void,
        hpal: *mut core::ffi::c_void,
        bitmap: *mut *mut core::ffi::c_void,
    ) -> i32;
    fn GdipSaveImageToStream(
        image: *mut core::ffi::c_void,
        stream: *mut core::ffi::c_void,
        clsid_encoder: *const RawGuid,
        encoder_params: *const core::ffi::c_void,
    ) -> i32;
    fn GdipDisposeImage(image: *mut core::ffi::c_void) -> i32;
}

#[cfg(windows)]
#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *mut core::ffi::c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

pub fn attach_parent_console_if_available() {
    #[cfg(windows)]
    unsafe {
        let _ = AttachConsole(0xFFFF_FFFF);
    }
}

#[cfg(windows)]
#[link(name = "user32")]
extern "system" {
    fn GetClipboardSequenceNumber() -> u32;
}

#[cfg(windows)]
#[link(name = "advapi32")]
extern "system" {
    fn RegCreateKeyExW(
        hkey: usize,
        lpsubkey: *const u16,
        reserved: u32,
        lpclass: *const u16,
        dwoptions: u32,
        samdesired: u32,
        lpsecurityattributes: *const core::ffi::c_void,
        phkresult: *mut usize,
        lpdwdisposition: *mut u32,
    ) -> i32;
    fn RegSetValueExW(
        hkey: usize,
        lpvaluename: *const u16,
        reserved: u32,
        dwtype: u32,
        lpdata: *const u8,
        cbdata: u32,
    ) -> i32;
    fn RegDeleteValueW(hkey: usize, lpvaluename: *const u16) -> i32;
    fn RegCloseKey(hkey: usize) -> i32;
}

pub fn get_clipboard_seq_num() -> u32 {
    #[cfg(windows)]
    unsafe {
        GetClipboardSequenceNumber()
    }
    #[cfg(not(windows))]
    {
        0
    }
}

pub fn set_launch_at_login(enabled: bool) -> bool {
    #[cfg(windows)]
    unsafe {
        const HKEY_CURRENT_USER_RAW: usize = 0x8000_0001;
        const KEY_SET_VALUE_RAW: u32 = 0x0002;
        const REG_SZ_RAW: u32 = 1;

        let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
            .encode_utf16()
            .collect();
        let val_name: Vec<u16> = "OneGlass\0".encode_utf16().collect();
        let mut hkey: usize = 0;
        if RegCreateKeyExW(
            HKEY_CURRENT_USER_RAW,
            subkey.as_ptr(),
            0,
            core::ptr::null(),
            0,
            KEY_SET_VALUE_RAW,
            core::ptr::null(),
            &mut hkey,
            core::ptr::null_mut(),
        ) != 0
            || hkey == 0
        {
            return false;
        }
        let ok = if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\" --background\0", exe.display());
                let wide: Vec<u16> = cmd.encode_utf16().collect();
                RegSetValueExW(
                    hkey,
                    val_name.as_ptr(),
                    0,
                    REG_SZ_RAW,
                    wide.as_ptr() as *const u8,
                    (wide.len() * 2) as u32,
                ) == 0
            } else {
                false
            }
        } else {
            let rc = RegDeleteValueW(hkey, val_name.as_ptr());
            rc == 0 || rc == 2 // ERROR_FILE_NOT_FOUND = 2
        };
        let _ = RegCloseKey(hkey);
        ok
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        false
    }
}

pub fn set_prevent_display_sleep(active: bool) {
    #[cfg(windows)]
    unsafe {
        if active {
            let _ = SetThreadExecutionState(
                ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED,
            );
        } else {
            let _ = SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = active;
    }
}

pub fn read_lid_close_action() -> Option<(u32, u32)> {
    #[cfg(windows)]
    unsafe {
        let mut scheme_ptr: *mut RawGuid = core::ptr::null_mut();
        if PowerGetActiveScheme(core::ptr::null_mut(), &mut scheme_ptr) != 0
            || scheme_ptr.is_null()
        {
            return None;
        }
        let mut ac_val: u32 = 1;
        let mut dc_val: u32 = 1;
        let rc_ac = PowerReadACValueIndex(
            core::ptr::null_mut(),
            scheme_ptr,
            &GUID_SUB_BUTTONS,
            &GUID_LIDCLOSE_ACTION,
            &mut ac_val,
        );
        let rc_dc = PowerReadDCValueIndex(
            core::ptr::null_mut(),
            scheme_ptr,
            &GUID_SUB_BUTTONS,
            &GUID_LIDCLOSE_ACTION,
            &mut dc_val,
        );
        let _ = LocalFree(scheme_ptr as *mut core::ffi::c_void);
        if rc_ac == 0 && rc_dc == 0 {
            Some((ac_val, dc_val))
        } else {
            None
        }
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn write_lid_close_action(ac: u32, dc: u32) -> bool {
    #[cfg(windows)]
    unsafe {
        let mut scheme_ptr: *mut RawGuid = core::ptr::null_mut();
        if PowerGetActiveScheme(core::ptr::null_mut(), &mut scheme_ptr) != 0
            || scheme_ptr.is_null()
        {
            return false;
        }
        let rc_ac = PowerWriteACValueIndex(
            core::ptr::null_mut(),
            scheme_ptr,
            &GUID_SUB_BUTTONS,
            &GUID_LIDCLOSE_ACTION,
            ac,
        );
        let rc_dc = PowerWriteDCValueIndex(
            core::ptr::null_mut(),
            scheme_ptr,
            &GUID_SUB_BUTTONS,
            &GUID_LIDCLOSE_ACTION,
            dc,
        );
        let rc_apply = if rc_ac == 0 || rc_dc == 0 {
            PowerSetActiveScheme(core::ptr::null_mut(), scheme_ptr)
        } else {
            1
        };
        let _ = LocalFree(scheme_ptr as *mut core::ffi::c_void);
        rc_apply == 0
    }
    #[cfg(not(windows))]
    {
        let _ = (ac, dc);
        false
    }
}

#[cfg(windows)]
fn normalized_to_virtual_desk(monitor_id: &str, nx: f64, ny: f64) -> (i32, i32) {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);

        let (px, py) = if let Some((_hm, r)) = crate::capture_wgc::resolve_monitor_handle(monitor_id) {
            let mw = (r.right - r.left).max(1) as f64;
            let mh = (r.bottom - r.top).max(1) as f64;
            let x = r.left as f64 + nx.clamp(0.0, 1.0) * (mw - 1.0);
            let y = r.top as f64 + ny.clamp(0.0, 1.0) * (mh - 1.0);
            (x, y)
        } else {
            let x = vx as f64 + nx.clamp(0.0, 1.0) * ((vw - 1) as f64);
            let y = vy as f64 + ny.clamp(0.0, 1.0) * ((vh - 1) as f64);
            (x, y)
        };

        let abs_x = (((px - vx as f64) * 65535.0) / ((vw - 1).max(1) as f64)).round() as i32;
        let abs_y = (((py - vy as f64) * 65535.0) / ((vh - 1).max(1) as f64)).round() as i32;
        (abs_x.clamp(0, 65535), abs_y.clamp(0, 65535))
    }
}

pub fn inject_pointer_move(monitor_id: &str, nx: f64, ny: f64) {
    #[cfg(windows)]
    unsafe {
        let (dx, dy) = normalized_to_virtual_desk(monitor_id, nx, ny);
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let _ = SendInput(std::slice::from_ref(&input), std::mem::size_of::<INPUT>() as i32);
    }
    #[cfg(not(windows))]
    {
        let _ = (monitor_id, nx, ny);
    }
}

pub fn inject_mouse_button(monitor_id: &str, nx: f64, ny: f64, button: i32, down: bool) {
    #[cfg(windows)]
    unsafe {
        let (dx, dy) = normalized_to_virtual_desk(monitor_id, nx, ny);
        let btn_flag = match (button, down) {
            (1, true) => MOUSEEVENTF_MIDDLEDOWN,
            (1, false) => MOUSEEVENTF_MIDDLEUP,
            (2, true) => MOUSEEVENTF_RIGHTDOWN,
            (2, false) => MOUSEEVENTF_RIGHTUP,
            (_, true) => MOUSEEVENTF_LEFTDOWN,
            (_, false) => MOUSEEVENTF_LEFTUP,
        };
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE
                        | MOUSEEVENTF_ABSOLUTE
                        | MOUSEEVENTF_VIRTUALDESK
                        | btn_flag,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let _ = SendInput(std::slice::from_ref(&input), std::mem::size_of::<INPUT>() as i32);
    }
    #[cfg(not(windows))]
    {
        let _ = (monitor_id, nx, ny, button, down);
    }
}

pub fn inject_scroll_wheel(dx: i32, dy: i32) {
    #[cfg(windows)]
    unsafe {
        if dy != 0 {
            let wheel_delta = (-dy * 3).clamp(-480, 480);
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: wheel_delta as u32,
                        dwFlags: MOUSEEVENTF_WHEEL,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            let _ = SendInput(std::slice::from_ref(&input), std::mem::size_of::<INPUT>() as i32);
        }
        if dx != 0 {
            let h_delta = (dx * 3).clamp(-480, 480);
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: h_delta as u32,
                        dwFlags: MOUSEEVENTF_HWHEEL,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            };
            let _ = SendInput(std::slice::from_ref(&input), std::mem::size_of::<INPUT>() as i32);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (dx, dy);
    }
}

pub fn inject_key_code(code: &str, down: bool, swap_ctrl_cmd: bool) {
    #[cfg(windows)]
    unsafe {
        let Some((vk, extended)) = map_dom_code_to_vk(code, swap_ctrl_cmd) else {
            return;
        };
        send_vk_event(vk, extended, down);
    }
    #[cfg(not(windows))]
    {
        let _ = (code, down, swap_ctrl_cmd);
    }
}

pub fn reset_modifiers() {
    #[cfg(windows)]
    unsafe {
        for &(vk, ext) in &[
            (0xA0u16, false), // VK_LSHIFT
            (0xA1u16, true),  // VK_RSHIFT
            (0xA2u16, false), // VK_LCONTROL
            (0xA3u16, true),  // VK_RCONTROL
            (0xA4u16, false), // VK_LMENU
            (0xA5u16, true),  // VK_RMENU
            (0x5Bu16, true),  // VK_LWIN
            (0x5Cu16, true),  // VK_RWIN
        ] {
            send_vk_event(vk, ext, false);
        }
    }
}

#[cfg(windows)]
unsafe fn send_vk_event(vk: u16, extended: bool, down: bool) {
    let scan = MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16;
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if !down {
        flags |= KEYEVENTF_KEYUP;
    }
    if extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let _ = SendInput(std::slice::from_ref(&input), std::mem::size_of::<INPUT>() as i32);
}

#[cfg(windows)]
fn map_dom_code_to_vk(code: &str, swap_ctrl_cmd: bool) -> Option<(u16, bool)> {
    if code.len() == 4 && code.starts_with("Key") {
        let ch = code.as_bytes()[3];
        if ch.is_ascii_uppercase() {
            return Some((ch as u16, false));
        }
    }
    if code.len() == 6 && code.starts_with("Digit") {
        let ch = code.as_bytes()[5];
        if ch.is_ascii_digit() {
            return Some((ch as u16, false));
        }
    }
    match code {
        "MetaLeft" => Some(if swap_ctrl_cmd { (0xA2, false) } else { (0x5B, true) }),
        "MetaRight" => Some(if swap_ctrl_cmd { (0xA3, true) } else { (0x5C, true) }),
        "ControlLeft" => Some(if swap_ctrl_cmd { (0x5B, true) } else { (0xA2, false) }),
        "ControlRight" => Some(if swap_ctrl_cmd { (0x5C, true) } else { (0xA3, true) }),
        "ShiftLeft" => Some((0xA0, false)),
        "ShiftRight" => Some((0xA1, true)),
        "AltLeft" => Some((0xA4, false)),
        "AltRight" => Some((0xA5, true)),
        "Enter" | "NumpadEnter" => Some((0x0D, code == "NumpadEnter")),
        "Escape" => Some((0x1B, false)),
        "Backspace" => Some((0x08, false)),
        "Tab" => Some((0x09, false)),
        "Space" => Some((0x20, false)),
        "CapsLock" => Some((0x14, false)),
        "Delete" => Some((0x2E, true)),
        "Insert" => Some((0x2D, true)),
        "Home" => Some((0x24, true)),
        "End" => Some((0x23, true)),
        "PageUp" => Some((0x21, true)),
        "PageDown" => Some((0x22, true)),
        "ArrowLeft" => Some((0x25, true)),
        "ArrowUp" => Some((0x26, true)),
        "ArrowRight" => Some((0x27, true)),
        "ArrowDown" => Some((0x28, true)),
        "Minus" => Some((0xBD, false)),
        "Equal" => Some((0xBB, false)),
        "BracketLeft" => Some((0xDB, false)),
        "BracketRight" => Some((0xDD, false)),
        "Backslash" => Some((0xDC, false)),
        "Semicolon" => Some((0xBA, false)),
        "Quote" => Some((0xDE, false)),
        "Backquote" => Some((0xC0, false)),
        "Comma" => Some((0xBC, false)),
        "Period" => Some((0xBE, false)),
        "Slash" => Some((0xBF, false)),
        "F1" => Some((0x70, false)),
        "F2" => Some((0x71, false)),
        "F3" => Some((0x72, false)),
        "F4" => Some((0x73, false)),
        "F5" => Some((0x74, false)),
        "F6" => Some((0x75, false)),
        "F7" => Some((0x76, false)),
        "F8" => Some((0x77, false)),
        "F9" => Some((0x78, false)),
        "F10" => Some((0x79, false)),
        "F11" => Some((0x7A, false)),
        "F12" => Some((0x7B, false)),
        _ => None,
    }
}

pub fn read_clipboard_text() -> Option<String> {
    #[cfg(windows)]
    unsafe {
        if OpenClipboard(HWND::default()).is_err() {
            return None;
        }
        let mut out = None;
        if let Ok(handle) = GetClipboardData(13) {
            // CF_UNICODETEXT = 13
            let hglob = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglob) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 262_144 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                out = Some(String::from_utf16_lossy(slice));
                let _ = GlobalUnlock(hglob);
            }
        }
        let _ = CloseClipboard();
        out
    }
    #[cfg(not(windows))]
    {
        None
    }
}

pub fn write_clipboard_text(text: &str) {
    #[cfg(windows)]
    unsafe {
        if text.is_empty() || OpenClipboard(HWND::default()).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let byte_len = utf16.len() * 2;
        if let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) {
            let dst = GlobalLock(hmem) as *mut u16;
            if !dst.is_null() {
                std::ptr::copy_nonoverlapping(utf16.as_ptr(), dst, utf16.len());
                let _ = GlobalUnlock(hmem);
                let _ = SetClipboardData(13, HANDLE(hmem.0));
            }
        }
        let _ = CloseClipboard();
    }
    #[cfg(not(windows))]
    {
        let _ = text;
    }
}

pub fn open_external_target(target: &str) {
    #[cfg(windows)]
    unsafe {
        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let mut path_w: Vec<u16> = target.encode_utf16().collect();
        path_w.push(0);
        let _ = ShellExecuteW(
            HWND::default(),
            PCWSTR(op.as_ptr()),
            PCWSTR(path_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
    #[cfg(not(windows))]
    {
        let _ = target;
    }
}

pub fn inject_unicode_text(text: &str) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::Input::KeyboardAndMouse::KEYEVENTF_UNICODE;
        let mut inputs: Vec<INPUT> = Vec::with_capacity(text.len() * 2);
        for unit in text.encode_utf16() {
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: unit,
                        dwFlags: KEYEVENTF_UNICODE,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
            inputs.push(INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(0),
                        wScan: unit,
                        dwFlags: KEYEVENTF_UNICODE | KEYEVENTF_KEYUP,
                        time: 0,
                        dwExtraInfo: 0,
                    },
                },
            });
        }
        if !inputs.is_empty() {
            let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = text;
    }
}

pub fn capture_monitor_jpeg(monitor_id: &str, max_width: u32) -> Option<(Vec<u8>, u32, u32)> {
    #[cfg(windows)]
    unsafe {
        use std::sync::Once;
        use windows::Win32::Graphics::Gdi::{
            CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, ReleaseDC,
            SelectObject, SetStretchBltMode, StretchBlt, HALFTONE, SRCCOPY,
        };

        static GDIPLUS_INIT: Once = Once::new();
        GDIPLUS_INIT.call_once(|| {
            let mut token: usize = 0;
            let input = GdiplusStartupInput {
                gdiplus_version: 1,
                debug_event_callback: core::ptr::null_mut(),
                suppress_background_thread: 0,
                suppress_external_codecs: 0,
            };
            let _ = GdiplusStartup(&mut token, &input, core::ptr::null_mut());
        });

        let (sx, sy, sw, sh) = if let Some((_hm, r)) = crate::capture_wgc::resolve_monitor_handle(monitor_id) {
            (r.left, r.top, (r.right - r.left).max(1), (r.bottom - r.top).max(1))
        } else {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
            )
        };

        let max_w = max_width.clamp(320, 3840) as i32;
        let (dw, dh) = if sw > max_w {
            let h = ((sh as i64 * max_w as i64) / sw as i64).max(2) as i32;
            (max_w & !1, h & !1)
        } else {
            (sw, sh)
        };

        let screen_dc = GetDC(HWND::default());
        if screen_dc.is_invalid() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        let hbm = CreateCompatibleBitmap(screen_dc, dw, dh);
        let old = SelectObject(mem_dc, hbm);
        let _ = SetStretchBltMode(mem_dc, HALFTONE);
        let _ = StretchBlt(mem_dc, 0, 0, dw, dh, screen_dc, sx, sy, sw, sh, SRCCOPY);
        let _ = SelectObject(mem_dc, old);
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(HWND::default(), screen_dc);

        let mut gp_bmp: *mut core::ffi::c_void = core::ptr::null_mut();
        let st = GdipCreateBitmapFromHBITMAP(hbm.0, core::ptr::null_mut(), &mut gp_bmp);
        let _ = DeleteObject(hbm);
        if st != 0 || gp_bmp.is_null() {
            return None;
        }

        // JPEG encoder CLSID: {557CF401-1A04-11D3-9A73-0000F81EF32E}
        let jpeg_clsid = RawGuid {
            data1: 0x557C_F401,
            data2: 0x1A04,
            data3: 0x11D3,
            data4: [0x9A, 0x73, 0x00, 0x00, 0xF8, 0x1E, 0xF3, 0x2E],
        };

        let mut stream_ptr: *mut core::ffi::c_void = core::ptr::null_mut();
        if CreateStreamOnHGlobal(core::ptr::null_mut(), 1, &mut stream_ptr) != 0 || stream_ptr.is_null() {
            let _ = GdipDisposeImage(gp_bmp);
            return None;
        }

        let save_st = GdipSaveImageToStream(gp_bmp, stream_ptr, &jpeg_clsid, core::ptr::null());
        let _ = GdipDisposeImage(gp_bmp);
        if save_st != 0 {
            // Release IStream (vtable index 2)
            let vtbl = *(stream_ptr as *const *const *const core::ffi::c_void);
            let release: extern "system" fn(*mut core::ffi::c_void) -> u32 =
                core::mem::transmute(*vtbl.add(2));
            release(stream_ptr);
            return None;
        }

        let mut hglob_raw: *mut core::ffi::c_void = core::ptr::null_mut();
        let mut jpeg_bytes = Vec::new();
        if GetHGlobalFromStream(stream_ptr, &mut hglob_raw) == 0 && !hglob_raw.is_null() {
            let sz = GlobalSize(hglob_raw);
            let ptr = GlobalLock(HGLOBAL(hglob_raw)) as *const u8;
            if !ptr.is_null() && sz > 0 {
                jpeg_bytes.extend_from_slice(std::slice::from_raw_parts(ptr, sz));
                let _ = GlobalUnlock(HGLOBAL(hglob_raw));
            }
        }

        let vtbl = *(stream_ptr as *const *const *const core::ffi::c_void);
        let release: extern "system" fn(*mut core::ffi::c_void) -> u32 =
            core::mem::transmute(*vtbl.add(2));
        release(stream_ptr);

        if jpeg_bytes.is_empty() {
            None
        } else {
            Some((jpeg_bytes, dw as u32, dh as u32))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (monitor_id, max_width);
        None
    }
}
