use eframe::egui::{self, Color32, FontId, Pos2, Rect, Rounding, Sense, Stroke, TextureHandle, Vec2};

pub struct Palette {
    pub dark: bool,
    pub bg: Color32,
    pub card_bg: Color32,
    pub card_border: Color32,
    pub divider: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_tertiary: Color32,
    pub pill_subtle: Color32,
    pub accent: Color32,
    pub danger: Color32,
    pub green: Color32,
}

impl Palette {
    pub fn from_dark(dark: bool) -> Self {
        if dark {
            Self {
                dark: true,
                bg: Color32::from_rgb(28, 28, 30),
                card_bg: Color32::from_rgb(44, 44, 46),
                card_border: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                divider: Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                text_primary: Color32::from_rgb(245, 245, 247),
                text_secondary: Color32::from_rgb(162, 162, 168),
                text_tertiary: Color32::from_rgb(118, 118, 124),
                pill_subtle: Color32::from_rgba_unmultiplied(255, 255, 255, 16),
                accent: Color32::from_rgb(10, 132, 255),
                danger: Color32::from_rgb(255, 69, 58),
                green: Color32::from_rgb(48, 209, 88),
            }
        } else {
            Self {
                dark: false,
                bg: Color32::from_rgb(245, 245, 247),
                card_bg: Color32::WHITE,
                card_border: Color32::from_rgba_unmultiplied(0, 0, 0, 18),
                divider: Color32::from_rgba_unmultiplied(0, 0, 0, 15),
                text_primary: Color32::from_rgb(28, 28, 30),
                text_secondary: Color32::from_rgb(110, 110, 115),
                text_tertiary: Color32::from_rgb(152, 152, 157),
                pill_subtle: Color32::from_rgba_unmultiplied(0, 0, 0, 13),
                accent: Color32::from_rgb(0, 113, 227),
                danger: Color32::from_rgb(255, 59, 48),
                green: Color32::from_rgb(52, 199, 89),
            }
        }
    }
}

/// Smooth animated macOS/iOS capsule toggle switch (38 x 22)
pub fn apple_switch(ui: &mut egui::Ui, on: &mut bool, pal: &Palette) -> egui::Response {
    let desired = Vec2::new(38.0, 22.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool(resp.id, *on);
    let off_col = if pal.dark {
        Color32::from_rgb(64, 64, 68)
    } else {
        Color32::from_rgb(224, 224, 229)
    };
    let on_col = pal.accent;
    let track_col = lerp_color(off_col, on_col, t);

    let p = ui.painter();
    p.rect_filled(rect, 11.0, track_col);

    let r = 9.0;
    let cx = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), t);
    let cy = rect.center().y;
    p.circle_filled(
        Pos2::new(cx, cy + 1.0),
        r,
        Color32::from_rgba_unmultiplied(0, 0, 0, 36),
    );
    p.circle_filled(Pos2::new(cx, cy), r, Color32::WHITE);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Clean Apple primary rounded button (Single Primary CTA)
