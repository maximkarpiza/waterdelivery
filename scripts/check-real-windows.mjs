// Подключается к запущенному Tauri-окну Windows (WebView2) по CDP и делает скриншот.
// Запуск приложения: WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222
import { createRequire } from "node:module";
const require = createRequire("C:/Users/Maxim/AppData/Roaming/npm/");
const { chromium } = require("playwright");
const browser = await chromium.connectOverCDP("http://127.0.0.1:9222");
const ctx = browser.contexts()[0];
const page = ctx.pages()[0];
const logs = [];
page.on("console", (m) => logs.push(`${m.type()}: ${m.text()}`));
page.on("pageerror", (e) => logs.push(`pageerror: ${e.message}`));
console.log("url:", page.url());
console.log("title:", await page.title());
await page.waitForTimeout(1500);
await page.screenshot({ path: "docs/screenshots/windows-live.png" });
const info = await page.evaluate(() => ({
  hasShell: !!document.querySelector(".shell"),
  hasAuth: !!document.querySelector(".auth-card"),
  h1: document.querySelector(".topbar h1")?.textContent || null,
  cards: document.querySelectorAll(".kcard").length,
  user: document.querySelector(".side-user .nm")?.textContent || null,
  status: document.querySelector(".sync-card .t")?.textContent?.trim() || null,
  syncErr: document.querySelector(".sync-card .s")?.textContent?.trim() || null,
}));
console.log("info:", JSON.stringify(info));
console.log("logs:", logs.slice(-12).join("\n"));
await browser.close();
