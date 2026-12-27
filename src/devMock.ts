// Dev-мок бэкенда: используется ТОЛЬКО когда приложение открыто в обычном
// браузере (vite dev / preview) без Tauri. В собранном Tauri-приложении
// вызовы идут в Rust-команду wd_api. Данные вымышленные.
import type { AppState, Order, Snapshot, User } from "./api";

const now = Date.now();
const day = (offset: number): string => {
  const d = new Date(Date.now() + offset * 86400000);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
};
// Демо-данные кладём на ближайший рабочий день (воскресенье пропускаем),
// чтобы канбан в браузере всегда был наполнен.
const WORK_OFFSET = new Date().getDay() === 0 ? 1 : 0;
const TODAY = day(WORK_OFFSET);
const TOMORROW = day(WORK_OFFSET + 1);

const users: User[] = [
  {
    id: "u-admin",
    name: "Максим Карпиза",
    login: "admin",
    roles: ["admin", "dispatcher"],
    status: "approved",
    ratePerBottle: 0,
    permissions: { show_phone: true, kanban: false },
  },
  {
    id: "u-disp",
    name: "Ольга Диспетчер",
    login: "olga",
    roles: ["dispatcher"],
    status: "approved",
    ratePerBottle: 0,
    permissions: { show_phone: true, kanban: true },
  },
  {
    id: "u-c1",
    name: "Сергей Водовозов",
    login: "sergey",
    roles: ["courier"],
    status: "approved",
    ratePerBottle: 40,
    permissions: { show_phone: true, kanban: true },
  },
  {
    id: "u-c2",
    name: "Дмитрий Кузьмин",
    login: "dmitry",
    roles: ["courier"],
    status: "approved",
    ratePerBottle: 45,
    permissions: { show_phone: true, kanban: true },
  },
  {
    id: "u-c3",
    name: "Алексей Петров",
    login: "alexey",
    roles: ["courier", "helper"],
    courierId: "",
    status: "approved",
    ratePerBottle: 38,
    permissions: { show_phone: false, kanban: true },
  },
  {
    id: "u-h1",
    name: "Наталья Помощник",
    login: "nataly",
    roles: ["helper"],
    status: "approved",
    ratePerBottle: 0,
    courierId: "u-c1",
    permissions: { show_phone: true, kanban: false },
  },
];

const districts = [
  { id: "d1", name: "Центр" },
  { id: "d2", name: "Киевский" },
  { id: "d3", name: "Ворошиловский" },
  { id: "d4", name: "Калининский" },
  { id: "d5", name: "Будённовский" },
];

const pumps = [{ id: "p1", name: "Помпа электрическая" }];

