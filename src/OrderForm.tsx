import React, {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { ChevronDown, ChevronUp, Phone, X } from "lucide-react";
import type { Address, Order, Snapshot } from "./api";
import {
  addDays,
  callsWord,
  depositRate,
  holidaysList,
  knownDefaultsForAddress,
  lastCallForAddress,
  lastOrderForAddress,
  money,
  normAddr,
  ORDER_DEFAULT_FIELDS,
  orderDefaultsFromOrder,
  orderDistrict,
  parseTariffs,
  paymentLabel,
  tariffPerBottle,
  todayStr,
  weekdayGenitive,
  workday,
  fmtDateTime,
  fmtDateRu,
} from "./logic";
import { useStore } from "./store";
import { Field, Select, WaitDots, type SelectOption } from "./ui";

export type OrderFormMode = "new" | "edit" | "draft";

export interface OrderFormProps {
  initial: Order;
  mode: OrderFormMode;
  mobile?: boolean;
  onClose: () => void;
  onSaved?: (order: Order) => void;
}

function num(v: any, fallback = 0): number {
  const n = Number(v);
  return Number.isFinite(n) ? n : fallback;
}

function normalizeForm(
  o: Order,
  settings: Record<string, string>,
  days: string[],
): Record<string, any> {
  const f: Record<string, any> = { ...o };
  f.id = String(o.id || "");
  f.addressId = String(o.addressId || "");
  f.addressText = String(o.addressText || "");
  f.district = String(o.district || "");
  f.phone = String(o.phone || "");
  f.payment = String(o.payment || "cash");
  f.paymentDetails = String(o.paymentDetails || "");
  f.deliveryDate = workday(
    String(o.deliveryDate || "") || days[0] || todayStr(),
    days,
  );
  f.kind = String(o.kind || "water");
  f.bottles = Math.max(0, Math.round(num(o.bottles, 1)));
  f.pumpId = String(o.pumpId || "");
  f.pumpQty = Math.max(0, Math.round(num(o.pumpQty, 0)));
  f.pricePerBottle =
    (o.pricePerBottle as any) === "" || o.pricePerBottle == null
      ? null
      : num(o.pricePerBottle);
  f.isOrg = !!o.isOrg;
  f.note = String(o.note || "");
  f.depositBottles = Math.max(0, Math.round(num(o.depositBottles, 0)));
  if (!f.depositBottles && num(o.deposit) > 0) {
    const dep = depositRate(settings);
    f.depositBottles = dep ? Math.round(num(o.deposit) / dep) : 0;
  }
  f.deposit = f.depositBottles * depositRate(settings);
  f.courierId = String(o.courierId || "");
  f.sendPhone = !!o.sendPhone;
  f.status = String(o.status || "new");
  f.routeSeq = num(o.routeSeq, 0);
  f.priceTotal = num(o.priceTotal, 0);
  return f;
}

export function recalcOrderForm(
  f: Record<string, any>,
  priceCustom: boolean,
  settings: Record<string, string>,
): Record<string, any> {
  const out = { ...f };
  const b = Math.max(0, Math.round(num(f.bottles, 0)));
  const pq = Math.max(0, Math.round(num(f.pumpQty, 0)));
  const db = Math.max(0, Math.round(num(f.depositBottles, 0)));
  const dep = depositRate(settings);
  const pump = Number(settings.pump_price || 0);
  out.bottles = b;
  out.pumpQty = pq;
  out.depositBottles = db;
  out.deposit = db * dep;
  const pumpSum = pq * pump;
  const tariff = tariffPerBottle(b, settings);
  if (!priceCustom && out.kind !== "exchange") {
    out.pricePerBottle = tariff > 0 ? tariff : null;
  }
  if (out.kind === "exchange") {
    out.priceTotal = pumpSum;
    return out;
  }
  const pb =
    out.pricePerBottle != null && (out.pricePerBottle as any) !== ""
      ? Number(out.pricePerBottle)
      : tariff;
  out.priceTotal = pb * b + pumpSum;
  return out;
}

export function buildInitialOrder(
  date?: string,
  overrides: Partial<Order> = {},
): Order {
  return {
    id: "",
    addressId: "",
    addressText: "",
    district: "",
    phone: "",
    payment: "cash",
    paymentDetails: "",
    deliveryDate: date || todayStr(),
    kind: "water",
    bottles: 1,
    pumpId: "",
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
    ...overrides,
  };
}

function uid(prefix: string): string {
  return `${prefix}-${Math.random().toString(36).slice(2, 10)}${Date.now().toString(36).slice(-4)}`;
}

const PAYMENT_OPTIONS: SelectOption[] = [
  { value: "cash", label: "Наличные" },
  { value: "cashless", label: "Безнал" },
  { value: "terminal", label: "Терминал" },
];

const DELIVERY_WEEKDAYS = [
  "Воскресенье",
  "Понедельник",
  "Вторник",
  "Среда",
  "Четверг",
  "Пятница",
  "Суббота",
];

export function OrderForm({
  initial,
  mode,
  mobile,
  onClose,
  onSaved,
}: OrderFormProps) {
  const st = useStore();
  const snap = st.snap as Snapshot;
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
  const calls = snap.calls || [];
  const isDispatcher = st.isDispatcher;
  const today = todayStr();

  const [form, setForm] = useState<Record<string, any>>(() => {
    const base = normalizeForm(initial, settings, holidays);
    const priceCustom =
      base.pricePerBottle != null &&
      (base.pricePerBottle as any) !== "" &&
      mode !== "new";
    return recalcOrderForm(base, priceCustom, settings);
  });
  const [priceCustom, setPriceCustom] = useState<boolean>(
    () =>
      initial.pricePerBottle != null &&
      (initial.pricePerBottle as any) !== "" &&
      mode !== "new" &&
      initial.kind !== "exchange",
  );
  const [addressQuery, setAddressQuery] = useState<string>(
    String(initial.addressText || ""),
  );
  const [showSuggest, setShowSuggest] = useState(false);
  const [contactOpen, setContactOpen] = useState<boolean>(
    !mobile || mode === "new" || !form.phone,
  );
  const [busy, setBusy] = useState(false);
  const baselineRef = useRef<Record<string, any>>({ ...form });
  const bottlesRowRef = useRef<HTMLDivElement | null>(null);
  const [bottleCount, setBottleCount] = useState(8);
  const suggestWrapRef = useRef<HTMLDivElement | null>(null);

  // Автосохранение baseline после открытия (для правил «ручной ввод важнее known defaults»)
  useEffect(() => {
    baselineRef.current = { ...form };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [initial.id]);

  // Параметр ресайза для ряда кнопок бутылей
  useEffect(() => {
    const el = bottlesRowRef.current;
    if (!el) return;
    const measure = () => {
      const w = el.clientWidth;
      const n = Math.max(3, Math.min(12, Math.floor((w + 5) / 39)));
      setBottleCount(n);
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [mobile]);

  // Клик вне подсказок адреса
  useEffect(() => {
    const onDown = (e: PointerEvent) => {
      if (
        suggestWrapRef.current &&
        !suggestWrapRef.current.contains(e.target as Node)
      )
        setShowSuggest(false);
    };
    document.addEventListener("pointerdown", onDown, true);
    return () => document.removeEventListener("pointerdown", onDown, true);
  }, []);

  const update = useCallback(
    (patch: Record<string, any>, recalc = false) => {
      setForm((prev) => {
        const next = { ...prev, ...patch };
        return recalc ? recalcOrderForm(next, priceCustom, settings) : next;
      });
    },
    [priceCustom, settings],
  );

  const suggestions = useMemo(() => {
    const q = normAddr(addressQuery);
    if (!q) return addresses.slice(0, 6);
    return addresses
      .filter((a) => {
        const hay = normAddr(
          [a.canonical, ...(a.phones || []), ...(a.aliases || [])].join(" "),
        );
        return hay.includes(q);
      })
      .slice(0, 8);
  }, [addressQuery, addresses]);

  const knownDefaults = useCallback(
    (a: Address) =>
      knownDefaultsForAddress(
        a,
        allOrders,
        districts,
        isDispatcher ? calls : [],
      ),
    [allOrders, districts, calls, isDispatcher],
  );

  const applyKnownDefaults = useCallback(
    (a: Address) => {
      const known = knownDefaults(a);
      const base = baselineRef.current || {};
      setForm((prev) => {
        const next = { ...prev };
        for (const key of ORDER_DEFAULT_FIELDS) {
          const cur = prev[key];
          const def = base[key];
          if (JSON.stringify(cur ?? null) === JSON.stringify(def ?? null)) {
            next[key] = known[key];
            base[key] = known[key];
          }
        }
        const custom =
          next.pricePerBottle != null && (next.pricePerBottle as any) !== "";
        next.__custom = custom;
        return recalcOrderForm(next, custom, settings);
      });
      const knownPrice =
        known.pricePerBottle != null && (known.pricePerBottle as any) !== "";
      setPriceCustom(knownPrice);
      setForm((prev) => recalcOrderForm(prev, knownPrice, settings));
    },
    [knownDefaults, settings],
  );

  const pickAddress = useCallback(
    (a: Address) => {
      setForm((prev) => ({
        ...prev,
        addressId: a.id,
        addressText: a.canonical,
      }));
      setAddressQuery(a.canonical);
      setShowSuggest(false);
      applyKnownDefaults(a);
    },
    [applyKnownDefaults],
  );

  const onAddressInput = useCallback(
    (v: string) => {
      setAddressQuery(v);
      setShowSuggest(true);
      setForm((prev) => {
        const next = { ...prev, addressText: v, addressId: "" };
        const key = normAddr(v);
        if (!key) return next;
        const exact = addresses.find((a) => normAddr(a.canonical) === key);
        if (exact) {
          next.addressId = exact.id;
          next.addressText = exact.canonical;
          queueMicrotask(() => {
            setAddressQuery(exact.canonical);
            applyKnownDefaults(exact);
          });
        }
        return next;
      });
    },
    [addresses, applyKnownDefaults],
  );

  const setPayment = (payment: string) => update({ payment }, false);

  const quickOptions = useMemo(() => {
    const labels = ["Сегодня", "Завтра", "Послезавтра"];
    const out: { date: string; label: string; weekday: string }[] = [];
    let prev = "";
    for (let i = 0; i < 3; i++) {
      const nominal = addDays(today, i);
      let date = workday(nominal, holidays);
      if (prev && date <= prev) date = workday(addDays(prev, 1), holidays);
      prev = date;
      const wd = DELIVERY_WEEKDAYS[new Date(date + "T00:00:00").getDay()] || "";
      out.push({ date, label: date !== nominal ? wd : labels[i], weekday: wd });
    }
    return out;
  }, [today, holidays]);

  const districtOptions: SelectOption[] = useMemo(() => {
    const names = Array.from(
      new Set(
        districts.map((d) => String(d.name || "").trim()).filter(Boolean),
      ),
    );
    const canonical = new Map<string, string>();
    for (const n of names) canonical.set(n.toLowerCase(), n);
    const counts = new Map<string, number>();
    for (const o of allOrders) {
      if (o.status === "cancelled") continue;
      const raw = orderDistrict(o, addresses, districts).trim();
      if (!raw) continue;
      const name = canonical.get(raw.toLowerCase()) || raw;
      counts.set(name, (counts.get(name) || 0) + 1);
    }
    const cur = String(form.district || "").trim();
    if (cur && !names.includes(cur)) names.push(cur);
    names.sort((a, b) => {
      const diff = (counts.get(b) || 0) - (counts.get(a) || 0);
      return diff !== 0 ? diff : a.localeCompare(b, "ru");
    });
    return [
      { value: "", label: "— не выбран —" },
      ...names.map((n) => ({ value: n, label: n })),
    ];
  }, [districts, allOrders, addresses, form.district]);

  const courierOptions: SelectOption[] = useMemo(() => {
    const list = couriers.map((c) => ({
      value: String(c.id),
      label: String(c.name || "Курьер"),
    }));
    const cur = String(form.courierId || "");
    if (cur && !list.some((o) => o.value === cur)) {
      const u = users.find((x) => String(x.id) === cur);
      list.push({ value: cur, label: String(u?.name || "Курьер") });
    }
    return [{ value: "", label: "Не назначен" }, ...list];
  }, [couriers, users, form.courierId]);

  const lastCall = useMemo(() => {
    if (!isDispatcher) return null;
    if (form.addressId) {
      const a = addresses.find((x) => x.id === form.addressId);
      if (a) {
        const lc = lastCallForAddress(a, calls);
        if (lc) return lc;
      }
    }
    const keys = new Set(
      [
        form.phone,
        ...(addresses.find((a) => a.id === form.addressId)?.phones || []),
      ]
        .filter(Boolean)
        .map((p) => String(p).replace(/\D/g, "").slice(-10))
        .filter((k) => k.length >= 7),
    );
    if (!keys.size) return null;
    let best: any = null;
    for (const c of calls) {
      const k = String(c.phone || "")
        .replace(/\D/g, "")
        .slice(-10);
      if (!keys.has(k)) continue;
      if (!best || Number(c.incomingAt || 0) > Number(best.incomingAt || 0))
        best = c;
    }
    return best;
  }, [isDispatcher, form.addressId, form.phone, addresses, calls]);

  // Новая заявка вручную: пробуем подтянуть телефон из последнего звонка
  // (общая история звонков синхронизируется с устройств, где стоит программа).
  const autoPhoneRef = useRef("");
  useEffect(() => {
    if (!isDispatcher || mode !== "new" || form.id) return;
    const cur = String(form.phone || "").trim();
    if (cur && cur !== autoPhoneRef.current) return;
    const q = normAddr(addressQuery);
    let lc: (typeof calls)[number] | null = null;
    if (q) {
      const exact =
        addresses.find((a) => a.id === form.addressId) ||
        addresses.find((a) => normAddr(a.canonical) === q) ||
        (q.length >= 3
          ? addresses.find((a) =>
              normAddr([a.canonical, ...(a.aliases || [])].join(" ")).includes(
                q,
              ),
            )
          : undefined);
      if (exact) lc = lastCallForAddress(exact, calls);
    }
    if (!lc) {
      const cutoff = Date.now() - 24 * 60 * 60 * 1000;
      let best: (typeof calls)[number] | null = null;
      for (const c of calls) {
        if (!c.phone) continue;
        if (Number(c.incomingAt || 0) < cutoff) continue;
        if (!best || Number(c.incomingAt || 0) > Number(best.incomingAt || 0))
          best = c;
      }
      lc = best;
    }
    const phone = String(lc?.phone || "").trim();
    if (!phone) return;
    if (cur === phone) {
      autoPhoneRef.current = phone;
      return;
    }
    if (!cur && autoPhoneRef.current && phone === autoPhoneRef.current) return;
    autoPhoneRef.current = phone;
    update({ phone });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    isDispatcher,
    mode,
    form.id,
    form.phone,
    form.addressId,
    addressQuery,
    addresses,
    calls,
  ]);

  const submit = async () => {
    if (busy) return;
    const address = String(form.addressText || addressQuery || "").trim();
    if (!address) {
      st.toast("Укажите адрес");
      return;
    }
    const now = Date.now();
    const isNew = mode === "new" || !form.id;
    const dist = districts.find(
      (d) => d.name.toLowerCase() === String(form.district || "").toLowerCase(),
    );
    const data: Order = {
      ...(initial as any),
      ...form,
      id: form.id || uid("o"),
      addressText: address,
      district: String(form.district || "").trim(),
      bottles: Math.max(0, Math.round(num(form.bottles))),
      pumpQty: Math.max(0, Math.round(num(form.pumpQty))),
      depositBottles: Math.max(0, Math.round(num(form.depositBottles))),
      deposit:
        Math.max(0, Math.round(num(form.depositBottles))) *
        depositRate(settings),
      priceTotal: num(form.priceTotal),
      pricePerBottle:
        (form.pricePerBottle as any) === "" || form.pricePerBottle == null
          ? null
          : num(form.pricePerBottle),
      sendPhone: !!form.sendPhone,
      deliveryDate: workday(String(form.deliveryDate || ""), holidays),
      status: isNew
        ? form.courierId
          ? "assigned"
          : "new"
        : form.status || "new",
      updatedAt: now,
    } as Order;
    if (isNew) {
      data.createdAt = now;
      data.createdBy = st.me?.id || "";
      data.deleted = false;
    }
    if (data.courierId && data.status === "new") data.status = "assigned";
    if (dist) data.district = dist.name;
    delete (data as any).__custom;
    const target = addresses.find(
      (a) =>
        (!!data.addressId && a.id === data.addressId) ||
        normAddr(a.canonical) === normAddr(address),
    );
    if (target && !data.addressId) data.addressId = target.id;

    setBusy(true);
    try {
      if (mode === "draft") {
        const state = await st.call<any>("update_call_draft", data);
        st.applyState(state);
        st.toast("Звонок сохранён");
        onSaved?.(data);
        onClose();
        return;
      }
      if (target) {
        const defs = orderDefaultsFromOrder(data);
        if (JSON.stringify(target.defaults || {}) !== JSON.stringify(defs)) {
          const addrData = { ...target, defaults: defs, updatedAt: now + 1 };
          await st.mutateBatch([
            { entity: "order", data: data as any },
            { entity: "address", data: addrData as any },
          ]);
          st.toast(isNew ? "Заказ создан" : "Заказ сохранён");
          onSaved?.(data);
          onClose();
          return;
        }
      }
      await st.mutate("order", data as any);
      st.toast(isNew ? "Заказ создан" : "Заказ сохранён");
      onSaved?.(data);
      onClose();
    } catch (e) {
      st.toast("Не удалось сохранить заказ");
    } finally {
      setBusy(false);
    }
  };

  const totalNum = num(form.priceTotal);
  const bottlesInvalid = num(form.bottles) <= 0 && form.kind !== "exchange";

  return (
    <div className={`order-form ${mobile ? "is-mobile" : ""}`}>
      <div className="form-section">
        <div className="fs-head">Куда и когда</div>
        <div className="form-grid">
          <Field label="Адрес" className="span2">
            <div
              className="input-wrap"
              ref={suggestWrapRef}
              style={{ display: "block" }}
            >
              <input
                className="input"
                value={addressQuery}
                placeholder="Улица, дом, квартира"
                autoComplete="off"
                onChange={(e) => onAddressInput(e.target.value)}
                onFocus={() => setShowSuggest(true)}
                autoFocus={!mobile}
              />
              {showSuggest && suggestions.length > 0 && (
                <div className="suggest">
                  {suggestions.map((a) => (
                    <button
                      type="button"
                      key={a.id}
                      className="suggest-item"
                      onClick={() => pickAddress(a)}
                    >
                      <span className="a">{a.canonical}</span>
                      <span className="b">
                        {[
                          districts.find((d) => d.id === a.districtId)?.name,
                          a.phones?.[0],
                          a.pricePerBottle ? `${a.pricePerBottle} ₽/бут` : "",
                        ]
                          .filter(Boolean)
                          .join(" · ")}
                      </span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          </Field>
          <Field label="Район">
            <Select
              value={String(form.district || "")}
              options={districtOptions}
              onChange={(v) => update({ district: v })}
              ariaLabel="Район"
            />
          </Field>
          <Field label="Курьер">
            <Select
              value={String(form.courierId || "")}
              options={courierOptions}
              onChange={(v) => update({ courierId: v })}
              ariaLabel="Курьер"
            />
          </Field>
          <Field label="День доставки" className="span2">
            <div className="quick-dates">
              {quickOptions.map((q) => (
                <button
                  type="button"
                  key={q.date}
                  className={`btn sm ${form.deliveryDate === q.date ? "primary" : "outline"}`}
                  onClick={() => update({ deliveryDate: q.date })}
                  title={q.date}
                >
                  {q.label}
                </button>
              ))}
              <label className="btn sm outline date-btn">
                {fmtDateRu(form.deliveryDate)}
                <input
                  type="date"
                  value={form.deliveryDate || ""}
                  onChange={(e) =>
                    update({
                      deliveryDate: workday(e.target.value || today, holidays),
                    })
                  }
                  aria-label="Выбрать дату"
                />
              </label>
            </div>
          </Field>
        </div>
      </div>

      <div className="form-section">
        <div className="fs-head">Заказ</div>
        <div className="bottles-row" ref={bottlesRowRef}>
          {Array.from({
            length: Math.max(
              bottleCount,
              Math.min(12, Math.max(num(form.bottles), 3)),
            ),
          }).map((_, i) => {
            const n = i + 1;
            const on = num(form.bottles) === n;
            return (
              <button
                type="button"
                key={n}
                className={`bottle-btn ${on ? "on" : ""}`}
                onClick={() => update({ bottles: n }, true)}
              >
                {n}
              </button>
            );
          })}
        </div>
        <div className="form-grid cols3">
          <Field
            label="Бутылей"
            hint={bottlesInvalid ? "Укажите количество" : undefined}
          >
            <input
              className="input"
              type="number"
              min={0}
              inputMode="numeric"
              value={form.bottles}
              onChange={(e) =>
                update(
                  {
                    bottles: e.target.value === "" ? 0 : Number(e.target.value),
                  },
                  true,
                )
              }
            />
          </Field>
          <Field label="Оплата">
            <Select
              value={String(form.payment || "cash")}
              options={PAYMENT_OPTIONS}
              onChange={setPayment}
              ariaLabel="Оплата"
            />
          </Field>
          <Field label="Вид заказа">
            <Select
              value={String(form.kind || "water")}
              options={[
                { value: "water", label: "Вода" },
                { value: "exchange", label: "Обмен" },
                { value: "pump", label: "Только помпа" },
              ]}
              onChange={(v) => {
                update({ kind: v }, true);
              }}
              ariaLabel="Вид заказа"
            />
          </Field>
          <Field label="Помп, шт">
            <input
              className="input"
              type="number"
              min={0}
              value={form.pumpQty}
              onChange={(e) =>
                update(
                  {
                    pumpQty: e.target.value === "" ? 0 : Number(e.target.value),
                  },
                  true,
                )
              }
            />
          </Field>
          <Field
            label="Залог, бут."
            hint={
              num(form.deposit) > 0
                ? `Залог ${money(num(form.deposit))}`
                : `Ставка ${depositRate(settings)} ₽/бут`
            }
          >
            <input
              className="input"
              type="number"
              min={0}
              value={form.depositBottles}
              onChange={(e) =>
                update(
                  {
                    depositBottles:
                      e.target.value === "" ? 0 : Number(e.target.value),
                  },
                  true,
                )
              }
            />
          </Field>
          <Field
            label="Цена за бут., ₽"
            hint={
              form.kind === "exchange"
                ? "При обмене не используется"
                : priceCustom
                  ? "Индивидуальная цена"
                  : "По тарифу"
            }
          >
            <div className="input-with-clear">
              <input
                className="input"
                type="number"
                min={0}
                inputMode="decimal"
                placeholder={
                  form.kind === "exchange"
                    ? "—"
                    : String(tariffPerBottle(num(form.bottles), settings) || "")
                }
                disabled={form.kind === "exchange"}
                value={form.pricePerBottle ?? ""}
                onChange={(e) => {
                  const raw = e.target.value;
                  setPriceCustom(true);
                  update(
                    { pricePerBottle: raw === "" ? null : Number(raw) },
                    true,
                  );
                }}
              />
              {priceCustom && form.kind !== "exchange" && (
                <button
                  type="button"
                  className="input-clear"
                  aria-label="Сбросить цену"
                  onClick={() => {
                    setPriceCustom(true);
                    update({ pricePerBottle: null }, true);
                  }}
                >
                  <X size={14} />
                </button>
              )}
            </div>
          </Field>
          <Field label="Детали оплаты" className="span2">
            <input
              className="input"
              placeholder="Например: сдача с 5000, перевод на карту"
              value={form.paymentDetails || ""}
              onChange={(e) => update({ paymentDetails: e.target.value })}
            />
          </Field>
          <Field label="Сумма заказа, ₽">
            <input
              className="input strong"
              type="number"
              min={0}
              value={form.priceTotal}
              onChange={(e) =>
                update({
                  priceTotal:
                    e.target.value === "" ? 0 : Number(e.target.value),
                })
              }
            />
          </Field>
        </div>
        <Field label="Примечание">
          <textarea
            className="textarea"
            placeholder="Подъезд, домофон, пожелания клиента"
            value={form.note || ""}
            onChange={(e) => update({ note: e.target.value })}
            rows={2}
          />
        </Field>
        <label className="check">
          <input
            type="checkbox"
            checked={!!form.isOrg}
            onChange={(e) => update({ isOrg: e.target.checked })}
          />
          Организация
        </label>
      </div>

      <div className="form-section">
        <button
          type="button"
          className="fs-head contact-head"
          onClick={() => setContactOpen((v) => !v)}
          aria-expanded={contactOpen}
        >
          <span className="grow" style={{ textAlign: "left" }}>
            Контакт
            {!contactOpen && form.phone ? (
              <span className="muted" style={{ fontWeight: 500 }}>
                {" "}
                · {form.phone}
              </span>
            ) : null}
          </span>
          {contactOpen ? <ChevronUp size={16} /> : <ChevronDown size={16} />}
        </button>
        <label className="check">
          <input
            type="checkbox"
            checked={!!form.sendPhone}
            onChange={(e) => update({ sendPhone: e.target.checked })}
          />
          Нужен номер — добавить телефон в комментарий строки таблицы
        </label>
        {contactOpen && (
          <>
            <Field label="Телефон">
              <input
                className="input"
                type="tel"
                placeholder="+7 999 000-00-00"
                value={form.phone || ""}
                onChange={(e) => update({ phone: e.target.value })}
              />
            </Field>
            {lastCall && (
              <div className="last-call">
                <Phone size={14} />
                <span className="grow">
                  Последний звонок: {lastCall.name || "без подписи"} ·{" "}
                  {fmtDateTime(lastCall.incomingAt)}
                  {lastCall.durationSec ? ` · ${lastCall.durationSec} с` : ""}
                  {lastCall.type === "missed"
                    ? lastCall.processed
                      ? " · заказ принят"
                      : " · пропущен"
                    : ""}
                </span>
              </div>
            )}
          </>
        )}
      </div>

      <div className="order-form-foot">
        <div className="col">
          <span className="small dim">Сумма заказа</span>
          <span className="prefix-total">{money(totalNum)}</span>
        </div>
        <span className="grow" />
        <button
          type="button"
          className="btn ghost"
          onClick={onClose}
          disabled={busy}
        >
          Отмена
        </button>
        <button
          type="button"
          className="btn primary lg"
          onClick={submit}
          disabled={busy}
        >
          {busy ? (
            <>
              Сохраняю
              <WaitDots />
            </>
          ) : mode === "draft" ? (
            "Сохранить черновик"
          ) : mode === "new" ? (
            "Создать заказ"
          ) : (
            "Сохранить"
          )}
        </button>
      </div>
    </div>
  );
}

export function orderDraftLabel(d: Order): string {
  return String(d.addressText || "Без адреса");
}

export { fmtDateRu };
