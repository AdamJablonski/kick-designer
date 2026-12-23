#!/usr/bin/env python3
"""The diagnostic copy of the web lab: serves the live lab from this computer with diag.js added, and
appends what diag.js records to kick-lab-diag.log next to this file. The live site is not changed."""
import http.server, json, os, pathlib, subprocess, sys, threading, time, urllib.error, urllib.request, webbrowser

HERE = pathlib.Path(__file__).resolve().parent
UPSTREAM = os.environ.get('KD_UPSTREAM', 'https://adamjablonski.github.io/kick-designer/')
PORT = int(os.environ.get('KD_PORT', '4180'))
URL = f'http://localhost:{PORT}/'


def append(data):
    with open(HERE / 'kick-lab-diag.log', 'ab') as f:
        f.write(data)


def processes(why):
    """What a page cannot see: Safari's own processes (a new or busy one may be the late tab's) and audio."""
    def run(*cmd):
        try:
            return subprocess.run(cmd, capture_output=True, text=True, timeout=10).stdout.splitlines()
        except (OSError, subprocess.SubprocessError):
            return []
    ps = [l.strip() for l in run('ps', '-axo', 'pid,lstart,%cpu,rss,comm')
          if any(w in l for w in ('WebKit', 'Safari', 'coreaudiod'))]
    entry = {'at': time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime()), 'ev': 'processes', 'why': why,
             'processes': ps, 'audio': [l.strip() for l in run('pmset', '-g', 'assertions') if 'audio' in l.lower()]}
    append((json.dumps(entry) + '\n').encode())


class Lab(http.server.BaseHTTPRequestHandler):
    def reply(self, status, body=b'', kind='text/plain'):
        self.send_response(status)
        self.send_header('Content-Type', kind)
        self.send_header('Content-Length', str(len(body)))
        self.send_header('Cache-Control', 'no-store')
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        path = self.path.split('?')[0].lstrip('/')
        if path == 'diag.js':
            return self.reply(200, (HERE / 'diag.js').read_bytes(), 'text/javascript')
        if '..' in path:
            return self.reply(404)
        try:
            with urllib.request.urlopen(UPSTREAM + path, timeout=30) as r:
                body, kind = r.read(), r.headers.get('Content-Type', 'application/octet-stream')
        except urllib.error.HTTPError as e:
            return self.reply(e.code)
        except OSError as e:
            return self.reply(502, f'cannot reach {UPSTREAM}: {e}'.encode())
        if path in ('', 'index.html'):
            body = body.replace(b'<head>', b'<head><script src="diag.js"></script>', 1)
        self.reply(200, body, kind)

    def do_POST(self):
        n = int(self.headers.get('Content-Length') or 0)
        # only this page may write, and only a modest amount at a time
        if self.path != '/diag-log' or not 0 < n < 1_000_000 or self.headers.get('Origin') not in (None, URL.rstrip('/')):
            return self.reply(404)
        body = self.rfile.read(n)
        append(body)
        self.reply(204)
        for why in (b'page loaded', b'MARK'):
            if why in body:
                processes(why.decode())

    def log_message(self, *args):
        pass


try:
    server = http.server.ThreadingHTTPServer(('127.0.0.1', PORT), Lab)
except OSError:
    print(f'Already running. Opening {URL}')
    webbrowser.open(URL)
    sys.exit()
print(f'Kick Lab diagnostic copy on {URL}\nLog: {HERE / "kick-lab-diag.log"}\nLeave this window open while you use it.')
if '--no-open' not in sys.argv:
    threading.Timer(0.5, webbrowser.open, [URL]).start()
try:
    server.serve_forever()
except KeyboardInterrupt:
    pass
