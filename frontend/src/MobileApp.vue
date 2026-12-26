<script setup lang="ts">
import {
  computed,
  nextTick,
  onMounted,
  onUnmounted,
  reactive,
  ref,
  watch,
} from "vue";
import * as Svc from "./service";
import { onSnapshotApplied } from "./native";
import WaitDots from "./WaitDots.vue";
import MSelect from "./MSelect.vue";

type AnyObj = Record<string, any>;

const state = reactive<AnyObj>({
  serverUrl: "",
  hasToken: false,
  snapshot: null,
  pendingCount: 0,
  lastSyncAt: 0,
  lastError: "",
});
const stateLoaded = ref(false);
const STATE_CACHE_KEY = "wd-state-cache-v1";
let stateCacheTimer: number | undefined;
let stateStamp = "";
function writeStateCacheNow() {
  try {
    localStorage.setItem(STATE_CACHE_KEY, JSON.stringify({ ...state }));
  } catch {
    /* кэш необязателен (например, превышена квота) */
  }
}
function scheduleStateCacheWrite() {
  if (stateCacheTimer) window.clearTimeout(stateCacheTimer);
  stateCacheTimer = window.setTimeout(writeStateCacheNow, 250);
}
try {
  const cached = JSON.parse(localStorage.getItem(STATE_CACHE_KEY) || "null");
  if (cached && typeof cached === "object" && "hasToken" in cached) {
    Object.assign(state, cached);
    stateLoaded.value = true;
  }
} catch {
  /* некорректный кэш — начнём с экрана загрузки */
}

const authMode = ref<"staff" | "admin">("staff");
const reqName = ref("");
const staffPassword = ref("");
const adminLogin = ref("admin");
const adminPassword = ref("");
const authError = ref("");
const toast = ref("");
let toastTimer: number | undefined;
function showToast(msg: string) {
  toast.value = msg;
  if (toastTimer) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (toast.value = ""), 2600);
}

// ---------- Тема оформления ----------
type ThemeMode = "system" | "light" | "dark";
const themeMode = ref<ThemeMode>("system");
const darkMedia =
  typeof window.matchMedia === "function"
    ? window.matchMedia("(prefers-color-scheme: dark)")
    : null;
function applyTheme() {
  const dark =
    themeMode.value === "dark" ||
    (themeMode.value === "system" && !!darkMedia?.matches);
  document.documentElement.setAttribute("data-theme", dark ? "dark" : "light");
  try {
    localStorage.setItem("wd-theme", themeMode.value);
  } catch {
    /* ignore */
  }
  void Svc.SetTheme(dark);
}
function setThemeMode(mode: ThemeMode) {
  themeMode.value = mode;
  applyTheme();
}
function onSystemThemeChange() {
  if (themeMode.value === "system") applyTheme();
}
try {
  const savedTheme = localStorage.getItem("wd-theme");
  if (
    savedTheme === "system" ||
    savedTheme === "light" ||
    savedTheme === "dark"
  ) {
    themeMode.value = savedTheme;
  }
} catch {
  /* ignore */
}
applyTheme();

function applyState(raw: string) {
  try {
    const s = JSON.parse(raw);
    if (!s || typeof s !== "object") return;
    const prevSnapshot = state.snapshot || null;
    const prevServer = state.serverUrl;
    const prevSync = state.lastSyncAt;
    const prevPending = state.pendingCount;
    const prevDraftsRev = state.draftsRev;
    Object.assign(state, s);
    if (s.snapshot && s.snapshot !== prevSnapshot) {
      onSnapshotApplied(prevSnapshot, s.snapshot);
    }
    if (
      s.snapshot !== prevSnapshot ||
      state.serverUrl !== prevServer ||
      state.lastSyncAt !== prevSync ||
      state.pendingCount !== prevPending ||
      state.draftsRev !== prevDraftsRev
    ) {
      scheduleStateCacheWrite();
    }
  } catch (e) {
    console.error("state", e);
  }
}
async function refresh() {
  const epoch = Svc.mutationCounter();
  try {
    const stamp = await Svc.GetStateStamp();
    if (epoch !== Svc.mutationCounter()) return;
    if (stateLoaded.value && stamp === stateStamp) return;
    const raw = await Svc.GetState();
    if (epoch !== Svc.mutationCounter()) return;
    applyState(raw);
    stateLoaded.value = true;
    stateStamp = stamp;
  } catch (e) {
    console.error("refresh", e);
  }
}
function applyWrapped(raw: string): boolean {
  try {
    const res = JSON.parse(raw);
    if (res?.ok === false) {
      authError.value = res.error || "Ошибка";
      return false;
    }
    if (res?.state) applyState(JSON.stringify(res.state));
    return res?.ok !== false;
  } catch {
    return false;
  }
}

const snap = computed<AnyObj | null>(() => state.snapshot || null);
const me = computed<AnyObj | null>(() => snap.value?.me || null);
const roles = computed<string[]>(() => me.value?.roles || []);
const isAdmin = computed(() => roles.value.includes("admin"));
const isDispatcher = computed(
  () => isAdmin.value || roles.value.includes("dispatcher"),
);
const isCourier = computed(() => roles.value.includes("courier"));
const canSeePhone = computed(
  () => isDispatcher.value || me.value?.permissions?.show_phone !== false,
);
const nonDeleted = (arr: AnyObj[] | undefined) =>
  (arr || []).filter((x) => !x.deleted);
const users = computed<AnyObj[]>(() => nonDeleted(snap.value?.users));
const addresses = computed<AnyObj[]>(() => nonDeleted(snap.value?.addresses));
const districts = computed<AnyObj[]>(() => nonDeleted(snap.value?.districts));
const couriers = computed<AnyObj[]>(() =>
  users.value.filter(
    (u) => (u.roles || []).includes("courier") && u.status === "approved",
  ),
);
const allOrders = computed<AnyObj[]>(() => nonDeleted(snap.value?.orders));
const settings = computed<AnyObj>(() => snap.value?.settings || {});

function todayStr() {
  const d = new Date();
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}
function parseDate(s: string) {
  const p = String(s || "")
    .split("-")
    .map(Number);
  if (p.length !== 3 || !p[0]) return new Date();
  return new Date(p[0], p[1] - 1, p[2]);
}
function addDays(iso: string, n: number) {
  const d = parseDate(iso);
  d.setDate(d.getDate() + n);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}
function holidays(): string[] {
  try {
    const v = JSON.parse(settings.value.holidays || "[]");
    return Array.isArray(v) ? v.map((x) => String(x).trim()) : [];
  } catch {
    return [];
  }
}
const holidayList = computed(() => holidays());
function isNonWorking(iso: string) {
  const d = parseDate(iso);
  return d.getDay() === 0 || holidayList.value.includes(iso);
}
function workday(iso: string) {
  let d = iso || todayStr();
  for (let i = 0; i < 366; i++) {
    if (!isNonWorking(d)) return d;
    d = addDays(d, 1);
  }
  return d;
}
function fmtShort(iso: string) {
  const p = String(iso || "").split("-");
  return p.length === 3 ? `${p[2]}.${p[1]}` : iso;
}
function fmtDateRu(iso: string) {
  const p = String(iso || "").split("-");
  return p.length === 3 ? `${p[2]}.${p[1]}.${p[0]}` : iso;
}
function weekdayLabel(iso: string) {
  try {
    return new Intl.DateTimeFormat("ru-RU", { weekday: "short" }).format(
      parseDate(iso),
    );
  } catch {
    return "";
  }
}
const today = todayStr();
const selectedDate = ref(workday(today));

