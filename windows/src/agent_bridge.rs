use crate::config::{hmac_sign_hex, hmac_verify_hex, now_ms, ConfigStore};
use crate::files::{parse_query_map, percent_encode};
use crate::hub::HubEngine;
use crate::input_win32;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_OUTPUT_BYTES: usize = 512 * 1024;

// =============================================================================
// Target-Side (Computer B) Remote AI Agent Bridge HTTP Endpoints (/agent/*)
// =============================================================================

pub fn serve_agent_http(
    hub: &HubEngine,
    stream: &mut TcpStream,
    method: &str,
    full_path: &str,
    headers: &HashMap<String, String>,
    body_prefix: &[u8],
) {
    let peer_id = headers.get("x-oneglass-peer").map(|s| s.as_str()).unwrap_or("");
    let ts = headers.get("x-oneglass-ts").map(|s| s.as_str()).unwrap_or("0");
    let sig = headers.get("x-oneglass-sig").map(|s| s.as_str()).unwrap_or("");
    let cfg = hub.config.read();

    let authed = cfg
        .trusted_peers
        .get(peer_id)
        .map(|tp| hmac_verify_hex(&tp.shared_secret, peer_id, ts, sig))
        .unwrap_or(false);
    if !authed {
        write_json(
            stream,
            "401 Unauthorized",
            &json!({"ok": false, "errorCode": "ERR_AUTH_REQUIRED"}),
        );
        return;
    }
    if !cfg.allow_remote_ai_control {
        write_json(
            stream,
            "403 Forbidden",
            &json!({"ok": false, "errorCode": "ERR_AI_CONTROL_DISABLED"}),
        );
        return;
    }

    let (path_only, query_str) = full_path.split_once('?').unwrap_or((full_path, ""));
    let q = parse_query_map(query_str);
    let content_len = headers
        .get("content-length")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0)
        .min(MAX_BODY_BYTES);

    if method == "POST" && path_only == "/agent/exec" {
        let body = read_exact_body(stream, body_prefix, content_len);
        let Ok(val) = serde_json::from_slice::<Value>(&body) else {
            write_json(stream, "400 Bad Request", &json!({"ok": false, "error": "Invalid JSON"}));
            return;
        };
        let cmd = val.get("command").and_then(|v| v.as_str()).unwrap_or("");
        if cmd.is_empty() {
            write_json(stream, "400 Bad Request", &json!({"ok": false, "error": "Missing command"}));
            return;
        }
        let cwd = val.get("cwd").and_then(|v| v.as_str());
        let shell = val.get("shell").and_then(|v| v.as_str()).unwrap_or("auto");
        let timeout_sec = val
            .get("timeoutSec")
            .and_then(|v| v.as_u64())
            .unwrap_or(30)
            .clamp(1, 120);
        let res = run_shell_command(cmd, cwd, shell, timeout_sec);
        write_json(stream, "200 OK", &res);
        return;
    }

    if method == "GET" && path_only == "/agent/screenshot" {
        let mon_id = q.get("monitorId").map(|s| s.as_str()).unwrap_or("1");
        let max_w = q
            .get("maxWidth")
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(1280)
            .clamp(320, 3840);
        if let Some((jpeg, w, h)) = input_win32::capture_monitor_jpeg(mon_id, max_w) {
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nX-OneGlass-Width: {}\r\nX-OneGlass-Height: {}\r\nConnection: close\r\n\r\n",
                jpeg.len(),
                w,
                h
            );
            let _ = stream.write_all(hdr.as_bytes());
            let _ = stream.write_all(&jpeg);
        } else {
            write_json(
                stream,
                "500 Internal Server Error",
                &json!({"ok": false, "errorCode": "ERR_NO_CAPTURE_SOURCE"}),
            );
        }
        return;
    }

    if method == "POST" && path_only == "/agent/input" {
        let body = read_exact_body(stream, body_prefix, content_len);
        let Ok(val) = serde_json::from_slice::<Value>(&body) else {
            write_json(stream, "400 Bad Request", &json!({"ok": false}));
            return;
        };
        let ok = perform_input_action(&val);
        write_json(stream, if ok { "200 OK" } else { "400 Bad Request" }, &json!({"ok": ok}));
        return;
    }

    if method == "POST" && path_only == "/agent/read_file" {
        let body = read_exact_body(stream, body_prefix, content_len);
        let Ok(val) = serde_json::from_slice::<Value>(&body) else {
            write_json(stream, "400 Bad Request", &json!({"ok": false}));
            return;
        };
        let path = val.get("path").and_then(|v| v.as_str()).unwrap_or("");
        if path.is_empty() {
            write_json(stream, "400 Bad Request", &json!({"ok": false, "error": "Missing path"}));
            return;
        }
        let Ok(data) = fs::read(path) else {
            write_json(stream, "404 Not Found", &json!({"ok": false, "errorCode": "ERR_FILE_NOT_FOUND"}));
            return;
        };
        let truncated = data.len() > 2 * 1024 * 1024;
        let slice = if truncated { &data[..2 * 1024 * 1024] } else { &data[..] };
        let (encoding, content) = match std::str::from_utf8(slice) {
            Ok(s) => ("utf8", s.to_string()),
            Err(_) => ("base64", base64_encode(slice)),
        };
        write_json(
            stream,
            "200 OK",
            &json!({
                "ok": true,
                "path": path,
                "size": data.len(),
                "truncated": truncated,
                "encoding": encoding,
                "content": content,
            }),
        );
        return;
    }

    if method == "POST" && path_only == "/agent/write_file" {
        let body = read_exact_body(stream, body_prefix, content_len);
        let Ok(val) = serde_json::from_slice::<Value>(&body) else {
            write_json(stream, "400 Bad Request", &json!({"ok": false}));
            return;
        };
        let path = val.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let content = val.get("content").and_then(|v| v.as_str());
        if path.is_empty() || content.is_none() {
            write_json(stream, "400 Bad Request", &json!({"ok": false, "error": "Missing path or content"}));
            return;
        }
        let pb = PathBuf::from(path);
        if let Some(parent) = pb.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let bytes = content.unwrap().as_bytes();
        match fs::write(&pb, bytes) {
            Ok(_) => write_json(stream, "200 OK", &json!({"ok": true, "path": path, "bytes": bytes.len()})),
            Err(e) => write_json(stream, "500 Internal Server Error", &json!({"ok": false, "error": e.to_string()})),
        }
        return;
    }

    write_json(stream, "404 Not Found", &json!({"ok": false}));
}

