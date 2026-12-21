"""Full MV3 -> Native Messaging -> packaged client -> local VLESS peer, in Windows CI."""
from contextlib import contextmanager, ExitStack
from pathlib import Path
import base64
import hashlib
import json
import os
import subprocess
import socket
import sys
import tempfile
import time
import winreg

from playwright.sync_api import sync_playwright, expect

if os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
    raise RuntimeError("Run only on a fresh Windows GitHub-hosted runner")
trusted = "--trusted-fixture" in sys.argv
root = Path(__file__).resolve().parents[1]
app = root / "dist/portable/VLESS-Chrome-Client-Windows-x64"
ext = app / "extension"
manifest = json.loads((ext / "manifest.json").read_text(encoding="utf-8"))
digest = hashlib.sha256(base64.b64decode(manifest["key"])).hexdigest()[:32]
origin = "chrome-extension://" + "".join(chr(97 + int(c, 16)) for c in digest) + "/"
host = "com.radiovanya.vless_client"
target = os.environ["VLESS_BROWSER_TARGET"]
local = target.replace("browser.vless.test", "127.0.0.1").removesuffix("/browser-check")


@contextmanager
def bridge(name, manifest_path):
    key = rf"Software\{name}\NativeMessagingHosts\{host}"
    try:
        existing = winreg.OpenKey(winreg.HKEY_CURRENT_USER, key)
    except FileNotFoundError:
        pass
    else:
        existing.Close()
        raise RuntimeError("Refusing to overwrite an existing registration")
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, key) as handle:
        winreg.SetValueEx(handle, "", 0, winreg.REG_SZ, str(manifest_path))
    try:
        yield
    finally:
        winreg.DeleteKey(winreg.HKEY_CURRENT_USER, key)


