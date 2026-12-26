#!/usr/bin/env python3
"""Runs web platform tests in Vein and counts what passes.

wpt.py VEIN WPT_FOLDER [--chrome PATH] [--list] [--jobs N] [--limit SECONDS] FOLDER_OR_FILE..."""
import sys, os, json, subprocess, threading, http.server, re, functools, time
from concurrent.futures import ThreadPoolExecutor

args = sys.argv[1:]
def flag(name, value=False):
    if name in args:
        i = args.index(name); args.pop(i)
        return args.pop(i) if value else True
show, jobs = flag("--list"), int(flag("--jobs", True) or os.cpu_count())
end = time.time() + float(flag("--limit", True) or 1e9)
vein, root, wanted = args[0], os.path.abspath(args[1]), args[2:]
REPORT = """add_completion_callback((tests, status) => { window.__done = JSON.stringify([status.status, status.message, tests.map((t) => [t.name, t.status, t.message])]); });
setup({ output: false });"""
WAIT = "new Promise((r) => { const f = () => window.__done ? r(window.__done) : setTimeout(f, 5); f(); })"

class Server(http.server.SimpleHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_GET(self):
        path = self.path.split("?")[0]
        text = None
        if path == "/resources/testharnessreport.js": text = REPORT
        m = re.match(r"(.*)\.(any|window)(\.worker)?\.html$", path)
        if m and not os.path.exists(root + path):
            js = f"{m[1]}.{m[2]}.js"
            if os.path.exists(root + js):
                meta = "".join(f'<script src="{s}"></script>' for s in re.findall(r"^// META: script=(.*)$", open(root + js, encoding="utf8").read(), re.M))
                if m[3]: text = '<!DOCTYPE html><meta charset=utf-8><script src=/resources/testharness.js></script><script src=/resources/testharnessreport.js></script><script>fetch_tests_from_worker(new Worker(location.pathname.replace(".html", ".js")))</script>'
                else: text = f'<!DOCTYPE html><meta charset=utf-8><script src=/resources/testharness.js></script><script src=/resources/testharnessreport.js></script>{meta}<div id=log></div><script src="{js}"></script>'
        m = re.match(r"(.*)\.any\.worker\.js$", path)
        if m and os.path.exists(root + m[1] + ".any.js"):
            js = m[1] + ".any.js"
            meta = re.findall(r"^// META: script=(.*)$", open(root + js, encoding="utf8").read(), re.M)
            text = 'self.GLOBAL={isWindow:()=>false,isWorker:()=>true,isShadowRealm:()=>false};importScripts("/resources/testharness.js"' + "".join(f',"{s}"' for s in meta) + f',"{js}");done();'
        full = root + path
        if text is None and ".sub." in path and os.path.isfile(full):
            text = open(full, encoding="utf8", errors="replace").read()
            port = str(self.server.server_port)
            for a, b in (("{{host}}", "127.0.0.1"), ("{{ports[http][0]}}", port), ("{{ports[ws][0]}}", port), ("{{location[server]}}", f"http://127.0.0.1:{port}")): text = text.replace(a, b)
        if text is None: return super().do_GET()
        b = text.encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/javascript" if path.endswith(".js") else "text/html")
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

class Threads(http.server.ThreadingHTTPServer):
    request_queue_size = 256
    def handle_error(self, *a): pass
server = Threads(("127.0.0.1", 0), functools.partial(Server, directory=root))
threading.Thread(target=server.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{server.server_port}"

def files():
    for w in wanted:
        full = os.path.join(root, w)
        if os.path.isfile(full) or not os.path.isdir(full): yield w; continue
        for d, dirs, names in os.walk(full):
            dirs[:] = sorted(x for x in dirs if x not in ("resources", "support", "tools", "crashtests"))
            for n in sorted(names):
                p = os.path.relpath(os.path.join(d, n), root)
                if re.search(r"-manual|\.tentative|-ref\.|\.h2\.|\.sub\.h", n) or ".https." in n and "WebCrypto" not in d: continue
                only = n.endswith(".any.js") and re.search(r"^// META: global=(.*)$", open(os.path.join(d, n), encoding="utf8").read(), re.M)
                if n.endswith((".any.js", ".window.js")) and not (only and not re.search(r"\bwindow\b", only[1])): yield p[:-3] + ".html"
                elif n.endswith((".html", ".htm")) and "testharness.js" in open(os.path.join(d, n), encoding="utf8", errors="replace").read(): yield p
                if n.endswith(".any.js") and re.search(r"META: global=.*worker", open(os.path.join(d, n), encoding="utf8").read()): yield p[:-3] + ".worker.html"

def one(p):
    if time.time() > end: return p, None
    try:
        r = subprocess.run([vein, "eval", f"{base}/{p}", WAIT, "--quiet", "--wait", "4000"], capture_output=True, timeout=20)
        out = r.stdout.decode(errors="replace").strip()
        if out.startswith("["): return p, json.loads(out)
        return p, [9, (r.stderr.decode(errors="replace") or "no answer")[:300], []]
    except subprocess.TimeoutExpired: return p, [9, "it did not end", []]

groups, bad = {}, []
with ThreadPoolExecutor(jobs) as pool:
    left = 0
    for p, result in pool.map(one, list(files())):
        if result is None: left += 1; continue
        status, message, tests = result
        g = groups.setdefault("/".join(p.split("/")[:-1]), [0, 0, 0, 0])
        good = sum(t[1] == 0 for t in tests)
        g[0] += good; g[1] += len(tests); g[2] += 1; g[3] += status != 0
        if status: bad.append((p, "FILE", message))
        bad += [(p, t[0], t[2]) for t in tests if t[1]]
total = [sum(g[i] for g in groups.values()) for i in range(4)]
for k, g in sorted(groups.items()): print(f"{g[0]:6} of {g[1]:6} pass in {g[2]:4} files ({g[3]} did not finish)  {k}")
print(f"{total[0]:6} of {total[1]:6} pass in {total[2]:4} files ({total[3]} did not finish)  ALL" + (f", and {left} files were not tried" if left else ""))
if show:
    for p, n, m in bad: print(f"{p} | {n} | {(m or '')[:200]}".replace("\n", " "))
