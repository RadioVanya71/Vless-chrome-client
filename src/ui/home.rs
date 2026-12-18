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

fn power(ui: &mut egui::Ui, rect: egui::Rect, s: &State, cmds: &mut Vec<Command>, compact: bool) {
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
    let response = ui.interact(
        rect,
        ui.id().with("power"),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let p = ui.painter();
    let fill = if !enabled {
        MUTED
    } else if response.is_pointer_button_down_on() {
        ACCENT
    } else if response.hovered() || response.has_focus() {
        Color32::from_rgb(204, 231, 255)
    } else {
        Color32::from_rgb(248, 250, 255)
    };
    p.rect_filled(rect, 30., fill);
    let text = p.layout_no_wrap(
        label.into(),
        egui::FontId::proportional(if compact { 18. } else { 22. }),
        BG,
    );
    let r = if compact { 7. } else { 9. };
    let center = rect.center() - vec2(text.size().x / 2. + 6., 0.);
    let stroke = Stroke::new(2.6_f32, BG);
    p.add(egui::Shape::line(
        (0..=32)
            .map(|i| {
                let angle = 0.66 + i as f32 * (std::f32::consts::TAU - 1.32) / 32.;
                center + vec2(angle.sin(), -angle.cos()) * r
            })
            .collect(),
        stroke,
    ));
    p.line_segment([center - vec2(0., r + 2.), center], stroke);
    p.galley(
        rect.center() - text.size() / 2. + vec2(r + 6., 0.),
        text,
        BG,
    );
    if enabled
        && response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    {
        cmds.push(if s.desired {
            Command::Disconnect
        } else {
            connect_command(&s.config.settings)
        });
    }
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
    let button = Rect::from_center_size(
        rect.center_bottom() - vec2(0., if small { (height * 0.23).min(42.) } else { 59. }),
        if small {
            vec2(198., 39.)
        } else {
            vec2(240., 52.)
        },
    );
    let line = |label: &str, y: f32, size: f32, ink: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            label.to_owned(),
            FontId::proportional(size),
            ink,
        );
        job.wrap.max_width = rect.width() - 28.;
        job.wrap.max_rows = 1;
        let galley = ui.painter().layout_job(job);
        let area = Rect::from_center_size(egui::pos2(rect.center().x, y), galley.size());
        ui.painter().galley(area.min, galley, ink);
        area
    };
    let status = tr(ui.ctx(), status);
    let title = line(
        status,
        button.top() - if small { 31. } else { 49. },
        if small { 17. } else { 24. },
        color,
    );
    ui.interact(title, ui.id().with("status"), egui::Sense::hover())
        .on_hover_text(status);
    let subtitle = line(
        &detail,
        button.top() - if small { 13. } else { 20. },
        if small { 13. } else { 16. },
        Color32::from_rgb(210, 223, 243),
    );
    ui.interact(subtitle, ui.id().with("selection"), egui::Sense::hover())
        .on_hover_text(if missing {
            tr(ui.ctx(), "Местоположение выхода неизвестно")
        } else {
            name
        });
    let launch = connected && !s.config.settings.main_chrome;
    if !small || launch {
        let target = if s.config.settings.main_chrome {
            tr(ui.ctx(), "Основной Chrome").to_owned()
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
        let area = if small {
            ui.painter().text(
                rect.right_bottom() + vec2(-9., -14.),
                egui::Align2::RIGHT_BOTTOM,
                tr(ui.ctx(), "Открыть"),
                FontId::proportional(12.),
                ACCENT,
            )
        } else {
            line(
                &target,
                rect.bottom() - 17.,
                14.,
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
                .clicked()
        {
            cmds.push(Command::Chrome);
        }
    }
    power(ui, button, s, cmds, small);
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
