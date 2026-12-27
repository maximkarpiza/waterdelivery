# Backend и синхронизация Go-клиента WaterDelivery — техническая спецификация для переписывания на Rust + Tauri 2

Источник: `C:\projects\waterdelivery-go` (Go 1.27, Wails 3, клиент версии 0.2.81). Анализ сделан только чтением; исходники Go-проекта не изменялись.

Основные файлы: `service.go`, `sync_journal.go`, `calls.go`, `call_orders.go`, `bridge.go`, `bridge_android.go`, `bridge_desktop.go`, `android_sync.go`, `main.go`, `routing.go`, `geo.go`, `routesort_service.go`, `update.go`, `migrations/*.sql`, `build/android/**`, `frontend/src/service.ts`, `native.ts`, `App.vue`, `MobileApp.vue`, `docs/*.md`.

> В отчёте намеренно не воспроизводится пароль из `db_url_local.go` / `amvera-pg.json`. В `db_url_local.go` текущего Go-репозитория он присутствует в открытом виде (файл в `.gitignore`, генерируется скриптом).

---

## 0. Краткая карта архитектуры

- **Нет собственного HTTP API.** Клиент (Windows/Android) подключается напрямую к PostgreSQL (Amvera Managed PostgreSQL, PG 17) под ролью `wd_client` и вызывает только SQL-функции `api.*` (все `SECURITY DEFINER`, `search_path = app, sync, public, pg_temp`). Схемы `sync` и `app`, таблицы и внутренние функции для `wd_client` закрыты; выданы только `EXECUTE` на разрешённые `api.*`.
- **Рабочие данные живут на устройствах** в SQLite `client_state.db`: материализованный JSON-снимок `kv.snapshot` + очередь патчей `outbox_ops` + локальные аудит/черновики/кэши звонков и геокодера.
- **В облаке** (новая модель, миграция `0012`): пользователи/токены (`sync.users`, `sync.tokens`), журнал патч-операций (`sync.ops`), адресация журнала курьерам (`sync.op_audience`), минимальный индекс заказов (`sync.order_index`), один суточный снимок (`sync.snapshot`), таблица звонков `app.calls`.
- **Синхронизация**: push очереди → pull журнала/снимка → сохранение состояния → (для полного Windows-устройства admin/dispatcher) суточный `sync.snapshot` → звонки/мост.
- **Клиентские разрезы**: `admin`, `dispatcher`, `courier`, `helper`; права проверяются и на клиенте (частично), и в SQL при `api.sync_push` / `api.auth_*`.

---

## 1. Подключение к PostgreSQL и SQL API

### 1.1 Строка подключения, выбор домена, таймауты, TLS

#### Источники строки подключения (приоритет)

`service.go: candidateURLsLocked()`:

```go
base := strings.TrimSpace(s.cfg.DbURL)
if !strings.HasPrefix(base, "postgres://") && !strings.HasPrefix(base, "postgresql://") {
    base = strings.TrimSpace(os.Getenv("WD_DB_URL"))
    if base == "" {
        base = strings.TrimSpace(defaultDBURL)
    }
}
```

1. `cfg.DbURL` из `kv.config` (JSON `{"dbUrl":"...","token":"..."}` в `client_state.db`), но только если строка начинается с `postgres://` или `postgresql://`. Меняется через Wails-метод `SetServer` (обрезает пробелы и завершающие `/`, сбрасывает пул, сохраняет конфиг).
2. Иначе переменная окружения `WD_DB_URL`.
3. Иначе `defaultDBURL` — переменная пакета, задаваемая при сборке `-ldflags "-X main.defaultDBURL=..."` или через сгенерированный `db_url_local.go`:

```go
// db_url_local.go (генерируется scripts/gen-db-url.ps1; в git не коммитится)
func init() {
    if defaultDBURL == "" {
        defaultDBURL = "postgresql://wd_client:<clientPassword>@<host>:5432/waterdelivery?sslmode=prefer"
    }
}
```

`main.go`: `var defaultDBURL = ""`; в Android/Windows-сборке реальное значение подставляет `db_url_local.go`.

#### `amvera-pg.json` — парсится НЕ в рантайме приложения

Go-клиент **не читает** `~/.config/waterdelivery/amvera-pg.json`. Этот файл читает только сборочный скрипт `scripts/gen-db-url.ps1` (PowerShell), который создаёт `db_url_local.go`:

```powershell
$s = Get-Content "$env:USERPROFILE\.config\waterdelivery\amvera-pg.json" -Raw | ConvertFrom-Json
$url = "postgresql://wd_client:$($s.clientPassword)@$($s.host):5432/waterdelivery?sslmode=prefer"
```

Поля файла (по `docs/development.md`): `region`, `host`, `database`, `username` (`wdapp`), `superPassword`, `clientPassword`, `adminPassword`. Для приложения используется `wd_client` + `clientPassword`; хост и порт 5432, БД `waterdelivery` захардкожены в скрипте; TLS-режим — `sslmode=prefer` (`verify-full` внешним доменом Amvera не поддерживается; `.amvera.tech` блокировался Рег.ру, основной — `.amvera.dev`).

Для Rust-порта: либо повторять генерацию строки на этапе сборки/конфигурации, либо читать `amvera-pg.json` в рантайме (это будет отличие от Go-поведения; при 100% паритете — те же приоритеты `config.dbUrl → WD_DB_URL → defaultDBURL`).

#### Зеркалирование `.amvera.dev` ↔ `.amvera.tech`

`candidateURLsLocked()` возвращает `[base, alternateAmveraURL(base)]` (второй — если удалось построить):

- хост заканчивается на `.amvera.dev` → заменяется суффикс на `.amvera.tech`;
- `.amvera.tech` → `.amvera.dev`;
- другой хост / невалидный URL → альтернативы нет;
- порт при наличии сохраняется через `net.JoinHostPort`; остальные части URL (userinfo, path, query `sslmode=prefer`) сохраняются.

```go
u, _ := url.Parse("postgresql://wd_client:***@waterdelivery-db-maximkarpyza3.tcp-msk1.amvera.dev:5432/waterdelivery?sslmode=prefer")
// alternate:                      ...@waterdelivery-db-maximkarpyza3.tcp-msk1.amvera.tech:5432/waterdelivery?sslmode=prefer
```

#### `pickWorkingURL` и пул pgx

- Если URL один — он возвращается **без проверки**.
- Если URL два — параллельно запускаются `pgx.Connect(ctx, url)` с таймаутом **4 с** на каждый (`dbProbeTimeout`); успешное соединение закрывается с таймаутом 1 с; возвращается первый успешно подключившийся, остальные отменяются. Если все неудачны — ошибка со склейкой сообщений через `; `.
- `ensurePoolLocked()`:
  - если `s.pool != nil` — возвращает существующий пул (URL не перепроверяется);
  - `pgxpool.ParseConfig(pgURL)`;
  - `MaxConns = 2`, `MinConns = 0`, `MaxConnIdleTime = 5m`, `ConnConfig.ConnectTimeout = 15s`;
  - `pgxpool.NewWithConfig` с контекстом 15 с, затем `pool.Ping(ctx)` с тем же контекстом;
  - пишет выбранный URL в `kv.dbUrlResolved` (`INSERT ... ON CONFLICT`), сохраняет `s.poolURL`.
- **Важно:** `kv.dbUrlResolved` в текущем Go-коде только записывается (`kvSet`), но **нигде не читается**; docs говорят «выбор кэшируется в `dbUrlResolved`», фактически кэша нет — при каждом новом пуле снова параллельная проверка.
- `pgCallLocked(sqlText, args...)`: контекст **45 с** на запрос; `QueryRow(...).Scan(&raw []byte)`; возвращает `json.RawMessage`.
  - Если ошибка **не** `*pgconn.PgError` (сетевая/контекст/иное) — `resetPoolLocked()` (закрывает пул, `pool = nil`). При ошибке PostgreSQL (включая `RAISE EXCEPTION` в `api.*`) пул **не** сбрасывается.
- TLS: задаётся только параметром URL (`sslmode=prefer` в штатной строке); pgx использует TLS, если сервер его поддерживает, иначе fallback на незашифрованное соединение. Кастомного `tls.Config`/`verify-full` нет.
- `Logout`: вызывает `api.auth_logout` с контекстом 3 с и **только если `s.pool != nil`**. Если пул был сброшен (например, сетевой ошибкой), токен на сервере не удаляется, хотя локально уже очищен.
- `sync_calls`/`calls_since` идут через тот же `pgCallLocked` (45 с).

`dbErrMessage(err)`: для `*pgconn.PgError` возвращает `pgErr.Message` (русский текст `RAISE EXCEPTION`), для `*url.Error` — `urlErr.Err.Error()`, иначе `err.Error()`.

#### Каталог данных

`main.go: dataDir()`:

1. `WD_DATA_DIR`, если задан;
2. Android: `/data/user/0/ru.ordercontrol.waterdelivery`;
3. Windows/десктоп: `os.UserConfigDir()/ru.ordercontrol.waterdelivery` → `%APPDATA%\ru.ordercontrol.waterdelivery`.

`client_state.db` — в этом каталоге. Драйвер SQLite: `github.com/ncruces/go-sqlite3/driver` (WASM; `modernc.org/sqlite` давал SIGSYS на Android 15). `db.SetMaxOpenConns(1)`; при открытии выполняется `PRAGMA journal_mode=WAL` и `CREATE TABLE IF NOT EXISTS ...`.

### 1.2 Действующий API (`api.*`, новая модель, 0012 + 0013/0014)

Все функции `SECURITY DEFINER`; для `wd_client` выданы `GRANT EXECUTE` на 12 функций. Внутренние `sync.*` (`sync.hash_token`, `sync.require_user`, `sync.user_json`, `sync.filter_snapshot`, `sync.is_admin`, `sync.is_dispatcher`) клиенту недоступны.

Общий формат пользователя (`sync.user_json(u)`):

```json
{
  "id": "u-admin",
  "name": "Администратор",
  "login": "admin",
  "hasPassword": true,
  "roles": ["admin"],
  "permissions": { "show_phone": true },
  "ratePerBottle": 0,
  "courierId": "",
  "status": "approved",
  "createdAt": 1760000000000,
  "updatedAt": 1760000000000,
  "deleted": true
}
```

`deleted` включается только при `u.deleted` (иначе ключа нет). `password_hash` не отдаётся; `login` — `COALESCE(login,'')`; `hasPassword` — есть ли хеш. `createdAt/updatedAt` — bigint ms.

`sync.require_user(p_token)`: ищет `sync.tokens.token_hash = sha256_hex(p_token)` → `sync.users` с `status='approved' AND NOT deleted`; если нет — `RAISE EXCEPTION 'требуется авторизация'` (SQLSTATE `P0001`). Токены бессрочные, их может быть несколько на пользователя; реестра устройств нет.

#### DDL схемы `sync` (из `0012_offline_sync.sql`)

```sql
CREATE SCHEMA IF NOT EXISTS sync;

CREATE TABLE IF NOT EXISTS sync.users (
    id text PRIMARY KEY,
    login text,
    password_hash text,
    name text NOT NULL DEFAULT '',
    roles text[] NOT NULL DEFAULT '{}',
    permissions jsonb NOT NULL DEFAULT '{}'::jsonb,
    rate_per_bottle double precision NOT NULL DEFAULT 0,
    courier_id text NOT NULL DEFAULT '',
    status text NOT NULL DEFAULT 'approved',
    created_at bigint NOT NULL DEFAULT 0,
    updated_at bigint NOT NULL DEFAULT 0,
    deleted boolean NOT NULL DEFAULT false
);
CREATE UNIQUE INDEX IF NOT EXISTS sync_users_login_key
    ON sync.users (lower(trim(login)))
    WHERE login IS NOT NULL AND NOT deleted;

CREATE TABLE IF NOT EXISTS sync.tokens (
    token_hash text PRIMARY KEY,                       -- sha256 hex, не сам токен
    user_id text NOT NULL REFERENCES sync.users(id) ON DELETE CASCADE,
    created_at bigint NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS sync_tokens_user_idx ON sync.tokens (user_id);

CREATE TABLE IF NOT EXISTS sync.ops (
    seq bigserial PRIMARY KEY,
    op_id text NOT NULL UNIQUE,
    author_id text NOT NULL,
    author_name text NOT NULL DEFAULT '',
    entity text NOT NULL,
    entity_id text NOT NULL DEFAULT '',
    data jsonb NOT NULL DEFAULT '{}'::jsonb,           -- патч операции
    hlc bigint NOT NULL DEFAULT 0,
    created_at bigint NOT NULL DEFAULT 0,              -- клиентский at (ms)
    accepted_at timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS sync_ops_entity_idx ON sync.ops (entity, entity_id);
CREATE INDEX IF NOT EXISTS sync_ops_accepted_idx ON sync.ops (accepted_at);

CREATE TABLE IF NOT EXISTS sync.op_audience (
    seq bigint NOT NULL,
    user_id text NOT NULL,
    PRIMARY KEY (seq, user_id)
);
CREATE INDEX IF NOT EXISTS sync_op_audience_user_idx ON sync.op_audience (user_id, seq);

CREATE TABLE IF NOT EXISTS sync.order_index (
    order_id text PRIMARY KEY,
    courier_id text NOT NULL DEFAULT '',
    address_id text NOT NULL DEFAULT '',
    updated_seq bigint NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS sync.snapshot (
    id smallint PRIMARY KEY DEFAULT 1 CHECK (id = 1),
    seq bigint NOT NULL DEFAULT 0,
    data jsonb NOT NULL DEFAULT '{}'::jsonb,
    author_id text NOT NULL DEFAULT '',
    updated_at timestamptz NOT NULL DEFAULT now()
);
```

`sync.users` переносится из `app.users` (для `u-admin` логин и bcrypt-хеш берутся из последней записи `app.admin_auth`; у остальных `login/password_hash` = NULL); начальный `sync.snapshot` (`seq=0`) — `app.snapshot('u-admin')` или `{}`. Права: `REVOKE ALL` на схему/таблицы/последовательности/функции `sync` у `PUBLIC` и `wd_client`.

#### DDL `app.calls` (звонки, `0012`; создаётся при отсутствии)

```sql
CREATE TABLE IF NOT EXISTS app.calls (
    id text PRIMARY KEY,                              -- "<user_id>:<local_id>:<incomingAt>"
    user_id text NOT NULL DEFAULT '',
    user_name text NOT NULL DEFAULT '',
    phone text NOT NULL DEFAULT '',
    contact_name text NOT NULL DEFAULT '',
    call_type text NOT NULL DEFAULT '',
    incoming_at bigint NOT NULL DEFAULT 0,
    duration_sec integer NOT NULL DEFAULT 0,
    processed boolean NOT NULL DEFAULT false,
    created_at bigint NOT NULL DEFAULT 0,
    updated_at bigint NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS calls_incoming_at_idx ON app.calls (incoming_at DESC);
CREATE INDEX IF NOT EXISTS calls_user_idx ON app.calls (user_id, incoming_at DESC);
```

#### 1.2.1 `api.auth_login(p_login text, p_password text) RETURNS jsonb`

- `v_login = lower(trim(coalesce(p_login,'')))`; пустой → исключение `'неверный логин или пароль'`.
- Ищет пользователя `lower(trim(login)) = v_login AND status='approved' AND NOT deleted`.
- Если не найден/хеш пуст/`crypt(password, hash) <> hash` → то же исключение.
- Токен: `encode(gen_random_bytes(32),'hex')` — **64 hex-символа**; в БД пишется только `sha256(token)` (hex) в `sync.tokens(token_hash,user_id,created_at)`.
- Ответ: `{"ok":true,"token":"<64hex>","user":<sync.user_json>}`.
- Клиент: неверные данные → `{"ok":false,"error":"..."}`; успех → токен меняется, локальные данные сбрасываются, запускается синк, ответ `{"ok":true,"state":<State>}`.

#### 1.2.2 `api.auth_logout(p_token text) RETURNS jsonb`

Удаляет `sync.tokens` по `sha256(p_token)` (неизвестный токен — не ошибка). `{"ok":true}`. Авторизация не требуется.

#### 1.2.3 `api.auth_me(p_token text) RETURNS jsonb`

`require_user` → `{"ok":true,"user":<user_json>}`. Go-клиент не вызывает (использует `me` из `sync_pull`).

#### 1.2.4 `api.auth_users(p_token text) RETURNS jsonb`

- `require_user`.
- `admin`/`dispatcher`: все **неудалённые** пользователи, `ORDER BY created_at`, `user_json`.
- Иначе (курьер/помощник): только `[user_json(u)]`.
- Ответ: `{"ok":true,"users":[...],"me":<user_json>}`. Go-клиент не вызывает.

#### 1.2.5 `api.auth_create_user(p_token text, p_data jsonb) RETURNS jsonb`

Только `admin` (иначе `'только администратор'`). `p_data` обязан быть JSON-объектом (`'некорректные данные'`).

Поля `p_data`:

- `id` — `trim(jtext)`; пусто → `app.new_id('u')` = `u-<12 hex>`; если id уже существует (включая удалённого) → `'пользователь уже существует'`.
- `login` — `lower(trim(...))`, обязателен (`'укажите логин'`), уникален среди не удалённых (`'логин уже занят'`). Уникальный индекс `sync_users_login_key ON sync.users (lower(trim(login))) WHERE login IS NOT NULL AND NOT deleted`.
- `password` — обязателен, длина ≥ 4 (`'пароль должен быть не короче 4 символов'`); bcrypt `crypt(password, gen_salt('bf', 10))`.
- `name` — trim, обязателен (`'укажите имя'`).
- `roles` — массив строк (`app.jtext_array`; не-массив → `{}`), ≥1 роль (`'выберите хотя бы одну роль'`), только `admin|dispatcher|courier|helper` (`'неизвестная роль'`). Роль `admin` здесь **разрешена** (в отличие от старой `app.apply_user_create`).
- `permissions` — если ключ есть и это объект, берётся как есть; иначе `{"show_phone":true}`.
- `ratePerBottle` — `app.jfloat` (0 при отсутствии/нечисле); `courierId` — `app.jtext`.
- `status='approved'`, `created_at=updated_at=app.now_ms()`, `deleted=false`.

Ответ: `{"ok":true,"user":<user_json>}`.

#### 1.2.6 `api.auth_update_user(p_token text, p_id text, p_data jsonb) RETURNS jsonb`

- `require_user`; вызывающий обязан быть `dispatcher` или `admin` (`'нет прав'`).
- `p_data` — объект.
- **Диспетчер (не admin):** в `p_data` обязан присутствовать ключ `ratePerBottle`, и все ключи обязаны быть только из `id`, `ratePerBottle`, `updatedAt`; иначе `'диспетчер может менять только ставку за бутыль'`.
- Цель ищется по `id` среди всех (включая deleted); нет → `'пользователь не найден'`.
- `v_deleted = jbool(data,'deleted')`, `v_reset = jbool(data,'resetSession')`.
- Если (`deleted` или `resetSession`) и цель `u-admin` → `'главного администратора нельзя удалить или сбросить'`.
- Если `deleted` и цель — сам вызывающий → `'нельзя удалить себя'`.
- `roles`: если ключ `roles` есть → `jtext_array`; пустой массив → оставить прежние; иначе прежние. Проверка допустимых ролей. Если цель `u-admin` и в итоговых ролях нет `admin` → `'нельзя снять роль администратора с главного администратора'`. Если цель — сам вызывающий и в итоговых ролях нет `admin` → `'нельзя снять роль администратора с себя'`.
- `permissions`: если ключ есть и объект → заменить; иначе оставить.
- `name`: `coalesce(nullif(trim(jtext),''), target.name)` — пустым не очищается.
- `login`: **только если ключ `login` присутствует**: `nullif(lower(trim(jtext)),'')`; пустая строка → `NULL` (логин можно очистить). Если не NULL и совпадает с логином другого неудалённого → `'логин уже занят'`.
- `password`: `jtext`; непустой → длина ≥4 и новый bcrypt-хеш; пустой/отсутствует → хеш не меняется.
- `ratePerBottle`: если ключ есть и тип не `null` → `jfloat`; иначе прежняя.
- `courierId`: если ключ есть и тип не `null` → `jtext`; иначе прежний.
- `status`: `coalesce(nullif(jtext,''), target.status)` (значение не валидируется).
- `deleted = (v_deleted OR target.deleted)` — «отменить» удаление нельзя.
- `updated_at = app.now_ms()`.
- Если `v_reset OR v_deleted` → `DELETE FROM sync.tokens WHERE user_id = target.id` (все сессии сотрудника).
- Ответ: `{"ok":true,"user":<user_json обновлённого>}` (при удалении содержит `"deleted":true`).

**Клиентская особенность:** `mutateUserLocked` при `entity="user"` и `resetSession == true` **не вызывает** `auth_update_user`, а сразу вызывает `api.auth_reset_access(token, id)`; остальные поля в таком запросе игнорируются. Поэтому «сброс доступа» и «удаление» с клиента идут разными путями.

#### 1.2.7 `api.auth_reset_access(p_token text, p_user_id text) RETURNS jsonb`

Только `admin`; цель должна существовать; `u-admin` сбрасывать нельзя (`'главного администратора нельзя сбросить'`). Удаляет все токены цели. `{"ok":true}`.

#### 1.2.8 `api.sync_push(p_token text, p_ops jsonb) RETURNS jsonb`

Актуальное определение — `0014_bridge_send_phone.sql` (полностью повторяет `0013` + добавляет `bridge_send_phone` в allowlist; `0012` — базовая версия).