fn run_shell_command(command: &str, cwd: Option<&str>, shell: &str, timeout_sec: u64) -> Value {
    let start = Instant::now();
    let mut cmd = if cfg!(windows) {
        if shell.eq_ignore_ascii_case("cmd") {
            let mut c = Command::new("cmd.exe");
            c.args(["/C", command]);
            c
        } else {
            let wrapped = format!(
                "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $OutputEncoding = [System.Text.Encoding]::UTF8; {}",
                command
            );
            let mut c = Command::new("powershell.exe");
            c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &wrapped]);
            c
        }
    } else {
        let mut c = Command::new("/bin/sh");
        c.args(["-c", command]);
        c
    };

    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    if let Some(dir) = cwd {
        if !dir.is_empty() && fs::metadata(dir).map(|m| m.is_dir()).unwrap_or(false) {
            cmd.current_dir(dir);
        }
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return json!({
                "ok": false,
                "exitCode": -1,
                "stdout": "",
                "stderr": e.to_string(),
                "timedOut": false,
                "durationMs": 0,
                "platform": "win32",
            });
        }
    };

    let mut out_pipe = child.stdout.take();
    let mut err_pipe = child.stderr.take();
    let t_out = std::thread::spawn(move || read_pipe_capped(&mut out_pipe));
    let t_err = std::thread::spawn(move || read_pipe_capped(&mut err_pipe));

    let deadline = Instant::now() + Duration::from_secs(timeout_sec);
    let mut timed_out = false;
    let mut exit_code: i32 = -1;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                exit_code = st.code().unwrap_or(-1);
                break;
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => break,
        }
    }

    let stdout_bytes = t_out.join().unwrap_or_default();
    let stderr_bytes = t_err.join().unwrap_or_default();
    json!({
        "ok": !timed_out,
        "exitCode": if timed_out { -1 } else { exit_code },
        "stdout": String::from_utf8_lossy(&stdout_bytes),
        "stderr": String::from_utf8_lossy(&stderr_bytes),
        "timedOut": timed_out,
        "durationMs": start.elapsed().as_millis() as u64,
        "platform": "win32",
    })
}

fn read_pipe_capped<R: Read>(pipe: &mut Option<R>) -> Vec<u8> {
    let Some(ref mut r) = pipe else { return Vec::new() };
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    while let Ok(n) = r.read(&mut buf) {
        if n == 0 {
            break;
        }
        if out.len() < MAX_OUTPUT_BYTES {
            let take = n.min(MAX_OUTPUT_BYTES - out.len());
            out.extend_from_slice(&buf[..take]);
        }
    }
    out
}

