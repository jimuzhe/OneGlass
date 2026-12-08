use crate::config::{hmac_sign_hex, now_ms, random_hex, resolve_locale, tr, tr_vars};
use crate::files::{
    fetch_remote_directory, parse_query_map, percent_encode, pull_remote_file_streaming,
    send_local_file_streaming, TransferProgress,
};
use crate::generated_i18n::{
    LINK_APP_STORE_REVIEW, LINK_PRIVACY, LINK_SUPPORT, LINK_WEBSITE, LINK_WIN_DOWNLOAD,
};
use crate::hub::HubEngine;
use crate::input_win32::{open_external_target, write_clipboard_text};
use crate::webview_host::{
    is_main_fullscreen, is_main_maximized, post_window_cmd, WM_APP_CLOSE, WM_APP_DRAG,
    WM_APP_FULLSCREEN, WM_APP_MAXIMIZE, WM_APP_MINIMIZE,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

static INDEX_HTML: &[u8] = include_bytes!("../ui/index.html");
static STAGE_HTML: &[u8] = include_bytes!("../ui/stage.html");
static STYLES_CSS: &[u8] = include_bytes!("../ui/styles.css");
static APP_WIN_JS: &[u8] = include_bytes!("../ui/app_win.js");
static STAGE_WIN_JS: &[u8] = include_bytes!("../ui/stage_win.js");
static LOCALES_JSON: &[u8] = include_bytes!("../../protocol/locales.json");
static SKY_JPG: &[u8] = include_bytes!("../../assets/screen-sky.jpg");
static ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

pub fn start_local_ui_server(hub: Arc<HubEngine>) -> Result<u16, String> {
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Local UI bind failed: {}", e))?;
    let port = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .port();

    thread::Builder::new()
        .name("og-ui-bridge".into())
        .spawn(move || {
            for incoming in listener.incoming().flatten() {
                let h = hub.clone();
                let _ = thread::spawn(move || handle_ui_conn(incoming, h));
            }
        })
        .map_err(|e| e.to_string())?;

    Ok(port)
}

fn handle_ui_conn(mut stream: TcpStream, hub: Arc<HubEngine>) {
    let _ = stream.set_nodelay(true);
    let mut hdr = Vec::with_capacity(2048);
    let mut buf = [0u8; 2048];
    let body_prefix;
    loop {
        let Ok(n) = stream.read(&mut buf) else { return };
        if n == 0 {
            return;
        }
        hdr.extend_from_slice(&buf[..n]);
        if let Some(pos) = hdr.windows(4).position(|w| w == b"\r\n\r\n") {
            body_prefix = hdr[pos + 4..].to_vec();
            hdr.truncate(pos);
            break;
        }
        if hdr.len() > 32_768 {
            return;
        }
    }

    let head_str = String::from_utf8_lossy(&hdr);
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_path = parts.next().unwrap_or("/");
    let (path, query) = raw_path.split_once('?').unwrap_or((raw_path, ""));

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    match (method, path) {
        ("GET", "/") | ("GET", "/index.html") => {
            write_static(&mut stream, "text/html; charset=utf-8", INDEX_HTML);
        }
        ("GET", "/stage.html") => {
            write_static(&mut stream, "text/html; charset=utf-8", STAGE_HTML);
        }
        ("GET", "/styles.css") => {
            write_static(&mut stream, "text/css; charset=utf-8", STYLES_CSS);
        }
        ("GET", "/app_win.js") => {
            write_static(&mut stream, "application/javascript; charset=utf-8", APP_WIN_JS);
        }
        ("GET", "/stage_win.js") => {
            write_static(&mut stream, "application/javascript; charset=utf-8", STAGE_WIN_JS);
        }
        ("GET", "/locales.json") => {
            write_static(&mut stream, "application/json; charset=utf-8", LOCALES_JSON);
        }
        ("GET", "/assets/screen-sky.jpg") => {
            write_static(&mut stream, "image/jpeg", SKY_JPG);
        }
        ("GET", "/assets/icon.png") => {
            write_static(&mut stream, "image/png", ICON_PNG);
        }
        ("GET", "/ui-state") => {
            let state = build_ui_state(&hub);
            write_json(&mut stream, "200 OK", &state);
        }
        ("GET", "/ui-stream/remote") => {
            serve_h264_stream(&mut stream, &hub, false);
        }
        ("GET", "/ui-stream/stage") => {
            serve_h264_stream(&mut stream, &hub, true);
        }
        ("POST", "/ui-upload-drop") => {
            handle_dropped_file_stream(&mut stream, &hub, query, &headers, &body_prefix);
        }
        ("POST", "/ui-api") => {
            let content_len = headers
                .get("content-length")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            let mut body = body_prefix;
            while body.len() < content_len && content_len <= 1_048_576 {
                let mut tmp = [0u8; 4096];
                let want = (content_len - body.len()).min(tmp.len());
                let Ok(n) = stream.read(&mut tmp[..want]) else {
                    break;
                };
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&tmp[..n]);
            }
            let req_json: Value = serde_json::from_slice(&body).unwrap_or_else(|_| json!({}));
            let resp = dispatch_ui_rpc(&hub, &req_json);
            write_json(&mut stream, "200 OK", &resp);
        }
        _ => {
            write_json(&mut stream, "404 Not Found", &json!({"ok": false}));
        }
    }
}

