import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:http";
import { chmod, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const extension = fileURLToPath(new URL("../extension", import.meta.url));
const temp = await mkdtemp(join(tmpdir(), "vless-extension-test-"));
const userData = join(temp, "browser");
const host = "com.radiovanya.vless_client";
const origin = "chrome-extension://bmpdgpekoecdllipaagnmnmgipmfpphk/";
const ports = {};
const servers = [];
const sockets = [];
let chromium;

async function eventually(check) {
  for (let attempt = 0; attempt < 120; attempt++) {
    try {
      const result = await check();
      if (result) return result;
    } catch (error) {
      if (attempt === 119) throw error;
    }
    await sleep(100);
  }
  throw new Error("Timed out waiting for the browser");
}

async function page(endpoint, url) {
  const response = await fetch(`${endpoint}/json/new?${url}`, {method: "PUT"});
  const target = await response.json();
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  sockets.push(socket);
  await once(socket, "open");
  let id = 0;
  return (method, params) => {
    const request = ++id;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        socket.removeEventListener("message", receive);
        reject(new Error(`Timed out: ${method}`));
      }, 5000);
      function receive(event) {
        const reply = JSON.parse(event.data);
        if (reply.id !== request) return;
        clearTimeout(timer);
        socket.removeEventListener("message", receive);
        if (reply.error) reject(new Error(reply.error.message));
        else resolve(reply.result);
      }
      socket.addEventListener("message", receive);
      socket.send(JSON.stringify({id: request, method, params}));
    });
  };
}

async function evaluate(cdp, expression) {
  const reply = await cdp("Runtime.evaluate", {expression, awaitPromise: true, returnByValue: true});
  if (reply.exceptionDetails) throw new Error(reply.exceptionDetails.exception?.description);
  return reply.result.value;
}

try {
  for (const mode of ["http", "selected", "except", "direct"]) {
    const server = createServer((request, response) => {
      response.setHeader("Content-Type", "text/plain; charset=utf-8");
      response.end(`${mode} ${request.url}`);
    });
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    servers.push(server);
    ports[mode] = server.address().port;
  }
  const executable = join(temp, "fixture.py");
  await writeFile(executable, `#!/usr/bin/env python3
import json, os, struct, sys
from pathlib import Path

length = struct.unpack('<I', sys.stdin.buffer.read(4))[0]
message = json.loads(sys.stdin.buffer.read(length))
rules_file = Path(__file__).with_name('rules.json')
rules = json.loads(rules_file.read_text()) if rules_file.exists() else []
command = message['command']
if command in ('add_domain', 'remove_domain'):
    rules = [r for r in rules if r['domain'] != message['domain']]
    if command == 'add_domain':
        rules.insert(0, {'domain': message['domain'], 'matching': 'Exact', 'action': 'Vpn', 'enabled': True})
elif command == 'replace_rules':
    rules = message['rules']
rules_file.write_text(json.dumps(rules))
reply = json.dumps({'status':'Test client ready','server':'Local test server','core':'sing-box',
                    'ports':json.loads(os.environ['VLESS_TEST_PORTS']),'rules':rules}).encode()
sys.stdout.buffer.write(struct.pack('<I',len(reply)) + reply)
`);
  await chmod(executable, 0o700);
  for (const dir of [
    join(userData, "NativeMessagingHosts"),
    join(temp, "config", "chromium", "NativeMessagingHosts"),
    join(temp, "config", "google-chrome-for-testing", "NativeMessagingHosts"),
  ]) {
    await mkdir(dir, {recursive: true});
    await writeFile(join(dir, `${host}.json`), JSON.stringify({
      name: host, description: "Test fixture", path: executable, type: "stdio", allowed_origins: [origin],
    }));
  }
  chromium = spawn(process.env.CHROMIUM_BINARY || "chromium", [
    "--headless=new", "--no-sandbox", "--disable-background-networking", "--disable-component-update",
    "--no-first-run", "--no-default-browser-check",
    `--user-data-dir=${userData}`, "--remote-debugging-port=0",
    "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
    `--disable-extensions-except=${extension}`, `--load-extension=${extension}`, "about:blank",
  ], {
    env: {...process.env, XDG_CONFIG_HOME: join(temp, "config"), VLESS_TEST_PORTS: JSON.stringify(ports)},
    stdio: ["ignore", "ignore", "ignore"],
  });
  chromium.on("error", (error) => console.error(error));
  const file = await eventually(() => readFile(join(userData, "DevToolsActivePort"), "utf8"));
  const endpoint = `http://127.0.0.1:${file.split("\n")[0]}`;
  const popup = await page(endpoint, "about:blank");
  const opened = await popup("Page.navigate", {url: origin + "popup.html"});
  if (opened.errorText) throw new Error(`Extension popup: ${opened.errorText}`);
  await eventually(async () => {
    const text = await evaluate(popup, "document.body?.innerText");
    if (text?.includes("Test client ready")) return true;
    throw new Error(text || "Extension popup did not load");
  });
  const website = await page(endpoint, "about:blank");
  for (const mode of ["http", "selected", "except"]) {
    await evaluate(popup, `applyMode(${JSON.stringify(mode)})`);
    const setting = await evaluate(popup, 'chrome.proxy.settings.get({incognito:false})');
    assert.equal(setting.levelOfControl, "controlled_by_this_extension");
    assert.equal(setting.value.rules.singleProxy.port, ports[mode]);
    const rtc = await evaluate(popup, 'chrome.privacy.network.webRTCIPHandlingPolicy.get({incognito:false})');
    assert.equal(rtc.value, "disable_non_proxied_udp");
    const url = `http://proxy-fixture.invalid/${mode}`;
    await website("Page.navigate", {url});
    await eventually(async () => (await evaluate(website, "document.body?.textContent"))?.trim() === `${mode} ${url}`);
  }
  await evaluate(popup, 'domain = "fixture.invalid"; document.getElementById("add").click()');
  await eventually(async () => (await evaluate(popup, 'document.getElementById("rules").value')).includes("fixture.invalid"));
  await evaluate(popup, 'document.getElementById("remove").click()');
  await eventually(async () => await evaluate(popup, 'document.getElementById("rules").value') === "[]");
  servers[2].closeAllConnections();
  await new Promise((resolve) => servers[2].close(resolve));
  const unavailable = await website("Page.navigate", {url: `http://127.0.0.1:${ports.direct}/fail-closed`});
  assert.match(unavailable.errorText || "", /ERR_PROXY_CONNECTION_FAILED/);
  await evaluate(popup, 'applyMode("off")');
  assert.equal(await evaluate(popup, "currentMode()"), "off");
  await website("Page.navigate", {url: `http://127.0.0.1:${ports.direct}/`});
  await eventually(async () => (await evaluate(website, "document.body?.textContent"))?.trim() === "direct /");
  console.log("Chromium MV3: native messaging, all three routes, rules, WebRTC, fail-closed and disabling passed");
} finally {
  for (const socket of sockets) socket.close();
  if (chromium && chromium.exitCode === null) {
    chromium.kill();
    await Promise.race([once(chromium, "exit"), sleep(5000)]);
  }
  for (const server of servers) {
    server.closeAllConnections();
    server.close();
  }
  await rm(temp, {recursive: true, force: true});
}
