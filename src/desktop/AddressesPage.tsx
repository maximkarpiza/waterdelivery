import React, { useEffect, useMemo, useState } from "react";
import {
  Building2,
  Check,
  GitMerge,
  MapPin,
  Pencil,
  Phone,
  Plus,
  Search,
  Trash2,
} from "lucide-react";
import type { Address, Mutation, Snapshot } from "../api";
import { normAddr, phoneKey10, fmtDateTime } from "../logic";
import { useStore } from "../store";
import { Alert, Empty, Field, Modal, Select, WaitDots } from "../ui";

function splitList(s: string): string[] {
  return s
    .split(/[\n,;]+/)
    .map((x) => x.trim())
    .filter(Boolean);
}

export function AddressesPage() {
  const st = useStore();
  const snap = st.snap as Snapshot;
  const addresses = useMemo(
    () => (snap.addresses || []).filter((a) => !a.deleted),
    [snap.addresses],
  );
  const districts = useMemo(
    () => (snap.districts || []).filter((d) => !d.deleted),
    [snap.districts],
  );
  const orders = useMemo(
    () => (snap.orders || []).filter((o) => !o.deleted),
    [snap.orders],
  );

  const [search, setSearch] = useState("");
  const [districtFilter, setDistrictFilter] = useState("all");
  const [listLimit, setListLimit] = useState(150);
  useEffect(() => {
    setListLimit(150);
  }, [search, districtFilter]);
  const [selectedId, setSelectedId] = useState<string>("");
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [mergeOpen, setMergeOpen] = useState(false);
  const [mergePrimary, setMergePrimary] = useState("");
  const [mergeCanonical, setMergeCanonical] = useState("");
  const togglePick = (id: string, on: boolean) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  };
  const [creating, setCreating] = useState(false);
  const [form, setForm] = useState<Record<string, any>>({});
  const [busy, setBusy] = useState(false);
  const [dupOpen, setDupOpen] = useState(false);
  const [districtsOpen, setDistrictsOpen] = useState(false);
  const [mergeTarget, setMergeTarget] = useState<string>("");

  const filtered = useMemo(() => {
    const q = normAddr(search);
    return addresses
      .filter((a) => {
        if (districtFilter === "__none__") {
          if (a.districtId) return false;
        } else if (
          districtFilter !== "all" &&
          a.districtId !== districtFilter
        ) {
          return false;
        }
        if (!q) return true;
        return normAddr(
          [
            a.canonical,
            ...(a.phones || []),
            ...(a.aliases || []),
            a.notes || "",
          ].join(" "),
        ).includes(q);
      })
      .slice()
      .sort((a, b) => a.canonical.localeCompare(b.canonical, "ru"));
  }, [addresses, search, districtFilter]);

  const selected = addresses.find((a) => a.id === selectedId) || null;

  const openAddress = (a: Address) => {
    setCreating(false);
    setSelectedId(a.id);
    setMergeTarget("");
    setForm({
      canonical: a.canonical || "",
      phones: (a.phones || []).join("\n"),
      aliases: (a.aliases || []).join("\n"),
      districtId: a.districtId || "",
      pricePerBottle: a.pricePerBottle != null ? String(a.pricePerBottle) : "",
      isOrg: !!a.isOrg,
      notes: a.notes || "",
    });
  };

  const openNew = () => {
    setCreating(true);
    setSelectedId("");
    setMergeTarget("");
    setForm({
      canonical: "",
      phones: "",
      aliases: "",
      districtId: "",
      pricePerBottle: "",
      isOrg: false,
      notes: "",
    });
  };

  const cancelEdit = () => {
    setCreating(false);
    setSelectedId("");
  };

  const save = async () => {
    const canonical = String(form.canonical || "").trim();
    if (!canonical) {
      st.toast("Укажите адрес");
      return;
    }
    setBusy(true);
    try {
      const now = Date.now();
      const aliasList = splitList(String(form.aliases || "")).filter(
        (x) => normAddr(x) !== normAddr(canonical),
      );
      const oldCanon = String(selected?.canonical || "").trim();
      const renamed =
        !!selected && !!oldCanon && normAddr(oldCanon) !== normAddr(canonical);
      if (
        renamed &&
        !aliasList.some((x) => normAddr(x) === normAddr(oldCanon))
      ) {
        aliasList.push(oldCanon);
      }
      const data: Record<string, any> = {
        ...(selected || {}),
        canonical,
        phones: splitList(String(form.phones || "")),
        aliases: aliasList,
        districtId: String(form.districtId || ""),
        pricePerBottle:
          String(form.pricePerBottle || "").trim() === ""
            ? null
            : Number(form.pricePerBottle),
        isOrg: !!form.isOrg,
        notes: String(form.notes || ""),
        updatedAt: now,
      };
      if (selected) data.id = selected.id;
      else {
        data.id = `a-${Math.random().toString(36).slice(2, 10)}${Date.now().toString(36).slice(-4)}`;
        data.defaults = {};
      }
      const items: Mutation[] = [{ entity: "address", data }];
      if (renamed && selected) {
        const oldNorm = normAddr(oldCanon);
        const touched = orders.filter(
          (o) =>
            o.addressId === selected.id ||
            (!o.addressId && normAddr(o.addressText) === oldNorm),
        );
        touched.slice(0, 200).forEach((o, i) => {
          items.push({
            entity: "order",
            data: {
              ...o,
              addressId: selected.id,
              addressText: canonical,
              updatedAt: now + 1 + i,
            },
          });
        });
      }
      const state =
        items.length > 1
          ? await st.mutateBatch(items)
          : await st.mutate("address", data);
      if (state?.lastError) {
        st.toast(state.lastError);
        return;
      }
      st.toast(selected ? "Адрес сохранён" : "Адрес создан");
      setCreating(false);
      setSelectedId(data.id);
      const fresh = (state?.snapshot?.addresses || []).find(
        (x) => x.id === data.id,
      );
      if (fresh) openAddress(fresh);
    } catch {
      st.toast("Не удалось сохранить адрес");
    } finally {
      setBusy(false);
    }
  };

  const removeAddress = async (a: Address) => {
    const ok = await st.confirm({
      title: `Удалить адрес «${a.canonical}»?`,
      text: "Адрес будет помечен удалённым. Уже созданные заказы останутся со своим текстом адреса.",
      okLabel: "Удалить",
      danger: true,
    });
    if (!ok) return;
    await st.mutate("address", { ...a, deleted: true, updatedAt: Date.now() });
    st.toast("Адрес удалён");
    setSelectedId("");
    setSelectedIds((prev) => {
      const next = new Set(prev);
      next.delete(a.id);
      return next;
    });
  };

  const mergeFromInto = async (from: Address, to: Address) => {
    const ok = await st.confirm({
      title: "Объединить адреса?",
      text: `«${from.canonical}» → «${to.canonical}». Заказы старого адреса перейдут на новый, телефоны и синонимы объединятся, старый адрес станет удалённым.`,
      okLabel: "Объединить",
    });
    if (!ok) return;
    const primaryPhone = lastCalledPhone([to, from]);
    await st.mutate("address_merge", {
      fromId: from.id,
      toId: to.id,
      primaryPhone,
      updatedAt: Date.now(),
    });
    st.toast("Адреса объединены");
    setSelectedIds((prev) => {
      const next = new Set(prev);
      next.delete(from.id);
      return next;
    });
    if (mergeTarget) setMergeTarget("");
    if (selectedId === from.id) {
      setSelectedId(to.id);
      openAddress({ ...to });
    }
  };

  const openMergeSelected = () => {
    const ids = Array.from(selectedIds);
    if (ids.length < 2) return;
    const first = addresses.find((a) => a.id === ids[0]);
    setMergePrimary(ids[0]);
    setMergeCanonical(first?.canonical || "");
    setMergeOpen(true);
  };

  const confirmMergeSelected = async () => {
    const ids = Array.from(selectedIds);
    const primaryId = mergePrimary || ids[0];
    const primary = addresses.find((a) => a.id === primaryId);
    if (!primary) return;
    const fromIds = ids.filter((id) => id !== primaryId);
    if (!fromIds.length) return;
    const canonical = mergeCanonical.trim();
    if (!canonical) {
      st.toast("Укажите правильный адрес основного адреса");
      return;
    }
    setBusy(true);
    try {
      const subset = ids
        .map((id) => addresses.find((a) => a.id === id))
        .filter(Boolean) as Address[];
      const primaryPhone = lastCalledPhone(subset);
      const now = Date.now();
      const items: Mutation[] = [];
      if (canonical !== String(primary.canonical || "").trim()) {
        const oldAliases = (primary.aliases || []).filter(
          (x) => normAddr(x) !== normAddr(canonical),
        );
        const oldCanon = String(primary.canonical || "").trim();
        const aliases =
          oldCanon && normAddr(oldCanon) !== normAddr(canonical)
            ? Array.from(new Set([...oldAliases, oldCanon]))
            : oldAliases;
        items.push({
          entity: "address",
          data: { ...primary, canonical, aliases, updatedAt: now },
        });
      }
      fromIds.forEach((fromId, i) => {
        items.push({
          entity: "address_merge",
          data: {
            fromId,
            toId: primaryId,
            primaryPhone,
            updatedAt: now + 1 + i,
          },
        });
      });
      const state = await st.mutateBatch(items);
      if (state?.lastError) {
        st.toast(state.lastError);
        return;
      }
      st.toast(`Объединено адресов: ${fromIds.length}`);
      setSelectedIds(new Set());
      setMergeOpen(false);
      setSelectedId(primaryId);
      const fresh = (state?.snapshot?.addresses || []).find(
        (x) => x.id === primaryId,
      );
      openAddress(fresh || { ...primary, canonical });
    } catch {
      st.toast("Не удалось объединить адреса");
    } finally {
      setBusy(false);
    }
  };

  const addrByNorm = useMemo(() => {
    const m = new Map<string, Address>();
    for (const a of addresses) {
      const k = normAddr(a.canonical);
      if (k && !m.has(k)) m.set(k, a);
    }
    return m;
  }, [addresses]);

  const orderCounts = useMemo(() => {
    const ids = new Set(addresses.map((a) => a.id));
    const counts = new Map<string, number>();
    for (const o of orders) {
      let id = o.addressId && ids.has(o.addressId) ? o.addressId : "";
      if (!id) {
        const k = normAddr(o.addressText);
        id = (k && addrByNorm.get(k)?.id) || "";
      }
      if (id) counts.set(id, (counts.get(id) || 0) + 1);
    }
    return counts;
  }, [addresses, orders, addrByNorm]);

  const lastCalledPhone = (subset: Address[]): string => {
    const phones = new Set<string>();
    for (const a of subset) {
      for (const p of a.phones || []) {
        const k = phoneKey10(p);
        if (k.length >= 7) phones.add(k);
      }
    }
    if (!phones.size) return "";
    let bestPhone = "";
    let bestAt = -1;
    for (const c of snap.calls || []) {
      const k = phoneKey10(c.phone);
      if (!phones.has(k)) continue;
      const at = Number(c.incomingAt || c.updatedAt || 0);
      if (at > bestAt && c.phone) {
        bestAt = at;
        bestPhone = String(c.phone);
      }
    }
    const ids = new Set(subset.map((a) => a.id));
    const norms = new Set(
      subset.map((a) => normAddr(a.canonical)).filter(Boolean),
    );
    for (const o of orders) {
      const match =
        (o.addressId && ids.has(o.addressId)) ||
        norms.has(normAddr(o.addressText));
      if (!match || !o.phone) continue;
      const at = Number(
        (o as any).receivedAt ||
          (o as any).callAt ||
          o.updatedAt ||
          o.createdAt ||
          0,
      );
      if (at > bestAt) {
        bestAt = at;
        bestPhone = String(o.phone);
      }
    }
    return bestPhone;
  };

  const duplicateInfo = useMemo(() => {
    type Pair = { a: Address; b: Address; reason: string };
    const pairs: Pair[] = [];
    const MAX_PAIRS = 300;
    let truncated = false;
    const groups = new Map<string, Address[]>();
    for (const a of addresses) {
      const ck = normAddr(a.canonical);
      if (!ck) continue;
      const list = groups.get(ck);
      if (list) list.push(a);
      else groups.set(ck, [a]);
    }
    for (const list of groups.values()) {
      if (list.length < 2) continue;
      const primary = list[0];
      for (let i = 1; i < list.length; i++) {
        if (pairs.length >= MAX_PAIRS) {
          truncated = true;
          break;
        }
        pairs.push({ a: primary, b: list[i], reason: "одинаковый адрес" });
      }
      if (truncated) break;
    }
    return { pairs, truncated };
  }, [addresses]);

  const ordersCountFor = (a: Address): number => orderCounts.get(a.id) || 0;

  const addDistrict = async (name: string) => {
    const n = name.trim();
    if (!n) return;
    await st.mutate("district", {
      id: `d-${Math.random().toString(36).slice(2, 10)}`,
      name: n,
      updatedAt: Date.now(),
    });
  };

  const renameDistrict = async (id: string, name: string) => {
    const n = name.trim();
    if (!n) return;
    await st.mutate("district", { id, name: n, updatedAt: Date.now() });
  };

  const deleteDistrict = async (id: string, name: string) => {
    const ok = await st.confirm({
      title: `Удалить район «${name}»?`,
      text: "Адреса и заказы с этим районом останутся, но район больше не будет предлагаться в списках.",
      okLabel: "Удалить",
      danger: true,
    });
    if (!ok) return;
    await st.mutate("district", {
      id,
      name,
      deleted: true,
      updatedAt: Date.now(),
    });
  };

  return (
    <div
      className="col gap12"
      style={{ flex: 1, minHeight: 0, height: "100%" }}
    >
      <div className="toolbar">
        <div className="input-wrap" style={{ width: 320 }}>
          <Search size={16} />
          <input
            className="input"
            placeholder="Поиск по адресу, телефону, синониму"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
        </div>
        <div style={{ width: 220 }}>
          <Select
            value={districtFilter}
            options={[
              { value: "all", label: "Все районы" },
              { value: "__none__", label: "Без района" },
              ...districts.map((d) => ({ value: d.id, label: d.name })),
            ]}
            onChange={setDistrictFilter}
          />
        </div>
        <span className="spacer" />
        {selectedIds.size > 0 && (
          <>
            <span className="small dim">Выбрано: {selectedIds.size}</span>
            <button
              className="btn primary"
              disabled={selectedIds.size < 2 || busy}
              onClick={openMergeSelected}
            >
              <GitMerge size={15} /> Объединить выбранные
            </button>
            <button
              className="btn ghost sm"
              onClick={() => setSelectedIds(new Set())}
            >
              Снять
            </button>
          </>
        )}
        {duplicateInfo.pairs.length > 0 && (
          <button className="btn outline" onClick={() => setDupOpen(true)}>
            <GitMerge size={15} /> Возможные дубли{" "}
            <span className="badge warn">
              {duplicateInfo.pairs.length}
              {duplicateInfo.truncated ? "+" : ""}
            </span>
          </button>
        )}
        <button className="btn outline" onClick={() => setDistrictsOpen(true)}>
          <MapPin size={15} /> Районы
        </button>
        <button className="btn primary" onClick={openNew}>
          <Plus size={16} /> Новый адрес
        </button>
      </div>

      <div
        className="split-2"
        style={{
          flex: 1,
          minHeight: 0,
          gridTemplateRows: "minmax(0, 1fr)",
          alignItems: "stretch",
        }}
      >
        <div
          className="card"
          style={{
            display: "flex",
            flexDirection: "column",
            minHeight: 0,
            maxHeight: "100%",
          }}
        >
          {" "}
          <div
            className="row between"
            style={{
              padding: "11px 14px",
              borderBottom: "1px solid var(--line)",
            }}
          >
            <span className="strong">Адреса</span>
            <span className="small dim">{filtered.length}</span>
          </div>
          <div
            className="list"
            style={{ flex: 1, minHeight: 0 }}
            onScroll={(e) => {
              const el = e.currentTarget;
              if (el.scrollTop + el.clientHeight >= el.scrollHeight - 200) {
                setListLimit((n) =>
                  n < filtered.length ? Math.min(filtered.length, n + 150) : n,
                );
              }
            }}
          >
            {filtered.length === 0 && (
              <Empty
                icon={<MapPin size={20} />}
                title="Адресов нет"
                text="Измените поиск или добавьте новый адрес."
              />
            )}
            {filtered.slice(0, listLimit).map((a) => {
              const dn =
                districts.find((d) => d.id === a.districtId)?.name || "";
              const picked = selectedIds.has(a.id);
              return (
                <div
                  key={a.id}
                  className={`list-item addr-item ${a.id === selectedId ? "on" : ""} ${picked ? "picked" : ""}`}
                >
                  <input
                    type="checkbox"
                    className="addr-check"
                    checked={picked}
                    onChange={(e) => togglePick(a.id, e.target.checked)}
                    aria-label={`Выбрать адрес ${a.canonical}`}
                  />
                  <button
                    type="button"
                    className="addr-open"
                    onClick={() => openAddress(a)}
                  >
                    <span className="row between gap8">
                      <span className="ttl">{a.canonical}</span>
                      {a.isOrg && (
                        <Building2
                          size={14}
                          style={{ color: "var(--ink-3)", flex: "none" }}
                        />
                      )}
                    </span>
                    <span className="sub row gap8 wrap">
                      {dn && <span>{dn}</span>}
                      {a.phones?.[0] && (
                        <span className="row gap4">
                          <Phone size={11} /> {a.phones[0]}
                        </span>
                      )}
                      <span>{ordersCountFor(a)} зак.</span>
                      {a.pricePerBottle != null && (
                        <span>{a.pricePerBottle} ₽/бут</span>
                      )}
                    </span>
                  </button>
                </div>
              );
            })}
            {filtered.length > listLimit && (
              <div
                className="small dim"
                style={{ padding: "10px 12px", textAlign: "center" }}
              >
                Загружаю ещё…
              </div>
            )}
          </div>
        </div>

        <div
          className="card"
          style={{
            padding: 18,
            minHeight: 320,
            minWidth: 0,
            overflowY: "auto",
          }}
        >
          {!creating && !selected && (
            <Empty
              icon={<Pencil size={20} />}
              title="Выберите адрес"
              text="Слева — список адресов. Выберите адрес, чтобы отредактировать его, или создайте новый."
            />
          )}
          {(creating || selected) && (
            <div className="col gap12">
              <div className="row between gap8">
                <div className="panel-title">
                  {creating ? "Новый адрес" : "Карточка адреса"}
                </div>
                <div className="row gap6">
                  {!creating && selected && (
                    <button
                      className="btn sm danger"
                      onClick={() => void removeAddress(selected)}
                    >
                      <Trash2 size={14} /> Удалить
                    </button>
                  )}
                  <button className="btn sm outline" onClick={cancelEdit}>
                    Отмена
                  </button>
                  <button
                    className="btn sm primary"
                    onClick={() => void save()}
                    disabled={busy}
                  >
                    {busy ? <WaitDots /> : <Check size={14} />} Сохранить
                  </button>
                </div>
              </div>
              <div className="form-grid">
                <Field
                  label="Адрес (канонический)"
                  className="span2"
                  hint="Если исправить написание — прежний вариант станет синонимом, а заказы этого адреса привяжутся к новому"
                >
                  <input
                    className="input"
                    value={form.canonical || ""}
                    onChange={(e) =>
                      setForm({ ...form, canonical: e.target.value })
                    }
                    placeholder="Улица, дом, квартира"
                  />
                </Field>
                <Field
                  label="Телефоны"
                  hint="По одному в строке или через запятую"
                >
                  <textarea
                    className="textarea"
                    rows={3}
                    value={form.phones || ""}
                    onChange={(e) =>
                      setForm({ ...form, phones: e.target.value })
                    }
                    placeholder="+7 999 000-00-00"
                  />
                </Field>
                <Field
                  label="Синонимы адреса"
                  hint="Другие написания, по которым узнаём адрес в звонках и подсказках"
                >
                  <textarea
                    className="textarea"
                    rows={3}
                    value={form.aliases || ""}
                    onChange={(e) =>
                      setForm({ ...form, aliases: e.target.value })
                    }
                  />
                </Field>
                <Field label="Район">
                  <Select
                    value={String(form.districtId || "")}
                    options={[
                      { value: "", label: "— не выбран —" },
                      ...districts.map((d) => ({ value: d.id, label: d.name })),
                    ]}
                    onChange={(v) => setForm({ ...form, districtId: v })}
                  />
                </Field>
                <Field
                  label="Цена за бутыль, ₽"
                  hint="Пусто — по тарифу. Индивидуальная цена важнее тарифа."
                >
                  <input
                    className="input"
                    type="number"
                    min={0}
                    value={form.pricePerBottle || ""}
                    onChange={(e) =>
                      setForm({ ...form, pricePerBottle: e.target.value })
                    }
                    placeholder="По тарифу"
                  />
                </Field>
                <Field label="Примечание адреса" className="span2">
                  <textarea
                    className="textarea"
                    rows={2}
                    value={form.notes || ""}
                    onChange={(e) =>
                      setForm({ ...form, notes: e.target.value })
                    }
                    placeholder="Например: шлагбаум, звонить за час"
                  />
                </Field>
              </div>
              <label className="check">
                <input
                  type="checkbox"
                  checked={!!form.isOrg}
                  onChange={(e) =>
                    setForm({ ...form, isOrg: e.target.checked })
                  }
                />
                Организация (приоритет в авто-маршруте)
              </label>

              {!creating && selected && (
                <>
                  <hr className="hr" />
                  <div className="row gap8 wrap">
                    <div className="grow">
                      <div className="strong small">
                        Объединить дубль с этим адресом
                      </div>
                      <div className="hint">
                        Выберите лишний адрес — его заказы перейдут сюда, а сам
                        он станет удалённым.
                      </div>
                    </div>
                    <div style={{ width: 240 }}>
                      <Select
                        value={mergeTarget}
                        placeholder="Выберите адрес-дубль"
                        options={addresses
                          .filter((a) => a.id !== selected.id)
                          .map((a) => ({ value: a.id, label: a.canonical }))}
                        onChange={setMergeTarget}
                      />
                    </div>
                    <button
                      className="btn outline"
                      disabled={!mergeTarget}
                      onClick={() => {
                        const from = addresses.find(
                          (a) => a.id === mergeTarget,
                        );
                        if (from) void mergeFromInto(from, selected);
                      }}
                    >
                      <GitMerge size={15} /> Объединить
                    </button>
                  </div>
                  <div className="small dim">
                    Заказов: {ordersCountFor(selected)} · Обновлён:{" "}
                    {fmtDateTime(selected.updatedAt)} · Известные данные для
                    формы заказа (defaults):{" "}
                    {selected.defaults &&
                    Object.keys(selected.defaults).length > 0
                      ? "сохранены"
                      : "ещё не накоплены"}
                  </div>
                </>
              )}
            </div>
          )}
        </div>
      </div>

      {mergeOpen && (
        <Modal
          title="Объединить адреса"
          sub="Выберите основной адрес для отображения в заказах. Остальные станут его синонимами, их заказы перейдут на основной адрес; телефон последнего звонка станет основным."
          onClose={() => !busy && setMergeOpen(false)}
          footer={
            <>
              <button
                className="btn outline"
                onClick={() => setMergeOpen(false)}
                disabled={busy}
              >
                Отмена
              </button>
              <button
                className="btn primary"
                onClick={() => void confirmMergeSelected()}
                disabled={busy}
              >
                {busy ? <WaitDots /> : <GitMerge size={15} />} Объединить (
                {selectedIds.size})
              </button>
            </>
          }
        >
          <div className="col gap8 merge-opts">
            {Array.from(selectedIds).map((id) => {
              const a = addresses.find((x) => x.id === id);
              if (!a) return null;
              const on = mergePrimary === id;
              return (
                <label key={id} className={`merge-opt ${on ? "on" : ""}`}>
                  <input
                    type="radio"
                    name="merge-primary"
                    checked={on}
                    onChange={() => {
                      setMergePrimary(id);
                      setMergeCanonical(a.canonical || "");
                    }}
                  />
                  <div className="grow">
                    <div className="strong">{a.canonical}</div>
                    <div className="small dim">
                      {(a.phones || []).join(", ") || "без телефона"} · заказов:{" "}
                      {ordersCountFor(a)}
                    </div>
                    {a.aliases && a.aliases.length > 0 && (
                      <div className="small dim">
                        синонимы: {a.aliases.join(", ")}
                      </div>
                    )}
                  </div>
                  {on && <span className="chip accent">основной</span>}
                </label>
              );
            })}
          </div>
          <div style={{ marginTop: 12 }}>
            <Field
              label="Правильный адрес (основной)"
              hint="Можно исправить вручную: это написание увидят заказы и сотрудники; прежние написания станут синонимами"
            >
              <input
                className="input"
                value={mergeCanonical}
                onChange={(e) => setMergeCanonical(e.target.value)}
                placeholder="Улица, дом, квартира"
              />
            </Field>
          </div>
        </Modal>
      )}

      {dupOpen && (
        <Modal
          title="Возможные дубли адресов"
          sub="Адреса с одинаковым написанием. Объединяйте осторожно: заказы старого адреса перейдут на новый."
          onClose={() => setDupOpen(false)}
          size="lg"
        >
          {duplicateInfo.pairs.length === 0 ? (
            <Empty title="Дублей не найдено" />
          ) : (
            <div className="col gap8">
              {duplicateInfo.truncated && (
                <div className="small dim">
                  Показаны первые {duplicateInfo.pairs.length} пар — всего
                  найдено больше.
                </div>
              )}
              {duplicateInfo.pairs.map((p, i) => (
                <div
                  key={i}
                  className="row gap8 wrap"
                  style={{
                    border: "1px solid var(--line)",
                    borderRadius: 12,
                    padding: 10,
                  }}
                >
                  <div className="grow">
                    <div className="strong">{p.a.canonical}</div>
                    <div className="small dim">{p.b.canonical}</div>
                    <div className="small" style={{ color: "var(--warn)" }}>
                      {p.reason}
                    </div>
                  </div>
                  <button
                    className="btn sm outline"
                    onClick={() => void mergeFromInto(p.a, p.b)}
                  >
                    {p.b.canonical.slice(0, 18)} ← {p.a.canonical.slice(0, 14)}
                  </button>
                  <button
                    className="btn sm outline"
                    onClick={() => void mergeFromInto(p.b, p.a)}
                  >
                    {p.a.canonical.slice(0, 18)} ← {p.b.canonical.slice(0, 14)}
                  </button>
                </div>
              ))}
            </div>
          )}
        </Modal>
      )}

      {districtsOpen && (
        <DistrictsModal
          onClose={() => setDistrictsOpen(false)}
          districts={districts}
          onAdd={addDistrict}
          onRename={renameDistrict}
          onDelete={deleteDistrict}
        />
      )}
    </div>
  );
}

