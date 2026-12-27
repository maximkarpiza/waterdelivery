import React, { useMemo, useState } from "react";
import {
  BarChart3,
  ClipboardList,
  History,
  LogOut,
  MapPin,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  PhoneCall,
  RefreshCw,
  Route,
  Settings,
  ShieldCheck,
  Sun,
  Users,
  Wallet,
} from "lucide-react";
import { fmtDateTime, fmtTime } from "../logic";
import { useStore } from "../store";
import { Logo } from "../ui";
import { OrdersBoard } from "./OrdersBoard";
import { AddressesPage } from "./AddressesPage";
import { CashPage, ReportsPage } from "./MoneyPages";
import { RoutesPage } from "./RoutesPage";
import { CallsPage, HistoryPage, AuditPage } from "./MiscPages";
import { StaffPage } from "./StaffPage";
import { SettingsPage } from "./SettingsPage";

type TabId =
  | "orders"
  | "addresses"
  | "cash"
  | "reports"
  | "routes"
  | "calls"
  | "history"
  | "staff"
  | "audit"
  | "settings";

const PAGE_META: Record<TabId, { title: string; sub: string }> = {
  orders: {
    title: "Заказы",
    sub: "Канбан дня: перетаскивайте карточки, выделяйте несколько и передавайте курьерам",
  },
  addresses: {
    title: "Адреса",
    sub: "Справочник адресов, районы, дубли и слияние",
  },
  cash: {
    title: "Касса и зарплата",
    sub: "Наличные, безнал, траты, вычеты, смены и расчёт «К сдаче»",
  },
  reports: {
    title: "Отчёты",
    sub: "День, неделя или месяц: показатели, курьеры, районы",
  },
  routes: {
    title: "Маршруты",
    sub: "Планировщик рейсов по заказам дня: геокодинг, OSRM, карта и остатки",
  },
  calls: { title: "Звонки", sub: "Общая история звонков с Android-устройств" },
  history: {
    title: "История доставок",
    sub: "Доставленные заказы за выбранный период",
  },
  staff: {
    title: "Сотрудники",
    sub: "Учётные записи, роли, права, ставки и сброс доступа",
  },
  audit: {
    title: "Аудит",
    sub: "Локальный журнал изменений на этом устройстве",
  },
  settings: {
    title: "Настройки",
    sub: "Тарифы, залог, помпы, праздники, геокодер, сервер и обновления",
  },
};

interface NavItem {
  id: TabId;
  label: string;
  icon: React.ReactNode;
}

