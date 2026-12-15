// Only the service worker edits Chrome settings and owns the native port.
// Keeping one native port open avoids launching a new process on every poll.
const host = "com.radiovanya.vless_client";
const scope = "regular_only";
const proxy = chrome.proxy.settings;
const rtc = chrome.privacy.network.webRTCIPHandlingPolicy;
const modes = new Set(["http", "selected", "except", "off"]);
let port;
let latest;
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
  // clear only this extension's preference, restoring any previous settings.
  try {
    await proxy.clear({scope});
  } finally {
    await rtc.clear({scope});
  }
}

async function reconcile() {
  const {mode = "http"} = await chrome.storage.local.get("mode");
  const target = latest?.ports?.[mode];
  const wanted = latest?.use_proxy === true && modes.has(mode) && mode !== "off";
  problem = "";
  if (!wanted || !Number.isInteger(target) || target < 1024 || target > 65535) {
    if (active !== 0) {
      await clear();
      active = 0;
    }
    return;
  }
  const settings = await proxy.get({incognito: false});
  const privacy = await rtc.get({incognito: false});
  if (!allowed(settings) || !allowed(privacy)) {
    await clear();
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
    await clear();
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
  "dashboard", "connect", "disconnect", "show_client", "select", "set_mode",
  "set_auto", "check_all", "refresh", "import", "status", "add_domain",
  "remove_domain", "replace_rules"
]);
const unavailable = "Запустите новую версию клиента Windows и выберите «Настройки → Настроить Chrome».";
// The host reads and responds to messages in order. A dashboard or action
// acknowledgement must never be treated as an instruction to clear the proxy.
const pending = [];
function native(request) {
  return new Promise((resolve, reject) => {
    connect();
    port.postMessage(request);
    pending.push({command: request.command, resolve, reject});
  });
}
function sync() {
  return native({command: "sync", applied_port: active || null});
}
function poll() {
  if (port) sync().catch(() => {});
}

function connect() {
  if (port) return;
  const connection = chrome.runtime.connectNative(host);
  port = connection;
  connection.onMessage.addListener(reply => {
    if (port !== connection) return;
    const item = pending.shift();
    if (item && item.command !== "sync") {
      item.resolve(reply);
      return;
    }
    latest = reply;
    update().then(() => item?.resolve(reply));
    clearTimeout(timer);
    timer = setTimeout(poll, 1000);
  });
  connection.onDisconnect.addListener(() => {
    void chrome.runtime.lastError;
    if (port !== connection) return;
    port = null;
    latest = null;
    for (const item of pending.splice(0)) item.reject(new Error(unavailable));
    clearTimeout(timer);
    update();
    chrome.alarms.create("reconnect", {delayInMinutes: 1});
  });
  poll();
}

async function handle(message) {
  let reply = {};
  if (message.command === "mode") {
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
    if (["connect", "disconnect"].includes(request.command)) await sync();
  }
  const {mode = "http", autostart = false} = await chrome.storage.local.get(["mode", "autostart"]);
  return {reply, mode, autostart, active: !!active, problem};
}

chrome.alarms.onAlarm.addListener(alarm => {
  if (alarm.name === "reconnect") connect();
});
chrome.runtime.onMessage.addListener((message, sender, respond) => {
  if (sender.id !== chrome.runtime.id || sender.url !== chrome.runtime.getURL("popup.html") ||
      !["mode", "panel"].includes(message?.command)) return;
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
