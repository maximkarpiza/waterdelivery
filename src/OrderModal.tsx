import React, { useMemo, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  Check,
  Clock,
  Copy,
  History,
  Pencil,
  Phone,
  PhoneOff,
  RotateCcw,
  Send,
  Trash2,
  Truck,
  UserCheck,
  X,
} from "lucide-react";
import type { Order, Snapshot } from "./api";
import { isAndroidRuntime, isTauri, nativeCall } from "./api";
import {
  callPhoneKey,
  fmtDateTime,
  fmtDateRu,
  fmtHistoryTime,
  formatHistoryChanges,
  money,
  orderAmountLabel,
  orderDistrict,
  orderTags,
  paymentLabel,
  phoneKey10,
  statusKind,
  statusLabel,
  stopsWord,
} from "./logic";
import { useStore } from "./store";
import { Alert, Modal, Select, StatusBadge, WaitDots } from "./ui";

export function OrderModal({
  orderId,
  onClose,
  onEdit,
  onToast,
}: {
  orderId: string;
  onClose: () => void;
  onEdit: (o: Order) => void;
  onToast?: (msg: string) => void;
}) {
  const st = useStore();
  const snap = st.snap as Snapshot;
  const settings = snap.settings || {};
  const order = useMemo(
    () => (snap.orders || []).find((o) => o.id === orderId) || null,
    [snap.orders, orderId],
  );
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
  const [busy, setBusy] = useState<string>("");
  const [editNote, setEditNote] = useState<string | null>(null);
  const [editPayment, setEditPayment] = useState<string | null>(null);
  const [editPaymentDetails, setEditPaymentDetails] = useState<string | null>(
    null,
  );

  if (!order) {
    return (
      <Modal title="Заказ" onClose={onClose} size="md">
        <Alert kind="warn">
          Заказ не найден — возможно, он уже удалён или перенесён на другой
          день.
        </Alert>
      </Modal>
    );
  }

  const me = st.me;
  const isDispatcher = st.isDispatcher;
  const isCourierOwner =
    !isDispatcher && st.isCourier && order.courierId === me?.id;
  const canSeePhone = isDispatcher || me?.permissions?.show_phone !== false;
  const status = order.status || "new";
  const phone = String(order.phone || "");
  const districtName = orderDistrict(order, addresses, districts);
  const courier = users.find((u) => u.id === order.courierId);
  const tags = orderTags(order, settings);

  const patch = async (p: Partial<Order>, key: string, msg?: string) => {
    if (busy) return;
    setBusy(key);
    const now = Date.now();
    const data: Order = { ...order, ...p, updatedAt: now };
    if (p.status === "delivered" && !data.deliveredAt) data.deliveredAt = now;
    if (p.status === "received" && !data.receivedAt) data.receivedAt = now;
    if (p.status === "sent" && !data.sentAt) data.sentAt = now;
    if (p.status === "viewed" && !data.viewedAt) data.viewedAt = now;
    st.optimisticOrder(data);
    try {
      await st.mutate("order", data as any);
      if (msg) st.toast(msg);
    } catch {
      st.toast("Не удалось сохранить");
    } finally {
      setBusy("");
    }
  };

  const callPhone = async (raw: string) => {
    const p = raw.trim();
    if (!p) return;
    if (isAndroidRuntime()) {
      try {
        const res = await nativeCall("dial", { phone: p });
        if (res?.ok) return;
      } catch {
        /* fallthrough */
      }
    }
    try {
      await navigator.clipboard.writeText(p);
      st.toast(`Телефон скопирован: ${p}`);
    } catch {
      st.toast(`Телефон: ${p}`);
    }
  };

  const markNotClient = async (permanent: boolean) => {
    const k = phoneKey10(phone);
    const ok = await st.confirm({
      title: permanent
        ? "Удалить заказ и больше не создавать заказы с этого номера?"
        : "Удалить заказ разово?",
      text: permanent
        ? "Номер попадёт в список «не клиент» и синхронизируется со всеми устройствами: входящие звонки с него больше не будут создавать черновики."
        : "Заказ будет удалён. Следующий звонок с этого номера снова создаст черновик.",
      okLabel: "Удалить",
      danger: true,
    });
    if (!ok) return;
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
    const targets: Order[] = [order];
    if (permanent && k) {
      for (const x of snap.orders || []) {
        if (!x || x.id === order.id || x.deleted) continue;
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
    try {
      await st.mutateBatch(items);
      st.toast(
        permanent
          ? "Заказ удалён: контакт — не клиент (навсегда)"
          : "Заказ удалён: не клиент (разово)",
      );
      onClose();
    } catch {
      st.toast("Не удалось сохранить");
    }
  };

  const moveRoute = async (dir: -1 | 1) => {
    if (!me || !order.courierId) return;
    const list = (snap.orders || [])
      .filter(
        (x) =>
          !x.deleted &&
          x.courierId === me.id &&
          x.deliveryDate === order.deliveryDate &&
          x.status !== "delivered" &&
          x.status !== "cancelled",
      )
      .sort((a, b) => (a.routeSeq || 9999) - (b.routeSeq || 9999));
    const idx = list.findIndex((x) => x.id === order.id);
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

  const courierOptions = [
    { value: "", label: "Не назначен" },
    ...couriers.map((c) => ({ value: c.id, label: c.name || "Курьер" })),
  ];
  if (
    order.courierId &&
    !courierOptions.some((o) => o.value === order.courierId)
  ) {
    courierOptions.push({
      value: order.courierId,
      label: courier?.name || "Курьер",
    });
  }

  const changeCourier = (cid: string) => {
    const p: Partial<Order> = { courierId: cid };
    if (!cid) {
      p.status = "new";
      p.routeSeq = 0;
    } else if (status === "new" || !order.courierId) {
      p.status = "assigned";
      const maxSeq = (snap.orders || [])
        .filter(
          (x) => x.courierId === cid && x.deliveryDate === order.deliveryDate,
        )
        .reduce((m, x) => Math.max(m, Number(x.routeSeq) || 0), 0);
      p.routeSeq = maxSeq + 1;
    }
    void patch(
      p,
      "courier",
      cid
        ? `Назначен: ${couriers.find((c) => c.id === cid)?.name || "курьер"}`
        : "Перенесён в новые заказы",
    );
  };

  const assignAndSend = async () => {
    const now = Date.now();
    const p: Partial<Order> = { status: "sent", sentAt: now };
    await patch(p, "send", "Отправлено курьеру");
  };

  const saveQuickEdits = async () => {
    const p: Partial<Order> = {};
    if (editNote !== null) p.note = editNote;
    if (editPayment !== null) p.payment = editPayment;
    if (editPaymentDetails !== null) p.paymentDetails = editPaymentDetails;
    await patch(p, "quick", "Сохранено");
    setEditNote(null);
    setEditPayment(null);
    setEditPaymentDetails(null);
  };

  const hasHistory = Array.isArray(order.history) && order.history.length > 0;

  return (
    <Modal
      title={order.addressText || "Без адреса"}
      sub={
        <span className="row gap6 wrap">
          <StatusBadge status={status} />
          <span>
            Доставка {order.deliveryDate ? fmtDateRu(order.deliveryDate) : "—"}
          </span>
          {courier && <span>· {courier.name}</span>}
          {districtName && <span>· {districtName}</span>}
        </span>
      }
      onClose={onClose}
      size="md"
      footer={
        <>
          {isDispatcher && (
            <button className="btn ghost left" onClick={() => onEdit(order)}>
              <Pencil size={15} /> Редактировать
            </button>
          )}
          <button className="btn outline" onClick={onClose}>
            Закрыть
          </button>
          {isDispatcher && status === "new" && (
            <button
              className="btn primary"
              onClick={() => changeCourier(order.courierId || "")}
              disabled={!!busy || !order.courierId}
            >
              <UserCheck size={15} /> Назначить курьера
            </button>
          )}
          {isDispatcher && order.courierId && status === "assigned" && (
            <button
              className="btn primary"
              onClick={() => void assignAndSend()}
              disabled={!!busy}
            >
              {busy === "send" ? <WaitDots /> : <Send size={15} />} Отправить
              курьеру
            </button>
          )}
          {isDispatcher &&
            order.courierId &&
            ["sent", "viewed", "received"].includes(status) && (
              <button
                className="btn outline"
                onClick={() =>
                  void patch(
                    {
                      status: "assigned",
                      sentAt: 0,
                      viewedAt: 0,
                      receivedAt: 0,
                    },
                    "unsend",
                    "Отправка курьеру отменена",
                  )
                }
                disabled={!!busy}
              >
                <RotateCcw size={15} /> Отменить отправку
              </button>
            )}
          {isCourierOwner && !["delivered", "cancelled"].includes(status) && (
            <button
              className="btn primary"
              onClick={() =>
                void patch({ status: "delivered" }, "deliver", "Доставлено")
              }
              disabled={!!busy}
            >
              <Check size={16} /> Доставлено
            </button>
          )}
        </>
      }
    >
      <div className="col gap12">
        <div className="order-card-head">
          <div className="row gap8 wrap">
            <span
              className="chip accent strong"
              style={{ height: 28, fontSize: 13 }}
            >
              {order.bottles || 0} бут.
            </span>
            <span className="chip" style={{ height: 28, fontSize: 13 }}>
              {order.kind === "exchange"
                ? "Обмен"
                : order.kind === "pump"
                  ? "Только помпа"
                  : "Вода"}
            </span>
            <span className="chip" style={{ height: 28, fontSize: 13 }}>
              {paymentLabel(order.payment)}
            </span>
            {order.isOrg && (
              <span className="chip" style={{ height: 28, fontSize: 13 }}>
                Организация
              </span>
            )}
            <span className="spacer" />
            <span className="prefix-total">
              {order.payment === "cashless"
                ? `${Number(order.priceTotal) || 0} ₽`
                : money(order.priceTotal)}
            </span>
          </div>
          {tags.length > 0 && (
            <div className="row gap4 wrap">
              {tags.map((t) => (
                <span key={t} className="chip">
                  {t}
                </span>
              ))}
            </div>
          )}
        </div>

        <div className="form-grid">
          <div className="field">
            <span className="label">Телефон</span>
            {canSeePhone ? (
              phone ? (
                <div className="row gap6">
                  <span className="strong grow num">{phone}</span>
                  <button
                    className="btn sm soft"
                    onClick={() => void callPhone(phone)}
                  >
                    {isAndroidRuntime() ? (
                      <Phone size={14} />
                    ) : (
                      <Copy size={14} />
                    )}
                    {isAndroidRuntime() ? "Позвонить" : "Копировать"}
                  </button>
                </div>
              ) : (
                <span className="dim">Не указан</span>
              )
            ) : (
              <span className="dim">Скрыт настройками доступа</span>
            )}
          </div>
          <div className="field">
            <span className="label">Курьер</span>
            {isDispatcher ? (
              <Select
                value={order.courierId || ""}
                options={courierOptions}
                onChange={changeCourier}
              />
            ) : (
              <span className="strong">{courier?.name || "Не назначен"}</span>
            )}
          </div>
          <div className="field">
            <span className="label">Оплата</span>
            {isDispatcher || isCourierOwner ? (
              <Select
                value={editPayment ?? order.payment ?? "cash"}
                options={[
                  { value: "cash", label: "Наличные" },
                  { value: "cashless", label: "Безнал" },
                  { value: "terminal", label: "Терминал" },
                ]}
                onChange={(v) => setEditPayment(v)}
              />
            ) : (
              <span>{paymentLabel(order.payment)}</span>
            )}
          </div>
          <div className="field">
            <span className="label">Детали оплаты</span>
            {isDispatcher || isCourierOwner ? (
              <input
                className="input"
                value={editPaymentDetails ?? order.paymentDetails ?? ""}
                placeholder="Например, сдача с 5000"
                onChange={(e) => setEditPaymentDetails(e.target.value)}
              />
            ) : (
              <span>{order.paymentDetails || "—"}</span>
            )}
          </div>
          <div className="field span2">
            <span className="label">Примечание</span>
            {isDispatcher || isCourierOwner ? (
              <textarea
                className="textarea"
                rows={2}
                value={editNote ?? order.note ?? ""}
                placeholder="Подъезд, домофон, пожелания"
                onChange={(e) => setEditNote(e.target.value)}
              />
            ) : (
              <span>{order.note || "—"}</span>
            )}
          </div>
        </div>

        {(editNote !== null ||
          editPayment !== null ||
          editPaymentDetails !== null) && (
          <div className="row gap8">
            <button
              className="btn primary sm"
              onClick={() => void saveQuickEdits()}
              disabled={!!busy}
            >
              Сохранить изменения
            </button>
            <button
              className="btn ghost sm"
              onClick={() => {
                setEditNote(null);
                setEditPayment(null);
                setEditPaymentDetails(null);
              }}
            >
              Отменить
            </button>
          </div>
        )}

        {isDispatcher && (
          <div className="row gap6 wrap">
            {status !== "delivered" && status !== "cancelled" && (
              <>
                <button
                  className="btn sm outline"
                  onClick={() => void patch({ status: "viewed" }, "viewed")}
                  disabled={!!busy || status === "viewed"}
                >
                  Просмотрено
                </button>
                <button
                  className="btn sm outline"
                  onClick={() =>
                    void patch(
                      {
                        status: "received",
                        receivedAt: order.receivedAt || Date.now(),
                        viewedAt: order.viewedAt || Date.now(),
                      },
                      "received",
                      "Отмечено «Принял»",
                    )
                  }
                  disabled={!!busy || status === "delivered"}
                >
                  Принял
                </button>
                <button
                  className="btn sm ok"
                  style={{ background: "var(--ok-soft)", color: "var(--ok)" }}
                  onClick={() =>
                    void patch(
                      {
                        status: "delivered",
                        deliveredAt: Date.now(),
                        receivedAt: order.receivedAt || Date.now(),
                        viewedAt: order.viewedAt || Date.now(),
                      },
                      "deliver",
                      "Доставлено",
                    )
                  }
                  disabled={!!busy}
                >
                  <Check size={14} /> Доставлено
                </button>
              </>
            )}
            {status === "assigned" && (
              <button
                className="btn sm soft"
                onClick={() => void patch({ status: "assigned" }, "noop")}
                disabled
                style={{ display: "none" }}
              >
                назначен
              </button>
            )}
            {status !== "cancelled" && (
              <button
                className="btn sm ghost"
                onClick={() =>
                  void patch({ status: "cancelled" }, "cancel", "Заказ отменён")
                }
                disabled={!!busy}
              >
                <X size={14} /> Отменить
              </button>
            )}
            {status !== "deleted" && (
              <button
                className="btn sm danger"
                onClick={() =>
                  void patch({ deleted: true }, "delete", "Заказ удалён")
                }
                disabled={!!busy}
              >
                <Trash2 size={14} /> Удалить
              </button>
            )}
          </div>
        )}

        {isCourierOwner && (
          <div className="row gap6 wrap">
            {status !== "delivered" && status !== "cancelled" && (
              <>
                <button
                  className="btn sm outline"
                  onClick={() => void moveRoute(-1)}
                >
                  <ArrowUp size={14} /> Выше
                </button>
                <button
                  className="btn sm outline"
                  onClick={() => void moveRoute(1)}
                >
                  <ArrowDown size={14} /> Ниже
                </button>
                {status === "sent" && (
                  <button
                    className="btn sm soft"
                    onClick={() =>
                      void patch(
                        {
                          status: "received",
                          receivedAt: Date.now(),
                          viewedAt: Date.now(),
                        },
                        "received",
                        "Отмечено «Принял»",
                      )
                    }
                    disabled={!!busy}
                  >
                    Принял
                  </button>
                )}
                {status === "sent" || status === "received" ? (
                  <button
                    className="btn sm outline"
                    onClick={() =>
                      void patch(
                        { status: "viewed", viewedAt: Date.now() },
                        "viewed",
                      )
                    }
                    disabled={!!busy}
                  >
                    Просмотрено
                  </button>
                ) : null}
              </>
            )}
            {status === "delivered" && (
              <button
                className="btn sm outline"
                onClick={() =>
                  void patch(
                    { status: "sent", deliveredAt: 0 },
                    "return",
                    "Возвращено в неотвезённые",
                  )
                }
                disabled={!!busy}
              >
                <RotateCcw size={14} /> Вернуть в работу
              </button>
            )}
          </div>
        )}

        {isDispatcher && phone && (
          <div className="contact-nonclient">
            <div className="grow">
              <div className="strong small">Контакт — не клиент</div>
              <div className="hint">
                «Навсегда» — удалить заказ и добавить номер в список не
                клиентов; «разово» — просто удалить заказ.
              </div>
            </div>
            <button
              className="btn sm outline"
              onClick={() => void markNotClient(false)}
            >
              <PhoneOff size={14} /> Удалить: разово
            </button>
            <button
              className="btn sm danger"
              onClick={() => void markNotClient(true)}
            >
              <PhoneOff size={14} /> Удалить: навсегда
            </button>
          </div>
        )}

        <div className="order-facts small muted">
          <span>
            <Clock size={13} /> Создан {fmtDateTime(order.createdAt)}
          </span>
          {order.sentAt ? (
            <span>Отправлен {fmtDateTime(order.sentAt)}</span>
          ) : null}
          {order.receivedAt ? (
            <span>Принят {fmtDateTime(order.receivedAt)}</span>
          ) : null}
          {order.viewedAt ? (
            <span>Просмотрен {fmtDateTime(order.viewedAt)}</span>
          ) : null}
          {order.deliveredAt ? (
            <span>Доставлен {fmtDateTime(order.deliveredAt)}</span>
          ) : null}
          <span>Изменён {fmtDateTime(order.updatedAt)}</span>
          {order.callAuto ? (
            <span>Создан из звонка {fmtDateTime(order.callAt)}</span>
          ) : null}
        </div>

        {hasHistory && (
          <div>
            <div className="section-title row gap6">
              <History size={14} /> История изменений
            </div>
            <div className="hist">
              {order
                .history!.slice()
                .reverse()
                .map((h, i) => (
                  <div className="hist-item" key={i}>
                    <div>
                      <span className="who">{h.authorName || "Система"}</span>{" "}
                      <span className="when">· {fmtHistoryTime(h.at)}</span>
                    </div>
                    <div>{formatHistoryChanges(h.changes) || "изменение"}</div>
                  </div>
                ))}
            </div>
          </div>
        )}
      </div>
    </Modal>
  );
}
