// Only the service worker edits Chrome settings and owns the native port.
// Keeping one native port open avoids launching a new process on every poll.
const host = "com.radiovanya.vless_client";
const scope = "regular_only";
const proxy = chrome.proxy.settings;
const rtc = chrome.privacy.network.webRTCIPHandlingPolicy;
const modes = new Set(["http", "selected", "except", "off"]);
let port;
let latest;
let replyScope;
let siteScope = "http";
let blocked = false;
let snapshot;
let installedPolicy;

let active = null;
let problem = "";
let timer;
let queue = Promise.resolve();

function owned(setting) {
  return setting.levelOfControl === "controlled_by_this_extension";
}

function allowed(setting) {
  return owned(setting) || setting.levelOfControl === "controllable_by_this_extension";
}

async function clear() {
  active = null;
  installedPolicy = null;
  // clear only this extension's preference, restoring any previous settings.
  try {
    await proxy.clear({scope});
  } finally {
    await rtc.clear({scope});
  }
}

// Keep the rule order used by the local HTTP gateway. Only the domain and
// routing decision enter the in-memory PAC. Never interpolate unchecked code.
function emergencyPolicy(snapshot) {
  const valid = snapshot && Array.isArray(snapshot.rules) && ["except", "selected"].includes(snapshot.mode);
  const rules = valid ? snapshot.rules.filter(r => r.enabled).map(r => [
    r.domain, r.matching, r.action === "Direct"
  ]) : [];
  const fallback = valid && snapshot.mode === "selected";
  return `function FindProxyForURL(url, host) {
    var rules = ${JSON.stringify(rules)};
    var deny = "HTTPS 127.0.0.1:1";
    host = host.toLowerCase().replace(/[.]$/, "").replace(/^\\[|\\]$/g, "");
    for (var i = 0; i < rules.length; i++) {
      var domain = rules[i][0], kind = rules[i][1];
      if ((kind !== "Wildcard" && host === domain) ||
          (kind !== "Exact" && host.slice(-domain.length - 1) === "." + domain)) {
        return rules[i][2] ? "DIRECT" : deny;
      }
    }
    return ${fallback ? '"DIRECT"' : "deny"};
  }`;
}

async function protect() {
  active = null;
  const data = emergencyPolicy(snapshot || (await chrome.storage.session.get("snapshot")).snapshot);
  const current = await proxy.get({incognito: false});
  if (!owned(current) || current.value?.mode !== "pac_script" || installedPolicy !== data) {
    await proxy.set({scope, value: {mode: "pac_script", pacScript: {mandatory: true, data}}});
    const actual = await proxy.get({incognito: false});
    if (!owned(actual) || actual.value?.mode !== "pac_script") throw new Error("Chrome не подтвердил блокировку.");
    installedPolicy = data;
  }
  const privacy = await rtc.get({incognito: false});
  if (!owned(privacy) || privacy.value !== "disable_non_proxied_udp") {
    await rtc.set({scope, value: "disable_non_proxied_udp"});
  }
  blocked = true;
}

async function disarm() {
  snapshot = null;
  await chrome.storage.local.remove("armed");
  await chrome.storage.session.remove("snapshot");
  blocked = false;
}

async function reconcile() {
  const {mode = "http", kill = true, armed} = await chrome.storage.local.get(["mode", "kill", "armed"]);
  if (siteScope !== mode) {
    siteScope = mode;
    poll();
  }
  const target = latest?.ports?.[mode];
  const wanted = latest?.use_proxy === true && modes.has(mode) && mode !== "off";
  problem = "";
  if (!wanted || !Number.isInteger(target) || target < 1024 || target > 65535) {
    if (armed && kill && mode !== "off" && latest?.released !== true) {
      await protect();
      return;
    }
    if (armed) await disarm();
    if (active !== 0) {
      await clear();
      active = 0;
    }
    return;
  }
  if (kill) {
    // Never use an empty ruleset from the previous mode as permission
    // to send traffic directly before the split-mode reply arrives.
    const next = replyScope === mode && Array.isArray(latest.rules)
      ? {mode, rules: latest.rules} : {mode: "http", rules: []};
    if (JSON.stringify(next) !== JSON.stringify(snapshot)) {
      snapshot = next;
      await chrome.storage.session.set({snapshot});
    }
    if (!armed) await chrome.storage.local.set({armed: true});
  } else if (armed) await disarm();
  blocked = false;
  const settings = await proxy.get({incognito: false});
  const privacy = await rtc.get({incognito: false});
  if (!allowed(settings) || !allowed(privacy)) {
    throw new Error("Прокси или WebRTC управляется политикой или другим расширением.");
  }
  const rule = settings.value?.rules?.singleProxy;
  if (owned(settings) && owned(privacy) && privacy.value === "disable_non_proxied_udp" &&
      settings.value.mode === "fixed_servers" && rule?.scheme === "http" &&
      rule.host === "127.0.0.1" && rule.port === target) {
    active = target;
    return;
  }
  active = null;
  await rtc.set({scope, value: "disable_non_proxied_udp"});
  try {
    await proxy.set({scope, value: {mode: "fixed_servers", rules: {
      singleProxy: {scheme: "http", host: "127.0.0.1", port: target},
      bypassList: ["<-loopback>"]
    }}});
    // Acknowledge only after Chrome confirms the requested port.
    const actual = await proxy.get({incognito: false});
    const endpoint = actual.value?.rules?.singleProxy;
    if (!owned(actual) || endpoint?.port !== target || endpoint.host !== "127.0.0.1") {
      throw new Error("Chrome не подтвердил включение прокси.");
    }
    active = target;
  } catch (error) {
    if (kill) await protect();
    else await clear();
    throw error;
  }
}

