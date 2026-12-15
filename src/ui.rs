use crate::{
    failover::{Command, Shared},
    model::{self, ImportFeedback, Language, Mode, Quality, Settings, State, Theme},
};
use eframe::egui::{self, Color32, RichText};
use tokio::sync::mpsc;
use zeroize::Zeroize;

mod chrome_setup;
mod features;
mod labels;

const BG: Color32 = Color32::from_rgb(14, 17, 23);
const RAIL: Color32 = Color32::from_rgb(19, 23, 31);
const SURFACE: Color32 = Color32::from_rgb(24, 30, 40);
const HERO: Color32 = Color32::from_rgb(27, 35, 50);
const FIELD: Color32 = Color32::from_rgb(16, 21, 29);
const BORDER: Color32 = Color32::from_rgb(53, 65, 84);
const TEXT: Color32 = Color32::from_rgb(234, 240, 250);
const MUTED: Color32 = Color32::from_rgb(166, 180, 202);
const ACCENT: Color32 = Color32::from_rgb(148, 177, 255);
const ACTIVE_NAV: Color32 = Color32::from_rgb(42, 56, 85);
const GOOD: Color32 = Color32::from_rgb(111, 220, 175);
const WARN: Color32 = Color32::from_rgb(255, 206, 124);
const ERROR: Color32 = Color32::from_rgb(255, 158, 168);

fn tone(ctx: &egui::Context, color: Color32) -> Color32 {
    if ctx.theme() == egui::Theme::Dark {
        return color;
    }
    match color {
        BG => Color32::from_rgb(244, 247, 252),
        RAIL => Color32::from_rgb(235, 241, 249),
        SURFACE => Color32::WHITE,
        HERO => Color32::from_rgb(225, 236, 251),
        BORDER => Color32::from_rgb(193, 205, 222),
        TEXT => Color32::from_rgb(22, 38, 63),
        MUTED => Color32::from_rgb(74, 92, 118),
        ACCENT => Color32::from_rgb(31, 80, 171),
        ACTIVE_NAV => Color32::from_rgb(204, 223, 250),
        GOOD => Color32::from_rgb(7, 100, 65),
        WARN => Color32::from_rgb(124, 69, 0),
        ERROR => Color32::from_rgb(159, 26, 52),
        color => color,
    }
}

fn tr<'a>(ctx: &egui::Context, text: &'a str) -> &'a str {
    if ctx.data(|data| data.get_temp(egui::Id::new("language"))) == Some(Language::English) {
        labels::english(text)
    } else {
        text
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Connection,
    Servers,
    Applications,
    Sites,
    Subscriptions,
    Settings,
    Journal,
}

impl Page {
    fn label(self, language: Language) -> &'static str {
        match (self, language) {
            (Self::Connection, Language::Russian) => "Подключение",
            (Self::Servers, Language::Russian) => "Серверы",
            (Self::Applications, Language::Russian) => "Приложения",
            (Self::Sites, Language::Russian) => "Сайты",
            (Self::Subscriptions, Language::Russian) => "Подписки",
            (Self::Settings, Language::Russian) => "Настройки",
            (Self::Journal, Language::Russian) => "Диагностика",
            (Self::Connection, Language::English) => "Connection",
            (Self::Servers, Language::English) => "Servers",
            (Self::Applications, Language::English) => "Applications",
            (Self::Sites, Language::English) => "Sites",
            (Self::Subscriptions, Language::English) => "Subscriptions",
            (Self::Settings, Language::English) => "Settings",
            (Self::Journal, Language::English) => "Diagnostics",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Name,
    Latency,
    Stability,
}

impl Sort {
    fn label(self) -> &'static str {
        match self {
            Self::Name => "По названию",
            Self::Latency => "По задержке",
            Self::Stability => "По стабильности",
        }
    }
}

pub struct App {
    state: Shared,
    tx: mpsc::Sender<Command>,
    page: Page,
    input: String,
    reveal: bool,
    awaiting_import: bool,
    sort: Sort,
    details: Option<uuid::Uuid>,
    notice: Option<&'static str>,
    rules: features::Rules,
    chrome_setup: chrome_setup::Setup,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, state: Shared, tx: mpsc::Sender<Command>) -> Self {
        Self::with_context(&cc.egui_ctx, state, tx)
    }

    fn with_context(ctx: &egui::Context, state: Shared, tx: mpsc::Sender<Command>) -> Self {
        ctx.set_theme(egui::Theme::Dark);
        ctx.style_mut_of(egui::Theme::Dark, |style| {
            style.spacing.item_spacing = egui::vec2(12.0, 10.0);
            style.spacing.button_padding = egui::vec2(12.0, 6.0);
            style.spacing.interact_size.y = 28.0;
            style
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
            let v = &mut style.visuals;
            v.panel_fill = BG;
            v.window_fill = SURFACE;
            v.faint_bg_color = RAIL;
            v.extreme_bg_color = FIELD;
            v.override_text_color = Some(TEXT);
            v.selection.bg_fill = ACTIVE_NAV;
            v.selection.stroke = egui::Stroke::new(1.0_f32, ACCENT);
            v.widgets.noninteractive.fg_stroke.color = MUTED;
            v.widgets.inactive.bg_fill = FIELD;
            v.widgets.inactive.weak_bg_fill = SURFACE;
            v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
            v.widgets.hovered.bg_fill = ACTIVE_NAV;
            v.widgets.hovered.weak_bg_fill = ACTIVE_NAV;
            v.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
            for widget in [
                &mut v.widgets.inactive,
                &mut v.widgets.hovered,
                &mut v.widgets.active,
                &mut v.widgets.open,
            ] {
                widget.corner_radius = egui::CornerRadius::same(8);
            }
        });
        ctx.style_mut_of(egui::Theme::Light, |style| {
            style.spacing.item_spacing = egui::vec2(12.0, 10.0);
            style.spacing.button_padding = egui::vec2(12.0, 6.0);
            style.spacing.interact_size.y = 28.0;
            style
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(15.0));
        });
        Self {
            state,
            tx,
            page: Page::Connection,
            input: String::new(),
            reveal: false,
            awaiting_import: false,
            sort: Sort::Name,
            details: None,
            notice: None,
            rules: features::Rules::default(),
            chrome_setup: Default::default(),
        }
    }

    fn navigation(&mut self, ctx: &egui::Context, state: &State) {
        let lang = state.config.settings.language;
        let old = self.page;
        egui::TopBottomPanel::top("navigation")
            .frame(
                egui::Frame::new()
                    .fill(tone(ctx, RAIL))
                    .inner_margin(egui::Margin::symmetric(14, 9)),
            )
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    if ui.available_width() > 560. {
                        ui.label(
                            RichText::new("VLESS")
                                .size(18.)
                                .strong()
                                .color(tone(ctx, ACCENT)),
                        );
                        ui.add_space(13.);
                    }
                    for page in [Page::Connection, Page::Servers, Page::Subscriptions] {
                        ui.selectable_value(&mut self.page, page, page.label(lang));
                    }
                    let more = [
                        Page::Settings,
                        Page::Journal,
                        Page::Sites,
                        Page::Applications,
                    ];
                    let label = if more.contains(&self.page) {
                        self.page.label(lang)
                    } else {
                        tr(ctx, "Ещё")
                    };
                    ui.menu_button(label, |ui| {
                        for page in more {
                            if ui
                                .selectable_value(&mut self.page, page, page.label(lang))
                                .clicked()
                            {
                                ui.close_menu();
                            }
                        }
                    });
                });
            });
        if old != self.page {
            self.notice = None;
        }
    }

    fn subscriptions(&mut self, ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) {
        page_title(
            ui,
            "Подписки",
            "Вставьте ссылку на подписку и нажмите «Импортировать».",
        );
        let busy = s.importing || self.awaiting_import;
        card(ui, SURFACE, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(tr(ui.ctx(), "Ключ подписки"))
                        .size(18.0)
                        .strong(),
                );
                ui.checkbox(&mut self.reveal, tr(ui.ctx(), "Показать ключ"));
            });
            let edit = ui.add(
                egui::TextEdit::multiline(&mut self.input)
                    .password(!self.reveal)
                    .interactive(!busy)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .hint_text(tr(ui.ctx(), "Вставьте ссылку или содержимое подписки")),
            );
            ui.horizontal_wrapped(|ui| {
                if !self.input.trim().is_empty()
                    && self.input.trim().lines().count() == 1
                    && !self.input.trim().starts_with("https://")
                    && ui
                        .add_enabled(
                            !busy && !s.desired && s.proxy_ready,
                            egui::Button::new(tr(ui.ctx(), "Импортировать и подключить")),
                        )
                        .clicked()
                {
                    match crate::subscription::one_profile(&self.input) {
                        Ok(profile) => {
                            crate::subscription::select_local_profile(&mut s.config, profile);
                            s.import_feedback = None;
                            self.input.zeroize();
                            self.reveal = false;
                            if let Some(mut history) = egui::TextEdit::load_state(ui.ctx(), edit.id)
                            {
                                history.clear_undoer();
                                history.store(ui.ctx(), edit.id);
                            }
                            self.page = Page::Connection;
                            cmds.extend([Command::Save, Command::Connect]);
                        }
                        Err(error) => {
                            s.import_feedback = Some(ImportFeedback::Failure(error.to_string()))
                        }
                    }
                }
                if ui
                    .add_enabled(
                        !busy && !self.input.trim().is_empty(),
                        action(ui, "Импортировать"),
                    )
                    .clicked()
                {
                    s.import_feedback = None;
                    self.awaiting_import = true;
                    if let Some(mut history) = egui::TextEdit::load_state(ui.ctx(), edit.id) {
                        history.clear_undoer();
                        history.store(ui.ctx(), edit.id);
                    }
                    cmds.push(Command::Import(self.input.clone()));
                }
                if busy || self.awaiting_import {
                    ui.spinner();
                    muted(ui, "Загрузка и проверка…");
                }
            });
            match &s.import_feedback {
                Some(ImportFeedback::Success { count, unavailable }) => {
                    let total = count + unavailable;
                    let text = format!("Получено профилей: {total}. Можно выбрать: {count}");
                    ui.colored_label(if *unavailable > 0 { WARN } else { GOOD }, text);
                    if ui.button(tr(ui.ctx(), "Открыть серверы")).clicked() {
                        self.page = Page::Servers;
                    }
                }
                Some(ImportFeedback::Failure(message)) => {
                    ui.colored_label(tone(ui.ctx(), ERROR), message);
                }
                None => {}
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(tr(ui.ctx(), "Сохранённые подписки"))
                    .size(18.0)
                    .strong(),
            );
            if ui
                .add_enabled(
                    !busy && !s.config.subscriptions.is_empty(),
                    egui::Button::new(tr(ui.ctx(), "Обновить все")),
                )
                .clicked()
            {
                cmds.push(Command::UpdateSubscriptions(None));
            }
        });
        if s.config.subscriptions.is_empty() {
            muted(
                ui,
                "Здесь появятся подписки после успешного импорта по HTTPS.",
            );
        }
        for sub in &mut s.config.subscriptions {
            ui.push_id(sub.id, |ui| {
                card(ui, SURFACE, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add(egui::TextEdit::singleline(&mut sub.name).desired_width(220.0))
                            .lost_focus()
                        {
                            cmds.push(Command::Save);
                        }
                        let updated = (sub.last_success > 0).then_some(sub.last_success);
                        muted(ui, format!("Обновлено {}", age(updated)));
                        if ui
                            .add_enabled(
                                !busy,
                                egui::Button::new(tr(ui.ctx(), "Обновить подписку")),
                            )
                            .clicked()
                        {
                            cmds.push(Command::UpdateSubscriptions(Some(sub.id)));
                        }
                    });
                });
            });
        }
        if !self.awaiting_import {
            refresh_feedback(ui, s);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.render(ctx);
    }
}

