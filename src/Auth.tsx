import React, { useState } from "react";
import {
  ArrowRight,
  BarChart3,
  Eye,
  EyeOff,
  LockKeyhole,
  Map,
  Moon,
  PhoneCall,
  Sun,
  Truck,
} from "lucide-react";
import { errText } from "./api";
import { useStore } from "./store";
import { Logo, WaitDots } from "./ui";

export function SplashScreen({ text = "Загрузка данных" }: { text?: string }) {
  return (
    <div className="boot-screen">
      <div className="boot-card">
        <Logo size={52} />
        <div className="boot-title">Водовоз</div>
        <div className="boot-text">
          {text}
          <WaitDots />
        </div>
      </div>
    </div>
  );
}

export function AccountLoading({ onRetry }: { onRetry: () => void }) {
  const st = useStore();
  return (
    <div className="boot-screen">
      <div className="boot-card">
        <Logo size={52} />
        <div className="boot-title">Водовоз</div>
        <div className="boot-text">
          Загружаю данные аккаунта
          <WaitDots />
        </div>
        {st.state.lastError ? (
          <div className="error-text">{st.state.lastError}</div>
        ) : null}
        <button className="btn soft" onClick={onRetry}>
          Повторить
        </button>
      </div>
    </div>
  );
}

export function AuthScreen() {
  const st = useStore();
  const [mode, setMode] = useState<"staff" | "admin">("staff");
  const [login, setLogin] = useState("");
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  const submit = async (e?: React.FormEvent) => {
    e?.preventDefault();
    if (busy) return;
    setError("");
    const l = mode === "admin" ? login.trim() || "admin" : login.trim();
    if (!l) {
      setError("Введите логин");
      return;
    }
    if (!password) {
      setError("Введите пароль");
      return;
    }
    setBusy(true);
    try {
      const res = await st.call<any>("login", l, password);
      if (res && res.ok === false) {
        setError(String(res.error || "Не удалось войти"));
        return;
      }
      if (res && res.state) {
        st.applyState(res.state);
        setPassword("");
      } else {
        setError("Не удалось войти");
      }
    } catch (e2) {
      setError(errText(e2) || "Нет связи с сервером");
    } finally {
      setBusy(false);
    }
  };

  const switchMode = (m: "staff" | "admin") => {
    setMode(m);
    setError("");
    if (m === "admin" && !login) setLogin("admin");
    if (m === "staff" && login === "admin" && !password) setLogin("");
  };

  const toggleTheme = () => st.setThemeMode(st.isDark ? "light" : "dark");

  return (
    <div className="auth">
      <div className="auth-art">
        <div className="brand">
          <Logo size={38} />
          <div>
            <div className="brand-name">Водовоз</div>
            <div className="brand-sub">доставка воды · рабочее место</div>
          </div>
        </div>
        <div className="auth-hero">
          <h1>Вся доставка воды в одном спокойном пульте.</h1>
          <p>
            Заказы, курьеры, маршруты, касса и звонки — собраны в одном месте и
            работают даже без сети.
          </p>
          <div className="auth-points">
            <div className="auth-point">
              <span className="glyph">
                <Truck size={15} />
              </span>
              Заказы и маршруты дня: канбан, ленты курьеров, авто-маршрут
            </div>
            <div className="auth-point">
              <span className="glyph">
                <Map size={15} />
              </span>
              Планировщик рейсов по карте с подсказками адресов
            </div>
            <div className="auth-point">
              <span className="glyph">
                <BarChart3 size={15} />
              </span>
              Касса, зарплата, отчёты и история без ручных подсчётов
            </div>
            <div className="auth-point">
              <span className="glyph">
                <PhoneCall size={15} />
              </span>
              Звонки на Android превращаются в черновики заказов
            </div>
          </div>
        </div>
        <div className="auth-foot">
          WaterDelivery · офлайн-синхронизация с облачной базой
        </div>
      </div>
      <div className="auth-panel">
        <div className="auth-panel-top">
          <button
            type="button"
            className="auth-theme"
            onClick={toggleTheme}
            title="Переключить тему"
          >
            {st.isDark ? <Sun size={14} /> : <Moon size={14} />}
            {st.isDark ? "Светлая тема" : "Тёмная тема"}
          </button>
        </div>
        <form className="auth-card" onSubmit={submit}>
          <div>
            <h2>Вход в систему</h2>
          </div>
          <p className="lead">
            Логин и пароль выдаёт администратор. Вход нужен для синхронизации
            заказов и настроек.
            {mode === "admin" && (
              <>
                {" "}
                Администратор может войти и без сети — если уже входил на этом
                устройстве.
              </>
            )}
          </p>
          <div className="seg" role="tablist" aria-label="Тип входа">
            <button
              type="button"
              className={mode === "staff" ? "on" : ""}
              onClick={() => switchMode("staff")}
              role="tab"
              aria-selected={mode === "staff"}
            >
              Сотрудник
            </button>
            <button
              type="button"
              className={mode === "admin" ? "on" : ""}
              onClick={() => switchMode("admin")}
              role="tab"
              aria-selected={mode === "admin"}
            >
              Администратор
            </button>
          </div>
          <div className="auth-form">
            <label className="field">
              <span className="label">Имя или логин</span>
              <input
                className="input"
                value={login}
                onChange={(e) => setLogin(e.target.value)}
                placeholder={
                  mode === "admin"
                    ? "admin"
                    : "Имя или логин (например, Сергей)"
                }
                autoComplete="username"
                autoCapitalize="none"
                autoFocus
                disabled={busy}
              />
            </label>
            <label className="field">
              <span className="label">Пароль</span>
              <span className="auth-pass">
                <input
                  className="input"
                  type={showPassword ? "text" : "password"}
                  value={password}
                  onChange={(e) => setPassword(e.target.value)}
                  placeholder="••••••"
                  autoComplete="current-password"
                  disabled={busy}
                />
                <button
                  type="button"
                  className="auth-eye"
                  onClick={() => setShowPassword((v) => !v)}
                  aria-label={
                    showPassword ? "Скрыть пароль" : "Показать пароль"
                  }
                  title={showPassword ? "Скрыть пароль" : "Показать пароль"}
                  tabIndex={-1}
                >
                  {showPassword ? <EyeOff size={17} /> : <Eye size={17} />}
                </button>
              </span>
            </label>
            {error && (
              <div className="alert danger" role="alert">
                <LockKeyhole size={16} style={{ flex: "none", marginTop: 1 }} />
                <span>{error}</span>
              </div>
            )}
            <button
              className="btn primary lg block"
              type="submit"
              disabled={busy}
            >
              {busy ? (
                <>
                  Вхожу
                  <WaitDots />
                </>
              ) : (
                <>
                  Войти
                  <ArrowRight size={17} />
                </>
              )}
            </button>
          </div>
          <div className="hint">
            Заявки на доступ отключены: сотрудников создаёт администратор в
            разделе «Сотрудники».
          </div>
        </form>
      </div>
    </div>
  );
}