pub fn apple_primary_btn(
    ui: &mut egui::Ui,
    label: &str,
    fill: Color32,
    min_width: f32,
) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::proportional(13.5),
        Color32::WHITE,
    );
    let w = (galley.size().x + 34.0).max(min_width);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::click());
    let draw_fill = if resp.is_pointer_button_down_on() {
        darken_color(fill, 0.88)
    } else if resp.hovered() {
        brighten_color(fill, 1.06)
    } else {
        fill
    };
    let p = ui.painter();
    p.rect_filled(
        rect.translate(Vec2::new(0.0, 1.5)),
        8.0,
        Color32::from_rgba_unmultiplied(0, 0, 0, 22),
    );
    p.rect_filled(rect, 8.0, draw_fill);
    p.galley(
        rect.center() - galley.size() * 0.5,
        galley,
        Color32::WHITE,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Clean Apple secondary bordered button
pub fn apple_secondary_btn(ui: &mut egui::Ui, label: &str, pal: &Palette) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::proportional(13.0),
        pal.text_primary,
    );
    let w = galley.size().x + 26.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 32.0), Sense::click());
    let fill = if resp.hovered() {
        pal.pill_subtle
    } else {
        pal.card_bg
    };
    let p = ui.painter();
    p.rect_filled(rect, 8.0, fill);
    p.rect_stroke(rect, 8.0, Stroke::new(1.0, pal.card_border));
    p.galley(
        rect.center() - galley.size() * 0.5,
        galley,
        pal.text_primary,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Clean Apple menu selector pill (`label ⌄`) aligned cleanly on settings rows
pub fn apple_menu_pill<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    id_salt: &str,
    current: T,
    current_label: &str,
    options: &[(T, String)],
    pal: &Palette,
) -> Option<T> {
    let popup_id = ui.make_persistent_id(id_salt);
    let galley = ui.painter().layout_no_wrap(
        current_label.to_string(),
        FontId::proportional(13.0),
        pal.text_primary,
    );
    let w = galley.size().x + 30.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    if resp.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup_id));
    }
    let bg = if resp.hovered() || ui.memory(|m| m.is_popup_open(popup_id)) {
        if pal.dark {
            Color32::from_rgb(62, 62, 66)
        } else {
            Color32::from_rgb(232, 232, 237)
        }
    } else if pal.dark {
        Color32::from_rgb(54, 54, 58)
    } else {
        Color32::from_rgb(240, 240, 244)
    };
    let p = ui.painter();
    p.rect_filled(rect, 6.0, bg);
    p.rect_stroke(rect, 6.0, Stroke::new(1.0, pal.card_border));
    p.galley(
        Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y * 0.5),
        galley,
        pal.text_primary,
    );
    // Vector up/down chevron arrows on the right (macOS NSPopUpButton style)
    let cx = rect.right() - 11.0;
    let cy = rect.center().y;
    let stroke = Stroke::new(1.4, pal.text_secondary);
    p.line_segment([Pos2::new(cx - 3.0, cy - 1.5), Pos2::new(cx, cy - 4.5)], stroke);
    p.line_segment([Pos2::new(cx, cy - 4.5), Pos2::new(cx + 3.0, cy - 1.5)], stroke);
    p.line_segment([Pos2::new(cx - 3.0, cy + 1.5), Pos2::new(cx, cy + 4.5)], stroke);
    p.line_segment([Pos2::new(cx, cy + 4.5), Pos2::new(cx + 3.0, cy + 1.5)], stroke);

    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let mut chosen = None;
    egui::popup_below_widget(
        ui,
        popup_id,
        &resp,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            ui.set_min_width(w.max(140.0));
            for (val, text) in options {
                let selected = *val == current;
                let row_txt = if selected {
                    format!("✓  {}", text)
                } else {
                    format!("    {}", text)
                };
                if ui.selectable_label(selected, row_txt).clicked() {
                    chosen = Some(*val);
                    ui.memory_mut(|m| m.close_popup());
                }
            }
        },
    );
    chosen
}

/// Top-left `< Back` capsule button matching Mac TopChromeBar
pub fn apple_back_capsule(ui: &mut egui::Ui, label: &str, pal: &Palette) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(
        label.to_string(),
        FontId::proportional(12.5),
        pal.text_primary,
    );
    let w = galley.size().x + 28.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::click());
    let bg = if resp.hovered() {
        if pal.dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 28)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 20)
        }
    } else {
        pal.pill_subtle
    };
    let p = ui.painter();
    p.rect_filled(rect, 13.0, bg);
    let cx = rect.left() + 11.0;
    let cy = rect.center().y;
    let st = Stroke::new(1.6, pal.text_primary);
    p.line_segment([Pos2::new(cx + 2.5, cy - 4.0), Pos2::new(cx - 1.5, cy)], st);
    p.line_segment([Pos2::new(cx - 1.5, cy), Pos2::new(cx + 2.5, cy + 4.0)], st);
    p.galley(
        Pos2::new(rect.left() + 18.0, cy - galley.size().y * 0.5),
        galley,
        pal.text_primary,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Top-right `[ ● Device Name ]` status capsule matching Mac TopChromeBar
pub fn apple_device_capsule(ui: &mut egui::Ui, name: &str, pal: &Palette) {
    let galley = ui.painter().layout_no_wrap(
        name.to_string(),
        FontId::proportional(12.0),
        pal.text_secondary,
    );
    let w = galley.size().x + 28.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 26.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 13.0, pal.pill_subtle);
    p.circle_filled(Pos2::new(rect.left() + 11.0, rect.center().y), 3.5, pal.green);
    p.galley(
        Pos2::new(rect.left() + 19.0, rect.center().y - galley.size().y * 0.5),
        galley,
        pal.text_secondary,
    );
}

