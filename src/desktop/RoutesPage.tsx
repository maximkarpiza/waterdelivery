import React, {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import L from "leaflet";
import "leaflet/dist/leaflet.css";
import {
  ArrowDown,
  ArrowUp,
  Check,
  MapPin,
  Plus,
  Route,
  Save,
  Search,
  Trash2,
  X,
} from "lucide-react";
import type { Mutation, Order, Snapshot } from "../api";
import {
  addDays,
  fmtDateRu,
  fmtShort,
  holidaysList,
  money,
  normAddr,
  orderDistrict,
  todayStr,
  workday,
} from "../logic";
import { useStore } from "../store";
import {
  Alert,
  Empty,
  Field,
  Modal,
  Select,
  WaitDots,
  type SelectOption,
} from "../ui";

interface Row {
  number: string;
  index?: number;
  extra?: boolean;
  address: string;
  query?: string;
  qty: number;
  lat: number;
  lon: number;
  label?: string;
  status: string;
  note?: string;
  legDuration?: number;
  legDistance?: number;
  sameVisit?: boolean;
}
interface Point {
  lat: number;
  lon: number;
  label: string;
}
interface PlanResult {
  start?: Point | null;
  end?: Point | null;
  rows?: Row[] | null;
  remaining?: any[] | null;
  totalTime?: number;
  totalDist?: number;
  geometry?: { lat: number; lon: number }[] | null;
  message?: string;
  ok?: boolean;
  error?: string;
}
interface PlannedRun {
  id: string;
  start: string;
  end: string;
  city: string;
  result: PlanResult;
  usedOrderIds: string[];
  color: string;
}

const COLORS = [
  "#0f66d0",
  "#0b8a6a",
  "#8a4bd8",
  "#c26a12",
  "#c0392b",
  "#0b7c8a",
];

interface ManualAddress {
  id: string;
  address: string;
  qty: number;
}

function parseManualAddresses(text: string): ManualAddress[] {
  const out: ManualAddress[] = [];
  const seen = new Set<string>();
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    if (!line || line.startsWith("#")) continue;
    let address = line;
    let qty = 1;
    const m = line.match(/^(.*?)\s*[|;]\s*(\d+)\s*$/);
    if (m && m[1].trim()) {
      address = m[1].trim();
      qty = Math.max(1, Math.round(Number(m[2])) || 1);
    }
    const id = `manual:${address}`;
    if (seen.has(id)) continue;
    seen.add(id);
    out.push({ id, address, qty });
  }
  return out;
}