fn perform_input_action(val: &Value) -> bool {
    let action = val
        .get("action")
        .or_else(|| val.get("kind"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mon_id = val.get("monitorId").and_then(|v| v.as_str()).unwrap_or("1");

    let resolve_norm = || -> (f64, f64) {
        if let (Some(nx), Some(ny)) = (
            val.get("nx").and_then(|v| v.as_f64()),
            val.get("ny").and_then(|v| v.as_f64()),
        ) {
            return (nx, ny);
        }
        let px = val.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let py = val.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let (mw, mh) = crate::capture_wgc::enumerate_monitors("Display")
            .into_iter()
            .find(|m| m.id == mon_id)
            .map(|m| (m.phys_w.max(1) as f64, m.phys_h.max(1) as f64))
            .unwrap_or((1920.0, 1080.0));
        ((px / mw).clamp(0.0, 1.0), (py / mh).clamp(0.0, 1.0))
    };

    match action.as_str() {
        "move" => {
            let (nx, ny) = resolve_norm();
            input_win32::inject_pointer_move(mon_id, nx, ny);
            true
        }
        "click" | "double_click" | "right_click" => {
            let (nx, ny) = resolve_norm();
            let btn_str = val.get("button").and_then(|v| v.as_str()).unwrap_or("");
            let btn = if action == "right_click" || btn_str.eq_ignore_ascii_case("right") {
                2
            } else if btn_str.eq_ignore_ascii_case("middle") {
                1
            } else {
                0
            };
            let clicks = if action == "double_click" {
                2
            } else {
                val.get("clicks").and_then(|v| v.as_i64()).unwrap_or(1).max(1)
            };
            input_win32::inject_pointer_move(mon_id, nx, ny);
            for _ in 0..clicks {
                input_win32::inject_mouse_button(mon_id, nx, ny, btn, true);
                input_win32::inject_mouse_button(mon_id, nx, ny, btn, false);
            }
            true
        }
        "mousedown" | "mouseup" => {
            let (nx, ny) = resolve_norm();
            let btn = val.get("button").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            input_win32::inject_mouse_button(mon_id, nx, ny, btn, action == "mousedown");
            true
        }
        "scroll" => {
            let dx = val.get("dx").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
            let dy = val.get("dy").and_then(|v| v.as_i64()).unwrap_or(-240) as i32;
            input_win32::inject_scroll_wheel(dx, dy);
            true
        }
        "type" => {
            let Some(text) = val.get("text").and_then(|v| v.as_str()) else { return false };
            input_win32::inject_unicode_text(text);
            true
        }
        "key" => {
            let raw = val
                .get("code")
                .or_else(|| val.get("key"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if raw.is_empty() {
                return false;
            }
            let dom = map_key_name_to_dom_code(raw);
            let mods: Vec<String> = val
                .get("modifiers")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|m| m.as_str().and_then(map_mod_to_dom_code))
                        .map(|s| s.to_string())
                        .collect()
                })
                .unwrap_or_default();
            for m in &mods {
                input_win32::inject_key_code(m, true, false);
            }
            input_win32::inject_key_code(&dom, true, false);
            input_win32::inject_key_code(&dom, false, false);
            for m in mods.iter().rev() {
                input_win32::inject_key_code(m, false, false);
            }
            true
        }
        _ => false,
    }
}

fn map_mod_to_dom_code(m: &str) -> Option<&'static str> {
    match m.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => Some("ControlLeft"),
        "cmd" | "command" | "meta" | "win" | "super" => Some("MetaLeft"),
        "alt" | "option" => Some("AltLeft"),
        "shift" => Some("ShiftLeft"),
        _ => None,
    }
}

fn map_key_name_to_dom_code(raw: &str) -> String {
    if raw.starts_with("Key") || raw.starts_with("Digit") || raw.starts_with("Arrow") {
        return raw.to_string();
    }
    let low = raw.to_ascii_lowercase();
    match low.as_str() {
        "enter" | "return" => "Enter".into(),
        "esc" | "escape" => "Escape".into(),
        "tab" => "Tab".into(),
        "space" | " " => "Space".into(),
        "backspace" => "Backspace".into(),
        "delete" | "del" => "Delete".into(),
        "up" => "ArrowUp".into(),
        "down" => "ArrowDown".into(),
        "left" => "ArrowLeft".into(),
        "right" => "ArrowRight".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        _ => {
            let bytes = low.as_bytes();
            if bytes.len() == 1 {
                if bytes[0].is_ascii_lowercase() {
                    return format!("Key{}", (bytes[0] as char).to_ascii_uppercase());
                }
                if bytes[0].is_ascii_digit() {
                    return format!("Digit{}", bytes[0] as char);
                }
            }
            raw.to_string()
        }
    }
}

fn read_exact_body(stream: &mut TcpStream, prefix: &[u8], len: usize) -> Vec<u8> {
    if len == 0 {
        return prefix.to_vec();
    }
    let mut out = Vec::with_capacity(len);
    out.extend_from_slice(&prefix[..prefix.len().min(len)]);
    let mut buf = [0u8; 16384];
    while out.len() < len {
        let want = buf.len().min(len - out.len());
        match stream.read(&mut buf[..want]) {
            Ok(0) | Err(_) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
        }
    }
    out
}

fn write_json(stream: &mut TcpStream, status: &str, body: &Value) {
    let raw = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    let hdr = format!(
        "HTTP/1.1 {}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        status,
        raw.len()
    );
    let _ = stream.write_all(hdr.as_bytes());
    let _ = stream.write_all(&raw);
}

// =============================================================================
// Controller-Side (Computer A) Client + Standard MCP Server + Direct CLI
// =============================================================================

#[derive(Clone, Debug)]
struct DiscoveredPeer {
    device_id: String,
    device_name: String,
    platform: String,
    ip: String,
    ctrl_port: u16,
    trusted: bool,
    ai_control_enabled: bool,
    monitors: Value,
}

struct AgentClient {
    store: std::sync::Arc<ConfigStore>,
}

impl AgentClient {
    fn new(config_dir: Option<PathBuf>) -> Self {
        Self {
            store: ConfigStore::new(config_dir),
        }
    }

