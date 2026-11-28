// Drive a reader's window through the app's own channel and record its frames from outside, for
// bench/run.py's scrolling and zoom suites. No system-wide input: ours replays a --window-script,
// Chrome gets DevTools-protocol input events on its tab, Firefox WebDriver BiDi actions. The
// observer (observe.swift, ScreenCaptureKit) logs every frame's content signature. JSON lines on
// stdout, epoch ms: {"event":"input",...} marks, then the observer's frames.
//   node drive.mjs READER scroll|zoom FILE [--speed PT_PER_S] [--seconds S]
// READER: ours (BENCH_APP, the app binary), chrome, firefox. BENCH_OBSERVE: observe binary.
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const [reader, mode, fileArg, ...rest] = process.argv.slice(2);
const file = resolve(fileArg);
const opt = (k, d) => { const i = rest.indexOf("--" + k); return i >= 0 ? Number(rest[i + 1]) : d; };
const speed = opt("speed", 4200), scrollSeconds = opt("seconds", 2);
const OBSERVE = process.env.BENCH_OBSERVE;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const now = () => Date.now() + (performance.now() % 1);
const out = (o) => process.stdout.write(JSON.stringify(o) + "\n");
const mark = (name, extra) => out(Object.assign({ event: "input", name: name, at: performance.timeOrigin + performance.now() }, extra || {}));
const at = () => performance.timeOrigin + performance.now();
const dir = mkdtempSync(join(tmpdir(), "drive-"));
const HZ = 120, ZOOMS = 3, ZOOM_GAP = 2000;
let observer = null, procs = [];

function startObserver(pid, seconds) {
  return new Promise((res, rej) => {
    observer = spawn(OBSERVE, ["--pid", String(pid), "--seconds", String(seconds), "--wait", "30", "--snap", join(dir, "last.png"), "--region", process.env.BENCH_REGION || "0.4,0.3,0.9,0.9", "--stop", join(dir, "stop")]);
    let buf = "", started = false;
    observer.stdout.on("data", (d) => {
      buf += d;
      let i;
      while ((i = buf.indexOf("\n")) >= 0) {
        const line = buf.slice(0, i); buf = buf.slice(i + 1);
        process.stdout.write(line + "\n");
        if (!started && line.includes('"window"')) { started = true; lastChange = Date.now(); res(); }
        if (line.includes('"error"')) rej(new Error(line));
      }
    });
    observer.on("exit", () => { if (!started) rej(new Error("observer exited")); });
  });
}
let lastSig = null, lastChange = Date.now(), changesSinceWindow = 0;
// Wait until the document is drawn: no new content for quietMs after it changed at least once
// (a blank page while loading is quiet too), or 8 s still for a page complete from its first frame.
async function waitQuiet(quietMs, maxMs) {
  const t0 = Date.now();
  const done = () => { const still = Date.now() - lastChange; return changesSinceWindow > 0 ? still >= quietMs : still >= 8000; };
  while (Date.now() - t0 < maxMs && !done()) await sleep(50);
  mark("quiet", { waited_ms: Date.now() - t0, reached: done(), changes: changesSinceWindow });
}
const stopObserver = async () => { await sleep(mode === "scroll" ? 2500 : 1500); writeFileSync(join(dir, "stop"), ""); };
const observerDone = () => new Promise((r) => (observer.exitCode !== null ? r() : observer.on("exit", r)));

async function waitHttp(url, ms) {
  const t0 = Date.now();
  while (Date.now() - t0 < ms) {
    try { const r = await fetch(url); if (r.ok) return await r.json(); } catch (e) {}
    await sleep(100);
  }
  throw new Error("no endpoint " + url);
}

function rpc(ws) {
  let id = 0; const pending = new Map();
  ws.onmessage = (m) => { const j = JSON.parse(m.data); if (j.id && pending.has(j.id)) { pending.get(j.id)(j); pending.delete(j.id); } };
  return (method, params, sessionId) => new Promise((r) => {
    id += 1; pending.set(id, r);
    const msg = { id: id, method: method, params: params || {} };
    if (sessionId) msg.sessionId = sessionId;
    ws.send(JSON.stringify(msg));
  });
}
const openWs = (url) => new Promise((r, j) => { const ws = new WebSocket(url); ws.onopen = () => r(ws); ws.onerror = j; });

