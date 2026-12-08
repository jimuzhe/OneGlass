#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod agent_bridge;
mod audio_wasapi;
mod capture_wgc;
mod config;
mod files;
mod generated_i18n;
mod h264_mf;
mod hub;
mod input_win32;
mod media_udp;
mod ui_bridge;
mod updater;
mod webview_host;

use crate::config::ConfigStore;
use crate::hub::HubEngine;
use serde_json::json;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn main() {
    input_win32::enable_per_monitor_dpi_v2();

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mcp") {
        let cfg_dir = args
            .iter()
            .position(|a| a == "--config-dir")
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from);
        agent_bridge::run_mcp_server(cfg_dir);
        return;
    }
    if let Some(pos) = args.iter().position(|a| a == "cli") {
        input_win32::attach_parent_console_if_available();
        let code = agent_bridge::run_cli(&args[pos + 1..]);
        std::process::exit(code);
    }

    let after_update = args.iter().any(|a| a == "--after-update-wait");
    updater::cleanup_stale_old_binary_on_boot(after_update);

    if let Some(pos) = args.iter().position(|a| a == "--headless-server") {
        if pos + 3 < args.len() {
            let cfg_dir = PathBuf::from(&args[pos + 1]);
            let c_port: u16 = args[pos + 2].parse().unwrap_or(45890);
            let m_port: u16 = args[pos + 3].parse().unwrap_or(45891);
            let store = ConfigStore::new(Some(cfg_dir));
            store.update(|c| {
                c.is_display_host = true;
                c.require_pin_pairing = true;
            });
            let hub = HubEngine::new(store.clone());
            hub.start(c_port, m_port, false);
            let cfg = store.read();
            let actual_m = hub
                .media_udp
                .read()
                .unwrap()
                .as_ref()
                .map(|u| u.bound_port())
                .unwrap_or(m_port);
            let ready = json!({
                "ready": true,
                "deviceId": cfg.device_id,
                "pin": cfg.pin_code,
                "ctrlPort": hub.ctrl_port.load(Ordering::SeqCst),
                "mediaPort": actual_m,
            });
            if pos + 4 < args.len() {
                let _ = std::fs::write(&args[pos + 4], ready.to_string());
            }
            println!("HEADLESS_READY:{}", ready);
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
    }

    let store = ConfigStore::new(None);
    let hub = HubEngine::new(store);
    hub.start(42890, 42891, true);

    let start_in_background = args.iter().any(|a| a == "--background");
    if let Ok(ui_port) = ui_bridge::start_local_ui_server(hub.clone()) {
        let _ = webview_host::run_native_webview_app(ui_port, hub.clone(), start_in_background);
    }

    hub.shutdown();
}
