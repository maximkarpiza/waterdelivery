import React, {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  ArrowRight,
  CalendarDays,
  Check,
  ChevronRight,
  CirclePlus,
  ClipboardList,
  Eye,
  GripVertical,
  MapPin,
  MoreHorizontal,
  Phone,
  Plus,
  RefreshCw,
  Route,
  Search,
  Send,
  Settings2,
  Trash2,
  Truck,
  Undo2,
  X,
} from "lucide-react";
import type { Mutation, Order, Snapshot, User } from "../api";
import {
  addDays,
  depositRate,
  fmtDateRu,
  fmtDateYearShort,
  fmtShort,
  fmtTime,
  holidaysList,
  money,
  normAddr,
  orderDistrict,
  orderTags,
  ordersWord,
  paymentLabel,
  statusLabel,
  stopsWord,
  todayStr,
  weekdayLabel,
  workday,
} from "../logic";
import { DateRangeCalendar } from "./DateRangeCalendar";
import { useStore } from "../store";
import {
  Alert,
  Empty,
  Field,
  Modal,
  PopupMenu,
  Select,
  StatusBadge,
  WaitDots,
  type MenuItem,
  type SelectOption,
} from "../ui";
import { OrderForm, buildInitialOrder } from "../OrderForm";
import { OrderModal } from "../OrderModal";

type ModalState =
  | { type: "order"; orderId: string }
  | { type: "new"; initial: Order; mode: "new" | "edit" }
  | null;

interface DragState {
  ids: string[];
  fromCol: string;
  overCol: string | null;
  beforeId: string | null;
}

interface CtxMenuState {
  x: number;
  y: number;
  orderId: string;
  col: string;
}

