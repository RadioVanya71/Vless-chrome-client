"use strict";
const byId = id => document.getElementById(id);
const scheme = byId("scheme"), port = byId("port"), apply = byId("apply"), reset = byId("reset");
const state = byId("state"), info = byId("info"), error = byId("error");
const promptText = info.textContent;
let active = false;
let busy = false;

async function request(action) {
  if (busy) return;
  busy = true;
  error.textContent = "";
  apply.disabled = reset.disabled = scheme.disabled = port.disabled = true;
  try {
    const result = await chrome.runtime.sendMessage({action, scheme:scheme.value, port:Number(port.value)});
    if (!result || result.error) throw new Error(result?.error || "Нет ответа от Chrome.");
    active = result.active;
    const saved = result.current || result.last;
    if (saved) {
      scheme.value = saved.scheme;
      port.value = saved.port;
    }
    state.className = active ? "on" : "";
    state.textContent = active ? "Прокси настроен в Chrome" :
      result.partial ? "Настройки применены частично" : "Прокси расширения выключен";
    info.textContent = active ? "Chrome использует 127.0.0.1:" + saved.port +
      ". Доступность сервера не проверялась. Перед выходом из NekoBox отключите прокси." : promptText;
    error.textContent = result.reason;
    apply.textContent = active ? "Отключить в Chrome" : "Включить в Chrome";
    apply.disabled = !active && Boolean(result.partial || result.reason);
    scheme.disabled = port.disabled = active || apply.disabled;
    reset.hidden = !result.partial && !result.reason;
    reset.disabled = false;
  } catch (e) {
    state.className = "";
    state.textContent = "Проверьте настройки";
    error.textContent = e.message;
    reset.hidden = false;
    reset.disabled = false;
    info.textContent = "Сброс убирает только настройки этого расширения.";
  } finally { busy = false; }
}

document.querySelector("form").addEventListener("submit", event => {
  event.preventDefault();
  if (!active && (!/^[0-9]{4,5}$/.test(port.value) || +port.value < 1024 || +port.value > 65535)) {
    error.textContent = "Введите порт от 1024 до 65535.";
    port.focus();
    return;
  }
  request(active ? "disable" : "enable");
});
reset.addEventListener("click", () => request("disable"));
request("status");
