use crate::{
    failover::{Command, Shared},
    model::{self, ImportFeedback, Language, Mode, Quality, Settings, State, Theme},
};
use eframe::egui::{self, Color32, RichText};
use tokio::sync::mpsc;
use zeroize::Zeroize;

mod chrome_setup;
mod design;
mod features;
mod labels;

const BG: Color32 = Color32::from_rgb(11, 16, 27);
const RAIL: Color32 = Color32::from_rgb(15, 21, 34);
const SURFACE: Color32 = Color32::from_rgb(22, 30, 46);
const HERO: Color32 = Color32::from_rgb(27, 35, 50);
const FIELD: Color32 = Color32::from_rgb(13, 19, 32);
const BORDER: Color32 = Color32::from_rgb(43, 56, 78);
const TEXT: Color32 = Color32::from_rgb(234, 240, 250);
const MUTED: Color32 = Color32::from_rgb(166, 180, 202);
const ACCENT: Color32 = Color32::from_rgb(139, 184, 255);
const ACTIVE_NAV: Color32 = Color32::from_rgb(32, 49, 79);
const GOOD: Color32 = Color32::from_rgb(98, 222, 186);
const WARN: Color32 = Color32::from_rgb(255, 206, 124);
const ERROR: Color32 = Color32::from_rgb(255, 158, 168);

fn tone(ctx: &egui::Context, color: Color32) -> Color32 {
    palette(ctx.theme(), color)
}

fn palette(theme: egui::Theme, color: Color32) -> Color32 {
    if theme == egui::Theme::Dark {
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
    search: String,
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
        design::configure(ctx);
        Self {
            state,
            tx,
            page: Page::Connection,
            input: String::new(),
            reveal: false,
            awaiting_import: false,
            sort: Sort::Name,
            search: String::new(),
            details: None,
            notice: None,
            rules: features::Rules::default(),
            chrome_setup: Default::default(),
        }
    }

    fn navigation(&mut self, ctx: &egui::Context, state: &State) {
        let lang = state.config.settings.language;
        let old = self.page;
        design::navigation(ctx, lang, &mut self.page);
        if old != self.page {
            self.notice = None;
        }
    }

    fn subscriptions(&mut self, ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) {
        page_title(ui, "Подписки", "");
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
                    .desired_rows(2)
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
        if s.config.subscriptions.is_empty() {
            return;
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(tr(ui.ctx(), "Сохранённые подписки"))
                    .size(18.0)
                    .strong(),
            );
            if s.config.subscriptions.len() > 1
                && ui
                    .add_enabled(!busy, egui::Button::new(tr(ui.ctx(), "Обновить все")))
                    .clicked()
            {
                cmds.push(Command::UpdateSubscriptions(None));
            }
        });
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
                            if servers(
                                ui,
                                &mut s,
                                &mut cmds,
                                &mut self.sort,
                                &mut self.details,
                                &mut self.search,
                            ) {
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
    .corner_radius(11.)
    .stroke(egui::Stroke::NONE)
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
    ui.label(RichText::new(tr(ui.ctx(), title)).size(25.0).strong());
    if !subtitle.is_empty() {
        muted(ui, subtitle);
    }
    ui.add_space(3.0);
}

fn shield_outline(center: egui::Pos2) -> Vec<egui::Pos2> {
    use egui::{epaint::CubicBezierShape, pos2};

    // Mirror one curved side so both halves share the same vertices at any DPI.
    let top = pos2(0., -21.);
    let side = pos2(18., -11.);
    let base = pos2(18., -2.);
    let bottom = pos2(0., 21.);
    let mut outline = Vec::with_capacity(62);
    for points in [
        [top, pos2(2., -21.), pos2(9., -18.35), pos2(15., -16.)],
        [pos2(15., -16.), pos2(17., -15.2), pos2(18., -14.), side],
        [base, pos2(18., 11.), pos2(4., 21.), bottom],
    ] {
        let curve = CubicBezierShape::from_points_stroke(
            points,
            false,
            Color32::TRANSPARENT,
            egui::Stroke::NONE,
        );
        let start = usize::from(outline.last() == Some(&points[0]));
        outline.extend((start..=10).map(|i| curve.sample(i as f32 / 10.)));
    }
    for i in (1..outline.len() - 1).rev() {
        outline.push(pos2(-outline[i].x, outline[i].y));
    }
    for point in &mut outline {
        *point += center.to_vec2();
    }
    outline
}