function dateCount(d: string) {
  return allOrders.value.filter(
    (o) => o.deliveryDate === d && o.status !== "delivered",
  ).length;
}
function districtName(id: string) {
  return districts.value.find((d) => d.id === id)?.name || "";
}
function normAddr(s: string) {
  return String(s || "")
    .toLowerCase()
    .replace(/ё/g, "е")
    .replace(/\s+/g, " ")
    .trim();
}
const historyFieldLabels: AnyObj = {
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
};
function formatHistoryTime(ms: unknown): string {
  const n = Number(ms) || 0;
  if (!n) return "";
  return new Date(n).toLocaleString("ru-RU", {
    day: "2-digit",
    month: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}
function formatHistoryChanges(changes: unknown): string {
  if (!changes || typeof changes !== "object") return "";
  const parts: string[] = [];
  for (const key of Object.keys(changes as AnyObj)) {
    if (key === "id" || key === "updatedAt") continue;
    const raw = (changes as AnyObj)[key];
    let value = "";
    if (raw === true) value = "да";
    else if (raw === false) value = "нет";
    else if (raw === null || raw === undefined || raw === "") value = "—";
    else if (typeof raw === "object") value = JSON.stringify(raw);
    else {
      value = String(raw);
      if (value.length > 40) value = value.slice(0, 40) + "…";
    }
    parts.push(`${historyFieldLabels[key] || key}: ${value}`);
  }
  return parts.join(", ");
}
function orderDistrict(o: AnyObj) {
  const d = String(o?.district || "").trim();
  if (d) return d;
  const addr = addresses.value.find(
    (a) =>
      (o.addressId && a.id === o.addressId) ||
      normAddr(a.canonical) === normAddr(o.addressText),
  );
  return addr ? districtName(addr.districtId) : "";
}
const paymentLabels: AnyObj = {
  cash: "Наличные",
  cashless: "Безнал",
  terminal: "Терминал",
};
function phoneKey10Mobile(raw: unknown): string {
  const d = String(raw ?? "").replace(/\D/g, "");
  return d.length > 10 ? d.slice(-10) : d;
}
// «Не клиент»: заказ удаляется; при постоянном выборе номер попадает в
// настройку non_clients, чтобы звонки с него больше не создавали заказы.
async function markOrderNotClient(o: AnyObj, permanent: boolean) {
  if (!o) return;
  const k = phoneKey10Mobile(o.phone);
  const now = Date.now();
  const items: { entity: string; data: AnyObj }[] = [];
  if (permanent && k) {
    let list: string[] = [];
    try {
      const parsed = JSON.parse(String(settings.value?.non_clients || "[]"));
      if (Array.isArray(parsed)) list = parsed.map((x: any) => String(x));
    } catch {
      list = [];
    }
    if (!list.some((x) => phoneKey10Mobile(x) === k)) list.push(k);
    items.push({
      entity: "setting",
      data: { key: "non_clients", value: JSON.stringify(list), updatedAt: now },
    });
  }
  const targets: AnyObj[] = [o];
  if (permanent && k) {
    for (const x of allOrders.value) {
      if (!x || x.id === o.id || x.deleted) continue;
      if (
        x.callAuto &&
        x.status === "new" &&
        !x.courierId &&
        phoneKey10Mobile(x.phone) === k
      )
        targets.push(x);
    }
  }
  targets.forEach((x, i) => {
    items.push({
      entity: "order",
      data: { ...x, deleted: true, updatedAt: now + i },
    });
  });
  try {
    applyState(await Svc.MutateBatch(JSON.stringify(items)));
    showToast(
      permanent
        ? "Заказ удалён: контакт — не клиент (навсегда)"
        : "Заказ удалён: не клиент (разово)",
    );
  } catch {
    showToast("Не удалось сохранить");
  }
}
function orderAmountLabel(o: AnyObj): string {
  if (o.payment === "cashless") return "безнал";
  return `${Number(o.priceTotal) || 0} ₽`;
}
function stopsWord(n: number): string {
  const a = Math.abs(n) % 100;
  const b = a % 10;
  if (a > 10 && a < 20) return "остановок";
  if (b === 1) return "остановка";
  if (b >= 2 && b <= 4) return "остановки";
  return "остановок";
}
function branchInitials(name: string): string {
  const parts = String(name || "")
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (!parts.length) return "?";
  if (parts.length === 1) return parts[0].slice(0, 1).toUpperCase();
  return (parts[0][0] + parts[1][0]).toUpperCase();
}
function branchStatus(o: AnyObj): { cls: string; label: string } {
  if (o.status === "new") return { cls: "new", label: "новый" };
  if (o.status === "assigned") return { cls: "assigned", label: "назначен" };
  if (o.status === "received") return { cls: "sent", label: "принял" };
  if (o.status === "viewed") return { cls: "sent", label: "просмотрен" };
  if (o.status === "delivered") return { cls: "delivered", label: "доставлен" };
  return { cls: "sent", label: "у курьера" };
}
const statusLabels: AnyObj = {
  new: "Новый",
  assigned: "Назначен",
  sent: "Отправлен",
  received: "Получен",
  viewed: "Просмотрен",
  delivered: "Доставлен",
  cancelled: "Отменён",
};
function courierName(id: string) {
  return couriers.value.find((c) => c.id === id)?.name || "";
}

const authRequesting = ref(false);
const authLoggingIn = ref(false);

// ---------- Вход ----------
async function loginStaff() {
  if (authRequesting.value) return;
  authError.value = "";
  const login = reqName.value.trim();
  if (!login) {
    authError.value = "Введите логин";
    return;
  }
  if (!staffPassword.value) {
    authError.value = "Введите пароль";
    return;
  }
  authRequesting.value = true;
  try {
    const raw = await Svc.Login(login, staffPassword.value);
    if (applyWrapped(raw)) staffPassword.value = "";
  } catch {
    authError.value = "Нет связи с сервером";
  } finally {
    authRequesting.value = false;
  }
}
async function loginAdmin() {
  if (authLoggingIn.value) return;
  authError.value = "";
  authLoggingIn.value = true;
  try {
    const raw = await Svc.AdminLoginPassword(
      adminLogin.value.trim(),
      adminPassword.value,
    );
    if (applyWrapped(raw)) {
      adminPassword.value = "";
      await refresh();
    }
  } catch {
    authError.value = "Нет связи с сервером";
  } finally {
    authLoggingIn.value = false;
  }
}
async function logout() {
  applyState(await Svc.Logout());
  adminUnlocked.value = false;
  activeTab.value = firstTab.value;
}
const syncing = ref(false);
const SYNC_MIN_SPIN = 600;
async function doSync() {
  if (syncing.value) return;
  syncing.value = true;
  const started = Date.now();
  try {
    applyState(await Svc.Sync());
  } catch {
    showToast("Не удалось синхронизироваться");
  } finally {
    const left = SYNC_MIN_SPIN - (Date.now() - started);
    if (left > 0) await new Promise((r) => window.setTimeout(r, left));
    syncing.value = false;
  }
}

// ---------- Навигация ----------
type TabId = "dispatcher" | "drafts" | "courier" | "cash" | "helper" | "more";
const activeTab = ref<TabId>("drafts");
const tabs = computed<{ id: TabId; label: string; icon: string }[]>(() => {
  const list: { id: TabId; label: string; icon: string }[] = [];
  if (isDispatcher.value) {
    list.push({ id: "drafts", label: "Звонки", icon: "☎" });
    list.push({ id: "dispatcher", label: "Заказы", icon: "▤" });
  }
  if (isCourier.value)
    list.push({ id: "courier", label: "Доставки", icon: "◉" });
  if (isCourier.value) list.push({ id: "cash", label: "Касса", icon: "₽" });
  if (roles.value.includes("helper"))
    list.push({ id: "helper", label: "Помощник", icon: "☑" });
  list.push({ id: "more", label: "Ещё", icon: "⋯" });
  return list;
});
const firstTab = computed<TabId>(() => tabs.value[0]?.id || "more");
function activeTabStorageKey(userId: string): string {
  return `wd-active-tab:${userId || "default"}`;
}
function readSavedTab(userId: string): TabId | null {
  try {
    const raw = localStorage.getItem(activeTabStorageKey(userId));
    if (
      raw &&
      ["dispatcher", "drafts", "courier", "cash", "helper", "more"].includes(
        raw,
      )
    ) {
      return raw as TabId;
    }
  } catch {
    /* ignore */
  }
  return null;
}
function saveActiveTab(tab: TabId) {
  const uid = String(me.value?.id || "");
  if (!uid) return;
  try {
    localStorage.setItem(activeTabStorageKey(uid), tab);
  } catch {
    /* ignore */
  }
}
function applyStartupTab() {
  const uid = String(me.value?.id || "");
  const saved = uid ? readSavedTab(uid) : null;
  if (saved && tabs.value.some((x) => x.id === saved)) {
    activeTab.value = saved;
  } else {
    activeTab.value = firstTab.value;
  }
}
watch(activeTab, (tab) => {
  if (state.hasToken && me.value?.id && tabs.value.some((x) => x.id === tab)) {
    saveActiveTab(tab);
  }
});
watch(tabs, () => {
  if (tabs.value.some((x) => x.id === activeTab.value)) return;
  const uid = String(me.value?.id || "");
  const saved = uid ? readSavedTab(uid) : null;
  activeTab.value =
    saved && tabs.value.some((x) => x.id === saved) ? saved : firstTab.value;
});
watch(
  () => String(me.value?.id || ""),
  (id) => {
    if (id && state.hasToken) applyStartupTab();
  },
);

// ---------- Заказы ----------
type DispatcherFilter = "all" | "new" | "assigned" | "sent" | "delivered";
const DISPATCHER_FILTERS: { id: DispatcherFilter; label: string }[] = [
  { id: "all", label: "Все" },
  { id: "new", label: "Новые" },
  { id: "assigned", label: "Назначены" },
  { id: "sent", label: "У курьера" },
  { id: "delivered", label: "Доставлены" },
];
const dispatcherFilter = ref<DispatcherFilter>("all");
const dispatcherCourier = ref("");
const collapsedBranches = ref<Record<string, boolean>>({});
function collapsedStorageKey(userId: string): string {
  return `wd-collapsed-branches:${userId || "default"}`;
}
function loadCollapsedBranches(userId: string) {
  try {
    const parsed = JSON.parse(
      localStorage.getItem(collapsedStorageKey(userId)) || "{}",
    );
    collapsedBranches.value =
      parsed && typeof parsed === "object" && !Array.isArray(parsed)
        ? parsed
        : {};
  } catch {
    collapsedBranches.value = {};
  }
}
function saveCollapsedBranches() {
  try {
    localStorage.setItem(
      collapsedStorageKey(String(me.value?.id || "")),
      JSON.stringify(collapsedBranches.value),
    );
  } catch {
    /* ignore */
  }
}
watch(
  () => String(me.value?.id || ""),
  (id) => loadCollapsedBranches(id),
  { immediate: true },
);
function toggleBranch(id: string) {
  collapsedBranches.value = {
    ...collapsedBranches.value,
    [id]: !collapsedBranches.value[id],
  };
  saveCollapsedBranches();
}
const dayOrders = computed<AnyObj[]>(() => {
  return allOrders.value
    .filter((o) => {
      if (o.deliveryDate !== selectedDate.value) return false;
      if (o.status === "cancelled") return false;
      if (isCourier.value && !isDispatcher.value) {
        if (o.courierId !== me.value?.id) return false;
      }
      return true;
    })
    .sort((a, b) => {
      const ra = a.routeSeq || 0;
      const rb = b.routeSeq || 0;
      if (ra !== rb) return ra - rb;
      return (a.createdAt || 0) - (b.createdAt || 0);
    });
});
const dispatcherOrders = computed(() => {
  return dayOrders.value.filter((o) => {
    if (dispatcherCourier.value && o.courierId !== dispatcherCourier.value)
      return false;
    if (
      dispatcherFilter.value === "new" &&
      o.status !== "new" &&
      o.status !== "assigned"
    )
      return false;
    if (
      dispatcherFilter.value === "assigned" &&
      o.courierId &&
      o.status === "assigned"
    )
      return false;
    if (
      dispatcherFilter.value === "sent" &&
      !["sent", "received", "viewed"].includes(o.status)
    )
      return false;
    if (dispatcherFilter.value === "delivered" && o.status !== "delivered")
      return false;
    return true;
  });
});
type DispatcherBranch = {
  id: string;
  kind: "new" | "courier";
  name: string;
  initials: string;
  tone: number;
  orders: AnyObj[];
  stops: number;
  bottles: number;
  delivered: number;
  progress: number;
};
const dispatcherBranches = computed<DispatcherBranch[]>(() => {
  const unassigned: AnyObj[] = [];
  const byCourier = new Map<string, AnyObj[]>();
  for (const o of dispatcherOrders.value) {
    if (!o.courierId && o.status !== "delivered") {
      unassigned.push(o);
      continue;
    }
    const cid = String(o.courierId || "");
    const list = byCourier.get(cid);
    if (list) list.push(o);
    else byCourier.set(cid, [o]);
  }
  const stats = (orders: AnyObj[]) => {
    let bottles = 0;
    let delivered = 0;
    for (const o of orders) {
      if (o.kind !== "pump") bottles += Number(o.bottles) || 0;
      if (o.status === "delivered") delivered++;
    }
    return {
      stops: orders.length,
      bottles,
      delivered,
      progress: orders.length
        ? Math.round((delivered / orders.length) * 100)
        : 0,
    };
  };
  const groups: DispatcherBranch[] = [];
  if (unassigned.length) {
    groups.push({
      id: "__new__",
      kind: "new",
      name: "Новые",
      initials: "",
      tone: 0,
      orders: unassigned,
      ...stats(unassigned),
    });
  }
  const knownIds = couriers.value
    .map((c: AnyObj) => String(c.id))
    .filter((id) => byCourier.has(id));
  const otherIds = Array.from(byCourier.keys()).filter(
    (id) => !knownIds.includes(id),
  );
  for (const [index, cid] of [...knownIds, ...otherIds].entries()) {
    const orders = byCourier.get(cid) || [];
    const ordered = [
      ...orders.filter((o) => o.status !== "delivered"),
      ...orders.filter((o) => o.status === "delivered"),
    ];
    const name =
      cid && courierName(cid)
        ? courierName(cid)
        : cid
          ? "Курьер"
          : "Без курьера";
    groups.push({
      id: cid || "__none__",
      kind: "courier",
      name,
      initials: branchInitials(name),
      tone: index % 3,
      orders: ordered,
      ...stats(ordered),
    });
  }
  return groups;
});
function parseBatchLimitMap(raw: any): Record<string, number> {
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
    /* пусто или старый формат — без ограничения */
  }
  return out;
}
const courierBatchLimits = computed<Record<string, number>>(() =>
  parseBatchLimitMap(snap.value?.settings?.send_batch_size),
);
function courierBatchLimit(courierId: string): number {
  return courierBatchLimits.value[courierId] || 0;
}
const limitSavingId = ref("");
async function setCourierBatchLimit(courierId: string, value: number) {
  if (limitSavingId.value) return;
  const n = Number.isFinite(value) && value > 0 ? Math.round(value) : 0;
  if (n === courierBatchLimit(courierId)) return;
  const next = { ...courierBatchLimits.value };
  if (n > 0) next[courierId] = n;
  else delete next[courierId];
  const name =
    couriers.value.find((c: AnyObj) => c.id === courierId)?.name || "Курьер";
  limitSavingId.value = courierId;
  try {
    applyState(
      await Svc.Mutate(
        "setting",
        JSON.stringify({
          key: "send_batch_size",
          value: Object.keys(next).length ? JSON.stringify(next) : "",
          updatedAt: Date.now(),
        }),
      ),
    );
    showToast(
      n > 0
        ? `${name}: показывается по ${n} заказов`
        : `${name}: видит все отправленные заказы`,
    );
  } finally {
    limitSavingId.value = "";
  }
}
function onCourierBatchInput(courierId: string, e: Event) {
  const inp = e.target as HTMLInputElement;
  const v = parseInt(inp.value, 10);
  if (!Number.isFinite(v) || v <= 0) {
    const cur = courierBatchLimit(courierId);
    inp.value = cur > 0 ? String(cur) : "";
    return;
  }
  void setCourierBatchLimit(courierId, v);
}
const myBatchLimit = computed(() => courierBatchLimit(me.value?.id || ""));
const courierOrders = computed(() => {
  const byRoute = dayOrders.value
    .filter(
      (o) =>
        o.courierId === me.value?.id &&
        ["sent", "received", "viewed", "delivered"].includes(o.status),
    )
    .sort((a, b) => (a.routeSeq || 999) - (b.routeSeq || 999));
  const size = myBatchLimit.value;
  let shown = byRoute;
  if (size > 0) {
    let visible = Math.min(byRoute.length, size);
    while (visible < byRoute.length) {
      const activeLeft = byRoute
        .slice(0, visible)
        .filter((o) =>
          ["sent", "received", "viewed"].includes(o.status),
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
});
const courierRoute = computed(() => {
  let bottles = 0;
  for (const o of courierOrders.value) {
    if (o.kind !== "pump") bottles += Number(o.bottles) || 0;
  }
  return { stops: courierOrders.value.length, bottles };
});
const helperOrders = computed(() => {
  const courier = couriers.value.find((c) => c.id === me.value?.courierId);
  if (!courier) return [];
  return dayOrders.value
    .filter(
      (o) =>
        o.courierId === courier.id &&
        ["sent", "received", "viewed", "delivered"].includes(o.status),
    )
    .sort((a, b) => (a.routeSeq || 999) - (b.routeSeq || 999));
});

function tariffPerBottle(qty: number): number {
  const def = [
    { min: 1, max: 1, price: 300 },
    { min: 2, max: 2, price: 275 },
    { min: 3, max: 0, price: 250 },
  ];
  let tariffs = def;
  try {
    const parsed = JSON.parse(settings.value.tariffs || "[]");
    if (Array.isArray(parsed) && parsed.length) tariffs = parsed;
  } catch {
    /* default */
  }
  for (const t of tariffs) {
    const max = Number(t.max) || 0;
    if (qty >= Number(t.min) && (max === 0 || qty <= max))
      return Number(t.price) || 0;
  }
  return 0;
}
function pricePerBottle(o: AnyObj): number {
  if (o.pricePerBottle != null && o.pricePerBottle !== "")
    return Number(o.pricePerBottle);
  return tariffPerBottle(Number(o.bottles) || 0);
}
function addressPrice(a: AnyObj | undefined) {
  if (!a || a.pricePerBottle == null) return null;
  return a.pricePerBottle;
}
function addressLabel(a: AnyObj) {
  const p = pricePerBottle({ bottles: 1, pricePerBottle: a.pricePerBottle });
  return p > 0 ? `${p} ₽/бут` : "тариф";
}

// ---------- Шторка заказа ----------
const sheet = ref<
  "order" | "new" | "calls" | "expense" | "limit" | "staff-form" | null
>(null);
const activeOrder = ref<AnyObj | null>(null);
const addressQuery = ref("");
const showSuggest = ref(false);
const addressSuggestions = computed(() => {
  const q = (addressQuery.value || "").toLowerCase().replace(/ё/g, "е").trim();
  if (!q) return addresses.value.slice(0, 6);
  return addresses.value
    .filter((a) =>
      [a.canonical, ...(a.phones || []), ...(a.aliases || [])]
        .join(" ")
        .toLowerCase()
        .replace(/ё/g, "е")
        .includes(q),
    )
    .slice(0, 8);
});

const orderForm = reactive<AnyObj>({
  id: "",
  addressId: "",
  addressText: "",
  district: "",
  phone: "",
  payment: "cash",
  paymentDetails: "",
  deliveryDate: today,
  kind: "water",
  bottles: 1,
  pumpQty: 0,
  depositBottles: 0,
  deposit: 0,
  priceTotal: 0,
  pricePerBottle: null,
  courierId: "",
  routeSeq: 0,
  status: "new",
  note: "",
  isOrg: false,
  sendPhone: false,
});
const editingOrder = ref<AnyObj | null>(null);
const editingDraftId = ref("");
const keepFormPhone = ref(false);
const priceCustom = ref(false);
const contactOpen = ref(false);
const deliveryDateInput = ref<HTMLInputElement | null>(null);
const bottleButtonsRow = ref<HTMLElement | null>(null);
const bottleButtonCount = ref(7);
let bottleButtonsObserver: ResizeObserver | null = null;
function measureBottleButtons() {
  const el = bottleButtonsRow.value;
  const width = el?.clientWidth || 0;
  if (width <= 0) return;
  const gap = 6;
  const minWidth = 34;
  bottleButtonCount.value = Math.max(
    1,
    Math.floor((width + gap) / (minWidth + gap)),
  );
}
const mobileBottleButtons = computed(() =>
  Array.from({ length: bottleButtonCount.value }, (_, i) => i + 1),
);
async function connectBottleButtonsObserver() {
  await nextTick();
  const el = bottleButtonsRow.value;
  if (!el) return;
  if (typeof ResizeObserver === "undefined") {
    measureBottleButtons();
    return;
  }
  bottleButtonsObserver?.disconnect();
  bottleButtonsObserver = new ResizeObserver(measureBottleButtons);
  bottleButtonsObserver.observe(el);
  measureBottleButtons();
}
watch(sheet, (v) => {
  if (v === "new") {
    void connectBottleButtonsObserver();
  } else {
    bottleButtonsObserver?.disconnect();
    bottleButtonsObserver = null;
  }
});
const DELIVERY_WEEKDAYS = [
  "Воскресенье",
  "Понедельник",
  "Вторник",
  "Среда",
  "Четверг",
  "Пятница",
  "Суббота",
];
const quickDeliveryOptions = computed<
  { date: string; label: string; weekday: string }[]
>(() => {
  const base = todayStr();
  const labels = ["Сегодня", "Завтра", "Послезавтра"];
  const out: { date: string; label: string; weekday: string }[] = [];
  let prev = "";
  for (let i = 0; i < 3; i++) {
    const nominal = addDays(base, i);
    let date = workday(nominal);
    if (prev && date <= prev) date = workday(addDays(prev, 1));
    prev = date;
    const weekday = DELIVERY_WEEKDAYS[parseDate(date).getDay()] || "";
    out.push({
      date,
      weekday,
      label: date !== nominal ? weekday : labels[i],
    });
  }
  return out;
});
const quickDeliveryDates = computed(() =>
  quickDeliveryOptions.value.map((o) => o.date),
);
function openDeliveryCalendar() {
  const el = deliveryDateInput.value;
  if (!el) return;
  try {
    const anyEl = el as any;
    if (typeof anyEl.showPicker === "function") {
      anyEl.showPicker();
      return;
    }
  } catch {
    /* fallback ниже */
  }
  el.focus();
  el.click();
}
function onDeliveryDatePicked() {
  orderForm.deliveryDate = workday(orderForm.deliveryDate || todayStr());
}

function recalcForm() {
  const b = Math.max(0, Math.round(Number(orderForm.bottles) || 0));
  const pq = Math.max(0, Math.round(Number(orderForm.pumpQty) || 0));
  const db = Math.max(0, Math.round(Number(orderForm.depositBottles) || 0));
  const dep = Number(settings.value.deposit || 600);
  const pump = Number(settings.value.pump_price || 0);
  orderForm.bottles = b;
  orderForm.pumpQty = pq;
  orderForm.depositBottles = db;
  orderForm.deposit = db * dep;
  const pumpSum = pq * pump;
  const tariff = tariffPerBottle(b);
  if (!priceCustom.value && orderForm.kind !== "exchange") {
    orderForm.pricePerBottle = tariff > 0 ? tariff : null;
  }
  if (orderForm.kind === "exchange") {
    orderForm.priceTotal = pumpSum;
    return;
  }
  const pb =
    orderForm.pricePerBottle != null && orderForm.pricePerBottle !== ""
      ? Number(orderForm.pricePerBottle)
      : tariff;
  orderForm.priceTotal = pb * b + pumpSum;
}
function onPriceInput(e: Event) {
  const raw = (e.target as HTMLInputElement).value;
  priceCustom.value = true;
  orderForm.pricePerBottle = raw === "" ? null : Number(raw);
  recalcForm();
}
function clearPrice() {
  priceCustom.value = true;
  orderForm.pricePerBottle = null;
  recalcForm();
}
const PAYMENT_OPTIONS = [
  { value: "cash", label: "Наличные" },
  { value: "cashless", label: "Безнал" },
  { value: "terminal", label: "Терминал" },
];
const dispatcherFilterOptions = computed(() =>
  DISPATCHER_FILTERS.map((f) => ({ value: f.id, label: f.label })),
);
const dispatcherCourierOptions = computed(() => [
  { value: "", label: "Все курьеры" },
  ...couriers.value.map((c: AnyObj) => ({
    value: String(c.id),
    label: String(c.name || "Курьер"),
  })),
]);
const districtSelectOptions = computed(() => {
  const names = Array.from(
    new Set(
      districts.value
        .map((d: AnyObj) => String(d.name || "").trim())
        .filter(Boolean),
    ),
  );
  const canonicalByKey = new Map<string, string>();
  for (const name of names) canonicalByKey.set(name.toLowerCase(), name);
  const counts = new Map<string, number>();
  for (const o of allOrders.value) {
    if (o.status === "cancelled") continue;
    const raw = orderDistrict(o).trim();
    if (!raw) continue;
    const name = canonicalByKey.get(raw.toLowerCase()) || raw;
    counts.set(name, (counts.get(name) || 0) + 1);
  }
  const cur = String(orderForm.district || "").trim();
  if (cur && !names.includes(cur)) names.push(cur);
  names.sort((a, b) => {
    const diff = (counts.get(b) || 0) - (counts.get(a) || 0);
    if (diff !== 0) return diff;
    return a.localeCompare(b, "ru");
  });
  return [
    { value: "", label: "— не выбран —" },
    ...names.map((name) => ({ value: name, label: name })),
  ];
});
const orderCourierSelectOptions = computed(() => {
  const list = couriers.value.map((c: AnyObj) => ({
    value: String(c.id),
    label: String(c.name || "Курьер"),
  }));
  const cur = String(orderForm.courierId || "");
  if (cur && !list.some((o) => o.value === cur)) {
    const u = users.value.find((x: AnyObj) => String(x.id) === cur);
    list.push({ value: cur, label: String(u?.name || "Курьер") });
  }
  return [{ value: "", label: "Не назначен" }, ...list];
});

const ORDER_DEFAULT_FIELDS_M = [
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
let autoFillBaselineMobile: AnyObj = {};
function sameAnyMobile(a: any, b: any): boolean {
  return JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
}
function orderDefaultsFromOrderMobile(o: AnyObj): AnyObj {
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
      o.pricePerBottle === "" || o.pricePerBottle == null
        ? null
        : Number(o.pricePerBottle),
    isOrg: !!o.isOrg,
    note: String(o.note || ""),
    depositBottles: Math.max(0, Math.round(Number(o.depositBottles) || 0)),
    courierId: String(o.courierId || ""),
  };
}
function lastOrderForAddressMobile(a: AnyObj): AnyObj | null {
  const key = normAddr(a.canonical);
  const list = allOrders.value
    .filter(
      (o: AnyObj) =>
        !o.deleted &&
        o.status !== "cancelled" &&
        ((!!o.addressId && o.addressId === a.id) ||
          (!!key && normAddr(o.addressText) === key)),
    )
    .slice()
    .sort(
      (x: AnyObj, y: AnyObj) =>
        (Number(y.updatedAt) || Number(y.createdAt) || 0) -
        (Number(x.updatedAt) || Number(x.createdAt) || 0),
    );
  return list[0] || null;
}
function knownDefaultsForAddressMobile(a: AnyObj): AnyObj {
  const d: AnyObj =
    a.defaults && typeof a.defaults === "object" ? a.defaults : {};
  const lastRaw = lastOrderForAddressMobile(a);
  const last: AnyObj = lastRaw ? orderDefaultsFromOrderMobile(lastRaw) : {};
  const has = (obj: AnyObj, key: string) =>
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
  if (d.pricePerBottle != null && d.pricePerBottle !== "") {
    price = Number(d.pricePerBottle);
  } else if (last.pricePerBottle != null && last.pricePerBottle !== "") {
    price = Number(last.pricePerBottle);
  } else if (a.pricePerBottle != null && a.pricePerBottle !== "") {
    price = Number(a.pricePerBottle);
  }
  const bottlesRaw =
    d.bottles != null && d.bottles !== "" ? d.bottles : last.bottles;
  const mobileLastCall = lastCallForAddressMobile(a);
  return {
    phone: pickStr(
      "phone",
      (mobileLastCall && mobileLastCall.phone) ||
        (a.phones && a.phones[0]) ||
        "",
    ),
    payment: pickStr("payment", "cash"),
    paymentDetails: pickOwn("paymentDetails", ""),
    district: pickStr("district", districtName(a.districtId) || ""),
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
function applyKnownDefaultsMobile(a: AnyObj) {
  const known = knownDefaultsForAddressMobile(a);
  const base = autoFillBaselineMobile || {};
  for (const key of ORDER_DEFAULT_FIELDS_M) {
    if (key === "phone" && keepFormPhone.value) continue;
    const cur = orderForm[key];
    const def = base[key];
    if (sameAnyMobile(cur, def)) {
      orderForm[key] = known[key];
      autoFillBaselineMobile = { ...autoFillBaselineMobile, [key]: known[key] };
    }
  }
  priceCustom.value =
    orderForm.pricePerBottle != null && orderForm.pricePerBottle !== "";
  recalcForm();
}
function onMobileAddressInput(e: Event) {
  const v = (e.target as HTMLInputElement).value;
  showSuggest.value = true;
  orderForm.addressText = v;
  orderForm.addressId = "";
  const key = normAddr(v);
  if (!key) return;
  const exact = addresses.value.find(
    (a: AnyObj) => normAddr(a.canonical) === key,
  );
  if (exact) {
    orderForm.addressId = exact.id;
    orderForm.addressText = exact.canonical;
    addressQuery.value = exact.canonical;
    applyKnownDefaultsMobile(exact);
    showSuggest.value = false;
  }
}
function pickAddress(a: AnyObj) {
  orderForm.addressId = a.id;
  orderForm.addressText = a.canonical;
  addressQuery.value = a.canonical;
  showSuggest.value = false;
  applyKnownDefaultsMobile(a);
}
function openNewOrder() {
  editingOrder.value = null;
  editingDraftId.value = "";
  keepFormPhone.value = false;
  Object.assign(orderForm, {
    id: "",
    addressId: "",
    addressText: "",
    district: "",
    phone: "",
    payment: "cash",
    paymentDetails: "",
    deliveryDate: selectedDate.value || workday(todayStr()),
    kind: "water",
    bottles: 1,
    pumpQty: 0,
    depositBottles: 0,
    deposit: 0,
    priceTotal: 0,
    pricePerBottle: null,
    courierId: "",
    routeSeq: 0,
    status: "new",
    note: "",
    isOrg: false,
    sendPhone: false,
  });
  addressQuery.value = "";
  activeOrder.value = null;
  priceCustom.value = false;
  contactOpen.value = true;
  recalcForm();
  autoFillBaselineMobile = JSON.parse(JSON.stringify(orderForm));
  sheet.value = "new";
}
function openOrder(o: AnyObj) {
  activeOrder.value = o;
  sheet.value = "order";
}
function openEditOrder(o: AnyObj) {
  editingOrder.value = o;
  editingDraftId.value = "";
  keepFormPhone.value = true;
  Object.assign(orderForm, JSON.parse(JSON.stringify(o)));
  orderForm.sendPhone = !!orderForm.sendPhone;
  orderForm.pumpQty = Number(orderForm.pumpQty) || 0;
  if (!orderForm.depositBottles && Number(orderForm.deposit) > 0) {
    const dep = Number(settings.value.deposit || 600);
    orderForm.depositBottles = dep
      ? Math.round(Number(orderForm.deposit) / dep)
      : 0;
  }
  addressQuery.value = orderForm.addressText || "";
  showSuggest.value = false;
  contactOpen.value = !orderForm.phone;
  priceCustom.value =
    orderForm.pricePerBottle != null && orderForm.pricePerBottle !== "";
  if (!priceCustom.value) {
    const b = Math.max(0, Math.round(Number(orderForm.bottles) || 0));
    orderForm.pricePerBottle = tariffPerBottle(b);
  }
  autoFillBaselineMobile = JSON.parse(JSON.stringify(orderForm));
  if (orderForm.priceTotal == null) recalcForm();
  sheet.value = "new";
}
function closeSheet() {
  sheet.value = null;
  activeOrder.value = null;
  editingDraftId.value = "";
  showSuggest.value = false;
}

async function saveOrderForm() {
  const address = (orderForm.addressText || addressQuery.value || "").trim();
  if (!address) {
    showToast("Укажите адрес");
    return;
  }
  const now = Date.now();
  const isNew = !orderForm.id;
  const dist = districts.value.find(
    (d) => d.name.toLowerCase() === (orderForm.district || "").toLowerCase(),
  );
  const data: AnyObj = {
    ...orderForm,
    id: orderForm.id || uid("o"),
    addressText: address,
    district: String(orderForm.district || "").trim(),
    bottles: Math.max(0, Math.round(Number(orderForm.bottles) || 0)),
    pumpQty: Math.max(0, Math.round(Number(orderForm.pumpQty) || 0)),
    depositBottles: Math.max(
      0,
      Math.round(Number(orderForm.depositBottles) || 0),
    ),
    deposit:
      Math.max(0, Math.round(Number(orderForm.depositBottles) || 0)) *
      Number(settings.value.deposit || 600),
    priceTotal: Number(orderForm.priceTotal) || 0,
    pricePerBottle:
      orderForm.pricePerBottle === "" || orderForm.pricePerBottle == null
        ? null
        : Number(orderForm.pricePerBottle),
    sendPhone: !!orderForm.sendPhone,
    deliveryDate: workday(orderForm.deliveryDate || selectedDate.value),
    status: isNew
      ? orderForm.courierId
        ? "assigned"
        : "new"
      : orderForm.status || "new",
    updatedAt: now,
  };
  if (editingDraftId.value) {
    await saveDraftFromForm(data);
    return;
  }
  if (isNew) {
    data.createdAt = now;
    data.createdBy = me.value?.id || "";
  }
  if (data.courierId && data.status === "new") data.status = "assigned";
  if (dist) data.district = dist.name;
  const target = addresses.value.find(
    (a: AnyObj) =>
      (!!data.addressId && a.id === data.addressId) ||
      normAddr(a.canonical) === normAddr(address),
  );
  if (target && !data.addressId) data.addressId = target.id;
  sheet.value = null;
  if (data.deliveryDate !== selectedDate.value)
    selectedDate.value = data.deliveryDate;
  if (target) {
    const defaults = orderDefaultsFromOrderMobile(data);
    if (JSON.stringify(target.defaults || {}) !== JSON.stringify(defaults)) {
      const addrData: AnyObj = {
        ...target,
        defaults,
        updatedAt: now + 1,
      };
      applyState(
        await Svc.MutateBatch(
          JSON.stringify([
            { entity: "order", data },
            { entity: "address", data: addrData },
          ]),
        ),
      );
      return;
    }
  }
  applyState(await Svc.Mutate("order", JSON.stringify(data)));
}
function uid(prefix: string) {
  return `${prefix}-${Math.random().toString(36).slice(2, 10)}${Date.now().toString(36).slice(-4)}`;
}

function applyOptimisticOrderMobile(data: AnyObj) {
  const snap: AnyObj = state.snapshot || {};
  const orders: AnyObj[] = Array.isArray(snap.orders)
    ? snap.orders.slice()
    : [];
  const idx = orders.findIndex((x) => x.id === data.id);
  if (idx >= 0) orders[idx] = { ...orders[idx], ...data };
  else orders.push({ ...data });
  state.snapshot = { ...snap, orders };
}
async function updateOrder(o: AnyObj, patch: AnyObj, msg?: string) {
  const data: AnyObj = { ...o, ...patch, updatedAt: Date.now() };
  if (data.status === "delivered" && !data.deliveredAt)
    data.deliveredAt = Date.now();
  if (data.status === "received" && !data.receivedAt)
    data.receivedAt = Date.now();
  if (data.status === "sent" && !data.sentAt) data.sentAt = Date.now();
  if (data.status === "viewed" && !data.viewedAt) data.viewedAt = Date.now();
  applyOptimisticOrderMobile(data);
  if (sheet.value === "order") activeOrder.value = data;
  const raw = await Svc.Mutate("order", JSON.stringify(data));
  applyState(raw);
  if (msg) showToast(msg);
}
async function assignOrder(o: AnyObj, courierId: string) {
  const maxSeq = allOrders.value
    .filter(
      (x) => x.courierId === courierId && x.deliveryDate === o.deliveryDate,
    )
    .reduce((m, x) => Math.max(m, Number(x.routeSeq) || 0), 0);
  await updateOrder(
    o,
    {
      courierId,
      status: o.status === "new" ? "assigned" : o.status,
      routeSeq: maxSeq + 1,
    },
    courierId ? `Назначен: ${courierName(courierId)}` : "Перенесён в новые",
  );
}
async function sendOrder(o: AnyObj) {
  if (!o.courierId) {
    showToast("Сначала назначьте курьера");
    return;
  }
  const batch = dayOrders.value
    .filter(
      (x: AnyObj) =>
        x.courierId === o.courierId &&
        x.deliveryDate === o.deliveryDate &&
        x.status === "assigned",
    )
    .slice()
    .sort(
      (a: AnyObj, b: AnyObj) => (a.routeSeq || 9999) - (b.routeSeq || 9999),
    );
  if (!batch.length) return;
  const now = Date.now();
  const items = batch.map((x: AnyObj, i: number) => ({
    entity: "order",
    data: { ...x, status: "sent", sentAt: now + i, updatedAt: now + i },
  }));
  applyState(await Svc.MutateBatch(JSON.stringify(items)));
  showToast(`Отправлено курьеру: ${batch.length}`);
}
async function courierReceived(o: AnyObj) {
  await updateOrder(
    o,
    { status: "received", receivedAt: Date.now(), viewedAt: Date.now() },
    "Отмечено «Принял»",
  );
}
async function courierDelivered(o: AnyObj) {
  await updateOrder(
    o,
    {
      status: "delivered",
      deliveredAt: Date.now(),
      receivedAt: o.receivedAt || Date.now(),
      viewedAt: o.viewedAt || Date.now(),
    },
    "Доставлено",
  );
}
async function courierReturnToWork(o: AnyObj) {
  await updateOrder(
    o,
    {
      status: o.courierId ? "sent" : "new",
      deliveredAt: 0,
    },
    "Возвращено в неотвезённые",
  );
}
async function moveCourierOrder(o: AnyObj, dir: number) {
  const list = courierOrders.value.filter(
    (x: AnyObj) => x.status !== "delivered" && x.status !== "cancelled",
  );
  const idx = list.findIndex((x: AnyObj) => x.id === o.id);
  const j = idx + dir;
  if (idx < 0 || j < 0 || j >= list.length) return;
  const now = Date.now();
  const items: { entity: string; data: AnyObj }[] = [];
  const a = list[idx];
  const b = list[j];
  const sa = Number(a.routeSeq) || 0;
  const sb = Number(b.routeSeq) || 0;
  if (sa === 0 || sb === 0 || sa === sb) {
    const ordered = list.slice();
    ordered[idx] = b;
    ordered[j] = a;
    ordered.forEach((x: AnyObj, i: number) => {
      items.push({
        entity: "order",
        data: { ...x, routeSeq: i + 1, updatedAt: now + i },
      });
    });
  } else {
    items.push({
      entity: "order",
      data: { ...a, routeSeq: sb, updatedAt: now },
    });
    items.push({
      entity: "order",
      data: { ...b, routeSeq: sa, updatedAt: now + 1 },
    });
  }
  applyState(await Svc.MutateBatch(JSON.stringify(items)));
  showToast("Маршрут изменён");
}
const orderEditsSaving = ref(false);
async function saveActiveOrderEdits() {
  const o = activeOrder.value;
  if (!o || orderEditsSaving.value) return;
  orderEditsSaving.value = true;
  try {
    const data = {
      ...o,
      payment: activeOrder.value!.payment,
      paymentDetails: activeOrder.value!.paymentDetails,
      note: activeOrder.value!.note,
      updatedAt: Date.now(),
    };
    applyState(await Svc.Mutate("order", JSON.stringify(data)));
    activeOrder.value = data;
    showToast("Сохранено");
    closeSheet();
  } finally {
    orderEditsSaving.value = false;
  }
}

// ---------- Звонки (черновики звонков) ----------
const callDrafts = computed<AnyObj[]>(() => {
  const list = state.callDrafts;
  return Array.isArray(list) ? list : [];
});
const draftBusy = ref(false);
function hasDraft(id: unknown): boolean {
  return callDrafts.value.some((d) => d.id === id);
}
function draftsWord(n: number): string {
  const m10 = n % 10;
  const m100 = n % 100;
  if (m10 === 1 && m100 !== 11) return "звонок";
  if (m10 >= 2 && m10 <= 4 && (m100 < 12 || m100 > 14)) return "звонка";
  return "звонков";
}
function openEditDraft(d: AnyObj) {
  openEditOrder(d);
  editingDraftId.value = String(d.id || "");
}
async function saveDraftFromForm(data: AnyObj) {
  sheet.value = null;
  editingDraftId.value = "";
  try {
    applyState(await Svc.UpdateCallDraft(JSON.stringify(data)));
    showToast("Звонок сохранён");
  } catch {
    showToast("Не удалось сохранить звонок");
  }
}
async function sendDraft(d: AnyObj) {
  if (draftBusy.value) return;
  draftBusy.value = true;
  try {
    applyState(await Svc.SendCallDraft(String(d.id)));
    showToast(
      hasDraft(d.id)
        ? "Не удалось отправить звонок"
        : "Заказ отправлен в общий список",
    );
  } catch {
    showToast("Не удалось отправить звонок");
  } finally {
    draftBusy.value = false;
  }
}
async function sendAllDrafts() {
  const total = callDrafts.value.length;
  if (!total || draftBusy.value) return;
  if (
    !window.confirm(`Отправить ${total} ${draftsWord(total)} в общий список?`)
  )
    return;
  draftBusy.value = true;
  try {
    applyState(await Svc.SendAllCallDrafts());
    const left = callDrafts.value.length;
    showToast(
      left
        ? `Отправлено: ${Math.max(0, total - left)}, осталось: ${left}`
        : "Все звонки отправлены",
    );
  } catch {
    showToast("Не удалось отправить звонки");
  } finally {
    draftBusy.value = false;
  }
}
async function copyDraft(d: AnyObj) {
  if (draftBusy.value) return;
  draftBusy.value = true;
  try {
    applyState(await Svc.CopyCallDraft(String(d.id)));
    const copy = callDrafts.value
      .filter((x) => x.copyOf === d.id)
      .sort(
        (a: AnyObj, b: AnyObj) =>
          Number(b.createdAt || 0) - Number(a.createdAt || 0),
      )[0];
    if (copy) {
      openEditDraft(copy);
      showToast("Копия создана — укажите другой адрес");
    } else {
      showToast("Не удалось скопировать звонок");
    }
  } catch {
    showToast("Не удалось скопировать звонок");
  } finally {
    draftBusy.value = false;
  }
}
async function deleteDraft(d: AnyObj) {
  if (draftBusy.value) return;
  const label = String(d.addressText || "без адреса").trim();
  if (!window.confirm(`Удалить звонок «${label}»?`)) return;
  draftBusy.value = true;
  try {
    applyState(await Svc.DeleteCallDraft(String(d.id)));
    if (hasDraft(d.id)) showToast("Не удалось удалить звонок");
  } catch {
    showToast("Не удалось удалить звонок");
  } finally {
    draftBusy.value = false;
  }
}

// ---------- Звонки ----------
const calls = ref<AnyObj[]>([]);
const callsLoading = ref(false);
const callsRefreshing = ref(false);
const sharedCalls = computed<any[]>(() => {
  if (!isDispatcher.value) return [];
  const list = (snap.value as AnyObj | null)?.calls;
  return Array.isArray(list) ? list : [];
});
function mobileCallPhoneKey(v: unknown): string {
  let d = String(v ?? "").replace(/\D/g, "");
  if (d.length === 11 && d.startsWith("8")) d = "7" + d.slice(1);
  return d.length >= 10 ? d.slice(-10) : d;
}
function lastCallFromListMobile(list: any[]): AnyObj | null {
  let best: AnyObj | null = null;
  for (const c of list) {
    if (!best || Number(c.incomingAt || 0) > Number(best.incomingAt || 0))
      best = c;
  }
  return best;
}
function lastCallForAddressMobile(a: AnyObj | null | undefined): AnyObj | null {
  if (!a || !isDispatcher.value) return null;
  const keys = new Set(
    ((a.phones || []) as string[])
      .map(mobileCallPhoneKey)
      .filter((k) => k.length >= 7),
  );
  if (!keys.size) return null;
  return lastCallFromListMobile(
    sharedCalls.value.filter((c: AnyObj) =>
      keys.has(mobileCallPhoneKey(c.phone)),
    ),
  );
}
function lastCallForOrderMobile(o: AnyObj | null | undefined): AnyObj | null {
  if (!o || !isDispatcher.value) return null;
  const phones: string[] = [];
  if (o.phone) phones.push(String(o.phone));
  const addr = (addresses.value as AnyObj[]).find(
    (a: AnyObj) =>
      (!!o.addressId && a.id === o.addressId) ||
      String(a.canonical || "").toLowerCase() ===
        String(o.addressText || "").toLowerCase(),
  );
  if (addr) for (const p of addr.phones || []) phones.push(String(p));
  const keys = new Set(
    phones.map(mobileCallPhoneKey).filter((k) => k.length >= 7),
  );
  if (!keys.size) return null;
  return lastCallFromListMobile(
    sharedCalls.value.filter((c: AnyObj) =>
      keys.has(mobileCallPhoneKey(c.phone)),
    ),
  );
}
const lastCallForActiveOrder = computed<AnyObj | null>(() =>
  sheet.value === "order" ? lastCallForOrderMobile(activeOrder.value) : null,
);
const lastCallForOrderForm = computed<AnyObj | null>(() => {
  if (sheet.value !== "new" && sheet.value !== "order") return null;
  const o: AnyObj = {
    phone: orderForm.phone,
    addressId: orderForm.addressId,
    addressText: orderForm.addressText || addressQuery.value,
  };
  return lastCallForOrderMobile(o);
});
async function dialPhone(raw: unknown): Promise<void> {
  const phone = String(raw ?? "").trim();
  if (!phone) return;
  try {
    const res = await Svc.Dial(phone);
    if (res?.ok) return;
  } catch {
    /* ignore */
  }
  try {
    window.location.href = "tel:" + phone;
  } catch {
    showToast(`Позвонить: ${phone}`);
  }
}
async function loadCalls() {
  callsLoading.value = true;
  try {
    const map = new Map<string, AnyObj>();
    if (isDispatcher.value) {
      for (const c of sharedCalls.value) {
        map.set(`${mobileCallPhoneKey(c.phone)}:${Number(c.incomingAt || 0)}`, {
          ...c,
          localId: null,
        });
      }
    }
    try {
      const res = await Svc.ListCalls(40);
      const arr = Array.isArray(res)
        ? res
        : res?.calls || res?.data?.calls || [];
      if (Array.isArray(arr)) {
        for (const c of arr) {
          const key = `${mobileCallPhoneKey(c.phone)}:${Number(c.incomingAt || 0)}`;
          const existing = map.get(key);
          map.set(key, {
            ...(existing || {}),
            ...c,
            localId: Number(c.id) || 0,
            userName: existing?.userName || me.value?.name || "",
          });
        }
      }
    } catch {
      /* локальный журнал недоступен — покажем облачную историю */
    }
    calls.value = Array.from(map.values()).sort(
      (a: AnyObj, b: AnyObj) =>
        Number(b.incomingAt || 0) - Number(a.incomingAt || 0),
    );
  } catch {
    calls.value = [];
  } finally {
    callsLoading.value = false;
  }
}
function isLocalCall(c: AnyObj): boolean {
  return Number(c.localId) > 0;
}
function isUnresolvedMissedCall(c: AnyObj): boolean {
  return c.type === "missed" && !c.processed;
}
function callStatusLabelMobile(c: AnyObj): string {
  if (c.type === "missed") return c.processed ? "заказ принят" : "пропущен";
  if (c.type === "answered") return "отвечен";
  return String(c.type || "");
}
async function acceptMissedCall(c: AnyObj): Promise<void> {
  if (!isLocalCall(c) || !isUnresolvedMissedCall(c)) return;
  try {
    const res = await Svc.MarkCallProcessed(Number(c.localId));
    if (res && res.ok === false) {
      showToast(res.error || "Не удалось отметить заказ");
      return;
    }
    showToast("Заказ принят");
    await loadCalls();
    void Svc.Sync().then(applyState, () => {});
  } catch {
    showToast("Не удалось отметить заказ");
  }
}
async function deleteMissedCall(c: AnyObj): Promise<void> {
  if (!isLocalCall(c) || !isUnresolvedMissedCall(c)) return;
  if (
    !window.confirm(
      "Удалить пропущенный звонок? Заказ по нему не будет создан.",
    )
  )
    return;
  try {
    const res = await Svc.DeleteCall(Number(c.localId));
    if (res && res.ok === false) {
      showToast(res.error || "Не удалось удалить звонок");
      return;
    }
    showToast("Пропущенный звонок удалён");
    await loadCalls();
  } catch {
    showToast("Не удалось удалить звонок");
  }
}
function openCalls() {
  sheet.value = "calls";
  void loadCalls();
}
async function refreshCalls() {
  if (callsRefreshing.value) return;
  callsRefreshing.value = true;
  try {
    applyState(await Svc.RefreshCalls());
    await loadCalls();
    showToast("История звонков обновлена");
  } catch {
    showToast("Нет связи с сервером");
  } finally {
    callsRefreshing.value = false;
  }
}
function fmtCallTime(ms: number) {
  try {
    return new Date(ms).toLocaleString("ru-RU", {
      day: "2-digit",
      month: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
    });
  } catch {
    return "";
  }
}

// ---------- Касса курьера ----------
const courierCash = computed(() => {
  let bottles = 0;
  let delivered = 0;
  let cash = 0;
  let cashless = 0;
  let terminal = 0;
  for (const o of allOrders.value) {
    if (
      o.courierId !== me.value?.id ||
      o.status !== "delivered" ||
      o.deliveryDate !== selectedDate.value
    )
      continue;
    delivered++;
    if (o.kind !== "pump") bottles += Number(o.bottles) || 0;
    if (o.payment === "cash")
      cash += (Number(o.priceTotal) || 0) + (Number(o.deposit) || 0);
    if (o.payment === "cashless") cashless += Number(o.priceTotal) || 0;
    if (o.payment === "terminal") terminal += Number(o.priceTotal) || 0;
  }
  const expenses = (snap.value?.expenses || [])
    .filter(
      (e: AnyObj) =>
        !e.deleted &&
        e.userId === me.value?.id &&
        e.date === selectedDate.value,
    )
    .reduce((s: number, e: AnyObj) => s + (Number(e.amount) || 0), 0);
  const deductions = (snap.value?.deductions || [])
    .filter(
      (d: AnyObj) =>
        !d.deleted &&
        d.userId === me.value?.id &&
        d.date === selectedDate.value,
    )
    .reduce((s: number, d: AnyObj) => s + (Number(d.amount) || 0), 0);
  const rate = Number(me.value?.ratePerBottle) || 0;
  const salary = rate * bottles;
  return {
    bottles,
    delivered,
    cash: cash - expenses,
    cashless,
    terminal,
    expenses,
    deductions,
    salary,
    toHandOver: cash - expenses - salary,
  };
});
const expenseAmount = ref<number | null>(null);
const expensePurpose = ref("");

async function addExpense() {
  const amount = Number(expenseAmount.value) || 0;
  if (amount <= 0) {
    showToast("Укажите сумму");
    return;
  }
  const now = Date.now();
  const data = {
    id: uid("e"),
    userId: me.value?.id || "",
    amount,
    purpose: expensePurpose.value.trim(),
    date: selectedDate.value,
    createdAt: now,
    updatedAt: now,
  };
  sheet.value = null;
  expenseAmount.value = null;
  expensePurpose.value = "";
  applyState(await Svc.Mutate("expense", JSON.stringify(data)));
  showToast("Трата сохранена");
}

// ---------- Помощник ----------
const helperKey = computed(
  () => `wd-helper-${me.value?.id || "u"}-${selectedDate.value}`,
);
const helperDone = ref<Record<string, boolean>>({});
function loadHelperMarks() {
  try {
    helperDone.value = JSON.parse(
      localStorage.getItem(helperKey.value) || "{}",
    );
  } catch {
    helperDone.value = {};
  }
}
watch(helperKey, loadHelperMarks, { immediate: true });
function toggleHelperDone(id: string) {
  helperDone.value = { ...helperDone.value, [id]: !helperDone.value[id] };
  localStorage.setItem(helperKey.value, JSON.stringify(helperDone.value));
}

// ---------- Админ / Ещё ----------
const requests = ref<AnyObj[]>([]);
const moreError = ref("");
const geoKeyDraft = ref("");
const adminTab = ref<"requests" | "staff" | "settings">("requests");
const adminUnlocked = ref(false);
const adminGate = reactive({
  open: false,
  mode: "enter" as "enter" | "create",
  password: "",
  confirm: "",
  error: "",
  busy: false,
});
let adminGateResolve: ((ok: boolean) => void) | null = null;
const reqForms = reactive<Record<string, AnyObj>>({});
function closeAdminGate(ok: boolean) {
  adminGate.open = false;
  adminGate.busy = false;
  adminGate.password = "";
  adminGate.confirm = "";
  const r = adminGateResolve;
  adminGateResolve = null;
  r?.(ok);
}
function promptAdminGate(mode: "enter" | "create"): Promise<boolean> {
  if (adminGateResolve) adminGateResolve(false);
  adminGate.open = true;
  adminGate.mode = mode;
  adminGate.password = "";
  adminGate.confirm = "";
  adminGate.error = "";
  adminGate.busy = false;
  return new Promise((resolve) => {
    adminGateResolve = resolve;
  });
}
async function ensureAdminUnlocked(force = false): Promise<boolean> {
  if (!isAdmin.value) return true;
  if (adminUnlocked.value && !force) return true;
  try {
    const res = JSON.parse(await Svc.AdminPasswordStatus());
    if (!res.ok) {
      showToast(res.error || "Не удалось проверить пароль администратора");
      return false;
    }
    if (res.unlocked) {
      adminUnlocked.value = true;
      return true;
    }
    return await promptAdminGate(res.hasPassword ? "enter" : "create");
  } catch {
    showToast("Нет связи с сервером");
    return false;
  }
}
async function submitAdminGate() {
  if (adminGate.busy) return;
  const pwd = adminGate.password;
  if (!pwd) {
    adminGate.error = "Введите пароль";
    return;
  }
  if (adminGate.mode === "create") {
    if (pwd.length < 4) {
      adminGate.error = "Пароль должен быть не короче 4 символов";
      return;
    }
    if (pwd !== adminGate.confirm) {
      adminGate.error = "Пароли не совпадают";
      return;
    }
  }
  adminGate.busy = true;
  adminGate.error = "";
  const isCreate = adminGate.mode === "create";
  try {
    const raw = isCreate
      ? await Svc.AdminSetPassword(pwd)
      : await Svc.AdminUnlock(pwd);
    const res = JSON.parse(raw);
    if (!res.ok) {
      adminGate.error = res.error || "Не удалось подтвердить пароль";
      adminGate.busy = false;
      return;
    }
    adminUnlocked.value = true;
    closeAdminGate(true);
    showToast(
      isCreate
        ? "Пароль администратора создан"
        : "Доступ администратора подтверждён",
    );
  } catch {
    adminGate.error = "Нет связи с сервером";
    adminGate.busy = false;
  }
}
async function unlockAdminPanel() {
  if (!(await ensureAdminUnlocked())) return;
  if (!requests.value.length) await loadRequests();
}
const staffUsers = computed<AnyObj[]>(() =>
  users.value.filter((u: AnyObj) => !u.deleted && u.id !== "u-admin"),
);
function isAdminRole(u: AnyObj): boolean {
  return (u.roles || []).includes("admin");
}
const staffRoleLabels: Record<string, string> = {
  dispatcher: "Диспетчер",
  courier: "Курьер",
  helper: "Помощник",
  admin: "Администратор",
};
const staffEditing = ref(false);
const staffSaving = ref(false);
const staffForm = reactive<AnyObj>({
  id: "",
  name: "",
  login: "",
  password: "",
  roles: ["dispatcher"],
  ratePerBottle: 0,
  showPhone: true,
  showKanban: true,
  courierId: "",
});
const staffCourierOptions = computed(() => [
  { value: "", label: "—" },
  ...couriers.value
    .filter((c: AnyObj) => c.id !== staffForm.id)
    .map((c: AnyObj) => ({
      value: String(c.id),
      label: String(c.name || "Курьер"),
    })),
]);
async function openStaffForm(u: AnyObj | null = null) {
  if (!(await ensureAdminUnlocked())) return;
  staffEditing.value = !!u;
  Object.assign(staffForm, {
    id: u?.id || uid("u"),
    name: u?.name || "",
    login: u?.login || "",
    password: "",
    roles: u?.roles?.length ? [...u.roles] : ["dispatcher"],
    ratePerBottle: Number(u?.ratePerBottle) || 0,
    showPhone: u?.permissions?.show_phone !== false,
    showKanban: u?.permissions?.kanban !== false,
    courierId: u?.courierId || "",
  });
  sheet.value = "staff-form";
}
function toggleStaffFormRole(role: string) {
  const roles: string[] = staffForm.roles;
  const i = roles.indexOf(role);
  if (i >= 0) roles.splice(i, 1);
  else roles.push(role);
}
async function saveStaffForm() {
  if (staffSaving.value) return;
  const name = String(staffForm.name || "").trim();
  const login = String(staffForm.login || "").trim();
  const password = String(staffForm.password || "");
  if (!name) {
    showToast("Укажите имя сотрудника");
    return;
  }
  if (!login) {
    showToast("Укажите логин сотрудника");
    return;
  }
  if (!staffEditing.value && password.length < 4) {
    showToast("Задайте пароль не короче 4 символов");
    return;
  }
  if (staffEditing.value && password && password.length < 4) {
    showToast("Пароль должен быть не короче 4 символов");
    return;
  }
  if (!staffForm.roles.length) {
    showToast("Выберите хотя бы одну роль");
    return;
  }
  const prev = users.value.find((u: AnyObj) => u.id === staffForm.id);
  const perms: AnyObj = {
    ...(prev?.permissions || {}),
    show_phone: !!staffForm.showPhone,
  };
  if (staffForm.roles.includes("courier"))
    perms.kanban = staffForm.showKanban !== false;
  const base: AnyObj = {
    id: staffForm.id,
    name,
    login,
    roles: [...staffForm.roles],
    ratePerBottle: Number(staffForm.ratePerBottle) || 0,
    courierId: staffForm.roles.includes("helper")
      ? staffForm.courierId || ""
      : "",
    permissions: perms,
    updatedAt: Date.now(),
  };
  staffSaving.value = true;
  try {
    let raw: string;
    if (staffEditing.value) {
      if (password) base.password = password;
      raw = await Svc.Mutate("user", JSON.stringify(base));
    } else {
      base.password = password;
      raw = await Svc.Mutate("user_create", JSON.stringify(base));
    }
    const st = JSON.parse(raw);
    applyState(raw);
    if (st?.lastError) {
      showToast(st.lastError);
      return;
    }
    sheet.value = null;
    showToast(staffEditing.value ? "Сотрудник сохранён" : "Сотрудник создан");
  } catch {
    showToast("Не удалось сохранить сотрудника");
  } finally {
    staffSaving.value = false;
  }
}
function toggleReqRole(u: AnyObj, role: string) {
  if (!reqForms[u.id]) reqForms[u.id] = { roles: ["dispatcher"] };
  const roles: string[] = reqForms[u.id].roles;
  const i = roles.indexOf(role);
  if (i >= 0) roles.splice(i, 1);
  else roles.push(role);
}
async function loadRequests() {
  if (!isAdmin.value) return;
  if (!(await ensureAdminUnlocked())) return;
  try {
    const res = JSON.parse(await Svc.AdminRequests());
    requests.value = res.ok ? res.requests || [] : [];
    for (const u of requests.value) {
      if (!reqForms[u.id]) {
        reqForms[u.id] = {
          roles: u.roles && u.roles.length ? [...u.roles] : ["dispatcher"],
        };
      }
    }
  } catch {
    requests.value = [];
  }
}
async function approveRequest(u: AnyObj) {
  if (!(await ensureAdminUnlocked())) return;
  const roles = reqForms[u.id]?.roles?.length
    ? [...reqForms[u.id].roles]
    : ["dispatcher"];
  try {
    const raw = await Svc.AdminApprove(JSON.stringify({ userId: u.id, roles }));
    if (applyWrapped(raw)) {
      showToast(`${u.name}: доступ одобрен`);
      await loadRequests();
      await refresh();
    }
  } catch {
    showToast("Не удалось одобрить");
  }
}
async function rejectRequest(u: AnyObj) {
  if (!(await ensureAdminUnlocked())) return;
  try {
    const raw = await Svc.AdminReject(u.id);
    if (applyWrapped(raw)) {
      showToast(`${u.name}: заявка отклонена`);
      await loadRequests();
    }
  } catch {
    showToast("Не удалось отклонить");
  }
}
async function toggleAdminRole(u: AnyObj) {
  if (!(await ensureAdminUnlocked())) return;
  const roles = [...(u.roles || [])];
  const i = roles.indexOf("admin");
  if (i >= 0) roles.splice(i, 1);
  else roles.push("admin");
  applyState(
    await Svc.Mutate(
      "user",
      JSON.stringify({ id: u.id, roles, updatedAt: Date.now() }),
    ),
  );
  showToast(
    i >= 0 ? "Роль администратора снята" : "Выдан доступ администратора",
  );
}
async function resetUserSession(u: AnyObj) {
  if (!(await ensureAdminUnlocked())) return;
  if (!window.confirm(`Сбросить сессии сотрудника «${u.name}»?`)) return;
  applyState(
    await Svc.Mutate(
      "user",
      JSON.stringify({ id: u.id, resetSession: true, updatedAt: Date.now() }),
    ),
  );
  showToast("Сессии сброшены");
}
async function deleteUser(u: AnyObj) {
  if (!(await ensureAdminUnlocked())) return;
  if (
    !window.confirm(
      `Удалить сотрудника «${u.name}»? Все его сессии и доступ будут отозваны.`,
    )
  )
    return;
  applyState(
    await Svc.Mutate(
      "user",
      JSON.stringify({ id: u.id, deleted: true, updatedAt: Date.now() }),
    ),
  );
  showToast("Сотрудник удалён");
}
async function saveGeoKey() {
  if (!(await ensureAdminUnlocked())) return;
  const val = geoKeyDraft.value.trim();
  applyState(
    await Svc.Mutate(
      "setting",
      JSON.stringify({ key: "geoapify_key", value: val }),
    ),
  );
  showToast("Ключ Geoapify сохранён");
}
watch(
  () => settings.value.geoapify_key,
  (v) => {
    if (geoKeyDraft.value === "" && v) geoKeyDraft.value = v;
  },
  { immediate: true },
);

// ---------- Обновление приложения ----------
const updateInfo = ref<AnyObj | null>(null);
const updateBusy = ref(false);
const updateError = ref("");
const appVersion = ref("");
const forceUpdating = ref(false);
const forceUpdateStatus = ref("");
const forceUpdateError = ref("");
async function checkAppUpdate() {
  try {
    const res = await Svc.CheckUpdate();
    if (res?.currentVersionName) appVersion.value = res.currentVersionName;
    if (res && res.available) updateInfo.value = res.info || res;
  } catch {
    /* проверка обновлений не должна мешать работе */
  }
}
async function forceUpdate() {
  if (forceUpdating.value) return;
  forceUpdating.value = true;
  forceUpdateError.value = "";
  forceUpdateStatus.value = "";
  updateError.value = "";
  try {
    const res = await Svc.CheckUpdate(true);
    if (res?.currentVersionName) appVersion.value = res.currentVersionName;
    if (!res || !res.available) {
      forceUpdateError.value = res?.error || "На GitHub нет доступного релиза";
      return;
    }
    const info = res.info || res;
    updateInfo.value = null;
    const can = await Svc.CanInstall();
    if (can && can.ok !== false && !can.granted) {
      forceUpdateError.value = "Нужно разрешение на установку приложений";
      await Svc.OpenInstallPermission();
      return;
    }
    forceUpdateStatus.value = `Загружаю версию ${info.versionName || ""}…`;
    const installed = await Svc.DownloadInstallUpdate(info);
    if (installed && installed.ok === false) {
      forceUpdateStatus.value = "";
      forceUpdateError.value =
        installed.error || "Не удалось скачать обновление";
      if (installed.status === "install_permission_required")
        await Svc.OpenInstallPermission();
      return;
    }
    forceUpdateStatus.value = `Запущена установка ${info.versionName || ""}`;
  } catch (e: any) {
    forceUpdateError.value = String(
      e?.message || e || "Не удалось обновить приложение",
    );
  } finally {
    forceUpdating.value = false;
  }
}
async function installUpdate() {
  if (!updateInfo.value) return;
  updateBusy.value = true;
  updateError.value = "";
  try {
    const res = await Svc.DownloadInstallUpdate(updateInfo.value);
    if (res && res.ok === false) {
      updateError.value = res.error || "Не удалось скачать обновление";
      if (res.status === "install_permission_required")
        await Svc.OpenInstallPermission();
    } else {
      updateInfo.value = null;
    }
  } catch (e: any) {
    updateError.value = String(
      e?.message || e || "Не удалось установить обновление",
    );
  } finally {
    updateBusy.value = false;
  }
}

// ---------- Lifecycle ----------
let timer: number | undefined;
onMounted(async () => {
  darkMedia?.addEventListener?.("change", onSystemThemeChange);
  window.addEventListener("pagehide", writeStateCacheNow);
  applyTheme();
  try {
    await Svc.RequestNativePermissions();
  } catch {
    /* разрешения запрашиваются по возможности */
  }
  await refresh();
  void checkAppUpdate();
  applyStartupTab();
  adminUnlocked.value = false;
  timer = window.setInterval(() => {
    if (!stateLoaded.value || state.hasToken) void refresh();
  }, 4000);
});
onUnmounted(() => {
  if (timer) window.clearInterval(timer);
  if (toastTimer) window.clearTimeout(toastTimer);
  if (stateCacheTimer) window.clearTimeout(stateCacheTimer);
  bottleButtonsObserver?.disconnect();
  bottleButtonsObserver = null;
  window.removeEventListener("pagehide", writeStateCacheNow);
  darkMedia?.removeEventListener?.("change", onSystemThemeChange);
});
</script>

<template>
  <div class="m-app">
    <!-- ===== Загрузка состояния ===== -->
    <div v-if="!stateLoaded" class="m-auth">
      <div class="m-auth-card">
        <div class="m-brand">
          <span class="m-logo">💧</span>
          <div>
            <b>Доставка воды</b>
            <small>рабочее место</small>
          </div>
        </div>
        <p class="m-lead">Загрузка данных<WaitDots /></p>
      </div>
    </div>

    <!-- ===== Вход ===== -->
    <div v-else-if="!state.hasToken" class="m-auth">
      <div class="m-auth-card">
        <div class="m-brand">
          <span class="m-logo">💧</span>
          <div>
            <b>Доставка воды</b>
            <small>рабочее место</small>
          </div>
        </div>
        <div class="m-seg">
          <button
            :class="{ on: authMode === 'staff' }"
            @click="
              authMode = 'staff';
              authError = '';
            "
          >
            Сотрудник
          </button>
          <button
            :class="{ on: authMode === 'admin' }"
            @click="
              authMode = 'admin';
              authError = '';
            "
          >
            Администратор
          </button>
        </div>
        <template v-if="authMode === 'staff'">
          <p class="m-lead">Логин и пароль, которые выдал администратор.</p>
          <label class="m-label">Логин</label>
          <input
            v-model="reqName"
            class="m-input"
            placeholder="sergey"
            autocomplete="username"
            :disabled="authRequesting"
            @keyup.enter="loginStaff"
          />
          <label class="m-label">Пароль</label>
          <input
            v-model="staffPassword"
            type="password"
            class="m-input"
            autocomplete="current-password"
            :disabled="authRequesting"
            @keyup.enter="loginStaff"
          />
          <button
            class="m-btn primary wide"
            :disabled="authRequesting"
            @click="loginStaff"
          >
            <template v-if="authRequesting">Вхожу<WaitDots /></template>
            <template v-else>Войти</template>
          </button>
        </template>
        <template v-else>
          <p class="m-lead">Логин и пароль администратора.</p>
          <label class="m-label">Логин</label>
          <input v-model="adminLogin" class="m-input" autocomplete="username" />
          <label class="m-label">Пароль</label>
          <input
            v-model="adminPassword"
            type="password"
            class="m-input"
            autocomplete="current-password"
            @keyup.enter="loginAdmin"
          />
          <button
            class="m-btn primary wide"
            :disabled="authLoggingIn"
            @click="loginAdmin"
          >
            <template v-if="authLoggingIn">Вхожу<WaitDots /></template>
            <template v-else>Войти</template>
          </button>
        </template>
        <div v-if="authError" class="m-error">{{ authError }}</div>
      </div>
    </div>

    <!-- ===== Загрузка аккаунта (токен уже есть) ===== -->
    <div v-else-if="!me || !me.id" class="m-auth">
      <div class="m-auth-card">
        <div class="m-brand">
          <span class="m-logo">💧</span>
          <div>
            <b>Доставка воды</b>
            <small>рабочее место</small>
          </div>
        </div>
        <p class="m-lead">Загружаю данные аккаунта<WaitDots /></p>
        <button class="m-btn primary wide" @click="refresh">Повторить</button>
      </div>
    </div>

    <!-- ===== Приложение ===== -->
    <template v-else>
      <header class="m-header">
        <div class="m-head-user">
          <div class="m-head-text">
            <b>{{ me.name }}</b>
            <small>
              <template v-if="syncing">Синхронизация<WaitDots /></template>
              <template v-else>
                <span
                  class="m-dot"
                  :class="{
                    ok: !state.lastError,
                    warn: state.pendingCount || state.lastError,
                  }"
                ></span>
                {{
                  state.lastError
                    ? "Нет связи"
                    : state.pendingCount
                      ? `Очередь ${state.pendingCount}`
                      : "На связи"
                }}
              </template>
            </small>
          </div>
        </div>
        <button
          class="m-icon-btn"
          title="Синхронизировать"
          :aria-busy="syncing"
          @click="doSync"
        >
          <span class="m-sync-ico" :class="{ spin: syncing }">
            <svg
              width="18"
              height="18"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.9"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M21 12a9 9 0 1 1-2.64-6.36" />
              <path d="M21 3v6h-6" />
            </svg>
          </span>
        </button>
      </header>

      <div v-if="updateInfo" class="m-update-banner">
        <div class="m-update-text">
          Доступно обновление <b>{{ updateInfo.versionName || "" }}</b>
          <span v-if="updateError">{{ updateError }}</span>
        </div>
        <div class="m-update-btns">
          <button
            class="m-btn small primary"
            :disabled="updateBusy"
            @click="installUpdate"
          >
            <template v-if="updateBusy">Загрузка<WaitDots /></template>
            <template v-else>Обновить</template>
          </button>
          <button class="m-btn small ghost" @click="updateInfo = null">
            Позже
          </button>
        </div>
      </div>

      <!-- ===== Диспетчер ===== -->
      <main v-if="activeTab === 'dispatcher'" class="m-main">
        <div class="m-datebar">
          <button
            class="m-icon-btn"
            @click="selectedDate = addDays(selectedDate, -1)"
          >
            ‹
          </button>
          <div class="m-date-current">
            <b>{{ fmtDateRu(selectedDate) }}</b>
            <small>{{ weekdayLabel(selectedDate) }}</small>
          </div>
          <button
            class="m-icon-btn"
            @click="selectedDate = addDays(selectedDate, 1)"
          >
            ›
          </button>
          <button
            v-if="selectedDate !== today"
            class="m-chip"
            @click="selectedDate = workday(today)"
          >
            Сегодня
          </button>
        </div>
        <div class="m-filters">
          <MSelect
            v-model="dispatcherFilter"
            class="m-dd-filter"
            :class="{ on: dispatcherFilter !== 'all' }"
            variant="filter"
            :options="dispatcherFilterOptions"
            aria-label="Фильтр по статусу"
          />
          <MSelect
            v-model="dispatcherCourier"
            class="m-dd-filter"
            :class="{ on: !!dispatcherCourier }"
            variant="filter"
            :options="dispatcherCourierOptions"
            aria-label="Фильтр по курьеру"
          />
        </div>
        <div class="m-row-actions">
          <button class="m-btn soft" @click="openCalls">☎ Звонки</button>
          <button
            class="m-btn soft m-icon-action"
            title="Лимит показа заказов курьерам"
            aria-label="Лимит показа заказов курьерам"
            @click="sheet = 'limit'"
          >
            <svg
              width="19"
              height="19"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.9"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7-10-7-10-7Z" />
              <circle cx="12" cy="12" r="3" />
            </svg>
          </button>
          <button class="m-btn primary grow" @click="openNewOrder">
            + Новый заказ
          </button>
        </div>
        <div v-if="!dispatcherOrders.length" class="m-empty">
          <b>На этот день заказов нет</b>
          <span>Нажмите «Новый заказ», чтобы добавить.</span>
        </div>
        <template v-else>
          <section v-for="g in dispatcherBranches" :key="g.id" class="m-branch">
            <div v-if="g.kind === 'new'" class="m-branch-head is-new">
              <span class="m-branch-dot"></span>
              <b>Новые</b>
              <span class="m-branch-count">{{ g.stops }}</span>
              <span class="m-branch-hint">не назначены</span>
            </div>
            <button
              v-else
              type="button"
              class="m-branch-head is-courier"
              :aria-expanded="!collapsedBranches[g.id]"
              @click="toggleBranch(g.id)"
            >
              <span class="m-branch-avatar" :class="'tone-' + g.tone">{{
                g.initials
              }}</span>
              <b>{{ g.name }}</b>
              <span class="m-branch-stats"
                >{{ g.stops }} {{ stopsWord(g.stops) }} ·
                {{ g.bottles }} бут.</span
              >
              <span
                class="m-branch-progress"
                :title="'Доставлено ' + g.delivered + ' из ' + g.stops"
                ><i :style="{ width: g.progress + '%' }"></i
              ></span>
              <span
                class="m-branch-chev"
                :class="{ open: !collapsedBranches[g.id] }"
                >›</span
              >
            </button>
            <div
              v-if="g.kind === 'new' || !collapsedBranches[g.id]"
              class="m-branch-list"
            >
              <article
                v-for="(o, idx) in g.orders"
                :key="o.id"
                class="m-branch-row"
                :class="'b-' + branchStatus(o).cls"
                @click="openOrder(o)"
              >
                <div class="m-branch-rail">
                  <span class="m-branch-num">{{ idx + 1 }}</span>
                </div>
                <div class="m-branch-body">
                  <div class="m-branch-addr">
                    <b>{{ o.addressText }}</b>
                    <span
                      class="m-branch-status"
                      :class="'b-' + branchStatus(o).cls"
                      >{{ branchStatus(o).label }}</span
                    >
                  </div>
                  <div class="m-branch-meta">
                    <span>{{ o.bottles }} бут.</span>
                    <span class="m-branch-sep">·</span>
                    <span
                      class="m-branch-sum"
                      :class="{ 'is-cashless': o.payment === 'cashless' }"
                      >{{ orderAmountLabel(o) }}</span
                    >
                    <span v-if="o.kind === 'exchange'" class="m-route-tag"
                      >обмен</span
                    >
                    <span
                      v-if="o.payment === 'terminal'"
                      class="m-route-tag pay"
                      >Терминал</span
                    >
                    <span v-if="o.deposit" class="m-route-tag"
                      >залог {{ o.deposit }} ₽</span
                    >
                    <span v-if="o.pumpQty" class="m-route-tag"
                      >помпа ×{{ o.pumpQty }}</span
                    >
                  </div>
                  <div v-if="o.note" class="m-branch-note">
                    {{ o.note }}
                  </div>
                </div>
                <button
                  v-if="
                    o.courierId &&
                    (o.status === 'new' || o.status === 'assigned')
                  "
                  type="button"
                  class="m-branch-act send"
                  aria-label="Отправить"
                  title="Отправить"
                  @click.stop="sendOrder(o)"
                >
                  <svg
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.9"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  >
                    <path d="m22 2-7 20-4-9-9-4Z" />
                    <path d="M22 2 11 13" />
                  </svg>
                </button>
                <button
                  v-else-if="
                    o.status === 'new' ||
                    (o.status === 'assigned' && !o.courierId)
                  "
                  type="button"
                  class="m-branch-act assign"
                  aria-label="Назначить"
                  title="Назначить"
                  @click.stop="openOrder(o)"
                >
                  <svg
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.9"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  >
                    <path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" />
                    <circle cx="9" cy="7" r="4" />
                    <path d="M19 8v6M22 11h-6" />
                  </svg>
                </button>
                <button
                  v-else-if="
                    o.status === 'sent' ||
                    o.status === 'received' ||
                    o.status === 'viewed'
                  "
                  type="button"
                  class="m-branch-act"
                  aria-label="Напомнить"
                  title="Напомнить"
                  @click.stop="sendOrder(o)"
                >
                  <svg
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="1.9"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  >
                    <path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9" />
                    <path d="M13.73 21a2 2 0 0 1-3.46 0" />
                  </svg>
                </button>
                <span
                  v-else-if="o.status === 'delivered'"
                  class="m-branch-act done"
                  aria-label="Доставлено"
                  title="Доставлено"
                >
                  <svg
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="2.3"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  >
                    <path d="m5 12.5 4.5 4.5L19 7.5" />
                  </svg>
                </span>
              </article>
            </div>
          </section>
        </template>
      </main>

      <!-- ===== Курьер ===== -->
      <!-- ===== Звонки (черновики звонков) ===== -->
      <main v-else-if="activeTab === 'drafts'" class="m-main">
        <div class="m-drafts-head">
          <b>Звонки</b>
          <span class="m-meta"
            >На этом устройстве · {{ callDrafts.length }}</span
          >
        </div>
        <p class="m-hint">
          Звонок появляется после принятого вызова и виден только вам, пока вы
          не отправите его в общий список.
        </p>
        <button
          v-if="callDrafts.length"
          class="m-btn primary wide"
          style="margin-bottom: 10px"
          :disabled="draftBusy"
          @click="sendAllDrafts"
        >
          <template v-if="draftBusy">Отправляю<WaitDots /></template>
          <template v-else
            >Отправить все в общий список ({{ callDrafts.length }})</template
          >
        </button>
        <div v-if="!callDrafts.length" class="m-empty">
          <b>Звонков нет</b>
          <span>После принятого звонка он появится здесь.</span>
        </div>
        <article
          v-for="d in callDrafts"
          :key="d.id"
          class="m-card static"
          @click="openEditDraft(d)"
        >
          <div class="m-card-top">
            <b class="m-addr">{{ d.addressText || "Без адреса" }}</b>
            <span class="m-status st-new">{{
              d.deliveryDate ? fmtDateRu(d.deliveryDate) : "—"
            }}</span>
          </div>
          <div class="m-meta">
            <span>{{ d.bottles }} бут.</span>
            <span>{{ orderAmountLabel(d) }}</span>
            <span v-if="d.phone">☎ {{ d.phone }}</span>
            <span v-if="d.callAt">· {{ fmtCallTime(d.callAt) }}</span>
            <span v-if="d.copyOf" class="m-route-tag">копия</span>
          </div>
          <div v-if="d.note" class="m-note">{{ d.note }}</div>
          <div class="staff-actions" @click.stop>
            <button
              class="m-btn small primary"
              :disabled="draftBusy"
              @click="sendDraft(d)"
            >
              Отправить
            </button>
            <button class="m-btn small soft" @click="openEditDraft(d)">
              Изменить
            </button>
            <button
              class="m-btn small soft"
              :disabled="draftBusy"
              @click="copyDraft(d)"
            >
              Копировать
            </button>
            <button
              class="m-btn small ghost"
              :disabled="draftBusy"
              @click="deleteDraft(d)"
            >
              Удалить
            </button>
          </div>
        </article>
      </main>

      <main v-else-if="activeTab === 'courier'" class="m-main">
        <div class="m-courier-today">
          Сегодня · {{ fmtDateRu(today) }} · {{ weekdayLabel(today) }}
        </div>
        <div v-if="!courierOrders.length" class="m-empty">
          <b>Заказов у вас нет</b>
          <span>Когда диспетчер отправит заказы, они появятся здесь.</span>
        </div>
        <template v-else>
          <div class="m-route-summary">
            <span
              >Маршрут · {{ courierRoute.stops }}
              {{ stopsWord(courierRoute.stops) }}</span
            >
            <b>{{ courierRoute.bottles }} бут.</b>
          </div>
          <div class="m-route-list">
            <article
              v-for="(o, idx) in courierOrders"
              :key="o.id"
              class="m-route-row"
              :class="[
                'st-' + o.status,
                { 'is-done': o.status === 'delivered' },
              ]"
              @click="openOrder(o)"
            >
              <div class="m-route-rail">
                <span class="m-route-num">{{ idx + 1 }}</span>
              </div>
              <div class="m-route-body">
                <b class="m-route-addr">{{ o.addressText }}</b>
                <div class="m-route-meta">
                  <span>{{ o.bottles }} бут.</span>
                  <span class="m-route-sep">·</span>
                  <span
                    class="m-route-sum"
                    :class="{ 'is-cashless': o.payment === 'cashless' }"
                    >{{ orderAmountLabel(o) }}</span
                  >
                  <span v-if="o.kind === 'exchange'" class="m-route-tag"
                    >обмен</span
                  >
                  <span v-if="o.payment === 'terminal'" class="m-route-tag pay"
                    >Терминал</span
                  >
                  <span v-if="o.deposit" class="m-route-tag"
                    >залог {{ o.deposit }} ₽</span
                  >
                  <span v-if="o.pumpQty" class="m-route-tag"
                    >помпа ×{{ o.pumpQty }}</span
                  >
                </div>
                <div v-if="o.note" class="m-route-note">
                  {{ o.note }}
                </div>
              </div>
              <div
                v-if="o.status !== 'delivered'"
                class="m-route-move"
                style="display: flex; flex-direction: column; gap: 2px"
                @click.stop
              >
                <button
                  type="button"
                  class="m-btn small ghost"
                  style="padding: 2px 6px"
                  :disabled="idx === 0"
                  title="Раньше"
                  @click.stop="moveCourierOrder(o, -1)"
                >
                  ↑
                </button>
                <button
                  type="button"
                  class="m-btn small ghost"
                  style="padding: 2px 6px"
                  :disabled="
                    idx >=
                    courierOrders.filter((x) => x.status !== 'delivered')
                      .length -
                      1
                  "
                  title="Позже"
                  @click.stop="moveCourierOrder(o, 1)"
                >
                  ↓
                </button>
              </div>
              <button
                v-if="o.status !== 'delivered'"
                type="button"
                class="m-route-done"
                aria-label="Доставлено"
                title="Доставлено"
                @click.stop="courierDelivered(o)"
              >
                <svg
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="2.2"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                >
                  <path d="m5 12.5 4.5 4.5L19 7.5" />
                </svg>
              </button>
              <span
                v-else
                class="m-route-done is-checked"
                aria-label="Доставлено"
              >
                <svg
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="2.2"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                >
                  <path d="m5 12.5 4.5 4.5L19 7.5" />
                </svg>
              </span>
            </article>
          </div>
        </template>
      </main>

      <!-- ===== Касса и смена ===== -->
      <main v-else-if="activeTab === 'cash'" class="m-main">
        <div class="m-courier-today">
          Касса и смена · {{ fmtDateRu(selectedDate) }} ·
          {{ weekdayLabel(selectedDate) }}
        </div>
        <div class="m-cash-grid">
          <div class="m-stat">
            <small>Заказов</small><b>{{ courierCash.delivered }}</b>
          </div>
          <div class="m-stat">
            <small>Бутылей</small><b>{{ courierCash.bottles }}</b>
          </div>
          <div class="m-stat">
            <small>Наличные</small><b>{{ courierCash.cash }} ₽</b>
          </div>
          <div class="m-stat">
            <small>Безнал</small><b>{{ courierCash.cashless }} ₽</b>
          </div>
          <div class="m-stat">
            <small>Терминал</small><b>{{ courierCash.terminal }} ₽</b>
          </div>
          <div class="m-stat">
            <small>Траты</small><b>{{ courierCash.expenses }} ₽</b>
          </div>
          <div class="m-stat">
            <small>Зарплата</small><b>{{ courierCash.salary }} ₽</b>
          </div>
          <div class="m-stat accent">
            <small>К сдаче</small><b>{{ courierCash.toHandOver }} ₽</b>
          </div>
        </div>
        <div class="m-row-actions">
          <button
            class="m-btn soft"
            @click="
              expenseAmount = null;
              expensePurpose = '';
              sheet = 'expense';
            "
          >
            + Трата
          </button>
        </div>
      </main>

      <!-- ===== Помощник ===== -->
      <main v-else-if="activeTab === 'helper'" class="m-main">
        <div class="m-datebar">
          <button
            class="m-icon-btn"
            @click="selectedDate = addDays(selectedDate, -1)"
          >
            ‹
          </button>
          <div class="m-date-current">
            <b>{{ fmtDateRu(selectedDate) }}</b>
            <small>{{ weekdayLabel(selectedDate) }}</small>
          </div>
          <button
            class="m-icon-btn"
            @click="selectedDate = addDays(selectedDate, 1)"
          >
            ›
          </button>
        </div>
        <div v-if="!me.courierId" class="m-empty">
          <b>Курьер не привязан</b>
          <span>Администратор должен привязать помощника к курьеру.</span>
        </div>
        <div v-else-if="!helperOrders.length" class="m-empty">
          <b>На этот день адресов нет</b>
          <span>Когда курьеру отправят заказы, они появятся здесь.</span>
        </div>
        <article
          v-for="o in helperOrders"
          :key="o.id"
          class="m-card"
          :class="{ 'is-done': helperDone[o.id] }"
          @click="toggleHelperDone(o.id)"
        >
          <div class="m-card-line">
            <span class="m-check" :class="{ on: helperDone[o.id] }">{{
              helperDone[o.id] ? "✓" : ""
            }}</span>
            <b class="m-addr">{{ o.addressText }}</b>
          </div>
          <div class="m-card-meta-line">
            <span class="m-inline-meta"
              >{{ o.bottles }} бут.<template v-if="orderDistrict(o)">
                · {{ orderDistrict(o) }}</template
              ><template v-if="o.status === 'delivered'">
                · доставлено</template
              ></span
            >
          </div>
          <div
            v-if="
              o.deposit ||
              o.pumpQty ||
              o.kind === 'exchange' ||
              o.payment === 'cashless' ||
              o.payment === 'terminal'
            "
            class="m-card-extra"
          >
            <span v-if="o.kind === 'exchange'">обмен</span>
            <span v-if="o.payment === 'cashless'" class="m-pay-tag"
              >Безнал</span
            >
            <span v-if="o.payment === 'terminal'" class="m-pay-tag"
              >Терминал</span
            >
            <span v-if="o.deposit">залог {{ o.deposit }} ₽</span>
            <span v-if="o.pumpQty">помпа ×{{ o.pumpQty }}</span>
          </div>
          <div v-if="o.note" class="m-note">{{ o.note }}</div>
        </article>
      </main>

      <!-- ===== Ещё ===== -->
      <main v-else class="m-main">
        <section class="m-panel">
          <div class="m-profile">
            <div>
              <b>{{ me.name }}</b>
              <small>{{ roles.join(", ") }}</small>
            </div>
          </div>
          <div class="m-btn-row">
            <button
              class="m-btn soft grow"
              :aria-busy="syncing"
              :disabled="syncing"
              @click="doSync"
            >
              <span class="m-sync-ico" :class="{ spin: syncing }">⟳</span>
              <template v-if="syncing">Синхронизация<WaitDots /></template>
              <template v-else>Синхронизировать</template>
            </button>
            <button class="m-btn ghost" @click="logout">Выйти</button>
          </div>
          <div class="m-sync-info">
            <span>Очередь: {{ state.pendingCount }}</span>
            <span v-if="state.lastError" class="m-err-text">{{
              state.lastError
            }}</span>
            <span v-else
              >Последняя синхронизация:
              {{ state.lastSyncAt ? fmtCallTime(state.lastSyncAt) : "—" }}</span
            >
          </div>
        </section>

        <section class="m-panel">
          <div class="m-label" style="margin-top: 0">Тема оформления</div>
          <div class="m-seg" style="margin: 0">
            <button
              :class="{ on: themeMode === 'system' }"
              @click="setThemeMode('system')"
            >
              Как в системе
            </button>
            <button
              :class="{ on: themeMode === 'light' }"
              @click="setThemeMode('light')"
            >
              Светлая
            </button>
            <button
              :class="{ on: themeMode === 'dark' }"
              @click="setThemeMode('dark')"
            >
              Тёмная
            </button>
          </div>
        </section>

        <section class="m-panel">
          <div class="m-label" style="margin-top: 0">Обновление приложения</div>
          <p class="m-hint">
            Скачает последний релиз с GitHub и запустит установку — в том числе
            поверх уже установленной версии.
          </p>
          <button
            class="m-btn primary wide"
            :disabled="forceUpdating"
            @click="forceUpdate"
          >
            <template v-if="forceUpdating">Обновляю<WaitDots /></template>
            <template v-else>Принудительно обновить</template>
          </button>
          <div v-if="appVersion || forceUpdateStatus" class="m-sync-info">
            <span v-if="appVersion">Установлена версия {{ appVersion }}</span>
            <span v-if="forceUpdateStatus">{{ forceUpdateStatus }}</span>
          </div>
          <div v-if="forceUpdateError" class="m-error">
            {{ forceUpdateError }}
          </div>
        </section>

        <template v-if="isAdmin">
          <section v-if="!adminUnlocked" class="m-panel">
            <div class="m-label">Администрирование</div>
            <p class="m-hint">
              Заявки, сотрудники и админские настройки защищены паролем. Он
              нужен только для админских действий — обычная работа диспетчера
              или курьера пароль не требует.
            </p>
            <button class="m-btn primary wide" @click="unlockAdminPanel">
              Открыть администрирование
            </button>
          </section>
          <template v-else>
            <div class="m-seg">
              <button
                :class="{ on: adminTab === 'requests' }"
                @click="
                  adminTab = 'requests';
                  loadRequests();
                "
              >
                Заявки
              </button>
              <button
                :class="{ on: adminTab === 'staff' }"
                @click="adminTab = 'staff'"
              >
                Сотрудники
              </button>
              <button
                :class="{ on: adminTab === 'settings' }"
                @click="adminTab = 'settings'"
              >
                Настройки
              </button>
            </div>
            <template v-if="adminTab === 'requests'">
              <div v-if="!requests.length" class="m-empty">
                <b>Новых заявок нет</b>
              </div>
              <article v-for="u in requests" :key="u.id" class="m-card">
                <b class="m-addr">{{ u.name }}</b>
                <div class="m-meta">
                  <span>{{ u.device || "устройство" }}</span
                  ><span>{{ u.platform || "" }}</span>
                </div>
                <div
                  style="
                    display: flex;
                    flex-wrap: wrap;
                    gap: 8px;
                    margin-top: 8px;
                    font-size: 12px;
                  "
                >
                  <label
                    v-for="(lbl, role) in {
                      dispatcher: 'Диспетчер',
                      courier: 'Курьер',
                      helper: 'Помощник',
                      admin: 'Администратор',
                    }"
                    :key="role"
                    style="display: flex; align-items: center; gap: 4px"
                  >
                    <input
                      type="checkbox"
                      :checked="(reqForms[u.id]?.roles || []).includes(role)"
                      @change="toggleReqRole(u, role)"
                    />
                    {{ lbl }}
                  </label>
                </div>
                <div class="m-card-actions">
                  <button
                    class="m-btn small primary"
                    @click="approveRequest(u)"
                  >
                    Одобрить
                  </button>
                  <button class="m-btn small ghost" @click="rejectRequest(u)">
                    Отклонить
                  </button>
                </div>
              </article>
            </template>
            <template v-else-if="adminTab === 'staff'">
              <button
                class="m-btn primary wide"
                style="margin: 0 0 10px"
                @click="openStaffForm(null)"
              >
                + Добавить сотрудника
              </button>
              <div v-if="!staffUsers.length" class="m-empty">
                <b>Сотрудников нет</b>
                <span>Добавьте сотрудника с логином и паролем.</span>
              </div>
              <article
                v-for="u in staffUsers"
                :key="u.id"
                class="m-card static"
              >
                <div class="m-card-top">
                  <b class="m-addr">{{ u.name }}</b>
                  <span class="m-status">{{
                    u.status === "approved" ? "активен" : u.status
                  }}</span>
                </div>
                <div class="m-meta">
                  <span>{{
                    (u.roles || [])
                      .map((r: string) => staffRoleLabels[r] || r)
                      .join(", ")
                  }}</span>
                  <span v-if="u.ratePerBottle"
                    >ставка {{ u.ratePerBottle }} ₽</span
                  >
                  <span v-if="u.login">логин: {{ u.login }}</span>
                </div>
                <div class="staff-actions">
                  <button
                    class="m-btn small soft"
                    title="Изменить сотрудника"
                    @click="openStaffForm(u)"
                  >
                    Изменить
                  </button>
                  <button
                    class="m-btn small ghost"
                    :title="
                      isAdminRole(u)
                        ? 'Снять роль администратора'
                        : 'Сделать администратором'
                    "
                    @click="toggleAdminRole(u)"
                  >
                    {{ isAdminRole(u) ? "Снять" : "Админ" }}
                  </button>
                  <button
                    class="m-btn small ghost"
                    title="Сбросить доступ (все сессии будут завершены)"
                    @click="resetUserSession(u)"
                  >
                    Сброс
                  </button>
                  <button
                    v-if="u.id !== me?.id"
                    class="m-btn small ghost"
                    title="Удалить сотрудника"
                    @click="deleteUser(u)"
                  >
                    Удалить
                  </button>
                </div>
              </article>
            </template>
            <template v-else>
              <section class="m-panel">
                <label class="m-label">Ключ Geoapify (для маршрутов)</label>
                <input
                  v-model="geoKeyDraft"
                  class="m-input"
                  placeholder="API-ключ"
                />
                <button
                  class="m-btn primary wide"
                  style="margin-top: 10px"
                  @click="saveGeoKey"
                >
                  Сохранить ключ
                </button>
              </section>
            </template>
          </template>
        </template>
        <section v-else-if="isDispatcher" class="m-panel">
          <div class="m-label">Подключение</div>
          <div class="m-meta">
            <span>База: Amvera PostgreSQL</span>
            <span>Очередь: {{ state.pendingCount }}</span>
          </div>
          <p class="m-hint">
            Тарифы, залоги, праздники и GEO-ключ удобнее менять в
            Windows-версии. Здесь — рабочие действия с заказами.
          </p>
        </section>
        <button class="m-btn ghost wide" @click="logout">
          Выйти из аккаунта
        </button>
      </main>

      <!-- ===== Нижняя навигация ===== -->
      <nav class="m-nav">
        <button
          v-for="t in tabs"
          :key="t.id"
          class="m-nav-item"
          :class="{ on: activeTab === t.id }"
          @click="activeTab = t.id"
        >
          <span class="m-nav-ico">
            <svg
              v-if="t.id === 'courier'"
              width="20"
              height="20"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.9"
            >
              <circle cx="12" cy="12" r="8" />
              <circle
                cx="12"
                cy="12"
                r="2.6"
                fill="currentColor"
                stroke="none"
              />
            </svg>
            <template v-else>{{ t.icon }}</template>
            <span
              v-if="t.id === 'drafts' && callDrafts.length"
              class="m-nav-badge"
              >{{ callDrafts.length > 99 ? "99+" : callDrafts.length }}</span
            >
          </span>
          <span>{{ t.label }}</span>
        </button>
      </nav>
    </template>

    <!-- ===== Шторки ===== -->
    <div v-if="sheet" class="m-sheet-bg" @click.self="closeSheet">
      <div class="m-sheet">
        <!-- Карточка заказа -->
        <template v-if="sheet === 'order' && activeOrder">
          <div class="m-sheet-head">
            <b>{{ activeOrder.addressText }}</b>
            <button class="m-icon-btn" @click="closeSheet">✕</button>
          </div>
          <div class="m-meta">
            <span>{{ activeOrder.bottles }} бут.</span>
            <span>{{ orderAmountLabel(activeOrder) }}</span>
            <span :class="'m-status st-' + activeOrder.status">
              {{ statusLabels[activeOrder.status] || activeOrder.status }}
            </span>
            <span v-if="activeOrder.deliveryDate">{{
              fmtDateRu(activeOrder.deliveryDate)
            }}</span>
          </div>
          <div v-if="canSeePhone && activeOrder.phone" class="m-meta">
            <span>☎ {{ activeOrder.phone }}</span>
            <button
              class="m-btn small soft"
              @click.stop="dialPhone(activeOrder.phone)"
            >
              Позвонить
            </button>
          </div>
          <div v-if="canSeePhone && lastCallForActiveOrder" class="m-last-call">
            <span>
              Последний звонок:
              <b>{{ lastCallForActiveOrder.phone || "скрытый номер" }}</b>
              <template v-if="lastCallForActiveOrder.name">
                · {{ lastCallForActiveOrder.name }}</template
              >
              · {{ fmtCallTime(lastCallForActiveOrder.incomingAt) }} ·
              {{
                lastCallForActiveOrder.type === "missed"
                  ? "пропущен"
                  : "отвечен"
              }}
              <template v-if="lastCallForActiveOrder.userName">
                · {{ lastCallForActiveOrder.userName }}</template
              >
            </span>
            <button
              v-if="lastCallForActiveOrder.phone"
              class="m-btn small soft"
              @click.stop="dialPhone(lastCallForActiveOrder.phone)"
            >
              Позвонить
            </button>
          </div>
          <div v-if="activeOrder.note" class="m-note">
            {{ activeOrder.note }}
          </div>
          <div
            v-if="activeOrder.history && activeOrder.history.length"
            class="m-sheet-section"
          >
            <label class="m-label">История изменений</label>
            <div
              style="
                max-height: 120px;
                overflow: auto;
                font-size: 12px;
                line-height: 1.55;
              "
            >
              <div
                v-for="(h, i) in [...activeOrder.history].reverse()"
                :key="i"
              >
                <b>{{ h.authorName || "—" }}</b> ·
                {{ formatHistoryTime(h.at) }} ·
                {{ formatHistoryChanges(h.changes) }}
              </div>
            </div>
          </div>

          <template v-if="isDispatcher">
            <div
              v-if="activeOrder.status !== 'delivered'"
              class="m-sheet-section"
            >
              <label class="m-label">Курьер</label>
              <div class="m-chips-wrap">
                <button
                  class="m-chip"
                  :class="{ on: !activeOrder.courierId }"
                  @click="assignOrder(activeOrder, '')"
                >
                  Не назначен
                </button>
                <button
                  v-for="c in couriers"
                  :key="c.id"
                  class="m-chip"
                  :class="{ on: activeOrder.courierId === c.id }"
                  @click="assignOrder(activeOrder, c.id)"
                >
                  {{ c.name }}
                </button>
              </div>
            </div>
            <div class="m-btn-row wrap">
              <button
                v-if="
                  activeOrder.courierId &&
                  ['new', 'assigned'].includes(activeOrder.status)
                "
                class="m-btn primary"
                @click="
                  sendOrder(activeOrder);
                  closeSheet();
                "
              >
                Отправить курьеру
              </button>
              <button class="m-btn soft" @click="openEditOrder(activeOrder)">
                Редактировать
              </button>
              <button
                v-if="activeOrder.courierId"
                class="m-btn ghost"
                @click="
                  assignOrder(activeOrder, '');
                  closeSheet();
                "
              >
                В новые
              </button>
              <button
                v-if="activeOrder.status !== 'cancelled'"
                class="m-btn ghost danger"
                @click="
                  updateOrder(
                    activeOrder,
                    { status: 'cancelled' },
                    'Заказ отменён',
                  );
                  closeSheet();
                "
              >
                Отменить
              </button>
            </div>
          </template>

          <template v-else-if="isCourier">
            <div
              v-if="activeOrder.courierId === me?.id"
              class="m-sheet-section"
            >
              <label class="m-label">Оплата</label>
              <MSelect
                v-model="activeOrder.payment"
                :options="PAYMENT_OPTIONS"
                aria-label="Оплата"
              />
              <label class="m-label">Примечание</label>
              <input
                v-model="activeOrder.note"
                class="m-input"
                placeholder="подъезд, этаж, что учесть…"
              />
              <div class="m-btn-row wrap">
                <button
                  v-if="['sent', 'viewed'].includes(activeOrder.status)"
                  class="m-btn primary"
                  @click="
                    courierReceived(activeOrder);
                    closeSheet();
                  "
                >
                  Принял
                </button>
                <button
                  v-if="activeOrder.status !== 'delivered'"
                  class="m-btn ok"
                  @click="
                    courierDelivered(activeOrder);
                    closeSheet();
                  "
                >
                  Доставлено
                </button>
                <button
                  v-else
                  class="m-btn ghost"
                  @click="
                    courierReturnToWork(activeOrder);
                    closeSheet();
                  "
                >
                  Вернуть в работу
                </button>
                <button
                  class="m-btn soft"
                  :disabled="orderEditsSaving"
                  @click="saveActiveOrderEdits()"
                >
                  <template v-if="orderEditsSaving"
                    >Сохраняю<WaitDots
                  /></template>
                  <template v-else>Сохранить</template>
                </button>
              </div>
            </div>
          </template>
          <div
            v-if="isDispatcher && activeOrder.phone"
            class="m-sheet-section"
            style="
              margin-top: 14px;
              border-top: 1px solid rgba(255, 255, 255, 0.08);
              padding-top: 12px;
            "
          >
            <label class="m-label">Контакт — не клиент</label>
            <div class="m-btn-row wrap">
              <button
                class="m-btn small ghost"
                @click="
                  markOrderNotClient(activeOrder, true);
                  closeSheet();
                "
              >
                Удалить: навсегда
              </button>
              <button
                class="m-btn small ghost"
                @click="
                  markOrderNotClient(activeOrder, false);
                  closeSheet();
                "
              >
                Удалить: разово
              </button>
            </div>
          </div>
        </template>

        <!-- Новый/редактирование заказа -->
        <template v-else-if="sheet === 'new'">
          <div class="m-sheet-head">
            <b>{{
              editingDraftId ? "Звонок" : editingOrder ? "Заказ" : "Новый заказ"
            }}</b>
            <button class="m-icon-btn" @click="closeSheet">✕</button>
          </div>
          <div class="m-form-scroll">
            <section class="m-form-group">
              <div class="m-form-group-title">Куда и когда</div>
              <label class="m-label">Адрес</label>
              <div class="m-addr-wrap">
                <input
                  v-model="addressQuery"
                  class="m-input"
                  placeholder="Начните вводить адрес…"
                  @focus="showSuggest = true"
                  @input="onMobileAddressInput"
                />
                <div
                  v-if="showSuggest && addressSuggestions.length"
                  class="m-suggest"
                >
                  <button
                    v-for="a in addressSuggestions"
                    :key="a.id"
                    class="m-suggest-row"
                    @mousedown.prevent="pickAddress(a)"
                  >
                    <b>{{ a.canonical }}</b>
                    <small
                      >{{ districtName(a.districtId) }} ·
                      {{ addressLabel(a) }}</small
                    >
                  </button>
                </div>
              </div>
              <div class="m-form-grid">
                <div>
                  <label class="m-label">Район</label>
                  <MSelect
                    v-model="orderForm.district"
                    :options="districtSelectOptions"
                    aria-label="Район"
                  />
                </div>
                <div>
                  <label class="m-label">Курьер</label>
                  <MSelect
                    v-model="orderForm.courierId"
                    :options="orderCourierSelectOptions"
                    aria-label="Курьер"
                  />
                </div>
              </div>
              <label class="m-label">День доставки</label>
              <div class="m-date-quick">
                <button
                  v-for="opt in quickDeliveryOptions"
                  :key="opt.date"
                  type="button"
                  class="m-date-quick-btn"
                  :class="{ on: orderForm.deliveryDate === opt.date }"
                  :title="`${fmtDateRu(opt.date)} · ${opt.weekday}`"
                  @click="orderForm.deliveryDate = opt.date"
                >
                  {{ opt.label }}
                </button>
                <button
                  type="button"
                  class="m-date-quick-btn m-date-cal-btn"
                  :class="{
                    on: !quickDeliveryDates.includes(orderForm.deliveryDate),
                  }"
                  title="Выбрать дату в календаре"
                  aria-label="Выбрать дату в календаре"
                  @click="openDeliveryCalendar"
                >
                  📅
                </button>
              </div>
              <input
                ref="deliveryDateInput"
                v-model="orderForm.deliveryDate"
                type="date"
                class="m-date-native"
                tabindex="-1"
                aria-hidden="true"
                @change="onDeliveryDatePicked"
              />
              <div class="m-date-selected">
                Выбрано: {{ fmtDateRu(orderForm.deliveryDate) }} ·
                {{ weekdayLabel(orderForm.deliveryDate) }}
              </div>
            </section>
            <section class="m-form-group">
              <div class="m-form-group-title">Заказ</div>
              <label class="m-label">Количество бутылей</label>
              <div ref="bottleButtonsRow" class="m-bottle-btns">
                <button
                  v-for="n in mobileBottleButtons"
                  :key="n"
                  type="button"
                  class="m-bottle-btn"
                  :class="{ on: Number(orderForm.bottles) === n }"
                  @click="
                    orderForm.bottles = n;
                    recalcForm();
                  "
                >
                  {{ n }}
                </button>
              </div>
              <div class="m-bottle-input-row">
                <input
                  v-model.number="orderForm.bottles"
                  type="number"
                  min="1"
                  class="m-input m-bottle-edit"
                  aria-label="Количество бутылей"
                  @input="recalcForm"
                />
                <label class="m-check-inline m-bottle-exchange">
                  <input
                    type="checkbox"
                    :checked="orderForm.kind === 'exchange'"
                    @change="
                      orderForm.kind = ($event.target as HTMLInputElement)
                        .checked
                        ? 'exchange'
                        : 'water';
                      recalcForm();
                    "
                  />
                  Обмен
                </label>
                <MSelect
                  v-model="orderForm.payment"
                  class="m-bottle-pay-dd"
                  :options="PAYMENT_OPTIONS"
                  aria-label="Тип оплаты"
                />
              </div>
              <div class="m-form-grid">
                <div>
                  <label class="m-label"
                    >Помпы, шт ({{ settings.pump_price || 0 }} ₽)</label
                  >
                  <input
                    v-model.number="orderForm.pumpQty"
                    type="number"
                    min="0"
                    class="m-input"
                    @input="recalcForm"
                  />
                </div>
                <div>
                  <label class="m-label"
                    >Залоги, бут ({{ settings.deposit || 600 }} ₽)</label
                  >
                  <input
                    v-model.number="orderForm.depositBottles"
                    type="number"
                    min="0"
                    class="m-input"
                    @input="recalcForm"
                  />
                </div>
                <div>
                  <label class="m-label">Цена за бут., ₽</label>
                  <div class="m-price-wrap">
                    <input
                      :value="orderForm.pricePerBottle ?? ''"
                      type="number"
                      class="m-input m-price-input"
                      placeholder="по тарифу"
                      @input="onPriceInput"
                    />
                    <button
                      v-if="
                        orderForm.pricePerBottle !== null &&
                        orderForm.pricePerBottle !== ''
                      "
                      type="button"
                      class="m-price-clear"
                      title="Очистить цену"
                      aria-label="Очистить цену"
                      @click="clearPrice"
                    >
                      ✕
                    </button>
                  </div>
                </div>
                <div>
                  <label class="m-label">Сумма заказа, ₽</label>
                  <input
                    v-model.number="orderForm.priceTotal"
                    type="number"
                    class="m-input"
                  />
                </div>
              </div>
              <label class="m-label">Примечание</label>
              <input
                v-model="orderForm.note"
                class="m-input"
                placeholder="подъезд, этаж, что учесть…"
              />
            </section>
            <section class="m-form-group">
              <button
                type="button"
                class="m-contact-toggle"
                :aria-expanded="contactOpen"
                @click="contactOpen = !contactOpen"
              >
                <span class="m-contact-title">Контакт</span>
                <span class="m-contact-summary">
                  {{ orderForm.phone || "телефон не указан" }}
                  <template v-if="orderForm.sendPhone">
                    · номер в таблицу</template
                  >
                </span>
                <span class="m-contact-caret" :class="{ open: contactOpen }"
                  >⌄</span
                >
              </button>
              <label
                class="m-check-inline m-send-phone-check m-send-phone-always"
              >
                <input v-model="orderForm.sendPhone" type="checkbox" />
                Нужен номер
              </label>
              <div v-if="contactOpen" class="m-contact-body">
                <label class="m-label">Телефон</label>
                <input
                  v-model="orderForm.phone"
                  class="m-input"
                  inputmode="tel"
                  placeholder="+7…"
                  @input="keepFormPhone = true"
                />
                <div v-if="lastCallForOrderForm" class="m-last-call">
                  <span>
                    Последний звонок:
                    <b>{{ lastCallForOrderForm.phone || "скрытый номер" }}</b>
                    <template v-if="lastCallForOrderForm.name">
                      · {{ lastCallForOrderForm.name }}</template
                    >
                    · {{ fmtCallTime(lastCallForOrderForm.incomingAt) }}
                  </span>
                  <button
                    v-if="lastCallForOrderForm.phone"
                    class="m-btn small soft"
                    @click.stop="dialPhone(lastCallForOrderForm.phone)"
                  >
                    Позвонить
                  </button>
                </div>
              </div>
            </section>
          </div>
          <div class="m-form-footer">
            <div class="m-form-total">
              <small>Сумма заказа</small>
              <b>{{ Number(orderForm.priceTotal) || 0 }} ₽</b>
            </div>
            <button class="m-btn primary grow" @click="saveOrderForm">
              {{
                editingDraftId
                  ? "Сохранить звонок"
                  : editingOrder
                    ? "Сохранить заказ"
                    : "Создать заказ"
              }}
            </button>
          </div>
        </template>

        <!-- Звонки -->
        <template v-else-if="sheet === 'calls'">
          <div class="m-sheet-head">
            <b>Звонки</b>
            <div style="display: flex; align-items: center; gap: 8px">
              <button
                class="m-btn small soft"
                :disabled="callsRefreshing"
                @click="refreshCalls"
              >
                <template v-if="callsRefreshing">Обновляю<WaitDots /></template>
                <template v-else>Обновить</template>
              </button>
              <button class="m-icon-btn" @click="closeSheet">✕</button>
            </div>
          </div>
          <p class="m-hint">
            После «Заказ принят» или успешного перезвона (разговор от 10 секунд)
            звонок появляется во вкладке «Звонки». Пока он не отправлен, в общих
            заказах его нет.
          </p>
          <div v-if="callsLoading" class="m-empty">
            <b>Загрузка<WaitDots /></b>
          </div>
          <div v-else-if="!calls.length" class="m-empty">
            <b>Звонков пока нет</b>
            <span
              >Для звонков со всех устройств админов и диспетчеров нужна
              синхронизация и доступ к звонкам и телефону.</span
            >
          </div>
          <article v-for="c in calls" :key="c.id" class="m-card static">
            <div class="m-card-top">
              <b class="m-addr">{{
                c.name || c.phone || "Неизвестный номер"
              }}</b>
              <span
                class="m-status"
                :class="{ 'st-missed': c.type === 'missed' && !c.processed }"
              >
                {{ callStatusLabelMobile(c) }}
              </span>
            </div>
            <div class="m-meta">
              <span v-if="c.phone && c.name">{{ c.phone }}</span>
              <span>{{ fmtCallTime(c.incomingAt) }}</span>
              <span v-if="c.durationSec">{{ c.durationSec }} с</span>
              <span v-if="c.userName">· {{ c.userName }}</span>
            </div>
            <div
              v-if="
                (c.phone && canSeePhone) ||
                (isLocalCall(c) && isUnresolvedMissedCall(c))
              "
              class="m-card-actions"
              style="margin-top: 6px"
            >
              <button
                v-if="c.phone && canSeePhone"
                class="m-btn small soft"
                @click="dialPhone(c.phone)"
              >
                ☎ Позвонить
              </button>
              <button
                v-if="isLocalCall(c) && isUnresolvedMissedCall(c)"
                class="m-btn small primary"
                @click="acceptMissedCall(c)"
              >
                Заказ принят
              </button>
              <button
                v-if="isLocalCall(c) && isUnresolvedMissedCall(c)"
                class="m-btn small ghost"
                @click="deleteMissedCall(c)"
              >
                Удалить
              </button>
            </div>
          </article>
        </template>

        <!-- Лимит показа заказов курьерам -->
        <template v-else-if="sheet === 'limit'">
          <div class="m-sheet-head">
            <b>Лимит показа заказов</b>
            <button class="m-icon-btn" @click="closeSheet">✕</button>
          </div>
          <p class="m-hint">
            Сколько заказов показывать каждому курьеру одновременно. «Все
            показывать» — все отправленные ему заказы.
          </p>
          <div v-if="!couriers.length" class="m-empty">
            <b>Курьеров пока нет</b>
            <span
              >Подтверждённые сотрудники с ролью курьера появятся здесь.</span
            >
          </div>
          <div v-for="c in couriers" :key="c.id" class="m-limit-row">
            <span class="m-limit-name">{{ c.name }}</span>
            <span v-if="limitSavingId === c.id" class="m-limit-saving">
              Сохраняю<WaitDots />
            </span>
            <template v-else>
              <button
                class="m-btn small"
                :class="courierBatchLimit(c.id) === 0 ? 'primary' : 'soft'"
                :disabled="!!limitSavingId"
                @click="setCourierBatchLimit(c.id, 0)"
              >
                Все показывать
              </button>
              <input
                class="m-input m-limit-input"
                type="number"
                min="1"
                max="99"
                placeholder="N"
                :disabled="!!limitSavingId"
                :value="courierBatchLimit(c.id) || ''"
                @change="onCourierBatchInput(c.id, $event)"
              />
            </template>
          </div>
        </template>

        <!-- Трата -->
        <template v-else-if="sheet === 'expense'">
          <div class="m-sheet-head">
            <b>Новая трата</b>
            <button class="m-icon-btn" @click="closeSheet">✕</button>
          </div>
          <label class="m-label">Сумма, ₽</label>
          <input
            v-model.number="expenseAmount"
            type="number"
            min="0"
            class="m-input"
            inputmode="decimal"
          />
          <label class="m-label">На что</label>
          <input
            v-model="expensePurpose"
            class="m-input"
            placeholder="бензин, мойка…"
          />
          <button
            class="m-btn primary wide"
            style="margin-top: 12px"
            @click="addExpense"
          >
            Сохранить трату
          </button>
        </template>

        <!-- Сотрудник -->
        <template v-else-if="sheet === 'staff-form'">
          <div class="m-sheet-head">
            <b>{{ staffEditing ? "Сотрудник" : "Новый сотрудник" }}</b>
            <button class="m-icon-btn" @click="closeSheet">✕</button>
          </div>
          <label class="m-label">Имя (как будет в интерфейсе)</label>
          <input
            v-model="staffForm.name"
            class="m-input"
            placeholder="Сергей Петрович"
          />
          <label class="m-label">Логин для входа</label>
          <input
            v-model="staffForm.login"
            class="m-input"
            placeholder="sergey"
            autocomplete="off"
            autocapitalize="none"
          />
          <label class="m-label">{{
            staffEditing
              ? "Новый пароль (пусто — не менять)"
              : "Пароль для входа"
          }}</label>
          <input
            v-model="staffForm.password"
            type="password"
            class="m-input"
            :placeholder="staffEditing ? 'не менять' : 'не короче 4 символов'"
            autocomplete="new-password"
          />
          <label class="m-label">Роли</label>
          <div class="m-chips-wrap">
            <button
              v-for="(lbl, role) in staffRoleLabels"
              :key="role"
              type="button"
              class="m-chip"
              :class="{ on: staffForm.roles.includes(role) }"
              @click="toggleStaffFormRole(role)"
            >
              {{ lbl }}
            </button>
          </div>
          <p v-if="staffForm.roles.includes('admin')" class="m-hint">
            Пароль администратора — это пароль входа этого сотрудника.
          </p>
          <label class="m-label">Ставка за бутыль, ₽</label>
          <input
            v-model.number="staffForm.ratePerBottle"
            type="number"
            min="0"
            inputmode="decimal"
            class="m-input"
          />
          <label class="m-check-inline" style="margin-top: 10px">
            <input v-model="staffForm.showPhone" type="checkbox" />
            Видит телефон клиента
          </label>
          <label
            v-if="staffForm.roles.includes('courier')"
            class="m-check-inline"
          >
            <input v-model="staffForm.showKanban" type="checkbox" />
            Показывать столбик в канбане
          </label>
          <template v-if="staffForm.roles.includes('helper')">
            <label class="m-label">Помощник привязан к курьеру</label>
            <MSelect
              v-model="staffForm.courierId"
              :options="staffCourierOptions"
              aria-label="Помощник привязан к курьеру"
            />
          </template>
          <div class="m-btn-row">
            <button class="m-btn ghost grow" @click="closeSheet">Отмена</button>
            <button
              class="m-btn primary grow"
              :disabled="staffSaving"
              @click="saveStaffForm"
            >
              <template v-if="staffSaving">Сохраняю<WaitDots /></template>
              <template v-else>{{
                staffEditing ? "Сохранить" : "Создать"
              }}</template>
            </button>
          </div>
        </template>
      </div>
    </div>

    <div
      v-if="adminGate.open"
      class="m-gate-bg"
      @click.self="closeAdminGate(false)"
    >
      <div class="m-panel m-gate">
        <b>{{
          adminGate.mode === "create"
            ? "Создайте пароль администратора"
            : "Пароль администратора"
        }}</b>
        <p class="m-hint">
          {{
            adminGate.mode === "create"
              ? "Пароль нужен только для админских действий (сотрудники, заявки, админские настройки). Обычная работа диспетчера или курьера пароль не требует."
              : "Введите пароль администратора, чтобы продолжить."
          }}
        </p>
        <label class="m-label">Пароль</label>
        <input
          v-model="adminGate.password"
          type="password"
          class="m-input"
          autocomplete="current-password"
          @keyup.enter="submitAdminGate"
        />
        <template v-if="adminGate.mode === 'create'">
          <label class="m-label">Повторите пароль</label>
          <input
            v-model="adminGate.confirm"
            type="password"
            class="m-input"
            autocomplete="new-password"
            @keyup.enter="submitAdminGate"
          />
        </template>
        <div v-if="adminGate.error" class="m-error">{{ adminGate.error }}</div>
        <div class="m-btn-row">
          <button class="m-btn ghost grow" @click="closeAdminGate(false)">
            Отмена
          </button>
          <button
            class="m-btn primary grow"
            :disabled="adminGate.busy"
            @click="submitAdminGate"
          >
            <template v-if="adminGate.busy">
              {{ adminGate.mode === "create" ? "Создаю" : "Проверяю"
              }}<WaitDots />
            </template>
            <template v-else>
              {{
                adminGate.mode === "create" ? "Создать пароль" : "Подтвердить"
              }}
            </template>
          </button>
        </div>
      </div>
    </div>

    <div v-if="toast" class="m-toast">{{ toast }}</div>
  </div>
</template>