Вход `p_ops` — JSON-массив объектов:

```json
[{"opId":"op-<16hex>","entity":"order","data":{...патч...},"hlc":1760000000000,"at":1760000000000}]
```

`p_ops` не массив → исключение `'неверный запрос'`.

Обработка каждого элемента:

1. `opId = coalesce(item->>'opId','')` (без trim). Пустой → в `rejected` `{opId:"", error:"нет opId"}`, `continue`.
2. Если `sync.ops.op_id = opId` уже есть → в `results` `{opId, seq}` (идемпотентность; повторно не проверяет права/данные), `continue`.
3. `data = coalesce(item->'data','{}')`; если не объект → `rejected` `{opId,error:"некорректные данные"}`.
4. Проверки сущности (внутренний `BEGIN ... EXCEPTION WHEN others` — ошибка → `rejected[{opId,error:SQLERRM}]`, строка в `sync.ops` не вставляется):

| `entity`           | Кто может                                                                                                    | Проверки                                                                                                                                                    | `entity_id`            |
| ------------------ | ------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------- |
| `order`            | `dispatcher`/`admin` — любой; иначе только если `sync.order_index.order_id` существует и `courier_id = u.id` | id непустой (`'нет id заказа'`), для не-диспетчера — `'нет прав на этот заказ'`                                                                             | `data.id`              |
| `address`          | только dispatcher/admin                                                                                      | id непустой (`'нет id адреса'`)                                                                                                                             | `data.id`              |
| `address_merge`    | только dispatcher/admin                                                                                      | `fromId` и `toId` непустые и разные (`'нужны два разных адреса'`)                                                                                           | `fromId + "->" + toId` |
| `district`, `pump` | только dispatcher/admin                                                                                      | id непустой (`'нет id'`); если ключ `name` присутствует — `trim` непустой (`'пустое название'`)                                                             | `data.id`              |
| `setting`          | только dispatcher/admin                                                                                      | `key` trim непустой (`'пустой ключ'`); `deposit`/`pump_price` — только admin (`'только администратор'`); ключ из allowlist ниже (`'неизвестная настройка'`) | `key`                  |
| `expense`          | dispatcher/admin любой; иначе `data.userId = u.id` (`'нет прав'`)                                            | id непустой (`'нет id'`)                                                                                                                                    | `data.id`              |
| `deduction`        | только dispatcher/admin (`'нет прав'`)                                                                       | id непустой (`'нет id'`)                                                                                                                                    | `data.id`              |
| `shift`            | dispatcher/admin любой; иначе `data.userId = u.id`                                                           | `userId` и `date` оба непустые (`'нужны userId и date'`); иначе `'нет прав'`                                                                                | `userId+"              | "+date` |
| иное               | —                                                                                                            | `'неизвестная сущность'`                                                                                                                                    | —                      |

Allowlist настроек (0014): `tariffs`, `deposit`, `pump_price`, `city`, `service_min`, `group_radius`, `default_rate`, `geoapify_key`, `order_start`, `order_days`, `bonus`, `bridge_url`, `places`, `holidays`, `send_batch_size`, `non_clients`, `non_clients_once`, `bridge_send_phone`.

**Важно:** новый `sync_push` не проверяет бизнес-правила заказа (наличие курьера при `assigned`, нормализацию даты, допустимость статуса/полей) и не ограничивает курьеру набор полей его заказа — только владение заказом по `order_index`. Эти проверки — на клиенте (и в legacy `app.apply_order`).

5. `hlc`: если строка матчится `^-?[0-9]+$` → bigint, иначе 0. `at`: `coalesce(nullif(item->>'at','')::bigint, v_now)`; нечисловой непустой `at` приведёт к ошибке каста (внутри per-op блока → rejected).
6. `INSERT INTO sync.ops(op_id, author_id, author_name, entity, entity_id, data, hlc, created_at)`; `seq` — `bigserial`; `accepted_at = now()`.
7. Побочные эффекты:
   - `order`: читает старую запись `order_index` (если есть). `new_courier = data.courierId` (если ключ есть; `null` → `''`), иначе старый; `new_address = data.addressId` (если ключ есть), иначе старый. Upsert `sync.order_index(order_id, courier_id, address_id, updated_seq=seq)` (даже для несуществующего заказа). В `sync.op_audience(seq,user_id)` добавляются: старый курьер (если непустой), новый курьер (если непустой), автор `u.id`.
   - `address_merge`: `UPDATE sync.order_index SET address_id = toId, updated_seq = seq WHERE address_id = fromId`.
   - `expense` / `deduction` / `shift`: в `op_audience` добавляются `data.userId` (если непустой) и автор.
   - `address`, `district`, `pump`, `setting`: audience не пишется — это broadcast-сущности, их видят все (фильтр `sync_pull`).
8. Успех → `results += {opId, seq}`.

Ответ:

```json
{
  "ok": true,
  "results": [{ "opId": "op-...", "seq": 123 }],
  "rejected": [{ "opId": "op-...", "error": "..." }],
  "seq": 125
}
```

`seq` ответа = `max(seq)` по всей таблице `sync.ops` (0 если пусто). Принятая операция не возвращает данные; отклонённая не попадает в журнал.

#### 1.2.9 `api.sync_pull(p_token text, p_since bigint DEFAULT 0, p_bootstrap boolean DEFAULT false, p_limit integer DEFAULT 500) RETURNS jsonb`

- `require_user`; `v_limit = LEAST(GREATEST(COALESCE(p_limit,500),1),2000)`; `v_since = COALESCE(p_since,0)`.
- Читает `sync.snapshot WHERE id=1`; `v_snap_ms = (extract(epoch FROM updated_at) * 1000)::bigint` (ms).
- `v_min_seq = min(seq) FROM sync.ops`.

**Когда отдаётся снимок:**

```sql
IF p_bootstrap OR (
    v_has_snap AND v_since < v_snap.seq
    AND (v_min_seq IS NULL OR v_since < v_min_seq - 1)
) THEN
    IF v_has_snap THEN
        v_snap_out := CASE WHEN is_dispatcher(u) THEN v_snap.data
                           ELSE sync.filter_snapshot(v_snap.data, u.id, sync.user_json(u)) END;
        v_since := v_snap.seq;
    END IF;
END IF;
```

То есть снимок приходит при `bootstrap=true` или если курсор отстал от `snapshot.seq` **и** журнал уже очищен так, что операций между курсором и снимком нет. Если журнал покрывает разрыв, снимок не нужен — отдаются операции. При отданном снимке выборка операций идёт уже с `seq > snapshot.seq`.

**Операции:**

```sql
-- диспетчер/админ:
SELECT ... FROM sync.ops WHERE seq > v_since ORDER BY seq LIMIT v_limit;

-- не-диспетчер (курьер/помощник):
WHERE o.seq > v_since AND (
    o.entity IN ('address','address_merge','district','pump','setting')
    OR o.author_id = u.id
    OR EXISTS (SELECT 1 FROM sync.op_audience a WHERE a.seq = o.seq AND a.user_id = u.id)
)
ORDER BY o.seq LIMIT v_limit
```

Каждая операция в ответе: `{seq, opId, entity, data, authorId, authorName, at, hlc}`. `data` — сохранённый патч (jsonb-объект).

**Пользователи:** диспетчер/админ — все не удалённые, `ORDER BY created_at`; иначе `[user_json(u)]`.

**Фильтр снимка для курьера** (`sync.filter_snapshot(p_data, p_uid, p_me)`):

- `orders`: только где `o->>'courierId' = p_uid`;
- `addresses`: только адреса, на которые ссылается (`addressId`) хотя бы один из этих заказов;
- `me = p_me`; `users = [p_me]`;
- `expenses`, `deductions`, `shifts`: только где `userId = p_uid`;
- если в снимке есть ключ `calls` — только где `calls[].userId = p_uid`;
- `districts`, `pumps`, `settings` — без фильтрации (broadcast).

**Ответ:**

```json
{
  "ok": true,
  "me": { ...user_json... },
  "users": [ ...user_json... ],
  "seq": 125,
  "snapshot": {"seq": 120, "data": { ...снимок... }} ,
  "snapshotSeq": 120,
  "snapshotAt": 1760000000000,
  "ops": [ {"seq":121,"opId":"op-...","entity":"order","data":{...},"authorId":"...","authorName":"...","at":1760000000000,"hlc":1760000000000} ],
  "serverTime": 1760000001000
}
```

`snapshot` = `null`, если снимок не отдавался. `snapshotSeq` = `sync.snapshot.seq` (0 если строки нет), `snapshotAt` = ms `updated_at` (0 если строки нет). `seq` = `max(seq)` по `sync.ops` (0 если пусто).

#### 1.2.10 `api.sync_snapshot_put(p_token text, p_seq bigint, p_data jsonb) RETURNS jsonb`

- Только `dispatcher`/`admin` (`'нет прав'`); `p_data` — объект (`'некорректный снимок'`).
- `v_latest = max(seq) FROM sync.ops`; `p_seq` NULL / `< 0` / `> v_latest` → `'некорректный номер снимка'`.
- Upsert `sync.snapshot(id=1, seq=p_seq, data=p_data, author_id=u.id, updated_at=now())`; при конфликте обновляет, **только если `excluded.seq >= sync.snapshot.seq`** (равный seq перезаписывает).
- Читает итоговый `v_seq` из снимка (если присланный `p_seq` меньше текущего — останется текущий больший).
- Чистит журнал: `DELETE FROM sync.ops WHERE seq <= v_seq AND accepted_at < now() - interval '1 day'`; `v_purged = ROW_COUNT`.
- Чистит `sync.op_audience`, для которых нет операции в `sync.ops`.
- Ответ: `{"ok":true,"seq":<итоговый seq снимка>,"purged":<N>}`.

Следствие: журнал хранится минимум сутки после принятия (даже если покрыт снимком); более старые операции, покрытые снимком, удаляются. Снимок может затереть снимок другого устройства с тем же seq (правило `>=`).

#### 1.2.11 `api.sync_calls(p_token text, p_calls jsonb) RETURNS jsonb`

- Любой аутентифицированный пользователь. `p_calls` — массив (`'некорректный список звонков'`).
- Для каждого элемента: `id = trim(jtext(item,'id'))`; пустой — пропуск (не считается в `saved`).
- Upsert в `app.calls`:
  - `user_id = u.id`, `user_name = u.name` (из токена, не из payload);
  - `phone = trim(jtext 'phone')`, `contact_name = trim(jtext 'name')`, `call_type = trim(jtext 'type')`;
  - `incoming_at = jbigint('incomingAt')`, `duration_sec = jint('durationSec')`, `processed = jbool('processed')`;
  - `created_at = coalesce(nullif(incomingAt,0), v_now)`, `updated_at = v_now` (серверное `app.now_ms()`).
- `ON CONFLICT (id) DO UPDATE SET` всех полей, включая `user_id`, `user_name` (переприсваивает звонок отправившему).
- Ответ: `{"ok":true,"saved":N}` (N — число непустых id, включая обновления).

#### 1.2.12 `api.calls_since(p_token text, p_since bigint DEFAULT 0) RETURNS jsonb`

- `require_user`. Если не dispatcher/admin → `{"ok":true,"calls":[],"serverTime":app.now_ms()}`.
- Иначе выбирает `app.calls WHERE updated_at > coalesce(p_since,0) ORDER BY updated_at ASC, id ASC LIMIT 1000` и возвращает:

```json
{
  "ok": true,
  "serverTime": 1760000000000,
  "calls": [
    {
      "id": "u-1:12:1760000000000",
      "userId": "u-1",
      "userName": "...",
      "phone": "+7...",
      "name": "...",
      "type": "answered",
      "incomingAt": 1760000000000,
      "durationSec": 24,
      "processed": true,
      "updatedAt": 1760000000500
    }
  ]
}
```

### 1.3 Legacy API (`api.*` старой модели; клиенты 0.2.59+ не вызывают)

Оставлены в БД для совместимости/миграции; все `SECURITY DEFINER`, `wd_client` имеет `EXECUTE`.

| Функция                                                                      | Сигнатура             | Возврат / семантика                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| ---------------------------------------------------------------------------- | --------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `api.health()`                                                               | `()`                  | `{"ok":true,"service":"waterdelivery","time":<ms>}`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `api.login_admin(p_login text, p_password text)`                             | `(text,text)`         | Проверяет `app.admin_auth` (bcrypt), находит первого админа (`u-admin` приоритетно), генерирует 20-байтовый токен (40 hex), **перезаписывает единственный `token_hash`**, ставит `admin_unlocked_until = now+30d`; `{"ok":true,"token":...,"me":user_json}`. Ошибки: `'неверный логин или пароль'`, `'учётная запись администратора не найдена'`.                                                                                                                                                                                                                                                                             |
| `api.request_access(p_name text, p_device text, p_platform text)`            | `(text,text,text)`    | Заявка по имени; если есть approved не-админ с тем же именем (case-insensitive) — auto-bind устройства (новый `poll_token_hash`), иначе создаёт `app.users` `status='pending'`, роль `dispatcher`, `permissions={"show_phone":true}`. `{"ok":true,"userId":...,"pollToken":...}`                                                                                                                                                                                                                                                                                                                                              |
| `api.poll_access(p_user_id text, p_poll_token text)`                         | `(text,text)`         | По `poll_token_hash`: `approved` → новый 20-байтовый `token_hash`, `admin_unlocked_until=0`, `{"ok":true,"status":"approved","token":...,"me":...}`; `revoked/rejected/deleted` → `{"ok":true,"status":"rejected"}`; иначе `{"ok":true,"status":"pending"}`. Нет заявки → `'заявка не найдена'`.                                                                                                                                                                                                                                                                                                                              |
| `api.snapshot(p_token text)`                                                 | `(text)`              | `app.require_user` по `app.users.token_hash`; возвращает `app.snapshot(u)` — полный снимок старой схемы (`rev`, `serverTime`, `me`, `users`, `districts`, `pumps`, `addresses` с `defaults`, `orders` кроме доставленных старше 60 дней с непустой датой, `expenses`, `deductions`, `shifts`, `settings` = meta-ключи `tariffs/deposit/pump_price/city/service_min/group_radius/default_rate/geoapify_key` + все `app.settings`).                                                                                                                                                                                             |
| `api.sync(p_token text, p_mutations jsonb, p_known_rev bigint DEFAULT NULL)` | `(text,jsonb,bigint)` | `require_user`; применяет `[{"entity","data"}]` через `app.apply_*`; при ошибке любой мутации немедленно `{"ok":false,"error":"<entity>: <SQLERRM>"}` (ранее применённые остаются). Хорошие мутации → `changed=true`. После цикла перечитывает пользователя и `rev`; если `NOT changed AND p_known_rev IS NOT NULL AND p_known_rev = v_rev` → `{"ok":true,"unchanged":true,"rev":v_rev}`; иначе `{"ok":true,"rev":v_rev,"snapshot":app.snapshot(u)}`. Сущности: `order,address,address_merge,district,pump,setting,expense,deduction,shift,user,user_create`; иное → `{"ok":false,"error":"<entity>: неизвестная сущность"}`. |
| `api.orders_history(p_token text)`                                           | `(text)`              | Только dispatcher/admin (`'нет доступа'`); все `status='delivered' AND NOT deleted`, `ORDER BY delivery_date, created_at`; `{"ok":true,"rev":<meta rev>,"orders":[...]}`                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `api.admin_requests(p_token text)`                                           | `(text)`              | `app.require_admin_unlocked` (admin + `admin_unlocked_until > now`, иначе `'admin_password_required'`); pending-пользователи; `{"ok":true,"requests":[...]}`                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `api.admin_approve(p_token text, p_payload jsonb)`                           | `(text,jsonb)`        | admin unlocked; payload `userId, roles?, permissions?, name?, ratePerBottle?, courierId?`; роли по умолчанию `dispatcher`, проверка допустимых ролей, запрет снятия admin с `u-admin`; `status='approved'`, `approved_at` при первом одобрении; возвращает `{"ok":true,"rev":...,"userId":...}`                                                                                                                                                                                                                                                                                                                               |
| `api.admin_reject(p_token text, p_user_id text)`                             | `(text,text)`         | admin unlocked; `u-admin` нельзя; `status='rejected'`; `{"ok":true,"rev":...}`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `api.audit(p_token text)`                                                    | `(text)`              | dispatcher/admin; последние 300 `app.audit` (`ORDER BY id DESC`) в `{"ok":true,"audit":[{at,userName,entity,entityId,action,details}]}`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `api.admin_password_status(p_token text)`                                    | `(text)`              | admin; `{"ok":true,"hasPassword":...,"unlocked":...}`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `api.admin_set_password(p_token text, p_new_password text)`                  | `(text,text)`         | admin; если пароль уже задан и не разблокировано → `'admin_password_required'`; длина ≥4; bcrypt-хеш в `app.users.admin_password_hash`, `admin_unlocked_until = now + 2592000000` (30 сут); `{"ok":true,"unlockedUntil":...}`                                                                                                                                                                                                                                                                                                                                                                                                 |
| `api.admin_unlock(p_token text, p_password text)`                            | `(text,text)`         | admin; проверяет `admin_password_hash`; ошибки `'пароль администратора ещё не задан'`, `'неверный пароль администратора'`; ставит `admin_unlocked_until = now+30d`; `{"ok":true,"unlockedUntil":...}`                                                                                                                                                                                                                                                                                                                                                                                                                         |

Legacy-мутации `app.apply_*` (только для `api.sync`): `order` — LWW по `updatedAt` (`existing.updated_at > updated` → false), нормализация даты (воскресенье + `settings.holidays`), дефолты `status=new/payment=cash/kind=water`, метки `sent/viewed/delivered` при соответствующих статусах, `assigned` без курьера → ошибка `'не указан курьер'`; курьер может менять только `status, viewedAt, deliveredAt, payment, paymentDetails, note` своего заказа. `address` — LWW, `id` генерируется `a-<12hex>`, `defaults` сохраняется если передан объект; `address_merge` — перенос заказов, объединение телефонов (точное сравнение) и алиасов (нормализация `app.norm_addr`: lower, ё→е, схлопывание пробелов, trim), `districtId/pricePerBottle/isOrg` при пустых/ложных у цели, `from` → `deleted=true`. Остальные — upsert по id; `setting` — meta-ключи и settings-ключи (в 0011 добавлен `send_batch_size`); `user_create` — только admin, роль `admin` запрещена; `user` — диспетчер может только `ratePerBottle`, admin — остальное, `deleted/resetSession` чистят токены (в 0007). Триггеры `app.rev_trigger`/`meta_rev_trigger` инкрементируют `app.meta.rev`.

---

## 2. Локальная SQLite (`client_state.db`)

### 2.1 DDL (выполняется при старте; `service.go: newService`)

```sql
PRAGMA journal_mode=WAL;

CREATE TABLE IF NOT EXISTS kv(key TEXT PRIMARY KEY, value TEXT NOT NULL);

-- старая таблица, создаётся, но НЕ используется
CREATE TABLE IF NOT EXISTS outbox(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  entity TEXT NOT NULL, data TEXT NOT NULL, created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS outbox_ops(
  local_id INTEGER PRIMARY KEY AUTOINCREMENT,
  op_id TEXT NOT NULL UNIQUE,
  entity TEXT NOT NULL,
  entity_id TEXT NOT NULL DEFAULT '',
  data TEXT NOT NULL,
  hlc INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS local_audit(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  seq INTEGER NOT NULL DEFAULT 0,
  at INTEGER NOT NULL DEFAULT 0,
  user_id TEXT NOT NULL DEFAULT '',
  user_name TEXT NOT NULL DEFAULT '',
  entity TEXT NOT NULL DEFAULT '',
  entity_id TEXT NOT NULL DEFAULT '',
  action TEXT NOT NULL DEFAULT '',
  details TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS auto_call_done(call_id INTEGER PRIMARY KEY);

CREATE TABLE IF NOT EXISTS call_drafts(
  id TEXT PRIMARY KEY,
  call_id INTEGER NOT NULL DEFAULT 0,
  phone TEXT NOT NULL DEFAULT '',
  day TEXT NOT NULL DEFAULT '',
  data TEXT NOT NULL,
  created_at INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL DEFAULT 0,
  edited INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_call_drafts_call
  ON call_drafts(phone, day) WHERE call_id > 0;

CREATE TABLE IF NOT EXISTS geocode_cache(
  query TEXT PRIMARY KEY,
  lat REAL NOT NULL,
  lon REAL NOT NULL,
  label TEXT NOT NULL DEFAULT '',
  updated_at INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS synced_calls(
  id TEXT PRIMARY KEY,
  db_synced_at INTEGER NOT NULL DEFAULT 0,
  history_synced_at INTEGER NOT NULL DEFAULT 0,
  name TEXT NOT NULL DEFAULT '',
  db_sig TEXT NOT NULL DEFAULT '',
  hist_sig TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS calls_cache(
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL DEFAULT '',
  user_name TEXT NOT NULL DEFAULT '',
  phone TEXT NOT NULL DEFAULT '',
  contact_name TEXT NOT NULL DEFAULT '',
  call_type TEXT NOT NULL DEFAULT '',
  incoming_at INTEGER NOT NULL DEFAULT 0,
  duration_sec INTEGER NOT NULL DEFAULT 0,
  processed INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL DEFAULT 0
);
```

Миграции «на лету» (игнорируют ошибки, если колонка уже есть):

