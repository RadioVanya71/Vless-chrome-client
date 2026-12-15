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

const PAGES: [Page; 6] = [
    Page::Connection,
    Page::Subscriptions,
    Page::Applications,
    Page::Sites,
    Page::Settings,
    Page::Journal,
];

fn icon(ui: &egui::Ui, page: Page, at: Pos2, color: Color32) {
    let p = ui.painter();
    let pt = |x, y| at + vec2(x, y);
    let pen = Stroke::new(1.55_f32, color);
    let line = |points: Vec<Pos2>| {
        p.add(egui::Shape::line(points, pen));
    };
    match page {
        Page::Connection => line(vec![
            pt(-7., -1.),
            pt(-7., 7.),
            pt(-2., 7.),
            pt(-2., 2.),
            pt(2., 2.),
            pt(2., 7.),
            pt(7., 7.),
            pt(7., -1.),
            pt(0., -7.),
            pt(-7., -1.),
        ]),
        Page::Applications => {
            for x in [-4.5, 4.5] {
                for y in [-4.5, 4.5] {
                    p.rect_stroke(
                        egui::Rect::from_center_size(pt(x, y), vec2(6., 6.)),
                        1.,
                        pen,
                        egui::StrokeKind::Middle,
                    );
                }
            }
        }
        Page::Subscriptions => {
            line(vec![
                pt(-8., -3.),
                pt(0., -7.),
                pt(8., -3.),
                pt(0., 1.),
                pt(-8., -3.),
            ]);
            for y in [0.5, 4.] {
                line(vec![pt(-8., y), pt(0., y + 4.), pt(8., y)]);
            }
        }
        Page::Sites => {
            p.circle_stroke(at, 7.5, pen);
            p.line_segment([pt(-7., 0.), pt(7., 0.)], pen);
            p.add(egui::Shape::ellipse_stroke(at, vec2(3.2, 7.5), pen));
        }
        Page::Journal => line(vec![
            pt(-9., 0.),
            pt(-5., 0.),
            pt(-2., -7.),
            pt(2., 7.),
            pt(5., 0.),
            pt(9., 0.),
        ]),
        Page::Settings => {
            for (x, y) in [(-3., -4.), (3., 4.)] {
                p.line_segment([pt(-8., y), pt(x - 2., y)], pen);
                p.circle_stroke(pt(x, y), 2.3, pen);
                p.line_segment([pt(x + 2., y), pt(8., y)], pen);
            }
        }
    }
}

pub(super) fn navigation(ctx: &egui::Context, lang: Language, current: &mut Page) {
    let frame = egui::Frame::new().fill(tone(ctx, RAIL));
    if ctx.screen_rect().width() < 640. {
        egui::TopBottomPanel::top("navigation-compact")
            .default_height(66.)
            .frame(frame.inner_margin(egui::Margin::symmetric(10, 6)))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = vec2(4., 2.);
                ui.spacing_mut().interact_size.y = 26.;
                let width = (ui.available_width() - 8.) / 3.;
                for row in PAGES.chunks(3) {
                    ui.horizontal(|ui| {
                        for &page in row {
                            let active = *current == page;
                            let text = RichText::new(page.label(lang))
                                .size(13.)
                                .color(tone(ctx, if active { ACCENT } else { MUTED }));
                            let button = egui::Button::new(text)
                                .fill(if active {
                                    tone(ctx, ACTIVE_NAV)
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .stroke(Stroke::NONE);
                            if ui.add_sized([width, 26.], button).clicked() {
                                *current = page;
                            }
                        }
                    });
                }
            });
        return;
    }
    egui::SidePanel::left("sidebar")
        .exact_width(156.)
        .resizable(false)
        .frame(frame.inner_margin(egui::Margin::symmetric(10, 16)))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(8., 5.);
            ui.horizontal(|ui| {
                ui.add_space(10.);
                brand(ui);
            });
            ui.add_space(20.);
            for page in PAGES {
                let active = *current == page;
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 40.), egui::Sense::click());
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::SelectableLabel,
                        true,
                        active,
                        page.label(lang),
                    )
                });
                let hover = response.hovered() || response.has_focus();
                if active || hover {
                    ui.painter().rect_filled(
                        r,
                        9.,
                        tone(ctx, if active { ACTIVE_NAV } else { SURFACE }),
                    );
                }
                let ink = tone(
                    ctx,
                    if active {
                        ACCENT
                    } else if hover {
                        TEXT
                    } else {
                        MUTED
                    },
                );
                icon(ui, page, r.left_center() + vec2(20., 0.), ink);
                ui.painter().text(
                    r.left_center() + vec2(39., 0.),
                    egui::Align2::LEFT_CENTER,
                    page.label(lang),
                    egui::FontId::proportional(14.),
                    ink,
                );
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    *current = page;
                }
            }
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
                muted(ui, concat!("VLESS  ", env!("CARGO_PKG_VERSION")));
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