export function OrdersBoard() {
  const st = useStore();
  const snap = st.snap as Snapshot;
  const settings = snap.settings || {};
  const holidays = useMemo(() => holidaysList(settings), [settings]);
  const users = useMemo(
    () => (snap.users || []).filter((u) => !u.deleted),
    [snap.users],
  );
  const addresses = useMemo(
    () => (snap.addresses || []).filter((a) => !a.deleted),
    [snap.addresses],
  );
  const districts = useMemo(
    () => (snap.districts || []).filter((d) => !d.deleted),
    [snap.districts],
  );
  const allOrders = useMemo(
    () => (snap.orders || []).filter((o) => !o.deleted),
    [snap.orders],
  );
  const couriers = useMemo(
    () =>
      users.filter(
        (u) => (u.roles || []).includes("courier") && u.status === "approved",
      ),
    [users],
  );
  const boardCouriers = useMemo(
    () => couriers.filter((c) => c.permissions?.kanban !== false),
    [couriers],
  );
  const today = todayStr();
  const todayWorkday = useMemo(
    () => workday(today, holidays),
    [today, holidays],
  );

  const [activeDate, setActiveDate] = useState<string>(() =>
    workday(today, holidays),
  );
  const [customDates, setCustomDates] = useState<string[]>(() => {
    try {
      const raw = JSON.parse(
        localStorage.getItem("wd-order-custom-dates") || "[]",
      );
      return Array.isArray(raw)
        ? raw.filter(
            (x) => typeof x === "string" && /^\d{4}-\d{2}-\d{2}$/.test(x),
          )
        : [];
    } catch {
      return [];
    }
  });
  useEffect(() => {
    try {
      localStorage.setItem(
        "wd-order-custom-dates",
        JSON.stringify(customDates),
      );
    } catch {
      /* ignore */
    }
  }, [customDates]);
  const [stripWidth, setStripWidth] = useState(1200);
  const stripRef = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    const el = stripRef.current;
    if (!el) return;
    const apply = (w: number) => {
      if (w > 0) setStripWidth(w);
    };
    apply(el.clientWidth);
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver((entries) => {
      apply(entries[0]?.contentRect.width || 0);
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const [calOpen, setCalOpen] = useState(false);
  useEffect(() => {
    if (!calOpen) return;
    const onDown = (e: MouseEvent) => {
      if (!(e.target as HTMLElement | null)?.closest(".daystrip-wrap")) {
        setCalOpen(false);
      }
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [calOpen]);
  const [search, setSearch] = useState("");
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const lastSelectedRef = useRef<string | null>(null);
  const [modal, setModal] = useState<ModalState>(null);
  const [ctx, setCtx] = useState<CtxMenuState | null>(null);
  const [transferCard, setTransferCard] = useState<{
    x: number;
    y: number;
    orderId: string;
  } | null>(null);
  const [drag, setDrag] = useState<DragState | null>(null);
  const [autoRouteOpen, setAutoRouteOpen] = useState(false);
  const [districtPickOpen, setDistrictPickOpen] = useState(false);
  const [batchLimitFor, setBatchLimitFor] = useState<string | null>(null);
  const [batchLimitValue, setBatchLimitValue] = useState<string>("");
  const boardRef = useRef<HTMLDivElement | null>(null);

  const stripDates = useMemo(() => {
    const custom = Array.from(
      new Set(customDates.map((d) => workday(d, holidays))),
    ).sort();
    const seen = new Set<string>(custom);
    const dates: string[] = [...custom];
    const MIN_CHIP = 82;
    const GAP = 6;
    const PICK_W = 50;
    const fit = Math.max(
      2,
      Math.floor((stripWidth - PICK_W + GAP) / (MIN_CHIP + GAP)),
    );
    const needBase = Math.max(1, fit - dates.length);
    let added = 0;
    for (let i = 0; i < 800 && added < needBase; i++) {
      const wd = workday(addDays(todayWorkday, i), holidays);
      if (seen.has(wd)) continue;
      seen.add(wd);
      dates.push(wd);
      added++;
    }
    return dates;
  }, [customDates, holidays, stripWidth, todayWorkday]);

  const selectDate = (d: string) => {
    const wd = workday(d, holidays);
    setActiveDate(wd);
    setSelected(new Set());
  };

  const removeCustomDate = (d: string) => {
    if (d >= today) return; // текущую и будущие даты закрыть нельзя
    setCustomDates((prev) => prev.filter((x) => x !== d));
    if (activeDate === d) setActiveDate(todayWorkday);
    setSelected(new Set());
  };

  const applyDateRange = (dates: string[], first: string) => {
    setCustomDates((prev) => Array.from(new Set([...prev, ...dates])).sort());
    if (first) {
      setActiveDate(workday(first, holidays));
      setSelected(new Set());
    }
    setCalOpen(false);
  };

  const dayOrders = useMemo(
    () =>
      allOrders.filter(
        (o) => o.deliveryDate === activeDate && o.status !== "cancelled",
      ),
    [allOrders, activeDate],
  );

  const matchesBoard = useCallback(
    (o: Order) => {
      const q = normAddr(search);
      if (!q) return true;
      return [o.addressText, o.phone, o.district, o.note]
        .map(normAddr)
        .join(" ")
        .includes(q);
    },
    [search],
  );

  const sortBySeq = (a: Order, b: Order) =>
    (a.routeSeq || 9999) - (b.routeSeq || 9999) ||
    (a.createdAt || 0) - (b.createdAt || 0);

  const poolOrders = useMemo(
    () =>
      dayOrders
        .filter(
          (o) =>
            !o.courierId &&
            ["new", "assigned", "delivered"].includes(o.status || "new") &&
            matchesBoard(o),
        )
        .slice()
        .sort((a, b) => {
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
    [dayOrders, matchesBoard],
  );

  const colOrders = useCallback(
    (colId: string): Order[] => {
      if (colId === "new") return poolOrders;
      return dayOrders
        .filter((o) => o.courierId === colId && matchesBoard(o))
        .slice()
        .sort(sortBySeq);
    },
    [dayOrders, poolOrders, matchesBoard],
  );

  const shownCouriers = useMemo(
    () => boardCouriers.filter((c) => !!drag || colOrders(c.id).length > 0),
    [boardCouriers, drag, colOrders],
  );

  // порядок выбранных заказов (для shift-диапазона в колонке)
  const orderById = useMemo(() => {
    const m = new Map<string, Order>();
    for (const o of allOrders) m.set(o.id, o);
    return m;
  }, [allOrders]);

  const colIndexOfOrder = (o: Order): string =>
    o.courierId ? o.courierId : "new";

  const stats = (list: Order[]) => {
    let bottles = 0;
    let sum = 0;
    let delivered = 0;
    for (const o of list) {
      bottles += Number(o.bottles) || 0;
      sum += Number(o.priceTotal) || 0;
      if (o.status === "delivered") delivered++;
    }
    return { count: list.length, bottles, sum, delivered };
  };

  // ---------- мутации ----------
  const batchPatch = useCallback(
    async (orders: Order[], patch: (o: Order, i: number) => Partial<Order>) => {
      if (!orders.length) return;
      const base = Date.now();
      const items: Mutation[] = orders.map((o, i) => ({
        entity: "order",
        data: { ...o, ...patch(o, i), updatedAt: base + i },
      }));
      await st.mutateBatch(items);
    },
    [st],
  );

  const maxSeqFor = (courierId: string, date: string): number =>
    allOrders
      .filter(
        (x) =>
          (x.courierId || "") === (courierId || "") && x.deliveryDate === date,
      )
      .reduce((m, x) => Math.max(m, Number(x.routeSeq) || 0), 0);

  const assignOrders = useCallback(
    async (
      orders: Order[],
      courierId: string,
      opts?: { toast?: boolean; seqStart?: number },
    ) => {
      if (!orders.length) return;
      let seq =
        opts?.seqStart ??
        maxSeqFor(courierId, orders[0].deliveryDate || activeDate);
      const now = Date.now();
      const items: Mutation[] = orders.map((o, i) => {
        const data: Record<string, any> = { ...o, updatedAt: now + i };
        if (!courierId) {
          data.courierId = "";
          data.status = "new";
          data.routeSeq = 0;
        } else {
          data.courierId = courierId;
          if ((o.status || "new") === "new" || !o.courierId)
            data.status = "assigned";
          data.routeSeq = ++seq;
        }
        return { entity: "order", data };
      });
      await st.mutateBatch(items);
      if (opts?.toast !== false) {
        const name = couriers.find((c) => c.id === courierId)?.name;
        st.toast(
          courierId
            ? `Передано: ${name || "курьер"} (${orders.length})`
            : "Перенесено в новые заказы",
        );
      }
    },
    [activeDate, allOrders, couriers, st],
  );

  const sendOrders = useCallback(
    async (orders: Order[]) => {
      const out = orders.filter((o) => o.courierId && o.status === "assigned");
      if (!out.length) {
        st.toast("Нет назначенных заказов для отправки");
        return;
      }
      const now = Date.now();
      const items: Mutation[] = out.map((o, i) => ({
        entity: "order",
        data: { ...o, status: "sent", sentAt: now + i, updatedAt: now + i },
      }));
      await st.mutateBatch(items);
      st.toast(`Отправлено курьеру: ${out.length}`);
    },
    [st],
  );

  const unsendOrders = useCallback(
    async (orders: Order[]) => {
      const out = orders.filter(
        (o) =>
          o.courierId &&
          ["sent", "viewed", "received"].includes(o.status || ""),
      );
      if (!out.length) {
        st.toast("Нет отправленных заказов для отмены");
        return;
      }
      const now = Date.now();
      const items: Mutation[] = out.map((o, i) => ({
        entity: "order",
        data: {
          ...o,
          status: "assigned",
          sentAt: 0,
          viewedAt: 0,
          receivedAt: 0,
          updatedAt: now + i,
        },
      }));
      await st.mutateBatch(items);
      st.toast(`Отправка курьеру отменена: ${out.length}`);
    },
    [st],
  );

  const markDelivered = useCallback(
    async (orders: Order[]) => {
      const now = Date.now();
      await batchPatch(orders, (o, i) => ({
        status: "delivered",
        deliveredAt: o.deliveredAt || now + i,
        receivedAt: o.receivedAt || now + i,
        viewedAt: o.viewedAt || now + i,
      }));
      st.toast(`Отмечено доставленными: ${orders.length}`);
    },
    [batchPatch, st],
  );

  const returnToWork = useCallback(
    async (orders: Order[]) => {
      await batchPatch(orders, (o) => ({
        status: o.courierId ? "sent" : "new",
        deliveredAt: 0,
      }));
      st.toast(`Возвращено в неотвезённые: ${orders.length}`);
    },
    [batchPatch, st],
  );

  const cancelOrders = useCallback(
    async (orders: Order[]) => {
      await batchPatch(orders, () => ({ status: "cancelled" }));
      st.toast(`Отменено: ${orders.length}`);
    },
    [batchPatch, st],
  );

  const deleteOrders = useCallback(
    async (orders: Order[]) => {
      const ok = await st.confirm({
        title: `Удалить ${orders.length} ${ordersWord(orders.length)}?`,
        text: "Заказы будут помечены удалёнными и исчезнут у всех. Восстановить можно только вручную.",
        okLabel: "Удалить",
        danger: true,
      });
      if (!ok) return;
      await batchPatch(orders, () => ({ deleted: true }));
      setSelected(new Set());
      st.toast(`Удалено: ${orders.length}`);
    },
    [batchPatch, st],
  );

  const moveDay = useCallback(
    async (orders: Order[], date: string) => {
      const d = workday(date, holidays);
      await batchPatch(orders, (_, i) => ({
        deliveryDate: d,
        updatedAt: Date.now() + i,
      }));
      st.toast(
        `${orders.length} ${ordersWord(orders.length)} — на ${fmtDateRu(d)}`,
      );
    },
    [batchPatch, holidays, st],
  );

  const sortByDistricts = useCallback(
    (list: Order[]) => {
      return list.slice().sort((a, b) => {
        const da = orderDistrict(a, addresses, districts).trim().toLowerCase();
        const db = orderDistrict(b, addresses, districts).trim().toLowerCase();
        if (da && !db) return -1;
        if (!da && db) return 1;
        const d = da.localeCompare(db, "ru");
        return d !== 0
          ? d
          : String(a.addressText || "").localeCompare(
              String(b.addressText || ""),
              "ru",
            );
      });
    },
    [addresses, districts],
  );

  const sortColumnByDistrict = useCallback(
    async (colId: string) => {
      const list = sortByDistricts(
        colId === "new" ? poolOrders : colOrders(colId),
      );
      if (!list.length) {
        st.toast("Нет заказов для сортировки");
        return;
      }
      await batchPatch(list, (_, i) => ({ routeSeq: i + 1 }));
      st.toast("Столбик упорядочен по районам");
    },
    [batchPatch, colOrders, poolOrders, sortByDistricts, st],
  );

  const sortAllByDistrict = useCallback(async () => {
    const base = Date.now();
    const items: Mutation[] = [];
    let tick = 0;
    for (const c of boardCouriers) {
      const list = sortByDistricts(colOrders(c.id));
      for (const o of list) {
        items.push({
          entity: "order",
          data: { ...o, routeSeq: items.length + 1, updatedAt: base + tick++ },
        });
      }
    }
    const pool = sortByDistricts(poolOrders);
    for (const o of pool) {
      items.push({
        entity: "order",
        data: { ...o, routeSeq: items.length + 1, updatedAt: base + tick++ },
      });
    }
    if (!items.length) {
      st.toast("Нет заказов для сортировки");
      return;
    }
    await st.mutateBatch(items);
    st.toast("Столбики упорядочены по районам");
  }, [boardCouriers, colOrders, poolOrders, sortByDistricts, st]);

  // ---------- выбор ----------
  const toggleSelect = (o: Order, e: React.MouseEvent | React.ChangeEvent) => {
    const shift = "shiftKey" in e && e.shiftKey;
    const additive = "ctrlKey" in e ? e.ctrlKey || e.metaKey : false;
    const next = new Set(selected);
    if (shift && lastSelectedRef.current) {
      const last = orderById.get(lastSelectedRef.current);
      if (last && colIndexOfOrder(last) === colIndexOfOrder(o)) {
        const list = colOrders(colIndexOfOrder(o));
        const a = list.findIndex((x) => x.id === last.id);
        const b = list.findIndex((x) => x.id === o.id);
        if (a >= 0 && b >= 0) {
          for (let i = Math.min(a, b); i <= Math.max(a, b); i++)
            next.add(list[i].id);
          setSelected(next);
          return;
        }
      }
    }
    if (additive || next.size > 0) {
      if (next.has(o.id)) next.delete(o.id);
      else next.add(o.id);
      lastSelectedRef.current = o.id;
      setSelected(next);
      return;
    }
    setModal({ type: "order", orderId: o.id });
  };

  const checkSelect = (o: Order) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(o.id)) next.delete(o.id);
      else next.add(o.id);
      lastSelectedRef.current = o.id;
      return next;
    });
  };

  const openTransfer = (e: React.MouseEvent, o: Order) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    setTransferCard({ x: r.left, y: r.bottom + 4, orderId: o.id });
  };

  const selectedOrders = useMemo(
    () => allOrders.filter((o) => selected.has(o.id)),
    [allOrders, selected],
  );

  const openNew = (initial?: Partial<Order>) => {
    setModal({
      type: "new",
      initial: buildInitialOrder(activeDate, initial),
      mode: "new",
    });
  };
  const openNewRef = useRef(openNew);
  openNewRef.current = openNew;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "F8") return;
      if (e.ctrlKey || e.altKey || e.shiftKey || e.metaKey) return;
      e.preventDefault();
      if (document.querySelector(".modal, .m-sheet-bg")) return;
      openNewRef.current();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const openEdit = (o: Order) => {
    setModal({ type: "new", initial: { ...o }, mode: "edit" });
  };

  // ---------- drag&drop ----------
  const startDrag = (e: React.DragEvent, o: Order, col: string) => {
    let ids: string[];
    if (selected.has(o.id) && selected.size > 1) {
      ids = selectedOrders.map((x) => x.id);
    } else {
      ids = [o.id];
      setSelected(new Set());
    }
    e.dataTransfer.effectAllowed = "move";
    e.dataTransfer.setData("text/plain", ids.join(","));
    setDrag({ ids, fromCol: col, overCol: null, beforeId: null });
  };

  const onColDragOver = (e: React.DragEvent, colId: string) => {
    if (!drag) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "move";
    // автопрокрутка канбана у краёв
    const el = boardRef.current;
    if (el) {
      const r = el.getBoundingClientRect();
      if (e.clientX < r.left + 70) el.scrollLeft -= 18;
      else if (e.clientX > r.right - 70) el.scrollLeft += 18;
    }
    const target = (e.target as HTMLElement).closest(
      "[data-order-id]",
    ) as HTMLElement | null;
    let beforeId: string | null = null;
    if (target) {
      const rect = target.getBoundingClientRect();
      beforeId =
        e.clientY < rect.top + rect.height / 2
          ? target.dataset.orderId || null
          : (target.nextElementSibling as HTMLElement | null)?.dataset
              ?.orderId || null;
    }
    if (drag.overCol !== colId || drag.beforeId !== beforeId) {
      setDrag((d) => (d ? { ...d, overCol: colId, beforeId } : d));
    }
  };

  const onColDrop = async (e: React.DragEvent, colId: string) => {
    e.preventDefault();
    if (!drag) return;
    const ids = drag.ids;
    const beforeId = drag.beforeId;
    const fromCol = drag.fromCol;
    setDrag(null);
    if (colId === fromCol && !beforeId) return;
    const dragged = ids
      .map((id) => orderById.get(id))
      .filter(Boolean) as Order[];
    if (!dragged.length) return;
    const targetList = colOrders(colId).filter((o) => !ids.includes(o.id));
    let insertAt = targetList.length;
    if (beforeId) {
      const ix = targetList.findIndex((o) => o.id === beforeId);
      if (ix >= 0) insertAt = ix;
    }
    const now = Date.now();
    const items: Mutation[] = [];
    let tick = 0;
    const ordered: { o: Order; patch: Partial<Order> }[] = [];
    const existing =
      colId === "new"
        ? poolOrders
        : dayOrders.filter((o) => o.courierId === colId).sort(sortBySeq);
    const merged: Order[] = [];
    for (let i = 0; i < targetList.length; i++) {
      merged.push(targetList[i]);
      if (i + 1 === insertAt) merged.push(...dragged);
    }
    if (insertAt >= targetList.length) merged.push(...dragged);
    // Все заказы столбца получают routeSeq 1..N; перетащенные — нового курьера/статус.
    const draggedIds = new Set(ids);
    merged.forEach((o, i) => {
      const data: Record<string, any> = {
        ...o,
        routeSeq: i + 1,
        updatedAt: now + tick++,
      };
      if (draggedIds.has(o.id)) {
        if (colId === "new") {
          data.courierId = "";
          data.status = "new";
        } else {
          if (!o.courierId && (o.status || "new") === "new")
            data.status = "assigned";
          data.courierId = colId;
        }
      }
      items.push({ entity: "order", data });
    });
    void ordered;
    void existing;
    // Сразу показываем перенос в UI, не дожидаясь записи в БД и синхронизации.
    for (const it of items) st.optimisticOrder(it.data as any);
    await st.mutateBatch(items);
    if (colId !== "new" && colId !== fromCol) {
      const name = couriers.find((c) => c.id === colId)?.name || "курьер";
      st.toast(`Передано: ${name}`);
    }
  };

  const dropToTransfer = async (courierId: string) => {
    if (!drag) return;
    const dragged = drag.ids
      .map((id) => orderById.get(id))
      .filter(Boolean) as Order[];
    setDrag(null);
    if (!dragged.length) return;
    const targetCol = courierId || "new";
    const targetList = colOrders(targetCol).filter(
      (o) => !drag.ids.includes(o.id),
    );
    const merged = [...targetList, ...dragged];
    const now = Date.now();
    let tick = 0;
    const items: Mutation[] = merged.map((o) => {
      const data: Record<string, any> = {
        ...o,
        routeSeq: tick + 1,
        updatedAt: now + tick,
      };
      tick++;
      if (drag.ids.includes(o.id)) {
        if (!courierId) {
          data.courierId = "";
          data.status = "new";
          data.routeSeq = 0;
        } else {
          data.courierId = courierId;
          if (!o.courierId || (o.status || "new") === "new")
            data.status = "assigned";
        }
      }
      return { entity: "order", data };
    });
    for (const it of items) st.optimisticOrder(it.data as any);
    await st.mutateBatch(items);
    const name = couriers.find((c) => c.id === courierId)?.name;
    st.toast(
      courierId ? `Передано: ${name || "курьер"}` : "Перенесено в новые заказы",
    );
  };

  // ---------- контекстное меню ----------
  const openCtx = (e: React.MouseEvent, o: Order, col: string) => {
    e.preventDefault();
    e.stopPropagation();
    setCtx({ x: e.clientX, y: e.clientY, orderId: o.id, col });
  };

  const ctxOrder = ctx ? orderById.get(ctx.orderId) : null;
  const ctxActiveOrders =
    selected.size > 1 && ctxOrder && selected.has(ctxOrder.id)
      ? selectedOrders
      : ctxOrder
        ? [ctxOrder]
        : [];
  const ctxCol = ctx?.col || "new";
  const ctxLabel = (text: string) =>
    ctxActiveOrders.length > 1 ? `${text} (${ctxActiveOrders.length})` : text;

  const ctxItems: MenuItem[] = [];
  if (ctxOrder) {
    if (ctxActiveOrders.length > 1) {
      ctxItems.push({ heading: `Выбрано заказов: ${ctxActiveOrders.length}` });
    }
    ctxItems.push({
      label:
        ctxActiveOrders.length > 1 ? "Изменить по одному" : "Редактировать",
      icon: <Settings2 size={15} />,
      onClick: () =>
        ctxActiveOrders.length > 1 ? undefined : openEdit(ctxOrder),
      disabled: ctxActiveOrders.length > 1,
    });
    ctxItems.push({
      label: "Новый заказ на этот адрес",
      icon: <CirclePlus size={15} />,
      onClick: () =>
        openNew({
          addressId: ctxOrder.addressId,
          addressText: ctxOrder.addressText,
          district: ctxOrder.district,
          phone: ctxOrder.phone,
        }),
    });
    ctxItems.push({
      label: ctxLabel("Отправить курьеру"),
      icon: <Send size={15} />,
      disabled: !ctxActiveOrders.some(
        (o) => o.courierId && o.status === "assigned",
      ),
      onClick: () => void sendOrders(ctxActiveOrders),
    });
    ctxItems.push({
      label: ctxLabel("Отменить отправку курьеру"),
      icon: <Undo2 size={15} />,
      disabled: !ctxActiveOrders.some(
        (o) =>
          o.courierId &&
          ["sent", "viewed", "received"].includes(o.status || ""),
      ),
      onClick: () => void unsendOrders(ctxActiveOrders),
    });
    ctxItems.push({
      label: ctxLabel("Отметить доставленными"),
      icon: <Check size={15} />,
      onClick: () =>
        void markDelivered(
          ctxActiveOrders.filter((o) => o.status !== "delivered"),
        ),
      disabled: ctxActiveOrders.every((o) => o.status === "delivered"),
    });
    ctxItems.push({
      label: ctxLabel("Вернуть в неотвезённые"),
      icon: <Undo2 size={15} />,
      onClick: () =>
        void returnToWork(
          ctxActiveOrders.filter((o) => o.status === "delivered"),
        ),
      disabled: ctxActiveOrders.every((o) => o.status !== "delivered"),
    });
    ctxItems.push({ separator: true });
    ctxItems.push({ heading: "Переместить" });
    ctxItems.push({
      label: "Без курьера — в Новые заказы",
      icon: <ClipboardList size={15} />,
      onClick: () => void assignOrders(ctxActiveOrders, ""),
    });
    for (const c of boardCouriers) {
      if (c.id === ctxOrder.courierId && ctxActiveOrders.length === 1) continue;
      ctxItems.push({
        label: `→ ${c.name || "Курьер"}`,
        onClick: () => void assignOrders(ctxActiveOrders, c.id),
      });
    }
    ctxItems.push({ separator: true });
    ctxItems.push({
      label: "Выделить / снять выделение",
      onClick: () => {
        const next = new Set(selected);
        if (next.has(ctxOrder.id)) next.delete(ctxOrder.id);
        else next.add(ctxOrder.id);
        setSelected(next);
        lastSelectedRef.current = ctxOrder.id;
      },
    });
    ctxItems.push({
      label: "Выделить весь столбик",
      onClick: () => setSelected(new Set(colOrders(ctxCol).map((o) => o.id))),
    });
    ctxItems.push({
      label: ctxLabel("Упорядочить столбик по районам"),
      disabled: ctxActiveOrders.length > 1,
      onClick: () => void sortColumnByDistrict(ctxCol),
    });
    ctxItems.push({
      label: ctxLabel("Отменить"),
      onClick: () => void cancelOrders(ctxActiveOrders),
    });
    ctxItems.push({
      label: ctxLabel("Удалить"),
      danger: true,
      icon: <Trash2 size={15} />,
      onClick: () => void deleteOrders(ctxActiveOrders),
    });
  }

  // ---------- районный выбор ----------
  const districtList = useMemo(() => {
    const counts = new Map<string, number>();
    for (const o of dayOrders) {
      const d = orderDistrict(o, addresses, districts).trim() || "Без района";
      counts.set(d, (counts.get(d) || 0) + 1);
    }
    return Array.from(counts.entries()).sort(
      (a, b) => b[1] - a[1] || a[0].localeCompare(b[0], "ru"),
    );
  }, [dayOrders, addresses, districts]);

  const selectDistrict = (name: string) => {
    const ids = dayOrders
      .filter(
        (o) =>
          (orderDistrict(o, addresses, districts).trim() || "Без района") ===
          name,
      )
      .map((o) => o.id);
    setSelected(new Set(ids));
    setDistrictPickOpen(false);
    st.toast(`Выбрано заказов: ${ids.length}`);
  };

  // ---------- лимит партий ----------
  const batchCourier = batchLimitFor
    ? couriers.find((c) => c.id === batchLimitFor)
    : null;
  const saveBatchLimit = async () => {
    if (!batchCourier) return;
    const limits = JSON.parse(
      JSON.stringify(parseLimits(settings.send_batch_size)),
    );
    const n = Math.max(
      0,
      Math.round(Number(batchLimitValue.replace(",", ".")) || 0),
    );
    if (n > 0) limits[batchCourier.id] = n;
    else delete limits[batchCourier.id];
    await st.mutate("setting", {
      key: "send_batch_size",
      value: Object.keys(limits).length ? JSON.stringify(limits) : "",
      updatedAt: Date.now(),
    });
    setBatchLimitFor(null);
    st.toast(
      n > 0
        ? `${batchCourier.name}: показывается по ${n} заказов`
        : `${batchCourier.name}: видит все отправленные заказы`,
    );
  };

  // сброс выбора при смене дня
  useEffect(() => {
    setSelected(new Set());
  }, [activeDate]);

  // todayWorkday объявлен выше

  return (
    <div className="board">
      <div className="board-toolbar">
        <div className="input-wrap" style={{ width: 250 }}>
          <Search size={16} />
          <input
            className="input sm"
            placeholder="Поиск по адресу, телефону, району"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
        </div>
        <span className="spacer" />
        <button
          className="btn outline sm"
          onClick={() => void sortAllByDistrict()}
          title="Упорядочить все столбики по районам"
        >
          <Route size={15} /> По районам
        </button>
        <button
          className="btn outline sm"
          onClick={() => setDistrictPickOpen(true)}
        >
          <MapPin size={15} /> По району…
        </button>
        <button className="btn soft sm" onClick={() => setAutoRouteOpen(true)}>
          <Truck size={15} /> Авто-маршрут
        </button>
        <button
          className="btn primary"
          onClick={() => openNew()}
          title="Новый заказ (F8)"
        >
          <Plus size={17} /> Новый заказ
        </button>
      </div>

      <div className="daystrip-wrap" ref={stripRef}>
        <div className="daystrip">
          {stripDates.map((d) => {
            const cnt = allOrders.filter(
              (o) =>
                o.deliveryDate === d &&
                o.status !== "cancelled" &&
                o.status !== "delivered",
            ).length;
            const removable = d < today;
            const chip = (
              <button
                key={d}
                className={`date-chip date ${d === activeDate ? "on" : ""} ${d === todayWorkday ? "today" : ""}`}
                onClick={() => selectDate(d)}
                title={`${fmtDateRu(d)} · ${weekdayLabel(d)}`}
              >
                <span className="d">{fmtShort(d)}</span>
                <span className="w">
                  {weekdayLabel(d)}
                  {cnt ? ` · ${cnt}` : ""}
                </span>
              </button>
            );
            return removable ? (
              <div className="date-chip-wrap" key={d}>
                {chip}
                <button
                  type="button"
                  className="date-x"
                  title="Убрать дату"
                  aria-label={`Убрать дату ${fmtDateRu(d)}`}
                  onClick={(e) => {
                    e.stopPropagation();
                    removeCustomDate(d);
                  }}
                >
                  ×
                </button>
              </div>
            ) : (
              chip
            );
          })}
          <button
            type="button"
            className={`date-chip pick ${calOpen ? "on" : ""}`}
            title="Выбрать дату или диапазон в календаре"
            onClick={() => setCalOpen((v) => !v)}
          >
            <CalendarDays size={17} />
          </button>
        </div>
        {calOpen && (
          <DateRangeCalendar
            activeDate={activeDate}
            today={today}
            holidays={holidays}
            onApply={applyDateRange}
            onClose={() => setCalOpen(false)}
          />
        )}
      </div>

      <div className="board-wrap">
        <div
          className={`kanban ${selected.size ? "selecting" : ""}`}
          ref={boardRef}
        >
          <KanbanColumn
            colId="new"
            title="Новые заказы"
            icon={<ClipboardList size={17} />}
            orders={poolOrders}
            stats={stats(poolOrders)}
            drag={drag}
            selected={selected}
            settings={settings}
            addresses={addresses}
            districts={districts}
            couriers={couriers}
            onCardClick={toggleSelect}
            onCheck={checkSelect}
            onTransfer={openTransfer}
            onCtx={openCtx}
            onDragStart={startDrag}
            onDragOver={onColDragOver}
            onDrop={onColDrop}
            onSort={() => void sortColumnByDistrict("new")}
            onSelectColumn={() =>
              setSelected(new Set(poolOrders.map((o) => o.id)))
            }
            emptyText={
              search ? "Ничего не найдено" : "Нет новых заказов на этот день"
            }
          />
          {shownCouriers.map((c, idx) => {
            const list = colOrders(c.id);
            return (
              <KanbanColumn
                key={c.id}
                colId={c.id}
                title={c.name || "Курьер"}
                courier={c}
                tone={idx % 3}
                icon={
                  <span className={`avatar sm tone-${idx % 3}`}>
                    {initialsOf(c.name)}
                  </span>
                }
                orders={list}
                stats={stats(list)}
                drag={drag}
                selected={selected}
                settings={settings}
                addresses={addresses}
                districts={districts}
                couriers={couriers}
                onCardClick={toggleSelect}
                onCheck={checkSelect}
                onTransfer={openTransfer}
                onCtx={openCtx}
                onDragStart={startDrag}
                onDragOver={onColDragOver}
                onDrop={onColDrop}
                onSort={() => void sortColumnByDistrict(c.id)}
                onSelectColumn={() =>
                  setSelected(new Set(colOrders(c.id).map((o) => o.id)))
                }
                onSendAll={() => void sendOrders(list)}
                onBatchLimit={() => {
                  const limits = parseLimits(settings.send_batch_size);
                  setBatchLimitValue(limits[c.id] ? String(limits[c.id]) : "");
                  setBatchLimitFor(c.id);
                }}
                batchLimit={
                  Number(parseLimits(settings.send_batch_size)[c.id]) || 0
                }
                emptyText={
                  search
                    ? "Ничего не найдено"
                    : "Перетащите заказы сюда или нажмите «→» на карточке"
                }
              />
            );
          })}
          {boardCouriers.length === 0 && (
            <div
              className="kcol"
              style={{
                width: 300,
                alignItems: "center",
                justifyContent: "center",
              }}
            >
              <Empty
                title="Нет курьеров"
                text="Добавьте сотрудника с ролью «Курьер» в разделе «Сотрудники»."
              />
            </div>
          )}
        </div>

        {drag && (
          <div className="transfer-panel">
            <div className="t">
              Передать ·{" "}
              {drag.ids.length > 1 ? `${drag.ids.length} зак.` : "заказ"}
            </div>
            {boardCouriers.map((c, idx) => (
              <button
                key={c.id}
                className={`transfer-item ${drag.overCol === c.id ? "over" : ""}`}
                onDragOver={(e) => {
                  e.preventDefault();
                  if (drag.overCol !== c.id)
                    setDrag({ ...drag, overCol: c.id, beforeId: null });
                }}
                onDrop={(e) => {
                  e.preventDefault();
                  void dropToTransfer(c.id);
                }}
              >
                <span className={`avatar sm tone-${idx % 3}`}>
                  {initialsOf(c.name)}
                </span>
                <span className="ellipsis grow">{c.name || "Курьер"}</span>
              </button>
            ))}
            <button
              className="transfer-item"
              onDragOver={(e) => {
                e.preventDefault();
                if (drag.overCol !== "new")
                  setDrag({ ...drag, overCol: "new", beforeId: null });
              }}
              onDrop={(e) => {
                e.preventDefault();
                void dropToTransfer("");
              }}
            >
              <ClipboardList size={15} /> В новые заказы
            </button>
          </div>
        )}

        {selected.size > 0 && (
          <SelectionBar
            orders={selectedOrders}
            couriers={boardCouriers}
            activeDate={activeDate}
            onAssign={(cid) => void assignOrders(selectedOrders, cid)}
            onSend={() => void sendOrders(selectedOrders)}
            onUnsend={() => void unsendOrders(selectedOrders)}
            onDelivered={() =>
              void markDelivered(
                selectedOrders.filter((o) => o.status !== "delivered"),
              )
            }
            onReturn={() =>
              void returnToWork(
                selectedOrders.filter((o) => o.status === "delivered"),
              )
            }
            onCancel={() => void cancelOrders(selectedOrders)}
            onDelete={() => void deleteOrders(selectedOrders)}
            onMoveDay={(d) => void moveDay(selectedOrders, d)}
            onClear={() => setSelected(new Set())}
            onSort={() => void sortAllByDistrict()}
          />
        )}
      </div>

      {ctx && ctxItems.length > 0 && (
        <PopupMenu
          x={ctx.x}
          y={ctx.y}
          items={ctxItems}
          onClose={() => setCtx(null)}
        />
      )}

      {transferCard &&
        (() => {
          const target = orderById.get(transferCard.orderId);
          if (!target) return null;
          const items: MenuItem[] = [
            { heading: `Передать: ${target.addressText || "заказ"}` },
            {
              label: "Без курьера — в Новые заказы",
              icon: <ClipboardList size={15} />,
              onClick: () => void assignOrders([target], ""),
            },
            ...boardCouriers.map<MenuItem>((c) => ({
              label: c.name || "Курьер",
              hint: c.id === target.courierId ? "текущий" : undefined,
              disabled: c.id === target.courierId,
              onClick: () => void assignOrders([target], c.id),
            })),
          ];
          return (
            <PopupMenu
              x={transferCard.x}
              y={transferCard.y}
              items={items}
              onClose={() => setTransferCard(null)}
            />
          );
        })()}

      {modal?.type === "order" && (
        <OrderModal
          orderId={modal.orderId}
          onClose={() => setModal(null)}
          onEdit={(o) => openEdit(o)}
          onToast={st.toast}
        />
      )}
      {modal?.type === "new" && (
        <Modal
          title={modal.mode === "new" ? "Новый заказ" : "Заказ"}
          sub={
            modal.mode === "new"
              ? `Доставка на ${fmtDateRu(workday(modal.initial.deliveryDate || activeDate, holidays))}`
              : modal.initial.addressText
          }
          onClose={() => setModal(null)}
          size="lg"
        >
          <OrderForm
            initial={modal.initial}
            mode={modal.mode}
            onClose={() => setModal(null)}
            onSaved={(o) => {
              if (o.deliveryDate) selectDate(o.deliveryDate);
              if (o.courierId) {
                // колонка курьера могла быть скрыта — после сохранения она появится
              }
            }}
          />
        </Modal>
      )}

      {districtPickOpen && (
        <Modal
          title="Выделить по району"
          sub={`День ${fmtDateRu(activeDate)} · выберите район, чтобы выделить все его заказы`}
          onClose={() => setDistrictPickOpen(false)}
          size="sm"
        >
          {districtList.length === 0 ? (
            <Empty title="Нет заказов на этот день" />
          ) : (
            <div className="col gap6">
              {districtList.map(([name, n]) => (
                <button
                  key={name}
                  className="list-item"
                  style={{ border: "1px solid var(--line)", borderRadius: 10 }}
                  onClick={() => selectDistrict(name)}
                >
                  <span className="row between">
                    <span className="ttl">{name}</span>
                    <span className="badge">{n}</span>
                  </span>
                </button>
              ))}
            </div>
          )}
        </Modal>
      )}

      {batchLimitFor && (
        <Modal
          title="Лимит показа заказов"
          sub={`${batchCourier?.name || "Курьер"} · сколько отправленных заказов показывать в приложении курьера`}
          onClose={() => setBatchLimitFor(null)}
          size="sm"
          footer={
            <>
              <button
                className="btn outline"
                onClick={() => setBatchLimitFor(null)}
              >
                Отмена
              </button>
              <button
                className="btn primary"
                onClick={() => void saveBatchLimit()}
              >
                Сохранить
              </button>
            </>
          }
        >
          <Field
            label="Заказов в партии"
            hint="Пусто или 0 — курьер видит все отправленные заказы. Следующая партия открывается, когда в видимой остаётся не больше одного неотвезённого."
          >
            <input
              className="input"
              type="number"
              min={0}
              value={batchLimitValue}
              autoFocus
              onChange={(e) => setBatchLimitValue(e.target.value)}
              placeholder="Без ограничения"
            />
          </Field>
        </Modal>
      )}

      {autoRouteOpen && (
        <AutoRouteModal
          date={activeDate}
          couriers={boardCouriers}
          onClose={() => setAutoRouteOpen(false)}
          onApplied={() => setAutoRouteOpen(false)}
        />
      )}
    </div>
  );
}