impl App {
    fn render(&mut self, ctx: &egui::Context) {
        let shared = self.state.clone();
        let mut s = shared.lock().unwrap();
        let repaint = if s.desired || s.importing || s.probing {
            300
        } else {
            1000
        };
        ctx.request_repaint_after(std::time::Duration::from_millis(repaint));
        ctx.set_theme(match s.config.settings.theme {
            Theme::Light => egui::ThemePreference::Light,
            Theme::Dark => egui::ThemePreference::Dark,
            Theme::System => egui::ThemePreference::System,
        });
        ctx.data_mut(|data| {
            data.insert_temp(egui::Id::new("language"), s.config.settings.language)
        });
        if self.awaiting_import {
            match &s.import_feedback {
                Some(ImportFeedback::Success { count, .. }) => {
                    self.input.zeroize();
                    self.reveal = false;
                    self.awaiting_import = false;
                    if self.page == Page::Subscriptions {
                        self.page = if *count > 0 {
                            Page::Connection
                        } else {
                            Page::Servers
                        };
                    }
                }
                Some(ImportFeedback::Failure(_)) => self.awaiting_import = false,
                None => {}
            }
        }

        let mut cmds = vec![];
        self.chrome_setup.observe(&mut s, &mut cmds);
        self.navigation(ctx, &s);
        traffic_bar(ctx, &s.traffic, s.config.settings.language);
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(tone(ctx, BG))
                    .inner_margin(egui::Margin::symmetric(24, 20)),
            )
            .show(ctx, |ui| {
                if s.updates.ready.is_some()
                    && self.page != Page::Settings
                    && ui
                        .link(tr(ui.ctx(), "Обновление скачано · открыть настройки"))
                        .clicked()
                {
                    self.page = Page::Settings;
                }
                if let Some(notice) = self.notice {
                    ui.colored_label(tone(ui.ctx(), WARN), notice);
                }
                egui::ScrollArea::vertical()
                    .id_salt(self.page.label(s.config.settings.language))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.page {
                        Page::Connection => {
                            if let Some(page) = connection(ui, &mut s, &mut cmds) {
                                self.page = page;
                            }
                        }
                        Page::Servers => {
                            if servers(ui, &mut s, &mut cmds, &mut self.sort, &mut self.details) {
                                self.page = Page::Subscriptions;
                            }
                        }
                        Page::Applications => features::applications(ui, &mut s, &mut cmds),
                        Page::Sites => self.rules.show(ui, &mut s, &mut cmds),
                        Page::Subscriptions => self.subscriptions(ui, &mut s, &mut cmds),
                        Page::Settings => {
                            if settings(ui, &mut s, &mut cmds, &mut self.chrome_setup) {
                                self.page = Page::Connection;
                            }
                        }
                        Page::Journal => {
                            features::diagnostics(ui, &s, &mut cmds);
                            journal(ui, &s);
                        }
                    });
            });
        drop(s);

        for cmd in cmds {
            let is_import = matches!(&cmd, Command::Import(_));
            if self.tx.try_send(cmd).is_err() {
                self.notice = Some("Команда не принята. Попробуйте ещё раз.");
                if is_import {
                    self.awaiting_import = false;
                }
            } else {
                self.notice = None;
            }
        }
    }
}

fn card<T>(ui: &mut egui::Ui, fill: Color32, render: impl FnOnce(&mut egui::Ui) -> T) -> T {
    egui::Frame::new()
        .fill(tone(ui.ctx(), fill))
        .inner_margin(egui::Margin::same(16))
        .corner_radius(egui::CornerRadius::same(14))
        .stroke(egui::Stroke::new(1.0_f32, tone(ui.ctx(), BORDER)))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            render(ui)
        })
        .inner
}

fn action<'a>(ui: &egui::Ui, label: &'a str) -> egui::Button<'a> {
    egui::Button::new(
        RichText::new(tr(ui.ctx(), label))
            .size(15.0)
            .strong()
            .color(tone(ui.ctx(), BG)),
    )
    .fill(tone(ui.ctx(), ACCENT))
    .min_size(egui::vec2(144.0, 40.0))
}

fn muted(ui: &mut egui::Ui, content: impl Into<String>) {
    let text = content.into();
    ui.label(
        RichText::new(tr(ui.ctx(), &text))
            .color(tone(ui.ctx(), MUTED))
            .size(13.0),
    );
}

fn page_title(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.label(RichText::new(tr(ui.ctx(), title)).size(28.0).strong());
    muted(ui, subtitle);
    ui.add_space(10.0);
}

fn shield(ui: &mut egui::Ui, color: Color32, connected: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(82., 82.), egui::Sense::hover());
    let p = ui.painter();
    let center = rect.center();
    let point = |x, y| center + egui::vec2(x, y);
    let color = tone(ui.ctx(), color);
    p.circle_filled(center, 40., color.gamma_multiply(0.08));
    p.circle_stroke(
        center,
        39.,
        egui::Stroke::new(1.0_f32, color.gamma_multiply(0.24)),
    );
    let outline = vec![
        point(0., -23.),
        point(19., -16.),
        point(18., 2.),
        point(15., 10.),
        point(9., 17.),
        point(0., 23.),
        point(-9., 17.),
        point(-15., 10.),
        point(-18., 2.),
        point(-19., -16.),
    ];
    p.add(egui::Shape::convex_polygon(
        outline,
        color.gamma_multiply(0.12),
        egui::Stroke::new(2.0_f32, color),
    ));
    let stroke = egui::Stroke::new(2.6_f32, color);
    if connected {
        p.add(egui::Shape::line(
            vec![point(-9., -1.), point(-2., 6.), point(10., -7.)],
            stroke,
        ));
    } else {
        p.circle_filled(point(0., -4.), 3.8, color);
        p.line_segment([point(0., -2.), point(0., 6.)], stroke);
    }
}

