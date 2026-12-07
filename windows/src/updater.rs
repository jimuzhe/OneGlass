use crate::config::hex_encode;
use crate::generated_i18n;
use crate::hub::HubEngine;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[cfg(windows)]
use core::ffi::c_void;

#[cfg(windows)]
const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
#[cfg(windows)]
const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
#[cfg(windows)]
const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
#[cfg(windows)]
const WINHTTP_QUERY_CONTENT_LENGTH: u32 = 5;
#[cfg(windows)]
const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
#[cfg(windows)]
const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;

#[cfg(windows)]
#[link(name = "winhttp")]
extern "system" {
    fn WinHttpOpen(
        psz_agent_w: *const u16,
        dw_access_type: u32,
        psz_proxy_w: *const u16,
        psz_proxy_bypass_w: *const u16,
        dw_flags: u32,
    ) -> *mut c_void;
    fn WinHttpSetTimeouts(
        h_internet: *mut c_void,
        n_resolve_timeout: i32,
        n_connect_timeout: i32,
        n_send_timeout: i32,
        n_receive_timeout: i32,
    ) -> i32;
    fn WinHttpConnect(
        h_session: *mut c_void,
        pswz_server_name: *const u16,
        n_server_port: u16,
        dw_reserved: u32,
    ) -> *mut c_void;
    fn WinHttpOpenRequest(
        h_connect: *mut c_void,
        pwsz_verb: *const u16,
        pwsz_object_name: *const u16,
        pwsz_version: *const u16,
        pwsz_referrer: *const u16,
        ppwsz_accept_types: *const *const u16,
        dw_flags: u32,
    ) -> *mut c_void;
    fn WinHttpSendRequest(
        h_request: *mut c_void,
        lpsz_headers: *const u16,
        dw_headers_length: u32,
        lp_optional: *const c_void,
        dw_optional_length: u32,
        dw_total_length: u32,
        dw_context: usize,
    ) -> i32;
    fn WinHttpReceiveResponse(h_request: *mut c_void, lp_reserved: *mut c_void) -> i32;
    fn WinHttpQueryHeaders(
        h_request: *mut c_void,
        dw_info_level: u32,
        pwsz_name: *const u16,
        lp_buffer: *mut c_void,
        lpdw_buffer_length: *mut u32,
        lpdw_index: *mut u32,
    ) -> i32;
    fn WinHttpReadData(
        h_request: *mut c_void,
        lp_buffer: *mut c_void,
        dw_number_of_bytes_to_read: u32,
        lpdw_number_of_bytes_read: *mut u32,
    ) -> i32;
    fn WinHttpCloseHandle(h_internet: *mut c_void) -> i32;
}

#[cfg(windows)]
struct WinHttpGuard(*mut c_void);