fn serve_h264_stream(stream: &mut TcpStream, hub: &Arc<HubEngine>, is_stage: bool) {
    let _ = stream.set_nodelay(true);
    let hdr = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
    if stream.write_all(hdr).is_err() {
        return;
    }
    let _ = stream.flush();

    let (tx, rx) = std::sync::mpsc::sync_channel::<(bool, Vec<u8>)>(24);
    let cached_idr = if is_stage {
        hub.stage_wait_idr.store(true, Ordering::Relaxed);
        *hub.stage_h264_sub.lock().unwrap() = Some(tx);
        if let Some(ref owner) = *hub.stage_owner_peer.read().unwrap() {
            hub.send_to_peer(owner, &json!({"type": "request_idr"}));
        }
        hub.stage_last_idr.lock().unwrap().clone()
    } else {
        hub.remote_wait_idr.store(true, Ordering::Relaxed);
        *hub.remote_h264_sub.lock().unwrap() = Some(tx);
        if let Some(ref peer) = *hub.remote_target.read().unwrap() {
            hub.send_to_peer(&peer.device_id, &json!({"type": "request_idr"}));
        }
        hub.remote_last_idr.lock().unwrap().clone()
    };

    let mut wire_buf = Vec::with_capacity(256 * 1024);

    if let Some(idr) = cached_idr {
        if !idr.is_empty() {
            wire_buf.clear();
            wire_buf.extend_from_slice(&(idr.len() as u32).to_le_bytes());
            wire_buf.push(1);
            wire_buf.extend_from_slice(&idr);
            if stream.write_all(&wire_buf).is_err() {
                return;
            }
            let _ = stream.flush();
            if is_stage {
                hub.stage_wait_idr.store(false, Ordering::Relaxed);
            } else {
                hub.remote_wait_idr.store(false, Ordering::Relaxed);
            }
        }
    }

    loop {
        match rx.recv_timeout(Duration::from_millis(500)) {
            Ok((is_key, annex_b)) => {
                if annex_b.is_empty() {
                    continue;
                }
                wire_buf.clear();
                wire_buf.reserve(5 + annex_b.len());
                wire_buf.extend_from_slice(&(annex_b.len() as u32).to_le_bytes());
                wire_buf.push(if is_key { 1 } else { 0 });
                wire_buf.extend_from_slice(&annex_b);
                if stream.write_all(&wire_buf).is_err() {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Send 0-length keepalive ping so closed browser tabs break immediately on write error
                let ka = [0u8; 5];
                if stream.write_all(&ka).is_err() {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn handle_dropped_file_stream(
    ui_stream: &mut TcpStream,
    hub: &Arc<HubEngine>,
    query: &str,
    headers: &HashMap<String, String>,
    body_prefix: &[u8],
) {
    let q = parse_query_map(query);
    let target_peer = q
        .get("peerId")
        .and_then(|pid| hub.peers.read().unwrap().get(pid).cloned())
        .or_else(|| hub.remote_target.read().unwrap().clone())
        .or_else(|| {
            hub.extend_host_id
                .read()
                .unwrap()
                .as_ref()
                .and_then(|hid| hub.peers.read().unwrap().get(hid).cloned())
        });
    let Some(peer) = target_peer else {
        write_json(ui_stream, "400 Bad Request", &json!({"ok": false}));
        return;
    };
    let fname = q
        .get("name")
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "file.bin".into());
    let total_size = headers
        .get("content-length")
        .or_else(|| q.get("size"))
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let tid = random_hex(8);

    let Ok(peer_addr) = format!("{}:{}", peer.ip, peer.ctrl_port).parse::<SocketAddr>() else {
        write_json(ui_stream, "500 Internal Server Error", &json!({"ok": false}));
        return;
    };
    let Ok(mut remote_sock) = TcpStream::connect_timeout(&peer_addr, Duration::from_secs(5)) else {
        write_json(ui_stream, "502 Bad Gateway", &json!({"ok": false}));
        return;
    };

    let cfg = hub.config.read();
    let ts = now_ms().to_string();
    let sig = cfg
        .trusted_peers
        .get(&peer.device_id)
        .map(|tp| hmac_sign_hex(&tp.shared_secret, &format!("{}:{}", cfg.device_id, ts)))
        .unwrap_or_default();

    let up_req = format!(
        "POST /file/upload?name={}&size={}&tid={} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nx-oneglass-peer: {}\r\nx-oneglass-ts: {}\r\nx-oneglass-sig: {}\r\nConnection: close\r\n\r\n",
        percent_encode(&fname),
        total_size,
        tid,
        peer.ip,
        total_size,
        cfg.device_id,
        ts,
        sig
    );
    if remote_sock.write_all(up_req.as_bytes()).is_err() {
        write_json(ui_stream, "502 Bad Gateway", &json!({"ok": false}));
        return;
    }

    let start = Instant::now();
    let mut last_tick = Instant::now();
    let mut sent: u64 = 0;

    if !body_prefix.is_empty() {
        let take = if total_size > 0 {
            body_prefix.len().min(total_size as usize)
        } else {
            body_prefix.len()
        };
        let _ = remote_sock.write_all(&body_prefix[..take]);
        sent += take as u64;
    }

    let mut chunk = vec![0u8; 256 * 1024];
    while total_size > sent {
        let want = chunk.len().min((total_size - sent) as usize);
        let Ok(n) = ui_stream.read(&mut chunk[..want]) else {
            break;
        };
        if n == 0 || remote_sock.write_all(&chunk[..n]).is_err() {
            break;
        }
        sent += n as u64;
        if last_tick.elapsed() >= Duration::from_millis(120) {
            last_tick = Instant::now();
            let secs = start.elapsed().as_secs_f64().max(0.05);
            let mbps = ((sent as f64) / 1_048_576.0 / secs * 10.0).round() / 10.0;
            let pct = ((sent * 100) / total_size.max(1)).min(99) as u32;
            *hub.transfer_hud.write().unwrap() = Some(TransferProgress {
                transfer_id: tid.clone(),
                direction: "send".into(),
                file_name: fname.clone(),
                saved_path: None,
                percent: pct,
                speed_mbps: mbps,
                total_bytes: total_size,
                status: "transferring".into(),
                error_text: None,
            });
        }
    }

    let mut resp_buf = [0u8; 512];
    let n = remote_sock.read(&mut resp_buf).unwrap_or(0);
    let ok = String::from_utf8_lossy(&resp_buf[..n]).contains("200") && sent == total_size;
    let secs = start.elapsed().as_secs_f64().max(0.05);
    let mbps = ((sent as f64) / 1_048_576.0 / secs * 10.0).round() / 10.0;
    *hub.transfer_hud.write().unwrap() = Some(TransferProgress {
        transfer_id: tid,
        direction: "send".into(),
        file_name: fname,
        saved_path: None,
        percent: if ok { 100 } else { 0 },
        speed_mbps: mbps,
        total_bytes: total_size,
        status: if ok { "done".into() } else { "error".into() },
        error_text: None,
    });
    write_json(ui_stream, "200 OK", &json!({"ok": ok}));
}

fn build_ui_state(hub: &Arc<HubEngine>) -> Value {
    let cfg = hub.config.read();
    let locale = resolve_locale(&cfg.language);

    let mut peers: Vec<_> = hub.peers.read().unwrap().values().cloned().collect();
    peers.sort_by(|a, b| a.device_name.cmp(&b.device_name));
    let peers_json: Vec<Value> = peers
        .iter()
        .map(|p| {
            json!({
                "deviceId": p.device_id,
                "deviceName": p.device_name,
                "platform": p.platform,
                "ip": p.ip,
                "ctrlPort": p.ctrl_port,
                "mediaPort": p.media_port,
                "isDisplayHost": p.is_display_host,
                "requirePin": p.require_pin,
                "trusted": cfg.trusted_peers.contains_key(&p.device_id),
                "monitors": p.monitors,
                "monitorStacks": p.monitor_stacks,
            })
        })
        .collect();

    let toast_val = {
        let mut t_guard = hub.toast_msg.write().unwrap();
        if let Some((ref msg, exp)) = *t_guard {
            if now_ms() < exp {
                Some(msg.clone())
            } else {
                *t_guard = None;
                None
            }
        } else {
            None
        }
    };

    let hud_val = hub.transfer_hud.read().unwrap().as_ref().map(|h| {
        json!({
            "transferId": h.transfer_id,
            "direction": h.direction,
            "fileName": h.file_name,
            "savedPath": h.saved_path,
            "percent": h.percent,
            "speedMBps": h.speed_mbps,
            "totalBytes": h.total_bytes,
            "status": h.status,
        })
    });

    let pin_peer_val = hub
        .pending_pin_peer
        .read()
        .unwrap()
        .as_ref()
        .map(|(p, act)| {
            json!({
                "deviceId": p.device_id,
                "deviceName": p.device_name,
                "action": act,
            })
        });

    let rem_muted = hub
        .audio_player
        .lock()
        .map(|p| p.is_muted())
        .unwrap_or(true);

    json!({
        "ok": true,
        "platform": "win32",
        "isMaximized": is_main_maximized(),
        "isFullscreen": is_main_fullscreen(),
        "locale": locale,
        "config": {
            "deviceId": cfg.device_id,
            "deviceName": cfg.device_name,
            "language": cfg.language,
            "isDisplayHost": cfg.is_display_host,
            "launchAtLogin": cfg.launch_at_login,
            "preventClamshellSleep": cfg.prevent_clamshell_sleep,
            "allowRemoteAiControl": cfg.allow_remote_ai_control,
            "syncClipboard": cfg.remote_options.sync_clipboard,
            "pinCode": cfg.pin_code,
            "requirePinPairing": cfg.require_pin_pairing,
            "onboardingCompleted": cfg.onboarding_completed,
            "fps": cfg.display.fps,
            "bitrateMbps": cfg.display.bitrate_mbps,
            "displayVolume": cfg.display.display_volume,
            "adaptiveAspectFill": cfg.display.adaptive_aspect_fill,
            "remoteFillScreen": cfg.remote_options.fill_screen,
            "swapCmdCtrl": cfg.remote_options.swap_cmd_ctrl,
            "streamTargetAudio": cfg.remote_options.stream_target_audio,
            "muteTargetSpeakers": cfg.remote_options.mute_target_speakers,
        },
        "stageFillScreen": hub.stage_fill_screen.load(Ordering::Relaxed),
        "stagePeeked": hub.stage_peeked.load(Ordering::Relaxed),
        "extendHostPeeked": hub.extend_host_peeked.load(Ordering::Relaxed),
        "clamshellAwakeActive": hub.clamshell_awake_active.load(Ordering::Relaxed),
        "selfUpdateState": *hub.self_update_state.read().unwrap(),
        "selfUpdatePct": hub.self_update_pct.load(Ordering::Relaxed),
        "version": env!("CARGO_PKG_VERSION"),
        "monitors": *hub.monitors.read().unwrap(),
        "lanIps": *hub.lan_ips.read().unwrap(),
        "peers": peers_json,
        "localStacks": *hub.local_stacks.read().unwrap(),
        "stageActive": hub.stage_session_hash.load(Ordering::Relaxed) != 0,
        "extendStatus": *hub.extend_status.read().unwrap(),
        "extendHostId": *hub.extend_host_id.read().unwrap(),
        "extendMonitorId": *hub.extend_monitor_id.read().unwrap(),
        "remoteTarget": hub.remote_target.read().unwrap().as_ref().map(|p| json!({
            "deviceId": p.device_id,
            "deviceName": p.device_name,
            "platform": p.platform,
            "ip": p.ip,
            "ctrlPort": p.ctrl_port,
            "mediaPort": p.media_port,
            "monitors": p.monitors,
        })),
        "remoteMonitorId": *hub.remote_monitor_id.read().unwrap(),
        "remoteCursorShape": *hub.remote_cursor_shape.read().unwrap(),
        "remoteAudioMuted": rem_muted,
        "liveFps": hub.live_fps.load(Ordering::Relaxed),
        "liveMbps": ((hub.live_kbps.load(Ordering::Relaxed) as f64) / 100.0).round() / 10.0,
        "extendLiveFps": hub.tx_live_fps.load(Ordering::Relaxed),
        "extendLiveMbps": ((hub.tx_live_kbps.load(Ordering::Relaxed) as f64) / 100.0).round() / 10.0,
        "transferHud": hud_val,
        "toast": toast_val,
        "pendingPinPeer": pin_peer_val,
        "pinErrorCode": *hub.pin_error_code.read().unwrap(),
    })
}

fn dispatch_ui_rpc(hub: &Arc<HubEngine>, req: &Value) -> Value {
    let action = req.get("action").and_then(|v| v.as_str()).unwrap_or("");
    let locale = resolve_locale(&hub.config.read().language);

    match action {
        "win_drag" => post_window_cmd(WM_APP_DRAG, 0),
        "win_minimize" => post_window_cmd(WM_APP_MINIMIZE, 0),
        "win_maximize" => post_window_cmd(WM_APP_MAXIMIZE, 0),
        "win_close" => post_window_cmd(WM_APP_CLOSE, 0),
        "win_fullscreen" => post_window_cmd(WM_APP_FULLSCREEN, 0),
        "copy_text" => {
            if let Some(txt) = req.get("text").and_then(|v| v.as_str()) {
                write_clipboard_text(txt);
            }
            if let Some(toast) = req.get("toast").and_then(|v| v.as_str()) {
                hub.show_toast(toast.to_string());
            }
        }
        "copy_mcp_config" => {
            let exe = std::env::current_exe()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| "OneGlass.exe".into());
            let snippet = serde_json::to_string_pretty(&json!({
                "mcpServers": {
                    "oneglass": {
                        "command": exe,
                        "args": ["--mcp"]
                    }
                }
            }))
            .unwrap_or_default();
            write_clipboard_text(&snippet);
            hub.show_toast(tr(locale, "copiedMcpConfigToast").to_string());
        }
        "copy_cli_example" => {
            let exe = std::env::current_exe()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| "OneGlass.exe".into());
            write_clipboard_text(&format!("\"{}\" cli peers", exe));
            hub.show_toast(tr(locale, "copiedCliExampleToast").to_string());
        }
        "open_link" => {
            let key = req.get("key").and_then(|v| v.as_str()).unwrap_or("");
            let url = match key {
                "appStoreReview" => LINK_APP_STORE_REVIEW,
                "privacy" => LINK_PRIVACY,
                "winDownload" => LINK_WIN_DOWNLOAD,
                "website" => LINK_WEBSITE,
                _ => LINK_SUPPORT,
            };
            open_external_target(url);
        }
        "show_toast" => {
            if let Some(msg) = req.get("text").and_then(|v| v.as_str()) {
                if !msg.is_empty() {
                    hub.show_toast(msg.to_string());
                }
            }
        }
        "open_gateway" => {
            let ips = hub.lan_ips.read().unwrap().clone();
            let gw = ips
                .first()
                .and_then(|ip| {
                    let segs: Vec<&str> = ip.split('.').collect();
                    if segs.len() == 4 {
                        Some(format!("{}.{}.{}.1", segs[0], segs[1], segs[2]))
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| "192.168.1.1".into());
            open_external_target(&format!("http://{}/", gw));
        }
        "regen_pin" => {
            let new_pin = hub.config.regenerate_pin();
            return json!({"ok": true, "pinCode": new_pin});
        }
        "start_self_update" => {
            crate::updater::spawn_self_update(hub.clone());
        }
        "rescan" => {
            hub.refresh_hardware();
            hub.show_toast(tr(locale, "rescanningToast").to_string());
        }
        "add_manual_ip" => {
            if let Some(ip) = req.get("ip").and_then(|v| v.as_str()) {
                let trimmed = ip.trim().to_string();
                if !trimmed.is_empty() {
                    hub.config.update(|c| {
                        if !c.manual_peers.contains(&trimmed) {
                            c.manual_peers.push(trimmed.clone());
                        }
                    });
                    let h = hub.clone();
                    let _ = thread::spawn(move || {
                        let ok = h.probe_http_peer(&trimmed, 42890);
                        let loc = resolve_locale(&h.config.read().language);
                        let msg = if ok {
                            tr_vars(loc, "connectedPeerToast", &[("name", &trimmed)])
                        } else {
                            tr(loc, "ERR_CONNECT_FAILED").to_string()
                        };
                        h.show_toast(msg);
                    });
                }
            }
        }
        "update_config" => {
            let mut stop_host = false;
            let mut mute_spk_change: Option<bool> = None;
            let mut vol_change: Option<u32> = None;
            hub.config.update(|c| {
                if let Some(name) = req.get("deviceName").and_then(|v| v.as_str()) {
                    let t = name.trim();
                    if !t.is_empty() {
                        c.device_name = t.chars().take(40).collect();
                    }
                }
                if let Some(lang) = req.get("language").and_then(|v| v.as_str()) {
                    c.language = lang.to_string();
                }
                if let Some(host_on) = req.get("isDisplayHost").and_then(|v| v.as_bool()) {
                    c.is_display_host = host_on;
                    if !host_on {
                        stop_host = true;
                    }
                }
                if let Some(pcs) = req.get("preventClamshellSleep").and_then(|v| v.as_bool()) {
                    c.prevent_clamshell_sleep = pcs;
                }
                if let Some(ai) = req.get("allowRemoteAiControl").and_then(|v| v.as_bool()) {
                    c.allow_remote_ai_control = ai;
                }
                if let Some(lal) = req.get("launchAtLogin").and_then(|v| v.as_bool()) {
                    c.launch_at_login = lal;
                }
                if let Some(sc) = req.get("syncClipboard").and_then(|v| v.as_bool()) {
                    c.remote_options.sync_clipboard = sc;
                }
                if let Some(fps) = req.get("fps").and_then(|v| v.as_u64()) {
                    c.display.fps = fps as u32;
                }
                if let Some(br) = req.get("bitrateMbps").and_then(|v| v.as_u64()) {
                    c.display.bitrate_mbps = br as u32;
                }
                if let Some(vol) = req.get("displayVolume").and_then(|v| v.as_u64()) {
                    let clamped = (vol as u32).min(100);
                    c.display.display_volume = clamped;
                    vol_change = Some(clamped);
                }
                if let Some(af) = req.get("adaptiveAspectFill").and_then(|v| v.as_bool()) {
                    c.display.adaptive_aspect_fill = af;
                }
                if let Some(rf) = req.get("remoteFillScreen").and_then(|v| v.as_bool()) {
                    c.remote_options.fill_screen = rf;
                }
                if let Some(swap) = req.get("swapCmdCtrl").and_then(|v| v.as_bool()) {
                    c.remote_options.swap_cmd_ctrl = swap;
                }
                if let Some(aud) = req.get("streamTargetAudio").and_then(|v| v.as_bool()) {
                    c.remote_options.stream_target_audio = aud;
                }
                if let Some(ms) = req.get("muteTargetSpeakers").and_then(|v| v.as_bool()) {
                    c.remote_options.mute_target_speakers = ms;
                    mute_spk_change = Some(ms);
                }
                if let Some(rp) = req.get("requirePinPairing").and_then(|v| v.as_bool()) {
                    c.require_pin_pairing = rp;
                }
                if let Some(ob) = req.get("onboardingCompleted").and_then(|v| v.as_bool()) {
                    c.onboarding_completed = ob;
                }
            });
            hub.refresh_hardware();
            if stop_host {
                hub.pop_host_top(None);
            }
            if let Some(ms) = mute_spk_change {
                hub.set_inbound_speaker_mute(ms);
            }
            if let Some(vol) = vol_change {
                if let Ok(p) = hub.audio_player.lock() {
                    p.set_volume_percent(vol);
                }
            }
            if let Some(lal) = req.get("launchAtLogin").and_then(|v| v.as_bool()) {
                let _ = crate::input_win32::set_launch_at_login(lal);
                hub.show_toast(
                    tr(
                        locale,
                        if lal {
                            "launchAtLoginOnToast"
                        } else {
                            "launchAtLoginOffToast"
                        },
                    )
                    .to_string(),
                );
            }
            if let Some(pcs) = req.get("preventClamshellSleep").and_then(|v| v.as_bool()) {
                hub.sync_power_state();
                hub.show_toast(
                    tr(
                        locale,
                        if pcs {
                            "clamshellEnabledToast"
                        } else {
                            "clamshellDisabledToast"
                        },
                    )
                    .to_string(),
                );
            }
            if let Some(af) = req.get("adaptiveAspectFill").and_then(|v| v.as_bool()) {
                hub.stage_fill_screen.store(af, Ordering::Relaxed);
                if let Some(ref hid) = *hub.extend_host_id.read().unwrap() {
                    hub.send_to_peer(hid, &json!({"type": "extend_fill", "fillScreen": af}));
                }
                hub.show_toast(
                    tr(locale, if af { "fillModeOnToast" } else { "fillModeOffToast" }).to_string(),
                );
            }
            if let Some(rf) = req.get("remoteFillScreen").and_then(|v| v.as_bool()) {
                hub.show_toast(
                    tr(locale, if rf { "fillModeOnToast" } else { "fillModeOffToast" }).to_string(),
                );
            }
        }
        "start_extend" => {
            let pid = req.get("peerId").and_then(|v| v.as_str()).unwrap_or("");
            let mid = req.get("monitorId").and_then(|v| v.as_str()).unwrap_or("1");
            if let Some(peer) = hub.peers.read().unwrap().get(pid).cloned() {
                hub.initiate_extend(&peer, mid);
            }
        }
        "stop_extend" => hub.stop_extend_session(true),
        "pop_host_top" => {
            let mid = req.get("monitorId").and_then(|v| v.as_str());
            hub.pop_host_top(mid);
        }
        "toggle_stage_peek" => {
            hub.toggle_stage_peek();
        }
        "toggle_outbound_peek" => {
            hub.toggle_outbound_extend_peek();
        }
        "start_remote" => {
            let pid = req.get("peerId").and_then(|v| v.as_str()).unwrap_or("");
            let mid = req
                .get("monitorId")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            if let Some(peer) = hub.peers.read().unwrap().get(pid).cloned() {
                hub.initiate_remote(&peer, mid);
            }
        }
        "stop_remote" => hub.stop_remote_session(),
        "verify_pin" => {
            let code = req.get("pin").and_then(|v| v.as_str()).unwrap_or("");
            let pending = hub.pending_pin_peer.read().unwrap().clone();
            if let Some((peer, act)) = pending {
                match hub.pair_with_pin(&peer, code) {
                    Ok(()) => {
                        *hub.pending_pin_peer.write().unwrap() = None;
                        *hub.pin_error_code.write().unwrap() = None;
                        if act == "extend" {
                            let mid = peer
                                .monitors
                                .first()
                                .map(|m| m.id.clone())
                                .unwrap_or_else(|| "1".into());
                            hub.initiate_extend(&peer, &mid);
                        } else if act == "remote" {
                            hub.initiate_remote(&peer, None);
                        }
                        return json!({"ok": true});
                    }
                    Err(ec) => {
                        *hub.pin_error_code.write().unwrap() = Some(ec.clone());
                        return json!({"ok": false, "errorCode": ec});
                    }
                }
            }
        }
        "cancel_pin" => {
            *hub.pending_pin_peer.write().unwrap() = None;
            *hub.pin_error_code.write().unwrap() = None;
        }
        "toggle_remote_audio" => {
            let mut next_muted = true;
            if let Ok(player) = hub.audio_player.lock() {
                next_muted = !player.is_muted();
                player.set_muted(next_muted);
            }
            if let Some(ref peer) = *hub.remote_target.read().unwrap() {
                hub.send_to_peer(
                    &peer.device_id,
                    &json!({"type": "remote_audio", "enabled": !next_muted}),
                );
            }
            return json!({"ok": true, "muted": next_muted});
        }
        "reconfig_quality" => {
            let fps = req.get("fps").and_then(|v| v.as_u64()).unwrap_or(60) as u32;
            let br = req.get("bitrateMbps").and_then(|v| v.as_u64()).unwrap_or(35) as u32;
            hub.config.update(|c| {
                c.display.fps = fps;
                c.display.bitrate_mbps = br;
            });
            if let Some(ref peer) = *hub.remote_target.read().unwrap() {
                hub.send_to_peer(
                    &peer.device_id,
                    &json!({"type": "stream_reconfig", "fps": fps, "bitrateMbps": br}),
                );
            }
            hub.show_toast(tr_vars(
                locale,
                "switchedQualityToast",
                &[("fps", &fps.to_string()), ("mbps", &br.to_string())],
            ));
        }
        "remote_move" => {
            let nx = req.get("nx").and_then(|v| v.as_f64()).unwrap_or(0.5);
            let ny = req.get("ny").and_then(|v| v.as_f64()).unwrap_or(0.5);
            let s_hash = hub.remote_session_hash.load(Ordering::Relaxed);
            if s_hash != 0 {
                if let Some(ref peer) = *hub.remote_target.read().unwrap() {
                    if let Some(conn) = hub.connections.read().unwrap().get(&peer.device_id).cloned() {
                        conn.send_pointer_move(s_hash, false, nx, ny);
                    }
                    if let Ok(dest) = format!("{}:{}", peer.ip, peer.media_port).parse() {
                        if let Some(ref udp) = *hub.media_udp.read().unwrap() {
                            udp.send_pointer_move(s_hash, false, nx, ny, dest);
                        }
                    }
                }
            }
        }
        "remote_input" => {
            if let Some(ref peer) = *hub.remote_target.read().unwrap() {
                if let Some(ev) = req.get("event") {
                    let mut payload = ev.clone();
                    if let Some(obj) = payload.as_object_mut() {
                        obj.insert("type".into(), json!("input_event"));
                    }
                    hub.send_to_peer(&peer.device_id, &payload);
                }
            }
        }
        "stage_move" => {
            let nx = req.get("nx").and_then(|v| v.as_f64()).unwrap_or(0.5);
            let ny = req.get("ny").and_then(|v| v.as_f64()).unwrap_or(0.5);
            let s_hash = hub.stage_session_hash.load(Ordering::Relaxed);
            if s_hash != 0 {
                if let Some(ref owner) = *hub.stage_owner_peer.read().unwrap() {
                    if let Some(conn) = hub.connections.read().unwrap().get(owner).cloned() {
                        conn.send_pointer_move(s_hash, true, nx, ny);
                    }
                    if let Some(peer) = hub.peers.read().unwrap().get(owner).cloned() {
                        if let Ok(dest) = format!("{}:{}", peer.ip, peer.media_port).parse() {
                            if let Some(ref udp) = *hub.media_udp.read().unwrap() {
                                udp.send_pointer_move(s_hash, true, nx, ny, dest);
                            }
                        }
                    }
                }
            }
        }
        "request_idr" => {
            if let Some(ref peer) = *hub.remote_target.read().unwrap() {
                hub.send_to_peer(&peer.device_id, &json!({"type": "request_idr"}));
            }
            if let Some(ref owner) = *hub.stage_owner_peer.read().unwrap() {
                hub.send_to_peer(owner, &json!({"type": "request_idr"}));
            }
        }
        "decoder_cap_fallback" => {
            if let Some(ref peer) = *hub.remote_target.read().unwrap() {
                hub.send_to_peer(
                    &peer.device_id,
                    &json!({"type": "stream_downshift", "maxWidth": 2560}),
                );
            }
            if let Some(ref owner) = *hub.stage_owner_peer.read().unwrap() {
                hub.send_to_peer(
                    owner,
                    &json!({"type": "stream_downshift", "maxWidth": 2560}),
                );
            }
        }
        "stage_input" => {
            if let Some(ref owner) = *hub.stage_owner_peer.read().unwrap() {
                if let Some(ev) = req.get("event") {
                    let mut payload = ev.clone();
                    if let Some(obj) = payload.as_object_mut() {
                        obj.insert("type".into(), json!("input_event"));
                        obj.insert("target".into(), json!("virtual"));
                    }
                    hub.send_to_peer(owner, &payload);
                }
            }
        }
        "list_remote_dir" => {
            let root = req.get("root").and_then(|v| v.as_str()).unwrap_or("downloads");
            let sub = req.get("sub").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(peer) = hub.remote_target.read().unwrap().clone() {
                if let Ok(addr) = format!("{}:{}", peer.ip, peer.ctrl_port).parse::<SocketAddr>() {
                    if let Ok(entries) =
                        fetch_remote_directory(&hub.config, &peer.device_id, addr, root, sub)
                    {
                        return json!({"ok": true, "entries": entries});
                    }
                }
            }
            return json!({"ok": false, "entries": []});
        }
        "pick_and_send_files" => {
            let target_peer = req
                .get("peerId")
                .and_then(|v| v.as_str())
                .and_then(|pid| hub.peers.read().unwrap().get(pid).cloned())
                .or_else(|| hub.remote_target.read().unwrap().clone())
                .or_else(|| {
                    hub.extend_host_id
                        .read()
                        .unwrap()
                        .as_ref()
                        .and_then(|hid| hub.peers.read().unwrap().get(hid).cloned())
                });
            let Some(peer) = target_peer else {
                return json!({"ok": false});
            };
            let cfg_snap = hub.config.read();
            if peer.require_pin && !cfg_snap.trusted_peers.contains_key(&peer.device_id) {
                *hub.pin_error_code.write().unwrap() = None;
                *hub.pending_pin_peer.write().unwrap() = Some((peer, "send_files".into()));
                return json!({"ok": false, "needPin": true});
            }
            let Ok(addr) = format!("{}:{}", peer.ip, peer.ctrl_port).parse::<SocketAddr>() else {
                return json!({"ok": false});
            };
            let title = tr(locale, "dialogPickFilesTitle").to_string();
            let h = hub.clone();
            let _ = thread::spawn(move || {
                if let Some(files) = rfd::FileDialog::new().set_title(&title).pick_files() {
                    for p in files {
                        send_local_file_streaming(&h.config, &peer.device_id, addr, &p, |prog| {
                            *h.transfer_hud.write().unwrap() = Some(prog);
                        });
                    }
                }
            });
        }
        "pull_remote_file" => {
            let root = req
                .get("root")
                .and_then(|v| v.as_str())
                .unwrap_or("downloads")
                .to_string();
            let rel = req
                .get("rel")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if let Some(peer) = hub.remote_target.read().unwrap().clone() {
                if let Ok(addr) = format!("{}:{}", peer.ip, peer.ctrl_port).parse::<SocketAddr>() {
                    let h = hub.clone();
                    let _ = thread::spawn(move || {
                        pull_remote_file_streaming(
                            &h.config,
                            &peer.device_id,
                            addr,
                            &root,
                            &rel,
                            |prog| {
                                *h.transfer_hud.write().unwrap() = Some(prog);
                            },
                        );
                    });
                }
            }
        }
        "dismiss_hud" => {
            *hub.transfer_hud.write().unwrap() = None;
        }
        "reveal_saved" => {
            let sp_opt = hub
                .transfer_hud
                .read()
                .unwrap()
                .as_ref()
                .and_then(|h| h.saved_path.clone());
            if let Some(sp) = sp_opt {
                if let Some(parent) = std::path::Path::new(&sp).parent() {
                    open_external_target(&parent.to_string_lossy());
                }
            }
            *hub.transfer_hud.write().unwrap() = None;
        }
        _ => {}
    }

    json!({"ok": true})
}

fn write_static(stream: &mut TcpStream, mime: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        mime,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn write_json(stream: &mut TcpStream, status: &str, val: &Value) {
    let body = serde_json::to_vec(val).unwrap_or_default();
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        status,
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
}