fn shield(ui: &mut egui::Ui, color: Color32, confirmed: bool) {
    use egui::emath::GuiRounding;
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(82.), egui::Sense::hover());
    let p = ui.painter();
    let center = rect.center().round_to_pixels(p.pixels_per_point());
    let point = |x, y| center + egui::vec2(x, y);
    let color = tone(ui.ctx(), color);
    let ink = tone(ui.ctx(), BG);
    design::backdrop(ui, center, color);
    p.circle_filled(center, 41., color.gamma_multiply(0.055));
    p.circle_filled(center, 34., color.gamma_multiply(0.10));
    p.add(egui::Shape::convex_polygon(
        shield_outline(center),
        color,
        egui::Stroke::NONE,
    ));
    if confirmed {
        let start = point(-8., -1.);
        let end = point(8., -6.);
        p.add(egui::Shape::line(
            vec![start, point(-2.5, 4.5), end],
            egui::Stroke::new(4_f32, ink),
        ));
        p.circle_filled(start, 2., ink);
        p.circle_filled(end, 2., ink);
    } else {
        p.circle_filled(point(0., -4.), 5., ink);
        p.rect_filled(
            egui::Rect::from_min_max(point(-2., -4.), point(2., 7.)),
            2.,
            ink,
        );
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
                ui.spacing_mut().item_spacing.x = 6.;
                for (dir, label, value, ink) in
                    [(1., "Отдача", up, ACCENT), (-1., "Приём", down, GOOD)]
                {
                    ui.label(RichText::new(format!("{}  {value}", tr(ctx, label))).size(13.))
                        .on_hover_text(tr(ctx, "Трафик приложений через локальный прокси"));
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(12., 16.), egui::Sense::hover());
                    let pt = |x, y: f32| rect.center() + egui::vec2(x, dir * y);
                    let stroke = egui::Stroke::new(1.7_f32, tone(ctx, ink));
                    ui.painter().line_segment([pt(0., 6.), pt(0., -5.)], stroke);
                    ui.painter().add(egui::Shape::line(
                        vec![pt(-4., -1.), pt(0., -5.), pt(4., -1.)],
                        stroke,
                    ));
                    ui.add_space(10.);
                }
                muted(ui, "Через VPN");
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
    let width = ui.available_width().min(416.0);
    let compact = ui.ctx().screen_rect().height() < 540.0;
    let mut destination = None;
    ui.vertical_centered(|ui| {
        ui.add_space(if compact {
            0.0
        } else {
            ((ui.ctx().screen_rect().height() - 496.) * 0.45).clamp(10., 150.)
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
            let ready = connected && !awaiting_extension;
            shield(
                ui,
                if ready {
                    GOOD
                } else if s.desired {
                    WARN
                } else {
                    ACCENT
                },
                ready,
            );
        }
        ui.label(
            RichText::new(tr(ui.ctx(), status))
                .size(if status.chars().count() > 26 {
                    18.
                } else {
                    27.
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
    ui.add_space(if compact { 0. } else { 18. });
    connected
}

fn connection_controls(
    ui: &mut egui::Ui,
    s: &mut State,
    cmds: &mut Vec<Command>,
    connected: bool,
) -> Option<Page> {
    let mut destination = None;
    ui.scope(|ui| {
        ui.set_width(ui.available_width());
        if s.config.servers.is_empty() && !s.desired {
            muted(
                ui,
                "Добавьте подписку или ссылку на сервер, чтобы подключиться.",
            );
            if ui
                .add_sized([ui.available_width(), 48.], action(ui, "Добавить подписку"))
                .clicked()
            {
                destination = Some(Page::Subscriptions);
            }
            return;
        }
        if !s.desired && s.config.visible_servers().next().is_none() {
            muted(ui, "Все серверы скрыты фильтром LTE.");
            if ui
                .add_sized([ui.available_width(), 48.], action(ui, "Открыть настройки"))
                .clicked()
            {
                destination = Some(Page::Settings);
            }
            return;
        }
        if !s.desired {
            egui::Frame::new().fill(tone(ui.ctx(),RAIL)).stroke(egui::Stroke::new(1_f32,tone(ui.ctx(),BORDER))).corner_radius(12.).inner_margin(3.).show(ui,|ui|{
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
                            .color(tone(ui.ctx(), if active { ACCENT } else { MUTED })),
                    )
                    .fill(tone(ui.ctx(), if active { ACTIVE_NAV } else { RAIL }))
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
            });
        }
        if s.desired {
            if let Some(server) = s.config.visible_servers().find(|p| Some(p.id) == s.current) {
                card(ui,SURFACE,|ui|{
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(RichText::new(server.label()).size(16.)).truncate()).on_hover_text(server.label());
                    });
                    muted(ui, s.config.mode.label());
                });
            }
            if connected && s.config.settings.main_chrome {
                match s.extension_status() {
                    Some(true) => {},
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
                    .add_sized([ui.available_width(), 48.], action(ui, &label))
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
            let button=if !connected || s.config.settings.main_chrome {
                action(ui,label)
            } else {
                egui::Button::new(tr(ui.ctx(),label))
            };
            if ui.add_sized([ui.available_width(), 42.],button)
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
                    ui.spacing_mut().interact_size.y = 46.;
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
                if ui.add_sized([width, 48.], action(ui, label)).clicked() {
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
                        ui.add_sized([width, 48.], action(ui, &label))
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
            } else if design::secondary(ui, label).clicked() {
                cmds.push(Command::UpdateSubscriptions(subscription));
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let label = if details.is_open() {
                "Скрыть подробности"
            } else {
                "Подробности"
            };
            if design::secondary(ui, label).clicked() {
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
    search: &mut String,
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
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr(ui.ctx(), "Серверы")).size(25.).strong());
        muted(ui, format!("{profile_count}"));
        if total > 0 {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !search.is_empty()
                    && ui
                        .small_button("×")
                        .on_hover_text(tr(ui.ctx(), "Очистить поиск"))
                        .clicked()
                {
                    search.clear();
                }
                let width = (ui.available_width().min(220.) - 24.).max(60.);
                ui.add(
                    egui::TextEdit::singleline(search)
                        .id_salt("server-search")
                        .desired_width(width)
                        .margin(egui::Margin::symmetric(10, 6))
                        .hint_text(tr(ui.ctx(), "Поиск сервера")),
                );
            });
        }
    });
    let query = search.trim().to_lowercase();
    if !query.is_empty() {
        ids.retain(|i| {
            let profile = &s.config.servers[*i];
            profile.label().to_lowercase().contains(&query)
                || profile.country.to_lowercase().contains(&query)
        });
    }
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
        let count = s.config.visible_servers().filter(|v| v.auto).count();
        muted(
            ui,
            format!(
                "{}  ·  {count} / {total}",
                tr(ui.ctx(), "Отметьте нужные серверы в столбце «Авто».")
            ),
        );
    }
    if total > 0 && s.config.mode == Mode::Manual && !s.desired {
        muted(
            ui,
            "Дважды нажмите на название сервера, чтобы подключиться.",
        );
    }
    refresh_feedback(ui, s);
    if total > 0 && ids.is_empty() {
        muted(ui, "Серверы не найдены");
        return open_subscriptions;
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
            tr(ui.ctx(), label),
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
                egui::vec2(width, if compact { 30.0 } else { 32.0 }),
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
    page_title(ui, "Настройки", "");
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
        ui.horizontal(|ui| {
            ui.label(tr(ui.ctx(), "Интервал проверки пинга, с"));
            let edit = ui.add(egui::DragValue::new(&mut c.interval_secs).range(5..=3600));
            if edit.drag_stopped()
                || edit.lost_focus()
                || (edit.changed() && !edit.dragged() && !edit.has_focus())
            {
                cmds.push(Command::Save);
            }
        });
    });
    update_controls(ui, c, &mut state.updates, cmds);
    let appearance = (c.theme, c.language);
    card(ui, SURFACE, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(ui.ctx(), "Тема"));
            for (theme, label) in [
                (Theme::Dark, "Тёмная"),
                (Theme::Light, "Светлая"),
                (Theme::System, "Системная"),
            ] {
                ui.selectable_value(&mut c.theme, theme, tr(ui.ctx(), label));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(tr(ui.ctx(), "Язык интерфейса"));
            ui.selectable_value(&mut c.language, Language::Russian, "Русский");
            ui.selectable_value(&mut c.language, Language::English, "English");
        });
    });
    if appearance != (c.theme, c.language) {
        cmds.push(Command::Save);
    }
    if !c.main_chrome {
        let old = (c.browser, c.launch_chrome);
        card(ui, SURFACE, |ui| {
            ui.label(
                RichText::new(tr(ui.ctx(), "Отдельный браузер"))
                    .size(18.0)
                    .strong(),
            );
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
            if ui
                .add(
                    egui::TextEdit::singleline(&mut c.chrome_path)
                        .desired_width(f32::INFINITY)
                        .hint_text(tr(ui.ctx(), "Путь к EXE браузера")),
                )
                .lost_focus()
            {
                cmds.push(Command::Save);
            }
        });
        if old != (c.browser, c.launch_chrome) {
            cmds.push(Command::Save);
        }
    }
    egui::CollapsingHeader::new(RichText::new(tr(ui.ctx(), "Дополнительные настройки")).size(16.))
        .show(ui, |ui| {
            advanced_settings(ui, c, cmds);
        });
    go_home
}

