<script setup lang="ts">
import { computed, onMounted, onUnmounted, reactive, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import * as Svc from "./service";

type AnyObj = Record<string, any>;

const state = reactive<AnyObj>({
  serverUrl: "",
  hasToken: false,
  snapshot: null,
  pendingCount: 0,
  lastSyncAt: 0,
  lastError: "",
});

const authMode = ref<"staff" | "admin">("staff");
const reqName = ref("");
const adminLogin = ref("admin");
const adminPassword = ref("");
const waiting = ref<{ userId: string; pollToken: string } | null>(null);
const authError = ref("");
const toast = ref("");
let toastTimer: number | undefined;
function showToast(msg: string) {
  toast.value = msg;
  if (toastTimer) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (toast.value = ""), 2600);
}

function applyState(raw: string) {
  try {
    const s = JSON.parse(raw);
    if (!s || typeof s !== "object") return;
    const keepLocal =
      state.snapshot && s.snapshot && Number(s.pendingCount) > 0;
    if (keepLocal) s.snapshot = state.snapshot;
    Object.assign(state, s);
  } catch (e) {
    console.error("state", e);
  }
}
async function refresh() {
  try {
    applyState(await Svc.GetState());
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

// ---------- Вход ----------
async function requestAccess() {
  authError.value = "";
  if (!reqName.value.trim()) {
    authError.value = "Введите имя";
    return;
  }
  try {
    const res = JSON.parse(
      await Svc.RequestAccess(reqName.value.trim(), "Android", "android"),
    );
    if (!res.ok) {
      authError.value = res.error || "Не удалось отправить заявку";
      return;
    }
    waiting.value = { userId: res.userId, pollToken: res.pollToken };
  } catch {
    authError.value = "Нет связи с сервером";
  }
}
async function pollAccess() {
  if (!waiting.value) return;
  try {
    const res = JSON.parse(
      await Svc.PollAccess(waiting.value.userId, waiting.value.pollToken),
    );
    if (res.ok && res.status === "approved" && res.state) {
      applyState(JSON.stringify(res.state));
      waiting.value = null;
      await refresh();
    } else if (res.ok && res.status === "rejected") {
      authError.value = "Заявка отклонена администратором";
      waiting.value = null;
    }
  } catch {
    /* повторим на следующем тике */
  }
}
async function loginAdmin() {
  authError.value = "";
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
  }
}
async function logout() {
  applyState(await Svc.Logout());
  waiting.value = null;
  activeTab.value = firstTab.value;
}
async function doSync() {
  try {
    applyState(await Svc.Sync());
  } catch {
    showToast("Не удалось синхронизироваться");
  }
}

// ---------- Навигация ----------
type TabId = "dispatcher" | "courier" | "helper" | "more";
const activeTab = ref<TabId>("dispatcher");
const tabs = computed<{ id: TabId; label: string; icon: string }[]>(() => {
  const list: { id: TabId; label: string; icon: string }[] = [];
  if (isDispatcher.value)
    list.push({ id: "dispatcher", label: "Заказы", icon: "▤" });
  if (isCourier.value)
    list.push({ id: "courier", label: "Доставки", icon: "◉" });
  if (roles.value.includes("helper"))
    list.push({ id: "helper", label: "Помощник", icon: "☑" });
  list.push({ id: "more", label: "Ещё", icon: "⋯" });
  return list;
});
const firstTab = computed<TabId>(() => tabs.value[0]?.id || "more");
watch(firstTab, (t) => {
  if (!tabs.value.some((x) => x.id === activeTab.value)) activeTab.value = t;
});

// ---------- Заказы ----------
const dispatcherFilter = ref<"all" | "new" | "assigned" | "sent" | "delivered">(
  "all",
);
const dispatcherCourier = ref("");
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
const courierOrders = computed(() =>
  dayOrders.value
    .filter(
      (o) =>
        o.courierId === me.value?.id &&
        ["sent", "received", "viewed", "delivered"].includes(o.status),
    )
    .sort((a, b) => (a.routeSeq || 999) - (b.routeSeq || 999)),
);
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
const sheet = ref<"order" | "new" | "calls" | "expense" | null>(null);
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
});
const editingOrder = ref<AnyObj | null>(null);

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
  if (orderForm.kind === "exchange") {
    orderForm.priceTotal = pumpSum;
    return;
  }
  const pb =
    orderForm.pricePerBottle != null && orderForm.pricePerBottle !== ""
      ? Number(orderForm.pricePerBottle)
      : tariffPerBottle(b);
  orderForm.priceTotal = pb * b + pumpSum;
}

