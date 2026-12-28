import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  api,
  errText,
  isAndroidRuntime,
  isTauri,
  nativeCall,
  type AppState,
  type Mutation,
  type Order,
  type Role,
  type Snapshot,
  type User,
} from "./api";

export type ThemeMode = "light" | "dark" | "system";

export interface ConfirmRequest {
  title: string;
  text?: string;
  okLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
}

interface StoreValue {
  state: AppState;
  stateLoaded: boolean;
  snap: Snapshot | null;
  me: User | null;
  roles: Role[];
  isAdmin: boolean;
  isDispatcher: boolean;
  isCourier: boolean;
  isHelper: boolean;
  themeMode: ThemeMode;
  isDark: boolean;
  setThemeMode: (m: ThemeMode) => void;
  applyState: (s: AppState) => void;
  applyWrapped: (res: any) => boolean;
  refresh: (force?: boolean) => Promise<void>;
  syncing: boolean;
  doSync: () => Promise<void>;
  call: <T = any>(method: string, ...args: any[]) => Promise<T>;
  mutate: (entity: string, data: Record<string, any>) => Promise<AppState>;
  mutateBatch: (items: Mutation[]) => Promise<AppState>;
  optimisticOrder: (data: Partial<Order> & { id: string }) => void;
  toast: (msg: string) => void;
  toastMsg: string;
  confirm: (req: ConfirmRequest) => Promise<boolean>;
  confirmReq: ConfirmRequest | null;
  resolveConfirm: (ok: boolean) => void;
  appVersion: string;
}

const EMPTY_STATE: AppState = {
  serverUrl: "",
  hasToken: false,
  snapshot: null,
  pendingCount: 0,
  lastSyncAt: 0,
  lastError: "",
  callDrafts: [],
  draftsRev: 0,
};

const CACHE_KEY = "wd-state-cache-v1";
const THEME_KEY = "wd-theme";
const ACCENT_KEY = "wd-accent";

function loadCache(): AppState | null {
  try {
    const raw = localStorage.getItem(CACHE_KEY);
    if (!raw) return null;
    const v = JSON.parse(raw);
    if (v && typeof v === "object" && "hasToken" in v)
      return { ...EMPTY_STATE, ...v };
  } catch {
    /* ignore */
  }
  return null;
}

function darkFromMode(mode: ThemeMode): boolean {
  if (mode === "dark") return true;
  if (mode === "light") return false;
  try {
    return window.matchMedia("(prefers-color-scheme: dark)").matches;
  } catch {
    return false;
  }
}

function applyThemeAttr(mode: ThemeMode): boolean {
  const dark = darkFromMode(mode);
  document.documentElement.setAttribute("data-theme", dark ? "dark" : "light");
  try {
    document
      .querySelector('meta[name="theme-color"]')
      ?.setAttribute("content", dark ? "#08121a" : "#eef3f7");
  } catch {
    /* ignore */
  }
  return dark;
}

const StoreContext = createContext<StoreValue | null>(null);