/// Top-right circular `28 x 28` vector gear button matching Mac TopChromeBar
pub fn apple_gear_circle_btn(ui: &mut egui::Ui, active: bool, pal: &Palette) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::click());
    let bg = if active {
        pal.accent
    } else if resp.hovered() {
        if pal.dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 28)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 20)
        }
    } else {
        pal.pill_subtle
    };
    let fg = if active {
        Color32::WHITE
    } else {
        pal.text_secondary
    };
    let p = ui.painter();
    p.circle_filled(rect.center(), 14.0, bg);
    let c = rect.center();
    p.circle_stroke(c, 4.2, Stroke::new(1.6, fg));
    for i in 0..8 {
        let ang = (i as f32) * std::f32::consts::TAU / 8.0;
        let dir = Vec2::new(ang.cos(), ang.sin());
        p.line_segment([c + dir * 4.8, c + dir * 6.8], Stroke::new(1.7, fg));
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Bottom peer pill `[ * MacBook . Remote Control ]` matching Mac HomeStageView
pub fn apple_peer_capsule(
    ui: &mut egui::Ui,
    dev_name: &str,
    action_label: &str,
    pal: &Palette,
) -> egui::Response {
    let g1 = ui.painter().layout_no_wrap(
        dev_name.to_string(),
        FontId::proportional(12.0),
        pal.text_primary,
    );
    let g2 = ui.painter().layout_no_wrap(
        format!("· {}", action_label),
        FontId::proportional(11.5),
        pal.text_secondary,
    );
    let w = g1.size().x + g2.size().x + 34.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), Sense::click());
    let fill = if resp.hovered() {
        if pal.dark {
            Color32::from_rgb(56, 56, 60)
        } else {
            Color32::from_rgb(236, 236, 240)
        }
    } else {
        pal.card_bg
    };
    let p = ui.painter();
    p.rect_filled(rect, 14.0, fill);
    p.rect_stroke(rect, 14.0, Stroke::new(1.0, pal.card_border));
    p.circle_filled(Pos2::new(rect.left() + 12.0, rect.center().y), 3.2, pal.green);
    let x1 = rect.left() + 20.0;
    p.galley(
        Pos2::new(x1, rect.center().y - g1.size().y * 0.5),
        g1.clone(),
        pal.text_primary,
    );
    p.galley(
        Pos2::new(x1 + g1.size().x + 4.0, rect.center().y - g2.size().y * 0.5),
        g2,
        pal.text_secondary,
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub struct MonitorCardSpec<'a> {
    pub eyebrow: &'a str,
    pub headline: &'a str,
    pub pin_code: Option<&'a str>,
    pub pin_label: &'a str,
    pub caption: &'a str,
    pub is_active: bool,
    pub sky_tex: Option<&'a TextureHandle>,
}

