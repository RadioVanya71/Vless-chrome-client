const host = "com.radiovanya.vless_client";
const byId = (id) => document.getElementById(id);
const modeInput = byId("mode");
const rulesInput = byId("rules");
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

async function refresh(mode) {
  const state = await chrome.runtime.sendMessage({command: "mode", mode});
  if (state.mode) modeInput.value = state.mode;
  byId("sync").textContent = state.problem || (state.active
    ? "Прокси Chrome включён"
    : "Прокси расширения выключен");

  try {
    showStatus(await native({command: "status"}));
  } catch (error) {
    byId("status").textContent = "Клиент недоступен.";
    byId("server").hidden = true;
    throw error;
  }
}

modeInput.addEventListener("change", () => checked(() => refresh(modeInput.value)));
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
