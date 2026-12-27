import React, { useCallback, useEffect, useMemo, useState } from "react";
import {
  Copy,
  KeyRound,
  Pencil,
  Plus,
  ShieldCheck,
  Trash2,
  UserCheck,
  UserX,
} from "lucide-react";
import type { Role, Snapshot, User } from "../api";
import {
  fmtDateTime,
  generatePassword,
  makeUniqueLogin,
  money,
  plural,
  userPresence,
} from "../logic";
import { useStore } from "../store";
import { Alert, Field, Modal, Select, WaitDots } from "../ui";

const ROLE_LABELS: Record<string, string> = {
  admin: "Администратор",
  dispatcher: "Диспетчер",
  courier: "Курьер",
  helper: "Помощник",
};

const ALL_ROLES: Role[] = ["dispatcher", "courier", "helper", "admin"];

interface StaffForm {
  id: string;
  name: string;
  login: string;
  password: string;
  roles: Record<string, boolean>;
  rate: string;
  showPhone: boolean;
  showKanban: boolean;
  courierId: string;
}

function emptyForm(): StaffForm {
  return {
    id: "",
    name: "",
    login: "",
    password: "",
    roles: { admin: false, dispatcher: false, courier: false, helper: false },
    rate: "",
    showPhone: true,
    showKanban: true,
    courierId: "",
  };
}

