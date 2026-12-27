import React, {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  Check,
  CloudDownload,
  Download,
  LogOut,
  Plus,
  RefreshCw,
  Save,
  Server,
  Trash2,
  UploadCloud,
} from "lucide-react";
import type { Snapshot } from "../api";
import { isAndroidRuntime } from "../api";
import { fmtDateTime, holidaysList, parseTariffs, type Tariff } from "../logic";
import { useStore, type ThemeMode } from "../store";
import { Alert, Field, WaitDots } from "../ui";

interface UpdateInfo {
  status: string;
  available?: boolean;
  versionName?: string;
  notes?: string;
  error?: string;
  currentVersionName?: string;
  info?: {
    versionName: string;
    notes?: string;
    assetName?: string;
    assetUrl?: string;
    sizeBytes?: number;
  };
}
interface UpdateProgress {
  ok?: boolean;
  status: string;
  version?: string;
  path?: string;
  downloaded?: number;
  total?: number;
  percent?: number;
  error?: string;
  ready?: boolean;
}

function mb(n?: number): string {
  return `${((Number(n) || 0) / 1024 / 1024).toFixed(1)} МБ`;
}

export function SettingsPage() {
  const st = useStore();
  const snap = st.snap as Snapshot;
  const settings = snap.settings || {};
  const me = st.me;
  const isAdmin = st.isAdmin;
  const isDesktop = !isAndroidRuntime();

  // ---------- черновики настроек ----------
  const [tariffs, setTariffs] = useState<Tariff[]>(() =>
    parseTariffs(settings),
  );
  const [deposit, setDeposit] = useState(() => settings.deposit || "600");
  const [pumpPrice, setPumpPrice] = useState(() => settings.pump_price || "0");
  const [city, setCity] = useState(() => settings.city || "Донецк");
  const [serviceMin, setServiceMin] = useState(
    () => settings.service_min || "10",
  );
  const [groupRadius, setGroupRadius] = useState(
    () => settings.group_radius || "100",
  );
  const [missedMin, setMissedMin] = useState(
    () => settings.missed_callback_min || "10",
  );
  const [geoKey, setGeoKey] = useState(() => settings.geoapify_key || "");
  const [holidaysText, setHolidaysText] = useState(() =>
    holidaysList(settings).join("\n"),
  );
  const [placesText, setPlacesText] = useState(() => {
    try {
      const v = JSON.parse(settings.places || "[]");
      return Array.isArray(v) ? v.join("\n") : "";
    } catch {
      return "";
    }
  });
  const [bridgeUrl, setBridgeUrl] = useState(() => settings.bridge_url || "");
  const [dbUrl, setDbUrl] = useState(() => st.state.serverUrl || "");
  const [busyKey, setBusyKey] = useState("");

  // ---------- обновления ----------
  const [version, setVersion] = useState(st.appVersion);
  const [updInfo, setUpdInfo] = useState<UpdateInfo | null>(null);
  const [updCheckBusy, setUpdCheckBusy] = useState(false);
  const [updProg, setUpdProg] = useState<UpdateProgress | null>(null);
  const [updError, setUpdError] = useState("");
  const pollRef = useRef<number | null>(null);

  const saveSetting = useCallback(
    async (key: string, value: string, okMsg = "Настройка сохранена") => {
      if (busyKey) return false;
      setBusyKey(key);
      try {
        const state = await st.mutate("setting", {
          key,
          value,
          updatedAt: Date.now(),
        });
        if (state?.lastError) {
          st.toast(state.lastError);
          return false;
        }
        st.toast(okMsg);
        return true;
      } catch {
        st.toast("Не удалось сохранить настройку");
        return false;
      } finally {
        setBusyKey("");
      }
    },
    [busyKey, st],
  );

  const saveTariffs = async () => {
    const clean = tariffs
      .map((t) => ({
        min: Math.max(0, Math.round(Number(t.min) || 0)),
        max: Math.max(0, Math.round(Number(t.max) || 0)),
        price: Math.max(0, Number(t.price) || 0),
      }))
      .filter((t) => t.min > 0 && t.price > 0);
    if (!clean.length) {
      st.toast("Добавьте хотя бы один тариф");
      return;
    }
    const sorted = clean.slice().sort((a, b) => a.min - b.min);
    if (
      await saveSetting("tariffs", JSON.stringify(sorted), "Тарифы сохранены")
    )
      setTariffs(sorted);
  };

  const saveHolidays = async () => {
    const list = Array.from(
      new Set(
        holidaysText
          .split(/[\s,;]+/)
          .map((s) => s.trim())
          .filter((s) => /^\d{4}-\d{2}-\d{2}$/.test(s)),
      ),
    ).sort();
    if (
      await saveSetting("holidays", JSON.stringify(list), "Праздники сохранены")
    )
      setHolidaysText(list.join("\n"));
  };

  const savePlaces = async () => {
    const list = Array.from(
      new Set(
        placesText
          .split("\n")
          .map((s) => s.trim())
          .filter(Boolean),
      ),
    );
    if (
      await saveSetting(
        "places",
        JSON.stringify(list),
        "Места старта и финиша сохранены",
      )
    )
      setPlacesText(list.join("\n"));
  };

  const saveGeoKey = async () => {
    await saveSetting("geoapify_key", geoKey.trim(), "Ключ Geoapify сохранён");
  };

  const saveMissed = async () => {
    const n = Math.max(
      0,
      Math.min(2880, Math.round(Number(missedMin.replace(",", ".")) || 0)),
    );
    if (
      await saveSetting(
        "missed_callback_min",
        String(n),
        "Время для пропущенных сохранено",
      )
    )
      setMissedMin(String(n));
  };

  const saveNumbers = async () => {
    const jobs: [string, string, string][] = [
      ["city", city.trim(), "Город сохранён"],
      [
        "service_min",
        String(Math.max(0, Math.min(240, Math.round(Number(serviceMin) || 0)))),
        "Время обслуживания сохранено",
      ],
      [
        "group_radius",
        String(
          Math.max(0, Math.min(1000, Math.round(Number(groupRadius) || 0))),
        ),
        "Радиус группировки сохранён",
      ],
    ];
    for (const [k, v, msg] of jobs) {
      const ok = await saveSetting(k, v, msg);
      if (!ok) break;
    }
  };

  const saveMoney = async () => {
    if (!isAdmin) {
      st.toast("Залог и цену помпы меняет только администратор");
      return;
    }
    const d = await saveSetting(
      "deposit",
      String(Math.max(0, Number(deposit) || 0)),
      "Залог сохранён",
    );
    if (d)
      await saveSetting(
        "pump_price",
        String(Math.max(0, Number(pumpPrice) || 0)),
        "Цена помпы сохранена",
      );
  };

  const saveServer = async () => {
    setBusyKey("server");
    try {
      const state = await st.call<any>("set_server", dbUrl.trim());
      if (state && state.hasOwnProperty("snapshot")) st.applyState(state);
      st.toast("Адрес сервера сохранён");
    } catch {
      st.toast("Не удалось сохранить адрес");
    } finally {
      setBusyKey("");
    }
  };

  const logout = async () => {
    const ok = await st.confirm({
      title: "Выйти из аккаунта?",
      text: "Локальные данные и очередь изменений на этом устройстве будут очищены. Неотправленные изменения пропадут.",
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

  // ---------- обновления ----------
  const pollProgress = useCallback(() => {
    if (pollRef.current) window.clearInterval(pollRef.current);
    pollRef.current = window.setInterval(async () => {
      try {
        const p = await st.call<UpdateProgress>("update_progress");
        setUpdProg(p);
        if (p.status !== "downloading") {
          if (pollRef.current) window.clearInterval(pollRef.current);
          pollRef.current = null;
        }
      } catch {
        /* ignore */
      }
    }, 500);
  }, [st]);

  useEffect(() => {
    if (!isDesktop) return;
    void st
      .call<any>("app_info")
      .then((i) => i?.version && setVersion(String(i.version)))
      .catch(() => undefined);
    void (async () => {
      try {
        const p = await st.call<UpdateProgress>("update_progress");
        if (p && p.status !== "idle") {
          setUpdProg(p);
          if (p.status === "downloading") pollProgress();
        }
      } catch {
        /* ignore */
      }
    })();
    return () => {
      if (pollRef.current) window.clearInterval(pollRef.current);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const checkUpdates = async (silent = false) => {
    if (updCheckBusy) return;
    setUpdCheckBusy(true);
    setUpdError("");
    try {
      const res = await st.call<UpdateInfo>("check_update");
      setUpdInfo(res);
      if (!silent && res.status === "up_to_date")
        st.toast("Установлена последняя версия");
      if (res.status === "error")
        setUpdError(res.error || "Ошибка проверки обновлений");
    } catch (e: any) {
      if (!silent)
        setUpdError(String(e?.message || e || "Ошибка проверки обновлений"));
    } finally {
      setUpdCheckBusy(false);
    }
  };

  const startDownload = async () => {
    const info =
      updInfo?.info ||
      (updProg?.version
        ? { versionName: updProg.version, assetUrl: "", sizeBytes: 0 }
        : null);
    if (!info) return;
    setUpdError("");
    try {
      const p = await st.call<UpdateProgress>("start_update_download", info);
      if (p && p.ok === false) {
        setUpdError(String((p as any).error || "Не удалось начать загрузку"));
        return;
      }
      setUpdProg(p);
      if (p.status === "downloading") pollProgress();
    } catch (e: any) {
      setUpdError(String(e?.message || e));
    }
  };

  const installDownloaded = async () => {
    setUpdError("");
    try {
      const res = await st.call<any>("install_downloaded_update");
      if (res && res.ok === false)
        setUpdError(String(res.error || "Не удалось запустить установщик"));
    } catch (e: any) {
      setUpdError(String(e?.message || e));
    }
  };

  useEffect(() => {
    if (isDesktop) void checkUpdates(true);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const canEditMoney = isAdmin;
  const updAvailable = updInfo?.status === "available" && updInfo.info;
  const downloading = updProg?.status === "downloading";
  const updReady = updProg?.status === "done" && updProg.ready;
  const updInstalling = updProg?.status === "installing";

  const holidayCount = useMemo(() => holidaysList(settings).length, [settings]);

  return (
    <div className="col gap14 settings-page">
      <div className="settings-grid">
        <div className="panel">
          <div className="panel-head">
            <div className="panel-title grow">Тарифы за бутыль</div>
            <button
              className="btn sm outline"
              onClick={() =>
                setTariffs([...tariffs, { min: 0, max: 0, price: 0 }])
              }
            >
              <Plus size={14} /> Тариф
            </button>
          </div>
          <div className="col gap6">
            <div className="tariff-row small dim">
              <span>от, бут.</span>
              <span>до, бут. (0 = без предела)</span>
              <span>цена за бутыль, ₽</span>
              <span />
            </div>
            {tariffs.map((t, i) => (
              <div className="tariff-row" key={i}>
                <input
                  className="input sm"
                  type="number"
                  min={0}
                  value={t.min}
                  onChange={(e) =>
                    setTariffs(
                      tariffs.map((x, j) =>
                        j === i
                          ? { ...x, min: Number(e.target.value) || 0 }
                          : x,
                      ),
                    )
                  }
                />
                <input
                  className="input sm"
                  type="number"
                  min={0}
                  value={t.max}
                  onChange={(e) =>
                    setTariffs(
                      tariffs.map((x, j) =>
                        j === i
                          ? { ...x, max: Number(e.target.value) || 0 }
                          : x,
                      ),
                    )
                  }
                />
                <input
                  className="input sm"
                  type="number"
                  min={0}
                  value={t.price}
                  onChange={(e) =>
                    setTariffs(
                      tariffs.map((x, j) =>
                        j === i
                          ? { ...x, price: Number(e.target.value) || 0 }
                          : x,
                      ),
                    )
                  }
                />
                <button
                  className="iconbtn"
                  title="Удалить тариф"
                  onClick={() => setTariffs(tariffs.filter((_, j) => j !== i))}
                >
                  <Trash2 size={15} />
                </button>
              </div>
            ))}
            <div className="hint">
              Если количество бутылей не попадает ни в один тариф, сумма
              считается по цене за бутыль из формы заказа.
            </div>
            <div className="row gap8">
              <button
                className="btn primary sm"
                onClick={() => void saveTariffs()}
                disabled={!!busyKey}
              >
                <Save size={14} /> Сохранить тарифы
              </button>
            </div>
          </div>
        </div>

        <div className="panel">
          <div className="panel-head">
            <div className="panel-title grow">Залог и помпы</div>
            {!canEditMoney && (
              <span className="badge warn">только администратор</span>
            )}
          </div>
          <div className="form-grid">
            <Field
              label="Залог за бутыль, ₽"
              hint="Используется для заказов с залогом и в кассе"
            >
              <input
                className="input"
                type="number"
                min={0}
                disabled={!canEditMoney}
                value={deposit}
                onChange={(e) => setDeposit(e.target.value)}
              />
            </Field>
            <Field
              label="Цена помпы, ₽"
              hint="Добавляется к сумме за каждую помпу"
            >
              <input
                className="input"
                type="number"
                min={0}
                disabled={!canEditMoney}
                value={pumpPrice}
                onChange={(e) => setPumpPrice(e.target.value)}
              />
            </Field>
          </div>
          <div className="row gap8 mt12">
            <button
              className="btn primary sm"
              onClick={() => void saveMoney()}
              disabled={!!busyKey || !canEditMoney}
            >
              <Save size={14} /> Сохранить залог и помпу
            </button>
          </div>
        </div>

        <div className="panel">
          <div className="panel-head">
            <div className="panel-title grow">Город, сервис и геокодер</div>
          </div>
          <div className="form-grid">
            <Field
              label="Город по умолчанию"
              hint="Один город для адресов без города и маршрутов; задаётся здесь, а не в «Маршрутах»"
            >
              <input
                className="input"
                value={city}
                onChange={(e) => setCity(e.target.value)}
                placeholder="Донецк"
              />
            </Field>
            <Field
              label="Время обслуживания, мин"
              hint="Остановка на адресе в авто-маршруте (0…240)"
            >
              <input
                className="input"
                type="number"
                min={0}
                max={240}
                value={serviceMin}
                onChange={(e) => setServiceMin(e.target.value)}
              />
            </Field>
            <Field
              label="Радиус группировки, м"
              hint="Точки ближе радиуса считаются одним остановом (0…1000)"
            >
              <input
                className="input"
                type="number"
                min={0}
                max={1000}
                value={groupRadius}
                onChange={(e) => setGroupRadius(e.target.value)}
              />
            </Field>
            <Field
              label="Ключ Geoapify"
              hint="Для авто-маршрута и планировщика; без ключа — Photon/Nominatim"
            >
              <input
                className="input"
                value={geoKey}
                onChange={(e) => setGeoKey(e.target.value)}
                placeholder="API-ключ"
                autoComplete="off"
              />
            </Field>
          </div>
          <div className="row gap8 mt12">
            <button
              className="btn primary sm"
              onClick={() => void saveNumbers()}
              disabled={!!busyKey}
            >
              <Save size={14} /> Сохранить параметры
            </button>
            <button
              className="btn outline sm"
              onClick={() => void saveGeoKey()}
              disabled={!!busyKey}
            >
              Сохранить ключ
            </button>
          </div>
        </div>

        <div className="panel">
          <div className="panel-head">
            <div className="panel-title grow">Пропущенные звонки</div>
          </div>
          <Field
            label="Передавать другим диспетчерам через, мин"
            hint="Если никто не перезвонил клиенту за это время, пропущенный звонок появится у всех диспетчеров (0…2880). 0 — сразу."
          >
            <input
              className="input"
              type="number"
              min={0}
              max={2880}
              value={missedMin}
              onChange={(e) => setMissedMin(e.target.value)}
            />
          </Field>
          <div className="row gap8 mt12">
            <button
              className="btn primary sm"
              onClick={() => void saveMissed()}
              disabled={!!busyKey}
            >
              <Save size={14} /> Сохранить
            </button>
          </div>
        </div>

        <div className="panel">
          <div className="panel-head">
            <div className="panel-title grow">Праздники и нерабочие дни</div>
            <span className="chip">{holidayCount}</span>
          </div>
          <Field
            label="Даты через строку (YYYY-MM-DD)"
            hint="Воскресенья нерабочие всегда. Заказы и звонки в эти даты переносятся на ближайший рабочий день."
          >
            <textarea
              className="textarea"
              rows={5}
              value={holidaysText}
              onChange={(e) => setHolidaysText(e.target.value)}
              placeholder={"2027-01-01\n2027-01-07"}
            />
          </Field>
          <div className="row gap8 mt12">
            <button
              className="btn primary sm"
              onClick={() => void saveHolidays()}
              disabled={!!busyKey}
            >
              <Save size={14} /> Сохранить праздники
            </button>
          </div>
        </div>

        <div className="panel">
          <div className="panel-head">
            <div className="panel-title grow">Планировщик маршрутов</div>
          </div>
          <Field
            label="Места старта и финиша"
            hint="По одному адресу в строке — появятся в списках планировщика «Маршруты»"
          >
            <textarea
              className="textarea"
              rows={4}
              value={placesText}
              onChange={(e) => setPlacesText(e.target.value)}
              placeholder={"Склад, ул. Примерная 1\nГараж"}
            />
          </Field>
          <div className="row gap8 mt12">
            <button
              className="btn primary sm"
              onClick={() => void savePlaces()}
              disabled={!!busyKey}
            >
              <Save size={14} /> Сохранить места
            </button>
          </div>
        </div>

        <div className="panel">
          <div className="panel-head">
            <div className="panel-title grow">Мост в Google Таблицу</div>
            <span className="badge">Android</span>
          </div>
          <Field
            label="URL Apps Script"
            hint="Используется Android-сборкой: новые и изменённые заказы уходят в таблицу. Пусто — мост выключен. На Windows поле не используется."
          >
            <input
              className="input"
              value={bridgeUrl}
              onChange={(e) => setBridgeUrl(e.target.value)}
              placeholder="https://script.google.com/macros/s/…/exec"
            />
          </Field>
          <div className="row gap8 mt12">
            <button
              className="btn outline sm"
              onClick={() =>
                void saveSetting(
                  "bridge_url",
                  bridgeUrl.trim(),
                  "Адрес моста сохранён",
                )
              }
              disabled={!!busyKey}
            >
              <Save size={14} /> Сохранить мост
            </button>
          </div>
        </div>

        <div className="panel">
          <div className="panel-head">
            <div className="panel-title grow">Оформление</div>
          </div>
          <div className="seg" style={{ width: "100%" }}>
            {(
              [
                ["light", "Светлая"],
                ["dark", "Тёмная"],
                ["system", "Как в системе"],
              ] as [ThemeMode, string][]
            ).map(([m, label]) => (
              <button
                key={m}
                className={st.themeMode === m ? "on" : ""}
                onClick={() => st.setThemeMode(m)}
              >
                {label}
              </button>
            ))}
          </div>
          <div className="hint mt8">
            Тема применяется сразу и запоминается на этом устройстве.
          </div>
        </div>
      </div>

      {isDesktop && (
        <div className="panel">
          <div className="panel-head">
            <div className="panel-title grow">Обновление приложения</div>
            <span className="chip">установлена {version}</span>
          </div>
          <div className="col gap10">
            <div className="row gap8 wrap">
              <button
                className="btn outline sm"
                onClick={() => void checkUpdates(false)}
                disabled={updCheckBusy || downloading}
              >
                <RefreshCw size={14} className={updCheckBusy ? "spin" : ""} />{" "}
                Проверить обновления
              </button>
              {updAvailable && !downloading && !updReady && !updInstalling && (
                <button
                  className="btn primary sm"
                  onClick={() => void startDownload()}
                >
                  {updProg?.status === "error" || updProg?.downloaded ? (
                    <Download size={15} />
                  ) : (
                    <CloudDownload size={15} />
                  )}
                  {updProg?.status === "error"
                    ? "Продолжить загрузку"
                    : updProg?.downloaded
                      ? "Продолжить загрузку"
                      : `Скачать ${updInfo?.versionName}`}
                </button>
              )}
              {updReady && (
                <button
                  className="btn primary sm"
                  onClick={() => void installDownloaded()}
                >
                  <UploadCloud size={15} /> Установить{" "}
                  {updProg?.version || updInfo?.versionName}
                </button>
              )}
              {downloading && updProg?.status === "downloading" && (
                <span className="row gap8 small muted">
                  <WaitDots /> Загрузка {updProg.percent ?? 0}% ·{" "}
                  {mb(updProg.downloaded)} из {mb(updProg.total)}
                </span>
              )}
            </div>
            {downloading && (
              <div className="progress-track">
                <div
                  className="progress-fill"
                  style={{
                    width: `${Math.max(0, Math.min(100, Number(updProg?.percent) || 0))}%`,
                  }}
                />
              </div>
            )}
            {updInfo?.status === "up_to_date" && (
              <div className="small muted">Установлена последняя версия.</div>
            )}
            {updAvailable && (
              <div className="alert">
                <div>
                  <div className="strong">
                    Доступно обновление {updInfo?.versionName}
                  </div>
                  {updInfo?.notes && (
                    <div
                      className="small pre-wrap mt4"
                      style={{ maxHeight: 120, overflow: "auto" }}
                    >
                      {updInfo.notes}
                    </div>
                  )}
                </div>
              </div>
            )}
            {updInstalling && (
              <div className="small muted">
                Установщик запущен — приложение закроется для установки…
              </div>
            )}
            {(updError || updProg?.error) && (
              <Alert kind="danger">{updError || updProg?.error}</Alert>
            )}
          </div>
        </div>
      )}

      <div className="panel">
        <div className="panel-head">
          <div className="panel-title grow">Сервер и аккаунт</div>
          <span className="small muted">{me?.name}</span>
        </div>
        <div className="col gap10">
          <Field
            label="Строка подключения к облачной БД (wd_client)"
            hint="Обычно менять не нужно. Сохранение сбрасывает текущий пул подключений."
          >
            <div className="row gap8">
              <input
                className="input grow"
                value={dbUrl}
                onChange={(e) => setDbUrl(e.target.value)}
                placeholder="postgresql://…"
                spellCheck={false}
              />
              <button
                className="btn outline"
                onClick={() => void saveServer()}
                disabled={busyKey === "server"}
              >
                <Server size={15} /> Сохранить
              </button>
            </div>
          </Field>
          <div className="row gap12 wrap small muted">
            <span>
              В очереди: <b className="num">{st.state.pendingCount}</b>
            </span>
            <span>
              Последняя синхронизация:{" "}
              <b>
                {st.state.lastSyncAt ? fmtDateTime(st.state.lastSyncAt) : "—"}
              </b>
            </span>
            {st.state.lastError ? (
              <span className="error-text">{st.state.lastError}</span>
            ) : (
              <span className="row gap4" style={{ color: "var(--ok)" }}>
                <Check size={14} /> ошибок нет
              </span>
            )}
          </div>
          <div className="row gap8">
            <button
              className="btn outline"
              onClick={() => void st.doSync()}
              disabled={st.syncing}
            >
              <RefreshCw size={15} className={st.syncing ? "spin" : ""} />{" "}
              {st.syncing ? "Синхронизация…" : "Синхронизировать"}
            </button>
            <button className="btn ghost" onClick={() => void logout()}>
              <LogOut size={15} /> Выйти из аккаунта
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
