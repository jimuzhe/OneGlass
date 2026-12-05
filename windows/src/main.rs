#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod audio_wasapi;
mod capture_wgc;
mod config;
mod files;
mod generated_i18n;
mod h264_mf;
mod hub;
mod input_win32;
mod media_udp;
mod ui_settings;

use crate::config::{now_ms, resolve_locale, tr, tr_vars, ConfigStore};
use crate::files::{pull_remote_file_streaming, send_local_file_streaming};
use crate::hub::{HubEngine, PeerSnapshot};
use crate::input_win32::open_external_target;
use crate::ui_settings::{render_modals, render_settings_tab, SettingsUiState};
use eframe::egui;
use serde_json::json;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

fn main() -> eframe::Result<()> {
    input_win32::enable_per_monitor_dpi_v2();

    let args: Vec<String> = std::env::args().collect();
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
    let hub = HubEngine::new(store.clone());
    hub.start(42890, 42891, true);

    let viewport = egui::ViewportBuilder::default()
        .with_title("OneGlass")
        .with_inner_size([760.0, 520.0])
        .with_min_inner_size([620.0, 460.0]);

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let hub_app = hub.clone();
    eframe::run_native(
        "OneGlass",
        options,
        Box::new(move |cc| {
            install_system_cjk_fonts(&cc.egui_ctx);
            Ok(Box::new(OneGlassNativeApp::new(hub_app)))
        }),
    )
}

fn install_system_cjk_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let candidates = [
        ("win_ui", r"C:\Windows\Fonts\segoeui.ttf"),
        ("cjk_sc", r"C:\Windows\Fonts\msyh.ttc"),
        ("cjk_tc", r"C:\Windows\Fonts\msjh.ttc"),
        ("cjk_ja", r"C:\Windows\Fonts\YuGothM.ttc"),
        ("mac_cjk", "/System/Library/Fonts/PingFang.ttc"),
    ];
    let mut loaded_names = Vec::new();
    for (name, path) in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(name.to_string(), egui::FontData::from_owned(bytes).into());
            loaded_names.push(name.to_string());
        }
    }
    if let Some(prop) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        for (idx, n) in loaded_names.iter().enumerate() {
            prop.insert(idx, n.clone());
        }
    }
    if let Some(mono) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
        for n in &loaded_names {
            mono.push(n.clone());
        }
    }
    ctx.set_fonts(fonts);
}

struct OneGlassNativeApp {
    hub: Arc<HubEngine>,
    locale: &'static str,
    active_tab: &'static str, // "stage" | "settings"
    settings_ui: SettingsUiState,
    remote_tex: Option<egui::TextureHandle>,
    stage_tex: Option<egui::TextureHandle>,
    remote_fit_actual: bool,
    show_file_drawer: bool,
    file_root: String,
    file_sub: String,
    last_sent_pos: (f64, f64),
    prev_mods: egui::Modifiers,
}

impl OneGlassNativeApp {
    fn new(hub: Arc<HubEngine>) -> Self {
        let cfg = hub.config.read();
        let locale = resolve_locale(&cfg.language);
        let mut settings_ui = SettingsUiState::default();
        if !cfg.onboarding_completed {
            settings_ui.show_onboarding = true;
        }
        Self {
            hub,
            locale,
            active_tab: "stage",
            settings_ui,
            remote_tex: None,
            stage_tex: None,
            remote_fit_actual: false,
            show_file_drawer: false,
            file_root: "downloads".into(),
            file_sub: String::new(),
            last_sent_pos: (-1.0, -1.0),
            prev_mods: egui::Modifiers::NONE,
        }
    }

    fn apply_restraint_theme(&self, ctx: &egui::Context) -> egui::Color32 {
        let dark = ctx.style().visuals.dark_mode;
        let mut style = (*ctx.style()).clone();
        let accent = if dark {
            egui::Color32::from_rgb(10, 132, 255)
        } else {
            egui::Color32::from_rgb(0, 113, 227)
        };
        style.visuals.selection.bg_fill = accent;
        style.visuals.hyperlink_color = accent;
        style.visuals.panel_fill = if dark {
            egui::Color32::from_rgb(22, 22, 24)
        } else {
            egui::Color32::from_rgb(245, 245, 247)
        };
        style.visuals.window_rounding = egui::Rounding::same(12.0);
        style.visuals.widgets.noninteractive.rounding = egui::Rounding::same(8.0);
        style.visuals.widgets.inactive.rounding = egui::Rounding::same(8.0);
        style.visuals.widgets.hovered.rounding = egui::Rounding::same(8.0);
        style.visuals.widgets.active.rounding = egui::Rounding::same(8.0);
        ctx.set_style(style);
        accent
    }

