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
import RoutePlannerPanel from "./RoutePlannerPanel.vue";

type AnyObj = Record<string, any>;

const appState = ref<AnyObj>({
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
    localStorage.setItem(STATE_CACHE_KEY, JSON.stringify(appState.value));
  } catch {
    /* кэш необязателен (квота localStorage) */
  }
}
function scheduleStateCacheWrite() {
  if (stateCacheTimer) window.clearTimeout(stateCacheTimer);
  stateCacheTimer = window.setTimeout(writeStateCacheNow, 250);
}
try {
  const cached = JSON.parse(localStorage.getItem(STATE_CACHE_KEY) || "null");
  if (cached && typeof cached === "object" && "hasToken" in cached) {
    appState.value = cached;
    stateLoaded.value = true;
  }
} catch {
  /* некорректный кэш — начнём с экрана загрузки */
}
const snapshot = computed<AnyObj | null>(() => appState.value.snapshot || null);
const me = computed<AnyObj | null>(() => snapshot.value?.me || null);
const isAdmin = computed(() => !!me.value?.roles?.includes("admin"));
const isDispatcher = computed(
  () => isAdmin.value || !!me.value?.roles?.includes("dispatcher"),
);

let mutationEpoch = 0;
let mutationInFlight = 0;

function applyState(jsonStr: string) {
  try {
    const s = JSON.parse(jsonStr);
    if (s && typeof s === "object") {
      // Если есть неотправленные изменения (очередь) или прямо сейчас идёт
      // мутация, не затираем локальное оптимистичное состояние.
      const keepLocal =
        appState.value.snapshot &&
        s.snapshot &&
        (Number(s.pendingCount) > 0 || mutationInFlight > 0);
      const prev = appState.value;
      const prevSnapshot = prev.snapshot || null;
      appState.value = keepLocal
        ? { ...s, snapshot: appState.value.snapshot }
        : s;
      if (!keepLocal && s.snapshot && s.snapshot !== prevSnapshot) {
        onSnapshotApplied(prevSnapshot, s.snapshot);
      }
      if (
        appState.value.snapshot !== prevSnapshot ||
        appState.value.hasToken !== prev.hasToken ||
        appState.value.serverUrl !== prev.serverUrl ||
        appState.value.lastSyncAt !== prev.lastSyncAt ||
        appState.value.pendingCount !== prev.pendingCount
      ) {
        scheduleStateCacheWrite();
      }
    }
    if (appState.value.hasToken) void ensureHistory();
  } catch (e) {
    console.error("bad state", e);
  }
}

async function refresh() {
  const epoch = mutationEpoch;
  try {
    const stamp = await Svc.GetStateStamp();
    if (epoch !== mutationEpoch || mutationInFlight > 0) return;
    if (stateLoaded.value && stamp === stateStamp) return;
    const raw = await Svc.GetState();
    // Если за время запроса прошла мутация, ответ может содержать старый
    // снимок — применять его нельзя (иначе карточка вернётся в старую колонку).
    if (epoch !== mutationEpoch || mutationInFlight > 0) return;
    applyState(raw);
    stateLoaded.value = true;
    stateStamp = stamp;
  } catch (e) {
    console.error("refresh state failed", e);
  }
}

// ---------- тема (светлая / тёмная) ----------
const darkTheme = ref(localStorage.getItem("wd-theme") !== "light");
function applyTheme() {
  document.documentElement.setAttribute(
    "data-theme",
    darkTheme.value ? "dark" : "light",
  );
  try {
    localStorage.setItem("wd-theme", darkTheme.value ? "dark" : "light");
  } catch (e) {
    /* ignore */
  }
}
watch(darkTheme, applyTheme);
applyTheme();

// ---------- цвет темы (10 акцентов) ----------
const accentThemes = [
  { id: "petrol", name: "Петролевый", color: "#0b5c8c" },
  { id: "blue", name: "Синий", color: "#1d4ed8" },
  { id: "sky", name: "Голубой", color: "#0284c7" },
  { id: "indigo", name: "Индиго", color: "#4338ca" },
  { id: "violet", name: "Фиолетовый", color: "#7e22ce" },
  { id: "magenta", name: "Малиновый", color: "#be185d" },
  { id: "red", name: "Красный", color: "#b91c1c" },
  { id: "orange", name: "Оранжевый", color: "#c2410c" },
  { id: "gold", name: "Золотой", color: "#a16207" },
  { id: "graphite", name: "Графит", color: "#475569" },
];
const accentId = ref(localStorage.getItem("wd-accent") || "petrol");
if (!accentThemes.some((a) => a.id === accentId.value))
  accentId.value = "petrol";
function applyAccent() {
  document.documentElement.setAttribute("data-accent", accentId.value);
  try {
    localStorage.setItem("wd-accent", accentId.value);
  } catch (e) {
    /* ignore */
  }
}
watch(accentId, applyAccent);
applyAccent();

// ---------- auth ----------
const authMode = ref<"staff" | "admin">("staff");
const serverUrl = ref("");
const reqName = ref("");
const staffPassword = ref("");
const authError = ref("");
const adminLogin = ref("admin");
const adminPassword = ref("");
// Пароль для админских задач (создаётся самим пользователем при первом админ-действии).
const adminUnlocked = ref(false);
const adminGate = reactive({
  open: false,
  mode: "enter" as "enter" | "create",
  password: "",
  confirm: "",
  error: "",
  busy: false,
});
const adminGateInput = ref<HTMLInputElement | null>(null);
let adminGateResolve: ((ok: boolean) => void) | null = null;

async function saveServer() {
  applyState(await Svc.SetServer(serverUrl.value));
  authError.value = "";
}

const authRequesting = ref(false);
const authLoggingIn = ref(false);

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
    await Svc.SetServer(serverUrl.value);
    const raw = await Svc.Login(login, staffPassword.value);
    const res = JSON.parse(raw);
    if (!res.ok) {
      authError.value = res.error || "Не удалось войти";
      return;
    }
    if (res.state) applyState(JSON.stringify(res.state));
    staffPassword.value = "";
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
    await Svc.SetServer(serverUrl.value);
    const raw = await Svc.AdminLoginPassword(
      adminLogin.value.trim(),
      adminPassword.value,
    );
    const res = JSON.parse(raw);
    if (!res.ok) {
      authError.value = res.error || "Ошибка входа";
      return;
    }
    applyState(JSON.stringify(res.state));
    adminPassword.value = "";
    adminUnlocked.value = true;
  } finally {
    authLoggingIn.value = false;
  }
}

async function logout() {
  applyState(await Svc.Logout());
  adminUnlocked.value = false;
}

const syncing = ref(false);
const SYNC_MIN_SPIN = 600;
async function doSync() {
  if (syncing.value) return;
  syncing.value = true;
  const started = Date.now();
  try {
    applyState(await Svc.Sync());
  } finally {
    const left = SYNC_MIN_SPIN - (Date.now() - started);
    if (left > 0) await new Promise((r) => window.setTimeout(r, left));
    syncing.value = false;
  }
}

// ---------- helpers ----------
const paymentLabels: AnyObj = {
  cash: "Наличные",
  cashless: "Безнал",
  terminal: "Терминал",
  mixed: "Смешанная",
};
function orderAmountLabel(o: AnyObj): string {
  if (o.payment === "cashless") return "безнал";
  return `${Number(o.priceTotal) || 0} ₽`;
}
const statusLabels: AnyObj = {
  new: "не отправлен",
  assigned: "назначен",
  sent: "отправлен",
  received: "получен",
  viewed: "просмотрен",
  delivered: "доставлен",
  cancelled: "отменён",
};
const roleLabels: AnyObj = {
  admin: "Администратор",
  dispatcher: "Диспетчер",
  courier: "Курьер",
  helper: "Помощник",
};

function uid(prefix: string) {
  return (
    prefix +
    "-" +
    Math.random().toString(36).slice(2, 10) +
    Date.now().toString(36).slice(-4)
  );
}
function normAddr(s: string) {
  return (s || "").toLowerCase().replace(/ё/g, "е").replace(/\s+/g, " ").trim();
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

const nonDeleted = (arr: any[] | undefined) =>
  (arr || []).filter((x: AnyObj) => !x.deleted);

const districts = computed<any[]>(() => nonDeleted(snapshot.value?.districts));
const addresses = computed<any[]>(() => nonDeleted(snapshot.value?.addresses));
const historyOrders = ref<any[]>([]);
const allOrders = computed<any[]>(() => {
  // Удалённые в снимке заказы не должны возвращаться из кэша истории.
  const deletedIds = new Set<string>();
  for (const o of snapshot.value?.orders || []) {
    if (o.deleted) deletedIds.add(o.id);
  }
  const map = new Map<string, AnyObj>();
  for (const h of historyOrders.value) {
    if (!deletedIds.has(h.id)) map.set(h.id, h);
  }
  for (const o of nonDeleted(snapshot.value?.orders)) map.set(o.id, o);
  return [...map.values()];
});

let historyRequested = false;
function applyHistory(raw: string) {
  try {
    const res = JSON.parse(raw);
    if (res && res.ok && Array.isArray(res.orders))
      historyOrders.value = res.orders;
  } catch (e) {
    console.error("bad history", e);
  }
}
async function ensureHistory() {
  if (historyRequested || !appState.value.hasToken) return;
  historyRequested = true;
  try {
    applyHistory(await Svc.History());
    const fresh = await Svc.RefreshHistory();
    applyHistory(fresh);
  } catch (e) {
    historyRequested = false;
  }
}
const users = computed<any[]>(() => snapshot.value?.users || []);
const couriers = computed<any[]>(() =>
  users.value.filter(
    (u: AnyObj) =>
      u.status === "approved" && (u.roles || []).includes("courier"),
  ),
);
const pumps = computed<any[]>(() => nonDeleted(snapshot.value?.pumps));

function districtName(id: string) {
  return districts.value.find((d: AnyObj) => d.id === id)?.name || "";
}
function districtIdByName(name: string) {
  return districts.value.find((d: AnyObj) => d.name === name)?.id || "";
}
// Район заказа: из самого заказа, иначе из привязанного адреса.
function orderDistrict(o: AnyObj | null | undefined): string {
  if (!o) return "";
  const d = String(o.district || "").trim();
  if (d) return d;
  const addr = addresses.value.find(
    (a: AnyObj) =>
      (!!o.addressId && a.id === o.addressId) ||
      normAddr(a.canonical) === normAddr(o.addressText || ""),
  );
  return addr ? districtName(addr.districtId) : "";
}

function tariffs(): any[] {
  try {
    const t = JSON.parse(snapshot.value?.settings?.tariffs || "null");
    if (Array.isArray(t) && t.length) return t;
  } catch (e) {
    /* ignore */
  }
  return [
    { min: 1, max: 1, price: 300 },
    { min: 2, max: 2, price: 275 },
    { min: 3, max: 0, price: 250 },
  ];
}
function tariffPerBottle(qty: number): number | null {
  if (qty <= 0) return null;
  for (const t of tariffs()) {
    const mx = t.max ? t.max : 1e9;
    if (qty >= t.min && qty <= mx) return Number(t.price);
  }
  return null;
}
function depositAmount() {
  return Number(snapshot.value?.settings?.deposit || 600);
}
function pumpAmount() {
  return Number(snapshot.value?.settings?.pump_price || 0);
}

const ymdDate = (d: Date) =>
  d.getFullYear() +
  "-" +
  String(d.getMonth() + 1).padStart(2, "0") +
  "-" +
  String(d.getDate()).padStart(2, "0");
const todayStr = () => ymdDate(new Date());
// Ручные нерабочие дни (праздники) из настроек: JSON-массив дат YYYY-MM-DD.
const holidays = computed<string[]>(() => {
  let arr: any = [];
  try {
    const raw = snapshot.value?.settings?.holidays;
    const parsed = typeof raw === "string" ? JSON.parse(raw) : raw;
    if (Array.isArray(parsed)) arr = parsed;
  } catch (e) {
    /* ignore */
  }
  const list = arr
    .map((s: any) => String(s || "").trim())
    .filter((s: string) => /^\d{4}-\d{2}-\d{2}$/.test(s));
  return Array.from(new Set<string>(list)).sort();
});
// Воскресенье и ручные нерабочие дни — выходные.
const isNonWorkingDate = (s: string): boolean => {
  const p = String(s || "").split("-");
  if (p.length !== 3) return false;
  const d = new Date(Number(p[0]), Number(p[1]) - 1, Number(p[2]));
  if (isNaN(d.getTime())) return false;
  if (d.getDay() === 0) return true;
  return holidays.value.includes(`${p[0]}-${p[1]}-${p[2]}`);
};
// Ближайший рабочий день (не воскресенье и не праздник).
const workdayDate = (s: string): string => {
  const p = String(s || "").split("-");
  if (p.length !== 3) return s;
  const d = new Date(Number(p[0]), Number(p[1]) - 1, Number(p[2]));
  if (isNaN(d.getTime())) return s;
  let moved = false;
  for (let i = 0; i < 366; i++) {
    if (!isNonWorkingDate(ymdDate(d))) break;
    d.setDate(d.getDate() + 1);
    moved = true;
  }
  return moved ? ymdDate(d) : s;
};
const todayDate = computed(() => workdayDate(todayStr()));
const activeDate = ref(todayDate.value);
// Начало полосы дат: сегодня по умолчанию либо дата, выбранная в календаре.
const stripBaseDate = ref(todayDate.value);
const STRIP_FORWARD_DAYS = 10;
const dateTabs = computed<string[]>(() => {
  const set = new Set<string>();
  const p = stripBaseDate.value.split("-").map(Number);
  const base = new Date(p[0], p[1] - 1, p[2]);
  for (let i = 0; i <= STRIP_FORWARD_DAYS; i++) {
    const d = new Date(base.getFullYear(), base.getMonth(), base.getDate() + i);
    const ds = ymdDate(d);
    if (d.getDay() === 0 || holidays.value.includes(ds)) continue;
    set.add(ds);
  }
  set.add(workdayDate(activeDate.value));
  return [...set].sort();
});
function onStripDateChange(e: Event) {
  const v = (e.target as HTMLInputElement).value;
  if (!v) return;
  const wd = workdayDate(v);
  stripBaseDate.value = wd;
  activeDate.value = wd;
  cashDate.value = wd;
}
watch(activeDate, (d) => {
  if (!d) return;
  const p = stripBaseDate.value.split("-").map(Number);
  const base = new Date(p[0], p[1] - 1, p[2]);
  const end = new Date(
    base.getFullYear(),
    base.getMonth(),
    base.getDate() + STRIP_FORWARD_DAYS,
  );
  const cur = new Date(d + "T00:00:00");
  if (cur < base || cur > end) stripBaseDate.value = workdayDate(d);
});
function shortDate(s: string) {
  const p = s.split("-");
  return p.length === 3 ? `${p[2]}.${p[1]}.${p[0].slice(2)}` : s;
}

const dayOrders = computed<any[]>(() =>
  allOrders.value.filter(
    (o: AnyObj) =>
      o.deliveryDate === activeDate.value && o.status !== "cancelled",
  ),
);
const sortBySeq = (a: AnyObj, b: AnyObj) =>
  (a.routeSeq || 9999) - (b.routeSeq || 9999) ||
  (a.createdAt || 0) - (b.createdAt || 0);
const boardSearch = ref("");
const paymentShort: AnyObj = {
  cash: "нал",
  cashless: "безнал",
  terminal: "терм",
  mixed: "смеш",
};
function matchesBoard(o: AnyObj): boolean {
  const q = normAddr(boardSearch.value);
  if (!q) return true;
  const hay = [o.addressText, o.phone, o.district, o.note]
    .map(normAddr)
    .join(" ");
  return hay.includes(q);
}
const poolOrders = computed<any[]>(() =>
  dayOrders.value
    .filter(
      (o: AnyObj) =>
        !o.courierId &&
        (o.status === "new" ||
          o.status === "assigned" ||
          o.status === "delivered") &&
        matchesBoard(o),
    )
    .slice()
    .sort((a: AnyObj, b: AnyObj) => {
      // Сначала активные (новые/назначенные), затем доставленные без курьера.
      const ag = a.status === "delivered" ? 1 : 0;
      const bg = b.status === "delivered" ? 1 : 0;
      if (ag !== bg) return ag - bg;
      const ar = a.routeSeq || 0;
      const br = b.routeSeq || 0;
      if (ar && br && ar !== br) return ar - br;
      if (ar && !br) return -1;
      if (!ar && br) return 1;
      return (a.createdAt || 0) - (b.createdAt || 0);
    }),
);
function colOrders(courierId: string) {
  return dayOrders.value
    .filter((o: AnyObj) => o.courierId === courierId && matchesBoard(o))
    .slice()
    .sort(sortBySeq);
}
type ColStats = {
  count: number;
  bottles: number;
  sum: number;
  delivered: number;
};
function colStats(list: AnyObj[]): ColStats {
  let bottles = 0;
  let sum = 0;
  let delivered = 0;
  for (const o of list) {
    bottles += Number(o.bottles) || 0;
    sum += Number(o.priceTotal) || 0;
    if (o.status === "delivered") delivered++;
  }
  return { count: list.length, bottles, sum, delivered };
}
const poolStats = computed(() => colStats(poolOrders.value));
const courierStats = computed<Record<string, ColStats>>(() => {
  const out: Record<string, ColStats> = {};
  for (const c of boardCouriers.value) out[c.id] = colStats(colOrders(c.id));
  return out;
});
// ---------- сортировка по районам ----------
function districtSortKey(o: AnyObj): string {
  return orderDistrict(o).trim().toLowerCase();
}
function sortOrdersByDistrict(list: AnyObj[]): AnyObj[] {
  return list.slice().sort((a: AnyObj, b: AnyObj) => {
    const da = districtSortKey(a);
    const db = districtSortKey(b);
    if (da && !db) return -1;
    if (!da && db) return 1;
    const d = da.localeCompare(db, "ru");
    if (d !== 0) return d;
    return String(a.addressText || "").localeCompare(
      String(b.addressText || ""),
      "ru",
    );
  });
}
function districtSortItems(courierId: string | null): {
  entity: string;
  data: AnyObj;
}[] {
  let list: AnyObj[];
  if (courierId) {
    list = dayOrders.value.filter(
      (o: AnyObj) => o.courierId === courierId && o.status !== "cancelled",
    );
  } else {
    list = dayOrders.value.filter(
      (o: AnyObj) =>
        !o.courierId &&
        (o.status === "new" ||
          o.status === "assigned" ||
          o.status === "delivered"),
    );
  }
  if (!list.length) return [];
  const sorted = courierId
    ? sortOrdersByDistrict(list)
    : sortOrdersByDistrict(
        list.slice().sort((a: AnyObj, b: AnyObj) => {
          const ag = a.status === "delivered" ? 1 : 0;
          const bg = b.status === "delivered" ? 1 : 0;
          return ag - bg;
        }),
      );
  const base = Date.now();
  return sorted.map((o: AnyObj, i: number) => ({
    entity: "order",
    data: { ...o, routeSeq: i + 1, updatedAt: base + i },
  }));
}
async function sortColumnByDistrict(courierId: string | null) {
  const items = districtSortItems(courierId);
  if (!items.length) {
    showToast("Нет заказов для сортировки");
    return;
  }
  await mutateBatch(items);
  const name = courierId
    ? couriers.value.find((c: AnyObj) => c.id === courierId)?.name || ""
    : "Адреса";
  showToast(`Столбик «${name}» упорядочен по районам`);
}
async function sortBoardByDistrict() {
  const items: { entity: string; data: AnyObj }[] = [];
  for (const c of boardCouriers.value) {
    items.push(...districtSortItems(c.id));
  }
  items.push(...districtSortItems(null));
  if (!items.length) {
    showToast("Нет заказов для сортировки");
    return;
  }
  await mutateBatch(items);
  showToast("Столбики упорядочены по районам");
}
const courierInKanban = (c: AnyObj | null | undefined): boolean =>
  !!c && c.permissions?.kanban !== false;
const boardVisibleCount = computed(() => {
  let n = poolOrders.value.length;
  for (const c of couriers.value) {
    if (courierInKanban(c)) n += colOrders(c.id).length;
  }
  return n;
});
// В канбане показываем только отмеченных курьеров (permissions.kanban !== false).
const boardCouriers = computed<any[]>(() =>
  couriers.value.filter((c: AnyObj) => courierInKanban(c)),
);
// Без перетаскивания не показываем пустые колонки курьеров.
const shownBoardCouriers = computed<any[]>(() =>
  boardCouriers.value.filter(
    (c: AnyObj) => !!dragId.value || colOrders(c.id).length > 0,
  ),
);
function colPending(courierId: string) {
  return colOrders(courierId).filter((o: AnyObj) => o.status === "assigned")
    .length;
}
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
  parseBatchLimitMap(snapshot.value?.settings?.send_batch_size),
);
function courierBatchLimit(courierId: string): number {
  return courierBatchLimits.value[courierId] || 0;
}
async function setCourierBatchLimit(courierId: string, value: number) {
  const n = Number.isFinite(value) && value > 0 ? Math.round(value) : 0;
  if (n === courierBatchLimit(courierId)) return;
  const next = { ...courierBatchLimits.value };
  if (n > 0) next[courierId] = n;
  else delete next[courierId];
  const name =
    couriers.value.find((c: AnyObj) => c.id === courierId)?.name || "Курьер";
  await mutate("setting", {
    key: "send_batch_size",
    value: Object.keys(next).length ? JSON.stringify(next) : "",
  });
  showToast(
    n > 0
      ? `${name}: показывается по ${n} заказов`
      : `${name}: видит все отправленные заказы`,
  );
}
const batchLimitCourier = ref<AnyObj | null>(null);
const batchLimitInput = ref<number | "">("");
const batchLimitSaving = ref(false);
function openBatchLimitModal(c: AnyObj) {
  const cur = courierBatchLimit(c.id);
  batchLimitSaving.value = false;
  batchLimitCourier.value = c;
  batchLimitInput.value = cur > 0 ? cur : "";
}
async function saveBatchLimitModal() {
  const c = batchLimitCourier.value;
  if (!c || batchLimitSaving.value) return;
  batchLimitSaving.value = true;
  const started = Date.now();
  try {
    const n = Number(batchLimitInput.value) || 0;
    await setCourierBatchLimit(c.id, n);
    const left = 450 - (Date.now() - started);
    if (left > 0) await new Promise((r) => setTimeout(r, left));
    batchLimitCourier.value = null;
    batchLimitInput.value = "";
  } finally {
    batchLimitSaving.value = false;
  }
}
function colActive(courierId: string) {
  return colOrders(courierId).filter((o: AnyObj) =>
    ["sent", "received", "viewed"].includes(o.status),
  ).length;
}
function dateCount(d: string) {
  return allOrders.value.filter(
    (o: AnyObj) =>
      o.deliveryDate === d &&
      o.status !== "cancelled" &&
      o.status !== "delivered",
  ).length;
}

// ---------- optimistic mutations ----------
function applyOptimistic(entity: string, data: AnyObj) {
  const snap = snapshot.value;
  if (!snap) return;
  const upsert = (arrName: string, item: AnyObj) => {
    if (!Array.isArray(snap[arrName])) snap[arrName] = [];
    const arr = snap[arrName];
    const idx = arr.findIndex((x: AnyObj) => x.id === item.id);
    if (idx >= 0) arr[idx] = { ...arr[idx], ...item };
    else arr.push(item);
  };
  if (entity === "order") upsert("orders", data);
  else if (entity === "address") upsert("addresses", data);
  else if (entity === "address_merge") {
    const arr = snap.addresses || [];
    const from = arr.find((x: AnyObj) => x.id === data.fromId);
    const to = arr.find((x: AnyObj) => x.id === data.toId);
    if (from && to) {
      const nk = (s: any) =>
        String(s || "")
          .toLowerCase()
          .replace(/ё/g, "е")
          .replace(/\s+/g, " ")
          .trim();
      const seen = new Set<string>([nk(to.canonical)]);
      const merged = [
        ...(to.aliases || []),
        from.canonical,
        ...(from.aliases || []),
      ];
      to.aliases = merged.filter((s: string) => {
        const k = nk(s);
        if (!k || seen.has(k)) return false;
        seen.add(k);
        return true;
      });
      to.phones = [...new Set([...(to.phones || []), ...(from.phones || [])])];
      from.deleted = true;
      for (const o of snap.orders || []) {
        if (o.addressId === from.id) {
          o.addressId = to.id;
          o.addressText = to.canonical;
        }
      }
    }
  } else if (entity === "district") upsert("districts", data);
  else if (entity === "pump") upsert("pumps", data);
  else if (entity === "expense") upsert("expenses", data);
  else if (entity === "deduction") upsert("deductions", data);
  else if (entity === "setting") {
    if (!snap.settings) snap.settings = {};
    snap.settings[data.key] = data.value;
  } else if (entity === "user" || entity === "user_create") {
    if (!Array.isArray(snap.users)) snap.users = [];
    const idx = snap.users.findIndex((x: AnyObj) => x.id === data.id);
    if (idx >= 0) snap.users[idx] = { ...snap.users[idx], ...data };
    else snap.users.push({ status: "approved", ...data });
  }
}

async function mutate(entity: string, data: AnyObj): Promise<void> {
  data.updatedAt = Date.now();
  applyOptimistic(entity, data);
  mutationEpoch++;
  mutationInFlight++;
  try {
    const res = await Svc.Mutate(entity, JSON.stringify(data));
    mutationEpoch++;
    mutationInFlight--;
    applyState(res);
  } catch (e) {
    mutationInFlight--;
    throw e;
  }
}

// Пакет изменений: применяем локально сразу, на сервер уходит одной
// транзакцией и одной синхронизацией — без промежуточных перерисовок.
async function mutateBatch(
  items: { entity: string; data: AnyObj }[],
): Promise<void> {
  const prepared: AnyObj[] = [];
  for (const it of items) {
    it.data.updatedAt = Number(it.data.updatedAt) || Date.now();
    applyOptimistic(it.entity, it.data);
    prepared.push({ entity: it.entity, data: it.data });
  }
  mutationEpoch++;
  mutationInFlight++;
  try {
    const res = await Svc.MutateBatch(JSON.stringify(prepared));
    mutationEpoch++;
    mutationInFlight--;
    applyState(res);
  } catch (e) {
    mutationInFlight--;
    throw e;
  }
}

// ---------- kanban dnd & multi-select ----------
const selectedOrderIds = ref<string[]>([]);
const lastSelectedId = ref<string | null>(null);
const selectedCount = computed(() => selectedOrderIds.value.length);
const selectedCanDeliverCount = computed(
  () =>
    selectedOrderIds.value.filter((id) => {
      const o = allOrders.value.find((x: AnyObj) => x.id === id);
      return !!o && o.status !== "delivered" && o.status !== "cancelled";
    }).length,
);
const selectedDeliveredCount = computed(
  () =>
    selectedOrderIds.value.filter((id) => {
      const o = allOrders.value.find((x: AnyObj) => x.id === id);
      return !!o && o.status === "delivered";
    }).length,
);
const isSelectable = (o: AnyObj | undefined | null): boolean =>
  !!o && o.status !== "delivered" && o.status !== "cancelled";
// Перетаскивать можно все видимые заказы, кроме отменённых (включая доставленные).
const isMovable = (o: AnyObj | undefined | null): boolean =>
  !!o && o.status !== "cancelled";
