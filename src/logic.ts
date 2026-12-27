import type { Address, CallItem, Order, Snapshot, User } from "./api";

export const MSK_OFFSET_MS = 3 * 3600 * 1000;

export function todayStr(): string {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

export function parseDate(s: string): Date {
  const p = String(s || "")
    .split("-")
    .map(Number);
  if (p.length !== 3 || !p[0]) return new Date();
  return new Date(p[0], p[1] - 1, p[2]);
}

export function addDays(iso: string, n: number): string {
  const d = parseDate(iso);
  d.setDate(d.getDate() + n);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

export function fmtShort(iso?: string): string {
  const p = String(iso || "").split("-");
  return p.length === 3 ? `${p[2]}.${p[1]}` : String(iso || "");
}

export function fmtDateRu(iso?: string): string {
  const p = String(iso || "").split("-");
  return p.length === 3 ? `${p[2]}.${p[1]}.${p[0]}` : String(iso || "");
}

export function fmtDateYearShort(iso?: string): string {
  const p = String(iso || "").split("-");
  return p.length === 3
    ? `${p[2]}.${p[1]}.${p[0].slice(2)}`
    : String(iso || "");
}

export function weekdayLabel(iso: string): string {
  try {
    return new Intl.DateTimeFormat("ru-RU", { weekday: "short" }).format(
      parseDate(iso),
    );
  } catch {
    return "";
  }
}

export function weekdayGenitive(iso: string): string {
  return (
    [
      "воскресенье",
      "понедельник",
      "вторник",
      "среда",
      "четверг",
      "пятница",
      "суббота",
    ][parseDate(iso).getDay()] || ""
  );
}

export function holidaysList(
  settings: Record<string, string> | undefined,
): string[] {
  try {
    const v = JSON.parse(settings?.holidays || "[]");
    return Array.isArray(v)
      ? v.map((x) => String(x).trim()).filter(Boolean)
      : [];
  } catch {
    return [];
  }
}

export function isNonWorking(iso: string, holidays: string[]): boolean {
  return parseDate(iso).getDay() === 0 || holidays.includes(iso);
}

export function workday(iso: string, holidays: string[] = []): string {
  let d = iso || todayStr();
  for (let i = 0; i < 366; i++) {
    if (!isNonWorking(d, holidays)) return d;
    d = addDays(d, 1);
  }
  return d;
}

export function todayMoscow(): string {
  const ms = Date.now() + MSK_OFFSET_MS;
  return new Date(ms).toISOString().slice(0, 10);
}

export function fmtTime(ms?: number | null): string {
  if (!ms) return "—";
  return new Date(ms).toLocaleTimeString("ru-RU", {
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function fmtDateTime(ms?: number | null): string {
  if (!ms) return "—";
  return new Date(ms).toLocaleString("ru-RU", {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function fmtHistoryTime(ms: unknown): string {
  const n = Number(ms) || 0;
  if (!n) return "";
  return new Date(n).toLocaleString("ru-RU", {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}

export function money(n: number | undefined | null): string {
  return `${new Intl.NumberFormat("ru-RU").format(Math.round(Number(n) || 0))} ₽`;
}

export function plural(
  n: number,
  one: string,
  few: string,
  many: string,
): string {
  const a = Math.abs(n) % 100;
  const b = a % 10;
  if (a > 10 && a < 20) return many;
  if (b === 1) return one;
  if (b >= 2 && b <= 4) return few;
  return many;
}

export function stopsWord(n: number): string {
  return plural(n, "остановка", "остановки", "остановок");
}

export function bottlesWord(n: number): string {
  return plural(n, "бутыль", "бутыли", "бутылей");
}

export function ordersWord(n: number): string {
  return plural(n, "заказ", "заказа", "заказов");
}

export function callsWord(n: number): string {
  return plural(n, "звонок", "звонка", "звонков");
}

export function normAddr(s: unknown): string {
  return String(s || "")
    .toLowerCase()
    .replace(/ё/g, "е")
    .replace(/\s+/g, " ")
    .trim();
}

export function phoneKey10(raw: unknown): string {
  const d = String(raw ?? "").replace(/\D/g, "");
  return d.length > 10 ? d.slice(-10) : d;
}

export function callPhoneKey(v: unknown): string {
  let d = String(v ?? "").replace(/\D/g, "");
  if (d.length === 11 && d.startsWith("8")) d = "7" + d.slice(1);
  return d.length >= 10 ? d.slice(-10) : d;
}

export function initials(name: string): string {
  const parts = String(name || "")
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (!parts.length) return "?";
  if (parts.length === 1) return parts[0].slice(0, 1).toUpperCase();
  return (parts[0][0] + parts[1][0]).toUpperCase();
}

export interface Tariff {
  min: number;
  max: number;
  price: number;
}

export function parseTariffs(
  settings: Record<string, string> | undefined,
): Tariff[] {
  const def: Tariff[] = [
    { min: 1, max: 1, price: 300 },
    { min: 2, max: 2, price: 275 },
    { min: 3, max: 0, price: 250 },
  ];
  try {
    const parsed = JSON.parse(settings?.tariffs || "[]");
    if (Array.isArray(parsed) && parsed.length) return parsed;
  } catch {
    /* default */
  }
  return def;
}

export function tariffPerBottle(
  qty: number,
  settings: Record<string, string> | undefined,
): number {
  for (const t of parseTariffs(settings)) {
    const max = Number(t.max) || 0;
    if (qty >= Number(t.min) && (max === 0 || qty <= max))
      return Number(t.price) || 0;
  }
  return 0;
}

export function refundPerBottle(
  settings: Record<string, string> | undefined,
): number {
  return Number(settings?.pump_price || 0);
}

export function depositRate(
  settings: Record<string, string> | undefined,
): number {
  return Number(settings?.deposit || 600);
}

export function deleteMap(settings: Record<string, string> | undefined): {
  list: string[];
  raw: string;
} {
  try {
    const v = JSON.parse(settings?.non_clients || "[]");
    return {
      list: Array.isArray(v) ? v.map(String) : [],
      raw: settings?.non_clients || "[]",
    };
  } catch {
    return { list: [], raw: "[]" };
  }
}

export function paymentLabel(p?: string): string {
  switch (p) {
    case "cashless":
      return "Безнал";
    case "terminal":
      return "Терминал";
    case "cash":
      return "Наличные";
    default:
      return p || "Наличные";
  }
}

export function statusLabel(s?: string): string {
  const map: Record<string, string> = {
    new: "Новый",
    assigned: "Назначен",
    sent: "У курьера",
    received: "Принял",
    viewed: "Просмотрен",
    delivered: "Доставлен",
    cancelled: "Отменён",
  };
  return map[s || "new"] || s || "Новый";
}

export function statusKind(
  s?: string,
): "new" | "assigned" | "sent" | "progress" | "done" | "cancel" {
  switch (s) {
    case "new":
      return "new";
    case "assigned":
      return "assigned";
    case "sent":
      return "sent";
    case "received":
    case "viewed":
      return "progress";
    case "delivered":
      return "done";
    case "cancelled":
      return "cancel";
    default:
      return "sent";
  }
}

export function orderAmountLabel(o: Order): string {
  if (o.payment === "cashless") return "безнал";
  return `${Number(o.priceTotal) || 0} ₽`;
}

export function orderTags(
  o: Order,
  settings?: Record<string, string>,
): string[] {
  const tags: string[] = [];
  if (o.kind === "exchange") tags.push("обмен");
  if (o.kind === "pump") tags.push("только помпа");
  if (o.payment === "terminal") tags.push("Терминал");
  if (Number(o.deposit) > 0) tags.push(`залог ${o.deposit} ₽`);
  else if (Number(o.depositBottles) > 0 && o.kind !== "exchange") {
    tags.push(
      `залог ${Math.round(Number(o.depositBottles) * depositRate(settings))} ₽`,
    );
  }
  if (Number(o.pumpQty) > 0) tags.push(`помпа ×${o.pumpQty}`);
  return tags;
}

export function orderDistrict(
  o: Order,
  addresses: Address[],
  districts: { id: string; name: string }[],
): string {
  const d = String(o?.district || "").trim();
  if (d) return d;
  const addr = addresses.find(
    (a) =>
      (o.addressId && a.id === o.addressId) ||
      normAddr(a.canonical) === normAddr(o.addressText),
  );
  if (!addr) return "";
  return districts.find((x) => x.id === addr.districtId)?.name || "";
}

// ---------- Известные данные адреса (defaults) ----------
export const ORDER_DEFAULT_FIELDS = [
  "phone",
  "payment",
  "paymentDetails",
  "district",
  "kind",
  "bottles",
  "pumpId",
  "pumpQty",
  "pricePerBottle",
  "isOrg",
  "note",
  "depositBottles",
  "courierId",
];

export function orderDefaultsFromOrder(o: Order): Record<string, any> {
  return {
    phone: String(o.phone || ""),
    payment: String(o.payment || "cash"),
    paymentDetails: String(o.paymentDetails || ""),
    district: String(o.district || ""),
    kind: String(o.kind || "water"),
    bottles: Math.max(0, Math.round(Number(o.bottles) || 0)),
    pumpId: String(o.pumpId || ""),
    pumpQty: Math.max(0, Math.round(Number(o.pumpQty) || 0)),
    pricePerBottle:
      (o.pricePerBottle as any) === "" || o.pricePerBottle == null
        ? null
        : Number(o.pricePerBottle),
    isOrg: !!o.isOrg,
    note: String(o.note || ""),
    depositBottles: Math.max(0, Math.round(Number(o.depositBottles) || 0)),
    courierId: String(o.courierId || ""),
  };
}

export function lastOrderForAddress(
  a: Address,
  allOrders: Order[],
): Order | null {
  const key = normAddr(a.canonical);
  const list = allOrders
    .filter(
      (o) =>
        !o.deleted &&
        o.status !== "cancelled" &&
        ((!!o.addressId && o.addressId === a.id) ||
          (!!key && normAddr(o.addressText) === key)),
    )
    .slice()
    .sort(
      (x, y) =>
        (Number(y.updatedAt) || Number(y.createdAt) || 0) -
        (Number(x.updatedAt) || Number(x.createdAt) || 0),
    );
  return list[0] || null;
}

export function lastCallFromList(list: CallItem[]): CallItem | null {
  let best: CallItem | null = null;
  for (const c of list) {
    if (!best || Number(c.incomingAt || 0) > Number(best.incomingAt || 0))
      best = c;
  }
  return best;
}

export function lastCallForAddress(
  a: Address | null | undefined,
  calls: CallItem[],
): CallItem | null {
  if (!a) return null;
  const keys = new Set(
    (a.phones || []).map(callPhoneKey).filter((k) => k.length >= 7),
  );
  if (!keys.size) return null;
  return lastCallFromList(calls.filter((c) => keys.has(callPhoneKey(c.phone))));
}

export function lastCallForOrder(
  o: Pick<Order, "phone" | "addressId" | "addressText"> | null | undefined,
  addresses: Address[],
  calls: CallItem[],
): CallItem | null {
  if (!o) return null;
  const phones: string[] = [];
  if (o.phone) phones.push(String(o.phone));
  const addr = addresses.find(
    (a) =>
      (!!o.addressId && a.id === o.addressId) ||
      String(a.canonical || "").toLowerCase() ===
        String(o.addressText || "").toLowerCase(),
  );
  if (addr) for (const p of addr.phones || []) phones.push(String(p));
  const keys = new Set(phones.map(callPhoneKey).filter((k) => k.length >= 7));
  if (!keys.size) return null;
  return lastCallFromList(calls.filter((c) => keys.has(callPhoneKey(c.phone))));
}

export function knownDefaultsForAddress(
  a: Address,
  allOrders: Order[],
  districts: { id: string; name: string }[],
  calls: CallItem[],
): Record<string, any> {
  const d: Record<string, any> =
    a.defaults && typeof a.defaults === "object" ? a.defaults : {};
  const lastRaw = lastOrderForAddress(a, allOrders);
  const last: Record<string, any> = lastRaw
    ? orderDefaultsFromOrder(lastRaw)
    : {};
  const has = (obj: Record<string, any>, key: string) =>
    !!obj &&
    Object.prototype.hasOwnProperty.call(obj, key) &&
    obj[key] !== undefined;
  const pickStr = (key: string, fallback: string): string => {
    if (has(d, key) && d[key] !== "" && d[key] != null) return String(d[key]);
    if (has(last, key) && last[key] !== "" && last[key] != null)
      return String(last[key]);
    return fallback;
  };
  const pickOwn = (key: string, fallback: any): any => {
    if (has(d, key)) return d[key];
    if (has(last, key)) return last[key];
    return fallback;
  };
  let price: number | null = null;
  if (d.pricePerBottle != null && (d.pricePerBottle as any) !== "")
    price = Number(d.pricePerBottle);
  else if (last.pricePerBottle != null && (last.pricePerBottle as any) !== "")
    price = Number(last.pricePerBottle);
  else if (a.pricePerBottle != null && (a.pricePerBottle as any) !== "")
    price = Number(a.pricePerBottle);
  const bottlesRaw =
    d.bottles != null && d.bottles !== "" ? d.bottles : last.bottles;
  const lastCall = lastCallForAddress(a, calls);
  const districtName = districts.find((x) => x.id === a.districtId)?.name || "";
  return {
    phone: pickStr(
      "phone",
      (lastCall && lastCall.phone) || (a.phones && a.phones[0]) || "",
    ),
    payment: pickStr("payment", "cash"),
    paymentDetails: pickOwn("paymentDetails", ""),
    district: pickStr("district", districtName),
    kind: pickStr("kind", "water"),
    bottles:
      bottlesRaw != null && bottlesRaw !== ""
        ? Math.max(0, Math.round(Number(bottlesRaw) || 0))
        : 1,
    pumpId: pickOwn("pumpId", ""),
    pumpQty: Math.max(0, Math.round(Number(pickOwn("pumpQty", 0)) || 0)),
    pricePerBottle: price,
    isOrg:
      typeof d.isOrg === "boolean"
        ? d.isOrg
        : typeof last.isOrg === "boolean"
          ? last.isOrg
          : !!a.isOrg,
    note: pickOwn("note", String(a.notes || "")),
    depositBottles: Math.max(
      0,
      Math.round(Number(pickOwn("depositBottles", 0)) || 0),
    ),
    courierId: pickOwn("courierId", ""),
  };
}

// ---------- Лимиты партий ----------
export function parseBatchLimitMap(raw: any): Record<string, number> {
  const out: Record<string, number> = {};
  try {
    const parsed = typeof raw === "string" ? JSON.parse(raw) : raw;
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      for (const [key, val] of Object.entries(parsed)) {
        const n = Number(val);
        if (key && Number.isFinite(n) && n > 0) out[key] = Math.round(n);
      }
    }
  } catch {
    /* без ограничения */
  }
  return out;
}

export function courierVisibleOrders(byRoute: Order[], limit: number): Order[] {
  const size = limit;
  let shown = byRoute;
  if (size > 0) {
    let visible = Math.min(byRoute.length, size);
    while (visible < byRoute.length) {
      const activeLeft = byRoute
        .slice(0, visible)
        .filter((o) =>
          ["sent", "received", "viewed"].includes(o.status || ""),
        ).length;
      if (activeLeft > 1) break;
      visible = Math.min(byRoute.length, visible + size);
    }
    shown = byRoute.slice(0, visible);
  }
  return [
    ...shown.filter((o) => o.status !== "delivered"),
    ...shown.filter((o) => o.status === "delivered"),
  ];
}

export interface CourierCash {
  delivered: number;
  bottles: number;
  cash: number;
  cashless: number;
  terminal: number;
  expenses: number;
  salary: number;
  toHandOver: number;
  deposits: number;
  total: number;
}

export function computeCourierCash(
  snap: Snapshot,
  userId: string,
  date: string,
): CourierCash {
  const orders = (snap.orders || []).filter(
    (o) =>
      !o.deleted &&
      o.status === "delivered" &&
      o.deliveryDate === date &&
      o.courierId === userId,
  );
  let bottles = 0;
  let cash = 0;
  let cashless = 0;
  let terminal = 0;
  let deposits = 0;
  for (const o of orders) {
    if (o.kind !== "pump") bottles += Number(o.bottles) || 0;
    const total = Number(o.priceTotal) || 0;
    const dep = Number(o.deposit) || 0;
    deposits += dep;
    if (o.payment === "cashless") cashless += total;
    else if (o.payment === "terminal") terminal += total;
    else cash += total;
  }
  const expenses = (snap.expenses || [])
    .filter((e) => !e.deleted && e.userId === userId && e.date === date)
    .reduce((s, e) => s + (Number(e.amount) || 0), 0);
  const user = (snap.users || []).find((u) => u.id === userId) || snap.me;
  const rate = Number(user?.ratePerBottle) || 0;
  const deductions =
    (snap.deductions || [])
      .filter((x: any) => !x.deleted && x.userId === userId && x.date === date)
      .reduce((s: number, x: any) => s + (Number(x.amount) || 0), 0) || 0;
  const salary = Math.max(0, bottles * rate - deductions);
  const cashInHand = cash + deposits - expenses;
  return {
    delivered: orders.length,
    bottles,
    cash: cashInHand,
    cashless,
    terminal,
    expenses,
    salary,
    toHandOver: cashInHand - salary,
    deposits,
    total: cash + cashless + terminal + deposits,
  };
}

// ---------- История изменений ----------
export const HISTORY_FIELD_LABELS: Record<string, string> = {
  status: "статус",
  payment: "оплата",
  paymentDetails: "детали оплаты",
  note: "примечание",
  priceTotal: "сумма",
  pricePerBottle: "цена за бутыль",
  bottles: "бутыли",
  pumpQty: "помпы",
  deliveryDate: "дата доставки",
  courierId: "курьер",
  routeSeq: "маршрут",
  addressText: "адрес",
  district: "район",
  phone: "телефон",
  deposit: "залог",
  depositBottles: "залог, бут.",
  kind: "вид заказа",
  viewedAt: "просмотрен",
  deliveredAt: "доставлен",
  sentAt: "отправлен",
  receivedAt: "получен",
  deleted: "удалён",
  sendPhone: "нужен номер",
  isOrg: "организация",
};

export function formatHistoryChanges(changes: unknown): string {
  if (!changes || typeof changes !== "object") return "";
  const parts: string[] = [];
  for (const key of Object.keys(changes as Record<string, any>)) {
    if (key === "id" || key === "updatedAt") continue;
    const raw = (changes as Record<string, any>)[key];
    let value = "";
    if (raw === true) value = "да";
    else if (raw === false) value = "нет";
    else if (raw === null || raw === undefined || raw === "") value = "—";
    else if (typeof raw === "object") value = JSON.stringify(raw);
    else {
      value = String(raw);
      if (value.length > 40) value = value.slice(0, 40) + "…";
    }
    parts.push(`${HISTORY_FIELD_LABELS[key] || key}: ${value}`);
  }
  return parts.join(", ");
}

export function courierById(
  users: User[],
  id: string | undefined,
): User | undefined {
  return users.find((u) => u.id === id);
}

export function isoWeekLabel(iso: string): string {
  return `${fmtDateRu(iso)} · ${weekdayLabel(iso)}`;
}

export function monthStart(iso: string): string {
  return iso.slice(0, 8) + "01";
}

export function distributorDoc(settings: Record<string, string>): string {
  return JSON.stringify(settings || {});
}

export function generatePassword(len = 8): string {
  const chars = "abcdefghjkmnpqrstuvwxyz23456789";
  const arr = new Uint32Array(len);
  if (typeof crypto !== "undefined" && crypto.getRandomValues) {
    crypto.getRandomValues(arr);
  } else {
    for (let i = 0; i < len; i++) arr[i] = Math.floor(Math.random() * 1e9);
  }
  return Array.from(arr, (x) => chars[x % chars.length]).join("");
}

// Логин сотрудника — его имя как есть (регистр не важен). При совпадении имён — суффикс.
export function userPresence(
  u: User,
  now = Date.now(),
): { text: string; online: boolean } {
  const seen = Number(u.lastSeenAt || 0);
  if (!seen) return { text: "не подключался", online: false };
  const diff = Math.max(0, now - seen);
  if (diff < 5 * 60 * 1000) return { text: "в сети", online: true };
  if (diff < 60 * 60 * 1000) {
    return {
      text: `был ${Math.max(1, Math.round(diff / 60000))} мин назад`,
      online: false,
    };
  }
  const d = new Date(seen);
  const hm = `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
  const n = new Date(now);
  const sameDay =
    d.getFullYear() === n.getFullYear() &&
    d.getMonth() === n.getMonth() &&
    d.getDate() === n.getDate();
  if (sameDay) return { text: `был сегодня в ${hm}`, online: false };
  const iso = `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  return { text: `был ${fmtDateRu(iso)} в ${hm}`, online: false };
}

export function makeUniqueLogin(name: string, taken: string[]): string {
  const base =
    String(name || "")
      .trim()
      .toLowerCase() || "user";
  const set = new Set(
    taken
      .map((x) =>
        String(x || "")
          .trim()
          .toLowerCase(),
      )
      .filter(Boolean),
  );
  if (!set.has(base)) return base;
  for (let i = 2; i < 1000; i++) {
    const candidate = `${base} ${i}`;
    if (!set.has(candidate)) return candidate;
  }
  return `${base} ${Math.floor(1000 + Math.random() * 9000)}`;
}