    fn auth_headers(&self, peer_id: &str) -> Vec<(String, String)> {
        let cfg = self.store.read();
        let ts = now_ms().to_string();
        let sig = cfg
            .trusted_peers
            .get(peer_id)
            .map(|tp| hmac_sign_hex(&tp.shared_secret, &format!("{}:{}", cfg.device_id, ts)))
            .unwrap_or_default();
        vec![
            ("x-oneglass-peer".into(), cfg.device_id),
            ("x-oneglass-ts".into(), ts),
            ("x-oneglass-sig".into(), sig),
        ]
    }

    fn discover_peers(&self) -> Vec<DiscoveredPeer> {
        let cfg = self.store.read();
        let mut candidates: Vec<(String, u16)> = Vec::new();

        if let Ok(raw) = fs::read_to_string(self.store.live_peers_path()) {
            if let Ok(doc) = serde_json::from_str::<Value>(&raw) {
                if let Some(arr) = doc.get("peers").and_then(|v| v.as_array()) {
                    for p in arr {
                        if let Some(ip) = p.get("ip").and_then(|v| v.as_str()) {
                            let port = p.get("ctrlPort").and_then(|v| v.as_u64()).unwrap_or(42890) as u16;
                            candidates.push((ip.to_string(), port));
                        }
                    }
                }
            }
        }
        for mp in &cfg.manual_peers {
            candidates.push((mp.clone(), 42890));
        }

        let udp_dur = if candidates.is_empty() { 550 } else { 200 };
        candidates.extend(listen_udp_beacons(udp_dur));

        let mut seen = HashSet::new();
        let mut by_id: HashMap<String, DiscoveredPeer> = HashMap::new();
        for (ip, port) in candidates {
            if !seen.insert(format!("{}:{}", ip, port)) {
                continue;
            }
            if let Some((200, _, body)) = http_request("GET", &ip, port, "/info", &[], None, 2) {
                if let Ok(info) = serde_json::from_slice::<Value>(&body) {
                    if let Some(dev_id) = info.get("deviceId").and_then(|v| v.as_str()) {
                        if dev_id != cfg.device_id {
                            by_id.insert(
                                dev_id.to_string(),
                                DiscoveredPeer {
                                    device_id: dev_id.to_string(),
                                    device_name: info.get("deviceName").and_then(|v| v.as_str()).unwrap_or(&ip).to_string(),
                                    platform: info.get("platform").and_then(|v| v.as_str()).unwrap_or("unknown").to_string(),
                                    ip: ip.clone(),
                                    ctrl_port: info.get("ctrlPort").and_then(|v| v.as_u64()).unwrap_or(port as u64) as u16,
                                    trusted: cfg.trusted_peers.contains_key(dev_id),
                                    ai_control_enabled: info.get("aiControlEnabled").and_then(|v| v.as_bool()).unwrap_or(false),
                                    monitors: info.get("monitors").cloned().unwrap_or_else(|| json!([])),
                                },
                            );
                        }
                    }
                }
            }
        }
        let mut list: Vec<DiscoveredPeer> = by_id.into_values().collect();
        list.sort_by(|a, b| a.device_name.to_lowercase().cmp(&b.device_name.to_lowercase()));
        list
    }

    fn resolve_peer(&self, query: &str) -> Option<DiscoveredPeer> {
        let q = query.trim();
        let cfg = self.store.read();
        if q.contains('.') {
            let (ip, port) = match q.split_once(':') {
                Some((h, p)) => (h.to_string(), p.parse::<u16>().unwrap_or(42890)),
                None => (q.to_string(), 42890),
            };
            if let Some((200, _, body)) = http_request("GET", &ip, port, "/info", &[], None, 2) {
                if let Ok(info) = serde_json::from_slice::<Value>(&body) {
                    if let Some(dev_id) = info.get("deviceId").and_then(|v| v.as_str()) {
                        return Some(DiscoveredPeer {
                            device_id: dev_id.to_string(),
                            device_name: info.get("deviceName").and_then(|v| v.as_str()).unwrap_or(&ip).to_string(),
                            platform: info.get("platform").and_then(|v| v.as_str()).unwrap_or("unknown").to_string(),
                            ip,
                            ctrl_port: info.get("ctrlPort").and_then(|v| v.as_u64()).unwrap_or(port as u64) as u16,
                            trusted: cfg.trusted_peers.contains_key(dev_id),
                            ai_control_enabled: info.get("aiControlEnabled").and_then(|v| v.as_bool()).unwrap_or(false),
                            monitors: info.get("monitors").cloned().unwrap_or_else(|| json!([])),
                        });
                    }
                }
            }
        }
        let all = self.discover_peers();
        all.iter()
            .find(|p| p.device_id == q || p.device_name.eq_ignore_ascii_case(q) || p.ip == q)
            .or_else(|| all.iter().find(|p| p.device_name.to_lowercase().contains(&q.to_lowercase())))
            .cloned()
    }