```sql
ALTER TABLE synced_calls ADD COLUMN name TEXT NOT NULL DEFAULT '';
ALTER TABLE synced_calls ADD COLUMN db_sig TEXT NOT NULL DEFAULT '';
ALTER TABLE synced_calls ADD COLUMN hist_sig TEXT NOT NULL DEFAULT '';
ALTER TABLE call_drafts ADD COLUMN edited INTEGER NOT NULL DEFAULT 0;
CREATE INDEX IF NOT EXISTS outbox_ops_created_idx ON outbox_ops(local_id);
```

### 2.2 Ключи `kv`

| Ключ                    | Значение                                                   | Кто пишет                                                                     | Кто читает / смысл                                                                                                           |
| ----------------------- | ---------------------------------------------------------- | ----------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- |
| `config`                | `{"dbUrl":"...","token":"..."}`                            | `saveConfigLocked` (SetServer, setToken, AdminLogin, Logout, handleSyncError) | при старте в `s.cfg`. **Токен хранится в SQLite в открытом виде.**                                                           |
| `snapshot`              | JSON-снимок (см. 2.3)                                      | синк, `mutateUserLocked`                                                      | при старте в `s.snapshot` (только если `json.Valid`); основа состояния                                                       |
| `history`               | `{"ok":true,"orders":[<доставленные>]}`                    | `RefreshHistory`                                                              | `History()`; при старте в `s.history`                                                                                        |
| `appliedSeq`            | целое (строка) — последний применённый `seq` журнала       | синк                                                                          | курсор `api.sync_pull`                                                                                                       |
| `rev`                   | —                                                          | никто (только `DELETE` при сбросе)                                            | не используется                                                                                                              |
| `lastSync`              | целое ms локального времени                                | синк                                                                          | `lastSyncAt` в State; при старте в `s.lastSync`. В синке есть техническая запись `lastSeq`, сразу перезаписываемая `nowMS()` |
| `snapshotPutAt`         | целое ms                                                   | синк после успешного `sync_snapshot_put`                                      | троттлинг суточного снимка; **не сбрасывается** при смене пользователя                                                       |
| `dbUrlResolved`         | строка URL                                                 | `ensurePoolLocked`                                                            | **никем не читается** (только запись)                                                                                        |
| `autoCallLastID`        | целое — максимум `call_records.id` на момент базовой линии | `autoOrdersFromCallsLocked`                                                   | порог «старой истории» звонков; **не сбрасывается** при смене пользователя                                                   |
| `callDraftsRev`         | целое, счётчик изменений черновиков                        | `bumpCallDraftsRevLocked` (insert/save/delete/copy, reset)                    | `draftsRev` в State/Stamp                                                                                                    |
| `calls_shared_fetch_at` | целое ms                                                   | `syncSharedCallsLocked`                                                       | троттлинг 5 минут; ставится **до** запроса                                                                                   |
| `calls_shared_since`    | целое ms (`max(updatedAt)`)                                | `syncSharedCallsLocked`                                                       | курсор `api.calls_since`; **не сбрасывается** при смене пользователя                                                         |

### 2.3 Формат `kv.snapshot` (`State.snapshot`)

Снимок — материализованное состояние, JSON-объект. После `api.sync_pull` клиент сохраняет `state` c `rev = appliedSeq`, `me`, `users`, `serverTime` с сервера и `ops`-результатом. Пустое состояние (`emptyState()`):

```json
{
  "rev": 0,
  "serverTime": 1760000000000,
  "me": {},
  "users": [],
  "districts": [],
  "pumps": [],
  "addresses": [],
  "orders": [],
  "expenses": [],
  "deductions": [],
  "shifts": [],
  "settings": {}
}
```

Ключ `calls` в сохранённом `s.snapshot` обычно отсутствует; в `State.snapshot` он **подмешивается** из `calls_cache` (`snapshotWithCallsLocked`) при каждом отдаче состояния/наложении outbox, если `calls_cache` не пуст. При наличии `pendingCount>0` State отдаёт `currentStateLocked()` — тот же `snapshotWithCalls` + наложенные `outbox_ops`.

#### Поля сущностей

**`me`, `users[]`** — элемент `sync.user_json` (см. 1.2): `id, name, login, hasPassword, roles[], permissions{}, ratePerBottle, courierId, status, createdAt, updatedAt, deleted?`.

**`districts[]`**: `{id, name, updatedAt, deleted?}`.

**`pumps[]`**: `{id, name, price, updatedAt, deleted?}`.

**`addresses[]`**:

```json
{
  "id": "a-...",
  "canonical": "ул. ...",
  "districtId": "d-...",
  "pricePerBottle": null,
  "isOrg": false,
  "isPermanent": false,
  "notes": "",
  "balance": 0,
  "phones": ["+7..."],
  "aliases": ["..."],
  "defaults": {
    "phone": "+7...",
    "pricePerBottle": 250,
    "payment": "cash",
    "paymentDetails": "",
    "bottles": 2,
    "pumpId": "",
    "pumpQty": 0,
    "deposit": 0,
    "depositBottles": 0,
    "note": "",
    "districtId": "d-...",
    "isOrg": false,
    "courierId": "u-..."
  },
  "updatedAt": 1760000000000,
  "deleted": true
}
```

`pricePerBottle` может быть `null` или числом; `deleted` — только если true. `defaults` — «известные данные заказа» для автозаполнения (набор ключей определяет UI; `applyAddressPatch` гарантирует, что `defaults` — объект, `phones`/`aliases` — массивы).

**`orders[]`** (полный набор полей из `app.order_json` + клиентские):

```json
{
  "id": "o-...",
  "addressId": "a-...",
  "addressText": "ул. ...",
  "district": "Название района (строка!)",
  "phone": "+7...",
  "payment": "cash", // cash | cashless | terminal | ...
  "paymentDetails": "",
  "deliveryDate": "2026-12-29", // YYYY-MM-DD, рабочий день
  "kind": "water", // water | exchange (в UI также встречается pump в старых данных)
  "bottles": 2,
  "pumpId": "",
  "pumpQty": 0,
  "priceTotal": 550,
  "pricePerBottle": null, // null или число
  "isOrg": false,
  "note": "",
  "deposit": 0,
  "depositBottles": 0,
  "courierId": "u-...",
  "routeSeq": 1,
  "status": "new", // new | assigned | sent | received | viewed | delivered | cancelled
  "sentAt": 0,
  "receivedAt": 0,
  "viewedAt": 0,
  "deliveredAt": 0,
  "createdBy": "u-...",
  "createdAt": 1760000000000,
  "updatedAt": 1760000000000,
  "deleted": true,
  "sendPhone": false, // чекбокс «Нужен номер» (мост в таблицу)
  "callAuto": true,
  "callAt": 1760000000000, // у авто-черновиков из звонков
  "history": [
    {
      "at": 1760000000000,
      "authorId": "u-...",
      "authorName": "...",
      "seq": 123,
      "changes": { "status": "delivered", "deliveredAt": 1760000000000 }
    }
  ]
}
```

Любые дополнительные поля, пришедшие в патче, сохраняются (JSON без жёсткой схемы). `deleted` добавляется только при true; `history` появляется после применения операций.

**`expenses[]`**: `{id, userId, amount, purpose, date, createdAt, updatedAt, deleted?}`.

**`deductions[]`**: `{id, userId, amount, comment, date, createdAt, updatedAt, deleted?}`.

**`shifts[]`**: `{userId, date, loadedAt, finishedAt, updatedAt}` (ключ — `(userId,date)`).

**`settings{}`** — **плоская карта строковых значений** (`map[string]string` в Go; числа/булевы из мутаций приводятся `textOf` к строке; JSON-объекты/массивы — к JSON-строке):

- из `app.meta` (legacy `app.snapshot`): `tariffs` (JSON-строка массива `[{"min":1,"max":1,"price":300},...]`), `deposit` (`"600"`), `pump_price` (`"400"`), `city`, `service_min` (`"10"`), `group_radius` (`"100"`), `default_rate`, `geoapify_key`;
- из `app.settings`: `order_start`, `order_days`, `bonus`, `bridge_url`, `places`, `holidays` (JSON-строка массива `YYYY-MM-DD`), `send_batch_size` (JSON-строка `{courierId: N}`), `non_clients`, `non_clients_once`, `bridge_send_phone`.
- В новой модели новые операции `setting` просто кладут `settings[key] = textOf(value)`; список допустимых ключей проверяет только сервер (`sync_push`) и UI.

**`calls[]`** (подмешивается из `calls_cache`; также может прийти в снимке): `{id, userId, userName, phone, name, type, incomingAt, durationSec, processed, updatedAt}`. Сортировка при подмешивании: `incoming_at DESC, id DESC`.

### 2.4 Outbox, аудит, кэши

- `outbox_ops.data` — JSON-патч изменённых полей (или все поля для новой сущности), см. раздел 5. `local_id` — порядок отправки/наложения; `created_at` = `hlc` = `nowMS()` при постановке.
- `local_audit` — заполняется **только** при применении операций журнала (`applyOpToState` с `db != nil`), т.е. когда свои или чужие операции приходят через `api.sync_pull`. Локальные ещё не синхронизированные изменения в аудит не пишутся. См. 5.7.
- `geocode_cache` (в `client_state.db`) — кэш авто-маршрута (`RoutePlan`/`routing.go`): ключ `normalizeGeoKey(query)` = lower(trim), ё→е, схлопнутые пробелы; хранит `lat, lon, label, updated_at` (ms). `Resolve` сначала ищет в кэше; при попадании возвращает `Point{Lat,Lon,Label,Confident:true}`; сохраняет только «уверенные» результаты.
- `calls_cache`, `synced_calls`, `call_drafts`, `auto_call_done` — см. раздел 7.
- **RouteSort** (отдельное хранилище, только не-Android): `<dataDir>/routesort/route-sort.db` (SQLite, драйвер `modernc.org/sqlite`, `busy_timeout(5000)`, WAL) и `<dataDir>/routesort/geocoder.json`. Схема `route-sort.db`:
  - `synonyms(original TEXT PK, corrected TEXT NOT NULL, display TEXT NOT NULL DEFAULT '', updated_at TEXT DEFAULT datetime('now'))`;
  - `geocache(key TEXT PK, lat REAL, lon REAL, label, city, country, country_code TEXT, confident INTEGER, updated_at TEXT)`;
  - `meta(key TEXT PK, value TEXT)` — `geocode_version = "4"`; при несовпадении версии `geocache` очищается.
  - `geocoder.json`: `{geoapifyKey, groupRadius (0..1000, default 100), returnToDepot (default true), places: string[]}`; ключ также берётся из `GEOAPIFY_API_KEY`, если в файле пуст. На Android `Service.routeSort == nil` — методы RouteSort возвращают ошибку/пустые значения.

---

## 3. Алгоритм синхронизации

### 3.1 Триггеры и цикл

- `backgroundSync()` запускается горутиной при `NewService` (не в JNI-режиме Android `newService(dir,false)`):
  - первый запуск через **500 мс**, далее каждые **30 с**;
  - на каждом тике: если `cfg.Token != ""` → `syncLocked()` под `s.mu`.
- `Login`/`AdminLoginPassword` → `loginLocked`: `auth_login` → `setTokenLocked(token)` → `syncJournalLocked()`.
- `AdminLogin(token)` → `setTokenLocked` → `syncLocked()` (пустой токен: `cfg.Token=""`, `lastErr="токен пуст"`, без сброса бизнес-данных!).
- `Logout`: `setTokenLocked("")` (сброс локальных данных) → `auth_logout` (если пул жив).
- `Sync()` — принудительный `syncLocked()`.
- `Mutate`/`MutateBatch` — после постановки в очередь (или прямого `auth_*` для `user`) вызывают `syncLocked()`, если токен непуст. Даже если токен пуст, оптимистичное состояние с pending отдаётся в State.
- `SendCallDraft`/`SendAllCallDrafts` — ставят операции `order` в outbox и вызывают синк.
- `RefreshCalls` — только `syncSharedCallsLocked(true)` (не полный синк).
- Android WorkManager (`SyncWorker`, каждые 15 мин + one-time после звонков/изменений) → JNI `Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync(dataDir)` (`android_sync.go`):
  - `newService(dir,false)` → если `cfg.Token == ""` или нет URL → вернуть `0`; `syncLocked()` успех → `1`, ошибка → `-1`.
  - Внутри JNI-синка тоже работает `autoOrdersFromCallsLocked`, `syncCallsLocked`, `syncSharedCallsLocked`; суточный снимок не отправляется, т.к. `runtime.GOOS == "android"`.

### 3.2 `syncJournalLocked()` по шагам

1. Если токен пуст: `lastErr = "нет доступа"`, `false`.
2. `autoOrdersFromCallsLocked()` — авто-черновики звонков (см. 7.2); вызывается **до** push.
3. **Push**:
   - `loadOutboxOpsLocked()`: `SELECT ... FROM outbox_ops ORDER BY local_id LIMIT 500`.
   - Если есть: тело = JSON-массив `{opId, entity, data (raw JSON-объект), hlc, at=created_at}`; вызов `SELECT api.sync_push($1, $2::jsonb)` с токеном и JSON-строкой.
   - Ошибка вызова (сеть/PG/авторизация) → `handleSyncErrorLocked(err)`, `return false` (очередь остаётся).
   - `res.Ok == false` → `lastErr = "ошибка синхронизации: "+res.Error`, `return false` (очередь остаётся).
   - Иначе в одной SQLite-транзакции удаляются из `outbox_ops` все строки, чей `opId` попал в `results` **или** `rejected`. (Если транзакция не открылась/не закоммитилась — ошибки игнорируются.)
   - `bridgeRows` = принятые (не rejected) строки очереди (используются мостом, только Android).
   - Если есть отклонённые: `rejectedMsg = "<opId>: <error>"` первого отклонённого; `lastErr` позже будет `"операция отклонена сервером: "+rejectedMsg`.
4. **Pull**:
   - `applied = kvInt64("appliedSeq")`.
   - `state` = декодированный `s.snapshot` или `emptyState()`.
   - `bootstrap = len(s.snapshot) == 0`.
   - Цикл:
     - `SELECT api.sync_pull($1, $2, $3, $4)` → `(token, applied, bootstrap, 500)`.
     - Ошибка/`!res.Ok` → `handleSyncErrorLocked` (для ошибки вызова) или `lastErr="ошибка синхронизации: "+res.Error` и `return false`.
     - Запоминаются `lastMe`, `lastUsers`, `lastServer`, `lastSeq` (= `res.Seq`), `snapshotAt` (= `res.SnapshotAt`) с **последней** страницы.
     - Если `res.Snapshot != nil && len(res.Snapshot.Data) > 0`: `state = decode(res.Snapshot.Data)` (или `emptyState()`), `applied = res.Snapshot.Seq`, `bootstrap=false`. Снимок **заменяет** состояние целиком (optimistic overlay из pending исчезает, но оставшиеся pending снова наложатся при отдаче State).
     - Иначе если `bootstrap`: `bootstrap=false`.
     - Для каждой `op` из `res.Ops` по порядку `seq`: `applyOpToState(state, op, s.db)`; при ошибке `lastErr = "ошибка операции <opId>: <err>"`, `continue` (эта операция не увеличивает `applied`!); иначе `applied = op.Seq`.
     - Условие выхода: `len(res.Ops) < 500`. Иначе следующая страница с новым `applied` и `bootstrap=false`.
   - После цикла: `state["me"] = lastMe` (если непусто и распарсилось), `state["users"] = lastUsers` (если JSON-массив), `state["serverTime"] = lastServer` (если >0), `state["rev"] = applied`.
   - `s.snapshot = json.Marshal(state)`; `kv.snapshot`; `kv.appliedSeq = applied`; `kv.lastSync` дважды: сначала `lastSeq` (max seq сервера), затем `nowMS()` — в итоге **локальное время ms**; `s.lastSync = nowMS()`.
   - Если `kv.autoCallLastID` пуст → `autoOrdersFromCallsLocked()` (устанавливает baseline `max(call_records.id)`, чтобы не поднимать старую историю звонков).
5. **Суточный снимок** (см. 3.4).
6. `lastErr`: если `rejectedMsg != ""` → `"операция отклонена сервером: "+rejectedMsg`; иначе `""` (даже если `sync_snapshot_put` или звонки упали — их ошибки не отражаются в `lastErr`, кроме собственных логов).
7. Пост-действия:
   - `notifySnapshotChanges(old,new)` — в Go пустая заглушка (переопределений нет; на Android уведомления/виджеты обновляет фронтенд через `onSnapshotApplied`).
   - `orderBridgeAfterSync(snapshot, bridgeRows)` — на Android шлёт заказы в Google Таблицу (раздел 8), на десктопе пусто.
   - `syncCallsLocked()` — отправка звонков в БД/таблицу (раздел 7.5).
   - `syncSharedCallsLocked(false)` — догрузка чужих звонков (троттлинг 5 мин).
   - `refreshNativeWidgets()` — пустая заглушка в Go (Android-виджеты обновляются из Kotlin/JS).
   - `return true`.

**Нюанс:** если push прошёл и удалил принятые операции из `outbox_ops`, а последующий pull упал (сеть), State начнёт показывать старый `s.snapshot` без оптимистичных изменений до следующего успешного синка. Аналогично при `res.Ok=false` push: `s.snapshot` остаётся, pending остаётся, State показывает overlay.

### 3.3 `seq` / `rev` / `known_rev` / `unchanged`

- **Новая модель**: `seq` — монотонный `bigserial` журнала `sync.ops`. Курсор клиента — `kv.appliedSeq`; `state.rev = applied` (не `app.meta.rev`; в State может быть меньше серверного `seq`, если часть операций не видна/не применена). `api.sync_pull` не имеет `known_rev/unchanged`; каждая страница возвращает `me/users/seq/snapshotAt/serverTime/ops` (даже если `ops=[]`).
- **Legacy** `api.sync(token, mutations, known_rev)`: `rev` — `app.meta.rev`, инкрементируемый триггерами. При отсутствии реально изменивших мутаций и `known_rev = rev` возвращает `{"ok":true,"unchanged":true,"rev":...}` без сбора снимка. Go-клиент это не использует.

### 3.4 Суточный снимок

После сохранения состояния в `syncJournalLocked`:

```go
me := asMap(s.snapshotMeMap())
if isDispatcherUser(me) && runtime.GOOS != "android" {
    putAt := s.kvInt64("snapshotPutAt")
    effective := snapshotAt              // snapshotAt из последнего api.sync_pull
    if putAt > effective { effective = putAt }
    if effective == 0 || nowMS()-effective >= 24*60*60*1000 {
        raw, err := s.pgCallLocked(`SELECT api.sync_snapshot_put($1, $2, $3::jsonb)`,
                                   s.cfg.Token, applied, string(s.snapshot))
        if err == nil && len(raw) > 0 {
            s.setKVInt64("snapshotPutAt", nowMS())
        }
    }
}
```

- Только `admin`/`dispatcher` (любой из ролей) и только **не Android** (Windows-десктоп).
- Не чаще раза в 24 ч; учитывается максимум из `snapshotAt` сервера (время последнего снимка) и локального `snapshotPutAt`.
- Отправляется `s.snapshot` (сохранённое состояние после pull, без `calls_cache`-подмешивания, если его там не было).
- Ошибка/исключение `sync_snapshot_put` игнорируются (в `lastErr` не попадают); при `err == nil` и непустом ответе ставится `snapshotPutAt`.
- Курьер/помощник и Android снимок не отправляют.

### 3.5 Смена токена, выход, отзыв доступа

`setTokenLocked(token)`:

```go
token = strings.TrimSpace(token)
if s.cfg.Token != token { s.resetLocalBusinessLocked() }
s.cfg.Token = token
s.saveConfigLocked()
```

`resetLocalBusinessLocked()` очищает:

```sql
DELETE FROM kv WHERE key IN ('snapshot','history','appliedSeq','rev');
DELETE FROM outbox_ops;
DELETE FROM local_audit;
DELETE FROM call_drafts;
-- kv.callDraftsRev := callDraftsRev + 1
```

и в памяти: `s.snapshot=nil`, `s.history=""`.

**НЕ очищаются:** `config.dbUrl`, `lastSync`, `snapshotPutAt`, `dbUrlResolved`, `autoCallLastID`, `calls_shared_since`, `calls_shared_fetch_at`, таблицы `synced_calls`, `calls_cache`, `auto_call_done`, `geocode_cache`. Это важно: после смены пользователя на устройстве остаются чужие `calls_cache`, курсор `calls_shared_since`, baseline звонков и список уже обработанных `auto_call_done`; State нового пользователя подмешает `calls_cache` в снимок. Для Rust-порта стоит осознанно решить, сохранять ли это поведение (баг/утечка) или чистить.

Обработка ошибок синка `handleSyncErrorLocked(err)`:

```go
msg := dbErrMessage(err)
s.lastErr = "ошибка синхронизации: " + msg
if strings.Contains(msg, "требуется авторизация") {
    s.cfg.Token = ""
    s.saveConfigLocked()
    s.lastErr = "доступ отозван или устарел, войдите заново"
}
```

- Токен очищается в `config`, но `s.snapshot` и outbox **не** очищаются (до следующего входа). UI видит `hasToken=false` (условие экрана входа `!hasToken || !me || !me.id`).
- При любом другом сетевом/серверном сообщении токен сохраняется; `lastErr` содержит префикс.

### 3.6 State и опрос UI (события)

Go-сервис **не публикует событий синхронизации** в UI. Взаимодействие:

