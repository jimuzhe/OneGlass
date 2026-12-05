use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread;

pub const MAX_PAYLOAD_BYTES: usize = 1360;

pub enum MediaIncomingEvent {
    VideoFrame {
        session_hash: u32,
        annex_b: Vec<u8>,
        is_keyframe: bool,
    },
    NeedKeyframe {
        session_hash: u32,
    },
    AudioPcm {
        session_hash: u32,
        pcm_bytes: Vec<u8>,
        stereo_frames: usize,
        sample_rate: u32,
    },
    PointerMove {
        session_hash: u32,
        is_virtual: bool,
        nx: f64,
        ny: f64,
    },
}

struct PartialFrame {
    frame_seq: u32,
    total: usize,
    is_key: bool,
    received_count: usize,
    chunks: Vec<Option<Vec<u8>>>,
}

pub struct MediaDatagramSocket {
    sock: UdpSocket,
    bound_port: u16,
    running: Arc<AtomicBool>,
    video_seq: AtomicU32,
    audio_seq: AtomicU32,
    pointer_seq: AtomicU32,
}

impl MediaDatagramSocket {
    pub fn bind_and_start<F>(preferred_port: u16, on_event: F) -> Result<Arc<Self>, String>
    where
        F: Fn(MediaIncomingEvent) + Send + 'static,
    {
        let sock = UdpSocket::bind(("0.0.0.0", preferred_port))
            .or_else(|_| UdpSocket::bind(("0.0.0.0", 0)))
            .map_err(|e| format!("UDP bind failed: {}", e))?;

        configure_udp_buffers(&sock);
        let bound_port = sock.local_addr().map(|a| a.port()).unwrap_or(preferred_port);
        let recv_sock = sock
            .try_clone()
            .map_err(|e| format!("UDP clone failed: {}", e))?;

        let running = Arc::new(AtomicBool::new(true));
        let run_flag = running.clone();

        thread::Builder::new()
            .name("og-media-udp".into())
            .spawn(move || {
                receive_loop(recv_sock, run_flag, on_event);
            })
            .map_err(|e| format!("UDP thread spawn failed: {}", e))?;

        Ok(Arc::new(Self {
            sock,
            bound_port,
            running,
            video_seq: AtomicU32::new(1),
            audio_seq: AtomicU32::new(1),
            pointer_seq: AtomicU32::new(1),
        }))
    }

    pub fn bound_port(&self) -> u16 {
        self.bound_port
    }

    pub fn stop(&self) {
        self.running.store(false, Ordering::SeqCst);
    }

    pub fn send_video_annex_b(
        &self,
        session_hash: u32,
        annex_b: &[u8],
        is_keyframe: bool,
        dest: SocketAddr,
    ) {
        if annex_b.is_empty() {
            return;
        }
        let f_seq = self.video_seq.fetch_add(1, Ordering::Relaxed);
        let total_bytes = annex_b.len();
        let frag_total = (total_bytes + MAX_PAYLOAD_BYTES - 1) / MAX_PAYLOAD_BYTES;
        if frag_total == 0 || frag_total > 2048 {
            return;
        }

        let mut pkt = [0u8; 16 + MAX_PAYLOAD_BYTES];
        pkt[0] = 0x4F; // 'O'
        pkt[1] = 0x47; // 'G'
        pkt[2] = 0x01; // Video
        pkt[4..8].copy_from_slice(&session_hash.to_le_bytes());
        pkt[8..12].copy_from_slice(&f_seq.to_le_bytes());
        pkt[14..16].copy_from_slice(&(frag_total as u16).to_le_bytes());

        for idx in 0..frag_total {
            let start = idx * MAX_PAYLOAD_BYTES;
            let take = MAX_PAYLOAD_BYTES.min(total_bytes - start);
            let mut flags: u8 = if is_keyframe { 0x01 } else { 0x00 };
            if idx + 1 == frag_total {
                flags |= 0x02;
            }
            pkt[3] = flags;
            pkt[12..14].copy_from_slice(&(idx as u16).to_le_bytes());
            pkt[16..16 + take].copy_from_slice(&annex_b[start..start + take]);
            let _ = self.sock.send_to(&pkt[..16 + take], dest);
        }
    }

