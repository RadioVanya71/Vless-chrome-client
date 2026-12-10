const host = "com.radiovanya.vless_client";
const scope = "regular_only";
const byId = (id) => document.getElementById(id);
const modeInput = byId("mode");
const rulesInput = byId("rules");
const proxySettings = chrome.proxy.settings;
const webRtc = chrome.privacy.network.webRTCIPHandlingPolicy;
let domain;

async function native(request) {
  let reply;
  try {
    reply = await chrome.runtime.sendNativeMessage(host, request);
  } catch {
    throw new Error("Откройте клиент и проверьте регистрацию расширения.");
  }
  if (!reply || reply.error) throw new Error(reply?.error || "Нет ответа от клиента.");
  return reply;
}

function showStatus(reply) {
  byId("status").textContent = reply.status;
  const server = byId("server");
  server.hidden = !reply.server;
  server.textContent = [reply.server, reply.core].filter(Boolean).join(" · ");
  rulesInput.value = JSON.stringify(reply.rules, null, 2);
}

async function currentMode() {
  const stored = await chrome.storage.local.get("mode");
  const actual = await proxySettings.get({incognito: false});
  return actual.levelOfControl === "controlled_by_this_extension" ? (stored.mode ?? "http") : "off";
}

function controllable(setting) {
  return ["controllable_by_this_extension", "controlled_by_this_extension"].includes(setting.levelOfControl);
}

async function applyMode(mode) {
  const previous = await currentMode();
  if (mode === "off") {
    await proxySettings.clear({scope});
    if (webRtc) await webRtc.clear({scope});
  } else {
    const reply = await native({command: "status"});
    const port = reply.ports?.[mode];
    if (!Number.isInteger(port) || port < 1024 || port > 65535) {
      throw new Error("Локальный порт выбранного режима недоступен.");
    }
    if (!controllable(await proxySettings.get({incognito: false}))) {
      throw new Error("Прокси управляется политикой или другим расширением.");
    }
    if (!webRtc || !controllable(await webRtc.get({incognito: false}))) {
      throw new Error("Браузер ограничил доступ к настройкам WebRTC.");
    }
    await webRtc.set({scope, value: "disable_non_proxied_udp"});
    try {
      await proxySettings.set({
        scope,
        value: {
          mode: "fixed_servers",
          rules: {
            singleProxy: {scheme: "http", host: "127.0.0.1", port},
            bypassList: ["<-loopback>"]
          }
        }
      });
    } catch (error) {
      if (previous === "off") await webRtc.clear({scope});
      throw error;
    }
    showStatus(reply);
  }
  await chrome.storage.local.set({mode});
}

async function checked(work) {
  byId("message").textContent = "";
  const controls = [modeInput, ...document.querySelectorAll("button")];
  for (const control of controls) control.disabled = true;
  try {
    await work();
  } catch (error) {
    byId("message").textContent = error.message;
  } finally {
    for (const control of controls) control.disabled = false;
  }
}

async function refresh() {
  modeInput.value = await currentMode();
  try {
    showStatus(await native({command: "status"}));
  } catch (error) {
    byId("status").textContent = "Клиент недоступен.";
    byId("server").hidden = true;
    throw error;
  }
}

modeInput.addEventListener("change", () => checked(async () => {
  try {
    await applyMode(modeInput.value);
  } finally {
    modeInput.value = await currentMode();
  }
}));
byId("refresh").addEventListener("click", () => checked(refresh));
byId("add").addEventListener("click", () => checked(async () => {
  showStatus(await native({command: "add_domain", domain}));
}));
byId("remove").addEventListener("click", () => checked(async () => {
  showStatus(await native({command: "remove_domain", domain}));
}));
byId("save").addEventListener("click", () => checked(async () => {
  let rules;
  try {
    rules = JSON.parse(rulesInput.value);
  } catch {
    throw new Error("Проверьте синтаксис списка JSON.");
  }
  if (!Array.isArray(rules)) throw new Error("Укажите массив правил JSON.");
  showStatus(await native({command: "replace_rules", rules}));
}));

checked(async () => {
  const [tab] = await chrome.tabs.query({active: true, currentWindow: true});
  if (tab?.url) {
    const url = new URL(tab.url);
    if (["http:", "https:"].includes(url.protocol)) {
      domain = url.hostname;
      byId("current").hidden = false;
      byId("domain").textContent = domain;
    }
  }
  await refresh();
});
