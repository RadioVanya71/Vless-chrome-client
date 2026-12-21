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

let active = null;
let problem = "";
let timer;
let retryCount = 0;
const installed = chrome.runtime.getManifest();
let reloadCheckAfter = 0;
let checkingReload = false;
let reloading = false;
let queue = Promise.resolve();

function owned(setting) {
  return setting.levelOfControl === "controlled_by_this_extension";
}

function allowed(setting) {
  return owned(setting) || setting.levelOfControl === "controllable_by_this_extension";
}

async function clear() {
  active = null;
  // clear only this extension's preference, restoring any previous settings.
  try {
    await proxy.clear({scope});
  } finally {
    await rtc.clear({scope});
  }
}

// Keep the rule order used by the local HTTP gateway. Only the domain and
// routing decision enter the in-memory PAC. Never interpolate unchecked code.
function sitePolicy(snapshot, port) {
  const valid = snapshot && Array.isArray(snapshot.rules) && ["except", "selected"].includes(snapshot.mode);
  const skip = snapshot?.mode === "selected" ? "Direct" : "Vpn";
  const rules = valid ? snapshot.rules.filter(r => r.enabled && r.action !== skip).map(r => [
    r.domain, r.matching, r.action
  ]) : [];
  const fallback = valid && snapshot.mode === "selected";
  return `function FindProxyForURL(url, host) {
    var rules = ${JSON.stringify(rules)};
    var deny = "HTTPS 127.0.0.1:1";
    var vpn = ${port ? JSON.stringify("PROXY 127.0.0.1:" + port) : "deny"};
    host = host.toLowerCase().replace(/[.]$/, "").replace(/^\\[|\\]$/g, "");
    for (var i = 0; i < rules.length; i++) {
      var domain = rules[i][0], kind = rules[i][1];
      if ((kind !== "Wildcard" && host === domain) ||
          (kind !== "Exact" && host.slice(-domain.length - 1) === "." + domain)) {
        if (rules[i][2] === "Direct") return "DIRECT";
        return rules[i][2] === "Vpn" ? vpn : deny;
      }
    }
    return ${fallback ? '"DIRECT"' : "deny"};
  }`;
}

function policyMatches(value, data) {
  return value?.mode === "pac_script" && value.pacScript?.mandatory === true
    && value.pacScript.data === data;
}

