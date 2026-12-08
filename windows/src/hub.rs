use crate::audio_wasapi::{WasapiLoopbackCapture, WasapiPcmPlayer};
use crate::capture_wgc::{enumerate_monitors, WgcMonitorCapturer};
use crate::config::{
    fnv1a_hash32, hmac_sign_hex, hmac_verify_hex, now_ms, random_hex, ConfigStore, MonitorInfo,
    StackMember, TrustedPeer,
};
use crate::files::{
    list_local_directory, parse_query_map, percent_encode, resolve_safe_local_path,
    unique_destination_path, user_root_dir, RemoteFileEntry, TransferProgress,
};
use crate::h264_mf::{DecodedRgbaFrame, MfH264Decoder, MfH264Encoder};
use crate::input_win32;
use crate::media_udp::{MediaDatagramSocket, MediaIncomingEvent};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PeerSnapshot {
    pub device_id: String,
    pub device_name: String,
    pub platform: String,
    pub ip: String,
    pub ctrl_port: u16,
    pub media_port: u16,
    pub is_display_host: bool,
    pub require_pin: bool,
    pub ai_control_enabled: bool,
    pub monitors: Vec<MonitorInfo>,
    pub monitor_stacks: HashMap<String, Vec<StackMember>>,
    pub last_seen_ms: u64,
}

pub struct PeerConnHandle {
    pub peer_id: Mutex<String>,
    pub remote_ip: String,
    pub authenticated: AtomicBool,
    drop_until_keyframe: AtomicBool,
    writer: Arc<Mutex<TcpStream>>,
    media_tx: std::sync::mpsc::SyncSender<Vec<u8>>,
}

fn configure_tcp_media_buffers(stream: &TcpStream) {
    let _ = stream.set_nodelay(true);
    #[cfg(windows)]
    unsafe {
        use std::os::windows::io::AsRawSocket;
        use windows::Win32::Networking::WinSock::{
            setsockopt, SOCKET, SOL_SOCKET, SO_RCVBUF, SO_SNDBUF,
        };
        let raw = SOCKET(stream.as_raw_socket() as usize);
        let snd_sz: i32 = 384 * 1024;
        let rcv_sz: i32 = 2 * 1024 * 1024;
        let snd_bytes = std::slice::from_raw_parts(&snd_sz as *const i32 as *const u8, 4);
        let rcv_bytes = std::slice::from_raw_parts(&rcv_sz as *const i32 as *const u8, 4);
        let _ = setsockopt(raw, SOL_SOCKET, SO_SNDBUF, Some(snd_bytes));
        let _ = setsockopt(raw, SOL_SOCKET, SO_RCVBUF, Some(rcv_bytes));
    }
}

impl PeerConnHandle {
    pub fn new(peer_id: String, remote_ip: String, writer_stream: TcpStream) -> Arc<Self> {
        configure_tcp_media_buffers(&writer_stream);
        let writer = Arc::new(Mutex::new(writer_stream));
        let (tx, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(2);
        let w_bg = writer.clone();
        let _ = thread::Builder::new()
            .name("og-ctrl-media".into())
            .spawn(move || {
                while let Ok(pkt) = rx.recv() {
                    if let Ok(mut w) = w_bg.lock() {
                        if w.write_all(&pkt).is_err() {
                            break;
                        }
                    }
                }
            });

        Arc::new(Self {
            peer_id: Mutex::new(peer_id),
            remote_ip,
            authenticated: AtomicBool::new(false),
            drop_until_keyframe: AtomicBool::new(false),
            writer,
            media_tx: tx,
        })
    }

    pub fn send_json(&self, val: &Value) {
        let Ok(mut s) = serde_json::to_vec(val) else {
            return;
        };
        s.push(b'\n');
        if let Ok(mut w) = self.writer.lock() {
            let _ = w.write_all(&s);
            let _ = w.flush();
        }
    }

    pub fn send_video_frame(&self, session_hash: u32, annex_b: &[u8], is_keyframe: bool) -> bool {
        if annex_b.is_empty() || annex_b.len() > 8_000_000 {
            return true;
        }
        if !is_keyframe && self.drop_until_keyframe.load(Ordering::Relaxed) {
            return false;
        }
        let mut pkt = Vec::with_capacity(12 + annex_b.len());
        pkt.push(0x01);
        pkt.push(0x4F);
        pkt.push(0x01);
        pkt.push(if is_keyframe { 0x01 } else { 0x00 });
        pkt.extend_from_slice(&session_hash.to_le_bytes());
        pkt.extend_from_slice(&(annex_b.len() as u32).to_le_bytes());
        pkt.extend_from_slice(annex_b);
        match self.media_tx.try_send(pkt) {
            Ok(()) => {
                if is_keyframe {
                    self.drop_until_keyframe.store(false, Ordering::Relaxed);
                }
                true
            }
            Err(_) => {
                self.drop_until_keyframe.store(true, Ordering::Relaxed);
                false
            }
        }
    }

    pub fn send_audio_packet(
        &self,
        session_hash: u32,
        pcm_i16_le: &[u8],
        stereo_frames: usize,
        sample_rate: u32,
    ) {
        let byte_len = stereo_frames * 4;
        if stereo_frames == 0 || stereo_frames > 2048 || pcm_i16_le.len() < byte_len {
            return;
        }
        let payload_len = (4 + byte_len) as u32;
        let sr_div = (sample_rate / 100).max(80) as u16;
        let fr_u16 = stereo_frames as u16;

        let mut pkt = Vec::with_capacity(16 + byte_len);
        pkt.push(0x01);
        pkt.push(0x4F);
        pkt.push(0x02);
        pkt.push(0x02);
        pkt.extend_from_slice(&session_hash.to_le_bytes());
        pkt.extend_from_slice(&payload_len.to_le_bytes());
        pkt.extend_from_slice(&sr_div.to_le_bytes());
        pkt.extend_from_slice(&fr_u16.to_le_bytes());
        pkt.extend_from_slice(&pcm_i16_le[..byte_len]);
        let _ = self.media_tx.try_send(pkt);
    }

    pub fn send_pointer_move(&self, session_hash: u32, is_virtual: bool, nx: f64, ny: f64) {
        let cx = (nx.clamp(0.0, 1.0) * 65535.0) as u16;
        let cy = (ny.clamp(0.0, 1.0) * 65535.0) as u16;
        let mut pkt = [0u8; 16];
        pkt[0] = 0x01;
        pkt[1] = 0x4F;
        pkt[2] = 0x03;
        pkt[3] = if is_virtual { 0x01 } else { 0x00 };
        pkt[4..8].copy_from_slice(&session_hash.to_le_bytes());
        pkt[8..12].copy_from_slice(&4u32.to_le_bytes());
        pkt[12..14].copy_from_slice(&cx.to_le_bytes());
        pkt[14..16].copy_from_slice(&cy.to_le_bytes());
        if let Ok(mut w) = self.writer.lock() {
            let _ = w.write_all(&pkt);
        }
    }
}

pub struct HubEngine {
    pub config: Arc<ConfigStore>,
    pub media_udp: RwLock<Option<Arc<MediaDatagramSocket>>>,
    pub ctrl_port: AtomicU32,
    pub lan_ips: RwLock<Vec<String>>,
    pub monitors: RwLock<Vec<MonitorInfo>>,
    pub peers: RwLock<HashMap<String, PeerSnapshot>>,
    pub connections: RwLock<HashMap<String, Arc<PeerConnHandle>>>,

    // Host Stage LIFO Stack
    pub local_stacks: RwLock<HashMap<String, Vec<StackMember>>>,
    pub stack_session_hashes: RwLock<HashMap<String, u32>>,
    pub stage_session_hash: AtomicU32,
    pub stage_fill_screen: AtomicBool,
    pub stage_peeked: AtomicBool,
    pub stage_owner_peer: RwLock<Option<String>>,
    pub stage_monitor_id: RwLock<Option<String>>,
    pub stage_latest_frame: Mutex<Option<DecodedRgbaFrame>>,
    pub stage_last_idr: Mutex<Option<Vec<u8>>>,
    pub stage_h264_sub: Mutex<Option<std::sync::mpsc::SyncSender<(bool, Vec<u8>)>>>,
    pub stage_wait_idr: AtomicBool,
    stage_last_idr_req_ms: AtomicU64,
    stage_decoder: Mutex<Option<MfH264Decoder>>,

    // Outbound Client Cast (Mirror to another Host)
    pub extend_status: RwLock<String>, // "idle" | "connecting" | "active" | "parked"
    pub extend_host_id: RwLock<Option<String>>,
    pub extend_monitor_id: RwLock<Option<String>>,
    pub extend_host_peeked: AtomicBool,
    pub outbound_extend_hash: AtomicU32,
    pub outbound_extend_dest: RwLock<Option<SocketAddr>>,
    pub outbound_extend_conn: RwLock<Option<Arc<PeerConnHandle>>>,
    outbound_capture: Mutex<Option<WgcMonitorCapturer>>,
    outbound_force_idr: Arc<AtomicBool>,
    pub outbound_max_width: Arc<AtomicU32>,

    // Inbound Remote Control (Being Controlled — WGC Cursor-Free!)
    pub inbound_remote_hash: AtomicU32,
    pub inbound_remote_monitor: RwLock<String>,
    pub inbound_remote_dest: RwLock<Option<SocketAddr>>,
    pub inbound_remote_conn: RwLock<Option<Arc<PeerConnHandle>>>,
    inbound_capture: Mutex<Option<WgcMonitorCapturer>>,
    inbound_force_idr: Arc<AtomicBool>,
    inbound_bitrate_mbps: Arc<AtomicU32>,
    pub inbound_max_width: Arc<AtomicU32>,
    inbound_audio: Mutex<Option<WasapiLoopbackCapture>>,

    // Outbound Remote Control (Controlling another Mac/PC)
    pub remote_target: RwLock<Option<PeerSnapshot>>,
    pub remote_session_id: RwLock<Option<String>>,
    pub remote_monitor_id: RwLock<Option<String>>,
    pub remote_session_hash: AtomicU32,
    pub remote_cursor_shape: RwLock<String>,
    pub remote_latest_frame: Mutex<Option<DecodedRgbaFrame>>,
    pub remote_last_idr: Mutex<Option<Vec<u8>>>,
    pub remote_h264_sub: Mutex<Option<std::sync::mpsc::SyncSender<(bool, Vec<u8>)>>>,
    pub remote_wait_idr: AtomicBool,
    remote_last_idr_req_ms: AtomicU64,
    remote_decoder: Mutex<Option<MfH264Decoder>>,
    pub audio_player: Mutex<WasapiPcmPlayer>,

    // Live Telemetry & UI Notifications
    pub rx_bytes_accum: AtomicU64,
    pub rx_frames_accum: AtomicU32,
    pub live_fps: AtomicU32,
    pub live_kbps: AtomicU32,
    pub tx_bytes_accum: AtomicU64,
    pub tx_frames_accum: AtomicU32,
    pub tx_live_fps: AtomicU32,
    pub tx_live_kbps: AtomicU32,
    pub remote_dir_entries: RwLock<Vec<RemoteFileEntry>>,
    pub remote_dir_loading: AtomicBool,
    pub transfer_hud: RwLock<Option<TransferProgress>>,
    pub toast_msg: RwLock<Option<(String, u64)>>,
    pub pending_pin_peer: RwLock<Option<(PeerSnapshot, String)>>, // (peer, action: "extend"|"remote")
    pub pin_error_code: RwLock<Option<String>>,
    pair_waiters: Mutex<HashMap<String, std::sync::mpsc::Sender<(bool, Option<String>, Option<String>)>>>,