const addresses = [
  {
    id: "a1",
    canonical: "ул. Артёма, 74",
    districtId: "d1",
    phones: ["+7 949 111-22-33"],
    pricePerBottle: null,
    isOrg: false,
    defaults: { payment: "cash", bottles: 2, note: "Подъезд 2, домофон 74" },
    aliases: ["Артема 74"],
  },
  {
    id: "a2",
    canonical: "пр. Ильича, 15",
    districtId: "d1",
    phones: ["+7 949 222-33-44"],
    pricePerBottle: 270,
    isOrg: true,
    defaults: { payment: "cashless", bottles: 6, paymentDetails: "по счёту" },
    aliases: ["Ильича 15"],
  },
  {
    id: "a3",
    canonical: "ул. Университетская, 42",
    districtId: "d2",
    phones: ["+7 949 333-44-55"],
    pricePerBottle: null,
    isOrg: false,
    defaults: { payment: "cash", bottles: 3 },
    aliases: [],
  },
  {
    id: "a4",
    canonical: "ул. Розы Люксембург, 5-46",
    districtId: "d2",
    phones: ["+7 949 444-55-66"],
    pricePerBottle: null,
    isOrg: false,
    defaults: { payment: "cash", bottles: 1, pumpQty: 1 },
    aliases: ["Розы 5-46"],
  },
  {
    id: "a5",
    canonical: "б-р Шевченко, 28",
    districtId: "d3",
    phones: ["+7 949 555-66-77"],
    pricePerBottle: null,
    isOrg: false,
    defaults: { payment: "cash", bottles: 2 },
    aliases: [],
  },
  {
    id: "a6",
    canonical: "ул. Челюскинцев, 163",
    districtId: "d3",
    phones: ["+7 949 666-77-88"],
    pricePerBottle: null,
    isOrg: true,
    defaults: { payment: "terminal", bottles: 4 },
    aliases: [],
  },
  {
    id: "a7",
    canonical: "ул. Левицкого, 12",
    districtId: "d2",
    phones: ["+7 949 777-88-99"],
    pricePerBottle: null,
    isOrg: false,
    defaults: { payment: "cash", bottles: 5, depositBottles: 2 },
    aliases: [],
  },
  {
    id: "a8",
    canonical: "пр. Театральный, 9",
    districtId: "d1",
    phones: ["+7 949 888-99-00"],
    pricePerBottle: null,
    isOrg: false,
    defaults: { payment: "cash", bottles: 2, kind: "exchange" },
    aliases: [],
  },
  {
    id: "a9",
    canonical: "ул. Щорса, 31",
    districtId: "d4",
    phones: ["+7 949 999-00-11"],
    pricePerBottle: null,
    isOrg: false,
    defaults: { payment: "cash", bottles: 3 },
    aliases: [],
  },
  {
    id: "a10",
    canonical: "ул. Куйбышева, 143а",
    districtId: "d4",
    phones: ["+7 949 123-45-67"],
    pricePerBottle: null,
    isOrg: true,
    defaults: { payment: "cashless", bottles: 10 },
    aliases: ["Куйбышева 143а"],
  },
  {
    id: "a11",
    canonical: "ул. Будённого, 18",
    districtId: "d5",
    phones: ["+7 949 234-56-78"],
    pricePerBottle: null,
    isOrg: false,
    defaults: { payment: "cash", bottles: 2 },
    aliases: [],
  },
  {
    id: "a12",
    canonical: "ул. Постышева, 60",
    districtId: "d5",
    phones: ["+7 949 345-67-89"],
    pricePerBottle: null,
    isOrg: false,
    defaults: { payment: "cash", bottles: 4, pumpQty: 1 },
    aliases: [],
  },
];

const tariff = (bottles: number): number =>
  bottles === 1 ? 300 : bottles === 2 ? 275 : 250;
const mkOrder = (
  i: number,
  a: (typeof addresses)[number],
  courierId: string,
  status: string,
  date: string,
  routeSeq: number,
  extra: Partial<Order> = {},
): Order => {
  const bottles = Number(extra.bottles ?? a.defaults?.bottles ?? 1);
  const kind = String(extra.kind ?? a.defaults?.kind ?? "water");
  const pricePerBottle = a.pricePerBottle ?? tariff(bottles);
  const pumpQty = Number(a.defaults?.pumpQty || 0);
  const depositBottles = Number(a.defaults?.depositBottles || 0);
  return {
    id: `o${i}`,
    addressId: a.id,
    addressText: a.canonical,
    district: districts.find((d) => d.id === a.districtId)?.name || "",
    phone: a.phones[0],
    payment: String(extra.payment ?? a.defaults?.payment ?? "cash"),
    paymentDetails: String(a.defaults?.paymentDetails || ""),
    deliveryDate: date,
    kind,
    bottles,
    pumpId: pumpQty ? "p1" : "",
    pumpQty,
    depositBottles,
    deposit: depositBottles * 600,
    priceTotal:
      kind === "exchange"
        ? pumpQty * 350
        : pricePerBottle * bottles + pumpQty * 350,
    pricePerBottle,
    courierId,
    routeSeq,
    status,
    note: String(a.defaults?.note || ""),
    isOrg: !!a.isOrg,
    sendPhone: false,
    createdAt: now - 3600000 + i * 60000,
    updatedAt: now - 1800000 + i * 60000,
    createdBy: "u-admin",
    deleted: false,
    sentAt: status !== "new" && status !== "assigned" ? now - 1200000 : 0,
    receivedAt: ["received", "viewed", "delivered"].includes(status)
      ? now - 900000
      : 0,
    viewedAt: ["viewed", "delivered"].includes(status) ? now - 800000 : 0,
    deliveredAt: status === "delivered" ? now - 300000 + i * 30000 : 0,
    ...extra,
  };
};