export function StoreProvider({ children }: { children: React.ReactNode }) {
  const cached = useMemo(loadCache, []);
  const [state, setState] = useState<AppState>(cached || EMPTY_STATE);
  const [stateLoaded, setStateLoaded] = useState<boolean>(!!cached);
  const [toastMsg, setToastMsg] = useState("");
  const [syncing, setSyncing] = useState(false);
  const [confirmReq, setConfirmReq] = useState<ConfirmRequest | null>(null);
  const confirmResolver = useRef<((ok: boolean) => void) | null>(null);
  const [themeMode, setThemeModeState] = useState<ThemeMode>(() => {
    try {
      const saved = localStorage.getItem(THEME_KEY);
      if (saved === "light" || saved === "dark" || saved === "system")
        return saved;
    } catch {
      /* ignore */
    }
    return "light";
  });
  const [isDark, setIsDark] = useState<boolean>(() => darkFromMode(themeMode));
  const [appVersion, setAppVersion] = useState("1.0.0");

  const stateRef = useRef(state);
  stateRef.current = state;
  const stampRef = useRef<string | null>(null);
  const mutationSerial = useRef(0);
  const cacheTimer = useRef<number | null>(null);
  const toastTimer = useRef<number | null>(null);
  const stateLoadedRef = useRef(stateLoaded);
  stateLoadedRef.current = stateLoaded;

  const writeCacheNow = useCallback(() => {
    try {
      localStorage.setItem(CACHE_KEY, JSON.stringify(stateRef.current));
    } catch {
      /* quota */
    }
  }, []);

  const scheduleCacheWrite = useCallback(() => {
    if (cacheTimer.current) window.clearTimeout(cacheTimer.current);
    cacheTimer.current = window.setTimeout(() => {
      cacheTimer.current = null;
      writeCacheNow();
    }, 250);
  }, [writeCacheNow]);

  const applyState = useCallback(
    (s: AppState) => {
      if (!s || typeof s !== "object") return;
      setState({ ...EMPTY_STATE, ...s });
      setStateLoaded(true);
      scheduleCacheWrite();
    },
    [scheduleCacheWrite],
  );

  const toast = useCallback((msg: string) => {
    setToastMsg(msg);
    if (toastTimer.current) window.clearTimeout(toastTimer.current);
    toastTimer.current = window.setTimeout(() => setToastMsg(""), 2800);
  }, []);

  const applyWrapped = useCallback(
    (res: any): boolean => {
      if (!res) return false;
      if (res.ok === false) {
        toast(String(res.error || "Ошибка"));
        return false;
      }
      if (res.state) applyState(res.state);
      return res.ok !== false;
    },
    [applyState, toast],
  );

  const refresh = useCallback(
    async (force = false) => {
      try {
        const epoch = mutationSerial.current;
        const stampRaw = await api<any>("get_state_stamp");
        const stamp = JSON.stringify(stampRaw);
        if (epoch !== mutationSerial.current) return;
        if (!force && stateLoadedRef.current && stamp === stampRef.current)
          return;
        const st = await api<AppState>("get_state");
        if (epoch !== mutationSerial.current) return;
        applyState(st);
        stampRef.current = stamp;
      } catch (e) {
        console.warn("refresh", e);
      }
    },
    [applyState],
  );

  // первичная загрузка, опрос, фокус, кэш
  useEffect(() => {
    void refresh(true);
    const timer = window.setInterval(() => {
      const s = stateRef.current;
      if (!stateLoadedRef.current || s.hasToken) void refresh(false);
    }, 4000);
    const onFocus = () => void refresh(false);
    const onVisible = () => {
      if (document.visibilityState === "visible") void refresh(false);
    };
    const onPageHide = () => writeCacheNow();
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVisible);
    window.addEventListener("pagehide", onPageHide);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVisible);
      window.removeEventListener("pagehide", onPageHide);
    };
  }, [refresh, writeCacheNow]);

  // тема
  useEffect(() => {
    const dark = applyThemeAttr(themeMode);
    setIsDark(dark);
    try {
      localStorage.setItem(THEME_KEY, themeMode);
    } catch {
      /* ignore */
    }
    if (isTauri() && isAndroidRuntime()) {
      void nativeCall("setTheme", { dark }).catch(() => undefined);
    }
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = () => {
      if (themeMode === "system") {
        const d = applyThemeAttr("system");
        setIsDark(d);
        if (isTauri() && isAndroidRuntime())
          void nativeCall("setTheme", { dark: d }).catch(() => undefined);
      }
    };
    mq.addEventListener?.("change", onChange);
    return () => mq.removeEventListener?.("change", onChange);
  }, [themeMode]);

  // версия приложения
  useEffect(() => {
    void api<any>("app_info")
      .then((info) => {
        if (info?.version) setAppVersion(String(info.version));
      })
      .catch(() => undefined);
  }, []);

  const setThemeMode = useCallback((m: ThemeMode) => setThemeModeState(m), []);

  const call = useCallback(
    async <T,>(method: string, ...args: any[]): Promise<T> => {
      return api<T>(method, ...args);
    },
    [],
  );

  const doSync = useCallback(async () => {
    if (syncing) return;
    setSyncing(true);
    const started = Date.now();
    try {
      const st = await api<AppState>("sync");
      mutationSerial.current++;
      applyState(st);
      stampRef.current = null;
    } catch {
      toast("Не удалось синхронизироваться");
    } finally {
      const left = 600 - (Date.now() - started);
      if (left > 0) await new Promise((r) => window.setTimeout(r, left));
      setSyncing(false);
    }
  }, [applyState, syncing, toast]);

  // при возврате в приложение и появлении сети сразу синхронизируемся, не ждём таймер
  useEffect(() => {
    const syncNow = () => {
      if (!stateRef.current.hasToken) return;
      if (document.visibilityState === "visible") void doSync();
    };
    const onOnline = () => syncNow();
    const onVisible = () => syncNow();
    window.addEventListener("online", onOnline);
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      window.removeEventListener("online", onOnline);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [doSync]);

  const mutate = useCallback(
    async (entity: string, data: Record<string, any>): Promise<AppState> => {
      mutationSerial.current++;
      try {
        const st = await api<AppState>("mutate", entity, data);
        applyState(st);
        stampRef.current = null;
        return st;
      } finally {
        mutationSerial.current++;
      }
    },
    [applyState],
  );

  const mutateBatch = useCallback(
    async (items: Mutation[]): Promise<AppState> => {
      mutationSerial.current++;
      try {
        const st = await api<AppState>("mutate_batch", items);
        applyState(st);
        stampRef.current = null;
        return st;
      } finally {
        mutationSerial.current++;
      }
    },
    [applyState],
  );

  const optimisticOrder = useCallback(
    (data: Partial<Order> & { id: string }) => {
      setState((prev) => {
        if (!prev.snapshot) return prev;
        const orders = Array.isArray(prev.snapshot.orders)
          ? prev.snapshot.orders.slice()
          : [];
        const idx = orders.findIndex((x) => x.id === data.id);
        if (idx >= 0) orders[idx] = { ...orders[idx], ...data };
        else orders.push({ ...(data as Order) });
        return { ...prev, snapshot: { ...prev.snapshot, orders } };
      });
    },
    [],
  );

  const confirm = useCallback((req: ConfirmRequest) => {
    return new Promise<boolean>((resolve) => {
      confirmResolver.current = resolve;
      setConfirmReq(req);
    });
  }, []);

  const resolveConfirm = useCallback((ok: boolean) => {
    setConfirmReq(null);
    confirmResolver.current?.(ok);
    confirmResolver.current = null;
  }, []);

  const snap = state.snapshot;
  const me = snap?.me && snap.me.id ? snap.me : null;
  const roles = (me?.roles || []) as Role[];
  const isAdmin = roles.includes("admin");
  const isDispatcher = isAdmin || roles.includes("dispatcher");
  const isCourier = roles.includes("courier");
  const isHelper = roles.includes("helper");

  // сброс метки при смене пользователя
  useEffect(() => {
    stampRef.current = null;
  }, [me?.id]);

  const value: StoreValue = {
    state,
    stateLoaded,
    snap: snap || null,
    me,
    roles,
    isAdmin,
    isDispatcher,
    isCourier,
    isHelper,
    themeMode,
    isDark,
    setThemeMode,
    applyState,
    applyWrapped,
    refresh,
    syncing,
    doSync,
    call,
    mutate,
    mutateBatch,
    optimisticOrder,
    toast,
    toastMsg,
    confirm,
    confirmReq,
    resolveConfirm,
    appVersion,
  };
  return (
    <StoreContext.Provider value={value}>{children}</StoreContext.Provider>
  );
}

export function useStore(): StoreValue {
  const ctx = useContext(StoreContext);
  if (!ctx) throw new Error("StoreProvider missing");
  return ctx;
}

export { errText };
