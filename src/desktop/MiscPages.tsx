import React, { useCallback, useEffect, useMemo, useState } from "react";
import {
  CheckCircle2,
  History,
  Phone,
  PhoneMissed,
  PhoneIncoming,
  RefreshCw,
  Search,
  ShieldCheck,
} from "lucide-react";
import type { CallItem, Snapshot } from "../api";
import {
  callPhoneKey,
  fmtDateTime,
  fmtDateRu,
  fmtTime,
  money,
  todayStr,
  addDays,
} from "../logic";
import { useStore } from "../store";
import { Empty, Select, WaitDots } from "../ui";

// ==========================================================================
// Звонки
// ==========================================================================
export function CallsPage() {
  const st = useStore();
  const snap = st.snap as Snapshot;
  const calls = (snap.calls || []).filter((c) => !c.deleted) as CallItem[];
  const [search, setSearch] = useState("");
  const [busy, setBusy] = useState(false);
  const [onlyUnprocessed, setOnlyUnprocessed] = useState(false);

  const filtered = useMemo(() => {
    const q = String(search || "")
      .trim()
      .toLowerCase()
      .replace(/ё/g, "е");
    const digits = q.replace(/\D/g, "");
    return calls
      .filter((c) => {
        if (onlyUnprocessed && !(c.type === "missed" && !c.processed))
          return false;
        if (!q) return true;
        const hay = `${c.name || ""} ${c.phone || ""} ${c.userName || ""}`
          .toLowerCase()
          .replace(/ё/g, "е");
        if (hay.includes(q)) return true;
        if (
          digits.length >= 3 &&
          callPhoneKey(c.phone).includes(digits.slice(-10))
        )
          return true;
        return false;
      })
      .slice()
      .sort((a, b) => Number(b.incomingAt || 0) - Number(a.incomingAt || 0));
  }, [calls, search, onlyUnprocessed]);

  const refresh = async () => {
    if (busy) return;
    setBusy(true);
    try {
      const state = await st.call<any>("refresh_calls");
      if (state && state.hasOwnProperty("snapshot")) st.applyState(state);
      st.toast("История звонков обновлена");
    } catch {
      st.toast("Не удалось обновить звонки");
    } finally {
      setBusy(false);
    }
  };

  const callLabel = (c: CallItem): string => {
    if (c.type === "missed") return c.processed ? "заказ принят" : "пропущен";
    if (c.type === "answered") return "отвечен";
    return c.type || "звонок";
  };

  return (
    <div className="col gap12">
      <div className="toolbar">
        <div className="input-wrap" style={{ width: 300 }}>
          <Search size={16} />
          <input
            className="input"
            placeholder="Поиск по имени, номеру, сотруднику"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
        </div>
        <label className="check">
          <input
            type="checkbox"
            checked={onlyUnprocessed}
            onChange={(e) => setOnlyUnprocessed(e.target.checked)}
          />
          Только необработанные пропущенные
        </label>
        <span className="spacer" />
        <span className="small dim">Всего звонков: {calls.length}</span>
        <button
          className="btn outline"
          onClick={() => void refresh()}
          disabled={busy}
        >
          <RefreshCw size={15} className={busy ? "spin" : ""} /> Обновить
        </button>
      </div>
      <div className="alert">
        Общая история звонков: пропущенные звонки попадают сюда после перезвона
        клиенту (от 10 секунд) или отметки «Заказ принят» в приложении Android.
        Новые заказы из звонков создаются на устройстве диспетчера во вкладке
        «Звонки» (Android).
      </div>
      {filtered.length === 0 ? (
        <div className="card">
          <Empty
            icon={<Phone size={20} />}
            title="Звонков нет"
            text={
              calls.length
                ? "Измените фильтр или поиск."
                : "Звонки появятся здесь после синхронизации с Android-устройств."
            }
          />
        </div>
      ) : (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th style={{ width: 44 }} />
                <th>Время</th>
                <th>Телефон</th>
                <th>Контакт</th>
                <th>Тип</th>
                <th className="num">Длительность</th>
                <th>Сотрудник</th>
                <th>Статус</th>
              </tr>
            </thead>
            <tbody>
              {filtered.map((c, i) => {
                const missed = c.type === "missed" && !c.processed;
                return (
                  <tr key={`${c.id || i}`}>
                    <td>
                      <span
                        className="row center"
                        style={{
                          width: 28,
                          height: 28,
                          borderRadius: 9,
                          background: missed
                            ? "var(--danger-soft)"
                            : c.type === "answered"
                              ? "var(--ok-soft)"
                              : "var(--surface-3)",
                          color: missed
                            ? "var(--danger)"
                            : c.type === "answered"
                              ? "var(--ok)"
                              : "var(--ink-2)",
                        }}
                      >
                        {missed ? (
                          <PhoneMissed size={14} />
                        ) : (
                          <PhoneIncoming size={14} />
                        )}
                      </span>
                    </td>
                    <td className="num" title={fmtDateTime(c.incomingAt)}>
                      {fmtDateRu(
                        new Date(c.incomingAt).toISOString().slice(0, 10),
                      )}{" "}
                      {fmtTime(c.incomingAt)}
                    </td>
                    <td className="strong num">{c.phone || "—"}</td>
                    <td>
                      {c.name || <span className="dim">без подписи</span>}
                    </td>
                    <td>{callLabel(c)}</td>
                    <td className="num">
                      {c.durationSec ? `${c.durationSec} с` : "—"}
                    </td>
                    <td>{c.userName || "—"}</td>
                    <td>
                      {missed ? (
                        <span className="badge cancel">ждёт перезвона</span>
                      ) : c.type === "missed" && c.processed ? (
                        <span className="badge done">
                          <CheckCircle2 size={12} /> заказ принят
                        </span>
                      ) : (
                        <span className="badge sent">в истории</span>
                      )}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

// ==========================================================================
// История доставленных заказов
// ==========================================================================
export function HistoryPage() {
  const st = useStore();
  const [orders, setOrders] = useState<any[]>([]);
  const [loading, setLoading] = useState(true);
  const [search, setSearch] = useState("");
  const [from, setFrom] = useState(addDays(todayStr(), -30));
  const [to, setTo] = useState(todayStr());
  const snap = st.snap as Snapshot;
  const users = useMemo(
    () => (snap.users || []).filter((u) => !u.deleted),
    [snap.users],
  );

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await st.call<any>("refresh_history");
      setOrders(Array.isArray(res?.orders) ? res.orders : []);
    } catch {
      setOrders([]);
    } finally {
      setLoading(false);
    }
  }, [st]);

  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const filtered = useMemo(() => {
    const q = String(search || "")
      .toLowerCase()
      .replace(/ё/g, "е")
      .trim();
    return orders
      .filter((o) => {
        const d = String(o.deliveryDate || "");
        if (from && d < from) return false;
        if (to && d > to) return false;
        if (!q) return true;
        return [o.addressText, o.phone, o.note, o.district]
          .join(" ")
          .toLowerCase()
          .replace(/ё/g, "е")
          .includes(q);
      })
      .slice()
      .sort(
        (a, b) =>
          String(b.deliveryDate).localeCompare(String(a.deliveryDate)) ||
          (Number(b.deliveredAt) || 0) - (Number(a.deliveredAt) || 0),
      );
  }, [orders, search, from, to]);

  const totalSum = filtered.reduce(
    (s, o) => s + (Number(o.priceTotal) || 0),
    0,
  );
  const totalBottles = filtered.reduce(
    (s, o) => s + (Number(o.bottles) || 0),
    0,
  );

  return (
    <div className="col gap12">
      <div className="toolbar">
        <div className="input-wrap" style={{ width: 260 }}>
          <Search size={16} />
          <input
            className="input"
            placeholder="Адрес, телефон, примечание"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
        </div>
        <label className="row gap6 small muted">
          с{" "}
          <input
            className="input sm"
            type="date"
            style={{ width: 150 }}
            value={from}
            onChange={(e) => setFrom(e.target.value)}
          />
        </label>
        <label className="row gap6 small muted">
          по{" "}
          <input
            className="input sm"
            type="date"
            style={{ width: 150 }}
            value={to}
            onChange={(e) => setTo(e.target.value)}
          />
        </label>
        <button
          className="btn ghost sm"
          onClick={() => {
            setFrom(addDays(todayStr(), -30));
            setTo(todayStr());
          }}
        >
          За 30 дней
        </button>
        <span className="spacer" />
        <span className="small dim">
          {filtered.length} заказов · {totalBottles} бут. · {money(totalSum)}
        </span>
        <button
          className="btn outline sm"
          onClick={() => void load()}
          disabled={loading}
        >
          <RefreshCw size={14} className={loading ? "spin" : ""} /> Обновить
        </button>
      </div>
      {loading && orders.length === 0 ? (
        <div className="card">
          <Empty title="Собираю историю…" />
        </div>
      ) : filtered.length === 0 ? (
        <div className="card">
          <Empty
            icon={<History size={20} />}
            title="Доставленных заказов нет"
            text="История собирается из локального снимка доставленных заказов. Измените период или дождитесь синхронизации."
          />
        </div>
      ) : (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>Доставка</th>
                <th>Адрес</th>
                <th>Курьер</th>
                <th className="num">Бут.</th>
                <th>Оплата</th>
                <th className="num">Сумма</th>
                <th>Доставлен</th>
              </tr>
            </thead>
            <tbody>
              {filtered.map((o) => {
                const courier = users.find((u) => u.id === o.courierId);
                return (
                  <tr key={o.id}>
                    <td className="num">{fmtDateRu(o.deliveryDate)}</td>
                    <td>
                      <div className="strong">{o.addressText}</div>
                      {o.note && (
                        <div
                          className="small dim ellipsis"
                          style={{ maxWidth: 360 }}
                        >
                          {o.note}
                        </div>
                      )}
                    </td>
                    <td>{courier?.name || "—"}</td>
                    <td className="num">{o.bottles || 0}</td>
                    <td>
                      {o.payment === "cashless"
                        ? "Безнал"
                        : o.payment === "terminal"
                          ? "Терминал"
                          : "Наличные"}
                    </td>
                    <td className="num">{money(o.priceTotal)}</td>
                    <td className="num">
                      {o.deliveredAt ? fmtDateTime(o.deliveredAt) : "—"}
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

// ==========================================================================
// Аудит
// ==========================================================================
const ACTION_LABELS: Record<string, string> = {
  create: "создание",
  update: "изменение",
  delete: "удаление",
  save: "сохранение",
  merge: "объединение",
};

const ENTITY_LABELS: Record<string, string> = {
  order: "Заказ",
  address: "Адрес",
  address_merge: "Слияние адресов",
  district: "Район",
  pump: "Помпа",
  expense: "Трата",
  deduction: "Вычет",
  shift: "Смена",
  setting: "Настройка",
};

export function AuditPage() {
  const st = useStore();
  const [rows, setRows] = useState<any[]>([]);
  const [loading, setLoading] = useState(true);
  const [filter, setFilter] = useState("all");

  const load = useCallback(async () => {
    setLoading(true);
    try {
      const res = await st.call<any>("audit_log");
      setRows(Array.isArray(res?.audit) ? res.audit : []);
    } catch {
      setRows([]);
    } finally {
      setLoading(false);
    }
  }, [st]);

  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const entities = useMemo(
    () => Array.from(new Set(rows.map((r) => String(r.entity)))),
    [rows],
  );
  const filtered =
    filter === "all" ? rows : rows.filter((r) => r.entity === filter);

  return (
    <div className="col gap12">
      <div className="toolbar">
        <div style={{ width: 220 }}>
          <Select
            value={filter}
            options={[
              { value: "all", label: "Все сущности" },
              ...entities.map((e) => ({
                value: e,
                label: ENTITY_LABELS[e] || e,
              })),
            ]}
            onChange={setFilter}
          />
        </div>
        <span className="spacer" />
        <span className="small dim">
          Последние {rows.length} записей локального журнала (на этом
          устройстве)
        </span>
        <button
          className="btn outline sm"
          onClick={() => void load()}
          disabled={loading}
        >
          <RefreshCw size={14} className={loading ? "spin" : ""} /> Обновить
        </button>
      </div>
      {filtered.length === 0 ? (
        <div className="card">
          <Empty
            icon={<ShieldCheck size={20} />}
            title="Записей нет"
            text="Локальный журнал заполняется при синхронизации операций: создания, изменения и удаления заказов, адресов, трат и настроек."
          />
        </div>
      ) : (
        <div className="table-wrap">
          <table className="table">
            <thead>
              <tr>
                <th>Время</th>
                <th>Сотрудник</th>
                <th>Действие</th>
                <th>Сущность</th>
                <th>Объект</th>
                <th>Детали</th>
              </tr>
            </thead>
            <tbody>
              {filtered.map((r, i) => (
                <tr key={i}>
                  <td className="num" style={{ whiteSpace: "nowrap" }}>
                    {fmtDateTime(r.at)}
                  </td>
                  <td>{r.userName || "—"}</td>
                  <td>{ACTION_LABELS[r.action] || r.action || "—"}</td>
                  <td>{ENTITY_LABELS[r.entity] || r.entity}</td>
                  <td
                    className="small dim"
                    style={{ maxWidth: 240, overflowWrap: "anywhere" }}
                  >
                    {r.entityId || "—"}
                  </td>
                  <td>{r.details || "—"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