const orders: Order[] = [
  mkOrder(1, addresses[0], "u-c1", "delivered", TODAY, 1),
  mkOrder(2, addresses[1], "u-c1", "delivered", TODAY, 2, {
    payment: "cashless",
    paymentDetails: "по счёту",
  }),
  mkOrder(3, addresses[4], "u-c1", "viewed", TODAY, 3),
  mkOrder(4, addresses[7], "u-c1", "sent", TODAY, 4, {
    kind: "exchange",
    bottles: 2,
  }),
  mkOrder(5, addresses[8], "u-c1", "sent", TODAY, 5, {
    bottles: 3,
    priceTotal: 750,
    pricePerBottle: 250,
  }),
  mkOrder(6, addresses[11], "u-c1", "received", TODAY, 6),
  mkOrder(7, addresses[2], "u-c2", "delivered", TODAY, 1),
  mkOrder(8, addresses[3], "u-c2", "delivered", TODAY, 2),
  mkOrder(9, addresses[6], "u-c2", "delivered", TODAY, 3),
  mkOrder(10, addresses[5], "u-c2", "sent", TODAY, 4, {
    payment: "terminal",
    bottles: 4,
    priceTotal: 1390,
  }),
  mkOrder(11, addresses[9], "u-c2", "sent", TODAY, 5, {
    payment: "cashless",
    bottles: 10,
    priceTotal: 2500,
    pricePerBottle: 250,
  }),
  mkOrder(12, addresses[10], "u-c2", "assigned", TODAY, 6),
  mkOrder(13, addresses[0], "u-c3", "delivered", TODAY, 1, {
    bottles: 1,
    priceTotal: 300,
  }),
  mkOrder(14, addresses[2], "u-c3", "delivered", TODAY, 2, {
    bottles: 2,
    priceTotal: 550,
    pricePerBottle: 275,
  }),
  mkOrder(15, addresses[4], "u-c3", "sent", TODAY, 3, {
    bottles: 2,
    priceTotal: 550,
    pricePerBottle: 275,
    deliveredAt: 0,
    receivedAt: 0,
    viewedAt: 0,
  }),
  mkOrder(16, addresses[3], "", "new", TODAY, 0, {
    note: "Позвонить за 30 минут",
    phone: "+7 949 444-55-66",
  }),
  mkOrder(17, addresses[8], "", "new", TODAY, 0, {
    note: "Первый заказ, нет бутылей",
  }),
  mkOrder(18, addresses[11], "", "new", TODAY, 0, { payment: "cashless" }),
  mkOrder(19, addresses[10], "u-c2", "assigned", TODAY, 7, {
    note: "Офис, второй этаж",
  }),
  mkOrder(20, addresses[1], "", "assigned", TODAY, 0, {
    payment: "cashless",
    bottles: 8,
    kind: "water",
    priceTotal: 2000,
  }),
  mkOrder(21, addresses[5], "u-c1", "assigned", TOMORROW, 1),
  mkOrder(22, addresses[6], "", "new", TOMORROW, 0, {
    bottles: 3,
    priceTotal: 825,
    pricePerBottle: 275,
  }),
  mkOrder(23, addresses[0], "", "new", TOMORROW, 0),
  mkOrder(24, addresses[1], "u-c2", "assigned", TOMORROW, 1, {
    payment: "cashless",
    bottles: 6,
    priceTotal: 1620,
  }),
];

const callDrafts: Order[] = [
  mkOrder(101, addresses[3], "", "new", TODAY, 0, {
    phone: "+7 949 555-01-02",
    callAuto: true,
    callAt: now - 600000,
    note: "",
  }),
  mkOrder(102, addresses[8], "", "new", TODAY, 0, {
    phone: "+7 949 777-00-11",
    callAuto: true,
    callAt: now - 1800000,
    addressText: "Панфилова 21-101",
    note: "Перезвонили, уточнить подъезд",
  }),
];

