use crate::config::{resolve_locale, tr, tr_vars};
use crate::generated_i18n::{LINK_APP_STORE_REVIEW, LINK_PRIVACY, LINK_SUPPORT};
use crate::hub::HubEngine;
use crate::input_win32::open_external_target;
use crate::ui_widgets::{
    apple_card_frame, apple_menu_pill, apple_primary_btn, apple_switch, Palette,
};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Rounding, Sense, Stroke, TextureHandle, Vec2};
use std::sync::Arc;

const LABEL_ZH_HANS: &str = "\u{7B80}\u{4F53}\u{4E2D}\u{6587}";
const LABEL_ZH_HANT: &str = "\u{7E41}\u{9AD4}\u{4E2D}\u{6587}";
const LABEL_JA: &str = "\u{65E5}\u{672C}\u{8A9E}";

pub struct SettingsUiState {
    pub name_draft: String,
    pub name_initialized: bool,
    pub manual_ip_draft: String,
    pub pin_input: String,
    pub show_buyout: bool,
    pub show_onboarding: bool,
    pub onboarding_step: usize,
}

impl Default for SettingsUiState {
    fn default() -> Self {
        Self {
            name_draft: String::new(),
            name_initialized: false,
            manual_ip_draft: String::new(),
            pin_input: String::new(),
            show_buyout: false,
            show_onboarding: false,
            onboarding_step: 0,
        }
    }
}

fn section_header(ui: &mut egui::Ui, text: &str, pal: &Palette) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(text)
                .size(12.0)
                .strong()
                .color(pal.text_secondary),
        );
    });
    ui.add_space(5.0);
}

fn aligned_row<R>(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: Option<&str>,
    show_divider: bool,
    pal: &Palette,
    right_widget: impl FnOnce(&mut egui::Ui) -> R,
) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(title).size(13.2).color(pal.text_primary));
            if let Some(sub) = subtitle {
                ui.add_space(1.0);
                ui.label(egui::RichText::new(sub).size(11.3).color(pal.text_secondary));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            right_widget(ui);
        });
    });
    ui.add_space(8.0);
    if show_divider {
        let rect = ui.available_rect_before_wrap();
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(1.0, pal.divider));
    }
}

