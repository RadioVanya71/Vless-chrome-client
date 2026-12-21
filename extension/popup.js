const $ = id => document.getElementById(id);
const scopes = {
  http: "Все сайты",
  selected: "Только выбранные сайты",
  except: "Кроме исключений",
  off: "Прокси Chrome выключен"
};
const notes = {
  http: "Все сайты идут через VPN. Для отдельных адресов выберите один из режимов со списком.",
  selected: "Через VPN идут сайты из списка с пометкой VPN. Остальные сайты открываются напрямую.",
  except: "Сайты с пометкой «Напрямую» обходят VPN. Остальные идут через VPN.",
  off: "Chrome использует прежние настройки. Чтобы снова включить VPN, выберите режим сайтов."
};
let state;
let browser;
let tab = "home";
let pending = 0;
let actions = Promise.resolve();
let refreshing;
let lastList;
let lastSources;
let sourceFilter;
let rules = [];
let rulesMode;
const siteActions = {selected: "Vpn", except: "Direct"};
function visibleRules(all, mode) {
  const action = siteActions[mode];
  return action ? all.filter(r => r.action === action || r.action === "Block") : [];
}
let error = "";
let offlineAttempts = 0;

function el(tag, style, text) {
  const node = document.createElement(tag);
  node.className = style;
  if (text !== undefined) node.textContent = text;
  return node;
}
function button(title, onClick, style = "text") {
  const node = el("button", style, title);
  node.addEventListener("click", onClick);
  return node;
}
function showMessage(text) {
  $("message").textContent = text || "";
  $("message").hidden = !text;
}
async function request(command, args) {
  const answer = await chrome.runtime.sendMessage(command === "mode"
    ? {command, ...args} : {command: "panel", request: {command, ...args}});
  if (!answer || answer.error) throw new Error(answer?.error || "Нет ответа от клиента.");
  browser = answer;
  return answer.reply;
}
function act(work, refresh = true) {
  // Serialize quick taps with the current poll so a late reply cannot revert a newer choice.
  pending++;
  actions = actions.then(async () => {
    error = "";
    try {
      await refreshing;
      await work();
      if (refresh) await load();
    } catch (e) {
      error = e.message;
      if (state) render();
      showMessage(error);
    } finally {
      pending--;
    }
  });
  return actions;
}
function send(command, args) {
  return act(() => request(command, args));
}
function load() {
  refreshing = request("dashboard").then(reply => {
    if (!reply.dashboard) throw new Error("Обновите клиент Windows.");
    state = reply.dashboard;
    offlineAttempts = 0;
    if (tab === "offline") switchTab("home");
    $("settings").disabled = false;
    document.querySelector("nav").inert = false;
    render();
  }).catch(reason => {
    state = undefined;
    $("upgrade").hidden = true;
    $("reloadHint").hidden = true;
    switchTab("offline");
    offlineAttempts++;
    const launchFailed = reason.message?.startsWith("vless-chrome-client.exe — ");
    if (launchFailed) offlineAttempts = 5;
    $("recovery").textContent = launchFailed ? reason.message : offlineAttempts < 5
      ? "Восстанавливаем связь с Onyx VPN…"
      : reason.message || "Откройте Onyx VPN для Windows и нажмите «Повторить».";
    chrome.storage.local.get("armed").then(({armed}) => { $("guard").hidden = !armed; });
    showMessage("");
  });
  return refreshing;
}

function switchTab(name) {
  tab = name;
  document.querySelectorAll("main section").forEach(section => {
    section.hidden = section.id !== name;
  });
  document.querySelectorAll("nav button").forEach(node => {
    if (node.dataset.tab === name) node.setAttribute("aria-current", "page");
    else node.removeAttribute("aria-current");
  });
  $("settings").setAttribute("aria-pressed", name === "preferences");
  $("settings").disabled = name === "offline";
  document.querySelector("nav").hidden = name === "offline";
  error = "";
  showMessage("");
  if (name === "sites") {
    $("sites").inert = true;
    act(async () => {
      try { showRules(await request("status")); }
      finally { $("sites").inert = false; }
    });
  }
  if (name !== "subs") lastSources = null;
  if (name === "subs" && !state?.subscriptions.length) $("link").focus();
  else $("link").value = "";
}

