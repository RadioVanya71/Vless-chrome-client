use super::*;

pub(super) fn connect_command(settings: &Settings) -> Command {
    if settings.main_chrome {
        Command::Connect
    } else {
        Command::ConnectBrowser
    }
}

fn mode_switch(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>, compact: bool) {
    egui::Frame::new()
        .fill(tone(ui.ctx(), FIELD))
        .inner_margin(3.)
        .corner_radius(10.)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 2.;
            ui.spacing_mut().button_padding.x = if compact { 5. } else { 11. };
            for (mode, label) in [
                (Mode::Manual, "Вручную"),
                (Mode::Automatic, "Авто"),
                (Mode::Backup, "Резерв"),
            ] {
                let active = s.config.mode == mode;
                let button = egui::Button::new(
                    RichText::new(tr(ui.ctx(), label))
                        .size(if compact { 13. } else { 14. })
                        .color(tone(ui.ctx(), if active { ACCENT } else { MUTED })),
                )
                .min_size(egui::vec2(if compact { 48. } else { 70. }, 30.))
                .fill(tone(ui.ctx(), if active { ACTIVE_NAV } else { FIELD }))
                .stroke(egui::Stroke::NONE);
                if ui
                    .add(button)
                    .on_hover_text(tr(ui.ctx(), mode.label()))
                    .clicked()
                    && !active
                {
                    s.config.mode = mode;
                    cmds.push(Command::Save);
                }
            }
        });
}

