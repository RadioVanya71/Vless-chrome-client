use super::*;
use egui::{pos2, vec2, Pos2, Stroke};

pub(super) fn configure(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    for theme in [egui::Theme::Dark, egui::Theme::Light] {
        let c = |v| palette(theme, v);
        ctx.style_mut_of(theme, |style| {
            style.spacing.item_spacing = vec2(12., 10.);
            style.spacing.button_padding = vec2(12., 6.);
            style.spacing.interact_size.y = 30.;
            for (kind, size) in [(egui::TextStyle::Body, 15.), (egui::TextStyle::Button, 14.)] {
                style
                    .text_styles
                    .insert(kind, egui::FontId::proportional(size));
            }
            let v = &mut style.visuals;
            v.panel_fill = c(BG);
            v.window_fill = c(SURFACE);
            v.faint_bg_color = c(RAIL);
            v.extreme_bg_color = c(FIELD);
            v.override_text_color = Some(c(TEXT));
            v.selection.bg_fill = c(ACTIVE_NAV);
            v.selection.stroke = Stroke::new(1.5_f32, c(ACCENT));
            v.widgets.noninteractive.fg_stroke.color = c(MUTED);
            v.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, c(BORDER));
            v.widgets.inactive.bg_fill = c(FIELD);
            v.widgets.inactive.weak_bg_fill = c(SURFACE);
            v.widgets.inactive.bg_stroke = Stroke::new(1_f32, c(BORDER));
            for widget in [
                &mut v.widgets.hovered,
                &mut v.widgets.active,
                &mut v.widgets.open,
            ] {
                widget.bg_fill = c(ACTIVE_NAV);
                widget.weak_bg_fill = c(ACTIVE_NAV);
                widget.bg_stroke = Stroke::new(1_f32, c(ACCENT));
            }
            for widget in [
                &mut v.widgets.inactive,
                &mut v.widgets.hovered,
                &mut v.widgets.active,
                &mut v.widgets.open,
            ] {
                widget.corner_radius = egui::CornerRadius::same(9);
                widget.expansion = 0.;
            }
        });
    }
}

fn brand(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(25., 24.), egui::Sense::hover());
    let p = ui.painter();
    let pt = |x, y| rect.center() + vec2(x, y);
    p.add(egui::Shape::convex_polygon(
        vec![pt(-12., -9.), pt(-5., -9.), pt(3., 9.), pt(-3., 9.)],
        tone(ui.ctx(), ACCENT),
        Stroke::NONE,
    ));
    p.add(egui::Shape::convex_polygon(
        vec![pt(6., -9.), pt(13., -9.), pt(3., 9.), pt(0., 2.)],
        tone(ui.ctx(), GOOD),
        Stroke::NONE,
    ));
    ui.label(RichText::new("VLESS").size(17.).strong());
}

pub(super) fn navigation(ctx: &egui::Context, lang: Language, current: &mut Page) {
    egui::TopBottomPanel::top("navigation")
        .frame(
            egui::Frame::new()
                .fill(tone(ctx, RAIL))
                .inner_margin(egui::Margin::symmetric(16, 10)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let small = ui.available_width() < 620.;
                ui.spacing_mut().item_spacing.x = if small { 2. } else { 7. };
                if !small {
                    brand(ui);
                    ui.add_space(16.);
                }
                ui.spacing_mut().button_padding.x = if small { 7. } else { 12. };
                for page in [
                    Page::Connection,
                    Page::Servers,
                    Page::Subscriptions,
                    Page::Settings,
                ] {
                    let active = page == *current;
                    let label = if page == Page::Connection {
                        tr(ctx, "Главная")
                    } else {
                        page.label(lang)
                    };
                    let tab = egui::Button::new(
                        RichText::new(label).color(tone(ctx, if active { ACCENT } else { MUTED })),
                    )
                    .stroke(Stroke::NONE)
                    .fill(if active {
                        tone(ctx, ACTIVE_NAV)
                    } else {
                        Color32::TRANSPARENT
                    });
                    let r = ui.add(tab);
                    if r.hovered() && !active {
                        ui.painter().hline(
                            r.rect.x_range().shrink(6.),
                            r.rect.bottom(),
                            Stroke::new(1_f32, tone(ctx, ACCENT)),
                        );
                    }
                    if r.clicked() {
                        *current = page;
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let more = [Page::Journal, Page::Sites, Page::Applications];
                    let label = if more.contains(current) && !small {
                        current.label(lang)
                    } else {
                        tr(ctx, "Ещё")
                    };
                    ui.menu_button(label, |ui| {
                        for page in more {
                            if ui
                                .selectable_value(current, page, page.label(lang))
                                .clicked()
                            {
                                ui.close_menu();
                            }
                        }
                    });
                });
            });
        });
}

// The waves end before the status label. Fade their inner ends into the
// background, leaving a clear area around the shield at every window width.
pub(super) fn backdrop(ui: &egui::Ui, center: Pos2, color: Color32) {
    let painter = ui.painter();
    let span = ui.clip_rect().width() * 0.5;
    let reach = (span - 49.).max(1.);
    let mut mesh = egui::Mesh::default();
    for dir in [-1_f32, 1.] {
        for row in 0..11 {
            let k = row as f32 / 10.;
            for i in 0..=64 {
                let t = i as f32 / 64.;
                let x = center.x + dir * (49. + t * reach);
                let a = t * 3.4 + k * 1.7 + dir * 0.35;
                let y = center.y + 10. + k * 22. - (21. + k * 13.) * a.sin() - t * 19.;
                let opacity = t * t * (3. - 2. * t) * (0.26 - 0.13 * k);
                let start = mesh.vertices.len() as u32;
                mesh.colored_vertex(pos2(x, y - 1.), Color32::TRANSPARENT);
                mesh.colored_vertex(pos2(x, y), color.gamma_multiply(opacity));
                mesh.colored_vertex(pos2(x, y + 1.), Color32::TRANSPARENT);
                if i > 0 {
                    for j in [start, start + 1] {
                        mesh.add_triangle(j - 3, j, j + 1);
                        mesh.add_triangle(j - 3, j + 1, j - 2);
                    }
                }
            }
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

pub(super) fn secondary(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let text = RichText::new(tr(ui.ctx(), label))
        .size(13.5)
        .color(tone(ui.ctx(), MUTED));
    ui.add(egui::Button::new(text).frame(false))
}