function rate(value) {
  let index = 0;
  while (value >= 1024 && index < 3) {
    value /= 1024;
    index++;
  }
  return value.toLocaleString("ru", {maximumFractionDigits: index && value < 100 ? 1 : 0})
    + " " + ["Б", "КБ", "МБ", "ГБ"][index] + "/с";
}
function profileName(name) {
  // Render regional indicators as country codes even without a flag font on Windows.
  const parts = name.trim().match(/^([\u{1F1E6}-\u{1F1FF}]{2}|[A-Z]{2}(?=\s))\s*(.+)$/u);
  if (!parts) return ["", name];
  const code = [...parts[1]].map(c => c.length === 1 ? c : String.fromCharCode(c.codePointAt(0) - 0x1f1e6 + 65));
  return [code.join(""), parts[2]];
}
function drawServers(locked) {
  const {mode, servers, primary, current} = state;
  const query = $("search").value.trim().toLowerCase();
  const key = JSON.stringify([servers, query, mode, primary, current, state.desired, locked]);
  if (key === lastList) return;
  lastList = key;
  const auto = mode !== "Manual";
  $("consent").hidden = !auto || !servers.length;
  const total = servers.filter(s => s.auto).length;
  $("consent").querySelector("span").textContent = mode === "Backup"
    ? "Отметьте резерв и выберите основной" : "Для автовыбора · " + total + " из " + servers.length;
  $("bulk").textContent = total === servers.length ? "Снять все" : "Выбрать все";
  $("bulk").disabled = locked || (state.desired && total === servers.length);
  const items = [];
  for (const s of servers) {
    const [code, name] = profileName(s.name);
    if (query && !(code + " " + name).toLowerCase().includes(query)) continue;
    const chosen = (mode === "Automatic" ? current : primary) === s.id;
    const row = el("div", "server" + (chosen ? " chosen" : ""));
    const toggle = () => send("set_auto", {id: s.id, enabled: !s.auto});
    if (auto) {
      const check = el("input", "");
      check.type = "checkbox";
      check.checked = s.auto;
      check.disabled = locked;
      check.setAttribute("aria-label", "Автовыбор · " + s.name);
      check.addEventListener("change", () => { check.checked = s.auto; toggle(); });
      row.append(check);
    }
    const select = button("", mode === "Automatic" ? toggle : () => send("select", {id: s.id}), "grow");
    select.disabled = locked || (mode === "Backup" && !s.auto);
    select.title = s.name;
    select.dataset.id = s.id;
    select.setAttribute("aria-pressed", mode === "Automatic" ? s.auto : chosen);
    if (code) select.append(el("span", "badge", code));
    select.append(el("span", "cut grow", name));
    const delay = s.checking ? "…" : s.ms != null ? s.ms + " мс" : s.failed ? "Сбой" : "—";
    select.append(el("span", "delay" + (s.checking ? "" : s.failed ? " failed" : s.ms != null ? " measured" : ""), delay));
    row.append(select);
    items.push(row);
  }
  const list = $("servers");
  const focus = list.contains(document.activeElement) && document.activeElement.dataset.id;
  const scroll = list.scrollTop;
  list.replaceChildren(...items);
  list.hidden = items.length === 0;
  list.scrollTop = scroll;
  if (focus) list.querySelector('[data-id="' + CSS.escape(focus) + '"]')?.focus({preventScroll: true});
  $("empty").hidden = items.length > 0;
  $("empty").querySelector("p").textContent = servers.length ? "Серверы не найдены" : "Добавьте подписку или ссылку VLESS";
  $("empty").querySelector("button").hidden = !!servers.length;
}