- Фронтенд (и `App.vue`, и `MobileApp.vue`) опрашивает `GetStateStamp()` каждые **4 с** (таймер `setInterval`); если строка stamp изменилась — вызывает `GetState()` и применяет `State`.
- После `Login`/`Mutate`/`MutateBatch`/`Sync` и т.п. UI сразу получает State в ответе Wails-метода; оптимистичные локальные правки в `App.vue` дополнительно защищаются счётчиком `mutationSerial`/`mutationInFlight`, чтобы не затереться опросом.
- `GetStateStamp()` возвращает JSON-строку:

```json
{
  "hasToken": true,
  "pendingCount": 0,
  "lastSyncAt": 1760000000000,
  "lastError": "",
  "snapLen": 12345,
  "snapHash": 12345678901234567890,
  "draftsRev": 7
}
```

`snapHash` — FNV-1a 64 бита от **сырых байт `s.snapshot`** (не от подмешанных calls и не от pending-overlay!). `snapLen` — длина `s.snapshot`. `serverUrl` и сами `callDrafts` в stamp не входят, но входят `hasToken/pendingCount/lastSyncAt/lastError/draftsRev`.

Следствие: изменение только `calls_cache` или только `callDrafts` (без изменения `s.snapshot`) обнаруживается по `draftsRev` только для черновиков; пополнение `calls_cache` без синка не меняет stamp (если `s.snapshot` не менялся) — UI увидит звонки при следующем изменении snap или после явного обновления. На практике `syncSharedCallsLocked` вызывается в конце синка, а `GetState`/`RefreshCalls` возвращают State напрямую.

- Единственное Wails-событие Go-сервиса: **`sort-progress`** (`application.RegisterEvent[rsmodels.Progress]("sort-progress")` в `main.go`; эмитится `emitProgress` из `internal/routesort/app`). Payload: `{"stage":string,"done":int,"total":int,"message":string}`.
- `onSnapshotApplied(oldSnap,newSnap)` в `frontend/src/native.ts` (вызывается UI при смене снимка, не Go-событие):
  - всегда `WaterNative.refreshWidgets({})`;
  - если у `me.roles` есть `courier`: заказы `courierId === me.id && status === "sent"`, которых не было в старом снимке со статусом `sent` (или не было вовсе) → `showOrderNotification({address, bottles, phone, note})`, **не более 3** за снимок;
  - если `admin`/`dispatcher`: при появлении новых id заказов (не `deleted`) → `showSummaryNotification({})`.

---

## 4. Команды/методы сервиса, доступные фронтенду

Wails-биндинги генерируются для всех экспортированных методов `*Service` (`frontend/bindings/waterdelivery/desktop/service.ts`). `frontend/src/service.ts` оборачивает большинство из них. Все методы ниже синхронные (в JS возвращают Promise<string>/Promise<...>), блокируются `s.mu`, кроме `RoutePlan` (снимает копию snapshot и отпускает мьютекс) и методов RouteSort.

### 4.1 Основные методы (строковые ответы)

| Метод                                          | Параметры                                     | Возврат                                                                                                                                 |
| ---------------------------------------------- | --------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| `GetState()`                                   | —                                             | JSON-строка `State` (см. ниже)                                                                                                          |
| `GetStateStamp()`                              | —                                             | JSON-строка stamp (см. 3.6)                                                                                                             |
| `SetServer(serverURL string)`                  | URL строки БД                                 | `State`; `cfg.DbURL = trim spaces/right "/"`, сброс пула, сохранение config                                                             |
| `RequestAccess(name, device, platform string)` | —                                             | `{"ok":false,"error":"вход по логину и паролю, заявки отключены"}`                                                                      |
| `PollAccess(userID, pollToken string)`         | —                                             | `{"ok":false,"error":"вход по логину и паролю, заявки отключены"}`                                                                      |
| `Login(login, password string)`                | логин/пароль                                  | успех: `{"ok":true,"state":<State>}`; ошибка: `{"ok":false,"error":"..."}`                                                              |
| `AdminLoginPassword(login, password string)`   | —                                             | то же, что `Login` (тот же `loginLocked`)                                                                                               |
| `AdminLogin(token string)`                     | готовый токен                                 | `State`; пустой токен → `cfg.Token=""`, `lastErr="токен пуст"`; непустой → `setTokenLocked` + синк                                      |
| `Logout()`                                     | —                                             | `State`                                                                                                                                 |
| `Sync()`                                       | —                                             | `State`                                                                                                                                 |
| `Mutate(entity, data string)`                  | `entity`, JSON-строка объекта                 | `State`; `user`/`user_create` идут напрямую в `auth_*`, остальные в outbox + синк                                                       |
| `MutateBatch(mutationsJSON string)`            | JSON-массив `[{"entity":"...","data":{...}}]` | `State`; невалидные элементы пропускаются; `user`/`user_create` — напрямую; при ошибке постановки — немедленный возврат State без синка |
| `History()`                                    | —                                             | `{"ok":true,"orders":[...]}` из `kv.history` или `{"ok":true,"orders":[]}`                                                              |
| `RefreshHistory()`                             | —                                             | ошибка `{"ok":false,"error":"нет доступа"}` без токена; иначе пересобирает `history` из `s.snapshot` (см. ниже) и возвращает его        |
| `AdminRequests()`                              | —                                             | `{"ok":true,"requests":[]}`                                                                                                             |
| `AdminApprove(data string)`                    | —                                             | `{"ok":false,"error":"заявки на доступ отключены: администратор создаёт сотрудника с логином и паролем"}`                               |
| `AdminReject(userID string)`                   | —                                             | `{"ok":false,"error":"заявки на доступ отключены"}`                                                                                     |
| `AdminPasswordStatus()`                        | —                                             | `{"ok":true,"hasPassword":true,"unlocked":true}`                                                                                        |
| `AdminSetPassword(password string)`            | —                                             | `{"ok":true}`                                                                                                                           |
| `AdminUnlock(password string)`                 | —                                             | `{"ok":true}`                                                                                                                           |
| `AuditLog()`                                   | —                                             | `{"ok":true,"audit":[{at,userName,entity,entityId,action,details}]}` (до 300, новые сверху); ошибка SQLite → `{"ok":false,"audit":[]}`  |
| `RefreshCalls()`                               | —                                             | `State`; если токен есть → `syncSharedCallsLocked(true)`                                                                                |
| `SendCallDraft(id string)`                     | id черновика                                  | `State`; ошибка пишется в `lastErr` с префиксом `"черновик: "`                                                                          |
| `SendAllCallDrafts()`                          | —                                             | `State`; ошибки по черновикам остаются, в `lastErr` — последняя                                                                         |
| `UpdateCallDraft(dataJSON string)`             | JSON-объект черновика                         | `State`                                                                                                                                 |
| `CopyCallDraft(id string)`                     | id исходного                                  | `State`                                                                                                                                 |
| `DeleteCallDraft(id string)`                   | id                                            | `State`                                                                                                                                 |
| `RoutePlan(body string)`                       | JSON `PlanRequest` (см. 4.3)                  | JSON-строка `PlanResult` или `{"ok":false,"error":"..."}`                                                                               |
| `Paste()`                                      | —                                             | строка из буфера обмена (RouteSort; пусто, если сервис недоступен)                                                                      |
| `CopyText(text string)`                        | —                                             | `bool`                                                                                                                                  |
| `Preview(text string)`                         | —                                             | `PreviewResult` (RouteSort)                                                                                                             |
| `ListSynonyms()`                               | —                                             | `Synonym[] \| null`, error                                                                                                              |
| `SaveSynonym(original, corrected string)`      | —                                             | `error` (в Wails — void)                                                                                                                |
| `UpdateSynonym(original, corrected string)`    | —                                             | `error`                                                                                                                                 |
| `DeleteSynonym(original string)`               | —                                             | `error`                                                                                                                                 |
| `Suggest(text, city string)`                   | —                                             | `Point[] \| null`, error                                                                                                                |
| `SuggestFast(text, city string)`               | —                                             | `Point[] \| null`, error                                                                                                                |
| `Sort(req SortRequest)`                        | —                                             | `SortResult`                                                                                                                            |
| `PlanRun(req PlanRequest)`                     | —                                             | `PlanResult` (RouteSort)                                                                                                                |
| `ReorderRun(req ReorderRequest)`               | —                                             | `PlanResult` (RouteSort)                                                                                                                |
| `GetSettings()`                                | —                                             | `routesort.Settings`                                                                                                                    |
| `SaveSettings(st Settings)`                    | —                                             | `error`                                                                                                                                 |
| `Close()`                                      | —                                             | закрывает пул, RouteSort, SQLite                                                                                                        |

> В `frontend/src/service.ts` обёрнуты не все: например, `Paste/CopyText/Preview/ListSynonyms/SaveSynonym/UpdateSynonym/DeleteSynonym/Suggest/SuggestFast/Sort/PlanRun/ReorderRun/GetSettings/SaveSettings` доступны через сгенерированные биндинги Wails, но в `service.ts` их нет (кроме `RoutePlan`). В `RoutePlannerPanel.vue` они могут импортироваться напрямую из bindings.

**`State` (JSON, `service.go`):**

```json
{
  "serverUrl": "", // cfg.DbURL как сохранён (не resolved)
  "hasToken": false,
  "snapshot": null, // объект снимка | null
  "pendingCount": 0,
  "lastSyncAt": 0, // ms локального времени последнего успешного синка
  "lastError": "",
  "callDrafts": [], // всегда массив (сырые JSON-объекты data черновиков)
  "draftsRev": 0
}
```

Правила формирования `snapshot`:

- `s.snapshot` пуст → `null`;
- `pendingCount > 0` → `currentStateLocked()`: `snapshotWithCalls` + последовательное наложение всех `outbox_ops` (в порядке `local_id`) синтетическими операциями `{OpID,Entity,Data,AuthorID=me.id,AuthorName=me.name,HLC,At=created_at}` с `db=nil` (без аудита);
- `pendingCount == 0` → `snapshotWithCallsLocked()`: копия `s.snapshot`, в которую при наличии строк `calls_cache` добавляется `"calls"` (все строки `ORDER BY incoming_at DESC, id DESC`).

**`RefreshHistory`:** берёт **только `s.snapshot`** (не pending-overlay), фильтрует `!deleted && status=="delivered"`, сортирует по `deliveryDate` asc, затем `createdAt` asc; сохраняет `{"ok":true,"orders":[...]}` в `history` и `kv.history`. Синк сам `history` не обновляет.

### 4.2 Логин и ошибки

- `loginLocked`: `SELECT api.auth_login($1,$2)`; ошибка PostgreSQL → `{"ok":false,"error": pgErr.Message}` (префиксов нет). `ok=false` или пустой токен → `{"ok":false,"error":"<error|'не удалось войти'>"}`. Успех: `setTokenLocked` (при смене токена — полный сброс бизнес-данных), `lastErr=""`, `syncJournalLocked()`, ответ `{"ok":true,"state":{...}}` — **`state` — объект, не строка**.
- После успешного входа при синке ошибка не мешает ответу `ok:true`; `state.lastError` покажет проблему (например, сеть), `hasToken=true`, `snapshot=null` — UI показывает экран загрузки/повтор.

### 4.3 `RoutePlan` (авто-маршрут, `routing.go`)

`RoutePlan(body)` вызывает `routePlan(snap, db, body)`:

- если снимка нет → `errJSON("нет данных для маршрута — сначала синхронизируйтесь")`;
- если `me.roles` — массив и в нём нет `admin`/`dispatcher` → `errJSON("нет доступа")` (если `roles` не массив — проверка пропускается);
- тело — `PlanRequest`:

```json
{
  "date": "2026-12-29",          // YYYY-MM-DD
  "courierId": "",
  "start": "", "end": "", "load": 10,
  "city": "",                    // пусто → settings.city
  "orderIds": [],                // если заданы — берутся только эти id
  "startTime": "09:00",          // по умолчанию 09:00
  "remaining": [ {PlanOrder} ],  // остаток с прошлого вызова имеет приоритет над выборкой из снимка
  "groupRadius": 100             // null → settings.group_radius; clamp 0..1000
}
```

- Выбор заказов из снимка (`loadPlanOrdersFromSnapshot`): не `deleted`, статус не `cancelled/canceled`; если `orderIds` заданы — только они (без фильтра по дате/статусу/курьеру); иначе `deliveryDate == date` и `status in (new, assigned)`; если `courierId` задан — заказы этого курьера **или без курьера** (`oc == "" || oc == courier`); сортировка по `createdAt`; адрес = `addressText`, если пуст — `addresses[addressId].canonical`; `qty = bottles`; `number = i+1`; `isOrg` из заказа или адреса. Нет источника (`remaining`, `orderIds`, `date`) → `errJSON("укажи дату")`.
- Настройки: `city`, `service_min` (0..240, дефолт 10), `group_radius` (clamp 0..1000, дефолт 100), `geoapify_key`.
- Геокодер: `NewGeoClient(db, geoKey)` → Geoapify (`https://api.geoapify.com/v1/geocode/search`, лимит 5, интервал 250мс, таймаут 15с) при наличии ключа, затем Nominatim (`https://nominatim.openstreetmap.org/search`, лимит 5, интервал 1100мс, таймаут 15с); кэш в `geocode_cache`; UA `WaterDelivery/0.1 (route planner)`. OSRM: `https://router.project-osrm.org`, таймаут 30с.
- Планировщик: группировка похожих адресов до геокодинга (радиус), кластеризация остановов, отбор под `load` (бутыли) с остатком `remaining`, TSP/OSRM (`/trip`, `/table`, `/route`), штраф `orgOrderPenalty=120с` за домашнюю точку перед организацией, ETA от `startTime` (сервис 10 мин по умолчанию), геометрия маршрута. Контекст 4 минуты.
- Ответ `PlanResult`:

```json
{
  "ok": true,
  "start": {
    "lat": 0,
    "lon": 0,
    "label": "",
    "city": "",
    "country": "",
    "countryCode": "",
    "confident": true
  },
  "end": { "...": "..." },
  "rows": [
    {
      "id": "o-...",
      "number": "1",
      "address": "...",
      "query": "...",
      "qty": 2,
      "lat": 0,
      "lon": 0,
      "label": "...",
      "status": "ok", // ok | clarify
      "note": "",
      "legDuration": 0,
      "legDistance": 0,
      "sameVisit": false,
      "isOrg": false,
      "eta": "09:00"
    }
  ],
  "remaining": [
    {
      "id": "o-...",
      "address": "...",
      "qty": 2,
      "number": "...",
      "isOrg": false,
      "status": "",
      "note": "",
      "lat": 0,
      "lon": 0,
      "label": ""
    }
  ],
  "totalTime": 0,
  "totalDist": 0,
  "geometry": [{ "lat": 0, "lon": 0 }],
  "message": ""
}
```

Ошибки планировщика (`load<=0`, пустой список и т.п.) → `ok:false, message` (HTTP-кода нет, просто JSON). Пустой список заказов на дату → `{"ok":true,"rows":[],"remaining":[],"geometry":[],"message":"Нет заказов на <date>"}`.

### 4.4 RouteSort (отдельный планировщик рейсов; только не-Android)

Корневой `Service` проксирует методы `internal/routesort/app`. На Android `routeSort == nil`: `Paste→""`, `CopyText→false`, `Preview→{}`, `ListSynonyms/Suggest/SuggestFast→ошибка "модуль сортировки маршрутов недоступен"`, `Sort→SortResult{message:"модуль сортировки маршрутов недоступен"}`, `PlanRun/ReorderRun→PlanResult{message:...}`, `GetSettings→{}`, `SaveSettings→ошибка`.

Модели (`internal/routesort/models/models.go`):

```jsonc
// SortRequest — параметр Sort(req)
{
  "text": "исходный многострочный текст",
  "depot": "адрес депо",
  "city": "город (добавляется к адресам без города)",
  "overrides": {"исходный текст": "исправленный адрес"},
  "extras": [{"anchor": 1, "address": "доп. адрес после строки anchor"}],
  "groupRadius": 100,            // null → настройка; 0 — объединять только идентичные точки
  "returnToDepot": true          // null → настройка
}
// SortResult
{
  "numbers": [1, 3, 2], "extraNumbers": ["1-2"], "rows": [SortRow],
  "totalTime": 0, "totalDist": 0, "geometry": [{"lat":0,"lon":0}],
  "depot": {"lat":0,"lon":0,"label":"","city":"","country":"","countryCode":"","confident":true},
  "circular": false, "roundtrip": true, "garbage": false, "message": ""
}
// SortRow
{
  "number": "12", "index": 1, "extra": false, "address": "как вставили",
  "query": "адрес, реально ушедший в геокодер", "qty": 2,
  "lat": 0, "lon": 0, "label": "", "status": "ok|unresolved|suspicious|clarify",
  "note": "", "legDuration": 0, "legDistance": 0, "sameVisit": false
}
// PlanRequest (RouteSort PlanRun)
{
  "orders": [{"address":"...","qty":2,"number":"1","index":1,"extra":false,"position":0}],
  "start": "...", "end": "...", "load": 10, "city": "...",
  "overrides": {}, "groupRadius": null
}
// PlanResult (PlanRun / ReorderRun)
{
  "start": Point|null, "end": Point|null, "rows": [SortRow],
  "remaining": [PlanOrder], "totalTime": 0, "totalDist": 0,
  "geometry": [{"lat":0,"lon":0}], "message": ""
}
// ReorderRequest
{
  "rows": [SortRow], "start": "...", "end": "...", "city": "...",
  "overrides": {}, "groupRadius": null
}
// PreviewResult
{"rows":[{"index":1,"position":0,"address":"...","qty":2,"empty":false}],"totalLines":1,"emptyCount":0,"addressCount":1}
// Point
{"lat":0,"lon":0,"label":"","city":"","country":"","countryCode":"","confident":true}
// Synonym
{"original":"нормализованный ключ","display":"как вводили","corrected":"исправленный адрес"}
// Settings (GetSettings/SaveSettings)
{"geoapifyKey":"","groupRadius":100,"returnToDepot":true,"places":["..."]}
```

`Preview(text)` парсит вставленный текст без геокодинга; `Sort` геокодирует (Geoapify/Photon/Nominatim, кэш `route-sort.db`), группирует, строит порядок TSP/OSRM; `PlanRun` — рейс с началом/концом/загрузкой и остатком; `ReorderRun` — пересчёт времени/дистанции для вручную изменённого порядка; `Suggest/SuggestFast` — подсказки адресов (Geoapify autocomplete + Photon). Прогресс — событие `sort-progress` `{stage, done, total, message}`.

### 4.5 Точные SQL-вызовы клиента (через `pgCallLocked`)

```sql
SELECT api.auth_login($1, $2)
SELECT api.auth_logout($1)
SELECT api.auth_create_user($1, $2::jsonb)
SELECT api.auth_update_user($1, $2, $3::jsonb)
SELECT api.auth_reset_access($1, $2)
SELECT api.sync_push($1, $2::jsonb)
SELECT api.sync_pull($1, $2, $3, $4)
SELECT api.sync_snapshot_put($1, $2, $3::jsonb)
SELECT api.sync_calls($1, $2::jsonb)
SELECT api.calls_since($1, $2)
```

Первый аргумент — токен (кроме `auth_login`); `auth_login`/`auth_logout` параметров токена не имеют. Все ответы — `jsonb`; клиент передаёт JSON-массивы/объекты как текстовый параметр с приведением `::jsonb`.

### 4.6 Обновления (Windows Wails-методы)

Доступны только в Windows-сборке (`update.go //go:build windows`), на Android их нет — `service.ts` выбирает нативные методы `WaterNative.checkUpdate` / `downloadAndInstallUpdate`:

| Метод                             | Параметр    | Возврат                                                                                                                                                                                                                                                                          |
| --------------------------------- | ----------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `CheckUpdate()`                   | —           | `{"available":false,"status":"error","error":"..."}` / `{"available":false,"status":"up_to_date","currentVersionName":"0.2.81"}` / `{"available":true,"status":"available","versionName":"...","notes":"...","info":{"versionName","notes","assetName","assetUrl","sizeBytes"}}` |
| `DownloadInstallUpdate(infoJSON)` | JSON `info` | `{"ok":false,"error":"..."}` или `{"ok":true,"status":"install_started","path":"..."}`                                                                                                                                                                                           |
| `StartUpdateDownload(infoJSON)`   | JSON `info` | прогресс-объект (ниже) или `{"ok":false,"error":"..."}`                                                                                                                                                                                                                          |
| `UpdateProgress()`                | —           | `{"ok":true,"status":"idle\|downloading\|done\|error","version":"","path":"","downloaded":0,"total":0,"percent":0,"error":"","ready":false}`                                                                                                                                     |
| `InstallDownloadedUpdate()`       | —           | `{"ok":false,"error":"..."}` или `{"ok":true,"status":"install_started","version":"...","path":"..."}`                                                                                                                                                                           |

Подробности — раздел 9.

**Android `WaterNative` методы, используемые фронтендом (не Go Service):** `checkUpdate`, `downloadAndInstallUpdate`, `openInstallPermission`, `canInstall`, `requestNativePermissions`, `getNativePermissions`, `refreshWidgets`, `getWidgetSummary`, `getOrderSummary`, `syncCalls`, `listCalls`, `markCallProcessed`, `deleteCall`, `setTheme`, `dial`, `showNotification`, `showOrderNotification`, `showSummaryNotification`. Все принимают JSON-строку и возвращают JSON-строку.

**Экспорт данных:** отдельного Go-метода экспорта (CSV/Excel/печать) нет; отчёты и «история» считаются/готовятся на фронтенде. Есть только `History/RefreshHistory`, `AuditLog`, `RoutePlan`.

---

## 5. Модель мутаций

