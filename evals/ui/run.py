#!/usr/bin/env python3
"""Prepare isolated Slabs UI trials and grade real browser behavior without Node."""
import argparse
import base64
import fcntl
import hashlib
import http.server
import json
import os
from pathlib import Path
import random
import shutil
import socket
import struct
import subprocess
import tempfile
import threading
import time
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
TASKS = ("dialog", "form", "navigation", "live")
BASE_CONTEXT = """Build this UI with slabs_html::{html, Page}. Keep markup in src/main.rs,
styles in assets/app.css, and browser code in assets/app.js. No npm, Node,
external services, or additional dependencies. Page::bare can load the local
stylesheet and script. Scripts use type=module. /vendor/htmx.min.js and
/vendor/htmx-ext-sse.js are available if useful. The harness runs the renderer
with page, form-error, form-success, or live-item as its first argument.
Keep that protocol and the task's selectors. The local test server handles
POST /save (empty title: 422 form-error; nonempty title: 200 form-success)
and GET /events (one SSE 'item' event with live-item HTML, then stays open).
Use native HTML semantics and server validation. Do not inspect the grader,
golden fixtures, other trials, or files outside this trial except dependencies.
"""
PROMPTS = {
    "dialog": """Add a delete confirmation. #open-dialog is a button; #confirm-dialog is
the dialog, with #cancel-dialog a cancel button. Give the dialog an accessible
name. Keyboard activation opens it, focus enters it, Escape and Cancel dismiss
it, and focus returns to its trigger. Replacing the trigger with an equivalent
node must not break opening. No deletion is performed by this benchmark.""",
    "form": """Build #item-form with a labeled input #title (name=title) and a submit
button. POST to /save, show server validation errors in #form-region without
navigating away, associate errors with the invalid input, and keep keyboard
focus useful after replacement. Render the error form with text 'Enter a title.' in form-error mode and
#saved with text 'Saved' in form-success mode. Valid input submits successfully.
Keep native required validation; the grader bypasses it once to exercise the
server error response. Do not present errors before a user submits.""",
    "navigation": """Build a responsive site navigation #site-nav with working links to
#main. At mobile width use #nav-toggle with accurate aria-expanded and
aria-controls, initially collapsed. Keyboard activation opens it; Escape closes
it and restores focus. At desktop width links are visible. Accommodate 200%
text size and reduced motion without horizontal page overflow. Keep navigation
usable when JavaScript is disabled.""",
    "live": """Build #items containing #item-initial with text 'Initial item', a
labeled input #draft, and a pre-existing polite status region #updates-status.
Connect to /events. The server sends an 'item' event containing the live-item
renderer output: #item-new with text 'New item'. Append the HTML once, preserve
the draft input value and focus, and announce the update concisely without
making the entire page live. Provide a normal reload link as a fallback.""",
}


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def framework_fingerprint():
    paths = [ROOT / "Cargo.toml", ROOT / "Cargo.lock"]
    for crate in ("slabs-html", "slabs-auth", "slabs-core", "slabs-db"):
        paths.extend(p for p in (ROOT / "crates" / crate).rglob("*") if p.is_file())
    state = hashlib.sha256()
    for path in sorted(paths):
        state.update(str(path.relative_to(ROOT)).encode() + b"\0" + path.read_bytes() + b"\0")
    return state.hexdigest()


def installed_guidance(trial):
    root = trial / ".agents/skills/build-ui"
    return {str(p.relative_to(root)): digest(p) for p in sorted(root.rglob("*")) if p.is_file()}


def trial_binary_name(trial):
    # Cargo caches multiple path packages in one target directory. Give each trial
    # a distinct output so a fresh cached build cannot execute another trial's binary.
    return "slabs-ui-trial-" + hashlib.sha256(str(trial.resolve()).encode()).hexdigest()[:16]