const snapshot: Snapshot = {
  rev: 1487,
  serverTime: now,
  me: users[0],
  users,
  districts,
  pumps,
  addresses,
  orders,
  expenses: [
    {
      id: "e1",
      userId: "u-c1",
      amount: 450,
      purpose: "Мойка машины",
      date: TODAY,
      createdAt: now,
      updatedAt: now,
      deleted: false,
    },
    {
      id: "e2",
      userId: "u-c1",
      amount: 300,
      purpose: "Бензин",
      date: TODAY,
      createdAt: now,
      updatedAt: now,
      deleted: false,
    },
    {
      id: "e3",
      userId: "u-c2",
      amount: 600,
      purpose: "Ремонт помпы",
      date: TODAY,
      createdAt: now,
      updatedAt: now,
      deleted: false,
    },
  ],
  deductions: [
    {
      id: "ded1",
      userId: "u-c1",
      amount: 200,
      note: "Разбитая бутыль",
      date: TODAY,
    } as any,
  ],
  shifts: [],
  settings: {
    tariffs: JSON.stringify([
      { min: 1, max: 1, price: 300 },
      { min: 2, max: 2, price: 275 },
      { min: 3, max: 0, price: 250 },
    ]),
    deposit: "600",
    pump_price: "350",
    city: "Донецк",
    service_min: "10",
    group_radius: "100",
    geoapify_key: "",
    holidays: JSON.stringify(["2027-01-01", "2027-01-07"]),
    places: JSON.stringify(["Склад, ул. Складская 1", "Гараж, пр. Мира 10"]),
    send_batch_size: JSON.stringify({ "u-c2": 4 }),
    non_clients: "[]",
    bridge_url: "",
  },
  calls: [
    {
      id: "c1",
      userId: "u-admin",
      userName: "Максим Карпиза",
      phone: "+7 949 444-55-66",
      name: "Розы Люксембург 5-46",
      type: "missed",
      incomingAt: now - 400000,
      durationSec: 0,
      processed: true,
      updatedAt: now - 400000,
    },
    {
      id: "c2",
      userId: "u-admin",
      userName: "Максим Карпиза",
      phone: "+7 949 555-01-02",
      name: "",
      type: "missed",
      incomingAt: now - 600000,
      durationSec: 0,
      processed: false,
      updatedAt: now - 600000,
    },
    {
      id: "c3",
      userId: "u-admin",
      userName: "Максим Карпиза",
      phone: "+7 949 777-00-11",
      name: "Наталья",
      type: "answered",
      incomingAt: now - 1800000,
      durationSec: 94,
      processed: false,
      updatedAt: now - 1800000,
    },
    {
      id: "c4",
      userId: "u-disp",
      userName: "Ольга Диспетчер",
      phone: "+7 949 111-22-33",
      name: "",
      type: "answered",
      incomingAt: now - 7200000,
      durationSec: 35,
      processed: false,
      updatedAt: now - 7200000,
    },
  ],
};

let state: AppState = {
  serverUrl: "",
  hasToken: false,
  snapshot: null,
  pendingCount: 0,
  lastSyncAt: now - 45000,
  lastError: "",
  callDrafts,
  draftsRev: 3,
};

let logged = false;
const mockHistory = {
  ok: true,
  orders: orders.filter((o) => o.status === "delivered"),
};
const audit = [
  {
    at: now - 100000,
    userName: "Максим Карпиза",
    entity: "order",
    entityId: "o16",
    action: "create",
    details: "new",
  },
  {
    at: now - 200000,
    userName: "Максим Карпиза",
    entity: "order",
    entityId: "o16",
    action: "update",
    details: "assigned",
  },
  {
    at: now - 500000,
    userName: "Ольга Диспетчер",
    entity: "setting",
    entityId: "holidays",
    action: "save",
    details: "",
  },
  {
    at: now - 900000,
    userName: "Максим Карпиза",
    entity: "address",
    entityId: "a4",
    action: "update",
    details: "",
  },
  {
    at: now - 1300000,
    userName: "Максим Карпиза",
    entity: "address_merge",
    entityId: "a3->a2",
    action: "merge",
    details: "",
  },
];