/// 1:1 Studio Display Sculpture matching Mac `MonitorSculptureCard` (`352 x 258` total)
pub fn draw_monitor_sculpture_card(
    ui: &mut egui::Ui,
    spec: &MonitorCardSpec<'_>,
    pal: &Palette,
) -> bool {
    let mut pin_clicked = false;
    let total_sz = Vec2::new(352.0, 258.0);
    let (outer, _) = ui.allocate_exact_size(total_sz, Sense::hover());
    let p = ui.painter();

    let bezel_rect = Rect::from_min_size(outer.min, Vec2::new(352.0, 214.0));

    // Soft layered drop shadow beneath the Studio Display bezel
    for (dy, exp, alpha) in [(10.0, 6.0, 14u8), (7.0, 3.0, 20), (4.0, 1.0, 26)] {
        p.rect_filled(
            bezel_rect.expand(exp).translate(Vec2::new(0.0, dy)),
            12.0,
            Color32::from_rgba_unmultiplied(0, 0, 0, alpha),
        );
    }

    // Tapered metallic stand neck (44 x 38) + circular cable-pass cutout (16 x 16) + base foot (156 x 6)
    let neck_rect = Rect::from_min_size(
        Pos2::new(outer.center().x - 22.0, bezel_rect.bottom() - 1.0),
        Vec2::new(44.0, 39.0),
    );
    let neck_col = if pal.dark {
        Color32::from_rgb(76, 76, 82)
    } else {
        Color32::from_rgb(186, 188, 194)
    };
    let foot_col = if pal.dark {
        Color32::from_rgb(60, 60, 66)
    } else {
        Color32::from_rgb(164, 166, 172)
    };
    p.rect_filled(neck_rect, 0.0, neck_col);
    p.circle_filled(neck_rect.center(), 8.0, pal.bg);

    let foot_rect = Rect::from_min_size(
        Pos2::new(outer.center().x - 78.0, neck_rect.bottom() - 1.0),
        Vec2::new(156.0, 6.0),
    );
    p.rect_filled(foot_rect, 3.0, foot_col);

    // Obsidian display housing (`#121214`, rounding 10)
    p.rect_filled(bezel_rect, 10.0, Color32::from_rgb(18, 18, 20));
    p.rect_stroke(
        bezel_rect,
        10.0,
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
    );

    // Inner LCD panel (`344 x 192`) with real `screen-sky.jpg` wallpaper
    let screen_rect = Rect::from_min_size(bezel_rect.min + Vec2::new(4.0, 4.0), Vec2::new(344.0, 192.0));
    if let Some(tex) = spec.sky_tex {
        let mut mesh = egui::Mesh::with_texture(tex.id());
        mesh.add_rect_with_uv(
            screen_rect,
            Rect::from_min_max(Pos2::new(0.0, 0.04), Pos2::new(1.0, 0.96)),
            Color32::WHITE,
        );
        p.add(egui::Shape::mesh(mesh));
    } else {
        p.rect_filled(screen_rect, 5.0, Color32::from_rgb(32, 118, 206));
    }
    // Crisp inner bezel mask frame
    p.rect_stroke(
        screen_rect.expand(0.5),
        5.0,
        Stroke::new(1.0, Color32::from_rgb(18, 18, 20)),
    );

    // Bottom chin wordmark `"One Glass"`
    p.text(
        Pos2::new(bezel_rect.center().x, bezel_rect.bottom() - 9.0),
        egui::Align2::CENTER_CENTER,
        "One Glass",
        FontId::proportional(9.0),
        Color32::from_rgba_unmultiplied(255, 255, 255, 210),
    );

    // Centered Frosted Status Card inside the sky wallpaper
    let fg_main = if spec.is_active {
        Color32::WHITE
    } else {
        Color32::from_rgb(26, 26, 28)
    };
    let fg_sub = if spec.is_active {
        Color32::from_rgba_unmultiplied(255, 255, 255, 196)
    } else {
        Color32::from_rgba_unmultiplied(36, 36, 40, 186)
    };
    let glass_bg = if spec.is_active {
        Color32::from_rgba_unmultiplied(12, 28, 52, 218)
    } else {
        Color32::from_rgba_unmultiplied(248, 250, 253, 226)
    };

    let has_eyebrow = !spec.eyebrow.is_empty();
    let has_pin = spec.pin_code.is_some();
    let has_cap = !spec.caption.is_empty();

    let mut card_h = 34.0; // headline + vertical padding
    if has_eyebrow {
        card_h += 17.0;
    }
    if has_pin {
        card_h += 36.0;
    }
    if has_cap {
        card_h += 18.0;
    }

    let g_head = p.layout_no_wrap(
        spec.headline.to_string(),
        FontId::proportional(16.5),
        fg_main,
    );
    let g_cap = p.layout_no_wrap(
        spec.caption.to_string(),
        FontId::proportional(11.5),
        fg_sub,
    );
    let card_w = g_head
        .size()
        .x
        .max(g_cap.size().x)
        .max(if has_pin { 176.0 } else { 150.0 })
        .clamp(180.0, 296.0)
        + 36.0;

    let glass_rect = Rect::from_center_size(screen_rect.center(), Vec2::new(card_w, card_h));
    p.rect_filled(
        glass_rect.translate(Vec2::new(0.0, 3.0)),
        12.0,
        Color32::from_rgba_unmultiplied(0, 0, 0, 28),
    );
    p.rect_filled(glass_rect, 12.0, glass_bg);
    p.rect_stroke(
        glass_rect,
        12.0,
        Stroke::new(
            1.0,
            if spec.is_active {
                Color32::from_rgba_unmultiplied(255, 255, 255, 45)
            } else {
                Color32::from_rgba_unmultiplied(255, 255, 255, 190)
            },
        ),
    );

    let mut cur_y = glass_rect.top() + 11.0;
    let cx = glass_rect.center().x;

    if has_eyebrow {
        p.text(
            Pos2::new(cx, cur_y + 6.0),
            egui::Align2::CENTER_CENTER,
            spec.eyebrow,
            FontId::proportional(10.5),
            fg_sub,
        );
        cur_y += 17.0;
    }

    p.galley(
        Pos2::new(cx - g_head.size().x * 0.5, cur_y),
        g_head.clone(),
        fg_main,
    );
    cur_y += g_head.size().y + 5.0;

    if let Some(pin) = spec.pin_code {
        let spaced_pin: String = pin
            .chars()
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        let g_plbl = p.layout_no_wrap(
            spec.pin_label.to_string(),
            FontId::proportional(11.0),
            Color32::from_rgb(100, 100, 106),
        );
        let g_pnum = p.layout_no_wrap(
            spaced_pin,
            FontId::monospace(19.0),
            Color32::from_rgb(20, 20, 22),
        );
        let badge_w = g_plbl.size().x + g_pnum.size().x + 30.0;
        let badge_rect = Rect::from_min_size(
            Pos2::new(cx - badge_w * 0.5, cur_y),
            Vec2::new(badge_w, 30.0),
        );
        let pin_resp = ui.interact(badge_rect, ui.id().with("stage_pin_copy"), Sense::click());
        let badge_bg = if pin_resp.hovered() {
            Color32::WHITE
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 234)
        };
        p.rect_filled(badge_rect, 8.0, badge_bg);
        p.rect_stroke(
            badge_rect,
            8.0,
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 16)),
        );
        let lx = badge_rect.left() + 11.0;
        p.galley(
            Pos2::new(lx, badge_rect.center().y - g_plbl.size().y * 0.5),
            g_plbl.clone(),
            Color32::from_rgb(100, 100, 106),
        );
        p.galley(
            Pos2::new(
                lx + g_plbl.size().x + 8.0,
                badge_rect.center().y - g_pnum.size().y * 0.5,
            ),
            g_pnum,
            Color32::from_rgb(20, 20, 22),
        );
        if pin_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if pin_resp.clicked() {
            pin_clicked = true;
        }
        cur_y += 35.0;
    }

    if has_cap {
        p.galley(
            Pos2::new(cx - g_cap.size().x * 0.5, cur_y),
            g_cap,
            fg_sub,
        );
    }

    pin_clicked
}