    fn render_stage_viewport(&mut self, ctx: &egui::Context) {
        let stage_hash = self.hub.stage_session_hash.load(Ordering::Relaxed);
        if stage_hash == 0 {
            return;
        }
        if let Some(frame) = self.hub.stage_latest_frame.lock().unwrap().take() {
            let img = egui::ColorImage::from_rgba_unmultiplied(
                [frame.width, frame.height],
                &frame.rgba,
            );
            match self.stage_tex {
                Some(ref mut tex) => tex.set(img, egui::TextureOptions::LINEAR),
                None => {
                    self.stage_tex =
                        Some(ctx.load_texture("stage_video", img, egui::TextureOptions::LINEAR));
                }
            }
        }

        let mon_id = self
            .hub
            .stage_monitor_id
            .read()
            .unwrap()
            .clone()
            .unwrap_or_else(|| "1".into());
        let mons = self.hub.monitors.read().unwrap().clone();
        let target_mon = mons
            .iter()
            .find(|m| m.id == mon_id)
            .or_else(|| mons.first())
            .cloned();

        let mut vp = egui::ViewportBuilder::default()
            .with_title("OneGlass Stage")
            .with_decorations(false)
            .with_always_on_top()
            .with_fullscreen(true);
        if let Some(ref m) = target_mon {
            vp = vp
                .with_position([m.x as f32, m.y as f32])
                .with_inner_size([m.width as f32, m.height as f32]);
        }

        let stage_tex = self.stage_tex.clone();
        let hub = self.hub.clone();
        let loc = self.locale;

        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("oneglass_stage_vp"),
            vp,
            move |ctx, _class| {
                // Global escape shortcut Ctrl+Alt+Shift+Q
                let shortcut_quit = ctx.input(|i| {
                    i.modifiers.ctrl
                        && i.modifiers.alt
                        && i.modifiers.shift
                        && i.key_pressed(egui::Key::Q)
                });
                if shortcut_quit {
                    hub.pop_host_top(None);
                    return;
                }

                egui::CentralPanel::default()
                    .frame(egui::Frame::none().fill(egui::Color32::BLACK))
                    .show(ctx, |ui| {
                        let avail = ui.max_rect();
                        let draw_rect = if let Some(ref tex) = stage_tex {
                            let tsize = tex.size_vec2();
                            let scale = (avail.width() / tsize.x.max(1.0))
                                .min(avail.height() / tsize.y.max(1.0));
                            let draw_sz = tsize * scale;
                            let dr = egui::Rect::from_center_size(avail.center(), draw_sz);
                            ui.painter().image(
                                tex.id(),
                                dr,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                egui::Color32::WHITE,
                            );
                            dr
                        } else {
                            avail
                        };

                        let owner_opt = hub.stage_owner_peer.read().unwrap().clone();
                        let in_exit_zone = ctx
                            .input(|i| i.pointer.hover_pos())
                            .map(|p| p.x >= avail.right() - 220.0 && p.y <= avail.top() + 72.0)
                            .unwrap_or(false);

                        if !in_exit_zone {
                            ctx.set_cursor_icon(egui::CursorIcon::None);
                        }

                        // Forward Windows physical mouse/keyboard to extending Mac only when moved/pressed
                        if let Some(ref owner_id) = owner_opt {
                            let peer_opt = hub.peers.read().unwrap().get(owner_id).cloned();
                            ctx.input(|inp| {
                                if let Some(pos) = inp.pointer.hover_pos() {
                                    let nx = ((pos.x - draw_rect.left()) / draw_rect.width().max(1.0))
                                        .clamp(0.0, 1.0) as f64;
                                    let ny = ((pos.y - draw_rect.top()) / draw_rect.height().max(1.0))
                                        .clamp(0.0, 1.0) as f64;

                                    if inp.pointer.delta() != egui::Vec2::ZERO {
                                        if let Some(ref p) = peer_opt {
                                            if let Ok(dest) = format!("{}:{}", p.ip, p.media_port).parse() {
                                                if let Some(ref udp) = *hub.media_udp.read().unwrap() {
                                                    udp.send_pointer_move(stage_hash, true, nx, ny, dest);
                                                }
                                            }
                                        }
                                    }

                                    if !in_exit_zone {
                                        for (eb, cb) in [
                                            (egui::PointerButton::Primary, 0),
                                            (egui::PointerButton::Middle, 1),
                                            (egui::PointerButton::Secondary, 2),
                                        ] {
                                            if inp.pointer.button_pressed(eb) {
                                                hub.send_to_peer(
                                                    owner_id,
                                                    &json!({"type":"input_event","target":"virtual","kind":"mousedown","button":cb,"nx":nx,"ny":ny}),
                                                );
                                            }
                                            if inp.pointer.button_released(eb) {
                                                hub.send_to_peer(
                                                    owner_id,
                                                    &json!({"type":"input_event","target":"virtual","kind":"mouseup","button":cb,"nx":nx,"ny":ny}),
                                                );
                                            }
                                        }
                                    }
                                }

                                let scroll = inp.smooth_scroll_delta;
                                if scroll.x.abs() > 0.5 || scroll.y.abs() > 0.5 {
                                    hub.send_to_peer(
                                        owner_id,
                                        &json!({"type":"input_event","target":"virtual","kind":"wheel","dx":-(scroll.x as i32),"dy":-(scroll.y as i32)}),
                                    );
                                }

                                for ev in &inp.events {
                                    if let egui::Event::Key { key, pressed, repeat: false, .. } = ev {
                                        if let Some(code) = map_egui_key_to_dom_code(*key) {
                                            hub.send_to_peer(
                                                owner_id,
                                                &json!({"type":"input_event","target":"virtual","kind":if *pressed {"keydown"} else {"keyup"},"code":code,"swapCtrlCmd":true}),
                                            );
                                        }
                                    }
                                }
                            });
                        }

                        // Top-right subtle hover disconnect pill
                        if in_exit_zone {
                            egui::Area::new(egui::Id::new("stage_disconnect_area"))
                                .fixed_pos(egui::pos2(avail.right() - 176.0, avail.top() + 18.0))
                                .show(ctx, |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(tr(loc, "stageDisconnect"))
                                                    .color(egui::Color32::WHITE)
                                                    .size(13.0),
                                            )
                                            .fill(egui::Color32::from_rgba_unmultiplied(
                                                28, 28, 32, 220,
                                            ))
                                            .rounding(16.0),
                                        )
                                        .on_hover_text(tr(loc, "stageDisconnectTip"))
                                        .clicked()
                                    {
                                        hub.pop_host_top(None);
                                    }
                                });
                        }
                    });
            },
        );
    }

    fn render_home_stage(&mut self, ui: &mut egui::Ui, accent: egui::Color32) {
        let dark = ui.visuals().dark_mode;
        let cfg = self.hub.config.read();
        let mons = self.hub.monitors.read().unwrap().clone();
        let stacks = self.hub.local_stacks.read().unwrap().clone();
        let peers: Vec<PeerSnapshot> = self.hub.peers.read().unwrap().values().cloned().collect();
        let extend_status = self.hub.extend_status.read().unwrap().clone();

        ui.add_space(20.0);
        ui.vertical_centered(|ui| {
            // Primary Monitor Stage Card (clean flat geometry, symmetrical whitespace)
            let card_fill = if dark {
                egui::Color32::from_rgb(32, 32, 36)
            } else {
                egui::Color32::WHITE
            };
            let card_stroke = if dark {
                egui::Color32::from_rgb(52, 52, 58)
            } else {
                egui::Color32::from_rgb(226, 226, 232)
            };

            egui::Frame::none()
                .fill(card_fill)
                .rounding(14.0)
                .stroke(egui::Stroke::new(1.0, card_stroke))
                .inner_margin(egui::Margin::symmetric(28.0, 24.0))
                .show(ui, |ui| {
                    ui.set_width(520.0);
                    ui.vertical_centered(|ui| {
                        // Crisp vector monitor frame preview
                        let (mrect, _) =
                            ui.allocate_exact_size(egui::vec2(220.0, 124.0), egui::Sense::hover());
                        let p = ui.painter_at(mrect);
                        let bezel = egui::Rect::from_center_size(
                            mrect.center() - egui::vec2(0.0, 6.0),
                            egui::vec2(196.0, 108.0),
                        );
                        p.rect_filled(bezel, 8.0, egui::Color32::from_rgb(24, 34, 48));
                        p.rect_stroke(bezel, 8.0, egui::Stroke::new(2.0, accent));
                        p.line_segment(
                            [
                                egui::pos2(bezel.center().x - 24.0, bezel.bottom() + 10.0),
                                egui::pos2(bezel.center().x + 24.0, bezel.bottom() + 10.0),
                            ],
                            egui::Stroke::new(2.5, egui::Color32::GRAY),
                        );

                        let host_peer = peers.iter().find(|p| p.is_display_host);

                        if cfg.is_display_host {
                            let primary_mon = mons.first();
                            let w_str = primary_mon.map(|m| m.width).unwrap_or(2560).to_string();
                            let h_str = primary_mon.map(|m| m.height).unwrap_or(1440).to_string();
                            let stack = primary_mon
                                .and_then(|m| stacks.get(&m.id))
                                .cloned()
                                .unwrap_or_default();

                            if stack.len() > 1 {
                                let top = stack.last().unwrap();
                                let rest_names: Vec<String> = stack[..stack.len() - 1]
                                    .iter()
                                    .rev()
                                    .map(|s| s.device_name.clone())
                                    .collect();
                                ui.add_space(10.0);
                                ui.label(
                                    egui::RichText::new(tr_vars(
                                        self.locale,
                                        "showingDevice",
                                        &[("name", &top.device_name)],
                                    ))
                                    .size(16.5)
                                    .strong(),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(tr_vars(
                                        self.locale,
                                        "queueChain",
                                        &[
                                            ("top", &top.device_name),
                                            ("rest", &rest_names.join(" → ")),
                                        ],
                                    ))
                                    .size(12.0)
                                    .color(egui::Color32::GRAY),
                                );
                                ui.add_space(14.0);
                                if ui
                                    .add_sized(
                                        [200.0, 34.0],
                                        egui::Button::new(
                                            egui::RichText::new(tr(
                                                self.locale,
                                                "switchBackPrev",
                                            ))
                                            .color(egui::Color32::WHITE),
                                        )
                                        .fill(accent),
                                    )
                                    .clicked()
                                {
                                    self.hub.pop_host_top(None);
                                }
                            } else {
                                ui.add_space(10.0);
                                ui.label(
                                    egui::RichText::new(tr(self.locale, "selfScreenReady"))
                                        .size(16.5)
                                        .strong(),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(tr_vars(
                                        self.locale,
                                        "waitingConnect",
                                        &[("w", &w_str), ("h", &h_str)],
                                    ))
                                    .size(12.5)
                                    .color(egui::Color32::GRAY),
                                );
                            }
                        } else if let Some(hp) = host_peer {
                            let mon = hp.monitors.first();
                            let mid = mon.map(|m| m.id.clone()).unwrap_or_else(|| "1".into());
                            let w_s = mon.map(|m| m.width).unwrap_or(2560).to_string();
                            let h_s = mon.map(|m| m.height).unwrap_or(1440).to_string();

                            ui.add_space(10.0);
                            ui.label(
                                egui::RichText::new(tr_vars(
                                    self.locale,
                                    "hostMonitorTitle",
                                    &[("name", &hp.device_name)],
                                ))
                                .size(16.5)
                                .strong(),
                            );
                            ui.add_space(4.0);
                            let sub_txt = if extend_status == "parked" {
                                tr(self.locale, "parkedEyebrow").to_string()
                            } else {
                                tr_vars(
                                    self.locale,
                                    "switchOnConnect",
                                    &[("w", &w_s), ("h", &h_s)],
                                )
                            };
                            ui.label(
                                egui::RichText::new(sub_txt)
                                    .size(12.5)
                                    .color(egui::Color32::GRAY),
                            );
                            ui.add_space(14.0);
                            if extend_status == "idle" {
                                if ui
                                    .add_sized(
                                        [200.0, 34.0],
                                        egui::Button::new(
                                            egui::RichText::new(tr(self.locale, "joinMirror"))
                                                .color(egui::Color32::WHITE),
                                        )
                                        .fill(accent),
                                    )
                                    .clicked()
                                {
                                    self.hub.initiate_extend(hp, &mid);
                                }
                            } else if ui
                                .add_sized(
                                    [200.0, 34.0],
                                    egui::Button::new(tr(self.locale, "leaveMirror")),
                                )
                                .clicked()
                            {
                                self.hub.stop_extend_session(true);
                            }
                        } else {
                            ui.add_space(10.0);
                            ui.label(
                                egui::RichText::new(tr(self.locale, "searchingTitle"))
                                    .size(16.5)
                                    .strong(),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(tr(self.locale, "searchingCaption"))
                                    .size(12.5)
                                    .color(egui::Color32::GRAY),
                            );
                            ui.add_space(10.0);
                            if ui.link(tr(self.locale, "connectByIpLink")).clicked() {
                                self.active_tab = "settings";
                            }
                        }
                    });
                });

            // Other Online Devices List (for 1-click Remote Control)
            if !peers.is_empty() {
                ui.add_space(20.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(520.0, 140.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(tr(self.locale, "otherDevices"))
                                    .size(12.0)
                                    .strong()
                                    .color(egui::Color32::GRAY),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.link(tr(self.locale, "rescan")).clicked() {
                                        self.hub.refresh_hardware();
                                        self.hub.show_toast(
                                            tr(self.locale, "rescanningToast").to_string(),
                                        );
                                    }
                                },
                            );
                        });
                        ui.add_space(6.0);
                        for peer in &peers {
                            egui::Frame::none()
                                .fill(card_fill)
                                .rounding(10.0)
                                .stroke(egui::Stroke::new(1.0, card_stroke))
                                .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(
                                                egui::RichText::new(&peer.device_name)
                                                    .size(13.5)
                                                    .strong(),
                                            );
                                            let badge = if cfg
                                                .trusted_peers
                                                .contains_key(&peer.device_id)
                                            {
                                                tr(self.locale, "pairedReady")
                                            } else if peer.require_pin {
                                                tr(self.locale, "pinNeeded")
                                            } else {
                                                tr(self.locale, "directReady")
                                            };
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{} · {}",
                                                    peer.ip, badge
                                                ))
                                                .size(11.5)
                                                .color(egui::Color32::GRAY),
                                            );
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .button(tr(self.locale, "remoteControl"))
                                                    .clicked()
                                                {
                                                    self.hub.initiate_remote(peer, None);
                                                }
                                            },
                                        );
                                    });
                                });
                            ui.add_space(6.0);
                        }
                    },
                );
            }
        });
    }

    fn render_remote_workspace(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, peer: PeerSnapshot) {
        if let Some(frame) = self.hub.remote_latest_frame.lock().unwrap().take() {
            let img = egui::ColorImage::from_rgba_unmultiplied(
                [frame.width, frame.height],
                &frame.rgba,
            );
            match self.remote_tex {
                Some(ref mut tex) => tex.set(img, egui::TextureOptions::LINEAR),
                None => {
                    self.remote_tex =
                        Some(ctx.load_texture("remote_video", img, egui::TextureOptions::LINEAR));
                }
            }
        }

        // Top Control Strip
        ui.horizontal(|ui| {
            ui.set_height(36.0);
            ui.add_space(8.0);
            if ui.button(format!("← {}", tr(self.locale, "back"))).clicked() {
                self.hub.stop_remote_session();
                return;
            }
            ui.strong(&peer.device_name);

            if peer.monitors.len() > 1 {
                let cur_m = self
                    .hub
                    .remote_monitor_id
                    .read()
                    .unwrap()
                    .clone()
                    .unwrap_or_else(|| "1".into());
                for (i, m) in peer.monitors.iter().enumerate() {
                    let lbl = tr_vars(self.locale, "screenTab", &[("n", &(i + 1).to_string())]);
                    if ui.selectable_label(cur_m == m.id, lbl).clicked() {
                        self.hub.initiate_remote(&peer, Some(m.id.clone()));
                    }
                }
            }

            let fps = self.hub.live_fps.load(Ordering::Relaxed);
            let mbps = (self.hub.live_kbps.load(Ordering::Relaxed) as f64) / 1000.0;
            ui.label(
                egui::RichText::new(format!("{} FPS · {:.1} Mbps", fps, mbps))
                    .monospace()
                    .size(11.5)
                    .color(egui::Color32::GRAY),
            );

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(8.0);
                if ui.button(tr(self.locale, "endSession")).clicked() {
                    self.hub.stop_remote_session();
                }
                if ui
                    .selectable_label(self.show_file_drawer, tr(self.locale, "fileTransferTip"))
                    .clicked()
                {
                    if !self.hub.config.effective_license().unlocked {
                        self.settings_ui.show_buyout = true;
                    } else {
                        self.show_file_drawer = !self.show_file_drawer;
                        if self.show_file_drawer {
                            self.hub.refresh_remote_files(&self.file_root, &self.file_sub);
                        }
                    }
                }
                if let Ok(player) = self.hub.audio_player.lock() {
                    let muted = player.is_muted();
                    let tip = if muted {
                        tr(self.locale, "audioOffTip")
                    } else {
                        tr(self.locale, "audioOnTip")
                    };
                    if ui.button(if muted { "🔇" } else { "🔊" }).on_hover_text(tip).clicked() {
                        player.set_muted(!muted);
                    }
                }
                ui.menu_button("⌨", |ui| {
                    for (lbl_k, seq) in [
                        ("sendWinD", vec![("MetaLeft", true), ("KeyD", true), ("KeyD", false), ("MetaLeft", false)]),
                        ("sendAltTab", vec![("AltLeft", true), ("Tab", true), ("Tab", false), ("AltLeft", false)]),
                        ("sendTaskMgr", vec![("ControlLeft", true), ("ShiftLeft", true), ("Escape", true), ("Escape", false), ("ShiftLeft", false), ("ControlLeft", false)]),
                        ("sendWinKey", vec![("MetaLeft", true), ("MetaLeft", false)]),
                    ] {
                        if ui.button(tr(self.locale, lbl_k)).clicked() {
                            for (code, down) in seq {
                                self.hub.send_to_peer(
                                    &peer.device_id,
                                    &json!({
                                        "type": "input_event",
                                        "kind": if down { "keydown" } else { "keyup" },
                                        "code": code,
                                        "swapCtrlCmd": false
                                    }),
                                );
                            }
                            ui.close_menu();
                        }
                    }
                })
                .response
                .on_hover_text(tr(self.locale, "keysMenuTip"));
                if ui
                    .button(if self.remote_fit_actual { "1:1" } else { "⊡" })
                    .on_hover_text(tr(
                        self.locale,
                        if self.remote_fit_actual {
                            "fitActualTip"
                        } else {
                            "fitWindowTip"
                        },
                    ))
                    .clicked()
                {
                    self.remote_fit_actual = !self.remote_fit_actual;
                }
            });
        });

        // Optional Right File Transfer Drawer
        if self.show_file_drawer {
            egui::SidePanel::right("remote_files_drawer")
                .exact_width(270.0)
                .show_inside(ui, |ui| {
                    ui.add_space(6.0);
                    if ui.button(tr(self.locale, "sendLocalFiles")).clicked() {
                        if let Some(files) = rfd::FileDialog::new()
                            .set_title(tr(self.locale, "dialogPickFilesTitle"))
                            .pick_files()
                        {
                            self.spawn_file_uploads(&peer, files);
                        }
                    }
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(tr(self.locale, "pullFromRemote"))
                            .size(11.5)
                            .color(egui::Color32::GRAY),
                    );
                    ui.horizontal(|ui| {
                        for (rk, k) in [
                            ("downloads", "dirDownloads"),
                            ("desktop", "dirDesktop"),
                            ("documents", "dirDocuments"),
                        ] {
                            if ui
                                .selectable_label(self.file_root == rk, tr(self.locale, k))
                                .clicked()
                            {
                                self.file_root = rk.into();
                                self.file_sub.clear();
                                self.hub.refresh_remote_files(&self.file_root, &self.file_sub);
                            }
                        }
                    });
                    if !self.file_sub.is_empty() && ui.link(tr(self.locale, "navUp")).clicked() {
                        if let Some((parent, _)) = self.file_sub.rsplit_once('/') {
                            self.file_sub = parent.to_string();
                        } else {
                            self.file_sub.clear();
                        }
                        self.hub.refresh_remote_files(&self.file_root, &self.file_sub);
                    }
                    ui.separator();
                    let entries = self.hub.remote_dir_entries.read().unwrap().clone();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        if entries.is_empty() {
                            ui.label(
                                egui::RichText::new(tr(self.locale, "emptyDir"))
                                    .color(egui::Color32::GRAY),
                            );
                        }
                        for ent in entries {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(&ent.name).size(12.0));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ent.is_dir {
                                            if ui.link(tr(self.locale, "openFolder")).clicked() {
                                                self.file_sub = ent.rel_path.clone();
                                                self.hub.refresh_remote_files(
                                                    &self.file_root,
                                                    &self.file_sub,
                                                );
                                            }
                                        } else if ui.link(tr(self.locale, "pullBtn")).clicked() {
                                            self.spawn_file_pull(
                                                &peer,
                                                &self.file_root.clone(),
                                                &ent.rel_path,
                                            );
                                        }
                                    },
                                );
                            });
                        }
                    });
                });
        }

        // Interactive Video Canvas
        let canvas_rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(canvas_rect, 0.0, egui::Color32::from_rgb(12, 12, 14));

        let video_rect = if let Some(ref tex) = self.remote_tex {
            let tsize = tex.size_vec2();
            let draw_sz = if self.remote_fit_actual {
                tsize
            } else {
                let s = (canvas_rect.width() / tsize.x.max(1.0))
                    .min(canvas_rect.height() / tsize.y.max(1.0));
                tsize * s
            };
            let dr = egui::Rect::from_center_size(canvas_rect.center(), draw_sz);
            ui.painter().image(
                tex.id(),
                dr,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
            dr
        } else {
            ui.painter().text(
                canvas_rect.center(),
                egui::Align2::CENTER_CENTER,
                tr(self.locale, "connectingCaption"),
                egui::FontId::proportional(14.0),
                egui::Color32::GRAY,
            );
            canvas_rect
        };

        let sense_resp = ui.allocate_rect(video_rect, egui::Sense::click_and_drag());
        if sense_resp.hovered() {
            let shape = self.hub.remote_cursor_shape.read().unwrap().clone();
            ctx.set_cursor_icon(map_cursor_icon(&shape));

            if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
                let nx = ((pos.x - video_rect.left()) / video_rect.width().max(1.0)).clamp(0.0, 1.0)
                    as f64;
                let ny = ((pos.y - video_rect.top()) / video_rect.height().max(1.0)).clamp(0.0, 1.0)
                    as f64;

                if (nx - self.last_sent_pos.0).abs() > 0.0002
                    || (ny - self.last_sent_pos.1).abs() > 0.0002
                {
                    self.last_sent_pos = (nx, ny);
                    if let Ok(dest) = format!("{}:{}", peer.ip, peer.media_port).parse() {
                        if let Some(ref udp) = *self.hub.media_udp.read().unwrap() {
                            udp.send_pointer_move(
                                self.hub.remote_session_hash.load(Ordering::Relaxed),
                                false,
                                nx,
                                ny,
                                dest,
                            );
                        }
                    }
                }

                ctx.input(|inp| {
                    for (egui_btn, code_btn) in [
                        (egui::PointerButton::Primary, 0),
                        (egui::PointerButton::Middle, 1),
                        (egui::PointerButton::Secondary, 2),
                    ] {
                        if inp.pointer.button_pressed(egui_btn) {
                            self.hub.send_to_peer(
                                &peer.device_id,
                                &json!({"type":"input_event","kind":"mousedown","button":code_btn,"nx":nx,"ny":ny}),
                            );
                        }
                        if inp.pointer.button_released(egui_btn) {
                            self.hub.send_to_peer(
                                &peer.device_id,
                                &json!({"type":"input_event","kind":"mouseup","button":code_btn,"nx":nx,"ny":ny}),
                            );
                        }
                    }
                    let scroll = inp.smooth_scroll_delta;
                    if scroll.x.abs() > 0.5 || scroll.y.abs() > 0.5 {
                        self.hub.send_to_peer(
                            &peer.device_id,
                            &json!({"type":"input_event","kind":"wheel","dx":-(scroll.x as i32),"dy":-(scroll.y as i32)}),
                        );
                    }
                });
            }
        }

        // Forward modifier transitions & keyboard events while remote workspace is active
        let swap = self.hub.config.read().remote_options.swap_cmd_ctrl;
        let cur_mods = ctx.input(|inp| inp.modifiers);
        for (changed, pressed, code) in [
            (cur_mods.ctrl != self.prev_mods.ctrl, cur_mods.ctrl, "ControlLeft"),
            (cur_mods.shift != self.prev_mods.shift, cur_mods.shift, "ShiftLeft"),
            (cur_mods.alt != self.prev_mods.alt, cur_mods.alt, "AltLeft"),
            (cur_mods.mac_cmd != self.prev_mods.mac_cmd, cur_mods.mac_cmd, "MetaLeft"),
        ] {
            if changed {
                self.hub.send_to_peer(
                    &peer.device_id,
                    &json!({
                        "type": "input_event",
                        "kind": if pressed { "keydown" } else { "keyup" },
                        "code": code,
                        "swapCtrlCmd": swap
                    }),
                );
            }
        }
        self.prev_mods = cur_mods;

        ctx.input(|inp| {
            for ev in &inp.events {
                if let egui::Event::Key {
                    key, pressed, repeat, ..
                } = ev
                {
                    if *repeat {
                        continue;
                    }
                    if let Some(dom_code) = map_egui_key_to_dom_code(*key) {
                        self.hub.send_to_peer(
                            &peer.device_id,
                            &json!({
                                "type": "input_event",
                                "kind": if *pressed { "keydown" } else { "keyup" },
                                "code": dom_code,
                                "swapCtrlCmd": swap
                            }),
                        );
                    }
                }
            }
        });

        // Drag & Drop files onto Remote Canvas
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if !dropped.is_empty() {
            if !self.hub.config.effective_license().unlocked {
                self.settings_ui.show_buyout = true;
            } else {
                let paths: Vec<PathBuf> = dropped.into_iter().filter_map(|d| d.path).collect();
                self.spawn_file_uploads(&peer, paths);
            }
        }
    }

    fn spawn_file_uploads(&self, peer: &PeerSnapshot, paths: Vec<PathBuf>) {
        let Ok(addr) = format!("{}:{}", peer.ip, peer.ctrl_port).parse::<SocketAddr>() else {
            return;
        };
        let pid = peer.device_id.clone();
        let hub = self.hub.clone();
        std::thread::spawn(move || {
            for p in paths {
                send_local_file_streaming(&hub.config, &pid, addr, &p, |prog| {
                    *hub.transfer_hud.write().unwrap() = Some(prog);
                });
            }
        });
    }

    fn spawn_file_pull(&self, peer: &PeerSnapshot, root: &str, rel: &str) {
        let Ok(addr) = format!("{}:{}", peer.ip, peer.ctrl_port).parse::<SocketAddr>() else {
            return;
        };
        let pid = peer.device_id.clone();
        let rk = root.to_string();
        let rp = rel.to_string();
        let hub = self.hub.clone();
        std::thread::spawn(move || {
            pull_remote_file_streaming(&hub.config, &pid, addr, &rk, &rp, |prog| {
                *hub.transfer_hud.write().unwrap() = Some(prog);
            });
        });
    }
}