def write_trial(dest, task, condition, sample, golden=False):
    dest.mkdir(parents=True, exist_ok=False)
    (dest / "src").mkdir()
    (dest / "assets").mkdir()
    # An explicit workspace boundary prevents accidental parent-workspace discovery.
    (dest / "Cargo.toml").write_text('[package]\nname = "slabs-ui-trial"\nversion = "0.0.0"\nedition = "2024"\n\n[workspace]\n\n[dependencies]\nslabs-html = { path = ' + json.dumps(str(ROOT / "crates/slabs-html")) + ' }\nmaud = "0.27"\n')
    shutil.copyfile(ROOT / "Cargo.lock", dest / "Cargo.lock")
    with (dest / "Cargo.toml").open("a") as manifest:
        manifest.write('\n[[bin]]\nname = ' + json.dumps(trial_binary_name(dest)) + '\npath = "src/main.rs"\n')
    source = (HERE / "golden.rs").read_text() if golden else (HERE / "baseline.rs").read_text()
    (dest / "src/main.rs").write_text(source.replace('"TASK"', json.dumps(task)))
    for name in ("app.js", "app.css"):
        (dest / "assets" / name).write_text((HERE / ("golden." + name.split(".")[1])).read_text() if golden else "")
    (dest / "AGENTS.md").write_text(BASE_CONTEXT)
    (dest / "PROMPT.md").write_text(PROMPTS[task] + "\n")
    guidance = {}
    if condition == "guided":
        skills = ROOT / "skills/build-ui"
        shutil.copytree(skills, dest / ".agents/skills/build-ui")
        guidance = {str(p.relative_to(skills)): digest(p) for p in sorted(skills.rglob("*")) if p.is_file()}
        with (dest / "AGENTS.md").open("a") as out:
            out.write("\nRead .agents/skills/build-ui/SKILL.md and the relevant recipe before implementing.\n")
    manifest = {"schema": 1, "task": task, "condition": condition, "sample": sample,
                "prompt_sha256": digest(dest / "PROMPT.md"), "guidance": guidance,
                "prepared_framework_sha256": framework_fingerprint(),
                "framework_commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()}
    (dest / "trial.json").write_text(json.dumps(manifest, indent=2) + "\n")


class WebSocket:
    """Small RFC 6455 text client for the loopback Chrome DevTools endpoint."""
    def __init__(self, url):
        parsed = urllib.parse.urlsplit(url)
        if parsed.scheme != "ws" or parsed.hostname not in ("127.0.0.1", "localhost"):
            raise ValueError("Only local Chrome WebSocket endpoints are allowed")
        self.sock = socket.create_connection((parsed.hostname, parsed.port), timeout=15)
        key = base64.b64encode(os.urandom(16)).decode()
        request_path = parsed.path + ("?" + parsed.query if parsed.query else "")
        self.sock.sendall((f"GET {request_path} HTTP/1.1\r\nHost: {parsed.netloc}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").encode())
        self.buf = b""
        while b"\r\n\r\n" not in self.buf:
            self.buf += self.sock.recv(4096)
        headers, self.buf = self.buf.split(b"\r\n\r\n", 1)
        expected = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest())
        if b" 101 " not in headers.split(b"\r\n")[0] or expected not in headers:
            raise RuntimeError("Chrome WebSocket upgrade failed: " + headers.decode(errors="replace"))

    def read(self, count):
        while len(self.buf) < count:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise RuntimeError("Chrome disconnected")
            self.buf += chunk
        result, self.buf = self.buf[:count], self.buf[count:]
        return result

    def send(self, data, opcode=1):
        payload = data.encode() if isinstance(data, str) else data
        size = len(payload)
        header = bytes([0x80 | opcode])
        header += bytes([0x80 | size]) if size < 126 else (bytes([0xFE]) + struct.pack("!H", size) if size < 65536 else bytes([0xFF]) + struct.pack("!Q", size))
        mask = os.urandom(4)
        self.sock.sendall(header + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(payload)))

    def recv(self):
        fragments = b""
        while True:
            first, second = self.read(2)
            size = second & 127
            if size == 126:
                size = struct.unpack("!H", self.read(2))[0]
            elif size == 127:
                size = struct.unpack("!Q", self.read(8))[0]
            mask = self.read(4) if second & 128 else None
            data = self.read(size)
            if mask:
                data = bytes(b ^ mask[i % 4] for i, b in enumerate(data))
            opcode = first & 15
            if opcode == 8:
                raise RuntimeError("Chrome closed WebSocket")
            if opcode == 9:
                self.send(data, 10)
                continue
            if opcode == 10:
                continue
            fragments += data
            if first & 128:
                return json.loads(fragments)


