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
mod ui_widgets;

use crate::config::{now_ms, resolve_locale, tr, tr_vars, ConfigStore};
use crate::files::{pull_remote_file_streaming, send_local_file_streaming};
use crate::hub::{HubEngine, PeerSnapshot};
use crate::input_win32::open_external_target;
use crate::ui_settings::{render_modals, render_settings_tab, SettingsUiState};
use crate::ui_widgets::{
    apple_back_capsule, apple_device_capsule, apple_gear_circle_btn, apple_peer_capsule,
    apple_primary_btn, apple_secondary_btn, draw_monitor_sculpture_card, toolbar_icon_btn,
    MonitorCardSpec, Palette, ToolbarIcon,
};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Rounding, Sense, Stroke, Vec2};
use serde_json::json;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

static SKY_JPG_BYTES: &[u8] = include_bytes!("../../assets/screen-sky.jpg");
static APP_ICON_PNG_BYTES: &[u8] = include_bytes!("../../assets/icon.png");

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
    let hub = HubEngine::new(store);
    hub.start(42890, 42891, true);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("OneGlass")
        .with_inner_size([760.0, 520.0])
        .with_min_inner_size([620.0, 460.0]);

    if let Ok(dyn_img) = image::load_from_memory(APP_ICON_PNG_BYTES) {
        let rgba = dyn_img.resize_exact(64, 64, image::imageops::FilterType::Lanczos3).to_rgba8();
        viewport = viewport.with_icon(Arc::new(egui::IconData {
            rgba: rgba.into_raw(),
            width: 64,
            height: 64,
        }));
    }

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
            Ok(Box::new(OneGlassNativeApp::new(hub_app, &cc.egui_ctx)))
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

fn decode_embedded_texture(
    ctx: &egui::Context,
    name: &str,
    raw_bytes: &[u8],
) -> Option<egui::TextureHandle> {
    let img = image::load_from_memory(raw_bytes).ok()?.to_rgba8();
    let dims = [img.width() as usize, img.height() as usize];
    let cimg = egui::ColorImage::from_rgba_unmultiplied(dims, img.as_raw());
    Some(ctx.load_texture(name, cimg, egui::TextureOptions::LINEAR))
}

struct OneGlassNativeApp {
    hub: Arc<HubEngine>,
    locale: &'static str,
    active_tab: &'static str, // "stage" | "settings"
    settings_ui: SettingsUiState,
    sky_tex: Option<egui::TextureHandle>,
    icon_tex: Option<egui::TextureHandle>,
    remote_tex: Option<egui::TextureHandle>,
    stage_tex: Option<egui::TextureHandle>,
    remote_fit_actual: bool,
    remote_fullscreen: bool,
    show_file_drawer: bool,
    file_root: String,
    file_sub: String,
    last_sent_pos: (f64, f64),
    prev_mods: egui::Modifiers,
}

impl OneGlassNativeApp {
    fn new(hub: Arc<HubEngine>, ctx: &egui::Context) -> Self {
        let cfg = hub.config.read();
        let locale = resolve_locale(&cfg.language);
        let mut settings_ui = SettingsUiState::default();
        if !cfg.onboarding_completed {
            settings_ui.show_onboarding = true;
        }
        let sky_tex = decode_embedded_texture(ctx, "sky_wallpaper", SKY_JPG_BYTES);
        let icon_tex = decode_embedded_texture(ctx, "app_icon", APP_ICON_PNG_BYTES);
        Self {
            hub,
            locale,
            active_tab: "stage",
            settings_ui,
            sky_tex,
            icon_tex,
            remote_tex: None,
            stage_tex: None,
            remote_fit_actual: false,
            remote_fullscreen: false,
            show_file_drawer: false,
            file_root: "downloads".into(),
            file_sub: String::new(),
            last_sent_pos: (-1.0, -1.0),
            prev_mods: egui::Modifiers::NONE,
        }
    }