def prepare(folder):
    data = folder / "VlessChromeClient"
    data.mkdir(exist_ok=True)
    # Provide a private, local HTTPS probe. The user-facing popup imports the subscription.
    settings = dict(probe_url=local + "/generate_204", auto_updates=False, interval_secs=60)
    env = dict(os.environ, LOCALAPPDATA=str(folder), FIXTURE=json.dumps(dict(settings=settings)))
    if not trusted:
        subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", """
        $ErrorActionPreference = 'Stop'
        Add-Type -AssemblyName System.Security
        $data = [Text.Encoding]::UTF8.GetBytes($env:FIXTURE)
        $sealed = [Security.Cryptography.ProtectedData]::Protect($data, $null, 'CurrentUser')
        [IO.File]::WriteAllBytes((Join-Path $env:LOCALAPPDATA 'VlessChromeClient/config.dpapi'), $sealed)
        """], env=env, check=True, timeout=25)
    path = folder / "bridge.json"
    path.write_text(json.dumps(dict(name=host, description="CI fixture", type="stdio",
                                    path=str(app / "vless-native-host.exe"),
                                    allowed_origins=[origin])), encoding="utf-8")
    return path


def routing(page, port):
    page.wait_for_function("""async port => {
        const proxy = await chrome.proxy.settings.get({incognito:false});
        const rtc = await chrome.privacy.network.webRTCIPHandlingPolicy.get({incognito:false});
        const ours = setting => setting.levelOfControl === "controlled_by_this_extension";
        if (port === 10810) {
            const pac = proxy.value.pacScript;
            return ours(proxy) && ours(rtc) && rtc.value === "disable_non_proxied_udp"
                && proxy.value.mode === "pac_script" && pac?.mandatory === true
                && pac.data.includes("PROXY 127.0.0.1:10810") && pac.data.includes('return "DIRECT";');
        }
        return port ? ours(proxy) && ours(rtc) && rtc.value === "disable_non_proxied_udp"
            && proxy.value.rules?.singleProxy?.port === port
            : !ours(proxy) && !ours(rtc);
    }""", arg=port, timeout=12000)


def verify_ports(page, expected=None):
    # Only the selected gateway is allowed to be listening. This test process
    # isn't an approved browser and must never receive a proxy response.
    for _ in range(50):
        opened = []
        for port in (10808, 10809, 10810, 10811):
            with socket.socket() as client:
                client.settimeout(.4)
                if client.connect_ex(("127.0.0.1", port)) == 0:
                    opened.append(port)
                    if port == expected:
                        client.settimeout(3)
                        try:
                            client.sendall(b"GET http://browser.vless.test/ HTTP/1.1\r\nHost: browser.vless.test\r\n\r\n")
                            assert not client.recv(1), "Unauthorized process received a response"
                        except ConnectionError:
                            pass
        if opened == ([] if expected is None else [expected]):
            return
        page.wait_for_timeout(100)
    raise AssertionError((expected, opened))


def verify(context, page):
    page.goto(origin + "popup.html")
    page.set_default_timeout(20000)
    page.locator("#empty").wait_for()
    assert (folder / "VlessChromeClient/native-session.dpapi").exists()
    routing(page, 0)
    verify_ports(page)
    page.click("#power")
    if not trusted:
        # First use the actual shipping client. A private CA must not be trusted.
        page.fill("#link", local + "/panel-subscription")
        page.click("#send")
        expect(page.locator("#notice")).to_contain_text("Не удалось", timeout=25000)
        page.fill("#link", os.environ["VLESS_TEST_VISION_URI"] + "#NL Test")
        page.click("#send")
        expect(page.locator("#notice")).to_contain_text("Загружено", timeout=8000)
        page.click("nav [data-tab=home]")
        expect(page.locator(".server")).to_have_count(1)
        page.click("#power")
        routing(page, 10809)
        expect(page.locator("#power")).to_have_attribute("aria-label", "Отключить")
        expect(page.locator("#status")).not_to_have_text("Подключено")
        page.click("#power")
        routing(page, 0)
        page.click("#settings")
        expect(page.locator("#version")).to_contain_text("В фоне")
        print("Packaged client launched from the panel, rejected untrusted HTTPS, imported a local link and disconnected")
        return
    page.fill("#link", local + "/panel-subscription")
    page.click("#send")
    expect(page.locator("#notice")).to_contain_text("Загружено", timeout=25000)
    assert page.input_value("#link") == ""
    page.click("#refresh")
    expect(page.locator("#notice")).to_contain_text("Обновлено", timeout=25000)
    page.click("nav [data-tab=home]")
    page.click("nav [data-tab=subs]")
    page.fill("#link", local + "/panel-second")
    page.click("#send")
    expect(page.locator("#sources .card")).to_have_count(2, timeout=25000)
    page.select_option("#sourceList", index=2)
    expect(page.locator(".server")).to_have_count(1)
    page.click("nav [data-tab=home]")
    page.select_option("#source", index=1)
    expect(page.locator(".server")).to_have_count(4)
    page.click("nav [data-tab=subs]")
    second = page.locator("#sources .card").nth(1)
    second.get_by_role("button", name="Удалить", exact=True).click()
    second.get_by_text("Отмена").click()
    expect(page.locator("#sources .card")).to_have_count(2)
    second.get_by_role("button", name="Удалить", exact=True).click()
    second.get_by_text("Да, удалить").click()
    expect(page.locator("#sources .card")).to_have_count(1)
    page.click("nav [data-tab=home]")
    expect(page.locator(".server")).to_have_count(4)
    print("Selected both subscriptions and tested cancelled and confirmed removal")
    page.fill("#search", "Нидерланды")
    expect(page.locator(".server")).to_have_count(1)
    page.click(".server button")
    expect(page.locator("#server")).to_contain_text("Нидерланды")
    page.fill("#search", "")
    page.click("#check")
    page.locator(".measured").first.wait_for(timeout=45000)
    expect(page.locator("#check")).to_be_enabled(timeout=45000)
    page.click("#power")
    expect(page.locator("#status")).to_have_text("Подключено", timeout=45000)
    routing(page, 10809)
    verify_ports(page, 10809)
    # The server label says Netherlands, but the verified tunnel exits in Germany.
    expect(page.locator("#map")).to_have_count(0)
    page.wait_for_function("() => state?.exit_country === 'DE'", timeout=20000)
    assert page.evaluate("document.body.scrollWidth <= 392 && document.body.scrollHeight <= 560")
    assert page.evaluate("""() => {
        const panel = getComputedStyle(document.body);
        const nav = document.querySelector("nav").getBoundingClientRect();
        const root = getComputedStyle(document.documentElement);
        return parseFloat(panel.borderRadius) === 0 && parseFloat(panel.borderWidth) === 0
          && root.backgroundColor === "rgb(14, 19, 30)" && panel.overflow === "hidden"
          && panel.backgroundColor === root.backgroundColor && root.overflow === "hidden"
          && [root,panel].every(s => ["margin","padding","borderWidth"].every(k => parseFloat(s[k]) === 0))
          && document.getElementById("upgrade").hidden
          && nav.left > 0 && nav.bottom < document.body.clientHeight;
    }""")
    # Exercise the conditional header without contacting GitHub or starting an install.
    assert page.evaluate("""() => {
        const button = document.getElementById("upgrade");
        const original = state.update;
        try {
            state.update = {version: "42.0.0", busy: false, installing: false};
            drawUpdate();
            if (button.hidden || button.disabled || !button.innerText.includes("42.0.0")
                || button.getBoundingClientRect().right > document.getElementById("settings").getBoundingClientRect().left
                || document.body.scrollWidth > 392) return false;
            state.update.busy = true;
            drawUpdate();
            return button.disabled;
        } finally {
            state.update = original;
            drawUpdate();
        }
    }""")
    expect(page.locator("#upgrade")).to_be_hidden()
    page.mouse.move(2, 2)
    page.locator("body").screenshot(path=root / "dist/Chrome-panel.png")

    # This DNS name is resolved only by the local VLESS test peer.
    site = context.new_page()
    site.goto(target, timeout=15000)
    expect(site.locator("body")).to_contain_text("vless-browser-route-verified")
    site.close()
    print("Chrome loaded the HTTPS marker through the packaged extension and VLESS peer")
    page.click("#power")
    routing(page, 0)
    expect(page.locator("#status")).to_have_text("Отключено")
    page.click("#settings")
    expect(page.locator("#strategy")).to_have_value("Stable")
    page.select_option("#strategy", "Speed")
    expect(page.locator("#distantRow")).to_be_hidden()
    page.select_option("#strategy", "Balanced")
    expect(page.locator("#distantRow")).to_be_visible()
    page.check("#countryLock")
    expect(page.locator("#distantRow")).to_be_hidden()
    page.select_option("#strategy", "Stable")
    page.click("nav [data-tab=home]")
    page.click("[data-mode=Automatic]")
    page.locator("#bulk").wait_for()
    if not page.locator(".server input:checked").count():
        page.click("#bulk")
    expect(page.locator(".server input:checked").first).to_be_checked()
    page.click("#power")
    expect(page.locator("#status")).to_have_text("Подключено", timeout=45000)
    routing(page, 10809)
    page.click("#settings")
    expect(page.locator("#countryInfo")).to_contain_text("DE")
    expect(page.locator("#countryLock")).to_be_checked()
    expect(page.locator("#strategy")).to_be_disabled()
    print("Chrome verified stable auto policy and country lock using the authenticated VPN exit")
    page.click("nav [data-tab=sites]")
    expect(page.locator("#siteRules")).to_be_hidden()
    page.select_option("#mode", "selected")
    routing(page, 10810)
    verify_ports(page, 10810)
    # Only Chrome resolves direct.onyx.test. Only the VLESS peer resolves
    # browser.vless.test. Distinct paths prevent cached responses masking errors.
    direct = target.replace("browser.vless.test", "direct.onyx.test")
    def check_marker(url):
        site = context.new_page()
        try:
            site.goto(url, timeout=15000)
            expect(site.locator("body")).to_contain_text("vless-browser-route-verified")
        finally:
            site.close()

    expect(page.locator("#explain")).to_contain_text("ничего не выбрано")
    check_marker(direct.replace("browser-check", "empty-check"))
    page.fill("#domain", "https://vless.test/some/path")
    page.click("#add")
    expect(page.locator("#domains")).to_contain_text("vless.test")
    page.wait_for_function("""async () => {
        const proxy = await chrome.proxy.settings.get({incognito:false});
        return proxy.value.pacScript?.data?.includes('["vless.test","Domain","Vpn"]');
    }""")
    check_marker(target.replace("browser-check", "selected-check"))
    check_marker(direct.replace("browser-check", "direct-check"))
    page.select_option("#mode", "except")
    routing(page, 10811)
    page.locator("#domains p").wait_for()
    page.fill("#domain", "browser.vless.test")
    page.click("#add")
    expect(page.locator("#domains")).to_contain_text("browser.vless.test")
    page.select_option("#mode", "selected")
    routing(page, 10810)
    expect(page.locator("#domains")).not_to_contain_text("browser.vless.test")
    expect(page.locator("#rules")).not_to_have_value("")
    check_marker(target.replace("browser-check", "empty-check"))
    page.click("#domains button")
    page.locator("#domains p").wait_for()
    print("Selected mode verified using VPN-only and Chrome-only HTTPS hosts, including an empty list")
    page.select_option("#mode", "except")
    routing(page, 10811)
    verify_ports(page, 10811)
    expect(page.locator("#domains")).to_contain_text("browser.vless.test")
    page.click("#domains button")
    page.locator("#domains p").wait_for()
    page.click("nav [data-tab=home]")
    page.click("#power")
    routing(page, 0)
    expect(page.locator("#status")).to_have_text("Отключено")
    page.click("#settings")
    expect(page.locator("#version")).to_contain_text("В фоне")
    assert page.evaluate("chrome.storage.local.get(null)") == {"mode": "except"}
    verify_ports(page)
    print("Manual and automatic modes, individual ports, unauthorized process refusal and WebRTC restore passed")
    # Simulate the authenticated pipe disappearing, while keeping the browser
    # running. The extension must retain protection, including on popup open.
    page.click("nav [data-tab=home]")
    page.click("#power")
    expect(page.locator("#status")).to_have_text("Подключено", timeout=45000)
    routing(page, 10811)
    session = folder / "VlessChromeClient/native-session.dpapi"
    saved = session.with_suffix(".held")
    session.rename(saved)
    try:
        page.wait_for_function("""async () => {
            const p = await chrome.proxy.settings.get({incognito:false});
            return p.value.mode === 'pac_script' && p.value.pacScript?.mandatory === true
              && p.levelOfControl === 'controlled_by_this_extension';
        }""")
        expect(page.locator("#guard")).to_be_visible(timeout=20000)
        page.click("#release")
        routing(page, 0)
        print("Chrome confirmed mandatory kill switch and offline release")
    finally:
        saved.rename(session)
    expect(page.locator("#status")).to_have_text("Подключено", timeout=20000)
    routing(page, 10811)
    print("Panel recovered without a manual refresh after the native session returned")


with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as temp, ExitStack() as stack:
    folder = Path(os.environ["VLESS_PANEL_HOME"]) if trusted else Path(temp)
    manifest_path = prepare(folder)
    for name in ("Chromium", r"Google\Chrome"):
        stack.enter_context(bridge(name, manifest_path))
    with sync_playwright() as pw:
        browser = pw.chromium.launch_persistent_context(
            Path(temp) / "browser", channel="chromium", headless=True,
            env=dict(os.environ, LOCALAPPDATA=str(folder)),
            viewport=dict(width=392, height=562),
            args=[f"--disable-extensions-except={ext}", f"--load-extension={ext}",
                  "--host-resolver-rules=MAP direct.onyx.test 127.0.0.1"],
            ignore_default_args=["--disable-extensions"])
        page = browser.new_page()
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        try:
            verify(browser, page)
            assert not errors, errors
        except Exception:
            print("Panel", ascii(page.locator("body").inner_text(timeout=3000)[:450]), errors)
            raise
        finally:
            browser.close()
    session = folder / "VlessChromeClient/native-session.dpapi"
    # Browser exit may terminate the entire native process job on Windows.
    for _ in range(0 if trusted else 35):
        if not session.exists():
            break
        time.sleep(1)
