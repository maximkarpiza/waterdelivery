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

type AnyObj = Record<string, any>;

const appState = ref<AnyObj>({
  serverUrl: "",
  hasToken: false,
  snapshot: null,
  pendingCount: 0,
  lastSyncAt: 0,
  lastError: "",
});
const snapshot = computed<AnyObj | null>(() => appState.value.snapshot || null);
const me = computed<AnyObj | null>(() => snapshot.value?.me || null);
const isAdmin = computed(() => !!me.value?.roles?.includes("admin"));
const isDispatcher = computed(
  () => isAdmin.value || !!me.value?.roles?.includes("dispatcher"),
);

function applyState(jsonStr: string) {
  try {
    const s = JSON.parse(jsonStr);
    if (s && typeof s === "object") {
      // Если есть неотправленные изменения (очередь), не затираем локальное
      // оптимистичное состояние устаревшим снимком сервиса.
      const keepLocal =
        appState.value.snapshot && s.snapshot && Number(s.pendingCount) > 0;
      appState.value = keepLocal
        ? { ...s, snapshot: appState.value.snapshot }
        : s;
    }
    if (appState.value.hasToken) void ensureHistory();
  } catch (e) {
    console.error("bad state", e);
  }
}

async function refresh() {
  try {
    applyState(await Svc.GetState());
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
const waiting = ref<{ userId: string; pollToken: string } | null>(null);
const authError = ref("");
const adminLogin = ref("admin");
const adminPassword = ref("");

async function saveServer() {
  applyState(await Svc.SetServer(serverUrl.value));
  authError.value = "";
}

async function requestAccess() {
  authError.value = "";
  if (!reqName.value.trim()) {
    authError.value = "Введите имя";
    return;
  }
  applyState(await Svc.SetServer(serverUrl.value));
  const raw = await Svc.RequestAccess(reqName.value.trim(), "PC", "windows");
  const res = JSON.parse(raw);
  if (!res.ok) {
    authError.value = res.error || "Не удалось отправить заявку";
    return;
  }
  waiting.value = { userId: res.userId, pollToken: res.pollToken };
  Svc.AdminRequests; // noop to keep bindings referenced
}

async function pollAccess() {
  if (!waiting.value) return;
  const raw = await Svc.PollAccess(
    waiting.value.userId,
    waiting.value.pollToken,
  );
  const res = JSON.parse(raw);
  if (res.ok && res.status === "approved" && res.state) {
    applyState(JSON.stringify(res.state));
    waiting.value = null;
  } else if (res.ok && res.status === "rejected") {
    authError.value = "Заявка отклонена администратором";
    waiting.value = null;
  }
}

async function loginAdmin() {
  authError.value = "";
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
  if (isAdmin.value) loadRequests();
}

async function logout() {
  applyState(await Svc.Logout());
  waiting.value = null;
}

async function doSync() {
  applyState(await Svc.Sync());
}

// ---------- helpers ----------
const paymentLabels: AnyObj = {
  cash: "Наличные",
  cashless: "Безнал",
  terminal: "Терминал",
  mixed: "Смешанная",
};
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
const bottomBar = ref<HTMLElement | null>(null);
// Центрируем в ленте всегда сегодняшнюю дату; выбор другого дня ленту не сдвигает.
function centerToday(smooth = true) {
  const bar = bottomBar.value;
  if (!bar) return;
  const el = bar.querySelector<HTMLElement>(".daytab.today");
  if (!el) return;
  const barRect = bar.getBoundingClientRect();
  const elRect = el.getBoundingClientRect();
  const target =
    bar.scrollLeft +
    (elRect.left + elRect.width / 2) -
    (barRect.left + barRect.width / 2);
  bar.scrollTo({
    left: Math.max(0, target),
    behavior: smooth ? "smooth" : "auto",
  });
}
function scheduleCenter(smooth = false) {
  nextTick(() => {
    requestAnimationFrame(() => {
      centerToday(smooth);
      requestAnimationFrame(() => centerToday(smooth));
    });
  });
}
watch(
  () => dateTabs.value.join(","),
  (nv, ov) => {
    if (nv !== ov) scheduleCenter(false);
  },
);
const onWindowResize = () => scheduleCenter(false);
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
      return (a.createdAt || 0) - (b.createdAt || 0);
    }),
);
function colOrders(courierId: string) {
  return dayOrders.value
    .filter((o: AnyObj) => o.courierId === courierId && matchesBoard(o))
    .slice()
    .sort(sortBySeq);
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
  const res = await Svc.Mutate(entity, JSON.stringify(data));
  applyState(res);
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
  const res = await Svc.MutateBatch(JSON.stringify(prepared));
  applyState(res);
}

