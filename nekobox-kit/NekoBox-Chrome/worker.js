"use strict";

const proxy = chrome.proxy.settings;
const rtc = chrome.privacy.network.webRTCIPHandlingPolicy;
const scope = "regular_only";
const limitUDP = "disable_non_proxied_udp";
const owned = setting => setting.levelOfControl === "controlled_by_this_extension";
const editable = setting => owned(setting) || setting.levelOfControl === "controllable_by_this_extension";

function valid({scheme, port}) {
  return ["http", "socks5"].includes(scheme) && Number.isInteger(port) && port >= 1024 && port <= 65535;
}

async function inspect() {
  const [p, r] = await Promise.all([proxy.get({incognito:false}), rtc.get({incognito:false})]);
  const endpoint = p.value?.rules?.singleProxy;
  const active = owned(p) && p.value.mode === "fixed_servers" &&
    endpoint?.host === "127.0.0.1" && valid(endpoint) && owned(r) && r.value === limitUDP;
  const conflict = !editable(p) ? "Прокси" : !editable(r) ? "WebRTC" : "";
  return {
    active: Boolean(active),
    current: active ? {scheme: endpoint.scheme, port: endpoint.port} : null,
    partial: !active && (owned(p) || owned(r)),
    reason: conflict ? conflict + " контролируется политикой Chrome или другим расширением." : ""
  };
}

async function release() {
  // Clear only the preferences registered by this extension.
  const results = await Promise.allSettled([proxy.clear({scope}), rtc.clear({scope})]);
  if (results.some(x => x.status === "rejected")) {
    throw new Error("Не удалось сбросить все настройки. Проверьте их в Chrome.");
  }
}

async function configure({scheme, port}) {
  if (!valid({scheme, port})) throw new Error("Проверьте тип прокси и порт от 1024 до 65535.");
  const state = await inspect();
  if (state.reason) throw new Error(state.reason);
  if (state.active || state.partial) throw new Error("Сначала отключите прежнюю настройку.");
  try {
    await rtc.set({scope, value:limitUDP});
    await proxy.set({scope, value:{mode:"fixed_servers", rules:{
      singleProxy:{scheme, host:"127.0.0.1", port}
    }}});
    const actual = await inspect();
    if (actual.current?.scheme !== scheme || actual.current?.port !== port) {
      throw new Error("Chrome не подтвердил настройки.");
    }
    await chrome.storage.local.set({last:{scheme, port}});
  } catch (error) {
    await release();
    throw error;
  }
}

async function run(message) {
  if (message.action === "enable") await configure(message);
  else if (message.action === "disable") await release();
  else if (message.action !== "status") throw new Error("Неизвестная команда.");
  const state = await inspect();
  const {last} = await chrome.storage.local.get("last");
  return {...state, last: last && valid(last) ? last : null};
}

// Complete changes even if the user closes the popup mid-operation.
let pending = Promise.resolve();
chrome.runtime.onMessage.addListener((message, sender, respond) => {
  if (sender.id !== chrome.runtime.id || sender.url !== chrome.runtime.getURL("popup.html")) return false;
  pending = pending.then(() => run(message)).then(respond, error => respond({error:error.message}));
  return true;
});