    fn sync_egui_style(&self, ctx: &egui::Context) -> Palette {
        let dark = ctx.style().visuals.dark_mode;
        let pal = Palette::from_dark(dark);
        let mut style = (*ctx.style()).clone();
        style.visuals.selection.bg_fill = pal.accent;
        style.visuals.hyperlink_color = pal.accent;
        style.visuals.panel_fill = pal.bg;
        style.visuals.window_fill = pal.card_bg;
        style.visuals.extreme_bg_color = if dark {
            Color32::from_rgb(30, 30, 34)
        } else {
            Color32::from_rgb(250, 250, 252)
        };
        style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.card_border);
        style.visuals.widgets.inactive.bg_fill = style.visuals.extreme_bg_color;
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.card_border);
        style.visuals.widgets.inactive.rounding = Rounding::same(6.0);
        style.visuals.widgets.hovered.rounding = Rounding::same(6.0);
        style.visuals.widgets.active.rounding = Rounding::same(6.0);
        style.visuals.window_rounding = Rounding::same(12.0);
        ctx.set_style(style);
        pal
    }

    fn render_top_chrome_bar(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let cfg = self.hub.config.read();
        let (bar_rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());

        // Centered "Settings" title when in Settings tab (matching Mac TopChromeBar)
        if self.active_tab == "settings" {
            ui.painter().text(
                bar_rect.center(),
                egui::Align2::CENTER_CENTER,
                tr(self.locale, "settings"),
                FontId::proportional(13.5),
                pal.text_primary,
            );
        }

        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar_rect.shrink2(Vec2::new(16.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );

        if self.active_tab == "settings"
            && apple_back_capsule(&mut child, tr(self.locale, "back"), pal).clicked()
        {
            self.active_tab = "stage";
        }

        child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if apple_gear_circle_btn(ui, self.active_tab == "settings", pal).clicked() {
                self.active_tab = if self.active_tab == "settings" {
                    "stage"
                } else {
                    "settings"
                };
            }
            ui.add_space(8.0);
            apple_device_capsule(ui, &cfg.device_name, pal);

            // Show PIN badge in top bar when acting as client (!is_display_host)
            if self.active_tab == "stage" && cfg.require_pin_pairing && !cfg.is_display_host {
                ui.add_space(8.0);
                let pin_txt = format!("{}  {}", tr(self.locale, "connectionCode"), cfg.pin_code);
                if apple_secondary_btn(ui, &pin_txt, pal)
                    .on_hover_text(tr(self.locale, "pinTip"))
                    .clicked()
                {
                    input_win32::write_clipboard_text(&cfg.pin_code);
                    self.hub.show_toast(tr_vars(
                        self.locale,
                        "copiedPinToast",
                        &[("pin", &cfg.pin_code)],
                    ));
                }
            }
        });
    }

    fn render_home_stage(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let cfg = self.hub.config.read();
        let mons = self.hub.monitors.read().unwrap().clone();
        let stacks = self.hub.local_stacks.read().unwrap().clone();
        let mut all_peers: Vec<PeerSnapshot> =
            self.hub.peers.read().unwrap().values().cloned().collect();
        all_peers.sort_by(|a, b| a.device_name.cmp(&b.device_name));
        let extend_status = self.hub.extend_status.read().unwrap().clone();

        let featured_host = if !cfg.is_display_host {
            all_peers.iter().find(|p| p.is_display_host).cloned()
        } else {
            None
        };

        let bottom_peers: Vec<PeerSnapshot> = all_peers
            .into_iter()
            .filter(|p| Some(&p.device_id) != featured_host.as_ref().map(|h| &h.device_id))
            .collect();

        let total_avail = ui.available_rect_before_wrap();
        let bottom_bar_h = if bottom_peers.is_empty() { 0.0 } else { 46.0 };
        let stage_area_h = (total_avail.height() - bottom_bar_h).max(290.0);

        // Determine if primary CTA button appears beneath MonitorSculptureCard
        let primary_mon = mons.first();
        let mon_id = primary_mon.map(|m| m.id.clone()).unwrap_or_else(|| "1".into());
        let local_stack = stacks.get(&mon_id).cloned().unwrap_or_default();
        let host_occupied =
            cfg.is_display_host && local_stack.last().map(|s| s.role == "extend").unwrap_or(false);
        let has_cta_below = host_occupied || !cfg.is_display_host;

        let content_h = 258.0 + if has_cta_below { 52.0 } else { 0.0 };
        let sym_top_pad = ((stage_area_h - content_h) * 0.5).max(10.0);

        ui.allocate_ui_with_layout(
            Vec2::new(total_avail.width(), stage_area_h),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.add_space(sym_top_pad);

                if cfg.is_display_host {
                    let w_str = primary_mon.map(|m| m.width).unwrap_or(2560).to_string();
                    let h_str = primary_mon.map(|m| m.height).unwrap_or(1440).to_string();
                    let top_member = local_stack.last();

                    let eyebrow = if host_occupied {
                        tr(self.locale, "extendingEyebrow")
                    } else {
                        tr(self.locale, "selfScreenReady")
                    };
                    let headline = if host_occupied {
                        top_member
                            .map(|m| m.device_name.as_str())
                            .unwrap_or(&cfg.device_name)
                    } else {
                        &cfg.device_name
                    };
                    let pin_opt = if !host_occupied && cfg.require_pin_pairing {
                        Some(cfg.pin_code.as_str())
                    } else {
                        None
                    };
                    let caption = if host_occupied {
                        tr_vars(
                            self.locale,
                            "returnAfterExit",
                            &[("w", &w_str), ("h", &h_str)],
                        )
                    } else {
                        tr_vars(
                            self.locale,
                            "waitingConnect",
                            &[("w", &w_str), ("h", &h_str)],
                        )
                    };

                    let copied = draw_monitor_sculpture_card(
                        ui,
                        &MonitorCardSpec {
                            eyebrow,
                            headline,
                            pin_code: pin_opt,
                            pin_label: tr(self.locale, "connectionCode"),
                            caption: &caption,
                            is_active: host_occupied,
                            sky_tex: self.sky_tex.as_ref(),
                        },
                        pal,
                    );
                    if copied {
                        input_win32::write_clipboard_text(&cfg.pin_code);
                        self.hub.show_toast(tr_vars(
                            self.locale,
                            "copiedPinToast",
                            &[("pin", &cfg.pin_code)],
                        ));
                    }

                    if host_occupied {
                        ui.add_space(16.0);
                        if apple_primary_btn(
                            ui,
                            tr(self.locale, "switchBackPrev"),
                            pal.danger,
                            180.0,
                        )
                        .clicked()
                        {
                            self.hub.pop_host_top(Some(&mon_id));
                        }
                    }
                } else if let Some(ref hp) = featured_host {
                    let mon = hp.monitors.first();
                    let target_mid = mon.map(|m| m.id.clone()).unwrap_or_else(|| "1".into());
                    let w_s = mon.map(|m| m.width).unwrap_or(2560).to_string();
                    let h_s = mon.map(|m| m.height).unwrap_or(1440).to_string();
                    let is_mine = extend_status != "idle"
                        && self.hub.extend_host_id.read().unwrap().as_deref()
                            == Some(&hp.device_id);

                    let eyebrow = if extend_status == "parked" {
                        tr(self.locale, "parkedEyebrow")
                    } else if is_mine {
                        tr(self.locale, "activeMirror")
                    } else {
                        tr(self.locale, "availableDisplay")
                    };
                    let caption = if is_mine {
                        tr_vars(
                            self.locale,
                            "liveConnectedCaption",
                            &[
                                ("w", &w_s),
                                ("h", &h_s),
                                ("fps", &cfg.display.fps.to_string()),
                            ],
                        )
                    } else {
                        tr_vars(self.locale, "showingDesktop", &[("w", &w_s), ("h", &h_s)])
                    };

                    draw_monitor_sculpture_card(
                        ui,
                        &MonitorCardSpec {
                            eyebrow,
                            headline: &hp.device_name,
                            pin_code: None,
                            pin_label: "",
                            caption: &caption,
                            is_active: is_mine,
                            sky_tex: self.sky_tex.as_ref(),
                        },
                        pal,
                    );

                    ui.add_space(16.0);
                    if is_mine {
                        if apple_primary_btn(ui, tr(self.locale, "leaveMirror"), pal.danger, 184.0)
                            .clicked()
                        {
                            self.hub.stop_extend_session(true);
                        }
                    } else if apple_primary_btn(
                        ui,
                        tr(self.locale, "joinMirror"),
                        pal.accent,
                        184.0,
                    )
                    .clicked()
                    {
                        self.hub.initiate_extend(hp, &target_mid);
                    }
                } else {
                    draw_monitor_sculpture_card(
                        ui,
                        &MonitorCardSpec {
                            eyebrow: "",
                            headline: tr(self.locale, "searchingTitle"),
                            pin_code: None,
                            pin_label: "",
                            caption: tr(self.locale, "searchingCaption"),
                            is_active: false,
                            sky_tex: self.sky_tex.as_ref(),
                        },
                        pal,
                    );

                    ui.add_space(16.0);
                    ui.horizontal(|ui| {
                        let row_w = 240.0;
                        let pad = ((ui.available_width() - row_w) * 0.5).max(0.0);
                        ui.add_space(pad);
                        if apple_primary_btn(ui, tr(self.locale, "rescan"), pal.accent, 120.0)
                            .clicked()
                        {
                            self.hub.refresh_hardware();
                            self.hub
                                .show_toast(tr(self.locale, "rescanningToast").to_string());
                        }
                        ui.add_space(10.0);
                        if ui.link(tr(self.locale, "connectByIpLink")).clicked() {
                            self.active_tab = "settings";
                        }
                    });
                }
            },
        );

        // Bottom Online Peers Capsule Strip (matching Mac `HomeStageView` bottom bar 1:1!)
        if !bottom_peers.is_empty() {
            let line_rect = ui.available_rect_before_wrap();
            ui.painter()
                .hline(line_rect.x_range(), line_rect.top(), Stroke::new(1.0, pal.divider));
            ui.allocate_ui_with_layout(
                Vec2::new(total_avail.width(), 44.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add_space(20.0);
                    ui.label(
                        egui::RichText::new(tr(self.locale, "otherDevices"))
                            .size(11.5)
                            .color(pal.text_tertiary),
                    );
                    ui.add_space(6.0);
                    for peer in &bottom_peers {
                        if apple_peer_capsule(
                            ui,
                            &peer.device_name,
                            tr(self.locale, "remoteControl"),
                            pal,
                        )
                        .clicked()
                        {
                            self.hub.initiate_remote(peer, None);
                        }
                        ui.add_space(6.0);
                    }
                },
            );
        }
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
                    .frame(egui::Frame::none().fill(Color32::BLACK))
                    .show(ctx, |ui| {
                        let avail = ui.max_rect();
                        let draw_rect = if let Some(ref tex) = stage_tex {
                            let tsize = tex.size_vec2();
                            let scale = (avail.width() / tsize.x.max(1.0))
                                .min(avail.height() / tsize.y.max(1.0));
                            let draw_sz = tsize * scale;
                            let dr = Rect::from_center_size(avail.center(), draw_sz);
                            ui.painter().image(
                                tex.id(),
                                dr,
                                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                Color32::WHITE,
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

                        if let Some(ref owner_id) = owner_opt {
                            let peer_opt = hub.peers.read().unwrap().get(owner_id).cloned();
                            ctx.input(|inp| {
                                if let Some(pos) = inp.pointer.hover_pos() {
                                    let nx = ((pos.x - draw_rect.left()) / draw_rect.width().max(1.0))
                                        .clamp(0.0, 1.0)
                                        as f64;
                                    let ny = ((pos.y - draw_rect.top()) / draw_rect.height().max(1.0))
                                        .clamp(0.0, 1.0)
                                        as f64;

                                    if inp.pointer.delta() != Vec2::ZERO {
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
                                    if let egui::Event::Key {
                                        key,
                                        pressed,
                                        repeat: false,
                                        ..
                                    } = ev
                                    {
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

                        if in_exit_zone {
                            egui::Area::new(egui::Id::new("stage_disconnect_area"))
                                .fixed_pos(Pos2::new(avail.right() - 176.0, avail.top() + 18.0))
                                .show(ctx, |ui| {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new(tr(loc, "stageDisconnect"))
                                                    .color(Color32::WHITE)
                                                    .size(13.0),
                                            )
                                            .fill(Color32::from_rgba_unmultiplied(28, 28, 32, 220))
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

    fn render_remote_workspace(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        peer: PeerSnapshot,
        pal: &Palette,
    ) {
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

        // Top 38pt Chrome Bar matching Mac `RemoteWorkspaceView` 1:1!
        let (top_r, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 38.0), Sense::hover());
        ui.painter()
            .hline(top_r.x_range(), top_r.bottom(), Stroke::new(1.0, pal.divider));

        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(top_r.shrink2(Vec2::new(14.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );

        bar.label(
            egui::RichText::new(&peer.device_name)
                .size(13.0)
                .strong()
                .color(pal.text_primary),
        );

        if peer.monitors.len() > 1 {
            bar.add_space(6.0);
            let cur_m = self
                .hub
                .remote_monitor_id
                .read()
                .unwrap()
                .clone()
                .unwrap_or_else(|| "1".into());
            for (i, m) in peer.monitors.iter().enumerate() {
                let lbl = tr_vars(self.locale, "screenTab", &[("n", &(i + 1).to_string())]);
                if bar.selectable_label(cur_m == m.id, lbl).clicked() {
                    self.hub.initiate_remote(&peer, Some(m.id.clone()));
                }
            }
        }

        bar.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if apple_secondary_btn(ui, tr(self.locale, "endSession"), pal).clicked() {
                self.hub.stop_remote_session();
                return;
            }
            ui.add_space(6.0);

            let fs_tip = tr(
                self.locale,
                if self.remote_fullscreen {
                    "exitFullscreen"
                } else {
                    "enterFullscreen"
                },
            );
            if toolbar_icon_btn(
                ui,
                ToolbarIcon::Fullscreen,
                self.remote_fullscreen,
                fs_tip,
                pal,
            )
            .clicked()
            {
                self.remote_fullscreen = !self.remote_fullscreen;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.remote_fullscreen));
            }

            let kb_popup_id = ui.make_persistent_id("remote_kb_popup");
            let kb_resp = toolbar_icon_btn(
                ui,
                ToolbarIcon::Keyboard,
                false,
                tr(self.locale, "keysMenuTip"),
                pal,
            );
            if kb_resp.clicked() {
                ui.memory_mut(|m| m.toggle_popup(kb_popup_id));
            }
            egui::popup_below_widget(
                ui,
                kb_popup_id,
                &kb_resp,
                egui::PopupCloseBehavior::CloseOnClickOutside,
                |ui| {
                    ui.set_min_width(170.0);
                    let cur_swap = self.hub.config.read().remote_options.swap_cmd_ctrl;
                    let swap_lbl = tr(
                        self.locale,
                        if cur_swap { "cmdSwapOn" } else { "cmdSwapOff" },
                    );
                    if ui.button(swap_lbl).clicked() {
                        self.hub
                            .config
                            .update(|c| c.remote_options.swap_cmd_ctrl = !cur_swap);
                        ui.memory_mut(|m| m.close_popup());
                    }
                    ui.separator();
                    for (lbl_k, combo_name) in [
                        ("sendWinKey", "win"),
                        ("sendAltTab", "alt_tab"),
                        ("sendWinD", "win_d"),
                        ("sendTaskMgr", "task_mgr"),
                    ] {
                        if ui.button(tr(self.locale, lbl_k)).clicked() {
                            self.hub.send_to_peer(
                                &peer.device_id,
                                &json!({"type": "input_event", "kind": "combo", "combo": combo_name}),
                            );
                            ui.memory_mut(|m| m.close_popup());
                        }
                    }
                },
            );

            if toolbar_icon_btn(
                ui,
                ToolbarIcon::FolderPlus,
                self.show_file_drawer,
                tr(self.locale, "fileTransferTip"),
                pal,
            )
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

            let fit_tip = tr(
                self.locale,
                if self.remote_fit_actual {
                    "fitActualTip"
                } else {
                    "fitWindowTip"
                },
            );
            if toolbar_icon_btn(
                ui,
                ToolbarIcon::AspectRatio,
                self.remote_fit_actual,
                fit_tip,
                pal,
            )
            .clicked()
            {
                self.remote_fit_actual = !self.remote_fit_actual;
            }

            if let Ok(player) = self.hub.audio_player.lock() {
                let muted = player.is_muted();
                let tip = tr(
                    self.locale,
                    if muted { "audioOffTip" } else { "audioOnTip" },
                );
                if toolbar_icon_btn(ui, ToolbarIcon::Speaker(muted), !muted, tip, pal).clicked() {
                    let next_muted = !muted;
                    player.set_muted(next_muted);
                    self.hub.send_to_peer(
                        &peer.device_id,
                        &json!({"type": "remote_audio", "enabled": !next_muted}),
                    );
                }
            }

            ui.add_space(6.0);
            let fps = self.hub.live_fps.load(Ordering::Relaxed);
            let mbps = (self.hub.live_kbps.load(Ordering::Relaxed) as f64) / 1000.0;
            let summary = tr_vars(
                self.locale,
                "netReadySummary",
                &[
                    ("rtt", "--"),
                    ("fps", &fps.to_string()),
                    ("mbps", &format!("{:.1}", mbps)),
                ],
            );
            apple_device_capsule(ui, &summary, pal);
        });

        // Optional Right File Transfer Drawer
        if self.show_file_drawer {
            egui::SidePanel::right("remote_files_drawer")
                .exact_width(276.0)
                .frame(
                    egui::Frame::none()
                        .fill(pal.card_bg)
                        .inner_margin(egui::Margin::same(12.0))
                        .stroke(Stroke::new(1.0, pal.divider)),
                )
                .show_inside(ui, |ui| {
                    if apple_primary_btn(ui, tr(self.locale, "sendLocalFiles"), pal.accent, 248.0)
                        .clicked()
                    {
                        if let Some(files) = rfd::FileDialog::new()
                            .set_title(tr(self.locale, "dialogPickFilesTitle"))
                            .pick_files()
                        {
                            self.spawn_file_uploads(&peer, files);
                        }
                    }
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new(tr(self.locale, "pullFromRemote"))
                            .size(11.5)
                            .color(pal.text_secondary),
                    );
                    ui.add_space(4.0);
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
                    ui.add_space(4.0);
                    ui.separator();
                    let entries = self.hub.remote_dir_entries.read().unwrap().clone();
                    egui::ScrollArea::vertical().show(ui, |ui| {
                        if entries.is_empty() {
                            ui.add_space(8.0);
                            ui.label(
                                egui::RichText::new(tr(self.locale, "emptyDir"))
                                    .size(12.0)
                                    .color(pal.text_tertiary),
                            );
                        }
                        for ent in entries {
                            ui.add_space(2.0);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(&ent.name)
                                        .size(12.0)
                                        .color(pal.text_primary),
                                );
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

        // Interactive Video Surface
        let canvas_rect = ui.available_rect_before_wrap();
        ui.painter()
            .rect_filled(canvas_rect, 0.0, Color32::from_rgb(10, 10, 12));

        let video_rect = if let Some(ref tex) = self.remote_tex {
            let tsize = tex.size_vec2();
            let draw_sz = if self.remote_fit_actual {
                tsize
            } else {
                let s = (canvas_rect.width() / tsize.x.max(1.0))
                    .min(canvas_rect.height() / tsize.y.max(1.0));
                tsize * s
            };
            let dr = Rect::from_center_size(canvas_rect.center(), draw_sz);
            ui.painter().image(
                tex.id(),
                dr,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            dr
        } else {
            ui.painter().text(
                canvas_rect.center(),
                egui::Align2::CENTER_CENTER,
                tr(self.locale, "connectingCaption"),
                FontId::proportional(13.5),
                Color32::from_rgb(142, 142, 148),
            );
            canvas_rect
        };

        // Drag-hover visual overlay matching Mac `RemoteWorkspaceView`!
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering_files {
            ui.painter().rect_filled(
                canvas_rect,
                0.0,
                Color32::from_rgba_unmultiplied(0, 113, 227, 46),
            );
            let card = Rect::from_center_size(canvas_rect.center(), Vec2::new(340.0, 86.0));
            ui.painter()
                .rect_filled(card, 14.0, Color32::from_rgba_unmultiplied(20, 20, 24, 226));
            ui.painter()
                .rect_stroke(card, 14.0, Stroke::new(1.5, pal.accent));
            ui.painter().text(
                card.center() - Vec2::new(0.0, 11.0),
                egui::Align2::CENTER_CENTER,
                tr_vars(
                    self.locale,
                    "dropOverlayTitle",
                    &[("name", &peer.device_name)],
                ),
                FontId::proportional(14.5),
                Color32::WHITE,
            );
            ui.painter().text(
                card.center() + Vec2::new(0.0, 13.0),
                egui::Align2::CENTER_CENTER,
                tr(self.locale, "dropOverlaySub"),
                FontId::proportional(11.5),
                Color32::from_rgb(180, 180, 188),
            );
        }

        let sense_resp = ui.allocate_rect(video_rect, Sense::click_and_drag());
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

        let swap = self.hub.config.read().remote_options.swap_cmd_ctrl;
        let cur_mods = ctx.input(|inp| inp.modifiers);
        for (changed, pressed, code) in [
            (
                cur_mods.ctrl != self.prev_mods.ctrl,
                cur_mods.ctrl,
                "ControlLeft",
            ),
            (
                cur_mods.shift != self.prev_mods.shift,
                cur_mods.shift,
                "ShiftLeft",
            ),
            (cur_mods.alt != self.prev_mods.alt, cur_mods.alt, "AltLeft"),
            (
                cur_mods.mac_cmd != self.prev_mods.mac_cmd,
                cur_mods.mac_cmd,
                "MetaLeft",
            ),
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
                    key,
                    pressed,
                    repeat: false,
                    ..
                } = ev
                {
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
        let pal = self.sync_egui_style(ctx);
        ctx.request_repaint_after(Duration::from_millis(16));

        self.render_stage_viewport(ctx);

        let remote_peer = self.hub.remote_target.read().unwrap().clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(pal.bg))
            .show(ctx, |ui| {
                if let Some(peer) = remote_peer {
                    self.render_remote_workspace(ctx, ui, peer, &pal);
                } else {
                    self.render_top_chrome_bar(ui, &pal);
                    if self.active_tab == "settings" {
                        render_settings_tab(
                            ui,
                            &self.hub,
                            &mut self.settings_ui,
                            &mut self.locale,
                            &pal,
                        );
                    } else {
                        self.render_home_stage(ui, &pal);
                    }
                }
            });

        // Bottom-right Apple Capsule File Transfer HUD
        let hud_opt = self.hub.transfer_hud.read().unwrap().clone();
        if let Some(hud) = hud_opt {
            egui::Area::new(egui::Id::new("transfer_hud_overlay"))
                .anchor(egui::Align2::RIGHT_BOTTOM, [-18.0, -18.0])
                .show(ctx, |ui| {
                    egui::Frame::none()
                        .fill(pal.card_bg)
                        .rounding(Rounding::same(10.0))
                        .stroke(Stroke::new(1.0, pal.card_border))
                        .shadow(egui::epaint::Shadow {
                            offset: Vec2::new(0.0, 6.0),
                            blur: 18.0,
                            spread: 0.0,
                            color: Color32::from_rgba_unmultiplied(0, 0, 0, 36),
                        })
                        .inner_margin(egui::Margin::symmetric(14.0, 9.0))
                        .show(ui, |ui| {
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
                                ui.label(
                                    egui::RichText::new(tr_vars(
                                        self.locale,
                                        k,
                                        &[("name", &hud.file_name)],
                                    ))
                                    .size(12.2)
                                    .color(pal.text_primary),
                                );
                                if hud.status == "transferring" {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{}% · {:.1} MB/s",
                                            hud.percent, hud.speed_mbps
                                        ))
                                        .monospace()
                                        .size(11.5)
                                        .color(pal.text_secondary),
                                    );
                                }
                                if let Some(ref sp) = hud.saved_path {
                                    if ui.link(tr(self.locale, "revealInFolder")).clicked() {
                                        if let Some(parent) = std::path::Path::new(sp).parent() {
                                            open_external_target(&parent.to_string_lossy());
                                        }
                                        *self.hub.transfer_hud.write().unwrap() = None;
                                    }
                                } else if hud.status != "transferring"
                                    && ui.small_button("×").clicked()
                                {
                                    *self.hub.transfer_hud.write().unwrap() = None;
                                }
                            });
                        });
                });
        }

        // Bottom Capsule Toast matching Mac (`Color.black.opacity(0.82), in: Capsule()`)
        let toast_now = self.hub.toast_msg.read().unwrap().clone();
        if let Some((msg, exp)) = toast_now {
            if now_ms() < exp {
                egui::Area::new(egui::Id::new("toast_overlay"))
                    .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -18.0])
                    .interactable(false)
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(Color32::from_rgba_unmultiplied(18, 18, 22, 214))
                            .rounding(Rounding::same(18.0))
                            .inner_margin(egui::Margin::symmetric(16.0, 7.0))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(msg)
                                        .size(12.5)
                                        .color(Color32::WHITE),
                                );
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
            &pal,
            self.icon_tex.as_ref(),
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