    fn post_agent_json(&self, peer: &DiscoveredPeer, path: &str, payload: &Value, timeout_sec: u64) -> Value {
        let mut hdrs = self.auth_headers(&peer.device_id);
        hdrs.push(("Content-Type".into(), "application/json".into()));
        let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
        match http_request("POST", &peer.ip, peer.ctrl_port, path, &hdrs, Some(&body), timeout_sec) {
            Some((status, _, resp_body)) => serde_json::from_slice::<Value>(&resp_body)
                .unwrap_or_else(|_| json!({"ok": status == 200, "status": status})),
            None => json!({"ok": false, "error": format!("Failed to connect to {}:{}", peer.ip, peer.ctrl_port)}),
        }
    }
}

pub fn run_mcp_server(config_dir: Option<PathBuf>) {
    let client = AgentClient::new(config_dir);
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in BufReader::new(stdin.lock()).lines().flatten() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(trimmed) else { continue };
        let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
        if method == "notifications/initialized" || method == "notifications/cancelled" {
            continue;
        }
        let id = req.get("id").cloned();
        let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

        let body = match method {
            "initialize" => json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "oneglass", "version": env!("CARGO_PKG_VERSION")}
            }),
            "ping" => json!({}),
            "tools/list" => json!({"tools": mcp_tool_schemas()}),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                call_mcp_tool(name, &args, &client)
            }
            _ => {
                if let Some(req_id) = id {
                    let resp = json!({"jsonrpc": "2.0", "id": req_id, "error": {"code": -32601, "message": format!("Method not found: {}", method)}});
                    let _ = writeln!(stdout, "{}", resp);
                    let _ = stdout.flush();
                }
                continue;
            }
        };

        if let Some(req_id) = id {
            let resp = json!({"jsonrpc": "2.0", "id": req_id, "result": body});
            let _ = writeln!(stdout, "{}", resp);
            let _ = stdout.flush();
        }
    }
}

