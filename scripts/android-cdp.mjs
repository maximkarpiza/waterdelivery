// Прямой CDP-клиент для Android WebView (без Playwright): вход в реальное облако и скриншоты.
// Требует: adb forward tcp:9223 localabstract:webview_devtools_remote_<pid>
// Запуск: node scripts/android-cdp.mjs *> docs/android-cdp.log
import { readFileSync, writeFileSync, appendFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
const LOG = "docs/android-cdp.log";
const log = (...a) => {
  const s = a.join(" ");
  appendFileSync(LOG, s + "\n");
  console.log(s);
};
writeFileSync(LOG, "");
const cfg = JSON.parse(
  readFileSync(
    `${process.env.USERPROFILE}\\.config\\waterdelivery\\amvera-pg.json`,
    "utf8",
  ),
);
const targets = await (
  await fetch("http://127.0.0.1:9223/json", {
    signal: AbortSignal.timeout(8000),
  })
).json();
const page = targets.find((t) => t.type === "page");
if (!page) throw new Error("no page target");
log("target:", page.url, page.webSocketDebuggerUrl);
const ws = new WebSocket(page.webSocketDebuggerUrl);
await new Promise((res, rej) => {
  ws.onopen = () => res();
  ws.onerror = (e) => rej(new Error("ws error: " + (e.message || "unknown")));
  setTimeout(() => rej(new Error("ws open timeout")), 8000);
});
log("ws open");
let seq = 0;
const pending = new Map();
ws.onmessage = (ev) => {
  let msg;
  try {
    msg = JSON.parse(
      typeof ev.data === "string"
        ? ev.data
        : Buffer.from(ev.data).toString("utf8"),
    );
  } catch {
    return;
  }
  if (msg.id && pending.has(msg.id)) {
    const { resolve, reject, timer } = pending.get(msg.id);
    clearTimeout(timer);
    pending.delete(msg.id);
    if (msg.error) reject(new Error(JSON.stringify(msg.error)));
    else resolve(msg.result);
  }
};
ws.onclose = (e) => log("ws closed", e.code);
const send = (method, params = {}, ms = 20000) =>
  new Promise((resolve, reject) => {
    const id = ++seq;
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error(`timeout ${method}`));
    }, ms);
    pending.set(id, { resolve, reject, timer });
    ws.send(JSON.stringify({ id, method, params }));
  });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const evalJs = async (expression) => {
  const r = await send("Runtime.evaluate", {
    expression,
    awaitPromise: true,
    returnByValue: true,
  });
  if (r.exceptionDetails)
    throw new Error(
      "eval error: " + JSON.stringify(r.exceptionDetails).slice(0, 400),
    );
  return r.result?.value;
};
const shot = async (name) => {
  const r = spawnSync("adb", ["exec-out", "screencap", "-p"], {
    maxBuffer: 64 * 1024 * 1024,
  });
  if (!r.stdout || r.stdout.length < 1000)
    throw new Error("adb screencap failed");
  writeFileSync(`docs/screenshots/${name}.png`, r.stdout);
  log("saved", name, r.stdout.length);
};
try {
  await send("Runtime.enable");
  log("url:", await evalJs("location.href"));
  await sleep(600);
  const state0 = await evalJs(
    `JSON.stringify({auth: !!document.querySelector('.auth-card'), mobile: !!document.querySelector('.m-app')})`,
  );
  log("state0:", state0);
  if (state0.includes('"auth":true')) {
    const password = JSON.stringify(cfg.adminPassword);
    await evalJs(`(() => {
      const setVal = (el, v) => { const s = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set; s.call(el, v); el.dispatchEvent(new Event('input', { bubbles: true })); };
      setVal(document.querySelector('input[autocomplete="username"]'), 'admin');
      setVal(document.querySelector('input[autocomplete="current-password"]'), ${password});
      document.querySelector('button[type="submit"]').click();
      return true;
    })()`);
    let ok = false;
    for (let i = 0; i < 16; i++) {
      await sleep(1500);
      ok = await evalJs("!!document.querySelector('.m-app')");
      if (ok) break;
    }
    log(
      "logged in:",
      ok,
      "error:",
      await evalJs(
        "document.querySelector('.m-error, .error-text')?.textContent || ''",
      ),
    );
    if (ok) await sleep(7000);
  }
  await shot("android-live-app");
  const info = await evalJs(`JSON.stringify({
    mobile: !!document.querySelector('.m-app'),
    user: document.querySelector('.m-user')?.textContent || null,
    status: document.querySelector('.m-status')?.textContent?.trim() || null,
    tabs: Array.from(document.querySelectorAll('.m-nav-item')).map(x => x.textContent.trim()),
    heading: document.querySelector('.m-page-head h2')?.textContent || null,
    cards: document.querySelectorAll('.m-card').length,
    rows: document.querySelectorAll('.m-brow').length,
    error: document.querySelector('.m-error')?.textContent || null,
  })`);
  log("info:", info);
  if (JSON.parse(info).mobile) {
    const n = JSON.parse(info).tabs.length;
    for (let i = 1; i < n; i++) {
      await evalJs(
        `document.querySelectorAll('.m-nav-item')[${i}].click(); true`,
      );
      await sleep(1300);
      await shot(`android-live-tab${i}`);
      log(
        "tab",
        i,
        await evalJs(
          "document.querySelector('.m-page-head h2')?.textContent || document.querySelector('.m-todayline')?.textContent || ''",
        ),
      );
    }
  }
} catch (e) {
  log("ERROR:", e.message);
}
try {
  ws.close();
} catch {}
setTimeout(() => process.exit(0), 300);