    pub clamshell_awake_active: AtomicBool,
    lid_override_state: Mutex<bool>,
    pub self_update_state: RwLock<String>,
    pub self_update_pct: AtomicU32,
    last_clip_seq: AtomicU32,
    last_synced_clip: Mutex<String>,
    running: AtomicBool,
}

impl HubEngine {
    pub fn new(config: Arc<ConfigStore>) -> Arc<Self> {
        let init_vol = config.read().display.display_volume;
        Arc::new(Self {
            config,
            media_udp: RwLock::new(None),
            ctrl_port: AtomicU32::new(42890),
            lan_ips: RwLock::new(Vec::new()),
            monitors: RwLock::new(Vec::new()),
            peers: RwLock::new(HashMap::new()),
            connections: RwLock::new(HashMap::new()),
            local_stacks: RwLock::new(HashMap::new()),
            stack_session_hashes: RwLock::new(HashMap::new()),
            stage_session_hash: AtomicU32::new(0),
            stage_fill_screen: AtomicBool::new(true),
            stage_peeked: AtomicBool::new(false),
            stage_owner_peer: RwLock::new(None),
            stage_monitor_id: RwLock::new(None),
            stage_latest_frame: Mutex::new(None),
            stage_last_idr: Mutex::new(None),
            stage_h264_sub: Mutex::new(None),
            stage_wait_idr: AtomicBool::new(true),
            stage_last_idr_req_ms: AtomicU64::new(0),
            stage_decoder: Mutex::new(None),
            extend_status: RwLock::new("idle".into()),
            extend_host_id: RwLock::new(None),
            extend_monitor_id: RwLock::new(None),
            extend_host_peeked: AtomicBool::new(false),
            outbound_extend_hash: AtomicU32::new(0),
            outbound_extend_dest: RwLock::new(None),
            outbound_extend_conn: RwLock::new(None),
            outbound_capture: Mutex::new(None),
            outbound_force_idr: Arc::new(AtomicBool::new(false)),
            outbound_max_width: Arc::new(AtomicU32::new(3840)),
            inbound_remote_hash: AtomicU32::new(0),
            inbound_remote_monitor: RwLock::new("1".into()),
            inbound_remote_dest: RwLock::new(None),
            inbound_remote_conn: RwLock::new(None),
            inbound_capture: Mutex::new(None),
            inbound_force_idr: Arc::new(AtomicBool::new(false)),
            inbound_bitrate_mbps: Arc::new(AtomicU32::new(60)),
            inbound_max_width: Arc::new(AtomicU32::new(3840)),
            inbound_audio: Mutex::new(None),
            remote_target: RwLock::new(None),
            remote_session_id: RwLock::new(None),
            remote_monitor_id: RwLock::new(None),
            remote_session_hash: AtomicU32::new(0),
            remote_cursor_shape: RwLock::new("default".into()),
            remote_latest_frame: Mutex::new(None),
            remote_last_idr: Mutex::new(None),
            remote_h264_sub: Mutex::new(None),
            remote_wait_idr: AtomicBool::new(true),
            remote_last_idr_req_ms: AtomicU64::new(0),
            remote_decoder: Mutex::new(None),
            audio_player: {
                let p = WasapiPcmPlayer::start();
                p.set_volume_percent(init_vol);
                Mutex::new(p)
            },
            rx_bytes_accum: AtomicU64::new(0),
            rx_frames_accum: AtomicU32::new(0),
            live_fps: AtomicU32::new(0),
            live_kbps: AtomicU32::new(0),
            tx_bytes_accum: AtomicU64::new(0),
            tx_frames_accum: AtomicU32::new(0),
            tx_live_fps: AtomicU32::new(0),
            tx_live_kbps: AtomicU32::new(0),
            remote_dir_entries: RwLock::new(Vec::new()),
            remote_dir_loading: AtomicBool::new(false),
            transfer_hud: RwLock::new(None),
            toast_msg: RwLock::new(None),
            pending_pin_peer: RwLock::new(None),
            pin_error_code: RwLock::new(None),
            pair_waiters: Mutex::new(HashMap::new()),
            clamshell_awake_active: AtomicBool::new(false),
            lid_override_state: Mutex::new(false),
            self_update_state: RwLock::new("idle".into()),
            self_update_pct: AtomicU32::new(0),
            last_clip_seq: AtomicU32::new(input_win32::get_clipboard_seq_num()),
            last_synced_clip: Mutex::new(String::new()),
            running: AtomicBool::new(false),
        })
    }

    pub fn start(self: &Arc<Self>, ctrl_port: u16, media_port: u16, enable_discovery: bool) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some([ac, dc]) = self.config.read().saved_lid_action {
            let _ = input_win32::write_lid_close_action(ac, dc);
            self.config.update(|c| c.saved_lid_action = None);
        }
        self.refresh_hardware();

        let eng_media = self.clone();
        if let Ok(udp) = MediaDatagramSocket::bind_and_start(media_port, move |ev| {
            eng_media.on_media_event(ev);
        }) {
            *self.media_udp.write().unwrap() = Some(udp);
        }

        let listener = TcpListener::bind(("0.0.0.0", ctrl_port))
            .or_else(|_| TcpListener::bind(("0.0.0.0", 0)))
            .expect("Failed to bind TCP control listener");
        let actual_ctrl = listener.local_addr().map(|a| a.port()).unwrap_or(ctrl_port);
        self.ctrl_port.store(actual_ctrl as u32, Ordering::SeqCst);

        let eng_accept = self.clone();
        let _ = thread::Builder::new()
            .name("og-ctrl-accept".into())
            .spawn(move || {
                for incoming in listener.incoming().flatten() {
                    if !eng_accept.running.load(Ordering::Relaxed) {
                        break;
                    }
                    let e = eng_accept.clone();
                    let _ = thread::spawn(move || e.handle_tcp_socket(incoming));
                }
            });

        if enable_discovery {
            let eng_disc = self.clone();
            let _ = thread::Builder::new()
                .name("og-discovery".into())
                .spawn(move || eng_disc.discovery_loop());
        }