function pickAddress(a: AnyObj) {
  orderForm.addressId = a.id;
  orderForm.addressText = a.canonical;
  orderForm.district = districtName(a.districtId);
  orderForm.phone = (a.phones || [])[0] || orderForm.phone;
  orderForm.isOrg = !!a.isOrg;
  orderForm.pricePerBottle = addressPrice(a);
  addressQuery.value = a.canonical;
  showSuggest.value = false;
  recalcForm();
}
function openNewOrder() {
  editingOrder.value = null;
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
  });
  addressQuery.value = "";
  activeOrder.value = null;
  recalcForm();
  sheet.value = "new";
}
function openOrder(o: AnyObj) {
  activeOrder.value = o;
  sheet.value = "order";
}
function openEditOrder(o: AnyObj) {
  editingOrder.value = o;
  Object.assign(orderForm, JSON.parse(JSON.stringify(o)));
  orderForm.pumpQty = Number(orderForm.pumpQty) || 0;
  if (!orderForm.depositBottles && Number(orderForm.deposit) > 0) {
    const dep = Number(settings.value.deposit || 600);
    orderForm.depositBottles = dep
      ? Math.round(Number(orderForm.deposit) / dep)
      : 0;
  }
  addressQuery.value = orderForm.addressText || "";
  showSuggest.value = false;
  if (orderForm.priceTotal == null) recalcForm();
  sheet.value = "new";
}
function closeSheet() {
  sheet.value = null;
  activeOrder.value = null;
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
    deliveryDate: workday(orderForm.deliveryDate || selectedDate.value),
    status: isNew
      ? orderForm.courierId
        ? "assigned"
        : "new"
      : orderForm.status || "new",
    updatedAt: now,
  };
  if (isNew) {
    data.createdAt = now;
    data.createdBy = me.value?.id || "";
  }
  if (data.courierId && data.status === "new") data.status = "assigned";
  if (dist) data.district = dist.name;
  sheet.value = null;
  if (data.deliveryDate !== selectedDate.value)
    selectedDate.value = data.deliveryDate;
  applyState(await Svc.Mutate("order", JSON.stringify(data)));
}
function uid(prefix: string) {
  return `${prefix}-${Math.random().toString(36).slice(2, 10)}${Date.now().toString(36).slice(-4)}`;
}