impl eframe::App for OneGlassNativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let accent = self.apply_restraint_theme(ctx);
        ctx.request_repaint_after(Duration::from_millis(16));

        self.render_stage_viewport(ctx);

        let remote_peer = self.hub.remote_target.read().unwrap().clone();
        if let Some(peer) = remote_peer {
            egui::CentralPanel::default()
                .frame(egui::Frame::none().fill(ctx.style().visuals.panel_fill))
                .show(ctx, |ui| {
                    self.render_remote_workspace(ctx, ui, peer);
                });
        } else {
            // Fixed-height 48pt top navigation bar (never jumps when switching tabs)
            egui::TopBottomPanel::top("og_top_nav")
                .exact_height(48.0)
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add_space(12.0);
                        ui.label(egui::RichText::new("OneGlass").size(15.0).strong());
                        ui.add_space(24.0);
                        if ui
                            .selectable_label(
                                self.active_tab == "stage",
                                tr(self.locale, "availableDisplay"),
                            )
                            .clicked()
                        {
                            self.active_tab = "stage";
                        }
                        if ui
                            .selectable_label(
                                self.active_tab == "settings",
                                tr(self.locale, "settings"),
                            )
                            .clicked()
                        {
                            self.active_tab = "settings";
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(12.0);
                            let pin = self.hub.config.read().pin_code;
                            if ui
                                .button(
                                    egui::RichText::new(format!(
                                        "{} {}",
                                        tr(self.locale, "connectionCode"),
                                        pin
                                    ))
                                    .monospace()
                                    .size(12.0),
                                )
                                .on_hover_text(tr(self.locale, "pinTip"))
                                .clicked()
                            {
                                input_win32::write_clipboard_text(&pin);
                                self.hub.show_toast(tr_vars(
                                    self.locale,
                                    "copiedPinToast",
                                    &[("pin", &pin)],
                                ));
                            }
                        });
                    });
                });

            egui::CentralPanel::default().show(ctx, |ui| {
                if self.active_tab == "settings" {
                    render_settings_tab(ui, &self.hub, &mut self.settings_ui, &mut self.locale);
                } else {
                    self.render_home_stage(ui, accent);
                }
            });
        }

        // Bottom-right File Transfer Progress HUD
        let hud_opt = self.hub.transfer_hud.read().unwrap().clone();
        if let Some(hud) = hud_opt {
            egui::Area::new(egui::Id::new("transfer_hud_overlay"))
                .anchor(egui::Align2::RIGHT_BOTTOM, [-18.0, -18.0])
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        let k = if hud.status == "done" {
                            match hud.direction.as_str() {
                                "send" => "sentDone",
                                "pull" => "pulledDone",
                                _ => "receivedDone",
                            }
                        } else if hud.status == "error" {
                            "transferFailed"
                        } else {
                            match hud.direction.as_str() {
                                "send" => "sendingFile",
                                "pull" => "pullingFile",
                                _ => "receivingFile",
                            }
                        };
                        ui.horizontal(|ui| {
                            ui.label(tr_vars(self.locale, k, &[("name", &hud.file_name)]));
                            if hud.status == "transferring" {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{}% · {:.1} MB/s",
                                        hud.percent, hud.speed_mbps
                                    ))
                                    .monospace()
                                    .size(11.5)
                                    .color(egui::Color32::GRAY),
                                );
                            }
                            if let Some(ref sp) = hud.saved_path {
                                if ui.link(tr(self.locale, "revealInFolder")).clicked() {
                                    if let Some(parent) = std::path::Path::new(sp).parent() {
                                        open_external_target(&parent.to_string_lossy());
                                    }
                                    *self.hub.transfer_hud.write().unwrap() = None;
                                }
                            } else if hud.status != "transferring" && ui.small_button("×").clicked()
                            {
                                *self.hub.transfer_hud.write().unwrap() = None;
                            }
                        });
                    });
                });
        }

        // Transient Toast Pill
        let toast_now = self.hub.toast_msg.read().unwrap().clone();
        if let Some((msg, exp)) = toast_now {
            if now_ms() < exp {
                egui::Area::new(egui::Id::new("toast_overlay"))
                    .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -24.0])
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.label(egui::RichText::new(msg).size(12.5));
                        });
                    });
            } else {
                *self.hub.toast_msg.write().unwrap() = None;
            }
        }

        render_modals(
            ctx,
            &self.hub,
            &mut self.settings_ui,
            self.locale,
            accent,
        );
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.hub.shutdown();
    }
}

