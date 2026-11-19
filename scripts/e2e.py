#!/usr/bin/env python3
"""Hermetic local REALITY/Vision peer. Requires Python, OpenSSL, Cargo, XRAY_BINARY."""
import http.server
import json
import os
from pathlib import Path
import socket
import ssl
import subprocess
import tempfile
import threading
import time
import uuid

class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == '/browser-check':
            body = b'<html><body>vless-browser-route-verified</body></html>'
            self.send_response(200)
            self.send_header('Content-Type', 'text/html')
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

def main():
    root = Path(__file__).resolve().parents[1]
    xray = str(Path(os.environ['XRAY_BINARY']).resolve())
    with tempfile.TemporaryDirectory(prefix='vless-e2e-') as temp:
        folder = Path(temp)
        cert, key = folder/'cert.pem', folder/'key.pem'
        subprocess.run(['openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '1',
                        '-subj', '/CN=localhost', '-addext', 'basicConstraints=critical,CA:FALSE',
                        '-addext', 'subjectAltName=DNS:localhost,IP:127.0.0.1', '-keyout', str(key),
                        '-out', str(cert)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.minimum_version = ssl.TLSVersion.TLSv1_3
        if os.getenv('TEST_CURVE'):
            context.set_ecdh_curve(os.environ['TEST_CURVE'])
        context.load_cert_chain(cert, key)
        context.set_alpn_protocols(['h2', 'http/1.1'])
        server = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
        server.socket = context.wrap_socket(server.socket, server_side=True)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        web = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Handler)
        threading.Thread(target=web.serve_forever, daemon=True).start()
        tls_port = server.server_port
        values = dict(line.split(': ', 1) for line in subprocess.check_output([xray, 'x25519'], text=True).splitlines() if ': ' in line)
        public = values.get('Password (PublicKey)', values.get('Password', values.get('PublicKey')))
        private = values['PrivateKey']
        proxy_port, untrusted_port = free_port(), free_port()
        first, vision = str(uuid.uuid4()), str(uuid.uuid4())
        config = {'dns': {'hosts': {'browser.vless.test': '127.0.0.1'}}, 'log': {'loglevel': 'none'}, 'inbounds': [
            {'listen': '127.0.0.1', 'port': proxy_port, 'protocol': 'vless',
             'settings': {'clients': [{'id': first}, {'id': vision, 'flow': 'xtls-rprx-vision'}], 'decryption': 'none'},
             'streamSettings': {'network': 'tcp', 'security': 'reality', 'realitySettings': {
                 'show': False, 'target': f'127.0.0.1:{tls_port}', 'serverNames': ['localhost'],
                 'privateKey': private, 'shortIds': ['abcd']}}},
            {'listen': '127.0.0.1', 'port': untrusted_port, 'protocol': 'vless',
             'settings': {'clients': [{'id': first}], 'decryption': 'none'},
             'streamSettings': {'network': 'tcp', 'security': 'tls', 'tlsSettings': {'certificates': [
                 {'certificateFile': str(cert), 'keyFile': str(key)}]}}}],
            'outbounds': [{'protocol': 'freedom', 'settings': {'domainStrategy': 'UseIP', 'finalRules': [
                {'action': 'allow', 'network': 'tcp', 'ip': ['127.0.0.1/32'], 'port': f'{tls_port},{web.server_port}'}]}}]}
        peer = subprocess.Popen([xray, 'run', '-config', 'stdin:', '-format', 'json'], stdin=subprocess.PIPE,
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
                       VLESS_BROWSER_TARGET=f'http://browser.vless.test:{web.server_port}/browser-check',
                       VLESS_TEST_URI='vless://'+first+base,
                       VLESS_TEST_VISION_URI='vless://'+vision+base+'&flow=xtls-rprx-vision',
                       VLESS_TEST_UNTRUSTED_URI=f'vless://{first}@127.0.0.1:{untrusted_port}?type=tcp&security=tls&sni=localhost')
            for fp in ('chrome', 'qq', 'helloqq_11_1'):
                port = free_port()
                out = {'protocol':'vless', 'settings':{'vnext':[{'address':'127.0.0.1','port':proxy_port,'users':[{'id':vision,'encryption':'none','flow':'xtls-rprx-vision'}]}]}, 'streamSettings':{'network':'tcp','security':'reality','realitySettings':{'serverName':'localhost','fingerprint':fp,'password':public,'shortId':'abcd'}}}
                conf = {'log':{'loglevel':'debug','access':'none'},'inbounds':[{'listen':'127.0.0.1','port':port,'protocol':'socks','settings':{'udp':False}}], 'outbounds':[out]}
                with (folder/'client-log').open('w+') as log:
                    child = subprocess.Popen([xray,'run','-config','stdin:','-format','json'],stdin=subprocess.PIPE,stdout=log,stderr=log)
                    try:
                        child.stdin.write(json.dumps(conf).encode()); child.stdin.close()
                        time.sleep(.4)
                        r = subprocess.run(['curl','--noproxy','invalid.test','--socks5-hostname',f'127.0.0.1:{port}','--cacert',str(cert),'--max-time','10','-sS','-o',os.devnull,'-w','%{http_code}',env['VLESS_TEST_TARGET']],capture_output=True,text=True)
                        print('FIXTURE',os.getenv('TEST_CURVE','default'),fp,r.stdout,r.stderr,flush=True)
                        time.sleep(.5)
                    finally:
                        child.terminate(); child.wait(timeout=5)
                    log.seek(0)
                    for line in log:
                        if any(w in line.lower() for w in ('error','fail','reject','panic','tls:', 'reality:', 'curve','x509','handshake')):
                            print(line.strip().replace(private,'[fixture]').replace(vision,'[fixture]')[:1200])
        finally:
            peer.terminate()
            try:
                peer.wait(timeout=5)
            except subprocess.TimeoutExpired:
                peer.kill(); peer.wait()
            server.shutdown(); server.server_close()
            web.shutdown(); web.server_close()

if __name__ == '__main__':
    main()