export function StaffPage() {
  const st = useStore();
  const snap = st.snap as Snapshot;
  const me = st.me;
  const users = useMemo(
    () => (snap.users || []).filter((u) => !u.deleted),
    [snap.users],
  );
  const staff = useMemo(
    () =>
      users.slice().sort((a, b) => {
        if (a.id === "u-admin") return -1;
        if (b.id === "u-admin") return 1;
        return String(a.name || "").localeCompare(String(b.name || ""), "ru");
      }),
    [users],
  );
  const couriers = users.filter((u) => (u.roles || []).includes("courier"));
  const [form, setForm] = useState<StaffForm | null>(null);
  const [busy, setBusy] = useState(false);
  const [passwords, setPasswords] = useState<Record<string, string>>({});

  const reloadPasswords = useCallback(async () => {
    if (!st.isAdmin) return;
    try {
      const res = await st.call<any>("get_user_passwords");
      if (res?.ok) setPasswords(res.passwords || {});
    } catch {
      /* пароли недоступны без сети */
    }
  }, [st]);

  useEffect(() => {
    void reloadPasswords();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [snap.users, snap.rev, st.isAdmin]);

  const copyCreds = async (u: User) => {
    const pw = passwords[u.id] || "";
    if (!pw) {
      st.toast("Пароль ещё не загружен — нажмите «Новый пароль»");
      return;
    }
    const who =
      u.id === "u-admin" ? `Логин: ${u.login || "admin"}` : `Имя: ${u.name}`;
    const text = `WaterDelivery\n${who}\nПароль: ${pw}`;
    try {
      await navigator.clipboard.writeText(text);
      st.toast("Данные для входа скопированы");
    } catch {
      st.toast("Не удалось скопировать");
    }
  };

  const generateFor = async (u: User) => {
    const pw = generatePassword();
    const state = await st.mutate("user", {
      id: u.id,
      password: pw,
      updatedAt: Date.now(),
    });
    if (state?.lastError) {
      st.toast(state.lastError);
      return;
    }
    setPasswords((prev) => ({ ...prev, [u.id]: pw }));
    st.toast(`Новый пароль: ${pw}`);
  };

  const openNew = () =>
    setForm({ ...emptyForm(), password: generatePassword() });
  const openEdit = (u: User) => {
    setForm({
      id: u.id,
      name: u.name || "",
      login: u.login || "",
      password: "",
      roles: {
        admin: (u.roles || []).includes("admin"),
        dispatcher: (u.roles || []).includes("dispatcher"),
        courier: (u.roles || []).includes("courier"),
        helper: (u.roles || []).includes("helper"),
      },
      rate: u.ratePerBottle ? String(u.ratePerBottle) : "",
      showPhone: u.permissions?.show_phone !== false,
      showKanban: u.permissions?.kanban !== false,
      courierId: u.courierId || "",
    });
  };

  const save = async () => {
    if (!form || busy) return;
    const roles = ALL_ROLES.filter((r) => form.roles[r]);
    const takenLogins = users.map((u) => u.login || "");
    const loginValue = form.id
      ? form.login
      : makeUniqueLogin(form.name, takenLogins);
    if (!form.name.trim()) {
      st.toast("Укажите имя сотрудника");
      return;
    }
    if (st.isAdmin) {
      if (!form.id && form.password.length < 4) {
        st.toast("Пароль должен быть не короче 4 символов");
        return;
      }
      if (!roles.length) {
        st.toast("Выберите хотя бы одну роль");
        return;
      }
    }
    setBusy(true);
    try {
      const orig = users.find((u) => u.id === form.id);
      const rate =
        form.rate.trim() === "" ? 0 : Number(form.rate.replace(",", "."));
      let state: any;
      if (!form.id) {
        const data: Record<string, any> = {
          name: form.name.trim(),
          login: loginValue,
          password: form.password,
          roles,
          ratePerBottle: Number.isFinite(rate) ? rate : 0,
          permissions: { show_phone: form.showPhone, kanban: form.showKanban },
          courierId: form.courierId || "",
        };
        state = await st.mutate("user_create", data);
      } else if (!st.isAdmin) {
        state = await st.mutate("user", {
          id: form.id,
          ratePerBottle: Number.isFinite(rate) ? rate : 0,
          updatedAt: Date.now(),
        });
      } else {
        const data: Record<string, any> = {
          id: form.id,
          name: form.name.trim(),
          login: loginValue,
          roles,
          ratePerBottle: Number.isFinite(rate) ? rate : 0,
          permissions: {
            ...(orig?.permissions || {}),
            show_phone: form.showPhone,
            kanban: form.showKanban,
          },
          courierId: form.courierId || "",
          updatedAt: Date.now(),
        };
        if (form.password) data.password = form.password;
        state = await st.mutate("user", data);
      }
      if (state?.lastError) {
        st.toast(state.lastError);
        return;
      }
      if (form.id) {
        st.toast("Сотрудник сохранён");
      } else {
        st.toast(
          `Сотрудник создан. Вход: ${form.name.trim()}, пароль: ${form.password}`,
        );
      }
      await reloadPasswords();
      setForm(null);
    } catch (e: any) {
      st.toast(String(e?.message || e || "Не удалось сохранить"));
    } finally {
      setBusy(false);
    }
  };

  const toggleAdmin = async (u: User) => {
    const isAdmin = (u.roles || []).includes("admin");
    const roles = isAdmin
      ? (u.roles || []).filter((r) => r !== "admin")
      : [...(u.roles || []), "admin" as Role];
    if (!roles.length) {
      st.toast("У сотрудника должна остаться хотя бы одна роль");
      return;
    }
    const state = await st.mutate("user", {
      ...u,
      roles,
      updatedAt: Date.now(),
    });
    if (state?.lastError) st.toast(state.lastError);
    else
      st.toast(
        isAdmin ? "Права администратора сняты" : "Назначен администратор",
      );
  };

  const resetAccess = async (u: User) => {
    const ok = await st.confirm({
      title: `Сбросить доступ сотрудника «${u.name}»?`,
      text: "Все его токены будут обнулены: на всех устройствах потребуется войти заново по логину и паролю. Локальные данные на устройствах не стираются, но синхронизация для них закрывается.",
      okLabel: "Сбросить доступ",
      danger: true,
    });
    if (!ok) return;
    const state = await st.mutate("user", { id: u.id, resetSession: true });
    if (state?.lastError) st.toast(state.lastError);
    else st.toast("Доступ сброшен — сотрудник войдёт заново");
  };

  const removeUser = async (u: User) => {
    const ok = await st.confirm({
      title: `Удалить сотрудника «${u.name}»?`,
      text: "Сотрудник будет помечен удалённым и не сможет входить в систему. Его прошлые заказы и операции останутся в истории.",
      okLabel: "Удалить",
      danger: true,
    });
    if (!ok) return;
    const state = await st.mutate("user", {
      ...u,
      deleted: true,
      updatedAt: Date.now(),
    });
    if (state?.lastError) st.toast(state.lastError);
    else st.toast("Сотрудник удалён");
  };

  if (!st.isAdmin && !st.isDispatcher) {
    return (
      <div className="card">
        <Alert kind="warn">Раздел доступен администратору и диспетчеру.</Alert>
      </div>
    );
  }

  return (
    <div className="col gap12">
      <div className="toolbar">
        <span className="small dim">
          {staff.length}{" "}
          {plural(staff.length, "сотрудник", "сотрудника", "сотрудников")}
        </span>
        <span className="spacer" />
        {st.isAdmin ? (
          <button className="btn primary" onClick={openNew}>
            <Plus size={16} /> Добавить сотрудника
          </button>
        ) : (
          <span className="badge">
            диспетчер может менять только ставку за бутыль
          </span>
        )}
      </div>

      <div className="alert">
        <ShieldCheck size={16} style={{ flex: "none", marginTop: 1 }} />
        <span>
          Все сотрудники входят по имени и паролю. Имена и пароли хранятся на
          устройствах администраторов и синхронизируются между ними в
          зашифрованном виде; на сервер передаётся только производный ключ.
          «Сбросить доступ» обнуляет токены сотрудника, чтобы он заново вошёл на
          всех устройствах.
        </span>
      </div>

      <div className="staff-grid">
        {staff.map((u) => {
          const admin = (u.roles || []).includes("admin");
          const linked = users.find((x) => x.id === u.courierId);
          return (
            <div className="card staff-card" key={u.id}>
              <div className="row gap10">
                <span
                  className="avatar"
                  style={{
                    width: 40,
                    height: 40,
                    borderRadius: 13,
                    fontSize: 14,
                  }}
                >
                  {(u.name || "?").slice(0, 1).toUpperCase()}
                </span>
                <div className="grow">
                  <div className="strong" style={{ fontSize: 15 }}>
                    {u.name || "Без имени"}{" "}
                    {u.id === me?.id ? (
                      <span className="chip accent">это вы</span>
                    ) : null}
                  </div>
                  {u.id === "u-admin" && (
                    <div className="small dim">
                      логин: {u.login || "admin"} · главный администратор
                    </div>
                  )}
                  {st.isAdmin && (
                    <div className="small dim" style={{ marginTop: 2 }}>
                      пароль:{" "}
                      <b style={{ userSelect: "text" }}>
                        {passwords[u.id] || "не загружен"}
                      </b>
                    </div>
                  )}
                </div>
                {(() => {
                  const p = userPresence(u);
                  return (
                    <span
                      className={`badge ${p.online ? "done" : ""}`}
                      title={
                        u.lastLoginAt
                          ? `Последний вход: ${fmtDateTime(u.lastLoginAt)}`
                          : "Ещё не входил"
                      }
                    >
                      {u.status && u.status !== "approved" ? u.status : p.text}
                    </span>
                  );
                })()}
              </div>
              <div className="row gap6 wrap mt8">
                {(u.roles || []).map((r) => (
                  <span
                    key={r}
                    className={`chip ${r === "admin" ? "violet" : r === "dispatcher" ? "accent" : r === "courier" ? "teal" : ""}`}
                  >
                    {ROLE_LABELS[r] || r}
                  </span>
                ))}
              </div>
              <div className="staff-meta small muted mt8">
                <span>
                  Ставка:{" "}
                  <b>
                    {Number(u.ratePerBottle)
                      ? `${money(u.ratePerBottle)} / бут.`
                      : "не задана"}
                  </b>
                </span>
                {u.permissions?.show_phone === false && (
                  <span className="chip warn">телефон скрыт</span>
                )}
                {u.permissions?.kanban === false && (
                  <span className="chip">скрыт в канбане</span>
                )}
                {linked && (
                  <span>
                    Помощник курьера: <b>{linked.name}</b>
                  </span>
                )}
              </div>
              <div className="staff-actions mt12">
                <button className="btn sm outline" onClick={() => openEdit(u)}>
                  <Pencil size={13} /> {st.isAdmin ? "Изменить" : "Ставка"}
                </button>
                {st.isAdmin && (
                  <>
                    <button
                      className="btn sm outline"
                      onClick={() => void copyCreds(u)}
                      disabled={!u.login || !passwords[u.id]}
                    >
                      <Copy size={13} /> Копировать вход
                    </button>
                    <button
                      className="btn sm outline"
                      onClick={() => void generateFor(u)}
                      disabled={!u.login}
                    >
                      <KeyRound size={13} /> Новый пароль
                    </button>
                    <button
                      className="btn sm outline"
                      onClick={() => void toggleAdmin(u)}
                      disabled={u.id === me?.id || u.id === "u-admin"}
                    >
                      {admin ? <UserX size={13} /> : <UserCheck size={13} />}{" "}
                      {admin ? "Снять админа" : "Админ"}
                    </button>
                    <button
                      className="btn sm outline"
                      onClick={() => void resetAccess(u)}
                      disabled={u.id === "u-admin"}
                    >
                      <KeyRound size={13} /> Сброс
                    </button>
                    <button
                      className="btn sm danger"
                      onClick={() => void removeUser(u)}
                      disabled={u.id === me?.id || u.id === "u-admin"}
                    >
                      <Trash2 size={13} /> Удалить
                    </button>
                  </>
                )}
              </div>
            </div>
          );
        })}
        {staff.length === 0 && (
          <div className="card" style={{ gridColumn: "1 / -1" }}>
            <Alert kind="info">
              Сотрудников пока нет. Нажмите «Добавить сотрудника», укажите имя,
              логин, пароль и роли.
            </Alert>
          </div>
        )}
      </div>

      {form && (
        <Modal
          title={form.id ? "Сотрудник" : "Новый сотрудник"}
          sub={
            form.id
              ? form.name
              : "Логин и пароль для входа; роли определяют доступные разделы"
          }
          onClose={() => !busy && setForm(null)}
          footer={
            <>
              <button
                className="btn outline"
                onClick={() => setForm(null)}
                disabled={busy}
              >
                Отмена
              </button>
              <button
                className="btn primary"
                onClick={() => void save()}
                disabled={busy}
              >
                {busy ? <WaitDots /> : null}{" "}
                {form.id ? "Сохранить" : "Создать сотрудника"}
              </button>
            </>
          }
        >
          <div className="col gap12">
            {!st.isAdmin && (
              <Alert kind="info">
                Диспетчер может изменить только ставку за бутыль. Остальные поля
                доступны администратору.
              </Alert>
            )}
            <div className="form-grid">
              <Field
                label="Имя"
                hint={
                  st.isAdmin
                    ? `Сотрудник входит по имени «${form.id ? form.name || "—" : form.name.trim() || "…"}» и паролю`
                    : undefined
                }
              >
                <input
                  className="input"
                  value={form.name}
                  disabled={!st.isAdmin}
                  onChange={(e) => setForm({ ...form, name: e.target.value })}
                  placeholder="Имя и фамилия"
                />
              </Field>
              <Field label="Ставка за бутыль, ₽">
                <input
                  className="input"
                  type="number"
                  min={0}
                  value={form.rate}
                  onChange={(e) => setForm({ ...form, rate: e.target.value })}
                  placeholder="Например, 40"
                />
              </Field>
              {st.isAdmin && (
                <>
                  <Field
                    label={form.id ? "Новый пароль" : "Пароль"}
                    hint={
                      form.id
                        ? `Текущий: ${passwords[form.id] || "не загружен"} · пусто — оставить прежний`
                        : "Сгенерирован автоматически, сохранится и будет виден в карточке"
                    }
                  >
                    <div className="row gap6">
                      <input
                        className="input"
                        style={{ flex: 1 }}
                        type="text"
                        value={form.password}
                        onChange={(e) =>
                          setForm({ ...form, password: e.target.value })
                        }
                        autoComplete="off"
                        placeholder={
                          form.id ? "Без изменений" : "Минимум 4 символа"
                        }
                      />
                      <button
                        type="button"
                        className="btn sm outline"
                        onClick={() =>
                          setForm({ ...form, password: generatePassword() })
                        }
                      >
                        Сгенерировать
                      </button>
                    </div>
                  </Field>
                </>
              )}
            </div>
            {st.isAdmin && (
              <>
                <div className="field">
                  <span className="label">Роли</span>
                  <div className="row gap12 wrap">
                    {ALL_ROLES.map((r) => (
                      <label key={r} className="check">
                        <input
                          type="checkbox"
                          checked={!!form.roles[r]}
                          disabled={
                            (form.id === me?.id || form.id === "u-admin") &&
                            r === "admin"
                          }
                          onChange={(e) =>
                            setForm({
                              ...form,
                              roles: { ...form.roles, [r]: e.target.checked },
                            })
                          }
                        />
                        {ROLE_LABELS[r]}
                      </label>
                    ))}
                  </div>
                </div>
                <div className="form-grid">
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={form.showPhone}
                      onChange={(e) =>
                        setForm({ ...form, showPhone: e.target.checked })
                      }
                    />
                    Видит телефон клиента
                  </label>
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={form.showKanban}
                      onChange={(e) =>
                        setForm({ ...form, showKanban: e.target.checked })
                      }
                    />
                    Показывать столбик в канбане
                  </label>
                </div>
                {form.roles.helper && (
                  <Field label="Помощник привязан к курьеру">
                    <Select
                      value={form.courierId}
                      options={[
                        { value: "", label: "— не выбран —" },
                        ...couriers
                          .filter((c) => c.id !== form.id)
                          .map((c) => ({
                            value: c.id,
                            label: c.name || "Курьер",
                          })),
                      ]}
                      onChange={(v) => setForm({ ...form, courierId: v })}
                    />
                  </Field>
                )}
              </>
            )}
          </div>
        </Modal>
      )}
    </div>
  );
}
