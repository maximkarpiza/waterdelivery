import React, { useMemo, useState } from "react";
import {
  KeyRound,
  Pencil,
  Plus,
  ShieldCheck,
  Trash2,
  UserCheck,
  UserX,
} from "lucide-react";
import type { Role, Snapshot, User } from "../api";
import { money, plural } from "../logic";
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
      users
        .filter((u) => u.id !== "u-admin")
        .slice()
        .sort((a, b) =>
          String(a.name || "").localeCompare(String(b.name || ""), "ru"),
        ),
    [users],
  );
  const couriers = users.filter((u) => (u.roles || []).includes("courier"));
  const [form, setForm] = useState<StaffForm | null>(null);
  const [busy, setBusy] = useState(false);

  const openNew = () => setForm(emptyForm());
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
    if (!form.name.trim()) {
      st.toast("Укажите имя сотрудника");
      return;
    }
    if (st.isAdmin) {
      if (!form.login.trim()) {
        st.toast("Укажите логин");
        return;
      }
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
          login: form.login.trim().toLowerCase(),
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
          login: form.login.trim().toLowerCase(),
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
      st.toast(form.id ? "Сотрудник сохранён" : "Сотрудник создан");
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
          Все сотрудники входят по логину и паролю. Пароли хранятся только как
          bcrypt-хеши, токены — как SHA-256 хеши. «Сбросить доступ» обнуляет
          токены сотрудника, чтобы он заново вошёл на всех устройствах.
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
                  <div className="small dim">
                    {u.login ? `логин: ${u.login}` : "без логина"}
                    {u.status
                      ? ` · ${u.status === "approved" ? "активен" : u.status}`
                      : ""}
                  </div>
                </div>
                <span
                  className={`badge ${u.status === "approved" ? "done" : "warn"}`}
                >
                  {u.status === "approved" ? "активен" : u.status || "—"}
                </span>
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
              <Field label="Имя">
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
                  <Field label="Логин">
                    <input
                      className="input"
                      value={form.login}
                      onChange={(e) =>
                        setForm({ ...form, login: e.target.value })
                      }
                      autoCapitalize="none"
                      autoComplete="off"
                      placeholder="латиница или цифры"
                    />
                  </Field>
                  <Field
                    label={form.id ? "Новый пароль" : "Пароль"}
                    hint={
                      form.id
                        ? "Пусто — оставить прежний пароль"
                        : "Не короче 4 символов"
                    }
                  >
                    <input
                      className="input"
                      type="password"
                      value={form.password}
                      onChange={(e) =>
                        setForm({ ...form, password: e.target.value })
                      }
                      autoComplete="new-password"
                      placeholder={
                        form.id ? "Без изменений" : "Минимум 4 символа"
                      }
                    />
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
                          disabled={form.id === me?.id && r === "admin"}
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