async function protect() {
  active = null;
  const data = sitePolicy(snapshot || (await chrome.storage.session.get("snapshot")).snapshot);
  const current = await proxy.get({incognito: false});
  if (!owned(current) || !policyMatches(current.value, data)) {
    await proxy.set({scope, value: {mode: "pac_script", pacScript: {mandatory: true, data}}});
    const actual = await proxy.get({incognito: false});
    if (!owned(actual) || !policyMatches(actual.value, data)) throw new Error("Chrome не подтвердил блокировку.");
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
  if (replyScope !== mode) {
    // Wait for this scope's listener and rules. Don't publish its port early.
    if (kill) {
      snapshot = {mode: "http", rules: []};
      await chrome.storage.session.set({snapshot});
      if (!armed) await chrome.storage.local.set({armed: true});
      await protect();
    }
    return;
  }
  const next = Array.isArray(latest.rules) ? {mode, rules: latest.rules} : {mode: "http", rules: []};
  if (kill) {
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
  // For selected sites, let Chrome handle ordinary traffic itself (including
  // its normal DNS). VPN rules have exactly one proxy, with no DIRECT fallback.
  const data = mode === "selected" ? sitePolicy(next, target) : null;
  const matches = value => {
    if (data) return policyMatches(value, data);
    const rule = value?.rules?.singleProxy;
    return value?.mode === "fixed_servers" && rule?.scheme === "http"
      && rule.host === "127.0.0.1" && rule.port === target;
  };
  if (owned(settings) && owned(privacy) && privacy.value === "disable_non_proxied_udp" &&
      matches(settings.value)) {
    active = target;
    return;
  }
  active = null;
  await rtc.set({scope, value: "disable_non_proxied_udp"});
  try {
    const value = data ? {mode: "pac_script", pacScript: {mandatory: true, data}} :
      {mode: "fixed_servers", rules: {
        singleProxy: {scheme: "http", host: "127.0.0.1", port: target},
        bypassList: ["<-loopback>"]
      }};
    await proxy.set({scope, value});
    const actual = await proxy.get({incognito: false});
    if (!owned(actual) || !matches(actual.value)) {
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
const unavailable = "Нет связи с vless-native-host.exe. Проверьте настройку Chrome в клиенте и журнал защиты Windows. Если запуск запрещён, обратитесь к администратору.";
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
  const request = {command: "sync", scope: siteScope, applied_port: active || null};
  // Older hosts reject unknown fields. Negotiate on the first heartbeat.
  if (latest?.client_version) request.extension_version = installed.version;
  return native(request);
}
function poll() {
  if (port) sync().catch(() => {});
}

// The sync heartbeat already runs with the popup closed. A badge must never
// delay proxy reconciliation or wake the Windows client just to check GitHub.
let badgeVersion;
function updateBadge(version = "", reload = false) {
  const key = reload ? "reload" : version;
  if (key === badgeVersion) return;
  badgeVersion = key;
  chrome.action.setBadgeText({text: reload ? "↻" : version ? "↑" : ""});
  chrome.action.setTitle({title: reload ? "Onyx VPN · Перезагрузите расширение" :
    version ? "Onyx VPN · Доступно обновление " + version : "Onyx VPN"});
}

function needsReload(version) {
  return !!installed.key && !installed.update_url && typeof version === "string" &&
    version.localeCompare(installed.version, "en", {numeric: true}) > 0;
}

// Never drop a live proxy, a fail-closed policy or an open editor. The version
// and key must match the unpacked files actually served by this extension.
async function autoReload(reply) {
  const version = reply.client_version;
  if (!needsReload(version) || reloading || checkingReload || Date.now() < reloadCheckAfter) return;
  const idle = () => latest === reply && reply.can_reload === true && !reply.use_proxy &&
    !reply.error && active === 0 && !blocked && !problem && !pending.length;
  if (!idle() || !chrome.runtime.getContexts) return;
  checkingReload = true;
  reloadCheckAfter = Date.now() + 5000;
  try {
    const {armed} = await chrome.storage.local.get("armed");
    if (armed || (await chrome.storage.session.get("attemptedReload")).attemptedReload === version) return;
    const file = await fetch(chrome.runtime.getURL("manifest.json"), {cache:"no-store"});
    const disk = await file.json();
    if (disk.version !== version || disk.key !== installed.key || disk.update_url) return;
    if ((await chrome.runtime.getContexts({contextTypes:["POPUP"]})).length || !idle()) return;
    await chrome.storage.session.set({attemptedReload: version});
    if (!idle()) {
      await chrome.storage.session.remove("attemptedReload");
      return;
    }
    reloading = true;
    chrome.runtime.reload();
  } catch {
    // The popup and Windows client also offer a manual reload.
  } finally {
    checkingReload = false;
  }
}

function connect() {
  if (port) return;
  let responded = false;
  const connection = chrome.runtime.connectNative(host);
  port = connection;
  connection.onMessage.addListener(reply => {
    if (port !== connection) return;
    responded = true;
    retryCount = 0;
    const item = pending.shift();
    if (item && item.command !== "sync") {
      item.resolve(reply);
      return;
    }
    replyScope = item?.scope ?? siteScope;
    latest = reply;
    const reload = needsReload(reply.client_version);
    updateBadge(reply.update_available, reload);
    update().then(() => {
      item?.resolve(reply);
      if (reload) void autoReload(reply);
    });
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
    // A portable upgrade can replace the host across several reconnects.
    if (responded) retryCount = 0;
    const delay = [2000, 4000, 8000, 16000][retryCount++];
    if (delay) timer = setTimeout(connect, delay);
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
  const emptySelection = mode === "selected" && replyScope === mode && latest?.use_proxy &&
    Array.isArray(latest.rules) && !latest.rules.some(r => r.enabled && r.action === "Vpn");
  return {reply, mode, autostart, kill, emptySelection, blocked: blocked || (!!armed && !active), active: !!active, problem};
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