fn ms(value: Option<f64>) -> String {
    value.map_or("—".into(), |v| format!("{v:.0} мс"))
}

fn traffic_bar(ctx: &egui::Context, rates: &crate::traffic::Rates, language: Language) {
    egui::TopBottomPanel::bottom("traffic")
        .frame(
            egui::Frame::new()
                .fill(tone(ctx, SURFACE))
                .inner_margin(egui::Margin::symmetric(12, 6)),
        )
        .show(ctx, |ui| {
            let layout = egui::Layout::right_to_left(egui::Align::Center).with_main_wrap(true);
            ui.with_layout(layout, |ui| {
                let down = format_rate(rates.vpn.download, language);
                let up = format_rate(rates.vpn.upload, language);
                ui.label(
                    RichText::new(format!(
                        "{}  {} {down}  {} {up}",
                        tr(ctx, "Через VPN"),
                        tr(ctx, "Приём"),
                        tr(ctx, "Отдача"),
                    ))
                    .size(12.0),
                )
                .on_hover_text(tr(ctx, "Трафик приложений через локальный прокси"));
            });
        });
}

fn format_rate(rate: f64, language: Language) -> String {
    let units = match language {
        Language::Russian => ["Б/с", "КиБ/с", "МиБ/с", "ГиБ/с"],
        Language::English => ["B/s", "KiB/s", "MiB/s", "GiB/s"],
    };
    let mut value = rate;
    for (index, unit) in units.into_iter().enumerate() {
        if value < 1024.0 || index == units.len() - 1 {
            let precision = usize::from(index > 0);
            return format!("{value:.precision$} {unit}");
        }
        value /= 1024.0;
    }
    unreachable!()
}

fn age(timestamp: Option<u64>) -> String {
    let Some(elapsed) = timestamp.map(|t| model::now().saturating_sub(t)) else {
        return "—".into();
    };
    match elapsed {
        0..=59 => format!("{elapsed} с назад"),
        60..=3599 => format!("{} мин назад", elapsed / 60),
        3600..=86399 => format!("{} ч назад", elapsed / 3600),
        _ => format!("{} дн. назад", elapsed / 86400),
    }
}

fn setup_action(s: &State) -> Option<(Page, &'static str)> {
    if s.config.servers.is_empty() {
        return Some((Page::Subscriptions, "Добавить сервер"));
    }
    let primary = s
        .config
        .visible_servers()
        .find(|v| Some(v.id) == s.config.primary);
    if s.config.visible_servers().next().is_none() {
        return Some((Page::Settings, "Открыть настройки"));
    }
    match s.config.mode {
        Mode::Manual if primary.is_none() => Some((Page::Servers, "Выбрать сервер")),
        Mode::Automatic if !s.config.visible_servers().any(|v| v.auto) => {
            Some((Page::Servers, "Выбрать серверы для авто"))
        }
        Mode::Backup if primary.is_none_or(|v| !v.auto) => {
            Some((Page::Servers, "Выбрать основной сервер"))
        }
        _ => None,
    }
}

fn connection(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) -> Option<Page> {
    let width = ui.available_width().min(480.0);
    let compact = ui.ctx().screen_rect().height() < 540.0;
    let mut destination = None;
    ui.vertical_centered(|ui| {
        ui.add_space(if compact {
            0.0
        } else {
            ((ui.ctx().screen_rect().height() - 510.) * 0.35).clamp(10., 110.)
        });
        ui.allocate_ui_with_layout(
            egui::vec2(width, 0.),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                ui.set_width(width);
                let connected = connection_status(ui, s, compact);
                destination = connection_controls(ui, s, cmds, connected);
                if let Some(page) = connection_details(ui, s, cmds) {
                    destination = Some(page);
                }
            },
        );
    });
    destination
}

fn connection_status(ui: &mut egui::Ui, s: &State, compact: bool) -> bool {
    let confirmed = s
        .current
        .and_then(|id| s.quality.get(&id))
        .and_then(|q| q.current_ms);
    let checking = s.status == "Проверка соединения браузера…";
    let connected = s.desired && confirmed.is_some() && !checking;
    let awaiting_extension =
        connected && s.config.settings.main_chrome && s.extension_status() != Some(true);
    let (status, color) = if awaiting_extension {
        ("Прокси Chrome не подтверждён", WARN)
    } else if connected {
        ("VPN подключён", GOOD)
    } else if s.desired {
        (s.status.as_str(), WARN)
    } else if s.status.starts_with("Отключено") || s.status == "Ядро выбрано" {
        ("VPN выключен", MUTED)
    } else {
        (s.status.as_str(), ERROR)
    };
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = 5.;
        if !compact {
            shield(
                ui,
                if connected && !awaiting_extension {
                    GOOD
                } else if s.desired {
                    WARN
                } else {
                    ACCENT
                },
                connected,
            );
        }
        ui.label(
            RichText::new(tr(ui.ctx(), status))
                .size(if status.chars().count() > 26 {
                    18.
                } else {
                    25.
                })
                .strong()
                .color(tone(ui.ctx(), if color == MUTED { TEXT } else { color })),
        );
        if connected {
            let elapsed = model::now().saturating_sub(s.last_switch.unwrap_or_else(model::now));
            muted(
                ui,
                format!(
                    "{}   ·   {:02}:{:02}:{:02}",
                    ms(confirmed),
                    elapsed / 3600,
                    elapsed / 60 % 60,
                    elapsed % 60
                ),
            );
        } else if !s.desired && s.config.settings.main_chrome {
            muted(ui, "Основной Chrome · через расширение");
        } else if !s.desired {
            muted(
                ui,
                format!(
                    "{} {}",
                    tr(ui.ctx(), "Только в отдельном окне"),
                    s.config.settings.browser.label()
                ),
            );
        } else {
            ui.spinner();
        }
    });
    ui.add_space(if compact { 0. } else { 10. });
    connected
}