#[cfg(windows)]
impl Drop for WinHttpGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn https_get_bytes<F>(host: &str, path: &str, mut on_progress: F) -> Result<Vec<u8>, String>
where
    F: FnMut(usize, usize),
{
    unsafe {
        let agent = to_wide_z("OneGlass-Updater/2.2");
        let mut session_ptr = WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            core::ptr::null(),
            core::ptr::null(),
            0,
        );
        if session_ptr.is_null() {
            session_ptr = WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                core::ptr::null(),
                core::ptr::null(),
                0,
            );
        }
        if session_ptr.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let _session = WinHttpGuard(session_ptr);
        let _ = WinHttpSetTimeouts(session_ptr, 8_000, 10_000, 15_000, 30_000);

        let host_w = to_wide_z(host);
        let conn_ptr = WinHttpConnect(session_ptr, host_w.as_ptr(), 443, 0);
        if conn_ptr.is_null() {
            return Err("WinHttpConnect failed".into());
        }
        let _conn = WinHttpGuard(conn_ptr);

        let verb_w = to_wide_z("GET");
        let path_w = to_wide_z(path);
        let req_ptr = WinHttpOpenRequest(
            conn_ptr,
            verb_w.as_ptr(),
            path_w.as_ptr(),
            core::ptr::null(),
            core::ptr::null(),
            core::ptr::null(),
            WINHTTP_FLAG_SECURE,
        );
        if req_ptr.is_null() {
            return Err("WinHttpOpenRequest failed".into());
        }
        let _req = WinHttpGuard(req_ptr);

        if WinHttpSendRequest(
            req_ptr,
            core::ptr::null(),
            0,
            core::ptr::null(),
            0,
            0,
            0,
        ) == 0
        {
            return Err("WinHttpSendRequest failed".into());
        }
        if WinHttpReceiveResponse(req_ptr, core::ptr::null_mut()) == 0 {
            return Err("WinHttpReceiveResponse failed".into());
        }

        let mut status_code: u32 = 0;
        let mut sz = core::mem::size_of::<u32>() as u32;
        if WinHttpQueryHeaders(
            req_ptr,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            core::ptr::null(),
            &mut status_code as *mut u32 as *mut c_void,
            &mut sz,
            core::ptr::null_mut(),
        ) == 0
            || status_code != 200
        {
            return Err(format!("HTTP status {}", status_code));
        }

        let mut content_len: u32 = 0;
        let mut cl_sz = core::mem::size_of::<u32>() as u32;
        let _ = WinHttpQueryHeaders(
            req_ptr,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            core::ptr::null(),
            &mut content_len as *mut u32 as *mut c_void,
            &mut cl_sz,
            core::ptr::null_mut(),
        );
        let expected_total = if content_len > 0 {
            content_len as usize
        } else {
            1_550_000
        };

        let mut out = Vec::with_capacity(expected_total.min(16 * 1024 * 1024));
        let mut chunk = [0u8; 32 * 1024];
        loop {
            let mut n_read: u32 = 0;
            if WinHttpReadData(
                req_ptr,
                chunk.as_mut_ptr() as *mut c_void,
                chunk.len() as u32,
                &mut n_read,
            ) == 0
            {
                return Err("WinHttpReadData failed".into());
            }
            if n_read == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..n_read as usize]);
            on_progress(out.len(), expected_total);
            if out.len() > 64 * 1024 * 1024 {
                return Err("Payload too large".into());
            }
        }
        Ok(out)
    }
}

#[cfg(not(windows))]
fn https_get_bytes<F>(_host: &str, _path: &str, _on_progress: F) -> Result<Vec<u8>, String>
where
    F: FnMut(usize, usize),
{
    Err("Not running on Windows".into())
}

fn parse_expected_sha256(sums_text: &str, target_file: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?.trim().to_ascii_lowercase();
        let fname = parts.next()?.trim_start_matches('*');
        if fname == target_file && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hash);
        }
    }
    None
}

#[cfg(windows)]
fn launch_elevated_swap(temp_new_exe: &Path, target_exe: &Path) -> bool {
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::HWND,
            UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_HIDE},
        },
    };
    let verb = to_wide_z("runas");
    let file = to_wide_z("cmd.exe");
    let cmd_str = format!(
        "/C timeout /t 1 /nobreak >nul & move /Y \"{}\" \"{}\" & start \"\" \"{}\"",
        temp_new_exe.display(),
        target_exe.display(),
        target_exe.display()
    );
    let params = to_wide_z(&cmd_str);
    unsafe {
        let res = ShellExecuteW(
            HWND::default(),
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        );
        (res.0 as usize) > 32
    }
}

pub fn cleanup_stale_old_binary_on_boot(wait_for_prev_exit: bool) {
    if wait_for_prev_exit {
        thread::sleep(Duration::from_millis(550));
    }
    let Ok(cur_exe) = std::env::current_exe() else {
        return;
    };
    let old_exe = cur_exe.with_extension("exe.old");
    if old_exe.exists() {
        let _ = thread::spawn(move || {
            for _ in 0..12 {
                if !old_exe.exists() || fs::remove_file(&old_exe).is_ok() {
                    break;
                }
                thread::sleep(Duration::from_millis(120));
            }
        });
    }
}