// ---------- kanban dnd & multi-select ----------
const selectedOrderIds = ref<string[]>([]);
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
}
// В режиме выделения клик по карточке переключает выделение, а не открывает её.
function onCardClick(o: AnyObj) {
  if (selectedOrderIds.value.length > 0) {
    if (isMovable(o)) toggleSelect(o.id);
    return;
  }
  openOrder(o);
}
watch(activeDate, () => {
  selectedOrderIds.value = [];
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
function clearDrag() {
  dragId.value = null;
  overCol.value = null;
  overCardId.value = null;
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
  await mutate("order", {
    ...o,
    status: "delivered",
    deliveredAt: Date.now(),
  });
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
  await mutateBatch(
    orders.map((o, i) => ({
      entity: "order",
      data: {
        ...o,
        status: "delivered",
        deliveredAt: base + i,
        updatedAt: base + i,
      },
    })),
  );
  showToast(`Отмечено доставленными: ${orders.length}`);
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

// Вставить группу заказов перед целевой карточкой в её столбике.
async function insertOrdersBefore(ids: string[], target: AnyObj) {
  const colKey = target.courierId;
  if (!colKey) return;
  const orders = ids
    .map((id) => allOrders.value.find((x: AnyObj) => x.id === id))
    .filter((o) => isMovable(o)) as AnyObj[];
  if (!orders.length) return;
  const movingIds = new Set(orders.map((o) => o.id));
  const rest = colOrders(colKey).filter((x: AnyObj) => !movingIds.has(x.id));
  const idx = rest.findIndex((x: AnyObj) => x.id === target.id);
  if (idx < 0) return;
  rest.splice(idx, 0, ...orders);
  const base = Date.now();
  const items: { entity: string; data: AnyObj }[] = [];
  rest.forEach((x: AnyObj, i: number) => {
    const seq = i + 1;
    if (movingIds.has(x.id)) {
      items.push({
        entity: "order",
        data: {
          ...x,
          courierId: colKey,
          status: x.status === "new" ? "assigned" : x.status,
          routeSeq: seq,
          updatedAt: base + i,
        },
      });
    } else if ((x.routeSeq || 0) !== seq) {
      items.push({
        entity: "order",
        data: { ...x, routeSeq: seq, updatedAt: base + i },
      });
    }
  });
  selectedOrderIds.value = [];
  await mutateBatch(items);
}

async function onDropCol(colKey: string) {
  const id = dragId.value;
  const ids = dragIds.value.slice();
  clearDrag();
  if (!id) return;
  if (ids.length > 1) {
    await moveOrdersTo(ids, colKey);
    return;
  }
  const o = allOrders.value.find((x: AnyObj) => x.id === id);
  if (!o) return;
  if (colKey === "pool") {
    if (!o.courierId && o.status === "new") return;
    if (o.status === "delivered") {
      if (!o.courierId) return;
      mutate("order", { ...o, courierId: "", routeSeq: 0 });
      return;
    }
    mutate("order", { ...o, courierId: "", status: "new", routeSeq: 0 });
  } else {
    if (o.courierId === colKey && o.status !== "new") return;
    const target = colOrders(colKey);
    const maxSeq = target.reduce(
      (m: number, x: AnyObj) => Math.max(m, x.routeSeq || 0),
      0,
    );
    mutate("order", {
      ...o,
      courierId: colKey,
      status: o.status === "new" ? "assigned" : o.status,
      routeSeq: maxSeq + 1,
    });
  }
}

// Перетаскивание карточки на другую карточку: вставка перед ней (порядок
// объезда) или перенос в другой столбик с постановкой на это место.
async function onDropOnCard(target: AnyObj) {
  const id = dragId.value;
  const ids = dragIds.value.slice();
  clearDrag();
  if (!id || id === target.id) return;
  if (ids.length > 1) {
    await insertOrdersBefore(ids, target);
    return;
  }
  const o = allOrders.value.find((x: AnyObj) => x.id === id);
  if (!o) return;
  if (!target.courierId) return;
  const colKey = target.courierId;
  const rest = colOrders(colKey).filter((x: AnyObj) => x.id !== id);
  const idx = rest.findIndex((x: AnyObj) => x.id === target.id);
  if (idx < 0) return;
  rest.splice(idx, 0, o);
  const base = Date.now();
  const items: { entity: string; data: AnyObj }[] = [];
  rest.forEach((x: AnyObj, i: number) => {
    const seq = i + 1;
    if (x.id === id) {
      items.push({
        entity: "order",
        data: {
          ...o,
          courierId: colKey,
          status: o.status === "new" ? "assigned" : o.status,
          routeSeq: seq,
          updatedAt: base + i,
        },
      });
    } else if ((x.routeSeq || 0) !== seq) {
      items.push({
        entity: "order",
        data: { ...x, routeSeq: seq, updatedAt: base + i },
      });
    }
  });
  if (items.length) await mutateBatch(items);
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
      data: { ...o, status: "sent", updatedAt: base + i },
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
  void moveOrdersTo([o.id], colKey);
}
function ctxSend(o: AnyObj) {
  closeCardMenu();
  void mutate("order", { ...o, status: "sent" });
}
function ctxMoveDay(o: AnyObj) {
  closeCardMenu();
  selectedOrderIds.value = [o.id];
  openMoveDayModal();
}
function ctxToggleSelect(o: AnyObj) {
  closeCardMenu();
  toggleSelect(o.id);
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
  if (
    !(await uiConfirm(`Отменить заказ «${o.addressText}»?`, {
      title: "Отменить заказ",
      confirmLabel: "Отменить",
    }))
  )
    return;
  await mutate("order", { ...o, status: "cancelled" });
  showToast(`Заказ «${o.addressText}» отменён`);
}
function anyModalOpen(): boolean {
  return (
    uiDialog.open ||
    orderModal.value ||
    routeModal.value ||
    addrModal.value ||
    mergeModal.value ||
    moveDayModal.value ||
    staffModal.value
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
  if (e.key === "Escape" && ctxMenu.value) closeCardMenu();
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
const settingsForm = reactive<AnyObj>({
  serverUrl: "",
  city: "",
  deposit: 600,
  pumpPrice: 0,
  serviceMin: 10,
  groupRadius: 100,
  geoapifyKey: "",
  bridgeUrl: "",
  t1: 300,
  t2: 275,
  t3: 250,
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
  settingsForm.bridgeUrl = s.bridge_url || "";
  settingsForm.t1 = tariffPerBottle(1) ?? 300;
  settingsForm.t2 = tariffPerBottle(2) ?? 275;
  settingsForm.t3 = tariffPerBottle(3) ?? 250;
}
async function saveSettings() {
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
    ["bridge_url", String(settingsForm.bridgeUrl || "").trim()],
    ["tariffs", tariffsVal],
  ];
  if (isAdmin.value) {
    pairs.push(
      ["deposit", String(Number(settingsForm.deposit) || 0)],
      ["pump_price", String(Number(settingsForm.pumpPrice) || 0)],
    );
  }
  const base = Date.now();
  await mutateBatch(
    pairs.map(([key, value], i) => ({
      entity: "setting",
      data: { key, value, updatedAt: base + i },
    })),
  );
  showToast("Настройки сохранены");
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

function openRouteModal(courierId?: string) {
  routeForm.courierId = courierId || couriers.value[0]?.id || "";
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

function chooseAddress(a: AnyObj) {
  orderForm.addressId = a.id;
  orderForm.addressText = a.canonical;
  addressSuggest.value = a.canonical;
  orderForm.district = districtName(a.districtId);
  orderForm.isOrg = !!a.isOrg;
  if (a.phones?.length) orderForm.phone = a.phones[0];
  const last = allOrders.value
    .filter(
      (o: AnyObj) =>
        (o.addressId === a.id ||
          normAddr(o.addressText) === normAddr(a.canonical)) &&
        o.status !== "cancelled",
    )
    .sort((x: AnyObj, y: AnyObj) => (y.createdAt || 0) - (x.createdAt || 0))[0];
  if (last) {
    orderForm.bottles = last.bottles || 1;
    orderForm.payment = last.payment || "cash";
    orderForm.kind = last.kind || "water";
    if (last.note) orderForm.note = last.note;
    orderForm.pricePerBottle = a.pricePerBottle;
    recalcPrice();
  } else {
    orderForm.bottles = 1;
    orderForm.pricePerBottle = a.pricePerBottle;
    recalcPrice();
  }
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
  if (target && dist && target.districtId !== dist.id) {
    data.addressId = target.id;
    data.addressText = target.canonical;
    await mutateBatch([
      {
        entity: "order",
        data: { ...data, updatedAt: now },
      },
      {
        entity: "address",
        data: {
          ...target,
          districtId: dist.id,
          updatedAt: now + 1,
        },
      },
    ]);
    showToast(`Район адреса «${target.canonical}»: ${dist.name}`);
  } else {
    await mutate("order", data);
  }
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
function ctxDelete(o: AnyObj) {
  closeCardMenu();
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
  "orders" | "addresses" | "cash" | "reports" | "admin" | "settings"
>("orders");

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

// ---------- admin requests ----------
const requests = ref<any[]>([]);
const reqForms = reactive<Record<string, AnyObj>>({});
const reqError = ref("");

async function loadRequests() {
  reqError.value = "";
  const raw = await Svc.AdminRequests();
  const res = JSON.parse(raw);
  if (!res.ok) {
    reqError.value = res.error || "Ошибка загрузки заявок";
    requests.value = [];
    return;
  }
  requests.value = res.requests || [];
  for (const r of requests.value) {
    if (!reqForms[r.id]) {
      reqForms[r.id] = {
        roles: (r.roles && r.roles.length ? r.roles : ["dispatcher"]).filter(
          (x: string) => x !== "admin",
        ),
        ratePerBottle: r.ratePerBottle || 0,
        showPhone: r.permissions?.show_phone !== false,
        showKanban: r.permissions?.kanban !== false,
        courierId: r.courierId || "",
      };
    }
  }
}
async function approveReq(r: AnyObj) {
  const f = reqForms[r.id];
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
    reqError.value = res.error || "Ошибка подтверждения";
    return;
  }
  if (res.state) applyState(JSON.stringify(res.state));
  await loadRequests();
}
async function rejectReq(r: AnyObj) {
  if (
    !(await uiConfirm(`Отклонить заявку «${r.name}»?`, {
      title: "Отклонить заявку",
      confirmLabel: "Отклонить",
    }))
  )
    return;
  const raw = await Svc.AdminReject(r.id);
  const res = JSON.parse(raw);
  if (res.state) applyState(JSON.stringify(res.state));
  await loadRequests();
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
  roles: ["dispatcher"],
  ratePerBottle: 0,
  showPhone: true,
  showKanban: true,
  courierId: "",
});
async function toggleCourierKanban(u: AnyObj) {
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
    (u: AnyObj) =>
      !u.deleted && u.id !== "u-admin" && !(u.roles || []).includes("admin"),
  ),
);

function openStaffModal(u: AnyObj | null) {
  if (u) {
    staffEditing.value = true;
    Object.assign(staffForm, {
      id: u.id,
      name: u.name,
      roles: (u.roles || []).filter((r: string) => r !== "admin"),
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
  if (!staffForm.name.trim()) {
    await uiAlert("Укажите имя сотрудника", { title: "Не хватает данных" });
    return;
  }
  if (!staffForm.roles.length) {
    await uiAlert("Выберите хотя бы одну роль", { title: "Не хватает данных" });
    return;
  }
  const base: AnyObj = {
    id: staffForm.id,
    name: staffForm.name.trim(),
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
    });
  } else {
    await mutate("user_create", {
      ...base,
      permissions: perms,
    });
  }
}
function staffRolesText(u: AnyObj) {
  return (u.roles || []).map((r: string) => roleLabels[r] || r).join(", ");
}
function staffCourierName(u: AnyObj) {
  if (!u.courierId) return "—";
  return users.value.find((x: AnyObj) => x.id === u.courierId)?.name || "—";
}

// ---------- Обновления приложения ----------
const isAndroid = /Android/i.test(navigator.userAgent);
const updateInfo = ref<AnyObj | null>(null);
const updateBusy = ref(false);
const updateError = ref("");
let desktopUpdate: any = null;

async function checkAppUpdate() {
  try {
    if (isAndroid) {
      const res = await Svc.CheckUpdate();
      if (res && res.available) updateInfo.value = res.info || res;
      return;
    }
    const { check } = await import("@tauri-apps/plugin-updater");
    const update = await check();
    if (update) {
      desktopUpdate = update;
      updateInfo.value = {
        desktop: true,
        versionName: update.version,
        notes: update.body || "",
      };
    }
  } catch {
    /* проверка обновлений не должна мешать работе */
  }
}
async function installUpdate() {
  if (!updateInfo.value) return;
  updateBusy.value = true;
  updateError.value = "";
  try {
    if (isAndroid) {
      const res = await Svc.DownloadInstallUpdate(updateInfo.value);
      if (res && res.ok === false)
        updateError.value = res.error || "Не удалось скачать обновление";
      else updateInfo.value = null;
    } else if (desktopUpdate) {
      await desktopUpdate.downloadAndInstall();
      const { relaunch } = await import("@tauri-apps/plugin-process");
      await relaunch();
    }
  } catch (e: any) {
    updateError.value = String(
      e?.message || e || "Не удалось установить обновление",
    );
  } finally {
    updateBusy.value = false;
  }
}

// ---------- lifecycle ----------
let timer: number | undefined;
onMounted(async () => {
  window.addEventListener("resize", onWindowResize);
  window.addEventListener("keydown", onGlobalKey);
  await refresh();
  scheduleCenter(false);
  await ensureHistory();
  scheduleCenter(false);
  setTimeout(() => centerToday(false), 300);
  serverUrl.value = appState.value.serverUrl || serverUrl.value;
  if (!cashCourierId.value) cashCourierId.value = couriers.value[0]?.id || "";
  if (isAdmin.value) loadRequests();
  if (isAndroid) {
    try {
      await Svc.RequestNativePermissions();
    } catch {
      /* разрешения запрашиваются по возможности */
    }
  }
  void checkAppUpdate();
  timer = window.setInterval(async () => {
    if (waiting.value) await pollAccess();
    await refresh();
    if (!cashCourierId.value && couriers.value.length)
      cashCourierId.value = couriers.value[0].id;
  }, 4000);
});
onUnmounted(() => {
  if (timer) clearInterval(timer);
  window.removeEventListener("resize", onWindowResize);
  window.removeEventListener("keydown", onGlobalKey);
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
  <!-- ===== Вход / доступ ===== -->
  <div v-if="!appState.hasToken || !me" class="auth-page">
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
        <p class="auth-lead">
          Введите имя — администратор подтвердит доступ с этого устройства.
        </p>
        <template v-if="!waiting">
          <label class="lbl" for="auth-name">Имя</label>
          <input
            id="auth-name"
            v-model="reqName"
            class="inp auth-input"
            placeholder="Сергей Петрович"
            @keyup.enter="requestAccess"
          />
          <button class="btn primary wide auth-submit" @click="requestAccess">
            Запросить доступ
          </button>
        </template>
        <template v-else>
          <div class="waiting">
            Заявка отправлена. Ждём подтверждения администратора…
          </div>
          <button class="btn ghost wide auth-submit" @click="pollAccess">
            Проверить сейчас
          </button>
        </template>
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
        <button class="btn primary wide auth-submit" @click="loginAdmin">
          Войти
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
          v-if="isAdmin"
          class="nav-item"
          :class="{ active: tab === 'admin' }"
          title="Заявки на доступ"
          @click="
            tab = 'admin';
            loadRequests();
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
          @click="doSync"
        >
          <span
            class="dot"
            :class="{
              ok: !appState.lastError && appState.lastSyncAt,
              warn: appState.pendingCount > 0 || appState.lastError,
            }"
          ></span>
          <span class="sync-label">{{
            appState.lastError
              ? "Нет связи"
              : appState.pendingCount
                ? "Очередь " + appState.pendingCount
                : "Сохранено"
          }}</span>
          <svg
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
        <button
          class="btn small primary"
          :disabled="updateBusy"
          @click="installUpdate"
        >
          {{ updateBusy ? "Загрузка…" : "Обновить" }}
        </button>
        <button class="btn small ghost" @click="updateInfo = null">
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
              @click="openRouteModal()"
            >
              Маршрут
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
              Тянете <b>{{ dragCount }} заказов</b> — отпустите в столбик
              курьера или на карточку, чтобы вставить группу перед ней
            </template>
            <template v-else>
              Тянете <b>«{{ dragAddress }}»</b> — отпустите в столбик курьера,
              чтобы назначить, или на карточку, чтобы встать перед ней в
              маршруте
            </template>
          </div>
          <div v-else-if="selectedOrderIds.length" class="selection-bar">
            <span class="sel-count">Выбрано: {{ selectedCount }}</span>
            <span class="muted" style="font-size: 12px">Переместить:</span>
            <button
              v-for="c in couriers"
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
            <button class="btn small" @click="selectedOrderIds = []">
              Снять выбор
            </button>
          </div>
        </div>
        <div class="board" :class="{ 'is-dragging': !!dragId }">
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
            </div>
            <div class="cards">
              <div
                v-for="o in poolOrders"
                :key="o.id"
                class="card compact"
                :class="[
                  orderCardClass(o),
                  { selected: selectedOrderIds.includes(o.id) },
                ]"
                :draggable="isMovable(o)"
                @dragstart="onDragStart($event, o.id)"
                @dragend="onDragEnd"
                @click="onCardClick(o)"
                @contextmenu.prevent="openCardMenu($event, o)"
              >
                <div class="card-top">
                  <input
                    v-if="selectedOrderIds.length && isMovable(o)"
                    type="checkbox"
                    class="card-check"
                    :checked="selectedOrderIds.includes(o.id)"
                    title="Выбрать для группового перемещения"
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
                    <span class="card-price">{{ o.priceTotal }} ₽</span>
                    <span
                      v-if="orderDistrict(o)"
                      class="district-tag"
                      :title="'Район: ' + orderDistrict(o)"
                      >· {{ orderDistrict(o) }}</span
                    >
                  </span>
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
                  v-if="o.deposit || o.pumpQty || o.kind === 'exchange'"
                  class="card-extra"
                >
                  <span v-if="o.kind === 'exchange'" class="card-tag"
                    >обмен</span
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
              <div v-if="!poolOrders.length" class="empty-col">
                Нет нераспределённых заказов
              </div>
              <div
                v-if="dragId && overCol === 'pool' && !overCardId"
                class="card-skeleton end"
              >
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
                class="btn small send-btn"
                :class="{ ready: colPending(c.id) > 0 }"
                :disabled="colPending(c.id) === 0"
                @click="sendColumn(c.id)"
              >
                {{
                  colPending(c.id)
                    ? "Отправить (" + colPending(c.id) + ")"
                    : "Отправлено"
                }}
              </button>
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
                  @click="onCardClick(o)"
                  @contextmenu.prevent="openCardMenu($event, o)"
                >
                  <div class="card-top">
                    <input
                      v-if="selectedOrderIds.length && isMovable(o)"
                      type="checkbox"
                      class="card-check"
                      :checked="selectedOrderIds.includes(o.id)"
                      title="Выбрать для группового перемещения"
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
                      <span class="card-price">{{ o.priceTotal }} ₽</span>
                      <span
                        v-if="orderDistrict(o)"
                        class="district-tag"
                        :title="'Район: ' + orderDistrict(o)"
                        >· {{ orderDistrict(o) }}</span
                      >
                    </span>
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
                    v-if="o.deposit || o.pumpQty || o.kind === 'exchange'"
                    class="card-extra"
                  >
                    <span v-if="o.kind === 'exchange'" class="card-tag"
                      >обмен</span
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

      <!-- ===== Admin: access requests ===== -->
      <main v-if="tab === 'admin' && isAdmin" class="page">
        <div class="page-head">
          <h2>Заявки на доступ</h2>
          <button class="btn ghost" @click="loadRequests">Обновить</button>
        </div>
        <div v-if="reqError" class="err">{{ reqError }}</div>
        <div v-for="r in requests" :key="r.id" class="panel req">
          <div class="req-info">
            <b>{{ r.name }}</b>
            <small
              >{{ r.platform || "—" }} · {{ r.device || "—" }} ·
              {{ fmtDateTime(r.createdAt) }}</small
            >
          </div>
          <template v-if="reqForms[r.id]">
            <div class="roles">
              <label
                v-for="(lbl, role) in {
                  dispatcher: 'Диспетчер',
                  courier: 'Курьер',
                  helper: 'Помощник',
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
            <label class="chk"
              ><input v-model="reqForms[r.id].showPhone" type="checkbox" />
              Видит телефон</label
            >
            <label v-if="reqForms[r.id].roles.includes('courier')" class="chk"
              ><input v-model="reqForms[r.id].showKanban" type="checkbox" />
              Показывать столбик в канбане</label
            >
            <div class="row">
              <label class="lbl inline">Ставка ₽/бут</label>
              <input
                v-model="reqForms[r.id].ratePerBottle"
                type="number"
                class="inp small"
              />
              <label
                v-if="reqForms[r.id].roles.includes('helper')"
                class="lbl inline"
                >Курьер</label
              >
              <select
                v-if="reqForms[r.id].roles.includes('helper')"
                v-model="reqForms[r.id].courierId"
                class="inp"
              >
                <option value="">—</option>
                <option v-for="c in couriers" :key="c.id" :value="c.id">
                  {{ c.name }}
                </option>
              </select>
            </div>
            <div class="req-actions">
              <button class="btn primary" @click="approveReq(r)">
                Подтвердить
              </button>
              <button class="btn ghost" @click="rejectReq(r)">Отклонить</button>
            </div>
          </template>
        </div>
        <div v-if="!requests.length && !reqError" class="empty-col">
          Новых заявок нет
        </div>

        <div class="page-head" style="margin-top: 22px">
          <h2>Сотрудники</h2>
          <button class="btn primary" @click="openStaffModal(null)">
            + Добавить сотрудника
          </button>
          <span class="muted" style="font-size: 12px"
            >Сотрудник вводит это имя при первом запуске приложения — доступ
            выдаётся сразу, без заявки.</span
          >
        </div>
        <table class="grid">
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
                <span
                  v-if="u.status === 'pending'"
                  class="tag"
                  style="margin-left: 6px"
                  >ждёт подтверждения</span
                >
              </td>
              <td>{{ staffRolesText(u) }}</td>
              <td>{{ u.ratePerBottle || 0 }} ₽/бут</td>
              <td>
                <span v-if="u.permissions?.show_phone !== false" class="pill ok"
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
              <td style="text-align: right">
                <button class="btn small ghost" @click="openStaffModal(u)">
                  Изменить
                </button>
              </td>
            </tr>
          </tbody>
        </table>
        <div v-if="!staffUsers.length" class="empty-col">
          Сотрудников пока нет
        </div>
      </main>

      <!-- ===== Settings ===== -->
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
          <button class="btn primary" @click="saveSettings">
            Сохранить настройки
          </button>
        </div>
      </main>

      <footer
        v-if="tab === 'orders'"
        ref="bottomBar"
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

      <!-- ===== Move to another day modal ===== -->
      <div
        v-if="moveDayModal"
        class="modal-bg"
        @click.self="moveDayModal = false"
      >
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

      <!-- ===== Auto route modal ===== -->
      <div v-if="routeModal" class="modal-bg" @click.self="routeModal = false">
        <div class="modal">
          <h3>
            Авто-маршрут на {{ shortDate(activeDate) }}
            <button class="x" @click="routeModal = false">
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
          <div class="route-form">
            <div class="field">
              <label>Курьер</label>
              <select v-model="routeForm.courierId" class="inp">
                <option v-for="c in couriers" :key="c.id" :value="c.id">
                  {{ c.name }}
                </option>
              </select>
            </div>
            <template v-if="places.length">
              <div class="field">
                <label>
                  Начало рейса
                  <button
                    type="button"
                    class="link-btn"
                    @click="openSettingsFromRoute"
                  >
                    изменить адреса
                  </button>
                </label>
                <select v-model="routeForm.start" class="inp">
                  <option v-for="p in places" :key="p" :value="p">
                    {{ p }}
                  </option>
                </select>
              </div>
              <div class="field">
                <label>
                  Конец рейса
                  <button
                    type="button"
                    class="link-btn"
                    @click="routeForm.end = routeForm.start"
                  >
                    как начало
                  </button>
                </label>
                <select v-model="routeForm.end" class="inp">
                  <option v-for="p in places" :key="p" :value="p">
                    {{ p }}
                  </option>
                </select>
              </div>
            </template>
            <div v-else class="field span3 route-noplaces">
              <div>
                <b>Адреса старта и финиша не заданы</b>
                <div class="muted" style="font-size: 12px; margin-top: 2px">
                  Добавьте реальные адреса склада, гаража или базы в Настройках.
                </div>
              </div>
              <button
                type="button"
                class="btn primary"
                @click="openSettingsFromRoute"
              >
                Перейти в Настройки
              </button>
            </div>
            <div class="field">
              <label>Загрузка, бутылей</label>
              <input
                v-model.number="routeForm.load"
                type="number"
                min="1"
                class="inp"
              />
            </div>
            <div class="field">
              <label>Выезд</label>
              <input v-model="routeForm.startTime" type="time" class="inp" />
            </div>
            <div class="field">
              <label>Город</label>
              <input
                v-model="routeForm.city"
                class="inp"
                placeholder="как в настройках"
              />
            </div>
          </div>
          <div class="row" style="margin-top: 12px">
            <button
              class="btn primary"
              :disabled="routeLoading"
              @click="callRoutePlan"
            >
              {{ routeLoading ? "Строю маршрут…" : "Построить маршрут" }}
            </button>
            <span v-if="routeLoading" class="muted" style="font-size: 12px"
              >Геокодинг и расчёт по дорогам могут занять до минуты…</span
            >
          </div>
          <div v-if="routeError" class="err" style="margin-top: 10px">
            {{ routeError }}
          </div>
          <template v-if="routeResult">
            <div v-if="routeResult.message" class="route-msg">
              {{ routeResult.message }}
            </div>
            <div v-if="routeResult.totalTime" class="route-totals">
              <span>В пути: {{ fmtDur(routeResult.totalTime) }}</span>
              <span>Пробег: {{ fmtDist(routeResult.totalDist) }}</span>
              <span v-if="routeResult.start"
                >Старт: {{ routeResult.start.label || routeForm.start }}</span
              >
            </div>
            <table v-if="routeResult.rows?.length" class="grid route-table">
              <thead>
                <tr>
                  <th>#</th>
                  <th>Адрес</th>
                  <th>Бут.</th>
                  <th>Прибытие</th>
                  <th>Плечо</th>
                  <th>Статус</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="(r, i) in routeResult.rows" :key="i">
                  <td>
                    <span v-if="r.status === 'ok'" class="route-no">{{
                      routeRowNo(r, i)
                    }}</span>
                    <span v-else class="muted">—</span>
                  </td>
                  <td>
                    <b>{{ r.address }}</b>
                    <div v-if="r.isOrg" class="meta" style="margin-top: 3px">
                      <span class="tag org">Организация</span>
                    </div>
                  </td>
                  <td>{{ r.qty }}</td>
                  <td>{{ r.eta || "—" }}</td>
                  <td>
                    {{
                      r.sameVisit
                        ? "там же"
                        : fmtDur(r.legDuration) + " · " + fmtDist(r.legDistance)
                    }}
                  </td>
                  <td>
                    <span v-if="r.status === 'ok'" class="pill ok"
                      >в маршруте</span
                    >
                    <span v-else class="pill warn">уточнить: {{ r.note }}</span>
                  </td>
                </tr>
              </tbody>
            </table>
            <div v-if="routeResult.remaining?.length" class="route-remaining">
              Осталось на следующий рейс:
              {{ routeResult.remaining.length }} адр. —
              {{ remainingBottles(routeResult.remaining) }} бут.
            </div>
          </template>
          <div class="modal-foot">
            <div class="grow"></div>
            <button class="btn ghost" @click="routeModal = false">
              Закрыть
            </button>
            <button
              class="btn primary"
              :disabled="
                !routeResult ||
                !(routeResult.rows || []).some(
                  (r: any) => r.id && r.status === 'ok',
                )
              "
              @click="applyRouteOrder"
            >
              Применить порядок
            </button>
          </div>
        </div>
      </div>

      <!-- ===== Staff modal ===== -->
      <div v-if="staffModal" class="modal-bg" @click.self="staffModal = false">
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
              <label>Имя (как будет вводить в приложении)</label>
              <input
                v-model="staffForm.name"
                class="inp"
                placeholder="Сергей Петрович"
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
      <div v-if="orderModal" class="modal-bg" @click.self="orderModal = false">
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
                <option v-for="c in couriers" :key="c.id" :value="c.id">
                  {{ c.name }}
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
      <div v-if="mergeModal" class="modal-bg" @click.self="mergeModal = false">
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

      <!-- ===== Своё окно подтверждения/предупреждения ===== -->
      <div
        v-if="uiDialog.open"
        class="ui-dialog-bg"
        @click.self="closeUiDialog(!!uiDialog.alertOnly)"
      >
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
            v-for="c in couriers.filter(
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
              (ctxOrder.status === 'assigned' || ctxOrder.status === 'new')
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
            Отправить курьеру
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
            Выделить все с районом «{{ orderDistrict(ctxOrder) }}»
          </button>
          <button
            v-if="ctxOrder.status !== 'delivered'"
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
            Отметить доставленным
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
            Перенести на другой день…
          </button>
        </template>
        <template v-if="ctxOrder.status === 'delivered'">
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
            Вернуть в неотвезённые
          </button>
        </template>
        <template v-if="isSelectable(ctxOrder)">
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
            Отменить заказ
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
          Удалить заказ
        </button>
      </div>

      <!-- ===== Address modal ===== -->
      <div v-if="addrModal" class="modal-bg" @click.self="addrModal = false">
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
