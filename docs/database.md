# База данных: Amvera Managed PostgreSQL

## Инстанс

- Сервис Amvera: `waterdelivery-db`, регион `msk1` (Москва), тип CNPG, тариф «Начальный» (ID 15), PostgreSQL 17.5 (`ghcr.io/cloudnative-pg/postgresql:17.5`), 1 инстанс, диск 5 ГБ (VOLUME ID 17), суперпользователь включён, PITR/ежедневные бэкапы Amvera (хранение 5 копий).
- Внешний домен: `<host из ~/.config/waterdelivery/amvera-pg.json>`, порт 5432, TLS (`sslmode=prefer`; `verify-full` внешним доменом не поддерживается). Бесплатные технические домены Amvera заканчиваются на `.amvera.dev` (например, `waterdelivery-db-maximkarpyza3.tcp-msk1.amvera.dev`); `.amvera.tech` заблокирован Рег.ру. Клиенты поддерживают оба адреса: `candidateURLsLocked` зеркалирует `.amvera.dev` ↔ `.amvera.tech`, `pickWorkingURL` параллельно проверяет подключение и выбирает первый рабочий (таймаут 4 с), выбор кэшируется в `dbUrlResolved`; при сетевой ошибке пул сбрасывается и выбор повторяется.
- База: `waterdelivery`. Владелец/администратор: `postgres` (суперпользователь, только для `wd-admin`). Роль приложения: `wd_client` (LOGIN, без прав на таблицы и схемы `app`/`sync`, только `EXECUTE` на `api.*`).
- Пароли и строка подключения: `~/.config/waterdelivery/amvera-pg.json` (вне репозитория).

## Схема `sync` — доступы и журнал операций (с 0.2.59)

Рабочие данные (адреса, заказы, траты, вычеты, смены, настройки, звонки) хранятся на устройствах; в облаке — только доступы, журнал операций, минимальный индекс заказов и суточный снимок. Схема `sync` для `wd_client` недоступна напрямую — только через `api.*`.

| Таблица            | Назначение                                                                                                                                                                                                    |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `sync.users`       | Учётные записи: `id`, `login` (уникальный среди неудалённых, без учёта регистра), `password_hash` (bcrypt), `name`, `roles text[]`, `permissions jsonb`, `rate_per_bottle`, `courier_id`, `status`, `deleted` |
| `sync.tokens`      | Токены: `token_hash` (SHA-256), `user_id`, `created_at`; без срока действия и без реестра устройств                                                                                                           |
| `sync.ops`         | Журнал операций: `seq bigserial`, `op_id` (уникальный, идемпотентность), `author_id`/`author_name`, `entity`, `entity_id`, `data jsonb` (патч изменённых полей), `hlc`, `created_at`, `accepted_at`           |
| `sync.op_audience` | `(seq, user_id)` — кому из курьеров видна операция журнала                                                                                                                                                    |
| `sync.order_index` | Минимальный индекс: `order_id`, `courier_id`, `address_id`, `updated_seq` — проверка прав курьера и фильтрация заказов                                                                                        |
| `sync.snapshot`    | Одна строка (`id = 1`): `seq`, `data jsonb`, `author_id`, `updated_at` — суточный снимок состояния целиком                                                                                                    |

Перенос при миграции `0012`: пользователи из `app.users` (у `u-admin` логин и bcrypt-хеш из `app.admin_auth`, у остальных логин и пароль пустые — админ задаёт их в «Сотрудниках»). Начальный снимок `seq = 0` собран из `app.snapshot('u-admin')`.

### Функции `api.*` новой модели

