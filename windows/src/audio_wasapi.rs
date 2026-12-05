use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

#[cfg(windows)]
use windows::Win32::{
    Media::Audio::{
        eConsole, eRender, Endpoints::IAudioEndpointVolume, IAudioCaptureClient, IAudioClient,
        IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT,
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
        AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, WAVEFORMATEX,
    },
    System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_ALL, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    },
};

#[cfg(windows)]
const WAVE_FORMAT_PCM_TAG: u16 = 1;

pub struct WasapiLoopbackCapture {
    running: Arc<AtomicBool>,
    mute_speakers: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl WasapiLoopbackCapture {
    pub fn start<F>(mute_local: bool, mut on_pcm_240: F) -> Result<Self, String>
    where
        F: FnMut(&[u8], usize, u32) + Send + 'static,
    {
        let running = Arc::new(AtomicBool::new(true));
        let mute_flag = Arc::new(AtomicBool::new(mute_local));
        let r_clone = running.clone();
        let m_clone = mute_flag.clone();

        let worker = thread::Builder::new()
            .name("og-wasapi-loopback".into())
            .spawn(move || {
                #[cfg(windows)]
                unsafe {
                    let _ = loopback_worker(&r_clone, &m_clone, &mut on_pcm_240);
                }
                #[cfg(not(windows))]
                {
                    let _ = (&r_clone, &m_clone, &mut on_pcm_240);
                }
            })
            .map_err(|e| e.to_string())?;

        Ok(Self {
            running,
            mute_speakers: mute_flag,
            worker: Some(worker),
        })
    }

    pub fn set_mute_speakers(&self, mute: bool) {
        self.mute_speakers.store(mute, Ordering::Relaxed);
    }

    pub fn stop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WasapiLoopbackCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
unsafe fn loopback_worker<F>(
    running: &AtomicBool,
    mute_flag: &AtomicBool,
    on_pcm: &mut F,
) -> windows::core::Result<()>
where
    F: FnMut(&[u8], usize, u32),
{
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
    let endpoint = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;

    let endpoint_vol: Option<IAudioEndpointVolume> = endpoint.Activate(CLSCTX_ALL, None).ok();
    let orig_mute = endpoint_vol
        .as_ref()
        .and_then(|v| v.GetMute().ok())
        .map(|b| b.as_bool())
        .unwrap_or(false);
    let mut applied_mute = false;

    let client: IAudioClient = endpoint.Activate(CLSCTX_ALL, None)?;
    let wfx = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM_TAG,
        nChannels: 2,
        nSamplesPerSec: 48_000,
        nAvgBytesPerSec: 48_000 * 4,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    };

    let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200_000, 0, &wfx, None)?;
    let capture: IAudioCaptureClient = client.GetService()?;
    client.Start()?;

    let mut accum: Vec<u8> = Vec::with_capacity(4096);
    const CHUNK_FRAMES: usize = 240;
    const CHUNK_BYTES: usize = CHUNK_FRAMES * 4;

