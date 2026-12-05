#[cfg(windows)]
use windows::{
    core::GUID,
    Win32::Media::MediaFoundation::{
        IMFMediaBuffer, IMFMediaType, IMFSample, IMFTransform, MFCreateMediaType,
        MFCreateMemoryBuffer, MFCreateSample, MFStartup, MFT_MESSAGE_COMMAND_FLUSH,
        MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM,
        MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES,
        MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE,
        MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
        MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
    },
    Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
};

#[cfg(windows)]
const MF_API_VERSION_CONST: u32 = 0x0002_0070;
#[cfg(windows)]
const MF_E_TRANSFORM_NEED_MORE_INPUT_HR: i32 = -1072861854; // 0xC00D6D72
#[cfg(windows)]
const MF_E_TRANSFORM_STREAM_CHANGE_HR: i32 = -1072861855; // 0xC00D6D61

#[cfg(windows)]
const CLSID_CMS_H264_ENCODER: GUID = GUID::from_u128(0x6ca50344_051a_4ded_9779_a43305165e35);
#[cfg(windows)]
const CLSID_CMS_H264_DECODER: GUID = GUID::from_u128(0x62ce7e72_4c71_4d20_b15d_452831a87d9d);
#[cfg(windows)]
const GUID_MEDIA_TYPE_VIDEO: GUID = GUID::from_u128(0x73646976_0000_0010_8000_00aa00389b71);
#[cfg(windows)]
const GUID_VIDEO_FORMAT_H264: GUID = GUID::from_u128(0x34363248_0000_0010_8000_00aa00389b71);
#[cfg(windows)]
const GUID_VIDEO_FORMAT_NV12: GUID = GUID::from_u128(0x3231564e_0000_0010_8000_00aa00389b71);
#[cfg(windows)]
const CODECAPI_LOW_LATENCY: GUID = GUID::from_u128(0x9c27891a_ed7a_40e1_88e8_b22727a024ee);
#[cfg(windows)]
const CODECAPI_GOP_SIZE: GUID = GUID::from_u128(0x73c64b0d_c18a_4c7d_9587_329a6c37b7f0);
#[cfg(windows)]
const CODECAPI_FORCE_IDR: GUID = GUID::from_u128(0x398c1b98_8353_475a_9ef2_8f265d263ee4);

pub struct DecodedRgbaFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

pub struct MfH264Encoder {
    width: u32,
    height: u32,
    fps: u32,
    bitrate_bps: u32,
    pts_100ns: i64,
    nv12_buf: Vec<u8>,
    #[cfg(windows)]
    mft: Option<IMFTransform>,
}

unsafe impl Send for MfH264Encoder {}