function parseLimits(raw: any): Record<string, number> {
  const out: Record<string, number> = {};
  try {
    const parsed = typeof raw === "string" ? JSON.parse(raw) : raw;
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      for (const [k, v] of Object.entries(parsed)) {
        const n = Number(v);
        if (k && Number.isFinite(n) && n > 0) out[k] = Math.round(n);
      }
    }
  } catch {
    /* ignore */
  }
  return out;
}

function initialsOf(name: string): string {
  const parts = String(name || "")
    .trim()
    .split(/\s+/)
    .filter(Boolean);
  if (!parts.length) return "?";
  if (parts.length === 1) return parts[0].slice(0, 1).toUpperCase();
  return (parts[0][0] + parts[1][0]).toUpperCase();
}

interface KanbanColumnProps {
  colId: string;
  title: string;
  courier?: User;
  tone?: number;
  icon: React.ReactNode;
  orders: Order[];
  stats: { count: number; bottles: number; sum: number; delivered: number };
  drag: DragState | null;
  selected: Set<string>;
  settings: Record<string, string>;
  addresses: any[];
  districts: any[];
  couriers: User[];
  emptyText: string;
  batchLimit?: number;
  onCardClick: (o: Order, e: React.MouseEvent) => void;
  onCheck: (o: Order) => void;
  onTransfer: (e: React.MouseEvent, o: Order) => void;
  onCtx: (e: React.MouseEvent, o: Order, col: string) => void;
  onDragStart: (e: React.DragEvent, o: Order, col: string) => void;
  onDragOver: (e: React.DragEvent, col: string) => void;
  onDrop: (e: React.DragEvent, col: string) => void;
  onSort: () => void;
  onSelectColumn: () => void;
  onSendAll?: () => void;
  onBatchLimit?: () => void;
}