fn power(ui: &mut egui::Ui, rect: egui::Rect, s: &State, cmds: &mut Vec<Command>, confirmed: bool) {
    use egui::{vec2, Stroke};
    let label = tr(
        ui.ctx(),
        match (s.desired, s.current.is_some()) {
            (false, _) => "Подключить",
            (true, false) => "Отменить",
            (true, true) => "Отключить",
        },
    );
    let enabled = s.desired || (s.proxy_ready && s.config.can_connect());
    let id = ui.id().with("power");
    // Hit-test once on press against the circle the user actually saw.
    // A scroll/resize between press and release must not swallow a click.
    let hit = id.with("inside");
    if ui.input(|i| i.pointer.primary_pressed()) {
        let visible = ui.ctx().read_response(id).map_or(rect, |r| r.rect);
        let inside = ui.input(|i| {
            i.pointer
                .interact_pos()
                .is_some_and(|p| p.distance(visible.center()) <= visible.width() / 2.)
        });
        ui.ctx().data_mut(|d| d.insert_temp(hit, inside));
    }
    let response = ui.interact(
        rect,
        id,
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let center = rect.center();
    let radius = rect.width() * 0.5;
    let inside = |point: egui::Pos2| point.distance(center) <= radius;
    let hovered = enabled && response.hover_pos().is_some_and(inside);
    let ctx = ui.ctx();
    let over = ctx.animate_bool_with_time(id.with("hover"), hovered || response.has_focus(), 0.14);
    let down = ctx.animate_bool_with_time(
        id.with("press"),
        hovered && response.is_pointer_button_down_on(),
        0.07,
    );
    let online = ctx.animate_bool_with_time(id.with("online"), confirmed, 0.25);
    let p = ui.painter();
    let r = radius * (1. + 0.022 * over - 0.055 * down);
    let accent = if enabled {
        Color32::from_rgb(77, 161, 255).lerp_to_gamma(Color32::from_rgb(48, 237, 182), online)
    } else {
        MUTED
    };
    let face = if enabled {
        Color32::from_rgb(241, 248, 255)
            .lerp_to_gamma(Color32::from_rgb(202, 255, 237), online)
            .lerp_to_gamma(Color32::WHITE, 0.30 * over)
            .lerp_to_gamma(accent, 0.22 * down)
    } else {
        Color32::from_rgb(139, 156, 178)
    };
    // Fixed hit area. Only the painted surface responds to hover and pressure.
    for i in (0..12).rev() {
        let t = i as f32 / 12.;
        p.circle_filled(
            center,
            r * (1.04 + 0.38 * t),
            accent.gamma_multiply((1. - t) * (0.036 + 0.025 * over)),
        );
    }
    p.circle_stroke(
        center,
        r * 1.12,
        Stroke::new(1.2_f32, accent.gamma_multiply(0.55 + 0.4 * over)),
    );
    p.circle(center, r, face, Stroke::new(1.6_f32, accent));
    let ink = Color32::from_rgb(13, 40, 81).lerp_to_gamma(Color32::from_rgb(3, 68, 60), online);
    let icon = center - vec2(0., r * 0.17);
    let arc_radius = r * 0.294;
    let stroke = Stroke::new((r * 0.074).max(2.5), ink);
    let point = |i: f32| {
        let angle = 0.68 + i * (std::f32::consts::TAU - 1.36);
        icon + vec2(angle.sin(), -angle.cos()) * arc_radius
    };
    p.add(egui::Shape::line(
        (0..=48).map(|i| point(i as f32 / 48.)).collect(),
        stroke,
    ));
    let bar = icon - vec2(0., arc_radius * 1.22);
    p.line_segment([bar, icon], stroke);
    for cap in [bar, icon, point(0.), point(1.)] {
        p.circle_filled(cap, stroke.width / 2., ink);
    }
    p.text(
        center + vec2(0., radius * 0.43),
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional((radius * 0.267).clamp(10.5, 16.)),
        ink,
    );
    if hovered {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if enabled
        && response.clicked()
        && (!response.clicked_by(egui::PointerButton::Primary)
            || ctx.data(|d| d.get_temp::<bool>(hit).unwrap_or_default()))
    {
        cmds.push(if s.desired {
            Command::Disconnect
        } else {
            connect_command(&s.config.settings)
        });
    }
}

fn power_rect(rect: egui::Rect) -> egui::Rect {
    let h = rect.height();
    let compact = h < 225.;
    let top = (h * 0.21).max(28.) + if h < 245. { 19. } else { 34. };
    let bottom = if compact {
        8.
    } else if h < 245. {
        57.
    } else {
        (h * 0.23).clamp(65., 74.)
    };
    let diameter = (h - top - bottom).min(if compact { 118. } else { 150. });
    egui::Rect::from_center_size(
        rect.center() + egui::vec2(0., (top - bottom) / 2.),
        egui::Vec2::splat(diameter),
    )
}

fn hero(
    ui: &mut egui::Ui,
    s: &State,
    cmds: &mut Vec<Command>,
    selected: Option<&str>,
    connected: bool,
    pending: bool,
) {
    use egui::{vec2, FontId, Rect};
    let screen = ui.ctx().screen_rect();
    let height = (screen.height() * 0.41)
        .min(ui.available_height() - 215.)
        .clamp(128., 390.);
    let small = height < 245.;
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
    let rect = Rect::from_x_y_ranges(screen.x_range(), rect.y_range());
    let confirmed = connected && !pending;
    world::paint(ui, rect, s, confirmed);
    let (status, color) = if pending {
        ("Прокси Chrome не подтверждён", WARN)
    } else if confirmed {
        ("VPN подключён", GOOD)
    } else if s.desired {
        (s.status.as_str(), WARN)
    } else if s.status.starts_with("Отключено") || s.status == "Ядро выбрано" {
        ("VPN выключен", TEXT)
    } else {
        (s.status.as_str(), ERROR)
    };
    let name = selected.unwrap_or_else(|| {
        tr(
            ui.ctx(),
            if s.config.mode == Mode::Automatic {
                "Автоматический выбор"
            } else {
                "Выбрать сервер"
            },
        )
    });
    let missing = confirmed
        && s.config.settings.map_location
        && s.current
            .and_then(|id| s.quality.get(&id)?.map_exit.as_ref())
            .is_none();
    let detail = if confirmed {
        let elapsed = model::now().saturating_sub(s.last_switch.unwrap_or_else(model::now));
        format!(
            "{:02}:{:02}:{:02}",
            elapsed / 3600,
            elapsed / 60 % 60,
            elapsed % 60
        )
    } else {
        name.to_owned()
    };
    let button = power_rect(rect);
    let middle = rect.center().x;
    let compact = height < 225.;
    let narrow = rect.width() < 620.;
    let side_width = (rect.width() - button.width()) / 2. - 36.;
    let line = |label: &str, x: f32, y: f32, size: f32, width: f32, ink: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            label.to_owned(),
            FontId::proportional(size),
            ink,
        );
        job.wrap.max_width = width;
        job.wrap.max_rows = 1;
        let galley = ui.painter().layout_job(job);
        let area = Rect::from_center_size(egui::pos2(x, y), galley.size());
        ui.painter().galley(area.min, galley, ink);
        area
    };
    let status = tr(ui.ctx(), status);
    let x = if compact {
        (rect.left() + button.left()) * 0.5
    } else {
        middle
    };
    let width = if compact {
        side_width
    } else {
        rect.width() - 30.
    };
    let y = if compact {
        button.center().y - 10.
    } else {
        rect.bottom() - if small { 33. } else { 40. }
    };
    let title = line(status, x, y, if small { 16. } else { 21. }, width, color);
    ui.interact(title, ui.id().with("status"), egui::Sense::hover())
        .on_hover_text(status);
    let subtitle = line(
        &detail,
        x,
        y + if small { 21. } else { 25. },
        if small { 13. } else { 15. },
        if compact {
            side_width
        } else {
            (rect.width() - if narrow { 242. } else { 375. }).max(140.)
        },
        Color32::from_rgb(210, 223, 243),
    );
    ui.interact(subtitle, ui.id().with("selection"), egui::Sense::hover())
        .on_hover_text(if missing {
            tr(ui.ctx(), "Местоположение выхода неизвестно")
        } else {
            name
        });
    let launch = connected && !s.config.settings.main_chrome;
    let target = if s.config.settings.main_chrome {
        tr(ui.ctx(), "Основной Chrome").to_owned()
    } else if narrow && launch {
        tr(ui.ctx(), "Открыть").to_owned()
    } else if narrow {
        s.config.settings.browser.label().to_owned()
    } else if launch {
        format!(
            "{} {}",
            tr(ui.ctx(), "Открыть"),
            s.config.settings.browser.label()
        )
    } else {
        format!(
            "{} · {}",
            s.config.settings.browser.label(),
            tr(ui.ctx(), "отдельно")
        )
    };
    let area = if compact {
        line(
            &target,
            (button.right() + rect.right()) / 2.,
            button.center().y,
            13.,
            side_width,
            if launch { ACCENT } else { MUTED },
        )
    } else {
        ui.painter().text(
            rect.right_bottom() - vec2(16., 10.),
            egui::Align2::RIGHT_BOTTOM,
            &target,
            FontId::proportional(13.),
            if launch { ACCENT } else { MUTED },
        )
    };
    if launch
        && ui
            .interact(
                area.expand(3.),
                ui.id().with("open-browser"),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(target)
            .clicked()
    {
        cmds.push(Command::Chrome);
    }
    power(ui, button, s, cmds, confirmed);
}

pub(super) fn refresh_button(
    ui: &mut egui::Ui,
    s: &State,
    cmds: &mut Vec<Command>,
    source: Option<uuid::Uuid>,
) {
    if s.config.subscriptions.is_empty() {
        return;
    }
    let label = if source.is_none() && s.config.subscriptions.len() > 1 {
        "Обновить подписки"
    } else {
        "Обновить подписку"
    };
    if s.importing {
        ui.spinner();
    } else if ui
        .add(egui::Button::new(tr(ui.ctx(), label)).min_size(egui::vec2(0., 32.)))
        .clicked()
    {
        cmds.push(Command::UpdateSubscriptions(source));
    }
}

fn empty(ui: &mut egui::Ui, s: &State, cmds: &mut Vec<Command>) -> Option<Page> {
    let hidden = !s.config.servers.is_empty();
    let (message, label, page) = if s.config.selected_subscription.is_some() {
        (
            "В этой подписке нет видимых серверов.",
            "Подписки",
            Page::Subscriptions,
        )
    } else if hidden {
        (
            "Все серверы скрыты фильтром LTE.",
            "Открыть настройки",
            Page::Settings,
        )
    } else {
        (
            "Добавьте подписку или ссылку на сервер, чтобы подключиться.",
            "Добавить подписку",
            Page::Subscriptions,
        )
    };
    let mut next = None;
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.22).min(130.));
        shield(ui, ACCENT, false, true);
        ui.label(RichText::new(tr(ui.ctx(), "VPN выключен")).size(24.));
        muted(ui, message);
        if ui
            .add_sized([ui.available_width().min(300.), 44.], action(ui, label))
            .clicked()
        {
            next = Some(page);
        }
        refresh_button(ui, s, cmds, s.config.selected_subscription);
    });
    next
}