impl MfH264Encoder {
    pub fn new(width: u32, height: u32, fps: u32, bitrate_mbps: u32) -> Result<Self, String> {
        let w = (width & !1).max(64);
        let h = (height & !1).max(64);
        let br = bitrate_mbps.clamp(5, 150) * 1_000_000;

        #[cfg(windows)]
        let mft = unsafe { create_encoder_mft(w, h, fps.clamp(15, 120), br)? };

        Ok(Self {
            width: w,
            height: h,
            fps: fps.clamp(15, 120),
            bitrate_bps: br,
            pts_100ns: 0,
            nv12_buf: vec![0u8; (w as usize) * (h as usize) * 3 / 2],
            #[cfg(windows)]
            mft: Some(mft),
        })
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn force_keyframe(&mut self) {
        #[cfg(windows)]
        if let Some(ref mft) = self.mft {
            unsafe {
                if let Ok(attrs) = mft.GetAttributes() {
                    let _ = attrs.SetUINT32(&CODECAPI_FORCE_IDR, 1);
                }
            }
        }
    }

    pub fn encode_bgra(
        &mut self,
        bgra: &[u8],
        src_stride: usize,
        src_w: u32,
        src_h: u32,
    ) -> Option<(Vec<u8>, bool)> {
        let w = (src_w & !1).max(64);
        let h = (src_h & !1).max(64);
        if w != self.width || h != self.height {
            #[cfg(windows)]
            unsafe {
                if let Ok(new_mft) = create_encoder_mft(w, h, self.fps, self.bitrate_bps) {
                    self.mft = Some(new_mft);
                    self.width = w;
                    self.height = h;
                    self.nv12_buf.resize((w as usize) * (h as usize) * 3 / 2, 0);
                } else {
                    return None;
                }
            }
            #[cfg(not(windows))]
            {
                self.width = w;
                self.height = h;
                self.nv12_buf.resize((w as usize) * (h as usize) * 3 / 2, 0);
            }
        }

        bgra_to_nv12(bgra, src_stride, self.width as usize, self.height as usize, &mut self.nv12_buf);

        #[cfg(windows)]
        {
            let mft = self.mft.as_ref()?;
            let dur_100ns = (10_000_000 / self.fps.max(1)) as i64;
            let pts = self.pts_100ns;
            self.pts_100ns = self.pts_100ns.wrapping_add(dur_100ns);
            unsafe {
                let sample = create_mf_sample_from_bytes(&self.nv12_buf, pts, dur_100ns).ok()?;
                if mft.ProcessInput(0, &sample, 0).is_err() {
                    return None;
                }
                let mut annex_b = Vec::new();
                drain_mft_outputs(mft, (self.width * self.height) as usize, &mut |bytes| {
                    annex_b.extend_from_slice(bytes);
                });
                if annex_b.is_empty() {
                    None
                } else {
                    let is_key = contains_idr_or_sps(&annex_b);
                    Some((annex_b, is_key))
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = self.pts_100ns;
            let _ = self.bitrate_bps;
            None
        }
    }
}

pub struct MfH264Decoder {
    width: usize,
    height: usize,
    stride: usize,
    #[cfg(windows)]
    mft: Option<IMFTransform>,
}

unsafe impl Send for MfH264Decoder {}

impl MfH264Decoder {
    pub fn new() -> Result<Self, String> {
        #[cfg(windows)]
        let mft = unsafe { create_decoder_mft()? };
        Ok(Self {
            width: 1920,
            height: 1080,
            stride: 1920,
            #[cfg(windows)]
            mft: Some(mft),
        })
    }

    pub fn flush(&mut self) {
        #[cfg(windows)]
        if let Some(ref mft) = self.mft {
            unsafe {
                let _ = mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
                let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
                let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
            }
        }
    }

    pub fn decode_annex_b(&mut self, annex_b: &[u8]) -> Option<DecodedRgbaFrame> {
        if annex_b.is_empty() {
            return None;
        }
        #[cfg(windows)]
        unsafe {
            let mft = self.mft.as_ref()?.clone();
            let sample = create_mf_sample_from_bytes(annex_b, 0, 166_666).ok()?;
            if mft.ProcessInput(0, &sample, 0).is_err() {
                return None;
            }

            let mut latest_nv12: Option<Vec<u8>> = None;
            loop {
                let info = match mft.GetOutputStreamInfo(0) {
                    Ok(i) => i,
                    Err(_) => break,
                };
                let provides_samples = (info.dwFlags
                    & ((MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0
                        | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32))
                    != 0;
                let alloc_sample = if provides_samples {
                    None
                } else {
                    let sz = (info.cbSize as usize).max(self.stride * self.height * 2).max(3_110_400);
                    create_empty_mf_sample(sz).ok()
                };

                let mut out_buf = MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: std::mem::ManuallyDrop::new(alloc_sample),
                    dwStatus: 0,
                    pEvents: std::mem::ManuallyDrop::new(None),
                };
                let mut status: u32 = 0;
                let res = mft.ProcessOutput(0, std::slice::from_mut(&mut out_buf), &mut status);
                let out_sample = std::mem::ManuallyDrop::take(&mut out_buf.pSample);
                let _ = std::mem::ManuallyDrop::take(&mut out_buf.pEvents);

                match res {
                    Ok(()) => {
                        if let Some(s) = out_sample {
                            if let Ok(bytes) = extract_sample_bytes(&s) {
                                latest_nv12 = Some(bytes);
                            }
                        }
                    }
                    Err(err) => {
                        let hr = err.code().0;
                        if hr == MF_E_TRANSFORM_STREAM_CHANGE_HR {
                            self.negotiate_decoder_output();
                            continue;
                        }
                        if hr == MF_E_TRANSFORM_NEED_MORE_INPUT_HR {
                            break;
                        }
                        break;
                    }
                }
            }

            let nv12 = latest_nv12?;
            let w = self.width.max(64);
            let h = self.height.max(64);
            let stride = self.stride.max(w);
            let aligned_h = ((h + 15) & !15).max(h);
            let uv_offset = if nv12.len() >= stride * aligned_h * 3 / 2 {
                stride * aligned_h
            } else {
                stride * h
            };
            if nv12.len() < uv_offset + stride * (h / 2) {
                return None;
            }
            let mut rgba = vec![255u8; w * h * 4];
            nv12_to_rgba(&nv12, stride, uv_offset, w, h, &mut rgba);
            Some(DecodedRgbaFrame {
                width: w,
                height: h,
                rgba,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = (self.width, self.height, self.stride);
            None
        }
    }

    #[cfg(windows)]
    unsafe fn negotiate_decoder_output(&mut self) {
        let Some(ref mft) = self.mft else { return };
        for idx in 0..32 {
            let Ok(mt) = mft.GetOutputAvailableType(0, idx) else {
                break;
            };
            if let Ok(sub) = mt.GetGUID(&MF_MT_SUBTYPE) {
                if sub == GUID_VIDEO_FORMAT_NV12 {
                    if mft.SetOutputType(0, &mt, 0).is_ok() {
                        if let Ok(packed) = mt.GetUINT64(&MF_MT_FRAME_SIZE) {
                            let w = ((packed >> 32) as usize) & !1;
                            let h = ((packed & 0xFFFF_FFFF) as usize) & !1;
                            if w >= 64 && h >= 64 {
                                self.width = w;
                                self.height = h;
                            }
                        }
                        if let Ok(st_u32) = mt.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
                            let st_i32 = st_u32 as i32;
                            if st_i32 > 0 {
                                self.stride = st_i32 as usize;
                            } else {
                                self.stride = self.width;
                            }
                        } else {
                            self.stride = self.width;
                        }
                    }
                    break;
                }
            }
        }
    }
}

#[cfg(windows)]
unsafe fn create_encoder_mft(w: u32, h: u32, fps: u32, bitrate_bps: u32) -> Result<IMFTransform, String> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    MFStartup(MF_API_VERSION_CONST, 1).map_err(|e| format!("MFStartup failed: {}", e))?;

    let mft: IMFTransform = CoCreateInstance(&CLSID_CMS_H264_ENCODER, None, CLSCTX_INPROC_SERVER)
        .map_err(|e| format!("H264 encoder MFT failed: {}", e))?;

    if let Ok(attrs) = mft.GetAttributes() {
        let _ = attrs.SetUINT32(&CODECAPI_LOW_LATENCY, 1);
        let _ = attrs.SetUINT32(&CODECAPI_GOP_SIZE, fps * 2);
    }

    let out_mt: IMFMediaType = MFCreateMediaType().map_err(|e| e.to_string())?;
    out_mt.SetGUID(&MF_MT_MAJOR_TYPE, &GUID_MEDIA_TYPE_VIDEO).map_err(|e| e.to_string())?;
    out_mt.SetGUID(&MF_MT_SUBTYPE, &GUID_VIDEO_FORMAT_H264).map_err(|e| e.to_string())?;
    out_mt.SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps).map_err(|e| e.to_string())?;
    out_mt.SetUINT32(&MF_MT_INTERLACE_MODE, 2).map_err(|e| e.to_string())?; // Progressive
    out_mt.SetUINT32(&MF_MT_MPEG2_PROFILE, 66).map_err(|e| e.to_string())?; // Baseline/Constrained
    out_mt
        .SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | (h as u64))
        .map_err(|e| e.to_string())?;
    out_mt
        .SetUINT64(&MF_MT_FRAME_RATE, ((fps as u64) << 32) | 1)
        .map_err(|e| e.to_string())?;
    out_mt
        .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)
        .map_err(|e| e.to_string())?;
    mft.SetOutputType(0, &out_mt, 0)
        .map_err(|e| format!("Encoder SetOutputType failed: {}", e))?;

