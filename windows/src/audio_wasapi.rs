use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(windows)]
use windows::{
    core::GUID,
    Win32::{
        Media::Audio::{
            eConsole, eRender, Endpoints::IAudioEndpointVolume, IAudioCaptureClient, IAudioClient,
            IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
            AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
            WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
    },
};

#[cfg(windows)]
const WAVE_FORMAT_PCM_TAG: u16 = 1;
#[cfg(windows)]
const WAVE_FORMAT_IEEE_FLOAT_TAG: u16 = 3;
#[cfg(windows)]
const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;
#[cfg(windows)]
const SUBTYPE_IEEE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
#[cfg(windows)]
const SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);

#[cfg(windows)]
#[derive(Clone, Copy)]
struct NativeMixSpec {
    channels: usize,
    sample_rate: u32,
    bits_per_sample: u16,
    block_align: usize,
    is_float: bool,
}

#[cfg(windows)]
unsafe fn parse_mix_format(wfx: *const WAVEFORMATEX) -> Option<NativeMixSpec> {
    if wfx.is_null() {
        return None;
    }
    let tag = (*wfx).wFormatTag;
    let channels = (*wfx).nChannels as usize;
    let sample_rate = (*wfx).nSamplesPerSec;
    let bits = (*wfx).wBitsPerSample;
    let block_align = (*wfx).nBlockAlign as usize;
    if channels == 0 || sample_rate < 8000 || block_align == 0 {
        return None;
    }
    let is_float = if tag == WAVE_FORMAT_IEEE_FLOAT_TAG {
        true
    } else if tag == WAVE_FORMAT_PCM_TAG {
        false
    } else if tag == WAVE_FORMAT_EXTENSIBLE_TAG {
        let ext = wfx as *const WAVEFORMATEXTENSIBLE;
        let sub = std::ptr::read_unaligned(std::ptr::addr_of!((*ext).SubFormat));
        if sub == SUBTYPE_IEEE_FLOAT {
            true
        } else if sub == SUBTYPE_PCM {
            false
        } else {
            return None;
        }
    } else {
        return None;
    };
    if is_float && bits != 32 {
        return None;
    }
    if !is_float && bits != 16 {
        return None;
    }
    Some(NativeMixSpec {
        channels,
        sample_rate,
        bits_per_sample: bits,
        block_align,
        is_float,
    })
}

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
    let mix_ptr = client.GetMixFormat()?;
    let spec_opt = parse_mix_format(mix_ptr);
    if spec_opt.is_none() {
        CoTaskMemFree(Some(mix_ptr as *const _));
        return Ok(());
    }
    let spec = spec_opt.unwrap();

    // Initialize in native engine mix format WITHOUT AUTOCONVERTPCM to guarantee exact float/int layout
    let init_res = client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_LOOPBACK,
        300_000,
        0,
        mix_ptr,
        None,
    );
    CoTaskMemFree(Some(mix_ptr as *const _));
    init_res?;

    let capture: IAudioCaptureClient = client.GetService()?;
    client.Start()?;

    let mut accum_i16_bytes: Vec<u8> = Vec::with_capacity(4096);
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
                let silent =
                    (buf_flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null();
                if !silent && num_frames > 0 {
                    let frames = num_frames as usize;
                    let mut peak: f32 = 0.0;
                    let mut converted = Vec::with_capacity(frames * 4);

                    if spec.is_float && spec.bits_per_sample == 32 {
                        let floats = std::slice::from_raw_parts(
                            data_ptr as *const f32,
                            frames * spec.channels,
                        );
                        for f in 0..frames {
                            let base = f * spec.channels;
                            let mut l = floats[base];
                            let mut r = if spec.channels >= 2 {
                                floats[base + 1]
                            } else {
                                l
                            };
                            if !l.is_finite() {
                                l = 0.0;
                            }
                            if !r.is_finite() {
                                r = 0.0;
                            }
                            peak = peak.max(l.abs()).max(r.abs());
                            let li = (l.clamp(-1.0, 1.0) * 32767.0) as i16;
                            let ri = (r.clamp(-1.0, 1.0) * 32767.0) as i16;
                            converted.extend_from_slice(&li.to_le_bytes());
                            converted.extend_from_slice(&ri.to_le_bytes());
                        }
                    } else {
                        let ints = std::slice::from_raw_parts(
                            data_ptr as *const i16,
                            frames * spec.channels,
                        );
                        for f in 0..frames {
                            let base = f * spec.channels;
                            let li = ints[base];
                            let ri = if spec.channels >= 2 {
                                ints[base + 1]
                            } else {
                                li
                            };
                            peak = peak
                                .max((li as f32 / 32768.0).abs())
                                .max((ri as f32 / 32768.0).abs());
                            converted.extend_from_slice(&li.to_le_bytes());
                            converted.extend_from_slice(&ri.to_le_bytes());
                        }
                    }

                    // Strict silence gate: never transmit near-zero noise floor
                    if peak >= 0.0003 {
                        accum_i16_bytes.extend_from_slice(&converted);
                    }
                }
                let _ = capture.ReleaseBuffer(num_frames);

                while accum_i16_bytes.len() >= CHUNK_BYTES {
                    on_pcm(
                        &accum_i16_bytes[..CHUNK_BYTES],
                        CHUNK_FRAMES,
                        spec.sample_rate,
                    );
                    accum_i16_bytes.drain(..CHUNK_BYTES);
                }
            } else {
                break;
            }
        }
        thread::sleep(Duration::from_millis(4));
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
    volume_pct: Arc<AtomicU32>,
    out_sample_rate: Arc<AtomicU32>,
    queue: Arc<Mutex<VecDeque<(f32, f32)>>>,
    running: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl WasapiPcmPlayer {
    pub fn start() -> Self {
        let muted = Arc::new(AtomicBool::new(true));
        let volume_pct = Arc::new(AtomicU32::new(100));
        let out_sample_rate = Arc::new(AtomicU32::new(48_000));
        let queue = Arc::new(Mutex::new(VecDeque::with_capacity(9600)));
        let running = Arc::new(AtomicBool::new(true));

        let m_c = muted.clone();
        let sr_c = out_sample_rate.clone();
        let q_c = queue.clone();
        let r_c = running.clone();

        let worker = thread::Builder::new()
            .name("og-wasapi-render".into())
            .spawn(move || {
                #[cfg(windows)]
                unsafe {
                    let _ = render_worker(&r_c, &m_c, &sr_c, &q_c);
                }
                #[cfg(not(windows))]
                {
                    let _ = (&r_c, &m_c, &sr_c, &q_c);
                }
            })
            .ok();

        Self {
            muted,
            volume_pct,
            out_sample_rate,
            queue,
            running,
            worker,
        }
    }

    pub fn set_volume_percent(&self, pct: u32) {
        self.volume_pct.store(pct.min(100), Ordering::Relaxed);
    }

    pub fn set_muted(&self, mute: bool) {
        self.muted.store(mute, Ordering::Relaxed);
        if mute {
            if let Ok(mut q) = self.queue.lock() {
                q.clear();
            }
        }
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub fn enqueue_stereo_i16(&self, pcm_bytes: &[u8], src_rate: u32) {
        if self.muted.load(Ordering::Relaxed) || pcm_bytes.len() < 4 {
            return;
        }
        let in_frames = pcm_bytes.len() / 4;
        if in_frames == 0 {
            return;
        }
        let dst_rate = self.out_sample_rate.load(Ordering::Relaxed).max(8000);
        let eff_src = if src_rate >= 8000 { src_rate } else { 48_000 };
        let pct = self.volume_pct.load(Ordering::Relaxed).min(100);
        let gain: f32 = if pct == 0 {
            0.0
        } else if pct >= 100 {
            1.0
        } else {
            ((pct as f32) / 100.0).powf(1.65)
        };
        if gain <= 0.0 {
            return;
        }

        if let Ok(mut q) = self.queue.lock() {
            if q.len() > 7200 {
                let drop_n = q.len() - 2400;
                q.drain(..drop_n);
            }
            if eff_src == dst_rate {
                for i in 0..in_frames {
                    let off = i * 4;
                    let l = (i16::from_le_bytes([pcm_bytes[off], pcm_bytes[off + 1]]) as f32 / 32768.0) * gain;
                    let r =
                        (i16::from_le_bytes([pcm_bytes[off + 2], pcm_bytes[off + 3]]) as f32 / 32768.0) * gain;
                    q.push_back((l.clamp(-1.0, 1.0), r.clamp(-1.0, 1.0)));
                }
            } else {
                let out_frames =
                    (((in_frames as u64) * (dst_rate as u64)) / (eff_src as u64)).max(1) as usize;
                let step = (eff_src as f64) / (dst_rate as f64);
                for o in 0..out_frames {
                    let pos = (o as f64) * step;
                    let idx0 = (pos as usize).min(in_frames - 1);
                    let idx1 = (idx0 + 1).min(in_frames - 1);
                    let frac = (pos - (idx0 as f64)) as f32;

                    let off0 = idx0 * 4;
                    let l0 =
                        i16::from_le_bytes([pcm_bytes[off0], pcm_bytes[off0 + 1]]) as f32 / 32768.0;
                    let r0 = i16::from_le_bytes([pcm_bytes[off0 + 2], pcm_bytes[off0 + 3]]) as f32
                        / 32768.0;

                    let off1 = idx1 * 4;
                    let l1 =
                        i16::from_le_bytes([pcm_bytes[off1], pcm_bytes[off1 + 1]]) as f32 / 32768.0;
                    let r1 = i16::from_le_bytes([pcm_bytes[off1 + 2], pcm_bytes[off1 + 3]]) as f32
                        / 32768.0;

                    q.push_back((
                        ((l0 + (l1 - l0) * frac) * gain).clamp(-1.0, 1.0),
                        ((r0 + (r1 - r0) * frac) * gain).clamp(-1.0, 1.0),
                    ));
                }
            }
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
    out_sample_rate: &AtomicU32,
    queue: &Mutex<VecDeque<(f32, f32)>>,
) -> windows::core::Result<()> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    let enumerator: IMMDeviceEnumerator =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER)?;
    let endpoint = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
    let client: IAudioClient = endpoint.Activate(CLSCTX_ALL, None)?;

    let mix_ptr = client.GetMixFormat()?;
    let Some(spec) = parse_mix_format(mix_ptr) else {
        CoTaskMemFree(Some(mix_ptr as *const _));
        return Ok(());
    };
    out_sample_rate.store(spec.sample_rate, Ordering::Relaxed);
    let init_res = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 500_000, 0, mix_ptr, None);
    CoTaskMemFree(Some(mix_ptr as *const _));
    init_res?;

    let buf_frames = client.GetBufferSize()?;
    let render: IAudioRenderClient = client.GetService()?;
    let mut is_started = false;
    let mut last_non_empty = Instant::now();

    while running.load(Ordering::Relaxed) {
        let q_len = queue.lock().map(|q| q.len()).unwrap_or(0);
        if muted.load(Ordering::Relaxed) {
            if is_started {
                let _ = client.Stop();
                let _ = client.Reset();
                is_started = false;
            }
            thread::sleep(Duration::from_millis(12));
            continue;
        }

        // Wait for 30ms jitter cushion (~1440 frames) before starting hardware stream
        if !is_started {
            if q_len < 1440 {
                thread::sleep(Duration::from_millis(6));
                continue;
            }
            // Pre-zero entire ring buffer with SILENT before Start() so audiodg never loops garbage!
            if let Ok(dst) = render.GetBuffer(buf_frames) {
                std::ptr::write_bytes(dst, 0, (buf_frames as usize) * spec.block_align);
                let _ = render.ReleaseBuffer(buf_frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32);
            }
            if client.Start().is_ok() {
                is_started = true;
                last_non_empty = Instant::now();
            }
        }

        if let Ok(padding) = client.GetCurrentPadding() {
            let avail = buf_frames.saturating_sub(padding) as usize;
            if avail >= 120 {
                let mut popped: Vec<(f32, f32)> = Vec::with_capacity(avail);
                if let Ok(mut q) = queue.lock() {
                    let take = q.len().min(avail);
                    for _ in 0..take {
                        if let Some(s) = q.pop_front() {
                            popped.push(s);
                        }
                    }
                }

                if popped.is_empty() {
                    if padding == 0 && last_non_empty.elapsed() > Duration::from_millis(350) {
                        let _ = client.Stop();
                        let _ = client.Reset();
                        is_started = false;
                    }
                } else {
                    last_non_empty = Instant::now();
                    let write_n = popped.len();
                    if let Ok(dst) = render.GetBuffer(write_n as u32) {
                        std::ptr::write_bytes(dst, 0, write_n * spec.block_align);
                        if spec.is_float && spec.bits_per_sample == 32 {
                            let out_f =
                                std::slice::from_raw_parts_mut(dst as *mut f32, write_n * spec.channels);
                            for (i, &(l, r)) in popped.iter().enumerate() {
                                let base = i * spec.channels;
                                out_f[base] = l;
                                if spec.channels >= 2 {
                                    out_f[base + 1] = r;
                                }
                            }
                        } else {
                            let out_i =
                                std::slice::from_raw_parts_mut(dst as *mut i16, write_n * spec.channels);
                            for (i, &(l, r)) in popped.iter().enumerate() {
                                let base = i * spec.channels;
                                out_i[base] = (l * 32767.0) as i16;
                                if spec.channels >= 2 {
                                    out_i[base + 1] = (r * 32767.0) as i16;
                                }
                            }
                        }
                        let _ = render.ReleaseBuffer(write_n as u32, 0);
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(4));
    }

    if is_started {
        let _ = client.Stop();
        let _ = client.Reset();
    }
    Ok(())
}
