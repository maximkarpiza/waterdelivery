import React, {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  ArrowDown,
  ArrowUp,
  Bell,
  Building2,
  CalendarDays,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  Clock,
  Copy,
  Download,
  Eye,
  KeyRound,
  LogOut,
  MoreHorizontal,
  Pencil,
  Phone,
  PhoneCall,
  PhoneMissed,
  Plus,
  RefreshCw,
  Send,
  Settings,
  ShieldCheck,
  Trash2,
  Undo2,
  UserCheck,
  UserPlus,
  UserX,
  Wallet,
  X,
} from "lucide-react";
import type { CallItem, Order, Role, Snapshot, User } from "../api";
import { isAndroidRuntime, isTauri, nativeCall } from "../api";
import {
  addDays,
  bottlesWord,
  callPhoneKey,
  callsWord,
  courierVisibleOrders,
  depositRate,
  fmtDateRu,
  fmtDateYearShort,
  fmtDateTime,
  fmtHistoryTime,
  fmtTime,
  formatHistoryChanges,
  generatePassword,
  holidaysList,
  makeUniqueLogin,
  userPresence,
  lastCallForAddress,
  lastCallForOrder,
  money,
  normAddr,
  orderAmountLabel,
  orderDistrict,
  orderTags,
  ordersWord,
  parseBatchLimitMap,
  paymentLabel,
  phoneKey10,
  statusKind,
  statusLabel,
  stopsWord,
  tariffPerBottle,
  todayStr,
  weekdayGenitive,
  weekdayLabel,
  workday,
} from "../logic";
import { useStore, type ThemeMode } from "../store";
import { Empty, Field, Logo, Select, WaitDots, type SelectOption } from "../ui";
import { OrderForm, buildInitialOrder } from "../OrderForm";

type TabId = "drafts" | "dispatcher" | "courier" | "cash" | "helper" | "more";

type Sheet =
  | { type: "order"; orderId: string }
  | { type: "form"; initial: Order; mode: "new" | "edit" | "draft" }
  | { type: "calls" }
  | { type: "limit" }
  | { type: "staff"; user?: User }
  | { type: "expense" }
  | null;

const ROLE_LABELS: Record<string, string> = {
  admin: "Администратор",
  dispatcher: "Диспетчер",
  courier: "Курьер",
  helper: "Помощник",
};

function uid(prefix: string): string {
  return `${prefix}-${Math.random().toString(36).slice(2, 10)}${Date.now().toString(36).slice(-4)}`;
}

function initialsOf(name: string): string {
  const parts = String(name || "")
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (!parts.length) return "?";
  if (parts.length === 1) return parts[0].slice(0, 1).toUpperCase();
  return (
    parts[0][0] + parts[1][1] ? parts[0][0] + parts[1][0] : parts[0][0]
  ).toUpperCase();
}

function lsGetJson<T>(key: string, fallback: T): T {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return fallback;
    return JSON.parse(raw) as T;
  } catch {
    return fallback;
  }
}

const INSTALL_DECLINED_KEY = "wd_install_perm_declined";