### 5.1 Постановка в очередь (`enqueueMutationLocked`)

1. Берётся `state = currentStateLocked()` (снимок + calls + overlay текущего outbox), `me = state.me`, `now = nowMS()`.
2. В зависимости от `entity` выполняется нормализация/патч (см. таблицу ниже), затем `json.Marshal(patch)`.
3. `opID = newLocalID("op")` = `"op-" + hex(8 случайных байт)` (16 hex). `INSERT INTO outbox_ops(op_id, entity, entity_id, data, hlc, created_at) VALUES (opID, entity, entityID, patchJSON, now, now)`.
4. `s.lastErr = ""`. Оптимистичное состояние нигде не сохраняется — оно вычисляется на чтении (`currentStateLocked`).
5. `patch` отбрасывает ключи `history` и `_log`; `buildPatch(data, existing)` включает поле, только если в существующей сущности его нет или `jsonEqual(old,new)` ложно (сравнение по `json.Marshal`); затем всегда добавляет `id` (если есть в data) и `forceKeys`.

| entity             | `entity_id` (локально) | Нормализация и патч                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| ------------------ | ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `order`            | `id`                   | `id` обязателен (`"нет id заказа"`); если `me` — курьер и **не** dispatcher/admin: существующий заказ должен иметь `courierId == me.id`, иначе `"нет прав на этот заказ"` (создавать заказы курьеру нельзя). `normalizeOrderInput`: убрать `history`,`_log`; `updatedAt` по умолчанию `now`; `status` пусто → `"new"`; `payment` пусто → `"cash"`; `kind` пусто → `"water"`; `deliveryDate` → `normalizeDeliveryDate` (пусто → сегодня MSK; невалидная дата остаётся как есть); `courierId` пустой → берётся из existing, иначе `""`; `status=="assigned" && courierId==""` → ошибка `"не указан курьер"`; для `sent/delivered/viewed` при нулевых метках ставит `sentAt/deliveredAt/viewedAt=now`; если заказ новый — `createdAt=now` (если 0), `createdBy=me.id` (если пуст). Патч по existing. |
| `address`          | `id`                   | убрать `history`; пустой id → `newLocalID("a")`; `updatedAt=now` если 0; если ключи `phones`/`aliases` присутствуют — массивы `textOf`; патч по existing.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `address_merge`    | `fromId + "->" + toId` | `fromId`,`toId` непустые и разные (`"нужны два разных адреса"`); `updatedAt=now` если 0; патч = весь объект `data` (включая возможные лишние ключи).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `district`, `pump` | `id`                   | префикс `d`/`p`; пустой id → `newLocalID`; `name` trim (если ключ есть); `updatedAt=now` если 0; если `name` после trim пуст и сущности ещё нет в состоянии → `"пустое название"` (для существующей локально пропускает — сервер потом отклонит, если ключ `name` присутствует); патч по existing.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `setting`          | `key`                  | `key` trim обязателен (`"пустой ключ"`); `deposit`/`pump_price` только при наличии роли `admin` (`"только администратор"`); `value = textOf(data.value)`; патч `{key,value}` (allowlist локально не проверяется — отклонит сервер).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `expense`          | `id`                   | пустой id → `newLocalID("e")`; `userId` пуст → из existing, иначе `me.id`; новый: `date=businessToday(state)` если пуст, `createdAt=now` если 0; `updatedAt=now` если 0; патч по existing с `forceKeys "userId"` (userId всегда в патче).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `deduction`        | `id`                   | пустой id → `newLocalID("ded")`; `userId` пуст → из existing (для нового **не** подставляется, но в патче будет `""` из-за forceKeys); новый: `date=businessToday` если пуст, `createdAt=now` если 0; `updatedAt=now` если 0; патч по existing, `forceKeys "userId"`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `shift`            | `userId+"              | "+date`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | `userId` пуст → `me.id`; `date` пуст → `businessToday(state)`; `updatedAt=now` если 0; поиск по `(userId,date)`; патч по existing, `forceKeys "userId","date"`. |
| иное               | —                      | `"неизвестная сущность: <entity>"`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |

`businessToday(state)` = `time.Now().In(FixedZone("MSK", +3h)).Format("2006-01-02")` (фиксированный UTC+3, без перехода на летнее время; параметр `state` не используется). `normalizeDeliveryDate(date,state)`: trim; пусто → сегодня MSK; `time.Parse("2006-01-02")`; ошибка → вернуть строку без изменений; holidays = `settings.holidays` (JSON-строка/массив `YYYY-MM-DD`, trim); цикл до 366 дней: пока `d.Weekday()==Sunday` или дата в holidays — `d.AddDate(0,0,1)`. Суббота — рабочий день.

**`uid` во фронтенде:** новый id генерируется на клиенте (обычно `o-...`, `a-...`, `d-...`, `e-...`, `ded-...`, `u-...`); Go для клиентских сущностей использует `newLocalID(prefix)` = `prefix + "-" + hex(8 байт)` (16 hex). Legacy-сервер `app.new_id` — 12 hex.

### 5.2 LWW и порядок применения

- Отдельных timestamp-сравнений в новой модели нет: **last-write-wins по полям в порядке `seq` сервера**. Каждая операция — патч; при применении к состоянию поля перезаписываются значениями из `data`; более поздний `seq` перетирает более ранние поля.
- На устройстве оптимистичное состояние = `snapshot` (последний применённый журнал) + все pending `outbox_ops` в порядке `local_id`. После того как свои операции вернулись в журнале и применились по `seq`, они перестают быть pending; порядок между своими и чужими операциями определяется серверным `seq` (сначала push получает seq, затем pull применяет).
- При конфликте двух устройств по одному полю победит операция с большим `seq` (кто позже прошёл `sync_push`), а не с большим `updatedAt`/`hlc`. `hlc` и `at` пишутся в журнал, но в новой модели не участвуют в разрешении конфликтов; `at` используется только для `history[].at` и аудита.
- При замене снимка (`api.sync_pull` вернул `snapshot`) локальное состояние целиком меняется на снимок (с фильтрацией для курьера); pending-операции остаются в очереди и накладываются поверх при отдаче State.

### 5.3 Применение операции (`applyOpToState`)

Вход: `op{Seq, OpID, Entity, Data, AuthorID, AuthorName, At, HLC}` + `db` (для аудита). Если `Data` пуст/не объект → ошибка `"некорректные данные операции"`; неизвестная сущность → `"неизвестная сущность: <entity>"`.

**`order`** (`applyOrderPatch`):

- `id` обязателен, иначе операция игнорируется (но аудит с `entity_id=""` пишется).
- Находит заказ или создаёт `{"id":id}`; копирует все ключи `data`, кроме `history`,`_log`.
- `changed` = все скопированные ключи, кроме `id` и `updatedAt` (значения из патча, даже если фактически равны старому — в патче уже только изменённые).
- `now = op.At` (если 0 → `nowMS()`).
- Дефолты после патча: `status` пуст → `new`; `payment` пуст → `cash`; `kind` пуст → `water`; `deliveryDate` пуст → `businessToday(state)`, иначе `normalizeDeliveryDate`.
- Если `status=="sent"` и `sentAt==0` → `now`; `delivered` и `deliveredAt==0` → `now`; `viewed` и `viewedAt==0` → `now`.
- Если заказ создан этой операцией: `createdAt==0` → `now`; `createdBy==""` → `op.AuthorID`.
- `appendOrderHistory(order, op, changed)`: если `changed` непуст, добавляет `{at: op.At || nowMS, authorId: op.AuthorID, authorName: op.AuthorName, seq: op.Seq, changes: changed}`; хранит **последние 50** записей (старые обрезаются). `id` и `updatedAt` в `changes` не попадают.
- Добавляет/заменяет заказ в `state.orders`.
- **Курьерская чистка:** если `me` есть, `me` не dispatcher/admin и имеет роль `courier`, и `order.courierId != me.id` → заказ удаляется из локального `state.orders` (если пришёл новый чужой — не добавляется).

**`address`** (`applyAddressPatch`):

- `id` trim; пуст → игнор. Найти/создать `{"id":id}`, скопировать все поля `data`.
- Если есть ключ `canonical` — `trim(textOf)`. Если `phones`/`aliases` не массив/отсутствуют — `[]`; если `defaults` не объект/отсутствует — `{}`.
- Добавить/заменить.

**`address_merge`** (`applyAddressMerge`): см. 5.4.

**`district` / `pump`** (`applySimpleEntityPatch`): `id` trim, пуст → игнор; clone/new; копировать data; `name` trim (если ключ есть); `updatedAt=nowMS` если 0.

**`expense` / `deduction`**: `id` trim, пуст → игнор; clone/new; копировать data; `date` пуст → `businessToday(state)`; `createdAt` 0 → `nowMS`; `updatedAt` 0 → `nowMS`.

**`shift`**: `userId` и `date` (textOf, без trim? `textOf(data["userId"])`, `date`) — оба обязательны, иначе игнор (entityID `""`); поиск по паре; clone/new `{userId,date}`; копировать data; `updatedAt` 0 → `nowMS`; entityID = `userId+"|"+date`.

**`setting`**: `key=trim(textOf(data.key))`, пуст → игнор; `state.settings[key] = textOf(data.value)`; entityID=key.

### 5.4 Слияние адресов (`address_merge`)

Локальное применение (`applyAddressMerge`):

- Нужны непустые разные `fromId`,`toId`; оба адреса должны существовать и быть не `deleted`, иначе **тихий выход** (операция считается применённой, аудит пишется).
- `canonicalNorm = normAddrText(to.canonical)` (`normAddrText`: lower, `ё→е` (сначала lower, затем replace `ё`/`Ё`), trim, схлопывание пробелов).
- Алиасы результата: из `to.aliases`, затем `from.canonical`, затем `from.aliases`; каждый trim; нормализуется; пустые, равные `canonicalNorm` и дубли по нормализованной форме пропускаются; сохраняется первое написание.
- Телефоны: `to.phones`, затем `from.phones`; trim; пустые и точные дубли пропускаются (без нормализации).
- `districtId` цели: если пуст и у `from` непуст — переносится.
- `pricePerBottle`: если у цели `null` и у `from` не `null` — переносится.
- `isOrg`: если у цели false и у `from` true → true.
- `now = intOf(data.updatedAt)`; если 0 → `op.At`; если 0 → `nowMS()`.
- Все заказы с `addressId == fromId` (включая delivered/deleted — без фильтра): клон; `addressId=toId`; `addressText=to.canonical`; если `district` пуст → `district = to.districtId` (**id района, не имя!**); `updatedAt=now`; в `history` добавляется запись `{at: op.At||now, authorId, authorName, seq, changes: {"addressId":toId,"addressText":to.canonical}}` (про `district` в changes не пишется).
- Цель: `phones`, `aliases`, `updatedAt=now`, заменяется. Источник: клон + `deleted=true`, `updatedAt=now`, заменяется. Остальные поля источника не меняются.
- Результат: заказы перенесены, старый адрес помечен удалённым, история заказов дополнена.

Сервер (`sync_push`) для `address_merge` только проверяет права/`fromId != toId`, пишет операцию в журнал и обновляет `sync.order_index.address_id` у заказов со старым адресом; сами адреса и заказы на сервере не хранятся.

### 5.5 Мягкое удаление

- Везде используется поле `deleted: true` в патче; физического удаления сущностей нет (кроме `call_drafts` и токенов).
- UI фильтрует `!deleted` (списки адресов/районов/заказов/трат/вычетов, история).
- Слияние адресов ставит `deleted=true` старому адресу.
- Пользователи: `sync.users.deleted` (SQL boolean), список `auth_users`/`sync_pull` исключает удалённых; `auth_update_user` может только выставить deleted (OR target.deleted), `auth_create_user` не переиспользует id удалённого.

### 5.6 Сотрудники (вне outbox)

`mutateUserLocked(entity, data)`:

- нет токена → `lastErr="нет доступа"`, выход.
- `user_create` → `SELECT api.auth_create_user($1,$2::jsonb)`.
- `user`: id пуст → `lastErr="не указан сотрудник"`; если `resetSession == true` → `SELECT api.auth_reset_access($1,$2)` (проверка `ok`, `lastErr = res.Error`, без обновления снимка); иначе `SELECT api.auth_update_user($1,$2,$3::jsonb)`.
- Ошибка `pgCall`/`ok=false` → `lastErr = pgErr.Message` / `res.Error` / `"не удалось сохранить сотрудника"`.
- Успех: `lastErr=""`; если в ответе есть `user` и `s.snapshot` непуст — пользователь встраивается в `state.users`: при `deleted` — merge в существующего (если он есть), при новом — append, иначе замена по id; если `me.id == user.id` — `state.me = user`. Снимок и `kv.snapshot` сохраняются. Синк при этом не вызывается (локальный снимок обновлён ответом).

### 5.7 Аудит (`local_audit`)

Пишется в `applyOpToState`, если `db != nil` (т.е. для операций из `api.sync_pull`, включая собственные, вернувшиеся из журнала; **не** для bootstrap-снимка и не для оптимистичного overlay). Одна строка на каждую успешно применённую операцию, даже если патч ничего не изменил (например, merge с несуществующим адресом).

`entity_id`, `action`, `details`:

- `order`: `data.id`; `create` если заказа не было, `delete` если `deleted==true`, иначе `update`; `details = data.status` (или `""`).
- `address`: `data.id`; `create`/`delete`(если `deleted`)/`update`; `details=""`.
- `address_merge`: `fromId+"->"+toId`; `merge`; `details=""`.
- `district`, `pump`: `id`; `update`.
- `expense`, `deduction`, `shift`, `setting`: `action="save"`; entityID по сущности.
- `seq`, `at`, `authorId`, `authorName` — из операции.

`AuditLog()` возвращает последние 300 строк (`ORDER BY id DESC`), поля `{at,userName,entity,entityId,action,details}`. `local_audit` очищается при смене токена/выходе. Изменения сотрудников через `auth_*` в `local_audit` не попадают.

### 5.8 Права: клиент vs сервер

| Действие                                       | Клиент (Go enqueue + UI)                                                                                                                                                                        | Сервер (`sync_push` / `auth_*`)                                                                                                                     |
| ---------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `order`                                        | UI: только dispatcher/admin; курьер — свой заказ; Go: курьер (без dispatcher) может патчить только существующий свой заказ; поля не ограничиваются; `assigned` без курьера отклоняется локально | dispatcher/admin — любой; иначе `order_index.courier_id = u.id`; поля не ограничиваются; `assigned` без курьера **не проверяется**                  |
| `address`, `address_merge`, `district`, `pump` | UI скрывает; Go не проверяет роль                                                                                                                                                               | только dispatcher/admin                                                                                                                             |
| `setting`                                      | `deposit`/`pump_price` — только admin (локально); allowlist не проверяется                                                                                                                      | только dispatcher/admin; `deposit`/`pump_price` — admin; allowlist 18 ключей                                                                        |
| `expense`                                      | UI: диспетчер/админ или свой курьер; Go подставляет `userId=me.id`                                                                                                                              | dispatcher/admin любой; иначе `data.userId == u.id`                                                                                                 |
| `deduction`                                    | UI только dispatcher/admin; Go без проверки                                                                                                                                                     | только dispatcher/admin                                                                                                                             |
| `shift`                                        | Go подставляет `userId=me.id`; UI вызовов нет                                                                                                                                                   | нужны `userId`,`date`; dispatcher/admin любой, иначе `userId==u.id`                                                                                 |
| `user_create`                                  | Go не проверяет роль                                                                                                                                                                            | только admin; роли из 4 допустимых; пароль ≥4; логин уникален                                                                                       |
| `user`                                         | Go не проверяет роль                                                                                                                                                                            | dispatcher: только `ratePerBottle` (ключи `id,ratePerBottle,updatedAt`); admin: остальное; `u-admin`/себя ограничения; `resetSession` чистит токены |
| `auth_reset_access`                            | Go не проверяет                                                                                                                                                                                 | только admin; не для `u-admin`                                                                                                                      |
| `user_create`/`user` в `sync_push`             | не отправляются                                                                                                                                                                                 | `"неизвестная сущность"`                                                                                                                            |
| `sync_snapshot_put`                            | только не-Android admin/dispatcher                                                                                                                                                              | dispatcher/admin                                                                                                                                    |
| `sync_calls`                                   | любой с токеном                                                                                                                                                                                 | любой аутентифицированный                                                                                                                           |
| `calls_since`                                  | вызывает `syncSharedCallsLocked` для любого                                                                                                                                                     | не-dispatcher получает `[]`                                                                                                                         |
| `snapshot` bootstrap                           | —                                                                                                                                                                                               | курьеру фильтруется `filter_snapshot`                                                                                                               |
| `auth_login`                                   | —                                                                                                                                                                                               | логин/пароль, `approved`, не deleted; токен новый                                                                                                   |

---

## 6. Бизнес-правила (Go + UI)

> Часть правил живёт только во фронтенде (`App.vue` — десктоп, `MobileApp.vue` — Android). Для Rust-порта их нужно перенести в UI или в ядро осознанно; в Go-бэкенде они не валидируются (кроме отмеченного).

### 6.1 Цены, тарифы, залог, помпы, обмен

Значения по умолчанию (миграция `0001`):

```json
tariffs = [
  {"min":1,"max":1,"price":300},
  {"min":2,"max":2,"price":275},
  {"min":3,"max":0,"price":250}
]
deposit = "600", pump_price = "400", city = "", service_min = "10",
group_radius = "100", default_rate = "0"
```

- `tariffPerBottle(qty)` (App.vue): `qty<=0 → null`; `mx = t.max ? t.max : 1e9`; первое `qty >= t.min && qty <= mx` → `Number(t.price)`; иначе `null`.
  - Mobile: `max = Number(t.max)||0`; `qty >= min && (max===0 || qty <= max)` → `Number(price)||0`; иначе `0`.
- `depositAmount()` = `Number(settings.deposit || 600)` (пусто → 600; `"0"` — truthy → 0). `pumpAmount()` = `Number(settings.pump_price || 0)`.
- `recalcPrice` (App) / `recalcForm` (Mobile):

```text
b = max(0, round(bottles)); pq = max(0, round(pumpQty)); db = max(0, round(depositBottles))
deposit = db * depositAmount()
pumpSum = pumpAmount() * pq
if kind == "exchange": priceTotal = pumpSum; return
pb = pricePerBottle (если не null и не "") ? Number(pricePerBottle) : tariffPerBottle(b)
priceTotal = (pb != null ? pb * b : Number(priceTotal) || 0) + pumpSum
```

- **Обмен (`kind="exchange"`):** вода не тарифицируется, `priceTotal = pumpSum` (только помпы); в форме цена за бутыль не заполняется/не используется.
- **Индивидуальная цена адреса** приоритетнее тарифа: при выборе адреса/прошлого заказа `knownDefaultsForAddress` берёт `address.defaults.pricePerBottle → последний заказ → address.pricePerBottle`; приоритет пользовательского ввода выше. `order.pricePerBottle` может быть `null` (тогда тариф) или число (тогда `pricePerBottle * bottles`).
- **Залог:** `order.deposit = depositBottles * settings.deposit` (пересчитывается при `depositBottles`/настройке; в Mobile при открытии редактирования, если `depositBottles==0 && deposit>0`, вычисляется `round(deposit / (settings.deposit||600))`).
- **Помпы:** `pumpId` (справочник) в расчёте не участвует, только `pumpQty * settings.pump_price`; `pumpId` есть в desktop-форме, в Mobile-форме поля `pumpId` нет.
- **Новый заказ:** `kind="water"`, `bottles=1`, `priceTotal = tariffPerBottle(1) || 300`, `pricePerBottle=null`, `deposit=0`, `depositBottles=0`, `payment="cash"`, `status="new"`.
- **Сохранение заказа (App):** `deliveryDate=workdayDate(...)`, `bottles=Number||0`, `priceTotal=Number||0`, `depositBottles=max(0,round)`, `deposit=db*depositAmount()`, `pumpId=""`, `pumpQty=max(0,round)`, `pricePerBottle: ""/null → null, иначе Number`. Mobile дополнительно ставит `sendPhone`, а `status`: новый → `courierId ? "assigned" : "new"`, существующий → `status || "new"` и при `courierId && status=="new"` → `"assigned"`.
- **`defaults` адреса:** при сохранении заказа (в одной `MutateBatch` с заказом) в `address.defaults` пишется снимок параметров заказа (телефон, цена за бутыль, оплата/детали, бутыли, помпы, залог, примечание, район, организация, курьер). При редактировании карточки адреса `defaults` сохраняются (`apply_address`/`applyAddressPatch`).
- **Настройки (App `saveSettings`):** `tariffs` сохраняется как JSON-строка из 3 тарифов (1, 2, 3+); `deposit` и `pump_price` — **только admin** и только при изменении (через `ensureAdminUnlocked`), остальные (`city, service_min, group_radius, geoapify_key`) — dispatcher/admin.
- Go `call_orders.go: tariffOrderPrice` (для авто-черновика): парсит `settings.tariffs` как массив `{min,max,price}`; первое подходящее `bottles >= min && (max==0 || bottles <= max)` → `int64(price)*bottles`; если тарифы не распарсились/нет совпадения — fallback `1→300, 2→550, иначе 250*bottles`; `bottles<=0 → 0`.

### 6.2 Касса, зарплата, отчёты

**Desktop (`cashCalc`):**

