# Архитектура и совместимость

## Аудит

Исходный клиент изучен на коммите `c897c9f`, NekoRay 4.0.1 на `adef6cd`. Исходная версия уже обрабатывала TLS-ссылки с ключом REALITY, SNI из WS Host для IP-адреса, первый short ID из списка и отпечаток `qq`. Эти преобразования сохранены. [Исходный клиент](https://github.com/RadioVanya71/Vless-chrome-client/tree/c897c9f) · [NekoRay](https://github.com/MatsuriDayo/nekoray/tree/adef6cd)

| Область | Наблюдавшееся различие и изменение |
| --- | --- |
| Подписка и UUID | Исходный клиент принимал URI, Base64 и JSON со строками. NekoRay преобразует профиль в outbound sing-box. Добавлено безопасное извлечение типизированных исходящих VLESS-профилей из JSON sing-box и локальное сравнение имён полей. UUID сохраняется вместе с параметрами провайдера. |
| Транспорт | NekoRay преобразует `h2` в HTTP V2Ray, распознаёт HTTPUpgrade и TCP с HTTP-заголовком, передаёт Host, Path и serviceName. Старый клиент ограничивался TCP, WS и gRPC. Новая версия сохраняет параметры поддерживаемых транспортов и выбирает совместимое ядро. |
| TLS, REALITY, Vision | NekoRay хранит SNI, public key, short ID и uTLS отдельно. sing-box использует `public_key`, Xray использует `password`. Для TLS сохраняется проверка сертификата. Vision сохраняется для RAW/TCP. Неоднозначные SNI и небезопасные настройки отклоняются. |
| WS early data | NekoRay разворачивает `path?ed=N` в размер и заголовок `Sec-WebSocket-Protocol`. sing-box получает эти поля отдельно, Xray получает параметр `ed` в пути. Другие параметры запроса сохраняются. |
| Packet encoding и ALPN | NekoRay записывает `packet_encoding` и ALPN в outbound. sing-box получает `none`, `xudp` или `packetaddr` из профиля. Для Xray `packetaddr` и ALPN в REALITY отмечаются как требования к sing-box. Публичный шлюз обслуживает TCP, через него UDP encoding на передачу браузерных TCP-потоков не влияет. |
| Диагностика | NekoRay различает TCP ping и URL test. В исходнике ручной маршрут публиковался после запуска процесса. С версии 0.2.6 публикация маршрута и автоматический запуск браузера требуют успешного ответа HTTPS через встроенное ядро во всех режимах. |
| DNS | NekoRay поддерживает многослойную DNS-маршрутизацию. По умолчанию DNS узла VLESS и DIRECT использует системный резолвер. Имя проксируемого сайта передаётся по SOCKS5 и VLESS без DNS-запроса шлюза. |

Синтетический тест подтвердил различное поведение одинакового профиля REALITY Vision с `fp=qq` на двух поколениях Xray-сервера. Причину конкретного сбоя Velvet можно установить на одном и том же рабочем профиле с помощью локального сравнения и HTTPS-проверки. [Парсер NekoRay](https://github.com/MatsuriDayo/nekoray/blob/adef6cd/fmt/Link2Bean.cpp) · [Генерация outbound](https://github.com/MatsuriDayo/nekoray/blob/adef6cd/fmt/Bean2CoreObj_box.cpp) · [Маршрутизация](https://github.com/MatsuriDayo/nekoray/blob/adef6cd/db/ConfigBuilder.cpp) · [URL test](https://github.com/MatsuriDayo/nekoray/blob/adef6cd/go/cmd/nekobox_core/grpc_box.go)

v2rayN служил примером поддержки обоих ядер через отдельные процессы. Публичный репозиторий Happ Desktop описывает клиент на Xray и выборочную маршрутизацию. Конфигурации генерируются на Rust по схемам официальных ядер. Исходный код NekoRay и Happ в приложение не включён. [v2rayN](https://github.com/2dust/v2rayN) · [Happ Desktop](https://github.com/Happ-proxy/happ-desktop)

## Таблица профилей

С версии 0.2.4 при отсутствии `fp` в ссылке sing-box использует правила NekoRay 4.0.1 с настройками по умолчанию. Для TLS используется штатный TLS-клиент, для REALITY используется `random`. Xray сохраняет свой стандартный `chrome`. Явный отпечаток из ссылки имеет приоритет. Пустое поле `domain_strategy` из JSON NekoRay допустимо. Значения `ipv4_only`, `ipv6_only`, `prefer_ipv4` и `prefer_ipv6` преобразуются в [domain_resolver.strategy](https://sing-box.sagernet.org/configuration/shared/dial/) для имени VLESS-сервера. Для такого профиля с доменным именем требуется sing-box. Произвольные DNS-серверы из экспорта не загружаются.

С версии 0.2.5 поддерживается импорт одного VLESS-профиля из `nekoray://vless#…`. Декодер распознаёт поля NekoRay 4, отклоняет произвольные дополнения к конфигурации и отключение проверки TLS. Операция **Импортировать и подключить** выбирает независимый ручной профиль. В настройках можно явно выбрать [DNS over HTTPS](https://sing-box.sagernet.org/configuration/dns/server/https/) для адреса самого VLESS-сервера. Этот режим повторяет выбор `doh.pub` из NekoRay 4. Системный DNS разрешает имя резолвера. Имя VLESS-сервера разрешает sing-box с сохранением указанной стратегии IP. Для доменных имён в этом режиме клиент пропускает отдельную системную проверку TCP и сравнение с Xray. Прямые правила сайтов не меняются.

С версии 0.2.6 клиент передаёт трафик только встроенным ядрам через их закрытый SOCKS5-вход со случайными учётными данными. Возможность назначить внешний локальный прокси из 0.2.5 удалена.

При неудачной начальной попытке в ручном режиме клиент проверяет дополнительные адреса TCP-сервера из системного DNS. Проверяются до трёх адресов за суммарные 15 секунд. Используется временная копия профиля с сохранением SNI, UUID, ключей, отпечатка и транспорта. Исходная запись не меняется. При явной стратегии выбора IP, включённом doh.pub или транспорте с заголовками эта попытка пропускается. Если проверка не удалась, временные ядра завершаются и локальный прокси отклоняет новые VPN-запросы.

Проверка из раздела **Диагностика** обращается к локальному порту NekoBox только по команде пользователя. Через каждый маршрут выполняется одинаковая проверка HTTPS без прямого резервного соединения. Автоматический выбор серверов не учитывает результаты этого сравнения. Клиент не может определить, какой сервер запущен за сторонним портом и какие правила маршрутизации там применяются.

| Параметр | sing-box 1.14.8 | Xray-core 26.11.9 |
| --- | --- | --- |
| VLESS TLS и RAW/TCP, REALITY, Vision | Да | Да |
| WebSocket + TLS, Host/Path, early data | Да | Да, стандартный заголовок early data |
| gRPC + TLS или REALITY | Да, service name | Да, также authority и multi |
| HTTP V2Ray / h2, QUIC V2Ray | Да | Выберите sing-box |
| HTTPUpgrade + TLS | Да | Да, также early data |
| TCP с HTTP-заголовком | HTTP GET V2Ray | RAW/TCP с HTTP-заголовком |
| XHTTP / SplitHTTP | Выберите Xray | Минимальная схема Host, Path, Mode |
| Дополнительное VLESS encryption, ML-DSA verify, нестандартный spiderX | Выберите Xray | Поддерживаемые параметры Xray |

Подписки поддерживают одиночную ссылку, текстовый список, четыре варианта Base64, HTTPS, JSON-массив ссылок, объект `links` и поддерживаемые исходящие VLESS-профили JSON sing-box. Импортируется сама запись сервера. Маршруты, управляющие API, файлы и дополнительные outbound из импортируемого JSON не запускаются. Идентификатор записи, имя пользователя в интерфейсе, страна, автоматический выбор и закрепление сохраняются при совпадении параметров. Изменённые реквизиты подключения требуют повторного разрешения для автоматического режима. [sing-box VLESS](https://sing-box.sagernet.org/configuration/outbound/vless/) · [Транспорты](https://sing-box.sagernet.org/configuration/shared/v2ray-transport/) · [TLS sing-box](https://sing-box.sagernet.org/configuration/shared/tls/) · [Xray VLESS](https://xtls.github.io/en/config/outbounds/vless.html) · [REALITY](https://xtls.github.io/en/config/transports/reality.html)

## Поток данных

```text
Приложение / браузер
  ├─ 10808 SOCKS5 или 10809 HTTP ── VPN
  └─ 10810 HTTP выбранные сайты / 10811 HTTP исключения
       ├─ BLOCK: отказ
       ├─ DIRECT: системный DNS и прямой TCP
       └─ VPN: постоянный вход → приватный SOCKS с паролем
                                     → sing-box или Xray → VLESS
```

Rust-шлюз сохранён. Он держит порты при замене профиля и ядра, применяет правила без перезапуска, закрывает потоки предыдущего поколения маршрута и обрабатывает DIRECT даже при недоступном VLESS. Оба ядра запускаются как дочерние процессы с минимальной конфигурацией из stdin. CorePaths проверяет версии до использования. Приватный SOCKS слушает loopback на свободном порту и требует случайную пару логин/пароль. Локальный шлюз ограничивает число соединений. Проверки работают с семафором, таймаутами и пакетной обработкой результатов. [Настройка sing-box](https://sing-box.sagernet.org/configuration/) · [Mixed inbound](https://sing-box.sagernet.org/configuration/inbound/mixed/) · [Маршрутизация sing-box](https://sing-box.sagernet.org/configuration/route/) · [Настройка Xray](https://xtls.github.io/)

Дочерние ядра Windows входят в Job Object с завершением при закрытии дескриптора. Атомарный файл `config.dpapi` шифруется для текущего пользователя. События сетевых ядер классифицируются по фиксированным признакам. В экспорт отчёта входят статусы, типы транспорта, числовые метрики и категории ошибок. IP проверяется отдельно по кнопке, через прокси по HTTPS. [DPAPI](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)

## Браузеры и границы маршрутизации

Chrome MV3 меняет настройки текущего обычного профиля через `chrome.proxy`. Выбранный фиксированный прокси указывает на один из трёх HTTP-входов. Разрешённый Native Messaging-хост передаёт только статус и изменения правил через именованный канал Windows для локальных клиентов. Имя канала и токен сеанса хранятся под DPAPI. Сайты не имеют управляющего веб-API. [Chrome Proxy API](https://developer.chrome.com/docs/extensions/reference/api/proxy) · [Chrome Native Messaging](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging)

HTTP CONNECT содержит имя узла и порт. Путь HTTPS лежит внутри TLS-соединения, поэтому правила работают по доменам. Chromium также ограничивает URL, доступный PAC при HTTPS. В отдельном профиле Chromium используются SOCKS5 с передачей имени сайта через прокси, запрет QUIC и ограничение WebRTC. Переопределение глобального резолвера Chrome удалено. Это не гарантирует отсутствия фоновых DNS-запросов браузера. В расширении WebRTC получает `disable_non_proxied_udp`. Firefox поддерживает собственный API proxy, а здесь открывается в отдельном управляемом профиле. Итоговое поведение зависит от версии браузера, его политик и сетевых функций. [Сетевой стек Chromium](https://chromium.googlesource.com/chromium/src/+/HEAD/net/docs/proxy.md) · [Firefox proxy](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/API/proxy)
