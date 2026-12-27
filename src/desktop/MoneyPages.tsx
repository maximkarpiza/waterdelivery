import React, { useMemo, useState } from "react";
import {
  CalendarDays,
  ChevronLeft,
  ChevronRight,
  Plus,
  Trash2,
} from "lucide-react";
import type { Order, Snapshot, User } from "../api";
import {
  addDays,
  computeCourierCash,
  depositRate,
  fmtDateRu,
  fmtShort,
  money,
  monthStart,
  orderDistrict,
  ordersWord,
  parseTariffs,
  tariffPerBottle,
  todayStr,
  weekdayLabel,
  workday,
  holidaysList,
} from "../logic";
import { useStore } from "../store";
import { Empty, Field, Select, WaitDots } from "../ui";

function uid(prefix: string): string {
  return `${prefix}-${Math.random().toString(36).slice(2, 10)}${Date.now().toString(36).slice(-4)}`;
}

export function CashPage() {
  const st = useStore();
  const snap = st.snap as Snapshot;
  const settings = snap.settings || {};
  const holidays = useMemo(() => holidaysList(settings), [settings]);
  const allUsers = useMemo(
    () => (snap.users || []).filter((u) => !u.deleted),
    [snap.users],
  );
  const couriers = useMemo(
    () =>
      allUsers
        .filter(
          (u) => (u.roles || []).includes("courier") || u.status === "approved",
        )
        .filter((u) => (u.roles || []).includes("courier")),
    [allUsers],
  );
  const today = todayStr();
  const [date, setDate] = useState(() => workday(today, holidays));
  const [courierId, setCourierId] = useState<string>(() =>
    st.isCourier && st.me ? st.me.id : couriers[0]?.id || "",
  );
  const courier: User | undefined =
    allUsers.find((u) => u.id === courierId) ||
    couriers.find((u) => u.id === courierId);
  const activeCourierId = courier?.id || "";

  const [expAmount, setExpAmount] = useState("");
  const [expPurpose, setExpPurpose] = useState("");
  const [dedAmount, setDedAmount] = useState("");
  const [dedNote, setDedNote] = useState("");
  const [busy, setBusy] = useState("");

  const cash = computeCourierCash(snap, activeCourierId, date);
  const orders = useMemo(
    () =>
      (snap.orders || []).filter(
        (o) =>
          !o.deleted &&
          o.deliveryDate === date &&
          o.courierId === activeCourierId &&
          o.status !== "cancelled",
      ),
    [snap.orders, date, activeCourierId],
  );
  const deliveredOrders = orders.filter((o) => o.status === "delivered");
  const expenses = useMemo(
    () =>
      (snap.expenses || []).filter(
        (e) => !e.deleted && e.userId === activeCourierId && e.date === date,
      ),
    [snap.expenses, activeCourierId, date],
  );
  const deductions: any[] = useMemo(
    () =>
      (snap.deductions || []).filter(
        (d: any) =>
          !d.deleted && d.userId === activeCourierId && d.date === date,
      ),
    [snap.deductions, activeCourierId, date],
  );
  const shift = (snap.shifts || []).find(
    (s) => s.userId === activeCourierId && s.date === date,
  );

  const addExpense = async () => {
    const amount = Number(expAmount.replace(",", "."));
    if (!activeCourierId) return;
    if (!Number.isFinite(amount) || amount <= 0) {
      st.toast("Укажите сумму траты");
      return;
    }
    setBusy("expense");
    try {
      const now = Date.now();
      await st.mutate("expense", {
        id: uid("e"),
        userId: activeCourierId,
        amount,
        purpose: expPurpose.trim(),
        date,
        createdAt: now,
        updatedAt: now,
        deleted: false,
      });
      setExpAmount("");
      setExpPurpose("");
      st.toast("Трата добавлена");
    } finally {
      setBusy("");
    }
  };

  const deleteExpense = async (e: any) => {
    await st.mutate("expense", { ...e, deleted: true, updatedAt: Date.now() });
    st.toast("Трата удалена");
  };

  const addDeduction = async () => {
    const amount = Number(dedAmount.replace(",", "."));
    if (!activeCourierId) return;
    if (!Number.isFinite(amount) || amount <= 0) {
      st.toast("Укажите сумму вычета");
      return;
    }
    setBusy("deduction");
    try {
      const now = Date.now();
      await st.mutate("deduction", {
        id: uid("ded"),
        userId: activeCourierId,
        amount,
        note: dedNote.trim(),
        date,
        createdAt: now,
        updatedAt: now,
        deleted: false,
      });
      setDedAmount("");
      setDedNote("");
      st.toast("Вычет добавлен");
    } finally {
      setBusy("");
    }
  };

  const deleteDeduction = async (d: any) => {
    await st.mutate("deduction", {
      ...d,
      deleted: true,
      updatedAt: Date.now(),
    });
    st.toast("Вычет удалён");
  };

  const toggleShift = async () => {
    if (!activeCourierId) return;
    const now = Date.now();
    const opened = !!shift?.opened;
    await st.mutate("shift", {
      userId: activeCourierId,
      date,
      opened: !opened,
      openedAt: opened ? shift?.openedAt || 0 : now,
      closedAt: opened ? now : 0,
      updatedAt: now,
    });
    st.toast(opened ? "Смена закрыта" : "Смена открыта");
  };

  const courierOptions = couriers.map((c) => ({
    value: c.id,
    label: c.name || c.login || "Курьер",
  }));

  return (
    <div className="col gap14">
      <div className="toolbar">
        <button
          className="btn outline icon"
          onClick={() => setDate(addDays(date, -1))}
          title="Предыдущий день"
        >
          <ChevronLeft size={17} />
        </button>
        <label
          className="date-chip pick"
          style={{
            width: "auto",
            minWidth: 150,
            flexDirection: "row",
            gap: 8,
            padding: "0 12px",
          }}
          title="Выбрать дату"
        >
          <CalendarDays size={16} />
          <span className="strong">{fmtDateRu(date)}</span>
          <span className="dim small">{weekdayLabel(date)}</span>
          <input
            type="date"
            value={date}
            onChange={(e) => e.target.value && setDate(e.target.value)}
          />
        </label>
        <button
          className="btn outline icon"
          onClick={() => setDate(addDays(date, 1))}
          title="Следующий день"
        >
          <ChevronRight size={17} />
        </button>
        {date !== workday(today, holidays) && (
          <button
            className="btn ghost sm"
            onClick={() => setDate(workday(today, holidays))}
          >
            Сегодня
          </button>
        )}
        <span className="spacer" />
        <div style={{ width: 240 }}>
          <Select
            value={activeCourierId}
            options={courierOptions}
            onChange={setCourierId}
            placeholder="Курьер"
            ariaLabel="Курьер"
          />
        </div>
        {shift?.opened ? (
          <span className="badge done">
            смена открыта ·{" "}
            {shift.openedAt
              ? new Date(shift.openedAt).toLocaleTimeString("ru-RU", {
                  hour: "2-digit",
                  minute: "2-digit",
                })
              : ""}
          </span>
        ) : shift?.closedAt ? (
          <span className="badge">смена закрыта</span>
        ) : (
          <span className="badge">смена не открыта</span>
        )}
        <button
          className={`btn ${shift?.opened ? "outline" : "soft"}`}
          disabled={!activeCourierId}
          onClick={() => void toggleShift()}
        >
          {shift?.opened ? "Закрыть смену" : "Открыть смену"}
        </button>
      </div>

      {!activeCourierId ? (
        <Empty
          title="Нет курьеров"
          text="Добавьте сотрудника с ролью «Курьер», чтобы вести кассу и зарплату."
        />
      ) : (
        <>
          <div className="stat-grid">
            <div className="stat">
              <span className="label">Доставлено заказов</span>
              <span className="val">{cash.delivered}</span>
              <span className="sub">
                из {orders.length} {ordersWord(orders.length)} на день
              </span>
            </div>
            <div className="stat">
              <span className="label">Бутылей доставлено</span>
              <span className="val">{cash.bottles}</span>
              <span className="sub">без учёта заказов «только помпа»</span>
            </div>
            <div className="stat">
              <span className="label">Наличные в кассе</span>
              <span className="val">
                {money(cash.cash).replace(" ₽", "")} ₽
              </span>
              <span className="sub">
                наличные + залоги {money(cash.deposits)} − траты{" "}
                {money(cash.expenses)}
              </span>
            </div>
            <div className="stat">
              <span className="label">Безнал</span>
              <span className="val">
                {money(cash.cashless).replace(" ₽", "")} ₽
              </span>
              <span className="sub">карта, перевод</span>
            </div>
            <div className="stat">
              <span className="label">Терминал</span>
              <span className="val">
                {money(cash.terminal).replace(" ₽", "")} ₽
              </span>
              <span className="sub">оплата картой при получении</span>
            </div>
            <div className="stat">
              <span className="label">Траты за день</span>
              <span className="val">
                {money(cash.expenses).replace(" ₽", "")} ₽
              </span>
              <span className="sub">{expenses.length} записей</span>
            </div>
            <div className="stat">
              <span className="label">Зарплата</span>
              <span className="val">
                {money(cash.salary).replace(" ₽", "")} ₽
              </span>
              <span className="sub">
                {cash.bottles} бут. × {Number(courier?.ratePerBottle) || 0} ₽ −
                вычеты{" "}
                {money(
                  cash.salary +
                    cash.bottles * (Number(courier?.ratePerBottle) || 0) -
                    cash.salary,
                )}
              </span>
            </div>
            <div className="stat accent">
              <span className="label">К сдаче</span>
              <span className="val">
                {money(cash.toHandOver).replace(" ₽", "")} ₽
              </span>
              <span className="sub">касса − зарплата</span>
            </div>
          </div>

          <div
            className="split-2"
            style={{ gridTemplateColumns: "minmax(0, 1fr) minmax(0, 1fr)" }}
          >
            <div className="panel">
              <div className="panel-head">
                <div className="panel-title grow">
                  Траты · {fmtDateRu(date)}
                </div>
                <span className="chip accent">{money(cash.expenses)}</span>
              </div>
              <div className="col gap8">
                <div className="row gap6">
                  <input
                    className="input sm"
                    style={{ width: 110 }}
                    placeholder="Сумма, ₽"
                    inputMode="decimal"
                    value={expAmount}
                    onChange={(e) => setExpAmount(e.target.value)}
                  />
                  <input
                    className="input sm grow"
                    placeholder="На что потрачено"
                    value={expPurpose}
                    onChange={(e) => setExpPurpose(e.target.value)}
                  />
                  <button
                    className="btn sm primary"
                    onClick={() => void addExpense()}
                    disabled={busy === "expense" || !expAmount}
                  >
                    <Plus size={14} /> Добавить
                  </button>
                </div>
                {expenses.length === 0 ? (
                  <div className="small dim">Трат за этот день нет.</div>
                ) : (
                  <div className="table-wrap">
                    <table className="table">
                      <thead>
                        <tr>
                          <th>Назначение</th>
                          <th className="num">Сумма</th>
                          <th style={{ width: 44 }} />
                        </tr>
                      </thead>
                      <tbody>
                        {expenses.map((e) => (
                          <tr key={e.id}>
                            <td>{e.purpose || "—"}</td>
                            <td className="num strong">{money(e.amount)}</td>
                            <td>
                              <button
                                className="iconbtn"
                                title="Удалить трату"
                                onClick={() => void deleteExpense(e)}
                              >
                                <Trash2 size={15} />
                              </button>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </div>
            </div>

            <div className="panel">
              <div className="panel-head">
                <div className="panel-title grow">
                  Вычеты · {fmtDateRu(date)}
                </div>
                <span className="chip">
                  {money(
                    deductions.reduce((s, x) => s + (Number(x.amount) || 0), 0),
                  )}
                </span>
              </div>
              <div className="col gap8">
                <div className="row gap6">
                  <input
                    className="input sm"
                    style={{ width: 110 }}
                    placeholder="Сумма, ₽"
                    inputMode="decimal"
                    value={dedAmount}
                    onChange={(e) => setDedAmount(e.target.value)}
                  />
                  <input
                    className="input sm grow"
                    placeholder="За что вычет"
                    value={dedNote}
                    onChange={(e) => setDedNote(e.target.value)}
                  />
                  <button
                    className="btn sm outline"
                    onClick={() => void addDeduction()}
                    disabled={busy === "deduction" || !dedAmount}
                  >
                    <Plus size={14} /> Добавить
                  </button>
                </div>
                {deductions.length === 0 ? (
                  <div className="small dim">
                    Вычетов за этот день нет. Вычеты уменьшают зарплату курьера.
                  </div>
                ) : (
                  <div className="table-wrap">
                    <table className="table">
                      <thead>
                        <tr>
                          <th>Причина</th>
                          <th className="num">Сумма</th>
                          <th style={{ width: 44 }} />
                        </tr>
                      </thead>
                      <tbody>
                        {deductions.map((d) => (
                          <tr key={d.id}>
                            <td>{d.note || "—"}</td>
                            <td className="num strong">{money(d.amount)}</td>
                            <td>
                              <button
                                className="iconbtn"
                                title="Удалить вычет"
                                onClick={() => void deleteDeduction(d)}
                              >
                                <Trash2 size={15} />
                              </button>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </div>
            </div>
          </div>

          <div className="panel">
            <div className="panel-head">
              <div className="panel-title grow">
                Доставленные заказы курьера · {courier?.name || "Курьер"}
              </div>
              <span className="chip">{deliveredOrders.length} зак.</span>
            </div>
            {deliveredOrders.length === 0 ? (
              <div className="small dim">
                Курьер ещё ничего не доставил за этот день.
              </div>
            ) : (
              <div className="table-wrap">
                <table className="table">
                  <thead>
                    <tr>
                      <th>Адрес</th>
                      <th>Оплата</th>
                      <th className="num">Бут.</th>
                      <th className="num">Сумма</th>
                      <th className="num">Залог</th>
                      <th>Доставлен</th>
                    </tr>
                  </thead>
                  <tbody>
                    {deliveredOrders.map((o) => (
                      <tr key={o.id}>
                        <td>{o.addressText}</td>
                        <td>
                          {o.payment === "cashless"
                            ? "Безнал"
                            : o.payment === "terminal"
                              ? "Терминал"
                              : "Наличные"}
                        </td>
                        <td className="num">{o.bottles || 0}</td>
                        <td className="num">{money(o.priceTotal)}</td>
                        <td className="num">{money(o.deposit)}</td>
                        <td>
                          {o.deliveredAt
                            ? new Date(o.deliveredAt).toLocaleTimeString(
                                "ru-RU",
                                { hour: "2-digit", minute: "2-digit" },
                              )
                            : "—"}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </div>

          <div className="panel">
            <div className="panel-head">
              <div className="panel-title grow">
                Все курьеры за {fmtDateRu(date)}
              </div>
            </div>
            <div className="table-wrap">
              <table className="table">
                <thead>
                  <tr>
                    <th>Курьер</th>
                    <th className="num">Доставлено</th>
                    <th className="num">Бут.</th>
                    <th className="num">Наличные</th>
                    <th className="num">Безнал</th>
                    <th className="num">Траты</th>
                    <th className="num">Зарплата</th>
                    <th className="num">К сдаче</th>
                  </tr>
                </thead>
                <tbody>
                  {couriers.map((c) => {
                    const cash2 = computeCourierCash(snap, c.id, date);
                    const active = c.id === activeCourierId;
                    return (
                      <tr
                        key={c.id}
                        style={
                          active
                            ? { background: "var(--accent-soft)" }
                            : undefined
                        }
                        onClick={() => setCourierId(c.id)}
                      >
                        <td className="strong">
                          {c.name || c.login || "Курьер"}
                        </td>
                        <td className="num">{cash2.delivered}</td>
                        <td className="num">{cash2.bottles}</td>
                        <td className="num">{money(cash2.cash)}</td>
                        <td className="num">
                          {money(cash2.cashless + cash2.terminal)}
                        </td>
                        <td className="num">{money(cash2.expenses)}</td>
                        <td className="num">{money(cash2.salary)}</td>
                        <td className="num strong">
                          {money(cash2.toHandOver)}
                        </td>
                      </tr>
                    );
                  })}
                  {couriers.length === 0 && (
                    <tr>
                      <td colSpan={8} className="dim">
                        Курьеров нет
                      </td>
                    </tr>
                  )}
                </tbody>
              </table>
            </div>
          </div>
        </>
      )}
    </div>
  );
}

// ==========================================================================
// Отчёты
// ==========================================================================
type Period = "day" | "week" | "month";

export function ReportsPage() {
  const st = useStore();
  const snap = st.snap as Snapshot;
  const settings = snap.settings || {};
  const holidays = useMemo(() => holidaysList(settings), [settings]);
  const today = todayStr();
  const [date, setDate] = useState(() => workday(today, holidays));
  const [period, setPeriod] = useState<Period>("week");

  const { start, end, days } = useMemo(() => {
    let s = date;
    if (period === "week") s = addDays(date, -6);
    if (period === "month") s = monthStart(date);
    const list: string[] = [];
    let d = s;
    for (let i = 0; i < 62 && d <= date; i++) {
      list.push(d);
      d = addDays(d, 1);
    }
    return { start: s, end: date, days: list };
  }, [date, period]);

  const users = useMemo(
    () => (snap.users || []).filter((u) => !u.deleted),
    [snap.users],
  );
  const couriers = useMemo(
    () => users.filter((u) => (u.roles || []).includes("courier")),
    [users],
  );
  const addresses = useMemo(
    () => (snap.addresses || []).filter((a) => !a.deleted),
    [snap.addresses],
  );
  const districts = useMemo(
    () => (snap.districts || []).filter((d) => !d.deleted),
    [snap.districts],
  );

  const orders = useMemo(
    () =>
      (snap.orders || []).filter(
        (o) =>
          !o.deleted &&
          o.status !== "cancelled" &&
          o.deliveryDate &&
          o.deliveryDate >= start &&
          o.deliveryDate <= end,
      ),
    [snap.orders, start, end],
  );
  const delivered = useMemo(
    () => orders.filter((o) => o.status === "delivered"),
    [orders],
  );
  const inWindow = (dateStr: string | undefined) =>
    !!dateStr && dateStr >= start && dateStr <= end;

  const sum = (list: Order[], f: (o: Order) => number | undefined) =>
    list.reduce((s, o) => s + (Number(f(o)) || 0), 0);
  const revenue = sum(orders, (o) => o.priceTotal);
  const deliveredRevenue = sum(delivered, (o) => o.priceTotal);
  const bottles = sum(delivered, (o) =>
    o.kind === "pump" ? 0 : Number(o.bottles) || 0,
  );
  const deposits = sum(delivered, (o) => Number(o.deposit) || 0);
  const cashOrders = delivered.filter((o) => (o.payment || "cash") === "cash");
  const cashlessOrders = delivered.filter((o) => o.payment === "cashless");
  const terminalOrders = delivered.filter((o) => o.payment === "terminal");
  const cashCollected = sum(cashOrders, (o) => o.priceTotal) + deposits;
  const expensesList = (snap.expenses || []).filter(
    (e) => !e.deleted && inWindow(e.date),
  );
  const expensesTotal = expensesList.reduce(
    (s, e) => s + (Number(e.amount) || 0),
    0,
  );
  const deductionsList: any[] = (snap.deductions || []).filter(
    (d: any) => !d.deleted && inWindow(d.date),
  );
  const deductionsTotal = deductionsList.reduce(
    (s: number, d: any) => s + (Number(d.amount) || 0),
    0,
  );
  const salaryTotal = delivered.reduce((s, o) => {
    if (o.kind === "pump") return s;
    const u = users.find((x) => x.id === o.courierId);
    return s + (Number(o.bottles) || 0) * (Number(u?.ratePerBottle) || 0);
  }, 0);
  const salaryNet = salaryTotal - deductionsTotal;
  const toHandOver = cashCollected - expensesTotal - salaryNet;

  const byDay = useMemo(() => {
    const map = new Map<
      string,
      { sum: number; count: number; delivered: number }
    >();
    for (const d of days) map.set(d, { sum: 0, count: 0, delivered: 0 });
    for (const o of orders) {
      const rec = o.deliveryDate ? map.get(o.deliveryDate) : undefined;
      if (!rec) continue;
      rec.sum += Number(o.priceTotal) || 0;
      rec.count++;
      if (o.status === "delivered") rec.delivered++;
    }
    return days.map((d) => ({
      date: d,
      ...(map.get(d) || { sum: 0, count: 0, delivered: 0 }),
    }));
  }, [days, orders]);
  const maxDaySum = Math.max(1, ...byDay.map((d) => d.sum));

  const byCourier = useMemo(() => {
    return couriers
      .map((c) => {
        const all = orders.filter((o) => o.courierId === c.id);
        const del = all.filter((o) => o.status === "delivered");
        const bottlesC = sum(del, (o) =>
          o.kind === "pump" ? 0 : Number(o.bottles) || 0,
        );
        const rev = sum(all, (o) => o.priceTotal);
        const exp = expensesList
          .filter((e) => e.userId === c.id)
          .reduce((s, e) => s + (Number(e.amount) || 0), 0);
        const ded = deductionsList
          .filter((d: any) => d.userId === c.id)
          .reduce((s: number, d: any) => s + (Number(d.amount) || 0), 0);
        const salary = Math.max(
          0,
          bottlesC * (Number(c.ratePerBottle) || 0) - ded,
        );
        const cashC =
          sum(
            del.filter((o) => (o.payment || "cash") === "cash"),
            (o) => o.priceTotal,
          ) + sum(del, (o) => Number(o.deposit) || 0);
        return {
          id: c.id,
          name: c.name || c.login || "Курьер",
          orders: all.length,
          delivered: del.length,
          bottles: bottlesC,
          revenue: rev,
          expenses: exp,
          deductions: ded,
          salary,
          toHandOver: cashC - exp - salary,
        };
      })
      .sort((a, b) => b.revenue - a.revenue);
  }, [couriers, orders, expensesList, deductionsList]);

  const byDistrict = useMemo(() => {
    const map = new Map<
      string,
      { orders: number; delivered: number; bottles: number; revenue: number }
    >();
    for (const o of orders) {
      const d = orderDistrict(o, addresses, districts).trim() || "Без района";
      const rec = map.get(d) || {
        orders: 0,
        delivered: 0,
        bottles: 0,
        revenue: 0,
      };
      rec.orders++;
      if (o.status === "delivered") {
        rec.delivered++;
        if (o.kind !== "pump") rec.bottles += Number(o.bottles) || 0;
      }
      rec.revenue += Number(o.priceTotal) || 0;
      map.set(d, rec);
    }
    return Array.from(map.entries())
      .map(([name, v]) => ({ name, ...v }))
      .sort((a, b) => b.revenue - a.revenue);
  }, [orders, addresses, districts]);

  const periodLabel =
    period === "day"
      ? fmtDateRu(date)
      : period === "week"
        ? `${fmtShort(start)} — ${fmtDateRu(end)}`
        : `${fmtDateRu(start)} — ${fmtDateRu(end)}`;

  return (
    <div className="col gap14">
      <div className="toolbar">
        <div className="seg">
          <button
            className={period === "day" ? "on" : ""}
            onClick={() => setPeriod("day")}
          >
            День
          </button>
          <button
            className={period === "week" ? "on" : ""}
            onClick={() => setPeriod("week")}
          >
            Неделя
          </button>
          <button
            className={period === "month" ? "on" : ""}
            onClick={() => setPeriod("month")}
          >
            Месяц
          </button>
        </div>
        <label
          className="date-chip pick"
          style={{
            width: "auto",
            minWidth: 140,
            flexDirection: "row",
            gap: 8,
            padding: "0 12px",
          }}
        >
          <CalendarDays size={16} />
          <span className="strong">{fmtDateRu(date)}</span>
          <input
            type="date"
            value={date}
            onChange={(e) => e.target.value && setDate(e.target.value)}
          />
        </label>
        <span className="chip accent">{periodLabel}</span>
        <span className="spacer" />
        <span className="small dim">
          Заказов в периоде: {orders.length} · доставлено {delivered.length}
        </span>
      </div>

      <div className="stat-grid cols5">
        <div className="stat">
          <span className="label">Сумма заказов</span>
          <span className="val">{money(revenue)}</span>
          <span className="sub">доставлено на {money(deliveredRevenue)}</span>
        </div>
        <div className="stat">
          <span className="label">Доставлено бутылей</span>
          <span className="val">{bottles}</span>
          <span className="sub">
            {delivered.length} заказов · средний чек{" "}
            {delivered.length
              ? money(deliveredRevenue / delivered.length)
              : "—"}
          </span>
        </div>
        <div className="stat">
          <span className="label">Наличные + залоги</span>
          <span className="val">{money(cashCollected)}</span>
          <span className="sub">
            безнал {money(sum(cashlessOrders, (o) => o.priceTotal))} · терминал{" "}
            {money(sum(terminalOrders, (o) => o.priceTotal))}
          </span>
        </div>
        <div className="stat">
          <span className="label">Траты и зарплата</span>
          <span className="val">{money(expensesTotal + salaryNet)}</span>
          <span className="sub">
            траты {money(expensesTotal)} · зарплата {money(salaryNet)}
          </span>
        </div>
        <div className="stat soft">
          <span className="label">К сдаче</span>
          <span className="val">{money(toHandOver)}</span>
          <span className="sub">касса − траты − зарплата</span>
        </div>
      </div>

      <div className="panel">
        <div className="panel-head">
          <div className="panel-title grow">По дням · сумма заказов</div>
          <span className="small dim">максимум {money(maxDaySum)}</span>
        </div>
        <div className="report-bars">
          {byDay.map((d) => (
            <div
              key={d.date}
              className="report-bar-wrap"
              title={`${fmtDateRu(d.date)}: ${money(d.sum)} · ${d.count} зак. · доставлено ${d.delivered}`}
            >
              <div className="report-bar-val small num">
                {d.sum ? Math.round(d.sum / 1000) + "к" : ""}
              </div>
              <div className="report-bar-track">
                <div
                  className={`report-bar ${d.sum ? "" : "zero"}`}
                  style={{
                    height: `${Math.max(d.sum ? 4 : 0, Math.round((d.sum / maxDaySum) * 100))}%`,
                  }}
                />
              </div>
              <div className="report-bar-label small dim">
                {period === "month"
                  ? fmtShort(d.date)
                  : `${fmtShort(d.date)} ${weekdayLabel(d.date)}`}
              </div>
            </div>
          ))}
        </div>
      </div>

      <div className="panel">
        <div className="panel-head">
          <div className="panel-title grow">По курьерам</div>
        </div>
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>Курьер</th>
                <th className="num">Заказов</th>
                <th className="num">Доставлено</th>
                <th className="num">Бут.</th>
                <th className="num">Сумма</th>
                <th className="num">Траты</th>
                <th className="num">Вычеты</th>
                <th className="num">Зарплата</th>
                <th className="num">К сдаче</th>
              </tr>
            </thead>
            <tbody>
              {byCourier.map((c) => (
                <tr key={c.id}>
                  <td className="strong">{c.name}</td>
                  <td className="num">{c.orders}</td>
                  <td className="num">{c.delivered}</td>
                  <td className="num">{c.bottles}</td>
                  <td className="num">{money(c.revenue)}</td>
                  <td className="num">{money(c.expenses)}</td>
                  <td className="num">{money(c.deductions)}</td>
                  <td className="num">{money(c.salary)}</td>
                  <td className="num strong">{money(c.toHandOver)}</td>
                </tr>
              ))}
              {byCourier.length === 0 && (
                <tr>
                  <td colSpan={9} className="dim">
                    Курьеров нет
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      </div>

      <div className="panel">
        <div className="panel-head">
          <div className="panel-title grow">По районам</div>
        </div>
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>Район</th>
                <th className="num">Заказов</th>
                <th className="num">Доставлено</th>
                <th className="num">Бут.</th>
                <th className="num">Сумма</th>
                <th>Доля по сумме</th>
              </tr>
            </thead>
            <tbody>
              {byDistrict.map((d) => {
                const share =
                  revenue > 0 ? Math.round((d.revenue / revenue) * 100) : 0;
                return (
                  <tr key={d.name}>
                    <td className="strong">{d.name}</td>
                    <td className="num">{d.orders}</td>
                    <td className="num">{d.delivered}</td>
                    <td className="num">{d.bottles}</td>
                    <td className="num">{money(d.revenue)}</td>
                    <td>
                      <div className="row gap8">
                        <div className="share-track">
                          <div
                            className="share-fill"
                            style={{ width: `${share}%` }}
                          />
                        </div>
                        <span className="small num dim">{share}%</span>
                      </div>
                    </td>
                  </tr>
                );
              })}
              {byDistrict.length === 0 && (
                <tr>
                  <td colSpan={6} className="dim">
                    Нет заказов за период
                  </td>
                </tr>
              )}
            </tbody>
          </table>
        </div>
      </div>
      <div className="small dim">
        Подсказка: тарифы, залог и цена помпы задаются в «Настройках»; зарплата
        считается по ставке курьера за бутыль, вычеты уменьшают её.
      </div>
    </div>
  );
}