fn connection_controls(
    ui: &mut egui::Ui,
    s: &mut State,
    cmds: &mut Vec<Command>,
    connected: bool,
) -> Option<Page> {
    let mut destination = None;
    card(ui, SURFACE, |ui| {
        if s.config.servers.is_empty() && !s.desired {
            muted(
                ui,
                "Добавьте подписку или ссылку на сервер, чтобы подключиться.",
            );
            if ui
                .add_sized([ui.available_width(), 44.], action(ui, "Добавить подписку"))
                .clicked()
            {
                destination = Some(Page::Subscriptions);
            }
            return;
        }
        if !s.desired && s.config.visible_servers().next().is_none() {
            muted(ui, "Все серверы скрыты фильтром LTE.");
            if ui
                .add_sized([ui.available_width(), 44.], action(ui, "Открыть настройки"))
                .clicked()
            {
                destination = Some(Page::Settings);
            }
            return;
        }
        if !s.desired {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                let w = (ui.available_width() - 8.) / 3.;
                for (mode, label) in [
                    (Mode::Manual, "Вручную"),
                    (Mode::Automatic, "Авто"),
                    (Mode::Backup, "Резерв"),
                ] {
                    let active = s.config.mode == mode;
                    let button = egui::Button::new(
                        RichText::new(tr(ui.ctx(), label))
                            .size(14.)
                            .color(tone(ui.ctx(), if active { TEXT } else { MUTED })),
                    )
                    .fill(tone(ui.ctx(), if active { ACTIVE_NAV } else { SURFACE }))
                    .stroke(egui::Stroke::NONE);
                    if ui
                        .add_sized([w, 33.], button)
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
        if s.desired {
            if let Some(server) = s.config.visible_servers().find(|p| Some(p.id) == s.current) {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(server.label()).strong().size(19.));
                    muted(ui, s.config.mode.label());
                });
            }
            if connected && s.config.settings.main_chrome {
                match s.extension_status() {
                    Some(true) => muted(ui, "Расширение Chrome управляет прокси."),
                    Some(false) => muted(
                        ui,
                        "Проверьте режим в расширении Chrome и настройки других прокси.",
                    ),
                    None => {
                        muted(ui, "Откройте основной Chrome. Если расширение уже установлено, оно подключится само.");
                        if ui.link(tr(ui.ctx(), "Настроить Chrome")).clicked() {
                            destination = Some(Page::Settings);
                        }
                    }
                }
            } else if connected {
                let label = format!(
                    "{} {}",
                    tr(ui.ctx(), "Открыть"),
                    s.config.settings.browser.label()
                );
                if ui
                    .add_sized([ui.available_width(), 44.], action(ui, &label))
                    .clicked()
                {
                    cmds.push(Command::Chrome);
                }
            }
            let label = if s.current.is_some() {
                "Отключить"
            } else {
                "Отменить"
            };
            if ui
                .add_sized(
                    [ui.available_width(), 38.],
                    egui::Button::new(tr(ui.ctx(), label)),
                )
                .clicked()
            {
                cmds.push(Command::Disconnect);
            }
        } else {
            if s.config.mode == Mode::Automatic {
                let total = s.config.visible_servers().count();
                let count = s.config.visible_servers().filter(|v| v.auto).count();
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "{} {count} / {}",
                        tr(ui.ctx(), "Разрешено серверов"),
                        total
                    ));
                    if count < total && ui.button(tr(ui.ctx(), "Разрешить все для авто")).clicked()
                    {
                        for v in &mut s.config.servers {
                            if s.config.settings.shows(v) {
                                v.auto = true;
                            }
                        }
                        cmds.push(Command::Save);
                    }
                });
            } else {
                if s.config.mode == Mode::Backup {
                    muted(
                        ui,
                        "Переключение только при отказе. Отметьте основной сервер и резервные.",
                    );
                }
                let primary = s
                    .config
                    .visible_servers()
                    .find(|v| Some(v.id) == s.config.primary);
                let selected = primary
                    .map_or(tr(ui.ctx(), "Выбрать сервер"), |v| v.label())
                    .to_owned();
                let width = ui.available_width();
                ui.scope(|ui| {
                    ui.spacing_mut().interact_size.y = 38.;
                    egui::ComboBox::from_id_salt("home-server")
                        .width(width)
                        .truncate()
                        .selected_text(RichText::new(selected).size(16.))
                        .show_ui(ui, |ui| {
                            ui.set_max_width(width);
                            ui.spacing_mut().interact_size.y = 28.;
                            for server in s
                                .config
                                .servers
                                .iter()
                                .filter(|v| s.config.settings.shows(v))
                            {
                                if s.config.mode == Mode::Backup && !server.auto {
                                    continue;
                                }
                                let mut label = server.label().to_owned();
                                if let Some(latency) =
                                    s.quality.get(&server.id).and_then(|q| q.current_ms)
                                {
                                    label.push_str(&format!("   ·   {}", ms(Some(latency))));
                                }
                                if ui
                                    .selectable_value(&mut s.config.primary, Some(server.id), label)
                                    .changed()
                                {
                                    cmds.push(Command::Save);
                                }
                            }
                        });
                });
            }
            let width = ui.available_width();
            if let Some((page, label)) = setup_action(s) {
                if ui.add_sized([width, 44.], action(ui, label)).clicked() {
                    destination = Some(page);
                }
            } else {
                let label = if s.config.settings.main_chrome {
                    "Подключить".to_owned()
                } else {
                    format!(
                        "{} {}",
                        tr(ui.ctx(), "Подключить и открыть"),
                        s.config.settings.browser.label()
                    )
                };
                if ui
                    .add_enabled_ui(s.proxy_ready, |ui| {
                        ui.add_sized([width, 44.], action(ui, &label))
                    })
                    .inner
                    .clicked()
                {
                    cmds.push(if s.config.settings.main_chrome {
                        Command::Connect
                    } else {
                        Command::ConnectBrowser
                    });
                }
            }
        }
    });

    destination
}

fn connection_details(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) -> Option<Page> {
    let mut destination = None;
    let selected_id = s.current.or(if s.config.mode == Mode::Automatic {
        None
    } else {
        s.config.primary
    });
    let selected = s
        .config
        .visible_servers()
        .find(|v| Some(v.id) == selected_id);
    let subscription = selected.and_then(|server| server.source);
    if s.config.servers.is_empty() && s.proxy_ready && s.config.subscriptions.is_empty() {
        return None;
    }
    let id = ui.make_persistent_id("connection-details");
    let mut details =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false);
    ui.horizontal(|ui| {
        if !s.config.subscriptions.is_empty() {
            let label = if subscription.is_none() && s.config.subscriptions.len() > 1 {
                "Обновить подписки"
            } else {
                "Обновить подписку"
            };
            if s.importing {
                ui.spinner();
            } else if ui.button(tr(ui.ctx(), label)).clicked() {
                cmds.push(Command::UpdateSubscriptions(subscription));
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = if details.is_open() {
                "Скрыть подробности"
            } else {
                "Подробности"
            };
            if ui.button(tr(ui.ctx(), label)).clicked() {
                details.toggle(ui);
            }
        });
    });
    if let Some(result) = s.refresh_feedback.as_ref().filter(|_| !s.importing) {
        if result.updated > 0 {
            muted(
                ui,
                format!("{} {}", tr(ui.ctx(), "Загружено серверов"), result.profiles),
            );
        }
        if !result.errors.is_empty()
            && ui
                .link(tr(ui.ctx(), "Не удалось обновить подписку"))
                .clicked()
        {
            destination = Some(Page::Subscriptions);
        }
    }
    details.show_body_unindented(ui, |ui| {
        if let Some(page) = technical_details(ui, s, cmds, selected_id) {
            destination = Some(page);
        }
    });
    destination
}

fn technical_details(
    ui: &mut egui::Ui,
    s: &mut State,
    cmds: &mut Vec<Command>,
    selected_id: Option<uuid::Uuid>,
) -> Option<Page> {
    if s.desired {
        ui.horizontal_wrapped(|ui| {
            for mode in [Mode::Manual, Mode::Automatic, Mode::Backup] {
                if ui
                    .selectable_value(&mut s.config.mode, mode, tr(ui.ctx(), mode.label()))
                    .changed()
                {
                    cmds.push(Command::Save);
                }
            }
        });
    }
    let selected = s
        .config
        .visible_servers()
        .find(|v| Some(v.id) == selected_id);
    if let Some(error) = selected_id
        .and_then(|id| s.quality.get(&id))
        .and_then(|q| q.last_error.as_deref())
        .filter(|_| s.current.is_some() || !s.desired)
    {
        ui.colored_label(tone(ui.ctx(), WARN), crate::health::short_reason(error));
        ui.label(error);
        if !s.desired
            && s.config.mode == Mode::Manual
            && s.cores[0]
            && s.config.settings.core != crate::protocol::CoreChoice::SingBoxDoh
            && selected.is_some_and(|p| {
                p.host.parse::<std::net::IpAddr>().is_err()
                    && crate::protocol::CoreKind::SingBox.supports(p).is_ok()
            })
        {
            muted(ui, "Можно сменить DNS в настройках sing-box. Сервис doh.pub будет получать имена VPN-серверов по HTTPS.");
            if ui
                .button(tr(ui.ctx(), "Выбрать DNS doh.pub и повторить"))
                .clicked()
            {
                s.config.settings.core = crate::protocol::CoreChoice::SingBoxDoh;
                cmds.extend([Command::Save, Command::ConnectBrowser]);
            }
        }
        if ui
            .link(tr(ui.ctx(), "Настроить адрес HTTPS-проверки"))
            .clicked()
        {
            return Some(Page::Settings);
        }
    }
    ui.horizontal_wrapped(|ui| {
        muted(
            ui,
            format!(
                "Ядро {}",
                s.core
                    .map_or(s.config.settings.core.label(), |core| core.label())
            ),
        );
        muted(
            ui,
            format!(
                "Внешний IP {}",
                s.public_ip.map_or_else(|| "—".into(), |ip| ip.to_string())
            ),
        );
        if ui
            .add_enabled(
                s.current.is_some() && !s.checking_ip,
                egui::Button::new(tr(ui.ctx(), "Проверить IP")),
            )
            .clicked()
        {
            cmds.push(Command::CheckIp);
        }
        if s.checking_ip {
            ui.spinner();
        }
    });
    if let Some(ports) = s.active_ports {
        ui.collapsing(
            tr(ui.ctx(), "Ручное подключение приложения"),
            |ui| {
                ui.monospace(format!(
                    "SOCKS5  127.0.0.1:{}\nHTTP    127.0.0.1:{}",
                    ports.socks, ports.http
                ));
                if !s.desired
                    && !s.config.settings.main_chrome
                    && !s.config.settings.launch_chrome
                    && setup_action(s).is_none()
                    && ui
                        .add_enabled(
                            s.proxy_ready,
                            egui::Button::new(tr(ui.ctx(), "Подключить без браузера")),
                        )
                        .clicked()
                {
                    cmds.push(Command::Connect);
                }
            },
        );
    }

    None
}

fn latency(quality: Option<&Quality>) -> f64 {
    quality.and_then(|q| q.ewma_ms).unwrap_or(f64::INFINITY)
}

