"""Finds out how Vein does on this computer and with real sites. Everything it learns goes into the folder `logs`.

It opens the sites with an empty profile, so it uses no cookies and no sign-in, and it reads nothing outside the project."""
import ctypes, os, re, shutil, signal, subprocess, sys, tempfile, time, urllib.parse

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LOGS = os.path.join(ROOT, "logs")
VEIN = os.path.join(ROOT, "target", sys.argv[1] if len(sys.argv) > 1 else "ship", "vein")
SITES = {"youtube": "https://www.youtube.com/", "x": "https://x.com/i/jf/onboarding/web?mode=login", "wikipedia": "https://en.wikipedia.org/wiki/Blood", "github": "https://github.com/"}
MAC = sys.platform == "darwin"
AGENT = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15 Vein/0.1.0"
report = open(os.path.join(LOGS, "report.txt"), "w") if os.path.isdir(LOGS) or not os.makedirs(LOGS) else None


def say(*a):
    print(*a, flush=True)
    print(*a, file=report, flush=True)


def run(cmd, limit=60, **k):
    """The exit code, the output and the errors. A program that takes too long is stopped."""
    try:
        # In a group of its own, because a page that hangs would keep the pipes open after Vein has ended
        p = subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, start_new_session=True, **k)
        try:
            out, err = p.communicate(timeout=limit)
            code = p.returncode
        except subprocess.TimeoutExpired:
            code = "too slow"
            try:
                os.killpg(p.pid, signal.SIGKILL)
            except OSError:
                p.kill()
            out, err = p.communicate()
        return code, out.decode("utf8", "replace"), err.decode("utf8", "replace")
    except OSError as e:
        return str(e), "", ""


def processes():
    """The Vein processes that run now: number, parent, memory in MB and whether it is a page."""
    out = []
    for line in run(["ps", "-axo", "pid=,ppid=,rss=,args="])[1].splitlines():
        m = re.match(r"\s*(\d+)\s+(\d+)\s+(\d+)\s+(.*)", line)
        if m and re.match(r"(\S*/)?vein( |$)", m[4]):
            out.append((int(m[1]), int(m[2]), int(m[3]) // 1024, "--page" in m[4]))
    return out


def memory():
    say("\n== Memory of the Vein windows that are open")
    all_ = processes()
    if not all_:
        say("no window is open")
    for pid, _, mb, page in all_:
        say(f"{'page' if page else 'browser'} {pid}: {mb} MB resident")
        if MAC:
            say(run(["footprint", str(pid)])[1][:4000])
    return all_


def sandbox():
    say("\n== Sandbox")
    if not MAC:
        say("only checked on a Mac here")
        return
    with tempfile.TemporaryDirectory() as home:
        p = subprocess.Popen([VEIN, "eval", "data:text/html,<p>x", "new Promise(r => setTimeout(r, 6000))", "--profile", home], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(3)
        pages = [x[0] for x in processes() if x[3] and x[1] == p.pid]
        check = ctypes.CDLL("/usr/lib/libSystem.B.dylib").sandbox_check
        check.argtypes, check.restype = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int], ctypes.c_int
        me = os.path.expanduser("~")
        asks = [("read the home folder", b"file-read-data", 1, me), ("read the keychain", b"file-read-data", 1, me + "/Library/Keychains/login.keychain-db"), ("write a file", b"file-write-create", 1, me + "/vein-test"), ("read the users", b"file-read-data", 1, "/etc/passwd"), ("start a program", b"process-exec*", 1, "/bin/ls"), ("open a connection", b"network-outbound", 0, None)]
        say("pages found:", len(pages))
        for who, pid in [("this checker", os.getpid())] + [("page", x) for x in pages]:
            say(f"{who}: {'locked down' if check(pid, None, 0) else 'NOT locked down'}")
            for what, op, kind, path in asks:
                r = check(pid, op, kind, ctypes.c_char_p(path.encode())) if path else check(pid, op, kind)
                say(f"  {what}: {({0: 'allowed', 1: 'refused'}).get(r, r)}")
        p.kill()


def speed():
    say("\n== Speed of JavaScript, in ms")
    code = "(() => { const t = Date.now(); let s = 0; for (let i = 0; i < 3e8; i++) s = (s + i * 7) % 1000003; return Date.now() - t + ' ' + s; })()"
    code_, out, errors = run([VEIN, "eval", "data:text/html,<p>", code], 30)
    say("vein:", out.strip() or f"{code_} {errors[-600:]}")
    for other in ("bun", "node"):
        if shutil.which(other):
            say(other + ":", run([other, "-e", f"console.log({code})"])[1].strip())


def site(name, url):
    say(f"\n== {name}: {url}")
    at = os.path.join(LOGS, name)
    shutil.rmtree(at, ignore_errors=True)
    os.makedirs(at)
    put = lambda f, s: open(os.path.join(at, f), "w", encoding="utf8").write(s)
    with tempfile.TemporaryDirectory() as home:
        t = time.time()
        code, html, errors = run([VEIN, "html", url, "--wait", "20000", "--profile", home, "--time"])
        put("page.html", html)
        put("errors.txt", errors)
        say(f"exit {code}, {time.time() - t:.1f} s, {len(html)} characters of HTML, {len(errors.splitlines())} lines of errors")
        say("\n".join(x[:300] for x in errors.splitlines()[:25]))
        run([VEIN, "shot", url, os.path.join(at, "page.png"), "--wait", "20000", "--profile", home])
    # The files that the site sent, so that a failure can be repeated without the site
    run(["curl", "-sSL", "--compressed", "-m", "20", "-A", AGENT, "-o", os.path.join(at, "source.html"), url])
    try:
        source = open(os.path.join(at, "source.html"), encoding="utf8", errors="replace").read()
    except OSError:
        return
    links = [urllib.parse.urljoin(url, x.replace("&amp;", "&")) for x in re.findall(r"<script[^>]*?\bsrc=[\"']?([^\"'\s>]+)", source)]
    for i, u in enumerate(dict.fromkeys(links)):
        if i < 25 and u.startswith("https://"):
            run(["curl", "-sSL", "--compressed", "-m", "20", "--max-filesize", "20000000", "-A", AGENT, "-o", os.path.join(at, f"script{i}.js"), u])
            put(f"script{i}.txt", u)


if not os.path.exists(VEIN):
    sys.exit(f"Vein is not built yet: {VEIN}")
if MAC:
    say("macOS", run(["sw_vers", "-productVersion"])[1].strip(), run(["sysctl", "-n", "machdep.cpu.brand_string"])[1].strip())
memory()
sandbox()
for name, url in SITES.items():
    site(name, url)
speed()
say("\n== Vein's own checks")
code, out, errors = run([os.path.join(ROOT, "tests", "run.sh"), VEIN], 120)
say(out + errors[-1500:])
say("\nDone.")