    let in_mt: IMFMediaType = MFCreateMediaType().map_err(|e| e.to_string())?;
    in_mt.SetGUID(&MF_MT_MAJOR_TYPE, &GUID_MEDIA_TYPE_VIDEO).map_err(|e| e.to_string())?;
    in_mt.SetGUID(&MF_MT_SUBTYPE, &GUID_VIDEO_FORMAT_NV12).map_err(|e| e.to_string())?;
    in_mt.SetUINT32(&MF_MT_INTERLACE_MODE, 2).map_err(|e| e.to_string())?;
    in_mt
        .SetUINT64(&MF_MT_FRAME_SIZE, ((w as u64) << 32) | (h as u64))
        .map_err(|e| e.to_string())?;
    in_mt
        .SetUINT64(&MF_MT_FRAME_RATE, ((fps as u64) << 32) | 1)
        .map_err(|e| e.to_string())?;
    in_mt
        .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)
        .map_err(|e| e.to_string())?;
    mft.SetInputType(0, &in_mt, 0)
        .map_err(|e| format!("Encoder SetInputType failed: {}", e))?;

    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
    Ok(mft)
}

#[cfg(windows)]
unsafe fn create_decoder_mft() -> Result<IMFTransform, String> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    MFStartup(MF_API_VERSION_CONST, 1).map_err(|e| format!("MFStartup failed: {}", e))?;

    let mft: IMFTransform = CoCreateInstance(&CLSID_CMS_H264_DECODER, None, CLSCTX_INPROC_SERVER)
        .map_err(|e| format!("H264 decoder MFT failed: {}", e))?;

    if let Ok(attrs) = mft.GetAttributes() {
        let _ = attrs.SetUINT32(&CODECAPI_LOW_LATENCY, 1);
    }

    let in_mt: IMFMediaType = MFCreateMediaType().map_err(|e| e.to_string())?;
    in_mt.SetGUID(&MF_MT_MAJOR_TYPE, &GUID_MEDIA_TYPE_VIDEO).map_err(|e| e.to_string())?;
    in_mt.SetGUID(&MF_MT_SUBTYPE, &GUID_VIDEO_FORMAT_H264).map_err(|e| e.to_string())?;
    in_mt.SetUINT32(&MF_MT_INTERLACE_MODE, 2).map_err(|e| e.to_string())?;
    in_mt
        .SetUINT64(&MF_MT_FRAME_SIZE, (1920u64 << 32) | 1080u64)
        .map_err(|e| e.to_string())?;
    mft.SetInputType(0, &in_mt, 0)
        .map_err(|e| format!("Decoder SetInputType failed: {}", e))?;

    for idx in 0..32 {
        let Ok(mt) = mft.GetOutputAvailableType(0, idx) else {
            break;
        };
        if let Ok(sub) = mt.GetGUID(&MF_MT_SUBTYPE) {
            if sub == GUID_VIDEO_FORMAT_NV12 {
                let _ = mft.SetOutputType(0, &mt, 0);
                break;
            }
        }
    }

    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
    Ok(mft)
}

