use crate::config::{resolve_locale, tr, tr_vars};
use crate::generated_i18n::{LINK_APP_STORE_REVIEW, LINK_PRIVACY, LINK_SUPPORT};
use crate::hub::HubEngine;
use crate::input_win32::open_external_target;
use eframe::egui;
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

fn settings_card_frame(dark: bool) -> egui::Frame {
    let fill = if dark {
        egui::Color32::from_rgb(32, 32, 36)
    } else {
        egui::Color32::WHITE
    };
    let stroke_c = if dark {
        egui::Color32::from_rgb(52, 52, 58)
    } else {
        egui::Color32::from_rgb(228, 228, 233)
    };
    egui::Frame::none()
        .fill(fill)
        .rounding(egui::Rounding::same(10.0))
        .stroke(egui::Stroke::new(1.0, stroke_c))
        .inner_margin(egui::Margin::symmetric(16.0, 6.0))
}

fn aligned_row<R>(
    ui: &mut egui::Ui,
    title: &str,
    subtitle: Option<&str>,
    show_divider: bool,
    dark: bool,
    right_widget: impl FnOnce(&mut egui::Ui) -> R,
) {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(title).size(13.5));
            if let Some(sub) = subtitle {
                ui.label(
                    egui::RichText::new(sub)
                        .size(11.5)
                        .color(egui::Color32::GRAY),
                );
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            right_widget(ui);
        });
    });
    ui.add_space(6.0);
    if show_divider {
        let div_c = if dark {
            egui::Color32::from_rgb(48, 48, 54)
        } else {
            egui::Color32::from_rgb(236, 236, 240)
        };
        let rect = ui.available_rect_before_wrap();
        ui.painter()
            .hline(rect.x_range(), rect.top(), egui::Stroke::new(1.0, div_c));
    }
}