| Функция                                                     | Назначение                                                                                                                                                                                                                                         |
| ----------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `api.auth_login(p_login, p_password)`                       | Вход по логину и паролю (bcrypt), выдача токена: `{"ok":true,"token":...,"user":...}`; неверный логин/пароль или деактивация — `{"ok":false,"error":...}`                                                                                          |
| `api.auth_logout(p_token)`                                  | Удаление токена                                                                                                                                                                                                                                    |
| `api.auth_me(p_token)`                                      | Текущий пользователь (`user`)                                                                                                                                                                                                                      |
| `api.auth_users(p_token)`                                   | Список пользователей: `admin`/`dispatcher` — все неудалённые, курьер — только себя                                                                                                                                                                 |
| `api.auth_create_user(p_token, p_data)`                     | Только `admin`: создаёт сотрудника (`id`, `login`, `password` ≥ 4 символов, `name`, `roles`, `permissions`, `ratePerBottle`, `courierId`)                                                                                                          |
| `api.auth_update_user(p_token, p_id, p_data)`               | `admin` — любые поля, пароль, деактивация, `resetSession`; `dispatcher` — только `ratePerBottle`                                                                                                                                                   |
| `api.auth_reset_access(p_token, p_user_id)`                 | Только `admin`: обнуляет все токены сотрудника (для `u-admin` запрещено)                                                                                                                                                                           |
| `api.sync_push(p_token, p_ops)`                             | Принимает массив операций `[{"opId","entity","data","hlc","at"}]` патчами, проверяет права по роли и `sync.order_index`, присваивает `seq`; ответ `{ok, results:[{opId,seq}], rejected:[{opId,error}]}`. Повторный `opId` возвращает прежний `seq` |
| `api.sync_pull(p_token, p_since, p_bootstrap, p_limit)`     | Отдаёт снимок при `p_bootstrap` или если курсор отстал от очищенного журнала; иначе — операции с `seq > p_since` (до `p_limit`, макс. 2000) и актуальные `me`, `users`, `seq`, `snapshotAt`, `serverTime`. Курьеру фильтрует (см. ниже)            |
| `api.sync_snapshot_put(p_token, p_seq, p_data)`             | Только `admin`/`dispatcher` (клиент загружает снимок только с Windows-устройства): заменяет снимок при `p_seq` ≥ текущего; удаляет `ops` с `seq <= p_seq` и `accepted_at` старше 1 суток, чистит `op_audience`                                     |
| `api.sync_calls(p_token, p_calls)` / `api.calls_since(...)` | Звонки в `app.calls` (upsert / инкрементальная выдача); переписаны под `sync.tokens`, таблица `app.calls` создаётся в `0012` при отсутствии                                                                                                        |

Курьеру `api.sync_pull` отдаёт: только свои заказы, адреса этих заказов, свои траты/вычеты/смены/звонки, `users = [себя]`; broadcast-сущности (`address`, `address_merge`, `district`, `pump`, `setting`) — всем.

### Операции журнала (`api.sync_push`)

| `entity`           | Доступ                                                                                         | Правила                                                                                                                       |
| ------------------ | ---------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| `order`            | диспетчер/админ — любые; курьер — свой заказ (по `sync.order_index`), любые поля своего заказа | Патч изменённых полей; `assigned` без курьера — ошибка                                                                        |
| `address`          | диспетчер/админ                                                                                | Патч; телефоны и синонимы — массивы, `defaults` — объект известных данных заказа                                              |
| `address_merge`    | диспетчер/админ                                                                                | `fromId`, `toId` (разные): перенос заказов на новый адрес, объединение телефонов/синонимов, старый адрес помечается `deleted` |
| `district`, `pump` | диспетчер/админ                                                                                | Непустое название                                                                                                             |
| `setting`          | диспетчер/админ                                                                                | Разрешённые ключи meta/settings; `deposit`/`pump_price` — только админ                                                        |
| `expense`          | владелец или диспетчер/админ                                                                   |                                                                                                                               |
| `deduction`        | диспетчер/админ                                                                                |                                                                                                                               |
| `shift`            | владелец или диспетчер/админ                                                                   | Нужны `userId` и `date`                                                                                                       |

Сотрудники (`user`, `user_create`) в журнал не попадают — идут напрямую через `api.auth_create_user`/`api.auth_update_user`/`api.auth_reset_access`.

Конфликты решаются last-write-wins по полям в порядке `seq` сервера; клиент применяет операции к локальному состоянию и ведёт `order.history` (см. [client.md](client.md)).

## Схема `app` (совместимость и звонки)

Старые таблицы `app.*` и функции `api.*` старой модели оставлены в БД без изменений для совместимости и миграции; клиенты 0.2.59+ их не вызывают (кроме звонков `app.calls` и `api.sync_calls`/`api.calls_since`).

Схема `app` (таблицы, доступ только у владельца):