function hash(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

function mutateOne(entity: string, data: Record<string, any>) {
  if (!state.snapshot) return;
  const snap = state.snapshot;
  const upsert = (
    arrName:
      | "orders"
      | "addresses"
      | "districts"
      | "pumps"
      | "expenses"
      | "deductions"
      | "shifts",
    idKey = "id",
  ) => {
    const arr: any[] = ((snap as any)[arrName] || []).slice();
    const idx = arr.findIndex((x) => String(x[idKey]) === String(data[idKey]));
    if (idx >= 0) arr[idx] = { ...arr[idx], ...data };
    else arr.push({ ...data });
    (snap as any)[arrName] = arr;
  };
  if (entity === "order") upsert("orders");
  else if (entity === "address") upsert("addresses");
  else if (entity === "district") upsert("districts");
  else if (entity === "pump") upsert("pumps");
  else if (entity === "expense") upsert("expenses");
  else if (entity === "deduction") upsert("deductions");
  else if (entity === "shift") upsert("shifts", "userId");
  else if (entity === "setting") {
    snap.settings = {
      ...snap.settings,
      [String(data.key)]: String(data.value ?? ""),
    };
  } else if (entity === "address_merge") {
    const from = snap.addresses.find((a) => a.id === data.fromId);
    const to = snap.addresses.find((a) => a.id === data.toId);
    if (from && to) {
      snap.addresses = snap.addresses.map((a) => {
        if (a.id === from.id) return { ...a, deleted: true };
        if (a.id === to.id)
          return {
            ...to,
            phones: Array.from(
              new Set([...(to.phones || []), ...(from.phones || [])]),
            ),
            aliases: [...(to.aliases || []), from.canonical],
          };
        return a;
      });
      snap.orders = snap.orders.map((o) =>
        o.addressId === from.id
          ? { ...o, addressId: to.id, addressText: to.canonical }
          : o,
      );
    }
  } else if (entity === "user_create") {
    const id = `u-${Math.random().toString(36).slice(2, 7)}`;
    snap.users = [
      ...snap.users,
      {
        id,
        name: data.name,
        login: data.login,
        roles: data.roles,
        ratePerBottle: data.ratePerBottle,
        permissions: data.permissions,
        status: "approved",
        courierId: data.courierId || "",
      },
    ];
  } else if (entity === "user") {
    snap.users = snap.users.map((u) =>
      u.id === data.id ? { ...u, ...data } : u,
    );
  }
  state = {
    ...state,
    pendingCount: state.pendingCount + 1,
    snapshot: { ...snap, rev: snap.rev + 1 },
    lastSyncAt: Date.now(),
    lastError: "",
  };
}

function handle(method: string, args: any[]): any {
  switch (method) {
    case "app_info":
      return { version: "1.0.0", platform: "windows", dataDir: "mock" };
    case "get_state_stamp":
      return {
        hasToken: state.hasToken,
        pendingCount: state.pendingCount,
        lastSyncAt: state.lastSyncAt,
        lastError: state.lastError,
        hash: hash(JSON.stringify(state.snapshot || {})),
        draftsRev: state.draftsRev,
      };
    case "get_state":
      return state;
    case "login":
    case "admin_login": {
      if (!String(args[0] || "").trim() || !String(args[1] || ""))
        return { ok: false, error: "Введите логин и пароль" };
      logged = true;
      state = {
        ...state,
        hasToken: true,
        snapshot: JSON.parse(JSON.stringify(snapshot)),
        lastSyncAt: Date.now(),
        lastError: "",
      };
      (state.snapshot as any).me = users[0];
      return { ok: true, state };
    }
    case "logout":
      logged = false;
      state = {
        ...state,
        hasToken: false,
        snapshot: null,
        callDrafts: [],
        pendingCount: 0,
        lastError: "",
      };
      return state;
    case "sync":
      state = {
        ...state,
        lastSyncAt: Date.now(),
        lastError: "",
        pendingCount: 0,
      };
      return state;
    case "set_server":
      state = { ...state, serverUrl: String(args[0] || "") };
      return state;
    case "mutate":
      mutateOne(String(args[0]), (args[1] || {}) as Record<string, any>);
      return state;
    case "mutate_batch":
      for (const it of (args[0] || []) as any[])
        mutateOne(String(it.entity), it.data || {});
      return state;
    case "history":
      return mockHistory;
    case "refresh_history":
      return mockHistory;
    case "audit_log":
      return { ok: true, audit };
    case "refresh_calls":
      return state;
    case "send_call_draft": {
      const id = String(args[0] || "");
      const d = state.callDrafts.find((x) => x.id === id);
      if (d) {
        mutateOne("order", {
          ...d,
          createdAt: Date.now(),
          updatedAt: Date.now(),
          status: d.courierId ? "assigned" : "new",
        });
        state = {
          ...state,
          callDrafts: state.callDrafts.filter((x) => x.id !== id),
          draftsRev: state.draftsRev + 1,
        };
      }
      return state;
    }
    case "send_all_call_drafts": {
      for (const d of state.callDrafts)
        mutateOne("order", {
          ...d,
          createdAt: Date.now(),
          updatedAt: Date.now(),
          status: d.courierId ? "assigned" : "new",
        });
      state = { ...state, callDrafts: [], draftsRev: state.draftsRev + 1 };
      return state;
    }
    case "update_call_draft": {
      const d = (args[0] || {}) as Order;
      state = {
        ...state,
        callDrafts: state.callDrafts.map((x) =>
          x.id === d.id ? { ...x, ...d, updatedAt: Date.now() } : x,
        ),
        draftsRev: state.draftsRev + 1,
      };
      return state;
    }
    case "copy_call_draft": {
      const id = String(args[0] || "");
      const src = state.callDrafts.find((x) => x.id === id);
      if (src) {
        const copy = {
          ...src,
          id: `o-copy-${Date.now()}`,
          copyOf: id,
          createdAt: Date.now(),
          updatedAt: Date.now(),
        };
        state = {
          ...state,
          callDrafts: [copy, ...state.callDrafts],
          draftsRev: state.draftsRev + 1,
        };
      }
      return state;
    }
    case "delete_call_draft": {
      const id = String(args[0] || "");
      state = {
        ...state,
        callDrafts: state.callDrafts.filter((x) => x.id !== id),
        draftsRev: state.draftsRev + 1,
      };
      return state;
    }
    case "check_update":
      return {
        available: false,
        status: "up_to_date",
        currentVersionName: "1.0.0",
      };
    case "update_progress":
      return { ok: true, status: "idle", percent: 0, ready: false };
    case "rs_get_settings":
      return {
        geoapifyKey: "",
        groupRadius: 100,
        returnToDepot: true,
        places: ["Склад, ул. Складская 1", "Гараж, пр. Мира 10"],
      };
    case "rs_save_settings":
      return { ok: true };
    case "rs_save_synonym":
      return { ok: true };
    case "rs_plan_run":
    case "rs_reorder_run": {
      const req = (args[0] || {}) as any;
      const rowsIn = (req.orders || []) as any[];
      const base = { lat: 48.0028, lon: 37.8053 };
      const inter = (i: number) => ({
        lat: base.lat + (i % 2 ? 0.012 : 0.004) * Math.ceil(i / 2),
        lon: base.lon + (i % 2 ? 0.018 : 0.01) * i * 0.6,
      });
      const rows = req.rows
        ? req.rows
        : rowsIn.map((o: any, i: number) => ({
            number: o.number,
            address: o.address,
            query: o.address,
            qty: o.qty,
            ...inter(i),
            label: o.address,
            status:
              i === rowsIn.length - 1 && rowsIn.length > 3 ? "clarify" : "ok",
            note:
              i === rowsIn.length - 1 && rowsIn.length > 3
                ? "не найден — уточни адрес"
                : "",
            legDuration: i ? 320 + i * 40 : 0,
            legDistance: i ? 1400 + i * 300 : 0,
            eta: "",
          }));
      const okRows = rows.filter((r: any) => r.status === "ok");
      return {
        start: {
          lat: base.lat,
          lon: base.lon,
          label: req.start || "Склад",
          city: "",
          country: "",
          countryCode: "",
        },
        end: {
          lat: base.lat,
          lon: base.lon,
          label: req.end || req.start || "Склад",
          city: "",
          country: "",
          countryCode: "",
        },
        rows,
        remaining: [],
        totalTime: okRows.length * 420,
        totalDist: okRows.length * 1700,
        geometry: [
          { lat: base.lat, lon: base.lon },
          ...okRows.map((r: any) => ({ lat: r.lat, lon: r.lon })),
          { lat: base.lat, lon: base.lon },
        ],
        message: rows.some((r: any) => r.status !== "ok")
          ? "Не найдено точно: 1 адрес — уточните и пересчитайте рейс."
          : "",
      };
    }
    case "rs_suggest":
    case "rs_suggest_fast":
      return [
        {
          lat: 48.0048,
          lon: 37.801,
          label: "Донецк, улица Артёма, 74",
          city: "Донецк",
          country: "Украина",
          countryCode: "ua",
        },
        {
          lat: 48.0091,
          lon: 37.81,
          label: "Донецк, проспект Ильича, 15",
          city: "Донецк",
          country: "Украина",
          countryCode: "ua",
        },
      ];
    case "route_plan":
      return {
        ok: true,
        rows: [],
        remaining: [],
        totalTime: 0,
        totalDist: 0,
        geometry: [],
        message: "Демо-режим: авто-маршрут доступен в приложении",
      };
    case "native":
      return { ok: false, error: "Доступно только на Android" };
    default:
      return { ok: false, error: `devMock: неизвестный метод ${method}` };
  }
}

export async function mockApi(method: string, args: any[]): Promise<any> {
  await new Promise((r) => setTimeout(r, 60));
  const res = handle(method, args);
  return JSON.parse(JSON.stringify(res ?? null));
}
