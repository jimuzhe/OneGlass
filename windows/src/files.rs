use crate::config::{hmac_sign_hex, now_ms, ConfigStore};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteFileEntry {
    pub name: String,
    #[serde(rename = "isDir")]
    pub is_dir: bool,
    pub size: u64,
    #[serde(rename = "mtimeMs")]
    pub mtime_ms: f64,
    #[serde(rename = "relPath")]
    pub rel_path: String,
}

#[derive(Clone, Debug)]
pub struct TransferProgress {
    pub transfer_id: String,
    pub direction: String, // "send" | "receive" | "pull"
    pub file_name: String,
    pub saved_path: Option<String>,
    pub percent: u32,
    pub speed_mbps: f64,
    pub total_bytes: u64,
    pub status: String, // "transferring" | "done" | "error"
    pub error_text: Option<String>,
}

pub fn user_root_dir(root_key: &str) -> PathBuf {
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir());

    match root_key {
        "desktop" => home.join("Desktop"),
        "documents" => home.join("Documents"),
        _ => home.join("Downloads"),
    }
}

pub fn resolve_safe_local_path(root_key: &str, rel_sub: &str) -> Option<(PathBuf, String)> {
    let root_dir = user_root_dir(root_key);
    let _ = fs::create_dir_all(&root_dir);
    let canon_root = fs::canonicalize(&root_dir).ok()?;

    let cleaned = rel_sub.replace('\\', "/").trim_matches('/').to_string();
    if cleaned.contains("..") {
        return None;
    }

    let candidate = if cleaned.is_empty() {
        canon_root.clone()
    } else {
        canon_root.join(&cleaned)
    };
    let canon_target = fs::canonicalize(&candidate).ok()?;
    if !canon_target.starts_with(&canon_root) {
        return None;
    }
    Some((canon_target, cleaned))
}

pub fn unique_destination_path(dir: &Path, raw_name: &str) -> PathBuf {
    let _ = fs::create_dir_all(dir);
    let base_name = Path::new(raw_name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("transfer.bin")
        .replace([':', '/', '\\', '*', '?', '"', '<', '>', '|'], "_");
    let clean = if base_name.trim().is_empty() {
        "transfer.bin".to_string()
    } else {
        base_name
    };

    let p = Path::new(&clean);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("transfer");
    let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("");

    let mut candidate = dir.join(&clean);
    let mut idx = 1u32;
    while candidate.exists() || PathBuf::from(format!("{}.part", candidate.display())).exists() {
        let next_name = if ext.is_empty() {
            format!("{} ({})", stem, idx)
        } else {
            format!("{} ({}).{}", stem, idx, ext)
        };
        candidate = dir.join(next_name);
        idx += 1;
    }
    candidate
}

pub fn list_local_directory(root_key: &str, sub_path: &str) -> Option<Vec<RemoteFileEntry>> {
    let (target_dir, norm_sub) = resolve_safe_local_path(root_key, sub_path)?;
    let rd = fs::read_dir(&target_dir).ok()?;

    let mut entries = Vec::new();
    for item in rd.flatten() {
        let fname = item.file_name().to_string_lossy().to_string();
        if fname.starts_with('.') || fname.ends_with(".part") {
            continue;
        }
        let Ok(meta) = item.metadata() else {
            continue;
        };
        let is_dir = meta.is_dir();
        let size = if is_dir { 0 } else { meta.len() };
        let mtime_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        let rel = if norm_sub.is_empty() {
            fname.clone()
        } else {
            format!("{}/{}", norm_sub, fname)
        };
        entries.push(RemoteFileEntry {
            name: fname,
            is_dir,
            size,
            mtime_ms,
            rel_path: rel,
        });
    }

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| b.mtime_ms.partial_cmp(&a.mtime_ms).unwrap_or(std::cmp::Ordering::Equal))
    });
    if entries.len() > 500 {
        entries.truncate(500);
    }
    Some(entries)
}

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(&mut out, "%{:02X}", b);
        }
    }
    out
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

pub fn parse_query_map(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        if let Some((k, v)) = pair.split_once('=') {
            map.insert(percent_decode(k), percent_decode(v));
        } else {
            map.insert(percent_decode(pair), String::new());
        }
    }
    map
}