| Таблица                  | Назначение                                                                                                                                                                                   |
| ------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `meta`                   | Служебные значения: `rev`, `tariffs`, `deposit`, `pump_price`, `city`, `service_min`, `group_radius`, `default_rate`, `geoapify_key`                                                         |
| `admin_auth`             | Логин/пароль администратора (bcrypt-хеш `pgcrypto`)                                                                                                                                          |
| `users`                  | Сотрудники: роли `text[]`, права `jsonb`, ставка, курьер, статус, `token_hash`, `poll_token_hash`, устройство, платформа, даты                                                               |
| `districts`, `pumps`     | Справочники районов и помп                                                                                                                                                                   |
| `addresses`              | Адреса: канонический, район, индивидуальная цена, организация/постоянный, заметки, баланс, телефоны и синонимы (`jsonb`), `defaults` (`jsonb` — известные данные для автозаполнения заказов) |
| `orders`                 | Заказы: адрес, район, телефон, оплата, дата доставки, вид, бутыли, помпы, сумма, цена, залог, курьер, `route_seq`, статус, метки времени, мягкое удаление                                    |
| `expenses`, `deductions` | Траты и вычеты                                                                                                                                                                               |
| `shifts`                 | Смены (`user_id`, `date`)                                                                                                                                                                    |
| `calls`                  | Звонки с Android-устройств (резерв в облаке): пользователь, телефон, контакт, тип (`answered`/`missed`), время, длительность, обработан                                                      |
| `settings`               | Настройки: `order_start`, `order_days`, `bonus`, `bridge_url`, `places`, `holidays`, `send_batch_size` (JSON-карта лимитов по курьерам `{courierId: N}`; отсутствие/0 — все)                 |
| `audit`                  | Журнал действий (последние 300 отдаются через `api.audit`)                                                                                                                                   |
| `geocode_cache`          | Кэш геокодинга (перенесён из SQLite; используется при переносе маршрутов)                                                                                                                    |

Индексы: заказы по адресу, курьеру+дате, дате, `updated_at`; адреса по `updated_at`; траты/вычеты по пользователю+дате; пользователи по хешам токенов; аудит по времени.

Триггеры: на `users`, `districts`, `pumps`, `addresses`, `orders`, `expenses`, `deductions`, `shifts`, `settings` — statement-триггер `rev_trigger`, увеличивающий `meta.rev`; на `meta` — row-триггер, увеличивающий `rev` при изменении любого ключа кроме `rev`.

## Функции `api.*` старой модели (оставлены для совместимости)

Все функции — `SECURITY DEFINER` с `search_path = app, public, pg_temp`, владелец `postgres`. Клиенты 0.2.59+ вызывают только `api.auth_*`, `api.sync_push`, `api.sync_pull`, `api.sync_snapshot_put`, `api.sync_calls`, `api.calls_since`; таблица ниже — прежний интерфейс (сохранён в БД).