fn score(quality: Option<&Quality>) -> f64 {
    quality.map_or(f64::INFINITY, Quality::score)
}

struct ServerColumns {
    primary: egui::Rect,
    name: egui::Rect,
    status: egui::Rect,
    auto: egui::Rect,
}

impl ServerColumns {
    fn new(row: egui::Rect) -> Self {
        let cell = |left, right| {
            egui::Rect::from_min_max(egui::pos2(left, row.top()), egui::pos2(right, row.bottom()))
        };
        let end = row.right() - 10.0;
        let status = end - if row.width() < 490.0 { 125.0 } else { 165.0 };
        Self {
            primary: cell(row.left() + 6.0, row.left() + 32.0),
            name: cell(row.left() + 38.0, status - 8.0),
            status: cell(status, end - 38.0),
            auto: cell(end - 29.0, end),
        }
    }
}

fn row_label(ui: &mut egui::Ui, rect: egui::Rect, text: RichText) -> egui::Response {
    let mut cell = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    cell.set_clip_rect(rect.intersect(ui.clip_rect()));
    cell.add(
        egui::Label::new(text)
            .truncate()
            .sense(egui::Sense::click()),
    )
}

fn refresh_feedback(ui: &mut egui::Ui, state: &State) {
    if state.importing {
        ui.horizontal(|ui| {
            ui.spinner();
            muted(ui, "Загружаем серверы из подписки…");
        });
    } else if let Some(result) = &state.refresh_feedback {
        if result.updated > 0 {
            ui.colored_label(
                tone(ui.ctx(), if result.unavailable == 0 { GOOD } else { WARN }),
                format!(
                    "{} {} · {} {} · {} {}",
                    tr(ui.ctx(), "Обновлено подписок"),
                    result.updated,
                    tr(ui.ctx(), "загружено профилей"),
                    result.profiles,
                    tr(ui.ctx(), "несовместимых"),
                    result.unavailable
                ),
            );
        }
        for error in &result.errors {
            ui.colored_label(tone(ui.ctx(), ERROR), error);
        }
    }
}

fn servers(
    ui: &mut egui::Ui,
    s: &mut State,
    cmds: &mut Vec<Command>,
    sort: &mut Sort,
    details: &mut Option<uuid::Uuid>,
) -> bool {
    ui.set_max_width(ui.available_width().min(860.0));
    let mut ids = s
        .config
        .servers
        .iter()
        .enumerate()
        .filter_map(|(i, server)| s.config.settings.shows(server).then_some(i))
        .collect::<Vec<_>>();
    let total = ids.len();
    let unavailable = s.config.visible_unavailable().count();
    let profile_count = total + unavailable;
    let opted_in = s
        .config
        .visible_servers()
        .filter(|server| server.auto)
        .count();
    page_title(
        ui,
        "Серверы",
        &format!("Всего: {profile_count}   ·   В автопереключении: {opted_in}"),
    );
    let mut open_subscriptions = false;
    let refresh_label = match s.config.subscriptions.len() {
        0 => "Добавить подписку",
        1 => "Обновить подписку",
        _ => "Обновить подписки",
    };
    ui.horizontal_wrapped(|ui| {
        if ui
            .add_enabled(!s.importing, egui::Button::new(tr(ui.ctx(), refresh_label)))
            .clicked()
        {
            if s.config.subscriptions.is_empty() {
                open_subscriptions = true;
            } else {
                cmds.push(Command::UpdateSubscriptions(None));
            }
        }
        egui::ComboBox::from_id_salt("server-sort")
            .selected_text(tr(ui.ctx(), sort.label()))
            .show_ui(ui, |ui| {
                for item in [Sort::Name, Sort::Latency, Sort::Stability] {
                    ui.selectable_value(sort, item, tr(ui.ctx(), item.label()));
                }
            });
        if ui
            .add_enabled(
                total > 0 && !s.probing,
                egui::Button::new(tr(ui.ctx(), "Проверить все")),
            )
            .clicked()
        {
            cmds.push(Command::CheckAll);
        }
        if s.probing {
            ui.spinner();
            muted(ui, format!("Осталось: {}", s.pending_checks.len()));
        }
    });
    if total > 0 && s.config.mode == Mode::Automatic {
        muted(ui, "Отметьте нужные серверы в столбце «Авто».");
    }
    if total > 0 && s.config.mode == Mode::Manual && !s.desired {
        muted(
            ui,
            "Дважды нажмите на название сервера, чтобы подключиться.",
        );
    }
    refresh_feedback(ui, s);
    if s.config.subscriptions.is_empty() {
        muted(
            ui,
            "Для обновления списка сохраните HTTPS-ссылку на подписку.",
        );
    }
    if profile_count == 0
        && (!s.config.servers.is_empty() || !s.config.unavailable_profiles.is_empty())
    {
        muted(ui, "Все серверы скрыты фильтром LTE.");
        return open_subscriptions;
    }
    if profile_count == 0 {
        return card(ui, SURFACE, |ui| {
            muted(ui, "Список пуст.");
            ui.add(action(ui, "Добавить сервер")).clicked()
        }) || open_subscriptions;
    }
    ids.sort_by(|a, b| {
        let a = &s.config.servers[*a];
        let b = &s.config.servers[*b];
        let qa = s.quality.get(&a.id);
        let qb = s.quality.get(&b.id);
        match *sort {
            Sort::Name => a.label().cmp(b.label()),
            Sort::Latency => latency(qa).total_cmp(&latency(qb)),
            Sort::Stability => score(qa).total_cmp(&score(qb)),
        }
    });
    ui.add_space(5.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let width = ui.available_width();
    let compact = width < 490.0;
    let (header, _) = ui.allocate_exact_size(egui::vec2(width, 27.0), egui::Sense::hover());
    let columns = ServerColumns::new(header);
    ui.painter().rect_filled(header, 4.0, tone(ui.ctx(), HERO));
    for (x, label) in [
        (columns.name.left(), "Сервер"),
        (columns.status.left(), "Проверка"),
        (columns.auto.left(), "Авто"),
    ] {
        ui.painter().text(
            egui::pos2(x, header.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::proportional(12.0),
            tone(ui.ctx(), MUTED),
        );
    }
    let unchecked = Quality::default();
    let mut remove = None;
    for (position, index) in ids.into_iter().enumerate() {
        let server = &mut s.config.servers[index];
        let q = s.quality.get(&server.id).unwrap_or(&unchecked);
        let active = s.current == Some(server.id);
        let color = match q.current_ms {
            Some(ms) if ms > s.config.settings.max_ping_ms as f64 => WARN,
            Some(_) => GOOD,
            None if q.last_check.is_some() => ERROR,
            None => MUTED,
        };
        let pending = s.pending_checks.contains(&server.id);
        let (result, color) = if pending {
            ("В очереди…".into(), MUTED)
        } else if let Some(value) = q.current_ms {
            (ms(Some(value)), color)
        } else if let Some(reason) = &q.last_error {
            (crate::health::short_reason(reason).into(), color)
        } else {
            ("—".into(), MUTED)
        };
        ui.push_id(server.id, |ui| {
            let (row, _) = ui.allocate_exact_size(
                egui::vec2(width, if compact { 28.0 } else { 30.0 }),
                egui::Sense::hover(),
            );
            let cols = ServerColumns::new(row);
            let primary = s.config.primary == Some(server.id);
            let hovered = ui.rect_contains_pointer(row);
            let fill = if primary || hovered {
                ACTIVE_NAV
            } else if position % 2 == 0 {
                SURFACE
            } else {
                RAIL
            };
            ui.painter().rect_filled(row, 0.0, tone(ui.ctx(), fill));
            if primary {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(row.min, egui::vec2(3.0, row.height())),
                    0.0,
                    tone(ui.ctx(), ACCENT),
                );
            }
            let radio = ui.put(cols.primary, egui::RadioButton::new(primary, ""));
            if radio
                .on_hover_text(tr(ui.ctx(), "Выбрать основным"))
                .clicked()
            {
                s.config.primary = Some(server.id);
                cmds.push(Command::Save);
            }
            let label = if server.country.is_empty() {
                server.label().to_owned()
            } else {
                format!("{} · {}", server.label(), server.country)
            };
            let name = RichText::new(label).color(tone(ui.ctx(), if active { GOOD } else { TEXT }));
            let name_hit = row_label(ui, cols.name, name);
            if name_hit.double_clicked()
                && !s.desired
                && s.proxy_ready
                && s.config.mode == Mode::Manual
            {
                s.config.primary = Some(server.id);
                cmds.extend([Command::Save, Command::ConnectBrowser]);
                *details = None;
            } else if name_hit.on_hover_text(server.label()).clicked() {
                *details = (Some(server.id) != *details).then_some(server.id);
            }
            let hint = q.last_error.as_deref().unwrap_or("HTTPS через VLESS");
            if row_label(
                ui,
                cols.status,
                RichText::new(result)
                    .size(13.0)
                    .color(tone(ui.ctx(), color)),
            )
            .on_hover_text(hint)
            .clicked()
            {
                *details = (Some(server.id) != *details).then_some(server.id);
            }
            if ui
                .put(cols.auto, egui::Checkbox::without_text(&mut server.auto))
                .on_hover_text(tr(ui.ctx(), "Участвует в автопереключении"))
                .changed()
            {
                cmds.push(Command::Save);
            }
            if *details == Some(server.id) {
                card(ui, SURFACE, |ui| {
                    ui.label(format!(
                        "{}:{}  ·  {} / {} {}",
                        server.host, server.port, server.transport, server.security, server.flow
                    ));
                    if let Some(sub) = s
                        .config
                        .subscriptions
                        .iter()
                        .find(|sub| Some(sub.id) == server.source)
                    {
                        muted(ui, format!("{} «{}»", tr(ui.ctx(), "Подписка"), sub.name));
                    } else {
                        muted(ui, "Добавлен вручную");
                    }
                    if active {
                        ui.colored_label(tone(ui.ctx(), GOOD), "Текущий сервер");
                    }
                    if let Some(reason) = &q.last_error {
                        ui.colored_label(tone(ui.ctx(), WARN), reason);
                    }
                    if let Some(route) = s.config.verified.get(&server.id) {
                        if let Some(core) = route.core {
                            muted(
                                ui,
                                format!(
                                    "{} · {}",
                                    tr(ui.ctx(), "Последняя успешная проверка"),
                                    core.label()
                                ),
                            );
                        }
                        if let Some(profile) = &route.profile {
                            muted(
                                ui,
                                format!(
                                    "{} · {}",
                                    tr(ui.ctx(), "Отличия от исходного профиля"),
                                    server.connection_differences(profile).join(", ")
                                ),
                            );
                        }
                    }
                    for kind in [
                        crate::protocol::CoreKind::SingBox,
                        crate::protocol::CoreKind::Xray,
                    ] {
                        if let Err(error) = kind.supports(server) {
                            muted(ui, format!("{} · {error}", kind.label()));
                        }
                    }
                    muted(
                        ui,
                        format!(
                            "Средняя: {}   ·   EWMA: {}   ·   Ошибки: {:.0}%",
                            ms(q.mean()),
                            ms(q.ewma_ms),
                            100.0 * q.error_rate()
                        ),
                    );
                    muted(
                        ui,
                        format!("Последняя успешная проверка: {}", age(q.last_success)),
                    );
                    let cooldown = q.cooldown_until.saturating_sub(model::now());
                    if cooldown > 0 {
                        ui.colored_label(
                            tone(ui.ctx(), WARN),
                            format!("Пауза после ошибки: ещё {cooldown} с"),
                        );
                    }
                    ui.horizontal_wrapped(|ui| {
                        let name = server.custom_name.get_or_insert_with(String::new);
                        if ui
                            .add(
                                egui::TextEdit::singleline(name)
                                    .hint_text(tr(ui.ctx(), "Название сервера")),
                            )
                            .lost_focus()
                        {
                            cmds.push(Command::Save);
                        }
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut server.country)
                                    .hint_text(tr(ui.ctx(), "Страна"))
                                    .desired_width(96.0)
                                    .char_limit(30),
                            )
                            .lost_focus()
                        {
                            cmds.push(Command::Save);
                        }
                        if ui
                            .button(
                                RichText::new(tr(ui.ctx(), "Удалить")).color(tone(ui.ctx(), ERROR)),
                            )
                            .clicked()
                        {
                            remove = Some(server.id);
                        }
                    });
                });
            }
        });
    }
    if let Some(id) = remove {
        s.config.servers.retain(|server| server.id != id);
        s.config.verified.remove(&id);
        if s.config.primary == Some(id) {
            s.config.primary = None;
        }
        cmds.push(Command::Save);
    }
    unavailable_profiles(ui, s, cmds);
    open_subscriptions
}

