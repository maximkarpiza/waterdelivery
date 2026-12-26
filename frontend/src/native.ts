type AnyObj = Record<string, any>;

function bridge(): any {
  return (window as any).WaterNative || null;
}

function callNative(method: string, payload: AnyObj = {}) {
  const n = bridge();
  if (!n || typeof n[method] !== "function") return;
  try {
    n[method](JSON.stringify(payload));
  } catch {
    /* нативные уведомления не должны ломать синхронизацию */
  }
}

type SnapOrder = {
  id?: string;
  courierId?: string;
  status?: string;
  addressText?: string;
  bottles?: number;
  phone?: string;
  note?: string;
  deleted?: boolean;
};

/** Уведомления и виджеты Android после применения нового снимка (аналог Tauri-плагина). */
export function onSnapshotApplied(
  oldSnap: AnyObj | null,
  newSnap: AnyObj | null,
) {
  const n = bridge();
  if (!n || !newSnap) return;
  callNative("refreshWidgets", {});

  const oldOrders: SnapOrder[] = Array.isArray(oldSnap?.orders)
    ? oldSnap!.orders
    : [];
  const oldStatus = new Map<string, string>();
  const oldIds = new Set<string>();
  for (const o of oldOrders) {
    if (!o || typeof o.id !== "string") continue;
    oldIds.add(o.id);
    oldStatus.set(o.id, String(o.status || ""));
  }

  const me = newSnap.me || {};
  const meId = String(me.id || "");
  const roles: string[] = Array.isArray(me.roles) ? me.roles : [];
  const orders: SnapOrder[] = Array.isArray(newSnap.orders)
    ? newSnap.orders
    : [];

  if (roles.includes("courier") && meId) {
    let sent = 0;
    for (const o of orders) {
      if (sent >= 3) break;
      if (!o || o.deleted) continue;
      if (o.courierId !== meId || o.status !== "sent") continue;
      const id = String(o.id || "");
      if (oldStatus.get(id) === "sent") continue;
      callNative("showOrderNotification", {
        address: o.addressText || "",
        bottles: Number(o.bottles) || 0,
        phone: o.phone || "",
        note: o.note || "",
      });
      sent++;
    }
  }

  if (roles.includes("admin") || roles.includes("dispatcher")) {
    const fresh = orders.filter(
      (o) => o && !o.deleted && !oldIds.has(String(o.id || "")),
    ).length;
    if (fresh > 0) callNative("showSummaryNotification", {});
  }
}
