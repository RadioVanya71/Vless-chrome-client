#!/usr/bin/env python3
"""Hermetic local REALITY/Vision peer. Requires Python, OpenSSL, Cargo, XRAY_BINARY."""
import hashlib
import http.server
import json
import os
from contextlib import contextmanager
from pathlib import Path
import socket
import ssl
import subprocess
import tempfile
import sys
import threading
import time
import urllib.request
import uuid
import zipfile

class Handler(http.server.BaseHTTPRequestHandler):
    timeout = 12

    def handle(self):
        try:
            self.connection.do_handshake()
        except (ssl.SSLError, ConnectionError, TimeoutError):
            # REALITY fallback and invalid certificate tests stop here.
            return
        super().handle()

    def do_GET(self):
        if self.path in ('/panel-subscription', '/panel-second') and hasattr(self.server, 'panel_subscription'):
            body = self.server.panel_subscription
            if self.path == '/panel-second':
                body = body.splitlines()[0]
            self.send_response(200)
            self.send_header('Content-Type', 'text/plain; charset=utf-8')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif self.path == '/vpn-location':
            body = json.dumps(dict(ip="203.0.113.1", country_code="DE", city="Berlin", latitude=52.52, longitude=13.405, asn=64500)).encode()
            self.send_response(200)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif self.path == '/provider':
            if 'Prefer ClashMeta Format' not in self.headers.get('User-Agent', ''):
                self.send_error(406)
                return
            body = self.server.profile
            self.send_response(200)
            self.send_header('Content-Type', 'application/yaml')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif self.path in ('/browser-check', '/selected-check', '/direct-check', '/empty-check'):
            body = b'<html><body>vless-browser-route-verified</body></html>'
            self.send_response(200)
            self.send_header('Content-Type', 'text/html')
            self.send_header('Cache-Control', 'no-store')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif self.path == '/reset-once' and not getattr(self.server, 'reset_seen', False):
            self.server.reset_seen = True
            self.close_connection = True
        elif self.path == '/gateway-retry':
            self.server.probes = getattr(self.server, 'probes', 0) + 1
            self.send_response(503 if self.server.probes == 2 else 204)
            self.send_header('Content-Length', '0')
            self.end_headers()
        elif self.path == '/once':
            self.send_response(503 if getattr(self.server, 'already_tested', False) else 204)
            self.server.already_tested = True
            self.send_header('Content-Length', '0')
            self.end_headers()
        elif self.path == '/stall':
            time.sleep(8)
            self.close_connection = True
        elif self.path == '/unavailable':
            self.send_response(503)
            self.send_header('Content-Length', '0')
            self.end_headers()
        elif self.path == '/success.txt':
            body = b'success\n'
            self.send_response(200)
            self.send_header('Content-Type', 'text/plain')
            self.send_header('Content-Length', str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        else:
            self.send_response(204)
            self.end_headers()
    def log_message(self, *_):
        pass

def free_port():
    with socket.socket() as s:
        s.bind(('127.0.0.1', 0))
        return s.getsockname()[1]


def openssl(*args):
    subprocess.run(['openssl', *args], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def tls_peer_certificate(folder):
    ca, ca_key = folder/'ca.pem', folder/'ca-key.pem'
    key, request, cert = folder/'peer-key.pem', folder/'peer.csr', folder/'peer-cert.pem'
    extensions = folder/'peer-extensions.txt'
    extensions.write_text('basicConstraints=critical,CA:FALSE\n'
                          'extendedKeyUsage=serverAuth\n'
                          'subjectAltName=DNS:localhost,IP:127.0.0.1,DNS:browser.vless.test,DNS:direct.onyx.test\n', encoding='ascii')
    openssl('req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1',
            '-subj', '/CN=VLESS Vision test root', '-addext', 'basicConstraints=critical,CA:TRUE',
            '-addext', 'keyUsage=critical,keyCertSign,cRLSign', '-keyout', str(ca_key), '-out', str(ca))
    openssl('req', '-new', '-newkey', 'rsa:2048', '-nodes', '-subj', '/CN=localhost',
            '-keyout', str(key), '-out', str(request))
    openssl('x509', '-req', '-in', str(request), '-CA', str(ca), '-CAkey', str(ca_key),
            '-CAcreateserial', '-days', '1', '-extfile', str(extensions), '-out', str(cert))
    return ca, cert, key


@contextmanager
def trust_test_ca(ca):
    if os.name != 'nt':
        yield {'SSL_CERT_FILE': str(ca)}
        return
    if os.environ.get('RUNNER_ENVIRONMENT') != 'github-hosted':
        raise RuntimeError('The Windows test CA is only installed on a GitHub-hosted runner')
    thumbprint = hashlib.sha1(ssl.PEM_cert_to_DER_cert(ca.read_text(encoding='ascii'))).hexdigest()
    # The current-user root store can open an interactive confirmation dialog.
    subprocess.run(['certutil', '-f', '-addstore', 'Root', str(ca)], check=True, timeout=30)
    try:
        yield {}
    finally:
        subprocess.run(['certutil', '-delstore', 'Root', thumbprint], check=True, timeout=30)


def main(qq_peer=None, trust_windows_ca=False):
    root = Path(__file__).resolve().parents[1]
    xray = str(Path(os.environ['XRAY_BINARY']).resolve())
    with tempfile.TemporaryDirectory(prefix='vless-e2e-') as temp:
        folder = Path(temp)
        cert, key = folder/'cert.pem', folder/'key.pem'
        openssl('req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1',
                '-subj', '/CN=localhost', '-addext', 'basicConstraints=critical,CA:FALSE',
                '-addext', 'subjectAltName=DNS:localhost,IP:127.0.0.1', '-keyout', str(key),
                '-out', str(cert))
        peer_ca, peer_cert, peer_key = tls_peer_certificate(folder)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.minimum_version = ssl.TLSVersion.TLSv1_3
        context.load_cert_chain(cert, key)
        context.set_alpn_protocols(['h2', 'http/1.1'])
        server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
        # A half-open REALITY fallback must not block accept() for other clients.
        # Handshake in each handler thread instead.
        server.socket = context.wrap_socket(server.socket, server_side=True, do_handshake_on_connect=False)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        web = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
        browser_tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        browser_tls.load_cert_chain(peer_cert, peer_key)
        web.socket = browser_tls.wrap_socket(web.socket, server_side=True, do_handshake_on_connect=False)
        threading.Thread(target=web.serve_forever, daemon=True).start()
        tls_port = server.server_port
        values = dict(line.split(': ', 1) for line in subprocess.check_output([xray, 'x25519'], text=True).splitlines() if ': ' in line)
        public = values.get('Password (PublicKey)', values.get('Password', values.get('PublicKey')))
        private = values['PrivateKey']
        proxy_port, untrusted_port = free_port(), free_port()
        first, vision = str(uuid.uuid4()), str(uuid.uuid4())
        server.profile = f"""proxies:
  - name: Test-DE
    type: vless
    server: localhost
    port: {proxy_port}
    uuid: {vision}
    network: tcp
    tls: true
    flow: xtls-rprx-vision
    servername: localhost
    client-fingerprint: firefox
    reality-opts:
      public-key: {public}
      short-id: abcd
""".encode()
        config = {'dns': {'hosts': {'browser.vless.test': '127.0.0.1'}}, 'log': {'loglevel': 'none'}, 'inbounds': [
            {'listen': '127.0.0.1', 'port': proxy_port, 'protocol': 'vless',
             'settings': {'clients': [{'id': first}, {'id': vision, 'flow': 'xtls-rprx-vision'}], 'decryption': 'none'},
             'streamSettings': {'network': 'tcp', 'security': 'reality', 'realitySettings': {
                 'show': False, 'target': f'127.0.0.1:{tls_port}', 'serverNames': ['localhost'],
                 'privateKey': private, 'shortIds': ['abcd']}}},
            {'listen': '127.0.0.1', 'port': untrusted_port, 'protocol': 'vless',
             'settings': {'clients': [{'id': first}, {'id': vision, 'flow': 'xtls-rprx-vision'}], 'decryption': 'none'},
             'streamSettings': {'network': 'tcp', 'security': 'tls', 'tlsSettings': {'certificates': [
                 {'certificateFile': str(peer_cert), 'keyFile': str(peer_key)}]}}}],
            'outbounds': [{'protocol': 'freedom', 'settings': {'domainStrategy': 'UseIP', 'finalRules': [
                {'action': 'allow', 'network': 'tcp', 'ip': ['127.0.0.1/32'], 'port': f'{tls_port},{web.server_port}'}]}}]}
        if qq_peer is not None:
            config['inbounds'] = config['inbounds'][:1]
            config['outbounds'] = [{'protocol': 'freedom', 'settings': {'redirect': f'127.0.0.1:{tls_port}'}}]
        peer = subprocess.Popen([qq_peer or xray, 'run', '-config', 'stdin:', '-format', 'json'], stdin=subprocess.PIPE,
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            peer.stdin.write(json.dumps(config).encode()); peer.stdin.close()
            deadline = time.monotonic()+5
            while True:
                if peer.poll() is not None:
                    raise RuntimeError('Local Xray exited')
                try:
                    with socket.create_connection(('127.0.0.1', proxy_port), timeout=.2):
                        break
                except OSError:
                    if time.monotonic()>deadline:
                        raise RuntimeError('Local Xray did not bind')
                    time.sleep(.05)
            base = f'@127.0.0.1:{proxy_port}?type=tcp&security=reality&sni=localhost&fp=chrome&pbk={public}&sid=abcd'
            env = dict(os.environ, XRAY_BINARY=xray, VLESS_TEST_CA=str(cert),
                       VLESS_TEST_TARGET=f'https://127.0.0.1:{tls_port}/generate_204',
                       VLESS_QQ_PEER='compatible' if qq_peer else 'modern',
                       VLESS_BROWSER_CA=str(peer_ca),
                       VLESS_BROWSER_TARGET=f'https://browser.vless.test:{web.server_port}/browser-check',
                       VLESS_TEST_URI='vless://'+first+base,
                       VLESS_TEST_VISION_URI='vless://'+vision+base+'&flow=xtls-rprx-vision',
                       VLESS_TEST_UNTRUSTED_URI=f'vless://{first}@127.0.0.1:{untrusted_port}?type=tcp&security=tls&sni=localhost')
            if '--chrome-panel' in sys.argv:
                profiles = [env['VLESS_TEST_URI'] + '#DE Германия',
                            env['VLESS_TEST_VISION_URI'] + '#NL Нидерланды',
                            env['VLESS_TEST_URI'].replace('fp=chrome', 'fp=firefox') + '#FR Франция',
                            env['VLESS_TEST_VISION_URI'].replace('fp=chrome', 'fp=firefox') + '#GB Великобритания']
                web.panel_subscription = '\n'.join(profiles).encode()
                from playwright.sync_api import sync_playwright
                with sync_playwright() as pw:
                    env['VLESS_PANEL_BROWSER'] = pw.chromium.executable_path
                env.update(PYTHONUTF8='1', VLESS_PANEL_PYTHON=sys.executable,
                           VLESS_PANEL_HOME=str(folder / 'trusted-panel'))
                subprocess.run([sys.executable, 'tests/chrome-panel.py'], cwd=root,
                               env=env, check=True, timeout=110)
                with trust_test_ca(peer_ca):
                    subprocess.run(['cargo', 'test', '--locked', '--lib',
                                    'panel_fixture::chrome_with_local_ca',
                                    '--', '--ignored', '--exact', '--nocapture'],
                                   cwd=root, env=env, check=True, timeout=225)
                    if not (root / 'dist/Chrome-panel.png').is_file():
                        raise RuntimeError('Chromium panel fixture did not run')
                return
            if qq_peer is not None:
                subprocess.run(['cargo', 'test', '--locked', '--test', 'e2e', 'reality_and_vision_through_gateway',
                                '--', '--ignored', '--exact'], cwd=root, env=env, check=True)
                return
            subprocess.run(['cargo', 'test', '--locked', '--lib', 'health::',
                            '--', '--ignored', '--test-threads=1', '--skip', 'subscription_to_browser_without_external_proxy'],
                           cwd=root, env=env, check=True)
            tests = ['cargo', 'test', '--locked', '--test', 'e2e', '--', '--ignored', '--test-threads=1',
                     '--skip', 'refreshed_subscription_recovers_tls_vision']
            if not env.get('SING_BOX_BINARY'):
                tests += ['--skip', 'sing_box_reality_vision_via_http_connect']
            subprocess.run(tests, cwd=root, env=env, check=True)
            if sys.platform.startswith('linux') or trust_windows_ca:
                with trust_test_ca(peer_ca) as trust:
                    tls_env = dict(env, **trust,
                                   VLESS_TEST_TLS_VISION_URI=f'vless://{vision}@127.0.0.1:{untrusted_port}?type=tcp&security=tls&sni=localhost&flow=xtls-rprx-vision#TLS-Vision')
                    subprocess.run(['cargo', 'test', '--locked', '--lib',
                                    'health::standalone::subscription_to_browser_without_external_proxy',
                                    '--', '--ignored', '--exact'], cwd=root, env=tls_env, check=True)
                    subprocess.run(['cargo', 'test', '--locked', '--test', 'e2e',
                                    'refreshed_subscription_recovers_tls_vision',
                                    '--', '--ignored', '--exact'], cwd=root, env=tls_env, check=True)
        finally:
            peer.terminate()
            try:
                peer.wait(timeout=5)
            except subprocess.TimeoutExpired:
                peer.kill(); peer.wait()
            server.shutdown(); server.server_close()
            web.shutdown(); web.server_close()

def fetch_qq_peer(folder):
    windows = os.name == 'nt'
    archive = 'Xray-windows-64.zip' if windows else 'Xray-linux-64.zip'
    digest = ('50e0e08032f3ff4d14c46c9adb3edc7a969fbbbc54a9188cce71378e23ed3eaa' if windows else
              '29ce535b56e207a406ffa1c2d4842dcc410be003eff8ec508bb732abc9f8e385')
    location = Path(folder) / archive
    urllib.request.urlretrieve('https://github.com/XTLS/Xray-core/releases/download/v26.2.6/' + archive, location)
    if hashlib.sha256(location.read_bytes()).hexdigest() != digest:
        raise RuntimeError('Test peer archive checksum mismatch')
    with zipfile.ZipFile(location) as source:
        binary = Path(source.extract('xray.exe' if windows else 'xray', folder))
    binary.chmod(0o700)
    return str(binary)

if __name__ == '__main__':
    main(trust_windows_ca='--trust-test-ca' in sys.argv)
    if '--test-qq-peer' in sys.argv:
        with tempfile.TemporaryDirectory(prefix='qq-peer-') as temp:
            main(fetch_qq_peer(temp))