fn call_mcp_tool(name: &str, args: &Value, client: &AgentClient) -> Value {
    let text_res = |txt: String, is_err: bool| -> Value {
        json!({"content": [{"type": "text", "text": txt}], "isError": is_err})
    };

    if name == "list_peers" {
        let peers: Vec<Value> = client
            .discover_peers()
            .into_iter()
            .map(|p| {
                json!({
                    "deviceId": p.device_id,
                    "deviceName": p.device_name,
                    "platform": p.platform,
                    "ip": p.ip,
                    "ctrlPort": p.ctrl_port,
                    "trusted": p.trusted,
                    "aiControlEnabled": p.ai_control_enabled,
                    "monitors": p.monitors,
                })
            })
            .collect();
        return text_res(serde_json::to_string_pretty(&json!({"peers": peers})).unwrap_or_default(), false);
    }

    let peer_q = args.get("peer").and_then(|v| v.as_str()).unwrap_or("");
    let Some(peer) = client.resolve_peer(peer_q) else {
        return text_res("Peer not found or offline. Call list_peers first or pass IP:port.".into(), true);
    };

    match name {
        "run_command" => {
            let res = client.post_agent_json(&peer, "/agent/exec", args, 125);
            let is_err = res.get("ok").and_then(|v| v.as_bool()) != Some(true);
            text_res(serde_json::to_string_pretty(&res).unwrap_or_default(), is_err)
        }
        "take_screenshot" => {
            let mon = args.get("monitorId").and_then(|v| v.as_str()).unwrap_or("");
            let max_w = args.get("maxWidth").and_then(|v| v.as_u64()).unwrap_or(1280);
            let path = if mon.is_empty() {
                format!("/agent/screenshot?maxWidth={}", max_w)
            } else {
                format!("/agent/screenshot?maxWidth={}&monitorId={}", max_w, mon)
            };
            let hdrs = client.auth_headers(&peer.device_id);
            match http_request("GET", &peer.ip, peer.ctrl_port, &path, &hdrs, None, 12) {
                Some((200, rh, bytes)) => {
                    let w = rh.get("x-oneglass-width").cloned().unwrap_or_default();
                    let h = rh.get("x-oneglass-height").cloned().unwrap_or_default();
                    json!({
                        "content": [
                            {"type": "text", "text": format!("Captured {} screen ({}x{}).", peer.device_name, w, h)},
                            {"type": "image", "data": base64_encode(&bytes), "mimeType": "image/jpeg"}
                        ],
                        "isError": false
                    })
                }
                Some((st, _, bytes)) => text_res(format!("Screenshot failed (HTTP {}): {}", st, String::from_utf8_lossy(&bytes)), true),
                None => text_res("Screenshot connection failed.".into(), true),
            }
        }
        "mouse_action" => {
            let res = client.post_agent_json(&peer, "/agent/input", args, 10);
            let is_err = res.get("ok").and_then(|v| v.as_bool()) != Some(true);
            text_res(serde_json::to_string_pretty(&res).unwrap_or_default(), is_err)
        }
        "keyboard_action" => {
            let mut payload = args.clone();
            if payload.get("action").is_none() {
                let act = if payload.get("text").is_some() { "type" } else { "key" };
                if let Some(obj) = payload.as_object_mut() {
                    obj.insert("action".into(), json!(act));
                }
            }
            let res = client.post_agent_json(&peer, "/agent/input", &payload, 10);
            let is_err = res.get("ok").and_then(|v| v.as_bool()) != Some(true);
            text_res(serde_json::to_string_pretty(&res).unwrap_or_default(), is_err)
        }
        "read_remote_file" => {
            let res = client.post_agent_json(&peer, "/agent/read_file", args, 15);
            let is_err = res.get("ok").and_then(|v| v.as_bool()) != Some(true);
            text_res(serde_json::to_string_pretty(&res).unwrap_or_default(), is_err)
        }
        "write_remote_file" => {
            let res = client.post_agent_json(&peer, "/agent/write_file", args, 15);
            let is_err = res.get("ok").and_then(|v| v.as_bool()) != Some(true);
            text_res(serde_json::to_string_pretty(&res).unwrap_or_default(), is_err)
        }
        "list_remote_files" => {
            let root = args.get("root").and_then(|v| v.as_str()).unwrap_or("downloads");
            let sub = args.get("subPath").and_then(|v| v.as_str()).unwrap_or("");
            let path = format!("/file/list?root={}&sub={}", percent_encode(root), percent_encode(sub));
            let hdrs = client.auth_headers(&peer.device_id);
            let res = http_request("GET", &peer.ip, peer.ctrl_port, &path, &hdrs, None, 10)
                .and_then(|(_, _, b)| serde_json::from_slice::<Value>(&b).ok())
                .unwrap_or_else(|| json!({"ok": false}));
            let is_err = res.get("ok").and_then(|v| v.as_bool()) != Some(true);
            text_res(serde_json::to_string_pretty(&res).unwrap_or_default(), is_err)
        }
        "send_file" => {
            let local_path = args.get("localPath").and_then(|v| v.as_str()).unwrap_or("");
            let Ok(data) = fs::read(local_path) else {
                return text_res(format!("Local file not found: {}", local_path), true);
            };
            let fname = args
                .get("remoteName")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| {
                    PathBuf::from(local_path)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("file.bin")
                        .to_string()
                });
            let mut hdrs = client.auth_headers(&peer.device_id);
            hdrs.push(("Content-Type".into(), "application/octet-stream".into()));
            let path = format!("/file/upload?name={}&size={}&tid=mcp", percent_encode(&fname), data.len());
            let res = http_request("POST", &peer.ip, peer.ctrl_port, &path, &hdrs, Some(&data), 60)
                .and_then(|(_, _, b)| serde_json::from_slice::<Value>(&b).ok())
                .unwrap_or_else(|| json!({"ok": false}));
            let is_err = res.get("ok").and_then(|v| v.as_bool()) != Some(true);
            text_res(serde_json::to_string_pretty(&res).unwrap_or_default(), is_err)
        }
        "pull_file" => {
            let root = args.get("root").and_then(|v| v.as_str()).unwrap_or("downloads");
            let rel = args.get("remotePath").and_then(|v| v.as_str()).unwrap_or("");
            let dst = args.get("localPath").and_then(|v| v.as_str()).unwrap_or("");
            let path = format!("/file/download?root={}&rel={}", percent_encode(root), percent_encode(rel));
            let hdrs = client.auth_headers(&peer.device_id);
            match http_request("GET", &peer.ip, peer.ctrl_port, &path, &hdrs, None, 60) {
                Some((200, _, bytes)) => {
                    let pb = PathBuf::from(dst);
                    if let Some(p) = pb.parent() {
                        let _ = fs::create_dir_all(p);
                    }
                    match fs::write(&pb, &bytes) {
                        Ok(_) => text_res(json!({"ok": true, "savedPath": dst, "bytes": bytes.len()}).to_string(), false),
                        Err(e) => text_res(e.to_string(), true),
                    }
                }
                _ => text_res("Download failed.".into(), true),
            }
        }
        _ => text_res(format!("Unknown tool: {}", name), true),
    }
}

