// Only the service worker edits Chrome settings. The popup selects a mode.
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
let inFlight = false;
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

function poll() {
  if (!port || inFlight) return;
  inFlight = true;
  port.postMessage({command: "sync", applied_port: active || null});
}

function connect() {
  if (port) return;
  const connection = chrome.runtime.connectNative(host);
  port = connection;
  connection.onMessage.addListener(reply => {
    if (port !== connection) return;
    inFlight = false;
    latest = reply;
    update();
    clearTimeout(timer);
    timer = setTimeout(poll, 1000);
  });
  connection.onDisconnect.addListener(() => {
    void chrome.runtime.lastError;
    if (port !== connection) return;
    port = null;
    latest = null;
    inFlight = false;
    clearTimeout(timer);
    update();
    chrome.alarms.create("reconnect", {delayInMinutes: 1});
  });
  poll();
}

chrome.alarms.onAlarm.addListener(alarm => {
  if (alarm.name === "reconnect") connect();
});
chrome.runtime.onMessage.addListener((message, sender, respond) => {
  if (sender.id !== chrome.runtime.id || message.command !== "mode") return;
  (async () => {
    if (message.mode !== undefined) {
      if (!modes.has(message.mode)) throw new Error("Неизвестный режим.");
      await chrome.storage.local.set({mode: message.mode});
    }
    connect();
    await update();
    const {mode = "http"} = await chrome.storage.local.get("mode");
    respond({mode, active: !!active, problem});
  })().catch(error => respond({problem: error.message}));
  return true;
});
chrome.runtime.onInstalled.addListener(connect);
chrome.runtime.onStartup.addListener(connect);
connect();