export function MobileApp() {
  const st = useStore();
  const snap = st.snap as Snapshot;
  const me = st.me as User;
  const settings = snap.settings || {};
  const holidays = useMemo(() => holidaysList(settings), [settings]);
  const addresses = useMemo(
    () => (snap.addresses || []).filter((a) => !a.deleted),
    [snap.addresses],
  );
  const districts = useMemo(
    () => (snap.districts || []).filter((d) => !d.deleted),
    [snap.districts],
  );
  const users = useMemo(
    () => (snap.users || []).filter((u) => !u.deleted),
    [snap.users],
  );
  const couriers = useMemo(
    () =>
      users.filter(
        (u) => (u.roles || []).includes("courier") && u.status === "approved",
      ),
    [users],
  );
  const allOrders = useMemo(
    () => (snap.orders || []).filter((o) => !o.deleted),
    [snap.orders],
  );
  const callDrafts = st.state.callDrafts || [];
  const sharedCalls = snap.calls || [];
  const isDispatcher = st.isDispatcher;
  const isCourier = st.isCourier;
  const isAdmin = st.isAdmin;
  const isHelper = st.isHelper;
  const canSeePhone = isDispatcher || me.permissions?.show_phone !== false;
  const today = todayStr();
  const myId = me.id;

  // ---------- вкладки ----------
  const tabs = useMemo(() => {
    const list: {
      id: TabId;
      label: string;
      icon: React.ReactNode;
      badge?: number;
    }[] = [];
    if (isDispatcher) {
      list.push({
        id: "drafts",
        label: "Звонки",
        icon: <PhoneCall size={21} />,
        badge: callDrafts.length,
      });
      list.push({ id: "dispatcher", label: "Заказы", icon: <ClipboardIcon /> });
    }
    if (isCourier) {
      list.push({ id: "courier", label: "Доставки", icon: <RouteIcon /> });
      list.push({ id: "cash", label: "Касса", icon: <Wallet size={21} /> });
    }
    if (isHelper)
      list.push({ id: "helper", label: "Помощник", icon: <CheckSquareIcon /> });
    list.push({ id: "more", label: "Ещё", icon: <MoreHorizontal size={21} /> });
    return list;
  }, [isDispatcher, isCourier, isHelper, callDrafts.length]);
  const firstTab = tabs[0]?.id || "more";
  const tabKey = `wd-active-tab:${myId || "default"}`;
  const [tab, setTab] = useState<TabId>(() => {
    try {
      const saved = localStorage.getItem(tabKey) as TabId | null;
      if (saved && tabs.some((t) => t.id === saved)) return saved;
    } catch {
      /* ignore */
    }
    return firstTab;
  });
  useEffect(() => {
    if (!tabs.some((t) => t.id === tab)) setTab(firstTab);
  }, [tabs, tab, firstTab]);
  useEffect(() => {
    try {
      if (st.state.hasToken && myId) localStorage.setItem(tabKey, tab);
    } catch {
      /* ignore */
    }
  }, [tab, tabKey, st.state.hasToken, myId]);

  const goTab = (id: TabId) => setTab(id);

  // свайп влево/вправо по контенту — переключение вкладок
  const swipeRef = useRef<{ x: number; y: number; t: number } | null>(null);
  const onMainTouchStart = (e: React.TouchEvent) => {
    if (e.touches.length !== 1) {
      swipeRef.current = null;
      return;
    }
    const target = e.target as HTMLElement | null;
    if (
      target &&
      target.closest("input, textarea, select, [data-no-swipe], .m-sheet-bg")
    ) {
      swipeRef.current = null;
      return;
    }
    const touch = e.touches[0];
    swipeRef.current = { x: touch.clientX, y: touch.clientY, t: Date.now() };
  };
  const onMainTouchMove = (e: React.TouchEvent) => {
    const s = swipeRef.current;
    if (!s) return;
    const touch = e.touches[0];
    if (!touch) return;
    const adx = Math.abs(touch.clientX - s.x);
    const ady = Math.abs(touch.clientY - s.y);
    if (ady > 24 && ady > adx) swipeRef.current = null;
  };
  const onMainTouchEnd = (e: React.TouchEvent) => {
    const s = swipeRef.current;
    swipeRef.current = null;
    if (!s) return;
    const touch = e.changedTouches[0];
    if (!touch) return;
    const dx = touch.clientX - s.x;
    const dy = touch.clientY - s.y;
    if (Date.now() - s.t > 900) return;
    if (Math.abs(dx) < 70) return;
    if (Math.abs(dx) < Math.abs(dy) * 1.5) return;
    const idx = tabs.findIndex((x) => x.id === tab);
    if (idx < 0) return;
    const nextIdx = dx < 0 ? idx + 1 : idx - 1;
    if (nextIdx < 0 || nextIdx >= tabs.length) return;
    goTab(tabs[nextIdx].id);
    try {
      navigator.vibrate?.(8);
    } catch {
      /* ignore */
    }
  };

  // ---------- даты ----------
  const [selectedDate, setSelectedDate] = useState<string>(() =>
    workday(today, holidays),
  );
  const [dispatcherFilter, setDispatcherFilter] = useState("all");
  const [dispatcherCourier, setDispatcherCourier] = useState("");
  const [collapsed, setCollapsed] = useState<Record<string, boolean>>({});
  const collapsedKey = `wd-collapsed-branches:${myId || "default"}`;
  useEffect(() => {
    setCollapsed(lsGetJson<Record<string, boolean>>(collapsedKey, {}));
  }, [collapsedKey]);
  const toggleBranch = (id: string) => {
    setCollapsed((prev) => {
      const next = { ...prev, [id]: !prev[id] };
      try {
        localStorage.setItem(collapsedKey, JSON.stringify(next));
      } catch {
        /* ignore */
      }
      return next;
    });
  };

  // ---------- шторки ----------
  const [sheet, setSheet] = useState<Sheet>(null);
  const closeSheet = () => setSheet(null);

  // ---------- данные ----------
  const holidayList = holidays;
  const dayOrders = useMemo(() => {
    return allOrders
      .filter((o) => {
        if (o.deliveryDate !== selectedDate) return false;
        if (o.status === "cancelled") return false;
        if (isCourier && !isDispatcher && o.courierId !== myId) return false;
        return true;
      })
      .slice()
      .sort(
        (a, b) =>
          (a.routeSeq || 0) - (b.routeSeq || 0) ||
          (a.createdAt || 0) - (b.createdAt || 0),
      );
  }, [allOrders, selectedDate, isCourier, isDispatcher, myId]);

  const dispatcherOrders = useMemo(() => {
    return dayOrders.filter((o) => {
      if (dispatcherCourier && o.courierId !== dispatcherCourier) return false;
      if (
        dispatcherFilter === "new" &&
        o.status !== "new" &&
        o.status !== "assigned"
      )
        return false;
      if (
        dispatcherFilter === "assigned" &&
        o.courierId &&
        o.status === "assigned"
      )
        return false;
      if (
        dispatcherFilter === "sent" &&
        !["sent", "received", "viewed"].includes(o.status || "")
      )
        return false;
      if (dispatcherFilter === "delivered" && o.status !== "delivered")
        return false;
      return true;
    });
  }, [dayOrders, dispatcherCourier, dispatcherFilter]);

  type Branch = {
    id: string;
    kind: "new" | "courier";
    name: string;
    initials: string;
    tone: number;
    orders: Order[];
    stops: number;
    bottles: number;
    delivered: number;
    progress: number;
  };
  const branches = useMemo<Branch[]>(() => {
    const unassigned: Order[] = [];
    const byCourier = new Map<string, Order[]>();
    for (const o of dispatcherOrders) {
      if (!o.courierId && o.status !== "delivered") {
        unassigned.push(o);
        continue;
      }
      const cid = String(o.courierId || "");
      const list = byCourier.get(cid);
      if (list) list.push(o);
      else byCourier.set(cid, [o]);
    }
    const stats = (orders: Order[]) => {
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
    const groups: Branch[] = [];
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
    const courierName = (id: string) =>
      couriers.find((c) => c.id === id)?.name || "";
    const knownIds = couriers
      .map((c) => String(c.id))
      .filter((id) => byCourier.has(id));
    const otherIds = Array.from(byCourier.keys()).filter(
      (id) => !knownIds.includes(id),
    );
    [...knownIds, ...otherIds].forEach((cid, index) => {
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
        initials: initialsOf(name),
        tone: index % 3,
        orders: ordered,
        ...stats(ordered),
      });
    });
    return groups;
  }, [dispatcherOrders, couriers]);

  const batchLimits = useMemo(
    () => parseBatchLimitMap(settings.send_batch_size),
    [settings.send_batch_size],
  );
  const myBatchLimit = batchLimits[myId] || 0;
  const allCourierOrders = useMemo(
    () =>
      dayOrders
        .filter(
          (o) =>
            o.courierId === myId &&
            ["sent", "received", "viewed", "delivered"].includes(
              o.status || "",
            ),
        )
        .slice()
        .sort((a, b) => (a.routeSeq || 999) - (b.routeSeq || 999)),
    [dayOrders, myId],
  );
  const courierOrders = useMemo(
    () => courierVisibleOrders(allCourierOrders, myBatchLimit),
    [allCourierOrders, myBatchLimit],
  );
  const courierRoute = useMemo(() => {
    let bottles = 0;
    for (const o of courierOrders)
      if (o.kind !== "pump") bottles += Number(o.bottles) || 0;
    return { stops: courierOrders.length, bottles };
  }, [courierOrders]);

  const helperOrders = useMemo(() => {
    const courier = couriers.find((c) => c.id === me.courierId);
    if (!courier) return [];
    return dayOrders
      .filter(
        (o) =>
          o.courierId === courier.id &&
          ["sent", "received", "viewed", "delivered"].includes(o.status || ""),
      )
      .slice()
      .sort((a, b) => (a.routeSeq || 999) - (b.routeSeq || 999));
  }, [couriers, me.courierId, dayOrders]);

  const helperKey = `wd-helper-${myId || "u"}-${selectedDate}`;
  const [helperDone, setHelperDone] = useState<Record<string, boolean>>({});
  useEffect(() => {
    setHelperDone(lsGetJson<Record<string, boolean>>(helperKey, {}));
  }, [helperKey]);
  const toggleHelper = (id: string) => {
    setHelperDone((prev) => {
      const next = { ...prev, [id]: !prev[id] };
      try {
        localStorage.setItem(helperKey, JSON.stringify(next));
      } catch {
        /* ignore */
      }
      return next;
    });
  };

  const courierCash = useMemo(() => {
    const delivered = allOrders.filter(
      (o) =>
        o.status === "delivered" &&
        o.deliveryDate === selectedDate &&
        o.courierId === myId,
    );
    let bottles = 0;
    let cash = 0;
    let cashless = 0;
    let terminal = 0;
    let deposits = 0;
    for (const o of delivered) {
      if (o.kind !== "pump") bottles += Number(o.bottles) || 0;
      const total = Number(o.priceTotal) || 0;
      const dep = Number(o.deposit) || 0;
      deposits += dep;
      if (o.payment === "cashless") cashless += total;
      else if (o.payment === "terminal") terminal += total;
      else cash += total;
    }
    const expenses = (snap.expenses || [])
      .filter((e) => !e.deleted && e.userId === myId && e.date === selectedDate)
      .reduce((s, e) => s + (Number(e.amount) || 0), 0);
    const rate = Number(me.ratePerBottle) || 0;
    const salary = bottles * rate;
    return {
      delivered: delivered.length,
      bottles,
      cash: cash + deposits - expenses,
      cashless,
      terminal,
      expenses,
      salary,
      toHandOver: cash + deposits - expenses - salary,
    };
  }, [allOrders, selectedDate, myId, snap.expenses, me.ratePerBottle]);

  // ---------- действия с заказами ----------
  const updateOrder = useCallback(
    async (o: Order, patch: Partial<Order>, msg?: string) => {
      const now = Date.now();
      const data: Order = { ...o, ...patch, updatedAt: now };
      if (data.status === "delivered" && !data.deliveredAt)
        data.deliveredAt = now;
      if (data.status === "received" && !data.receivedAt) data.receivedAt = now;
      if (data.status === "sent" && !data.sentAt) data.sentAt = now;
      if (data.status === "viewed" && !data.viewedAt) data.viewedAt = now;
      st.optimisticOrder(data);
      try {
        await st.mutate("order", data as any);
        if (msg) st.toast(msg);
      } catch {
        st.toast("Не удалось сохранить");
      }
    },
    [st],
  );

  const courierName = (id: string) =>
    couriers.find((c) => c.id === id)?.name || "";

  const assignOrder = useCallback(
    async (o: Order, courierId: string) => {
      const maxSeq = allOrders
        .filter(
          (x) => x.courierId === courierId && x.deliveryDate === o.deliveryDate,
        )
        .reduce((m, x) => Math.max(m, Number(x.routeSeq) || 0), 0);
      await updateOrder(
        o,
        {
          courierId,
          status: o.status === "new" ? "assigned" : o.status,
          routeSeq: courierId ? maxSeq + 1 : 0,
        },
        courierId ? `Назначен: ${courierName(courierId)}` : "Перенесён в новые",
      );
    },
    [allOrders, updateOrder, couriers],
  );

  const sendOrder = async (o: Order) => {
    if (!o.courierId) {
      st.toast("Сначала назначьте курьера");
      return;
    }
    const batch = dayOrders
      .filter(
        (x) =>
          x.courierId === o.courierId &&
          x.deliveryDate === o.deliveryDate &&
          (x.status === "assigned" ||
            (x.id === o.id &&
              ["sent", "received", "viewed"].includes(x.status || ""))) &&
          x.status !== "delivered",
      )
      .slice()
      .sort((a, b) => (a.routeSeq || 9999) - (b.routeSeq || 9999));
    if (!batch.length) {
      st.toast("Нет заказов к отправке");
      return;
    }
    const now = Date.now();
    const items = batch.map((x, i) => ({
      entity: "order",
      data: {
        ...x,
        status: "sent",
        sentAt: x.sentAt || now + i,
        updatedAt: now + i,
      },
    }));
    await st.mutateBatch(items);
    st.toast(`Отправлено курьеру: ${batch.length}`);
  };

  const courierDelivered = async (o: Order) => {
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
  };

  const moveCourierOrder = async (o: Order, dir: -1 | 1) => {
    const list = courierOrders.filter(
      (x) => x.status !== "delivered" && x.status !== "cancelled",
    );
    const idx = list.findIndex((x) => x.id === o.id);
    const j = idx + dir;
    if (idx < 0 || j < 0 || j >= list.length) return;
    const now = Date.now();
    const items = list.map((x, i) => ({
      entity: "order",
      data: { ...x, routeSeq: i + 1, updatedAt: now + i },
    }));
    await st.mutateBatch(items);
    st.toast("Маршрут изменён");
  };

  const markOrderNotClient = async (o: Order, permanent: boolean) => {
    const k = phoneKey10(o.phone);
    const now = Date.now();
    const items: { entity: string; data: Record<string, any> }[] = [];
    if (permanent && k) {
      let list: string[] = [];
      try {
        const parsed = JSON.parse(String(settings.non_clients || "[]"));
        if (Array.isArray(parsed)) list = parsed.map(String);
      } catch {
        list = [];
      }
      if (!list.some((x) => phoneKey10(x) === k)) list.push(k);
      items.push({
        entity: "setting",
        data: {
          key: "non_clients",
          value: JSON.stringify(list),
          updatedAt: now,
        },
      });
    }
    const targets: Order[] = [o];
    if (permanent && k) {
      for (const x of allOrders) {
        if (!x || x.id === o.id || x.deleted) continue;
        if (
          x.callAuto &&
          x.status === "new" &&
          !x.courierId &&
          phoneKey10(x.phone) === k
        )
          targets.push(x);
      }
    }
    targets.forEach((x, i) =>
      items.push({
        entity: "order",
        data: { ...x, deleted: true, updatedAt: now + i },
      }),
    );
    await st.mutateBatch(items);
    st.toast(
      permanent
        ? "Заказ удалён: контакт — не клиент (навсегда)"
        : "Заказ удалён: не клиент (разово)",
    );
    closeSheet();
  };

  // ---------- черновики звонков ----------
  const [draftBusy, setDraftBusy] = useState(false);
  const hasDraft = (id: string) => callDrafts.some((d) => d.id === id);
  const applyState = (state: any) => {
    if (state && state.hasOwnProperty("snapshot")) st.applyState(state);
  };
  const sendDraft = async (d: Order) => {
    if (draftBusy) return;
    if (!String(d.addressText || "").trim()) {
      st.toast("Укажите адрес — откройте «Изменить»");
      return;
    }
    setDraftBusy(true);
    try {
      applyState(await st.call("send_call_draft", d.id));
      st.toast(
        hasDraft(d.id)
          ? "Не удалось отправить звонок"
          : "Заказ отправлен в общий список",
      );
    } catch {
      st.toast("Не удалось отправить звонок");
    } finally {
      setDraftBusy(false);
    }
  };
  const sendAllDrafts = async () => {
    if (!callDrafts.length || draftBusy) return;
    const ok = await st.confirm({
      title: `Отправить ${callDrafts.length} ${callsWord(callDrafts.length)} в общий список?`,
      okLabel: "Отправить все",
    });
    if (!ok) return;
    setDraftBusy(true);
    try {
      applyState(await st.call("send_all_call_drafts"));
      const left = st.state.callDrafts?.length || 0;
      st.toast(left ? `Осталось: ${left}` : "Все звонки отправлены");
    } catch {
      st.toast("Не удалось отправить звонки");
    } finally {
      setDraftBusy(false);
    }
  };
  const copyDraft = async (d: Order) => {
    if (draftBusy) return;
    setDraftBusy(true);
    try {
      applyState(await st.call("copy_call_draft", d.id));
      st.toast("Копия создана — укажите другой адрес");
    } catch {
      st.toast("Не удалось скопировать звонок");
    } finally {
      setDraftBusy(false);
    }
  };
  const deleteDraft = async (d: Order) => {
    if (draftBusy) return;
    const ok = await st.confirm({
      title: `Удалить звонок «${String(d.addressText || "без адреса").trim()}»?`,
      text: "Заказ по нему не будет создан.",
      okLabel: "Удалить",
      danger: true,
    });
    if (!ok) return;
    setDraftBusy(true);
    try {
      applyState(await st.call("delete_call_draft", d.id));
    } catch {
      st.toast("Не удалось удалить звонок");
    } finally {
      setDraftBusy(false);
    }
  };

  // ---------- звонки (журнал) ----------
  const [calls, setCalls] = useState<CallItem[]>([]);
  const [callsLoading, setCallsLoading] = useState(false);
  const [callsRefreshing, setCallsRefreshing] = useState(false);
  const loadCalls = useCallback(async () => {
    setCallsLoading(true);
    try {
      const map = new Map<string, CallItem>();
      const deletedKeys = new Set<string>();
      if (isDispatcher) {
        for (const c of sharedCalls) {
          const key = `${callPhoneKey(c.phone)}:${Number(c.incomingAt || 0)}`;
          if (c.deleted) {
            deletedKeys.add(key);
            map.delete(key);
            continue;
          }
          map.set(key, { ...c, sharedId: c.id, localId: null });
        }
      }
      try {
        const res = await nativeCall<any>("listCalls", { limit: 60 });
        const arr: any[] = Array.isArray(res) ? res : res?.calls || [];
        if (Array.isArray(arr)) {
          for (const c of arr) {
            const key = `${callPhoneKey(c.phone)}:${Number(c.incomingAt || 0)}`;
            if (deletedKeys.has(key)) continue;
            const existing = map.get(key);
            const sharedId = existing?.sharedId;
            const localPendingMissed = c.type === "missed" && !c.processed;
            if (
              existing &&
              (existing.processed || existing.type !== "missed") &&
              localPendingMissed
            ) {
              // Общий звонок уже закрыт другим диспетчером — показываем как закрытый.
              map.set(key, {
                ...existing,
                ...c,
                id: sharedId,
                sharedId,
                type: existing.type,
                processed: true,
                localId: Number(c.id) || 0,
                userName: existing.userName || me.name || "",
              });
              continue;
            }
            map.set(key, {
              ...(existing || {}),
              ...c,
              id: sharedId || c.id,
              sharedId,
              localId: Number(c.id) || 0,
              userName: existing?.userName || me.name || "",
            });
          }
        }
      } catch {
        /* локальный журнал недоступен */
      }
      setCalls(
        Array.from(map.values())
          .filter((c) => !c.deleted)
          .sort(
            (a, b) => Number(b.incomingAt || 0) - Number(a.incomingAt || 0),
          ),
      );
    } finally {
      setCallsLoading(false);
    }
  }, [isDispatcher, sharedCalls, me.name]);

  useEffect(() => {
    if (tab !== "drafts" || !isDispatcher) return;
    void st
      .call<any>("refresh_calls")
      .then((s) => s && applyState(s))
      .catch(() => undefined);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tab]);

  useEffect(() => {
    if (tab === "drafts") void loadCalls();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tab, sharedCalls]);

  // звонок мог записаться, пока приложение было свернуто в телефонной книге
  useEffect(() => {
    if (tab !== "drafts") return;
    const onVisible = () => {
      if (document.visibilityState === "visible") void loadCalls();
    };
    document.addEventListener("visibilitychange", onVisible);
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") void loadCalls();
    }, 8000);
    return () => {
      document.removeEventListener("visibilitychange", onVisible);
      window.clearInterval(timer);
    };
  }, [tab, loadCalls]);

  const openCalls = () => {
    setSheet({ type: "calls" });
    void loadCalls();
  };

  const isLocalCall = (c: CallItem) => Number(c.localId || 0) > 0;
  const isUnresolvedMissed = (c: CallItem) =>
    c.type === "missed" && !c.processed && !c.deleted;
  const ackMissedCall = async (c: CallItem) => {
    if (!isUnresolvedMissed(c)) return;
    try {
      if (isLocalCall(c)) {
        const res = await nativeCall<any>("markCallProcessed", {
          id: Number(c.localId),
        });
        if (res && res.ok === false) {
          st.toast(res.error || "Не удалось отметить заказ");
          return;
        }
      }
      if (c.sharedId) {
        const res = await st.call<any>("ack_call", c.sharedId, "resolved");
        if (res?.ok === false) {
          st.toast(res.error || "Не удалось обновить звонок");
          return;
        }
        if (res?.state) applyState(res.state);
      } else if (!isLocalCall(c)) {
        return;
      }
      st.toast("Перезвонил — звонок закрыт");
      await loadCalls();
      void st.doSync();
    } catch {
      st.toast("Не удалось отметить заказ");
    }
  };
  const removeMissedCall = async (c: CallItem) => {
    if (!isUnresolvedMissed(c) && !c.sharedId) return;
    const ok = await st.confirm({
      title: "Удалить пропущенный звонок?",
      text: "Заказ по нему не будет создан, звонок удалится на всех устройствах (включая остальных диспетчеров).",
      okLabel: "Удалить",
      danger: true,
    });
    if (!ok) return;
    try {
      const cloudId =
        c.sharedId ||
        (myId && Number(c.localId || 0) > 0 && Number(c.incomingAt || 0) > 0
          ? `${myId}:${Number(c.localId)}:${Number(c.incomingAt)}`
          : "");
      if (isLocalCall(c)) {
        const res = await nativeCall<any>("deleteCall", {
          id: Number(c.localId),
        });
        if (res && res.ok === false) {
          st.toast(res.error || "Не удалось удалить звонок");
          return;
        }
      }
      if (cloudId) {
        const res = await st.call<any>("ack_call", cloudId, "delete");
        if (res?.ok === false) {
          st.toast(res.error || "Не удалось удалить звонок");
          return;
        }
        if (res?.state) applyState(res.state);
      }
      st.toast("Пропущенный звонок удалён");
      await loadCalls();
      void st.doSync();
    } catch {
      st.toast("Не удалось удалить звонок");
    }
  };
  const refreshCalls = async () => {
    if (callsRefreshing) return;
    setCallsRefreshing(true);
    try {
      applyState(await st.call("refresh_calls"));
      await loadCalls();
    } catch {
      st.toast("Не удалось обновить звонки");
    } finally {
      setCallsRefreshing(false);
    }
  };

  const dialPhone = async (raw: string) => {
    const phone = String(raw || "").trim();
    if (!phone) return;
    if (isTauri()) {
      try {
        const res = await nativeCall<any>("dial", { phone });
        if (res?.ok) return;
      } catch {
        /* fallthrough */
      }
    }
    try {
      window.location.href = "tel:" + phone;
    } catch {
      st.toast(`Позвонить: ${phone}`);
    }
  };

  // ---------- обновления ----------
  const [appVersion, setAppVersion] = useState(st.appVersion);
  const [updateInfo, setUpdateInfo] = useState<any>(null);
  const [updateBusy, setUpdateBusy] = useState(false);
  const [updateError, setUpdateError] = useState("");
  const [forceUpdating, setForceUpdating] = useState(false);
  const [forceStatus, setForceStatus] = useState("");
  const [forceError, setForceError] = useState("");
  const [updateDismissed, setUpdateDismissed] = useState(false);
  const [installPermGranted, setInstallPermGranted] = useState<boolean | null>(
    null,
  );
  const [installPermDeclined, setInstallPermDeclined] = useState(
    () => localStorage.getItem(INSTALL_DECLINED_KEY) === "1",
  );
  const [installPermPrompt, setInstallPermPrompt] = useState(false);

  const refreshInstallPermission = useCallback(
    async (promptIfNeeded = false) => {
      if (!isAndroidRuntime()) return;
      const res = await nativeCall<any>("canInstall", {}).catch(() => null);
      if (!res?.ok) return;
      const granted = !!res.granted;
      setInstallPermGranted(granted);
      if (
        !granted &&
        promptIfNeeded &&
        localStorage.getItem(INSTALL_DECLINED_KEY) !== "1"
      ) {
        setInstallPermPrompt(true);
      }
    },
    [],
  );

  const acceptInstallPermission = async () => {
    setInstallPermPrompt(false);
    localStorage.removeItem(INSTALL_DECLINED_KEY);
    setInstallPermDeclined(false);
    await nativeCall("openInstallPermission", {}).catch(() => undefined);
  };

  const declineInstallPermission = () => {
    localStorage.setItem(INSTALL_DECLINED_KEY, "1");
    setInstallPermDeclined(true);
    setInstallPermPrompt(false);
  };

  const installUpdateInfo = async (info: any): Promise<boolean> => {
    const res = await nativeCall<any>("downloadAndInstallUpdate", {
      versionName: info?.versionName ?? "",
      versionCode: info?.versionCode ?? 0,
      notes: info?.notes ?? "",
      apkName: info?.apkName ?? "",
      apkUrl: info?.apkUrl ?? "",
      sizeBytes: info?.sizeBytes ?? 0,
    });
    if (res?.ok) return true;
    if (res?.status === "install_permission_required") {
      const opened = await nativeCall<any>("openInstallPermission", {}).catch(
        () => null,
      );
      if (opened?.ok) {
        throw new Error(
          "Разрешите установку из этого приложения в настройках и повторите",
        );
      }
      const fallback = res?.apkPath
        ? await nativeCall<any>("installDownloadedApk", {
            apkPath: res.apkPath,
          }).catch(() => null)
        : null;
      throw new Error(
        fallback?.ok
          ? "В системном окне разрешите установку из этого приложения и повторите"
          : "Не удалось открыть настройки. Разрешите установку вручную: Настройки → Приложения → WaterDelivery → Установка неизвестных приложений",
      );
    }
    throw new Error(res?.error || "Не удалось установить обновление");
  };

  const checkAppUpdate = useCallback(
    async (force = false) => {
      if (force) {
        if (forceUpdating) return;
        setForceUpdating(true);
        setForceError("");
        setForceStatus("Проверяю последний релиз…");
        try {
          const res = await nativeCall<any>("checkUpdate", { force: true });
          if (res?.status === "error" || res?.ok === false)
            throw new Error(res?.error || "Ошибка проверки");
          if (!res?.available || !res?.info) {
            setForceStatus("Установлена последняя версия");
            return;
          }
          setForceStatus("Скачиваю и запускаю установку…");
          await installUpdateInfo(res.info);
          setForceStatus("Установка запущена");
        } catch (e: any) {
          setForceError(String(e?.message || e || "Не удалось обновить"));
          setForceStatus("");
        } finally {
          setForceUpdating(false);
        }
        return;
      }
      try {
        const res = await nativeCall<any>("checkUpdate", {});
        if (res?.status === "available" && res?.info) {
          setUpdateInfo(res.info);
          setUpdateDismissed(false);
        }
      } catch {
        /* ignore */
      }
    },
    [forceUpdating],
  );

  const installUpdate = async () => {
    if (!updateInfo || updateBusy) return;
    setUpdateBusy(true);
    setUpdateError("");
    try {
      await installUpdateInfo(updateInfo);
    } catch (e: any) {
      setUpdateError(
        String(e?.message || e || "Не удалось установить обновление"),
      );
    } finally {
      setUpdateBusy(false);
    }
  };

  // ---------- жизненный цикл ----------
  const requestedNative = useRef(false);
  useEffect(() => {
    if (!isTauri()) return;
    if (!requestedNative.current) {
      requestedNative.current = true;
      void nativeCall("requestNativePermissions", {}).catch(() => undefined);
    }
    void checkAppUpdate(false);
    void refreshInstallPermission(true);
    void nativeCall<any>("appInfo", {})
      .then((i) => i?.version && setAppVersion(String(i.version)))
      .catch(() => apiInfoFallback());
    function apiInfoFallback() {
      /* версия из стора */
      setAppVersion(st.appVersion);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (!isAndroidRuntime()) return;
    const onVisible = () => {
      if (document.visibilityState === "visible")
        void refreshInstallPermission(false);
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, [refreshInstallPermission]);

  // ---------- вспомогательные ----------
  const headerStatus = st.syncing ? (
    <span className="row gap6">
      Синхронизация
      <WaitDots />
    </span>
  ) : st.state.lastError ? (
    <span className="row gap6">
      <span className="dot danger" /> Нет связи · {st.state.lastError}
    </span>
  ) : st.state.pendingCount > 0 ? (
    <span className="row gap6">
      <span className="dot warn" /> Очередь {st.state.pendingCount}
    </span>
  ) : (
    <span className="row gap6">
      <span className="dot ok" /> На связи
    </span>
  );

  const openOrder = (o: Order) => setSheet({ type: "order", orderId: o.id });
  const openEditOrder = (o: Order, draft = false) =>
    setSheet({
      type: "form",
      initial: { ...o },
      mode: draft ? "draft" : "edit",
    });
  const openNewOrder = () =>
    setSheet({
      type: "form",
      initial: buildInitialOrder(workday(today, holidays), { status: "new" }),
      mode: "new",
    });

  const quickDates: { date: string; label: string; weekday: string }[] = [];
  {
    let prev = "";
    const labels = ["Сегодня", "Завтра", "Послезавтра"];
    for (let i = 0; i < 3; i++) {
      const nominal = addDays(today, i);
      let date = workday(nominal, holidays);
      if (prev && date <= prev) date = workday(addDays(prev, 1), holidays);
      prev = date;
      const wd = weekdayGenitive(date);
      const cap = wd.charAt(0).toUpperCase() + wd.slice(1);
      quickDates.push({
        date,
        label: date !== nominal ? cap : labels[i],
        weekday: cap,
      });
    }
  }
  const quickDateValues = quickDates.map((q) => q.date);

  const statusFilterOptions: SelectOption[] = [
    { value: "all", label: "Все статусы" },
    { value: "new", label: "Новые" },
    { value: "assigned", label: "Назначены" },
    { value: "sent", label: "У курьера" },
    { value: "delivered", label: "Доставлены" },
  ];
  const courierFilterOptions: SelectOption[] = [
    { value: "", label: "Все курьеры" },
    ...couriers.map((c) => ({
      value: String(c.id),
      label: String(c.name || "Курьер"),
    })),
  ];
  const payOptions: SelectOption[] = [
    { value: "cash", label: "Наличные" },
    { value: "cashless", label: "Безнал" },
    { value: "terminal", label: "Терминал" },
  ];

  const activeOrder =
    sheet?.type === "order"
      ? allOrders.find((o) => o.id === sheet.orderId) ||
        callDrafts.find((o) => o.id === sheet.orderId) ||
        null
      : null;

  const truthy = (v: any) =>
    v !== undefined && v !== null && v !== false && v !== 0 && v !== "";
  void quickDateValues;
  void truthy;
  const staffUsers = users.slice().sort((a, b) => {
    if (a.id === "u-admin") return -1;
    if (b.id === "u-admin") return 1;
    return String(a.name || "").localeCompare(String(b.name || ""), "ru");
  });
  const unresolvedMissed = calls.filter(isUnresolvedMissed);
  const [passwords, setPasswords] = useState<Record<string, string>>({});
  const reloadPasswords = useCallback(async () => {
    if (!isAdmin) return;
    try {
      const res = await st.call<any>("get_user_passwords");
      if (res?.ok) setPasswords(res.passwords || {});
    } catch {
      /* пароли недоступны без сети */
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isAdmin]);
  useEffect(() => {
    void reloadPasswords();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isAdmin, users, snap.rev]);
  const copyCreds = async (u: User) => {
    const pw = passwords[u.id] || "";
    if (!pw) {
      st.toast("Пароль ещё не загружен — нажмите «Новый пароль»");
      return;
    }
    const who =
      u.id === "u-admin" ? `Логин: ${u.login || "admin"}` : `Имя: ${u.name}`;
    const text = `WaterDelivery\n${who}\nПароль: ${pw}`;
    try {
      await navigator.clipboard.writeText(text);
      st.toast("Данные для входа скопированы");
    } catch {
      st.toast("Не удалось скопировать");
    }
  };
  const generateForUser = async (u: User) => {
    const pw = generatePassword();
    try {
      const state = await st.mutate("user", {
        id: u.id,
        password: pw,
        updatedAt: Date.now(),
      });
      if (state?.lastError) {
        st.toast(state.lastError);
        return;
      }
      setPasswords((prev) => ({ ...prev, [u.id]: pw }));
      st.toast(`Новый пароль: ${pw}`);
    } catch {
      st.toast("Не удалось сменить пароль");
    }
  };

  // ========================================================================
  return (
    <div className="m-app">
      <header className="m-header">
        <div className="grow">
          <div className="m-user ellipsis">{me.name || "Сотрудник"}</div>
          <div
            className={`m-status ${st.state.lastError || st.state.pendingCount > 0 ? "warn" : ""}`}
          >
            {headerStatus}
          </div>
        </div>
        <button
          className="m-hbtn"
          onClick={() => void st.doSync()}
          disabled={st.syncing}
          aria-label="Синхронизировать"
        >
          <RefreshCw size={19} className={st.syncing ? "spin" : ""} />
        </button>
      </header>

      {updateInfo && !updateDismissed && (
        <div className="m-update-banner">
          <div className="grow">
            <div className="strong">
              Доступно обновление {updateInfo.versionName}
            </div>
            {updateError && <div className="m-error">{updateError}</div>}
          </div>
          <button
            className="m-hbtn"
            onClick={() => setUpdateDismissed(true)}
            aria-label="Позже"
          >
            <X size={17} />
          </button>
          <button
            className="btn primary sm"
            onClick={() => void installUpdate()}
            disabled={updateBusy}
          >
            {updateBusy ? (
              <>
                Загрузка
                <WaitDots />
              </>
            ) : (
              <>
                <Download size={14} /> Обновить
              </>
            )}
          </button>
        </div>
      )}

      <main
        className="m-main"
        onTouchStart={onMainTouchStart}
        onTouchMove={onMainTouchMove}
        onTouchEnd={onMainTouchEnd}
        onTouchCancel={() => {
          swipeRef.current = null;
        }}
      >
        {/* ===================== ЗВОНКИ (ЧЕРНОВИКИ) ===================== */}
        {tab === "drafts" && (
          <div className="m-page">
            <div className="m-page-head">
              <div>
                <h2>Звонки</h2>
                <div className="m-page-sub">
                  На этом устройстве · {callDrafts.length}
                </div>
              </div>
            </div>
            <p className="m-lead">
              Звонок появляется после принятого вызова и виден только вам, пока
              вы не отправите его в общий список. Пропущенные звонки, по которым
              никто не перезвонил за отведённое время, видны всем диспетчерам.
            </p>
            {isDispatcher && unresolvedMissed.length > 0 && (
              <div className="m-panel">
                <div className="m-panel-title">
                  Пропущенные — не перезвонили ({unresolvedMissed.length})
                </div>
                <div className="col gap8">
                  {unresolvedMissed.map((c) => (
                    <div
                      className="m-card static"
                      key={`m:${c.id || ""}:${c.localId || ""}:${c.incomingAt}`}
                    >
                      <div className="row between gap8">
                        <span className="strong">
                          {c.name || c.phone || "Без номера"}
                        </span>
                        <span className="small dim num">
                          {fmtDateYearShort(
                            new Date(c.incomingAt).toISOString().slice(0, 10),
                          )}{" "}
                          {fmtTime(c.incomingAt)}
                        </span>
                      </div>
                      <div className="small dim">
                        {c.phone || "скрытый номер"}
                        {c.userName ? ` · ${c.userName}` : ""}
                      </div>
                      <div className="row gap6 mt8 wrap">
                        {c.phone && (
                          <button
                            className="btn primary sm"
                            onClick={() => void dialPhone(c.phone)}
                          >
                            <Phone size={13} /> Позвонить
                          </button>
                        )}
                        <button
                          className="btn soft sm"
                          onClick={() => void ackMissedCall(c)}
                        >
                          Перезвонил
                        </button>
                        <button
                          className="btn ghost sm"
                          onClick={() => void removeMissedCall(c)}
                        >
                          Удалить
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            )}
            {callDrafts.length > 0 && (
              <button
                className="btn primary block lg"
                onClick={() => void sendAllDrafts()}
                disabled={draftBusy}
              >
                {draftBusy ? (
                  <>
                    Отправляю
                    <WaitDots />
                  </>
                ) : (
                  <>Отправить все в общий список ({callDrafts.length})</>
                )}
              </button>
            )}
            {callDrafts.length === 0 ? (
              <div className="m-empty">
                <Empty
                  icon={<PhoneCall size={22} />}
                  title="Звонков нет"
                  text="После принятого звонка он появится здесь. Если номер незнакомый — укажите адрес и отправьте заказ в общий список."
                />
              </div>
            ) : (
              <div className="m-list">
                {callDrafts.map((d) => (
                  <div
                    className="m-card static"
                    key={d.id}
                    onClick={() => openEditOrder(d, true)}
                    role="button"
                  >
                    <div className="m-card-head">
                      <div className="m-card-addr grow">
                        {d.addressText || "Без адреса"}
                      </div>
                      <span className="m-datebadge">
                        {d.deliveryDate ? fmtDateRu(d.deliveryDate) : "—"}
                      </span>
                    </div>
                    <div className="m-card-meta">
                      <span>{d.bottles || 0} бут.</span>
                      <span className="dim">·</span>
                      <span
                        className={
                          d.payment === "cashless" ? "is-cashless" : ""
                        }
                      >
                        {orderAmountLabel(d)}
                      </span>
                      {d.phone && (
                        <>
                          <span className="dim">·</span>
                          <span className="row gap4">
                            <Phone size={12} /> {d.phone}
                          </span>
                        </>
                      )}
                      {d.callAt ? (
                        <>
                          <span className="dim">·</span>
                          <span>
                            {fmtDateYearShort(
                              new Date(d.callAt).toISOString().slice(0, 10),
                            )}{" "}
                            {fmtTime(d.callAt)}
                          </span>
                        </>
                      ) : null}
                      {d.copyOf && <span className="chip accent">копия</span>}
                    </div>
                    {d.note && <div className="m-note">{d.note}</div>}
                    <div
                      className="m-draft-actions"
                      onClick={(e) => e.stopPropagation()}
                    >
                      <button
                        className="btn primary sm"
                        onClick={() => void sendDraft(d)}
                        disabled={draftBusy}
                      >
                        <Send size={14} /> Отправить
                      </button>
                      <button
                        className="btn soft sm"
                        onClick={() => openEditOrder(d, true)}
                      >
                        Изменить
                      </button>
                      <button
                        className="btn soft sm"
                        onClick={() => void copyDraft(d)}
                        disabled={draftBusy}
                      >
                        Копировать
                      </button>
                      <button
                        className="btn ghost sm"
                        onClick={() => void deleteDraft(d)}
                        disabled={draftBusy}
                      >
                        Удалить
                      </button>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        )}

        {/* ===================== ЗАКАЗЫ (ДИСПЕТЧЕР) ===================== */}
        {tab === "dispatcher" && (
          <div className="m-page">
            <div className="m-datebar">
              <button
                className="m-datebtn"
                onClick={() => setSelectedDate(addDays(selectedDate, -1))}
                aria-label="Предыдущий день"
              >
                <ChevronLeft size={20} />
              </button>
              <div className="m-datecenter">
                <span className="d">{fmtDateRu(selectedDate)}</span>
                <span className="w">{weekdayLabel(selectedDate)}</span>
              </div>
              <button
                className="m-datebtn"
                onClick={() => setSelectedDate(addDays(selectedDate, 1))}
                aria-label="Следующий день"
              >
                <ChevronRight size={20} />
              </button>
              {selectedDate !== workday(today, holidays) && (
                <button
                  className="m-today-chip"
                  onClick={() => setSelectedDate(workday(today, holidays))}
                >
                  Сегодня
                </button>
              )}
            </div>
            <div className="m-filters">
              <Select
                value={dispatcherFilter}
                options={statusFilterOptions}
                onChange={setDispatcherFilter}
                variant="filter"
                active={dispatcherFilter !== "all"}
                ariaLabel="Фильтр по статусу"
              />
              <Select
                value={dispatcherCourier}
                options={courierFilterOptions}
                onChange={setDispatcherCourier}
                variant="filter"
                active={!!dispatcherCourier}
                ariaLabel="Фильтр по курьеру"
              />
            </div>
            <div className="m-actions-row">
              <button className="btn soft" onClick={openCalls}>
                <PhoneCall size={16} /> Звонки
              </button>
              <button
                className="btn soft icon"
                onClick={() => setSheet({ type: "limit" })}
                title="Лимит показа заказов"
                aria-label="Лимит показа заказов"
              >
                <Eye size={17} />
              </button>
              <button className="btn primary grow" onClick={openNewOrder}>
                <Plus size={17} /> Новый заказ
              </button>
            </div>

            {dispatcherOrders.length === 0 ? (
              <div className="m-empty">
                <Empty
                  icon={<ClipboardIcon />}
                  title="На этот день заказов нет"
                  text="Нажмите «Новый заказ», чтобы добавить."
                />
              </div>
            ) : (
              <div className="m-branches">
                {branches.map((g) => {
                  const isCollapsed = g.kind === "courier" && !!collapsed[g.id];
                  return (
                    <section
                      className={`m-branch ${g.kind === "new" ? "is-new" : ""}`}
                      key={g.id}
                    >
                      {g.kind === "new" ? (
                        <div className="m-branch-head static">
                          <span className={`dot ${g.stops ? "accent" : ""}`} />
                          <span className="m-branch-name grow">Новые</span>
                          <span className="m-branch-count">{g.stops}</span>
                          <span className="m-branch-hint">не назначены</span>
                        </div>
                      ) : (
                        <button
                          className="m-branch-head"
                          onClick={() => toggleBranch(g.id)}
                          aria-expanded={!isCollapsed}
                        >
                          <span className={`avatar tone-${g.tone}`}>
                            {g.initials || "К"}
                          </span>
                          <span className="grow m-branch-title">
                            <span className="m-branch-name">{g.name}</span>
                            <span className="m-branch-sub">
                              {g.stops} {stopsWord(g.stops)} · {g.bottles} бут.
                            </span>
                          </span>
                          <span
                            className="m-progress"
                            title={`Доставлено ${g.delivered} из ${g.stops}`}
                          >
                            <span style={{ width: `${g.progress}%` }} />
                          </span>
                          {isCollapsed ? (
                            <ChevronDown size={18} className="dim" />
                          ) : (
                            <ChevronUp size={18} className="dim" />
                          )}
                        </button>
                      )}
                      {!isCollapsed && (
                        <div className="m-branch-list">
                          {g.orders.map((o, idx) => {
                            const sk = statusKind(o.status);
                            const tags = orderTags(o, settings);
                            const hasCourier = !!o.courierId;
                            const canSend =
                              hasCourier &&
                              ["new", "assigned"].includes(o.status || "new");
                            const canAssign =
                              !hasCourier || (o.status || "new") === "new";
                            const canRemind = [
                              "sent",
                              "received",
                              "viewed",
                            ].includes(o.status || "");
                            return (
                              <div
                                className={`m-brow b-${sk}`}
                                key={o.id}
                                onClick={() => openOrder(o)}
                                role="button"
                              >
                                <span className="m-brow-no">{idx + 1}</span>
                                <div className="m-brow-body">
                                  <div className="m-brow-addr-row">
                                    <span className="m-brow-addr">
                                      {o.addressText || "Без адреса"}
                                    </span>
                                    <span className={`m-badge st-${sk}`}>
                                      {statusLabel(o.status).toLowerCase()}
                                    </span>
                                  </div>
                                  <div className="m-brow-meta">
                                    <span>{o.bottles || 0} бут.</span>
                                    <span className="dim">·</span>
                                    <span
                                      className={`m-brow-sum ${o.payment === "cashless" ? "is-cashless" : ""}`}
                                    >
                                      {orderAmountLabel(o)}
                                    </span>
                                    {tags.map((t) => (
                                      <span key={t} className="m-tag">
                                        {t}
                                      </span>
                                    ))}
                                  </div>
                                  {o.note && (
                                    <div className="m-brow-note ellipsis">
                                      {o.note}
                                    </div>
                                  )}
                                </div>
                                {o.status === "delivered" ? (
                                  <span
                                    className="m-round is-done"
                                    aria-label="Доставлено"
                                  >
                                    <Check size={17} />
                                  </span>
                                ) : canSend || canRemind ? (
                                  <button
                                    className="m-round is-send"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      void sendOrder(o);
                                    }}
                                    aria-label={
                                      canRemind ? "Напомнить" : "Отправить"
                                    }
                                  >
                                    {canRemind ? (
                                      <Bell size={16} />
                                    ) : (
                                      <Send size={16} />
                                    )}
                                  </button>
                                ) : (
                                  <button
                                    className="m-round is-assign"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      openOrder(o);
                                    }}
                                    aria-label="Назначить"
                                  >
                                    <UserPlus size={17} />
                                  </button>
                                )}
                              </div>
                            );
                          })}
                        </div>
                      )}
                    </section>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {/* ===================== ДОСТАВКИ (КУРЬЕР) ===================== */}
        {tab === "courier" && (
          <div className="m-page">
            <div className="m-todayline">
              Сегодня · {fmtDateRu(today)} · {weekdayLabel(today)}
            </div>
            {myBatchLimit > 0 && allCourierOrders.length > 0 && (
              <div className="m-route-limit">
                <span>
                  Всего назначено: <b>{allCourierOrders.length}</b>
                </span>
                <span className="dim">
                  показано {courierOrders.length} · лимит {myBatchLimit}
                </span>
              </div>
            )}
            {courierOrders.length === 0 ? (
              <div className="m-empty">
                <Empty
                  icon={<RouteIcon />}
                  title="Заказов у вас нет"
                  text="Когда диспетчер отправит заказы, они появятся здесь."
                />
              </div>
            ) : (
              <>
                <div className="m-route-summary">
                  <div>
                    <div className="t">
                      Маршрут · {courierRoute.stops}{" "}
                      {stopsWord(courierRoute.stops)}
                    </div>
                    <div className="s">
                      {courierRoute.bottles} бут. к доставке
                    </div>
                  </div>
                  <div className="m-route-big">{courierRoute.bottles} бут.</div>
                </div>
                <div className="m-route-feed">
                  {courierOrders.map((o, idx) => {
                    const done = o.status === "delivered";
                    const tags = orderTags(o, settings);
                    const activeIdx = courierOrders
                      .filter(
                        (x) =>
                          x.status !== "delivered" && x.status !== "cancelled",
                      )
                      .findIndex((x) => x.id === o.id);
                    const activeCount = courierOrders.filter(
                      (x) =>
                        x.status !== "delivered" && x.status !== "cancelled",
                    ).length;
                    return (
                      <div
                        className={`m-rrow ${done ? "is-done" : ""}`}
                        key={o.id}
                        onClick={() => openOrder(o)}
                        role="button"
                      >
                        <div className="m-rrow-rail">
                          <span className="m-rrow-no">{idx + 1}</span>
                          {idx < courierOrders.length - 1 && (
                            <span className="m-rrow-line" />
                          )}
                        </div>
                        <div className="m-rrow-body">
                          <div className="m-rrow-addr">
                            {o.addressText || "Без адреса"}
                          </div>
                          <div className="m-brow-meta">
                            <span>{o.bottles || 0} бут.</span>
                            <span className="dim">·</span>
                            <span
                              className={
                                o.payment === "cashless" ? "is-cashless" : ""
                              }
                            >
                              {orderAmountLabel(o)}
                            </span>
                            {tags.map((t) => (
                              <span key={t} className="m-tag">
                                {t}
                              </span>
                            ))}
                          </div>
                          {o.note && (
                            <div className="m-brow-note ellipsis">{o.note}</div>
                          )}
                        </div>
                        {done ? (
                          <span
                            className="m-round is-done checked"
                            aria-label="Доставлено"
                          >
                            <Check size={18} />
                          </span>
                        ) : (
                          <div
                            className="m-rrow-actions"
                            onClick={(e) => e.stopPropagation()}
                          >
                            <div className="m-rrow-move">
                              <button
                                disabled={activeIdx <= 0}
                                onClick={() => void moveCourierOrder(o, -1)}
                                aria-label="Выше"
                              >
                                <ArrowUp size={14} />
                              </button>
                              <button
                                disabled={
                                  activeIdx < 0 || activeIdx >= activeCount - 1
                                }
                                onClick={() => void moveCourierOrder(o, 1)}
                                aria-label="Ниже"
                              >
                                <ArrowDown size={14} />
                              </button>
                            </div>
                            <button
                              className="m-round is-check"
                              onClick={() => void courierDelivered(o)}
                              aria-label="Отметить доставленным"
                            >
                              <Check size={19} />
                            </button>
                          </div>
                        )}
                      </div>
                    );
                  })}
                </div>
              </>
            )}
          </div>
        )}

        {/* ===================== КАССА (КУРЬЕР) ===================== */}
        {tab === "cash" && (
          <div className="m-page">
            <div className="m-page-head">
              <div>
                <h2>Касса и смена</h2>
                <div className="m-page-sub">
                  {fmtDateRu(selectedDate)} · {weekdayLabel(selectedDate)}
                </div>
              </div>
            </div>
            <div className="m-tiles">
              <div className="m-tile">
                <span className="l">Заказов</span>
                <span className="v">{courierCash.delivered}</span>
              </div>
              <div className="m-tile">
                <span className="l">Бутылей</span>
                <span className="v">{courierCash.bottles}</span>
              </div>
              <div className="m-tile">
                <span className="l">Наличные</span>
                <span className="v">{money(courierCash.cash)}</span>
              </div>
              <div className="m-tile">
                <span className="l">Безнал</span>
                <span className="v">{money(courierCash.cashless)}</span>
              </div>
              <div className="m-tile">
                <span className="l">Терминал</span>
                <span className="v">{money(courierCash.terminal)}</span>
              </div>
              <div className="m-tile">
                <span className="l">Траты</span>
                <span className="v">{money(courierCash.expenses)}</span>
              </div>
              <div className="m-tile">
                <span className="l">Зарплата</span>
                <span className="v">{money(courierCash.salary)}</span>
              </div>
              <div className="m-tile accent">
                <span className="l">К сдаче</span>
                <span className="v">{money(courierCash.toHandOver)}</span>
              </div>
            </div>
            <div className="m-actions-row">
              <button
                className="btn soft"
                onClick={() => setSheet({ type: "expense" })}
              >
                <Plus size={16} /> Трата
              </button>
            </div>
            {(snap.expenses || []).filter(
              (e) => !e.deleted && e.userId === myId && e.date === selectedDate,
            ).length > 0 && (
              <div className="m-panel">
                <div className="m-panel-title">Траты за день</div>
                {(snap.expenses || [])
                  .filter(
                    (e) =>
                      !e.deleted &&
                      e.userId === myId &&
                      e.date === selectedDate,
                  )
                  .map((e) => (
                    <div className="m-row-line" key={e.id}>
                      <span className="grow">
                        {e.purpose || "Без назначения"}
                      </span>
                      <span className="strong num">{money(e.amount)}</span>
                    </div>
                  ))}
              </div>
            )}
          </div>
        )}

        {/* ===================== ПОМОЩНИК ===================== */}
        {tab === "helper" && (
          <div className="m-page">
            <div className="m-datebar">
              <button
                className="m-datebtn"
                onClick={() => setSelectedDate(addDays(selectedDate, -1))}
                aria-label="Предыдущий день"
              >
                <ChevronLeft size={20} />
              </button>
              <div className="m-datecenter">
                <span className="d">{fmtDateRu(selectedDate)}</span>
                <span className="w">{weekdayLabel(selectedDate)}</span>
              </div>
              <button
                className="m-datebtn"
                onClick={() => setSelectedDate(addDays(selectedDate, 1))}
                aria-label="Следующий день"
              >
                <ChevronRight size={20} />
              </button>
            </div>
            {!me.courierId ? (
              <div className="m-empty">
                <Empty
                  title="Курьер не привязан"
                  text="Администратор должен привязать помощника к курьеру в разделе «Сотрудники»."
                />
              </div>
            ) : helperOrders.length === 0 ? (
              <div className="m-empty">
                <Empty
                  title="На этот день адресов нет"
                  text="Когда курьеру отправят заказы, они появятся здесь."
                />
              </div>
            ) : (
              <div className="m-list">
                {helperOrders.map((o) => {
                  const done = !!helperDone[o.id];
                  const tags = orderTags(o, settings).filter((t) =>
                    t !== "обмен" ? true : true,
                  );
                  const district = orderDistrict(o, addresses, districts);
                  return (
                    <button
                      className={`m-card m-helper-card ${done ? "is-done" : ""}`}
                      key={o.id}
                      onClick={() => toggleHelper(o.id)}
                    >
                      <span className={`m-check ${done ? "on" : ""}`}>
                        {done && <Check size={14} />}
                      </span>
                      <div className="grow">
                        <div className="m-card-addr">
                          {o.addressText || "Без адреса"}
                        </div>
                        <div className="m-card-meta">
                          <span>{o.bottles || 0} бут.</span>
                          {district && (
                            <>
                              <span className="dim">·</span>
                              <span>{district}</span>
                            </>
                          )}
                          {o.status === "delivered" && (
                            <>
                              <span className="dim">·</span>
                              <span
                                style={{ color: "var(--ok)", fontWeight: 700 }}
                              >
                                доставлено
                              </span>
                            </>
                          )}
                        </div>
                        <div className="m-tags">
                          {o.kind === "exchange" && (
                            <span className="m-tag">обмен</span>
                          )}
                          {o.payment === "cashless" && (
                            <span className="m-tag">Безнал</span>
                          )}
                          {o.payment === "terminal" && (
                            <span className="m-tag">Терминал</span>
                          )}
                          {Number(o.deposit) > 0 && (
                            <span className="m-tag">залог {o.deposit} ₽</span>
                          )}
                          {Number(o.pumpQty) > 0 && (
                            <span className="m-tag">помпа ×{o.pumpQty}</span>
                          )}
                        </div>
                        {o.note && <div className="m-note">{o.note}</div>}
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {/* ===================== ЕЩЁ ===================== */}
        {tab === "more" && (
          <div className="m-page">
            <div className="m-page-head">
              <div>
                <h2>Ещё</h2>
                <div className="m-page-sub">{me.name}</div>
              </div>
            </div>

            <div className="m-panel">
              <div className="m-profile">
                <span
                  className="avatar"
                  style={{
                    width: 44,
                    height: 44,
                    borderRadius: 14,
                    fontSize: 15,
                  }}
                >
                  {(me.name || "?").slice(0, 1).toUpperCase()}
                </span>
                <div className="grow">
                  <div className="strong" style={{ fontSize: 15 }}>
                    {me.name}
                  </div>
                  <div className="small dim">
                    {(me.roles || [])
                      .map((r) => ROLE_LABELS[r] || r)
                      .join(", ")}
                  </div>
                </div>
              </div>
              <div className="m-actions-row mt12">
                <button
                  className="btn soft grow"
                  onClick={() => void st.doSync()}
                  disabled={st.syncing}
                >
                  <RefreshCw size={16} className={st.syncing ? "spin" : ""} />{" "}
                  {st.syncing ? "Синхронизация…" : "Синхронизировать"}
                </button>
                <button className="btn ghost" onClick={() => void logout()}>
                  <LogOut size={16} /> Выйти
                </button>
              </div>
              <div className="m-meta-line">
                Очередь: {st.state.pendingCount}
                {st.state.lastError ? (
                  <span className="m-error"> · {st.state.lastError}</span>
                ) : (
                  <>
                    {" "}
                    · Последняя синхронизация:{" "}
                    {st.state.lastSyncAt
                      ? fmtDateTime(st.state.lastSyncAt)
                      : "—"}
                  </>
                )}
              </div>
            </div>

            <div className="m-panel">
              <div className="m-panel-title">Тема оформления</div>
              <div className="seg m-seg">
                {(
                  [
                    ["system", "Как в системе"],
                    ["light", "Светлая"],
                    ["dark", "Тёмная"],
                  ] as [ThemeMode, string][]
                ).map(([m, label]) => (
                  <button
                    key={m}
                    className={st.themeMode === m ? "on" : ""}
                    onClick={() => st.setThemeMode(m)}
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>

            <div className="m-panel">
              <div className="m-panel-title">Обновление приложения</div>
              <p className="m-lead">
                Скачает последний релиз с Яндекс.Диска (или GitHub) и запустит
                установку — в том числе поверх уже установленной версии.
              </p>
              {isAndroidRuntime() && installPermGranted !== null && (
                <div className="mb8">
                  <div className="m-meta-line mb8">
                    Установка обновлений:{" "}
                    {installPermGranted
                      ? "разрешена"
                      : installPermDeclined
                        ? "разрешение отклонено"
                        : "разрешение не выдано"}
                  </div>
                  {!installPermGranted && (
                    <button
                      className="btn block"
                      onClick={() => void acceptInstallPermission()}
                    >
                      <ShieldCheck size={16} />{" "}
                      {installPermDeclined
                        ? "Всё же разрешить установку"
                        : "Разрешить установку"}
                    </button>
                  )}
                </div>
              )}
              <button
                className="btn primary block"
                onClick={() => void checkAppUpdate(true)}
                disabled={forceUpdating}
              >
                {forceUpdating ? (
                  <>
                    Обновляю
                    <WaitDots />
                  </>
                ) : (
                  <>
                    <Download size={16} /> Принудительно обновить
                  </>
                )}
              </button>
              {appVersion && (
                <div className="m-meta-line">
                  Установлена версия {appVersion}
                </div>
              )}
              {forceStatus && <div className="m-meta-line">{forceStatus}</div>}
              {forceError && <div className="m-error">{forceError}</div>}
            </div>

            {(isAdmin || isDispatcher) && (
              <div className="m-panel">
                <div className="m-panel-title">Пропущенные звонки</div>
                <p className="m-lead">
                  Если никто не перезвонил клиенту за это время, пропущенный
                  звонок появится у всех диспетчеров. 0 — сразу.
                </p>
                <MissedCallbackEditor />
              </div>
            )}

            {isAdmin && (
              <div className="m-panel">
                <div className="m-panel-title">Администрирование</div>
                <div className="seg m-seg mb8">
                  <button className="on" onClick={() => undefined}>
                    Сотрудники
                  </button>
                  <button onClick={() => openGeoBlock()}>Geoapify</button>
                </div>
                <button
                  className="btn primary block mb8"
                  onClick={() => setSheet({ type: "staff" })}
                >
                  <UserPlus size={16} /> Добавить сотрудника
                </button>
                <div className="col gap8">
                  {staffUsers.map((u) => (
                    <div className="m-staff" key={u.id}>
                      <div className="row gap8">
                        <span className="avatar sm">
                          {(u.name || "?").slice(0, 1).toUpperCase()}
                        </span>
                        <div className="grow">
                          <div className="strong">{u.name || "Без имени"}</div>
                          <div className="small dim">
                            {(u.roles || [])
                              .map((r) => ROLE_LABELS[r] || r)
                              .join(", ")}
                            {Number(u.ratePerBottle)
                              ? ` · ставка ${u.ratePerBottle} ₽`
                              : ""}
                            {u.id === "u-admin"
                              ? ` · логин: ${u.login || "admin"}`
                              : ""}
                          </div>
                          {isAdmin && (
                            <div className="small dim">
                              пароль:{" "}
                              <b style={{ userSelect: "text" }}>
                                {passwords[u.id] || "не загружен"}
                              </b>
                            </div>
                          )}
                        </div>
                        {(() => {
                          const p = userPresence(u);
                          return (
                            <span className={`badge ${p.online ? "done" : ""}`}>
                              {u.status && u.status !== "approved"
                                ? u.status
                                : p.text}
                            </span>
                          );
                        })()}
                      </div>
                      <div className="m-staff-actions">
                        <button
                          className="btn sm outline"
                          onClick={() => setSheet({ type: "staff", user: u })}
                        >
                          Изменить
                        </button>
                        <button
                          className="btn sm outline"
                          disabled={!u.login || !passwords[u.id]}
                          onClick={() => void copyCreds(u)}
                        >
                          <Copy size={13} /> Вход
                        </button>
                        <button
                          className="btn sm outline"
                          disabled={!u.login}
                          onClick={() => void generateForUser(u)}
                        >
                          <KeyRound size={13} /> Новый пароль
                        </button>
                        <button
                          className="btn sm outline"
                          disabled={u.id === myId || u.id === "u-admin"}
                          onClick={() => void toggleAdmin(u)}
                        >
                          {(u.roles || []).includes("admin")
                            ? "Снять"
                            : "Админ"}
                        </button>
                        <button
                          className="btn sm outline"
                          disabled={u.id === "u-admin"}
                          onClick={() => void resetAccess(u)}
                        >
                          Сброс
                        </button>
                        <button
                          className="btn sm danger"
                          disabled={u.id === myId || u.id === "u-admin"}
                          onClick={() => void deleteUser(u)}
                        >
                          Удалить
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
                <hr className="hr" />
                <div className="m-panel-title">
                  Ключ Geoapify (для маршрутов)
                </div>
                <GeoKeyEditor />
              </div>
            )}

            {!isAdmin && isDispatcher && (
              <div className="m-panel">
                <div className="m-panel-title">Подключение</div>
                <div className="m-meta-line">База: Amvera PostgreSQL</div>
                <div className="m-meta-line">
                  Очередь: {st.state.pendingCount}
                </div>
                <p className="m-lead">
                  Тарифы, залоги, праздники и GEO-ключ удобнее менять в
                  Windows-версии. Здесь — рабочие действия с заказами.
                </p>
              </div>
            )}

            <button className="btn ghost block" onClick={() => void logout()}>
              <LogOut size={16} /> Выйти из аккаунта
            </button>
          </div>
        )}
      </main>

      {/* нижняя навигация */}
      <nav className="m-nav" aria-label="Разделы">
        {tabs.map((t) => (
          <button
            key={t.id}
            className={`m-nav-item ${tab === t.id ? "on" : ""}`}
            onClick={() => goTab(t.id)}
          >
            <span className="m-nav-icon">
              {t.icon}
              {t.badge ? (
                <span className="m-nav-badge">
                  {t.badge > 99 ? "99+" : t.badge}
                </span>
              ) : null}
            </span>
            <span>{t.label}</span>
          </button>
        ))}
      </nav>

      {/* ===================== ЗАПРОС РАЗРЕШЕНИЯ НА УСТАНОВКУ ===================== */}
      {installPermPrompt && (
        <div
          className="m-sheet-bg"
          onClick={(e) =>
            e.target === e.currentTarget && declineInstallPermission()
          }
        >
          <div className="m-sheet" role="dialog" aria-modal="true">
            <div className="m-sheet-grab" />
            <div className="m-sheet-head">
              <div className="grow">
                <div className="m-sheet-title">
                  Разрешить установку обновлений?
                </div>
                <div className="m-sheet-sub">
                  Чтобы приложение могло само устанавливать новые версии,
                  разрешите установку из этого приложения. Можно отказаться —
                  тогда обновления придётся ставить вручную.
                </div>
              </div>
            </div>
            <div className="m-sheet-body">
              <button
                className="btn primary block"
                onClick={() => void acceptInstallPermission()}
              >
                <ShieldCheck size={16} /> Разрешить
              </button>
              <button className="btn block" onClick={declineInstallPermission}>
                Отказаться
              </button>
            </div>
          </div>
        </div>
      )}

      {/* ===================== ШТОРКИ ===================== */}
      {sheet && (
        <div
          className="m-sheet-bg"
          onClick={(e) => e.target === e.currentTarget && closeSheet()}
        >
          <div
            className={`m-sheet ${sheet.type === "form" || sheet.type === "order" ? "m-sheet-tall" : ""}`}
            role="dialog"
            aria-modal="true"
          >
            <div className="m-sheet-grab" />
            {sheet.type === "form" && (
              <>
                <div className="m-sheet-head">
                  <div className="grow">
                    <div className="m-sheet-title">
                      {sheet.mode === "new"
                        ? "Новый заказ"
                        : sheet.mode === "draft"
                          ? "Звонок"
                          : "Заказ"}
                    </div>
                    <div className="m-sheet-sub">
                      {sheet.mode === "new"
                        ? `Доставка на ${fmtDateRu(workday(sheet.initial.deliveryDate || selectedDate, holidays))}`
                        : sheet.initial.addressText}
                    </div>
                  </div>
                  <button
                    className="m-hbtn"
                    onClick={closeSheet}
                    aria-label="Закрыть"
                  >
                    <X size={19} />
                  </button>
                </div>
                <div className="m-sheet-body">
                  <OrderForm
                    initial={sheet.initial}
                    mode={sheet.mode}
                    mobile
                    onClose={closeSheet}
                    onSaved={(o) => {
                      if (o.deliveryDate) setSelectedDate(o.deliveryDate);
                    }}
                  />
                </div>
              </>
            )}

            {sheet.type === "order" && activeOrder && (
              <OrderSheet
                order={activeOrder}
                onClose={closeSheet}
                onEdit={(o) => openEditOrder(o, false)}
                onUpdate={updateOrder}
                onDeliver={courierDelivered}
                onMove={moveCourierOrder}
                onAssign={assignOrder}
                onSend={sendOrder}
                onNotClient={markOrderNotClient}
                onDial={dialPhone}
                canSeePhone={canSeePhone}
                paymentOptions={payOptions}
                isDispatcher={isDispatcher}
                isCourierOwner={isCourier && activeOrder.courierId === myId}
                couriers={couriers}
                addresses={addresses}
                districts={districts}
                calls={sharedCalls}
                isDispatcherView={isDispatcher}
              />
            )}

            {sheet.type === "calls" && (
              <>
                <div className="m-sheet-head">
                  <div className="grow">
                    <div className="m-sheet-title">Журнал звонков</div>
                    <div className="m-sheet-sub">
                      Локальные звонки и общая история
                    </div>
                  </div>
                  <button
                    className="m-hbtn"
                    onClick={() => void refreshCalls()}
                    disabled={callsRefreshing}
                    aria-label="Обновить"
                  >
                    <RefreshCw
                      size={18}
                      className={callsRefreshing ? "spin" : ""}
                    />
                  </button>
                  <button
                    className="m-hbtn"
                    onClick={closeSheet}
                    aria-label="Закрыть"
                  >
                    <X size={19} />
                  </button>
                </div>
                <div className="m-sheet-body">
                  {callsLoading && calls.length === 0 ? (
                    <div className="m-empty">
                      <span className="muted">
                        Загружаю звонки <WaitDots />
                      </span>
                    </div>
                  ) : calls.length === 0 ? (
                    <div className="m-empty">
                      <Empty
                        icon={<PhoneCall size={22} />}
                        title="Звонков нет"
                        text="На Android здесь появится журнал входящих, пропущенных и перезвонов."
                      />
                    </div>
                  ) : (
                    <div className="m-calls">
                      {calls.map((c) => {
                        const missed = c.type === "missed";
                        const unresolved = isUnresolvedMissed(c);
                        return (
                          <div
                            className={`m-call ${missed ? "missed" : "answered"}`}
                            key={`${c.id || ""}:${c.localId || ""}:${c.incomingAt}`}
                          >
                            <span className="m-call-icon">
                              {missed ? (
                                <PhoneMissed size={17} />
                              ) : (
                                <Phone size={17} />
                              )}
                            </span>
                            <div className="grow">
                              <div className="row between gap8">
                                <span className="strong">
                                  {c.name || c.phone || "Без номера"}
                                </span>
                                <span className="small dim num">
                                  {fmtDateYearShort(
                                    new Date(c.incomingAt)
                                      .toISOString()
                                      .slice(0, 10),
                                  )}{" "}
                                  {fmtTime(c.incomingAt)}
                                </span>
                              </div>
                              <div className="small dim">
                                {c.phone || "скрытый номер"}
                                {missed
                                  ? c.processed
                                    ? " · заказ принят"
                                    : " · пропущен"
                                  : c.type === "answered"
                                    ? ` · отвечен${c.durationSec ? `, ${c.durationSec} с` : ""}`
                                    : ` · ${c.type || "звонок"}`}
                                {c.userName ? ` · ${c.userName}` : ""}
                              </div>
                              {unresolved && (
                                <div className="row gap6 mt8 wrap">
                                  <button
                                    className="btn primary sm"
                                    onClick={() => void ackMissedCall(c)}
                                  >
                                    Перезвонил
                                  </button>
                                  <button
                                    className="btn ghost sm"
                                    onClick={() => void removeMissedCall(c)}
                                  >
                                    Удалить
                                  </button>
                                  {c.phone && (
                                    <button
                                      className="btn ghost sm"
                                      onClick={() => void dialPhone(c.phone)}
                                    >
                                      <Phone size={13} /> Позвонить
                                    </button>
                                  )}
                                </div>
                              )}
                            </div>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              </>
            )}

            {sheet.type === "limit" && (
              <LimitSheet
                onClose={closeSheet}
                couriers={couriers}
                limits={batchLimits}
              />
            )}

            {sheet.type === "expense" && (
              <ExpenseSheet
                onClose={closeSheet}
                date={selectedDate}
                userId={myId}
              />
            )}

            {sheet.type === "staff" && (
              <StaffFormSheet
                user={sheet.user}
                onClose={closeSheet}
                couriers={couriers}
                users={users}
                isAdmin={isAdmin}
                passwords={passwords}
                reloadPasswords={reloadPasswords}
              />
            )}
          </div>
        </div>
      )}
    </div>
  );

  // ---------- функции админки ----------
  function openGeoBlock() {
    st.toast("Поле ключа Geoapify — ниже в блоке администрирования");
  }

  async function toggleAdmin(u: User) {
    const admin = (u.roles || []).includes("admin");
    const roles = admin
      ? (u.roles || []).filter((r) => r !== "admin")
      : [...(u.roles || []), "admin" as Role];
    if (!roles.length) {
      st.toast("Должна остаться хотя бы одна роль");
      return;
    }
    const state = await st.mutate("user", {
      ...u,
      roles,
      updatedAt: Date.now(),
    });
    if (state?.lastError) st.toast(state.lastError);
    else
      st.toast(admin ? "Права администратора сняты" : "Назначен администратор");
  }

  async function resetAccess(u: User) {
    const ok = await st.confirm({
      title: `Сбросить доступ «${u.name}»?`,
      text: "Сотрудник должен будет войти заново на всех устройствах.",
      okLabel: "Сбросить",
      danger: true,
    });
    if (!ok) return;
    const state = await st.mutate("user", { id: u.id, resetSession: true });
    if (state?.lastError) st.toast(state.lastError);
    else st.toast("Доступ сброшен");
  }

  async function deleteUser(u: User) {
    const ok = await st.confirm({
      title: `Удалить сотрудника «${u.name}»?`,
      text: "Он больше не сможет входить в систему. Прошлые заказы останутся.",
      okLabel: "Удалить",
      danger: true,
    });
    if (!ok) return;
    const state = await st.mutate("user", {
      ...u,
      deleted: true,
      updatedAt: Date.now(),
    });
    if (state?.lastError) st.toast(state.lastError);
    else st.toast("Сотрудник удалён");
  }

  async function logout() {
    const ok = await st.confirm({
      title: "Выйти из аккаунта?",
      text: "Локальные данные и очередь на устройстве будут очищены.",
      okLabel: "Выйти",
      danger: true,
    });
    if (!ok) return;
    try {
      const state = await st.call<any>("logout");
      if (state && state.hasOwnProperty("snapshot")) st.applyState(state);
    } catch {
      st.toast("Не удалось выйти");
    }
  }
}

// маленькие иконки-глифы, чтобы не тащить лишние зависимости
function ClipboardIcon() {
  return (
    <svg
      width="21"
      height="21"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <rect x="5" y="4" width="14" height="17" rx="3" />
      <path d="M9 4.5h6v2.5H9z" fill="currentColor" stroke="none" />
      <path d="M9 11h6M9 15h4" />
    </svg>
  );
}
function RouteIcon() {
  return (
    <svg
      width="21"
      height="21"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <circle cx="6" cy="18" r="2.4" />
      <circle cx="18" cy="6" r="2.4" />
      <path
        d="M8.4 18H14a3.5 3.5 0 0 0 0-7h-4a3.5 3.5 0 0 1 0-7h5.6"
        strokeDasharray="2 3"
      />
    </svg>
  );
}
function CheckSquareIcon() {
  return (
    <svg
      width="21"
      height="21"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <rect x="4" y="4" width="16" height="16" rx="4" />
      <path d="M8 12.2l2.8 2.8L16 9.4" />
    </svg>
  );
}

// ==========================================================================
// Шторка карточки заказа
// ==========================================================================
function OrderSheet({
  order: o,
  onClose,
  onEdit,
  onUpdate,
  onDeliver,
  onMove,
  onAssign,
  onSend,
  onNotClient,
  onDial,
  canSeePhone,
  paymentOptions,
  isDispatcher,
  isCourierOwner,
  couriers,
  addresses,
  districts,
  calls,
  isDispatcherView,
}: {
  order: Order;
  onClose: () => void;
  onEdit: (o: Order) => void;
  onUpdate: (o: Order, patch: Partial<Order>, msg?: string) => Promise<void>;
  onDeliver: (o: Order) => Promise<void>;
  onMove: (o: Order, dir: -1 | 1) => Promise<void>;
  onAssign: (o: Order, cid: string) => Promise<void>;
  onSend: (o: Order) => Promise<void>;
  onNotClient: (o: Order, permanent: boolean) => Promise<void>;
  onDial: (phone: string) => Promise<void>;
  canSeePhone: boolean;
  paymentOptions: SelectOption[];
  isDispatcher: boolean;
  isCourierOwner: boolean;
  couriers: User[];
  addresses: any[];
  districts: any[];
  calls: CallItem[];
  isDispatcherView: boolean;
}) {
  const st = useStore();
  const me = st.me;
  const settings = (st.snap as Snapshot).settings || {};
  const [note, setNote] = useState<string | null>(null);
  const [payment, setPayment] = useState<string | null>(null);
  const [paymentDetails, setPaymentDetails] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [busy, setBusy] = useState("");
  const status = o.status || "new";
  const districtName = orderDistrict(o, addresses, districts);
  const tags = orderTags(o, settings);
  const courier = couriers.find((c) => c.id === o.courierId);
  const lastCall = isDispatcherView
    ? lastCallForOrder(o, addresses, calls)
    : null;
  const phone = String(o.phone || "");
  const quickChanged =
    note !== null || payment !== null || paymentDetails !== null;

  const saveQuick = async () => {
    if (saving) return;
    setSaving(true);
    try {
      await onUpdate(o, {
        ...(note !== null ? { note } : {}),
        ...(payment !== null ? { payment } : {}),
        ...(paymentDetails !== null ? { paymentDetails } : {}),
      } as Partial<Order>);
      st.toast("Сохранено");
      onClose();
    } finally {
      setSaving(false);
    }
  };

  const run = async (key: string, fn: () => Promise<void> | void) => {
    if (busy) return;
    setBusy(key);
    try {
      await fn();
    } finally {
      setBusy("");
    }
  };

  const courierOptions: SelectOption[] = [
    { value: "", label: "Не назначен" },
    ...couriers.map((c) => ({ value: c.id, label: c.name || "Курьер" })),
  ];
  if (o.courierId && !courierOptions.some((x) => x.value === o.courierId))
    courierOptions.push({
      value: o.courierId,
      label: courier?.name || "Курьер",
    });
  const canCourier =
    isCourierOwner &&
    !isDispatcher &&
    !["delivered"].includes(status) &&
    status !== "cancelled";

  return (
    <>
      <div className="m-sheet-head">
        <div className="grow">
          <div className="m-sheet-title">{o.addressText || "Без адреса"}</div>
          <div className="m-sheet-sub row gap6 wrap">
            <span className={`m-badge st-${statusKind(status)}`}>
              {statusLabel(status)}
            </span>
            <span>{o.deliveryDate ? fmtDateRu(o.deliveryDate) : "—"}</span>
            {courier && <span>· {courier.name}</span>}
            {districtName && <span>· {districtName}</span>}
          </div>
        </div>
        <button className="m-hbtn" onClick={onClose} aria-label="Закрыть">
          <X size={20} />
        </button>
      </div>
      <div className="m-sheet-body">
        <div className="m-order-hero">
          <div className="row gap6 wrap">
            <span className="chip accent strong">{o.bottles || 0} бут.</span>
            <span className="chip">
              {o.kind === "exchange"
                ? "Обмен"
                : o.kind === "pump"
                  ? "Только помпа"
                  : "Вода"}
            </span>
            <span className="chip">{paymentLabel(o.payment)}</span>
            {o.isOrg && <span className="chip">Организация</span>}
          </div>
          <div className="m-order-total">{money(o.priceTotal)}</div>
        </div>
        {tags.length > 0 && (
          <div className="m-tags mb8">
            {tags.map((t) => (
              <span key={t} className="m-tag">
                {t}
              </span>
            ))}
          </div>
        )}

        {!canSeePhone && (
          <div className="m-note">
            Телефон клиента скрыт настройками доступа. Доступные действия с
            заказом остаются ниже.
          </div>
        )}

        {canSeePhone && phone && (
          <div className="m-contact-card">
            <div className="grow">
              <div className="small dim">Телефон клиента</div>
              <div className="strong num">{phone}</div>
            </div>
            <button className="btn soft sm" onClick={() => void onDial(phone)}>
              <Phone size={15} /> Позвонить
            </button>
          </div>
        )}

        {lastCall && (
          <div className="m-lastcall">
            <Clock size={14} />
            <span>
              Последний звонок: {fmtDateTime(lastCall.incomingAt)} ·{" "}
              {lastCall.name || "без подписи"} ·{" "}
              {lastCall.type === "missed"
                ? lastCall.processed
                  ? "заказ принят"
                  : "пропущен"
                : lastCall.type === "answered"
                  ? "отвечен"
                  : lastCall.type}
              {lastCall.durationSec ? `, ${lastCall.durationSec} с` : ""}
            </span>
          </div>
        )}

        {isDispatcher && (
          <>
            <div className="m-form-section">
              <div className="m-fs-title">Распределение</div>
              <div className="m-grid2">
                <Field label="Курьер">
                  <Select
                    value={o.courierId || ""}
                    options={courierOptions}
                    onChange={(cid) =>
                      void run("assign", () => onAssign(o, cid))
                    }
                    disabled={!!busy}
                    ariaLabel="Курьер"
                  />
                </Field>
                <div className="field">
                  <span className="label">Действия</span>
                  <div className="row gap6 wrap">
                    {o.courierId && ["new", "assigned"].includes(status) && (
                      <button
                        className="btn primary sm grow"
                        disabled={!!busy}
                        onClick={() => void run("send", () => onSend(o))}
                      >
                        <Send size={14} /> Отправить
                      </button>
                    )}
                    {o.courierId &&
                      ["sent", "viewed", "received"].includes(status) && (
                        <button
                          className="btn outline sm grow"
                          disabled={!!busy}
                          onClick={() =>
                            void run("unsend", () =>
                              onUpdate(
                                o,
                                {
                                  status: "assigned",
                                  sentAt: 0,
                                  viewedAt: 0,
                                  receivedAt: 0,
                                },
                                "Отправка курьеру отменена",
                              ),
                            )
                          }
                        >
                          <Undo2 size={14} /> Отменить отправку
                        </button>
                      )}
                    {status !== "delivered" && status !== "cancelled" && (
                      <button
                        className="btn ok-soft sm grow"
                        disabled={!!busy}
                        onClick={() => void run("deliver", () => onDeliver(o))}
                      >
                        <Check size={15} /> Доставлено
                      </button>
                    )}
                  </div>
                </div>
              </div>
              <div className="row gap6 wrap mt8">
                <button className="btn outline sm" onClick={() => onEdit(o)}>
                  <Pencil size={14} /> Изменить заказ
                </button>
                {status === "delivered" && (
                  <button
                    className="btn outline sm"
                    disabled={!!busy}
                    onClick={() =>
                      void run("return", () =>
                        onUpdate(
                          o,
                          {
                            status: o.courierId ? "sent" : "new",
                            deliveredAt: 0,
                          },
                          "Возвращено в неотвезённые",
                        ),
                      )
                    }
                  >
                    Вернуть в работу
                  </button>
                )}
                {status !== "cancelled" && (
                  <button
                    className="btn ghost sm"
                    disabled={!!busy}
                    onClick={() =>
                      void run("cancel", () =>
                        onUpdate(o, { status: "cancelled" }, "Заказ отменён"),
                      )
                    }
                  >
                    Отменить
                  </button>
                )}
                <button
                  className="btn danger sm"
                  disabled={!!busy}
                  onClick={() =>
                    void run("delete", () =>
                      onUpdate(o, { deleted: true }, "Заказ удалён"),
                    )
                  }
                >
                  <Trash2 size={14} /> Удалить
                </button>
              </div>
            </div>
          </>
        )}

        {canCourier && (
          <div className="m-form-section">
            <div className="m-fs-title">Действия курьера</div>
            <div className="row gap6 wrap">
              {["sent"].includes(status) && (
                <button
                  className="btn primary sm"
                  disabled={!!busy}
                  onClick={() =>
                    void run("received", () =>
                      onUpdate(
                        o,
                        {
                          status: "received",
                          receivedAt: Date.now(),
                          viewedAt: Date.now(),
                        },
                        "Отмечено «Принял»",
                      ),
                    )
                  }
                >
                  Принял
                </button>
              )}
              {["sent", "received"].includes(status) && (
                <button
                  className="btn outline sm"
                  disabled={!!busy}
                  onClick={() =>
                    void run("viewed", () =>
                      onUpdate(
                        o,
                        { status: "viewed", viewedAt: Date.now() },
                        "Просмотрено",
                      ),
                    )
                  }
                >
                  Просмотрено
                </button>
              )}
              {status !== "delivered" && (
                <button
                  className="btn primary sm grow"
                  disabled={!!busy}
                  onClick={() => void run("deliver", () => onDeliver(o))}
                >
                  <Check size={15} /> Доставлено
                </button>
              )}
              {status === "delivered" && (
                <button
                  className="btn outline sm"
                  disabled={!!busy}
                  onClick={() =>
                    void run("return", () =>
                      onUpdate(
                        o,
                        {
                          status: o.courierId ? "sent" : "new",
                          deliveredAt: 0,
                        },
                        "Возвращено в работу",
                      ),
                    )
                  }
                >
                  <RefreshCw size={14} /> Вернуть в работу
                </button>
              )}
              {status !== "delivered" && (
                <div className="row gap6">
                  <button
                    className="btn outline sm"
                    onClick={() => void onMove(o, -1)}
                  >
                    <ArrowUp size={14} /> Выше
                  </button>
                  <button
                    className="btn outline sm"
                    onClick={() => void onMove(o, 1)}
                  >
                    <ArrowDown size={14} /> Ниже
                  </button>
                </div>
              )}
            </div>
          </div>
        )}

        {(isDispatcher || canCourier) && (
          <div className="m-form-section">
            <div className="m-fs-title">Оплата и примечание</div>
            <div className="m-grid2">
              <Field label="Оплата">
                <Select
                  value={payment ?? o.payment ?? "cash"}
                  options={paymentOptions}
                  onChange={setPayment}
                  ariaLabel="Оплата"
                />
              </Field>
              <Field label="Детали оплаты">
                <input
                  className="input sm"
                  value={paymentDetails ?? o.paymentDetails ?? ""}
                  onChange={(e) => setPaymentDetails(e.target.value)}
                  placeholder="Например, сдача с 5000"
                />
              </Field>
            </div>
            <Field label="Примечание">
              <textarea
                className="textarea"
                rows={2}
                value={note ?? o.note ?? ""}
                onChange={(e) => setNote(e.target.value)}
                placeholder="Подъезд, домофон, пожелания"
              />
            </Field>
            {quickChanged && (
              <div className="row gap6">
                <button
                  className="btn primary sm"
                  onClick={() => void saveQuick()}
                  disabled={saving}
                >
                  {saving ? <WaitDots /> : <Check size={15} />} Сохранить
                </button>
                <button
                  className="btn ghost sm"
                  onClick={() => {
                    setNote(null);
                    setPayment(null);
                    setPaymentDetails(null);
                  }}
                >
                  Отменить
                </button>
              </div>
            )}
          </div>
        )}

        {isDispatcher && canSeePhone && phone && (
          <div className="m-contact-card warn">
            <div className="grow">
              <div className="strong small">Контакт — не клиент</div>
              <div className="hint">
                «Навсегда» — удалить заказ и добавить номер в список не
                клиентов; «разово» — просто удалить заказ.
              </div>
              <div className="row gap6 wrap mt8">
                <button
                  className="btn sm outline"
                  onClick={() => void onNotClient(o, false)}
                >
                  Удалить: разово
                </button>
                <button
                  className="btn sm danger"
                  onClick={() => void onNotClient(o, true)}
                >
                  Удалить: навсегда
                </button>
              </div>
            </div>
          </div>
        )}

        {Array.isArray(o.history) && o.history.length > 0 && (
          <div className="m-form-section">
            <div className="m-fs-title">История изменений</div>
            <div className="m-history">
              {o.history
                .slice()
                .reverse()
                .map((h, i) => (
                  <div className="m-hist-item" key={i}>
                    <div>
                      <span className="strong">
                        {h.authorName || "Система"}
                      </span>{" "}
                      <span className="dim">· {fmtHistoryTime(h.at)}</span>
                    </div>
                    <div>{formatHistoryChanges(h.changes) || "изменение"}</div>
                  </div>
                ))}
            </div>
          </div>
        )}
        <div className="m-order-foot small dim">
          Создан {fmtDateTime(o.createdAt)}
          {o.sentAt ? ` · отправлен ${fmtDateTime(o.sentAt)}` : ""}
          {o.deliveredAt ? ` · доставлен ${fmtDateTime(o.deliveredAt)}` : ""}
        </div>
      </div>
    </>
  );
}

// ==========================================================================
// Шторка «Лимит показа заказов»
// ==========================================================================
function LimitSheet({
  onClose,
  couriers,
  limits,
}: {
  onClose: () => void;
  couriers: User[];
  limits: Record<string, number>;
}) {
  const st = useStore();
  const [values, setValues] = useState<Record<string, string>>(() => {
    const out: Record<string, string> = {};
    for (const c of couriers)
      out[c.id] = limits[c.id] ? String(limits[c.id]) : "";
    return out;
  });
  const [savingId, setSavingId] = useState("");
  const save = async (c: User, raw: string) => {
    if (savingId) return;
    const n = Number(raw.replace(",", "."));
    const val = Number.isFinite(n) && n > 0 ? Math.round(n) : 0;
    const next = { ...limits };
    if (val > 0) next[c.id] = val;
    else delete next[c.id];
    setSavingId(c.id);
    try {
      const state = await st.mutate("setting", {
        key: "send_batch_size",
        value: Object.keys(next).length ? JSON.stringify(next) : "",
        updatedAt: Date.now(),
      });
      if (state?.lastError) {
        st.toast(state.lastError);
        return;
      }
      st.toast(
        val > 0
          ? `${c.name || "Курьер"}: по ${val} заказов`
          : `${c.name || "Курьер"}: видит все отправленные`,
      );
    } finally {
      setSavingId("");
    }
  };
  return (
    <>
      <div className="m-sheet-head">
        <div className="grow">
          <div className="m-sheet-title">Лимит показа заказов</div>
          <div className="m-sheet-sub">
            Сколько отправленных заказов видит курьер в приложении
          </div>
        </div>
        <button className="m-hbtn" onClick={onClose} aria-label="Закрыть">
          <X size={19} />
        </button>
      </div>
      <div className="m-sheet-body">
        <p className="m-lead">
          Пусто или 0 — курьер видит все отправленные заказы. Если указать
          число, заказы показываются партиями: следующая партия открывается,
          когда в видимой части остаётся не больше одного неотвезённого.
        </p>
        <div className="col gap10">
          {couriers.length === 0 && <Empty title="Курьеров нет" />}
          {couriers.map((c) => (
            <div className="m-limit-row" key={c.id}>
              <span className="avatar sm">
                {(c.name || "К").slice(0, 1).toUpperCase()}
              </span>
              <span className="grow strong">{c.name || "Курьер"}</span>
              <input
                className="input sm"
                style={{ width: 84 }}
                type="number"
                min={0}
                placeholder="все"
                value={values[c.id] ?? ""}
                onChange={(e) =>
                  setValues({ ...values, [c.id]: e.target.value })
                }
              />
              <button
                className="btn primary sm"
                onClick={() => void save(c, values[c.id] ?? "")}
                disabled={savingId === c.id}
              >
                {savingId === c.id ? <WaitDots /> : "ОК"}
              </button>
            </div>
          ))}
        </div>
      </div>
    </>
  );
}

// ==========================================================================
// Шторка «Трата»
// ==========================================================================
function ExpenseSheet({
  onClose,
  date,
  userId,
}: {
  onClose: () => void;
  date: string;
  userId: string;
}) {
  const st = useStore();
  const [amount, setAmount] = useState("");
  const [purpose, setPurpose] = useState("");
  const [busy, setBusy] = useState(false);
  const save = async () => {
    const n = Number(amount.replace(",", "."));
    if (!Number.isFinite(n) || n <= 0) {
      st.toast("Укажите сумму траты");
      return;
    }
    setBusy(true);
    try {
      const now = Date.now();
      const state = await st.mutate("expense", {
        id: uid("e"),
        userId,
        amount: n,
        purpose: purpose.trim(),
        date,
        createdAt: now,
        updatedAt: now,
        deleted: false,
      });
      if (state?.lastError) {
        st.toast(state.lastError);
        return;
      }
      st.toast("Трата добавлена");
      onClose();
    } finally {
      setBusy(false);
    }
  };
  return (
    <>
      <div className="m-sheet-head">
        <div className="grow">
          <div className="m-sheet-title">Новая трата</div>
          <div className="m-sheet-sub">{fmtDateRu(date)}</div>
        </div>
        <button className="m-hbtn" onClick={onClose} aria-label="Закрыть">
          <X size={19} />
        </button>
      </div>
      <div className="m-sheet-body">
        <div className="col gap12">
          <Field label="Сумма, ₽">
            <input
              className="input"
              type="number"
              inputMode="decimal"
              min={0}
              value={amount}
              onChange={(e) => setAmount(e.target.value)}
              placeholder="Например, 500"
              autoFocus
            />
          </Field>
          <Field label="На что потрачено">
            <input
              className="input"
              value={purpose}
              onChange={(e) => setPurpose(e.target.value)}
              placeholder="Мойка, ремонт, бензин…"
            />
          </Field>
          <button
            className="btn primary lg block"
            onClick={() => void save()}
            disabled={busy}
          >
            {busy ? <WaitDots /> : <Check size={17} />} Сохранить трату
          </button>
        </div>
      </div>
    </>
  );
}

// ==========================================================================
// Шторка сотрудника (админ)
// ==========================================================================
function StaffFormSheet({
  user,
  onClose,
  couriers,
  users,
  isAdmin,
  passwords,
  reloadPasswords,
}: {
  user?: User;
  onClose: () => void;
  couriers: User[];
  users: User[];
  isAdmin: boolean;
  passwords?: Record<string, string>;
  reloadPasswords?: () => Promise<void>;
}) {
  const st = useStore();
  const me = st.me;
  const [name, setName] = useState(user?.name || "");
  const [login, setLogin] = useState(user?.login || "");
  const [password, setPassword] = useState(() =>
    user ? "" : generatePassword(),
  );
  const [roles, setRoles] = useState<Record<string, boolean>>({
    admin: (user?.roles || []).includes("admin"),
    dispatcher: (user?.roles || []).includes("dispatcher"),
    courier: (user?.roles || []).includes("courier"),
    helper: (user?.roles || []).includes("helper"),
  });
  const [rate, setRate] = useState(
    user?.ratePerBottle ? String(user.ratePerBottle) : "",
  );
  const [showPhone, setShowPhone] = useState(
    user?.permissions?.show_phone !== false,
  );
  const [showKanban, setShowKanban] = useState(
    user?.permissions?.kanban !== false,
  );
  const [courierId, setCourierId] = useState(user?.courierId || "");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const effectiveLogin = user
    ? login.trim().toLowerCase()
    : makeUniqueLogin(
        name,
        users.map((u) => u.login || ""),
      );

  const save = async () => {
    if (busy) return;
    setError("");
    const roleList = (
      ["dispatcher", "courier", "helper", "admin"] as Role[]
    ).filter((r) => roles[r]);
    if (!name.trim()) {
      setError("Укажите имя");
      return;
    }
    if (isAdmin) {
      if (!user && password.length < 4) {
        setError("Пароль не короче 4 символов");
        return;
      }
      if (!roleList.length) {
        setError("Выберите хотя бы одну роль");
        return;
      }
    }
    setBusy(true);
    try {
      const r = Number(rate.replace(",", "."));
      let state: any;
      if (!user) {
        state = await st.mutate("user_create", {
          name: name.trim(),
          login: effectiveLogin,
          password,
          roles: roleList,
          ratePerBottle: Number.isFinite(r) ? r : 0,
          permissions: { show_phone: showPhone, kanban: showKanban },
          courierId: roles.helper ? courierId : "",
        });
      } else if (!isAdmin) {
        state = await st.mutate("user", {
          id: user.id,
          ratePerBottle: Number.isFinite(r) ? r : 0,
          updatedAt: Date.now(),
        });
      } else {
        const data: Record<string, any> = {
          id: user.id,
          name: name.trim(),
          login: effectiveLogin,
          roles: roleList,
          ratePerBottle: Number.isFinite(r) ? r : 0,
          permissions: {
            ...(user.permissions || {}),
            show_phone: showPhone,
            kanban: showKanban,
          },
          courierId: roles.helper ? courierId : "",
          updatedAt: Date.now(),
        };
        if (password) data.password = password;
        state = await st.mutate("user", data);
      }
      if (state?.lastError) {
        setError(state.lastError);
        return;
      }
      st.toast(
        user
          ? "Сотрудник сохранён"
          : `Сотрудник создан. Вход: ${name.trim()}, пароль: ${password}`,
      );
      if (reloadPasswords) await reloadPasswords();
      onClose();
    } catch (e: any) {
      setError(String(e?.message || e || "Не удалось сохранить"));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <div className="m-sheet-head">
        <div className="grow">
          <div className="m-sheet-title">
            {user ? "Сотрудник" : "Новый сотрудник"}
          </div>
          <div className="m-sheet-sub">
            {user ? user.name : "Логин и пароль для входа, роли и права"}
          </div>
        </div>
        <button className="m-hbtn" onClick={onClose} aria-label="Закрыть">
          <X size={19} />
        </button>
      </div>
      <div className="m-sheet-body">
        <div className="col gap12">
          {!isAdmin && (
            <div className="m-note">
              Диспетчер может изменить только ставку за бутыль.
            </div>
          )}
          <div className="m-grid2">
            <Field
              label="Имя"
              hint={
                isAdmin
                  ? `Сотрудник входит по имени «${name.trim() || "…"}» и паролю`
                  : undefined
              }
            >
              <input
                className="input"
                value={name}
                disabled={!isAdmin}
                onChange={(e) => setName(e.target.value)}
                placeholder="Имя и фамилия"
              />
            </Field>
            <Field label="Ставка за бутыль, ₽">
              <input
                className="input"
                type="number"
                min={0}
                value={rate}
                onChange={(e) => setRate(e.target.value)}
                placeholder="Например, 40"
              />
            </Field>
            {isAdmin && (
              <Field
                label={user ? "Новый пароль" : "Пароль"}
                hint={
                  user
                    ? `Текущий: ${passwords?.[user.id] || "не загружен"} · пусто — без изменений`
                    : "Сгенерирован автоматически, сохранится в карточке"
                }
              >
                <div className="row gap6">
                  <input
                    className="input"
                    style={{ flex: 1 }}
                    type="text"
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    autoComplete="off"
                  />
                  <button
                    type="button"
                    className="btn sm outline"
                    onClick={() => setPassword(generatePassword())}
                  >
                    Сгенерировать
                  </button>
                </div>
              </Field>
            )}
          </div>
          {isAdmin && (
            <>
              <div className="field">
                <span className="label">Роли</span>
                <div className="row gap12 wrap">
                  {(["dispatcher", "courier", "helper", "admin"] as Role[]).map(
                    (r) => (
                      <label key={r} className="check">
                        <input
                          type="checkbox"
                          checked={!!roles[r]}
                          disabled={
                            (user?.id === me?.id || user?.id === "u-admin") &&
                            r === "admin"
                          }
                          onChange={(e) =>
                            setRoles({ ...roles, [r]: e.target.checked })
                          }
                        />
                        {ROLE_LABELS[r]}
                      </label>
                    ),
                  )}
                </div>
              </div>
              <label className="check">
                <input
                  type="checkbox"
                  checked={showPhone}
                  onChange={(e) => setShowPhone(e.target.checked)}
                />
                Видит телефон клиента
              </label>
              <label className="check">
                <input
                  type="checkbox"
                  checked={showKanban}
                  onChange={(e) => setShowKanban(e.target.checked)}
                />
                Показывать столбик в канбане
              </label>
              {roles.helper && (
                <Field label="Привязать помощника к курьеру">
                  <Select
                    value={courierId}
                    options={[
                      { value: "", label: "— не выбран —" },
                      ...couriers
                        .filter((c) => c.id !== user?.id)
                        .map((c) => ({
                          value: c.id,
                          label: c.name || "Курьер",
                        })),
                    ]}
                    onChange={setCourierId}
                  />
                </Field>
              )}
            </>
          )}
          {error && <div className="m-error">{error}</div>}
          <button
            className="btn primary lg block"
            onClick={() => void save()}
            disabled={busy}
          >
            {busy ? <WaitDots /> : <Check size={17} />}{" "}
            {user ? "Сохранить" : "Создать сотрудника"}
          </button>
        </div>
      </div>
    </>
  );
}

// ==========================================================================
// Редактор ключа Geoapify
// ==========================================================================
function GeoKeyEditor() {
  const st = useStore();
  const settings = (st.snap as Snapshot).settings || {};
  const [value, setValue] = useState(settings.geoapify_key || "");
  const [saved, setSaved] = useState(settings.geoapify_key || "");
  useEffect(() => {
    if (!value && settings.geoapify_key) {
      setValue(settings.geoapify_key);
      setSaved(settings.geoapify_key);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settings.geoapify_key]);
  const save = async () => {
    const state = await st.mutate("setting", {
      key: "geoapify_key",
      value: value.trim(),
      updatedAt: Date.now(),
    });
    if (state?.lastError) st.toast(state.lastError);
    else {
      setSaved(value.trim());
      st.toast("Ключ сохранён");
    }
  };
  return (
    <div className="col gap8 mt8">
      <input
        className="input"
        value={value}
        onChange={(e) => setValue(e.target.value)}
        placeholder="API-ключ"
        autoComplete="off"
      />
      <button
        className="btn primary sm"
        onClick={() => void save()}
        disabled={value.trim() === saved && !!saved}
      >
        Сохранить ключ
      </button>
    </div>
  );
}

// ==========================================================================
// Настройка времени передачи пропущенных звонков всем диспетчерам
// ==========================================================================
function MissedCallbackEditor() {
  const st = useStore();
  const settings = (st.snap as Snapshot).settings || {};
  const current = settings.missed_callback_min || "10";
  const [value, setValue] = useState(current);
  const [saved, setSaved] = useState(current);
  useEffect(() => {
    setValue(settings.missed_callback_min || "10");
    setSaved(settings.missed_callback_min || "10");
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settings.missed_callback_min]);
  const save = async () => {
    const n = Math.max(
      0,
      Math.min(2880, Math.round(Number(value.replace(",", ".")) || 0)),
    );
    const state = await st.mutate("setting", {
      key: "missed_callback_min",
      value: String(n),
      updatedAt: Date.now(),
    });
    if (state?.lastError) st.toast(state.lastError);
    else {
      setValue(String(n));
      setSaved(String(n));
      st.toast("Время сохранено");
    }
  };
  return (
    <div className="col gap8 mt8">
      <Field label="Передавать другим диспетчерам через, мин">
        <input
          className="input"
          type="number"
          min={0}
          max={2880}
          value={value}
          onChange={(e) => setValue(e.target.value)}
        />
      </Field>
      <button
        className="btn primary sm"
        onClick={() => void save()}
        disabled={value.trim() === saved}
      >
        Сохранить время
      </button>
    </div>
  );
}