fn mcp_tool_schemas() -> Value {
    json!([
        {"name": "list_peers", "description": "List online paired computers discovered by OneGlass on LAN.", "inputSchema": {"type": "object", "properties": {}}},
        {"name": "run_command", "description": "Execute a shell command on a paired remote computer (zsh on macOS, PowerShell/cmd on Windows).", "inputSchema": {"type": "object", "properties": {"peer": {"type": "string"}, "command": {"type": "string"}, "cwd": {"type": "string"}, "shell": {"type": "string"}, "timeoutSec": {"type": "integer"}}, "required": ["peer", "command"]}},
        {"name": "take_screenshot", "description": "Capture a live JPEG screenshot of the remote computer.", "inputSchema": {"type": "object", "properties": {"peer": {"type": "string"}, "monitorId": {"type": "string"}, "maxWidth": {"type": "integer"}}, "required": ["peer"]}},
        {"name": "mouse_action", "description": "Perform mouse move, click, double_click, right_click, or scroll.", "inputSchema": {"type": "object", "properties": {"peer": {"type": "string"}, "action": {"type": "string"}, "nx": {"type": "number"}, "ny": {"type": "number"}, "x": {"type": "number"}, "y": {"type": "number"}, "dx": {"type": "integer"}, "dy": {"type": "integer"}, "monitorId": {"type": "string"}}, "required": ["peer", "action"]}},
        {"name": "keyboard_action", "description": "Type Unicode text or press a key / hotkey combination.", "inputSchema": {"type": "object", "properties": {"peer": {"type": "string"}, "text": {"type": "string"}, "key": {"type": "string"}, "modifiers": {"type": "array", "items": {"type": "string"}}}, "required": ["peer"]}},
        {"name": "read_remote_file", "description": "Read a file directly from the remote computer.", "inputSchema": {"type": "object", "properties": {"peer": {"type": "string"}, "path": {"type": "string"}}, "required": ["peer", "path"]}},
        {"name": "write_remote_file", "description": "Write UTF-8 text content to a file on the remote computer.", "inputSchema": {"type": "object", "properties": {"peer": {"type": "string"}, "path": {"type": "string"}, "content": {"type": "string"}}, "required": ["peer", "path", "content"]}},
        {"name": "list_remote_files", "description": "List files in remote downloads, desktop, or documents.", "inputSchema": {"type": "object", "properties": {"peer": {"type": "string"}, "root": {"type": "string"}, "subPath": {"type": "string"}}, "required": ["peer"]}},
        {"name": "send_file", "description": "Upload a local file to remote Downloads.", "inputSchema": {"type": "object", "properties": {"peer": {"type": "string"}, "localPath": {"type": "string"}, "remoteName": {"type": "string"}}, "required": ["peer", "localPath"]}},
        {"name": "pull_file", "description": "Download a file from remote computer.", "inputSchema": {"type": "object", "properties": {"peer": {"type": "string"}, "root": {"type": "string"}, "remotePath": {"type": "string"}, "localPath": {"type": "string"}}, "required": ["peer", "remotePath", "localPath"]}}
    ])
}

pub fn run_cli(args: &[String]) -> i32 {
    let mut cfg_dir: Option<PathBuf> = None;
    let mut clean: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--config-dir" && i + 1 < args.len() {
            cfg_dir = Some(PathBuf::from(&args[i + 1]));
            i += 2;
        } else {
            clean.push(args[i].clone());
            i += 1;
        }
    }
    let Some(sub) = clean.first().map(|s| s.as_str()) else {
        eprintln!("Usage: OneGlass cli <peers|exec|screenshot|click|type|key|push|pull|mcp-config> ...");
        return 1;
    };

    if sub == "mcp-config" {
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|_| "OneGlass.exe".into());
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "mcpServers": { "oneglass": { "command": exe, "args": ["--mcp"] } }
            }))
            .unwrap_or_default()
        );
        return 0;
    }

    let client = AgentClient::new(cfg_dir);
    if sub == "peers" {
        let peers: Vec<Value> = client
            .discover_peers()
            .into_iter()
            .map(|p| {
                json!({
                    "deviceId": p.device_id,
                    "deviceName": p.device_name,
                    "platform": p.platform,
                    "ip": p.ip,
                    "ctrlPort": p.ctrl_port,
                    "trusted": p.trusted,
                    "aiControlEnabled": p.ai_control_enabled,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&json!({"ok": true, "peers": peers})).unwrap_or_default());
        return 0;
    }

    if clean.len() < 2 {
        return 1;
    }
    let Some(peer) = client.resolve_peer(&clean[1]) else {
        eprintln!("Error: peer '{}' not found or offline.", clean[1]);
        return 2;
    };

    match sub {
        "exec" => {
            if clean.len() < 3 {
                return 1;
            }
            let cmd = &clean[2];
            let mut cwd = None;
            let mut shell = "auto".to_string();
            let mut timeout: u64 = 30;
            let mut as_json = false;
            let mut j = 3;
            while j < clean.len() {
                if clean[j] == "--cwd" && j + 1 < clean.len() {
                    cwd = Some(clean[j + 1].clone());
                    j += 2;
                } else if clean[j] == "--shell" && j + 1 < clean.len() {
                    shell = clean[j + 1].clone();
                    j += 2;
                } else if clean[j] == "--timeout" && j + 1 < clean.len() {
                    timeout = clean[j + 1].parse().unwrap_or(30);
                    j += 2;
                } else if clean[j] == "--json" {
                    as_json = true;
                    j += 1;
                } else {
                    j += 1;
                }
            }
            let mut payload = json!({"command": cmd, "shell": shell, "timeoutSec": timeout});
            if let Some(d) = cwd {
                payload["cwd"] = json!(d);
            }
            let res = client.post_agent_json(&peer, "/agent/exec", &payload, timeout + 5);
            if as_json {
                println!("{}", serde_json::to_string_pretty(&res).unwrap_or_default());
            } else {
                if let Some(s) = res.get("stdout").and_then(|v| v.as_str()) {
                    print!("{}", s);
                }
                if let Some(e) = res.get("stderr").and_then(|v| v.as_str()) {
                    eprint!("{}", e);
                }
            }
            res.get("exitCode").and_then(|v| v.as_i64()).unwrap_or(1) as i32
        }
        "screenshot" => {
            let mut out = "oneglass_screen.jpg".to_string();
            let mut max_w = 1280u32;
            let mut j = 2;
            while j < clean.len() {
                if (clean[j] == "--out" || clean[j] == "-o") && j + 1 < clean.len() {
                    out = clean[j + 1].clone();
                    j += 2;
                } else if clean[j] == "--max-width" && j + 1 < clean.len() {
                    max_w = clean[j + 1].parse().unwrap_or(1280);
                    j += 2;
                } else {
                    j += 1;
                }
            }
            let hdrs = client.auth_headers(&peer.device_id);
            match http_request("GET", &peer.ip, peer.ctrl_port, &format!("/agent/screenshot?maxWidth={}", max_w), &hdrs, None, 12) {
                Some((200, _, bytes)) => {
                    let _ = fs::write(&out, &bytes);
                    println!("{}", json!({"ok": true, "path": out, "bytes": bytes.len()}));
                    0
                }
                _ => 1,
            }
        }
        "click" => {
            if clean.len() < 4 {
                return 1;
            }
            let nx: f64 = clean[2].parse().unwrap_or(0.5);
            let ny: f64 = clean[3].parse().unwrap_or(0.5);
            let action = if clean.iter().any(|a| a == "--right") {
                "right_click"
            } else if clean.iter().any(|a| a == "--double") {
                "double_click"
            } else {
                "click"
            };
            let res = client.post_agent_json(&peer, "/agent/input", &json!({"action": action, "nx": nx, "ny": ny}), 10);
            println!("{}", res);
            if res.get("ok").and_then(|v| v.as_bool()) == Some(true) { 0 } else { 1 }
        }
        "type" => {
            if clean.len() < 3 {
                return 1;
            }
            let res = client.post_agent_json(&peer, "/agent/input", &json!({"action": "type", "text": clean[2]}), 10);
            println!("{}", res);
            if res.get("ok").and_then(|v| v.as_bool()) == Some(true) { 0 } else { 1 }
        }
        "key" => {
            if clean.len() < 3 {
                return 1;
            }
            let parts: Vec<&str> = clean[2].split('+').collect();
            let key = parts.last().copied().unwrap_or(&clean[2]);
            let mods: Vec<&str> = if parts.len() > 1 { parts[..parts.len() - 1].to_vec() } else { vec![] };
            let res = client.post_agent_json(&peer, "/agent/input", &json!({"action": "key", "key": key, "modifiers": mods}), 10);
            println!("{}", res);
            if res.get("ok").and_then(|v| v.as_bool()) == Some(true) { 0 } else { 1 }
        }
        _ => 1,
    }
}

fn listen_udp_beacons(duration_ms: u64) -> Vec<(String, u16)> {
    let mut found = Vec::new();
    let Ok(sock) = UdpSocket::bind("0.0.0.0:42899") else {
        return found;
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(80)));
    let deadline = Instant::now() + Duration::from_millis(duration_ms);
    let mut buf = [0u8; 8192];
    while Instant::now() < deadline {
        if let Ok((n, src)) = sock.recv_from(&mut buf) {
            if let Ok(val) = serde_json::from_slice::<Value>(&buf[..n]) {
                if val.get("magic").and_then(|v| v.as_str()) == Some("ONEGLASS_V2") {
                    let port = val.get("ctrlPort").and_then(|v| v.as_u64()).unwrap_or(42890) as u16;
                    found.push((src.ip().to_string(), port));
                }
            }
        }
    }
    found
}