function toggleSelect(id: string) {
  const i = selectedOrderIds.value.indexOf(id);
  if (i >= 0) selectedOrderIds.value.splice(i, 1);
  else selectedOrderIds.value.push(id);
  lastSelectedId.value = id;
}
// Видимый список столбика (для Shift-выбора диапазона и групповых команд).
function columnListFor(o: AnyObj): AnyObj[] {
  return o.courierId ? colOrders(o.courierId) : poolOrders.value;
}
// Клик: Ctrl/Cmd — переключить выбор, Shift — диапазон от последней выбранной,
// при активном выборе обычный клик тоже переключает, иначе открывает заказ.
function onCardClick(e: MouseEvent, o: AnyObj) {
  if (!isMovable(o)) {
    if (!selectedOrderIds.value.length) openOrder(o);
    return;
  }
  if (e.shiftKey && lastSelectedId.value) {
    const list = columnListFor(o)
      .filter((x: AnyObj) => isMovable(x))
      .map((x: AnyObj) => x.id);
    const a = list.indexOf(lastSelectedId.value);
    const b = list.indexOf(o.id);
    if (a >= 0 && b >= 0) {
      const [lo, hi] = a <= b ? [a, b] : [b, a];
      const set = new Set(selectedOrderIds.value);
      list.slice(lo, hi + 1).forEach((id: string) => set.add(id));
      selectedOrderIds.value = Array.from(set);
      return;
    }
  }
  if (e.ctrlKey || e.metaKey) {
    toggleSelect(o.id);
    return;
  }
  if (selectedOrderIds.value.length > 0) {
    toggleSelect(o.id);
    return;
  }
  lastSelectedId.value = o.id;
  openOrder(o);
}
function selectAllVisible() {
  const ids: string[] = [];
  poolOrders.value.forEach((o: AnyObj) => {
    if (isMovable(o)) ids.push(o.id);
  });
  for (const c of boardCouriers.value) {
    colOrders(c.id).forEach((o: AnyObj) => {
      if (isMovable(o)) ids.push(o.id);
    });
  }
  selectedOrderIds.value = Array.from(new Set(ids));
  showToast(`Выбрано заказов: ${selectedOrderIds.value.length}`);
}
function selectColumn(o: AnyObj) {
  const ids = columnListFor(o)
    .filter((x: AnyObj) => isMovable(x))
    .map((x: AnyObj) => x.id);
  selectedOrderIds.value = ids;
  showToast(`Выбрано в столбике: ${ids.length}`);
}
function clearSelection() {
  selectedOrderIds.value = [];
  lastSelectedId.value = null;
}
// ---------- выделение по району (весь день, по всем столбикам) ----------
const districtPickerOpen = ref(false);
const districtGroups = computed(() => {
  const map = new Map<string, { name: string; ids: string[] }>();
  const add = (o: AnyObj) => {
    if (!isMovable(o)) return;
    const name = orderDistrict(o).trim() || "Без района";
    const key = name.toLowerCase();
    if (!map.has(key)) map.set(key, { name, ids: [] });
    map.get(key)!.ids.push(o.id);
  };
  poolOrders.value.forEach(add);
  for (const c of boardCouriers.value) colOrders(c.id).forEach(add);
  return Array.from(map.values())
    .map((g) => ({ name: g.name, ids: g.ids, count: g.ids.length }))
    .sort((a, b) => {
      if (a.name === "Без района") return 1;
      if (b.name === "Без района") return -1;
      return a.name.localeCompare(b.name, "ru");
    });
});
function openDistrictPicker() {
  if (!districtGroups.value.length) {
    showToast("На этот день нет заказов");
    return;
  }
  districtPickerOpen.value = true;
}
function selectByDistrictName(name: string) {
  const key = name.trim().toLowerCase();
  const ids = districtGroups.value
    .filter((g) => g.name.toLowerCase() === key)
    .flatMap((g) => g.ids);
  selectedOrderIds.value = ids;
  districtPickerOpen.value = false;
  showToast(`Выделено по району «${name}»: ${ids.length}`);
}
watch(activeDate, () => {
  clearSelection();
  districtPickerOpen.value = false;
});

const dragId = ref<string | null>(null);
const overCol = ref<string | null>(null);
const overCardId = ref<string | null>(null);
const dragAddress = computed(() => {
  if (!dragId.value) return "";
  return (
    allOrders.value.find((x: AnyObj) => x.id === dragId.value)?.addressText ||
    ""
  );
});
// Если тянем карточку из выделенных — перетаскивается вся группа.
const dragIds = computed<string[]>(() => {
  if (!dragId.value) return [];
  const movable = (id: string) =>
    isMovable(allOrders.value.find((x: AnyObj) => x.id === id));
  if (
    selectedOrderIds.value.includes(dragId.value) &&
    selectedOrderIds.value.length > 1
  ) {
    const list = selectedOrderIds.value.filter(movable);
    return list.length ? list : [dragId.value];
  }
  return [dragId.value];
});
const dragCount = computed(() => dragIds.value.length);
const dragDropTarget = ref<string | null>(null);
const dragSourceCol = computed<string>(() => {
  if (!dragId.value) return "";
  const o = allOrders.value.find((x: AnyObj) => x.id === dragId.value);
  if (!o) return "";
  return o.courierId || "pool";
});
const dragOrders = computed<AnyObj[]>(() =>
  dragIds.value
    .map((id) => allOrders.value.find((o: AnyObj) => o.id === id))
    .filter((o): o is AnyObj => !!o && isMovable(o)),
);
const dragTargetCouriers = computed(() =>
  boardCouriers.value.filter((c: AnyObj) =>
    dragOrders.value.some((o: AnyObj) => o.courierId !== c.id),
  ),
);
const dragCanPool = computed(() =>
  dragOrders.value.some((o: AnyObj) => !!o.courierId),
);
const dragTargetOptions = computed<
  { key: string; name: string; initial: string; pool: boolean }[]
>(() => {
  const opts = dragTargetCouriers.value.map((c: AnyObj) => ({
    key: c.id,
    name: c.name,
    initial: String(c.name || "").slice(0, 1),
    pool: false,
  }));
  if (dragCanPool.value)
    opts.push({ key: "pool", name: "Не назначен", initial: "—", pool: true });
  return opts;
});
function setDragDropTarget(colKey: string) {
  dragDropTarget.value = colKey;
}
function clearDragDropTarget(colKey: string) {
  if (dragDropTarget.value === colKey) dragDropTarget.value = null;
}
async function onDropOnTransferTarget(colKey: string) {
  const ids = dragIds.value.slice();
  dragDropTarget.value = null;
  clearDrag();
  if (!ids.length) return;
  await moveOrdersTo(ids, colKey);
  showToast(
    ids.length > 1
      ? `Передано заказов: ${ids.length} — ${transferTargetLabel(colKey)}`
      : `Заказ передан ${transferTargetLabel(colKey)}`,
  );
}
const boardEl = ref<HTMLElement | null>(null);
let dragPointerX: number | null = null;
let dragAutoScrollRaf = 0;
// Автопрокрутка канбана при перетаскивании к левому/правому краю рабочей области.
function stopDragAutoScroll() {
  if (dragAutoScrollRaf) cancelAnimationFrame(dragAutoScrollRaf);
  dragAutoScrollRaf = 0;
  dragPointerX = null;
}
function dragAutoScrollStep() {
  dragAutoScrollRaf = 0;
  if (!dragId.value) return;
  const board = boardEl.value;
  const x = dragPointerX;
  if (board && x != null && !dragDropTarget.value) {
    const rect = board.getBoundingClientRect();
    const edge = 90;
    let dx = 0;
    if (x < rect.left + edge) dx = -Math.ceil((rect.left + edge - x) / 6);
    else if (x > rect.right - edge)
      dx = Math.ceil((x - (rect.right - edge)) / 6);
    if (dx) {
      dx = Math.max(-18, Math.min(18, dx));
      board.scrollLeft += dx;
    }
  }
  dragAutoScrollRaf = requestAnimationFrame(dragAutoScrollStep);
}
function onDragPointer(e: DragEvent) {
  if (dragId.value) dragPointerX = e.clientX;
}
function startDragAutoScroll() {
  stopDragAutoScroll();
  dragAutoScrollRaf = requestAnimationFrame(dragAutoScrollStep);
}
function clearDrag() {
  dragId.value = null;
  overCol.value = null;
  overCardId.value = null;
  dragDropTarget.value = null;
  stopDragAutoScroll();
}
function onDragStart(e: DragEvent, id: string) {
  const o = allOrders.value.find((x: AnyObj) => x.id === id);
  if (!o || !isMovable(o)) {
    e.preventDefault();
    clearDrag();
    return;
  }
  dragId.value = id;
  overCol.value = null;
  overCardId.value = null;
  const ids = dragIds.value;
  e.dataTransfer?.setData("text/plain", ids.join(","));
  if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
  startDragAutoScroll();
}
function onDragEnd() {
  clearDrag();
}
function onColDragOver(colKey: string) {
  overCol.value = colKey;
  overCardId.value = null;
}
// Позиция вставки считается по координатам курсора внутри .cards:
// над серединой карточки — вставить перед ней, ниже середины — перед следующей,
// ниже последней — в конец. Скелет не ловит мышь (pointer-events:none), а если
// курсор в промежутке/на скелете — позиция не меняется (без дёрганья).
function onCardsDragOver(e: DragEvent, colKey: string) {
  if (!dragId.value) return;
  overCol.value = colKey;
  const box = e.currentTarget as HTMLElement;
  const moving = dragIds.value;
  const els = Array.from(
    box.querySelectorAll<HTMLElement>("[data-card-id]"),
  ).filter((el) => !moving.includes(el.dataset.cardId || ""));
  if (!els.length) {
    overCardId.value = null;
    return;
  }
  const y = e.clientY;
  let beforeId: string | null = null;
  let overAny = false;
  for (const el of els) {
    const r = el.getBoundingClientRect();
    if (y >= r.top && y <= r.bottom) {
      overAny = true;
      beforeId =
        y < r.top + r.height / 2
          ? el.dataset.cardId || null
          : els[els.indexOf(el) + 1]?.dataset.cardId || null;
      break;
    }
  }
  if (overAny) {
    overCardId.value = beforeId;
    return;
  }
  const lastRect = els[els.length - 1].getBoundingClientRect();
  const firstRect = els[0].getBoundingClientRect();
  if (y > lastRect.bottom) overCardId.value = null;
  else if (y < firstRect.top) overCardId.value = els[0].dataset.cardId || null;
  // иначе курсор в промежутке/на скелете — оставляем как есть
}

// Диспетчер отмечает заказ доставленным.
async function markDelivered(o: AnyObj) {
  if (o.status === "delivered") return;
  const data = {
    ...o,
    status: "delivered",
    deliveredAt: Date.now(),
  };
  await mutate("order", data);
  await releaseNextBatches([data]);
  showToast(`Заказ «${o.addressText}» отмечен доставленным`);
}
async function markSelectedDelivered() {
  const ids = selectedOrderIds.value.slice();
  const orders = ids
    .map((id) => allOrders.value.find((x: AnyObj) => x.id === id))
    .filter(
      (o) => !!o && o.status !== "delivered" && o.status !== "cancelled",
    ) as AnyObj[];
  if (!orders.length) return;
  const base = Date.now();
  selectedOrderIds.value = [];
  const deliveredData = orders.map((o, i) => ({
    ...o,
    status: "delivered",
    deliveredAt: base + i,
    updatedAt: base + i,
  }));
  await mutateBatch(deliveredData.map((data) => ({ entity: "order", data })));
  await releaseNextBatches(deliveredData);
  showToast(`Отмечено доставленными: ${orders.length}`);
}
// Все отправленные заказы загружаются курьеру сразу; на экране они
// показываются партиями (см. courierOrders в MobileApp).
async function releaseNextBatches(_delivered: AnyObj[]) {
  return;
}
async function returnSelectedToWork() {
  const ids = selectedOrderIds.value.slice();
  const orders = ids
    .map((id) => allOrders.value.find((x: AnyObj) => x.id === id))
    .filter((o) => !!o && o.status === "delivered") as AnyObj[];
  if (!orders.length) return;
  const base = Date.now();
  selectedOrderIds.value = [];
  await mutateBatch(
    orders.map((o, i) => ({
      entity: "order",
      data: {
        ...o,
        status: o.courierId ? "sent" : "new",
        deliveredAt: 0,
        updatedAt: base + i,
      },
    })),
  );
  showToast(`Возвращено в неотвезённые: ${orders.length}`);
}
async function markCurrentDelivered() {
  if (!orderForm.id || orderForm.status === "delivered") return;
  const data: AnyObj = {
    ...orderForm,
    status: "delivered",
    deliveredAt: Date.now(),
  };
  orderModal.value = false;
  await mutate("order", data);
  await releaseNextBatches([data]);
  showToast(`Заказ «${data.addressText}» отмечен доставленным`);
}

// Вернуть отвезённый заказ в работу (ошибочно отмечен «доставлено»).
async function returnToWork(o: AnyObj) {
  if (
    !(await uiConfirm(`Вернуть заказ «${o.addressText}» в неотвезённые?`, {
      title: "Вернуть в неотвезённые?",
      confirmLabel: "Вернуть",
      danger: false,
    }))
  )
    return;
  const data = {
    ...o,
    status: o.courierId ? "sent" : "new",
    deliveredAt: 0,
  };
  await mutate("order", data);
  showToast(`Заказ «${o.addressText}» возвращён в неотвезённые`);
}
async function returnCurrentToWork() {
  if (!orderForm.id) return;
  const data: AnyObj = {
    ...orderForm,
    status: orderForm.courierId ? "sent" : "new",
    deliveredAt: 0,
  };
  orderModal.value = false;
  await mutate("order", data);
  showToast(`Заказ «${data.addressText}» возвращён в неотвезённые`);
}

// Переместить набор заказов в столбик курьера (в конец) или в «Адреса».
async function moveOrdersTo(ids: string[], colKey: string) {
  const orders = ids
    .map((id) => allOrders.value.find((x: AnyObj) => x.id === id))
    .filter((o) => isMovable(o)) as AnyObj[];
  if (!orders.length) return;
  if (
    colKey !== "pool" &&
    !boardCouriers.value.some((c: AnyObj) => c.id === colKey)
  ) {
    const hidden = couriers.value.find((c: AnyObj) => c.id === colKey);
    showToast(
      hidden
        ? `Курьер «${hidden.name}» скрыт из канбана — назначение недоступно`
        : "Курьер недоступен",
    );
    return;
  }
  const base = Date.now();
  const items: { entity: string; data: AnyObj }[] = [];
  if (colKey === "pool") {
    orders.forEach((o, i) =>
      items.push({
        entity: "order",
        data: {
          ...o,
          courierId: "",
          status: o.status === "delivered" ? "delivered" : "new",
          routeSeq: 0,
          updatedAt: base + i,
        },
      }),
    );
  } else {
    const existing = colOrders(colKey).filter(
      (x: AnyObj) => !ids.includes(x.id),
    );
    const maxSeq = existing.reduce(
      (m: number, x: AnyObj) => Math.max(m, x.routeSeq || 0),
      0,
    );
    orders.forEach((o, i) =>
      items.push({
        entity: "order",
        data: {
          ...o,
          courierId: colKey,
          status: o.status === "new" ? "assigned" : o.status,
          routeSeq: maxSeq + i + 1,
          updatedAt: base + i,
        },
      }),
    );
  }
  selectedOrderIds.value = [];
  await mutateBatch(items);
}

function columnOrdersForDrop(colKey: string): AnyObj[] {
  return colKey === "pool" ? poolOrders.value : colOrders(colKey);
}

// Вставка заказов в столбик (в том числе перестановка внутри того же столбика)
// перед карточкой beforeId или в конец. Порядок хранится в routeSeq = 1..N.
async function insertOrdersIntoColumn(
  ids: string[],
  colKey: string,
  beforeId: string | null,
) {
  const isPool = colKey === "pool";
  if (!isPool && !boardCouriers.value.some((c: AnyObj) => c.id === colKey)) {
    const hidden = couriers.value.find((c: AnyObj) => c.id === colKey);
    showToast(
      hidden
        ? `Курьер «${hidden.name}» скрыт из канбана — назначение недоступно`
        : "Курьер недоступен",
    );
    return;
  }
  const orders = ids
    .map((id) => allOrders.value.find((x: AnyObj) => x.id === id))
    .filter((o) => isMovable(o)) as AnyObj[];
  if (!orders.length) return;
  const movingIds = new Set(orders.map((o) => o.id));
  const rest = columnOrdersForDrop(colKey).filter(
    (x: AnyObj) => !movingIds.has(x.id),
  );
  const idx = beforeId ? rest.findIndex((x: AnyObj) => x.id === beforeId) : -1;
  rest.splice(idx >= 0 ? idx : rest.length, 0, ...orders);
  const base = Date.now();
  const items: { entity: string; data: AnyObj }[] = [];
  rest.forEach((x: AnyObj, i: number) => {
    const seq = i + 1;
    if (movingIds.has(x.id)) {
      const sameCol = (x.courierId || "") === (isPool ? "" : colKey);
      const status = isPool
        ? x.status === "delivered"
          ? "delivered"
          : "new"
        : x.status === "new"
          ? "assigned"
          : x.status;
      if (!sameCol || x.status !== status || (x.routeSeq || 0) !== seq) {
        items.push({
          entity: "order",
          data: {
            ...x,
            courierId: isPool ? "" : colKey,
            status,
            routeSeq: seq,
            updatedAt: base + i,
          },
        });
      }
    } else if ((x.routeSeq || 0) !== seq) {
      items.push({
        entity: "order",
        data: { ...x, routeSeq: seq, updatedAt: base + i },
      });
    }
  });
  if (items.length) {
    selectedOrderIds.value = [];
    await mutateBatch(items);
  }
}

async function onDropCol(colKey: string) {
  const id = dragId.value;
  const ids = dragIds.value.slice();
  const beforeId = overCardId.value;
  clearDrag();
  if (!id) return;
  await insertOrdersIntoColumn(ids, colKey, beforeId);
}

// Перетаскивание карточки на другую карточку: вставка перед ней (порядок
// объезда) или перенос в другой столбик с постановкой на это место.
async function onDropOnCard(target: AnyObj) {
  const id = dragId.value;
  const ids = dragIds.value.slice();
  const colKey = target.courierId || "pool";
  clearDrag();
  if (!id || id === target.id) return;
  await insertOrdersIntoColumn(ids, colKey, target.id);
}
function sendColumn(courierId: string) {
  const list = colOrders(courierId).filter(
    (o: AnyObj) => o.status === "assigned",
  );
  if (!list.length) return;
  const base = Date.now();
  mutateBatch(
    list.map((o: AnyObj, i: number) => ({
      entity: "order",
      data: { ...o, status: "sent", sentAt: base + i, updatedAt: base + i },
    })),
  );
}

// ---------- контекстное меню карточки (правый клик) ----------
const ctxMenu = ref<{ x: number; y: number; orderId: string } | null>(null);
const ctxOrder = computed<AnyObj | null>(() => {
  if (!ctxMenu.value) return null;
  return (
    allOrders.value.find((o: AnyObj) => o.id === ctxMenu.value!.orderId) || null
  );
});
function openCardMenu(e: MouseEvent, o: AnyObj) {
  if (!isDispatcher.value) return;
  const x = Math.max(8, Math.min(e.clientX, window.innerWidth - 250));
  const y = Math.max(8, Math.min(e.clientY, window.innerHeight - 360));
  ctxMenu.value = { x, y, orderId: o.id };
}
function closeCardMenu() {
  ctxMenu.value = null;
}
// Если правая кнопка нажата на карточке из группы — команды применяются ко всей группе.
function ctxSelectionIds(o: AnyObj): string[] {
  if (
    selectedOrderIds.value.includes(o.id) &&
    selectedOrderIds.value.length > 1
  ) {
    return selectedOrderIds.value.slice();
  }
  return [o.id];
}
function ctxIsMulti(o: AnyObj): boolean {
  return ctxSelectionIds(o).length > 1;
}
function ctxOpen(o: AnyObj) {
  closeCardMenu();
  openOrder(o);
}
function ctxNewOrder(o: AnyObj) {
  closeCardMenu();
  openNewOrder();
  const addr = addresses.value.find(
    (a: AnyObj) =>
      (!!o.addressId && a.id === o.addressId) ||
      normAddr(a.canonical) === normAddr(o.addressText || ""),
  );
  if (addr) {
    chooseAddress(addr);
  } else {
    orderForm.addressId = o.addressId || "";
    orderForm.addressText = o.addressText || "";
    addressSuggest.value = o.addressText || "";
    orderForm.district = o.district || "";
    orderForm.phone = o.phone || "";
    orderForm.isOrg = !!o.isOrg;
    showAddrList.value = false;
  }
}
function ctxMoveTo(o: AnyObj, colKey: string) {
  closeCardMenu();
  void moveOrdersTo(ctxSelectionIds(o), colKey);
}
// ---------- передача заказов другому курьеру без перетаскивания ----------
const transferModal = ref(false);
const transferIds = ref<string[]>([]);
const transferOrders = computed<AnyObj[]>(() =>
  transferIds.value
    .map((id) => allOrders.value.find((o: AnyObj) => o.id === id))
    .filter((o): o is AnyObj => !!o && isMovable(o)),
);
const transferCanToPool = computed(() =>
  transferOrders.value.some((o: AnyObj) => !!o.courierId),
);
const transferTargets = computed(() =>
  boardCouriers.value.filter((c: AnyObj) =>
    transferOrders.value.some((o: AnyObj) => o.courierId !== c.id),
  ),
);
function courierNameById(id: string): string {
  return couriers.value.find((c: AnyObj) => c.id === id)?.name || "";
}
function transferTargetLabel(colKey: string): string {
  return colKey === "pool"
    ? "в «Новые заказы»"
    : `курьеру ${courierNameById(colKey)}`;
}
function openTransfer(o: AnyObj) {
  if (!isDispatcher.value || !isMovable(o)) return;
  transferIds.value = ctxSelectionIds(o);
  transferModal.value = true;
}
function closeTransfer() {
  transferModal.value = false;
  transferIds.value = [];
}
async function confirmTransfer(colKey: string) {
  const ids = transferIds.value.slice();
  const count = transferOrders.value.length;
  if (!count) {
    closeTransfer();
    return;
  }
  closeTransfer();
  await moveOrdersTo(ids, colKey);
  const who = transferTargetLabel(colKey);
  showToast(
    count > 1 ? `Передано заказов: ${count} — ${who}` : `Заказ передан ${who}`,
  );
}
async function sendOrders(ids: string[]) {
  const orders = ids
    .map((id) => allOrders.value.find((x: AnyObj) => x.id === id))
    .filter((o) => !!o && !!o.courierId && o.status === "assigned") as AnyObj[];
  if (!orders.length) return;
  const base = Date.now();
  await mutateBatch(
    orders.map((o, i) => ({
      entity: "order",
      data: { ...o, status: "sent", updatedAt: base + i },
    })),
  );
  showToast(`Отправлено курьерам: ${orders.length}`);
}
function ctxSend(o: AnyObj) {
  closeCardMenu();
  const ids = ctxSelectionIds(o);
  if (ids.length > 1) void sendOrders(ids);
  else void mutate("order", { ...o, status: "sent" });
}
function ctxMoveDay(o: AnyObj) {
  closeCardMenu();
  if (!selectedOrderIds.value.includes(o.id)) {
    selectedOrderIds.value = [o.id];
  }
  openMoveDayModal();
}
function ctxToggleSelect(o: AnyObj) {
  closeCardMenu();
  toggleSelect(o.id);
}
function ctxSelectColumn(o: AnyObj) {
  closeCardMenu();
  selectColumn(o);
}
// Выделить все карточки с тем же районом только в том столбике, где открыто меню.
function ctxSelectDistrict(o: AnyObj) {
  closeCardMenu();
  const dist = orderDistrict(o).trim();
  if (!dist) {
    showToast("У заказа не указан район");
    return;
  }
  const key = dist.toLowerCase();
  const source = o.courierId ? colOrders(o.courierId) : poolOrders.value;
  const ids = source
    .filter(
      (x: AnyObj) =>
        isMovable(x) && orderDistrict(x).trim().toLowerCase() === key,
    )
    .map((x: AnyObj) => x.id);
  selectedOrderIds.value = ids;
  showToast(`Выделено с районом «${dist}»: ${ids.length}`);
}
function ctxSelectDistrictAll(o: AnyObj) {
  closeCardMenu();
  const dist = orderDistrict(o).trim() || "Без района";
  selectByDistrictName(dist);
}
function ctxOpenDistrictPicker() {
  closeCardMenu();
  openDistrictPicker();
}
function ctxSortDistrict(o: AnyObj) {
  closeCardMenu();
  void sortColumnByDistrict(o.courierId || null);
}
function ctxReturn(o: AnyObj) {
  closeCardMenu();
  if (
    selectedOrderIds.value.includes(o.id) &&
    selectedOrderIds.value.length > 1
  ) {
    void returnSelectedToWork();
  } else {
    void returnToWork(o);
  }
}
function ctxDeliver(o: AnyObj) {
  closeCardMenu();
  if (
    selectedOrderIds.value.includes(o.id) &&
    selectedOrderIds.value.length > 1
  ) {
    void markSelectedDelivered();
  } else {
    void markDelivered(o);
  }
}
async function ctxCancel(o: AnyObj) {
  closeCardMenu();
  const ids = ctxSelectionIds(o);
  const orders = ids
    .map((id) => allOrders.value.find((x: AnyObj) => x.id === id))
    .filter((x) => !!x && isSelectable(x)) as AnyObj[];
  if (!orders.length) return;
  const multi = orders.length > 1;
  if (
    !(await uiConfirm(
      multi
        ? `Отменить выбранные заказы (${orders.length})?`
        : `Отменить заказ «${o.addressText}»?`,
      {
        title: multi ? "Отменить заказы" : "Отменить заказ",
        confirmLabel: "Отменить",
      },
    ))
  )
    return;
  if (multi) {
    const base = Date.now();
    selectedOrderIds.value = [];
    await mutateBatch(
      orders.map((x, i) => ({
        entity: "order",
        data: { ...x, status: "cancelled", updatedAt: base + i },
      })),
    );
    showToast(`Отменено заказов: ${orders.length}`);
  } else {
    await mutate("order", { ...o, status: "cancelled" });
    showToast(`Заказ «${o.addressText}» отменён`);
  }
}
function anyModalOpen(): boolean {
  return (
    uiDialog.open ||
    adminGate.open ||
    orderModal.value ||
    routeModal.value ||
    addrModal.value ||
    mergeModal.value ||
    moveDayModal.value ||
    staffModal.value ||
    transferModal.value ||
    districtPickerOpen.value
  );
}
function onGlobalKey(e: KeyboardEvent) {
  if (uiDialog.open) {
    if (e.key === "Escape") {
      e.preventDefault();
      closeUiDialog(!!uiDialog.alertOnly);
    }
    return;
  }
  if (adminGate.open) {
    if (e.key === "Escape") {
      e.preventDefault();
      closeAdminGate(false);
    }
    return;
  }
  if (e.key === "Escape" && ctxMenu.value) closeCardMenu();
  if (e.key === "Escape" && transferModal.value) {
    closeTransfer();
    return;
  }
  if (e.key === "Escape" && districtPickerOpen.value) {
    districtPickerOpen.value = false;
    return;
  }
  if (e.key === "F8" && !e.ctrlKey && !e.altKey && !e.metaKey && !e.shiftKey) {
    if (!appState.value.hasToken || !me.value || !isDispatcher.value) return;
    if (anyModalOpen()) return;
    e.preventDefault();
    if (ctxMenu.value) closeCardMenu();
    openNewOrder();
  }
}

// ---------- перенос заказа на другой день ----------
const toast = ref("");
let toastTimer: number | undefined;
function showToast(msg: string) {
  toast.value = msg;
  if (toastTimer) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (toast.value = ""), 2600);
}