- Заказы: `courierId == выбранный курьер && status == "delivered" && deliveryDate == cashDate` (удалённые не фильтруются явно в этом computed; `allOrders` может включать? UI-списки обычно фильтруют `!deleted`, но формула ниже — по `cashOrders`).
- `bottles += Number(o.bottles)||0` (без исключения `kind`).
- `payment=="cash"`: `revenue += total`, `depositCash += dep`; `cashless`: `cashless += total`; `terminal`: `terminal += total`; `mixed` не обрабатывается.
- `expenses`: не deleted, `userId == курьер`, `date == cashDate` → `expenseSum`; `deductions` аналогично → `deductionSum`.
- `rate = courier.ratePerBottle || 0`.

```text
salary   = bottles * rate - deductionSum
cash     = revenue + depositCash - expenseSum
handover = cash - salary            // «К сдаче (касса − зарплата)»
```

**Отчёт (`report`):**

- Заказы `delivered` за диапазон дат (день / неделя = 6 дней назад..база / месяц): `revenue += priceTotal`, `deposits += deposit`, `cash/cashless/terminal += sum` по `payment`; `orders`, `bottles`; разбивка по районам (пустой → «Без района») и курьерам.
- `expenseSum` — все не deleted траты за диапазон (без фильтра по курьеру); `salary = Σ по курьерам (bottles*ratePerBottle)` (без вычетов); `profit = revenue - expenseSum - salary`.

**Mobile (`courierCash`):**

- Фильтр: `courierId == me.id && status=="delivered" && deliveryDate == selectedDate`.
- `if (o.kind !== "pump") bottles += bottles` (исключается устаревший `kind="pump"`, а не `exchange`).
- `cash` = `Σ(priceTotal + deposit)` по `payment=="cash"`; `cashless`/`terminal` = `Σ priceTotal`.
- `expenses`/`deductions` — не deleted, `userId == me.id`, `date == selectedDate`.
- `rate = me.ratePerBottle||0`; `salary = rate * bottles`; `cash = cash - expenses`; `toHandOver = cash - expenses - salary`.
- **Отличия от desktop:** вычеты (`deductions`) считаются, но **не вычитаются** из зарплаты и «К сдаче»; исключается `kind==="pump"`; нет интерфейса вычетов/ставки.

**Смена (`shift`):** API/БД поддерживают `shifts{userId,date,loadedAt,finishedAt,updatedAt}` и мутацию `shift`, но в текущих `App.vue`/`MobileApp.vue` **нет** вызовов `shift`, полей `loadedAt/finishedAt`, кнопок «Загрузился/Закончил» (расхождение с `idea.md`/`tech-task.md`). Вкладка «Касса и смена» на Mobile есть, смены — нет.

### 6.3 Рабочие дни и праздники

- `holidays` — `settings.holidays`: JSON-массив `YYYY-MM-DD`; UI чистит формат, уникализирует, сортирует.
- Нерабочие: **воскресенье** (`getDay()===0` / `Weekday()==Sunday`) и даты из `holidays`. Суббота — рабочая.
- `workdayDate(s)` / `workday(iso)`: до 366 дней вперёд, пока дата нерабочая; пустая строка → сегодня; невалидный формат в App возвращает исходную строку.
- Go `normalizeDeliveryDate` вызывается при постановке `order` в очередь, при применении `order`-операции (в т.ч. чужой), при создании авто-черновика (дата звонка) и при `SendCallDraft` (если дата пуста или `< today` по строковому сравнению — ставится ближайший рабочий от сегодня). `order.updatedAt` при этом не нормализуется.
- App: `todayDate = workdayDate(todayStr())`; полоса дат `dateTabs` = сегодня+0..10 дней, исключая воскресенья/праздники, плюс `workday(activeDate)`, сортировка. `normalizeOrderDate`/`saveOrder` при выборе нерабочего дня переносят и показывают тост «Нерабочий день: ...».
- `addHolidayDate`: отказ для воскресенья и дубля; после сохранения `holidays` **переносит активные** (`status !== delivered && !== cancelled`) заказы этого дня на `workdayDate(d)` через `moveOrdersToDate`. `removeHoliday` просто убирает дату; watchers правят выбранные даты.
- Mobile `quickDeliveryOptions`: для i=0..2 (`сегодня, завтра, послезавтра`): `nominal = today+i`, `date = workday(nominal)`; если `date <= prev`, `date = workday(prev+1)`; подпись — «Сегодня/Завтра/Послезавтра», а если дата сдвинута — день недели (`Воскресенье…Суббота`). Даты строго возрастают, без дублей.
- На Android `WorkSchedule` (Kotlin) для **сохранения пропущенных звонков**: будни 08:00–17:00 локального времени устройства (пн–пт, кроме сб/вс); не связано с `settings.holidays`.

### 6.4 Статусы заказа, переходы, метки времени

Статусы: `new`, `assigned`, `sent`, `received`, `viewed`, `delivered`, `cancelled` + `deleted:true`.

Подписи: App: `new «не отправлен», assigned «назначен», sent «отправлен», received «получен», viewed «просмотрен», delivered «доставлен», cancelled «отменён»`; Mobile: `new «Новый»`, `received «принял»`, `viewed «просмотрен»`, прочие sent-подобные — «у курьера».

Переходы (UI):

| Действие                                                      | Где             | Изменения                                                                                                                                                                                                                                                                  |
| ------------------------------------------------------------- | --------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Создание (App)                                                | `saveOrder`     | `status:"new"`                                                                                                                                                                                                                                                             |
| Создание (Mobile)                                             | `saveOrderForm` | `status = courierId ? "assigned" : "new"`; если `courierId && new` → `assigned`                                                                                                                                                                                            |
| Назначение курьеру (`moveOrdersTo`, `insertOrdersIntoColumn`) | App             | `courierId`; `status: new→assigned`, иначе статус не меняется (`delivered` остаётся); `routeSeq = maxSeq+i+1` (или 1..N); перенос в «Адреса»: `courierId:""`, `delivered` остаётся, иначе → `new`, `routeSeq=0`; скрытый курьер (`permissions.kanban===false`) блокируется |
| Назначение (Mobile `assignOrder`)                             | Mobile          | `courierId`, `routeSeq = max(routeSeq по курьеру+дате)+1`, `new→assigned`; при `courierId=""` («В новые») статус **не меняется** (расхождение с desktop)                                                                                                                   |
| Отправка курьеру (`sendColumn`)                               | App             | все `assigned` столбца → `sent`, `sentAt=base+i`, `updatedAt=base+i` (batch)                                                                                                                                                                                               |
| Отправка (`sendOrders`, `ctxSend`)                            | App             | только `courierId && status=="assigned"` → `sent`; **`sentAt` не ставится** (расхождение с `sendColumn`/Mobile)                                                                                                                                                            |
| Отправка (Mobile `sendOrder`)                                 | Mobile          | требует `courierId`; берёт **все** `assigned` того же курьера и даты, сортирует по `routeSeq` → `sent`, `sentAt=now+i`                                                                                                                                                     |
| «Принял» (`courierReceived`)                                  | Mobile          | `status:"received"`, `receivedAt=now`, `viewedAt=now` (кнопка при `sent`/`viewed`)                                                                                                                                                                                         |
| «Доставлено» (`courierDelivered`)                             | Mobile          | `status:"delivered"`, `deliveredAt=now`, `receivedAt = old.receivedAt                                                                                                                                                                                                      |     | now`, `viewedAt = old.viewedAt |     | now`(при`courierId===me.id`) |
| «Доставлено» (`markDelivered*`)                               | App             | `status:"delivered"`, `deliveredAt=Date.now()` (в batch `base+i`)                                                                                                                                                                                                          |
| «Вернуть в неотвезённые»                                      | App/Mobile      | `status = courierId ? "sent" : "new"`, `deliveredAt:0`                                                                                                                                                                                                                     |
| Отмена                                                        | App/Mobile      | `status:"cancelled"`                                                                                                                                                                                                                                                       |
| Удаление                                                      | App/Mobile      | `deleted:true` (на Mobile «Не клиент» дополнительно `setting.non_clients` и удаление прочих авто-черновиков того же номера)                                                                                                                                                |
| Ручная правка на месте (Mobile `saveActiveOrderEdits`)        | Mobile          | только `payment, paymentDetails, note`                                                                                                                                                                                                                                     |

- Явного перехода в `status:"viewed"` в UI нет; статус только читается. `viewedAt` ставится вместе с `received`/`delivered`. `updateOrder` (Mobile) при смене статуса выставляет недостающие `sentAt/receivedAt/viewedAt/deliveredAt`.
- Go `normalizeOrderInput` (локально) и `applyOrderPatch` (при журнале) дополнительно проставляют `sentAt` при `sent`, `deliveredAt` при `delivered`, `viewedAt` при `viewed`, если они 0; `receivedAt` Go не проставляет. Это касается и операций, где UI не передал метку (например, `sendOrders` без `sentAt` — Go подставит `sentAt=now` при постановке `normalizeOrderInput`? Да: `status=="sent"` и `sentAt==0` → `out["sentAt"]=now` в `normalizeOrderInput`, т.е. desktop `sendOrders` всё же получит `sentAt` через Go-нормализацию; но в `patch` попадёт и он).
- Курьер видит только свои заказы после `sent/received/viewed/delivered`; `assigned`/`new` в его выборку Mobile (`courierOrders`) не входят. После применения операции с переназначением чужого заказа заказ удаляется из состояния курьера (Go).

### 6.5 Роли, права, лимит партии, помощник

- Роли: `admin`, `dispatcher`, `courier`, `helper` (можно несколько). `isDispatcher = admin || dispatcher`.
- **Desktop UI** рассчитан на admin/dispatcher (курьерские/помощнические экраны — в Mobile).
- **Mobile вкладки:** dispatcher/admin — «Звонки» (черновики), «Заказы»; курьер — «Доставки», «Касса»; helper — «Помощник»; всегда «Ещё»; совместитель видит все.
- **`permissions.show_phone`**: у курьера без права (`show_phone === false` и не dispatcher) в Mobile скрыты телефон, последний звонок, кнопки «Позвонить»; у admin/dispatcher телефон доступен всегда. При создании сотрудника permissions по умолчанию `{"show_phone":true}`; UI всегда пишет `show_phone: !!showPhone`.
- **`permissions.kanban`**: только для роли `courier`; `false` скрывает столбик курьера в канбане desktop и запрещает назначать/переносить на него (`saveStaff`/`saveStaffForm` сохраняют `kanban: showKanban !== false`; у не-курьера ключ не пишется).
- **Помощник (`helper`)**: привязка `courierId` к approved-курьеру; Mobile `helperOrders` = заказы этого курьера на `selectedDate` со статусами `sent|received|viewed|delivered`, сортировка `routeSeq||999`; галочки «выполнено» хранятся **только в localStorage** `wd-helper-${me.id}-${selectedDate}`; «доставлено» не меняет; зарплата помощника не считается (только поле ratePerBottle в форме). При отсутствии привязки — «Курьер не привязан».
- **Лимит показа `send_batch_size`**: JSON-карта `{courierId: N}` в строковой настройке; парсинг: только `N > 0`, `Math.round`; отсутствие/0 — без лимита. `courierBatchLimit(id) = map[id] || 0`. Изменение: `mutate("setting",{key:"send_batch_size", value: JSON.stringify(next)})` (если карта пуста — `""`).
  - Mobile `courierOrders`: все `sent`-заказы загружены; при `size>0` показывается `visible=min(len,size)`, затем пока `activeLeft` (число `sent/received/viewed` среди первых `visible`) `<= 1` — `visible=min(len, visible+size)`, показ `slice(0,visible)`, затем недоставленные выше доставленных. Desktop аналогично применяет лимит при отображении столбца курьера (без Go-фильтрации).
- **Сброс доступа**: `resetSession:true` → `api.auth_reset_access`; для `u-admin` запрещён; удалить себя/`u-admin` нельзя.

---

## 7. Звонки и авто-черновики

### 7.1 `call_records.db` (Android Kotlin, `CallStore.kt`)

Файл: `File(context.filesDir, "call_records.db")` → `/data/user/0/ru.ordercontrol.waterdelivery/files/call_records.db`. Схема:

```sql
CREATE TABLE IF NOT EXISTS call_records (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  phone TEXT,                         -- нормализованный номер или NULL (скрытый)
  name TEXT,                          -- подпись контакта (может обновляться позже)
  type TEXT NOT NULL,                 -- 'answered' | 'missed'
  incoming_at INTEGER NOT NULL,       -- ms
  duration_sec INTEGER NOT NULL DEFAULT 0,
  processed INTEGER NOT NULL DEFAULT 0,
  call_log_id INTEGER,                -- id записи системного CallLog (nullable)
  created_at INTEGER NOT NULL,
  resolved_at INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_call_records_phone ON call_records(phone);
CREATE INDEX IF NOT EXISTS idx_call_records_call_log ON call_records(call_log_id);
```

Правила Kotlin (`CallStore`, `PhoneStateReceiver`, `CallLogReader`, `PhoneNormalizer`):

- Типы: `incoming` (константа), `missed`, `answered`; в БД пишутся `answered`/`missed`.
- `PhoneNormalizer.normalize(raw)`: trim; пусто/`-1`,`-2`,`-3`,`0`/маркеры `private,unknown,restricted,скрыт,неизвест,аноним` → `null`; digits, `removePrefix("00")`; если digits <10 — как есть; 10 цифр → `+7XXXXXXXXXX`; 11 цифр, первая `8`/`7` → `+7` + остальные 10; иначе `+<digits>`.
- Сохраняются только `CallLog` типов `INCOMING`/`MISSED`; отклонённые/заблокированные/отменённые игнорируются.
- `registerIncoming`: пропущенный (`answered=false`) **вне рабочего времени** (будни 08:00–17:00 локально, пн–пт) не сохраняется; `answered` сохраняется всегда. `type=answered/missed`; `resolved_at = incomingAt` для answered, 0 для missed. Если `call_log_id` уже известен — пропуск. Поиск той же записи: `phone IS ? AND call_log_id IS NULL AND abs(incoming_at - new) <= 15000 мс` → обновляет её (не дублирует): `type` (answered побеждает), `duration`, `resolved_at`, `name` (если пуст), `call_log_id`. Иначе insert с `processed=0`, `created_at=now`.
- `PhoneStateReceiver`: `RINGING` → `CallSessionStore.start` (SharedPreferences `water_native_call_sessions`, сессия `subscriptionId, number, startedAt, answered`, TTL 10 мин, разделитель `\u001F`); `OFFHOOK`: если это ответ на входящий — `markAnsweredSession`; при нормализуемом номере сразу `registerIncoming(answered=true, callLogId=null, duration=null)`, а `SyncScheduler.scheduleCallOrder` (one-time WorkManager без сетевого ограничения, unique name `water_sync_call_order`, REPLACE) ставится в любом случае при ответе на входящий (даже если номер скрыт/не нормализовался); если исходящий — `markOutgoing`. `IDLE`: `clearOutgoing`; для входящей сессии — пауза 2500 мс, `finalizeSession` (уточняет `call_log_id`, тип, длительность по системному журналу; если журнал доступен и это не INCOMING/MISSED — не сохраняет; если номер скрыт — по `callLogId` или без номера) и `catchUp(1)`; для исходящего — пауза 2500 мс, `resolveCallbacks(24)`; затем `scheduleCallOrder` (для входящего — всегда, для исходящего — только если `resolved>0`).
- `finalizeSession`: при наличии разрешения на журнал ищет ближайшую запись в окне `startedAt ± (5с слева / 60с справа)`, минимальная по |date-startedAt|; если тип не INCOMING/MISSED → не сохраняет; если не answered и нет допустимой записи журнала → не сохраняет (позже догрузит `catchUp`); answered = session.answered || entry.answered; длительность из журнала или `(now-startedAt)/1000`; при номере сессии — `registerIncoming`; при скрытом номере и наличии записи журнала — регистрирует номер из журнала; без разрешения на журнал — сохраняет с phone=null.
- `catchUp(hours)`: читает INCOMING/MISSED из CallLog за `hours` (минимум 1); пропускает записи новее `now-2мин` (их обрабатывает receiver); известные `call_log_id` пропускает; ищет ту же запись без call_log_id в окне 60с (`LINK_WINDOW_MS`) и дополняет (call_log_id, duration, type=answered если answered, resolved_at); иначе `registerIncoming`; затем `resolveCallbacks(hours)`.
- `resolveCallbacks(hours)`: исходящие (`OUTGOING_TYPE`) с `durationSec >= 10`; для каждого (по возрастанию даты) находит все `missed`, `processed=0`, `incoming_at <= outgoing.date`, с тем же нормализованным номером; переводит их в `answered`, `processed=1`, `duration_sec = max(old, outgoing.duration)`, `resolved_at = outgoing.date || now`. Возвращает число изменённых.
- `markProcessed(id)`: только если запись `type=missed AND processed=0`; ставит `processed=1`, `resolved_at=now` **всем более ранним/равным необработанным пропущенным того же номера** (`phone IS (SELECT phone ...) AND type='missed' AND processed=0 AND incoming_at <= ...`). `WaterNativeBridge.markCallProcessed` при `changed>0` ставит `SyncScheduler.scheduleCallOrder`.
- `deleteCall(id)`: только для `missed AND processed=0`; удаляет эту и все более ранние необработанные пропущенные того же номера; заказ не создаётся.
- `refreshNames`: подписывает записи с пустым `name` именами из контактов Android (в т.ч. добавленными позже).
- `list(limit 1..500)`: `ORDER BY incoming_at DESC, id DESC`; JSON `StoredCall`: `{id, phone|null, name|null, type, incomingAt, durationSec, processed, callLogId|null, resolvedAt}`.
- `CallStore.catchUp` вызывается: `NativeLifecycle.onCreate/onResume/onPermissionsResult` (7 дней), `SyncWorker.doWork` (7 дней), `PhoneStateReceiver` (1 час/24 часа), `WaterNative.syncCalls(hours)`.

**Критичное расхождение путей в текущем Go-коде:** Kotlin пишет `call_records.db` в `context.filesDir` (`/data/user/0/ru.ordercontrol.waterdelivery/files/call_records.db`), а Go (`calls.go:readLocalCalls`, `call_orders.go:readCallRecords`) открывает `filepath.Join(s.dataDir, "call_records.db")`; `s.dataDir` на Android = `/data/user/0/ru.ordercontrol.waterdelivery` (корень, без `/files`), JNI WorkManager передаёт `applicationContext.dataDir` (тоже корень). В таком виде Go не увидит файл Kotlin. Для Rust-порта нужно выбрать единый путь (вероятно `filesDir`/app data dir) или проверять оба кандидата, как это делает `SnapshotStore.findStateDb` для `client_state.db`.

### 7.2 Авто-создание черновиков (`autoOrdersFromCallsLocked`)

Условия входа: `cfg.Token != ""` и `len(s.snapshot) > 0`. Читает **все** строки `call_records` (Go `readCallRecords`: `ORDER BY id`; если колонки `resolved_at` нет — считает 0). Если строк нет — выход.

1. `maxID = calls[last].ID`.
2. Если `kv.autoCallLastID` пуст → `kv.autoCallLastID = maxID` и **выход** (первый запуск только фиксирует baseline; старая история не импортируется).
3. `lastID = kv.autoCallLastID`; `state = currentStateLocked()`; `me = state.me`.
4. Если `me` нет или это не dispatcher/admin → если `lastID < maxID`, `autoCallLastID = maxID`; выход (во время работы без роли диспетчера звонки не поднимаются).
5. `refreshDraftLabelsLocked(&state, me, calls)` (см. ниже).
6. Если `lastID >= maxID` → выход.
7. Для каждого `c` с `id > lastID` по возрастанию id:
   - если `auto_call_done` уже содержит `c.ID` → пропуск;
   - `callRecordResolved(c)`: для `missed` — `processed || resolved_at > 0`; для остальных — `trim(type) != ""`; неразрешённые пропущенные пропускаются (остаются на будущее);
   - **атомарно** `INSERT OR IGNORE INTO auto_call_done(call_id)`: если 0 строк — пропуск (защита от гонки с фоновым синком); с этого момента звонок считается обработанным даже если ниже будет `continue`;
   - `phone = trim(c.Phone)`; если пуст или `c.IncomingAt < now - 7 дней` → `continue`;
   - `callAt = c.IncomingAt` (если ≤0 → `nowMS()`); `callDay = time.UnixMilli(callAt).In(MSK).Format("2006-01-02")`;
   - `callExcludedBySettings(state, phone, callAt)` → `continue` (см. ниже);
   - `day = normalizeDeliveryDate(callDay, state)`;
   - если `callDraftExistsLocked(phone, day)` (любая строка `call_drafts` с теми же `phone` и `day`) **или** `activeOrderForPhoneDay(state, phone, day)` → `continue`. `activeOrderForPhoneDay`: не deleted, статус не `delivered`/`cancelled`, `deliveryDate == day`, `phoneMatchKey(order.phone) == phoneMatchKey(phone)`; `phoneMatchKey` — только цифры, если >10 — последние 10;
   - `data = buildCallOrderData(state, me, phone, c.Name, day, callAt, nowMS())`; при ошибке → `continue`;
   - `insertCallDraftLocked(data, c.ID)` — `INSERT OR IGNORE` в `call_drafts(id, call_id, phone, day, data, created_at, updated_at, edited=0)`; `data.createdAt = data.updatedAt = now`; при вставке `callDraftsRev++`; `state = currentStateLocked()` (чтобы следующий звонок видел черновик).

`callExcludedBySettings(state, phone, callAt)`:

- `settings.non_clients` — JSON-массив строк; сравнивается `phoneMatchKey(entry) == phoneMatchKey(phone)` (последние 10 цифр). Постоянный «не клиент».
- `settings.non_clients_once` — JSON-массив строк `"<10 цифр>:<incomingAt>"`; ищется точное совпадение `token = pk + ":" + strconv.FormatInt(callAt,10)`. Разовый пропуск конкретного звонка.

`buildCallOrderData`:

- Ищет адрес (`findAddressByPhoneOrLabel`): среди не deleted: сначала по совпадению `phoneMatchKey` любого телефона адреса, затем по нормализованной подписи контакта (`normAddrText`: lower, ё→е, trim, схлопывание пробелов) с `canonical` или любым `aliases`. Если найден — `addrID`, `canon = canonical`, `cardDistrict = имя района по districtId`.
- Ищет последний (`prev`) заказ среди не deleted, у которого совпал хотя бы один признак: `addressId == addrID`; `norm(addressText) == norm(canon)`; `norm(addressText) == norm(label)`; `phoneMatchKey(order.phone) == pk`; выбирает с максимальным `updatedAt` (или `createdAt`, если `updatedAt==0`).
- Базовый объект (все поля заказа): `id = newLocalID("o")`, `addressId=""`, `addressText=""`, `district=""`, `phone=phone`, `payment="cash"`, `paymentDetails=""`, `deliveryDate=day`, `kind="water"`, `bottles=1`, `pumpId=""`, `pumpQty=0`, `priceTotal=tariffOrderPrice(state,1)`, `pricePerBottle=null`, `isOrg=false`, `note=""`, `deposit=0`, `depositBottles=0`, `courierId=""`, `routeSeq=0`, `status="new"`, `sentAt=receivedAt=viewedAt=deliveredAt=0`, `callAuto=true`, `callAt=callAt`, `createdBy=me.id`, `createdAt=updatedAt=now`, `deleted=false`.
- Если `prev != nil`: копируются поля `addressId, addressText, district, payment, paymentDetails, kind, bottles, pumpId, pumpQty, priceTotal, pricePerBottle, isOrg, note, deposit, depositBottles` (если ключ есть в prev).
- Иначе если `addr != nil`: из `addr.defaults` (если объект) копируются `payment, paymentDetails, kind, bottles, pumpId, pumpQty, pricePerBottle, isOrg, note, depositBottles` (значения != nil); если `defaults` нет/не объект — из самой карточки `payment, bottles, pumpQty, pricePerBottle, isOrg, note, depositBottles`. **`priceTotal` и `deposit` из defaults не копируются.**
- Адрес: если `addr != nil` → `addressId=addrID`, `addressText=canon` (если пуст — `label`), `district` если пуст → `cardDistrict`; иначе если `prev != nil` — адрес/район остаются из prev; иначе если `label != ""` → `addressText=label`; иначе `addressText=phone`.
- `bottles = max(0, intOf(bottles))`; `priceTotal = tariffOrderPrice(state, bottles)` если `prev == nil` или `priceTotal == nil`; затем принудительно: `phone`, `courierId=""`, `routeSeq=0`, `status="new"`, `deleted=false`, `deliveryDate=day`, `createdBy=me.id`, `createdAt=updatedAt=now`.

`refreshDraftLabelsLocked` (вызывается на каждом синке до обработки новых):

- Для каждого черновика с `call_id > 0` и `edited == 0`: находит звонок по `call_id`; если у звонка непустой `name`, пересобирает `buildCallOrderData(state, me, c.phone, c.name, day=d.data.deliveryDate, c.incomingAt, d.createdAt)`; сохраняет `id=d.id`, `createdAt=d.createdAt`, `updatedAt=d.createdAt`, `deliveryDate=day`. Если хотя бы одно поле (кроме id/createdAt/updatedAt) отличается — сохраняет data с `edited=0` и обновляет `state`. Так «нетронутый» черновик получает адрес/данные прошлого заказа, когда номер подписали в контактах позже; отредактированный (`UpdateCallDraft` → `edited=1`) не перезаписывается. Копии (`call_id=0`) не обновляются.

### 7.3 Черновики: таблица и команды

`call_drafts`: `id` (= id будущего заказа, `o-...`), `call_id` (0 у копий), `phone`, `day`, `data` (JSON заказа), `created_at`, `updated_at`, `edited`; уникальный индекс `(phone, day) WHERE call_id > 0`.

`State.callDrafts` = массив `data` всех черновиков `ORDER BY created_at DESC, id DESC` (свежие сверху); `draftsRev` — `kv.callDraftsRev`.

- **`UpdateCallDraft(dataJSON)`**: парсит объект; id обязателен; текущий черновик должен существовать (`"черновик не найден"`); `merged = cur + data`; принудительно `id=id`, `status="new"`, `deleted=false`, `createdAt=cur.createdAt`, `updatedAt=now`; сохраняет `data`, `updated_at=now`, `edited=1`; `draftsRev++`; ошибка парсинга → `lastErr="некорректные данные черновика"`. Дату не нормализует (форма обычно уже передаёт рабочую).
- **`CopyCallDraft(id)`**: берёт data исходного; новый `id=newLocalID("o")`; `createdAt=updatedAt=now`; `copyOf=srcID`; `status="new"`; `deleted=false`; `courierId=""`; `routeSeq=0`; вставляет в `call_drafts` с `call_id=0`, `phone=src.phone`, `day=src.deliveryDate`, `edited=0`; `draftsRev++`. Нужен для сценария «один звонок — два адреса»; уникальный индекс не мешает, т.к. `call_id=0`.
- **`DeleteCallDraft(id)`**: `DELETE FROM call_drafts WHERE id=?`; если удалено >0 — `draftsRev++`. `lastErr` не трогает.
- **`SendCallDraft(id)`** (`sendCallDraftLocked`):
  - читает data; если нет — ошибка `"черновик не найден"`.
  - `state=currentStateLocked()`; `today = normalizeDeliveryDate(businessToday(state), state)`; если `deliveryDate` пуст или `< today` (строковое сравнение YYYY-MM-DD) → `deliveryDate = today`.
  - если `addressText` пуст → ошибка `"укажите адрес"` (черновик остаётся).
  - `status = "new"`; если `courierId` непуст → `"assigned"`; `routeSeq=0`; `deleted=false`; `createdBy=me.id`; `createdAt=updatedAt=now`; удаляется ключ `copyOf`.
  - `enqueueMutationLocked("order", data)` (полный патч нового заказа; id = id черновика); при ошибке — черновик остаётся.
  - `DELETE FROM call_drafts WHERE id=?`; при успехе `draftsRev++`.
  - `SendCallDraft` после этого вызывает синк (если токен есть); ошибка → `lastErr = "черновик: "+err`; возвращает State.
- **`SendAllCallDrafts()`**: id черновиков `ORDER BY created_at ASC, id ASC`; для каждого `sendCallDraftLocked`; запоминает последнюю ошибку; по завершении один синк; `lastErr = "черновик: "+lastErr` при наличии ошибки. Черновики с ошибкой (например, без `addressText`) остаются; остальные отправлены.
- Авто-черновики не покидают устройство, пока диспетчер не отправит их; после отправки это обычная операция `order`, которая приходит всем через журнал.

### 7.4 `syncCallsLocked` — отправка звонков в БД и таблицу

Вызывается в конце каждого успешного `syncJournalLocked` (и в JNI-синке).

1. `readLocalCalls(s.dataDir)`: открывает `call_records.db` (если файла нет → `nil,nil`), `busy_timeout=2000`, читает `id, phone, name, type, incoming_at, duration_sec, processed` **`ORDER BY incoming_at DESC, id DESC LIMIT 2000`**. Если записей нет/ошибка — выход.
2. `operatorID, operatorName = snapshotMeLocked()` (из `s.snapshot.me`); если id пуст → `"device"`; имя пусто → id.
3. Каждой записи присваивается `ID = callSyncID(operatorID, localID, incomingAt)` = `"<operatorID>:<localID>:<incomingAt>"`.
4. Загружает `synced_calls` в map `id → {DBAt, HistAt, Name, DBSig, HistSig}`.
5. Для каждого звонка (в порядке выборки — новые сверху):
   - `callShareable(c)` = `type != "missed" || processed`; неразрешённые пропущенные пропускаются полностью (ни БД, ни таблица).
   - `sig = callSyncSig(c)` = `"<type>|<durationSec>|<processed>|<name>|<phone>"` (каждое поле `TrimSpace`; bool `true/false`).
   - в `pendingDB`, если `DBAt == 0 || DBSig != sig`;
   - в `pendingHist`, если `phone != ""` и (`HistAt == 0 || HistSig != sig`).
6. Ограничение **100** на каждый список (берутся первые 100 в порядке выборки — самые свежие).
7. `pendingDB` → `uploadCallsDBLocked`: JSON-массив `localCall` `{id,phone,name,type,incomingAt,durationSec,processed}` → `SELECT api.sync_calls($1,$2::jsonb)`; при `ok:true` для каждого помечаются `DBAt=now`, `Name`, `DBSig=sig`.
8. `pendingHist` и непустой `bridge_url` (из `s.snapshot.settings.bridge_url`) → `bridgeCallsHistory` (см. 8.2); для каждого `id`, вернувшегося в `accepted`, помечаются `HistAt=now`, `Name`, `HistSig=sig`. Если URL пуст — история не отправляется, отметки не ставятся (повторится при следующем синке, когда URL появится).
9. Изменённые состояния сохраняются в `synced_calls` (`INSERT ... ON CONFLICT(id) DO UPDATE`).

Комментарий к звонку в таблице (`callHistoryComment`):

- `kind`: `answered → "Звонок: отвечен"`, `missed → "Звонок: пропущен"`, иное непустое → `"Звонок: <type>"`, пусто → `"Звонок"`;
- `durationSec > 0` → `" · <N> с"`;
- `processed`: для `missed` → `" · заказ принят"`, иначе → `" · обработан"`;
- примеры: `"Звонок: отвечен · 24 с"`, `"Звонок: пропущен · заказ принят"`.

### 7.5 `syncSharedCallsLocked` и `calls_cache`

- Не чаще раза в **5 минут** (если `force=false`); `force=true` — `RefreshCalls`. Проверка: `now - calls_shared_fetch_at < 300000` → выход. Требует токен и непустой `me.id` из `s.snapshot`.
- `calls_shared_fetch_at = now` ставится **до** запроса (неудачная попытка тоже блокирует на 5 минут).
- `last = calls_shared_since`; `SELECT api.calls_since($1,$2)`.
- При `ok:true` и непустом `calls` — upsert каждой строки в `calls_cache` (`id` PK; поля `user_id, user_name, phone, contact_name, call_type, incoming_at, duration_sec, processed (0/1), updated_at`), `maxUpdated = max(updatedAt)`; если `maxUpdated > last` → `calls_shared_since = maxUpdated`.
- Один запрос без цикла пагинации (сервер отдаёт максимум 1000 за раз). Если пришло 1000 и `maxUpdated` = последнему, следующий синк через 5 мин доберёт остальное (или позже).
- `snapshotWithCallsLocked` берёт **всю** `calls_cache` (`ORDER BY incoming_at DESC, id DESC`) и подставляет в `snapshot["calls"]` (если строк >0). Курьеру `api.calls_since` возвращает `[]`, но если `calls_cache` уже содержит чужие строки (например, с прежнего входа dispatcher на этом устройстве), они попадут в State курьера — см. 3.5.

---

## 8. Мост Google Таблиц (`bridge.go`)

Переходный механизм на Android (в Android-сборке `orderBridgeAfterSync` вызывает `bridgeOrders`; desktop-заглушка `bridge_desktop.go` ничего не делает). URL — `settings.bridge_url` (строковая настройка; по умолчанию задана миграцией `0008` — Apps Script Web App рабочей таблицы OrderControl; пустое значение выключает отправку). Глобальный ключ `bridge_send_phone` (разрешён в `0014`) клиентом больше не используется — телефон в строку заказа добавляется по полю заказа `sendPhone` («Нужен номер»).

### 8.1 Заказы (`bridgeOrders`)

- **Триггер:** после `api.sync_push` в `syncJournalLocked` собираются `bridgeRows` — только **принятые** (в `results`, не в `rejected`) строки outbox с `entity=="order"`. `orderIDsFromOutbox` извлекает из `data` каждой строки `id` (уникальные, в порядке строк). На Android `orderBridgeAfterSync(snapshot после pull, rows)` вызывает `bridgeOrders`, если id есть. На десктопе — no-op.
- `bridgeOrders(snapshot, orderIDs)`:
  - если id нет или snapshot пуст → выход; парсит `orders` и `settings`; `bridgeURL = trim(settings["bridge_url"])`; пусто → выход.
  - `wanted = set(orderIDs)`.
  - Для каждого заказа из `snapshot.orders`, если `id` в `wanted`:
    - пропуск, если `deleted == true`, `status == "cancelled"`, `isSheetImportedOrder(o)` (`strings.HasPrefix(id,"imp-") || trim(createdBy)=="import"`), `trim(addressText)==""`, или `sheetTabName(deliveryDate)==""`;
    - `tab = sheetTabName("YYYY-MM-DD")` → `"DD.MM.YY"` (последние 2 цифры года; строгая проверка формата `len==3, год 4 цифры, месяц/день по 2`);
    - элемент: `{address: trim(addressText), bottles: o.bottles, comment: orderBridgeComment(o, o.sendPhone), district: o.district, otherDay: false}`;
    - группировка по `tab`.
  - Если групп нет — выход.
  - Для каждой вкладки — **асинхронно** (`go func`, порядок вкладок недетерминирован): HTTP POST JSON `{"tab":"26.12.26","orders":[{...}]}` на `bridge_url`, `Content-Type: application/json`, таймаут **20 с**.
  - Ответ читается до 4096 байт; если JSON `{ok:false,error}` — log; если HTTP != 200 — log. **Ретраев и изменения локального состояния нет.** Ошибки только логируются.
- `orderBridgeComment(o, sendPhone)` — части через пробел (не запятая):
  1. оплата: `payment=="cashless"` → `"Безнал"`; `payment=="terminal"` → `"Терминал"`; `cash` и прочее — ничего;
  2. `trim(note)`, если не пусто;
  3. если `sendPhone && phone != "" && !strings.Contains(note, phone)` → `"тел "+phone` (проверка вхождения именно в `note`, не в итоговый комментарий);
  4. `strings.TrimSpace(strings.Join(parts," "))`.
  - Примеры: `"Терминал подъезд 2"`, `"Терминал подъезд 2 тел +79990001122"`, `"Безнал подъезд 2"`; если телефон уже есть в примечании — не дублируется; для `cash` без примечания и без телефона — пустая строка.

**Следствия:** повторное/многократное изменение заказа, принятое сервером, снова отправит строку в таблицу (дубль строки в листе; Apps Script, вероятно, ориентируется по адресу/вкладке); если заказ принят, но `bridge_url` пуст — отправки нет; если accepted-операция была по заказу, который затем стал `cancelled`/`deleted` до момента отправки (в том же/следующем синке) — не отправляется; изменения через `address_merge` или другие сущности мост не триггерят; импортированные заказы не возвращаются обратно.

### 8.2 История звонков (`bridgeCallsHistory`)

- Вызывается из `syncCallsLocked` синхронно, если есть `pendingHist` (до 100) и `bridge_url` непуст.
- Запрос: HTTP POST JSON, таймаут **12 с**, `Content-Type: application/json`:

```json
{
  "action": "sync",
  "operator": "<имя из snapshot.me>",
  "push": [
    {
      "id": "u-1:12:1760000000000",
      "phone": "+79990001122",
      "address": "<name контакта (trim)>",
      "district": "",
      "bottles": "",
      "comment": "Звонок: отвечен · 24 с",
      "processedAt": 1760000000000
    }
  ]
}
```

- Ожидаемый ответ: `{"ok":true,"accepted":["<id>",...]}` (может быть `history` и др.). Читает до 1 MiB. Если ответ не JSON / `!ok` / сетевая ошибка / не 200 — считает, что не принято ничего (только лог); `accepted`-id отмечают звонок как отправленный в таблицу. `processedAt` = `incomingAt` звонка.

---

## 9. Обновления

Репозиторий: GitHub `maximkarpiza/waterdelivery` (в `UpdateManager.kt` комментарий ошибочно `MaxKarpyza`, константа — `maximkarpiza`). Релизные ассеты: `WaterDelivery-Setup-<version>.exe` (Windows) и `WaterDelivery-<version>.apk` (Android). Сервер обновлений — GitHub Releases API `GET https://api.github.com/repos/maximkarpiza/waterdelivery/releases/latest`.

### 9.1 Windows (`update.go`, `//go:build windows`)

- **Текущая версия:** `currentAppVersion()` читает `build/config.yml` (встроен `//go:embed`), начиная с секции `info:`, regex `^\s*version:\s*"([^"]+)"` → `"0.2.81"`.
- **Сравнение версий:** `parseVersion`: trim, снять `v/V`, отрезать `-...` и `+...`, split по `.`, каждый сегмент `Atoi` (если хоть один не число — `nil`); `compareVersions` сравнивает покомпонентно с добивкой нулями; невалидная → 0.
- **`CheckUpdate()`** (без параметров; `force` из UI не передаётся):
  - GET `.../releases/latest`, `Accept: application/vnd.github+json`, `User-Agent: WaterDelivery (<GOOS>) <version>`, таймаут 15 с; ответ ограничен 2 MiB.
  - Ошибка/не 200 → `{"available":false,"status":"error","error":"..."}`.
  - `version = trim(tag_name)` без ведущих `v/V`; если пусто или `compareVersions(version,current) <= 0` → `{"available":false,"status":"up_to_date","currentVersionName":current}`.
  - Выбор ассета `pickWindowsAsset(version, assets)`: 1) точное (case-insensitive) имя `WaterDelivery-Setup-<version>.exe`; 2) любой `.exe`, содержащий `waterdelivery` и `setup`; 3) любой `.exe` с `waterdelivery`; иначе `{"available":false,"status":"error","error":"В релизе нет установщика Windows"}`.
  - Успех: `{"available":true,"status":"available","versionName":version,"notes":trim(body),"info":{"versionName":version,"notes":...,"assetName":...,"assetUrl":...,"sizeBytes":...}}`.
- **`DownloadInstallUpdate(infoJSON)`** (одноразовый блокирующий путь):
  - парсит `info{versionName,assetName,assetUrl,sizeBytes}`; пустой `assetUrl` → `{"ok":false,"error":"Некорректные данные обновления"}`.
  - `safeAssetURL`: только `https`, hostname ∈ `github.com`, `objects.githubusercontent.com`, `github-releases.githubusercontent.com`, `release-assets.githubusercontent.com`; иначе ошибка (`"небезопасная ссылка"` / `"чужой домен загрузки: ..."`).
  - GET с таймаутом 10 мин; не 200 → `HTTP <код>`; файл `%TEMP%/WaterDelivery-Setup-<safeVer>.exe` (`safeVer`: только `[0-9A-Za-z._-]`, пусто → `latest`).
  - Копирует максимум 300 MiB; ошибка записи/close → удалить файл, `"Запись обновления не удалась"`; размер < 1024 → `"Файл обновления пустой"`; `sizeBytes > 0 && written != sizeBytes` → `"Размер файла не совпадает с релизом"`; первые 2 байта не `MZ` → `"Скачан не установщик Windows"`.
  - `launchInstaller`: `cmd /C timeout /t 2 /nobreak >nul & start "" "<path>" /S`, `CREATE_NEW_PROCESS_GROUP`; горутина ждёт завершения `cmd` и вызывает `application.Get().Quit()`.
  - Успех: `{"ok":true,"status":"install_started","path":"..."}`; ошибка запуска: `{"ok":false,"error":"Запуск установщика: ..."}`.
- **`StartUpdateDownload(infoJSON)`** (возобновляемая загрузка в фоне):
  - проверка `info`/`safeAssetURL`; `finalPath = %TEMP%/WaterDelivery-Setup-<safeVer>.exe`, `partPath = finalPath+".part"`.
  - Если уже `status=="downloading"` → вернуть текущий прогресс.
  - Если `finalPath` существует, размер ≥1024, совпадает с `sizeBytes` (или `sizeBytes<=0`) и начинается с `MZ` → статус `done`, `ready:true`, 100%, вернуть прогресс.
  - Иначе `existing = размер .part` (если `> sizeBytes` и `sizeBytes>0` — удалить .part, existing=0); состояние `downloading`, `downloaded=existing`, `total=sizeBytes` (или 0), `percent` (при total>0, ограничен 99 пока не завершено), запускает `go downloadUpdateFile`.
  - `downloadUpdateFile`: цикл с докачкой:
    - если `sizeBytes>0 && existing>=sizeBytes` → `finishUpdateDownload`.
    - GET (или `Range: bytes=<existing>-` при existing>0); `User-Agent: WaterDelivery update`; транспорт: proxy from env, `ResponseHeaderTimeout=25s`, `IdleConnTimeout=30s`, общий `Timeout=0`; буфер 64 KiB.
    - `206 Partial Content` — продолжать; `200 OK` при existing>0 — сервер не поддержал Range → сброс, `restart=true`, existing=0; `416` — если размер уже >= sizeBytes → финиш, иначе удалить .part, existing=0 и повторный GET; иной код → ошибка `Сервер вернул HTTP N`.
    - `total` = `sizeBytes`, либо при `<=0` из `Content-Length` (с учётом existing для 206).
    - открыть/создать .part, truncate при restart/existing==0, seek(existing), писать, обновлять прогресс после каждого чтения. По завершении: `downloaded >= total` (если total>0) или `readErr==nil && (total<=0 || downloaded==total)` → финиш.
    - при обрыве: `retryUpdateDownload`: если байты прибавились — счётчик неудач сбросить; иначе `failures++`; `failures >= 5` → ошибка `"Загрузка прервана. Нажмите «Продолжить загрузку»."`; иначе sleep `(failures+1)` секунд и продолжить. Ошибки сети на GET/после 416 обрабатываются так же (до 5 попыток).
  - `finishUpdateDownload`: .part существует и ≥1024, размер == sizeBytes (если задан), начинается с `MZ`; удалить final, `os.Rename(.part, final)`; состояние `done`, `ready:true`, `percent=100`, `downloaded=total=size`. Иначе `error`.
  - Прогресс (`updateProgressState`): `{"ok":true,"status":"idle|downloading|done|error","version":"...","path":"...","downloaded":N,"total":N,"percent":0..100,"error":"","ready":bool}`. UI опрашивает `UpdateProgress` каждые **400 мс** (`App.vue`).