pub fn render_settings_tab(
    ui: &mut egui::Ui,
    hub: &Arc<HubEngine>,
    st: &mut SettingsUiState,
    locale: &mut &'static str,
) {
    let dark = ui.visuals().dark_mode;
    let cfg = hub.config.read();
    let lic = hub.config.effective_license();

    if !st.name_initialized {
        st.name_draft = cfg.device_name.clone();
        st.name_initialized = true;
    }

    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(16.0);
            ui.vertical_centered(|ui| {
                ui.set_max_width(580.0);
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    // Section 1: Device & Display Sharing
                    ui.label(
                        egui::RichText::new(tr(locale, "secDeviceShare"))
                            .size(12.0)
                            .strong()
                            .color(egui::Color32::GRAY),
                    );
                    ui.add_space(6.0);
                    settings_card_frame(dark).show(ui, |ui| {
                        aligned_row(ui, tr(locale, "deviceName"), None, true, dark, |ui| {
                            let resp = ui.add_sized(
                                [172.0, 26.0],
                                egui::TextEdit::singleline(&mut st.name_draft),
                            );
                            if resp.lost_focus() {
                                let trimmed = st.name_draft.trim().to_string();
                                if !trimmed.is_empty() && trimmed != cfg.device_name {
                                    hub.config.update(|c| c.device_name = trimmed);
                                    hub.refresh_hardware();
                                }
                            }
                        });

                        aligned_row(ui, tr(locale, "language"), None, true, dark, |ui| {
                            let cur_lang = cfg.language.clone();
                            let cur_label = match cur_lang.as_str() {
                                "zh-Hans" => LABEL_ZH_HANS,
                                "zh-Hant" => LABEL_ZH_HANT,
                                "en" => "English",
                                "ja" => LABEL_JA,
                                _ => tr(locale, "langSystem"),
                            };
                            egui::ComboBox::from_id_salt("lang_combo")
                                .selected_text(cur_label)
                                .show_ui(ui, |ui| {
                                    for (code, label) in [
                                        ("auto", tr(locale, "langSystem")),
                                        ("zh-Hans", LABEL_ZH_HANS),
                                        ("zh-Hant", LABEL_ZH_HANT),
                                        ("en", "English"),
                                        ("ja", LABEL_JA),
                                    ] {
                                        if ui.selectable_label(cur_lang == code, label).clicked() {
                                            hub.config.update(|c| c.language = code.to_string());
                                            *locale = resolve_locale(code);
                                        }
                                    }
                                });
                        });

                        aligned_row(
                            ui,
                            tr(locale, "shareConnectedDisplay"),
                            Some(tr(locale, "shareConnectedSub")),
                            true,
                            dark,
                            |ui| {
                                let mut host_on = cfg.is_display_host;
                                if ui.checkbox(&mut host_on, "").changed() {
                                    hub.config.update(|c| c.is_display_host = host_on);
                                    if !host_on {
                                        hub.pop_host_top(None);
                                    }
                                }
                            },
                        );

                        aligned_row(ui, tr(locale, "lanAddress"), None, false, dark, |ui| {
                            let ips = hub.lan_ips.read().unwrap().clone();
                            let ip_txt = if ips.is_empty() {
                                tr(locale, "noLan").to_string()
                            } else {
                                ips.join(", ")
                            };
                            ui.label(
                                egui::RichText::new(ip_txt)
                                    .monospace()
                                    .color(egui::Color32::GRAY),
                            );
                        });
                    });

                    ui.add_space(18.0);

                    // Section 2: Display & Quality
                    ui.label(
                        egui::RichText::new(tr(locale, "secDisplayInput"))
                            .size(12.0)
                            .strong()
                            .color(egui::Color32::GRAY),
                    );
                    ui.add_space(6.0);
                    settings_card_frame(dark).show(ui, |ui| {
                        aligned_row(ui, tr(locale, "refreshRate"), None, true, dark, |ui| {
                            let cur_fps = cfg.display.fps;
                            let cur_txt = match cur_fps {
                                30 => tr(locale, "fps30"),
                                90 => tr(locale, "fps90"),
                                120 => tr(locale, "fps120"),
                                _ => tr(locale, "fps60"),
                            };
                            egui::ComboBox::from_id_salt("fps_combo")
                                .selected_text(cur_txt)
                                .show_ui(ui, |ui| {
                                    for (f, lbl_k) in [
                                        (120u32, "fps120"),
                                        (90, "fps90"),
                                        (60, "fps60"),
                                        (30, "fps30"),
                                    ] {
                                        let label = if f > 60 && !lic.unlocked {
                                            format!("{} · Pro", tr(locale, lbl_k))
                                        } else {
                                            tr(locale, lbl_k).to_string()
                                        };
                                        if ui.selectable_label(cur_fps == f, label).clicked() {
                                            if f > 60 && !lic.unlocked {
                                                st.show_buyout = true;
                                            } else {
                                                hub.config.update(|c| c.display.fps = f);
                                            }
                                        }
                                    }
                                });
                        });

                        aligned_row(ui, tr(locale, "streamBitrate"), None, true, dark, |ui| {
                            let cur_br = cfg.display.bitrate_mbps;
                            let cur_txt = match cur_br {
                                15 => tr(locale, "br15"),
                                60 => tr(locale, "br60"),
                                100 => tr(locale, "br100"),
                                _ => tr(locale, "br35"),
                            };
                            egui::ComboBox::from_id_salt("br_combo")
                                .selected_text(cur_txt)
                                .show_ui(ui, |ui| {
                                    for (b, lbl_k) in [
                                        (35u32, "br35"),
                                        (60, "br60"),
                                        (100, "br100"),
                                        (15, "br15"),
                                    ] {
                                        let label = if b > 60 && !lic.unlocked {
                                            format!("{} · Pro", tr(locale, lbl_k))
                                        } else {
                                            tr(locale, lbl_k).to_string()
                                        };
                                        if ui.selectable_label(cur_br == b, label).clicked() {
                                            if b > 60 && !lic.unlocked {
                                                st.show_buyout = true;
                                            } else {
                                                hub.config.update(|c| c.display.bitrate_mbps = b);
                                            }
                                        }
                                    }
                                });
                        });

                        aligned_row(
                            ui,
                            tr(locale, "swapCtrlCmd"),
                            Some(tr(locale, "swapCtrlCmdSub")),
                            false,
                            dark,
                            |ui| {
                                let mut v = cfg.remote_options.swap_cmd_ctrl;
                                if ui.checkbox(&mut v, "").changed() {
                                    hub.config.update(|c| c.remote_options.swap_cmd_ctrl = v);
                                }
                            },
                        );
                    });

                    ui.add_space(18.0);

                    // Section 3: Audio Routing
                    ui.label(
                        egui::RichText::new(tr(locale, "secAudio"))
                            .size(12.0)
                            .strong()
                            .color(egui::Color32::GRAY),
                    );
                    ui.add_space(6.0);
                    settings_card_frame(dark).show(ui, |ui| {
                        aligned_row(
                            ui,
                            tr(locale, "streamRemoteAudio"),
                            Some(tr(locale, "streamRemoteAudioSub")),
                            true,
                            dark,
                            |ui| {
                                let mut v = cfg.remote_options.stream_target_audio;
                                if ui.checkbox(&mut v, "").changed() {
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
                            dark,
                            |ui| {
                                let mut v = cfg.remote_options.mute_target_speakers;
                                if ui.checkbox(&mut v, "").changed() {
                                    hub.config
                                        .update(|c| c.remote_options.mute_target_speakers = v);
                                    hub.set_inbound_speaker_mute(v);
                                }
                            },
                        );
                    });

                    ui.add_space(18.0);

                    // Section 4: Security & Direct IP
                    ui.label(
                        egui::RichText::new(tr(locale, "secSecurity"))
                            .size(12.0)
                            .strong()
                            .color(egui::Color32::GRAY),
                    );
                    ui.add_space(6.0);
                    settings_card_frame(dark).show(ui, |ui| {
                        aligned_row(
                            ui,
                            tr(locale, "selfPinTitle"),
                            Some(tr(locale, "selfPinSub")),
                            true,
                            dark,
                            |ui| {
                                if ui.link(tr(locale, "changePin")).clicked() {
                                    hub.config.regenerate_pin();
                                }
                                ui.add_space(8.0);
                                ui.label(
                                    egui::RichText::new(&cfg.pin_code)
                                        .monospace()
                                        .strong()
                                        .size(14.0),
                                );
                            },
                        );
                        aligned_row(
                            ui,
                            tr(locale, "requirePinNew"),
                            None,
                            true,
                            dark,
                            |ui| {
                                let mut v = cfg.require_pin_pairing;
                                if ui.checkbox(&mut v, "").changed() {
                                    hub.config.update(|c| c.require_pin_pairing = v);
                                }
                            },
                        );
                        aligned_row(
                            ui,
                            tr(locale, "manualIpTitle"),
                            Some(tr(locale, "manualIpSub")),
                            false,
                            dark,
                            |ui| {
                                if ui.link(tr(locale, "connectBtn")).clicked() {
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
                                ui.add_space(6.0);
                                ui.add_sized(
                                    [135.0, 24.0],
                                    egui::TextEdit::singleline(&mut st.manual_ip_draft)
                                        .hint_text("192.168.x.x"),
                                );
                            },
                        );
                    });

                    ui.add_space(18.0);

                    // Section 5: About & Support
                    ui.label(
                        egui::RichText::new(tr(locale, "secAbout"))
                            .size(12.0)
                            .strong()
                            .color(egui::Color32::GRAY),
                    );
                    ui.add_space(6.0);
                    settings_card_frame(dark).show(ui, |ui| {
                        aligned_row(ui, tr(locale, "versionLabel"), None, true, dark, |ui| {
                            ui.label(
                                egui::RichText::new("2.0.0")
                                    .monospace()
                                    .color(egui::Color32::GRAY),
                            );
                        });

                        aligned_row(
                            ui,
                            tr(locale, "licenseStatusLabel"),
                            None,
                            true,
                            dark,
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
                                    egui::RichText::new(status_str).color(egui::Color32::GRAY),
                                );
                            },
                        );

                        aligned_row(
                            ui,
                            tr(locale, "reopenOnboarding"),
                            None,
                            true,
                            dark,
                            |ui| {
                                if ui.link(tr(locale, "reopenAction")).clicked() {
                                    st.show_onboarding = true;
                                    st.onboarding_step = 0;
                                }
                            },
                        );

                        aligned_row(ui, tr(locale, "rateApp"), None, true, dark, |ui| {
                            if ui.link(tr(locale, "rateAction")).clicked() {
                                open_external_target(LINK_APP_STORE_REVIEW);
                            }
                        });

                        aligned_row(ui, tr(locale, "feedbackTitle"), None, true, dark, |ui| {
                            if ui.link(tr(locale, "feedbackAction")).clicked() {
                                open_external_target(LINK_SUPPORT);
                            }
                        });

                        aligned_row(ui, tr(locale, "privacyTitle"), None, false, dark, |ui| {
                            if ui.link(tr(locale, "privacyAction")).clicked() {
                                open_external_target(LINK_PRIVACY);
                            }
                        });
                    });

                    // DEBUG Switcher — compiled ONLY in Debug builds, automatically stripped in Release!
                    #[cfg(debug_assertions)]
                    {
                        ui.add_space(18.0);
                        ui.label(
                            egui::RichText::new(tr(locale, "debugSectionTitle"))
                                .size(12.0)
                                .strong()
                                .color(egui::Color32::GRAY),
                        );
                        ui.add_space(6.0);
                        settings_card_frame(dark).show(ui, |ui| {
                            aligned_row(ui, "DEBUG", None, false, dark, |ui| {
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

pub fn render_modals(
    ctx: &egui::Context,
    hub: &Arc<HubEngine>,
    st: &mut SettingsUiState,
    locale: &str,
    accent: egui::Color32,
) {
    // 1. PIN Pairing Modal (Single Primary CTA)
    let pending_pin = hub.pending_pin_peer.read().unwrap().clone();
    if let Some((peer, action)) = pending_pin {
        let modal_title = tr_vars(locale, "pinModalTitle", &[("name", &peer.device_name)]);
        egui::Window::new(modal_title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([320.0, 190.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new(tr(locale, "pinModalDesc"))
                            .size(12.5)
                            .color(egui::Color32::GRAY),
                    );
                    ui.add_space(12.0);
                    ui.add_sized(
                        [140.0, 34.0],
                        egui::TextEdit::singleline(&mut st.pin_input)
                            .font(egui::FontId::monospace(20.0))
                            .horizontal_align(egui::Align::Center)
                            .char_limit(4),
                    );
                    if let Some(ref err_k) = *hub.pin_error_code.read().unwrap() {
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(tr(locale, err_k))
                                .size(11.5)
                                .color(egui::Color32::from_rgb(220, 50, 50)),
                        );
                    }
                    ui.add_space(14.0);
                    let submit = ui
                        .add_sized(
                            [220.0, 32.0],
                            egui::Button::new(
                                egui::RichText::new(tr(locale, "connectBtn"))
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(accent),
                        )
                        .clicked();
                    if submit && st.pin_input.trim().len() == 4 {
                        let code = st.pin_input.trim().to_string();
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
                                *hub.pin_error_code.write().unwrap() = Some(ec);
                            }
                        }
                    }
                    ui.add_space(4.0);
                    if ui.link(tr(locale, "cancelBtn")).clicked() {
                        st.pin_input.clear();
                        *hub.pending_pin_peer.write().unwrap() = None;
                    }
                });
            });
    }

    // 2. Lifetime Pro Buyout Modal (Single Primary CTA)
    if st.show_buyout {
        egui::Window::new(tr(locale, "proSheetTitle"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([360.0, 260.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(tr(locale, "proSheetSub"))
                            .size(12.5)
                            .color(egui::Color32::GRAY),
                    );
                    ui.add_space(12.0);
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        for k in ["proFeat1", "proFeat2", "proFeat3"] {
                            ui.label(format!("•  {}", tr(locale, k)));
                        }
                    });
                    ui.add_space(14.0);
                    if ui
                        .add_sized(
                            [240.0, 34.0],
                            egui::Button::new(
                                egui::RichText::new(tr(locale, "proBuyBtn"))
                                    .color(egui::Color32::WHITE),
                            )
                            .fill(accent),
                        )
                        .clicked()
                    {
                        hub.config.update(|c| {
                            c.license.tier = "pro".into();
                            c.license.debug_override = None;
                        });
                        st.show_buyout = false;
                        hub.show_toast(tr(locale, "proUnlockedToast").to_string());
                    }
                    ui.add_space(6.0);
                    if ui.link(tr(locale, "proLaterBtn")).clicked() {
                        st.show_buyout = false;
                    }
                });
            });
    }

    // 3. Step-by-step Illustrated Guide Modal
    if st.show_onboarding {
        egui::Window::new("OneGlass")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([420.0, 310.0])
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(16.0);
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(220.0, 96.0), egui::Sense::hover());
                    let p = ui.painter_at(rect);
                    p.rect_stroke(
                        egui::Rect::from_min_size(
                            rect.min + egui::vec2(18.0, 14.0),
                            egui::vec2(82.0, 54.0),
                        ),
                        6.0,
                        egui::Stroke::new(1.8, accent),
                    );
                    p.rect_stroke(
                        egui::Rect::from_min_size(
                            rect.min + egui::vec2(120.0, 8.0),
                            egui::vec2(86.0, 60.0),
                        ),
                        6.0,
                        egui::Stroke::new(1.8, egui::Color32::GRAY),
                    );
                    p.line_segment(
                        [
                            rect.min + egui::vec2(104.0, 40.0),
                            rect.min + egui::vec2(116.0, 40.0),
                        ],
                        egui::Stroke::new(2.0, accent),
                    );

                    ui.add_space(12.0);
                    let (title_k, sub_k) = if st.onboarding_step == 0 {
                        ("shareConnectedDisplay", "shareConnectedSub")
                    } else {
                        ("selfScreenReady", "selfPinSub")
                    };
                    ui.label(egui::RichText::new(tr(locale, title_k)).size(17.0).strong());
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(tr(locale, sub_k))
                            .size(12.5)
                            .color(egui::Color32::GRAY),
                    );
                    ui.add_space(20.0);

                    let btn_k = if st.onboarding_step == 0 {
                        "obNextStep"
                    } else {
                        "obFinish"
                    };
                    if ui
                        .add_sized(
                            [200.0, 34.0],
                            egui::Button::new(
                                egui::RichText::new(tr(locale, btn_k)).color(egui::Color32::WHITE),
                            )
                            .fill(accent),
                        )
                        .clicked()
                    {
                        if st.onboarding_step == 0 {
                            st.onboarding_step = 1;
                        } else {
                            st.show_onboarding = false;
                            hub.config.update(|c| c.onboarding_completed = true);
                        }
                    }

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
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