export function RoutesPage() {
  const st = useStore();
  const snap = st.snap as Snapshot;
  const settings = snap.settings || {};
  const holidays = useMemo(() => holidaysList(settings), [settings]);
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
  const today = todayStr();

  const places = useMemo<string[]>(() => {
    try {
      const v = JSON.parse(settings.places || "[]");
      return Array.isArray(v) ? v.map(String).filter(Boolean) : [];
    } catch {
      return [];
    }
  }, [settings.places]);

  const [date, setDate] = useState<string>(() => workday(today, holidays));
  const [courierId, setCourierId] = useState("");
  const city = String(settings.city || "Донецк").trim();
  const [start, setStart] = useState(places[0] || "");
  const [end, setEnd] = useState("");
  const [load, setLoad] = useState("40");
  const [groupRadius, setGroupRadius] = useState<number>(
    () => Number(settings.group_radius) || 100,
  );
  const [returnToDepot, setReturnToDepot] = useState(true);
  const [runs, setRuns] = useState<PlannedRun[]>([]);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [manualText, setManualText] = useState<string>(() => {
    try {
      return localStorage.getItem("wd_routes_manual") || "";
    } catch {
      return "";
    }
  });
  const manualPoints = useMemo(
    () => parseManualAddresses(manualText),
    [manualText],
  );
  useEffect(() => {
    try {
      localStorage.setItem("wd_routes_manual", manualText);
    } catch {
      /* ignore */
    }
  }, [manualText]);
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");
  const [applied, setApplied] = useState(false);
  const [applyBusy, setApplyBusy] = useState(false);
  const [clarify, setClarify] = useState<{ runId: string; row: Row } | null>(
    null,
  );
  const [clarifyQuery, setClarifyQuery] = useState("");
  const [clarifyPoints, setClarifyPoints] = useState<Point[]>([]);
  const [clarifyBusy, setClarifyBusy] = useState(false);

  // доступные заказы дня
  const dayOrders = useMemo(
    () =>
      allOrders
        .filter(
          (o) =>
            o.deliveryDate === date &&
            o.status !== "cancelled" &&
            ["new", "assigned"].includes(o.status || "new"),
        )
        .filter((o) => !courierId || !o.courierId || o.courierId === courierId)
        .slice()
        .sort((a, b) =>
          String(a.addressText || "").localeCompare(
            String(b.addressText || ""),
            "ru",
          ),
        ),
    [allOrders, date, courierId],
  );
  const usedIds = useMemo(() => {
    const s = new Set<string>();
    for (const r of runs) for (const id of r.usedOrderIds) s.add(id);
    return s;
  }, [runs]);

  // при смене дня/курьера сбрасываем рейсы и выбор
  useEffect(() => {
    setRuns([]);
    setNotice("");
    setError("");
    setApplied(false);
    setSelectedIds(new Set(dayOrders.map((o) => o.id)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [date, courierId]);

  const toggleOrder = (id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const addressOf = (o: Order): string => {
    const direct = String(o.addressText || "").trim();
    if (direct) return direct;
    const a = addresses.find((x) => x.id === o.addressId);
    return a ? a.canonical : "";
  };

  const todoOrders = dayOrders.filter(
    (o) => selectedIds.has(o.id) && !usedIds.has(o.id),
  );
  const todoManual = manualPoints.filter((p) => !usedIds.has(p.id));
  const todoCount = todoOrders.length + todoManual.length;

  const syncSettings = async () => {
    try {
      await st.call("rs_save_settings", {
        geoapifyKey: String(settings.geoapify_key || "").trim(),
        groupRadius: Number(settings.group_radius) || 100,
        returnToDepot,
        places,
      });
    } catch {
      /* ignore */
    }
  };

  const buildRun = async () => {
    setError("");
    setNotice("");
    if (!start.trim()) {
      setError("Укажите адрес начала рейса");
      return;
    }
    if (!todoCount) {
      setError(
        runs.length
          ? "Все выбранные заказы и свои адреса уже распределены по рейсам"
          : "Отметьте хотя бы один заказ или впишите свой адрес",
      );
      return;
    }
    const loadNum = Math.max(1, Math.round(Number(load) || 0));
    setBusy(true);
    try {
      await syncSettings();
      const req = {
        orders: [
          ...todoOrders.map((o) => ({
            address: addressOf(o).trim(),
            qty: Math.max(1, Number(o.bottles) || 1),
            number: o.id,
            index: 0,
            extra: false,
          })),
          ...todoManual.map((p) => ({
            address: p.address.trim(),
            qty: p.qty,
            number: p.id,
            index: 0,
            extra: true,
          })),
        ],
        start: start.trim(),
        end: end.trim() || start.trim(),
        load: loadNum,
        city: city.trim(),
        overrides: null,
        groupRadius,
      };
      const res = await st.call<PlanResult>("rs_plan_run", req);
      if (res.ok === false || res.error) {
        setError(res.error || res.message || "Не удалось построить рейс");
        return;
      }
      const rows = res.rows || [];
      if (!rows.length) {
        setError(res.message || "Рейс не построен");
        return;
      }
      const okRows = rows.filter((r) => r.status === "ok");
      if (!okRows.length) {
        setError(
          res.message ||
            "Ни один адрес не распознан — уточните адреса в заказах",
        );
        return;
      }
      const run: PlannedRun = {
        id: `run-${Date.now()}`,
        start: req.start,
        end: req.end,
        city: req.city,
        result: res,
        usedOrderIds: rows.filter((r) => r.number).map((r) => r.number),
        color: COLORS[runs.length % COLORS.length],
      };
      setRuns((prev) => [...prev, run]);
      setApplied(false);
      const left = todoCount - rows.filter((r) => r.number).length;
      setNotice(
        `Рейс ${runs.length + 1} готов: ${okRows.length} останов(ок).${left > 0 ? ` Осталось заказов: ${left}.` : ""}`,
      );
      if (left > 0) {
        setStart(req.end);
        setEnd(req.start);
      }
    } catch (e: any) {
      setError(String(e?.message || e || "Ошибка запроса"));
    } finally {
      setBusy(false);
    }
  };

  const reorderRun = async (runId: string, nextRows: Row[]) => {
    const run = runs.find((r) => r.id === runId);
    if (!run) return;
    try {
      const res = await st.call<PlanResult>("rs_reorder_run", {
        rows: nextRows,
        start: run.start,
        end: run.end,
        city: run.city,
        overrides: null,
        groupRadius,
      });
      const rows = res.rows || [];
      if (!rows.length) {
        setError(res.message || "Не удалось пересчитать порядок");
        return;
      }
      setRuns((prev) =>
        prev.map((r) => (r.id === runId ? { ...r, result: res } : r)),
      );
      setApplied(false);
      if (res.message) setNotice(res.message);
    } catch (e: any) {
      setError(String(e?.message || e));
    }
  };

  const moveRow = (run: PlannedRun, idx: number, dir: -1 | 1) => {
    const rows = (run.result.rows || []).slice();
    const okIdx = rows
      .map((r, i) => ({ r, i }))
      .filter((x) => x.r.status === "ok");
    const pos = okIdx.findIndex((x) => x.i === idx);
    const target = pos + dir;
    if (pos < 0 || target < 0 || target >= okIdx.length) return;
    const i1 = okIdx[pos].i;
    const i2 = okIdx[target].i;
    const tmp = rows[i1];
    rows[i1] = rows[i2];
    rows[i2] = tmp;
    void reorderRun(run.id, rows);
  };

  const removeRun = (runId: string) => {
    setRuns((prev) => prev.filter((r) => r.id !== runId));
    setApplied(false);
    setNotice("");
  };

  const applyPlan = async () => {
    if (applyBusy || !runs.length) return;
    const now = Date.now();
    let seq = 0;
    let tick = 0;
    const items: Mutation[] = [];
    const planned = new Set<string>();
    for (const run of runs) {
      for (const row of run.result.rows || []) {
        if (row.status !== "ok") continue;
        const o = allOrders.find((x) => x.id === row.number);
        if (!o) continue;
        seq++;
        planned.add(o.id);
        const data: Record<string, any> = {
          ...o,
          routeSeq: seq,
          updatedAt: now + tick++,
        };
        if (courierId) {
          data.courierId = courierId;
          data.status = "assigned";
        } else if ((o.status || "new") === "new") {
          data.status = "assigned";
        }
        if (
          row.address &&
          normAddr(row.address) !== normAddr(o.addressText || "")
        )
          data.addressText = row.address;
        items.push({ entity: "order", data });
      }
    }
    if (!items.length) {
      setError("Нет распознанных остановок для применения");
      return;
    }
    setApplyBusy(true);
    try {
      await st.mutateBatch(items);
      setApplied(true);
      setError("");
      st.toast(
        `Маршрут применён: ${items.length} заказ(ов)${courierId ? " · курьер назначен" : ""}`,
      );
    } catch {
      setError("Не удалось применить маршрут");
    } finally {
      setApplyBusy(false);
    }
  };

  // ---------- карта ----------
  const mapElRef = useRef<HTMLDivElement | null>(null);
  const mapRef = useRef<L.Map | null>(null);
  const layerRef = useRef<L.LayerGroup | null>(null);
  useEffect(() => {
    if (!mapElRef.current || mapRef.current) return;
    const map = L.map(mapElRef.current, {
      zoomControl: true,
      attributionControl: true,
    }).setView([48.0, 37.8], 12);
    L.tileLayer("https://{s}.tile.openstreetmap.org/{z}/{x}/{y}.png", {
      maxZoom: 19,
      attribution: "© OpenStreetMap",
    }).addTo(map);
    mapRef.current = map;
    layerRef.current = L.layerGroup().addTo(map);
    return () => {
      map.remove();
      mapRef.current = null;
      layerRef.current = null;
    };
  }, []);

  useEffect(() => {
    const map = mapRef.current;
    const layer = layerRef.current;
    if (!map || !layer) return;
    layer.clearLayers();
    const bounds: L.LatLngBounds = L.latLngBounds([]);
    runs.forEach((run, runIdx) => {
      const res = run.result;
      const geom = res.geometry || [];
      const latlngs = geom.map((p) => L.latLng(p.lat, p.lon));
      if (latlngs.length > 1) {
        L.polyline(latlngs, {
          color: run.color,
          weight: 4,
          opacity: 0.78,
        }).addTo(layer);
        latlngs.forEach((ll) => bounds.extend(ll));
      }
      const addDot = (
        lat: number,
        lon: number,
        text: string,
        bg: string,
        tip: string,
        size = 24,
      ) => {
        if (!lat && !lon) return;
        const icon = L.divIcon({
          className: "route-pin-wrap",
          html: `<div class="route-pin" style="background:${bg};width:${size}px;height:${size}px">${text}</div>`,
          iconSize: [size, size],
          iconAnchor: [size / 2, size / 2],
        });
        L.marker([lat, lon], { icon })
          .bindTooltip(tip, { direction: "top", offset: [0, -10] })
          .addTo(layer);
        bounds.extend([lat, lon]);
      };
      if (res.start && (res.start.lat || res.start.lon))
        addDot(
          res.start.lat,
          res.start.lon,
          "С",
          "#0a1a26",
          `Рейс ${runIdx + 1}: старт — ${res.start.label || run.start}`,
          26,
        );
      if (
        res.end &&
        res.end.lat != null &&
        (res.end.lat !== res.start?.lat || res.end.lon !== res.start?.lon)
      ) {
        addDot(
          res.end.lat,
          res.end.lon,
          "Ф",
          "#0a1a26",
          `Рейс ${runIdx + 1}: финиш — ${res.end.label || run.end}`,
          26,
        );
      }
      (res.rows || []).forEach((row, i) => {
        if (row.status === "clarify" || (!row.lat && !row.lon)) return;
        const stopNo = (res.rows || [])
          .slice(0, i + 1)
          .filter((r) => r.status === "ok" && !r.sameVisit).length;
        addDot(
          row.lat,
          row.lon,
          String(stopNo || i + 1),
          run.color,
          `${stopNo || i + 1}. ${row.address} · ${row.qty} бут.`,
        );
      });
    });
    if (bounds.isValid()) map.fitBounds(bounds.pad(0.18), { maxZoom: 16 });
  }, [runs]);

  // ---------- уточнение адреса ----------
  const openClarify = async (runId: string, row: Row) => {
    setClarify({ runId, row });
    setClarifyQuery(row.address || "");
    setClarifyPoints([]);
    setClarifyBusy(true);
    try {
      const [fast, full] = await Promise.allSettled([
        st.call<Point[]>("rs_suggest_fast", row.address, city),
        st.call<Point[]>("rs_suggest", row.address, city),
      ]);
      const merged: Point[] = [];
      const seen = new Set<string>();
      const push = (list: any) => {
        if (!Array.isArray(list)) return;
        for (const p of list) {
          if (!p || !p.label || seen.has(p.label)) continue;
          seen.add(p.label);
          merged.push(p);
        }
      };
      if (full.status === "fulfilled") push(full.value);
      if (fast.status === "fulfilled") push(fast.value);
      setClarifyPoints(merged);
    } finally {
      setClarifyBusy(false);
    }
  };

  const pickClarify = async (p: Point) => {
    if (!clarify) return;
    const row = clarify.row;
    const corrected = p.label;
    try {
      if (corrected && corrected !== row.address) {
        await st
          .call("rs_save_synonym", row.address, corrected)
          .catch(() => undefined);
      }
      const order = allOrders.find((o) => o.id === row.number);
      if (order) {
        await st.mutate("order", {
          ...order,
          addressText: corrected,
          updatedAt: Date.now(),
        });
      }
      setClarify(null);
      // Пересобираем рейсы, чтобы новый адрес прошёл геокодинг
      setRuns([]);
      setApplied(false);
      setSelectedIds(new Set(dayOrders.map((o) => o.id)));
      setNotice("Адрес уточнён и сохранён в синонимы. Постройте рейс заново.");
    } catch {
      setError("Не удалось сохранить уточнение");
      setClarify(null);
    }
  };

  const courierOptions: SelectOption[] = [
    { value: "", label: "Не назначать (только порядок)" },
    ...couriers.map((c) => ({ value: c.id, label: c.name || "Курьер" })),
  ];

  const totalOk = runs.reduce(
    (s, r) => s + (r.result.rows || []).filter((x) => x.status === "ok").length,
    0,
  );
  const totalQty = runs.reduce(
    (s, r) =>
      s +
      (r.result.rows || [])
        .filter((x) => x.status === "ok")
        .reduce((q, x) => q + (Number(x.qty) || 0), 0),
    0,
  );
  const totalTime = runs.reduce(
    (s, r) => s + (Number(r.result.totalTime) || 0),
    0,
  );
  const totalDist = runs.reduce(
    (s, r) => s + (Number(r.result.totalDist) || 0),
    0,
  );

  return (
    <div className="routes-grid">
      <div className="routes-left">
        <div className="panel">
          <div className="panel-head">
            <div className="panel-title grow">Шаг 1. Параметры рейса</div>
            <span className="chip">{dayOrders.length} зак.</span>
          </div>
          <div className="col gap10">
            <div className="form-grid">
              <Field label="Дата доставки">
                <input
                  className="input"
                  type="date"
                  value={date}
                  onChange={(e) =>
                    e.target.value && setDate(workday(e.target.value, holidays))
                  }
                />
              </Field>
              <Field label="Курьер">
                <Select
                  value={courierId}
                  options={courierOptions}
                  onChange={setCourierId}
                />
              </Field>
              <Field label="Начало рейса" className="span2">
                <div className="row gap6">
                  <input
                    className="input grow"
                    value={start}
                    onChange={(e) => setStart(e.target.value)}
                    placeholder="Адрес старта"
                    list="rs-places"
                  />
                  <datalist id="rs-places">
                    {places.map((p) => (
                      <option key={p} value={p} />
                    ))}
                  </datalist>
                </div>
              </Field>
              <Field label="Конец рейса" hint="Пусто — вернуться в начало">
                <div className="row gap6">
                  <input
                    className="input grow"
                    value={end}
                    onChange={(e) => setEnd(e.target.value)}
                    placeholder="Куда вернуться"
                    list="rs-places"
                  />
                </div>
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
              <Field
                label="Радиус группировки, м"
                hint="Точки ближе радиуса — одна остановка (0…1000)"
              >
                <input
                  className="input"
                  type="number"
                  min={0}
                  max={1000}
                  value={groupRadius}
                  onChange={(e) =>
                    setGroupRadius(
                      Math.max(0, Math.min(1000, Number(e.target.value) || 0)),
                    )
                  }
                />
              </Field>
              <label
                className="check"
                style={{ alignSelf: "end", paddingBottom: 9 }}
              >
                <input
                  type="checkbox"
                  checked={returnToDepot}
                  onChange={(e) => setReturnToDepot(e.target.checked)}
                />
                Возвращаться в начало
              </label>
            </div>
            {places.length > 0 && (
              <div className="hint">
                Сохранённые места старта/финиша берутся из настроек. Геокодер:
                Geoapify (ключ из «Настроек»), затем Photon/Nominatim.
              </div>
            )}
          </div>
        </div>

        <div className="panel">
          <div className="panel-head">
            <div className="panel-title grow">Шаг 2. Адреса для рейса</div>
            <span className="chip">{dayOrders.length} зак.</span>
            <button
              className="btn sm ghost"
              onClick={() =>
                setSelectedIds(new Set(dayOrders.map((o) => o.id)))
              }
              disabled={!dayOrders.length}
            >
              Все
            </button>
            <button
              className="btn sm ghost"
              onClick={() => setSelectedIds(new Set())}
              disabled={!dayOrders.length}
            >
              Снять
            </button>
          </div>
          <div className="hint mb8">
            Адреса берутся из двух источников: отмеченные заказы выбранного дня
            (статусы «новый» и «назначен») и «Свои адреса» ниже. Отметки заказов
            можно менять; свои адреса не создают заказы и нужны только для
            построения маршрута.
          </div>
          {dayOrders.length === 0 ? (
            <Empty
              title="На этот день нет новых и назначенных заказов"
              text="Выберите другой день или курьера — либо впишите адреса вручную в «Свои адреса» ниже."
            />
          ) : (
            <div className="route-order-list" style={{ maxHeight: 300 }}>
              {dayOrders.map((o) => {
                const used = usedIds.has(o.id);
                const on = selectedIds.has(o.id) && !used;
                return (
                  <label
                    key={o.id}
                    className={`route-check ${on ? "on" : ""}`}
                    style={used ? { opacity: 0.55 } : undefined}
                  >
                    <input
                      type="checkbox"
                      checked={on}
                      disabled={used}
                      onChange={() => toggleOrder(o.id)}
                    />
                    <span className="grow ellipsis">
                      <span className="strong">
                        {addressOf(o) || "Без адреса"}
                      </span>
                      <span className="dim"> · {o.bottles || 0} бут.</span>
                      {used && (
                        <span className="badge done" style={{ marginLeft: 6 }}>
                          в рейсе
                        </span>
                      )}
                    </span>
                    <span className="dim small num">
                      {orderDistrict(o, addresses, districts)}
                    </span>
                  </label>
                );
              })}
            </div>
          )}
          <div className="mt12">
            <div className="row gap8" style={{ alignItems: "center" }}>
              <span className="strong small grow">
                Свои адреса (без заказа)
              </span>
              <span className="chip">{manualPoints.length}</span>
            </div>
            <textarea
              className="textarea mt6"
              rows={3}
              value={manualText}
              onChange={(e) => setManualText(e.target.value)}
              placeholder={"ул. Артёма, 1\nул. Университетская, 5 | 4"}
              disabled={busy}
            />
            <div className="small dim mt4">
              По одному адресу в строке. Количество бутылей — через «|»
              (например, «ул. Ленина, 1 | 4»), по умолчанию 1. Можно вставить
              список из таблицы. Свои адреса — только для маршрута, заказы не
              создаются.
            </div>
          </div>
          <div className="row gap8 mt12">
            <button
              className="btn primary grow"
              onClick={() => void buildRun()}
              disabled={busy || !todoCount}
            >
              {busy ? (
                <>
                  Строю рейс
                  <WaitDots />
                </>
              ) : (
                <>
                  <Route size={16} /> Построить рейс{" "}
                  {todoCount ? `(${todoCount})` : ""}
                </>
              )}
            </button>
          </div>
          <div className="small dim mt8">
            В рейс войдёт до {Math.max(1, Math.round(Number(load) || 0))}{" "}
            бутылей. Дальние остановы от старта подбираются первыми, остаток
            остаётся на следующий рейс. Затем нажмите «Применить» — порядок
            остановов сохранится в отмеченных заказах.
          </div>
        </div>

        {error && <Alert kind="danger">{error}</Alert>}
        {notice && <Alert kind="info">{notice}</Alert>}

        {runs.map((run, ri) => {
          const rows = run.result.rows || [];
          const okRows = rows.filter((r) => r.status === "ok");
          const clarifyRows = rows.filter((r) => r.status !== "ok");
          let stopNo = 0;
          return (
            <div
              className="panel"
              key={run.id}
              style={{ borderTop: `3px solid ${run.color}` }}
            >
              <div className="panel-head">
                <span
                  className="chip"
                  style={{ background: run.color, color: "#fff" }}
                >
                  Рейс {ri + 1}
                </span>
                <span className="small muted grow">
                  {okRows.length} останов ·{" "}
                  {okRows.reduce((s, r) => s + (Number(r.qty) || 0), 0)} бут.
                  {run.result.totalTime
                    ? ` · ${Math.round(Number(run.result.totalTime) / 60)} мин`
                    : ""}
                  {run.result.totalDist
                    ? ` · ${(Number(run.result.totalDist) / 1000).toFixed(1)} км`
                    : ""}
                </span>
                <button
                  className="iconbtn"
                  title="Удалить рейс"
                  onClick={() => removeRun(run.id)}
                >
                  <Trash2 size={15} />
                </button>
              </div>
              <div className="small dim mb8">
                Старт: {run.start} → финиш: {run.end}
              </div>
              {run.result.message && (
                <div className="alert warn mb8">{run.result.message}</div>
              )}
              <div className="col gap6">
                {rows.map((row, idx) => {
                  const ok = row.status === "ok";
                  if (ok && !row.sameVisit) stopNo++;
                  const canUp = ok && okRows[0] !== row;
                  const canDown = ok && okRows[okRows.length - 1] !== row;
                  return (
                    <div
                      key={`${row.number}-${idx}`}
                      className="route-row"
                      style={
                        !ok
                          ? {
                              borderStyle: "dashed",
                              background: "var(--warn-soft)",
                            }
                          : undefined
                      }
                    >
                      <span
                        className={`route-no ${ok ? "" : "warn"}`}
                        style={ok ? { background: run.color } : undefined}
                      >
                        {ok ? (row.sameVisit ? "·" : stopNo) : "?"}
                      </span>
                      <div className="grow">
                        <div className="strong" style={{ fontSize: 13 }}>
                          {row.address}
                        </div>
                        <div className="small dim">
                          {row.extra ? "свой адрес · " : ""}
                          {row.qty} бут.
                          {ok && row.legDistance
                            ? ` · ${Math.round(row.legDistance)} м`
                            : ""}
                          {ok && row.legDuration
                            ? ` · ${Math.round(row.legDuration / 60)} мин в пути`
                            : ""}
                          {row.note ? ` · ${row.note}` : ""}
                        </div>
                      </div>
                      {ok ? (
                        <div className="row gap2">
                          <button
                            className="iconbtn"
                            disabled={!canUp}
                            onClick={() => moveRow(run, idx, -1)}
                            title="Выше"
                          >
                            <ArrowUp size={14} />
                          </button>
                          <button
                            className="iconbtn"
                            disabled={!canDown}
                            onClick={() => moveRow(run, idx, 1)}
                            title="Ниже"
                          >
                            <ArrowDown size={14} />
                          </button>
                        </div>
                      ) : (
                        <button
                          className="btn sm soft"
                          onClick={() => void openClarify(run.id, row)}
                        >
                          <Search size={13} /> Уточнить
                        </button>
                      )}
                    </div>
                  );
                })}
              </div>
              {clarifyRows.length === 0 &&
                run.result.remaining &&
                run.result.remaining.length > 0 && (
                  <div className="small muted mt8">
                    Не вошло в рейс: {run.result.remaining.length} адрес(ов).
                    Нажмите «Построить рейс» ещё раз.
                  </div>
                )}
            </div>
          );
        })}
      </div>

      <div className="routes-map">
        <div className="map-box">
          <div ref={mapElRef} style={{ width: "100%", height: "100%" }} />
        </div>
        <div className="panel" style={{ padding: "10px 14px" }}>
          <div className="small dim mb8">
            Шаг 3. Проверьте остановы на карте и в списке (менять порядок можно
            стрелками), затем примените маршрут к заказам.
          </div>
          <div className="row gap10 wrap">
            <div className="col">
              <span className="small dim">Рейсов</span>
              <span className="strong num">{runs.length}</span>
            </div>
            <div className="col">
              <span className="small dim">Останов</span>
              <span className="strong num">{totalOk}</span>
            </div>
            <div className="col">
              <span className="small dim">Бутылей</span>
              <span className="strong num">{totalQty}</span>
            </div>
            <div className="col">
              <span className="small dim">Время / путь</span>
              <span className="strong num">
                {Math.round(totalTime / 60)} мин ·{" "}
                {(totalDist / 1000).toFixed(1)} км
              </span>
            </div>
            <span className="spacer" />
            {runs.length > 0 && (
              <button
                className="btn ghost sm"
                onClick={() => {
                  setRuns([]);
                  setNotice("");
                  setError("");
                  setApplied(false);
                }}
              >
                <X size={14} /> Сбросить рейсы
              </button>
            )}
            <button
              className="btn primary"
              disabled={!runs.length || applyBusy || applied}
              onClick={() => void applyPlan()}
            >
              {applied ? <Check size={16} /> : <Save size={16} />}
              {applyBusy
                ? "Применяю…"
                : applied
                  ? "Применено"
                  : courierId
                    ? "Применить и назначить курьера"
                    : "Применить порядок"}
            </button>
          </div>
          {applied && (
            <div className="small mt8" style={{ color: "var(--ok)" }}>
              Порядок остановов сохранён в заказах (свои адреса остаются только
              в рейсе и на карте). Откройте «Заказы», чтобы увидеть обновлённый
              столбик курьера.
            </div>
          )}
        </div>
      </div>

      {clarify && (
        <Modal
          title="Уточнить адрес"
          sub={`${clarify.row.address} · ${clarify.row.qty} бут.`}
          onClose={() => setClarify(null)}
          size="md"
          icon={<MapPin size={18} />}
        >
          <div className="col gap10">
            <div className="hint">
              Выберите подходящий вариант из геокодера. Адрес сохранится как
              синоним, заказ обновится, после чего постройте рейс заново.
            </div>
            {clarifyBusy && (
              <div className="row gap8 muted">
                <WaitDots /> Ищу варианты…
              </div>
            )}
            {!clarifyBusy && clarifyPoints.length === 0 && (
              <Alert kind="warn">
                Подсказок нет. Проверьте ключ Geoapify и подключение к интернету
                или исправьте адрес в самом заказе.
              </Alert>
            )}
            <div className="col gap6">
              {clarifyPoints.map((p, i) => (
                <button
                  key={i}
                  className="list-item"
                  style={{ border: "1px solid var(--line)", borderRadius: 10 }}
                  onClick={() => void pickClarify(p)}
                >
                  <span className="ttl">{p.label}</span>
                  <span className="sub num">
                    {p.lat.toFixed(5)}, {p.lon.toFixed(5)}
                  </span>
                </button>
              ))}
            </div>
          </div>
        </Modal>
      )}
    </div>
  );
}