fn unavailable_profiles(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) {
    let count = s.config.visible_unavailable().count();
    if count == 0 {
        return;
    }
    let mut remove = None;
    egui::CollapsingHeader::new(format!("Несовместимые профили ({count})"))
        .id_salt("unavailable-profiles")
        .show(ui, |ui| {
            for profile in s.config.visible_unavailable() {
                ui.push_id(profile.id, |ui| {
                    ui.collapsing(&profile.label, |ui| {
                        muted(ui, &profile.address);
                        ui.colored_label(tone(ui.ctx(), WARN), &profile.reason);
                        if ui.button(tr(ui.ctx(), "Убрать из списка")).clicked() {
                            remove = Some(profile.id);
                        }
                    });
                });
            }
        });
    if let Some(id) = remove {
        s.config
            .unavailable_profiles
            .retain(|profile| profile.id != id);
        cmds.push(Command::Save);
    }
}

fn update_controls(
    ui: &mut egui::Ui,
    c: &mut Settings,
    status: &mut crate::updates::Status,
    cmds: &mut Vec<Command>,
) {
    card(ui, SURFACE, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(tr(ui.ctx(), "Обновления клиента"))
                    .size(18.)
                    .strong(),
            );
            muted(ui, env!("CARGO_PKG_VERSION"));
        });
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(
                    &mut c.auto_updates,
                    tr(ui.ctx(), "Скачивать новые релизы с GitHub"),
                )
                .changed()
            {
                if c.auto_updates && !status.busy {
                    status.request = true;
                }
                cmds.push(Command::Save);
            }
            if ui
                .add_enabled(
                    !status.busy && !status.request,
                    egui::Button::new(tr(ui.ctx(), "Проверить сейчас")),
                )
                .clicked()
            {
                status.request = true;
            }
            if status.busy {
                ui.spinner();
            }
        });
        if !status.message.is_empty() {
            muted(ui, status.message);
        }
        if let Some(path) = &status.ready {
            if let Some(folder) = path.parent() {
                ui.label(path.display().to_string());
                if ui
                    .button(tr(ui.ctx(), "Открыть папку обновлений"))
                    .clicked()
                {
                    let root = std::env::var_os("SystemRoot").map(std::path::PathBuf::from);
                    if !root.is_some_and(|r| {
                        std::process::Command::new(r.join("explorer.exe"))
                            .arg(folder)
                            .spawn()
                            .is_ok()
                    }) {
                        status.message = "Не удалось открыть папку. Скопируйте путь к архиву.";
                    }
                }
            }
        }
    });
}