    while running.load(Ordering::Relaxed) {
        let want_mute = mute_flag.load(Ordering::Relaxed);
        if want_mute != applied_mute {
            if let Some(ref vol) = endpoint_vol {
                let _ = vol.SetMute(want_mute, std::ptr::null());
            }
            applied_mute = want_mute;
        }

        while let Ok(pkt_frames) = capture.GetNextPacketSize() {
            if pkt_frames == 0 {
                break;
            }
            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut num_frames: u32 = 0;
            let mut buf_flags: u32 = 0;
            if capture
                .GetBuffer(&mut data_ptr, &mut num_frames, &mut buf_flags, None, None)
                .is_ok()
            {
                let byte_count = (num_frames as usize) * 4;
                if (buf_flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null() {
                    accum.resize(accum.len() + byte_count, 0);
                } else {
                    let slice = std::slice::from_raw_parts(data_ptr as *const u8, byte_count);
                    accum.extend_from_slice(slice);
                }
                let _ = capture.ReleaseBuffer(num_frames);

                while accum.len() >= CHUNK_BYTES {
                    on_pcm(&accum[..CHUNK_BYTES], CHUNK_FRAMES, 48_000);
                    accum.drain(..CHUNK_BYTES);
                }
            } else {
                break;
            }
        }
        thread::sleep(Duration::from_millis(3));
    }

    let _ = client.Stop();
    if applied_mute && !orig_mute {
        if let Some(ref vol) = endpoint_vol {
            let _ = vol.SetMute(false, std::ptr::null());
        }
    }
    Ok(())
}

pub struct WasapiPcmPlayer {
    muted: Arc<AtomicBool>,
    queue: Arc<Mutex<VecDeque<u8>>>,
    running: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl WasapiPcmPlayer {
    pub fn start() -> Self {
        let muted = Arc::new(AtomicBool::new(false));
        let queue = Arc::new(Mutex::new(VecDeque::with_capacity(48_000 * 4)));
        let running = Arc::new(AtomicBool::new(true));

        let m_c = muted.clone();
        let q_c = queue.clone();
        let r_c = running.clone();

        let worker = thread::Builder::new()
            .name("og-wasapi-render".into())
            .spawn(move || {
                #[cfg(windows)]
                unsafe {
                    let _ = render_worker(&r_c, &m_c, &q_c);
                }
                #[cfg(not(windows))]
                {
                    let _ = (&r_c, &m_c, &q_c);
                }
            })
            .ok();

        Self {
            muted,
            queue,
            running,
            worker,
        }
    }

    pub fn set_muted(&self, mute: bool) {
        self.muted.store(mute, Ordering::Relaxed);
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub fn enqueue_stereo_i16(&self, pcm_bytes: &[u8]) {
        if self.muted.load(Ordering::Relaxed) || pcm_bytes.is_empty() {
            return;
        }
        if let Ok(mut q) = self.queue.lock() {
            // Bound jitter buffer to ~120ms max latency (48000 * 0.12 * 4 = 23040 bytes)
            if q.len() > 23_040 {
                let drop_n = (q.len() - 9_600) & !3;
                q.drain(..drop_n);
            }
            q.extend(pcm_bytes);
        }
    }

    pub fn stop(&mut self) {
        self.running.store(false, Ordering::SeqCst);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WasapiPcmPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
unsafe fn render_worker(
    running: &AtomicBool,
    muted: &AtomicBool,
    queue: &Mutex<VecDeque<u8>>,
) -> windows::core::Result<()> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
    let endpoint = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
    let client: IAudioClient = endpoint.Activate(CLSCTX_ALL, None)?;

    let wfx = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM_TAG,
        nChannels: 2,
        nSamplesPerSec: 48_000,
        nAvgBytesPerSec: 48_000 * 4,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    };

    let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 400_000, 0, &wfx, None)?;
    let buf_frames = client.GetBufferSize()?;
    let render: IAudioRenderClient = client.GetService()?;
    client.Start()?;

    while running.load(Ordering::Relaxed) {
        if let Ok(padding) = client.GetCurrentPadding() {
            let avail_frames = buf_frames.saturating_sub(padding);
            if avail_frames >= 120 {
                let mut take_bytes = 0usize;
                let mut temp = Vec::new();
                if let Ok(mut q) = queue.lock() {
                    if muted.load(Ordering::Relaxed) {
                        q.clear();
                    } else {
                        let max_bytes = (avail_frames as usize) * 4;
                        take_bytes = q.len().min(max_bytes) & !3;
                        if take_bytes > 0 {
                            temp.reserve(take_bytes);
                            for _ in 0..take_bytes {
                                if let Some(b) = q.pop_front() {
                                    temp.push(b);
                                }
                            }
                        }
                    }
                }
                if take_bytes >= 4 {
                    let write_frames = (take_bytes / 4) as u32;
                    if let Ok(dst_ptr) = render.GetBuffer(write_frames) {
                        std::ptr::copy_nonoverlapping(temp.as_ptr(), dst_ptr, take_bytes);
                        let _ = render.ReleaseBuffer(write_frames, 0);
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(3));
    }

    let _ = client.Stop();
    Ok(())
}