function render() {
  const {mode, desired, main, ready, connected, servers, current, primary, checking} = state;
  if (sourceFilter !== state.selected_subscription) {
    sourceFilter = state.selected_subscription;
    $("search").value = "";
    $("servers").scrollTop = 0;
  }
  const locked = desired && !main;
  const enabled = desired && main && browser.mode !== "off";
  const online = enabled && connected && browser.active && !browser.problem;
  const selected = servers.find(s => s.id === (current || (mode !== "Automatic" && primary)));
  const title = selected ? profileName(selected.name).filter(Boolean).join("  ") :
    !servers.length ? "Добавить сервер" : mode === "Automatic" ? "Автовыбор" : "Выберите сервер";
  const status = locked ? "Открыто отдельное окно" : online ? "Подключено" :
    !enabled ? "Отключено" : state.auto_blocked ? "Нет выхода по стране" : browser.problem ? "Прокси недоступен" :
    selected?.failed || (mode !== "Manual" && !selected && servers.some(s => s.auto) && servers.filter(s => s.auto).every(s => s.failed))
      ? "Нет ответа от сервера" : "Подключение…";
  $("hero").dataset.state = online ? "on" : enabled ? "wait" : "off";
  $("status").textContent = status;
  $("server").textContent = title;
  $("server").title = title;
  $("scope").textContent = locked ? "Отключите его в клиенте" :
    browser.mode === "selected" && browser.emptySelection ? "Добавьте сайты во вкладке «Сайты»" : scopes[browser.mode];
  const action = enabled ? "Отключить" : servers.length ? "Подключить" : "Добавить сервер";
  $("power").disabled = locked || (!enabled && !ready && !!servers.length);
  $("power").title = action;
  $("power").setAttribute("aria-label", action);
  $("ping").textContent = (selected?.ms ?? "—") + " мс";
  $("down").textContent = rate(enabled ? state.download : 0);
  $("up").textContent = rate(enabled ? state.upload : 0);
  document.querySelectorAll("[data-mode]").forEach(node => {
    node.disabled = locked;
    node.setAttribute("aria-pressed", node.dataset.mode === mode);
  });
  $("check").disabled = checking || !ready || !servers.length;
  $("check").querySelector("span").textContent = checking ? "Проверка…" : "Проверить";
  if (document.activeElement !== $("mode") || !pending) $("mode").value = browser.mode;
  drawAutoPreferences();
  $("guard").hidden = !browser.blocked;
  $("kill").checked = browser.kill;
  $("autostart").checked = browser.autostart;
  const empty = browser.mode === "selected" && !rules.some(r => r.enabled && r.action === "Vpn");
  $("explain").textContent = empty
    ? "Для VPN пока ничего не выбрано. Добавьте сайт ниже. Остальные сайты открываются напрямую."
    : notes[browser.mode];
  $("includeRow").hidden = browser.mode === "except";
  $("siteForm").hidden = $("siteRules").hidden = !siteActions[browser.mode] || rulesMode !== browser.mode;
  $("add").textContent = browser.mode === "except" ? "В исключения" : "Добавить в VPN";
  $("version").textContent = "Версия " + state.version + (state.background ? " · В фоне" : " · Окно открыто");
  $("show").hidden = !state.background;
  drawUpdate();
  showMessage(error || browser.problem || state.update?.error || (!ready &&
    (state.core_issues?.join(" · ") || "Проверьте порты и сетевые ядра в клиенте Windows.")));
  drawServers(locked);
  drawSources();
}