function KanbanColumn(props: KanbanColumnProps) {
  const {
    colId,
    title,
    orders,
    stats,
    drag,
    selected,
    settings,
    addresses,
    districts,
  } = props;
  const over = drag?.overCol === colId;
  const pending = orders.filter((o) => o.status === "assigned").length;
  const isNew = colId === "new";
  return (
    <div
      className={`kcol ${over ? "over" : ""}`}
      onDragOver={(e) => props.onDragOver(e, colId)}
      onDrop={(e) => props.onDrop(e, colId)}
    >
      <div className="kcol-head">
        <div className="kcol-top">
          {props.icon}
          <span className="kcol-name" title={title}>
            {title}
          </span>
          <span className="kcol-count">{stats.count}</span>
          <div className="kcol-tools">
            {!isNew && (
              <button
                className="iconbtn"
                title="Отправить все назначенные"
                onClick={() => props.onSendAll?.()}
                disabled={!pending}
              >
                <Send size={15} />
              </button>
            )}
            {!isNew && (
              <button
                className="iconbtn"
                title={
                  props.batchLimit
                    ? `Лимит показа: ${props.batchLimit}`
                    : "Лимит показа заказов"
                }
                onClick={() => props.onBatchLimit?.()}
              >
                <span className="row gap4">
                  <Eye size={15} />
                  {props.batchLimit ? (
                    <span style={{ fontSize: 10.5, fontWeight: 700 }}>
                      {props.batchLimit}
                    </span>
                  ) : null}
                </span>
              </button>
            )}
            <button
              className="iconbtn"
              title="Упорядочить по районам"
              onClick={props.onSort}
            >
              <Route size={15} />
            </button>
            <button
              className="iconbtn"
              title="Выделить весь столбик"
              onClick={props.onSelectColumn}
            >
              <Check size={15} />
            </button>
          </div>
        </div>
        <div className="kcol-stats">
          <span>
            Заказов <b>{stats.count}</b>
          </span>
          <span>
            Бут. <b>{stats.bottles}</b>
          </span>
          <span>
            Сумма <b>{stats.sum.toLocaleString("ru-RU")} ₽</b>
          </span>
          {!isNew && (
            <span>
              Доставлено <b>{stats.delivered}</b>/{stats.count}
            </span>
          )}
          {!isNew && pending > 0 && (
            <span style={{ color: "var(--st-assigned)", fontWeight: 700 }}>
              к отправке {pending}
            </span>
          )}
        </div>
      </div>
      <div className="kcol-list">
        {orders.length === 0 && !over && (
          <div className="kcol-hint">{props.emptyText}</div>
        )}
        {orders.map((o, idx) => (
          <React.Fragment key={o.id}>
            {over && drag?.beforeId === o.id && <div className="drop-line" />}
            <OrderCard
              order={o}
              colId={colId}
              selected={selected.has(o.id)}
              dragging={!!drag && drag.ids.includes(o.id)}
              settings={settings}
              addresses={addresses}
              districts={districts}
              onClick={(e) => props.onCardClick(o, e)}
              onCheck={() => props.onCheck(o)}
              onTransfer={(e) => props.onTransfer(e, o)}
              onCtx={(e) => props.onCtx(e, o, colId)}
              onDragStart={(e) => props.onDragStart(e, o, colId)}
              onDragEnd={() => undefined}
            />
            {over && drag?.beforeId === null && idx === orders.length - 1 && (
              <div className="drop-line" />
            )}
          </React.Fragment>
        ))}
        {over && orders.length === 0 && <div className="drop-line" />}
      </div>
    </div>
  );
}