async function updateOrder(o: AnyObj, patch: AnyObj, msg?: string) {
  const data: AnyObj = { ...o, ...patch, updatedAt: Date.now() };
  if (data.status === "delivered" && !data.deliveredAt)
    data.deliveredAt = Date.now();
  if (data.status === "received" && !data.receivedAt)
    data.receivedAt = Date.now();
  if (data.status === "sent" && !data.sentAt) data.sentAt = Date.now();
  if (data.status === "viewed" && !data.viewedAt) data.viewedAt = Date.now();
  applyState(await Svc.Mutate("order", JSON.stringify(data)));
  if (sheet.value === "order") activeOrder.value = data;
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
  await updateOrder(
    o,
    { status: "sent", sentAt: Date.now() },
    "Отправлен курьеру",
  );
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
function saveActiveOrderEdits() {
  const o = activeOrder.value;
  if (!o) return;
  const data = {
    ...o,
    payment: activeOrder.value!.payment,
    paymentDetails: activeOrder.value!.paymentDetails,
    note: activeOrder.value!.note,
    updatedAt: Date.now(),
  };
  Svc.Mutate("order", JSON.stringify(data)).then((raw) => {
    applyState(raw);
    activeOrder.value = data;
    showToast("Сохранено");
    closeSheet();
  });
}

// ---------- Звонки ----------
const calls = ref<AnyObj[]>([]);
const callsLoading = ref(false);
async function loadCalls() {
  callsLoading.value = true;
  try {
    const res = await invoke<any>("list_calls", { limit: 40 });
    const arr = Array.isArray(res) ? res : res?.calls || res?.data?.calls || [];
    calls.value = Array.isArray(arr) ? arr : [];
  } catch {
    calls.value = [];
  } finally {
    callsLoading.value = false;
  }
}
function openCalls() {
  sheet.value = "calls";
  void loadCalls();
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
const cashTab = ref<"deliveries" | "cash">("deliveries");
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
async function markShift(kind: "loaded" | "finished") {
  const now = Date.now();
  const existing = (snap.value?.shifts || []).find(
    (s: AnyObj) => s.userId === me.value?.id && s.date === selectedDate.value,
  );
  const data = {
    userId: me.value?.id || "",
    date: selectedDate.value,
    loadedAt: existing?.loadedAt || 0,
    finishedAt: existing?.finishedAt || 0,
    updatedAt: now,
  };
  if (kind === "loaded") data.loadedAt = now;
  else data.finishedAt = now;
  applyState(await Svc.Mutate("shift", JSON.stringify(data)));
  showToast(kind === "loaded" ? "Смена: загрузился" : "Смена: закончил");
}
const todayShift = computed(() =>
  (snap.value?.shifts || []).find(
    (s: AnyObj) => s.userId === me.value?.id && s.date === selectedDate.value,
  ),
);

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
async function loadRequests() {
  if (!isAdmin.value) return;
  try {
    const res = JSON.parse(await Svc.AdminRequests());
    requests.value = res.ok ? res.requests || [] : [];
  } catch {
    requests.value = [];
  }
}
async function approveRequest(u: AnyObj) {
  try {
    const raw = await Svc.AdminApprove(
      JSON.stringify({ userId: u.id, roles: ["dispatcher"] }),
    );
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
async function saveGeoKey() {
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

// ---------- Lifecycle ----------
let timer: number | undefined;
onMounted(async () => {
  await refresh();
  if (roles.value.includes("helper")) activeTab.value = "helper";
  else if (isDispatcher.value) activeTab.value = "dispatcher";
  else if (isCourier.value) activeTab.value = "courier";
  else activeTab.value = "more";
  if (isAdmin.value) void loadRequests();
  timer = window.setInterval(() => {
    if (waiting.value) void pollAccess();
    if (state.hasToken) void refresh();
  }, 4000);
});
onUnmounted(() => {
  if (timer) window.clearInterval(timer);
  if (toastTimer) window.clearTimeout(toastTimer);
});
</script>

<template>
  <div class="m-app">
    <!-- ===== Вход ===== -->
    <div v-if="!state.hasToken || !me" class="m-auth">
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
          <p class="m-lead">
            Введите имя — администратор подтвердит доступ с этого устройства.
          </p>
          <template v-if="!waiting">
            <label class="m-label">Имя</label>
            <input
              v-model="reqName"
              class="m-input"
              placeholder="Сергей Петрович"
              autocomplete="name"
              @keyup.enter="requestAccess"
            />
            <button class="m-btn primary wide" @click="requestAccess">
              Запросить доступ
            </button>
          </template>
          <template v-else>
            <div class="m-waiting">
              Заявка отправлена. Ждём подтверждения администратора…
            </div>
            <button class="m-btn ghost wide" @click="pollAccess">
              Проверить сейчас
            </button>
          </template>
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
          <button class="m-btn primary wide" @click="loginAdmin">Войти</button>
        </template>
        <div v-if="authError" class="m-error">{{ authError }}</div>
      </div>
    </div>

    <!-- ===== Приложение ===== -->
    <template v-else>
      <header class="m-header">
        <div class="m-head-user">
          <span class="m-avatar">{{
            (me.name || "?").slice(0, 1).toUpperCase()
          }}</span>
          <div class="m-head-text">
            <b>{{ me.name }}</b>
            <small>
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
            </small>
          </div>
        </div>
        <button class="m-icon-btn" title="Синхронизировать" @click="doSync">
          ⟳
        </button>
      </header>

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
          <button
            class="m-chip"
            :class="{ on: dispatcherFilter === 'all' }"
            @click="dispatcherFilter = 'all'"
          >
            Все
          </button>
          <button
            class="m-chip"
            :class="{ on: dispatcherFilter === 'new' }"
            @click="dispatcherFilter = 'new'"
          >
            Новые
          </button>
          <button
            class="m-chip"
            :class="{ on: dispatcherFilter === 'assigned' }"
            @click="dispatcherFilter = 'assigned'"
          >
            Назначены
          </button>
          <button
            class="m-chip"
            :class="{ on: dispatcherFilter === 'sent' }"
            @click="dispatcherFilter = 'sent'"
          >
            У курьера
          </button>
          <button
            class="m-chip"
            :class="{ on: dispatcherFilter === 'delivered' }"
            @click="dispatcherFilter = 'delivered'"
          >
            Доставлены
          </button>
        </div>
        <div class="m-filters">
          <button
            class="m-chip"
            :class="{ on: !dispatcherCourier }"
            @click="dispatcherCourier = ''"
          >
            Все курьеры
          </button>
          <button
            v-for="c in couriers"
            :key="c.id"
            class="m-chip"
            :class="{ on: dispatcherCourier === c.id }"
            @click="dispatcherCourier = c.id"
          >
            {{ c.name }}
          </button>
        </div>
        <div class="m-row-actions">
          <button class="m-btn soft" @click="openCalls">☎ Звонки</button>
          <button class="m-btn primary grow" @click="openNewOrder">
            + Новый заказ
          </button>
        </div>
        <div class="m-list-head">
          <span>Заказы на день</span>
          <span class="m-muted">{{ dispatcherOrders.length }} шт</span>
        </div>
        <div v-if="!dispatcherOrders.length" class="m-empty">
          <b>На этот день заказов нет</b>
          <span>Нажмите «Новый заказ», чтобы добавить.</span>
        </div>
        <article
          v-for="o in dispatcherOrders"
          :key="o.id"
          class="m-card"
          :class="'st-' + o.status"
          @click="openOrder(o)"
        >
          <div class="m-card-line">
            <span
              class="m-status-dot"
              :class="'st-' + o.status"
              :title="statusLabels[o.status] || o.status"
            ></span>
            <b class="m-addr">{{ o.addressText }}</b>
            <span class="m-inline-meta"
              >{{ o.bottles }} бут. · {{ o.priceTotal }} ₽<template
                v-if="orderDistrict(o)"
              >
                · {{ orderDistrict(o) }}</template
              ></span
            >
          </div>
          <div v-if="o.deposit || o.pumpQty" class="m-card-extra">
            <span v-if="o.deposit">залог {{ o.deposit }} ₽</span>
            <span v-if="o.pumpQty">помпа ×{{ o.pumpQty }}</span>
          </div>
          <div v-if="o.note" class="m-note">{{ o.note }}</div>
          <div class="m-card-actions" @click.stop>
            <button
              v-if="
                o.status === 'new' || (o.status === 'assigned' && !o.courierId)
              "
              class="m-btn small soft"
              @click="openOrder(o)"
            >
              Назначить
            </button>
            <button
              v-if="
                o.courierId && (o.status === 'assigned' || o.status === 'new')
              "
              class="m-btn small primary"
              @click="sendOrder(o)"
            >
              Отправить
            </button>
            <button
              v-if="
                o.status === 'sent' ||
                o.status === 'received' ||
                o.status === 'viewed'
              "
              class="m-btn small ghost"
              @click="sendOrder(o)"
            >
              Напомнить
            </button>
          </div>
        </article>
      </main>

      <!-- ===== Курьер ===== -->
      <main v-else-if="activeTab === 'courier'" class="m-main">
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
        <div class="m-seg">
          <button
            :class="{ on: cashTab === 'deliveries' }"
            @click="cashTab = 'deliveries'"
          >
            Доставки ({{ courierOrders.length }})
          </button>
          <button :class="{ on: cashTab === 'cash' }" @click="cashTab = 'cash'">
            Касса и смена
          </button>
        </div>

        <template v-if="cashTab === 'deliveries'">
          <div v-if="!courierOrders.length" class="m-empty">
            <b>Заказов у вас нет</b>
            <span>Когда диспетчер отправит заказы, они появятся здесь.</span>
          </div>
          <article
            v-for="o in courierOrders"
            :key="o.id"
            class="m-card"
            :class="'st-' + o.status"
            @click="openOrder(o)"
          >
            <div class="m-card-line">
              <span class="m-seq">{{ o.routeSeq || "•" }}</span>
              <span
                class="m-status-dot"
                :class="'st-' + o.status"
                :title="statusLabels[o.status] || o.status"
              ></span>
              <b class="m-addr">{{ o.addressText }}</b>
              <span class="m-inline-meta"
                >{{ o.bottles }} бут. · {{ o.priceTotal }} ₽<template
                  v-if="orderDistrict(o)"
                >
                  · {{ orderDistrict(o) }}</template
                ></span
              >
            </div>
            <div v-if="o.deposit || o.pumpQty" class="m-card-extra">
              <span v-if="o.deposit">залог {{ o.deposit }} ₽</span>
              <span v-if="o.pumpQty">помпа ×{{ o.pumpQty }}</span>
            </div>
            <div v-if="o.note" class="m-note">{{ o.note }}</div>
            <div class="m-card-actions" @click.stop>
              <button
                v-if="o.status === 'sent' || o.status === 'viewed'"
                class="m-btn primary"
                @click="courierReceived(o)"
              >
                Принял
              </button>
              <button
                v-if="o.status !== 'delivered'"
                class="m-btn ok"
                @click="courierDelivered(o)"
              >
                Доставлено
              </button>
              <span v-else class="m-done">✓ Доставлено</span>
            </div>
          </article>
        </template>

        <template v-else>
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
            <button class="m-btn soft" @click="markShift('loaded')">
              {{ todayShift?.loadedAt ? "Загрузился ✓" : "Загрузился" }}
            </button>
            <button class="m-btn soft" @click="markShift('finished')">
              {{ todayShift?.finishedAt ? "Закончил ✓" : "Закончил" }}
            </button>
          </div>
        </template>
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
            <span class="m-inline-meta"
              >{{ o.bottles }} бут.<template v-if="orderDistrict(o)">
                · {{ orderDistrict(o) }}</template
              ><template v-if="o.status === 'delivered'">
                · доставлено</template
              ></span
            >
          </div>
          <div v-if="o.deposit || o.pumpQty" class="m-card-extra">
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
            <span class="m-avatar big">{{
              (me.name || "?").slice(0, 1).toUpperCase()
            }}</span>
            <div>
              <b>{{ me.name }}</b>
              <small>{{ roles.join(", ") }}</small>
            </div>
          </div>
          <div class="m-btn-row">
            <button class="m-btn soft grow" @click="doSync">
              Синхронизировать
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

        <template v-if="isAdmin">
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
              <div class="m-card-actions">
                <button class="m-btn small primary" @click="approveRequest(u)">
                  Одобрить
                </button>
                <button class="m-btn small ghost" @click="rejectRequest(u)">
                  Отклонить
                </button>
              </div>
            </article>
          </template>
          <template v-else-if="adminTab === 'staff'">
            <article v-for="u in users" :key="u.id" class="m-card static">
              <div class="m-card-top">
                <b class="m-addr">{{ u.name }}</b>
                <span class="m-status">{{
                  u.status === "approved" ? "активен" : u.status
                }}</span>
              </div>
              <div class="m-meta">
                <span>{{ (u.roles || []).join(", ") }}</span>
                <span v-if="u.ratePerBottle"
                  >ставка {{ u.ratePerBottle }} ₽</span
                >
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
          <span class="m-nav-ico">{{ t.icon }}</span>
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
            <span>{{ activeOrder.priceTotal }} ₽</span>
            <span :class="'m-status st-' + activeOrder.status">
              {{ statusLabels[activeOrder.status] || activeOrder.status }}
            </span>
            <span v-if="activeOrder.deliveryDate">{{
              fmtDateRu(activeOrder.deliveryDate)
            }}</span>
          </div>
          <div v-if="activeOrder.phone" class="m-meta">
            <span>☎ {{ activeOrder.phone }}</span>
          </div>
          <div v-if="activeOrder.note" class="m-note">
            {{ activeOrder.note }}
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
              <select v-model="activeOrder.payment" class="m-input">
                <option value="cash">Наличные</option>
                <option value="cashless">Безнал</option>
                <option value="terminal">Терминал</option>
              </select>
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
                <button class="m-btn soft" @click="saveActiveOrderEdits()">
                  Сохранить
                </button>
              </div>
            </div>
          </template>
        </template>

        <!-- Новый/редактирование заказа -->
        <template v-else-if="sheet === 'new'">
          <div class="m-sheet-head">
            <b>{{ editingOrder ? "Заказ" : "Новый заказ" }}</b>
            <button class="m-icon-btn" @click="closeSheet">✕</button>
          </div>
          <label class="m-label">Адрес</label>
          <div class="m-addr-wrap">
            <input
              v-model="addressQuery"
              class="m-input"
              placeholder="Начните вводить адрес…"
              @focus="showSuggest = true"
              @input="
                showSuggest = true;
                orderForm.addressText = (
                  $event.target as HTMLInputElement
                ).value;
                orderForm.addressId = '';
              "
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
              <input
                v-model="orderForm.district"
                class="m-input"
                placeholder="Район"
              />
            </div>
            <div>
              <label class="m-label">Телефон</label>
              <input
                v-model="orderForm.phone"
                class="m-input"
                inputmode="tel"
                placeholder="+7…"
              />
            </div>
            <div>
              <label class="m-label">День доставки</label>
              <input
                v-model="orderForm.deliveryDate"
                type="date"
                class="m-input"
              />
            </div>
            <div>
              <label class="m-label">Курьер</label>
              <select v-model="orderForm.courierId" class="m-input">
                <option value="">Не назначен</option>
                <option v-for="c in couriers" :key="c.id" :value="c.id">
                  {{ c.name }}
                </option>
              </select>
            </div>
          </div>
          <label class="m-label">Количество бутылей</label>
          <div class="m-stepper">
            <button
              class="m-step-btn"
              @click="
                orderForm.bottles = Math.max(0, Number(orderForm.bottles) - 1);
                recalcForm();
              "
            >
              −
            </button>
            <input
              v-model.number="orderForm.bottles"
              type="number"
              min="0"
              class="m-step-input"
              @input="recalcForm"
            />
            <button
              class="m-step-btn"
              @click="
                orderForm.bottles = Number(orderForm.bottles) + 1;
                recalcForm();
              "
            >
              +
            </button>
            <label class="m-check-inline">
              <input
                type="checkbox"
                :checked="orderForm.kind === 'exchange'"
                @change="
                  orderForm.kind = ($event.target as HTMLInputElement).checked
                    ? 'exchange'
                    : 'water';
                  recalcForm();
                "
              />
              Обмен
            </label>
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
              <label class="m-label">Оплата</label>
              <select v-model="orderForm.payment" class="m-input">
                <option value="cash">Наличные</option>
                <option value="cashless">Безнал</option>
                <option value="terminal">Терминал</option>
              </select>
            </div>
            <div>
              <label class="m-label">Цена за 1 бутыль (пусто — тариф)</label>
              <input
                v-model="orderForm.pricePerBottle"
                type="number"
                class="m-input"
                placeholder="по тарифу"
                @input="recalcForm"
              />
            </div>
          </div>
          <label class="m-label">Сумма заказа, ₽</label>
          <input
            v-model.number="orderForm.priceTotal"
            type="number"
            class="m-input"
          />
          <label class="m-label">Примечание</label>
          <input
            v-model="orderForm.note"
            class="m-input"
            placeholder="подъезд, этаж, что учесть…"
          />
          <button
            class="m-btn primary wide"
            style="margin-top: 12px"
            @click="saveOrderForm"
          >
            {{ editingOrder ? "Сохранить заказ" : "Создать заказ" }}
          </button>
        </template>

        <!-- Звонки -->
        <template v-else-if="sheet === 'calls'">
          <div class="m-sheet-head">
            <b>Звонки</b>
            <button class="m-icon-btn" @click="closeSheet">✕</button>
          </div>
          <div v-if="callsLoading" class="m-empty"><b>Загрузка…</b></div>
          <div v-else-if="!calls.length" class="m-empty">
            <b>Звонков пока нет</b>
            <span
              >Разрешите доступ к звонкам и телефону, чтобы они сохранялись в
              фоне.</span
            >
          </div>
          <article v-for="c in calls" :key="c.id" class="m-card static">
            <div class="m-card-top">
              <b class="m-addr">{{
                c.phone || c.name || "Неизвестный номер"
              }}</b>
              <span
                class="m-status"
                :class="{ 'st-missed': c.type === 'missed' }"
              >
                {{
                  c.type === "missed"
                    ? "пропущен"
                    : c.type === "answered"
                      ? "отвечен"
                      : c.type
                }}
              </span>
            </div>
            <div class="m-meta">
              <span>{{ fmtCallTime(c.incomingAt) }}</span>
              <span v-if="c.name && c.phone">{{ c.name }}</span>
              <span v-if="c.durationSec">{{ c.durationSec }} с</span>
            </div>
          </article>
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
      </div>
    </div>

    <div v-if="toast" class="m-toast">{{ toast }}</div>
  </div>
</template>