fn settings(
    ui: &mut egui::Ui,
    state: &mut State,
    cmds: &mut Vec<Command>,
    setup: &mut chrome_setup::Setup,
) -> bool {
    ui.label(RichText::new(tr(ui.ctx(), "Настройки")).size(28.).strong());
    let go_home = setup.show(ui, state, cmds);
    let c = &mut state.config.settings;
    card(ui, SURFACE, |ui| {
        if ui
            .checkbox(&mut c.hide_lte, tr(ui.ctx(), "Скрыть LTE"))
            .changed()
        {
            cmds.push(Command::Save);
        }
        muted(ui, "Убирает LTE из списков, проверок и автовыбора. Текущее подключение через LTE прервётся.");
    });
    update_controls(ui, c, &mut state.updates, cmds);
    macro_rules! number {
        ($ui:expr, $label:expr, $value:expr, $range:expr) => {{
            $ui.label(tr($ui.ctx(), $label));
            $ui.add(egui::DragValue::new($value).range($range));
            $ui.end_row();
        }};
    }
    card(ui, SURFACE, |ui| {
        use crate::protocol::CoreChoice;
        ui.label(
            RichText::new(tr(ui.ctx(), "Сетевое ядро и порты"))
                .size(18.0)
                .strong(),
        );
        egui::ComboBox::from_id_salt("core")
            .selected_text(tr(ui.ctx(), c.core.label()))
            .show_ui(ui, |ui| {
                for kind in [
                    CoreChoice::Auto,
                    CoreChoice::SingBox,
                    CoreChoice::Xray,
                    CoreChoice::SingBoxDoh,
                ] {
                    ui.selectable_value(&mut c.core, kind, tr(ui.ctx(), kind.label()));
                }
            });
        if c.core == CoreChoice::SingBoxDoh {
            muted(ui, "sing-box отправляет имена VPN-серверов в doh.pub по HTTPS. Для этих серверов Xray отключён.");
        }
        egui::Grid::new("ports").num_columns(2).show(ui, |ui| {
            number!(ui, "SOCKS5 · весь трафик", &mut c.ports.socks, 1024..=65535);
            number!(ui, "HTTP · весь трафик", &mut c.ports.http, 1024..=65535);
            number!(
                ui,
                "HTTP · выбранные сайты",
                &mut c.ports.selected,
                1024..=65535
            );
            number!(
                ui,
                "HTTP · все, кроме исключений",
                &mut c.ports.except,
                1024..=65535
            );
        });
        muted(ui, "Новые порты вступят в силу после перезапуска клиента.");
        if let Err(error) = c.ports.validate() {
            ui.colored_label(tone(ui.ctx(), ERROR), error.to_string());
        }
    });
    card(ui, SURFACE, |ui| {
        ui.label(
            RichText::new(tr(ui.ctx(), "Автопереключение"))
                .size(18.0)
                .strong(),
        );
        egui::Grid::new("selection-settings")
            .num_columns(2)
            .spacing([20.0, 10.0])
            .show(ui, |ui| {
                number!(ui, "Порог задержки, мс", &mut c.max_ping_ms, 50..=10000);
                number!(ui, "Интервал проверки, с", &mut c.interval_secs, 5..=3600);
                number!(ui, "Плохих проверок подряд", &mut c.bad_checks, 2..=10);
                number!(
                    ui,
                    "Интервал переключений, с",
                    &mut c.min_switch_secs,
                    10..=3600
                );
                number!(
                    ui,
                    "Минимальное улучшение, %",
                    &mut c.improvement_percent,
                    5..=90
                );
                number!(ui, "Пауза после ошибки, с", &mut c.cooldown_secs, 15..=3600);
            });
        muted(
            ui,
            "При потере всех серверов прокси блокирует соединения и продолжает проверки.",
        );
    });
    card(ui, SURFACE, |ui| {
        ui.label(
            RichText::new(tr(ui.ctx(), "Отдельный браузер"))
                .size(18.0)
                .strong(),
        );
        ui.add_enabled_ui(!c.main_chrome, |ui| {
            egui::ComboBox::from_id_salt("browser")
                .selected_text(tr(ui.ctx(), c.browser.label()))
                .show_ui(ui, |ui| {
                    for browser in crate::chrome::Browser::ALL {
                        if ui
                            .selectable_value(
                                &mut c.browser,
                                browser,
                                tr(ui.ctx(), browser.label()),
                            )
                            .changed()
                        {
                            c.chrome_path.clear();
                        }
                    }
                });
            ui.checkbox(
                &mut c.launch_chrome,
                tr(ui.ctx(), "Открывать отдельный профиль после подключения"),
            );
            ui.add(
                egui::TextEdit::singleline(&mut c.chrome_path)
                    .desired_width(f32::INFINITY)
                    .hint_text(tr(ui.ctx(), "Путь к EXE браузера")),
            );
        });
    });
    card(ui, SURFACE, |ui| {
        ui.label(
            RichText::new(tr(ui.ctx(), "Проверки и обновления"))
                .size(18.0)
                .strong(),
        );
        egui::Grid::new("network-settings")
            .num_columns(2)
            .spacing([20.0, 10.0])
            .show(ui, |ui| {
                number!(ui, "Параллельных проверок", &mut c.concurrency, 1..=6);
                number!(ui, "Таймаут HTTPS-пробы, с", &mut c.timeout_secs, 2..=30);
                number!(
                    ui,
                    "Обновление подписок, ч (0 — выкл.)",
                    &mut c.subscription_hours,
                    0..=168
                );
            });
        ui.checkbox(
            &mut c.allow_chrome_tls,
            tr(
                ui.ctx(),
                "При сбое дополнительно проверять отпечаток TLS Chrome",
            ),
        );
        ui.checkbox(
            &mut c.check_page,
            tr(ui.ctx(), "Проверять загрузку своего сайта"),
        );
        if c.check_page {
            muted(ui, "Конечный HTTPS-адрес страницы без перенаправлений.");
        } else {
            muted(
                ui,
                "Стандартная проверка использует Google. Запасные адреса — Cloudflare и Mozilla.",
            );
        }
        ui.add(egui::TextEdit::singleline(&mut c.probe_url).desired_width(f32::INFINITY));
        ui.label(tr(
            ui.ctx(),
            "HTTPS-адрес для проверки внешнего IP по кнопке",
        ));
        ui.add(egui::TextEdit::singleline(&mut c.ip_probe_url).desired_width(f32::INFINITY));
    });
    card(ui, SURFACE, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(ui.ctx(), "Тема"));
            for (theme, label) in [
                (Theme::Dark, "Тёмная"),
                (Theme::Light, "Светлая"),
                (Theme::System, "Системная"),
            ] {
                ui.selectable_value(&mut c.theme, theme, label);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(ui.ctx(), "Язык интерфейса"));
            ui.selectable_value(&mut c.language, Language::Russian, "Русский");
            ui.selectable_value(&mut c.language, Language::English, "English");
        });
    });
    if ui.add(action(ui, "Сохранить настройки")).clicked() {
        cmds.push(Command::Save);
    }
    go_home
}