pub fn render_settings_tab(
    ui: &mut egui::Ui,
    hub: &Arc<HubEngine>,
    st: &mut SettingsUiState,
    locale: &mut &'static str,
    pal: &Palette,
) {
    let cfg = hub.config.read();
    let lic = hub.config.effective_license();

    if !st.name_initialized {
        st.name_draft = cfg.device_name.clone();
        st.name_initialized = true;
    }

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(10.0);
            ui.vertical_centered(|ui| {
                ui.set_max_width(552.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    // 1. Device & Display Sharing
                    section_header(ui, tr(locale, "secDeviceShare"), pal);
                    apple_card_frame(pal).show(ui, |ui| {
                        aligned_row(ui, tr(locale, "deviceName"), None, true, pal, |ui| {
                            let resp = ui.add_sized(
                                [168.0, 26.0],
                                egui::TextEdit::singleline(&mut st.name_draft)
                                    .horizontal_align(egui::Align::Max),
                            );
                            if resp.lost_focus()
                                || (resp.has_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                            {
                                let trimmed = st.name_draft.trim().to_string();
                                if !trimmed.is_empty() && trimmed != cfg.device_name {
                                    hub.config.update(|c| c.device_name = trimmed);
                                    hub.refresh_hardware();
                                }
                            }
                        });

                        aligned_row(ui, tr(locale, "language"), None, true, pal, |ui| {
                            let cur_lang = cfg.language.as_str();
                            let cur_idx = match cur_lang {
                                "zh-Hans" => 1usize,
                                "zh-Hant" => 2,
                                "en" => 3,
                                "ja" => 4,
                                _ => 0,
                            };
                            let opts = [
                                (0usize, tr(locale, "langSystem").to_string()),
                                (1, LABEL_ZH_HANS.to_string()),
                                (2, LABEL_ZH_HANT.to_string()),
                                (3, "English".to_string()),
                                (4, LABEL_JA.to_string()),
                            ];
                            if let Some(next_i) = apple_menu_pill(
                                ui,
                                "lang_pill",
                                cur_idx,
                                &opts[cur_idx].1,
                                &opts,
                                pal,
                            ) {
                                let code = match next_i {
                                    1 => "zh-Hans",
                                    2 => "zh-Hant",
                                    3 => "en",
                                    4 => "ja",
                                    _ => "auto",
                                };
                                hub.config.update(|c| c.language = code.to_string());
                                *locale = resolve_locale(code);
                            }
                        });

                        aligned_row(
                            ui,
                            tr(locale, "shareConnectedDisplay"),
                            Some(tr(locale, "shareConnectedSub")),
                            true,
                            pal,
                            |ui| {
                                let mut host_on = cfg.is_display_host;
                                if apple_switch(ui, &mut host_on, pal).changed() {
                                    hub.config.update(|c| c.is_display_host = host_on);
                                    if !host_on {
                                        hub.pop_host_top(None);
                                    }
                                }
                            },
                        );

                        aligned_row(ui, tr(locale, "lanAddress"), None, false, pal, |ui| {
                            let ips = hub.lan_ips.read().unwrap().clone();
                            let ip_txt = if ips.is_empty() {
                                tr(locale, "noLan").to_string()
                            } else {
                                ips.join(", ")
                            };
                            ui.label(
                                egui::RichText::new(ip_txt)
                                    .monospace()
                                    .size(12.5)
                                    .color(pal.text_secondary),
                            );
                        });
                    });

                    ui.add_space(14.0);

                    // 2. Display & Input
                    section_header(ui, tr(locale, "secDisplayInput"), pal);
                    apple_card_frame(pal).show(ui, |ui| {
                        aligned_row(ui, tr(locale, "refreshRate"), None, true, pal, |ui| {
                            let eff_fps = if !lic.unlocked && cfg.display.fps > 60 {
                                60
                            } else {
                                cfg.display.fps
                            };
                            let pro_suf = if lic.unlocked { "" } else { " · Pro" };
                            let opts = [
                                (120u32, format!("{}{}", tr(locale, "fps120"), pro_suf)),
                                (90, format!("{}{}", tr(locale, "fps90"), pro_suf)),
                                (60, tr(locale, "fps60").to_string()),
                                (30, tr(locale, "fps30").to_string()),
                            ];
                            let cur_lbl = match eff_fps {
                                120 => tr(locale, "fps120"),
                                90 => tr(locale, "fps90"),
                                30 => tr(locale, "fps30"),
                                _ => tr(locale, "fps60"),
                            };
                            if let Some(f) =
                                apple_menu_pill(ui, "fps_pill", eff_fps, cur_lbl, &opts, pal)
                            {
                                if f > 60 && !lic.unlocked {
                                    st.show_buyout = true;
                                } else {
                                    hub.config.update(|c| c.display.fps = f);
                                }
                            }
                        });

                        aligned_row(ui, tr(locale, "streamBitrate"), None, true, pal, |ui| {
                            let eff_br = if !lic.unlocked && cfg.display.bitrate_mbps > 60 {
                                60
                            } else {
                                cfg.display.bitrate_mbps
                            };
                            let pro_suf = if lic.unlocked { "" } else { " · Pro" };
                            let opts = [
                                (35u32, tr(locale, "br35").to_string()),
                                (60, tr(locale, "br60").to_string()),
                                (100, format!("{}{}", tr(locale, "br100"), pro_suf)),
                                (15, tr(locale, "br15").to_string()),
                            ];
                            let cur_lbl = match eff_br {
                                15 => tr(locale, "br15"),
                                60 => tr(locale, "br60"),
                                100 => tr(locale, "br100"),
                                _ => tr(locale, "br35"),
                            };
                            if let Some(b) =
                                apple_menu_pill(ui, "br_pill", eff_br, cur_lbl, &opts, pal)
                            {
                                if b > 60 && !lic.unlocked {
                                    st.show_buyout = true;
                                } else {
                                    hub.config.update(|c| c.display.bitrate_mbps = b);
                                }
                            }
                        });

                        aligned_row(
                            ui,
                            tr(locale, "swapCtrlCmd"),
                            Some(tr(locale, "swapCtrlCmdSub")),
                            false,
                            pal,
                            |ui| {
                                let mut v = cfg.remote_options.swap_cmd_ctrl;
                                if apple_switch(ui, &mut v, pal).changed() {
                                    hub.config.update(|c| c.remote_options.swap_cmd_ctrl = v);
                                }
                            },
                        );
                    });

                    ui.add_space(14.0);

                    // 3. Audio Routing
                    section_header(ui, tr(locale, "secAudio"), pal);
                    apple_card_frame(pal).show(ui, |ui| {
                        aligned_row(
                            ui,
                            tr(locale, "streamRemoteAudio"),
                            Some(tr(locale, "streamRemoteAudioSub")),
                            true,
                            pal,
                            |ui| {
                                let mut v = cfg.remote_options.stream_target_audio;
                                if apple_switch(ui, &mut v, pal).changed() {
                                    hub.config
                                        .update(|c| c.remote_options.stream_target_audio = v);
                                }
                            },
                        );
                        aligned_row(
                            ui,
                            tr(locale, "muteRemoteSpeaker"),
                            Some(tr(locale, "muteRemoteSpeakerSub")),
                            false,
                            pal,
                            |ui| {
                                let mut v = cfg.remote_options.mute_target_speakers;
                                if apple_switch(ui, &mut v, pal).changed() {
                                    hub.config
                                        .update(|c| c.remote_options.mute_target_speakers = v);
                                    hub.set_inbound_speaker_mute(v);
                                }
                            },
                        );
                    });

                    ui.add_space(14.0);

                    // 4. Connection & Security
                    section_header(ui, tr(locale, "secSecurity"), pal);
                    apple_card_frame(pal).show(ui, |ui| {
                        aligned_row(
                            ui,
                            tr(locale, "selfPinTitle"),
                            Some(tr(locale, "selfPinSub")),
                            true,
                            pal,
                            |ui| {
                                if ui.link(tr(locale, "changePin")).clicked() {
                                    hub.config.regenerate_pin();
                                }
                                ui.add_space(8.0);
                                ui.label(
                                    egui::RichText::new(&cfg.pin_code)
                                        .monospace()
                                        .strong()
                                        .size(14.0)
                                        .color(pal.text_primary),
                                );
                            },
                        );
                        aligned_row(ui, tr(locale, "requirePinNew"), None, true, pal, |ui| {
                            let mut v = cfg.require_pin_pairing;
                            if apple_switch(ui, &mut v, pal).changed() {
                                hub.config.update(|c| c.require_pin_pairing = v);
                            }
                        });
                        aligned_row(
                            ui,
                            tr(locale, "manualIpTitle"),
                            Some(tr(locale, "manualIpSub")),
                            false,
                            pal,
                            |ui| {
                                let enter_submit = ui.link(tr(locale, "connectBtn")).clicked();
                                ui.add_space(6.0);
                                let resp = ui.add_sized(
                                    [140.0, 25.0],
                                    egui::TextEdit::singleline(&mut st.manual_ip_draft)
                                        .hint_text("192.168.x.x")
                                        .font(FontId::monospace(12.5))
                                        .horizontal_align(egui::Align::Max),
                                );
                                let key_submit = resp.has_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                if enter_submit || key_submit {
                                    let ip = st.manual_ip_draft.trim().to_string();
                                    st.manual_ip_draft.clear();
                                    if !ip.is_empty() {
                                        hub.config.update(|c| {
                                            if !c.manual_peers.contains(&ip) {
                                                c.manual_peers.push(ip.clone());
                                            }
                                        });
                                        let h = hub.clone();
                                        let loc = *locale;
                                        std::thread::spawn(move || {
                                            let ok = h.probe_http_peer(&ip, 42890);
                                            let msg = if ok {
                                                tr_vars(loc, "connectedPeerToast", &[("name", &ip)])
                                            } else {
                                                tr(loc, "ERR_CONNECT_FAILED").to_string()
                                            };
                                            h.show_toast(msg);
                                        });
                                    }
                                }
                            },
                        );
                    });

                    ui.add_space(14.0);

                    // 5. About & Support
                    section_header(ui, tr(locale, "secAbout"), pal);
                    apple_card_frame(pal).show(ui, |ui| {
                        aligned_row(ui, tr(locale, "versionLabel"), None, true, pal, |ui| {
                            ui.label(
                                egui::RichText::new("2.0.0")
                                    .monospace()
                                    .size(12.5)
                                    .color(pal.text_secondary),
                            );
                        });

                        aligned_row(
                            ui,
                            tr(locale, "licenseStatusLabel"),
                            None,
                            true,
                            pal,
                            |ui| {
                                if lic.status != "pro"
                                    && ui.link(tr(locale, "unlockProLink")).clicked()
                                {
                                    st.show_buyout = true;
                                }
                                let status_str = match lic.status.as_str() {
                                    "pro" => tr(locale, "statusPro").to_string(),
                                    "trial" => tr_vars(
                                        locale,
                                        "statusTrial",
                                        &[("days", &lic.days_left.to_string())],
                                    ),
                                    _ => tr(locale, "statusExpired").to_string(),
                                };
                                ui.label(
                                    egui::RichText::new(status_str)
                                        .size(12.5)
                                        .color(pal.text_secondary),
                                );
                            },
                        );

                        aligned_row(ui, tr(locale, "reopenOnboarding"), None, true, pal, |ui| {
                            if ui.link(tr(locale, "reopenAction")).clicked() {
                                st.show_onboarding = true;
                                st.onboarding_step = 0;
                            }
                        });

                        aligned_row(ui, tr(locale, "rateApp"), None, true, pal, |ui| {
                            if ui.link(tr(locale, "rateAction")).clicked() {
                                open_external_target(LINK_APP_STORE_REVIEW);
                            }
                        });

                        aligned_row(ui, tr(locale, "feedbackTitle"), None, true, pal, |ui| {
                            if ui.link(tr(locale, "feedbackAction")).clicked() {
                                open_external_target(LINK_SUPPORT);
                            }
                        });

                        aligned_row(ui, tr(locale, "privacyTitle"), None, false, pal, |ui| {
                            if ui.link(tr(locale, "privacyAction")).clicked() {
                                open_external_target(LINK_PRIVACY);
                            }
                        });
                    });

                    // DEBUG Switcher — compiled ONLY in Debug builds, automatically stripped in Release!
                    #[cfg(debug_assertions)]
                    {
                        ui.add_space(14.0);
                        section_header(ui, tr(locale, "debugSectionTitle"), pal);
                        apple_card_frame(pal).show(ui, |ui| {
                            aligned_row(ui, "DEBUG", None, false, pal, |ui| {
                                for (tier, key) in [
                                    ("expired", "debugStateExpired"),
                                    ("trial", "debugStateTrial"),
                                    ("pro", "debugStatePro"),
                                ] {
                                    if ui
                                        .selectable_label(lic.status == tier, tr(locale, key))
                                        .clicked()
                                    {
                                        hub.config.update(|c| {
                                            c.license.debug_override = Some(tier.to_string())
                                        });
                                    }
                                }
                            });
                        });
                    }

                    ui.add_space(28.0);
                });
            });
        });
}