// The same input for every reader: wheel deltas of speed/HZ points at HZ, or ⌘= presses ZOOM_GAP apart.
const plan = () => mode === "scroll" ? 1500 + scrollSeconds * 1000 + 2500 : 1500 + ZOOMS * ZOOM_GAP + 1500;

const acks = [];
async function chrome() {
  const port = 9300 + Math.floor(Math.random() * 500);
  const exe = process.env.BENCH_CHROME;
  const p = spawn(exe, ["--user-data-dir=" + join(dir, "chrome"), "--remote-debugging-port=" + port, "--no-first-run", "--no-default-browser-check",
    "--disable-sync", "--window-position=0,0", "--window-size=1180,860", "--new-window", "file://" + file], { stdio: "ignore" });
  procs.push(p);
  const targets = await (async () => { await waitHttp("http://127.0.0.1:" + port + "/json/version", 15000); for (let i = 0; i < 100; i++) { const t = await waitHttp("http://127.0.0.1:" + port + "/json/list", 5000); const pg = t.find((x) => x.type === "page" && x.url.startsWith("file:")); if (pg) return pg; await sleep(100); } throw new Error("no page"); })();
  const ws = await openWs(targets.webSocketDebuggerUrl);
  const send = rpc(ws);
  await startObserver(p.pid, 90);
  await waitQuiet(1500, 30000);
  if (mode === "scroll") {
    // Chrome's own scrolling benchmark input: a synthetic gesture played inside the browser at a
    // set speed (Telemetry uses it). Wheel events through DevTools are acknowledged one at a time
    // (p50 ~100 ms) and pile up, which would measure the protocol, not the viewer.
    mark("scroll-start");
    await send("Input.synthesizeScrollGesture", { x: 590, y: 450, yDistance: -Math.round(speed * scrollSeconds), speed: speed, gestureSourceType: "mouse", repeatCount: 0 });
    mark("scroll-end");
  } else {
    // Chrome's PDF viewer takes no ⌘= from DevTools key events (they reach the browser's page
    // zoom), so press its own "Zoom in" button, one step per press like ⌘= elsewhere. The button
    // is found in the viewer's frame (an out-of-process iframe) and clicked at its centre.
    const attached = [];
    const prev = ws.onmessage;
    ws.onmessage = (m) => { const j = JSON.parse(m.data); if (j.method === "Target.attachedToTarget") attached.push(j.params.sessionId); prev(m); };
    await send("Target.setAutoAttach", { autoAttach: true, waitForDebuggerOnStart: false, flatten: true });
    await sleep(500);
    const find = "(() => { let hit = null; const walk = (root) => { for (const el of root.querySelectorAll('*')) { if (!hit && el.getAttribute('aria-label') === 'Zoom in') { const r = el.getBoundingClientRect(); hit = [r.x + r.width / 2, r.y + r.height / 2]; } if (el.shadowRoot) walk(el.shadowRoot); } }; walk(document); return JSON.stringify(hit); })()";
    let button = null;
    for (const sid of attached) {
      const r = await send("Runtime.evaluate", { expression: find, returnByValue: true }, sid);
      const v = r.result && r.result.result && JSON.parse(r.result.result.value || "null");
      if (v) button = v;
    }
    if (!button) throw new Error("no zoom-in button in the PDF viewer");
    for (let k = 0; k < ZOOMS; k++) {
      mark("zoom", { step: k + 1 });
      for (const type of ["mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type: type, x: button[0], y: button[1], button: "left", clickCount: 1 });
      await sleep(ZOOM_GAP);
    }
  }
  await stopObserver();
  await observerDone();
}

async function firefox() {
  const port = 9800 + Math.floor(Math.random() * 500);
  const prof = join(dir, "firefox");
  execFileSync("mkdir", ["-p", prof]);
  writeFileSync(join(prof, "user.js"), process.env.BENCH_FIREFOX_PREFS || "");
  const app = process.env.BENCH_FIREFOX_APP;
  const p = spawn("/usr/bin/open", ["-n", "-F", "-a", app, "--args", "-no-remote", "-profile", prof, "--remote-debugging-port", String(port), "-width", "1180", "-height", "860", "file://" + file], { stdio: "ignore" });
  let pid = null;
  for (let i = 0; i < 150 && !pid; i++) { try { pid = Number(execFileSync("pgrep", ["-n", "-f", prof]).toString().trim().split("\n")[0]); } catch (e) { await sleep(100); } }
  if (!pid) throw new Error("no firefox pid");
  procs.push({ kill: () => { try { process.kill(pid); } catch (e) {} setTimeout(() => { try { process.kill(pid, "SIGKILL"); } catch (e) {} }, 1500); } });
  let ws = null;
  for (let i = 0; i < 150 && !ws; i++) { try { ws = await openWs("ws://127.0.0.1:" + port + "/session"); } catch (e) { await sleep(100); } }
  if (!ws) throw new Error("no BiDi");
  const send = rpc(ws);
  await send("session.new", { capabilities: {} });
  let ctx = null;
  for (let i = 0; i < 100 && !ctx; i++) { const t = await send("browsingContext.getTree", {}); const c = (t.result && t.result.contexts || []).find((x) => x.url.startsWith("file:")); if (c) ctx = c.context; else await sleep(100); }
  await startObserver(pid, 90);
  await waitQuiet(1500, 30000);
  if (mode === "scroll") {
    // One wheel action with a duration: Firefox dispatches the interpolated wheel events itself,
    // through its async scrolling, at its own pace (one action per event would queue on the protocol).
    mark("scroll-start");
    await send("input.performActions", { context: ctx, actions: [{ type: "wheel", id: "wheel", actions: [
      { type: "scroll", x: 590, y: 450, deltaX: 0, deltaY: Math.round(speed * scrollSeconds), duration: scrollSeconds * 1000 }] }] });
    mark("scroll-end");
  } else {
    for (let k = 0; k < ZOOMS; k++) {
      mark("zoom", { step: k + 1 });
      await send("input.performActions", { context: ctx, actions: [{ type: "key", id: "kbd", actions: [
        { type: "keyDown", value: "" }, { type: "keyDown", value: "=" }, { type: "keyUp", value: "=" }, { type: "keyUp", value: "" }] }] });
      await sleep(ZOOM_GAP);
    }
  }
  await stopObserver();
  await observerDone();
}

async function ours() {
  // The same input as a window script; the app prints "rune-mark NAME T ELAPSED" as it passes each mark.
  const ev = [];
  const t0 = 6.0; // after its first frame; the frame log shows whether it was quiet by then
  if (mode === "scroll") {
    ev.push({ t: t0 - 0.001, type: "mark", name: "scroll-start" });
    const n = scrollSeconds * HZ;
    for (let k = 0; k < n; k++) ev.push({ t: t0 + k / HZ, type: "wheel", dx: 0, dy: -speed / HZ, x: 590, y: 450, phase: k === 0 ? "began" : k === n - 1 ? "ended" : "moved" });
    ev.push({ t: t0 + scrollSeconds, type: "mark", name: "scroll-end" });
  } else {
    for (let k = 0; k < ZOOMS; k++) { ev.push({ t: t0 + k * ZOOM_GAP / 1000 - 0.001, type: "mark", name: "zoom" + (k + 1) }); ev.push({ t: t0 + k * ZOOM_GAP / 1000, type: "key", name: "=", cmd: true }); }
  }
  writeFileSync(join(dir, "script.json"), JSON.stringify({ events: ev }));
  const p = spawn(process.env.BENCH_APP, ["--window-script", join(dir, "script.json"), file], { env: Object.assign({}, process.env, { RUNE_DIRS_ROOT: join(dir, "dirs") }), stdio: ["ignore", "pipe", "pipe"] });
  procs.push(p);
  const onLine = (d) => String(d).split("\n").forEach((l) => {
    const m = l.match(/^rune-mark (\S+)/);
    if (!m) return;
    if (m[1].startsWith("zoom")) mark("zoom", { step: Number(m[1].slice(4)) }); else mark(m[1]);
  });
  p.stdout.on("data", onLine); p.stderr.on("data", onLine);
  await startObserver(p.pid, plan() / 1000 + 4.5);
  await observerDone();
}

const run = { ours: ours, chrome: chrome, firefox: firefox }[reader];
try { await run(); } catch (e) { out({ event: "error", text: String(e) }); }
for (const p of procs) { try { p.kill(); } catch (e) {} }
await sleep(1700);
for (const p of procs) { if (p.pid) { try { process.kill(p.pid, "SIGKILL"); } catch (e) {} } }
process.exit(0);