// ---------- своё окно подтверждения/предупреждения ----------
const uiDialog = reactive({
  open: false,
  title: "",
  message: "",
  confirmLabel: "Подтвердить",
  cancelLabel: "Отмена",
  danger: true,
  alertOnly: false,
});
const uiDialogBtn = ref<HTMLButtonElement | null>(null);
let uiDialogResolve: ((ok: boolean) => void) | null = null;
function openUiDialog(
  message: string,
  opts: AnyObj,
  alertOnly: boolean,
): Promise<boolean> {
  if (uiDialogResolve) {
    uiDialogResolve(false);
    uiDialogResolve = null;
  }
  return new Promise((resolve) => {
    uiDialogResolve = resolve;
    uiDialog.open = true;
    uiDialog.title =
      opts.title || (alertOnly ? "Обратите внимание" : "Подтвердите действие");
    uiDialog.message = message;
    uiDialog.confirmLabel =
      opts.confirmLabel || (alertOnly ? "Понятно" : "Подтвердить");
    uiDialog.cancelLabel = opts.cancelLabel || "Отмена";
    uiDialog.danger = opts.danger !== false && !alertOnly;
    uiDialog.alertOnly = alertOnly;
    nextTick(() => uiDialogBtn.value?.focus());
  });
}
function uiConfirm(message: string, opts: AnyObj = {}): Promise<boolean> {
  return openUiDialog(message, opts, false);
}
function uiAlert(message: string, opts: AnyObj = {}): Promise<boolean> {
  return openUiDialog(message, opts, true);
}
function closeUiDialog(ok: boolean) {
  if (!uiDialog.open) return;
  uiDialog.open = false;
  const r = uiDialogResolve;
  uiDialogResolve = null;
  r?.(ok);
}
function fmtDate(s: string) {
  const p = String(s || "").split("-");
  return p.length === 3 ? `${p[2]}.${p[1]}.${p[0].slice(2)}` : s;
}
function addDaysStr(base: string, n: number): string {
  const d = new Date(base + "T00:00:00");
  d.setDate(d.getDate() + n);
  return (
    d.getFullYear() +
    "-" +
    String(d.getMonth() + 1).padStart(2, "0") +
    "-" +
    String(d.getDate()).padStart(2, "0")
  );
}
const tomorrowStr = () => workdayDate(addDaysStr(todayStr(), 1));
const dayAfterStr = () => workdayDate(addDaysStr(todayStr(), 2));

// Переносит набор заказов на выбранную дату (одним пакетом).
async function moveOrdersToDate(ids: string[], date: string): Promise<number> {
  if (!date) return 0;
  date = workdayDate(date);
  const orders = ids
    .map((id) => allOrders.value.find((x: AnyObj) => x.id === id))
    .filter(
      (o) => !!o && o.status !== "cancelled" && o.deliveryDate !== date,
    ) as AnyObj[];
  if (!orders.length) return 0;
  const base = Date.now();
  await mutateBatch(
    orders.map((o, i) => ({
      entity: "order",
      data: { ...o, deliveryDate: date, updatedAt: base + i },
    })),
  );
  return orders.length;
}

const moveDayModal = ref(false);
const moveDayDate = ref(tomorrowStr());
const moveDate = ref(todayDate.value);

function openMoveDayModal() {
  moveDayDate.value = workdayDate(addDaysStr(activeDate.value, 1));
  moveDayModal.value = true;
}
async function confirmMoveDay() {
  const ids = selectedOrderIds.value.slice();
  const date = workdayDate(moveDayDate.value);
  moveDayDate.value = date;
  moveDayModal.value = false;
  const n = await moveOrdersToDate(ids, date);
  if (n > 0) {
    selectedOrderIds.value = [];
    showToast(`Перенесено заказов: ${n} на ${fmtDate(date)}`);
  }
}
async function moveCurrentOrderTo(date: string) {
  if (!orderForm.id || !date) return;
  date = workdayDate(date);
  moveDate.value = date;
  if (date === orderForm.deliveryDate) {
    showToast("Заказ уже на эту дату");
    return;
  }
  const data = { ...orderForm, deliveryDate: date };
  orderModal.value = false;
  await mutate("order", data);
  showToast(`Заказ перенесён на ${fmtDate(date)}`);
}

// Перетаскивание карточек на дату в нижней ленте.
const overDay = ref<string | null>(null);
function onDayTabDragOver(d: string) {
  if (dragId.value) overDay.value = d;
}
function onDayTabDragLeave(d: string) {
  if (overDay.value === d) overDay.value = null;
}
async function onDropOnDay(d: string) {
  overDay.value = null;
  const ids = dragIds.value.slice();
  clearDrag();
  if (!ids.length) return;
  d = workdayDate(d);
  const n = await moveOrdersToDate(ids, d);
  if (n > 0) {
    selectedOrderIds.value = [];
    activeDate.value = d;
    cashDate.value = d;
    showToast(`Перенесено заказов: ${n} на ${fmtDate(d)}`);
  }
}

// ---------- auto route ----------
const routeModal = ref(false);
const routeLoading = ref(false);
const routeError = ref("");
const routeResult = ref<any | null>(null);
const routeForm = reactive<AnyObj>({
  courierId: "",
  start: "",
  end: "",
  load: 50,
  startTime: "09:00",
  city: "",
});

// Сохранённые реальные адреса старта/финиша (склад, гараж и т.п.) — в настройках.
const places = computed<string[]>(() => {
  let arr: any = [];
  try {
    const raw = snapshot.value?.settings?.places;
    const parsed = typeof raw === "string" ? JSON.parse(raw) : raw;
    if (Array.isArray(parsed)) arr = parsed;
  } catch (e) {
    /* ignore */
  }
  const list: string[] = arr
    .map((s: any) => String(s || "").trim())
    .filter((s: string) => !!s);
  return Array.from(new Set<string>(list));
});
const newPlace = ref("");
const showPlaceSuggest = ref(false);
const placeSuggestions = computed<any[]>(() => {
  const q = normAddr(newPlace.value);
  const list = addresses.value;
  if (!q) return list.slice(0, 8);
  return list
    .filter((a: AnyObj) => {
      const hay = [a.canonical, ...(a.aliases || [])].map(normAddr);
      return hay.some((h: string) => h.includes(q));
    })
    .slice(0, 10);
});
function pickPlaceAddress(a: AnyObj) {
  newPlace.value = a.canonical;
  showPlaceSuggest.value = false;
}
function hidePlaceSuggest() {
  window.setTimeout(() => (showPlaceSuggest.value = false), 140);
}
async function savePlaces(list: string[]) {
  await mutate("setting", { key: "places", value: JSON.stringify(list) });
}
async function addPlace() {
  const v = newPlace.value.trim();
  if (!v) return;
  if ((v.match(/[A-Za-zА-Яа-яЁё]/g) || []).length < 2) {
    showToast("Укажите реальный адрес: улица, дом");
    return;
  }
  if (places.value.some((p) => p.toLowerCase() === v.toLowerCase())) {
    newPlace.value = "";
    showPlaceSuggest.value = false;
    showToast("Такой адрес уже есть в списке");
    return;
  }
  await savePlaces([...places.value, v]);
  newPlace.value = "";
  showPlaceSuggest.value = false;
  showToast(`Адрес «${v}» добавлен`);
}
async function removePlace(p: string) {
  const list = places.value.filter((x) => x !== p);
  await savePlaces(list);
  if (routeForm.start === p) routeForm.start = list[0] || "";
  if (routeForm.end === p) routeForm.end = list[0] || "";
  showToast(`Адрес «${p}» удалён`);
}

function pumpName(id: string): string {
  const p = pumps.value.find((x: AnyObj) => x.id === id);
  return p ? p.name : "помпа";
}

// ---------- вкладка «Настройки» ----------
const settingsSaving = ref(false);
const settingsForm = reactive<AnyObj>({
  serverUrl: "",
  city: "",
  deposit: 600,
  pumpPrice: 0,
  serviceMin: 10,
  groupRadius: 100,
  geoapifyKey: "",
  t1: 300,
  t2: 275,
  t3: 250,
  bridgeSendPhone: false,
});
function numOr(v: any, def: number): number {
  const n = Number(v);
  return Number.isFinite(n) && n > 0 ? n : def;
}
function fillSettingsForm() {
  const s = snapshot.value?.settings || {};
  settingsForm.serverUrl = appState.value.serverUrl || "";
  settingsForm.city = s.city || "";
  settingsForm.deposit = numOr(s.deposit, 600);
  settingsForm.pumpPrice = Number(s.pump_price) || 0;
  settingsForm.serviceMin = numOr(s.service_min, 10);
  settingsForm.groupRadius = numOr(s.group_radius, 100);
  settingsForm.geoapifyKey = s.geoapify_key || "";
  settingsForm.t1 = tariffPerBottle(1) ?? 300;
  settingsForm.t2 = tariffPerBottle(2) ?? 275;
  settingsForm.t3 = tariffPerBottle(3) ?? 250;
  settingsForm.bridgeSendPhone = ["1", "true", "yes", "on", "да"].includes(
    String(s.bridge_send_phone || "")
      .trim()
      .toLowerCase(),
  );
}
async function saveSettings() {
  if (settingsSaving.value) return;
  settingsSaving.value = true;
  try {
    const tariffsVal = JSON.stringify([
      { min: 1, max: 1, price: Number(settingsForm.t1) || 0 },
      { min: 2, max: 2, price: Number(settingsForm.t2) || 0 },
      { min: 3, max: 0, price: Number(settingsForm.t3) || 0 },
    ]);
    const pairs: [string, string][] = [
      ["city", String(settingsForm.city || "").trim()],
      ["service_min", String(Number(settingsForm.serviceMin) || 10)],
      ["group_radius", String(Number(settingsForm.groupRadius) || 100)],
      ["geoapify_key", String(settingsForm.geoapifyKey || "").trim()],
      ["tariffs", tariffsVal],
      ["bridge_send_phone", settingsForm.bridgeSendPhone ? "1" : "0"],
    ];
    if (isAdmin.value) {
      const curSettings = snapshot.value?.settings || {};
      const depVal = Number(settingsForm.deposit) || 0;
      const pumpVal = Number(settingsForm.pumpPrice) || 0;
      const curDep = Number(curSettings.deposit ?? 600);
      const curPump = Number(curSettings.pump_price ?? 0);
      if (depVal !== curDep || pumpVal !== curPump) {
        if (!(await ensureAdminUnlocked())) return;
        pairs.push(
          ["deposit", String(depVal)],
          ["pump_price", String(pumpVal)],
        );
      }
    }
    const base = Date.now();
    await mutateBatch(
      pairs.map(([key, value], i) => ({
        entity: "setting",
        data: { key, value, updatedAt: base + i },
      })),
    );
    showToast("Настройки сохранены");
  } finally {
    settingsSaving.value = false;
  }
}
async function applyServerUrl() {
  const url = String(settingsForm.serverUrl || "").trim();
  applyState(await Svc.SetServer(url));
  const res = await Svc.Sync();
  applyState(res);
  showToast("Подключение к базе обновлено");
}
function openSettingsFromRoute() {
  routeModal.value = false;
  tab.value = "settings";
  fillSettingsForm();
}
async function savePlannerOrders(updates: AnyObj[], message?: string) {
  const base = Date.now();
  await mutateBatch(
    updates.map((data, i) => ({
      entity: "order",
      data: { ...data, updatedAt: base + i },
    })),
  );
  showToast(message || "Маршрут применён");
}
function onPlannerDateChange(v: string) {
  activeDate.value = v;
  cashDate.value = v;
}
function openPlannerSettings() {
  tab.value = "settings";
  fillSettingsForm();
}

function openRouteModal(courierId?: string) {
  routeForm.courierId = courierId || boardCouriers.value[0]?.id || "";
  routeForm.city = snapshot.value?.settings?.city || "";
  const ps = places.value;
  if (!ps.includes(routeForm.start)) routeForm.start = ps[0] || "";
  if (!ps.includes(routeForm.end)) routeForm.end = ps[0] || "";
  routeResult.value = null;
  routeError.value = "";
  routeModal.value = true;
}

async function callRoutePlan() {
  routeError.value = "";
  if (!routeForm.start || !routeForm.end) {
    routeError.value =
      "Выберите адреса начала и конца рейса. Если их ещё нет — добавьте реальные адреса склада/гаража в Настройках.";
    return;
  }
  routeLoading.value = true;
  routeResult.value = null;
  try {
    const body = {
      date: activeDate.value,
      courierId: routeForm.courierId,
      start: routeForm.start,
      end: routeForm.end,
      load: Number(routeForm.load) || 0,
      city: routeForm.city,
      startTime: routeForm.startTime,
    };
    const raw = await Svc.RoutePlan(JSON.stringify(body));
    const res = JSON.parse(raw);
    if (!res.ok) {
      routeError.value =
        res.error || res.message || "Не удалось построить маршрут";
      return;
    }
    routeResult.value = res;
  } catch (e) {
    routeError.value = "Ошибка вызова сервера";
  } finally {
    routeLoading.value = false;
  }
}

async function applyRouteOrder() {
  const res = routeResult.value;
  if (!res || !res.rows) return;
  const courierId = routeForm.courierId;
  let seq = 1;
  for (const row of res.rows) {
    if (!row.id || row.status !== "ok") continue;
    const o = allOrders.value.find((x: AnyObj) => x.id === row.id);
    if (!o) continue;
    mutate("order", {
      ...o,
      courierId,
      status: o.status === "new" ? "assigned" : o.status,
      routeSeq: seq,
    });
    seq++;
  }
  routeModal.value = false;
  routeResult.value = null;
}

function fmtDateRu(s: string): string {
  const p = String(s || "").split("-");
  return p.length === 3 ? p[2] + "." + p[1] + "." + p[0] : s;
}
function negMoney(v: any): string {
  const n = Number(v) || 0;
  return n ? "−" + n + " ₽" : "0 ₽";
}
function routeRowNo(r: any, i: any): string {
  return r.status === "ok" ? String(Number(i) + 1) : "—";
}
function remainingBottles(list: any[]): number {
  let sum = 0;
  for (const x of list || []) sum += Number(x.qty) || 0;
  return sum;
}
function fmtDist(m: number) {
  return m >= 1000 ? (m / 1000).toFixed(1) + " км" : Math.round(m) + " м";
}
function fmtDur(s: number) {
  const min = Math.round((s || 0) / 60);
  return min >= 60
    ? Math.floor(min / 60) + " ч " + (min % 60) + " мин"
    : min + " мин";
}

// ---------- order modal ----------
const orderModal = ref(false);

// Кнопки «Количество воды»: число кнопок 1..N подстраивается под ширину строки.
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
const bottleButtons = computed(() =>
  Array.from({ length: bottleButtonCount.value }, (_, i) => i + 1),
);
function connectBottleButtonsObserver() {
  if (!bottleButtonsRow.value) return;
  bottleButtonsObserver?.disconnect();
  bottleButtonsObserver = new ResizeObserver(measureBottleButtons);
  bottleButtonsObserver.observe(bottleButtonsRow.value);
  measureBottleButtons();
}
watch(orderModal, async (open) => {
  if (open) {
    await nextTick();
    connectBottleButtonsObserver();
  } else {
    bottleButtonsObserver?.disconnect();
    bottleButtonsObserver = null;
  }
});
onUnmounted(() => {
  bottleButtonsObserver?.disconnect();
  bottleButtonsObserver = null;
});
const orderForm = reactive<AnyObj>({});
const orderCourierOptions = computed(() => {
  const list = boardCouriers.value.slice();
  const cur = String(orderForm.courierId || "");
  if (cur && !list.some((c: AnyObj) => c.id === cur)) {
    const u = couriers.value.find((c: AnyObj) => c.id === cur);
    if (u) list.push(u);
  }
  return list;
});
const isNewOrder = ref(true);
const addressSuggest = ref("");
const showAddrList = ref(false);

function emptyOrder() {
  return {
    id: "",
    addressId: "",
    addressText: "",
    district: "",
    phone: "",
    payment: "cash",
    paymentDetails: "",
    deliveryDate: activeDate.value,
    kind: "water",
    bottles: 1,
    pumpId: "",
    pumpQty: 0,
    priceTotal: 0,
    pricePerBottle: null,
    isOrg: false,
    note: "",
    deposit: 0,
    depositBottles: 0,
    courierId: "",
    status: "new",
  };
}

async function openNewOrder() {
  isNewOrder.value = true;
  newDistrictMode.value = false;
  newDistrictName.value = "";
  Object.keys(orderForm).forEach((k) => delete orderForm[k]);
  Object.assign(orderForm, emptyOrder());
  orderForm.priceTotal = tariffPerBottle(1) || 300;
  autoFillBaseline = JSON.parse(JSON.stringify(orderForm));
  addressSuggest.value = "";
  showAddrList.value = false;
  orderModal.value = true;
}

function openOrder(o: AnyObj) {
  isNewOrder.value = false;
  newDistrictMode.value = false;
  newDistrictName.value = "";
  Object.keys(orderForm).forEach((k) => delete orderForm[k]);
  Object.assign(orderForm, JSON.parse(JSON.stringify(o)));
  orderForm.pumpId = orderForm.pumpId || "";
  orderForm.pumpQty = Math.max(0, Math.round(Number(orderForm.pumpQty) || 0));
  orderForm.depositBottles = Math.max(
    0,
    Math.round(Number(orderForm.depositBottles) || 0),
  );
  if (
    !orderForm.depositBottles &&
    Number(orderForm.deposit) > 0 &&
    depositAmount() > 0
  ) {
    orderForm.depositBottles = Math.round(
      Number(orderForm.deposit) / depositAmount(),
    );
  }
  autoFillBaseline = JSON.parse(JSON.stringify(orderForm));
  orderModal.value = true;
}

const addressOptions = computed(() => {
  const q = normAddr(addressSuggest.value);
  const list = addresses.value;
  const res: AnyObj[] = [];
  for (const a of list) {
    if (!q) {
      res.push(a);
      if (res.length > 12) break;
      continue;
    }
    const hay = [a.canonical, ...(a.phones || []), ...(a.aliases || [])].map(
      normAddr,
    );
    if (hay.some((h) => h.includes(q))) {
      res.push(a);
      if (res.length > 12) break;
    }
  }
  return res;
});

