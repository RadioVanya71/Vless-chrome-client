# Архитектура и исследование — 17 ноября 2026

Выбор: Rust/Tokio/egui + Xray-core 26.11.9 отдельным процессом. Это явный компромисс относительно полностью Rust-ядра. Собственная криптография не писалась: TLS/REALITY делегированы Xray, HTTPS — rustls, хранение — Windows DPAPI.

## Сравнение кандидатов

| Проект | Подтверждение в источнике | Вывод |
|---|---|---|
| [cfal/shoes](https://github.com/cfal/shoes), [API](https://docs.rs/shoes/latest/shoes/) | Заявлены VLESS/REALITY/Vision; документация платформ перечисляет Linux/Android/iOS | Не доказательство невозможности Windows, но достаточной подтверждённой Windows-поддержки для этого выбора не найдено |
| [ERGFT/vpn-core](https://github.com/ERGFT/vpn-core/) | Автор обозначает исследовательский статус и отсутствие независимого аудита | Не выбран как основное ядро Windows-версии |
| [aimalygin/xray-rust](https://github.com/aimalygin/xray-rust) | Заявлены совместимость VLESS/REALITY/Vision, mobile SDK и тесты; нет независимого аудита | Перспективен для отдельного исследования; Windows-паритет не предполагается |
| [Xray-core 26.11.9](https://github.com/XTLS/Xray-core/releases/tag/v26.11.9) | Официальное ядро, Windows/Linux binaries и документация протоколов | Выбран Go sidecar; не Rust-библиотека |

Заявления авторов Rust-ядер не являются нашим аудитом. Утверждение «на Rust это невозможно» не делается.

Официальные источники конфигурации:

- [VLESS](https://xtls.github.io/en/config/outbounds/vless.html)
- [REALITY](https://xtls.github.io/en/config/transports/reality.html) — `password` соответствует прежнему `publicKey`, из ссылки переносится `pbk`.
- [WebSocket](https://xtls.github.io/en/config/transports/websocket.html)
- [gRPC](https://xtls.github.io/en/config/transports/grpc.html)
- [Chrome SOCKS/DNS](https://chromium.googlesource.com/website/+/refs/heads/main/site/developers/design-documents/network-stack/socks-proxy/index.md)
- [Chrome proxy model](https://chromium.googlesource.com/chromium/src/+/HEAD/net/docs/proxy.md)
- [Chrome command-line preferences](https://github.com/chromium/chromium/blob/main/chrome/browser/prefs/chrome_command_line_pref_store.cc) — WebRTC применяется через `webrtc-ip-handling-policy`.
- [DPAPI](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)

Конфигурационные поля Xray `network`/`vnext` проверяются на закреплённой версии через `xray run -test` и запуск SOCKS listener. API Rust dependencies проверяются компиляцией, не выдуманы.

## Модули

| Модуль | Ответственность |
|---|---|
| subscription | Строгий импорт, ограничения HTTPS, обновление/merge |
| protocol | Xray JSON, stdin, версия, процесс, Job Object |
| proxy | Постоянный TCP SOCKS5, удалённый DNS назначения, закрытие старых потоков |
| health | HTTPS 204 через VLESS, semaphore, постепенные результаты |
| selection | Чистая функция выбора, opt-in, EWMA, cooldown, hysteresis |
| failover | Один async-владелец процессов/задач, reconnect и подписки |
| chrome | Обнаружение Chrome, отдельный профиль и флаги |
| config | DPAPI CurrentUser, атомарная запись |
| ui | Русская тёмная egui/eframe GUI |
| model | Конфигурация, состояние, история качества |

Внешний SOCKS на 127.0.0.1:10808 не изменяется. `watch<Route>` публикует новый endpoint и закрывает старые потоки. При отсутствии маршрута — SOCKS error, без прямого подключения или разрешения адреса назначения шлюзом.

Xray клиента всегда имеет ровно один VLESS outbound. Произвольная provider-конфигурация не исполняется. Внутренний SOCKS защищён случайными credentials. Между резервированием ephemeral порта и стартом процесса возможна коллизия; аутентификация не позволяет принять посторонний listener, предусмотрены три попытки.

## Этапы в едином snapshot 0.1

1. Исследование и выбор ядра — документированы.
2. Прямая ссылка, SOCKS, запуск Xray/Chrome — реализованы; VLESS REALITY data path проверяется локально.
3. Подписки, несколько серверов и DPAPI — реализованы; парсер/merge покрыты тестами, DPAPI runtime требует Windows.
4. HTTPS health checks — реализованы; нет испытаний с коммерческим провайдером.
5. Переключение — реализовано; чистая политика, SOCKS-инвалидация и data path тестируются; полный Windows failover требует приёмки.
6. GUI — реализован и компилируется; визуальная Windows-приёмка не проводилась.
7. Portable Windows artifact и CI — подготовлены; GNU-кросс-сборка выполняется локально, GitHub workflow не запускался.

Это один комплект исходников и тестовой сборки, а не семь независимо принятых релизов. Все незавершённые runtime-проверки перечислены в VALIDATION и WINDOWS-CHECKLIST.