fn extension_notice(ui: &mut egui::Ui, s: &State) -> Option<Page> {
    if s.extension_status().is_none() {
        muted(
            ui,
            "Откройте основной Chrome. Если расширение уже установлено, оно подключится само.",
        );
        if ui.link(tr(ui.ctx(), "Настроить Chrome")).clicked() {
            return Some(Page::Settings);
        }
    } else {
        muted(
            ui,
            "Проверьте режим в расширении Chrome и настройки других прокси.",
        );
    }
    None
}

pub(super) fn show(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) -> Option<Page> {
    if !s.desired && s.config.visible_servers().next().is_none() {
        return empty(ui, s, cmds);
    }
    let mut next = None;
    let compact = ui.available_width() < 550.;
    let id = s.current.or_else(|| {
        (s.config.mode != Mode::Automatic)
            .then_some(s.config.primary)
            .flatten()
    });
    let selected = s.config.visible_servers().find(|v| Some(v.id) == id);
    let latency = s
        .current
        .and_then(|id| s.quality.get(&id))
        .and_then(|q| q.current_ms);
    let connected = s.desired && latency.is_some() && s.status != "Проверка соединения браузера…";
    let pending = connected && s.config.settings.main_chrome && s.extension_status() != Some(true);
    let mut details = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        ui.make_persistent_id("connection-details"),
        false,
    );
    hero(
        ui,
        s,
        cmds,
        selected.map(model::Server::label),
        connected,
        pending,
    );
    ui.scope(|ui| {
        if pending {
            next = extension_notice(ui, s);
        }
        ui.horizontal(|ui| {
            mode_switch(ui, s, cmds, compact);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if details.is_open() {
                    "Скрыть подробности"
                } else {
                    "Подробности"
                };
                if ui
                    .add(
                        egui::Button::new(tr(ui.ctx(), label))
                            .min_size(egui::vec2(if compact { 128. } else { 152. }, 32.)),
                    )
                    .clicked()
                {
                    details.toggle(ui);
                }
            });
        });
    });
    details.show_body_unindented(ui, |ui| {
        if let Some(page) = technical_details(ui, s, cmds, id) {
            next = Some(page);
        }
    });
    if s.config.mode != Mode::Manual {
        let total = s.config.visible_servers().count();
        let count = s.config.visible_servers().filter(|v| v.auto).count();
        ui.horizontal_wrapped(|ui| {
            muted(
                ui,
                format!("{} {count} / {total}", tr(ui.ctx(), "Разрешено серверов")),
            );
            if count < total && ui.button(tr(ui.ctx(), "Разрешить все для авто")).clicked()
            {
                for profile in &mut s.config.servers {
                    if s.config
                        .selected_subscription
                        .is_none_or(|id| profile.source == Some(id))
                        && s.config.settings.shows(profile)
                    {
                        profile.auto = true;
                    }
                }
                cmds.push(Command::Save);
            }
        });
        if count == 0 && s.config.mode == Mode::Automatic {
            muted(
                ui,
                "Нажмите на серверы, которые можно выбирать автоматически.",
            );
        } else if s.config.mode == Mode::Backup && !s.config.can_connect() {
            muted(ui, "Отметьте основной сервер в столбце «Авто».");
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Pos2, Rect};

    #[test]
    fn round_control_keeps_its_press_target_when_the_panel_scrolls() {
        let ctx = egui::Context::default();
        let state = State {
            desired: true,
            ..State::new(model::Config::default())
        };
        let rect = power_rect(Rect::from_min_size(Pos2::ZERO, vec2(960., 295.)));
        assert!((rect.width() - rect.height()).abs() < 0.001);
        assert_eq!(rect.center().x, 480.);
        assert!(rect.width() > 120.);
        let shifted = rect.translate(vec2(0., -50.));
        let frame = |area: Rect, click: Option<(Pos2, bool)>| {
            let mut cmds = Vec::new();
            let events = click.map_or_else(Vec::new, |(pos, pressed)| {
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ]
            });
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| power(ui, area, &state, &mut cmds, false));
                },
            );
            cmds
        };
        frame(rect, None);
        let corner = rect.min + vec2(3., 3.);
        frame(rect, Some((corner, true)));
        assert!(frame(rect, Some((corner, false))).is_empty());
        let near_bottom = pos2(rect.center().x, rect.bottom() - 12.);
        frame(rect, Some((near_bottom, true)));
        assert!(matches!(
            frame(shifted, Some((near_bottom, false))).as_slice(),
            [Command::Disconnect]
        ));
    }
}