function OrderCard({
  order: o,
  selected,
  dragging,
  settings,
  addresses,
  districts,
  onClick,
  onCheck,
  onTransfer,
  onCtx,
  onDragStart,
}: {
  order: Order;
  colId: string;
  selected: boolean;
  dragging: boolean;
  settings: Record<string, string>;
  addresses: any[];
  districts: any[];
  onClick: (e: React.MouseEvent) => void;
  onCheck: () => void;
  onTransfer: (e: React.MouseEvent) => void;
  onCtx: (e: React.MouseEvent) => void;
  onDragStart: (e: React.DragEvent) => void;
  onDragEnd: () => void;
}) {
  const tags = orderTags(o, settings);
  const district = orderDistrict(o, addresses, districts);
  const status = o.status || "new";
  return (
    <div
      className={`kcard ${selected ? "sel" : ""} ${dragging ? "dragging" : ""}`}
      data-order-id={o.id}
      draggable
      onDragStart={onDragStart}
      onDragEnd={() => undefined}
      onClick={onClick}
      onContextMenu={onCtx}
    >
      <div className="kcard-top">
        <input
          className="kcard-check"
          type="checkbox"
          checked={selected}
          onClick={(e) => e.stopPropagation()}
          onChange={onCheck}
          aria-label="Выбрать заказ"
        />
        <div className="kcard-addr grow">{o.addressText || "Без адреса"}</div>
      </div>
      <div className="kcard-meta">
        <span className="chip accent">{o.bottles || 0} бут.</span>
        <span
          className={`kcard-price ${o.payment === "cashless" ? "cashless" : ""}`}
        >
          {o.payment === "cashless"
            ? "безнал"
            : `${Number(o.priceTotal) || 0} ₽`}
        </span>
        {o.payment === "terminal" && (
          <span className="chip teal">Терминал</span>
        )}
        {district && <span className="chip">{district}</span>}
        {o.isOrg && <span className="chip">орг.</span>}
      </div>
      {tags.filter((t) => t !== "Терминал").length > 0 && (
        <div className="kcard-tags">
          {tags
            .filter((t) => t !== "Терминал")
            .map((t) => (
              <span
                key={t}
                className={`chip ${t.startsWith("залог") ? "violet" : t === "обмен" ? "warn" : ""}`}
              >
                {t}
              </span>
            ))}
        </div>
      )}
      {o.note && <div className="kcard-note">{o.note}</div>}
      <div className="kcard-foot">
        {status === "delivered" ? (
          <span className="badge done">
            <Check size={12} /> доставлен{" "}
            {o.deliveredAt ? fmtTime(o.deliveredAt) : ""}
          </span>
        ) : status === "new" ? (
          <span className="badge new">новый</span>
        ) : status === "assigned" ? (
          <span className="badge assigned">назначен</span>
        ) : status === "sent" ? (
          <span className="badge sent">у курьера</span>
        ) : status === "received" || status === "viewed" ? (
          <span className="badge progress">
            {statusLabel(status).toLowerCase()}
          </span>
        ) : (
          <StatusBadge status={status} small />
        )}
        {o.phone && (
          <span className="kcard-time row gap4">
            <Phone size={11} />
            {o.phone}
          </span>
        )}
        {Number(o.pricePerBottle) > 0 && o.kind !== "exchange" && (
          <span className="kcard-time num">{o.pricePerBottle} ₽/бут</span>
        )}
        <span className="spacer" />
        <button
          type="button"
          className="iconbtn kcard-transfer"
          title="Передать заказ курьеру"
          aria-label="Передать заказ курьеру"
          onClick={(e) => {
            e.stopPropagation();
            onTransfer(e);
          }}
        >
          <ArrowRight size={14} />
        </button>
        <span className="kcard-time num">#{o.routeSeq || "—"}</span>
      </div>
    </div>
  );
}