function DistrictsModal({
  onClose,
  districts,
  onAdd,
  onRename,
  onDelete,
}: {
  onClose: () => void;
  districts: { id: string; name: string }[];
  onAdd: (name: string) => void | Promise<void>;
  onRename: (id: string, name: string) => void | Promise<void>;
  onDelete: (id: string, name: string) => void | Promise<void>;
}) {
  const [newName, setNewName] = useState("");
  const [edits, setEdits] = useState<Record<string, string>>({});
  return (
    <Modal
      title="Районы"
      sub="Районы используются в канбане, фильтрах, отчётах и списках формы заказа"
      onClose={onClose}
      size="sm"
    >
      <div className="col gap8">
        <div className="row gap6">
          <input
            className="input grow"
            placeholder="Название нового района"
            value={newName}
            onChange={(e) => setNewName(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && newName.trim()) {
                void onAdd(newName);
                setNewName("");
              }
            }}
          />
          <button
            className="btn primary"
            disabled={!newName.trim()}
            onClick={() => {
              void onAdd(newName);
              setNewName("");
            }}
          >
            <Plus size={15} /> Добавить
          </button>
        </div>
        <div className="col gap6">
          {districts.length === 0 && (
            <Empty title="Районов нет" text="Добавьте первый район." />
          )}
          {districts.map((d) => {
            const val = edits[d.id] ?? d.name;
            const dirty = val.trim() !== d.name && val.trim().length > 0;
            return (
              <div key={d.id} className="row gap6">
                <input
                  className="input sm grow"
                  value={val}
                  onChange={(e) =>
                    setEdits({ ...edits, [d.id]: e.target.value })
                  }
                />
                {dirty && (
                  <button
                    className="btn sm primary"
                    onClick={() => {
                      void onRename(d.id, val);
                      setEdits((prev) => {
                        const next = { ...prev };
                        delete next[d.id];
                        return next;
                      });
                    }}
                  >
                    <Check size={14} />
                  </button>
                )}
                <button
                  className="iconbtn"
                  title="Удалить район"
                  onClick={() => void onDelete(d.id, d.name)}
                >
                  <Trash2 size={15} />
                </button>
              </div>
            );
          })}
        </div>
      </div>
    </Modal>
  );
}