fn http_request(
    method: &str,
    ip: &str,
    port: u16,
    path: &str,
    headers: &[(String, String)],
    body: Option<&[u8]>,
    timeout_sec: u64,
) -> Option<(u16, HashMap<String, String>, Vec<u8>)> {
    let addr: SocketAddr = format!("{}:{}", ip, port).parse().ok()?;
    let mut sock = TcpStream::connect_timeout(&addr, Duration::from_secs(timeout_sec.min(5))).ok()?;
    let _ = sock.set_read_timeout(Some(Duration::from_secs(timeout_sec)));
    let _ = sock.set_write_timeout(Some(Duration::from_secs(timeout_sec)));

    let mut req = format!("{} {} HTTP/1.1\r\nHost: {}:{}\r\nConnection: close\r\n", method, path, ip, port);
    for (k, v) in headers {
        req.push_str(&format!("{}: {}\r\n", k, v));
    }
    if let Some(b) = body {
        req.push_str(&format!("Content-Length: {}\r\n", b.len()));
    }
    req.push_str("\r\n");
    sock.write_all(req.as_bytes()).ok()?;
    if let Some(b) = body {
        sock.write_all(b).ok()?;
    }

    let mut raw = Vec::new();
    let _ = sock.read_to_end(&mut raw);
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let hdr_str = String::from_utf8_lossy(&raw[..split]);
    let mut lines = hdr_str.split("\r\n");
    let status_line = lines.next()?;
    let status: u16 = status_line.split_whitespace().nth(1)?.parse().ok()?;
    let mut resp_headers = HashMap::new();
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            resp_headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    Some((status, resp_headers, raw[split + 4..].to_vec()))
}

fn base64_encode(input: &[u8]) -> String {
    const LUT: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(((input.len() + 2) / 3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(LUT[((triple >> 18) & 0x3F) as usize] as char);
        out.push(LUT[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 { LUT[((triple >> 6) & 0x3F) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { LUT[(triple & 0x3F) as usize] as char } else { '=' });
    }
    out
}