function SelectionBar({
  orders,
  couriers,
  activeDate,
  onAssign,
  onSend,
  onUnsend,
  onDelivered,
  onReturn,
  onCancel,
  onDelete,
  onMoveDay,
  onClear,
  onSort,
}: {
  orders: Order[];
  couriers: User[];
  activeDate: string;
  onAssign: (cid: string) => void;
  onSend: () => void;
  onUnsend: () => void;
  onDelivered: () => void;
  onReturn: () => void;
  onCancel: () => void;
  onDelete: () => void;
  onMoveDay: (d: string) => void;
  onClear: () => void;
  onSort: () => void;
}) {
  const st = useStore();
  const canSend = orders.some((o) => o.courierId && o.status === "assigned");
  const canUnsend = orders.some(
    (o) =>
      o.courierId && ["sent", "viewed", "received"].includes(o.status || ""),
  );
  const canDelivered = orders.some((o) => o.status !== "delivered");
  const canReturn = orders.some((o) => o.status === "delivered");
  const courierValue = orders.every((o) => o.courierId === orders[0]?.courierId)
    ? orders[0]?.courierId || ""
    : "__mixed__";
  const options: SelectOption[] = [
    { value: "", label: "Без курьера" },
    ...couriers.map((c) => ({ value: c.id, label: c.name || "Курьер" })),
  ];
  if (courierValue === "__mixed__")
    options.unshift({ value: "__mixed__", label: "Разные курьеры" });
  return (
    <div className="selbar">
      <span className="sel-count">Выбрано: {orders.length}</span>
      <div style={{ width: 168 }}>
        <Select
          value={courierValue}
          options={options}
          variant="sm"
          onChange={(v) => {
            if (v === "__mixed__") return;
            onAssign(v);
          }}
          ariaLabel="Передать курьеру"
        />
      </div>
      <button className="btn" disabled={!canSend} onClick={onSend}>
        <Send size={14} /> Отправить
      </button>
      <button className="btn" disabled={!canUnsend} onClick={onUnsend}>
        <Undo2 size={14} /> Отменить отправку
      </button>
      <button className="btn" disabled={!canDelivered} onClick={onDelivered}>
        <Check size={14} /> Доставлено
      </button>
      <button className="btn" disabled={!canReturn} onClick={onReturn}>
        <Undo2 size={14} /> Вернуть
      </button>
      <label className="btn" title="Перенести на другой день">
        <CalendarDays size={14} />
        <input
          type="date"
          value={activeDate}
          style={{ width: 28, opacity: 0, position: "absolute" }}
          onChange={(e) => e.target.value && onMoveDay(e.target.value)}
        />
        На день
      </label>
      <button className="btn" onClick={onSort}>
        <Route size={14} /> По районам
      </button>
      <button className="btn" onClick={onCancel}>
        Отменить
      </button>
      <button className="btn" onClick={onDelete}>
        <Trash2 size={14} /> Удалить
      </button>
      <span className="sep" />
      <button className="btn" onClick={onClear} title="Снять выделение">
        <X size={14} /> Снять
      </button>
    </div>
  );
}