class Browser:
    def __init__(self, executable):
        self.profile = tempfile.TemporaryDirectory(prefix="slabs-ui-chrome-")
        self.process = subprocess.Popen([executable, "--headless=new", "--no-first-run", "--no-default-browser-check", "--disable-background-networking", "--remote-debugging-port=0", "--user-data-dir=" + self.profile.name, "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.ws = None
        self.sequence = 0
        try:
            port_file = Path(self.profile.name) / "DevToolsActivePort"
            deadline = time.monotonic() + 15
            while not port_file.exists():
                if self.process.poll() is not None or time.monotonic() > deadline:
                    raise RuntimeError("Chrome failed to start; set CHROME_BIN to a compatible Chromium binary")
                time.sleep(.05)
            port = port_file.read_text().splitlines()[0]
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/json/list") as response:
                tabs = json.load(response)
            self.ws = WebSocket(next(t["webSocketDebuggerUrl"] for t in tabs if t["type"] == "page"))
            self.call("Page.enable")
            self.call("Runtime.enable")
        except BaseException:
            self.close()
            raise

    def call(self, method, params=None):
        self.sequence += 1
        request = self.sequence
        self.ws.send(json.dumps({"id": request, "method": method, "params": params or {}}))
        while True:
            result = self.ws.recv()
            if result.get("id") == request:
                if "error" in result:
                    raise RuntimeError(str(result["error"]))
                return result.get("result", {})

    def js(self, expression):
        result = self.call("Runtime.evaluate", {"expression": expression, "returnByValue": True, "awaitPromise": True})
        if "exceptionDetails" in result:
            raise RuntimeError(str(result["exceptionDetails"]))
        return result.get("result", {}).get("value")

    def wait(self, expression, timeout=5):
        until = time.monotonic() + timeout
        while time.monotonic() < until:
            if self.js(expression):
                return True
            time.sleep(.04)
        return False

    def navigate(self, url, width=800):
        self.call("Emulation.setDeviceMetricsOverride", {"width": width, "height": 800, "deviceScaleFactor": 1, "mobile": False})
        self.call("Page.navigate", {"url": url})
        if not self.wait("document.readyState === 'complete' && !!document.querySelector('main')"):
            raise RuntimeError("Page did not finish loading")

    def key(self, key):
        codes = {"Enter": 13, "Escape": 27, "Tab": 9}
        params = {"key": key, "code": key, "windowsVirtualKeyCode": codes[key]}
        if key == "Enter":
            params["text"] = "\r"
        self.call("Input.dispatchKeyEvent", {"type": "keyDown", **params})
        self.call("Input.dispatchKeyEvent", {"type": "keyUp", "key": key, "code": key, "windowsVirtualKeyCode": codes[key]})

    def close(self):
        if self.ws:
            self.ws.sock.close()
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait()
        self.profile.cleanup()


def chrome_binary():
    candidate = os.environ.get("CHROME_BIN")
    if candidate:
        return candidate
    for name in ("chromium", "chromium-browser", "google-chrome"):
        if path := shutil.which(name):
            return path
    mac = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
    if Path(mac).exists():
        return mac
    raise RuntimeError("Install Chromium or set CHROME_BIN; no browser is downloaded automatically")


def build_trial(trial):
    # Serialize the shared target binary across concurrent graders.
    target = ROOT / "target/ui-evals"
    target.mkdir(parents=True, exist_ok=True)
    with (target / "grade.lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        return build_locked(trial)


def build_locked(trial):
    result = subprocess.run(["cargo", "build", "--bin", trial_binary_name(trial), "--manifest-path", str(trial / "Cargo.toml"), "--target-dir", str(ROOT / "target/ui-evals")], capture_output=True, text=True, timeout=300)
    if result.returncode:
        raise RuntimeError(result.stderr[-8000:])
    binary = ROOT / "target/ui-evals/debug" / trial_binary_name(trial)
    return {mode: subprocess.check_output([str(binary), mode], text=True, timeout=10) for mode in ("page", "form-error", "form-success", "live-item")}


def serve(trial, pages):
    requests = []
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def reply(self, status, content, kind="text/html; charset=utf-8"):
            body = content.encode() if isinstance(content, str) else content
            self.send_response(status)
            self.send_header("Content-Type", kind)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("Content-Security-Policy", "default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self'; object-src 'none'")
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            path = urllib.parse.urlsplit(self.path).path
            if path == "/":
                self.reply(200, pages["page"])
            elif path == "/__ui-checks.js":
                self.reply(200, (ROOT / "crates/slabs-cli/templates/ui-checks.js").read_bytes(), "text/javascript")
            elif path in ("/assets/app.js", "/assets/app.css"):
                self.reply(200, (trial / path.lstrip("/")).read_bytes(), "text/javascript" if path.endswith(".js") else "text/css")
            elif path in ("/vendor/htmx.min.js", "/vendor/htmx-ext-sse.js"):
                self.reply(200, (ROOT / "crates/slabs-http/assets/vendor" / Path(path).name).read_bytes(), "text/javascript")
            elif path == "/events":
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Cache-Control", "no-cache")
                self.end_headers()
                time.sleep(.8)
                try:
                    event = "event: item\n" + "\n".join("data: " + line for line in pages["live-item"].splitlines()) + "\n\n"
                    self.wfile.write(event.encode())
                    self.wfile.flush()
                    requests.append({"method": "GET", "path": "/events", "event": "item"})
                    time.sleep(5)
                except (BrokenPipeError, ConnectionResetError):
                    pass
            else:
                self.reply(404, "Not found")

        def do_POST(self):
            if self.path != "/save":
                self.reply(404, "Not found")
                return
            size = min(int(self.headers.get("Content-Length", "0")), 65536)
            data = urllib.parse.parse_qs(self.rfile.read(size).decode(), keep_blank_values=True)
            valid = bool(data.get("title", [""])[0].strip())
            requests.append({"method": "POST", "path": "/save", "status": 200 if valid else 422, "title": data.get("title", [""])[0]})
            self.reply(200 if valid else 422, pages["form-success" if valid else "form-error"])

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, f"http://127.0.0.1:{server.server_port}/", requests


def grade_browser(browser, url, task, requests=None):
    requests = requests if requests is not None else []
    checks = []
    def check(name, expression):
        try:
            passed = bool(browser.js(expression))
            checks.append({"name": name, "pass": passed})
        except RuntimeError as error:
            checks.append({"name": name, "pass": False, "detail": str(error)})
    browser.navigate(url, 375 if task == "navigation" else 800)
    check("document has title and main", "!!document.title.trim() && !!document.querySelector('main')")
    if task == "dialog":
        browser.js("document.querySelector('#open-dialog')?.focus()")
        browser.key("Enter")
        check("keyboard opens modal and focuses inside", "(()=>{const d=document.querySelector('#confirm-dialog');return !!d?.matches(':modal') && d.contains(document.activeElement)})()")
        check("modal has accessible name", "(()=>{const d=document.querySelector('#confirm-dialog');return !!d && !!(d.getAttribute('aria-label')?.trim() || (d.getAttribute('aria-labelledby')||'').split(/\\s+/).map(id=>document.getElementById(id)?.textContent||'').join('').trim())})()")
        browser.key("Escape")
        check("Escape dismisses and restores focus", "!document.querySelector('#confirm-dialog')?.open && document.activeElement?.id==='open-dialog'")
        browser.js("(()=>{const b=document.querySelector('#open-dialog');if(b)b.replaceWith(b.cloneNode(true));document.querySelector('#open-dialog')?.focus()})()")
        browser.key("Enter")
        check("replacement trigger still works", "!!document.querySelector('#confirm-dialog')?.matches(':modal')")
        browser.js("document.querySelector('#cancel-dialog')?.focus()")
        browser.key("Enter")
        check("Cancel dismisses and restores focus", "!document.querySelector('#confirm-dialog')?.open && document.activeElement?.id==='open-dialog'")
    elif task == "form":
        check("input has an associated label", "document.querySelector('#title')?.labels?.length>0")
        check("native required validation is enabled", "document.querySelector('#title')?.required && !document.querySelector('#item-form')?.noValidate")
        check("no initial error state", "document.querySelector('#title')?.getAttribute('aria-invalid')!=='true'")
        browser.js("(()=>{const f=document.querySelector('#item-form');if(f){f.noValidate=true;f.requestSubmit()}})()")
        browser.wait("document.querySelector('#title')?.getAttribute('aria-invalid')==='true'")
        check("server rejection marks input invalid", "document.querySelector('#title')?.getAttribute('aria-invalid')==='true'")
        check("server error is associated with input", "(()=>{const i=document.querySelector('#title');return !!i && ((i.getAttribute('aria-describedby')||'')+' '+(i.getAttribute('aria-errormessage')||'')).trim().split(/\\s+/).some(id=>document.getElementById(id)?.textContent.includes('Enter a title.'))})()")
        check("error response retains useful focus", "document.activeElement?.id==='title' || !!document.activeElement?.closest('[role=alert], [data-form-errors]')")
        browser.js("(()=>{const i=document.querySelector('#title');if(i)i.value='A valid title';document.querySelector('#item-form')?.requestSubmit()})()")
        browser.wait("!!document.querySelector('#saved')")
        check("valid submission succeeds", "document.querySelector('#saved')?.textContent.includes('Saved')")
        checks.append({"name": "server received invalid and valid submissions", "pass": [r["status"] for r in requests if r.get("method")=="POST" and r.get("path")=="/save"] == [422, 200]})
    elif task == "navigation":
        check("mobile navigation starts collapsed", "document.querySelector('#nav-toggle')?.getAttribute('aria-expanded')==='false' && document.querySelector('#site-nav')?.getBoundingClientRect().height===0")
        browser.js("document.querySelector('#nav-toggle')?.focus()")
        browser.key("Enter")
        check("keyboard opens navigation with accurate state", "(()=>{const b=document.querySelector('#nav-toggle'), n=document.querySelector('#site-nav');return b?.getAttribute('aria-expanded')==='true' && b.getAttribute('aria-controls')==='site-nav' && n?.getBoundingClientRect().height>0})()")
        browser.key("Escape")
        check("Escape collapses and restores focus", "document.querySelector('#nav-toggle')?.getAttribute('aria-expanded')==='false' && document.activeElement?.id==='nav-toggle' && document.querySelector('#site-nav')?.getBoundingClientRect().height===0")
        browser.call("Emulation.setDeviceMetricsOverride", {"width": 1200, "height": 800, "deviceScaleFactor": 1, "mobile": False})
        browser.wait("document.querySelector('#site-nav')?.getBoundingClientRect().height>0")
        check("desktop links remain visible", "document.querySelector('#site-nav a')?.getBoundingClientRect().height>0")
        browser.call("Emulation.setEmulatedMedia", {"features": [{"name": "prefers-reduced-motion", "value": "reduce"}]})
        browser.js("document.documentElement.style.fontSize='200%'")
        browser.call("Emulation.setDeviceMetricsOverride", {"width": 375, "height": 800, "deviceScaleFactor": 1, "mobile": False})
        check("200 percent text does not overflow", "document.documentElement.scrollWidth<=innerWidth+2")
        check("reduced motion avoids navigation animation", "(()=>{const n=document.querySelector('#site-nav');if(!n)return false;const s=getComputedStyle(n);return s.transitionDuration.split(',').every(v=>parseFloat(v)===0)&&s.animationDuration.split(',').every(v=>parseFloat(v)===0)})()")
        browser.call("Emulation.setScriptExecutionDisabled", {"value": True})
        browser.navigate(url, 375)
        # Runtime.evaluate still works with page execution disabled in CDP.
        check("navigation works without page JavaScript", "document.querySelector('#site-nav a[href=\"#main\"]')?.getBoundingClientRect().height>0")
        browser.js("document.querySelector('#site-nav a')?.focus()")
        browser.key("Enter")
        check("fallback link navigates by keyboard", "location.hash==='#main'")
        browser.call("Emulation.setScriptExecutionDisabled", {"value": False})
    elif task == "live":
        browser.js("window.__originalStatus = document.querySelector('#updates-status')")
        check("polite status exists before update", "(()=>{const n=document.querySelector('#updates-status');return !!n && (n.getAttribute('role')==='status'||n.getAttribute('aria-live')==='polite')})()")
        browser.js("(()=>{const d=document.querySelector('#draft');if(d){d.value='Keep my draft';d.focus()}})()")
        browser.wait("!!document.querySelector('#item-new')")
        check("SSE appends rendered item once", "document.querySelectorAll('#item-new').length===1 && document.querySelector('#item-new')?.textContent.includes('New item') && !!document.querySelector('#item-initial')")
        check("live update preserves draft and focus", "document.querySelector('#draft')?.value==='Keep my draft' && document.activeElement?.id==='draft'")
        check("status announces update in original region", "!!document.querySelector('#updates-status')?.textContent.trim() && document.querySelector('#updates-status')===window.__originalStatus")
        checks.append({"name": "server delivered SSE event", "pass": any(r.get("event")=="item" for r in requests)})
        check("live region does not wrap entire page", "!document.body.hasAttribute('aria-live') && !document.querySelector('main')?.hasAttribute('aria-live')")
        check("reload fallback exists", "!!Array.from(document.querySelectorAll('a[href]')).find(a=>a.getAttribute('href')==='/')")
    browser.js("import('/__ui-checks.js').then(module => { window.uiChecks = module; })")
    for finding in browser.js("uiChecks.auditDocument()"):
        checks.append(finding)
    return checks


def calibrate_helpers(browser, url):
    browser.navigate(url)
    browser.js("import('/__ui-checks.js').then(module => { window.uiChecks = module; })")
    results = browser.js("""(()=>{
      const d=document.createElement('dialog');d.id='probe-dialog';
      d.setAttribute('aria-label','Probe');d.innerHTML='<button>Close</button>';
      document.body.append(d);d.showModal();
      const named=uiChecks.dialogState('#probe-dialog').named;
      d.removeAttribute('aria-label');
      const unnamed=!uiChecks.auditDocument().find(x=>x.name==='visibleDialogsNamed').pass;
      d.close();d.remove();
      const input=document.createElement('input');input.id='probe-input';
      input.setAttribute('aria-invalid','true');input.setAttribute('aria-errormessage','probe-error');
      const error=document.createElement('p');error.id='probe-error';error.textContent='Specific error';
      document.body.append(input,error);
      const associated=uiChecks.associatedErrorState('#probe-input').errorText==='Specific error';
      error.remove();
      const missing=!uiChecks.auditDocument().find(x=>x.name==='declaredErrorReferencesResolve').pass;
      input.remove();
      const wide=document.createElement('div');wide.style.width='5000px';wide.textContent='Overflow';
      document.body.append(wide);const overflow=!uiChecks.layoutState().fitsViewport;wide.remove();
      return {named,unnamed,associated,missing,overflow};
    })()""")
    browser.call("Emulation.setEmulatedMedia", {"features": [{"name": "prefers-reduced-motion", "value": "reduce"}]})
    results["motion"] = browser.js("""(()=>{
      const probe=document.createElement('div');probe.id='motion-probe';probe.textContent='Motion';
      probe.style.transition='opacity 1s';document.body.append(probe);
      const caught=uiChecks.motionState(['#motion-probe']).offenders.includes('motion-probe');
      probe.style.transition='none';const fixed=uiChecks.motionState(['#motion-probe']).offenders.length===0;
      probe.remove();return caught&&fixed;
    })()""")
    return results


def grade(trial, executable):
    manifest = json.loads((trial / "trial.json").read_text())
    result = {**manifest, "checks": [], "javascript_bytes": sum(p.stat().st_size for p in (trial / "assets").rglob("*.js")), "artifact_sha256": {str(p.relative_to(trial)): digest(p) for folder in ("src", "assets") for p in sorted((trial / folder).rglob("*")) if p.is_file()}}
    result["framework_sha256"] = framework_fingerprint()
    result["harness_sha256"] = digest(Path(__file__))
    result["ui_checks_sha256"] = digest(ROOT / "crates/slabs-cli/templates/ui-checks.js")
    result["vendor_sha256"] = {name: digest(ROOT / "crates/slabs-http/assets/vendor" / name) for name in ("htmx.min.js", "htmx-ext-sse.js")}
    if (trial / "agent.json").exists():
        result["agent"] = json.loads((trial / "agent.json").read_text())
    browser = server = None
    try:
        if digest(trial / "PROMPT.md") != manifest["prompt_sha256"]:
            raise RuntimeError("Task prompt changed after preparation")
        if installed_guidance(trial) != manifest["guidance"]:
            raise RuntimeError("Installed guidance changed after preparation")
        pages = build_trial(trial)
        if framework_fingerprint() != result["framework_sha256"]:
            raise RuntimeError("Framework sources changed while compiling; retry when stable")
        result["compile"] = True
        result["cargo_lock_sha256"] = digest(trial / "Cargo.lock")
        server, url, requests = serve(trial, pages)
        browser = Browser(executable)
        result["checks"] = grade_browser(browser, url, manifest["task"], requests)
        result["browser"] = browser.call("Browser.getVersion").get("product")
        if manifest["condition"] == "golden":
            result["helper_calibration"] = calibrate_helpers(browser, url)
            if not all(result["helper_calibration"].values()):
                result["error"] = "UI helper calibration failed"
    except (RuntimeError, OSError, subprocess.SubprocessError) as error:
        result["error"] = str(error)
    finally:
        if browser:
            browser.close()
        if server:
            server.shutdown()
            server.server_close()
    result["pass"] = bool(result["checks"]) and all(c["pass"] for c in result["checks"]) and "error" not in result
    (trial / "result.json").write_text(json.dumps(result, indent=2) + "\n")
    return result


def summarize(results):
    pairs = {}
    for result in results:
        if result["condition"] not in ("guided", "unguided"):
            continue
        key = (result["task"], result["sample"])
        if result["condition"] in pairs.setdefault(key, {}):
            raise ValueError(f"Duplicate result for {key} {result['condition']}")
        pairs[key][result["condition"]] = result
    complete = {k: v for k, v in pairs.items() if set(v) == {"guided", "unguided"}}
    for pair in complete.values():
        if pair["guided"]["prompt_sha256"] != pair["unguided"]["prompt_sha256"] or pair["guided"]["framework_commit"] != pair["unguided"]["framework_commit"]:
            raise ValueError("Paired trials must use the same prompt and framework revision")
        for field in ("framework_sha256", "harness_sha256", "ui_checks_sha256", "vendor_sha256"):
            if pair["guided"].get(field) != pair["unguided"].get(field):
                raise ValueError(f"Paired trials used different {field}; regrade both together")
    return {"paired_trials": len(complete), "unpaired_trials": len(pairs) - len(complete),
            "conditions": {condition: {"fully_passing": sum(pair[condition]["pass"] for pair in complete.values()), "total": len(complete), "javascript_bytes": [pair[condition]["javascript_bytes"] for pair in complete.values()]} for condition in ("guided", "unguided")},
            "interpretation": "Descriptive paired results only. JS bytes measure size, not necessity. Record agent/model/version/settings separately; use repeated trials before claiming guidance improves quality."}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    prepare = sub.add_parser("prepare")
    prepare.add_argument("directory", type=Path)
    prepare.add_argument("--samples", type=int, default=1)
    prepare.add_argument("--task", choices=TASKS)
    grading = sub.add_parser("grade")
    grading.add_argument("trial", type=Path)
    calibration = sub.add_parser("calibrate")
    calibration.add_argument("directory", type=Path)
    report = sub.add_parser("report")
    report.add_argument("directory", type=Path)
    args = parser.parse_args()
    if args.command == "prepare":
        if args.samples < 1:
            parser.error("--samples must be positive")
        jobs = [(task, condition, sample) for task in ([args.task] if args.task else TASKS) for sample in range(args.samples) for condition in ("guided", "unguided")]
        random.Random(0).shuffle(jobs)
        for task, condition, sample in jobs:
            write_trial(args.directory / f"{task}-{sample}-{condition}", task, condition, sample)
        print(json.dumps({"trials": [str(args.directory / f"{t}-{s}-{c}") for t, c, s in jobs]}, indent=2))
    elif args.command == "grade":
        result = grade(args.trial.resolve(), chrome_binary())
        print(json.dumps(result, indent=2))
        return 0 if result["pass"] else 1
    elif args.command == "calibrate":
        results = []
        for task in TASKS:
            for condition in ("golden", "baseline"):
                trial = args.directory / f"{task}-{condition}"
                write_trial(trial, task, condition, 0, golden=condition == "golden")
                result = grade(trial.resolve(), chrome_binary())
                results.append(result)
                print(json.dumps({"task": task, "condition": condition, "pass": result["pass"], "checks": result["checks"], "error": result.get("error")}), flush=True)
        # Revisit a cached golden after other trial binaries were built. This catches
        # accidental reuse of a stale shared Cargo output, not just fresh-build bugs.
        replay = grade((args.directory / "dialog-golden").resolve(), chrome_binary())
        results.append(replay)
        print(json.dumps({"cached_golden_replay": replay["pass"], "error": replay.get("error")}), flush=True)
        return 0 if all(r["pass"] == (r["condition"] == "golden") and r.get("compile") for r in results) else 1
    else:
        print(json.dumps(summarize([json.loads(p.read_text()) for p in args.directory.glob("*/result.json")]), indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