// A portable update also replaces the unpacked files. Offer a reload only
// when this very folder already contains the new matching manifest.
const running = chrome.runtime.getManifest();
let checkingFolder = false;
let nextFolderCheck = 0;
let reloadVersion;
async function checkFolder(version) {
  checkingFolder = true;
  nextFolderCheck = Date.now() + 4000;
  try {
    const file = await fetch(chrome.runtime.getURL("manifest.json"), {cache: "no-store"});
    const disk = await file.json();
    if (!disk.update_url && disk.version === version && disk.key === running.key && state?.version === version) {
      reloadVersion = version;
      drawUpdate();
    }
  } catch {
    // Keep the manual repair path visible even if Chrome cannot read the folder.
  } finally {
    checkingFolder = false;
  }
}
function drawUpdate() {
  const button = $("upgrade");
  const offer = state.update;
  const outdated = !running.update_url && running.key &&
    state.version.localeCompare(running.version, "en", {numeric: true}) > 0;
  const reload = !offer && outdated;
  const wait = reload && (state.desired || browser.active || browser.blocked || browser.problem);
  if (reload && reloadVersion !== state.version && !checkingFolder && Date.now() >= nextFolderCheck) {
    checkFolder(state.version);
  }
  $("reloadHint").hidden = !reload;
  if (reload) {
    $("reloadHint").textContent = wait
      ? "Расширение устарело. Отключите VPN перед перезагрузкой."
      : reloadVersion === state.version ? "Новая версия готова. Перезагрузите расширение."
      : "Откройте «Настроить Chrome» в приложении и нажмите ⟳ на карточке Onyx VPN.";
  }
  button.hidden = !offer && !reload;
  if (button.hidden) return;
  button.disabled = !!offer?.busy || wait;
  button.title = reload ? (wait ? "Сначала отключите VPN" : "Применить новую версию расширения") :
    state.importing ? "Дождитесь обновления подписок" :
    "Доступно обновление Onyx VPN. Клиент Windows перезапустится сам.";
  button.querySelector("span").textContent = reload ? (reloadVersion === state.version ? "Перезагрузить" : "Расширения") :
    offer.installing ? "Обновляем…" : "Обновить до " + offer.version;
}

$("upgrade").onclick = () => {
  if (!state || $("upgrade").disabled) return;
  const version = state.update?.version;
  if (!version) {
    if (state.desired || browser.active || browser.blocked || browser.problem) return;
    if (reloadVersion === state.version) chrome.runtime.reload();
    else openExtensions();
    return;
  }
  $("upgrade").disabled = true;
  act(async () => {
    await request("install_update", {version});
    // Stop dashboard polls while the client exits and replaces the native host.
    window.close();
  }, false);
};

function drawAutoPreferences() {
  const {auto_options: prefs, desired, anchor_country: country} = state;
  if (!prefs) return;
  const speed = prefs.strategy === "Speed";
  $("strategy").value = prefs.strategy;
  $("countryLock").checked = prefs.lock_country;
  $("distant").checked = prefs.allow_distant;
  $("distantRow").hidden = speed || prefs.lock_country;
  $("strategyInfo").textContent = {
    Stable: "Сохраняет рабочий сервер при высоком пинге. При новом запуске пробует его первым.",
    Balanced: "Ищет более быстрый сервер поблизости при устойчивом росте задержки.",
    Speed: "Выбирает по задержке. Без фиксации страны возможен переход в любую страну."
  }[prefs.strategy];
  const info = $("countryInfo");
  info.hidden = speed && !prefs.lock_country;
  info.textContent = (country ? "Исходная страна · " + country + ". " : "") +
    (prefs.lock_country ? "Только подтверждённая страна. " :
      prefs.allow_distant ? "" : "При сбое доступны исходная страна и её сухопутные соседи. ") +
    "IP.SB проверяет выход через VPN. Провайдер может менять IP даже на одном сервере.";
  $("forgetExit").hidden = !state.remembered && !country;
  $("disconnectHint").hidden = !desired;
  for (const id of ["strategy", "countryLock", "distant", "forgetExit"]) $(id).disabled = desired;
}
for (const id of ["strategy", "countryLock", "distant"]) {
  $(id).onchange = () => send("auto_preferences", {options: {
    strategy: $("strategy").value, lock_country: $("countryLock").checked,
    allow_distant: $("distant").checked
  }});
}
$("forgetExit").onclick = () => send("forget_exit");