| Функция                                                    | Назначение                                                                                                                                                                                                                                                                                                                                                           |
| ---------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `api.health()`                                             | `{"ok":true,"service":"waterdelivery","time":<ms>}`                                                                                                                                                                                                                                                                                                                  |
| `api.login_admin(p_login, p_password)`                     | Проверка пароля, выдача нового токена админа, `{"ok":true,"token":...,"me":...}`                                                                                                                                                                                                                                                                                     |
| `api.request_access(p_name, p_device, p_platform)`         | Заявка по имени; при наличии одобренного не-админа с тем же именем — привязка устройства (auto-bind); возвращает `userId` и `pollToken`                                                                                                                                                                                                                              |
| `api.poll_access(p_user_id, p_poll_token)`                 | Статус заявки; после одобрения выдаёт новый токен и `me`; отклонённая/отозванная — `status: rejected`                                                                                                                                                                                                                                                                |
| `api.snapshot(p_token)`                                    | Полный снимок: `rev`, `serverTime`, `me`, `users` (без удалённых), `districts`, `pumps`, `addresses`, `orders` (кроме доставленных старше 60 дней; с пустой датой — остаются), `expenses`, `deductions`, `shifts`, `settings` (settings + разрешённые ключи meta)                                                                                                    |
| `api.sync(p_token, p_mutations, p_known_rev DEFAULT NULL)` | Применяет массив `[{"entity":..., "data":{...}}]`; при ошибке мутации возвращает `{"ok":false,"error":"<entity>: <причина>"}`, ранее применённые мутации сохраняются; если мутаций не было (или они ничего не изменили) и `p_known_rev = rev`, возвращает `{"ok":true,"unchanged":true,"rev":...}` без сборки снимка; иначе — `{"ok":true,"rev":...,"snapshot":...}` |
| `api.orders_history(p_token)`                              | Все доставленные неудалённые заказы (`admin`, `dispatcher`)                                                                                                                                                                                                                                                                                                          |
| `api.sync_calls(p_token, p_calls)`                         | Загрузка звонков мобильного устройства в `app.calls` (upsert по `id`, доступ для любого авторизованного пользователя); возвращает `{"ok":true,"saved":N}`                                                                                                                                                                                                            |
| `api.admin_requests(p_token)`                              | Заявки `pending` (только `admin`)                                                                                                                                                                                                                                                                                                                                    |
| `api.admin_approve(p_token, p_payload)`                    | Подтверждение заявки/изменение ролей, прав, ставки, куратора (только `admin`); возвращает `rev`                                                                                                                                                                                                                                                                      |
| `api.admin_reject(p_token, p_user_id)`                     | Отклонение заявки (только `admin`)                                                                                                                                                                                                                                                                                                                                   |
| `api.audit(p_token)`                                       | Последние 300 записей журнала (`admin`, `dispatcher`)                                                                                                                                                                                                                                                                                                                |

### Мутации `api.sync`

| `entity`           | Доступ                               | Правила                                                                                                                                                                                                                                     |
| ------------------ | ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `order`            | диспетчер/админ; курьер — свой заказ | LWW по `updatedAt`; нормализация даты на рабочий день; курьер меняет только `status`, `viewedAt`, `deliveredAt`, `payment`, `paymentDetails`, `note`; `assigned` требует курьера; при `sent`/`delivered`/`viewed` заполняются метки времени |
| `address`          | диспетчер/админ                      | LWW; пустой `id` генерируется; телефоны и синонимы — массивы; `defaults` (объект) — известные данные заказа, при отсутствии ключа сохраняется прежний                                                                                       |
| `address_merge`    | диспетчер/админ                      | `{fromId,toId,updatedAt}`: перенос заказов, объединение телефонов/синонимов, старый адрес удаляется                                                                                                                                         |
| `district`, `pump` | диспетчер/админ                      | Проверка непустого названия, upsert                                                                                                                                                                                                         |
| `setting`          | диспетчер/админ                      | Ключи meta и settings; `deposit`/`pump_price` — только админ                                                                                                                                                                                |
| `expense`          | владелец или диспетчер/админ         | Дата по умолчанию — сегодня (Europe/Moscow)                                                                                                                                                                                                 |
| `deduction`        | диспетчер/админ                      | Дата по умолчанию — сегодня                                                                                                                                                                                                                 |
| `shift`            | владелец или диспетчер/админ         | Upsert по `(userId, date)`                                                                                                                                                                                                                  |
| `user`             | диспетчер/админ                      | Диспетчер — только `ratePerBottle`; админ — имя, роли, права, ставка, куратор, статус, удаление                                                                                                                                             |
| `user_create`      | только админ                         | Создаёт одобренного сотрудника; роль `admin` не выдаётся                                                                                                                                                                                    |

## Миграции

