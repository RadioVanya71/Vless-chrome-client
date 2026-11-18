use crate::{
    failover::{Command, Shared},
    model::{self, Mode, State},
};
use eframe::egui::{self, Color32, RichText};
use tokio::sync::mpsc;
pub struct App {
    state: Shared,
    tx: mpsc::Sender<Command>,
    tab: u8,
    input: String,
    reveal: bool,
    sort: u8,
    notice: String,
}
impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, state: Shared, tx: mpsc::Sender<Command>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = egui::vec2(12.0, 10.0);
        style.visuals.selection.bg_fill = Color32::from_rgb(36, 113, 140);
        cc.egui_ctx.set_style(style);
        Self {
            state,
            tx,
            tab: 0,
            input: String::new(),
            reveal: false,
            sort: 0,
            notice: String::new(),
        }
    }
}
fn ms(v: Option<f64>) -> String {
    v.map_or("—".into(), |v| format!("{v:.0} мс"))
}
fn age(t: Option<u64>) -> String {
    t.map_or("—".into(), |t| {
        format!("{} с назад", model::now().saturating_sub(t))
    })
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(std::time::Duration::from_millis(300));
        let shared = self.state.clone();
        let mut s = shared.lock().unwrap();
        let mut cmds = vec![];
        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.heading("VLESS Chrome Client");
                ui.label(RichText::new("0.1 · Xray 26.11.9").weak());
            });
            ui.horizontal(|ui| {
                for (i, title) in ["Подключение", "Серверы", "Подписки", "Настройки", "Журнал"]
                    .iter()
                    .enumerate()
                {
                    ui.selectable_value(&mut self.tab, i as u8, *title);
                }
            });
            ui.add_space(6.0);
        });
        egui::TopBottomPanel::bottom("footer").show(ctx, |ui| {
            ui.label(
                RichText::new(
                    "Отдельный профиль Chrome · SOCKS5 127.0.0.1:10808 · Без системного прокси",
                )
                .small()
                .weak(),
            );
            if !self.notice.is_empty() {
                ui.colored_label(Color32::YELLOW, &self.notice);
            }
        });
        egui::CentralPanel::default().show(ctx,|ui|{egui::ScrollArea::vertical().show(ui,|ui|{match self.tab{
  0=>home(ui,&mut s,&mut cmds),1=>servers(ui,&mut s,&mut cmds,&mut self.sort),
  2=>{ui.heading("Импорт серверов и подписок");ui.label("VLESS-ссылка, HTTPS-подписка, список ссылок, Base64 или JSON links.");ui.label("Подписки загружаются напрямую по HTTPS. Адрес и token сохраняются через DPAPI.");ui.checkbox(&mut self.reveal,"Показать секретную ссылку");ui.add(egui::TextEdit::multiline(&mut self.input).password(!self.reveal).desired_rows(4).desired_width(f32::INFINITY).hint_text("Вставьте ссылку или содержимое подписки"));if ui.add_enabled(!s.importing&&!self.input.trim().is_empty(),egui::Button::new("Импортировать")).clicked(){cmds.push(Command::Import(std::mem::take(&mut self.input)));}
if s.importing{ui.spinner();ui.label("Загрузка / проверка формата…");}ui.separator();if ui.add_enabled(!s.importing,egui::Button::new("Обновить все подписки")).clicked(){cmds.push(Command::UpdateSubscriptions);}for sub in &mut s.config.subscriptions{ui.group(|ui|{if ui.text_edit_singleline(&mut sub.name).lost_focus(){cmds.push(Command::Save);}ui.label(format!("Обновлено: {}",age((sub.last_success>0).then_some(sub.last_success))));ui.label(RichText::new("Адрес скрыт. Новые серверы требуют отдельного разрешения для авто.").weak());});}},
  3=>settings(ui,&mut s,&mut cmds),_=>{ui.heading("События текущего сеанса");ui.label("Журнал в памяти: без адресов подписок, UUID доступа и ключей.");for line in &s.events{ui.label(line);}}
 }});});
        drop(s);
        for cmd in cmds {
            if self.tx.try_send(cmd).is_err() {
                self.notice = "Команда не принята: очередь занята или служба остановлена".into();
            }
        }
    }
}
fn home(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) {
    ui.add_space(14.0);
    let color = if s.current.is_some() {
        Color32::from_rgb(76, 210, 160)
    } else {
        Color32::from_rgb(245, 186, 80)
    };
    ui.label(RichText::new(&s.status).size(22.0).color(color));
    let label = s
        .current
        .and_then(|id| s.config.servers.iter().find(|v| v.id == id))
        .map(|v| v.label())
        .unwrap_or("Сервер не выбран");
    ui.heading(label);
    let q = s.current.and_then(|id| s.quality.get(&id));
    ui.label(format!(
        "Задержка: {} · Последнее переключение: {}",
        ms(q.and_then(|v| v.current_ms)),
        age(s.last_switch)
    ));
    ui.add_space(10.0);
    if ui
        .add_enabled(
            s.proxy_ready,
            egui::Button::new(
                RichText::new(if s.desired {
                    "Отключить"
                } else {
                    "Подключить"
                })
                .size(22.0),
            )
            .min_size(egui::vec2(250.0, 55.0)),
        )
        .clicked()
    {
        cmds.push(if s.desired {
            Command::Disconnect
        } else {
            Command::Connect
        });
    }
    ui.horizontal(|ui| {
        let old = s.config.mode;
        for mode in [Mode::Manual, Mode::Automatic, Mode::Backup] {
            ui.selectable_value(&mut s.config.mode, mode, mode.label());
        }
        if old != s.config.mode {
            cmds.push(Command::Save);
        }
    });
    ui.label("Резервный режим: основной сервер также должен быть отмечен для авто. Возврат с резерва — после переподключения.");
    if ui
        .add_enabled(s.current.is_some(), egui::Button::new("Открыть Chrome"))
        .clicked()
    {
        cmds.push(Command::Chrome);
    }
    ui.separator();
    ui.label("Это браузерный прокси, не общесистемный VPN. Другие приложения работают как обычно.");
    ui.label(
        "При смене сервера текущие TCP-потоки закрываются. Страницы могут требовать обновления.",
    );
    ui.collapsing("DNS, WebRTC и корпоративные политики",|ui|{ui.label("Домены сайтов передаются серверу через SOCKS5. Флаги Chrome ограничивают локальный DNS, QUIC и WebRTC UDP. Это не сетевой kill switch для всех компонентов Chrome.");ui.label("Проверьте chrome://version, chrome://policy и DNS/WebRTC-тесты. Политики и расширения могут менять поведение. После обновления клиента закройте все окна отдельного профиля перед повторным запуском.");ui.label("Домен VLESS-сервера и подписки может разрешаться локально. DPAPI защищает настройки клиента, а профиль Chrome хранит cookies и историю обычным способом.");});
}
fn servers(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>, sort: &mut u8) {
    ui.horizontal(|ui| {
        ui.heading(format!("Серверы · {}", s.config.servers.len()));
        if ui
            .add_enabled(!s.probing, egui::Button::new("Проверить все"))
            .clicked()
        {
            cmds.push(Command::CheckAll);
        }
        if s.probing {
            ui.spinner();
        }
    });
    ui.horizontal(|ui| {
        ui.label("Сортировка:");
        for (i, t) in ["Название", "Задержка", "Стабильность"].iter().enumerate()
        {
            ui.selectable_value(sort, i as u8, *t);
        }
    });
    let mut ids: Vec<usize> = (0..s.config.servers.len()).collect();
    ids.sort_by(|a, b| {
        let a = &s.config.servers[*a];
        let b = &s.config.servers[*b];
        match *sort {
            1 => s
                .quality
                .get(&a.id)
                .and_then(|q| q.ewma_ms)
                .unwrap_or(f64::INFINITY)
                .total_cmp(
                    &s.quality
                        .get(&b.id)
                        .and_then(|q| q.ewma_ms)
                        .unwrap_or(f64::INFINITY),
                ),
            2 => s
                .quality
                .get(&a.id)
                .map(|q| q.score())
                .unwrap_or(f64::INFINITY)
                .total_cmp(
                    &s.quality
                        .get(&b.id)
                        .map(|q| q.score())
                        .unwrap_or(f64::INFINITY),
                ),
            _ => a.label().cmp(b.label()),
        }
    });
    let mut remove = None;
    for i in ids {
        let server = &mut s.config.servers[i];
        let q = s.quality.get(&server.id).cloned().unwrap_or_default();
        ui.push_id(server.id, |ui| {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    let (color, label) = if q.last_check.is_none() {
                        (Color32::GRAY, "Не проверен")
                    } else if q.current_ms.is_none() {
                        (Color32::LIGHT_RED, "Недоступен")
                    } else if q.current_ms.unwrap_or(0.0) > s.config.settings.max_ping_ms as f64 {
                        (Color32::YELLOW, "Медленный")
                    } else {
                        (Color32::LIGHT_GREEN, "Работает")
                    };
                    ui.colored_label(color, "●");
                    ui.strong(server.label());
                    ui.label(label);
                    if s.current == Some(server.id) {
                        ui.colored_label(Color32::LIGHT_GREEN, "АКТИВЕН");
                    }
                });
                ui.label(format!(
                    "{}:{} · {} / {} {}",
                    server.host, server.port, server.transport, server.security, server.flow
                ));
                ui.horizontal(|ui| {
                    if ui
                        .radio(s.config.primary == Some(server.id), "Выбрать / основной")
                        .clicked()
                    {
                        s.config.primary = Some(server.id);
                        cmds.push(Command::Save);
                    }
                    if ui
                        .checkbox(&mut server.auto, "Участвует в автопереключении")
                        .changed()
                    {
                        cmds.push(Command::Save);
                    }
                });
                let name = server.custom_name.get_or_insert_with(String::new);
                ui.horizontal(|ui| {
                    ui.label("Моё название:");
                    if ui.text_edit_singleline(name).lost_focus() {
                        cmds.push(Command::Save);
                    }
                    if ui.button("Удалить").clicked() {
                        remove = Some(server.id);
                    }
                });
                ui.label(format!(
                    "Сейчас: {} · Средняя: {} · EWMA: {} · Ошибки: {:.0}% · Успех: {}",
                    ms(q.current_ms),
                    ms(q.mean()),
                    ms(q.ewma_ms),
                    100.0 * q.error_rate(),
                    age(q.last_success)
                ));
                if q.cooldown_until > model::now() {
                    ui.label(format!(
                        "Cooldown: ещё {} с",
                        q.cooldown_until - model::now()
                    ));
                }
            });
        });
    }
    if let Some(id) = remove {
        s.config.servers.retain(|s| s.id != id);
        if s.config.primary == Some(id) {
            s.config.primary = None;
        }
        cmds.push(Command::Save);
    }
    if s.config.servers.is_empty() {
        ui.label("Добавьте ссылку в разделе «Подписки».");
    }
}
fn settings(ui: &mut egui::Ui, s: &mut State, cmds: &mut Vec<Command>) {
    ui.heading("Автопереключение");
    let c = &mut s.config.settings;
    egui::Grid::new("settings").num_columns(2).show(ui, |ui| {
        macro_rules! number {
            ($label:expr,$v:expr,$r:expr) => {
                ui.label($label);
                ui.add(egui::DragValue::new($v).range($r));
                ui.end_row();
            };
        }
        number!("Порог задержки, мс", &mut c.max_ping_ms, 50..=10000);
        number!("Интервал проверки, с", &mut c.interval_secs, 5..=3600);
        number!("Подряд плохих проверок", &mut c.bad_checks, 2..=10);
        number!(
            "Интервал переключений, с",
            &mut c.min_switch_secs,
            10..=3600
        );
        number!(
            "Минимальное улучшение, %",
            &mut c.improvement_percent,
            5..=90
        );
        number!("Cooldown, с", &mut c.cooldown_secs, 15..=3600);
        number!("Параллельных проверок", &mut c.concurrency, 1..=6);
        number!("Таймаут HTTPS-пробы, с", &mut c.timeout_secs, 2..=30);
        number!(
            "Обновление подписок, часов (0 — выкл.)",
            &mut c.subscription_hours,
            0..=168
        );
    });
    ui.label("HTTPS URL проверки, возвращающий 204:");
    ui.text_edit_singleline(&mut c.probe_url);
    ui.label("Путь к chrome.exe (пусто — обнаружить автоматически):");
    ui.text_edit_singleline(&mut c.chrome_path);
    ui.checkbox(&mut c.launch_chrome, "Открывать Chrome после подключения");
    ui.label("Все серверы недоступны: блокировать соединения и продолжать проверки. Прямого fallback нет.");
    ui.label("При подтверждённом обрыве интервал переключения обходится. Повторные проверки после ошибки — через 2 секунды. Обновление подписки работает, пока приложение открыто.");
    if ui.button("Сохранить настройки").clicked() {
        cmds.push(Command::Save);
    }
}