function drawSources() {
  const {subscriptions, importing, notice} = state;
  $("notice").textContent = importing ? "Загрузка серверов…" : notice || "";
  $("send").disabled = importing;
  $("refresh").disabled = importing || !subscriptions.length;
  const locked = importing || state.desired;
  const key = JSON.stringify([subscriptions, importing, state.desired, state.selected_subscription, state.source_choice]);
  if (key === lastSources) return;
  lastSources = key;
  const title = (source, i) => (i + 1) + " · " + (source.name.trim() || "Подписка");
  $("sourceHint").hidden = !state.desired || !subscriptions.length;
  for (const select of [$("source"), $("sourceList")]) {
    select.hidden = !state.source_choice;
    select.replaceChildren(new Option("Все серверы", ""),
      ...subscriptions.map((source, i) => new Option(title(source, i), source.id)));
    select.value = state.selected_subscription || "";
    select.disabled = locked;
    select.title = state.desired ? "Сначала отключите VPN" : "Выбрать подписку";
    select.onchange = () => send("select_subscription", {id: select.value || null});
  }
  $("sources").replaceChildren(...subscriptions.map((source, i) => {
    const card = el("div", "card");
    const row = el("div", "row");
    const info = el("div", "grow");
    const name = title(source, i);
    const when = source.updated ? new Date(source.updated * 1000).toLocaleString("ru", {
      day: "numeric", month: "short", hour: "2-digit", minute: "2-digit"
    }) : "Пока нет обновлений";
    info.append(el("div", "cut", name), el("div", "sub", "Серверов " + source.count + " · " + when));
    const refresh = button("Обновить", () => send("refresh", {id: source.id}));
    refresh.disabled = importing;
    const remove = button("Удалить", () => {
      remove.hidden = true;
      const ask = el("div");
      const actions = el("div", "row");
      const cancel = button("Отмена", () => { ask.remove(); remove.hidden = false; remove.focus(); });
      const confirm = button("Да, удалить", () => {
        confirm.disabled = true;
        lastSources = null;
        send("delete_subscription", {id: source.id});
      }, "danger");
      actions.append(cancel, confirm);
      ask.append(el("p", "confirm", "Удалить подписку и её серверы (" + source.count + ")?"), actions);
      card.append(ask);
      cancel.focus();
      ask.scrollIntoView({block: "nearest"});
    }, "danger");
    remove.disabled = locked;
    row.append(info, refresh, remove);
    card.append(row);
    return card;
  }));
  if (!subscriptions.length) $("sources").append(el("p", "sub", "Здесь появятся добавленные подписки."));
}

function showRules(reply) {
  rulesMode = browser.mode;
  rules = visibleRules(reply.rules, rulesMode);
  $("sharedBlocks").hidden = !rules.some(r => r.action === "Block");
  $("rules").value = JSON.stringify(rules, null, 2);
  const actions = {Vpn: "VPN", Block: "Блокировка", Direct: "Напрямую"};
  $("domains").replaceChildren(...rules.map((r, i) => {
    const row = el("div", "row");
    const label = (r.matching === "Wildcard" ? "*." : "") + r.domain;
    const remove = button("×", () => replaceRules(rules, i));
    remove.setAttribute("aria-label", "Удалить " + label);
    const name = el("span", "cut grow", label);
    name.title = r.matching === "Domain" ? label + " и поддомены" : label;
    row.append(name, el("span", "sub", r.enabled ? actions[r.action] : "Отключено"), remove);
    return row;
  }));
  if (!rules.length) $("domains").append(el("p", "sub", "Список пока пуст."));
}
function replaceRules(next, removeIndex = -1) {
  const mode = rulesMode;
  const before = rules;
  return act(async () => {
    const action = siteActions[mode];
    if (!action || next.some(r => r?.action !== action && r?.action !== "Block")) {
      throw new Error("Для этого режима допустимы только " + action + " и Block.");
    }
    const current = await request("status");
    if (browser.mode !== mode || JSON.stringify(visibleRules(current.rules, mode)) !== JSON.stringify(before)) {
      showRules(current);
      throw new Error("Список изменился. Проверьте его и повторите действие.");
    }
    // Preserve the other list, including its order relative to shared blocks.
    const merged = [];
    let index = 0;
    for (const rule of current.rules) {
      if (rule.action !== action && rule.action !== "Block") merged.push(rule);
      else if (index < next.length) {
        if (index !== removeIndex) merged.push(next[index]);
        index++;
      }
    }
    merged.push(...next.slice(index));
    showRules(await request("replace_rules", {rules: merged}));
  });
}

