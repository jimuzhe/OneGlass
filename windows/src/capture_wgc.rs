use crate::config::MonitorInfo;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(windows)]
use windows::{
    core::Interface,
    Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem},
    Graphics::DirectX::Direct3D11::IDirect3DDevice,
    Graphics::DirectX::DirectXPixelFormat,
    Win32::Foundation::{BOOL, LPARAM, RECT},
    Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE,
    Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
        D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    },
    Win32::Graphics::Dxgi::{IDXGIDevice, Common::DXGI_FORMAT_B8G8R8A8_UNORM, Common::DXGI_SAMPLE_DESC},
    Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors,
        GetDC, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, SRCCOPY,
    },
    Win32::System::WinRT::{
        Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
        Graphics::Capture::IGraphicsCaptureItemInterop,
        RoInitialize, RO_INIT_MULTITHREADED,
    },
    Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
    Win32::UI::WindowsAndMessaging::{
        GetCursorInfo, LoadCursorW, CURSORINFO, CURSOR_SHOWING, IDC_CROSS, IDC_HAND, IDC_IBEAM,
        IDC_NO, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE,
    },
};

#[cfg(windows)]
#[derive(Clone, Copy)]
struct RawMonEntry {
    hmon: isize,
    rect: RECT,
    primary: bool,
    scale: f64,
}

#[cfg(windows)]
unsafe extern "system" fn enum_mon_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<RawMonEntry>);
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(hmon, &mut mi.monitorInfo as *mut MONITORINFO).as_bool() {
        let primary = (mi.monitorInfo.dwFlags & 1) != 0;
        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let _ = GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        let scale = ((dpi_x as f64) / 96.0).max(1.0);
        list.push(RawMonEntry {
            hmon: hmon.0 as isize,
            rect: mi.monitorInfo.rcMonitor,
            primary,
            scale,
        });
    }
    BOOL(1)
}

#[cfg(windows)]
fn collect_raw_monitors() -> Vec<RawMonEntry> {
    let mut raw: Vec<RawMonEntry> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_mon_proc),
            LPARAM(&mut raw as *mut Vec<RawMonEntry> as isize),
        );
    }
    raw.sort_by_key(|m| (!m.primary, m.rect.left, m.rect.top));
    raw
}

pub fn enumerate_monitors(external_label: &str) -> Vec<MonitorInfo> {
    #[cfg(windows)]
    {
        let raw = collect_raw_monitors();
        raw.into_iter()
            .enumerate()
            .map(|(idx, m)| {
                let w = (m.rect.right - m.rect.left).max(640);
                let h = (m.rect.bottom - m.rect.top).max(480);
                let id = (idx + 1).to_string();
                MonitorInfo {
                    id: id.clone(),
                    name: format!("{} {} ({}x{})", external_label, id, w, h),
                    x: m.rect.left,
                    y: m.rect.top,
                    width: w,
                    height: h,
                    phys_w: w,
                    phys_h: h,
                    scale_factor: (m.scale * 100.0).round() / 100.0,
                    primary: m.primary,
                    internal: false,
                }
            })
            .collect()
    }
    #[cfg(not(windows))]
    {
        vec![MonitorInfo {
            id: "1".into(),
            name: format!("{} 1 (2560x1440)", external_label),
            x: 0,
            y: 0,
            width: 2560,
            height: 1440,
            phys_w: 2560,
            phys_h: 1440,
            scale_factor: 1.0,
            primary: true,
            internal: false,
        }]
    }
}

#[cfg(windows)]
pub fn resolve_monitor_handle(monitor_id: &str) -> Option<(HMONITOR, RECT)> {
    let raw = collect_raw_monitors();
    if raw.is_empty() {
        return None;
    }
    let idx = monitor_id
        .parse::<usize>()
        .ok()
        .and_then(|v| v.checked_sub(1))
        .unwrap_or(0);
    let chosen = raw.get(idx).copied().unwrap_or(raw[0]);
    Some((HMONITOR(chosen.hmon as *mut core::ffi::c_void), chosen.rect))
}