#[cfg(windows)]
unsafe fn create_empty_mf_sample(cap: usize) -> windows::core::Result<IMFSample> {
    let sample = MFCreateSample()?;
    let buf: IMFMediaBuffer = MFCreateMemoryBuffer(cap as u32)?;
    sample.AddBuffer(&buf)?;
    Ok(sample)
}

#[cfg(windows)]
unsafe fn create_mf_sample_from_bytes(
    data: &[u8],
    pts_100ns: i64,
    dur_100ns: i64,
) -> windows::core::Result<IMFSample> {
    let sample = MFCreateSample()?;
    let buf: IMFMediaBuffer = MFCreateMemoryBuffer(data.len() as u32)?;
    let mut ptr: *mut u8 = std::ptr::null_mut();
    buf.Lock(&mut ptr, None, None)?;
    std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
    buf.Unlock()?;
    buf.SetCurrentLength(data.len() as u32)?;
    sample.AddBuffer(&buf)?;
    sample.SetSampleTime(pts_100ns)?;
    sample.SetSampleDuration(dur_100ns)?;
    Ok(sample)
}

#[cfg(windows)]
unsafe fn extract_sample_bytes(sample: &IMFSample) -> windows::core::Result<Vec<u8>> {
    let buf = sample.ConvertToContiguousBuffer()?;
    let mut ptr: *mut u8 = std::ptr::null_mut();
    let mut cur_len: u32 = 0;
    buf.Lock(&mut ptr, None, Some(&mut cur_len))?;
    let out = std::slice::from_raw_parts(ptr as *const u8, cur_len as usize).to_vec();
    buf.Unlock()?;
    Ok(out)
}

#[cfg(windows)]
unsafe fn drain_mft_outputs<F: FnMut(&[u8])>(
    mft: &IMFTransform,
    fallback_size: usize,
    on_chunk: &mut F,
) {
    loop {
        let Ok(info) = mft.GetOutputStreamInfo(0) else {
            break;
        };
        let provides = (info.dwFlags
            & ((MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0)
                as u32))
            != 0;
        let alloc_sample = if provides {
            None
        } else {
            create_empty_mf_sample((info.cbSize as usize).max(fallback_size).max(262_144)).ok()
        };

        let mut out_buf = MFT_OUTPUT_DATA_BUFFER {
            dwStreamID: 0,
            pSample: std::mem::ManuallyDrop::new(alloc_sample),
            dwStatus: 0,
            pEvents: std::mem::ManuallyDrop::new(None),
        };
        let mut status: u32 = 0;
        let res = mft.ProcessOutput(0, std::slice::from_mut(&mut out_buf), &mut status);
        let out_sample = std::mem::ManuallyDrop::take(&mut out_buf.pSample);
        let _ = std::mem::ManuallyDrop::take(&mut out_buf.pEvents);

        match res {
            Ok(()) => {
                if let Some(s) = out_sample {
                    if let Ok(bytes) = extract_sample_bytes(&s) {
                        if !bytes.is_empty() {
                            on_chunk(&bytes);
                        }
                    }
                }
            }
            Err(_) => break,
        }
    }
}