- Лежат в `migrations/`, применяются `wd-admin migrate` (SQLx, таблица `_sqlx_migrations`). Файлы миграций после применения не редактировать — только новые.
- В текущем облаке `_sqlx_migrations` содержит только `0001`–`0005`; миграции `0006+` применялись вручную (`psql "$env:DATABASE_URL" -f migrations/<файл>`).
- `0001_init.sql` — расширение, схемы, таблицы, индексы, триггеры, роль `wd_client`, права.
- `0002_api.sql` — JSON-хелперы, бизнес-функции `app.apply_*`, публичные `api.*`, `SECURITY DEFINER` и гранты.
- `0003_fix_rev.sql` — выделение `app.increment_rev()` для триггеров.
- `0004_fix_snapshot.sql` — `api.snapshot(text)` под `SECURITY DEFINER` с проверкой токена.
- `0005_sync_unchanged.sql` — `api.sync(..., p_known_rev)` пропускает сборку полного снимка, если `rev` не изменился и мутаций не было (`unchanged: true`).
- `0006_address_defaults.sql` — колонка `app.addresses.defaults jsonb` (известные данные для автозаполнения заказов), `app.address_json` отдаёт `defaults`, `app.apply_address` сохраняет/обновляет её.
- `0007_admin_access.sql` — `users.admin_password_hash`/`admin_unlocked_until`, функции `api.admin_password_status`/`admin_set_password`/`admin_unlock`, проверка разблокировки для админских API и мутаций, разрешена роль `admin` в `apply_user_create`/`admin_approve`, мягкое удаление и `resetSession` в `apply_user` (очистка токенов).
- `0008_bridge_default.sql` — включение `settings.bridge_url` (Apps Script Web App рабочей Google Таблицы OrderControl) для дублирования заказов из нового приложения в старую таблицу.
- `0009_calls.sql` — таблица `app.calls` и функция `api.sync_calls` для сохранения звонков с мобильных устройств в облачной БД.
- `0010_calls_since.sql` — `api.calls_since` (инкрементальная выдача чужих звонков), `app.snapshot` отдаёт `calls` (последние 500 звонков со всех устройств) только админам и диспетчерам.
- `0011_batch_limit_setting.sql` — разрешает ключ `send_batch_size` в `app.apply_setting` (быстрый лимит показа заказов курьеру; пусто/0 — все заказы).
- `0012_offline_sync.sql` — офлайн-синхронизация: схема `sync` (`users`, `tokens`, `ops`, `op_audience`, `order_index`, `snapshot`), функции `api.auth_login/logout/me/users/create_user/update_user/reset_access`, `api.sync_push/sync_pull/sync_snapshot_put`; `api.sync_calls` и `api.calls_since` переписаны под `sync.tokens` (таблица `app.calls` создаётся при отсутствии); перенос пользователей и начальный снимок из `app.*`. Применена в облаке вручную.
- `0013_non_clients.sql` — `api.sync_push` разрешает настройки `non_clients` (постоянные «не клиенты», список последних 10 цифр номеров) и `non_clients_once` (разовые пропуски звонков). Применена в облаке вручную.
- `0014_bridge_send_phone.sql` — `api.sync_push` разрешает настройку `bridge_send_phone` (отправлять телефон клиента в Google Таблицу; по умолчанию выключено). Применена в облаке вручную.

## ETL из текущей SQLite

`wd-admin import-sqlite --sqlite <path> [--fresh]` переносит `meta`, `users` (роли, права, хеши токенов), `districts`, `pumps`, `addresses`, `orders`, `expenses`, `deductions`, `shifts`, `settings`, `admin_auth`, `audit`, `geocode_cache`, восстанавливает `rev`. При `--fresh` предварительно очищает таблицы. Пароль администратора после `--fresh` задаётся заново: `wd-admin set-admin-password`.

## Бэкапы

- Встроенные бэкапы Amvera: PITR 7 дней + 5 ежедневных копий (восстановление в новый сервис через панель Amvera).
- Собственный дамп: `powershell -ExecutionPolicy Bypass -File scripts\backup-db.ps1` (нужен `pg_dump` версии 17 — установлен в `C:\Program Files\PostgreSQL\17\bin`; PG 16 не умеет дампить сервер 17). Скрипт делает `pg_dump -F c`, проверяет дамп через `pg_restore --list`, пишет журнал `backup.log` и ротирует копии (по умолчанию 14). Ручная команда:
  `pg_dump -h <host> -p 5432 -U postgres -d waterdelivery --sslmode=prefer -F c -f backup_YYYY-MM-DD.dump`
  Восстановление: `pg_restore -h <host> -U postgres -d waterdelivery --sslmode=prefer backup.dump` (в пустую БД; после восстановления — `wd-admin migrate` при необходимости).

## Подключение

- Приложение: `postgresql://wd_client:<пароль>@<host из ~/.config/waterdelivery/amvera-pg.json>:5432/waterdelivery?sslmode=prefer` (пароль в окружении/при сборке/в локальной настройке, не в git).
- Администрирование: то же с пользователем `postgres` (`DATABASE_URL` для `wd-admin`).