    pub fn send_audio_stereo_i16(
        &self,
        session_hash: u32,
        pcm_i16_le: &[u8],
        stereo_frames: usize,
        sample_rate: u32,
        dest: SocketAddr,
    ) {
        if stereo_frames == 0 || stereo_frames > 340 || pcm_i16_le.len() < stereo_frames * 4 {
            return;
        }
        let seq = self.audio_seq.fetch_add(1, Ordering::Relaxed);
        let byte_len = stereo_frames * 4;
        let mut pkt = vec![0u8; 16 + byte_len];
        pkt[0] = 0x4F;
        pkt[1] = 0x47;
        pkt[2] = 0x02;
        pkt[3] = 2;
        pkt[4..8].copy_from_slice(&session_hash.to_le_bytes());
        pkt[8..12].copy_from_slice(&seq.to_le_bytes());
        let sr_div = (sample_rate / 100).max(80) as u16;
        pkt[12..14].copy_from_slice(&sr_div.to_le_bytes());
        pkt[14..16].copy_from_slice(&(stereo_frames as u16).to_le_bytes());
        pkt[16..16 + byte_len].copy_from_slice(&pcm_i16_le[..byte_len]);
        let _ = self.sock.send_to(&pkt, dest);
    }

    pub fn send_pointer_move(
        &self,
        session_hash: u32,
        is_virtual: bool,
        nx: f64,
        ny: f64,
        dest: SocketAddr,
    ) {
        let seq = self.pointer_seq.fetch_add(1, Ordering::Relaxed);
        let cx = (nx.clamp(0.0, 1.0) * 65535.0) as u16;
        let cy = (ny.clamp(0.0, 1.0) * 65535.0) as u16;
        let mut pkt = [0u8; 16];
        pkt[0] = 0x4F;
        pkt[1] = 0x47;
        pkt[2] = 0x03;
        pkt[3] = if is_virtual { 1 } else { 0 };
        pkt[4..8].copy_from_slice(&session_hash.to_le_bytes());
        pkt[8..12].copy_from_slice(&seq.to_le_bytes());
        pkt[12..14].copy_from_slice(&cx.to_le_bytes());
        pkt[14..16].copy_from_slice(&cy.to_le_bytes());
        let _ = self.sock.send_to(&pkt, dest);
    }

    pub fn send_punch(&self, dest: SocketAddr) {
        let mut pkt = [0u8; 16];
        pkt[0] = 0x4F;
        pkt[1] = 0x47;
        pkt[2] = 0x00;
        let _ = self.sock.send_to(&pkt, dest);
        let _ = self.sock.send_to(&pkt, dest);
    }
}