- **`InstallDownloadedUpdate()`**: если `!ready || status!="done"` → `{"ok":false,"error":"Обновление ещё не скачано"}`; если файла нет / не `MZ` → состояние `error`, `ready=false`, ошибка `"Скачанный установщик не найден, скачайте заново"`; иначе `launchInstaller`; успех `{"ok":true,"status":"install_started","version":"...","path":"..."}`, ошибка → `error`.

### 9.2 Android (`UpdateManager.kt`, `ApkInstaller`, `WaterNativeBridge.kt`)

- **`checkUpdate({force})`** → `UpdateManager.check(force)` → `resultToJson`:
  - `REPO = "maximkarpiza/waterdelivery"`, API `https://api.github.com/repos/.../releases/latest`, `Accept: application/vnd.github+json`, `User-Agent: WaterDelivery (Android)`, connect/read 15 с.
  - При ошибке/неуспехе API — fallback `checkViaRedirect`: GET `https://github.com/<repo>/releases/latest` без follow redirects, берёт `Location`, tag после `/tag/`, `tag = rawTag` без `v/V`; `tagCode = последний сегмент после "."` (int или 0); версия сравнивается с `BuildConfig.VERSION_NAME` (`parseVersion`: trim, без v/V, до `-`/`+`, split по `.`, нечисловые сегменты отбрасываются); если не force и `cmp==null || cmp<=0` → `up_to_date`; если force и `cmp<0` → ошибка `"На GitHub версия <tag> старее установленной (<current>)"`; иначе `UpdateInfo{versionName:tag, versionCode:tagCode||0, notes:"", apkName:"WaterDelivery-<tag>.apk", apkUrl:"https://github.com/<repo>/releases/download/<releaseRef>/WaterDelivery-<tag>.apk", sizeBytes:0}` (`releaseRef` с `v` если тег с `v/V`, иначе `v<tag>`).
  - Основной `parse`: `tag = trim(tag_name)` без `v/V`; пусто → `Failure("Нет тега релиза")`; `tagCode` — последний сегмент после точки (int или 0); `cmp = compare(tag,current)` (если не удалось — compare tagCode с `VERSION_CODE`); если `!force && (cmp==null || cmp<=0)` → `UpToDate`; если `force && cmp!=null && cmp<0` → `Failure(olderReleaseReason)` — при `force` и `cmp==0` (та же версия) обновление считается доступным (переустановка); если `cmp==null` — тоже доступно.
  - Ассеты: массив `assets`; ищет `.apk` (case-insensitive) с непустым `browser_download_url`; предпочитает имя `WaterDelivery-<tag>.apk` (case-insensitive) или оканчивающееся на `-<tag>.apk`; иначе первый `.apk` как fallback; нет APK → `Failure("В релизе нет APK")`.
  - `resultToJson` всегда содержит `currentVersionName`, `currentVersionCode`; при `available`: `status:"available", available:true, info:{versionName,versionCode,notes,apkName,apkUrl,sizeBytes}, versionName, versionCode, notes, apkName, apkUrl, sizeBytes`; `up_to_date`: `status:"up_to_date", available:false`; `NoNetwork`: `status:"no_network", available:false, error:"Нет сети"`; `Failure`: `status:"error", available:false, error:<reason>`.
- **`downloadAndInstallUpdate(payload)`** (`WaterNativeBridge`):
  - `resolveUpdateInfo`: берёт `versionName,versionCode,notes,apkName,apkUrl,sizeBytes`; если `apkUrl` пуст — заново вызывает `UpdateManager.check(force)` и берёт `Available.info` либо кидает IOException с `error` из JSON.
  - `UpdateManager.download(context, info)`:
    - каталог `filesDir/updates`; `apkName = info.apkName.substringAfterLast('/').substringAfterLast('\\')`, пусто → `update.apk`; target = `filesDir/updates/<apkName>`, part = `<apkName>.part`; старый target удаляется.
    - до **3 попыток**: удалить part, скачать `downloadFile` (HttpURLConnection, ручные редиректы до 5, connect 15 с, read 30 с, `User-Agent: WaterDelivery (Android)`, `Accept: */*`, буфер 64 KiB, без Range/докачки, без прогресса), переименовать part→target (или copy+delete), `verify`.
    - `verify`: файл существует и непуст; `PackageManager.getPackageArchiveInfo` читает APK; `packageName == context.packageName` (иначе `"APK другого приложения"`); версия APK: если обе версии парсятся — `compare(apkVersionName, info.versionName) >= 0`, иначе если `versionCode>0` — `archive.longVersionCode >= info.versionCode`; иначе ок. Несоответствие → `"Скачанная версия APK старее ожидаемой"`. Такие ошибки (`FatalUpdateException`) не ретраятся; прочие — ретрай с паузой `1000*(attempt+1)` мс; после 3 неудач — `IOException("Не удалось скачать обновление: ...")`.
  - Если `!ApkInstaller.canInstall(context)` (`canRequestPackageInstalls()` на API 26+; ниже — true) → `{"ok":false,"status":"install_permission_required","error":"Нужно разрешение на установку приложений","apkPath":"...","versionName":"..."}`.
  - Иначе `ApkInstaller.install(activity, apk)`: только из Activity/UI-потока; FileProvider authority `${packageName}.fileprovider`; URI с `FLAG_GRANT_READ_URI_PERMISSION|FLAG_ACTIVITY_NEW_TASK`; Intent `ACTION_VIEW` или `ACTION_INSTALL_PACKAGE` с MIME `application/vnd.android.package-archive` и clipData; выбирает первый резолвящийся; запускает и ждёт до 4 с. Не запустился → `{"ok":false,"status":"install_not_started","error":"Системный установщик не открылся — попробуйте ещё раз или установите APK из файла","apkPath":"...","versionName":"..."}`; успех → `{"ok":true,"status":"install_started","apkPath":"...","versionName":"..."}`.
  - Любое исключение → `{"ok":false,"status":"error","error":"..."}`.
- **`openInstallPermission({})`** → открывает `Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES` для пакета; `{"ok":true}` / ошибка. **`canInstall({})`** → `{"ok":true,"granted":bool}`.
- **Прогресса загрузки APK нет** (в отличие от Windows); вызов `downloadAndInstallUpdate` блокирующий до скачивания/запуска установщика; кнопка «Принудительно обновить» в Mobile вызывает `checkUpdate({force:true})` и затем `downloadAndInstallUpdate(info)`.
- **Роутинг в `service.ts`:** `CheckUpdate(force=false)`: если `window.WaterNative.checkUpdate` — `nativeCall("checkUpdate", force ? {force:true} : {})`, иначе `Wails.CheckUpdate()` (Windows). `DownloadInstallUpdate(info)`: если `WaterNative.downloadAndInstallUpdate` — `nativeCall` с плоским `{versionName, versionCode, notes, apkName, apkUrl, sizeBytes}`; иначе `Wails.DownloadInstallUpdate(JSON.stringify(info))` (Windows). `StartUpdateDownload/UpdateProgress/InstallDownloadedUpdate` — только Wails (Windows).

---

## 10. Чек-лист для 100% паритета и подводные камни

1. **Приоритет URL БД:** `kv.config.dbUrl` (только `postgres://`/`postgresql://`) → `WD_DB_URL` → встроенный `defaultDBURL`; `amvera-pg.json` рантаймом не читается. Зеркало `.amvera.dev ↔ .amvera.tech`; параллельная проверка `pgx.Connect` 4 с; пул `MaxConns=2`, `MaxConnIdleTime=5m`, `ConnectTimeout=15s`, запрос 45 с; `sslmode=prefer`; пул сбрасывается только при ошибке не-`PgError`.
2. **`dbUrlResolved` — write-only** в Go; если делать кэш в Rust, поведение изменится (в лучшую сторону, но не 1:1).
3. **Проверки новой модели:** `sync_push` проверяет только права/наличие id/allowlist; `normalizeOrderInput` (рабочий день, `assigned` без курьера, дефолты, метки времени) — клиентские. Курьер может менять **любые** поля своего заказа; `order_index` обновляется по `courierId`/`addressId` из патча. Сервер не валидирует существование адреса при merge и не проверяет статусы.
4. **LWW по `seq` сервера, а не по `updatedAt`.** `hlc`, `at` в новой модели не разрешают конфликты; `history[].at` берётся из `at` операции.
5. **`api.sync_pull`:** снимок при `bootstrap` или «дыре» (`p_since < snap.seq && (min_seq IS NULL || p_since < min_seq-1)`); при снимке `v_since=snap.seq`; курьеру снимок фильтруется (`orders` по `courierId`, `addresses` только используемые, `users=[me]`, `expenses/deductions/shifts/calls` по `userId`, broadcast — всем). Операции курьеру: broadcast-сущности + свои авторские + `op_audience`. `snapshotAt` — ms `updated_at`; `snapshotSeq`; `seq` = max по журналу; `serverTime`.
6. **Клиентский pull-цикл:** страницы по 500, выход при `len(ops)<500`; снимок заменяет состояние; ошибка применения операции оставляет `appliedSeq` на предыдущем значении (и может повторяться на следующей странице/синке); `state.rev = appliedSeq`.
7. **`lastSync`** — локальное ms (техническая запись `lastSeq` сразу перезаписывается). `lastSyncAt` в State — это оно, а не серверный `seq`.
8. **Суточный снимок:** только не-Android и только `admin`/`dispatcher`; throttle `max(snapshotAt, kv.snapshotPutAt)`, 24 ч; `p_seq` в `sync_snapshot_put` = `appliedSeq` (может быть <= серверного max, если не все операции видимы, но у dispatcher видны все); снимок с равным seq перезаписывает; чистка ops только старше 1 суток и `seq <= snapshot.seq`.
9. **Смена токена/логаут:** очищаются `kv.snapshot/history/appliedSeq/rev`, `outbox_ops`, `local_audit`, `call_drafts`; **не** очищаются `snapshotPutAt`, `autoCallLastID`, `calls_shared_since`, `calls_shared_fetch_at`, `synced_calls`, `calls_cache`, `auto_call_done`, `geocode_cache`, `config.dbUrl/lastSync/dbUrlResolved`. В Rust стоит явно решить, сохранять ли это (риск: чужие звонки в `calls_cache` попадут в State нового пользователя, курьера в том числе).
10. **Отзыв доступа:** `handleSyncErrorLocked` очищает токен только если сообщение содержит `"требуется авторизация"` (точное вхождение); `lastErr="доступ отозван или устарел, войдите заново"`; локальные данные не чистятся; `AdminLogin("")` снимает токен **без** сброса бизнес-данных.
11. **Локальный State:** при `pendingCount>0` — overlay outbox в порядке `local_id` на `snapshotWithCalls`; без pending — `snapshotWithCalls`; `calls` подмешиваются из `calls_cache`, только если он непуст; `callDrafts` всегда отдельным массивом; `GetStateStamp` хэширует только `s.snapshot` (FNV-1a 64), плюс `pendingCount/lastSyncAt/lastError/hasToken/draftsRev`; UI опрашивает stamp каждые 4 с; Go не шлёт событие о синке.
12. **`outbox_ops`:** `opId="op-"+16 hex`, `hlc=created_at=nowMS`, `data` — только изменённые поля (или все для новой сущности), `history/_log` исключаются; `patch` всегда включает `id`; `forceKeys` для `expense/deduction` (`userId`) и `shift` (`userId,date`); push до 500, удаление и accepted, и rejected (rejected → `lastErr`).
13. **`apply*`:** `order` — дефолты + метки + `history` (≤50, `changes` без id/updatedAt, при merge только `addressId/addressText`), курьерская чистка чужих заказов; `address` — гарантирует массивы/объект; `address_merge` — нормализация алиасов (lower/ё→е/пробелы), телефоны без нормализации, `district` заказов = `districtId` цели, `changed` не содержит `district`; `expense/deduction` — дефолт даты и timestamp; `shift` по `(userId,date)`; `setting` — строка.
14. **Аудит:** только при применении журнальных операций (pull), не при bootstrap и не при локальном optimistic overlay; `AuditLog` — 300 последних; `local_audit` не содержит изменений сотрудников через `auth_*`.
15. **`RefreshHistory`** не вызывается синком автоматически; `History()` до первого Refresh вернёт пустой список; RefreshHistory берёт `s.snapshot` без pending-overlay и без `calls`.
16. **Рабочий день:** воскресенье + `settings.holidays` (суббота рабочая), до 366 дней; фиксированный UTC+3; пустая дата → сегодня; невалидная дата → как есть; при `SendCallDraft` дата в прошлом → ближайший рабочий от сегодня.
17. **Цены/касса:** дефолтные тарифы 300/275/250 и залог 600/помпа 400; `exchange` — только помпы; `deposit=depositBottles*deposit`; desktop `salary=bottles*rate-deductions`, `cash=revenue+depositCash-expenses`, `handover=cash-salary`; Mobile **не вычитает deductions** из salary/handover и исключает `kind==="pump"` из бутылей; desktop не обрабатывает `mixed`. `shift`/`loadedAt/finishedAt` в UI отсутствуют, хотя API их поддерживает.
18. **Статусы/метки:** создание `new`/`assigned`; `sendColumn`/Mobile `sendOrder` ставят `sentAt`; desktop `sendOrders`/`ctxSend` не ставят, но Go-нормализация `normalizeOrderInput`/`applyOrderPatch` всё равно выставит `sentAt=now` для `sent` при нуле; `received`/`delivered` в Mobile ставят `receivedAt/viewedAt`; явного перехода в `viewed` нет; Go не ставит `receivedAt`.
19. **Звонки:** Kotlin пишет `files/call_records.db`, Go читает `<dataDir>/call_records.db` — **пути не совпадают**; проверить/исправить в Rust. `autoOrdersFromCallsLocked`: baseline `autoCallLastID` (не сбрасывается), только dispatcher/admin, только resolved (`answered` или `missed` с `processed/resolved_at`), id > baseline, не старше 7 дней, непустой телефон, не `non_clients`/`non_clients_once`, нет черновика `(phone,day)` и активного заказа на `day` с тем же `phoneMatchKey` (последние 10 цифр); `auto_call_done` ставится до всех проверок (отказ навсегда «съедает» звонок). Дата черновика = рабочий день от даты звонка (MSK). Данные из последнего заказа/`defaults`/карточки; `priceTotal` пересчитывается по тарифу, если нет прошлого заказа.
20. **Черновики:** `UpdateCallDraft` ставит `edited=1` (подпись контакта больше не обновляет), `CopyCallDraft` — `call_id=0`, `copyOf`, `courierId=""`, `edited=0`; `SendCallDraft` переносит дату из прошлого на сегодняшний рабочий день, требует непустой `addressText`, ставит `createdBy=me.id`, `routeSeq=0`, `deleted=false`, при `courierId` → `assigned`, удаляет `copyOf`, кладёт полный order в outbox, удаляет черновик; `SendAll` оставляет ошибочные.
21. **Отправка звонков:** `callShareable` = не `missed` или `processed`; id `<user_id>:<local_id>:<incomingAt>`; сигнатуры `type|duration|processed|name|phone`; партии до 100 в БД и до 100 в таблицу; `api.sync_calls` перезаписывает владельца звонка отправителем; `api.calls_since` только dispatcher/admin, limit 1000, без пагинации на клиенте; троттлинг 5 мин ставится до запроса; `calls_cache` вечен и не чистится при смене пользователя.
22. **Мост:** заказы — только Android, только принятые в `results` order-операции, только изменившиеся заказы (id из патча), по снимку после pull; пропуск deleted/cancelled/`imp-`/`createdBy=import`/пустой адрес/невалидная дата; вкладка `DD.MM.YY`; `otherDay:false`; комментарий: оплата (`Безнал`/`Терминал`) + note + `тел <phone>` при `sendPhone` и отсутствии телефона в note; POST по вкладке асинхронно, таймаут 20 с, без ретраев/отметок (повторные изменения → повторные строки); звонки — `action:"sync"`, `operator`, `push[{id,phone,address,district:"",bottles:"",comment,processedAt}]`, таймаут 12 с, синхронно, отметки по `accepted[]`.
23. **Обновления:** Windows — `CheckUpdate` (без force), `DownloadInstallUpdate` (блокирующая, ≤300 MiB, проверка размера/MZ, `/S`, выход приложения), `StartUpdateDownload` (докачка Range, 5 попыток, `.part`, прогресс через `UpdateProgress` каждые 400 мс), `InstallDownloadedUpdate`; Android — API + fallback по редиректу, `force` разрешает переустановку той же версии и запрещает более старую, скачивание APK в `filesDir/updates` (3 попытки, без Range/прогресса, проверка packageName/версии), установка через FileProvider, статусы `install_permission_required`/`install_not_started`/`install_started`/`error`.
24. **RouteSort:** на Android `routeSort == nil`; на десктопе — отдельная SQLite `routesort/route-sort.db`, `geocoder.json`, событие `sort-progress`; `RoutePlan` (авто-маршрут) работает и на Android, кэш геокодера — `client_state.db.geocode_cache`.
25. **Локальные секреты:** токен и строка БД лежат в `kv.config` открытым текстом; в Rust-версии стоит хотя бы не ухудшать (или использовать ОС-хранилище, но это отличие от Go).

---

### Приложение A. Точные JSON-примеры ответов/ошибок (сводка)

```json
// State
{"serverUrl":"postgresql://...","hasToken":true,"snapshot":{...},"pendingCount":0,"lastSyncAt":1760000000000,"lastError":"","callDrafts":[],"draftsRev":0}

// stamp
{"hasToken":true,"pendingCount":0,"lastSyncAt":1760000000000,"lastError":"","snapLen":12345,"snapHash":12345678901234567890,"draftsRev":0}

// Login ok
{"ok":true,"state":{"serverUrl":"...","hasToken":true,"snapshot":{...},"pendingCount":0,"lastSyncAt":0,"lastError":"","callDrafts":[],"draftsRev":0}}

// Login error
{"ok":false,"error":"неверный логин или пароль"}

// RequestAccess/PollAccess/AdminApprove/AdminReject
{"ok":false,"error":"вход по логину и паролю, заявки отключены"}
{"ok":false,"error":"заявки на доступ отключены: администратор создаёт сотрудника с логином и паролем"}
{"ok":false,"error":"заявки на доступ отключены"}

// AdminPasswordStatus / AdminSetPassword / AdminUnlock
{"ok":true,"hasPassword":true,"unlocked":true}
{"ok":true}

// AuditLog
{"ok":true,"audit":[{"at":1760000000000,"userName":"...","entity":"order","entityId":"o-...","action":"create","details":"new"}]}

// History (после RefreshHistory)
{"ok":true,"orders":[<заказы status=delivered, !deleted>]}
```

### Приложение B. Где смотреть код (карта для порта)

| Тема                                                      | Go/Kotlin/SQL                                                                                                                                |
| --------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| Строка БД, пул, state, Wails-методы                       | `service.go`                                                                                                                                 |
| Журнал, outbox, применение операций, вход, аудит, история | `sync_journal.go`                                                                                                                            |
| SQL API и схема                                           | `migrations/0012_offline_sync.sql`, `0013_non_clients.sql`, `0014_bridge_send_phone.sql`; legacy — `0001`–`0011`                             |
| Звонки: отправка/кэш                                      | `calls.go`, `build/android/.../native/CallStore.kt`, `PhoneStateReceiver.kt`, `CallLogReader.kt`, `PhoneNormalizer.kt`, `sync/SyncWorker.kt` |
| Авто-черновики                                            | `call_orders.go` (тесты `call_orders_test.go`), `WaterNativeBridge.kt`, `CallStore.kt`                                                       |
| Мост Google Таблиц                                        | `bridge.go`, `bridge_android.go`, `bridge_desktop.go`, `calls.go: bridgeCallsHistory`                                                        |
| Android JNI синк                                          | `android_sync.go`, `SyncWorker.kt`                                                                                                           |
| Обновления                                                | `update.go` (Windows), `UpdateManager.kt`, `WaterNativeBridge.kt` (Android)                                                                  |
| Авто-маршрут                                              | `routing.go`, `geo.go`; `RoutePlan` в `service.go`                                                                                           |
| RouteSort                                                 | `routesort_service.go`, `internal/routesort/**`, `store/store.go`, `app/settings.go`                                                         |
| UI-обёртки                                                | `frontend/src/service.ts`, `native.ts`, `App.vue`, `MobileApp.vue`, `frontend/bindings/waterdelivery/desktop/service.ts`                     |
| Документация                                              | `docs/architecture.md`, `docs/database.md`, `docs/client.md`, `docs/security.md`, `docs/development.md`                                      |
