#[cfg(windows)]
use windows::{
    core::{Interface, GUID, VARIANT},
    Win32::Media::MediaFoundation::{
        ICodecAPI, IMFMediaBuffer, IMFMediaType, IMFSample, IMFTransform, MFCreateMediaType,
        MFCreateMemoryBuffer, MFCreateSample, MFStartup, MFT_MESSAGE_COMMAND_FLUSH,
        MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, MFT_MESSAGE_NOTIFY_START_OF_STREAM,
        MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES,
        MFT_OUTPUT_STREAM_PROVIDES_SAMPLES, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE,
        MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE,
        MF_MT_MPEG2_LEVEL, MF_MT_MPEG2_PROFILE, MF_MT_MPEG_SEQUENCE_HEADER,
        MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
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
const CODECAPI_GOP_SIZE: GUID = GUID::from_u128(0x95f31b26_95a4_41aa_9303_246a7fc6eef1);
#[cfg(windows)]
const CODECAPI_BPICTURE_COUNT: GUID = GUID::from_u128(0x8d390aac_dc5c_4200_b57f_814d04babab2);
#[cfg(windows)]
const CODECAPI_FORCE_IDR: GUID = GUID::from_u128(0x398c1b98_8353_475a_9ef2_8f265d260345);

pub struct DecodedRgbaFrame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Clamp capture dimensions proportionally within max_w x max_h (supports 1080p / 2K / 4K)
pub fn fit_encoder_dims_capped(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let w = src_w.max(64);
    let h = src_h.max(64);
    let mw = max_w.max(640);
    let mh = max_h.max(360);
    if w <= mw && h <= mh {
        return ((w & !1).max(64), (h & !1).max(64));
    }
    let scale = ((mw as f64) / (w as f64)).min((mh as f64) / (h as f64));
    let out_w = (((w as f64) * scale).round() as u32 & !1).clamp(64, mw);
    let out_h = (((h as f64) * scale).round() as u32 & !1).clamp(64, mh);
    (out_w, out_h)
}

pub fn fit_encoder_dims(src_w: u32, src_h: u32) -> (u32, u32) {
    fit_encoder_dims_capped(src_w, src_h, 3840, 2160)
}

pub fn fit_2k_dims(src_w: u32, src_h: u32) -> (u32, u32) {
    fit_encoder_dims_capped(src_w, src_h, 2560, 1600)
}

pub fn fit_1080p_dims(src_w: u32, src_h: u32) -> (u32, u32) {
    let w = src_w.max(64);
    let h = src_h.max(64);
    if w <= 1920 && h <= 1080 {
        return ((w & !1).max(64), (h & !1).max(64));
    }
    let scale = (1920.0 / (w as f64)).min(1080.0 / (h as f64));
    let out_w = (((w as f64) * scale).round() as u32 & !1).clamp(64, 1920);
    let out_h = (((h as f64) * scale).round() as u32 & !1).clamp(64, 1080);
    (out_w, out_h)
}

pub struct MfH264Encoder {
    last_src_w: u32,
    last_src_h: u32,
    max_w_cap: u32,
    enc_w: u32,
    enc_h: u32,
    fps: u32,
    bitrate_bps: u32,
    pts_100ns: i64,
    frame_count: u64,
    nv12_buf: Vec<u8>,
    sps_pps_header: Vec<u8>,
    #[cfg(windows)]
    mft: Option<IMFTransform>,
}

unsafe impl Send for MfH264Encoder {}

impl MfH264Encoder {
    pub fn new(src_w: u32, src_h: u32, fps: u32, bitrate_mbps: u32) -> Result<Self, String> {
        Self::new_with_cap(src_w, src_h, fps, bitrate_mbps, 3840)
    }

    pub fn new_with_cap(
        src_w: u32,
        src_h: u32,
        fps: u32,
        bitrate_mbps: u32,
        max_w_cap: u32,
    ) -> Result<Self, String> {
        let cap_h = if max_w_cap >= 3840 {
            2160
        } else if max_w_cap >= 2560 {
            1600
        } else {
            1200
        };
        let (target_w, target_h) = fit_encoder_dims_capped(src_w, src_h, max_w_cap, cap_h);
        let safe_fps = fps.clamp(15, 60);
        let safe_br = cap_sensible_bitrate_bps(target_w, target_h, bitrate_mbps);

        #[cfg(windows)]
        let (mft, actual_w, actual_h, actual_fps, sps_pps) =
            unsafe { create_encoder_mft_with_fallbacks(target_w, target_h, safe_fps, safe_br)? };

        #[cfg(not(windows))]
        let (actual_w, actual_h, actual_fps, sps_pps) = (target_w, target_h, safe_fps, Vec::new());

        Ok(Self {
            last_src_w: src_w,
            last_src_h: src_h,
            max_w_cap,
            enc_w: actual_w,
            enc_h: actual_h,
            fps: actual_fps,
            bitrate_bps: safe_br,
            pts_100ns: 0,
            frame_count: 0,
            nv12_buf: vec![0u8; (actual_w as usize) * (actual_h as usize) * 3 / 2],
            sps_pps_header: sps_pps,
            #[cfg(windows)]
            mft: Some(mft),
        })
    }

    pub fn update_max_width(&mut self, next_max_w: u32) {
        let clamped = next_max_w.clamp(1280, 3840);
        if clamped == self.max_w_cap {
            return;
        }
        self.max_w_cap = clamped;
        #[cfg(windows)]
        unsafe {
            let cap_h = if clamped >= 3840 {
                2160
            } else if clamped >= 2560 {
                1600
            } else {
                1200
            };
            let (want_w, want_h) = fit_encoder_dims_capped(self.last_src_w, self.last_src_h, clamped, cap_h);
            if let Ok((new_mft, aw, ah, afps, seq_hdr)) =
                create_encoder_mft_with_fallbacks(want_w, want_h, self.fps, self.bitrate_bps)
            {
                self.mft = Some(new_mft);
                self.enc_w = aw;
                self.enc_h = ah;
                self.fps = afps;
                self.sps_pps_header = seq_hdr;
                self.nv12_buf.resize((aw as usize) * (ah as usize) * 3 / 2, 0);
                self.force_keyframe();
            }
        }
    }

    pub fn force_keyframe(&mut self) {
        #[cfg(windows)]
        if let Some(ref mft) = self.mft {
            unsafe {
                if let Ok(codec) = mft.cast::<ICodecAPI>() {
                    let v1 = VARIANT::from(1u32);
                    let _ = codec.SetValue(&CODECAPI_FORCE_IDR, &v1);
                }
                if let Ok(attrs) = mft.GetAttributes() {
                    let _ = attrs.SetUINT32(&CODECAPI_FORCE_IDR, 1);
                }
            }
        }
    }

    pub fn update_bitrate_mbps(&mut self, mbps: u32) {
        let next_bps = cap_sensible_bitrate_bps(self.enc_w, self.enc_h, mbps);
        if next_bps == self.bitrate_bps {
            return;
        }
        self.bitrate_bps = next_bps;
        #[cfg(windows)]
        unsafe {
            let cap_h = if self.max_w_cap >= 3840 {
                2160
            } else if self.max_w_cap >= 2560 {
                1600
            } else {
                1200
            };
            let (want_w, want_h) =
                fit_encoder_dims_capped(self.last_src_w, self.last_src_h, self.max_w_cap, cap_h);
            if let Ok((new_mft, aw, ah, afps, seq_hdr)) =
                create_encoder_mft_with_fallbacks(want_w, want_h, self.fps, self.bitrate_bps)
            {
                self.mft = Some(new_mft);
                self.enc_w = aw;
                self.enc_h = ah;
                self.fps = afps;
                self.sps_pps_header = seq_hdr;
                self.nv12_buf.resize((aw as usize) * (ah as usize) * 3 / 2, 0);
                self.force_keyframe();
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
        if src_w != self.last_src_w || src_h != self.last_src_h {
            self.last_src_w = src_w;
            self.last_src_h = src_h;
            let cap_h = if self.max_w_cap >= 3840 {
                2160
            } else if self.max_w_cap >= 2560 {
                1600
            } else {
                1200
            };
            let (want_w, want_h) =
                fit_encoder_dims_capped(src_w, src_h, self.max_w_cap, cap_h);
            #[cfg(windows)]
            unsafe {
                if let Ok((new_mft, aw, ah, afps, seq_hdr)) =
                    create_encoder_mft_with_fallbacks(want_w, want_h, self.fps, self.bitrate_bps)
                {
                    self.mft = Some(new_mft);
                    self.enc_w = aw;
                    self.enc_h = ah;
                    self.fps = afps;
                    self.sps_pps_header = seq_hdr;
                    self.nv12_buf.resize((aw as usize) * (ah as usize) * 3 / 2, 0);
                }
            }
        }

        // Force periodic IDR during initial 90 frames (frames 0, 15, 45) so receiver locks on immediately
        if self.frame_count == 0 || self.frame_count == 15 || self.frame_count == 45 {
            self.force_keyframe();
        }
        self.frame_count += 1;

        bgra_to_nv12_scaled(
            bgra,
            src_stride,
            src_w as usize,
            src_h as usize,
            self.enc_w as usize,
            self.enc_h as usize,
            &mut self.nv12_buf,
        );

        #[cfg(windows)]
        {
            let mft = self.mft.as_ref()?.clone();
            let dur_100ns = (10_000_000 / self.fps.max(1)) as i64;
            let pts = self.pts_100ns;
            self.pts_100ns = self.pts_100ns.wrapping_add(dur_100ns);
            unsafe {
                let sample = create_mf_sample_from_bytes(&self.nv12_buf, pts, dur_100ns).ok()?;
                if mft.ProcessInput(0, &sample, 0).is_err() {
                    // Drain any pending STREAM_CHANGE or queued output, then retry ProcessInput once
                    let mut dummy = Vec::new();
                    drain_mft_outputs(
                        &mft,
                        (self.enc_w * self.enc_h) as usize,
                        &mut self.sps_pps_header,
                        &mut |bytes| dummy.extend_from_slice(bytes),
                    );
                    if mft.ProcessInput(0, &sample, 0).is_err() {
                        return None;
                    }
                }
                let mut raw_out = Vec::new();
                drain_mft_outputs(
                    &mft,
                    (self.enc_w * self.enc_h) as usize,
                    &mut self.sps_pps_header,
                    &mut |bytes| {
                        raw_out.extend_from_slice(bytes);
                    },
                );
                if raw_out.is_empty() {
                    return None;
                }

                let (has_sps, has_idr) = scan_nal_flags(&raw_out);
                if has_sps && self.sps_pps_header.is_empty() {
                    self.sps_pps_header = extract_sps_pps_nals(&raw_out);
                }

                let is_key = has_idr || has_sps;
                if is_key && !has_sps && !self.sps_pps_header.is_empty() {
                    let mut full = Vec::with_capacity(self.sps_pps_header.len() + raw_out.len());
                    full.extend_from_slice(&self.sps_pps_header);
                    full.extend_from_slice(&raw_out);
                    Some((full, true))
                } else {
                    Some((raw_out, is_key))
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (self.pts_100ns, self.bitrate_bps);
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
            // Append H.264 Access Unit Delimiter (`00 00 00 01 09 F0`) so CMSH264DecoderMFT
            // flushes the current frame immediately on ProcessOutput with 0-frame delay!
            let mut au_buf = Vec::with_capacity(annex_b.len() + 6);
            au_buf.extend_from_slice(annex_b);
            au_buf.extend_from_slice(&[0x00, 0x00, 0x00, 0x01, 0x09, 0xF0]);

            let sample = create_mf_sample_from_bytes(&au_buf, 0, 166_666).ok()?;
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
                    let sz = (info.cbSize as usize)
                        .max(self.stride * self.height * 2)
                        .max(16_588_800);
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

fn cap_sensible_bitrate_bps(w: u32, h: u32, bitrate_mbps: u32) -> u32 {
    let pixels = (w as u64) * (h as u64);
    let max_mbps = if pixels >= 3840 * 2000 {
        65
    } else if pixels >= 2400 * 1300 {
        32
    } else {
        22
    };
    bitrate_mbps.clamp(8, max_mbps) * 1_000_000
}

#[cfg(windows)]
unsafe fn apply_low_latency_codec_props(mft: &IMFTransform, fps: u32, is_encoder: bool) {
    let gop_frames = fps.max(15).saturating_mul(10);
    if let Ok(codec) = mft.cast::<ICodecAPI>() {
        let vt_true = VARIANT::from(true);
        if codec.SetValue(&CODECAPI_LOW_LATENCY, &vt_true).is_err() {
            let vt_one = VARIANT::from(1u32);
            let _ = codec.SetValue(&CODECAPI_LOW_LATENCY, &vt_one);
        }
        if is_encoder {
            let vt_zero = VARIANT::from(0u32);
            let _ = codec.SetValue(&CODECAPI_BPICTURE_COUNT, &vt_zero);
            let vt_gop = VARIANT::from(gop_frames);
            let _ = codec.SetValue(&CODECAPI_GOP_SIZE, &vt_gop);
        }
    }
    if let Ok(attrs) = mft.GetAttributes() {
        let _ = attrs.SetUINT32(&CODECAPI_LOW_LATENCY, 1);
        if is_encoder {
            let _ = attrs.SetUINT32(&CODECAPI_BPICTURE_COUNT, 0);
            let _ = attrs.SetUINT32(&CODECAPI_GOP_SIZE, gop_frames);
        }
    }
}

#[cfg(windows)]
unsafe fn create_encoder_mft_with_fallbacks(
    w: u32,
    h: u32,
    fps: u32,
    bitrate_bps: u32,
) -> Result<(IMFTransform, u32, u32, u32, Vec<u8>), String> {
    let (qhd_w, qhd_h) = fit_2k_dims(w, h);
    let (fhd_w, fhd_h) = fit_1080p_dims(w, h);
    let candidates = [
        (w, h, fps.min(60), bitrate_bps, 100u32, 52u32),          // Native up to 4K High Profile Level 5.2
        (w, h, fps.min(60), bitrate_bps, 66u32, 52u32),           // Native up to 4K Baseline Level 5.2
        (qhd_w, qhd_h, fps.min(60), bitrate_bps, 100u32, 51u32),  // Auto 2K fallback High Profile Level 5.1
        (qhd_w, qhd_h, fps.min(60), bitrate_bps, 66u32, 51u32),   // Auto 2K fallback Baseline Level 5.1
        (fhd_w, fhd_h, fps, bitrate_bps, 100u32, 42u32),          // 1080p High Profile Level 4.2
        (fhd_w, fhd_h, fps, bitrate_bps, 66u32, 42u32),           // 1080p Baseline Level 4.2
        (fhd_w, fhd_h, 30, bitrate_bps.min(25_000_000), 66u32, 40u32),
        (1280, 720, 30, 15_000_000, 66u32, 31u32),
    ];
    let mut last_err = String::new();
    for &(cw, ch, cfps, cbr, prof, lvl) in &candidates {
        match try_create_encoder_mft(cw, ch, cfps, cbr, prof, lvl) {
            Ok((mft, seq)) => return Ok((mft, cw, ch, cfps, seq)),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

#[cfg(windows)]
unsafe fn try_create_encoder_mft(
    w: u32,
    h: u32,
    fps: u32,
    bitrate_bps: u32,
    profile_idc: u32,
    level_idc: u32,
) -> Result<(IMFTransform, Vec<u8>), String> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    MFStartup(MF_API_VERSION_CONST, 1).map_err(|e| format!("MFStartup failed: {}", e))?;

    let mft: IMFTransform = CoCreateInstance(&CLSID_CMS_H264_ENCODER, None, CLSCTX_INPROC_SERVER)
        .map_err(|e| format!("H264 encoder MFT failed: {}", e))?;

    apply_low_latency_codec_props(&mft, fps, true);

    let out_mt: IMFMediaType = MFCreateMediaType().map_err(|e| e.to_string())?;
    out_mt
        .SetGUID(&MF_MT_MAJOR_TYPE, &GUID_MEDIA_TYPE_VIDEO)
        .map_err(|e| e.to_string())?;
    out_mt
        .SetGUID(&MF_MT_SUBTYPE, &GUID_VIDEO_FORMAT_H264)
        .map_err(|e| e.to_string())?;
    out_mt
        .SetUINT32(&MF_MT_AVG_BITRATE, bitrate_bps)
        .map_err(|e| e.to_string())?;
    out_mt
        .SetUINT32(&MF_MT_INTERLACE_MODE, 2)
        .map_err(|e| e.to_string())?;
    out_mt
        .SetUINT32(&MF_MT_MPEG2_PROFILE, profile_idc)
        .map_err(|e| e.to_string())?;
    let _ = out_mt.SetUINT32(&MF_MT_MPEG2_LEVEL, level_idc);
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
    in_mt
        .SetGUID(&MF_MT_MAJOR_TYPE, &GUID_MEDIA_TYPE_VIDEO)
        .map_err(|e| e.to_string())?;
    in_mt
        .SetGUID(&MF_MT_SUBTYPE, &GUID_VIDEO_FORMAT_NV12)
        .map_err(|e| e.to_string())?;
    in_mt
        .SetUINT32(&MF_MT_INTERLACE_MODE, 2)
        .map_err(|e| e.to_string())?;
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

    // Extract Annex-B SPS+PPS sequence header added by CMSH264EncoderMFT
    let mut seq_header = Vec::new();
    if let Ok(cur_out) = mft.GetOutputCurrentType(0) {
        if let Ok(sz) = cur_out.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) {
            if sz > 0 && sz < 4096 {
                let mut tmp = vec![0u8; sz as usize];
                if cur_out
                    .GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut tmp, None)
                    .is_ok()
                {
                    let parsed = extract_sps_pps_nals(&tmp);
                    if !parsed.is_empty() {
                        seq_header = parsed;
                    }
                }
            }
        }
    }

    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
    Ok((mft, seq_header))
}

#[cfg(windows)]
unsafe fn create_decoder_mft() -> Result<IMFTransform, String> {
    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    MFStartup(MF_API_VERSION_CONST, 1).map_err(|e| format!("MFStartup failed: {}", e))?;

    let mft: IMFTransform = CoCreateInstance(&CLSID_CMS_H264_DECODER, None, CLSCTX_INPROC_SERVER)
        .map_err(|e| format!("H264 decoder MFT failed: {}", e))?;

    apply_low_latency_codec_props(&mft, 60, false);

    let in_mt: IMFMediaType = MFCreateMediaType().map_err(|e| e.to_string())?;
    in_mt
        .SetGUID(&MF_MT_MAJOR_TYPE, &GUID_MEDIA_TYPE_VIDEO)
        .map_err(|e| e.to_string())?;
    in_mt
        .SetGUID(&MF_MT_SUBTYPE, &GUID_VIDEO_FORMAT_H264)
        .map_err(|e| e.to_string())?;
    in_mt
        .SetUINT32(&MF_MT_INTERLACE_MODE, 2)
        .map_err(|e| e.to_string())?;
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
    seq_header_out: &mut Vec<u8>,
    on_chunk: &mut F,
) {
    for _ in 0..8 {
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
            create_empty_mf_sample((info.cbSize as usize).max(fallback_size).max(524_288)).ok()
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
            Err(err) => {
                if err.code().0 == MF_E_TRANSFORM_STREAM_CHANGE_HR {
                    // CMSH264EncoderMFT signals STREAM_CHANGE on first frame after generating SPS/PPS!
                    if let Ok(new_mt) = mft.GetOutputAvailableType(0, 0) {
                        let _ = mft.SetOutputType(0, &new_mt, 0);
                        if let Ok(sz) = new_mt.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) {
                            if sz > 0 && sz < 4096 {
                                let mut hdr = vec![0u8; sz as usize];
                                if new_mt
                                    .GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut hdr, None)
                                    .is_ok()
                                {
                                    let parsed = extract_sps_pps_nals(&hdr);
                                    if !parsed.is_empty() {
                                        *seq_header_out = parsed;
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
                break;
            }
        }
    }
}

pub fn scan_nal_flags(annex_b: &[u8]) -> (bool, bool) {
    let mut has_sps = false;
    let mut has_idr = false;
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
                if nal_type == 7 {
                    has_sps = true;
                } else if nal_type == 5 {
                    has_idr = true;
                }
                i = ni + 1;
                continue;
            }
        }
        i += 1;
    }
    (has_sps, has_idr)
}

pub fn extract_sps_pps_nals(annex_b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let len = annex_b.len();
    let mut starts: Vec<usize> = Vec::new();
    let mut i = 0usize;
    while i + 3 < len {
        if annex_b[i] == 0 && annex_b[i + 1] == 0 {
            if annex_b[i + 2] == 1 {
                starts.push(i);
                i += 3;
                continue;
            } else if i + 3 < len && annex_b[i + 2] == 0 && annex_b[i + 3] == 1 {
                starts.push(i);
                i += 4;
                continue;
            }
        }
        i += 1;
    }
    for idx in 0..starts.len() {
        let st = starts[idx];
        let en = if idx + 1 < starts.len() {
            starts[idx + 1]
        } else {
            len
        };
        let hdr_off = if st + 3 < len && annex_b[st + 2] == 1 {
            st + 3
        } else {
            st + 4
        };
        if hdr_off < en {
            let nal_t = annex_b[hdr_off] & 0x1F;
            if nal_t == 7 || nal_t == 8 {
                out.extend_from_slice(&annex_b[st..en]);
            }
        }
    }
    out
}

/// Fast single-pass BGRA -> NV12 converter supporting both 1:1 and 2K/4K -> 1080p proportional scaling
pub fn bgra_to_nv12_scaled(
    bgra: &[u8],
    src_stride: usize,
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
    nv12: &mut [u8],
) {
    let y_plane_len = dst_w * dst_h;
    if nv12.len() < y_plane_len * 3 / 2 || src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return;
    }
    let (y_plane, uv_plane) = nv12.split_at_mut(y_plane_len);

    for d_row in (0..dst_h).step_by(2) {
        let s_r0 = ((d_row * src_h) / dst_h).min(src_h - 1);
        let s_r1 = (((d_row + 1) * src_h) / dst_h).min(src_h - 1);
        let r0_off = s_r0 * src_stride;
        let r1_off = s_r1 * src_stride;
        if r0_off + src_w * 4 > bgra.len() || r1_off + src_w * 4 > bgra.len() {
            break;
        }
        let y0_off = d_row * dst_w;
        let y1_off = (d_row + 1) * dst_w;
        let uv_off = (d_row / 2) * dst_w;

        for d_col in (0..dst_w).step_by(2) {
            let s_c0 = ((d_col * src_w) / dst_w).min(src_w - 1);
            let s_c1 = (((d_col + 1) * src_w) / dst_w).min(src_w - 1);

            let p00 = r0_off + s_c0 * 4;
            let p01 = r0_off + s_c1 * 4;
            let p10 = r1_off + s_c0 * 4;
            let p11 = r1_off + s_c1 * 4;

            let (b00, g00, r00) = (bgra[p00] as i32, bgra[p00 + 1] as i32, bgra[p00 + 2] as i32);
            let (b01, g01, r01) = (bgra[p01] as i32, bgra[p01 + 1] as i32, bgra[p01 + 2] as i32);
            let (b10, g10, r10) = (bgra[p10] as i32, bgra[p10 + 1] as i32, bgra[p10 + 2] as i32);
            let (b11, g11, r11) = (bgra[p11] as i32, bgra[p11 + 1] as i32, bgra[p11 + 2] as i32);

            y_plane[y0_off + d_col] =
                (((66 * r00 + 129 * g00 + 25 * b00 + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[y0_off + d_col + 1] =
                (((66 * r01 + 129 * g01 + 25 * b01 + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[y1_off + d_col] =
                (((66 * r10 + 129 * g10 + 25 * b10 + 128) >> 8) + 16).clamp(16, 235) as u8;
            y_plane[y1_off + d_col + 1] =
                (((66 * r11 + 129 * g11 + 25 * b11 + 128) >> 8) + 16).clamp(16, 235) as u8;

            let r_avg = (r00 + r01 + r10 + r11 + 2) >> 2;
            let g_avg = (g00 + g01 + g10 + g11 + 2) >> 2;
            let b_avg = (b00 + b01 + b10 + b11 + 2) >> 2;

            uv_plane[uv_off + d_col] =
                (((-38 * r_avg - 74 * g_avg + 112 * b_avg + 128) >> 8) + 128).clamp(16, 240) as u8;
            uv_plane[uv_off + d_col + 1] =
                (((112 * r_avg - 94 * g_avg - 18 * b_avg + 128) >> 8) + 128).clamp(16, 240) as u8;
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