function update() {
  queue = queue.then(reconcile).catch(error => {
    active = null;
    problem = error.message;
  });
  return queue;
}

const panelActions = new Set([
  "auto_preferences", "forget_exit", "select_subscription", "delete_subscription", "dashboard", "connect", "disconnect", "show_client", "select", "set_mode",
  "set_auto", "check_all", "refresh", "import", "status", "add_domain",
  "remove_domain", "replace_rules", "install_update"
]);
const unavailable = "Запустите новую версию клиента Windows и выберите «Настройки → Настроить Chrome».";
// The host reads and responds to messages in order. A dashboard or action
// acknowledgement must never be treated as an instruction to clear the proxy.
const pending = [];
function native(request) {
  return new Promise((resolve, reject) => {
    connect();
    port.postMessage(request);
    pending.push({command: request.command, scope: request.scope, resolve, reject});
  });
}
function sync() {
  return native({command: "sync", scope: siteScope, applied_port: active || null});
}
function poll() {
  if (port) sync().catch(() => {});
}

// The sync heartbeat already runs with the popup closed. A badge must never
// delay proxy reconciliation or wake the Windows client just to check GitHub.
let badgeVersion;
function updateBadge(version = "") {
  if (version === badgeVersion) return;
  badgeVersion = version;
  chrome.action.setBadgeText({text: version ? "↑" : ""});
  chrome.action.setTitle({title: version ? "Onyx VPN · Доступно обновление " + version : "Onyx VPN"});
}

function connect() {
  if (port) return;
  let responded = false;
  const connection = chrome.runtime.connectNative(host);
  port = connection;
  connection.onMessage.addListener(reply => {
    if (port !== connection) return;
    responded = true;
    const item = pending.shift();
    if (item && item.command !== "sync") {
      item.resolve(reply);
      return;
    }
    replyScope = item?.scope ?? siteScope;
    latest = reply;
    updateBadge(reply.update_available);
    update().then(() => item?.resolve(reply));
    clearTimeout(timer);
    timer = setTimeout(poll, 1000);
  });
  connection.onDisconnect.addListener(() => {
    void chrome.runtime.lastError;
    if (port !== connection) return;
    port = null;
    latest = null;
    updateBadge();
    for (const item of pending.splice(0)) item.reject(new Error(unavailable));
    clearTimeout(timer);
    update();
    // A client update retires the running native host. Retry a live port
    // promptly once, keeping the alarm fallback when the host is missing.
    if (responded) timer = setTimeout(connect, 3000);
    chrome.alarms.create("reconnect", {delayInMinutes: 1});
  });
  poll();
}

async function handle(message) {
  let reply = {};
  if (message.command === "release") {
    await disarm();
    await update();
  } else if (message.command === "mode") {
    if (typeof message.kill === "boolean") {
      await chrome.storage.local.set({kill: message.kill});
    }
    if (message.mode !== undefined) {
      if (!modes.has(message.mode)) throw new Error("Неизвестный режим.");
      await chrome.storage.local.set({mode: message.mode});
    }
    if (typeof message.autostart === "boolean") {
      await chrome.storage.local.set({autostart: message.autostart});
    }
    connect();
    await update();
  } else {
    const {request} = message;
    if (!panelActions.has(request?.command)) throw new Error("Неизвестная команда.");
    reply = await native(request);
    if (reply.error) throw new Error(reply.error);
    if (request.command === "connect") {
      const {mode} = await chrome.storage.local.get("mode");
      if (mode === "off") await chrome.storage.local.set({mode: "http"});
    }
    if (["connect", "disconnect", "add_domain", "remove_domain", "replace_rules"].includes(request.command)) {
      await sync();
    }
  }
  const {mode = "http", autostart = false, kill = true, armed} =
    await chrome.storage.local.get(["mode", "autostart", "kill", "armed"]);
  return {reply, mode, autostart, kill, blocked: blocked || (!!armed && !active), active: !!active, problem};
}

chrome.alarms.onAlarm.addListener(alarm => {
  if (alarm.name === "reconnect") connect();
});
chrome.runtime.onMessage.addListener((message, sender, respond) => {
  if (sender.id !== chrome.runtime.id || sender.url !== chrome.runtime.getURL("popup.html") ||
      !["mode", "panel", "release"].includes(message?.command)) return;
  handle(message).then(respond).catch(error => respond({error: error.message || unavailable}));
  return true;
});
chrome.runtime.onInstalled.addListener(connect);
chrome.runtime.onStartup.addListener(async () => {
  connect();
  const {mode, autostart} = await chrome.storage.local.get(["mode", "autostart"]);
  if (autostart !== true || mode === "off") return;
  try {
    const {dashboard} = await native({command: "dashboard"});
    if (dashboard?.ready && dashboard.main && !dashboard.desired) {
      await handle({command: "panel", request: {command: "connect"}});
    }
  } catch {
    // Don't retry failed connections without a user action.
  }
});
connect();