pub fn inspect_cursor_shape() -> &'static str {
    #[cfg(windows)]
    unsafe {
        let mut ci = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if GetCursorInfo(&mut ci).is_err() || (ci.flags.0 & CURSOR_SHOWING.0) == 0 {
            return "default";
        }
        let hc = ci.hCursor;
        if let Ok(c) = LoadCursorW(None, IDC_IBEAM) {
            if hc == c {
                return "text";
            }
        }
        if let Ok(c) = LoadCursorW(None, IDC_HAND) {
            if hc == c {
                return "pointer";
            }
        }
        if let Ok(c) = LoadCursorW(None, IDC_SIZEWE) {
            if hc == c {
                return "ew-resize";
            }
        }
        if let Ok(c) = LoadCursorW(None, IDC_SIZENS) {
            if hc == c {
                return "ns-resize";
            }
        }
        if let Ok(c) = LoadCursorW(None, IDC_SIZENWSE) {
            if hc == c {
                return "nwse-resize";
            }
        }
        if let Ok(c) = LoadCursorW(None, IDC_SIZENESW) {
            if hc == c {
                return "nesw-resize";
            }
        }
        if let Ok(c) = LoadCursorW(None, IDC_SIZEALL) {
            if hc == c {
                return "move";
            }
        }
        if let Ok(c) = LoadCursorW(None, IDC_NO) {
            if hc == c {
                return "not-allowed";
            }
        }
        if let Ok(c) = LoadCursorW(None, IDC_CROSS) {
            if hc == c {
                return "crosshair";
            }
        }
        "default"
    }
    #[cfg(not(windows))]
    {
        "default"
    }
}

pub struct WgcMonitorCapturer {
    running: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl WgcMonitorCapturer {
    pub fn start<F>(monitor_id: String, fps: u32, mut on_bgra_frame: F) -> Result<Self, String>
    where
        F: FnMut(&[u8], usize, u32, u32, &'static str) + Send + 'static,
    {
        let running = Arc::new(AtomicBool::new(true));
        let run_flag = running.clone();
        let target_fps = fps.clamp(15, 120);

        let handle = thread::Builder::new()
            .name("og-wgc-capture".into())
            .spawn(move || {
                #[cfg(windows)]
                {
                    if wgc_capture_loop(&monitor_id, target_fps, &run_flag, &mut on_bgra_frame)
                        .is_err()
                        && run_flag.load(Ordering::Relaxed)
                    {
                        gdi_capture_loop(&monitor_id, target_fps, &run_flag, &mut on_bgra_frame);
                    }
                }
                #[cfg(not(windows))]
                {
                    let _ = (&monitor_id, target_fps, &run_flag, &mut on_bgra_frame);
                }
            })
            .map_err(|e| format!("Failed to spawn WGC thread: {}", e))?;

        Ok(Self {
            running,
            worker: Some(handle),
        })
    }

    pub fn stop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WgcMonitorCapturer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
fn wgc_capture_loop<F>(
    monitor_id: &str,
    fps: u32,
    running: &AtomicBool,
    on_frame: &mut F,
) -> windows::core::Result<()>
where
    F: FnMut(&[u8], usize, u32, u32, &'static str),
{
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);

        let Some((hmon, _rect)) = resolve_monitor_handle(monitor_id) else {
            return Ok(());
        };

        let mut d3d_device: Option<ID3D11Device> = None;
        let mut d3d_ctx: Option<ID3D11DeviceContext> = None;
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            None,
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut d3d_device),
            None,
            Some(&mut d3d_ctx),
        )?;
        let d3d_device = d3d_device.unwrap();
        let d3d_ctx = d3d_ctx.unwrap();

        let dxgi_device: IDXGIDevice = d3d_device.cast()?;
        let inspectable = CreateDirect3D11DeviceFromDXGIDevice(&dxgi_device)?;
        let winrt_device: IDirect3DDevice = inspectable.cast()?;

        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = interop.CreateForMonitor(hmon)?;
        let item_size = item.Size()?;

        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &winrt_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            item_size,
        )?;
        let session = pool.CreateCaptureSession(&item)?;