        let eng_tick = self.clone();
        let _ = thread::Builder::new()
            .name("og-telemetry".into())
            .spawn(move || {
                while eng_tick.running.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_secs(1));
                    let frames = eng_tick.rx_frames_accum.swap(0, Ordering::Relaxed);
                    let bytes = eng_tick.rx_bytes_accum.swap(0, Ordering::Relaxed);
                    eng_tick.live_fps.store(frames, Ordering::Relaxed);
                    eng_tick
                        .live_kbps
                        .store(((bytes * 8) / 1000) as u32, Ordering::Relaxed);
                    let tx_f = eng_tick.tx_frames_accum.swap(0, Ordering::Relaxed);
                    let tx_b = eng_tick.tx_bytes_accum.swap(0, Ordering::Relaxed);
                    eng_tick.tx_live_fps.store(tx_f, Ordering::Relaxed);
                    eng_tick
                        .tx_live_kbps
                        .store(((tx_b * 8) / 1000) as u32, Ordering::Relaxed);
                    let cutoff = now_ms().saturating_sub(15_000);
                    eng_tick
                        .peers
                        .write()
                        .unwrap()
                        .retain(|_, p| p.last_seen_ms >= cutoff);
                    eng_tick.sync_power_state();
                    eng_tick.poll_and_sync_clipboard();
                }
                input_win32::set_prevent_display_sleep(false);
            });
    }

    pub fn has_active_session(&self) -> bool {
        self.stage_session_hash.load(Ordering::Relaxed) != 0
            || self.outbound_extend_hash.load(Ordering::Relaxed) != 0
            || self.inbound_remote_hash.load(Ordering::Relaxed) != 0
            || self.remote_session_hash.load(Ordering::Relaxed) != 0
    }

    pub fn poll_and_sync_clipboard(&self) {
        let cur_seq = input_win32::get_clipboard_seq_num();
        let prev_seq = self.last_clip_seq.swap(cur_seq, Ordering::Relaxed);
        if cur_seq == prev_seq || !self.config.read().remote_options.sync_clipboard {
            return;
        }

        let mut targets: Vec<String> = Vec::new();
        if self.stage_session_hash.load(Ordering::Relaxed) != 0 {
            if let Some(ref owner) = *self.stage_owner_peer.read().unwrap() {
                targets.push(owner.clone());
            }
        }
        if self.outbound_extend_hash.load(Ordering::Relaxed) != 0 {
            if let Some(ref hid) = *self.extend_host_id.read().unwrap() {
                if !targets.contains(hid) {
                    targets.push(hid.clone());
                }
            }
        }
        if self.remote_session_hash.load(Ordering::Relaxed) != 0 {
            if let Some(ref rem) = *self.remote_target.read().unwrap() {
                if !targets.contains(&rem.device_id) {
                    targets.push(rem.device_id.clone());
                }
            }
        }
        if self.inbound_remote_hash.load(Ordering::Relaxed) != 0 {
            if let Some(ref conn) = *self.inbound_remote_conn.read().unwrap() {
                let pid = conn.peer_id.lock().unwrap().clone();
                if !pid.is_empty() && !targets.contains(&pid) {
                    targets.push(pid);
                }
            }
        }
        if targets.is_empty() {
            return;
        }

        let Some(txt) = input_win32::read_clipboard_text() else {
            return;
        };
        if txt.is_empty() || txt.len() > 262_144 {
            return;
        }
        {
            let mut last = self.last_synced_clip.lock().unwrap();
            if *last == txt {
                return;
            }
            *last = txt.clone();
        }
        let payload = json!({"type": "clipboard_sync", "text": txt});
        for pid in targets {
            self.send_to_peer(&pid, &payload);
        }
    }

    pub fn set_stage_peeked(&self, peek: bool) {
        if self.stage_session_hash.load(Ordering::Relaxed) == 0 {
            return;
        }
        self.stage_peeked.store(peek, Ordering::SeqCst);
        if peek {
            if let Ok(player) = self.audio_player.lock() {
                player.set_muted(true);
            }
            crate::webview_host::post_window_cmd(crate::webview_host::WM_APP_STAGE_HIDE, 0);
        } else {
            if let Ok(player) = self.audio_player.lock() {
                player.set_muted(false);
            }
            let mon_num = self
                .stage_monitor_id
                .read()
                .unwrap()
                .as_deref()
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(1);
            crate::webview_host::post_window_cmd(crate::webview_host::WM_APP_STAGE_SHOW, mon_num);
        }
        if let Some(ref owner) = *self.stage_owner_peer.read().unwrap() {
            self.send_to_peer(owner, &json!({"type": "extend_peek_state", "peeked": peek}));
            if !peek {
                self.send_to_peer(owner, &json!({"type": "request_idr"}));
            }
        }
    }

    pub fn toggle_stage_peek(&self) {
        if self.stage_session_hash.load(Ordering::Relaxed) == 0 {
            return;
        }
        let next = !self.stage_peeked.load(Ordering::Relaxed);
        self.set_stage_peeked(next);
    }

    pub fn toggle_outbound_extend_peek(&self) {
        let Some(hid) = self.extend_host_id.read().unwrap().clone() else {
            return;
        };
        let next = !self.extend_host_peeked.load(Ordering::Relaxed);
        self.extend_host_peeked.store(next, Ordering::Relaxed);
        self.send_to_peer(&hid, &json!({"type": "extend_peek", "peek": next}));
        if !next {
            self.outbound_force_idr.store(true, Ordering::Relaxed);
        }
    }

    pub fn sync_power_state(&self) {
        let active = self.has_active_session() && self.running.load(Ordering::Relaxed);
        input_win32::set_prevent_display_sleep(active);

        let want_lid_awake = active && self.config.read().prevent_clamshell_sleep;
        let Ok(mut guard) = self.lid_override_state.lock() else {
            return;
        };

        if want_lid_awake && !*guard {
            if let Some((orig_ac, orig_dc)) = input_win32::read_lid_close_action() {
                if self.config.read().saved_lid_action.is_none() {
                    self.config
                        .update(|c| c.saved_lid_action = Some([orig_ac, orig_dc]));
                }
                if input_win32::write_lid_close_action(0, 0) {
                    *guard = true;
                    self.clamshell_awake_active.store(true, Ordering::Relaxed);
                }
            } else {
                *guard = true;
                self.clamshell_awake_active.store(true, Ordering::Relaxed);
            }
        } else if !want_lid_awake && (*guard || self.config.read().saved_lid_action.is_some()) {
            if let Some([orig_ac, orig_dc]) = self.config.read().saved_lid_action {
                let _ = input_win32::write_lid_close_action(orig_ac, orig_dc);
                self.config.update(|c| c.saved_lid_action = None);
            }
            *guard = false;
            self.clamshell_awake_active.store(false, Ordering::Relaxed);
        }
    }

    pub fn shutdown(&self) {
        self.running.store(false, Ordering::SeqCst);
        self.stop_remote_session();
        self.stop_extend_session(true);
        self.stop_inbound_remote();
        if let Some(ref udp) = *self.media_udp.read().unwrap() {
            udp.stop();
        }
        self.sync_power_state();
    }

    pub fn set_inbound_speaker_mute(&self, mute: bool) {
        if let Ok(guard) = self.inbound_audio.lock() {
            if let Some(ref cap) = *guard {
                cap.set_mute_speakers(mute);
            }
        }
    }

    pub fn show_toast(&self, text: String) {
        *self.toast_msg.write().unwrap() = Some((text, now_ms() + 2600));
    }

    pub fn refresh_hardware(&self) {
        let cfg = self.config.read();
        let mons = enumerate_monitors("Display");
        {
            let mut stacks = self.local_stacks.write().unwrap();
            for m in &mons {
                let entry = stacks.entry(m.id.clone()).or_default();
                if entry.is_empty() {
                    entry.push(StackMember {
                        device_id: cfg.device_id.clone(),
                        device_name: cfg.device_name.clone(),
                        platform: "win32".into(),
                        role: "host".into(),
                    });
                } else {
                    entry[0].device_name = cfg.device_name.clone();
                }
            }
        }
        *self.monitors.write().unwrap() = mons;
        *self.lan_ips.write().unwrap() = detect_local_ipv4s();
    }

    pub fn build_info_json(&self) -> Value {
        let cfg = self.config.read();
        let m_port = self
            .media_udp
            .read()
            .unwrap()
            .as_ref()
            .map(|u| u.bound_port())
            .unwrap_or(42891);
        json!({
            "magic": "ONEGLASS_V2",
            "deviceId": cfg.device_id,
            "deviceName": cfg.device_name,
            "platform": "win32",
            "ctrlPort": self.ctrl_port.load(Ordering::Relaxed),
            "mediaPort": m_port,
            "isDisplayHost": cfg.is_display_host,
            "requirePin": cfg.require_pin_pairing,
            "aiControlEnabled": cfg.allow_remote_ai_control,
            "monitors": *self.monitors.read().unwrap(),
            "monitorStacks": *self.local_stacks.read().unwrap(),
        })
    }

    fn request_peer_idr_throttled(&self, peer_id: &str, slot: &AtomicU64) {
        let now = now_ms();
        let prev = slot.load(Ordering::Relaxed);
        if now.saturating_sub(prev) >= 350 {
            slot.store(now, Ordering::Relaxed);
            self.send_to_peer(peer_id, &json!({"type": "request_idr"}));
        }
    }

    fn on_media_event(&self, ev: MediaIncomingEvent) {
        match ev {
            MediaIncomingEvent::VideoFrame {
                session_hash,
                mut annex_b,
                is_keyframe,
            } => {
                let rem_h = self.remote_session_hash.load(Ordering::Relaxed);
                let stg_h = self.stage_session_hash.load(Ordering::Relaxed);
                if session_hash != 0 && session_hash == rem_h {
                    self.rx_frames_accum.fetch_add(1, Ordering::Relaxed);
                    self.rx_bytes_accum
                        .fetch_add(annex_b.len() as u64, Ordering::Relaxed);
                    if is_keyframe {
                        *self.remote_last_idr.lock().unwrap() = Some(annex_b.clone());
                    }
                    let mut sub_guard = self.remote_h264_sub.lock().unwrap();
                    if let Some(ref tx) = *sub_guard {
                        if !is_keyframe && self.remote_wait_idr.load(Ordering::Relaxed) {
                            drop(sub_guard);
                            if let Some(ref peer) = *self.remote_target.read().unwrap() {
                                self.request_peer_idr_throttled(
                                    &peer.device_id,
                                    &self.remote_last_idr_req_ms,
                                );
                            }
                            return;
                        }
                        match tx.try_send((is_keyframe, annex_b)) {
                            Ok(()) => {
                                if is_keyframe {
                                    self.remote_wait_idr.store(false, Ordering::Relaxed);
                                }
                                return;
                            }
                            Err(std::sync::mpsc::TrySendError::Full(_)) => {
                                self.remote_wait_idr.store(true, Ordering::Relaxed);
                                drop(sub_guard);
                                if let Some(ref peer) = *self.remote_target.read().unwrap() {
                                    self.request_peer_idr_throttled(
                                        &peer.device_id,
                                        &self.remote_last_idr_req_ms,
                                    );
                                }
                                return;
                            }
                            Err(std::sync::mpsc::TrySendError::Disconnected((_, recovered))) => {
                                annex_b = recovered;
                                *sub_guard = None;
                            }
                        }
                    }
                    drop(sub_guard);
                    let mut dec_guard = self.remote_decoder.lock().unwrap();
                    if dec_guard.is_none() {
                        *dec_guard = MfH264Decoder::new().ok();
                    }
                    if let Some(ref mut dec) = *dec_guard {
                        if let Some(rgb) = dec.decode_annex_b(&annex_b) {
                            *self.remote_latest_frame.lock().unwrap() = Some(rgb);
                        }
                    }
                } else if session_hash != 0 && session_hash == stg_h {
                    if is_keyframe {
                        *self.stage_last_idr.lock().unwrap() = Some(annex_b.clone());
                    }
                    let mut sub_guard = self.stage_h264_sub.lock().unwrap();
                    if let Some(ref tx) = *sub_guard {
                        if !is_keyframe && self.stage_wait_idr.load(Ordering::Relaxed) {
                            drop(sub_guard);
                            if let Some(ref owner) = *self.stage_owner_peer.read().unwrap() {
                                self.request_peer_idr_throttled(
                                    owner,
                                    &self.stage_last_idr_req_ms,
                                );
                            }
                            return;
                        }
                        match tx.try_send((is_keyframe, annex_b)) {
                            Ok(()) => {
                                if is_keyframe {
                                    self.stage_wait_idr.store(false, Ordering::Relaxed);
                                }
                                return;
                            }
                            Err(std::sync::mpsc::TrySendError::Full(_)) => {
                                self.stage_wait_idr.store(true, Ordering::Relaxed);
                                drop(sub_guard);
                                if let Some(ref owner) = *self.stage_owner_peer.read().unwrap() {
                                    self.request_peer_idr_throttled(
                                        owner,
                                        &self.stage_last_idr_req_ms,
                                    );
                                }
                                return;
                            }
                            Err(std::sync::mpsc::TrySendError::Disconnected((_, recovered))) => {
                                annex_b = recovered;
                                *sub_guard = None;
                            }
                        }
                    }
                    drop(sub_guard);
                    let mut dec_guard = self.stage_decoder.lock().unwrap();
                    if dec_guard.is_none() {
                        *dec_guard = MfH264Decoder::new().ok();
                    }
                    if let Some(ref mut dec) = *dec_guard {
                        if let Some(rgb) = dec.decode_annex_b(&annex_b) {
                            *self.stage_latest_frame.lock().unwrap() = Some(rgb);
                        }
                    }
                }
            }
            MediaIncomingEvent::NeedKeyframe { session_hash } => {
                if session_hash != 0 && session_hash == self.remote_session_hash.load(Ordering::Relaxed) {
                    if let Some(ref peer) = *self.remote_target.read().unwrap() {
                        self.send_to_peer(&peer.device_id, &json!({"type": "request_idr"}));
                    }
                } else if session_hash != 0
                    && session_hash == self.stage_session_hash.load(Ordering::Relaxed)
                {
                    if let Some(ref owner) = *self.stage_owner_peer.read().unwrap() {
                        self.send_to_peer(owner, &json!({"type": "request_idr"}));
                    }
                }
            }
            MediaIncomingEvent::AudioPcm {
                session_hash,
                pcm_bytes,
                sample_rate,
                ..
            } => {
                let rem_h = self.remote_session_hash.load(Ordering::Relaxed);
                let stg_h = self.stage_session_hash.load(Ordering::Relaxed);
                if session_hash != 0 && (session_hash == rem_h || session_hash == stg_h) {
                    if let Ok(player) = self.audio_player.lock() {
                        player.enqueue_stereo_i16(&pcm_bytes, sample_rate);
                    }
                }
            }
            MediaIncomingEvent::PointerMove {
                session_hash,
                nx,
                ny,
                ..
            } => {
                if session_hash != 0
                    && session_hash == self.inbound_remote_hash.load(Ordering::Relaxed)
                {
                    let mon_id = self.inbound_remote_monitor.read().unwrap().clone();
                    input_win32::inject_pointer_move(&mon_id, nx, ny);
                } else if session_hash != 0
                    && session_hash == self.outbound_extend_hash.load(Ordering::Relaxed)
                {
                    input_win32::inject_pointer_move("1", nx, ny);
                }
            }
        }
    }

    fn discovery_loop(self: &Arc<Self>) {
        let Ok(sock) = UdpSocket::bind(("0.0.0.0", 42899)).or_else(|_| UdpSocket::bind(("0.0.0.0", 0))) else {
            return;
        };
        let _ = sock.set_broadcast(true);
        let _ = sock.set_multicast_loop_v4(false);
        let _ = sock.join_multicast_v4(&Ipv4Addr::new(239, 255, 42, 99), &Ipv4Addr::UNSPECIFIED);
        let _ = sock.set_read_timeout(Some(Duration::from_millis(400)));

        let mut last_bcast = Instant::now() - Duration::from_secs(5);
        let mut last_hw_refresh = Instant::now();
        let mut tick_idx: u64 = 0;
        let mut buf = [0u8; 8192];

        while self.running.load(Ordering::Relaxed) {
            if last_bcast.elapsed() >= Duration::from_millis(2500) {
                last_bcast = Instant::now();
                tick_idx = tick_idx.wrapping_add(1);
                if last_hw_refresh.elapsed() >= Duration::from_secs(10) {
                    last_hw_refresh = Instant::now();
                    self.refresh_hardware();
                }
                let is_streaming = self.outbound_extend_hash.load(Ordering::Relaxed) != 0
                    || self.inbound_remote_hash.load(Ordering::Relaxed) != 0
                    || self.stage_session_hash.load(Ordering::Relaxed) != 0
                    || self.remote_session_hash.load(Ordering::Relaxed) != 0;
                let do_broadcast = !is_streaming || (tick_idx % 4 == 0);

                if let Ok(bytes) = serde_json::to_vec(&self.build_info_json()) {
                    let known_ips: Vec<String> = self
                        .peers
                        .read()
                        .unwrap()
                        .values()
                        .map(|p| p.ip.clone())
                        .collect();
                    for uip in known_ips {
                        if !uip.is_empty() {
                            let _ = sock.send_to(&bytes, format!("{}:42899", uip));
                        }
                    }
                    if do_broadcast {
                        let _ = sock.send_to(&bytes, "239.255.42.99:42899");
                        let mut sent_subnet = false;
                        for ip in self.lan_ips.read().unwrap().iter() {
                            if let Some((prefix, _)) = ip.rsplit_once('.') {
                                let _ = sock.send_to(&bytes, format!("{}.255:42899", prefix));
                                sent_subnet = true;
                            }
                        }
                        if !sent_subnet {
                            let _ = sock.send_to(&bytes, "255.255.255.255:42899");
                        }
                    }
                }
                if do_broadcast {
                    for mip in self.config.read().manual_peers {
                        let e = self.clone();
                        let _ = thread::spawn(move || e.probe_http_peer(&mip, 42890));
                    }
                }
            }

            if let Ok((n, src)) = sock.recv_from(&mut buf) {
                if let Ok(val) = serde_json::from_slice::<Value>(&buf[..n]) {
                    self.ingest_peer_json(&val, &src.ip().to_string());
                }
            }
        }
    }

    pub fn probe_http_peer(&self, ip: &str, port: u16) -> bool {
        let Ok(addr) = format!("{}:{}", ip.trim(), port).parse::<SocketAddr>() else {
            return false;
        };
        let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(1500)) else {
            return false;
        };
        let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
        let req = format!("GET /info HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n", ip);
        if stream.write_all(req.as_bytes()).is_err() {
            return false;
        }
        let mut raw = Vec::new();
        let _ = stream.read_to_end(&mut raw);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            if let Ok(val) = serde_json::from_slice::<Value>(&raw[pos + 4..]) {
                self.ingest_peer_json(&val, ip.trim());
                return true;
            }
        }
        false
    }

    pub fn ingest_peer_json(&self, val: &Value, fallback_ip: &str) {
        if val.get("magic").and_then(|v| v.as_str()) != Some("ONEGLASS_V2") {
            return;
        }
        let Some(dev_id) = val.get("deviceId").and_then(|v| v.as_str()) else {
            return;
        };
        if dev_id == self.config.read().device_id {
            return;
        }
        let mons: Vec<MonitorInfo> = val
            .get("monitors")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let stacks: HashMap<String, Vec<StackMember>> = val
            .get("monitorStacks")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();

        let snap = PeerSnapshot {
            device_id: dev_id.to_string(),
            device_name: val
                .get("deviceName")
                .and_then(|v| v.as_str())
                .unwrap_or("Peer")
                .to_string(),
            platform: val
                .get("platform")
                .and_then(|v| v.as_str())
                .unwrap_or("darwin")
                .to_string(),
            ip: fallback_ip.to_string(),
            ctrl_port: val.get("ctrlPort").and_then(|v| v.as_u64()).unwrap_or(42890) as u16,
            media_port: val
                .get("mediaPort")
                .and_then(|v| v.as_u64())
                .unwrap_or(42891) as u16,
            is_display_host: val
                .get("isDisplayHost")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            require_pin: val
                .get("requirePin")
                .and_then(|v| v.as_bool())
                .unwrap_or(true),
            ai_control_enabled: val
                .get("aiControlEnabled")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            monitors: mons,
            monitor_stacks: stacks,
            last_seen_ms: now_ms(),
        };
        {
            let mut peers = self.peers.write().unwrap();
            peers.insert(dev_id.to_string(), snap);
        }
        self.persist_live_peers_cache();
    }

    pub fn persist_live_peers_cache(&self) {
        let cfg = self.config.read();
        let peers_vec: Vec<Value> = self
            .peers
            .read()
            .unwrap()
            .values()
            .map(|p| {
                json!({
                    "deviceId": p.device_id,
                    "deviceName": p.device_name,
                    "platform": p.platform,
                    "ip": p.ip,
                    "ctrlPort": p.ctrl_port,
                    "trusted": cfg.trusted_peers.contains_key(&p.device_id),
                    "aiControlEnabled": p.ai_control_enabled,
                    "monitors": p.monitors,
                })
            })
            .collect();
        let doc = json!({
            "updatedAt": now_ms(),
            "peers": peers_vec,
        });
        if let Ok(raw) = serde_json::to_string_pretty(&doc) {
            let path = self.config.live_peers_path();
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, raw).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
        }
    }

    pub fn send_to_peer(&self, peer_id: &str, msg: &Value) {
        if let Some(conn) = self.connections.read().unwrap().get(peer_id).cloned() {
            conn.send_json(msg);
        }
    }

    pub fn connect_or_reuse(self: &Arc<Self>, peer: &PeerSnapshot) -> Option<Arc<PeerConnHandle>> {
        if let Some(existing) = self.connections.read().unwrap().get(&peer.device_id).cloned() {
            return Some(existing);
        }
        let addr: SocketAddr = format!("{}:{}", peer.ip, peer.ctrl_port).parse().ok()?;
        let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).ok()?;
        let _ = stream.set_nodelay(true);
        let req = format!(
            "GET /control HTTP/1.1\r\nHost: {}\r\nUpgrade: oneglass\r\nConnection: Upgrade\r\n\r\n",
            peer.ip
        );
        stream.write_all(req.as_bytes()).ok()?;

        let mut hdr = Vec::new();
        let mut b = [0u8; 1];
        while hdr.len() < 4096 {
            let n = stream.read(&mut b).ok()?;
            if n == 0 {
                return None;
            }
            hdr.push(b[0]);
            if hdr.ends_with(b"\r\n\r\n") {
                break;
            }
        }

        let writer_clone = stream.try_clone().ok()?;
        let handle = PeerConnHandle::new(peer.device_id.clone(), peer.ip.clone(), writer_clone);
        self.connections
            .write()
            .unwrap()
            .insert(peer.device_id.clone(), handle.clone());

        let cfg = self.config.read();
        let ts = now_ms();
        let sig = cfg
            .trusted_peers
            .get(&peer.device_id)
            .map(|tp| hmac_sign_hex(&tp.shared_secret, &format!("{}:{}", cfg.device_id, ts)))
            .unwrap_or_default();
        handle.send_json(&json!({
            "type": "hello",
            "deviceId": cfg.device_id,
            "deviceName": cfg.device_name,
            "platform": "win32",
            "ts": ts,
            "sig": sig,
        }));

        let eng = self.clone();
        let h_read = handle.clone();
        let _ = thread::spawn(move || eng.read_json_lines(stream, h_read, Vec::new()));
        Some(handle)
    }

    fn handle_tcp_socket(self: &Arc<Self>, mut stream: TcpStream) {
        let _ = stream.set_nodelay(true);
        let remote_ip = stream
            .peer_addr()
            .map(|a| a.ip().to_string())
            .unwrap_or_else(|_| "127.0.0.1".into());

        let mut hdr = Vec::with_capacity(2048);
        let mut temp = [0u8; 2048];
        let body_prefix;
        loop {
            let Ok(n) = stream.read(&mut temp) else { return };
            if n == 0 {
                return;
            }
            hdr.extend_from_slice(&temp[..n]);
            if let Some(pos) = hdr.windows(4).position(|w| w == b"\r\n\r\n") {
                body_prefix = hdr[pos + 4..].to_vec();
                hdr.truncate(pos);
                break;
            }
            if hdr.len() > 16_384 {
                return;
            }
        }

        let head_str = String::from_utf8_lossy(&hdr);
        let mut lines = head_str.split("\r\n");
        let req_line = lines.next().unwrap_or("");
        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let full_path = parts.next().unwrap_or("");

        let mut headers = HashMap::new();
        for l in lines {
            if let Some((k, v)) = l.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }

        if method == "GET" && full_path == "/control" {
            let _ = stream.write_all(
                b"HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: oneglass\r\n\r\n",
            );
            let Ok(w_clone) = stream.try_clone() else { return };
            let handle = PeerConnHandle::new(String::new(), remote_ip, w_clone);
            self.read_json_lines(stream, handle, body_prefix);
            return;
        }

        if method == "GET" && full_path.starts_with("/ping") {
            write_http_json(&mut stream, "200 OK", &json!({"ok": true, "ts": now_ms()}));
            return;
        }
        if method == "GET" && full_path.starts_with("/info") {
            write_http_json(&mut stream, "200 OK", &self.build_info_json());
            return;
        }
        if full_path.starts_with("/file/") {
            self.serve_file_http(&mut stream, method, full_path, &headers, &body_prefix);
            return;
        }
        if full_path.starts_with("/agent/") {
            crate::agent_bridge::serve_agent_http(
                self,
                &mut stream,
                method,
                full_path,
                &headers,
                &body_prefix,
            );
            return;
        }
        write_http_json(&mut stream, "404 Not Found", &json!({"ok": false}));
    }

    fn serve_file_http(
        &self,
        stream: &mut TcpStream,
        method: &str,
        full_path: &str,
        headers: &HashMap<String, String>,
        body_prefix: &[u8],
    ) {
        let peer_id = headers.get("x-oneglass-peer").map(|s| s.as_str()).unwrap_or("");
        let ts = headers.get("x-oneglass-ts").map(|s| s.as_str()).unwrap_or("0");
        let sig = headers.get("x-oneglass-sig").map(|s| s.as_str()).unwrap_or("");
        let cfg = self.config.read();
        let authed = cfg
            .trusted_peers
            .get(peer_id)
            .map(|tp| hmac_verify_hex(&tp.shared_secret, peer_id, ts, sig))
            .unwrap_or(false);
        if !authed {
            write_http_json(
                stream,
                "401 Unauthorized",
                &json!({"ok": false, "errorCode": "ERR_AUTH_REQUIRED"}),
            );
            return;
        }

        let (path_only, query_str) = full_path.split_once('?').unwrap_or((full_path, ""));
        let q = parse_query_map(query_str);

        if method == "GET" && path_only == "/file/list" {
            let root = q.get("root").map(|s| s.as_str()).unwrap_or("downloads");
            let sub = q.get("sub").map(|s| s.as_str()).unwrap_or("");
            if let Some(entries) = list_local_directory(root, sub) {
                write_http_json(
                    stream,
                    "200 OK",
                    &json!({"ok": true, "root": root, "subPath": sub, "entries": entries}),
                );
            } else {
                write_http_json(
                    stream,
                    "404 Not Found",
                    &json!({"ok": false, "errorCode": "ERR_DIR_NOT_FOUND"}),
                );
            }
            return;
        }

        if method == "GET" && path_only == "/file/download" {
            let root = q.get("root").map(|s| s.as_str()).unwrap_or("downloads");
            let rel = q.get("rel").map(|s| s.as_str()).unwrap_or("");
            let Some((fpath, _)) = resolve_safe_local_path(root, rel) else {
                write_http_json(stream, "404 Not Found", &json!({"ok": false}));
                return;
            };
            let Ok(meta) = fs::metadata(&fpath) else {
                write_http_json(stream, "404 Not Found", &json!({"ok": false}));
                return;
            };
            if !meta.is_file() {
                write_http_json(stream, "404 Not Found", &json!({"ok": false}));
                return;
            }
            let Ok(mut f) = File::open(&fpath) else { return };
            let fname = fpath
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file.bin");
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nX-OneGlass-Filename: {}\r\nConnection: close\r\n\r\n",
                meta.len(),
                percent_encode(fname)
            );
            if stream.write_all(head.as_bytes()).is_err() {
                return;
            }
            let mut buf = vec![0u8; 256 * 1024];
            while let Ok(n) = f.read(&mut buf) {
                if n == 0 || stream.write_all(&buf[..n]).is_err() {
                    break;
                }
            }
            return;
        }

        if method == "POST" && path_only == "/file/upload" {
            let raw_name = q.get("name").map(|s| s.as_str()).unwrap_or("transfer.bin");
            let expected = headers
                .get("content-length")
                .or_else(|| q.get("size"))
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let tid = q.get("tid").cloned().unwrap_or_else(|| random_hex(8));
            let final_path = unique_destination_path(&user_root_dir("downloads"), raw_name);
            let part_path = PathBuf::from(format!("{}.part", final_path.display()));
            let final_name = final_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file.bin")
                .to_string();

            let Ok(mut out) = File::create(&part_path) else {
                write_http_json(stream, "500 Internal Server Error", &json!({"ok": false}));
                return;
            };
            let start = Instant::now();
            let mut received: u64 = 0;
            if !body_prefix.is_empty() {
                let take = if expected > 0 {
                    body_prefix.len().min(expected as usize)
                } else {
                    body_prefix.len()
                };
                let _ = out.write_all(&body_prefix[..take]);
                received += take as u64;
            }
            let mut buf = vec![0u8; 256 * 1024];
            while expected == 0 || received < expected {
                let want = if expected > 0 {
                    buf.len().min((expected - received) as usize)
                } else {
                    buf.len()
                };
                let Ok(n) = stream.read(&mut buf[..want]) else {
                    break;
                };
                if n == 0 || out.write_all(&buf[..n]).is_err() {
                    break;
                }
                received += n as u64;
            }
            let _ = out.flush();
            drop(out);
            if expected > 0 && received < expected {
                let _ = fs::remove_file(&part_path);
                return;
            }
            let _ = fs::rename(&part_path, &final_path);
            let secs = start.elapsed().as_secs_f64().max(0.05);
            let mbps = ((received as f64) / 1_048_576.0 / secs * 10.0).round() / 10.0;
            *self.transfer_hud.write().unwrap() = Some(TransferProgress {
                transfer_id: tid,
                direction: "receive".into(),
                file_name: final_name.clone(),
                saved_path: Some(final_path.to_string_lossy().to_string()),
                percent: 100,
                speed_mbps: mbps,
                total_bytes: received,
                status: "done".into(),
                error_text: None,
            });
            write_http_json(
                stream,
                "200 OK",
                &json!({"ok": true, "savedName": final_name, "bytes": received}),
            );
        }
    }

    fn read_json_lines(self: &Arc<Self>, mut stream: TcpStream, conn: Arc<PeerConnHandle>, init: Vec<u8>) {
        let mut buf = init;
        let mut chunk = vec![0u8; 65_536];
        loop {
            loop {
                while !buf.is_empty()
                    && matches!(buf[0], b'\n' | b'\r' | b' ' | b'\t')
                {
                    buf.drain(..1);
                }
                if buf.is_empty() {
                    break;
                }
                if buf[0] == 0x01 {
                    if buf.len() < 2 {
                        break;
                    }
                    if buf[1] != 0x4F {
                        buf.drain(..1);
                        continue;
                    }
                    if buf.len() < 12 {
                        break;
                    }
                    let pkt_type = buf[2];
                    let flags = buf[3];
                    let s_hash = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
                    let p_len = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]) as usize;
                    if p_len > 8_388_608 {
                        buf.clear();
                        break;
                    }
                    if buf.len() < 12 + p_len {
                        break;
                    }
                    let payload = buf[12..12 + p_len].to_vec();
                    buf.drain(..12 + p_len);

                    match pkt_type {
                        0x01 => {
                            self.on_media_event(MediaIncomingEvent::VideoFrame {
                                session_hash: s_hash,
                                annex_b: payload,
                                is_keyframe: (flags & 0x01) != 0,
                            });
                        }
                        0x02 => {
                            if payload.len() > 4 {
                                let sr = (u16::from_le_bytes([payload[0], payload[1]]) as u32) * 100;
                                let fr = u16::from_le_bytes([payload[2], payload[3]]) as usize;
                                self.on_media_event(MediaIncomingEvent::AudioPcm {
                                    session_hash: s_hash,
                                    pcm_bytes: payload[4..].to_vec(),
                                    stereo_frames: fr,
                                    sample_rate: sr,
                                });
                            }
                        }
                        0x03 => {
                            if payload.len() >= 4 {
                                let cx = u16::from_le_bytes([payload[0], payload[1]]);
                                let cy = u16::from_le_bytes([payload[2], payload[3]]);
                                self.on_media_event(MediaIncomingEvent::PointerMove {
                                    session_hash: s_hash,
                                    is_virtual: (flags & 0x01) != 0,
                                    nx: (cx as f64) / 65535.0,
                                    ny: (cy as f64) / 65535.0,
                                });
                            }
                        }
                        _ => {}
                    }
                } else {
                    let Some(nl) = buf.iter().position(|&b| b == b'\n') else {
                        break;
                    };
                    let line: Vec<u8> = buf.drain(..=nl).collect();
                    if let Ok(val) = serde_json::from_slice::<Value>(&line) {
                        self.on_control_json(&conn, &val);
                    }
                }
            }

            let Ok(n) = stream.read(&mut chunk) else { break };
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > 10 * 1024 * 1024 {
                break;
            }
        }

        let pid = conn.peer_id.lock().unwrap().clone();
        if !pid.is_empty() {
            let mut removed_current = false;
            {
                let mut map = self.connections.write().unwrap();
                if let Some(cur) = map.get(&pid) {
                    if Arc::ptr_eq(cur, &conn) {
                        map.remove(&pid);
                        removed_current = true;
                    }
                }
            }
            if removed_current {
                self.handle_peer_disconnected(&pid);
            }
        }
    }

    fn on_control_json(self: &Arc<Self>, conn: &Arc<PeerConnHandle>, msg: &Value) {
        let Some(mtype) = msg.get("type").and_then(|v| v.as_str()) else {
            return;
        };
        match mtype {
            "ping" => {
                let t0 = msg.get("t0").cloned().unwrap_or_else(|| json!(0));
                conn.send_json(&json!({"type": "pong", "t0": t0}));
            }
            "hello" => {
                let pid = msg.get("deviceId").and_then(|v| v.as_str()).unwrap_or("");
                let ts = msg
                    .get("ts")
                    .and_then(|v| v.as_i64())
                    .map(|n| n.to_string())
                    .unwrap_or_default();
                let sig = msg.get("sig").and_then(|v| v.as_str()).unwrap_or("");
                let cfg = self.config.read();
                let trusted = cfg
                    .trusted_peers
                    .get(pid)
                    .map(|tp| hmac_verify_hex(&tp.shared_secret, pid, &ts, sig))
                    .unwrap_or(false);
                conn.authenticated.store(trusted, Ordering::SeqCst);
                if !pid.is_empty() {
                    *conn.peer_id.lock().unwrap() = pid.to_string();
                    self.connections
                        .write()
                        .unwrap()
                        .insert(pid.to_string(), conn.clone());
                }
                conn.send_json(&json!({
                    "type": "hello_ack",
                    "deviceId": cfg.device_id,
                    "deviceName": cfg.device_name,
                    "platform": "win32",
                    "trusted": trusted,
                }));
            }
            "hello_ack" => {
                let is_trusted = msg.get("trusted").and_then(|v| v.as_bool()).unwrap_or(false);
                if let Some(pid) = msg.get("deviceId").and_then(|v| v.as_str()) {
                    if !pid.is_empty() {
                        *conn.peer_id.lock().unwrap() = pid.to_string();
                        self.connections
                            .write()
                            .unwrap()
                            .insert(pid.to_string(), conn.clone());
                        if !is_trusted && self.config.read().trusted_peers.contains_key(pid) {
                            let pid_owned = pid.to_string();
                            self.config.update(|c| {
                                c.trusted_peers.remove(&pid_owned);
                            });
                        }
                    }
                }
                conn.authenticated.store(is_trusted, Ordering::SeqCst);
            }
            "auth_required" => {
                conn.authenticated.store(false, Ordering::SeqCst);
                let pid = conn.peer_id.lock().unwrap().clone();
                if !pid.is_empty() {
                    let pid_owned = pid.clone();
                    self.config.update(|c| {
                        c.trusted_peers.remove(&pid_owned);
                    });
                }
                if let Some(rem) = self.remote_target.read().unwrap().clone() {
                    if pid.is_empty() || pid == rem.device_id {
                        self.stop_remote_session();
                        *self.pin_error_code.write().unwrap() = None;
                        *self.pending_pin_peer.write().unwrap() = Some((rem, "remote".into()));
                        return;
                    }
                }
                let ext_hid = self.extend_host_id.read().unwrap().clone();
                if let Some(hid) = ext_hid {
                    if pid.is_empty() || pid == hid {
                        self.stop_extend_session(false);
                        if let Some(peer) = self.peers.read().unwrap().get(&hid).cloned() {
                            *self.pin_error_code.write().unwrap() = None;
                            *self.pending_pin_peer.write().unwrap() = Some((peer, "extend".into()));
                        }
                    }
                }
            }
            "remote_error" => {
                let code = msg
                    .get("errorCode")
                    .and_then(|v| v.as_str())
                    .unwrap_or("ERR_NO_CAPTURE_SOURCE");
                self.stop_remote_session();
                let loc = crate::config::resolve_locale(&self.config.read().language);
                self.show_toast(crate::config::tr(loc, code).to_string());
            }
            "pair_request" => {
                let req_id = msg.get("requestId").and_then(|v| v.as_str()).unwrap_or("");
                let pin = msg.get("pin").and_then(|v| v.as_str()).unwrap_or("");
                let pid = msg.get("deviceId").and_then(|v| v.as_str()).unwrap_or("");
                let pname = msg.get("deviceName").and_then(|v| v.as_str()).unwrap_or("Peer");
                let pplat = msg.get("platform").and_then(|v| v.as_str()).unwrap_or("darwin");
                let cfg = self.config.read();
                if pin != cfg.pin_code {
                    conn.send_json(&json!({
                        "type": "pair_result",
                        "ok": false,
                        "requestId": req_id,
                        "errorCode": "ERR_INVALID_PIN"
                    }));
                    return;
                }
                let secret = random_hex(32);
                let secret_ret = secret.clone();
                let pid_s = pid.to_string();
                let pname_s = pname.to_string();
                let pplat_s = pplat.to_string();
                self.config.update(|c| {
                    c.trusted_peers.insert(
                        pid_s.clone(),
                        TrustedPeer {
                            device_id: pid_s,
                            device_name: pname_s,
                            platform: pplat_s,
                            shared_secret: secret,
                            paired_at: now_ms(),
                        },
                    );
                });
                conn.authenticated.store(true, Ordering::SeqCst);
                *conn.peer_id.lock().unwrap() = pid.to_string();
                self.connections
                    .write()
                    .unwrap()
                    .insert(pid.to_string(), conn.clone());
                conn.send_json(&json!({
                    "type": "pair_result",
                    "ok": true,
                    "requestId": req_id,
                    "sharedSecret": secret_ret,
                    "hostDeviceId": cfg.device_id,
                    "hostDeviceName": cfg.device_name,
                    "hostPlatform": "win32"
                }));
            }
            "pair_result" => {
                let req_id = msg.get("requestId").and_then(|v| v.as_str()).unwrap_or("");
                let ok = msg.get("ok").and_then(|v| v.as_bool()).unwrap_or(false);
                let secret = msg
                    .get("sharedSecret")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let err = msg
                    .get("errorCode")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                if let Some(tx) = self.pair_waiters.lock().unwrap().remove(req_id) {
                    let _ = tx.send((ok, secret, err));
                }
            }
            "extend_join" => {
                let cfg = self.config.read();
                if !conn.authenticated.load(Ordering::Relaxed) {
                    let in_pid = msg.get("deviceId").and_then(|v| v.as_str()).unwrap_or("");
                    let in_ts = msg
                        .get("ts")
                        .and_then(|v| v.as_i64())
                        .map(|n| n.to_string())
                        .unwrap_or_default();
                    let in_sig = msg.get("sig").and_then(|v| v.as_str()).unwrap_or("");
                    let ok = cfg
                        .trusted_peers
                        .get(in_pid)
                        .map(|tp| hmac_verify_hex(&tp.shared_secret, in_pid, &in_ts, in_sig))
                        .unwrap_or(false);
                    if ok {
                        conn.authenticated.store(true, Ordering::SeqCst);
                        *conn.peer_id.lock().unwrap() = in_pid.to_string();
                        self.connections
                            .write()
                            .unwrap()
                            .insert(in_pid.to_string(), conn.clone());
                    }
                }
                if !conn.authenticated.load(Ordering::Relaxed) && cfg.require_pin_pairing {
                    conn.send_json(&json!({"type": "auth_required"}));
                    return;
                }
                if !cfg.is_display_host {
                    conn.send_json(
                        &json!({"type": "extend_rejected", "errorCode": "ERR_NOT_DISPLAY_HOST"}),
                    );
                    return;
                }
                let pid = msg
                    .get("deviceId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let pname = msg
                    .get("deviceName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Peer")
                    .to_string();
                let pplat = msg
                    .get("platform")
                    .and_then(|v| v.as_str())
                    .unwrap_or("darwin")
                    .to_string();
                let mon_id = msg
                    .get("monitorId")
                    .and_then(|v| v.as_str())
                    .unwrap_or("1")
                    .to_string();
                let sid = msg.get("sessionId").and_then(|v| v.as_str()).unwrap_or("");
                let m_port = msg.get("mediaPort").and_then(|v| v.as_u64()).unwrap_or(42891) as u16;
                let fill_scr = msg
                    .get("fillScreen")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(cfg.display.adaptive_aspect_fill);
                self.stage_fill_screen.store(fill_scr, Ordering::Relaxed);
                if let Ok(dest) = format!("{}:{}", conn.remote_ip, m_port).parse::<SocketAddr>() {
                    if let Some(ref udp) = *self.media_udp.read().unwrap() {
                        udp.send_punch(dest);
                    }
                }
                self.push_host_stack(pid, pname, pplat, mon_id, sid);
            }
            "extend_fill" => {
                if let Some(fs) = msg.get("fillScreen").and_then(|v| v.as_bool()) {
                    self.stage_fill_screen.store(fs, Ordering::Relaxed);
                }
            }
            "extend_peek" => {
                let p = msg
                    .get("peek")
                    .and_then(|v| v.as_bool())
                    .unwrap_or_else(|| !self.stage_peeked.load(Ordering::Relaxed));
                self.set_stage_peeked(p);
            }
            "extend_peek_state" => {
                let p = msg.get("peeked").and_then(|v| v.as_bool()).unwrap_or(false);
                self.extend_host_peeked.store(p, Ordering::Relaxed);
                if !p {
                    self.outbound_force_idr.store(true, Ordering::Relaxed);
                }
            }
            "extend_leave" => {
                let pid = conn.peer_id.lock().unwrap().clone();
                let fallback = msg.get("deviceId").and_then(|v| v.as_str()).unwrap_or("");
                self.remove_from_host_stack(if pid.is_empty() { fallback } else { &pid });
            }
            "extend_state" => {
                let status = msg.get("status").and_then(|v| v.as_str()).unwrap_or("");
                match status {
                    "active" => {
                        *self.extend_status.write().unwrap() = "active".into();
                        self.start_outbound_extend_sender();
                    }
                    "parked" => {
                        *self.extend_status.write().unwrap() = "parked".into();
                        if let Ok(mut cap) = self.outbound_capture.lock() {
                            *cap = None;
                        }
                    }
                    "released" => self.stop_extend_session(false),
                    _ => {}
                }
            }
            "remote_start" => {
                let cfg = self.config.read();
                if !conn.authenticated.load(Ordering::Relaxed) {
                    let in_pid = msg.get("deviceId").and_then(|v| v.as_str()).unwrap_or("");
                    let in_ts = msg
                        .get("ts")
                        .and_then(|v| v.as_i64())
                        .map(|n| n.to_string())
                        .unwrap_or_default();
                    let in_sig = msg.get("sig").and_then(|v| v.as_str()).unwrap_or("");
                    let ok = cfg
                        .trusted_peers
                        .get(in_pid)
                        .map(|tp| hmac_verify_hex(&tp.shared_secret, in_pid, &in_ts, in_sig))
                        .unwrap_or(false);
                    if ok {
                        conn.authenticated.store(true, Ordering::SeqCst);
                        *conn.peer_id.lock().unwrap() = in_pid.to_string();
                        self.connections
                            .write()
                            .unwrap()
                            .insert(in_pid.to_string(), conn.clone());
                    }
                }
                if !conn.authenticated.load(Ordering::Relaxed) && cfg.require_pin_pairing {
                    conn.send_json(&json!({"type": "auth_required"}));
                    return;
                }
                let sid = msg.get("sessionId").and_then(|v| v.as_str()).unwrap_or("");
                let mon_id = msg.get("monitorId").and_then(|v| v.as_str()).unwrap_or("1");
                let m_port = msg.get("mediaPort").and_then(|v| v.as_u64()).unwrap_or(42891) as u16;
                let fps = msg.get("fps").and_then(|v| v.as_u64()).unwrap_or(60) as u32;
                let br = msg.get("bitrateMbps").and_then(|v| v.as_u64()).unwrap_or(35) as u32;
                let aud = msg
                    .get("streamAudio")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let mute_spk = msg
                    .get("muteTargetSpeakers")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(cfg.remote_options.mute_target_speakers);
                self.start_inbound_remote(
                    &conn.remote_ip,
                    m_port,
                    sid,
                    mon_id,
                    fps,
                    br,
                    aud,
                    mute_spk,
                    conn.clone(),
                );
            }
            "remote_stop" => self.stop_inbound_remote(),
            "remote_audio" => {
                let en = msg.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                if en {
                    let s_hash = self.inbound_remote_hash.load(Ordering::Relaxed);
                    let dest_opt = *self.inbound_remote_dest.read().unwrap();
                    let conn_opt = self.inbound_remote_conn.read().unwrap().clone();
                    let udp_opt = self.media_udp.read().unwrap().clone();
                    let mute_spk = self.config.read().remote_options.mute_target_speakers;
                    if s_hash != 0 && (conn_opt.is_some() || (dest_opt.is_some() && udp_opt.is_some())) {
                        let mut guard = self.inbound_audio.lock().unwrap();
                        if guard.is_none() {
                            *guard = WasapiLoopbackCapture::start(
                                mute_spk,
                                move |pcm, frames, sr| {
                                    if let Some(ref c) = conn_opt {
                                        c.send_audio_packet(s_hash, pcm, frames, sr);
                                    } else if let (Some(dest), Some(ref udp)) = (dest_opt, &udp_opt) {
                                        udp.send_audio_stereo_i16(s_hash, pcm, frames, sr, dest);
                                    }
                                },
                            )
                            .ok();
                        }
                    }
                } else if let Ok(mut guard) = self.inbound_audio.lock() {
                    *guard = None;
                }
            }
            "request_idr" => {
                self.outbound_force_idr.store(true, Ordering::Relaxed);
                self.inbound_force_idr.store(true, Ordering::Relaxed);
            }
            "stream_reconfig" => {
                if let Some(br) = msg.get("bitrateMbps").and_then(|v| v.as_u64()) {
                    self.inbound_bitrate_mbps.store(br as u32, Ordering::Relaxed);
                }
                self.inbound_force_idr.store(true, Ordering::Relaxed);
            }
            "stream_downshift" => {
                let max_w = msg
                    .get("maxWidth")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(2560)
                    .clamp(1920, 3840) as u32;
                self.inbound_max_width.store(max_w, Ordering::Relaxed);
                self.outbound_max_width.store(max_w, Ordering::Relaxed);
                self.inbound_force_idr.store(true, Ordering::Relaxed);
                self.outbound_force_idr.store(true, Ordering::Relaxed);
            }
            "cursor_shape" => {
                if let Some(sh) = msg.get("shape").and_then(|v| v.as_str()) {
                    *self.remote_cursor_shape.write().unwrap() = sh.to_string();
                }
            }
            "clipboard_sync" => {
                if self.config.read().remote_options.sync_clipboard {
                    if let Some(txt) = msg.get("text").and_then(|v| v.as_str()) {
                        if !txt.is_empty() {
                            *self.last_synced_clip.lock().unwrap() = txt.to_string();
                            input_win32::write_clipboard_text(txt);
                            self.last_clip_seq
                                .store(input_win32::get_clipboard_seq_num(), Ordering::Relaxed);
                        }
                    }
                }
            }
            "input_event" => {
                let kind = msg.get("kind").and_then(|v| v.as_str()).unwrap_or("");
                let nx = msg.get("nx").and_then(|v| v.as_f64()).unwrap_or(0.5);
                let ny = msg.get("ny").and_then(|v| v.as_f64()).unwrap_or(0.5);
                let mon_id = self.inbound_remote_monitor.read().unwrap().clone();
                match kind {
                    "mousedown" | "mouseup" => {
                        let btn = msg.get("button").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                        input_win32::inject_mouse_button(&mon_id, nx, ny, btn, kind == "mousedown");
                    }
                    "wheel" => {
                        let dx = msg.get("dx").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                        let dy = msg.get("dy").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                        input_win32::inject_scroll_wheel(dx, dy);
                    }
                    "keydown" | "keyup" => {
                        let code = msg.get("code").and_then(|v| v.as_str()).unwrap_or("");
                        let swap = msg
                            .get("swapCtrlCmd")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        input_win32::inject_key_code(code, kind == "keydown", swap);
                    }
                    "combo" => {
                        let combo = msg.get("combo").and_then(|v| v.as_str()).unwrap_or("");
                        let seq: &[(&str, bool)] = match combo {
                            "win" => &[("MetaLeft", true), ("MetaLeft", false)],
                            "alt_tab" => &[
                                ("AltLeft", true),
                                ("Tab", true),
                                ("Tab", false),
                                ("AltLeft", false),
                            ],
                            "win_d" => &[
                                ("MetaLeft", true),
                                ("KeyD", true),
                                ("KeyD", false),
                                ("MetaLeft", false),
                            ],
                            "task_mgr" => &[
                                ("ControlLeft", true),
                                ("ShiftLeft", true),
                                ("Escape", true),
                                ("Escape", false),
                                ("ShiftLeft", false),
                                ("ControlLeft", false),
                            ],
                            _ => &[],
                        };
                        for &(code, down) in seq {
                            input_win32::inject_key_code(code, down, false);
                        }
                    }
                    "reset_modifiers" => input_win32::reset_modifiers(),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn push_host_stack(
        &self,
        peer_id: String,
        peer_name: String,
        platform: String,
        monitor_id: String,
        session_id: &str,
    ) {
        let mut stacks = self.local_stacks.write().unwrap();
        for vec in stacks.values_mut() {
            vec.retain(|m| !(m.device_id == peer_id && m.role == "extend"));
        }
        let cfg = self.config.read();
        let stack = stacks.entry(monitor_id.clone()).or_insert_with(|| {
            vec![StackMember {
                device_id: cfg.device_id,
                device_name: cfg.device_name,
                platform: "win32".into(),
                role: "host".into(),
            }]
        });
        if stack.len() >= 2 {
            let prev = stack.last().unwrap().clone();
            if prev.role == "extend" {
                self.send_to_peer(
                    &prev.device_id,
                    &json!({"type": "extend_state", "status": "parked", "monitorId": monitor_id}),
                );
            }
        }
        stack.push(StackMember {
            device_id: peer_id.clone(),
            device_name: peer_name,
            platform,
            role: "extend".into(),
        });
        drop(stacks);

        let s_hash = fnv1a_hash32(session_id);
        self.stack_session_hashes
            .write()
            .unwrap()
            .insert(peer_id.clone(), s_hash);
        self.stage_session_hash.store(s_hash, Ordering::SeqCst);
        self.stage_peeked.store(false, Ordering::SeqCst);
        *self.stage_owner_peer.write().unwrap() = Some(peer_id.clone());
        *self.stage_monitor_id.write().unwrap() = Some(monitor_id.clone());
        *self.stage_latest_frame.lock().unwrap() = None;
        *self.stage_last_idr.lock().unwrap() = None;
        self.stage_wait_idr.store(true, Ordering::Relaxed);
        if let Ok(mut d) = self.stage_decoder.lock() {
            if let Some(ref mut dec) = *d {
                dec.flush();
            }
        }
        if let Ok(player) = self.audio_player.lock() {
            player.set_muted(false);
        }
        self.sync_power_state();
        let mon_num = monitor_id.parse::<usize>().unwrap_or(1);
        crate::webview_host::post_window_cmd(crate::webview_host::WM_APP_STAGE_SHOW, mon_num);
        self.send_to_peer(
            &peer_id,
            &json!({"type": "extend_state", "status": "active", "monitorId": monitor_id}),
        );
        if let Some(conn) = self.connections.read().unwrap().get(&peer_id).cloned() {
            let pid_chk = peer_id.clone();
            let _ = thread::spawn(move || {
                for delay_ms in [120u64, 420u64] {
                    thread::sleep(Duration::from_millis(delay_ms));
                    if conn.peer_id.lock().unwrap().as_str() == pid_chk {
                        conn.send_json(&json!({"type": "request_idr"}));
                    }
                }
            });
        }
    }

    pub fn pop_host_top(&self, monitor_id: Option<&str>) {
        let key = monitor_id
            .map(|s| s.to_string())
            .or_else(|| self.stage_monitor_id.read().unwrap().clone())
            .unwrap_or_else(|| "1".into());
        let mut popped_id = None;
        {
            let mut stacks = self.local_stacks.write().unwrap();
            if let Some(stack) = stacks.get_mut(&key) {
                if stack.len() > 1 {
                    if let Some(p) = stack.pop() {
                        popped_id = Some(p.device_id);
                    }
                }
            }
        }
        if let Some(pid) = popped_id {
            self.stack_session_hashes.write().unwrap().remove(&pid);
            self.send_to_peer(
                &pid,
                &json!({"type": "extend_state", "status": "released", "monitorId": key}),
            );
            self.reconcile_host_top(&key);
        }
    }

    fn remove_from_host_stack(&self, peer_id: &str) {
        self.stack_session_hashes.write().unwrap().remove(peer_id);
        let keys: Vec<String> = self.local_stacks.read().unwrap().keys().cloned().collect();
        for k in keys {
            let mut changed = false;
            if let Some(stack) = self.local_stacks.write().unwrap().get_mut(&k) {
                let before = stack.len();
                stack.retain(|m| !(m.device_id == peer_id && m.role == "extend"));
                changed = stack.len() != before;
            }
            if changed {
                self.reconcile_host_top(&k);
            }
        }
    }

    fn reconcile_host_top(&self, monitor_id: &str) {
        let top_opt = self
            .local_stacks
            .read()
            .unwrap()
            .get(monitor_id)
            .and_then(|s| s.last().cloned());
        if let Some(top) = top_opt {
            if top.role == "extend" {
                let h = self
                    .stack_session_hashes
                    .read()
                    .unwrap()
                    .get(&top.device_id)
                    .copied()
                    .unwrap_or(0);
                self.stage_session_hash.store(h, Ordering::SeqCst);
                self.stage_peeked.store(false, Ordering::SeqCst);
                *self.stage_owner_peer.write().unwrap() = Some(top.device_id.clone());
                self.stage_wait_idr.store(true, Ordering::Relaxed);
                if let Ok(mut d) = self.stage_decoder.lock() {
                    if let Some(ref mut dec) = *d {
                        dec.flush();
                    }
                }
                if let Ok(player) = self.audio_player.lock() {
                    player.set_muted(false);
                }
                self.send_to_peer(
                    &top.device_id,
                    &json!({"type": "extend_state", "status": "active", "monitorId": monitor_id}),
                );
                let mon_num = monitor_id.parse::<usize>().unwrap_or(1);
                crate::webview_host::post_window_cmd(
                    crate::webview_host::WM_APP_STAGE_SHOW,
                    mon_num,
                );
                return;
            }
        }
        self.stage_session_hash.store(0, Ordering::SeqCst);
        self.stage_peeked.store(false, Ordering::SeqCst);
        *self.stage_owner_peer.write().unwrap() = None;
        *self.stage_monitor_id.write().unwrap() = None;
        *self.stage_latest_frame.lock().unwrap() = None;
        *self.stage_last_idr.lock().unwrap() = None;
        if self.remote_session_hash.load(Ordering::Relaxed) == 0 {
            if let Ok(player) = self.audio_player.lock() {
                player.set_muted(true);
            }
        }
        crate::webview_host::post_window_cmd(crate::webview_host::WM_APP_STAGE_HIDE, 0);
        self.sync_power_state();
    }

    fn handle_peer_disconnected(&self, peer_id: &str) {
        self.remove_from_host_stack(peer_id);
        if self.extend_host_id.read().unwrap().as_deref() == Some(peer_id) {
            self.stop_extend_session(false);
        }
        if self
            .remote_target
            .read()
            .unwrap()
            .as_ref()
            .map(|p| p.device_id.as_str())
            == Some(peer_id)
        {
            self.stop_remote_session();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn start_inbound_remote(
        &self,
        remote_ip: &str,
        media_port: u16,
        session_id: &str,
        monitor_id: &str,
        fps: u32,
        bitrate_mbps: u32,
        stream_audio: bool,
        mute_speakers: bool,
        ctrl_conn: Arc<PeerConnHandle>,
    ) {
        self.stop_inbound_remote();
        let Ok(dest) = format!("{}:{}", remote_ip, media_port).parse::<SocketAddr>() else {
            return;
        };
        let s_hash = fnv1a_hash32(session_id);
        self.inbound_remote_hash.store(s_hash, Ordering::SeqCst);
        *self.inbound_remote_monitor.write().unwrap() = monitor_id.to_string();
        *self.inbound_remote_dest.write().unwrap() = Some(dest);
        *self.inbound_remote_conn.write().unwrap() = Some(ctrl_conn.clone());
        self.sync_power_state();

        if let Some(ref udp) = *self.media_udp.read().unwrap() {
            udp.send_punch(dest);
        }

        let force_idr = self.inbound_force_idr.clone();
        force_idr.store(true, Ordering::Relaxed);
        let live_br = self.inbound_bitrate_mbps.clone();
        live_br.store(bitrate_mbps, Ordering::Relaxed);
        let live_max_w = self.inbound_max_width.clone();
        live_max_w.store(if bitrate_mbps >= 35 { 3840 } else { 2560 }, Ordering::Relaxed);
        let mut cur_br = bitrate_mbps;
        let mut cur_max_w = live_max_w.load(Ordering::Relaxed);
        let mut enc_opt: Option<MfH264Encoder> = None;
        let mut last_cursor: &'static str = "default";
        let mut last_cong_idr = Instant::now() - Duration::from_secs(1);
        let conn_vid = ctrl_conn.clone();

        if let Ok(cap) = WgcMonitorCapturer::start(monitor_id.to_string(), fps, move |bgra, stride, w, h, cur| {
            if cur != last_cursor {
                last_cursor = cur;
                conn_vid.send_json(&json!({"type": "cursor_shape", "shape": cur}));
            }
            if enc_opt.is_none() {
                enc_opt = MfH264Encoder::new_with_cap(w, h, fps, cur_br, cur_max_w).ok();
            }
            if let Some(ref mut enc) = enc_opt {
                let want_max_w = live_max_w.load(Ordering::Relaxed);
                if want_max_w != cur_max_w {
                    cur_max_w = want_max_w;
                    enc.update_max_width(cur_max_w);
                }
                let want_br = live_br.load(Ordering::Relaxed);
                if want_br != cur_br {
                    cur_br = want_br;
                    enc.update_bitrate_mbps(cur_br);
                }
                if force_idr.swap(false, Ordering::Relaxed) {
                    enc.force_keyframe();
                }
                if let Some((annex_b, is_key)) = enc.encode_bgra(bgra, stride, w, h) {
                    if !conn_vid.send_video_frame(s_hash, &annex_b, is_key)
                        && last_cong_idr.elapsed() >= Duration::from_millis(350)
                    {
                        last_cong_idr = Instant::now();
                        enc.force_keyframe();
                    }
                }
            }
        }) {
            *self.inbound_capture.lock().unwrap() = Some(cap);
        }

        if stream_audio {
            let conn_aud = ctrl_conn;
            if let Ok(aud_cap) = WasapiLoopbackCapture::start(mute_speakers, move |pcm, frames, sr| {
                conn_aud.send_audio_packet(s_hash, pcm, frames, sr);
            }) {
                *self.inbound_audio.lock().unwrap() = Some(aud_cap);
            }
        }
    }

    pub fn stop_inbound_remote(&self) {
        self.inbound_remote_hash.store(0, Ordering::SeqCst);
        *self.inbound_remote_dest.write().unwrap() = None;
        *self.inbound_remote_conn.write().unwrap() = None;
        if let Ok(mut c) = self.inbound_capture.lock() {
            *c = None;
        }
        if let Ok(mut a) = self.inbound_audio.lock() {
            *a = None;
        }
        input_win32::reset_modifiers();
        self.sync_power_state();
    }

    pub fn pair_with_pin(self: &Arc<Self>, peer: &PeerSnapshot, pin: &str) -> Result<(), String> {
        let conn = self
            .connect_or_reuse(peer)
            .ok_or_else(|| "ERR_CONNECT_FAILED".to_string())?;
        let req_id = random_hex(6);
        let (tx, rx) = std::sync::mpsc::channel();
        self.pair_waiters.lock().unwrap().insert(req_id.clone(), tx);

        let cfg = self.config.read();
        conn.send_json(&json!({
            "type": "pair_request",
            "requestId": req_id,
            "pin": pin.trim(),
            "deviceId": cfg.device_id,
            "deviceName": cfg.device_name,
            "platform": "win32"
        }));

        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok((true, Some(secret), _)) => {
                let p_clone = peer.clone();
                self.config.update(|c| {
                    c.trusted_peers.insert(
                        p_clone.device_id.clone(),
                        TrustedPeer {
                            device_id: p_clone.device_id,
                            device_name: p_clone.device_name,
                            platform: p_clone.platform,
                            shared_secret: secret,
                            paired_at: now_ms(),
                        },
                    );
                });
                Ok(())
            }
            Ok((_, _, err)) => Err(err.unwrap_or_else(|| "ERR_INVALID_PIN".into())),
            Err(_) => Err("ERR_PAIR_TIMEOUT".into()),
        }
    }

    pub fn initiate_extend(self: &Arc<Self>, peer: &PeerSnapshot, monitor_id: &str) {
        let cfg = self.config.read();
        if peer.require_pin && !cfg.trusted_peers.contains_key(&peer.device_id) {
            *self.pin_error_code.write().unwrap() = None;
            *self.pending_pin_peer.write().unwrap() = Some((peer.clone(), "extend".into()));
            return;
        }
        let Some(conn) = self.connect_or_reuse(peer) else {
            return;
        };
        let sid = format!("extend:{}:{}", cfg.device_id, now_ms());
        let s_hash = fnv1a_hash32(&sid);
        self.outbound_extend_hash.store(s_hash, Ordering::SeqCst);
        *self.outbound_extend_dest.write().unwrap() =
            format!("{}:{}", peer.ip, peer.media_port).parse().ok();
        *self.outbound_extend_conn.write().unwrap() = Some(conn.clone());
        *self.extend_host_id.write().unwrap() = Some(peer.device_id.clone());
        *self.extend_monitor_id.write().unwrap() = Some(monitor_id.to_string());
        self.extend_host_peeked.store(false, Ordering::Relaxed);
        *self.extend_status.write().unwrap() = "connecting".into();
        self.sync_power_state();

        let ts = now_ms() as i64;
        let sig = cfg
            .trusted_peers
            .get(&peer.device_id)
            .map(|tp| hmac_sign_hex(&tp.shared_secret, &format!("{}:{}", cfg.device_id, ts)))
            .unwrap_or_default();
        conn.send_json(&json!({
            "type": "extend_join",
            "deviceId": cfg.device_id,
            "deviceName": cfg.device_name,
            "platform": "win32",
            "monitorId": monitor_id,
            "fillScreen": cfg.display.adaptive_aspect_fill,
            "sessionId": sid,
            "ts": ts,
            "sig": sig,
        }));
    }

    fn start_outbound_extend_sender(self: &Arc<Self>) {
        let conn_opt = self.outbound_extend_conn.read().unwrap().clone();
        let dest_opt = *self.outbound_extend_dest.read().unwrap();
        let udp_opt = self.media_udp.read().unwrap().clone();
        if conn_opt.is_none() && (dest_opt.is_none() || udp_opt.is_none()) {
            return;
        }
        let s_hash = self.outbound_extend_hash.load(Ordering::Relaxed);
        let cfg = self.config.read();
        let fps = cfg.display.fps;
        let br = cfg.display.bitrate_mbps;
        let target_mon_w = {
            let hid = self.extend_host_id.read().unwrap().clone().unwrap_or_default();
            let mid = self.extend_monitor_id.read().unwrap().clone().unwrap_or_else(|| "1".into());
            let peers_guard = self.peers.read().unwrap();
            peers_guard
                .get(&hid)
                .and_then(|p| {
                    p.monitors
                        .iter()
                        .find(|m| m.id == mid)
                        .or_else(|| p.monitors.first())
                })
                .map(|m| m.phys_w.max(m.width).clamp(1280, 3840) as u32)
                .unwrap_or(2560)
        };
        let live_max_w = self.outbound_max_width.clone();
        live_max_w.store(target_mon_w, Ordering::Relaxed);
        let mut cur_max_w = target_mon_w;
        let force_idr = self.outbound_force_idr.clone();
        force_idr.store(true, Ordering::Relaxed);
        let mut enc_opt: Option<MfH264Encoder> = None;
        let mut last_cong_idr = Instant::now() - Duration::from_secs(1);
        let eng_tx = self.clone();

        if let Ok(cap) = WgcMonitorCapturer::start("1".into(), fps, move |bgra, stride, w, h, _| {
            if enc_opt.is_none() {
                enc_opt = MfH264Encoder::new_with_cap(w, h, fps, br, cur_max_w).ok();
            }
            if let Some(ref mut enc) = enc_opt {
                let want_max_w = live_max_w.load(Ordering::Relaxed);
                if want_max_w != cur_max_w {
                    cur_max_w = want_max_w;
                    enc.update_max_width(cur_max_w);
                }
                if force_idr.swap(false, Ordering::Relaxed) {
                    enc.force_keyframe();
                }
                if let Some((annex_b, is_key)) = enc.encode_bgra(bgra, stride, w, h) {
                    let sent = if let Some(ref c) = conn_opt {
                        let ok = c.send_video_frame(s_hash, &annex_b, is_key);
                        if !ok && last_cong_idr.elapsed() >= Duration::from_millis(350) {
                            last_cong_idr = Instant::now();
                            enc.force_keyframe();
                        }
                        ok
                    } else if let (Some(dest), Some(ref udp)) = (dest_opt, &udp_opt) {
                        udp.send_video_annex_b(s_hash, &annex_b, is_key, dest);
                        true
                    } else {
                        false
                    };
                    if sent {
                        eng_tx.tx_frames_accum.fetch_add(1, Ordering::Relaxed);
                        eng_tx
                            .tx_bytes_accum
                            .fetch_add(annex_b.len() as u64, Ordering::Relaxed);
                    }
                }
            }
        }) {
            *self.outbound_capture.lock().unwrap() = Some(cap);
        }
    }

    pub fn stop_extend_session(&self, notify: bool) {
        if notify {
            if let Some(ref hid) = *self.extend_host_id.read().unwrap() {
                self.send_to_peer(
                    hid,
                    &json!({"type": "extend_leave", "deviceId": self.config.read().device_id}),
                );
            }
        }
        *self.extend_status.write().unwrap() = "idle".into();
        *self.extend_host_id.write().unwrap() = None;
        self.extend_host_peeked.store(false, Ordering::Relaxed);
        *self.outbound_extend_conn.write().unwrap() = None;
        self.outbound_extend_hash.store(0, Ordering::SeqCst);
        if let Ok(mut c) = self.outbound_capture.lock() {
            *c = None;
        }
        self.sync_power_state();
    }

    pub fn initiate_remote(self: &Arc<Self>, peer: &PeerSnapshot, monitor_id: Option<String>) {
        let cfg = self.config.read();
        if peer.require_pin && !cfg.trusted_peers.contains_key(&peer.device_id) {
            *self.pin_error_code.write().unwrap() = None;
            *self.pending_pin_peer.write().unwrap() = Some((peer.clone(), "remote".into()));
            return;
        }
        let Some(conn) = self.connect_or_reuse(peer) else {
            return;
        };
        let chosen_mon = monitor_id
            .or_else(|| peer.monitors.first().map(|m| m.id.clone()))
            .unwrap_or_else(|| "1".into());
        let sid = format!("remote:{}:{}", cfg.device_id, now_ms());
        let s_hash = fnv1a_hash32(&sid);
        self.remote_session_hash.store(s_hash, Ordering::SeqCst);
        *self.remote_target.write().unwrap() = Some(peer.clone());
        *self.remote_session_id.write().unwrap() = Some(sid.clone());
        *self.remote_monitor_id.write().unwrap() = Some(chosen_mon.clone());
        self.sync_power_state();
        *self.remote_cursor_shape.write().unwrap() = "default".into();
        *self.remote_latest_frame.lock().unwrap() = None;
        *self.remote_last_idr.lock().unwrap() = None;
        self.remote_wait_idr.store(true, Ordering::Relaxed);
        if let Ok(mut d) = self.remote_decoder.lock() {
            if let Some(ref mut dec) = *d {
                dec.flush();
            }
        }

        let m_port = self
            .media_udp
            .read()
            .unwrap()
            .as_ref()
            .map(|u| u.bound_port())
            .unwrap_or(42891);
        let fps = cfg.display.fps;
        let br = cfg.display.bitrate_mbps;

        if let Ok(player) = self.audio_player.lock() {
            player.set_muted(true);
        }
        if let Ok(dest) = format!("{}:{}", peer.ip, peer.media_port).parse::<SocketAddr>() {
            if let Some(ref udp) = *self.media_udp.read().unwrap() {
                udp.send_punch(dest);
            }
        }

        let ts = now_ms() as i64;
        let sig = cfg
            .trusted_peers
            .get(&peer.device_id)
            .map(|tp| hmac_sign_hex(&tp.shared_secret, &format!("{}:{}", cfg.device_id, ts)))
            .unwrap_or_default();
        conn.send_json(&json!({
            "type": "remote_start",
            "sessionId": sid,
            "monitorId": chosen_mon,
            "mediaPort": m_port,
            "fps": fps,
            "bitrateMbps": br,
            "streamAudio": false,
            "muteTargetSpeakers": cfg.remote_options.mute_target_speakers,
            "deviceId": cfg.device_id,
            "deviceName": cfg.device_name,
            "ts": ts,
            "sig": sig,
        }));

        if cfg.remote_options.sync_clipboard {
            if let Some(clip) = input_win32::read_clipboard_text() {
                conn.send_json(&json!({"type": "clipboard_sync", "text": clip}));
            }
        }
        self.refresh_remote_files("downloads", "");
    }

    pub fn stop_remote_session(&self) {
        if let Some(ref peer) = *self.remote_target.read().unwrap() {
            self.send_to_peer(
                &peer.device_id,
                &json!({"type": "input_event", "kind": "reset_modifiers"}),
            );
            if let Some(ref sid) = *self.remote_session_id.read().unwrap() {
                self.send_to_peer(&peer.device_id, &json!({"type": "remote_stop", "sessionId": sid}));
            }
        }
        self.remote_session_hash.store(0, Ordering::SeqCst);
        *self.remote_target.write().unwrap() = None;
        *self.remote_session_id.write().unwrap() = None;
        *self.remote_latest_frame.lock().unwrap() = None;
        *self.remote_last_idr.lock().unwrap() = None;
        self.sync_power_state();
    }

    pub fn refresh_remote_files(self: &Arc<Self>, root_key: &str, sub_path: &str) {
        let Some(peer) = self.remote_target.read().unwrap().clone() else {
            return;
        };
        let Ok(addr) = format!("{}:{}", peer.ip, peer.ctrl_port).parse::<SocketAddr>() else {
            return;
        };
        self.remote_dir_loading.store(true, Ordering::Relaxed);
        let eng = self.clone();
        let rk = root_key.to_string();
        let sp = sub_path.to_string();
        let _ = thread::spawn(move || {
            if let Ok(list) = crate::files::fetch_remote_directory(&eng.config, &peer.device_id, addr, &rk, &sp) {
                *eng.remote_dir_entries.write().unwrap() = list;
            }
            eng.remote_dir_loading.store(false, Ordering::Relaxed);
        });
    }
}

fn write_http_json(stream: &mut TcpStream, status: &str, val: &Value) {
    let body = serde_json::to_vec(val).unwrap_or_default();
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
}

fn detect_local_ipv4s() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(sock) = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)) {
        if sock.connect("192.168.1.1:80").is_ok() {
            if let Ok(local) = sock.local_addr() {
                let ip = local.ip().to_string();
                if ip != "127.0.0.1" && ip != "0.0.0.0" {
                    out.push(ip);
                }
            }
        }
    }
    out
}