pub fn contains_idr_or_sps(annex_b: &[u8]) -> bool {
    let len = annex_b.len();
    let mut i = 0usize;
    while i + 4 < len {
        if annex_b[i] == 0 && annex_b[i + 1] == 0 {
            let nal_idx = if annex_b[i + 2] == 1 {
                Some(i + 3)
            } else if annex_b[i + 2] == 0 && annex_b[i + 3] == 1 && i + 4 < len {
                Some(i + 4)
            } else {
                None
            };
            if let Some(ni) = nal_idx {
                let nal_type = annex_b[ni] & 0x1F;
                if nal_type == 5 || nal_type == 7 {
                    return true;
                }
                i = ni + 1;
                continue;
            }
        }
        i += 1;
    }
    false
}

pub fn bgra_to_nv12(bgra: &[u8], src_stride: usize, w: usize, h: usize, nv12: &mut [u8]) {
    let y_plane_len = w * h;
    if nv12.len() < y_plane_len * 3 / 2 {
        return;
    }
    let (y_plane, uv_plane) = nv12.split_at_mut(y_plane_len);

    for row in (0..h).step_by(2) {
        let r0_off = row * src_stride;
        let r1_off = (row + 1) * src_stride;
        if r1_off + w * 4 > bgra.len() {
            break;
        }
        let y0_off = row * w;
        let y1_off = (row + 1) * w;
        let uv_off = (row / 2) * w;

        for col in (0..w).step_by(2) {
            let p00 = r0_off + col * 4;
            let p01 = p00 + 4;
            let p10 = r1_off + col * 4;
            let p11 = p10 + 4;

            let (b00, g00, r00) = (bgra[p00] as i32, bgra[p00 + 1] as i32, bgra[p00 + 2] as i32);
            let (b01, g01, r01) = (bgra[p01] as i32, bgra[p01 + 1] as i32, bgra[p01 + 2] as i32);
            let (b10, g10, r10) = (bgra[p10] as i32, bgra[p10 + 1] as i32, bgra[p10 + 2] as i32);
            let (b11, g11, r11) = (bgra[p11] as i32, bgra[p11 + 1] as i32, bgra[p11 + 2] as i32);

            y_plane[y0_off + col] = (((66 * r00 + 129 * g00 + 25 * b00 + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[y0_off + col + 1] = (((66 * r01 + 129 * g01 + 25 * b01 + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[y1_off + col] = (((66 * r10 + 129 * g10 + 25 * b10 + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[y1_off + col + 1] = (((66 * r11 + 129 * g11 + 25 * b11 + 128) >> 8) + 16).clamp(16, 235) as u8;

            let r_avg = (r00 + r01 + r10 + r11 + 2) >> 2;
            let g_avg = (g00 + g01 + g10 + g11 + 2) >> 2;
            let b_avg = (b00 + b01 + b10 + b11 + 2) >> 2;

            uv_plane[uv_off + col] = (((-38 * r_avg - 74 * g_avg + 112 * b_avg + 128) >> 8) + 128).clamp(16, 240) as u8;
            uv_plane[uv_off + col + 1] = (((112 * r_avg - 94 * g_avg - 18 * b_avg + 128) >> 8) + 128).clamp(16, 240) as u8;
        }
    }
}

pub fn nv12_to_rgba(
    nv12: &[u8],
    stride: usize,
    uv_offset: usize,
    w: usize,
    h: usize,
    rgba: &mut [u8],
) {
    for row in 0..h {
        let y_row = row * stride;
        let uv_row = uv_offset + (row / 2) * stride;
        let dst_row = row * w * 4;
        for col in (0..w).step_by(2) {
            let u = (nv12[uv_row + col] as i32) - 128;
            let v = (nv12[uv_row + col + 1] as i32) - 128;

            let r_add = 409 * v + 128;
            let g_sub = 100 * u + 208 * v - 128;
            let b_add = 516 * u + 128;

            for dx in 0..2 {
                let y = ((nv12[y_row + col + dx] as i32) - 16).max(0) * 298;
                let dst = dst_row + (col + dx) * 4;
                rgba[dst] = ((y + r_add) >> 8).clamp(0, 255) as u8;
                rgba[dst + 1] = ((y - g_sub) >> 8).clamp(0, 255) as u8;
                rgba[dst + 2] = ((y + b_add) >> 8).clamp(0, 255) as u8;
                rgba[dst + 3] = 255;
            }
        }
    }
}
