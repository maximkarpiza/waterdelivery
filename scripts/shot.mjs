// Скриншоты интерфейса (dev-мок) для визуальной проверки. Требует запущенный
// vite dev на 127.0.0.1:1420 и установленный глобально playwright.
import { createRequire } from "node:module";
import { mkdirSync } from "node:fs";
const require = createRequire("C:/Users/Maxim/AppData/Roaming/npm/");
const { chromium } = require("playwright");

const out = "docs/screenshots";
mkdirSync(out, { recursive: true });
const browser = await chromium.launch({ channel: "msedge", headless: true });

async function login(page) {
  await page.waitForSelector(".auth-card", { timeout: 15000 });
  await page.fill('input[autocomplete="username"]', "admin");
  await page.fill('input[autocomplete="current-password"]', "admin");
  await page.click('button[type="submit"]');
  await page.waitForSelector(".shell, .m-app", { timeout: 15000 });
  await page.waitForTimeout(700);
}

async function shot(page, name) {
  await page.screenshot({ path: `${out}/${name}.png` });
  console.log("saved", name);
}

// ---------- desktop ----------
{
  const ctx = await browser.newContext({
    viewport: { width: 1440, height: 900 },
    deviceScaleFactor: 1,
  });
  const page = await ctx.newPage();
  await page.goto("http://127.0.0.1:1420", { waitUntil: "networkidle" });
  await page.waitForSelector(".auth-card");
  await shot(page, "d-login-light");
  await login(page);
  await shot(page, "d-orders-light");
  // контекстное меню
  const card = page.locator(".kcard").first();
  if (await card.count()) {
    await card.click({ button: "right" });
    await page.waitForTimeout(200);
    await shot(page, "d-orders-context");
    await page.keyboard.press("Escape");
  }
  // выбираем 2 карточки
  const checks = page.locator(".kcard-check");
  if ((await checks.count()) >= 2) {
    await checks.nth(0).click({ force: true });
    await checks.nth(1).click({ force: true });
    await page.waitForTimeout(200);
    await shot(page, "d-orders-selection");
    await page
      .locator(".selbar .btn", { hasText: "Снять" })
      .click()
      .catch(() => {});
  }
  // вкладки
  const tabs = [
    "Адреса",
    "Касса и зарплата",
    "Отчёты",
    "Маршруты",
    "Звонки",
    "История",
    "Сотрудники",
    "Аудит",
    "Настройки",
  ];
  for (const t of tabs) {
    const item = page.locator(".nav-item", { hasText: t }).first();
    if (await item.count()) {
      await item.click();
      await page.waitForTimeout(t === "Маршруты" ? 1200 : 700);
      await shot(page, "d-" + t.split(" ")[0].toLowerCase());
    }
  }
  // форма нового заказа
  await page.locator(".nav-item", { hasText: "Заказы" }).first().click();
  await page.waitForTimeout(400);
  await page.locator(".btn", { hasText: "Новый заказ" }).first().click();
  await page.waitForTimeout(300);
  await page
    .locator(".suggest-item")
    .first()
    .click()
    .catch(() => {});
  await page.waitForTimeout(300);
  await shot(page, "d-order-form");
  // карточка заказа
  await page.keyboard.press("Escape");
  await page.waitForTimeout(200);
  await page.locator(".kcard-addr").first().click();
  await page.waitForTimeout(400);
  await shot(page, "d-order-modal");
  await page.keyboard.press("Escape");
  // тёмная тема
  await page.locator(".topbar .iconbtn").last().click();
  await page.waitForTimeout(400);
  await shot(page, "d-orders-dark");
  await page.locator(".nav-item", { hasText: "Настройки" }).first().click();
  await page.waitForTimeout(500);
  await shot(page, "d-settings-dark");
  await ctx.close();
}

// ---------- mobile ----------
{
  const ctx = await browser.newContext({
    viewport: { width: 412, height: 892 },
    deviceScaleFactor: 2,
    isMobile: true,
    hasTouch: true,
    userAgent:
      "Mozilla/5.0 (Linux; Android 15; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Mobile Safari/537.36",
  });
  const page = await ctx.newPage();
  await page.goto("http://127.0.0.1:1420", { waitUntil: "networkidle" });
  await page.waitForSelector(".auth-card");
  await shot(page, "m-login");
  await login(page);
  await page.waitForTimeout(500);
  await shot(page, "m-drafts");
  const nav = page.locator(".m-nav-item");
  const n = await nav.count();
  for (let i = 1; i < n; i++) {
    await nav.nth(i).click();
    await page.waitForTimeout(500);
    await shot(page, "m-tab-" + i);
  }
  // карточка заказа
  await nav.nth(1).click();
  await page.waitForTimeout(400);
  await page.locator(".m-brow").first().click();
  await page.waitForTimeout(500);
  await shot(page, "m-order-sheet");
  await page
    .locator(".m-sheet .m-hbtn")
    .first()
    .click()
    .catch(() => {});
  await page.waitForTimeout(300);
  await page.locator(".btn", { hasText: "Новый заказ" }).click();
  await page.waitForTimeout(500);
  await shot(page, "m-order-form");
  await ctx.close();
}
await browser.close();