fn advanced_settings(ui: &mut egui::Ui, c: &mut Settings, cmds: &mut Vec<Command>) {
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
    if ui.add(action(ui, "Сохранить настройки")).clicked() {
        cmds.push(Command::Save);
    }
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
    fn shield_is_convex_and_mirrored() {
        let center = egui::pos2(130., 85.);
        let points = shield_outline(center);
        let n = points.len();
        for (i, p) in points.iter().enumerate() {
            let other = points[(n - i) % n];
            assert!((other.x + p.x - 2. * center.x).abs() < 0.001 && p.y == other.y);
            let edge = points[(i + 1) % n] - *p;
            let next = points[(i + 2) % n] - points[(i + 1) % n];
            assert!(
                edge.length() > 0. && edge.x * next.y - edge.y * next.x >= -0.001,
                "corner {i}"
            );
        }
    }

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
                    servers(
                        ui,
                        &mut state,
                        &mut Vec::new(),
                        &mut sort,
                        &mut details,
                        &mut String::new(),
                    );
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
    fn small_window_can_navigate_and_type_a_search_across_frames() {
        let ctx = egui::Context::default();
        let size = egui::vec2(480., 440.);
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        let home = home_frame(&mut app, &ctx, size, vec![]);
        let settings = click(&mut app, &ctx, size, text_rect(&home, "Настройки"));
        assert!(app.page == Page::Settings);
        text_rect(&settings, "Интервал проверки пинга, с");
        assert!(!settings.shapes.iter().any(
            |s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="Сетевое ядро и порты")
        ));
        let list = click(&mut app, &ctx, size, text_rect(&settings, "Серверы"));
        click(&mut app, &ctx, size, text_rect(&list, "Поиск сервера"));
        for key in ["s", "m", "a", "r", "t"] {
            home_frame(&mut app, &ctx, size, vec![egui::Event::Text(key.into())]);
        }
        assert_eq!(app.search, "smart");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn search_filters_names_without_changing_server_choices() {
        let ctx = egui::Context::default();
        let size = egui::vec2(480., 440.);
        let (mut app, mut rx) = home_fixture(&ctx, Mode::Manual, false);
        app.page = Page::Servers;
        let primary = app.state.lock().unwrap().config.primary;
        app.search = "  НИДЕР  ".into();
        let results = home_frame(&mut app, &ctx, size, vec![]);
        text_rect(&results, "NL   BRIDGE-Нидерланды");
        assert!(!results
            .shapes
            .iter()
            .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("SMART"))));
        let all = click(&mut app, &ctx, size, text_rect(&results, "×"));
        text_rect(&all, "DE   SMART-Германия");
        assert_eq!(app.state.lock().unwrap().config.primary, primary);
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
        for label in ["Через VPN", "Приём  0 Б/с", "Отдача  0 Б/с"] {
            text_rect(&frame, label);
        }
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