document.querySelectorAll("[data-tab]").forEach(node => {
  node.onclick = () => switchTab(node.dataset.tab);
});
document.querySelectorAll("[data-mode]").forEach(node => {
  node.onclick = () => send("set_mode", {mode: node.dataset.mode});
});
$("settings").onclick = () => switchTab(tab === "preferences" ? "home" : "preferences");
$("show").onclick = () => send("show_client");
$("kill").onchange = () => send("mode", {kill: $("kill").checked});
$("release").onclick = async () => {
  const result = await chrome.runtime.sendMessage({command: "release"});
  if (result.error || result.problem) return showMessage(result.error || result.problem);
  $("guard").hidden = true;
  if (state) await load();
};
$("autostart").onchange = () => send("mode", {autostart: $("autostart").checked});
function openExtensions() {
  chrome.tabs.create({url: "chrome://extensions/"});
}
$("manage").onclick = openExtensions;
$("retry").onclick = () => {
  offlineAttempts = 0;
  act(() => {});
};
$("power").onclick = () => {
  if (state.desired && browser.mode !== "off") return send("disconnect");
  if (!state.servers.length) return switchTab("subs");
  send("connect");
};
$("search").oninput = () => { if (state) drawServers(state.desired && !state.main); };
$("bulk").onclick = () => send("set_auto", {id: null, enabled: !state.servers.every(s => s.auto)});
$("check").onclick = () => send("check_all");
$("import").onsubmit = event => {
  event.preventDefault();
  const text = $("link").value.trim();
  if (!text) return;
  $("link").value = "";
  send("import", {text});
};
$("refresh").onclick = () => send("refresh", {id: null});
$("mode").onchange = () => {
  const mode = $("mode").value;
  $("sites").inert = true;
  $("domain").value = "";
  act(async () => {
    try {
      await request("mode", {mode});
      showRules(await request("status"));
    } finally {
      $("sites").inert = false;
    }
  });
};
$("siteForm").onsubmit = event => {
  event.preventDefault();
  const input = $("domain").value.trim();
  let domain;
  try {
    const url = new URL(input.includes("://") ? input : "https://" + input);
    if (!["http:", "https:"].includes(url.protocol) || url.username || url.password ||
        !url.hostname || url.hostname.includes("*")) throw new Error();
    domain = url.hostname.replace(/^\[|\]$/g, "").replace(/\.$/, "");
  } catch {
    return showMessage("Введите домен или ссылку на сайт.");
  }
  const action = siteActions[rulesMode];
  if (!action || $("mode").value !== rulesMode) return;
  const ip = domain.includes(":") || /^[0-9.]+$/.test(domain);
  const matching = !ip && action === "Vpn" && $("include").checked ? "Domain" : "Exact";
  act(async () => {
    // Read the latest rules, including changes made in the desktop window.
    const {rules: current} = await request("status");
    if (siteActions[browser.mode] !== action) throw new Error("Режим изменился. Выберите список заново.");
    const next = current.filter(r => r.action !== action || r.domain !== domain || r.matching !== matching);
    next.unshift({domain, action, matching, enabled: true});
    showRules(await request("replace_rules", {rules: next}));
    $("domain").value = "";
  });
};
$("save").onclick = () => {
  try {
    const next = JSON.parse($("rules").value);
    if (!Array.isArray(next)) throw new Error();
    replaceRules(next);
  } catch {
    showMessage("Проверьте список правил JSON.");
  }
};

$("settings").disabled = true;
document.querySelector("nav").inert = true;
chrome.tabs.query({active: true, currentWindow: true}).then(([active]) => {
  if (!active?.url || !/^https?:\/\//.test(active.url)) return;
  if (!$("domain").value) $("domain").value = new URL(active.url).hostname;
});
async function tick() {
  if (!pending && offlineAttempts < 5) await load();
  setTimeout(tick, offlineAttempts ? 2500 : 1000);
}
tick();