export function DesktopApp() {
  const st = useStore();
  const me = st.me;
  const [tab, setTab] = useState<TabId>("orders");
  const [collapsed, setCollapsed] = useState(false);

  const nav: { label: string; items: NavItem[] }[] = useMemo(() => {
    const work: NavItem[] = [
      { id: "orders", label: "Заказы", icon: <ClipboardList size={18} /> },
    ];
    if (st.isDispatcher) {
      work.push({ id: "routes", label: "Маршруты", icon: <Route size={18} /> });
      work.push({
        id: "calls",
        label: "Звонки",
        icon: <PhoneCall size={18} />,
      });
    }
    if (st.isDispatcher)
      work.push({
        id: "addresses",
        label: "Адреса",
        icon: <MapPin size={18} />,
      });

    const money: NavItem[] = [];
    if (st.isDispatcher || st.isCourier)
      money.push({
        id: "cash",
        label: "Касса и зарплата",
        icon: <Wallet size={18} />,
      });
    if (st.isDispatcher) {
      money.push({
        id: "reports",
        label: "Отчёты",
        icon: <BarChart3 size={18} />,
      });
      money.push({
        id: "history",
        label: "История",
        icon: <History size={18} />,
      });
    }

    const team: NavItem[] = [];
    if (st.isDispatcher) {
      team.push({
        id: "staff",
        label: "Сотрудники",
        icon: <Users size={18} />,
      });
      team.push({
        id: "audit",
        label: "Аудит",
        icon: <ShieldCheck size={18} />,
      });
    }
    const sections = [
      { label: "Работа", items: work },
      { label: "Деньги", items: money },
      { label: "Команда", items: team },
    ].filter((s) => s.items.length > 0);
    return sections;
  }, [st.isDispatcher, st.isCourier]);

  const meta = PAGE_META[tab];

  const syncLabel = st.syncing
    ? "Синхронизация…"
    : st.state.lastError
      ? "Нет связи"
      : st.state.pendingCount > 0
        ? `Очередь: ${st.state.pendingCount}`
        : "На связи";
  const syncTone = st.syncing
    ? "accent pulse"
    : st.state.lastError
      ? "danger"
      : st.state.pendingCount > 0
        ? "warn"
        : "ok";

  const logout = async () => {
    const ok = await st.confirm({
      title: "Выйти из аккаунта?",
      text: "Локальные рабочие данные и неотправленная очередь на этом устройстве будут очищены.",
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
  };

  const rolesText = (me?.roles || [])
    .map(
      (r) =>
        ({
          admin: "Администратор",
          dispatcher: "Диспетчер",
          courier: "Курьер",
          helper: "Помощник",
        })[r] || r,
    )
    .join(", ");

  return (
    <div className={`shell ${collapsed ? "collapsed" : ""}`}>
      <aside className="sidebar">
        <div className="brand">
          <Logo size={34} />
          <div className="hide-collapsed">
            <div className="brand-name">Водовоз</div>
            <div className="brand-sub">доставка воды</div>
          </div>
        </div>
        {nav.map((section) => (
          <React.Fragment key={section.label}>
            <div className="nav-label hide-collapsed">{section.label}</div>
            {section.items.map((it) => (
              <button
                key={it.id}
                className={`nav-item ${tab === it.id ? "on" : ""}`}
                onClick={() => setTab(it.id)}
                title={collapsed ? it.label : undefined}
              >
                {it.icon}
                <span className="hide-collapsed">{it.label}</span>
              </button>
            ))}
          </React.Fragment>
        ))}
        <div className="spacer" />
        <div className="sidebar-foot">
          <button
            className={`nav-item ${tab === "settings" ? "on" : ""}`}
            onClick={() => setTab("settings")}
            title={collapsed ? "Настройки" : undefined}
          >
            <Settings size={18} />
            <span className="hide-collapsed">Настройки</span>
          </button>
          <div className={`sync-card ${collapsed ? "hide-collapsed" : ""}`}>
            <div className="t">
              <span className={`dot ${syncTone}`} />
              {syncLabel}
            </div>
            <div className={`s ${st.state.lastError ? "err" : ""}`}>
              {st.state.lastError
                ? st.state.lastError
                : st.state.lastSyncAt
                  ? `Синхронизировано ${fmtTime(st.state.lastSyncAt)}`
                  : "Ещё не синхронизировано"}
            </div>
          </div>
          <div className="side-user">
            <span className="avatar sm">
              {(me?.name || "?").slice(0, 1).toUpperCase()}
            </span>
            <div className="grow hide-collapsed">
              <div className="nm ellipsis">{me?.name || "Сотрудник"}</div>
              <div className="rl ellipsis">{rolesText}</div>
            </div>
            <button
              className="iconbtn hide-collapsed"
              title="Выйти из аккаунта"
              onClick={() => void logout()}
            >
              <LogOut size={16} />
            </button>
          </div>
        </div>
      </aside>

      <div className="main">
        <header className="topbar">
          <button
            className="iconbtn"
            onClick={() => setCollapsed((v) => !v)}
            title={collapsed ? "Развернуть меню" : "Свернуть меню"}
          >
            {collapsed ? (
              <PanelLeftOpen size={18} />
            ) : (
              <PanelLeftClose size={18} />
            )}
          </button>
          <div className="grow">
            <h1>{meta.title}</h1>
            <div className="sub ellipsis">{meta.sub}</div>
          </div>
          <div className="topbar-actions">
            {st.state.pendingCount > 0 && (
              <span className="badge warn">
                Очередь: {st.state.pendingCount}
              </span>
            )}
            {st.state.lastError && (
              <span className="badge cancel" title={st.state.lastError}>
                Нет связи
              </span>
            )}
            <button
              className="btn outline sm"
              onClick={() => void st.doSync()}
              disabled={st.syncing}
              title="Синхронизировать сейчас"
            >
              <RefreshCw size={15} className={st.syncing ? "spin" : ""} />
              {st.syncing ? "Синхронизация…" : "Синхронизировать"}
            </button>
            <button
              className="iconbtn"
              onClick={() => st.setThemeMode(st.isDark ? "light" : "dark")}
              title={st.isDark ? "Светлая тема" : "Тёмная тема"}
            >
              {st.isDark ? <Sun size={18} /> : <Moon size={18} />}
            </button>
          </div>
        </header>

        {tab === "orders" ? (
          <div className="page flush">
            <OrdersBoard />
          </div>
        ) : (
          <div
            className={`page ${tab === "addresses" || tab === "routes" ? "page-fill" : ""}`}
          >
            {tab === "addresses" && <AddressesPage />}
            {tab === "cash" && <CashPage />}
            {tab === "reports" && <ReportsPage />}
            {tab === "routes" && <RoutesPage />}
            {tab === "calls" && <CallsPage />}
            {tab === "history" && <HistoryPage />}
            {tab === "staff" && <StaffPage />}
            {tab === "audit" && <AuditPage />}
            {tab === "settings" && <SettingsPage />}
          </div>
        )}
      </div>
    </div>
  );
}