// ---------- Авто-маршрут ----------
interface PlanRow {
  id?: string;
  number: string;
  address: string;
  query?: string;
  qty: number;
  lat: number;
  lon: number;
  label: string;
  status: string;
  note?: string;
  legDuration?: number;
  legDistance?: number;
  sameVisit?: boolean;
  isOrg?: boolean;
  eta?: string;
}
interface PlanResult {
  ok: boolean;
  rows: PlanRow[];
  remaining: { id?: string; address: string; qty: number; number?: string }[];
  totalTime: number;
  totalDist: number;
  message: string;
  error?: string;
}

function AutoRouteModal({
  date,
  couriers,
  onClose,
  onApplied,
}: {
  date: string;
  couriers: User[];
  onClose: () => void;
  onApplied: () => void;
}) {
  const st = useStore();
  const [courierId, setCourierId] = useState("");
  const [start, setStart] = useState("");
  const [end, setEnd] = useState("");
  const [load, setLoad] = useState("40");
  const [startTime, setStartTime] = useState("09:00");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<PlanResult | null>(null);
  const [error, setError] = useState("");
  const [remaining, setRemaining] = useState<any[]>([]);
  const [applyBusy, setApplyBusy] = useState(false);

  const run = async (rem: any[] = remaining) => {
    setBusy(true);
    setError("");
    try {
      const body: Record<string, any> = {
        date,
        courierId,
        start,
        end,
        load: Math.max(0, Number(load) || 0),
        startTime,
        remaining: rem,
      };
      const res = await st.call<PlanResult>("route_plan", JSON.stringify(body));
      if (res && res.ok === false) {
        setError(res.error || res.message || "Не удалось построить маршрут");
        setResult(null);
      } else {
        setResult(res);
        if (!rem.length) setRemaining(res.remaining || []);
      }
    } catch (e: any) {
      setError(String(e?.message || e || "Ошибка запроса"));
    } finally {
      setBusy(false);
    }
  };

  const apply = async () => {
    if (!result || applyBusy) return;
    const rows = result.rows.filter((r) => r.status === "ok" && r.id);
    if (!rows.length) {
      st.toast("Нет распознанных остановок для применения");
      return;
    }
    setApplyBusy(true);
    try {
      const snap = st.snap as Snapshot;
      const orders = snap.orders || [];
      const now = Date.now();
      const items: Mutation[] = [];
      rows.forEach((r, i) => {
        const o = orders.find((x) => x.id === r.id);
        if (!o) return;
        const data: Record<string, any> = {
          ...o,
          routeSeq: i + 1,
          updatedAt: now + i,
        };
        if (courierId) {
          data.courierId = courierId;
          data.status = "assigned";
        } else if ((o.status || "new") === "new") {
          data.status = "assigned";
        }
        items.push({ entity: "order", data });
      });
      if (!items.length) {
        st.toast("Заказы не найдены в локальном списке");
        return;
      }
      await st.mutateBatch(items);
      st.toast(`Маршрут применён: ${items.length} заказ(ов)`);
      onApplied();
    } finally {
      setApplyBusy(false);
    }
  };

  const hasResult = !!result;
  return (
    <Modal
      title="Авто-маршрут"
      sub={`Заказы на ${fmtDateRu(date)} · геокодинг, группировка остановов, OSRM и TSP`}
      onClose={onClose}
      size="lg"
      footer={
        <>
          {result && (
            <span className="left small muted">
              {result.totalTime
                ? `${Math.round(result.totalTime / 60)} мин`
                : ""}{" "}
              {result.totalDist
                ? `· ${(result.totalDist / 1000).toFixed(1)} км`
                : ""}
            </span>
          )}
          <button className="btn outline" onClick={onClose}>
            Закрыть
          </button>
          {hasResult && result.rows.some((r) => r.status === "ok") && (
            <button
              className="btn primary"
              onClick={() => void apply()}
              disabled={applyBusy}
            >
              {applyBusy ? "Применяю…" : "Применить к заказам"}
            </button>
          )}
        </>
      }
    >
      <div className="col gap12">
        <div className="form-grid cols3">
          <Field label="Начало рейса (адрес)">
            <input
              className="input"
              value={start}
              onChange={(e) => setStart(e.target.value)}
              placeholder="Например, склад или адрес"
            />
          </Field>
          <Field label="Конец рейса (необязательно)">
            <input
              className="input"
              value={end}
              onChange={(e) => setEnd(e.target.value)}
              placeholder="Пусто — вернуться в начало"
            />
          </Field>
          <Field label="Курьер">
            <Select
              value={courierId}
              options={[
                { value: "", label: "Не назначать" },
                ...couriers.map((c) => ({
                  value: c.id,
                  label: c.name || "Курьер",
                })),
              ]}
              onChange={setCourierId}
            />
          </Field>
          <Field label="Бутылей в рейсе">
            <input
              className="input"
              type="number"
              min={1}
              value={load}
              onChange={(e) => setLoad(e.target.value)}
            />
          </Field>
          <Field label="Время старта">
            <input
              className="input"
              type="time"
              value={startTime}
              onChange={(e) => setStartTime(e.target.value)}
            />
          </Field>
        </div>
        <Alert kind="info">
          В маршрут попадут заказы дня со статусами «новый» и «назначен». Если
          курьер выбран, учитываются только его заказы и заказы без курьера.
          Настройки города, ключа Geoapify и радиуса группировки берутся из
          «Настроек».
        </Alert>
        {error && <Alert kind="danger">{error}</Alert>}
        <div className="row gap8">
          <button
            className="btn primary"
            onClick={() => void run([])}
            disabled={busy}
          >
            {busy ? (
              <>
                Строю маршрут
                <WaitDots />
              </>
            ) : (
              <>
                <Route size={16} /> Построить маршрут
              </>
            )}
          </button>
          {result && remaining.length > 0 && (
            <button
              className="btn outline"
              onClick={() => void run(remaining)}
              disabled={busy}
            >
              Продолжить с остатком ({remaining.length})
            </button>
          )}
        </div>
        {result && (
          <div className="col gap8">
            {result.message && (
              <div className="alert warn">{result.message}</div>
            )}
            {result.rows.length > 0 && (
              <div className="table-wrap">
                <table className="table">
                  <thead>
                    <tr>
                      <th>#</th>
                      <th>Адрес</th>
                      <th className="num">Бут.</th>
                      <th>ETA</th>
                      <th>Статус</th>
                    </tr>
                  </thead>
                  <tbody>
                    {result.rows.map((r, i) => (
                      <tr key={i}>
                        <td>{r.number}</td>
                        <td>
                          <div className="strong">{r.address}</div>
                          {r.query && r.query !== r.address && (
                            <div className="small dim">{r.query}</div>
                          )}
                          {r.note && (
                            <div
                              className="small"
                              style={{ color: "var(--warn)" }}
                            >
                              {r.note}
                            </div>
                          )}
                        </td>
                        <td className="num">{r.qty}</td>
                        <td className="num">{r.eta || "—"}</td>
                        <td>
                          <span
                            className={`badge ${r.status === "ok" ? "done" : "warn"}`}
                          >
                            {r.status === "ok" ? "ок" : "уточнить"}
                          </span>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            {result.remaining.length > 0 && (
              <div className="small muted">
                Осталось: {result.remaining.length} —{" "}
                {result.remaining.map((r: any) => r.address).join(", ")}
              </div>
            )}
          </div>
        )}
      </div>
    </Modal>
  );
}

export { ordersWord };