fn map_cursor_icon(shape: &str) -> egui::CursorIcon {
    match shape {
        "text" => egui::CursorIcon::Text,
        "pointer" => egui::CursorIcon::PointingHand,
        "ew-resize" => egui::CursorIcon::ResizeHorizontal,
        "ns-resize" => egui::CursorIcon::ResizeVertical,
        "nwse-resize" => egui::CursorIcon::ResizeNwSe,
        "nesw-resize" => egui::CursorIcon::ResizeNeSw,
        "move" => egui::CursorIcon::Move,
        "not-allowed" => egui::CursorIcon::NotAllowed,
        "crosshair" => egui::CursorIcon::Crosshair,
        _ => egui::CursorIcon::Default,
    }
}

fn map_egui_key_to_dom_code(k: egui::Key) -> Option<&'static str> {
    use egui::Key::*;
    Some(match k {
        A => "KeyA",
        B => "KeyB",
        C => "KeyC",
        D => "KeyD",
        E => "KeyE",
        F => "KeyF",
        G => "KeyG",
        H => "KeyH",
        I => "KeyI",
        J => "KeyJ",
        K => "KeyK",
        L => "KeyL",
        M => "KeyM",
        N => "KeyN",
        O => "KeyO",
        P => "KeyP",
        Q => "KeyQ",
        R => "KeyR",
        S => "KeyS",
        T => "KeyT",
        U => "KeyU",
        V => "KeyV",
        W => "KeyW",
        X => "KeyX",
        Y => "KeyY",
        Z => "KeyZ",
        Num0 => "Digit0",
        Num1 => "Digit1",
        Num2 => "Digit2",
        Num3 => "Digit3",
        Num4 => "Digit4",
        Num5 => "Digit5",
        Num6 => "Digit6",
        Num7 => "Digit7",
        Num8 => "Digit8",
        Num9 => "Digit9",
        Enter => "Enter",
        Escape => "Escape",
        Backspace => "Backspace",
        Tab => "Tab",
        Space => "Space",
        Delete => "Delete",
        Insert => "Insert",
        Home => "Home",
        End => "End",
        PageUp => "PageUp",
        PageDown => "PageDown",
        ArrowLeft => "ArrowLeft",
        ArrowUp => "ArrowUp",
        ArrowRight => "ArrowRight",
        ArrowDown => "ArrowDown",
        Minus => "Minus",
        Equals => "Equal",
        OpenBracket => "BracketLeft",
        CloseBracket => "BracketRight",
        Backslash => "Backslash",
        Semicolon => "Semicolon",
        Quote => "Quote",
        Backtick => "Backquote",
        Comma => "Comma",
        Period => "Period",
        Slash => "Slash",
        F1 => "F1",
        F2 => "F2",
        F3 => "F3",
        F4 => "F4",
        F5 => "F5",
        F6 => "F6",
        F7 => "F7",
        F8 => "F8",
        F9 => "F9",
        F10 => "F10",
        F11 => "F11",
        F12 => "F12",
        _ => return None,
    })
}
