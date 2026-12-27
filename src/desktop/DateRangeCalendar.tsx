import { useMemo, useState } from "react";
import { ChevronLeft, ChevronRight } from "lucide-react";
import { addDays, workday } from "../logic";

const WEEKDAYS = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"];
const MONTHS = [
  "Январь",
  "Февраль",
  "Март",
  "Апрель",
  "Май",
  "Июнь",
  "Июль",
  "Август",
  "Сентябрь",
  "Октябрь",
  "Ноябрь",
  "Декабрь",
];

const pad = (n: number) => String(n).padStart(2, "0");
const isoOf = (d: Date) =>
  `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
const parseIso = (s: string) => {
  const [y, m, d] = s.split("-").map(Number);
  return new Date(y || 2000, (m || 1) - 1, d || 1);
};

export function DateRangeCalendar({
  activeDate,
  today,
  holidays,
  onApply,
  onClose,
}: {
  activeDate: string;
  today: string;
  holidays: string[];
  onApply: (dates: string[], first: string) => void;
  onClose: () => void;
}) {
  const [view, setView] = useState<Date>(() => {
    const d = parseIso(activeDate || today);
    return new Date(d.getFullYear(), d.getMonth(), 1);
  });
  const [start, setStart] = useState<string | null>(null);
  const [end, setEnd] = useState<string | null>(null);
  const [hover, setHover] = useState<string | null>(null);

  const cells = useMemo(() => {
    const first = new Date(view.getFullYear(), view.getMonth(), 1);
    const offset = (first.getDay() + 6) % 7;
    const startDay = new Date(view.getFullYear(), view.getMonth(), 1 - offset);
    return Array.from({ length: 42 }, (_, i) => {
      const d = new Date(
        startDay.getFullYear(),
        startDay.getMonth(),
        startDay.getDate() + i,
      );
      return {
        iso: isoOf(d),
        day: d.getDate(),
        inMonth: d.getMonth() === view.getMonth(),
      };
    });
  }, [view]);

  const shiftMonth = (delta: number) =>
    setView(new Date(view.getFullYear(), view.getMonth() + delta, 1));

  const clickDay = (d: string) => {
    if (!start || (start && end)) {
      setStart(d);
      setEnd(null);
      return;
    }
    if (d < start) {
      setEnd(start);
      setStart(d);
    } else {
      setEnd(d);
    }
  };

  const previewEnd = end || (start ? hover : null);
  const rangeFrom =
    start && previewEnd && previewEnd < start ? previewEnd : start;
  const rangeTo =
    start && previewEnd && previewEnd < start ? start : previewEnd;

  const apply = () => {
    if (!start) return;
    const last = end || start;
    const out: string[] = [];
    const seen = new Set<string>();
    let cur = start <= last ? start : last;
    const stop = start <= last ? last : start;
    for (let i = 0; i < 400; i++) {
      const wd = workday(cur, holidays);
      if (!seen.has(wd)) {
        seen.add(wd);
        out.push(wd);
      }
      if (cur >= stop) break;
      cur = addDays(cur, 1);
    }
    out.sort();
    if (out.length) onApply(out, out[0]);
  };

  const rangeLabel = start
    ? end && end !== start
      ? `${start} — ${end}`
      : start
    : "Выберите дату или диапазон";

  return (
    <div className="cal-pop" role="dialog" aria-label="Календарь">
      <div className="cal-head">
        <button
          type="button"
          className="btn outline sm cal-nav"
          onClick={() => shiftMonth(-1)}
          aria-label="Предыдущий месяц"
        >
          <ChevronLeft size={15} />
        </button>
        <div className="cal-title">
          {MONTHS[view.getMonth()]} {view.getFullYear()}
        </div>
        <button
          type="button"
          className="btn outline sm cal-nav"
          onClick={() => shiftMonth(1)}
          aria-label="Следующий месяц"
        >
          <ChevronRight size={15} />
        </button>
      </div>
      <div className="cal-grid">
        {WEEKDAYS.map((w) => (
          <div className="cal-dow" key={w}>
            {w}
          </div>
        ))}
        {cells.map((c) => {
          const inRange =
            !!rangeFrom && !!rangeTo && c.iso >= rangeFrom && c.iso <= rangeTo;
          const edge = c.iso === rangeFrom || c.iso === rangeTo;
          return (
            <button
              type="button"
              key={c.iso}
              className={`cal-day ${c.inMonth ? "" : "muted"} ${c.iso === today ? "today" : ""} ${c.iso === activeDate ? "active" : ""} ${inRange ? "in-range" : ""} ${edge ? "edge" : ""}`}
              onClick={() => clickDay(c.iso)}
              onMouseEnter={() => setHover(c.iso)}
              title={c.iso}
            >
              {c.day}
            </button>
          );
        })}
      </div>
      <div className="cal-foot">
        <span className="cal-hint">{rangeLabel}</span>
        <button type="button" className="btn ghost sm" onClick={onClose}>
          Отмена
        </button>
        <button
          type="button"
          className="btn primary sm"
          onClick={apply}
          disabled={!start}
        >
          Применить
        </button>
      </div>
      <div className="cal-hint" style={{ marginTop: 6 }}>
        Первый клик — начало, второй — конец. Для одной даты нажмите
        «Применить».
      </div>
    </div>
  );
}