/// Borderless Apple Sheet Backdrop + Centered Card (Zero ugly egui::Window headers!)
fn draw_sheet_backdrop_and_card<R>(
    ctx: &egui::Context,
    id_name: &str,
    width: f32,
    pal: &Palette,
    content: impl FnOnce(&mut egui::Ui) -> R,
) {
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new(format!("{}_scrim", id_name)))
        .fixed_pos(screen.min)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let (_, _) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter().rect_filled(
                screen,
                0.0,
                Color32::from_rgba_unmultiplied(0, 0, 0, if pal.dark { 130 } else { 72 }),
            );
        });

    egui::Area::new(egui::Id::new(format!("{}_sheet", id_name)))
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .order(egui::Order::Tooltip)
        .show(ctx, |ui| {
            let sheet_fill = if pal.dark {
                Color32::from_rgb(38, 38, 42)
            } else {
                Color32::WHITE
            };
            egui::Frame::none()
                .fill(sheet_fill)
                .rounding(Rounding::same(16.0))
                .stroke(Stroke::new(1.0, pal.card_border))
                .shadow(egui::epaint::Shadow {
                    offset: Vec2::new(0.0, 12.0),
                    blur: 32.0,
                    spread: 0.0,
                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 56),
                })
                .inner_margin(egui::Margin::same(24.0))
                .show(ui, |ui| {
                    ui.set_width(width);
                    content(ui);
                });
        });
}