// ---------- известные данные заказа для адреса ----------
const ORDER_DEFAULT_FIELDS = [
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
let autoFillBaseline: AnyObj = {};
function sameAny(a: any, b: any): boolean {
  return JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
}
function orderDefaultsFromOrder(o: AnyObj): AnyObj {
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
function lastOrderForAddress(a: AnyObj): AnyObj | null {
  const key = normAddr(a.canonical);
  const list = allOrders.value
    .filter(
      (o: AnyObj) =>
        !o.deleted &&
        o.status !== "cancelled" &&
        !o.id.startsWith("o-import") &&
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
function knownDefaultsForAddress(a: AnyObj): AnyObj {
  const d: AnyObj =
    a.defaults && typeof a.defaults === "object" ? a.defaults : {};
  const lastRaw = lastOrderForAddress(a);
  const last: AnyObj = lastRaw ? orderDefaultsFromOrder(lastRaw) : {};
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
  return {
    phone: pickStr(
      "phone",
      (() => {
        const lc = lastCallForAddress(a);
        return (lc && lc.phone) || (a.phones && a.phones[0]) || "";
      })(),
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
function applyKnownDefaultsToForm(a: AnyObj) {
  const known = knownDefaultsForAddress(a);
  const base = autoFillBaseline || {};
  for (const key of ORDER_DEFAULT_FIELDS) {
    const cur = orderForm[key];
    const def = base[key];
    // Ручной ввод важнее: подставляем только если поле ещё не меняли
    // относительно последнего автозаполнения/начальных значений формы.
    if (sameAny(cur, def)) {
      orderForm[key] = known[key];
      autoFillBaseline = { ...autoFillBaseline, [key]: known[key] };
    }
  }
  recalcPrice();
}
function chooseAddress(a: AnyObj) {
  orderForm.addressId = a.id;
  orderForm.addressText = a.canonical;
  addressSuggest.value = a.canonical;
  applyKnownDefaultsToForm(a);
  showAddrList.value = false;
}

function onAddressInput(v: string) {
  addressSuggest.value = v;
  orderForm.addressText = v;
  showAddrList.value = true;
  const exact = addresses.value.find(
    (a: AnyObj) => normAddr(a.canonical) === normAddr(v),
  );
  if (exact && exact.id !== orderForm.addressId) chooseAddress(exact);
}

function recalcPrice() {
  const b = Math.max(0, Math.round(Number(orderForm.bottles) || 0));
  const pumpQty = Math.max(0, Math.round(Number(orderForm.pumpQty) || 0));
  orderForm.pumpQty = pumpQty;
  const pumpSum = pumpAmount() * pumpQty;
  const depBottles = Math.max(
    0,
    Math.round(Number(orderForm.depositBottles) || 0),
  );
  orderForm.depositBottles = depBottles;
  orderForm.deposit = depBottles * depositAmount();
  if (orderForm.kind === "exchange") {
    orderForm.priceTotal = pumpSum;
    return;
  }
  const pb =
    orderForm.pricePerBottle != null && orderForm.pricePerBottle !== ""
      ? Number(orderForm.pricePerBottle)
      : tariffPerBottle(b);
  orderForm.priceTotal =
    (pb != null ? pb * b : Number(orderForm.priceTotal) || 0) + pumpSum;
}
function onExchangeToggle(e: Event) {
  orderForm.kind = (e.target as HTMLInputElement).checked
    ? "exchange"
    : "water";
  recalcPrice();
}

// Район: смена в заказе обновляет район адреса; можно создать новый район.
const newDistrictMode = ref(false);
const newDistrictName = ref("");
const prevOrderDistrict = ref("");
watch(
  () => orderForm.district,
  (v) => {
    if (v !== undefined && v !== "__new__") prevOrderDistrict.value = v || "";
  },
);
function findDistrictByName(name: string): AnyObj | undefined {
  const nk = (s: string) =>
    String(s || "")
      .trim()
      .toLowerCase()
      .replace(/ё/g, "е");
  const key = nk(name);
  if (!key) return undefined;
  return districts.value.find((d: AnyObj) => nk(d.name) === key);
}
function onOrderDistrictChange() {
  if (orderForm.district === "__new__") {
    orderForm.district = prevOrderDistrict.value || "";
    newDistrictName.value = "";
    newDistrictMode.value = true;
    return;
  }
  newDistrictMode.value = false;
}
async function addOrderDistrict() {
  const name = newDistrictName.value.trim();
  if (!name) {
    showToast("Укажите название района");
    return;
  }
  const existing = findDistrictByName(name);
  if (existing) {
    orderForm.district = existing.name;
  } else {
    await mutate("district", { id: uid("d"), name, updatedAt: Date.now() });
    orderForm.district = name;
    showToast(`Район «${name}» добавлен в справочник`);
  }
  newDistrictName.value = "";
  newDistrictMode.value = false;
}
function cancelOrderDistrict() {
  newDistrictMode.value = false;
  newDistrictName.value = "";
  orderForm.district = prevOrderDistrict.value || "";
}

// Цена заказа при изменении количества бутылей (с учётом помпы и цены за бутыль).
function orderPriceWithBottles(o: AnyObj, bottles: number): number {
  const pumpQty = Math.max(0, Number(o.pumpQty) || 0);
  const pumpSum = pumpAmount() * pumpQty;
  if (o.kind === "exchange") return pumpSum;
  const pb =
    o.pricePerBottle != null && o.pricePerBottle !== ""
      ? Number(o.pricePerBottle)
      : tariffPerBottle(bottles);
  return (pb != null ? pb * bottles : Number(o.priceTotal) || 0) + pumpSum;
}

// Быстрое редактирование количества бутылей прямо на компактной карточке.
const inlineBottlesId = ref<string | null>(null);
const inlineBottlesVal = ref<number | string>("");
function startEditBottles(o: AnyObj) {
  if (!isSelectable(o)) return;
  inlineBottlesId.value = o.id;
  inlineBottlesVal.value = Number(o.bottles) || 0;
  nextTick(() => {
    const el = document.querySelector<HTMLInputElement>(".bottles-inline-inp");
    if (el) {
      el.focus();
      el.select();
    }
  });
}
function cancelEditBottles() {
  inlineBottlesId.value = null;
}
async function commitBottles(o: AnyObj) {
  if (inlineBottlesId.value !== o.id) return;
  inlineBottlesId.value = null;
  const n = Math.max(0, Math.round(Number(inlineBottlesVal.value) || 0));
  if (n === (Number(o.bottles) || 0)) return;
  const data: AnyObj = { ...o, bottles: n };
  data.priceTotal = orderPriceWithBottles(o, n);
  await mutate("order", data);
  showToast(`Бутыли: ${n}`);
}

async function saveOrder() {
  if (!orderForm.addressText?.trim()) {
    await uiAlert("Укажите адрес", { title: "Не хватает данных" });
    return;
  }
  if (newDistrictMode.value) {
    if (newDistrictName.value.trim()) await addOrderDistrict();
    else cancelOrderDistrict();
  }
  const now = Date.now();
  const data: AnyObj = { ...orderForm };
  const rawDeliveryDate = data.deliveryDate || activeDate.value;
  data.deliveryDate = workdayDate(rawDeliveryDate);
  data.addressText = String(data.addressText).trim();
  data.bottles = Number(data.bottles) || 0;
  data.priceTotal = Number(data.priceTotal) || 0;
  data.depositBottles = Math.max(
    0,
    Math.round(Number(data.depositBottles) || 0),
  );
  data.deposit = data.depositBottles * depositAmount();
  data.pumpId = data.pumpId || "";
  data.pumpQty = Math.max(0, Math.round(Number(data.pumpQty) || 0));
  if (data.pricePerBottle === "" || data.pricePerBottle === null)
    data.pricePerBottle = null;
  else data.pricePerBottle = Number(data.pricePerBottle);
  if (isNewOrder.value) {
    data.id = uid("o");
    data.status = "new";
    data.createdBy = me.value?.id || "";
    data.createdAt = now;
  }
  const dist = findDistrictByName(data.district);
  if (dist) data.district = dist.name;
  const target = addresses.value.find(
    (a: AnyObj) =>
      (data.addressId && a.id === data.addressId) ||
      normAddr(a.canonical) === normAddr(data.addressText),
  );
  orderModal.value = false;
  if (data.deliveryDate && data.deliveryDate !== activeDate.value) {
    // Показываем день, на который сохранён заказ (например, выбран другой день).
    activeDate.value = data.deliveryDate;
    cashDate.value = data.deliveryDate;
  }
  if (data.deliveryDate !== rawDeliveryDate) {
    showToast(
      `Нерабочий день: заказ перенесён на ${fmtDate(data.deliveryDate)}`,
    );
  }
  const targetDefaults = orderDefaultsFromOrder(data);
  const districtChanged = !!(target && dist && target.districtId !== dist.id);
  const defaultsChanged =
    !!target &&
    JSON.stringify(target.defaults || {}) !== JSON.stringify(targetDefaults);
  if (target) {
    if (!data.addressId) data.addressId = target.id;
    if (districtChanged) {
      data.addressId = target.id;
      data.addressText = target.canonical;
    }
    const linkChanged = data.addressId !== target.id;
    if (districtChanged || defaultsChanged || linkChanged) {
      const addrData: AnyObj = {
        ...target,
        defaults: targetDefaults,
        updatedAt: now + 1,
      };
      if (districtChanged) addrData.districtId = dist!.id;
      await mutateBatch([
        {
          entity: "order",
          data: { ...data, updatedAt: now },
        },
        {
          entity: "address",
          data: addrData,
        },
      ]);
      if (districtChanged) {
        showToast(`Район адреса «${target.canonical}»: ${dist!.name}`);
      }
      return;
    }
  }
  await mutate("order", data);
}

async function cancelOrder() {
  if (!orderModal.value || isNewOrder.value) {
    orderModal.value = false;
    return;
  }
  if (
    !(await uiConfirm("Отменить заказ?", {
      title: "Отменить заказ",
      confirmLabel: "Отменить",
    }))
  )
    return;
  const data = { ...orderForm, status: "cancelled" };
  orderModal.value = false;
  await mutate("order", data);
}
// Удалить заказ (мягко: deleted=true, скрывается из всех списков/отчётов).
async function deleteOrder(o: AnyObj) {
  if (
    !(await uiConfirm(`Удалить заказ «${o.addressText}»?`, {
      title: "Удалить заказ",
      confirmLabel: "Удалить",
    }))
  )
    return;
  selectedOrderIds.value = selectedOrderIds.value.filter((x) => x !== o.id);
  await mutate("order", { ...o, deleted: true });
  showToast(`Заказ «${o.addressText}» удалён`);
}
async function deleteCurrentOrder() {
  if (isNewOrder.value || !orderForm.id) return;
  const addr = String(orderForm.addressText || "");
  if (
    !(await uiConfirm(`Удалить заказ «${addr}»?`, {
      title: "Удалить заказ",
      confirmLabel: "Удалить",
    }))
  )
    return;
  const data: AnyObj = { ...orderForm, deleted: true };
  orderModal.value = false;
  selectedOrderIds.value = selectedOrderIds.value.filter((x) => x !== data.id);
  await mutate("order", data);
  showToast(`Заказ «${addr}» удалён`);
}
async function ctxDelete(o: AnyObj) {
  closeCardMenu();
  const ids = ctxSelectionIds(o);
  if (ids.length > 1) {
    const orders = ids
      .map((id) => allOrders.value.find((x: AnyObj) => x.id === id))
      .filter((x) => !!x) as AnyObj[];
    if (!orders.length) return;
    if (
      !(await uiConfirm(`Удалить выбранные заказы (${orders.length})?`, {
        title: "Удалить заказы",
        confirmLabel: "Удалить",
      }))
    )
      return;
    const base = Date.now();
    clearSelection();
    await mutateBatch(
      orders.map((x, i) => ({
        entity: "order",
        data: { ...x, deleted: true, updatedAt: base + i },
      })),
    );
    showToast(`Удалено заказов: ${orders.length}`);
    return;
  }
  void deleteOrder(o);
}

function orderCardClass(o: AnyObj) {
  return {
    sent: ["sent", "received", "viewed"].includes(o.status),
    done: o.status === "delivered",
    cancelled: o.status === "cancelled",
  };
}
// ---------- tabs ----------
const tab = ref<
  | "orders"
  | "planner"
  | "addresses"
  | "cash"
  | "reports"
  | "calls"
  | "admin"
  | "settings"
>("orders");

// ---------- общая история звонков (админы/диспетчеры) ----------
const sharedCalls = computed<any[]>(() => {
  const list = snapshot.value?.calls;
  return Array.isArray(list) ? list : [];
});
const callsSearch = ref("");
const callsFilter = ref<"all" | "answered" | "missed">("all");
function callPhoneKey(v: unknown): string {
  let d = String(v ?? "").replace(/\D/g, "");
  if (d.length === 11 && d.startsWith("8")) d = "7" + d.slice(1);
  return d.length >= 10 ? d.slice(-10) : d;
}
function callsMatchingPhones(phones: (string | null | undefined)[]): any[] {
  const keys = new Set(phones.map(callPhoneKey).filter((k) => k.length >= 7));
  if (!keys.size) return [];
  return sharedCalls.value.filter((c: AnyObj) =>
    keys.has(callPhoneKey(c.phone)),
  );
}
function lastCallOf(calls: any[]): AnyObj | null {
  let best: AnyObj | null = null;
  for (const c of calls) {
    if (!best || Number(c.incomingAt || 0) > Number(best.incomingAt || 0))
      best = c;
  }
  return best;
}
function orderPhones(o: AnyObj | null | undefined): string[] {
  if (!o) return [];
  const out: string[] = [];
  if (o.phone) out.push(String(o.phone));
  const addr = addresses.value.find(
    (a: AnyObj) =>
      (!!o.addressId && a.id === o.addressId) ||
      normAddr(a.canonical) === normAddr(o.addressText || ""),
  );
  if (addr) for (const p of addr.phones || []) out.push(String(p));
  return out;
}
function lastCallForOrder(o: AnyObj | null | undefined): AnyObj | null {
  if (!o) return null;
  return lastCallOf(callsMatchingPhones(orderPhones(o)));
}
function lastCallForAddress(a: AnyObj | null | undefined): AnyObj | null {
  if (!a) return null;
  return lastCallOf(callsMatchingPhones((a.phones || []).map(String)));
}
const lastCallForOrderForm = computed<AnyObj | null>(() => {
  if (!orderModal.value) return null;
  const addr = addresses.value.find(
    (a: AnyObj) =>
      (!!orderForm.addressId && a.id === orderForm.addressId) ||
      normAddr(a.canonical) === normAddr(orderForm.addressText || ""),
  );
  const phones = [
    orderForm.phone ? String(orderForm.phone) : "",
    ...((addr?.phones || []) as string[]),
  ];
  return lastCallOf(callsMatchingPhones(phones));
});
const filteredCalls = computed<any[]>(() => {
  const q = callsSearch.value.trim().toLowerCase();
  const qDigits = callPhoneKey(q);
  return sharedCalls.value
    .filter((c: AnyObj) => {
      if (callsFilter.value === "missed" && c.type !== "missed") return false;
      if (callsFilter.value === "answered" && c.type === "missed") return false;
      if (!q) return true;
      const hay = [c.phone, c.name, c.userName, c.type]
        .map((x: unknown) => String(x || "").toLowerCase())
        .join(" ");
      return (
        hay.includes(q) ||
        (qDigits.length >= 3 && callPhoneKey(c.phone).includes(qDigits))
      );
    })
    .slice()
    .sort(
      (a: AnyObj, b: AnyObj) =>
        Number(b.incomingAt || 0) - Number(a.incomingAt || 0),
    );
});
function callTypeLabel(t: unknown): string {
  return t === "missed"
    ? "пропущен"
    : t === "answered"
      ? "отвечен"
      : String(t || "—");
}
async function dialPhone(raw: unknown): Promise<void> {
  const phone = String(raw ?? "").trim();
  if (!phone) return;
  const n = (window as any).WaterNative;
  if (n && typeof n.dial === "function") {
    try {
      const resRaw = await n.dial(JSON.stringify({ phone }));
      const res = typeof resRaw === "string" ? JSON.parse(resRaw) : resRaw;
      if (res?.ok) return;
    } catch {
      /* fall through */
    }
  }
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(phone);
      showToast(`Номер скопирован: ${phone}`);
      return;
    }
  } catch {
    /* ignore */
  }
  showToast(`Позвонить: ${phone}`);
}
const callsRefreshing = ref(false);
async function refreshCalls(): Promise<void> {
  if (callsRefreshing.value) return;
  callsRefreshing.value = true;
  try {
    applyState(await Svc.RefreshCalls());
    showToast("История звонков обновлена");
  } catch {
    showToast("Нет связи с сервером");
  } finally {
    callsRefreshing.value = false;
  }
}

// ---------- reports ----------
const reportPeriod = ref<"day" | "week" | "month">("day");
const reportDate = ref(todayDate.value);
function normalizeCashDate() {
  cashDate.value = workdayDate(cashDate.value);
}
function normalizeReportDate() {
  reportDate.value = workdayDate(reportDate.value);
}
function normalizeMoveDayDate() {
  moveDayDate.value = workdayDate(moveDayDate.value);
}
function normalizeMoveDate() {
  moveDate.value = workdayDate(moveDate.value);
}
function normalizeOrderDate() {
  if (!orderForm.deliveryDate) return;
  const wd = workdayDate(orderForm.deliveryDate);
  if (wd !== orderForm.deliveryDate) {
    orderForm.deliveryDate = wd;
    showToast(`Нерабочий день: выбрано ${fmtDate(wd)}`);
  }
}

function dateRange(period: string, base: string): [string, string] {
  const d = new Date(base + "T00:00:00");
  const fmt = (x: Date) =>
    x.getFullYear() +
    "-" +
    String(x.getMonth() + 1).padStart(2, "0") +
    "-" +
    String(x.getDate()).padStart(2, "0");
  if (period === "day") return [base, base];
  if (period === "week") {
    const from = new Date(d.getFullYear(), d.getMonth(), d.getDate() - 6);
    return [fmt(from), base];
  }
  const first =
    d.getFullYear() + "-" + String(d.getMonth() + 1).padStart(2, "0") + "-01";
  const lastD = new Date(d.getFullYear(), d.getMonth() + 1, 0);
  return [first, fmt(lastD)];
}

const report = computed(() => {
  const [from, to] = dateRange(reportPeriod.value, reportDate.value);
  const inRange = (d: string) => d >= from && d <= to;
  const delivered = allOrders.value.filter(
    (o: AnyObj) => o.status === "delivered" && inRange(o.deliveryDate),
  );
  let bottles = 0,
    revenue = 0,
    cash = 0,
    cashless = 0,
    terminal = 0,
    deposits = 0;
  const byDistrict: Record<
    string,
    { orders: number; bottles: number; revenue: number }
  > = {};
  const byCourier: Record<
    string,
    { orders: number; bottles: number; revenue: number }
  > = {};
  for (const o of delivered) {
    const b = Number(o.bottles) || 0;
    const sum = Number(o.priceTotal) || 0;
    const dep = Number(o.deposit) || 0;
    bottles += b;
    revenue += sum;
    deposits += dep;
    if (o.payment === "cash") cash += sum;
    else if (o.payment === "cashless") cashless += sum;
    else if (o.payment === "terminal") terminal += sum;
    const dk = o.district || "Без района";
    if (!byDistrict[dk]) byDistrict[dk] = { orders: 0, bottles: 0, revenue: 0 };
    byDistrict[dk].orders++;
    byDistrict[dk].bottles += b;
    byDistrict[dk].revenue += sum;
    const ck = o.courierId || "—";
    if (!byCourier[ck]) byCourier[ck] = { orders: 0, bottles: 0, revenue: 0 };
    byCourier[ck].orders++;
    byCourier[ck].bottles += b;
    byCourier[ck].revenue += sum;
  }
  const expenses = nonDeleted(snapshot.value?.expenses).filter((e: AnyObj) =>
    inRange(e.date || ""),
  );
  const expenseSum = expenses.reduce(
    (s: number, e: AnyObj) => s + (Number(e.amount) || 0),
    0,
  );
  let salary = 0;
  const courierRows = Object.entries(byCourier)
    .map(([id, v]) => {
      const u = users.value.find((x: AnyObj) => x.id === id);
      const sal = v.bottles * (Number(u?.ratePerBottle) || 0);
      salary += sal;
      return { id, name: u?.name || "—", ...v, salary: sal };
    })
    .sort((a, b) => b.revenue - a.revenue);
  const districtRows = Object.entries(byDistrict)
    .map(([name, v]) => ({ name, ...v }))
    .sort((a, b) => b.revenue - a.revenue);
  return {
    from,
    to,
    orders: delivered.length,
    bottles,
    revenue,
    cash,
    cashless,
    terminal,
    deposits,
    expenseSum,
    salary,
    profit: revenue - expenseSum - salary,
    courierRows,
    districtRows,
  };
});

// ---------- addresses ----------
const addrSearch = ref("");
const addrModal = ref(false);
const addrForm = reactive<AnyObj>({});
const filteredAddresses = computed(() => {
  const q = normAddr(addrSearch.value);
  const list = addresses.value;
  if (!q) return list.slice(0, 200);
  return list
    .filter((a: AnyObj) => {
      const hay = [
        a.canonical,
        districtName(a.districtId),
        ...(a.phones || []),
        ...(a.aliases || []),
      ].map(normAddr);
      return hay.some((h) => h.includes(q));
    })
    .slice(0, 200);
});

function openAddress(a: AnyObj | null) {
  Object.keys(addrForm).forEach((k) => delete addrForm[k]);
  if (a) {
    Object.assign(addrForm, {
      id: a.id,
      canonical: a.canonical,
      districtId: a.districtId || "",
      pricePerBottle: a.pricePerBottle == null ? "" : a.pricePerBottle,
      isOrg: !!a.isOrg,
      isPermanent: !!a.isPermanent,
      notes: a.notes || "",
      phones: (a.phones || []).join(", "),
      aliases: (a.aliases || []).join(", "),
      balance: a.balance || 0,
      updatedAt: a.updatedAt,
    });
  } else {
    Object.assign(addrForm, {
      id: "",
      canonical: "",
      districtId: "",
      pricePerBottle: "",
      isOrg: false,
      isPermanent: false,
      notes: "",
      phones: "",
      aliases: "",
      balance: 0,
      updatedAt: 0,
    });
  }
  addrModal.value = true;
}
async function saveAddress() {
  if (!addrForm.canonical?.trim()) {
    await uiAlert("Укажите адрес", { title: "Не хватает данных" });
    return;
  }
  const data: AnyObj = {
    id: addrForm.id || uid("a"),
    canonical: addrForm.canonical.trim(),
    districtId: addrForm.districtId || "",
    pricePerBottle:
      addrForm.pricePerBottle === "" || addrForm.pricePerBottle == null
        ? null
        : Number(addrForm.pricePerBottle),
    isOrg: !!addrForm.isOrg,
    isPermanent: !!addrForm.isPermanent,
    notes: addrForm.notes || "",
    balance: Number(addrForm.balance) || 0,
    phones: String(addrForm.phones || "")
      .split(/[,\n;]+/)
      .map((s) => s.trim())
      .filter(Boolean),
    aliases: String(addrForm.aliases || "")
      .split(/[\n;]+/)
      .map((s) => s.trim())
      .filter(Boolean),
    defaults:
      addresses.value.find((a: AnyObj) => a.id === addrForm.id)?.defaults || {},
    updatedAt: Date.now(),
  };
  addrModal.value = false;
  await mutate("address", data);
}
function addressPriceText(a: AnyObj) {
  return a.pricePerBottle == null ? "тариф" : a.pricePerBottle + " ₽/бут";
}

// ---------- merge addresses ----------
const selectedAddrIds = ref<string[]>([]);
const mergeModal = ref(false);
const mergeForm = reactive<AnyObj>({
  primaryId: "",
  canonical: "",
  districtId: "",
});
const mergeCandidates = computed<any[]>(() =>
  selectedAddrIds.value
    .map((id) => addresses.value.find((a: AnyObj) => a.id === id))
    .filter(Boolean),
);

function toggleAddrSelect(id: string) {
  const i = selectedAddrIds.value.indexOf(id);
  if (i >= 0) selectedAddrIds.value.splice(i, 1);
  else selectedAddrIds.value.push(id);
}
function openMergeModal() {
  if (mergeCandidates.value.length < 2) return;
  const first = mergeCandidates.value[0];
  mergeForm.primaryId = first.id;
  mergeForm.canonical = first.canonical;
  mergeForm.districtId = first.districtId || "";
  mergeModal.value = true;
}
function onMergePrimaryChange() {
  const p = mergeCandidates.value.find(
    (a: AnyObj) => a.id === mergeForm.primaryId,
  );
  if (p) {
    mergeForm.canonical = p.canonical;
    mergeForm.districtId = p.districtId || "";
  }
}
async function confirmMerge() {
  if (!mergeForm.canonical?.trim()) {
    await uiAlert("Укажите правильный адрес", { title: "Не хватает данных" });
    return;
  }
  const primary = addresses.value.find(
    (a: AnyObj) => a.id === mergeForm.primaryId,
  );
  if (!primary) return;
  const others = selectedAddrIds.value.filter((id) => id !== primary.id);
  const base = Date.now();
  const items: { entity: string; data: AnyObj }[] = [
    {
      entity: "address",
      data: {
        ...primary,
        canonical: mergeForm.canonical.trim(),
        districtId: mergeForm.districtId || primary.districtId || "",
        updatedAt: base,
      },
    },
  ];
  others.forEach((fromId, i) =>
    items.push({
      entity: "address_merge",
      data: { fromId, toId: primary.id, updatedAt: base + 1 + i },
    }),
  );
  mergeModal.value = false;
  selectedAddrIds.value = [];
  await mutateBatch(items);
}

// ---------- cash ----------
const cashCourierId = ref("");
const cashDate = ref(todayDate.value);
const holidayInput = ref("");
async function saveHolidays(list: string[]) {
  await mutate("setting", {
    key: "holidays",
    value: JSON.stringify([...new Set(list)].sort()),
  });
}
// Сделать день выходным: добавить в holidays и перенести активные заказы
// на ближайший рабочий день.
async function addHolidayDate(date: string): Promise<boolean> {
  const d = String(date || "").trim();
  if (!/^\d{4}-\d{2}-\d{2}$/.test(d)) {
    showToast("Выберите дату");
    return false;
  }
  if (new Date(d + "T00:00:00").getDay() === 0) {
    showToast("Воскресенье и так выходной");
    return false;
  }
  if (holidays.value.includes(d)) {
    showToast("Эта дата уже нерабочая");
    return false;
  }
  await saveHolidays([...holidays.value, d]);
  const target = workdayDate(d);
  const activeIds = allOrders.value
    .filter(
      (o: AnyObj) =>
        o.deliveryDate === d &&
        o.status !== "delivered" &&
        o.status !== "cancelled",
    )
    .map((o: AnyObj) => o.id);
  if (activeIds.length) await moveOrdersToDate(activeIds, target);
  if (activeDate.value === d) activeDate.value = target;
  if (cashDate.value === d) cashDate.value = target;
  showToast(
    activeIds.length
      ? `Выходной ${fmtDate(d)} добавлен: заказы (${activeIds.length}) перенесены на ${fmtDate(target)}`
      : `Выходной ${fmtDate(d)} добавлен`,
  );
  return true;
}
async function addHoliday() {
  const d = holidayInput.value;
  if (await addHolidayDate(d)) holidayInput.value = "";
}
async function removeHoliday(d: string) {
  await saveHolidays(holidays.value.filter((x) => x !== d));
  showToast(`Выходной ${fmtDate(d)} удалён — день снова рабочий`);
}
async function removeWorkDate(d: string) {
  if (
    !(await uiConfirm(
      `Сделать ${fmtDate(d)} выходным днём? Активные заказы на этот день будут перенесены на ближайший рабочий.`,
      { title: "Сделать день выходным", confirmLabel: "Сделать выходным" },
    ))
  )
    return;
  await addHolidayDate(d);
}
watch(holidays, () => {
  const fix = (r: { value: string }) => {
    if (r.value && isNonWorkingDate(r.value)) r.value = workdayDate(r.value);
  };
  fix(activeDate);
  fix(cashDate);
  fix(reportDate);
  fix(moveDayDate);
  fix(moveDate);
});
const expenseAmount = ref<number | string>("");
const expensePurpose = ref("");
const deductionAmount = ref<number | string>("");
const deductionComment = ref("");

const cashCourier = computed(
  () =>
    users.value.find((u: AnyObj) => u.id === cashCourierId.value) ||
    couriers.value[0] ||
    null,
);
const cashRate = ref<number | string>("");
watch(
  () =>
    `${cashCourier.value?.id || ""}:${cashCourier.value?.ratePerBottle ?? ""}`,
  () => {
    cashRate.value = Number(cashCourier.value?.ratePerBottle) || 0;
  },
  { immediate: true },
);
async function saveCourierRate() {
  const c = cashCourier.value;
  if (!c) return;
  const rate = Number(cashRate.value);
  if (!Number.isFinite(rate) || rate < 0) {
    showToast("Укажите корректную ставку");
    return;
  }
  await mutate("user", { id: c.id, ratePerBottle: rate });
  cashRate.value = rate;
  showToast(`Ставка курьера ${c.name}: ${rate} ₽/бутыль`);
}
const cashOrders = computed(() =>
  allOrders.value.filter(
    (o: AnyObj) =>
      o.courierId === cashCourier.value?.id &&
      o.status === "delivered" &&
      o.deliveryDate === cashDate.value,
  ),
);
const cashCalc = computed(() => {
  let bottles = 0,
    revenue = 0,
    depositCash = 0,
    cashless = 0,
    terminal = 0;
  for (const o of cashOrders.value) {
    if (o.status !== "delivered") continue;
    bottles += Number(o.bottles) || 0;
    const total = Number(o.priceTotal) || 0;
    const dep = Number(o.deposit) || 0;
    if (o.payment === "cash") {
      revenue += total;
      depositCash += dep;
    } else if (o.payment === "cashless") cashless += total;
    else if (o.payment === "terminal") terminal += total;
  }
  const expenses = nonDeleted(snapshot.value?.expenses).filter(
    (e: AnyObj) =>
      e.userId === cashCourier.value?.id && e.date === cashDate.value,
  );
  const expenseSum = expenses.reduce(
    (s: number, e: AnyObj) => s + (Number(e.amount) || 0),
    0,
  );
  const deductions = nonDeleted(snapshot.value?.deductions).filter(
    (d: AnyObj) =>
      d.userId === cashCourier.value?.id && d.date === cashDate.value,
  );
  const deductionSum = deductions.reduce(
    (s: number, d: AnyObj) => s + (Number(d.amount) || 0),
    0,
  );
  const rate = Number(cashCourier.value?.ratePerBottle) || 0;
  const salary = bottles * rate - deductionSum;
  const cash = revenue + depositCash - expenseSum;
  const handover = cash - salary;
  return {
    bottles,
    revenue,
    depositCash,
    cashless,
    terminal,
    expenses,
    expenseSum,
    deductions,
    deductionSum,
    rate,
    salary,
    cash,
    handover,
  };
});

async function addExpense() {
  if (!cashCourier.value || !Number(expenseAmount.value)) return;
  await mutate("expense", {
    id: uid("e"),
    userId: cashCourier.value.id,
    amount: Number(expenseAmount.value),
    purpose: expensePurpose.value || "трата",
    date: cashDate.value,
    createdAt: Date.now(),
  });
  expenseAmount.value = "";
  expensePurpose.value = "";
}
async function addDeduction() {
  if (!cashCourier.value || !Number(deductionAmount.value)) return;
  await mutate("deduction", {
    id: uid("ded"),
    userId: cashCourier.value.id,
    amount: Number(deductionAmount.value),
    comment: deductionComment.value || "",
    date: cashDate.value,
    createdAt: Date.now(),
  });
  deductionAmount.value = "";
  deductionComment.value = "";
}

// ---------- пароль для админских задач ----------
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
  nextTick(() => adminGateInput.value?.focus());
  return new Promise((resolve) => {
    adminGateResolve = resolve;
  });
}
async function ensureAdminUnlocked(): Promise<boolean> {
  if (!isAdmin.value) return true;
  try {
    const res = JSON.parse(await Svc.AdminPasswordStatus());
    if (!res.ok) {
      adminUnlocked.value = false;
      showToast(res.error || "Не удалось проверить пароль администратора");
      return false;
    }
    if (res.unlocked) {
      adminUnlocked.value = true;
      return true;
    }
    adminUnlocked.value = false;
    return await promptAdminGate(res.hasPassword ? "enter" : "create");
  } catch {
    showToast("Нет связи с сервером");
    return false;
  }
}
function adminLockedError(res: AnyObj | null | undefined): boolean {
  return (
    !!res &&
    res.ok === false &&
    String(res.error || "").includes("admin_password_required")
  );
}
async function reauthAdmin(): Promise<boolean> {
  adminUnlocked.value = false;
  return ensureAdminUnlocked();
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
async function openAdminTab() {
  if (!(await ensureAdminUnlocked())) return;
  tab.value = "admin";
  await loadRequests();
}

// ---------- admin requests ----------
const requests = ref<any[]>([]);
const reqForms = reactive<Record<string, AnyObj>>({});
const reqError = ref("");

async function loadRequests(retry = true): Promise<void> {
  if (!(await ensureAdminUnlocked())) return;
  reqError.value = "";
  try {
    const raw = await Svc.AdminRequests();
    const res = JSON.parse(raw);
    if (!res.ok) {
      if (retry && adminLockedError(res) && (await reauthAdmin())) {
        await loadRequests(false);
        return;
      }
      reqError.value = res.error || "Ошибка загрузки заявок";
      requests.value = [];
      return;
    }
    requests.value = res.requests || [];
    const active = new Set(requests.value.map((r: AnyObj) => r.id));
    for (const id of Object.keys(reqForms)) {
      if (!active.has(id)) delete reqForms[id];
    }
    for (const r of requests.value) {
      if (!reqForms[r.id]) {
        reqForms[r.id] = {
          roles: r.roles && r.roles.length ? [...r.roles] : ["dispatcher"],
          ratePerBottle: r.ratePerBottle || 0,
          showPhone: r.permissions?.show_phone !== false,
          showKanban: r.permissions?.kanban !== false,
          courierId: r.courierId || "",
        };
      }
    }
  } catch {
    reqError.value = "Нет связи с сервером";
    requests.value = [];
  }
}
async function approveReq(r: AnyObj, retry = true): Promise<void> {
  if (!(await ensureAdminUnlocked())) return;
  const f = reqForms[r.id];
  if (!f) return;
  try {
    const raw = await Svc.AdminApprove(
      JSON.stringify({
        userId: r.id,
        roles: f.roles,
        ratePerBottle: Number(f.ratePerBottle) || 0,
        courierId: f.courierId || "",
        permissions: {
          show_phone: !!f.showPhone,
          kanban: f.showKanban !== false,
        },
      }),
    );
    const res = JSON.parse(raw);
    if (!res.ok) {
      if (retry && adminLockedError(res) && (await reauthAdmin())) {
        await approveReq(r, false);
        return;
      }
      reqError.value = res.error || "Ошибка подтверждения";
      return;
    }
    if (res.state) applyState(JSON.stringify(res.state));
    await loadRequests();
  } catch {
    reqError.value = "Нет связи с сервером";
  }
}
async function rejectReq(r: AnyObj, retry = true): Promise<void> {
  if (!(await ensureAdminUnlocked())) return;
  if (
    !(await uiConfirm(`Отклонить заявку «${r.name}»?`, {
      title: "Отклонить заявку",
      confirmLabel: "Отклонить",
    }))
  )
    return;
  try {
    const raw = await Svc.AdminReject(r.id);
    const res = JSON.parse(raw);
    if (!res.ok) {
      if (retry && adminLockedError(res) && (await reauthAdmin())) {
        await rejectReq(r, false);
        return;
      }
      reqError.value = res.error || "Ошибка отклонения заявки";
      return;
    }
    if (res.state) applyState(JSON.stringify(res.state));
    await loadRequests();
  } catch {
    reqError.value = "Нет связи с сервером";
  }
}
function platformLabel(p: unknown): string {
  const s = String(p || "").trim();
  if (!s) return "—";
  const map: Record<string, string> = {
    windows: "Windows",
    android: "Android",
    ios: "iOS",
    darwin: "macOS",
    macos: "macOS",
    linux: "Linux",
    web: "Браузер",
  };
  return map[s.toLowerCase()] || s;
}
function toggleRole(f: AnyObj, role: string) {
  const i = f.roles.indexOf(role);
  if (i >= 0) f.roles.splice(i, 1);
  else f.roles.push(role);
}

// ---------- staff (manual creation / editing) ----------
const staffModal = ref(false);
const staffEditing = ref(false);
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
async function toggleCourierKanban(u: AnyObj) {
  if (!(await ensureAdminUnlocked())) return;
  const next = !courierInKanban(u);
  await mutate("user", {
    id: u.id,
    permissions: { ...(u.permissions || {}), kanban: next },
  });
  showToast(
    next
      ? `Столбик «${u.name}» показан в канбане`
      : `Столбик «${u.name}» скрыт из канбана`,
  );
}
const staffUsers = computed<any[]>(() =>
  users.value.filter(
    (u: AnyObj) => !u.deleted && u.id !== "u-admin" && u.status === "approved",
  ),
);

function openStaffModal(u: AnyObj | null) {
  if (u) {
    staffEditing.value = true;
    Object.assign(staffForm, {
      id: u.id,
      name: u.name,
      login: u.login || "",
      password: "",
      roles: [...(u.roles || [])],
      ratePerBottle: u.ratePerBottle || 0,
      showPhone: u.permissions?.show_phone !== false,
      showKanban: u.permissions?.kanban !== false,
      courierId: u.courierId || "",
    });
  } else {
    staffEditing.value = false;
    Object.assign(staffForm, {
      id: uid("u"),
      name: "",
      login: "",
      password: "",
      roles: ["dispatcher"],
      ratePerBottle: 0,
      showPhone: true,
      showKanban: true,
      courierId: "",
    });
  }
  staffModal.value = true;
}
function toggleStaffRole(role: string) {
  const i = staffForm.roles.indexOf(role);
  if (i >= 0) staffForm.roles.splice(i, 1);
  else staffForm.roles.push(role);
}
async function saveStaff() {
  if (!(await ensureAdminUnlocked())) return;
  if (!staffForm.name.trim()) {
    await uiAlert("Укажите имя сотрудника", { title: "Не хватает данных" });
    return;
  }
  if (!staffForm.login.trim()) {
    await uiAlert("Укажите логин сотрудника", { title: "Не хватает данных" });
    return;
  }
  if (!staffEditing.value && staffForm.password.length < 4) {
    await uiAlert("Задайте пароль не короче 4 символов", {
      title: "Не хватает данных",
    });
    return;
  }
  if (
    staffEditing.value &&
    staffForm.password &&
    staffForm.password.length < 4
  ) {
    await uiAlert("Пароль должен быть не короче 4 символов", {
      title: "Не хватает данных",
    });
    return;
  }
  if (!staffForm.roles.length) {
    await uiAlert("Выберите хотя бы одну роль", { title: "Не хватает данных" });
    return;
  }
  const base: AnyObj = {
    id: staffForm.id,
    name: staffForm.name.trim(),
    login: staffForm.login.trim(),
    roles: [...staffForm.roles],
    ratePerBottle: Number(staffForm.ratePerBottle) || 0,
    courierId: staffForm.roles.includes("helper")
      ? staffForm.courierId || ""
      : "",
  };
  staffModal.value = false;
  const prev = users.value.find((u: AnyObj) => u.id === staffForm.id);
  const perms: AnyObj = {
    ...(prev?.permissions || {}),
    show_phone: !!staffForm.showPhone,
  };
  if (staffForm.roles.includes("courier")) {
    perms.kanban = staffForm.showKanban !== false;
  }
  if (staffEditing.value) {
    await mutate("user", {
      ...base,
      permissions: perms,
      ...(staffForm.password ? { password: staffForm.password } : {}),
    });
  } else {
    await mutate("user_create", {
      ...base,
      permissions: perms,
      password: staffForm.password,
    });
  }
}
function staffRolesText(u: AnyObj) {
  return (u.roles || []).map((r: string) => roleLabels[r] || r).join(", ");
}
async function deleteStaff(u: AnyObj) {
  if (!(await ensureAdminUnlocked())) return;
  if (
    !(await uiConfirm(
      `Удалить сотрудника «${u.name}»? Все его сессии и доступ будут отозваны.`,
      {
        title: "Удалить сотрудника",
        confirmLabel: "Удалить",
      },
    ))
  )
    return;
  await mutate("user", { id: u.id, deleted: true });
  showToast(`Сотрудник «${u.name}» удалён`);
}
async function resetStaffSession(u: AnyObj) {
  if (!(await ensureAdminUnlocked())) return;
  if (
    !(await uiConfirm(
      `Сбросить доступ сотрудника «${u.name}»? Все активные сессии будут завершены; сотрудник войдёт заново по логину и паролю.`,
      {
        title: "Сбросить доступ",
        confirmLabel: "Сбросить",
        danger: false,
      },
    ))
  )
    return;
  await mutate("user", { id: u.id, resetSession: true });
  showToast(`Доступ сотрудника «${u.name}» сброшен`);
}
function staffCourierName(u: AnyObj) {
  if (!u.courierId) return "—";
  return users.value.find((x: AnyObj) => x.id === u.courierId)?.name || "—";
}

// ---------- Обновления приложения ----------
const isAndroid = /Android/i.test(navigator.userAgent);
const updateInfo = ref<AnyObj | null>(null);
const updateBusy = ref(false);
const updateChecking = ref(false);
const updateStatus = ref("");
const updateError = ref("");
const updatePhase = ref<"idle" | "downloading" | "done" | "error">("idle");
const updateDownload = ref<AnyObj>({
  downloaded: 0,
  total: 0,
  percent: 0,
  status: "idle",
  error: "",
  ready: false,
});
let updatePollTimer: number | undefined;
let desktopUpdate: any = null;
function parseUpdateResult(raw: any): AnyObj {
  if (typeof raw !== "string") return raw || {};
  try {
    return JSON.parse(raw);
  } catch {
    return {};
  }
}
function fmtUpdateBytes(n: unknown): string {
  const bytes = Number(n) || 0;
  if (bytes <= 0) return "0 МБ";
  const mb = bytes / 1048576;
  return mb >= 100 ? `${mb.toFixed(1)} МБ` : `${mb.toFixed(2)} МБ`;
}
function updateProgressPercent(): number {
  return Math.max(0, Math.min(100, Number(updateDownload.value.percent) || 0));
}
function stopUpdatePolling() {
  if (updatePollTimer) {
    window.clearInterval(updatePollTimer);
    updatePollTimer = undefined;
  }
}
function applyUpdateProgress(p: AnyObj) {
  if (!p || p.ok === false) {
    updatePhase.value = "error";
    updateError.value = String(p?.error || "Ошибка загрузки обновления");
    updateStatus.value = updateError.value;
    stopUpdatePolling();
    return;
  }
  const status = String(p.status || "idle");
  const downloaded = Number(p.downloaded) || 0;
  const total = Number(p.total) || 0;
  const percent = Number(p.percent) || 0;
  updateDownload.value = {
    downloaded,
    total,
    percent,
    status,
    error: String(p.error || ""),
    ready: !!p.ready,
  };
  if (status === "downloading") {
    updatePhase.value = "downloading";
    updateError.value = "";
    updateStatus.value =
      total > 0
        ? `Загрузка обновления… ${fmtUpdateBytes(downloaded)} из ${fmtUpdateBytes(total)} (${percent}%)`
        : `Загрузка обновления… ${fmtUpdateBytes(downloaded)}`;
  } else if (status === "done" || p.ready) {
    updatePhase.value = "done";
    updateError.value = "";
    stopUpdatePolling();
    updateStatus.value =
      `Обновление ${p.version || updateInfo.value?.versionName || ""} скачано — нажмите «Установить»`
        .replace(/\s+/g, " ")
        .trim();
  } else if (status === "error") {
    updatePhase.value = "error";
    updateError.value = String(p.error || "Загрузка прервана");
    updateStatus.value =
      downloaded > 0
        ? `Скачано ${fmtUpdateBytes(downloaded)}${total > 0 ? ` из ${fmtUpdateBytes(total)}` : ""} (${percent}%). ${updateError.value}`
        : updateError.value;
    stopUpdatePolling();
  } else {
    updatePhase.value = "idle";
  }
}
async function pollUpdateProgress() {
  try {
    const p = parseUpdateResult(await Svc.UpdateProgress());
    applyUpdateProgress(p);
    if (updatePhase.value !== "downloading") stopUpdatePolling();
  } catch {
    /* повторим на следующем тике */
  }
}
function startUpdatePolling() {
  stopUpdatePolling();
  updatePollTimer = window.setInterval(() => {
    void pollUpdateProgress();
  }, 400);
}
async function checkAppUpdate(manual = false) {
  if (updateChecking.value || updateBusy.value) return;
  updateChecking.value = true;
  if (manual) {
    updateError.value = "";
    updateStatus.value = "";
  }
  try {
    const res = parseUpdateResult(await Svc.CheckUpdate());
    if (res && res.available) {
      const prevVersion = updateInfo.value?.versionName;
      updateInfo.value = res.info || res;
      updateStatus.value =
        `Доступна версия ${updateInfo.value?.versionName || ""}`.trim();
      try {
        const p = parseUpdateResult(await Svc.UpdateProgress());
        if (
          p &&
          p.status &&
          p.status !== "idle" &&
          (!p.version || p.version === updateInfo.value?.versionName || p.ready)
        ) {
          applyUpdateProgress(p);
          if (updatePhase.value === "downloading") startUpdatePolling();
        }
      } catch {
        /* прогресс необязателен */
      }
      if (
        prevVersion &&
        prevVersion !== updateInfo.value?.versionName &&
        updatePhase.value !== "downloading"
      ) {
        stopUpdatePolling();
        updatePhase.value = "idle";
        updateDownload.value = {
          downloaded: 0,
          total: 0,
          percent: 0,
          status: "idle",
          error: "",
          ready: false,
        };
      }
      if (manual && updatePhase.value !== "downloading") {
        showToast(updateStatus.value);
      }
    } else if (res && res.status === "up_to_date") {
      updateInfo.value = null;
      stopUpdatePolling();
      updatePhase.value = "idle";
      const cur = res.currentVersionName ? ` ${res.currentVersionName}` : "";
      updateStatus.value = `Установлена последняя версия${cur}`;
      if (manual) showToast(updateStatus.value);
    } else {
      updateInfo.value = null;
      stopUpdatePolling();
      updatePhase.value = "idle";
      const msg = (res && res.error) || "Не удалось проверить обновления";
      updateError.value = msg;
      updateStatus.value = msg;
      if (manual) showToast(msg);
    }
  } catch (e: any) {
    const msg = String(e?.message || e || "Не удалось проверить обновления");
    if (manual) {
      updateError.value = msg;
      updateStatus.value = msg;
      showToast(msg);
    }
  } finally {
    updateChecking.value = false;
  }
}
async function startUpdateDownload() {
  if (!updateInfo.value) {
    await checkAppUpdate(true);
    if (!updateInfo.value) return;
  }
  if (
    updateChecking.value ||
    updateBusy.value ||
    updatePhase.value === "downloading"
  )
    return;
  updateError.value = "";
  updateStatus.value = "Загрузка обновления…";
  updatePhase.value = "downloading";
  updateDownload.value = {
    downloaded: 0,
    total: Number(updateInfo.value.sizeBytes) || 0,
    percent: 0,
    status: "downloading",
    error: "",
    ready: false,
  };
  try {
    const p = parseUpdateResult(
      await Svc.StartUpdateDownload(JSON.stringify(updateInfo.value)),
    );
    applyUpdateProgress(p);
    if (updatePhase.value === "downloading") startUpdatePolling();
  } catch (e: any) {
    updatePhase.value = "error";
    updateError.value = String(
      e?.message || e || "Не удалось начать загрузку обновления",
    );
    updateStatus.value = updateError.value;
    showToast(updateError.value);
  }
}
async function installUpdate() {
  if (!updateInfo.value) return;
  if (updatePhase.value !== "done") {
    await startUpdateDownload();
    return;
  }
  updateBusy.value = true;
  updateError.value = "";
  updateStatus.value = "Запуск установщика…";
  try {
    const res = parseUpdateResult(await Svc.InstallDownloadedUpdate());
    if (res && res.ok === false) {
      updateError.value = res.error || "Не удалось запустить установщик";
      updateStatus.value = updateError.value;
      showToast(updateError.value);
    } else {
      updateStatus.value = "Установщик запущен";
      showToast("Установщик обновления запущен");
    }
  } catch (e: any) {
    updateError.value = String(
      e?.message || e || "Не удалось установить обновление",
    );
    updateStatus.value = updateError.value;
    showToast(updateError.value);
  } finally {
    updateBusy.value = false;
  }
}
function onSidebarUpdateClick() {
  if (updateChecking.value || updateBusy.value) return;
  if (updatePhase.value === "downloading") return;
  if (!updateInfo.value) {
    void checkAppUpdate(true);
    return;
  }
  if (updatePhase.value === "done") {
    void installUpdate();
    return;
  }
  void startUpdateDownload();
}

// ---------- lifecycle ----------
let timer: number | undefined;
onMounted(async () => {
  window.addEventListener("keydown", onGlobalKey);
  window.addEventListener("dragover", onDragPointer, true);
  window.addEventListener("pagehide", writeStateCacheNow);
  await refresh();
  await ensureHistory();
  serverUrl.value = appState.value.serverUrl || serverUrl.value;
  if (!cashCourierId.value) cashCourierId.value = couriers.value[0]?.id || "";
  adminUnlocked.value = false;
  if (isAndroid) {
    try {
      await Svc.RequestNativePermissions();
    } catch {
      /* разрешения запрашиваются по возможности */
    }
  }
  void checkAppUpdate();
  timer = window.setInterval(async () => {
    await refresh();
    if (!cashCourierId.value && couriers.value.length)
      cashCourierId.value = couriers.value[0].id;
  }, 4000);
});
onUnmounted(() => {
  if (timer) clearInterval(timer);
  stopUpdatePolling();
  window.removeEventListener("pagehide", writeStateCacheNow);
  window.removeEventListener("keydown", onGlobalKey);
  window.removeEventListener("dragover", onDragPointer, true);
  stopDragAutoScroll();
});
function fmtTime(ms: number) {
  return ms
    ? new Date(ms).toLocaleTimeString("ru-RU", {
        hour: "2-digit",
        minute: "2-digit",
      })
    : "—";
}
function fmtDateTime(ms: number) {
  return ms
    ? new Date(ms).toLocaleString("ru-RU", {
        day: "2-digit",
        month: "2-digit",
        hour: "2-digit",
        minute: "2-digit",
      })
    : "—";
}
</script>

<template>
  <!-- ===== Загрузка состояния ===== -->
  <div v-if="!stateLoaded" class="auth-page">
    <section class="auth-simple">
      <p class="auth-lead">Загрузка данных<WaitDots /></p>
    </section>
  </div>

  <!-- ===== Вход / доступ ===== -->
  <div v-else-if="!appState.hasToken" class="auth-page">
    <button
      class="theme-toggle auth-toggle"
      :title="darkTheme ? 'Светлая тема' : 'Тёмная тема'"
      @click="darkTheme = !darkTheme"
    >
      <svg
        v-if="darkTheme"
        width="16"
        height="16"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
      >
        <circle cx="12" cy="12" r="4" />
        <path
          d="M12 2.5v2.2M12 19.3v2.2M4.3 4.3l1.6 1.6M18.1 18.1l1.6 1.6M2.5 12h2.2M19.3 12h2.2M4.3 19.7l1.6-1.6M18.1 5.9l1.6-1.6"
        />
      </svg>
      <svg
        v-else
        width="16"
        height="16"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="1.8"
        stroke-linecap="round"
        stroke-linejoin="round"
      >
        <path d="M20 14.5A8.5 8.5 0 0 1 9.5 4 8.5 8.5 0 1 0 20 14.5Z" />
      </svg>
    </button>

    <section class="auth-simple">
      <div class="brand auth-simple-brand">
        <span class="drop">
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.9"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path
              d="M12 2.7c3.2 3.8 6.3 7 6.3 11.1a6.3 6.3 0 0 1-12.6 0C5.7 9.7 8.8 6.5 12 2.7Z"
            />
            <path d="M9.2 14.2c.3 1.6 1.5 2.7 3.1 2.9" />
          </svg>
        </span>
        <div>
          <b>Доставка воды</b>
          <small>рабочее место</small>
        </div>
      </div>

      <div class="auth-switch" role="tablist">
        <button
          role="tab"
          :aria-selected="authMode === 'staff'"
          :class="{ active: authMode === 'staff' }"
          @click="
            authMode = 'staff';
            authError = '';
          "
        >
          Сотрудник
        </button>
        <button
          role="tab"
          :aria-selected="authMode === 'admin'"
          :class="{ active: authMode === 'admin' }"
          @click="
            authMode = 'admin';
            authError = '';
          "
        >
          Администратор
        </button>
      </div>

      <template v-if="authMode === 'staff'">
        <p class="auth-lead">Логин и пароль, которые выдал администратор.</p>
        <div class="field">
          <label for="auth-name">Логин</label>
          <input
            id="auth-name"
            v-model="reqName"
            class="inp auth-input"
            autocomplete="username"
            :disabled="authRequesting"
            @keyup.enter="loginStaff"
          />
        </div>
        <div class="field">
          <label for="auth-staff-pass">Пароль</label>
          <input
            id="auth-staff-pass"
            v-model="staffPassword"
            class="inp auth-input"
            type="password"
            autocomplete="current-password"
            :disabled="authRequesting"
            @keyup.enter="loginStaff"
          />
        </div>
        <button
          class="btn primary wide auth-submit"
          :disabled="authRequesting"
          @click="loginStaff"
        >
          <template v-if="authRequesting">Вхожу<WaitDots /></template>
          <template v-else>Войти</template>
        </button>
      </template>

      <template v-else>
        <p class="auth-lead">Логин и пароль администратора.</p>
        <div class="field">
          <label for="auth-login">Логин</label>
          <input
            id="auth-login"
            v-model="adminLogin"
            class="inp auth-input"
            autocomplete="username"
          />
        </div>
        <div class="field">
          <label for="auth-pass">Пароль</label>
          <input
            id="auth-pass"
            v-model="adminPassword"
            class="inp auth-input"
            type="password"
            autocomplete="current-password"
            @keyup.enter="loginAdmin"
          />
        </div>
        <button
          class="btn primary wide auth-submit"
          :disabled="authLoggingIn"
          @click="loginAdmin"
        >
          <template v-if="authLoggingIn">Вхожу<WaitDots /></template>
          <template v-else>Войти</template>
        </button>
      </template>

      <div v-if="authError" class="err">{{ authError }}</div>

      <details class="auth-conn">
        <summary>Настройки подключения</summary>
        <label class="lbl" for="auth-db">Строка подключения к базе</label>
        <div class="row">
          <input
            id="auth-db"
            v-model="serverUrl"
            class="inp"
            placeholder="оставьте пустым — встроенная БД"
          />
          <button class="btn ghost" @click="saveServer">Применить</button>
        </div>
        <p class="hint">
          Обычно не требуется: адрес облачной базы уже настроен в приложении.
        </p>
      </details>
    </section>
  </div>

  <!-- ===== Загрузка аккаунта (токен уже есть) ===== -->
  <div v-else-if="!me" class="auth-page">
    <section class="auth-simple">
      <p class="auth-lead">Загружаю данные аккаунта<WaitDots /></p>
      <button class="btn primary wide auth-submit" @click="refresh">
        Повторить
      </button>
    </section>
  </div>

  <!-- ===== Main app ===== -->
  <div v-else class="app shell">
    <aside class="sidebar">
      <div class="side-brand">
        <span class="drop">
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.9"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path
              d="M12 2.7c3.2 3.8 6.3 7 6.3 11.1a6.3 6.3 0 0 1-12.6 0C5.7 9.7 8.8 6.5 12 2.7Z"
            />
            <path d="M9.2 14.2c.3 1.6 1.5 2.7 3.1 2.9" />
          </svg>
        </span>
        <div class="side-brand-text">
          <b>Доставка воды</b>
          <small>рабочее место</small>
        </div>
      </div>

      <nav class="side-nav" aria-label="Разделы">
        <button
          class="nav-item"
          :class="{ active: tab === 'orders' }"
          title="Заказы"
          @click="tab = 'orders'"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.7"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <rect x="3.5" y="4" width="17" height="16" rx="3" />
            <path d="M8 9h8M8 13h8M8 17h5" />
          </svg>
          <span>Заказы</span>
        </button>
        <button
          v-if="isDispatcher"
          class="nav-item"
          :class="{ active: tab === 'planner' }"
          title="Планирование маршрутов по заказам дня"
          @click="tab = 'planner'"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.7"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <circle cx="6" cy="6" r="2.2" />
            <circle cx="18" cy="18" r="2.2" />
            <path d="M8.2 6H14a3 3 0 0 1 0 6h-4a3 3 0 0 0 0 6h5.8" />
          </svg>
          <span>Маршруты</span>
        </button>
        <button
          class="nav-item"
          :class="{ active: tab === 'addresses' }"
          title="Адреса"
          @click="tab = 'addresses'"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.7"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path d="M12 21s7-6.1 7-12A7 7 0 0 0 5 9c0 5.9 7 12 7 12Z" />
            <circle cx="12" cy="9" r="2.4" />
          </svg>
          <span>Адреса</span>
          <span class="nav-count">{{ addresses.length }}</span>
        </button>
        <button
          class="nav-item"
          :class="{ active: tab === 'cash' }"
          title="Касса и зарплата"
          @click="tab = 'cash'"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.7"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <rect x="3" y="6" width="18" height="13" rx="3" />
            <path d="M16 12h5v3h-5a1.5 1.5 0 0 1 0-3Z" />
          </svg>
          <span>Касса</span>
        </button>
        <button
          class="nav-item"
          :class="{ active: tab === 'reports' }"
          title="Отчёты"
          @click="tab = 'reports'"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.7"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path d="M4 20V11M10 20V4M16 20v-7M21 20H3" />
          </svg>
          <span>Отчёты</span>
        </button>
        <button
          v-if="isDispatcher"
          class="nav-item"
          :class="{ active: tab === 'calls' }"
          title="Общая история звонков"
          @click="tab = 'calls'"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.7"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path
              d="M5 4h4l2 5-2.5 1.5a12 12 0 0 0 5 5L15 13l5 2v4a1 1 0 0 1-1 1C10.6 20 4 13.4 4 5a1 1 0 0 1 1-1Z"
            />
          </svg>
          <span>Звонки</span>
        </button>
        <button
          v-if="isAdmin"
          class="nav-item"
          :class="{ active: tab === 'admin' }"
          title="Заявки и сотрудники"
          @click="openAdminTab"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.7"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <circle cx="9" cy="8" r="3.4" />
            <path
              d="M2.8 19.5c.7-3.3 3.1-5.3 6.2-5.3s5.5 2 6.2 5.3M18.5 8v6M15.5 11h6"
            />
          </svg>
          <span>Заявки</span>
        </button>
        <button
          v-if="isDispatcher"
          class="nav-item"
          :class="{ active: tab === 'settings' }"
          title="Настройки"
          @click="
            tab = 'settings';
            fillSettingsForm();
          "
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.7"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path d="M4 7h9M18 7h2M4 17h2M11 17h9" />
            <circle cx="15.5" cy="7" r="2.2" />
            <circle cx="7.5" cy="17" r="2.2" />
          </svg>
          <span>Настройки</span>
        </button>
      </nav>

      <div class="side-bottom">
        <button
          class="sync-pill"
          :class="{
            warn: appState.pendingCount > 0,
            err: !!appState.lastError,
          }"
          :title="appState.lastError || 'Синхронизировать с базой'"
          :aria-busy="syncing"
          @click="doSync"
        >
          <span
            class="dot"
            :class="{
              ok: !appState.lastError && appState.lastSyncAt,
              warn: appState.pendingCount > 0 || appState.lastError,
            }"
          ></span>
          <span class="sync-label">
            <template v-if="syncing">Синхронизация<WaitDots /></template>
            <template v-else>{{
              appState.lastError
                ? "Нет связи"
                : appState.pendingCount
                  ? "Очередь " + appState.pendingCount
                  : "Сохранено"
            }}</template>
          </span>
          <svg
            class="sync-ico"
            :class="{ spin: syncing }"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path d="M20 11a8 8 0 1 0-2.3 5.7" />
            <path d="M20 5v6h-6" />
          </svg>
        </button>
        <button
          class="sync-pill update-pill"
          :class="{ warn: !!updateInfo || updatePhase === 'error' }"
          :disabled="
            updateChecking || updateBusy || updatePhase === 'downloading'
          "
          :title="
            updateInfo
              ? updatePhase === 'done'
                ? `Установить обновление ${updateInfo.versionName || ''}`
                : `Скачать обновление ${updateInfo.versionName || ''}`
              : 'Проверить обновления'
          "
          @click="onSidebarUpdateClick"
        >
          <span
            class="dot"
            :class="{
              ok: updatePhase === 'done',
              warn: !!updateInfo && updatePhase !== 'done',
            }"
          ></span>
          <span class="sync-label">
            <template v-if="updateChecking">Проверка<WaitDots /></template>
            <template v-else-if="updateBusy">Установка<WaitDots /></template>
            <template v-else-if="updatePhase === 'downloading'"
              >Загрузка {{ updateProgressPercent() }}%</template
            >
            <template v-else-if="updatePhase === 'done' && updateInfo"
              >Установить {{ updateInfo.versionName || "обновление" }}</template
            >
            <template v-else-if="updateInfo"
              >{{
                updatePhase === "error" && updateDownload.downloaded > 0
                  ? "Продолжить загрузку"
                  : "Скачать обновление"
              }}
              {{ updateInfo.versionName || "" }}</template
            >
            <template v-else>Проверить обновления</template>
          </span>
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path d="M12 4v11" />
            <path d="M7.5 10.5 12 15l4.5-4.5" />
            <path d="M5 19h14" />
          </svg>
        </button>
        <div class="side-user">
          <span class="avatar">{{
            (me.name || "?").slice(0, 1).toUpperCase()
          }}</span>
          <div class="side-user-text">
            <b>{{ me.name }}</b>
            <small>{{
              (me.roles || []).map((r: string) => roleLabels[r] || r).join(", ")
            }}</small>
          </div>
          <button class="icon-btn" title="Выйти" @click="logout">
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M10 5H6a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h4" />
              <path d="M15 8l4 4-4 4M19 12H9" />
            </svg>
          </button>
        </div>
      </div>
    </aside>

    <div class="workspace">
      <div v-if="updateInfo" class="update-banner">
        <span class="update-text">
          Доступно обновление
          <b>{{ updateInfo.versionName || "приложения" }}</b>
          <template v-if="updateError">
            — <span class="update-error">{{ updateError }}</span></template
          >
        </span>
        <div
          v-if="
            updatePhase === 'downloading' ||
            updatePhase === 'done' ||
            updatePhase === 'error'
          "
          class="update-progress-wrap"
        >
          <div class="update-progress">
            <div
              class="update-progress-bar"
              :style="{ width: updateProgressPercent() + '%' }"
            ></div>
          </div>
          <span class="update-progress-text">
            <template v-if="updatePhase === 'done'">
              Скачано
              {{
                fmtUpdateBytes(
                  updateDownload.total || updateDownload.downloaded,
                )
              }}
            </template>
            <template v-else>
              Скачано {{ fmtUpdateBytes(updateDownload.downloaded) }}
              <template v-if="updateDownload.total">
                из {{ fmtUpdateBytes(updateDownload.total) }}
              </template>
              · {{ updateProgressPercent() }}%
            </template>
          </span>
        </div>
        <button
          v-if="updatePhase === 'done'"
          class="btn small primary"
          :disabled="updateBusy"
          @click="installUpdate"
        >
          <template v-if="updateBusy">Запуск<WaitDots /></template>
          <template v-else>Установить</template>
        </button>
        <button
          v-else
          class="btn small primary"
          :disabled="
            updatePhase === 'downloading' || updateBusy || updateChecking
          "
          @click="startUpdateDownload"
        >
          <template v-if="updatePhase === 'downloading'"
            >Загрузка {{ updateProgressPercent() }}%</template
          >
          <template
            v-else-if="updatePhase === 'error' && updateDownload.downloaded > 0"
            >Продолжить загрузку</template
          >
          <template v-else>Скачать обновление</template>
        </button>
        <button
          class="btn small ghost"
          :disabled="updatePhase === 'downloading'"
          @click="updateInfo = null"
        >
          Позже
        </button>
      </div>
      <!-- ===== Orders / Kanban ===== -->
      <main v-if="tab === 'orders'" class="board-wrap">
        <div class="orders-head">
          <div>
            <h1>Заказы</h1>
            <p class="orders-sub">
              {{ fmtDate(activeDate) }} · {{ boardVisibleCount }} на день
            </p>
          </div>
          <div class="orders-actions">
            <button
              v-if="isDispatcher"
              class="btn ghost"
              @click="tab = 'planner'"
            >
              Маршруты
            </button>
            <button
              class="btn primary"
              title="Новый заказ (F8)"
              @click="openNewOrder"
            >
              + Новый заказ
            </button>
          </div>
        </div>
        <div v-if="!isDispatcher" class="err">
          Ваша роль не позволяет управлять заказами.
        </div>
        <div class="board-tools">
          <input
            v-model="boardSearch"
            class="inp board-search"
            placeholder="Поиск: адрес, телефон, район…"
          />
          <button
            v-if="boardSearch"
            class="btn small ghost"
            @click="boardSearch = ''"
          >
            Сбросить
          </button>
          <div v-if="dragId" class="drag-banner">
            <template v-if="dragCount > 1">
              Тянете <b>{{ dragCount }} заказов</b> — отпустите на имя курьера в
              панели справа, в столбик курьера или на карточку, чтобы вставить
              группу перед ней
            </template>
            <template v-else>
              Тянете <b>«{{ dragAddress }}»</b> — отпустите на имя курьера в
              панели справа или в столбик курьера, на карточку — вставить перед
              ней в маршруте
            </template>
          </div>
          <template v-else-if="!selectedOrderIds.length && isDispatcher">
            <button
              class="btn small ghost"
              title="Выделить все заказы на этом дне"
              @click="selectAllVisible"
            >
              Выбрать всё
            </button>
            <button
              class="btn small ghost"
              title="Упорядочить столбики по районам"
              @click="sortBoardByDistrict"
            >
              ⇅ По районам
            </button>
            <button
              class="btn small ghost"
              title="Выделить все заказы выбранного района на этом дне"
              @click="openDistrictPicker"
            >
              По району…
            </button>
          </template>
          <div v-else-if="selectedOrderIds.length" class="selection-bar">
            <span class="sel-count">Выбрано: {{ selectedCount }}</span>
            <span class="muted" style="font-size: 12px">Переместить:</span>
            <button
              v-for="c in boardCouriers"
              :key="c.id"
              class="btn small ghost"
              @click="moveOrdersTo(selectedOrderIds.slice(), c.id)"
            >
              → {{ c.name }}
            </button>
            <button
              class="btn small ghost"
              @click="moveOrdersTo(selectedOrderIds.slice(), 'pool')"
            >
              В «Адреса»
            </button>
            <button class="btn small ghost" @click="openMoveDayModal">
              На день…
            </button>
            <button
              class="btn small ghost"
              :disabled="!selectedDeliveredCount"
              @click="returnSelectedToWork"
            >
              ↩ В неотвезённые
            </button>
            <button
              class="btn small ghost"
              :disabled="!selectedCanDeliverCount"
              @click="markSelectedDelivered"
            >
              ✓ Доставлено
            </button>
            <button class="btn small" @click="clearSelection">
              Снять выбор
            </button>
            <button class="btn small ghost" @click="selectAllVisible">
              Выделить всё
            </button>
            <button class="btn small ghost" @click="openDistrictPicker">
              По району…
            </button>
            <button class="btn small ghost" @click="sortBoardByDistrict">
              ⇅ По районам
            </button>
          </div>
        </div>
        <div
          ref="boardEl"
          class="board"
          :class="{
            'is-dragging': !!dragId,
            'has-selection': selectedOrderIds.length > 0,
          }"
        >
          <section
            v-if="poolOrders.length || dragId"
            class="col"
            :class="{ over: overCol === 'pool' }"
            @dragover.prevent="onColDragOver('pool')"
            @dragleave.self="overCol = null"
            @drop.prevent="onDropCol('pool')"
          >
            <div class="col-head">
              <span class="col-title">Новые заказы</span
              ><span class="col-count">{{ poolOrders.length }}</span>
              <button
                v-if="poolOrders.length"
                class="btn small ghost sort-col-btn"
                title="Упорядочить столбик по районам"
                @click="sortColumnByDistrict(null)"
              >
                ⇅
              </button>
            </div>
            <div class="col-stats">
              <span
                >Заказов <b>{{ poolStats.count }}</b></span
              >
              <span
                >Бутылей <b>{{ poolStats.bottles }}</b></span
              >
              <span
                >Сумма
                <b>{{ poolStats.sum.toLocaleString("ru-RU") }} ₽</b></span
              >
              <span
                >Доставлено
                <b>{{ poolStats.delivered }}/{{ poolStats.count }}</b></span
              >
            </div>
            <div
              class="cards"
              @dragover.prevent.stop="onCardsDragOver($event, 'pool')"
              @drop.prevent.stop="onDropCol('pool')"
            >
              <template v-for="(o, oi) in poolOrders" :key="o.id">
                <div
                  v-if="
                    dragId && overCardId === o.id && !dragIds.includes(o.id)
                  "
                  class="card-skeleton"
                >
                  <span class="sk-seq">{{
                    dragCount > 1 ? dragCount : oi + 1
                  }}</span>
                  <span class="sk-text">{{
                    dragCount > 1
                      ? dragCount + " заказов — вставить сюда"
                      : "сюда — " + dragAddress
                  }}</span>
                </div>
                <div
                  class="card compact"
                  :class="[
                    orderCardClass(o),
                    {
                      dragging: dragId === o.id,
                      selected: selectedOrderIds.includes(o.id),
                      'group-drag': dragCount > 1 && dragIds.includes(o.id),
                    },
                  ]"
                  :data-card-id="o.id"
                  :draggable="isMovable(o)"
                  @dragstart="onDragStart($event, o.id)"
                  @dragend="onDragEnd"
                  @drop.prevent.stop="onDropOnCard(o)"
                  @click="onCardClick($event, o)"
                  @contextmenu.prevent="openCardMenu($event, o)"
                >
                  <div class="card-top">
                    <input
                      v-if="isMovable(o)"
                      type="checkbox"
                      class="card-check"
                      :checked="selectedOrderIds.includes(o.id)"
                      title="Выбрать для групповых действий (Ctrl+клик, Shift+диапазон)"
                      @click.stop
                      @change="toggleSelect(o.id)"
                    />
                    <span class="addr">{{ o.addressText }}</span>
                    <span class="card-inline-meta">
                      <template v-if="inlineBottlesId === o.id">
                        <input
                          v-model.number="inlineBottlesVal"
                          type="number"
                          min="0"
                          class="bottles-inline-inp"
                          @click.stop
                          @mousedown.stop
                          @dblclick.stop
                          @keydown.enter.prevent="commitBottles(o)"
                          @keydown.esc.prevent="cancelEditBottles"
                          @blur="commitBottles(o)"
                        />
                        <span class="bottles-unit">бут.</span>
                      </template>
                      <button
                        v-else-if="isSelectable(o)"
                        type="button"
                        class="bottles-inline-btn"
                        title="Нажмите, чтобы изменить количество бутылей"
                        @click.stop="startEditBottles(o)"
                        @mousedown.stop
                        @dblclick.stop
                      >
                        <b>{{ o.bottles }} бут.</b>
                      </button>
                      <b v-else>{{ o.bottles }} бут.</b>
                      <span class="card-price">{{ orderAmountLabel(o) }}</span>
                      <span
                        v-if="orderDistrict(o)"
                        class="district-tag"
                        :title="'Район: ' + orderDistrict(o)"
                        >· {{ orderDistrict(o) }}</span
                      >
                    </span>
                    <button
                      v-if="isDispatcher && isMovable(o)"
                      type="button"
                      class="card-transfer-btn"
                      title="Передать курьеру или в «Новые заказы»"
                      aria-label="Передать заказ"
                      @click.stop="openTransfer(o)"
                      @mousedown.stop
                      @dblclick.stop
                    >
                      <svg
                        width="14"
                        height="14"
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="1.9"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                      >
                        <path d="M5 12h14M13 6l6 6-6 6" />
                      </svg>
                    </button>
                    <span
                      v-if="o.status === 'delivered'"
                      class="delivered-inline"
                    >
                      <svg
                        width="13"
                        height="13"
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="2.4"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                      >
                        <path d="m5 12.5 4.5 4.5L19 7.5" />
                      </svg>
                    </span>
                    <span
                      v-else
                      class="st-dot"
                      :class="'st-' + o.status"
                      :title="statusLabels[o.status] || o.status"
                    ></span>
                  </div>
                  <div
                    v-if="
                      o.deposit ||
                      o.pumpQty ||
                      o.kind === 'exchange' ||
                      o.payment === 'terminal'
                    "
                    class="card-extra"
                  >
                    <span v-if="o.kind === 'exchange'" class="card-tag"
                      >обмен</span
                    >
                    <span
                      v-if="o.payment === 'terminal'"
                      class="card-tag pay-tag"
                      >Терминал</span
                    >
                    <span v-if="o.deposit" class="card-tag"
                      >залог {{ o.deposit }} ₽</span
                    >
                    <span
                      v-if="o.pumpQty"
                      class="card-tag"
                      :title="pumpName(o.pumpId)"
                      >+ помпа {{ o.pumpQty }}</span
                    >
                  </div>
                  <div v-if="o.note" class="card-note">{{ o.note }}</div>
                </div>
              </template>
              <div v-if="!poolOrders.length" class="empty-col">
                Нет нераспределённых заказов
              </div>
              <div
                v-if="dragId && overCol === 'pool' && !overCardId"
                class="card-skeleton end"
              >
                <span class="sk-seq">{{
                  dragCount > 1 ? dragCount : poolOrders.length + 1
                }}</span>
                <span class="sk-text"
                  >Отпустите сюда —
                  {{
                    dragCount > 1
                      ? dragCount + " заказов в «Адреса»"
                      : "«Адреса» (снять с курьера)"
                  }}</span
                >
              </div>
            </div>
          </section>

          <section
            v-for="c in shownBoardCouriers"
            :key="c.id"
            class="col"
            :class="{ over: overCol === c.id }"
            @dragover.prevent="onColDragOver(c.id)"
            @dragleave.self="overCol = null"
            @drop.prevent="onDropCol(c.id)"
          >
            <div class="col-head">
              <span class="avatar">{{ c.name.slice(0, 1) }}</span>
              <span class="col-title">{{ c.name }}</span>
              <span class="col-count">{{ colOrders(c.id).length }}</span>
              <button
                v-if="colOrders(c.id).length"
                class="btn small ghost sort-col-btn"
                title="Упорядочить столбик по районам"
                @click="sortColumnByDistrict(c.id)"
              >
                ⇅
              </button>
              <button
                v-if="isDispatcher"
                class="btn small ghost batch-cfg-btn"
                :class="{ 'has-limit': courierBatchLimit(c.id) > 0 }"
                :title="
                  courierBatchLimit(c.id) > 0
                    ? 'Лимит показа: по ' + courierBatchLimit(c.id) + ' заказов'
                    : 'Лимит показа: все заказы'
                "
                @click="openBatchLimitModal(c)"
              >
                <svg
                  width="14"
                  height="14"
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
                <span v-if="courierBatchLimit(c.id) > 0" class="batch-badge">
                  {{ courierBatchLimit(c.id) }}
                </span>
              </button>
              <button
                class="btn small send-btn"
                :class="{ ready: colPending(c.id) > 0 }"
                :disabled="colPending(c.id) === 0"
                :title="
                  courierBatchLimit(c.id) > 0
                    ? 'Все отправленные заказы загружаются курьеру сразу и показываются партиями по ' +
                      courierBatchLimit(c.id) +
                      ' шт.'
                    : 'Курьер видит все отправленные ему заказы сразу.'
                "
                @click="sendColumn(c.id)"
              >
                {{
                  colPending(c.id)
                    ? "Отправить (" + colPending(c.id) + ")"
                    : colActive(c.id)
                      ? "У курьера (" + colActive(c.id) + ")"
                      : "Отправлено"
                }}
              </button>
            </div>
            <div class="col-stats">
              <span
                >Заказов <b>{{ courierStats[c.id].count }}</b></span
              >
              <span
                >Бутылей <b>{{ courierStats[c.id].bottles }}</b></span
              >
              <span
                >Сумма
                <b
                  >{{ courierStats[c.id].sum.toLocaleString("ru-RU") }} ₽</b
                ></span
              >
              <span
                >Доставлено
                <b
                  >{{ courierStats[c.id].delivered }}/{{
                    courierStats[c.id].count
                  }}</b
                ></span
              >
            </div>
            <div
              class="cards"
              @dragover.prevent.stop="onCardsDragOver($event, c.id)"
              @drop.prevent.stop="onDropCol(c.id)"
            >
              <template v-for="(o, oi) in colOrders(c.id)" :key="o.id">
                <div
                  v-if="
                    dragId && overCardId === o.id && !dragIds.includes(o.id)
                  "
                  class="card-skeleton"
                >
                  <span class="sk-seq">{{
                    dragCount > 1 ? dragCount : oi + 1
                  }}</span>
                  <span class="sk-text">{{
                    dragCount > 1
                      ? dragCount + " заказов — вставить сюда"
                      : "сюда — " + dragAddress
                  }}</span>
                </div>
                <div
                  class="card compact"
                  :class="[
                    orderCardClass(o),
                    {
                      dragging: dragId === o.id,
                      selected: selectedOrderIds.includes(o.id),
                      'group-drag': dragCount > 1 && dragIds.includes(o.id),
                    },
                  ]"
                  :data-card-id="o.id"
                  :draggable="isMovable(o)"
                  @dragstart="onDragStart($event, o.id)"
                  @dragend="onDragEnd"
                  @drop.prevent.stop="onDropOnCard(o)"
                  @click="onCardClick($event, o)"
                  @contextmenu.prevent="openCardMenu($event, o)"
                >
                  <div class="card-top">
                    <input
                      v-if="isMovable(o)"
                      type="checkbox"
                      class="card-check"
                      :checked="selectedOrderIds.includes(o.id)"
                      title="Выбрать для групповых действий (Ctrl+клик, Shift+диапазон)"
                      @click.stop
                      @change="toggleSelect(o.id)"
                    />
                    <span class="seq" :title="'Порядок объезда: ' + (oi + 1)">{{
                      oi + 1
                    }}</span>
                    <span class="addr">{{ o.addressText }}</span>
                    <span class="card-inline-meta">
                      <template v-if="inlineBottlesId === o.id">
                        <input
                          v-model.number="inlineBottlesVal"
                          type="number"
                          min="0"
                          class="bottles-inline-inp"
                          @click.stop
                          @mousedown.stop
                          @dblclick.stop
                          @keydown.enter.prevent="commitBottles(o)"
                          @keydown.esc.prevent="cancelEditBottles"
                          @blur="commitBottles(o)"
                        />
                        <span class="bottles-unit">бут.</span>
                      </template>
                      <button
                        v-else-if="isSelectable(o)"
                        type="button"
                        class="bottles-inline-btn"
                        title="Нажмите, чтобы изменить количество бутылей"
                        @click.stop="startEditBottles(o)"
                        @mousedown.stop
                        @dblclick.stop
                      >
                        <b>{{ o.bottles }} бут.</b>
                      </button>
                      <b v-else>{{ o.bottles }} бут.</b>
                      <span class="card-price">{{ orderAmountLabel(o) }}</span>
                      <span
                        v-if="orderDistrict(o)"
                        class="district-tag"
                        :title="'Район: ' + orderDistrict(o)"
                        >· {{ orderDistrict(o) }}</span
                      >
                    </span>
                    <button
                      v-if="isDispatcher && isMovable(o)"
                      type="button"
                      class="card-transfer-btn"
                      title="Передать курьеру или в «Новые заказы»"
                      aria-label="Передать заказ"
                      @click.stop="openTransfer(o)"
                      @mousedown.stop
                      @dblclick.stop
                    >
                      <svg
                        width="14"
                        height="14"
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="1.9"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                      >
                        <path d="M5 12h14M13 6l6 6-6 6" />
                      </svg>
                    </button>
                    <span
                      v-if="o.status === 'delivered'"
                      class="delivered-inline"
                    >
                      <svg
                        width="13"
                        height="13"
                        viewBox="0 0 24 24"
                        fill="none"
                        stroke="currentColor"
                        stroke-width="2.4"
                        stroke-linecap="round"
                        stroke-linejoin="round"
                      >
                        <path d="m5 12.5 4.5 4.5L19 7.5" />
                      </svg>
                    </span>
                    <span
                      v-else
                      class="st-dot"
                      :class="'st-' + o.status"
                      :title="statusLabels[o.status] || o.status"
                    ></span>
                  </div>
                  <div
                    v-if="
                      o.deposit ||
                      o.pumpQty ||
                      o.kind === 'exchange' ||
                      o.payment === 'terminal'
                    "
                    class="card-extra"
                  >
                    <span v-if="o.kind === 'exchange'" class="card-tag"
                      >обмен</span
                    >
                    <span
                      v-if="o.payment === 'terminal'"
                      class="card-tag pay-tag"
                      >Терминал</span
                    >
                    <span v-if="o.deposit" class="card-tag"
                      >залог {{ o.deposit }} ₽</span
                    >
                    <span
                      v-if="o.pumpQty"
                      class="card-tag"
                      :title="pumpName(o.pumpId)"
                      >+ помпа {{ o.pumpQty }}</span
                    >
                  </div>
                  <div v-if="o.note" class="card-note">{{ o.note }}</div>
                </div>
              </template>
              <div v-if="!colOrders(c.id).length" class="empty-col">
                Перетащите сюда заказы
              </div>
              <div
                v-if="dragId && overCol === c.id && !overCardId"
                class="card-skeleton end"
              >
                <span class="sk-seq">{{
                  dragCount > 1 ? dragCount : colOrders(c.id).length + 1
                }}</span>
                <span class="sk-text"
                  >Отпустите сюда —
                  {{
                    dragCount > 1
                      ? dragCount + " заказов, в конец маршрута"
                      : c.name + ", в конец маршрута"
                  }}</span
                >
              </div>
            </div>
          </section>
          <div
            v-if="!shownBoardCouriers.length && !poolOrders.length"
            class="empty-board"
          >
            На этот день заказов нет. Нажмите «Новый заказ», чтобы добавить.
          </div>
        </div>
        <div
          v-if="dragId && dragTargetOptions.length"
          class="drag-transfer-panel"
          @dragover.prevent.stop
          @drop.prevent.stop
        >
          <div class="dtp-title">
            Передать{{ dragCount > 1 ? ` (${dragCount})` : "" }}
          </div>
          <button
            v-for="t in dragTargetOptions"
            :key="t.key"
            type="button"
            class="dtp-chip"
            :class="{ over: dragDropTarget === t.key, pool: t.pool }"
            @dragover.prevent.stop="setDragDropTarget(t.key)"
            @dragleave="clearDragDropTarget(t.key)"
            @drop.prevent.stop="onDropOnTransferTarget(t.key)"
          >
            <span v-if="!t.pool" class="avatar">{{ t.initial }}</span>
            <span v-else class="avatar avatar-pool">—</span>
            <span class="dtp-name">{{ t.name }}</span>
          </button>
        </div>
      </main>

      <!-- ===== Addresses ===== -->
      <main v-if="tab === 'addresses'" class="page">
        <div class="page-head">
          <input
            v-model="addrSearch"
            class="inp wide"
            placeholder="Поиск по адресу, телефону, синониму, району…"
          />
          <button
            class="btn primary"
            :disabled="selectedAddrIds.length < 2"
            @click="openMergeModal"
          >
            Объединить выбранные ({{ selectedAddrIds.length }})
          </button>
          <button
            v-if="selectedAddrIds.length"
            class="btn ghost"
            @click="selectedAddrIds = []"
          >
            Снять выбор
          </button>
          <button class="btn ghost" @click="openAddress(null)">+ Адрес</button>
        </div>
        <table class="grid">
          <thead>
            <tr>
              <th style="width: 34px"></th>
              <th>Адрес</th>
              <th>Район</th>
              <th>Цена</th>
              <th>Телефоны</th>
              <th>Синонимы</th>
              <th>Метки</th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="a in filteredAddresses"
              :key="a.id"
              :class="{ picked: selectedAddrIds.includes(a.id) }"
              @click="openAddress(a)"
            >
              <td @click.stop>
                <input
                  type="checkbox"
                  :checked="selectedAddrIds.includes(a.id)"
                  @change="toggleAddrSelect(a.id)"
                />
              </td>
              <td>
                <b>{{ a.canonical }}</b>
              </td>
              <td>{{ districtName(a.districtId) || "—" }}</td>
              <td>{{ addressPriceText(a) }}</td>
              <td>{{ (a.phones || []).join(", ") || "—" }}</td>
              <td class="muted">
                {{ (a.aliases || []).slice(0, 3).join("; ") }}
              </td>
              <td>
                <span v-if="a.isOrg" class="tag org">Организация</span>
                <span v-if="a.isPermanent" class="tag">Постоянный</span>
              </td>
            </tr>
          </tbody>
        </table>
        <div v-if="!filteredAddresses.length" class="empty-col">
          Ничего не найдено
        </div>
      </main>

      <!-- ===== Cash ===== -->
      <main v-if="tab === 'cash'" class="page">
        <div class="page-head">
          <label class="lbl inline">Курьер</label>
          <select v-model="cashCourierId" class="inp">
            <option v-for="c in couriers" :key="c.id" :value="c.id">
              {{ c.name }}
            </option>
          </select>
          <label class="lbl inline">Дата</label>
          <input
            v-model="cashDate"
            type="date"
            class="inp"
            @change="normalizeCashDate"
          />
          <div class="cash-rate-edit">
            <label class="lbl inline">Ставка курьера</label>
            <input
              v-model.number="cashRate"
              type="number"
              min="0"
              step="1"
              class="inp cash-rate-inp"
              :disabled="!isDispatcher"
            />
            <span class="muted" style="font-size: 12px">₽/бут</span>
            <button
              class="btn small primary"
              :disabled="
                !isDispatcher ||
                !cashCourier ||
                Number(cashRate) === cashCalc.rate
              "
              @click="saveCourierRate"
            >
              Сохранить
            </button>
          </div>
        </div>
        <div v-if="cashCourier" class="cash-cards">
          <div class="stat">
            <small>Доставлено бутылей</small><b>{{ cashCalc.bottles }}</b>
          </div>
          <div class="stat main">
            <small>Касса (наличные)</small><b>{{ cashCalc.cash }} ₽</b>
          </div>
          <div class="stat">
            <small>Наличные за воду</small><b>{{ cashCalc.revenue }} ₽</b>
          </div>
          <div class="stat">
            <small>Залог наличными</small><b>{{ cashCalc.depositCash }} ₽</b>
          </div>
          <div class="stat">
            <small>Безнал</small><b>{{ cashCalc.cashless }} ₽</b>
          </div>
          <div class="stat">
            <small>Терминал</small><b>{{ cashCalc.terminal }} ₽</b>
          </div>
          <div class="stat">
            <small>Траты</small><b>{{ negMoney(cashCalc.expenseSum) }}</b>
          </div>
          <div class="stat">
            <small>Ставка</small><b>{{ cashCalc.rate }} ₽/бут</b>
          </div>
          <div class="stat">
            <small>Вычеты</small><b>{{ negMoney(cashCalc.deductionSum) }}</b>
          </div>
          <div class="stat main">
            <small>Зарплата</small><b>{{ cashCalc.salary }} ₽</b>
          </div>
          <div
            class="stat main handover"
            title="Касса (наличные) минус зарплата курьера. Если отрицательно — фирма должна курьеру"
          >
            <small>К сдаче (касса − зарплата)</small
            ><b>{{ cashCalc.handover }} ₽</b>
          </div>
        </div>
        <div v-if="cashCourier" class="cash-cols">
          <div class="panel">
            <h3>Доставленные заказы ({{ cashOrders.length }})</h3>
            <div v-for="o in cashOrders" :key="o.id" class="cash-row">
              <span
                ><b>{{ o.addressText }}</b> · {{ o.bottles }} бут.<template
                  v-if="o.pumpQty"
                >
                  · помпа ×{{ o.pumpQty }}</template
                >
                · {{ paymentLabels[o.payment] }}</span
              >
              <span
                >{{ o.priceTotal }} ₽<template v-if="o.deposit">
                  + залог {{ o.deposit }} ₽</template
                ></span
              >
            </div>
            <div v-if="!cashOrders.length" class="empty-col">
              За этот день доставленных заказов нет
            </div>
          </div>
          <div class="panel">
            <h3>Траты курьера</h3>
            <div v-for="e in cashCalc.expenses" :key="e.id" class="cash-row">
              <span>{{ e.purpose }}</span
              ><span>−{{ e.amount }} ₽</span>
            </div>
            <div class="row">
              <input
                v-model="expenseAmount"
                type="number"
                class="inp small"
                placeholder="Сумма"
              />
              <input
                v-model="expensePurpose"
                class="inp"
                placeholder="Например, заправка"
              />
              <button class="btn primary" @click="addExpense">Добавить</button>
            </div>
            <h3 style="margin-top: 18px">Вычеты из зарплаты</h3>
            <div v-for="d in cashCalc.deductions" :key="d.id" class="cash-row">
              <span>{{ d.comment || "вычет" }}</span
              ><span>−{{ d.amount }} ₽</span>
            </div>
            <div class="row">
              <input
                v-model="deductionAmount"
                type="number"
                class="inp small"
                placeholder="Сумма"
              />
              <input
                v-model="deductionComment"
                class="inp"
                placeholder="Комментарий"
              />
              <button
                class="btn primary"
                :disabled="!isDispatcher"
                @click="addDeduction"
              >
                Добавить
              </button>
            </div>
          </div>
        </div>
      </main>

      <!-- ===== Reports ===== -->
      <main v-if="tab === 'reports'" class="page">
        <div class="page-head">
          <div class="seg">
            <button
              class="seg-btn"
              :class="{ on: reportPeriod === 'day' }"
              @click="reportPeriod = 'day'"
            >
              День
            </button>
            <button
              class="seg-btn"
              :class="{ on: reportPeriod === 'week' }"
              @click="reportPeriod = 'week'"
            >
              Неделя
            </button>
            <button
              class="seg-btn"
              :class="{ on: reportPeriod === 'month' }"
              @click="reportPeriod = 'month'"
            >
              Месяц
            </button>
          </div>
          <input
            v-model="reportDate"
            type="date"
            class="inp"
            @change="normalizeReportDate"
          />
          <span class="muted" style="font-size: 12px"
            >{{ fmtDateRu(report.from) }} — {{ fmtDateRu(report.to) }}</span
          >
        </div>
        <div class="cash-cards">
          <div class="stat">
            <small>Доставлено заказов</small><b>{{ report.orders }}</b>
          </div>
          <div class="stat">
            <small>Бутылей</small><b>{{ report.bottles }}</b>
          </div>
          <div class="stat main">
            <small>Выручка</small><b>{{ report.revenue }} ₽</b>
          </div>
          <div class="stat">
            <small>Наличные</small><b>{{ report.cash }} ₽</b>
          </div>
          <div class="stat">
            <small>Безнал</small><b>{{ report.cashless }} ₽</b>
          </div>
          <div class="stat">
            <small>Терминал</small><b>{{ report.terminal }} ₽</b>
          </div>
          <div class="stat">
            <small>Залоги</small><b>{{ report.deposits }} ₽</b>
          </div>
          <div class="stat">
            <small>Траты</small><b>{{ negMoney(report.expenseSum) }}</b>
          </div>
          <div class="stat">
            <small>Зарплаты</small><b>{{ negMoney(report.salary) }}</b>
          </div>
          <div class="stat main">
            <small>Прибыль</small><b>{{ report.profit }} ₽</b>
          </div>
        </div>
        <div class="cash-cols">
          <div class="panel">
            <h3>По курьерам</h3>
            <table class="grid">
              <thead>
                <tr>
                  <th>Курьер</th>
                  <th>Заказов</th>
                  <th>Бутылей</th>
                  <th>Выручка</th>
                  <th>Зарплата</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="r in report.courierRows" :key="r.id">
                  <td>
                    <b>{{ r.name }}</b>
                  </td>
                  <td>{{ r.orders }}</td>
                  <td>{{ r.bottles }}</td>
                  <td>{{ r.revenue }} ₽</td>
                  <td>{{ r.salary }} ₽</td>
                </tr>
              </tbody>
            </table>
            <div v-if="!report.courierRows.length" class="empty-col">
              За период доставленных заказов нет
            </div>
          </div>
          <div class="panel">
            <h3>По районам</h3>
            <table class="grid">
              <thead>
                <tr>
                  <th>Район</th>
                  <th>Заказов</th>
                  <th>Бутылей</th>
                  <th>Выручка</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="r in report.districtRows" :key="r.name">
                  <td>
                    <b>{{ r.name }}</b>
                  </td>
                  <td>{{ r.orders }}</td>
                  <td>{{ r.bottles }}</td>
                  <td>{{ r.revenue }} ₽</td>
                </tr>
              </tbody>
            </table>
            <div v-if="!report.districtRows.length" class="empty-col">
              Нет данных
            </div>
          </div>
        </div>
      </main>

      <!-- ===== Calls: shared history ===== -->
      <main v-if="tab === 'calls' && isDispatcher" class="page">
        <div class="page-head">
          <h2>Звонки</h2>
          <button
            class="btn ghost"
            :disabled="callsRefreshing"
            @click="refreshCalls()"
          >
            <template v-if="callsRefreshing">Обновляю<WaitDots /></template>
            <template v-else>Обновить</template>
          </button>
          <span class="muted" style="font-size: 12px"
            >Общая история звонков со всех устройств админов и диспетчеров;
            автообновление раз в 5 минут</span
          >
        </div>
        <div class="calls-tools">
          <input
            v-model="callsSearch"
            class="inp wide"
            placeholder="Поиск: номер, имя, сотрудник…"
          />
          <div class="seg">
            <button
              class="seg-btn"
              :class="{ on: callsFilter === 'all' }"
              @click="callsFilter = 'all'"
            >
              Все
            </button>
            <button
              class="seg-btn"
              :class="{ on: callsFilter === 'answered' }"
              @click="callsFilter = 'answered'"
            >
              Отвеченные
            </button>
            <button
              class="seg-btn"
              :class="{ on: callsFilter === 'missed' }"
              @click="callsFilter = 'missed'"
            >
              Пропущенные
            </button>
          </div>
        </div>
        <div class="table-wrap">
          <table class="grid staff-table calls-table">
            <thead>
              <tr>
                <th>Время</th>
                <th>Абонент</th>
                <th>Тип</th>
                <th>Длительность</th>
                <th>Сотрудник</th>
                <th></th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="c in filteredCalls" :key="c.id">
                <td>{{ fmtDateTime(c.incomingAt) }}</td>
                <td>
                  <b>{{ c.name || c.phone || "Неизвестный номер" }}</b>
                  <small v-if="c.name && c.phone" class="call-phone">{{
                    c.phone
                  }}</small>
                  <small v-else-if="!c.phone" class="call-phone"
                    >скрытый номер</small
                  >
                </td>
                <td>
                  <span
                    class="pill"
                    :class="c.type === 'missed' ? 'warn' : 'ok'"
                    >{{
                      c.type === "missed" && c.processed
                        ? "заказ принят"
                        : callTypeLabel(c.type)
                    }}</span
                  >
                </td>
                <td>{{ c.durationSec ? c.durationSec + " с" : "—" }}</td>
                <td>{{ c.userName || "—" }}</td>
                <td>
                  <div class="row-actions">
                    <button
                      v-if="c.phone"
                      class="btn small ghost"
                      @click="dialPhone(c.phone)"
                    >
                      Позвонить
                    </button>
                  </div>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <div v-if="!filteredCalls.length" class="empty-col">
          Звонков пока нет
        </div>
      </main>

      <!-- ===== Admin: access requests ===== -->
      <main v-if="tab === 'admin' && isAdmin" class="page">
        <div class="page-head">
          <h2>Заявки на доступ</h2>
          <button class="btn ghost" @click="loadRequests()">Обновить</button>
        </div>
        <div v-if="reqError" class="err">{{ reqError }}</div>
        <div v-for="r in requests" :key="r.id" class="panel req">
          <div class="req-head">
            <div class="req-info">
              <b>{{ r.name }}</b>
              <small
                >{{ platformLabel(r.platform) }} · {{ r.device || "—" }} ·
                {{ fmtDateTime(r.createdAt) }}</small
              >
            </div>
            <div v-if="reqForms[r.id]" class="req-actions">
              <button class="btn primary" @click="approveReq(r)">
                Подтвердить
              </button>
              <button class="btn ghost" @click="rejectReq(r)">Отклонить</button>
            </div>
          </div>
          <div v-if="reqForms[r.id]" class="req-body">
            <div class="req-row">
              <span class="req-label">Роли</span>
              <div class="roles">
                <label
                  v-for="(lbl, role) in {
                    dispatcher: 'Диспетчер',
                    courier: 'Курьер',
                    helper: 'Помощник',
                    admin: 'Администратор',
                  }"
                  :key="role"
                  class="chk"
                >
                  <input
                    type="checkbox"
                    :checked="reqForms[r.id].roles.includes(role)"
                    @change="toggleRole(reqForms[r.id], role)"
                  />
                  {{ lbl }}
                </label>
              </div>
            </div>
            <div class="req-row">
              <label class="chk">
                <input v-model="reqForms[r.id].showPhone" type="checkbox" />
                Видит телефон
              </label>
              <label
                v-if="reqForms[r.id].roles.includes('courier')"
                class="chk"
              >
                <input v-model="reqForms[r.id].showKanban" type="checkbox" />
                Показывать столбик в канбане
              </label>
            </div>
            <div class="req-row">
              <div class="req-field">
                <label class="lbl inline">Ставка ₽/бут</label>
                <input
                  v-model="reqForms[r.id].ratePerBottle"
                  type="number"
                  class="inp small"
                />
              </div>
              <div
                v-if="reqForms[r.id].roles.includes('helper')"
                class="req-field"
              >
                <label class="lbl inline">Помощник у</label>
                <select
                  v-model="reqForms[r.id].courierId"
                  class="inp"
                  style="width: 190px"
                >
                  <option value="">—</option>
                  <option v-for="c in boardCouriers" :key="c.id" :value="c.id">
                    {{ c.name }}
                  </option>
                </select>
              </div>
            </div>
          </div>
        </div>
        <div v-if="!requests.length && !reqError" class="empty-col">
          Новых заявок нет
        </div>

        <div class="page-head" style="margin-top: 22px">
          <h2>Сотрудники</h2>
          <button class="btn primary" @click="openStaffModal(null)">
            + Добавить сотрудника
          </button>
        </div>
        <p class="hint" style="margin: -6px 0 12px">
          Сотрудник вводит это имя при первом запуске приложения — доступ
          выдаётся сразу, без заявки.
        </p>
        <div class="table-wrap">
          <table class="grid staff-table">
            <thead>
              <tr>
                <th>Имя</th>
                <th>Роли</th>
                <th>Ставка</th>
                <th>Телефон</th>
                <th>В канбане</th>
                <th>Помощник у</th>
                <th></th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="u in staffUsers" :key="u.id">
                <td>
                  <b>{{ u.name }}</b>
                </td>
                <td>{{ staffRolesText(u) }}</td>
                <td>{{ u.ratePerBottle || 0 }} ₽/бут</td>
                <td>
                  <span
                    v-if="u.permissions?.show_phone !== false"
                    class="pill ok"
                    >видит</span
                  >
                  <span v-else class="pill warn">скрыт</span>
                </td>
                <td>
                  <label
                    v-if="(u.roles || []).includes('courier')"
                    class="chk"
                    title="Показывать столбик курьера в канбане"
                  >
                    <input
                      type="checkbox"
                      :checked="courierInKanban(u)"
                      @change="toggleCourierKanban(u)"
                    />
                  </label>
                  <span v-else class="muted">—</span>
                </td>
                <td>{{ staffCourierName(u) }}</td>
                <td>
                  <div class="row-actions">
                    <button class="btn small ghost" @click="openStaffModal(u)">
                      Изменить
                    </button>
                    <button
                      class="btn small ghost"
                      title="Сбросить токен устройства — потребуется новый вход"
                      @click="resetStaffSession(u)"
                    >
                      Сбросить доступ
                    </button>
                    <button
                      v-if="u.id !== me?.id"
                      class="btn small ghost"
                      @click="deleteStaff(u)"
                    >
                      Удалить
                    </button>
                  </div>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <div v-if="!staffUsers.length" class="empty-col">
          Сотрудников пока нет
        </div>
      </main>

      <!-- ===== Settings ===== -->
      <!-- ===== Планировщик маршрутов по заказам дня ===== -->
      <main v-show="tab === 'planner' && isDispatcher" class="planner-page">
        <RoutePlannerPanel
          :active-date="activeDate"
          :orders="allOrders"
          :couriers="couriers"
          :addresses="addresses"
          :places="places"
          :city="String(snapshot?.settings?.city || '')"
          :geoapify-key="String(snapshot?.settings?.geoapify_key || '')"
          :group-radius="Number(snapshot?.settings?.group_radius || 100)"
          :save-orders="savePlannerOrders"
          @update:active-date="onPlannerDateChange"
          @open-settings="openPlannerSettings"
        />
      </main>

      <main v-if="tab === 'settings' && isDispatcher" class="page">
        <div class="page-head">
          <h2>Настройки</h2>
          <button class="btn ghost" @click="fillSettingsForm">
            Сбросить изменения
          </button>
        </div>
        <div class="settings-grid">
          <details class="set-card wide">
            <summary>Подключение к базе данных</summary>
            <div class="field" style="margin-top: 12px">
              <label>Строка подключения</label>
              <div class="row">
                <input
                  v-model="settingsForm.serverUrl"
                  class="inp"
                  placeholder="оставьте пустым — используется встроенная БД"
                />
                <button class="btn ghost" @click="applyServerUrl">
                  Применить
                </button>
              </div>
            </div>
            <p class="hint">
              Обычно поле пустое: адрес Amvera PostgreSQL встроен в приложение.
              Строку подключения указывают только для переключения на другую БД.
            </p>
          </details>

          <section class="set-card wide">
            <h3>Обновление приложения</h3>
            <p class="hint">
              Проверяет последний релиз на GitHub и при наличии новой версии
              скачивает установщик Windows.
            </p>
            <div
              class="row"
              style="gap: 8px; flex-wrap: wrap; margin-top: 10px"
            >
              <button
                class="btn ghost"
                :disabled="updateChecking || updateBusy"
                @click="checkAppUpdate(true)"
              >
                <template v-if="updateChecking">Проверяю<WaitDots /></template>
                <template v-else>Проверить обновления</template>
              </button>
              <button
                v-if="updatePhase !== 'done'"
                class="btn primary"
                :disabled="
                  !updateInfo ||
                  updateBusy ||
                  updateChecking ||
                  updatePhase === 'downloading'
                "
                @click="startUpdateDownload"
              >
                <template v-if="updatePhase === 'downloading'"
                  >Загрузка {{ updateProgressPercent() }}%</template
                >
                <template
                  v-else-if="
                    updatePhase === 'error' && updateDownload.downloaded > 0
                  "
                  >Продолжить загрузку</template
                >
                <template v-else>Скачать обновление</template>
              </button>
              <button
                v-else
                class="btn primary"
                :disabled="updateBusy"
                @click="installUpdate"
              >
                <template v-if="updateBusy">Запуск<WaitDots /></template>
                <template v-else
                  >Установить
                  {{ updateInfo?.versionName || "обновление" }}</template
                >
              </button>
            </div>
            <div
              v-if="
                updateInfo &&
                (updatePhase === 'downloading' ||
                  updatePhase === 'done' ||
                  updatePhase === 'error')
              "
              class="update-progress-wrap"
              style="margin-top: 10px"
            >
              <div class="update-progress">
                <div
                  class="update-progress-bar"
                  :style="{ width: updateProgressPercent() + '%' }"
                ></div>
              </div>
              <span class="update-progress-text">
                <template v-if="updatePhase === 'done'">
                  Скачано
                  {{
                    fmtUpdateBytes(
                      updateDownload.total || updateDownload.downloaded,
                    )
                  }}
                </template>
                <template v-else>
                  Скачано {{ fmtUpdateBytes(updateDownload.downloaded) }}
                  <template v-if="updateDownload.total">
                    из {{ fmtUpdateBytes(updateDownload.total) }}
                  </template>
                  · {{ updateProgressPercent() }}%
                </template>
              </span>
            </div>
            <p
              v-if="updateStatus || updateError"
              class="hint"
              :style="
                updateError
                  ? 'margin-top: 8px; color: var(--amber)'
                  : 'margin-top: 8px'
              "
            >
              {{ updateError || updateStatus }}
            </p>
          </section>

          <section class="set-card">
            <h3>Город доставки</h3>
            <div class="field">
              <label>Город</label>
              <input
                v-model="settingsForm.city"
                class="inp"
                placeholder="Донецк"
              />
            </div>
            <p class="hint">
              Помогает точнее геокодировать адреса в авто-маршруте.
            </p>
          </section>

          <section class="set-card">
            <h3>Google Таблица</h3>
            <label class="chk">
              <input v-model="settingsForm.bridgeSendPhone" type="checkbox" />
              Отправлять телефон клиента в таблицу
            </label>
            <p class="hint">
              По умолчанию телефон не отправляется — в таблицу идут адрес,
              бутыли, район, оплата и примечание. Включите, чтобы добавлять
              телефон в комментарий строки.
            </p>
          </section>

          <section class="set-card">
            <h3>Отправка курьерам</h3>
            <p class="hint">
              Лимит показа заказов у каждого курьера свой; по умолчанию он не
              ограничен — курьер видит все отправленные ему заказы. Меняйте его
              кнопкой-глазом в столбике курьера на экране «Заказы».
            </p>
          </section>

          <details class="set-card wide">
            <summary>
              Адреса старта и финиша
              <span class="h-sub">— склад, гараж или база</span>
            </summary>
            <p class="hint" style="margin-top: 12px">
              Выбираются в окне «Маршрут» как начало и конец рейса.
            </p>
            <div v-if="places.length" class="places-row places-list">
              <span v-for="p in places" :key="p" class="place-chip real">
                <svg
                  width="13"
                  height="13"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="1.8"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                >
                  <path d="M12 21s7-5.3 7-11a7 7 0 1 0-14 0c0 5.7 7 11 7 11Z" />
                  <circle cx="12" cy="10" r="2.5" />
                </svg>
                <span class="place-text">{{ p }}</span>
                <button
                  type="button"
                  class="place-del"
                  title="Удалить адрес"
                  @click="removePlace(p)"
                >
                  <svg
                    width="11"
                    height="11"
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="2.2"
                    stroke-linecap="round"
                  >
                    <path d="M6 6l12 12M18 6 6 18" />
                  </svg>
                </button>
              </span>
            </div>
            <div v-else class="places-empty">
              Пока не добавлено ни одного адреса
            </div>
            <div class="place-add-row">
              <div class="place-add-wrap">
                <input
                  v-model="newPlace"
                  class="inp"
                  placeholder="Например: Донецк, Артёма 1 — склад"
                  @focus="showPlaceSuggest = true"
                  @input="showPlaceSuggest = true"
                  @keyup.enter="addPlace"
                  @blur="hidePlaceSuggest"
                  @keydown.esc="showPlaceSuggest = false"
                />
                <div
                  v-if="showPlaceSuggest && placeSuggestions.length"
                  class="suggest place-suggest"
                >
                  <div
                    v-for="a in placeSuggestions"
                    :key="a.id"
                    class="suggest-row"
                    @mousedown.prevent="pickPlaceAddress(a)"
                  >
                    <b>{{ a.canonical }}</b>
                    <small
                      >{{ districtName(a.districtId) || "—"
                      }}<template v-if="a.phones?.length">
                        · {{ a.phones[0] }}</template
                      ></small
                    >
                  </div>
                </div>
              </div>
              <button type="button" class="btn primary" @click="addPlace">
                <svg
                  width="13"
                  height="13"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="2"
                  stroke-linecap="round"
                >
                  <path d="M12 5v14M5 12h14" />
                </svg>
                Добавить адрес
              </button>
            </div>
          </details>

          <section class="set-card">
            <h3>Тарифы, залог и параметры маршрута</h3>
            <div class="set-grid3">
              <div class="field">
                <label>1 бутыль, ₽</label>
                <input
                  v-model.number="settingsForm.t1"
                  type="number"
                  class="inp"
                />
              </div>
              <div class="field">
                <label>2 бутыли, ₽/шт</label>
                <input
                  v-model.number="settingsForm.t2"
                  type="number"
                  class="inp"
                />
              </div>
              <div class="field">
                <label>3+ бутылей, ₽/шт</label>
                <input
                  v-model.number="settingsForm.t3"
                  type="number"
                  class="inp"
                />
              </div>
              <div class="field">
                <label>Залог за бутыль, ₽</label>
                <input
                  v-model.number="settingsForm.deposit"
                  type="number"
                  class="inp"
                  :disabled="!isAdmin"
                />
              </div>
              <div class="field">
                <label>Помпа, ₽/шт</label>
                <input
                  v-model.number="settingsForm.pumpPrice"
                  type="number"
                  min="0"
                  class="inp"
                  :disabled="!isAdmin"
                />
              </div>
              <div class="field">
                <label>Время на точку, мин</label>
                <input
                  v-model.number="settingsForm.serviceMin"
                  type="number"
                  class="inp"
                />
              </div>
              <div class="field">
                <label>Радиус группировки, м</label>
                <input
                  v-model.number="settingsForm.groupRadius"
                  type="number"
                  class="inp"
                />
              </div>
            </div>
            <p class="hint">
              Тарифы применяются к новым заказам; индивидуальная цена адреса
              хранится в карточке адреса. Цены залога и помпы меняет только
              администратор.
            </p>
          </section>

          <details class="set-card">
            <summary>Карты</summary>
            <div class="field" style="margin-top: 12px">
              <label>Ключ Geoapify (пусто — OpenStreetMap/Nominatim)</label>
              <input
                v-model="settingsForm.geoapifyKey"
                class="inp"
                placeholder="API-ключ Geoapify"
              />
            </div>
          </details>

          <details class="set-card wide">
            <summary>
              Выходные и праздники
              <span class="h-sub">— нерабочие даты</span>
            </summary>
            <p class="hint" style="margin-top: 12px">
              Воскресенья — выходные всегда. Добавьте праздничный или выходной
              день: заказы на эту дату перенесутся на ближайший рабочий день.
              Удалить дату можно крестиком на плашке.
            </p>
            <div v-if="holidays.length" class="places-row places-list">
              <span v-for="d in holidays" :key="d" class="place-chip real">
                <span class="place-text">{{ fmtDate(d) }}</span>
                <button
                  type="button"
                  class="place-del"
                  title="Снова сделать день рабочим"
                  @click="removeHoliday(d)"
                >
                  <svg
                    width="11"
                    height="11"
                    viewBox="0 0 24 24"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="2.2"
                    stroke-linecap="round"
                  >
                    <path d="M6 6l12 12M18 6 6 18" />
                  </svg>
                </button>
              </span>
            </div>
            <div v-else class="places-empty">
              Праздничных и выходных дней пока нет
            </div>
            <div class="pump-add-row">
              <input
                v-model="holidayInput"
                type="date"
                class="inp holiday-date-inp"
                aria-label="Дата выходного или праздника"
                title="Дата выходного или праздника"
              />
              <button type="button" class="btn primary" @click="addHoliday">
                Добавить выходной
              </button>
            </div>
          </details>

          <details class="set-card wide">
            <summary>
              Оформление
              <span class="h-sub">— тема интерфейса</span>
            </summary>
            <div class="theme-choice" style="margin-top: 12px">
              <button
                type="button"
                class="theme-opt"
                :class="{ on: !darkTheme }"
                @click="darkTheme = false"
              >
                <svg
                  width="16"
                  height="16"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="1.8"
                  stroke-linecap="round"
                >
                  <circle cx="12" cy="12" r="4" />
                  <path
                    d="M12 2.5v2.2M12 19.3v2.2M4.3 4.3l1.6 1.6M18.1 18.1l1.6 1.6M2.5 12h2.2M19.3 12h2.2M4.3 19.7l1.6-1.6M18.1 5.9l1.6-1.6"
                  />
                </svg>
                Светлая
              </button>
              <button
                type="button"
                class="theme-opt"
                :class="{ on: darkTheme }"
                @click="darkTheme = true"
              >
                <svg
                  width="16"
                  height="16"
                  viewBox="0 0 24 24"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="1.8"
                  stroke-linecap="round"
                  stroke-linejoin="round"
                >
                  <path
                    d="M20 14.5A8.5 8.5 0 0 1 9.5 4 8.5 8.5 0 1 0 20 14.5Z"
                  />
                </svg>
                Тёмная
              </button>
            </div>
            <p class="hint">
              Применяется сразу и запоминается на этом компьютере.
            </p>
          </details>
        </div>
        <div class="settings-actions">
          <button
            class="btn primary"
            :disabled="settingsSaving"
            @click="saveSettings"
          >
            <template v-if="settingsSaving">Сохраняю<WaitDots /></template>
            <template v-else>Сохранить настройки</template>
          </button>
        </div>
      </main>

      <footer
        v-if="tab === 'orders'"
        class="bottombar"
        :class="{ 'drag-over-days': !!dragId }"
      >
        <span v-if="dragId" class="drop-days-hint">
          Отпустите на дату, чтобы перенести
          {{ dragCount > 1 ? dragCount + " заказов" : "заказ" }}
        </span>
        <div class="daytabs">
          <input
            type="date"
            class="strip-date"
            :value="activeDate"
            title="Выбрать дату"
            aria-label="Выбрать дату"
            @change="onStripDateChange"
          />
          <button
            v-for="d in dateTabs"
            :key="d"
            class="daytab"
            :class="{
              active: d === activeDate,
              today: d === todayDate,
              overday: overDay === d,
            }"
            :title="
              dragId
                ? 'Перенести на ' + fmtDate(d)
                : 'Правый клик — сделать день выходным'
            "
            @click="
              activeDate = d;
              cashDate = d;
            "
            @contextmenu.prevent="removeWorkDate(d)"
            @dragover.prevent="onDayTabDragOver(d)"
            @dragleave="onDayTabDragLeave(d)"
            @drop.prevent.stop="onDropOnDay(d)"
          >
            {{ shortDate(d) }}
          </button>
        </div>
      </footer>

      <!-- ===== Передать курьеру ===== -->
      <div v-if="transferModal" class="modal-bg">
        <div class="modal narrow">
          <h3>
            {{
              transferOrders.length > 1 ? "Передать заказы" : "Передать заказ"
            }}
            <button class="x" @click="closeTransfer">
              <svg
                width="14"
                height="14"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
              >
                <path d="M6 6l12 12M18 6 6 18" />
              </svg>
            </button>
          </h3>
          <p class="hint">
            <template v-if="transferOrders.length > 1">
              Выбрано заказов: {{ transferOrders.length }}. Выберите, кому их
              передать — заказы встанут в конец столбика курьера.
            </template>
            <template v-else-if="transferOrders[0]">
              «{{ transferOrders[0].addressText }}»
              <template v-if="transferOrders[0].courierId">
                сейчас в столбике «{{
                  courierNameById(transferOrders[0].courierId)
                }}».
              </template>
              Выберите, кому передать заказ — он встанет в конец столбика
              курьера.
            </template>
          </p>
          <div class="transfer-list">
            <button
              v-for="c in transferTargets"
              :key="c.id"
              type="button"
              class="transfer-item"
              @click="confirmTransfer(c.id)"
            >
              <span class="transfer-user">
                <span class="avatar">{{ c.name.slice(0, 1) }}</span>
                <span>{{ c.name }}</span>
              </span>
              <span class="transfer-meta"
                >{{ colOrders(c.id).length }} в столбике</span
              >
            </button>
            <button
              v-if="transferCanToPool"
              type="button"
              class="transfer-item"
              @click="confirmTransfer('pool')"
            >
              <span class="transfer-user">
                <span class="avatar avatar-pool">—</span>
                <span>Без курьера — в «Новые заказы»</span>
              </span>
            </button>
          </div>
          <div class="modal-foot">
            <div class="grow"></div>
            <button class="btn ghost" @click="closeTransfer">Отмена</button>
          </div>
        </div>
      </div>

      <!-- ===== Move to another day modal ===== -->
      <div v-if="moveDayModal" class="modal-bg">
        <div class="modal narrow">
          <h3>
            Перенести на другой день
            <button class="x" @click="moveDayModal = false">
              <svg
                width="14"
                height="14"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
              >
                <path d="M6 6l12 12M18 6 6 18" />
              </svg>
            </button>
          </h3>
          <p class="hint">
            Выбрано заказов: {{ selectedCount }}. Заказы переедут на выбранный
            день с сохранением курьера и состава.
          </p>
          <div class="move-chips">
            <button
              class="btn small ghost"
              @click="moveDayDate = tomorrowStr()"
            >
              Завтра
            </button>
            <button
              class="btn small ghost"
              @click="moveDayDate = dayAfterStr()"
            >
              Послезавтра
            </button>
            <button
              class="btn small ghost"
              @click="moveDayDate = workdayDate(addDaysStr(activeDate, 7))"
            >
              Через неделю
            </button>
          </div>
          <div class="field" style="margin-top: 10px">
            <label>Дата доставки</label>
            <input
              v-model="moveDayDate"
              type="date"
              class="inp"
              @change="normalizeMoveDayDate"
            />
          </div>
          <div class="modal-foot">
            <div class="grow"></div>
            <button class="btn ghost" @click="moveDayModal = false">
              Отмена
            </button>
            <button class="btn primary" @click="confirmMoveDay">
              Перенести на {{ fmtDate(moveDayDate) }}
            </button>
          </div>
        </div>
      </div>

      <!-- ===== Выделить по району ===== -->
      <div v-if="districtPickerOpen" class="modal-bg">
        <div class="modal narrow">
          <h3>
            Выделить по району
            <button class="x" @click="districtPickerOpen = false">
              <svg
                width="14"
                height="14"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
              >
                <path d="M6 6l12 12M18 6 6 18" />
              </svg>
            </button>
          </h3>
          <p class="hint">
            Все заказы выбранного района на {{ shortDate(activeDate) }} во всех
            столбиках будут выделены. Затем можно применить групповые команды
            (перемещение, отправка, доставка, перенос на день).
          </p>
          <div class="district-pick-list">
            <button
              v-for="g in districtGroups"
              :key="g.name"
              type="button"
              class="district-pick-item"
              @click="selectByDistrictName(g.name)"
            >
              <span>{{ g.name }}</span>
              <b>{{ g.count }}</b>
            </button>
          </div>
          <div class="modal-foot">
            <div class="grow"></div>
            <button class="btn ghost" @click="districtPickerOpen = false">
              Закрыть
            </button>
          </div>
        </div>
      </div>

      <!-- ===== Staff modal ===== -->
      <!-- ===== Пароль для админских задач ===== -->
      <div v-if="adminGate.open" class="modal-bg">
        <div class="modal narrow">
          <h3>
            {{
              adminGate.mode === "create"
                ? "Создайте пароль администратора"
                : "Пароль администратора"
            }}
            <button class="x" @click="closeAdminGate(false)">
              <svg
                width="14"
                height="14"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
              >
                <path d="M6 6l12 12M18 6 6 18" />
              </svg>
            </button>
          </h3>
          <p class="hint">
            {{
              adminGate.mode === "create"
                ? "Пароль нужен только для админских действий (сотрудники, заявки, залог/цена помпы). Обычная работа диспетчера или курьера пароль не требует."
                : "Введите пароль администратора, чтобы продолжить."
            }}
          </p>
          <div class="field" style="margin-top: 10px">
            <label>Пароль</label>
            <input
              ref="adminGateInput"
              v-model="adminGate.password"
              type="password"
              class="inp"
              autocomplete="current-password"
              @keyup.enter="submitAdminGate"
            />
          </div>
          <div
            v-if="adminGate.mode === 'create'"
            class="field"
            style="margin-top: 10px"
          >
            <label>Повторите пароль</label>
            <input
              v-model="adminGate.confirm"
              type="password"
              class="inp"
              autocomplete="new-password"
              @keyup.enter="submitAdminGate"
            />
          </div>
          <div v-if="adminGate.error" class="err" style="margin-top: 10px">
            {{ adminGate.error }}
          </div>
          <div class="modal-foot">
            <div class="grow"></div>
            <button class="btn ghost" @click="closeAdminGate(false)">
              Отмена
            </button>
            <button
              class="btn primary"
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

      <div v-if="staffModal" class="modal-bg">
        <div class="modal narrow">
          <h3>
            {{ staffEditing ? "Сотрудник" : "Новый сотрудник" }}
            <button class="x" @click="staffModal = false">
              <svg
                width="14"
                height="14"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
              >
                <path d="M6 6l12 12M18 6 6 18" />
              </svg>
            </button>
          </h3>
          <div class="form-grid one">
            <div class="field">
              <label>Имя (как будет видеть в интерфейсе)</label>
              <input
                v-model="staffForm.name"
                class="inp"
                placeholder="Сергей Петрович"
              />
            </div>
            <div class="field">
              <label>Логин для входа</label>
              <input
                v-model="staffForm.login"
                class="inp"
                placeholder="sergey"
                autocomplete="off"
              />
            </div>
            <div class="field">
              <label>{{
                staffEditing
                  ? "Новый пароль (пусто — не менять)"
                  : "Пароль для входа"
              }}</label>
              <input
                v-model="staffForm.password"
                class="inp"
                type="password"
                autocomplete="new-password"
                placeholder="не короче 4 символов"
              />
            </div>
            <div class="field">
              <label>Роли</label>
              <div class="roles">
                <label
                  v-for="(lbl, role) in {
                    dispatcher: 'Диспетчер',
                    courier: 'Курьер',
                    helper: 'Помощник (грузчик)',
                    admin: 'Администратор',
                  }"
                  :key="role"
                  class="chk"
                >
                  <input
                    type="checkbox"
                    :checked="staffForm.roles.includes(role)"
                    @change="toggleStaffRole(role)"
                  />
                  {{ lbl }}
                </label>
              </div>
              <p
                v-if="staffForm.roles.includes('admin')"
                class="hint"
                style="margin-top: 8px"
              >
                Пароль администратора — это пароль входа этого сотрудника.
              </p>
            </div>
            <div class="field">
              <label>Ставка за бутыль, ₽</label>
              <input
                v-model.number="staffForm.ratePerBottle"
                type="number"
                class="inp"
              />
            </div>
            <label class="chk">
              <input v-model="staffForm.showPhone" type="checkbox" /> Видит
              телефон клиента
            </label>
            <label v-if="staffForm.roles.includes('courier')" class="chk">
              <input v-model="staffForm.showKanban" type="checkbox" />
              Показывать столбик в канбане
            </label>
            <div v-if="staffForm.roles.includes('helper')" class="field">
              <label>Помощник привязан к курьеру</label>
              <select v-model="staffForm.courierId" class="inp">
                <option value="">—</option>
                <option
                  v-for="c in couriers.filter(
                    (x: any) => x.id !== staffForm.id,
                  )"
                  :key="c.id"
                  :value="c.id"
                >
                  {{ c.name }}
                </option>
              </select>
            </div>
          </div>
          <div class="modal-foot">
            <div class="grow"></div>
            <button class="btn ghost" @click="staffModal = false">
              Отмена
            </button>
            <button class="btn primary" @click="saveStaff">Сохранить</button>
          </div>
        </div>
      </div>

      <!-- ===== Order modal ===== -->
      <div v-if="orderModal" class="modal-bg">
        <div class="modal">
          <h3>
            {{ isNewOrder ? "Новый заказ" : "Заказ" }}
            <button class="x" @click="orderModal = false">
              <svg
                width="14"
                height="14"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
              >
                <path d="M6 6l12 12M18 6 6 18" />
              </svg>
            </button>
          </h3>
          <div class="form-grid">
            <div class="form-section">Куда и когда</div>
            <div class="field span2">
              <label>Адрес</label>
              <input
                :value="addressSuggest || orderForm.addressText"
                class="inp"
                @focus="showAddrList = true"
                @input="
                  onAddressInput(($event.target as HTMLInputElement).value)
                "
                placeholder="Начните вводить адрес или синоним…"
              />
              <div v-if="showAddrList && addressOptions.length" class="suggest">
                <div
                  v-for="a in addressOptions"
                  :key="a.id"
                  class="suggest-row"
                  @mousedown.prevent="chooseAddress(a)"
                >
                  <b>{{ a.canonical }}</b
                  ><small
                    >{{ districtName(a.districtId) }} · {{ addressPriceText(a)
                    }}<template v-if="a.phones?.length">
                      · {{ a.phones[0] }}</template
                    ></small
                  >
                </div>
              </div>
            </div>
            <div class="field">
              <label>
                Район
                <span class="muted" style="font-weight: 500"
                  >— изменится и в базе адреса</span
                >
              </label>
              <select
                v-model="orderForm.district"
                class="inp"
                @change="onOrderDistrictChange"
              >
                <option value="">—</option>
                <option v-for="d in districts" :key="d.id" :value="d.name">
                  {{ d.name }}
                </option>
                <option value="__new__">＋ Новый район…</option>
              </select>
              <div v-if="newDistrictMode" class="new-district-row">
                <input
                  v-model="newDistrictName"
                  class="inp"
                  placeholder="Название нового района"
                  @keyup.enter="addOrderDistrict"
                  @keydown.esc="cancelOrderDistrict"
                />
                <button
                  type="button"
                  class="btn small primary"
                  @click="addOrderDistrict"
                >
                  ОК
                </button>
                <button
                  type="button"
                  class="btn small ghost"
                  @click="cancelOrderDistrict"
                >
                  Отмена
                </button>
              </div>
            </div>
            <div class="field">
              <label>Телефон</label>
              <input v-model="orderForm.phone" class="inp" />
              <div v-if="lastCallForOrderForm" class="last-call">
                <span>
                  Последний звонок:
                  <b>{{ lastCallForOrderForm.phone || "скрытый номер" }}</b>
                  <template v-if="lastCallForOrderForm.name">
                    · {{ lastCallForOrderForm.name }}</template
                  >
                  · {{ fmtDateTime(lastCallForOrderForm.incomingAt) }} ·
                  {{ callTypeLabel(lastCallForOrderForm.type) }}
                  <template v-if="lastCallForOrderForm.userName">
                    · {{ lastCallForOrderForm.userName }}</template
                  >
                </span>
                <button
                  v-if="lastCallForOrderForm.phone"
                  type="button"
                  class="btn small ghost"
                  @click="dialPhone(lastCallForOrderForm.phone)"
                >
                  Позвонить
                </button>
              </div>
            </div>
            <div class="field">
              <label>День доставки</label>
              <input
                v-model="orderForm.deliveryDate"
                type="date"
                class="inp"
                @change="normalizeOrderDate"
              />
            </div>
            <div class="field">
              <label>Курьер</label>
              <select v-model="orderForm.courierId" class="inp">
                <option value="">— не назначен</option>
                <option
                  v-for="c in orderCourierOptions"
                  :key="c.id"
                  :value="c.id"
                >
                  {{ c.name }}{{ courierInKanban(c) ? "" : " (скрыт)" }}
                </option>
              </select>
            </div>
            <label class="chk span2">
              <input v-model="orderForm.isOrg" type="checkbox" /> Организация
            </label>

            <div class="form-section">Состав заказа</div>
            <div class="field span2">
              <label>Количество воды</label>
              <div ref="bottleButtonsRow" class="qbtns qbtns-fill">
                <button
                  v-for="n in bottleButtons"
                  :key="n"
                  class="qb"
                  :class="{ on: Number(orderForm.bottles) === n }"
                  @click="
                    orderForm.bottles = n;
                    recalcPrice();
                  "
                >
                  {{ n }}
                </button>
              </div>
            </div>
            <div class="field span2">
              <label>Другое количество</label>
              <div class="qty-extra-row">
                <input
                  v-model.number="orderForm.bottles"
                  type="number"
                  min="0"
                  class="inp qty-extra-inp"
                  @input="recalcPrice"
                />
                <label class="chk">
                  <input
                    type="checkbox"
                    :checked="orderForm.kind === 'exchange'"
                    @change="onExchangeToggle"
                  />
                  Обмен
                </label>
              </div>
            </div>
            <div class="field">
              <label
                >Залоги
                <span class="muted">({{ depositAmount() }} ₽/бут)</span></label
              >
              <input
                v-model.number="orderForm.depositBottles"
                type="number"
                min="0"
                class="inp"
                @input="recalcPrice"
              />
            </div>
            <div class="field">
              <label
                >Помпы
                <span class="muted">({{ pumpAmount() }} ₽/шт)</span></label
              >
              <input
                v-model.number="orderForm.pumpQty"
                type="number"
                min="0"
                class="inp"
                @input="recalcPrice"
              />
            </div>
            <div class="field">
              <label>Оплата</label>
              <select v-model="orderForm.payment" class="inp">
                <option value="cash">Наличные</option>
                <option value="cashless">Безнал</option>
                <option value="terminal">Терминал</option>
              </select>
            </div>
            <div class="field">
              <label>Сумма заказа, ₽</label>
              <input
                v-model.number="orderForm.priceTotal"
                type="number"
                class="inp"
              />
            </div>
            <div class="field">
              <label>Цена за 1 бутыль, ₽</label>
              <input
                v-model="orderForm.pricePerBottle"
                type="number"
                class="inp"
                placeholder="по тарифу"
              />
            </div>
            <p class="hint span2 order-price-hint">
              <b>Сумма заказа</b> — итог к оплате (бутыли + помпы), попадает в
              кассу и отчёты. <b>Цена за 1 бутыль</b> — индивидуальная цена для
              расчёта: если указать, сумма станет «цена × бутыли + помпы»; если
              пусто — по тарифной сетке.
            </p>

            <div class="form-section">Примечание</div>
            <div class="field span2">
              <label>Как найти и что учесть</label>
              <input
                v-model="orderForm.note"
                class="inp"
                placeholder="подъезд, этаж, кабинет, у дежурного…"
              />
            </div>
          </div>
          <div v-if="!isNewOrder" class="move-row">
            <span class="move-label">Перенести на день:</span>
            <button
              class="btn small ghost"
              @click="moveCurrentOrderTo(tomorrowStr())"
            >
              Завтра
            </button>
            <button
              class="btn small ghost"
              @click="moveCurrentOrderTo(dayAfterStr())"
            >
              Послезавтра
            </button>
            <input
              v-model="moveDate"
              type="date"
              class="inp move-date"
              @change="normalizeMoveDate"
            />
            <button
              class="btn small primary"
              @click="moveCurrentOrderTo(moveDate)"
            >
              Перенести
            </button>
          </div>
          <div
            v-if="orderForm.history && orderForm.history.length"
            class="field"
            style="margin-top: 10px"
          >
            <label>История изменений</label>
            <div
              style="
                max-height: 150px;
                overflow: auto;
                font-size: 12px;
                line-height: 1.6;
                padding: 8px 10px;
                border: 1px solid var(--line, #d7dee7);
                border-radius: 8px;
              "
            >
              <div v-for="(h, i) in [...orderForm.history].reverse()" :key="i">
                <b>{{ h.authorName || "—" }}</b>
                · {{ formatHistoryTime(h.at) }} ·
                {{ formatHistoryChanges(h.changes) }}
              </div>
            </div>
          </div>
          <div class="modal-foot">
            <button
              v-if="!isNewOrder"
              class="btn ghost danger"
              @click="cancelOrder"
            >
              Отменить заказ
            </button>
            <button
              v-if="!isNewOrder"
              class="btn ghost danger"
              @click="deleteCurrentOrder"
            >
              Удалить заказ
            </button>
            <button
              v-if="!isNewOrder && orderForm.status === 'delivered'"
              class="btn ghost"
              @click="returnCurrentToWork"
            >
              Вернуть в неотвезённые
            </button>
            <button
              v-if="
                !isNewOrder &&
                orderForm.status !== 'delivered' &&
                orderForm.status !== 'cancelled'
              "
              class="btn ghost"
              @click="markCurrentDelivered"
            >
              Отметить доставленным
            </button>
            <div class="grow"></div>
            <button class="btn ghost" @click="orderModal = false">
              Закрыть
            </button>
            <button class="btn primary" @click="saveOrder">Сохранить</button>
          </div>
        </div>
      </div>

      <!-- ===== Merge addresses modal ===== -->
      <div v-if="mergeModal" class="modal-bg">
        <div class="modal narrow">
          <h3>
            Объединить адреса ({{ mergeCandidates.length }})
            <button class="x" @click="mergeModal = false">
              <svg
                width="14"
                height="14"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
              >
                <path d="M6 6l12 12M18 6 6 18" />
              </svg>
            </button>
          </h3>
          <p class="hint">
            Выберите основной адрес — остальные станут его синонимами. Все
            заказы, телефоны и история объединятся в одной карточке.
          </p>
          <div class="merge-list">
            <label
              v-for="a in mergeCandidates"
              :key="a.id"
              class="merge-item"
              :class="{ on: mergeForm.primaryId === a.id }"
            >
              <input
                v-model="mergeForm.primaryId"
                type="radio"
                :value="a.id"
                @change="onMergePrimaryChange"
              />
              <span>
                <b>{{ a.canonical }}</b>
                <small
                  >{{ districtName(a.districtId) || "—" }} ·
                  {{ addressPriceText(a) }}
                  <template v-if="(a.phones || []).length">
                    · {{ a.phones.join(", ") }}</template
                  ></small
                >
              </span>
            </label>
          </div>
          <div class="form-grid one" style="margin-top: 12px">
            <div class="field">
              <label>Правильный (канонический) адрес</label>
              <input
                v-model="mergeForm.canonical"
                class="inp"
                placeholder="ул. Розы 77-48"
              />
            </div>
            <div class="field">
              <label>Район</label>
              <select v-model="mergeForm.districtId" class="inp">
                <option value="">—</option>
                <option v-for="d in districts" :key="d.id" :value="d.id">
                  {{ d.name }}
                </option>
              </select>
            </div>
          </div>
          <div class="modal-foot">
            <div class="grow"></div>
            <button class="btn ghost" @click="mergeModal = false">
              Отмена
            </button>
            <button class="btn primary" @click="confirmMerge">
              Объединить в один адрес
            </button>
          </div>
        </div>
      </div>

      <transition name="toast">
        <div v-if="toast" class="toast">{{ toast }}</div>
      </transition>

      <!-- ===== Лимит показа заказов курьеру ===== -->
      <div v-if="batchLimitCourier" class="modal-bg">
        <div class="modal narrow">
          <h3>
            Лимит показа — {{ batchLimitCourier.name }}
            <button class="x" @click="batchLimitCourier = null">
              <svg
                width="14"
                height="14"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
              >
                <path d="M6 6l12 12M18 6 6 18" />
              </svg>
            </button>
          </h3>
          <p class="hint">
            Сколько заказов показывать курьеру одновременно. Пусто или 0 — все
            отправленные ему заказы.
          </p>
          <div class="field">
            <label>Заказов на экране</label>
            <div class="row">
              <input
                v-model.number="batchLimitInput"
                class="inp"
                type="number"
                min="0"
                max="99"
                placeholder="все"
                style="width: 120px"
                @keyup.enter="saveBatchLimitModal()"
              />
              <button
                type="button"
                class="btn ghost"
                :disabled="batchLimitSaving"
                @click="batchLimitInput = ''"
              >
                Все показывать
              </button>
            </div>
          </div>
          <div class="modal-foot">
            <div class="grow"></div>
            <button
              class="btn ghost"
              :disabled="batchLimitSaving"
              @click="batchLimitCourier = null"
            >
              Отмена
            </button>
            <button
              class="btn primary batch-save-btn"
              :disabled="batchLimitSaving"
              @click="saveBatchLimitModal"
            >
              <template v-if="batchLimitSaving">
                Сохраняю<WaitDots />
              </template>
              <template v-else>Сохранить</template>
            </button>
          </div>
        </div>
      </div>

      <!-- ===== Своё окно подтверждения/предупреждения ===== -->
      <div v-if="uiDialog.open" class="ui-dialog-bg">
        <div
          class="ui-dialog"
          :class="{ danger: uiDialog.danger }"
          role="alertdialog"
          aria-modal="true"
        >
          <div class="ui-dialog-icon" aria-hidden="true">
            <svg
              v-if="uiDialog.danger"
              width="20"
              height="20"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.9"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M12 3.5 22 20H2L12 3.5Z" />
              <path d="M12 9.5v5" />
              <circle
                cx="12"
                cy="16.8"
                r=".7"
                fill="currentColor"
                stroke="none"
              />
            </svg>
            <svg
              v-else-if="uiDialog.alertOnly"
              width="20"
              height="20"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.9"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <circle cx="12" cy="12" r="9" />
              <path d="M12 11v5" />
              <circle
                cx="12"
                cy="7.7"
                r=".7"
                fill="currentColor"
                stroke="none"
              />
            </svg>
            <svg
              v-else
              width="20"
              height="20"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.9"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <circle cx="12" cy="12" r="9" />
              <path d="m8 12.5 2.7 2.7L16 9.5" />
            </svg>
          </div>
          <div class="ui-dialog-body">
            <h4>{{ uiDialog.title }}</h4>
            <p>{{ uiDialog.message }}</p>
          </div>
          <div class="ui-dialog-actions">
            <button
              v-if="!uiDialog.alertOnly"
              type="button"
              class="btn ghost"
              @click="closeUiDialog(false)"
            >
              {{ uiDialog.cancelLabel }}
            </button>
            <button
              ref="uiDialogBtn"
              type="button"
              class="btn"
              :class="uiDialog.danger ? 'danger-solid' : 'primary'"
              @click="closeUiDialog(true)"
            >
              {{ uiDialog.confirmLabel }}
            </button>
          </div>
        </div>
      </div>

      <!-- ===== Контекстное меню карточки ===== -->
      <div
        v-if="ctxMenu && ctxOrder"
        class="ctx-backdrop"
        @click="closeCardMenu"
        @contextmenu.prevent="closeCardMenu"
      ></div>
      <div
        v-if="ctxMenu && ctxOrder"
        class="ctx-menu"
        :style="{ left: ctxMenu.x + 'px', top: ctxMenu.y + 'px' }"
        @click.stop
        @contextmenu.prevent
      >
        <div class="ctx-title" :title="ctxOrder.addressText">
          {{ ctxOrder.addressText }}
        </div>
        <div v-if="ctxIsMulti(ctxOrder)" class="ctx-count">
          Выбрано заказов: {{ selectedCount }} — команды применятся ко всем
        </div>
        <button class="ctx-item" @click="ctxOpen(ctxOrder)">
          <svg
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path d="M4 20h4L19.5 8.5a2.1 2.1 0 0 0-3-3L5 17v3Z" />
            <path d="m14 7 3 3" />
          </svg>
          Редактировать
        </button>
        <button class="ctx-item" @click="ctxNewOrder(ctxOrder)">
          <svg
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path d="M12 5v14M5 12h14" />
          </svg>
          Новый заказ на этот адрес
        </button>
        <template v-if="isMovable(ctxOrder)">
          <div class="ctx-sep"></div>
          <div class="ctx-label">Переместить</div>
          <button
            v-for="c in boardCouriers.filter(
              (x: any) => x.id !== ctxOrder!.courierId,
            )"
            :key="c.id"
            class="ctx-item"
            @click="ctxMoveTo(ctxOrder, c.id)"
          >
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M5 12h14M13 6l6 6-6 6" />
            </svg>
            К {{ c.name }}
          </button>
          <button
            v-if="ctxOrder.courierId"
            class="ctx-item"
            @click="ctxMoveTo(ctxOrder, 'pool')"
          >
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M19 12H5M11 6l-6 6 6 6" />
            </svg>
            В «Адреса»
          </button>
          <button
            v-if="
              ctxOrder.courierId &&
              (ctxOrder.status === 'assigned' ||
                ctxOrder.status === 'new' ||
                ctxIsMulti(ctxOrder))
            "
            class="ctx-item"
            @click="ctxSend(ctxOrder)"
          >
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M22 2 11 13" />
              <path d="M22 2 15 22l-4-9-9-4 20-7Z" />
            </svg>
            {{
              ctxIsMulti(ctxOrder)
                ? `Отправить выбранные (${selectedCount})`
                : "Отправить курьеру"
            }}
          </button>
          <div class="ctx-sep"></div>
          <button class="ctx-item" @click="ctxToggleSelect(ctxOrder)">
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <rect x="4" y="4" width="16" height="16" rx="3" />
              <path d="m8.5 12 2.5 2.5 4.5-5" />
            </svg>
            {{
              selectedOrderIds.includes(ctxOrder.id)
                ? "Снять выделение"
                : "Выделить"
            }}
          </button>
          <button
            v-if="orderDistrict(ctxOrder)"
            class="ctx-item"
            @click="ctxSelectDistrict(ctxOrder)"
          >
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M12 21s7-5.3 7-11a7 7 0 1 0-14 0c0 5.7 7 11 7 11Z" />
              <circle cx="12" cy="10" r="2.5" />
            </svg>
            Выделить в столбике с районом «{{ orderDistrict(ctxOrder) }}»
          </button>
          <button
            v-if="orderDistrict(ctxOrder)"
            class="ctx-item"
            @click="ctxSelectDistrictAll(ctxOrder)"
          >
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.9"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M12 21s7-5.3 7-11a7 7 0 1 0-14 0c0 5.7 7 11 7 11Z" />
              <circle cx="12" cy="10" r="2.5" />
            </svg>
            Выделить по району «{{ orderDistrict(ctxOrder) }}» (весь день)
          </button>
          <button class="ctx-item" @click="ctxOpenDistrictPicker">
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M4 6h16M4 12h16M4 18h10" />
            </svg>
            Выделить по району…
          </button>
          <button class="ctx-item" @click="ctxSelectColumn(ctxOrder)">
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <rect x="4" y="4" width="16" height="16" rx="3" />
              <path d="M8 9h8M8 12h8M8 15h5" />
            </svg>
            Выделить весь столбик
          </button>
          <button class="ctx-item" @click="ctxSortDistrict(ctxOrder)">
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M7 4v16M4 17l3 3 3-3M17 20V4M14 7l3-3 3 3" />
            </svg>
            Упорядочить столбик по районам
          </button>
          <button
            v-if="ctxOrder.status !== 'delivered' || ctxIsMulti(ctxOrder)"
            class="ctx-item"
            @click="ctxDeliver(ctxOrder)"
          >
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <circle cx="12" cy="12" r="9" />
              <path d="m8 12.5 2.7 2.7L16 9.5" />
            </svg>
            {{
              ctxIsMulti(ctxOrder)
                ? `Отметить доставленными (${selectedCanDeliverCount})`
                : "Отметить доставленным"
            }}
          </button>
        </template>
        <template v-if="ctxOrder.status !== 'cancelled'">
          <div class="ctx-sep"></div>
          <button class="ctx-item" @click="ctxMoveDay(ctxOrder)">
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <rect x="3" y="5" width="18" height="16" rx="2" />
              <path d="M8 3v4M16 3v4M3 10h18" />
            </svg>
            {{
              ctxIsMulti(ctxOrder)
                ? "Перенести выбранные на другой день…"
                : "Перенести на другой день…"
            }}
          </button>
        </template>
        <template
          v-if="
            ctxOrder.status === 'delivered' ||
            (selectedOrderIds.includes(ctxOrder.id) &&
              selectedDeliveredCount > 0)
          "
        >
          <div class="ctx-sep"></div>
          <button class="ctx-item" @click="ctxReturn(ctxOrder)">
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M9 14 4 9l5-5" />
              <path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11" />
            </svg>
            {{
              ctxIsMulti(ctxOrder)
                ? `Вернуть выбранные (${selectedDeliveredCount})`
                : "Вернуть в неотвезённые"
            }}
          </button>
        </template>
        <template
          v-if="
            isSelectable(ctxOrder) ||
            (selectedOrderIds.includes(ctxOrder.id) && selectedCount > 0)
          "
        >
          <div class="ctx-sep"></div>
          <button class="ctx-item danger" @click="ctxCancel(ctxOrder)">
            <svg
              width="14"
              height="14"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.8"
              stroke-linecap="round"
            >
              <path d="M6 6l12 12M18 6 6 18" />
            </svg>
            {{
              ctxIsMulti(ctxOrder)
                ? `Отменить выбранные (${selectedCount})`
                : "Отменить заказ"
            }}
          </button>
        </template>
        <div class="ctx-sep"></div>
        <button class="ctx-item danger" @click="ctxDelete(ctxOrder)">
          <svg
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.8"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path d="M4 7h16M9 7V4h6v3M7 7l1 13h8l1-13" />
          </svg>
          {{
            ctxIsMulti(ctxOrder)
              ? `Удалить выбранные (${selectedCount})`
              : "Удалить заказ"
          }}
        </button>
      </div>

      <!-- ===== Address modal ===== -->
      <div v-if="addrModal" class="modal-bg">
        <div class="modal narrow">
          <h3>
            {{ addrForm.id ? "Карточка адреса" : "Новый адрес" }}
            <button class="x" @click="addrModal = false">
              <svg
                width="14"
                height="14"
                viewBox="0 0 24 24"
                fill="none"
                stroke="currentColor"
                stroke-width="2"
                stroke-linecap="round"
              >
                <path d="M6 6l12 12M18 6 6 18" />
              </svg>
            </button>
          </h3>
          <div class="form-grid one">
            <div class="field">
              <label>Канонический адрес</label
              ><input v-model="addrForm.canonical" class="inp" />
            </div>
            <div class="field">
              <label>Район</label>
              <select v-model="addrForm.districtId" class="inp">
                <option value="">—</option>
                <option v-for="d in districts" :key="d.id" :value="d.id">
                  {{ d.name }}
                </option>
              </select>
            </div>
            <div class="field">
              <label>Индивидуальная цена ₽/бут (пусто = обычный тариф)</label
              ><input
                v-model="addrForm.pricePerBottle"
                type="number"
                class="inp"
                placeholder="обычный тариф"
              />
            </div>
            <div class="field">
              <label>Телефоны (через запятую)</label
              ><input v-model="addrForm.phones" class="inp" />
            </div>
            <div class="field">
              <label>Синонимы (по одному в строке)</label
              ><textarea
                v-model="addrForm.aliases"
                class="inp"
                rows="3"
              ></textarea>
            </div>
            <div class="field">
              <label>Примечания</label
              ><input v-model="addrForm.notes" class="inp" />
            </div>
            <label class="chk"
              ><input v-model="addrForm.isOrg" type="checkbox" />
              Организация</label
            >
            <label class="chk"
              ><input v-model="addrForm.isPermanent" type="checkbox" />
              Постоянный</label
            >
          </div>
          <div class="modal-foot">
            <div class="grow"></div>
            <button class="btn ghost" @click="addrModal = false">
              Закрыть
            </button>
            <button class="btn primary" @click="saveAddress">Сохранить</button>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