fn receive_loop<F>(sock: UdpSocket, running: Arc<AtomicBool>, on_event: F)
where
    F: Fn(MediaIncomingEvent),
{
    let _ = sock.set_read_timeout(Some(std::time::Duration::from_millis(250)));
    let mut buf = [0u8; 2048];
    let mut partials: HashMap<u32, PartialFrame> = HashMap::new();
    let mut last_completed: HashMap<u32, u32> = HashMap::new();
    let mut last_pointer_seq: HashMap<u32, u32> = HashMap::new();

    while running.load(Ordering::Relaxed) {
        let n = match sock.recv_from(&mut buf) {
            Ok((n, _)) => n,
            Err(_) => continue,
        };
        if n < 16 || buf[0] != 0x4F || buf[1] != 0x47 {
            continue;
        }
        let pkt_type = buf[2];
        let flags = buf[3];
        let s_hash = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        let seq = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]);
        let arg_a = u16::from_le_bytes([buf[12], buf[13]]);
        let arg_b = u16::from_le_bytes([buf[14], buf[15]]);

        if pkt_type == 0x03 {
            if let Some(&prev) = last_pointer_seq.get(&s_hash) {
                if seq <= prev && prev.wrapping_sub(seq) < 100_000 {
                    continue;
                }
            }
            last_pointer_seq.insert(s_hash, seq);
            let nx = (arg_a as f64) / 65535.0;
            let ny = (arg_b as f64) / 65535.0;
            on_event(MediaIncomingEvent::PointerMove {
                session_hash: s_hash,
                is_virtual: (flags & 0x01) != 0,
                nx,
                ny,
            });
        } else if pkt_type == 0x02 && n > 16 {
            on_event(MediaIncomingEvent::AudioPcm {
                session_hash: s_hash,
                pcm_bytes: buf[16..n].to_vec(),
                stereo_frames: arg_b as usize,
                sample_rate: (arg_a as u32) * 100,
            });
        } else if pkt_type == 0x01 && n > 16 {
            let frag_idx = arg_a as usize;
            let frag_total = arg_b as usize;
            if frag_total == 0 || frag_idx >= frag_total || frag_total > 2048 {
                continue;
            }
            let is_key = (flags & 0x01) != 0;
            let slice = buf[16..n].to_vec();

            if frag_total == 1 {
                if let Some(&prev_seq) = last_completed.get(&s_hash) {
                    if seq != prev_seq.wrapping_add(1) && !is_key {
                        on_event(MediaIncomingEvent::NeedKeyframe {
                            session_hash: s_hash,
                        });
                    }
                }
                last_completed.insert(s_hash, seq);
                on_event(MediaIncomingEvent::VideoFrame {
                    session_hash: s_hash,
                    annex_b: slice,
                    is_keyframe: is_key,
                });
                continue;
            }

            let replace_partial = match partials.get(&s_hash) {
                None => true,
                Some(pf) => pf.frame_seq != seq || pf.total != frag_total,
            };
            if replace_partial {
                if let Some(prev_pf) = partials.get(&s_hash) {
                    if prev_pf.received_count < prev_pf.total {
                        on_event(MediaIncomingEvent::NeedKeyframe {
                            session_hash: s_hash,
                        });
                    }
                }
                partials.insert(
                    s_hash,
                    PartialFrame {
                        frame_seq: seq,
                        total: frag_total,
                        is_key,
                        received_count: 0,
                        chunks: vec![None; frag_total],
                    },
                );
            }

            let mut complete_frame: Option<(Vec<u8>, bool)> = None;
            if let Some(pf) = partials.get_mut(&s_hash) {
                if pf.chunks[frag_idx].is_none() {
                    pf.chunks[frag_idx] = Some(slice);
                    pf.received_count += 1;
                }
                if pf.received_count == pf.total {
                    let total_cap: usize =
                        pf.chunks.iter().filter_map(|c| c.as_ref().map(|v| v.len())).sum();
                    let mut full = Vec::with_capacity(total_cap);
                    for ch in pf.chunks.iter_mut() {
                        if let Some(bytes) = ch.take() {
                            full.extend_from_slice(&bytes);
                        }
                    }
                    complete_frame = Some((full, pf.is_key));
                }
            }

            if let Some((full_bytes, key)) = complete_frame {
                partials.remove(&s_hash);
                if let Some(&prev_seq) = last_completed.get(&s_hash) {
                    if seq != prev_seq.wrapping_add(1) && !key {
                        on_event(MediaIncomingEvent::NeedKeyframe {
                            session_hash: s_hash,
                        });
                    }
                }
                last_completed.insert(s_hash, seq);
                on_event(MediaIncomingEvent::VideoFrame {
                    session_hash: s_hash,
                    annex_b: full_bytes,
                    is_keyframe: key,
                });
            }
        }
    }
}

fn configure_udp_buffers(sock: &UdpSocket) {
    #[cfg(windows)]
    unsafe {
        use std::os::windows::io::AsRawSocket;
        use windows::Win32::Networking::WinSock::{
            setsockopt, WSAIoctl, SOCKET, SOL_SOCKET, SO_RCVBUF, SO_SNDBUF,
        };
        let raw = SOCKET(sock.as_raw_socket() as usize);
        let buf_sz: i32 = 4 * 1024 * 1024;
        let bytes = std::slice::from_raw_parts(&buf_sz as *const i32 as *const u8, 4);
        let _ = setsockopt(raw, SOL_SOCKET, SO_RCVBUF, Some(bytes));
        let _ = setsockopt(raw, SOL_SOCKET, SO_SNDBUF, Some(bytes));

        // Disable SIO_UDP_CONNRESET (0x9800000C) on Windows
        const SIO_UDP_CONNRESET_CODE: u32 = 0x9800_000C;
        let mut new_behavior: u32 = 0;
        let mut bytes_returned: u32 = 0;
        let _ = WSAIoctl(
            raw,
            SIO_UDP_CONNRESET_CODE,
            Some(&mut new_behavior as *mut u32 as *const _),
            4,
            None,
            0,
            &mut bytes_returned,
            None,
            None,
        );
    }
    #[cfg(not(windows))]
    {
        let _ = sock;
    }
}