fn journal(ui: &mut egui::Ui, s: &State) {
    page_title(ui, "Журнал", "События текущего сеанса");
    if s.events.is_empty() {
        card(ui, SURFACE, |ui| muted(ui, "Пока нет событий."));
    }
    for line in &s.events {
        let (timestamp, message) = line.split_once(" · ").unwrap_or(("", line.as_str()));
        let color = if message.contains("ошиб") || message.contains("не выполнен") {
            ERROR
        } else {
            TEXT
        };
        card(ui, SURFACE, |ui| {
            ui.horizontal_wrapped(|ui| {
                muted(ui, age(timestamp.parse().ok()));
                ui.colored_label(tone(ui.ctx(), color), message);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{model::Config, subscription::parse_link};

    #[test]
    fn row_cells_shrink_with_the_window_and_keep_names_left_aligned() {
        let ctx = egui::Context::default();
        for width in [1500.0, 440.0, 620.0] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 500.0),
                )),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (row, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width().min(860.0), 30.0),
                        egui::Sense::hover(),
                    );
                    let cols = ServerColumns::new(row);
                    let name =
                        row_label(ui, cols.name, RichText::new(tr(ui.ctx(), "SMART-Канада")));
                    assert!(name.rect.left() - row.left() <= 40.0);
                    assert!(name.rect.right() < cols.status.left());
                    assert!(cols.status.right() < cols.auto.left());
                    assert!(cols.auto.right() <= ui.clip_rect().right());
                });
            });
        }
    }

    #[test]
    fn twelve_servers_fit_without_opening_details() {
        let mut cfg = Config::default();
        for port in 4000..4012 {
            let uri = format!(
                "vless://00000000-0000-0000-0000-000000000001@example.com:{port}?security=tls"
            );
            cfg.servers.push(parse_link(&uri).unwrap());
        }
        let mut state = State::new(cfg);
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(550.0, 580.0),
            )),
            ..Default::default()
        };
        let mut height = 0.0;
        let mut sort = Sort::Name;
        let mut details = None;
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.vertical(|ui| {
                    servers(ui, &mut state, &mut Vec::new(), &mut sort, &mut details);
                    height = ui.min_size().y;
                });
            });
        });
        assert!((200.0..560.0).contains(&height), "list height {height}");
    }

    fn home_fixture(
        ctx: &egui::Context,
        mode: Mode,
        connected: bool,
    ) -> (App, mpsc::Receiver<Command>) {
        use std::sync::{Arc, Mutex};
        let mut cfg = Config {
            mode,
            ..Default::default()
        };
        let source = uuid::Uuid::new_v4();
        cfg.subscriptions.push(model::Subscription {
            id: source,
            name: "Test".into(),
            url: "https://example.test/".into(),
            last_attempt: 0,
            last_success: 0,
        });
        for name in ["DE   SMART-Германия", "NL   BRIDGE-Нидерланды"] {
            let mut profile = parse_link(
                "vless://00000000-0000-0000-0000-000000000001@example.com:443?security=tls",
            )
            .unwrap();
            profile.name = name.into();
            profile.source = Some(source);
            cfg.servers.push(profile);
        }
        let id = cfg.servers[0].id;
        cfg.primary = Some(id);
        let mut s = State::new(cfg);
        s.proxy_ready = true;
        if connected {
            s.current = Some(id);
            s.desired = true;
            s.last_switch = Some(model::now() - 66);
            s.quality
                .entry(id)
                .or_default()
                .record(Some(203.), model::now(), &s.config.settings);
        }
        let (tx, rx) = mpsc::channel(10);
        (App::with_context(ctx, Arc::new(Mutex::new(s)), tx), rx)
    }

    fn home_frame(
        app: &mut App,
        ctx: &egui::Context,
        size: egui::Vec2,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            },
            |ctx| app.render(ctx),
        )
    }

    fn text_rect(output: &egui::FullOutput, needle: &str) -> egui::Rect {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == needle => {
                    // Wrapped links include leading blank space in galley.rect.
                    Some(t.galley.mesh_bounds.translate(t.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {needle}"))
    }

    fn click(
        app: &mut App,
        ctx: &egui::Context,
        size: egui::Vec2,
        rect: egui::Rect,
    ) -> egui::FullOutput {
        let pos = rect.center();
        for pressed in [true, false] {
            let _ = home_frame(
                app,
                ctx,
                size,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        home_frame(app, ctx, size, vec![])
    }

    #[test]
    fn updates_can_be_disabled_and_requested_manually() {
        let size = egui::vec2(820., 840.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        app.page = Page::Settings;
        let settings = home_frame(&mut app, &ctx, size, vec![]);
        let settings = click(
            &mut app,
            &ctx,
            size,
            text_rect(&settings, "Скачивать новые релизы с GitHub"),
        );
        assert!(matches!(rx.try_recv(), Ok(Command::Save)));
        assert!(!app.state.lock().unwrap().config.settings.auto_updates);
        click(
            &mut app,
            &ctx,
            size,
            text_rect(&settings, "Проверить сейчас"),
        );
        assert!(app.state.lock().unwrap().updates.request);
    }

    #[test]
    fn setup_waits_for_chrome_and_saves_once_without_an_extra_click() {
        let size = egui::vec2(480., 440.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        app.page = Page::Settings;
        let path = r"C:\Users\Имя пользователя\chrome-extension";
        let initial = ctx.run(Default::default(), |ctx| {
            app.chrome_setup.begin(ctx, Ok(Some(path.into())))
        });
        assert!(initial
            .platform_output
            .commands
            .iter()
            .any(|cmd| matches!(cmd,egui::OutputCommand::CopyText(text) if text==path)));
        let waiting = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&waiting, "Путь к папке скопирован");
        text_rect(&waiting, "В поле «Папка» нажмите Ctrl+V и «Выбор папки».");
        assert!(text_rect(&waiting, "Отменить").bottom() < size.y);
        assert!(rx.try_recv().is_err());
        {
            let mut s = app.state.lock().unwrap();
            assert!(!s.config.settings.main_chrome);
            crate::native::apply(&mut s, crate::native::Request::Sync { applied_port: None });
        }
        let ready = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&ready, "Готово. Расширение на связи.");
        assert!(matches!(rx.try_recv(), Ok(Command::Save)));
        assert!(app.state.lock().unwrap().config.settings.main_chrome);
        click(&mut app, &ctx, size, text_rect(&ready, "К подключению"));
        assert!(app.page == Page::Connection);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn cancelled_or_failed_setup_keeps_the_separate_browser() {
        let size = egui::vec2(820., 628.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        app.page = Page::Settings;
        app.chrome_setup
            .begin(&ctx, Err(anyhow::anyhow!("Google Chrome не найден")));
        let failed = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&failed, "Google Chrome не найден");
        app.chrome_setup = chrome_setup::Setup::Waiting {
            folder: Some("folder".into()),
            started: std::time::Instant::now() - std::time::Duration::from_secs(20),
        };
        let _ = home_frame(&mut app, &ctx, size, vec![]);
        let delayed = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&delayed, "Открыть страницу ещё раз");
        click(&mut app, &ctx, size, text_rect(&delayed, "Отменить"));
        assert!(matches!(app.chrome_setup, chrome_setup::Setup::Idle));
        app.state.lock().unwrap().extension_seen = Some((std::time::Instant::now(), false));
        let again = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&again, "Использовать основной Chrome");
        assert!(!app.state.lock().unwrap().config.settings.main_chrome);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn main_profile_uses_connect_without_opening_a_window() {
        let size = egui::vec2(820., 628.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        app.page = Page::Settings;
        let settings = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&settings, "Настроить Chrome");
        app.state.lock().unwrap().extension_seen = Some((std::time::Instant::now(), false));
        let linked = home_frame(&mut app, &ctx, size, vec![]);
        click(
            &mut app,
            &ctx,
            size,
            text_rect(&linked, "Использовать основной Chrome"),
        );
        assert!(matches!(rx.try_recv(), Ok(Command::Save)));
        app.page = Page::Connection;
        let frame = home_frame(&mut app, &ctx, size, vec![]);
        click(&mut app, &ctx, size, text_rect(&frame, "Подключить"));
        assert!(matches!(rx.try_recv(), Ok(Command::Connect)));
    }

    #[test]
    fn home_can_pick_a_manual_server_without_leaving_the_page() {
        let size = egui::vec2(820., 628.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        let mut frame = home_frame(&mut app, &ctx, size, vec![]);
        for label in [
            "DE   SMART-Германия",
            "NL   BRIDGE-Нидерланды",
            "Подключить и открыть Google Chrome",
        ] {
            frame = click(&mut app, &ctx, size, text_rect(&frame, label));
        }
        let s = app.state.lock().unwrap();
        assert_eq!(s.config.primary, Some(s.config.servers[1].id));
        assert!(matches!(rx.try_recv(), Ok(Command::Save)));
        assert!(matches!(rx.try_recv(), Ok(Command::ConnectBrowser)));
    }

    #[test]
    fn connected_home_shows_vpn_speed_and_keeps_technical_details_closed() {
        let size = egui::vec2(480., 440.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Automatic, true);
        let mut frame = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&frame, "VPN подключён");
        text_rect(&frame, "Через VPN  Приём 0 Б/с  Отдача 0 Б/с");
        assert!(!frame.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if ["Напрямую","Проверить IP","SOCKS5"].iter().any(|v|t.galley.text().contains(v)))));
        for label in ["Обновить подписку", "Отключить"] {
            frame = click(&mut app, &ctx, size, text_rect(&frame, label));
        }
        assert!(matches!(
            rx.try_recv(),
            Ok(Command::UpdateSubscriptions(Some(_)))
        ));
        assert!(matches!(rx.try_recv(), Ok(Command::Disconnect)));
    }

    #[test]
    fn home_fits_and_auto_requires_explicit_consent() {
        for size in [egui::vec2(480., 440.), egui::vec2(820., 628.)] {
            let ctx = egui::Context::default();
            let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
            let mut frame = home_frame(&mut app, &ctx, size, vec![]);
            for label in [
                "Авто",
                "Разрешить все для авто",
                "Подключить и открыть Google Chrome",
            ] {
                let rect = text_rect(&frame, label);
                assert!(
                    rect.right() < size.x && rect.bottom() < size.y - 30.,
                    "{label} {rect:?}"
                );
                frame = click(&mut app, &ctx, size, rect);
                if label == "Авто" {
                    assert!(app
                        .state
                        .lock()
                        .unwrap()
                        .config
                        .servers
                        .iter()
                        .all(|v| !v.auto));
                }
            }
            assert!(app
                .state
                .lock()
                .unwrap()
                .config
                .servers
                .iter()
                .all(|v| v.auto));
            assert!(matches!(rx.try_recv(), Ok(Command::Save)));
            assert!(matches!(rx.try_recv(), Ok(Command::Save)));
            assert!(matches!(rx.try_recv(), Ok(Command::ConnectBrowser)));
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn hide_lte_from_settings_filters_lists_and_bulk_opt_in() {
        let size = egui::vec2(820., 628.);
        let ctx = egui::Context::default();
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Automatic, false);
        app.state.lock().unwrap().config.servers[0].name = "DE #23 LTE".into();
        app.page = Page::Settings;
        let settings = home_frame(&mut app, &ctx, size, vec![]);
        click(&mut app, &ctx, size, text_rect(&settings, "Скрыть LTE"));
        assert!(matches!(rx.try_recv(), Ok(Command::Save)));
        assert!(app.state.lock().unwrap().config.settings.hide_lte);
        app.page = Page::Servers;
        let list = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&list, "NL   BRIDGE-Нидерланды");
        assert!(!list
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("LTE"))));
        app.page = Page::Connection;
        let home = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&home, "Разрешено серверов 0 / 1");
        click(
            &mut app,
            &ctx,
            size,
            text_rect(&home, "Разрешить все для авто"),
        );
        let mut s = app.state.lock().unwrap();
        assert!(!s.config.servers[0].auto && s.config.servers[1].auto);
        s.config.mode = Mode::Manual;
        drop(s);
        let manual = home_frame(&mut app, &ctx, size, vec![]);
        assert!(!manual
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("LTE"))));
        text_rect(&manual, "Выбрать сервер");
    }
}