pub fn spawn_self_update(hub: Arc<HubEngine>) {
    {
        let mut st = hub.self_update_state.write().unwrap();
        if *st == "downloading" || *st == "installing" {
            return;
        }
        *st = "downloading".into();
    }
    hub.self_update_pct.store(1, Ordering::Relaxed);

    let _ = thread::Builder::new()
        .name("og-self-update".into())
        .spawn(move || {
            if let Err(_err) = perform_self_update_inner(&hub) {
                *hub.self_update_state.write().unwrap() = "idle".into();
                hub.self_update_pct.store(0, Ordering::Relaxed);
                let lang = hub.config.read().language;
                let loc = if lang == "auto" || lang == "system" {
                    "zh-Hans"
                } else {
                    lang.as_str()
                };
                let msg = generated_i18n::tr(loc, "updateInstallFailedToast", &[]);
                hub.show_toast(msg);
                crate::input_win32::open_external_target(generated_i18n::LINK_WIN_DOWNLOAD);
            }
        });
}

fn perform_self_update_inner(hub: &Arc<HubEngine>) -> Result<(), String> {
    let sums_sources = [
        ("oneglass.name666.top", "/downloads/SHA256SUMS.txt"),
        (
            "github.com",
            "/jimuzhe/OneGlass/releases/latest/download/SHA256SUMS.txt",
        ),
    ];
    let mut expected_sha = None;
    for (host, path) in sums_sources {
        if let Ok(raw) = https_get_bytes(host, path, |_, _| {}) {
            if let Ok(txt) = String::from_utf8(raw) {
                if let Some(h) = parse_expected_sha256(&txt, "OneGlass.exe") {
                    expected_sha = Some(h);
                    break;
                }
            }
        }
    }
    let expected_sha = expected_sha.ok_or_else(|| "Missing SHA256SUMS.txt".to_string())?;

    let exe_sources = [
        ("oneglass.name666.top", "/downloads/OneGlass.exe"),
        (
            "github.com",
            "/jimuzhe/OneGlass/releases/latest/download/OneGlass.exe",
        ),
    ];
    let mut exe_bytes = None;
    for (host, path) in exe_sources {
        hub.self_update_pct.store(1, Ordering::Relaxed);
        let h_ref = hub.clone();
        if let Ok(bytes) = https_get_bytes(host, path, move |got, total| {
            let pct = (((got as u64) * 100) / (total.max(1) as u64)).clamp(1, 99) as u32;
            h_ref.self_update_pct.store(pct, Ordering::Relaxed);
        }) {
            if bytes.len() > 300_000 && &bytes[0..2] == b"MZ" {
                exe_bytes = Some(bytes);
                break;
            }
        }
    }
    let exe_bytes = exe_bytes.ok_or_else(|| "Failed to download OneGlass.exe".to_string())?;

    let actual_sha = hex_encode(&Sha256::digest(&exe_bytes));
    if actual_sha != expected_sha {
        return Err("SHA-256 verification mismatch".into());
    }

    hub.self_update_pct.store(100, Ordering::Relaxed);
    *hub.self_update_state.write().unwrap() = "installing".into();

    let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let old_exe = cur_exe.with_extension("exe.old");
    let new_exe = cur_exe.with_extension("exe.new");

    if fs::write(&new_exe, &exe_bytes).is_ok() {
        let _ = fs::remove_file(&old_exe);
        if fs::rename(&cur_exe, &old_exe).is_ok() {
            if fs::rename(&new_exe, &cur_exe).is_ok() {
                let _ = Command::new(&cur_exe).arg("--after-update-wait").spawn();
                thread::sleep(Duration::from_millis(80));
                crate::webview_host::post_window_cmd(crate::webview_host::WM_APP_QUIT_REAL, 0);
                return Ok(());
            } else {
                let _ = fs::rename(&old_exe, &cur_exe);
                let _ = fs::remove_file(&new_exe);
            }
        } else {
            let _ = fs::remove_file(&new_exe);
        }
    }

    #[cfg(windows)]
    {
        let temp_new = std::env::temp_dir().join("OneGlass-update.exe");
        fs::write(&temp_new, &exe_bytes).map_err(|e| e.to_string())?;
        if launch_elevated_swap(&temp_new, &cur_exe) {
            thread::sleep(Duration::from_millis(80));
            crate::webview_host::post_window_cmd(crate::webview_host::WM_APP_QUIT_REAL, 0);
            return Ok(());
        }
        let _ = fs::remove_file(&temp_new);
    }

    Err("Could not replace executable".into())
}