        // GPU hardware cursor separation: physical Windows cursor stays 100% visible on screen,
        // while captured video frames contain 0% cursor!
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);

        session.StartCapture()?;

        let mut staging: Option<ID3D11Texture2D> = None;
        let mut staging_w: u32 = 0;
        let mut staging_h: u32 = 0;
        let mut has_copied = false;
        let start_inst = Instant::now();
        let mut last_emit = Instant::now() - Duration::from_secs(1);

        let interval = Duration::from_micros((1_000_000 / fps.max(1)) as u64);
        let mut next_tick = Instant::now();

        while running.load(Ordering::Relaxed) {
            if !has_copied && start_inst.elapsed() >= Duration::from_millis(650) {
                let _ = session.Close();
                let _ = pool.Close();
                return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                    0x8000_4005u32 as i32,
                )));
            }
            let mut emitted_this_tick = false;
            if let Ok(frame) = pool.TryGetNextFrame() {
                if let Ok(surface) = frame.Surface() {
                    if let Ok(access) = surface.cast::<IDirect3DDxgiInterfaceAccess>() {
                        if let Ok(src_tex) = access.GetInterface::<ID3D11Texture2D>() {
                            let mut desc = D3D11_TEXTURE2D_DESC::default();
                            src_tex.GetDesc(&mut desc);
                            let w = desc.Width & !1;
                            let h = desc.Height & !1;
                            if w >= 64 && h >= 64 {
                                if staging.is_none() || staging_w != desc.Width || staging_h != desc.Height {
                                    let st_desc = D3D11_TEXTURE2D_DESC {
                                        Width: desc.Width,
                                        Height: desc.Height,
                                        MipLevels: 1,
                                        ArraySize: 1,
                                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                                        SampleDesc: DXGI_SAMPLE_DESC {
                                            Count: 1,
                                            Quality: 0,
                                        },
                                        Usage: D3D11_USAGE_STAGING,
                                        BindFlags: 0,
                                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                                        MiscFlags: 0,
                                    };
                                    let mut new_st: Option<ID3D11Texture2D> = None;
                                    if d3d_device.CreateTexture2D(&st_desc, None, Some(&mut new_st)).is_ok() {
                                        staging = new_st;
                                        staging_w = desc.Width;
                                        staging_h = desc.Height;
                                    }
                                }

                                if let Some(ref st_tex) = staging {
                                    d3d_ctx.CopyResource(st_tex, &src_tex);
                                    has_copied = true;
                                    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                                    if d3d_ctx.Map(st_tex, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).is_ok() {
                                        let stride = mapped.RowPitch as usize;
                                        let total_bytes = stride * (h as usize);
                                        let slice = std::slice::from_raw_parts(
                                            mapped.pData as *const u8,
                                            total_bytes,
                                        );
                                        let cursor = inspect_cursor_shape();
                                        on_frame(slice, stride, w, h, cursor);
                                        d3d_ctx.Unmap(st_tex, 0);
                                        emitted_this_tick = true;
                                        last_emit = Instant::now();
                                    }
                                }
                            }
                        }
                    }
                }
                let _ = frame.Close();
            }

            // Static-desktop keepalive: re-emit cached staging texture every 180ms when DWM is idle
            if !emitted_this_tick && has_copied && last_emit.elapsed() >= Duration::from_millis(180) {
                if let Some(ref st_tex) = staging {
                    let w = staging_w & !1;
                    let h = staging_h & !1;
                    if w >= 64 && h >= 64 {
                        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                        if d3d_ctx.Map(st_tex, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).is_ok() {
                            let stride = mapped.RowPitch as usize;
                            let total_bytes = stride * (h as usize);
                            let slice = std::slice::from_raw_parts(
                                mapped.pData as *const u8,
                                total_bytes,
                            );
                            let cursor = inspect_cursor_shape();
                            on_frame(slice, stride, w, h, cursor);
                            d3d_ctx.Unmap(st_tex, 0);
                            last_emit = Instant::now();
                        }
                    }
                }
            }

            next_tick += interval;
            let now = Instant::now();
            if next_tick > now {
                thread::sleep(next_tick - now);
            } else {
                next_tick = now;
            }
        }

        let _ = session.Close();
        let _ = pool.Close();
    }
    Ok(())
}

#[cfg(windows)]
fn gdi_capture_loop<F>(
    monitor_id: &str,
    fps: u32,
    running: &AtomicBool,
    on_frame: &mut F,
) where
    F: FnMut(&[u8], usize, u32, u32, &'static str),
{
    unsafe {
        let Some((_hmon, rect)) = resolve_monitor_handle(monitor_id) else {
            return;
        };
        let w = ((rect.right - rect.left).max(640) as u32) & !1;
        let h = ((rect.bottom - rect.top).max(480) as u32) & !1;
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            let _ = ReleaseDC(None, screen_dc);
            return;
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32), // top-down BGRA
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let Ok(dib) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) else {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            return;
        };
        if dib.is_invalid() || bits_ptr.is_null() {
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            return;
        }

        let old_obj = SelectObject(mem_dc, dib);
        let stride = (w as usize) * 4;
        let byte_len = stride * (h as usize);
        let interval = Duration::from_micros((1_000_000 / fps.clamp(15, 60)) as u64);
        let mut next_tick = Instant::now();

        while running.load(Ordering::Relaxed) {
            if BitBlt(
                mem_dc,
                0,
                0,
                w as i32,
                h as i32,
                screen_dc,
                rect.left,
                rect.top,
                SRCCOPY,
            )
            .is_ok()
            {
                let slice = std::slice::from_raw_parts(bits_ptr as *const u8, byte_len);
                let cur = inspect_cursor_shape();
                on_frame(slice, stride, w, h, cur);
            }

            next_tick += interval;
            let now = Instant::now();
            if next_tick > now {
                thread::sleep(next_tick - now);
            } else {
                next_tick = now;
            }
        }

        let _ = SelectObject(mem_dc, old_obj);
        let _ = DeleteObject(dib);
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);
    }
}