pub fn render_modals(
    ctx: &egui::Context,
    hub: &Arc<HubEngine>,
    st: &mut SettingsUiState,
    locale: &str,
    pal: &Palette,
    app_icon_tex: Option<&TextureHandle>,
) {
    // 1. Borderless Apple PIN Pairing Sheet (auto-verifies on 4th digit just like Mac!)
    let pending_pin = hub.pending_pin_peer.read().unwrap().clone();
    if let Some((peer, action)) = pending_pin {
        draw_sheet_backdrop_and_card(ctx, "pin_modal", 300.0, pal, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(tr_vars(
                        locale,
                        "pinModalTitle",
                        &[("name", &peer.device_name)],
                    ))
                    .size(16.0)
                    .strong()
                    .color(pal.text_primary),
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(tr(locale, "pinModalDesc"))
                        .size(12.0)
                        .color(pal.text_secondary),
                );
                ui.add_space(14.0);

                let resp = ui.add_sized(
                    [150.0, 38.0],
                    egui::TextEdit::singleline(&mut st.pin_input)
                        .hint_text("0000")
                        .font(FontId::monospace(23.0))
                        .horizontal_align(egui::Align::Center)
                        .char_limit(4),
                );
                if st.pin_input.is_empty() {
                    resp.request_focus();
                }

                // Filter non-digits & auto-submit when 4 digits entered
                let digits_only: String = st
                    .pin_input
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .take(4)
                    .collect();
                if digits_only != st.pin_input {
                    st.pin_input = digits_only;
                }

                if let Some(ref err_k) = *hub.pin_error_code.read().unwrap() {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(tr(locale, err_k))
                            .size(12.0)
                            .color(pal.danger),
                    );
                }

                ui.add_space(14.0);
                let manual_click =
                    apple_primary_btn(ui, tr(locale, "connectBtn"), pal.accent, 210.0).clicked();
                let auto_ready = resp.changed() && st.pin_input.len() == 4;

                if (manual_click || auto_ready) && st.pin_input.len() == 4 {
                    let code = st.pin_input.clone();
                    match hub.pair_with_pin(&peer, &code) {
                        Ok(()) => {
                            st.pin_input.clear();
                            *hub.pending_pin_peer.write().unwrap() = None;
                            if action == "extend" {
                                let mid = peer
                                    .monitors
                                    .first()
                                    .map(|m| m.id.clone())
                                    .unwrap_or_else(|| "1".into());
                                hub.initiate_extend(&peer, &mid);
                            } else {
                                hub.initiate_remote(&peer, None);
                            }
                        }
                        Err(ec) => {
                            st.pin_input.clear();
                            *hub.pin_error_code.write().unwrap() = Some(ec);
                        }
                    }
                }

                ui.add_space(8.0);
                if ui.link(tr(locale, "cancelBtn")).clicked() {
                    st.pin_input.clear();
                    *hub.pending_pin_peer.write().unwrap() = None;
                }
            });
        });
    }

    // 2. Borderless Apple Lifetime Pro Buyout Sheet (matching Mac `BuyoutProSheetView`)
    if st.show_buyout {
        draw_sheet_backdrop_and_card(ctx, "buyout_modal", 340.0, pal, |ui| {
            ui.vertical_centered(|ui| {
                if let Some(tex) = app_icon_tex {
                    let (irect, _) = ui.allocate_exact_size(Vec2::new(52.0, 52.0), Sense::hover());
                    ui.painter().image(
                        tex.id(),
                        irect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    ui.add_space(10.0);
                }
                ui.label(
                    egui::RichText::new(tr(locale, "proSheetTitle"))
                        .size(16.0)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(tr(locale, "proSheetSub"))
                        .size(12.2)
                        .color(pal.text_secondary),
                );
                ui.add_space(14.0);

                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    for k in ["proFeat1", "proFeat2", "proFeat3"] {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("✓")
                                    .size(13.0)
                                    .strong()
                                    .color(pal.accent),
                            );
                            ui.label(
                                egui::RichText::new(tr(locale, k))
                                    .size(12.5)
                                    .color(pal.text_primary),
                            );
                        });
                        ui.add_space(3.0);
                    }
                });

                ui.add_space(14.0);
                if apple_primary_btn(ui, tr(locale, "proBuyBtn"), pal.accent, 292.0).clicked() {
                    hub.config.update(|c| {
                        c.license.tier = "pro".into();
                        c.license.debug_override = None;
                    });
                    st.show_buyout = false;
                    hub.show_toast(tr(locale, "proUnlockedToast").to_string());
                }

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_space(28.0);
                    if ui.link(tr(locale, "proRestoreBtn")).clicked() {
                        hub.config.update(|c| c.license.debug_override = None);
                        st.show_buyout = false;
                        hub.show_toast(tr(locale, "proRestoredToast").to_string());
                    }
                    ui.label(egui::RichText::new("·").color(pal.text_tertiary));
                    if ui.link(tr(locale, "privacyTitle")).clicked() {
                        open_external_target(LINK_PRIVACY);
                    }
                    ui.label(egui::RichText::new("·").color(pal.text_tertiary));
                    if ui.link(tr(locale, "feedbackTitle")).clicked() {
                        open_external_target(LINK_SUPPORT);
                    }
                });

                ui.add_space(6.0);
                if ui.link(tr(locale, "proLaterBtn")).clicked() {
                    st.show_buyout = false;
                }
            });
        });
    }

    // 3. Borderless Illustrated Guide Sheet
    if st.show_onboarding {
        draw_sheet_backdrop_and_card(ctx, "onboarding_modal", 380.0, pal, |ui| {
            ui.vertical_centered(|ui| {
                // Miniature Studio Display + Laptop vector illustration
                let (rect, _) = ui.allocate_exact_size(Vec2::new(240.0, 92.0), Sense::hover());
                let p = ui.painter();
                let lap = Rect::from_min_size(rect.min + Vec2::new(16.0, 24.0), Vec2::new(76.0, 48.0));
                let mon = Rect::from_min_size(rect.min + Vec2::new(126.0, 10.0), Vec2::new(96.0, 60.0));
                p.rect_filled(lap, 5.0, pal.pill_subtle);
                p.rect_stroke(lap, 5.0, Stroke::new(1.8, pal.accent));
                p.line_segment(
                    [
                        Pos2::new(lap.left() - 6.0, lap.bottom() + 2.0),
                        Pos2::new(lap.right() + 6.0, lap.bottom() + 2.0),
                    ],
                    Stroke::new(2.2, pal.text_secondary),
                );
                p.rect_filled(mon, 6.0, pal.pill_subtle);
                p.rect_stroke(mon, 6.0, Stroke::new(1.8, pal.green));
                p.line_segment(
                    [
                        Pos2::new(mon.center().x, mon.bottom()),
                        Pos2::new(mon.center().x, mon.bottom() + 10.0),
                    ],
                    Stroke::new(3.0, pal.text_secondary),
                );
                p.line_segment(
                    [
                        Pos2::new(mon.center().x - 18.0, mon.bottom() + 10.0),
                        Pos2::new(mon.center().x + 18.0, mon.bottom() + 10.0),
                    ],
                    Stroke::new(2.2, pal.text_secondary),
                );
                p.line_segment(
                    [Pos2::new(lap.right() + 8.0, 44.0), Pos2::new(mon.left() - 8.0, 44.0)],
                    Stroke::new(1.8, pal.accent),
                );

                ui.add_space(10.0);
                let (title_k, sub_k) = if st.onboarding_step == 0 {
                    ("shareConnectedDisplay", "shareConnectedSub")
                } else {
                    ("selfScreenReady", "selfPinSub")
                };
                ui.label(
                    egui::RichText::new(tr(locale, title_k))
                        .size(16.5)
                        .strong()
                        .color(pal.text_primary),
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(tr(locale, sub_k))
                        .size(12.2)
                        .color(pal.text_secondary),
                );
                ui.add_space(18.0);

                let btn_k = if st.onboarding_step == 0 {
                    "obNextStep"
                } else {
                    "obFinish"
                };
                if apple_primary_btn(ui, tr(locale, btn_k), pal.accent, 200.0).clicked() {
                    if st.onboarding_step == 0 {
                        st.onboarding_step = 1;
                    } else {
                        st.show_onboarding = false;
                        hub.config.update(|c| c.onboarding_completed = true);
                    }
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.add_space(130.0);
                    if st.onboarding_step > 0 && ui.link(tr(locale, "obPrevStep")).clicked() {
                        st.onboarding_step = 0;
                    }
                    if st.onboarding_step == 0 && ui.link(tr(locale, "obSkipNext")).clicked() {
                        st.onboarding_step = 1;
                    }
                });
            });
        });
    }
}