/// Vector icon button (28 x 28) for Remote Control toolbar (zero ugly Unicode fallback boxes!)
pub enum ToolbarIcon {
    Speaker(bool), // muted?
    AspectRatio,
    FolderPlus,
    Keyboard,
    Fullscreen,
}

pub fn toolbar_icon_btn(
    ui: &mut egui::Ui,
    icon: ToolbarIcon,
    active: bool,
    tip: &str,
    pal: &Palette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(28.0, 28.0), Sense::click());
    let bg = if active {
        pal.pill_subtle
    } else if resp.hovered() {
        if pal.dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 20)
        } else {
            Color32::from_rgba_unmultiplied(0, 0, 0, 14)
        }
    } else {
        Color32::TRANSPARENT
    };
    let p = ui.painter();
    if bg != Color32::TRANSPARENT {
        p.rect_filled(rect, 6.0, bg);
    }
    let fg = if active { pal.accent } else { pal.text_primary };
    let st = Stroke::new(1.5, fg);
    let c = rect.center();

    match icon {
        ToolbarIcon::Speaker(muted) => {
            p.rect_stroke(
                Rect::from_min_size(Pos2::new(c.x - 6.5, c.y - 2.5), Vec2::new(3.5, 5.0)),
                1.0,
                st,
            );
            p.line_segment([Pos2::new(c.x - 3.0, c.y - 2.5), Pos2::new(c.x + 1.0, c.y - 5.5)], st);
            p.line_segment([Pos2::new(c.x + 1.0, c.y - 5.5), Pos2::new(c.x + 1.0, c.y + 5.5)], st);
            p.line_segment([Pos2::new(c.x + 1.0, c.y + 5.5), Pos2::new(c.x - 3.0, c.y + 2.5)], st);
            if muted {
                p.line_segment(
                    [Pos2::new(c.x + 3.5, c.y - 3.0), Pos2::new(c.x + 7.5, c.y + 3.0)],
                    st,
                );
                p.line_segment(
                    [Pos2::new(c.x + 7.5, c.y - 3.0), Pos2::new(c.x + 3.5, c.y + 3.0)],
                    st,
                );
            } else {
                p.line_segment(
                    [Pos2::new(c.x + 4.0, c.y - 2.5), Pos2::new(c.x + 4.0, c.y + 2.5)],
                    st,
                );
                p.line_segment(
                    [Pos2::new(c.x + 6.8, c.y - 4.5), Pos2::new(c.x + 6.8, c.y + 4.5)],
                    st,
                );
            }
        }
        ToolbarIcon::AspectRatio => {
            let r = Rect::from_center_size(c, Vec2::new(14.0, 10.0));
            p.rect_stroke(r, 2.0, st);
        }
        ToolbarIcon::FolderPlus => {
            let r = Rect::from_center_size(Pos2::new(c.x, c.y + 1.0), Vec2::new(14.0, 10.0));
            p.rect_stroke(r, 2.0, st);
            p.line_segment([Pos2::new(r.left() + 1.0, r.top() - 2.0), Pos2::new(r.left() + 6.0, r.top() - 2.0)], st);
            p.line_segment([Pos2::new(c.x, c.y - 1.5), Pos2::new(c.x, c.y + 3.5)], st);
            p.line_segment([Pos2::new(c.x - 2.5, c.y + 1.0), Pos2::new(c.x + 2.5, c.y + 1.0)], st);
        }
        ToolbarIcon::Keyboard => {
            let r = Rect::from_center_size(c, Vec2::new(15.0, 10.0));
            p.rect_stroke(r, 2.0, st);
            p.line_segment([Pos2::new(c.x - 3.5, c.y + 2.2), Pos2::new(c.x + 3.5, c.y + 2.2)], st);
        }
        ToolbarIcon::Fullscreen => {
            let r = Rect::from_center_size(c, Vec2::new(12.0, 12.0));
            p.line_segment([r.left_top(), r.left_top() + Vec2::new(4.0, 0.0)], st);
            p.line_segment([r.left_top(), r.left_top() + Vec2::new(0.0, 4.0)], st);
            p.line_segment([r.right_bottom(), r.right_bottom() - Vec2::new(4.0, 0.0)], st);
            p.line_segment([r.right_bottom(), r.right_bottom() - Vec2::new(0.0, 4.0)], st);
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.on_hover_text(tip)
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let clamp_t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 {
        ((x as f32) + ((y as f32) - (x as f32)) * clamp_t).round() as u8
    };
    Color32::from_rgba_unmultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
}

fn brighten_color(c: Color32, factor: f32) -> Color32 {
    Color32::from_rgb(
        ((c.r() as f32 * factor).min(255.0)) as u8,
        ((c.g() as f32 * factor).min(255.0)) as u8,
        ((c.b() as f32 * factor).min(255.0)) as u8,
    )
}

fn darken_color(c: Color32, factor: f32) -> Color32 {
    Color32::from_rgb(
        (c.r() as f32 * factor) as u8,
        (c.g() as f32 * factor) as u8,
        (c.b() as f32 * factor) as u8,
    )
}

pub fn apple_card_frame(pal: &Palette) -> egui::Frame {
    egui::Frame::none()
        .fill(pal.card_bg)
        .rounding(Rounding::same(10.0))
        .stroke(Stroke::new(1.0, pal.card_border))
        .inner_margin(egui::Margin::symmetric(16.0, 4.0))
}