fn build_auth_header_lines(store: &ConfigStore, peer_id: &str) -> String {
    let cfg = store.read();
    let ts = now_ms().to_string();
    let sig = cfg
        .trusted_peers
        .get(peer_id)
        .map(|tp| hmac_sign_hex(&tp.shared_secret, &format!("{}:{}", cfg.device_id, ts)))
        .unwrap_or_default();
    format!(
        "x-oneglass-peer: {}\r\nx-oneglass-ts: {}\r\nx-oneglass-sig: {}\r\n",
        cfg.device_id, ts, sig
    )
}

fn read_http_response_head(
    stream: &mut TcpStream,
) -> Result<(u16, HashMap<String, String>, Vec<u8>), String> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    let header_end;
    loop {
        let n = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("EOF reading HTTP header".into());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos;
            break;
        }
        if buf.len() > 16_384 {
            return Err("HTTP header too large".into());
        }
    }
    let head_str = String::from_utf8_lossy(&buf[..header_end]);
    let body_prefix = buf[header_end + 4..].to_vec();
    let mut lines = head_str.split("\r\n");
    let status_line = lines.next().unwrap_or("");
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(500);

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    Ok((status_code, headers, body_prefix))
}

pub fn fetch_remote_directory(
    store: &ConfigStore,
    peer_id: &str,
    addr: SocketAddr,
    root_key: &str,
    sub_path: &str,
) -> Result<Vec<RemoteFileEntry>, String> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(4))
        .map_err(|e| e.to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let req = format!(
        "GET /file/list?root={}&sub={} HTTP/1.1\r\nHost: {}\r\n{}Connection: close\r\n\r\n",
        percent_encode(root_key),
        percent_encode(sub_path),
        addr.ip(),
        build_auth_header_lines(store, peer_id)
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let (status, _headers, mut body) = read_http_response_head(&mut stream)?;
    let _ = stream.read_to_end(&mut body);
    if status != 200 {
        return Err(format!("HTTP {}", status));
    }
    let val: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    let entries_val = val.get("entries").cloned().unwrap_or(serde_json::Value::Null);
    serde_json::from_value(entries_val).map_err(|e| e.to_string())
}

pub fn send_local_file_streaming<F>(
    store: &ConfigStore,
    peer_id: &str,
    addr: SocketAddr,
    file_path: &Path,
    mut on_progress: F,
) where
    F: FnMut(TransferProgress),
{
    let Ok(meta) = fs::metadata(file_path) else { return };
    if !meta.is_file() {
        return;
    }
    let total_size = meta.len();
    let fname = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file.bin")
        .to_string();
    let tid = crate::config::random_hex(8);

    let Ok(mut file) = File::open(file_path) else { return };
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(5)) else {
        on_progress(TransferProgress {
            transfer_id: tid,
            direction: "send".into(),
            file_name: fname,
            saved_path: None,
            percent: 0,
            speed_mbps: 0.0,
            total_bytes: total_size,
            status: "error".into(),
            error_text: Some("Connect failed".into()),
        });
        return;
    };

    let req = format!(
        "POST /file/upload?name={}&size={}&tid={} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n{}Connection: close\r\n\r\n",
        percent_encode(&fname),
        total_size,
        tid,
        addr.ip(),
        total_size,
        build_auth_header_lines(store, peer_id)
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return;
    }

    let start = Instant::now();
    let mut last_tick = Instant::now();
    let mut sent: u64 = 0;
    let mut buf = vec![0u8; 256 * 1024];

    loop {
        let n = match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        if stream.write_all(&buf[..n]).is_err() {
            break;
        }
        sent += n as u64;
        if last_tick.elapsed() >= Duration::from_millis(120) {
            last_tick = Instant::now();
            let secs = start.elapsed().as_secs_f64().max(0.05);
            let mbps = ((sent as f64) / 1_048_576.0 / secs * 10.0).round() / 10.0;
            let pct = if total_size > 0 {
                ((sent * 100) / total_size).min(99) as u32
            } else {
                50
            };
            on_progress(TransferProgress {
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

    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let ok = read_http_response_head(&mut stream)
        .map(|(code, _, _)| code == 200)
        .unwrap_or(false)
        && sent == total_size;

    let secs = start.elapsed().as_secs_f64().max(0.05);
    let mbps = ((sent as f64) / 1_048_576.0 / secs * 10.0).round() / 10.0;
    on_progress(TransferProgress {
        transfer_id: tid,
        direction: "send".into(),
        file_name: fname,
        saved_path: None,
        percent: if ok { 100 } else { 0 },
        speed_mbps: mbps,
        total_bytes: total_size,
        status: if ok { "done".into() } else { "error".into() },
        error_text: if ok { None } else { Some("Upload failed".into()) },
    });
}

pub fn pull_remote_file_streaming<F>(
    store: &ConfigStore,
    peer_id: &str,
    addr: SocketAddr,
    root_key: &str,
    rel_path: &str,
    mut on_progress: F,
) where
    F: FnMut(TransferProgress),
{
    let tid = crate::config::random_hex(8);
    let fallback_name = Path::new(rel_path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("download.bin")
        .to_string();

    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_secs(5)) else {
        return;
    };
    let req = format!(
        "GET /file/download?root={}&rel={} HTTP/1.1\r\nHost: {}\r\n{}Connection: close\r\n\r\n",
        percent_encode(root_key),
        percent_encode(rel_path),
        addr.ip(),
        build_auth_header_lines(store, peer_id)
    );
    if stream.write_all(req.as_bytes()).is_err() {
        return;
    }
    let Ok((status, headers, body_prefix)) = read_http_response_head(&mut stream) else {
        return;
    };
    if status != 200 {
        return;
    }

    let total_bytes = headers
        .get("content-length")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let final_raw_name = headers
        .get("x-oneglass-filename")
        .map(|s| percent_decode(s))
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback_name);

    let downloads_dir = user_root_dir("downloads");
    let final_path = unique_destination_path(&downloads_dir, &final_raw_name);
    let part_path = PathBuf::from(format!("{}.part", final_path.display()));
    let final_name = final_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file.bin")
        .to_string();

    let Ok(mut out_file) = File::create(&part_path) else {
        return;
    };

    let start = Instant::now();
    let mut last_tick = Instant::now();
    let mut received: u64 = 0;

    if !body_prefix.is_empty() {
        let _ = out_file.write_all(&body_prefix);
        received += body_prefix.len() as u64;
    }

    let mut buf = vec![0u8; 256 * 1024];
    while total_bytes == 0 || received < total_bytes {
        let n = match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(_) => break,
        };
        if out_file.write_all(&buf[..n]).is_err() {
            break;
        }
        received += n as u64;
        if last_tick.elapsed() >= Duration::from_millis(120) {
            last_tick = Instant::now();
            let secs = start.elapsed().as_secs_f64().max(0.05);
            let mbps = ((received as f64) / 1_048_576.0 / secs * 10.0).round() / 10.0;
            let pct = if total_bytes > 0 {
                ((received * 100) / total_bytes).min(99) as u32
            } else {
                50
            };
            on_progress(TransferProgress {
                transfer_id: tid.clone(),
                direction: "pull".into(),
                file_name: final_name.clone(),
                saved_path: None,
                percent: pct,
                speed_mbps: mbps,
                total_bytes,
                status: "transferring".into(),
                error_text: None,
            });
        }
    }
    let _ = out_file.flush();
    drop(out_file);

    if total_bytes > 0 && received < total_bytes {
        let _ = fs::remove_file(&part_path);
        return;
    }
    let _ = fs::rename(&part_path, &final_path);
    let secs = start.elapsed().as_secs_f64().max(0.05);
    let mbps = ((received as f64) / 1_048_576.0 / secs * 10.0).round() / 10.0;
    on_progress(TransferProgress {
        transfer_id: tid,
        direction: "pull".into(),
        file_name: final_name,
        saved_path: Some(final_path.to_string_lossy().to_string()),
        percent: 100,
        speed_mbps: mbps,
        total_bytes: received,
        status: "done".into(),
        error_text: None,
    });
}
