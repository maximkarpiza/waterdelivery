# База данных: Amvera Managed PostgreSQL

## Инстанс

- Сервис Amvera: `waterdelivery-db`, регион `msk1` (Москва), тип CNPG, тариф «Начальный» (ID 15), PostgreSQL 17.5 (`ghcr.io/cloudnative-pg/postgresql:17.5`), 1 инстанс, диск 5 ГБ (VOLUME ID 17), суперпользователь включён, PITR/ежедневные бэкапы Amvera (хранение 5 копий).
- Внешний домен: `<host из ~/.config/waterdelivery/amvera-pg.json>`, порт 5432, TLS (`sslmode=prefer`; `verify-full` внешним доменом не поддерживается).
- База: `waterdelivery`. Владелец/администратор: `postgres` (суперпользователь, только для `wd-admin`). Роль приложения: `wd_client` (LOGIN, без прав на таблицы, только `EXECUTE` на `api.*`).
- Пароли и строка подключения: `~/.config/waterdelivery/amvera-pg.json` (вне репозитория).

## Схемы и таблицы

Схема `app` (таблицы, доступ только у владельца):

| Таблица                  | Назначение                                                                                                                                                |
| ------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `meta`                   | Служебные значения: `rev`, `tariffs`, `deposit`, `pump_price`, `city`, `service_min`, `group_radius`, `default_rate`, `geoapify_key`                      |
| `admin_auth`             | Логин/пароль администратора (bcrypt-хеш `pgcrypto`)                                                                                                       |
| `users`                  | Сотрудники: роли `text[]`, права `jsonb`, ставка, курьер, статус, `token_hash`, `poll_token_hash`, устройство, платформа, даты                            |
| `districts`, `pumps`     | Справочники районов и помп                                                                                                                                |
| `addresses`              | Адреса: канонический, район, индивидуальная цена, организация/постоянный, заметки, баланс, телефоны и синонимы (`jsonb`)                                  |
| `orders`                 | Заказы: адрес, район, телефон, оплата, дата доставки, вид, бутыли, помпы, сумма, цена, залог, курьер, `route_seq`, статус, метки времени, мягкое удаление |
| `expenses`, `deductions` | Траты и вычеты                                                                                                                                            |
| `shifts`                 | Смены (`user_id`, `date`)                                                                                                                                 |
| `settings`               | Настройки: `order_start`, `order_days`, `bonus`, `bridge_url`, `places`, `holidays`                                                                       |
| `audit`                  | Журнал действий (последние 300 отдаются через `api.audit`)                                                                                                |
| `geocode_cache`          | Кэш геокодинга (перенесён из SQLite; используется при переносе маршрутов)                                                                                 |

Индексы: заказы по адресу, курьеру+дате, дате, `updated_at`; адреса по `updated_at`; траты/вычеты по пользователю+дате; пользователи по хешам токенов; аудит по времени.

Триггеры: на `users`, `districts`, `pumps`, `addresses`, `orders`, `expenses`, `deductions`, `shifts`, `settings` — statement-триггер `rev_trigger`, увеличивающий `meta.rev`; на `meta` — row-триггер, увеличивающий `rev` при изменении любого ключа кроме `rev`.

## Функции `api.*` (единственный интерфейс для приложения)

Все функции — `SECURITY DEFINER` с `search_path = app, public, pg_temp`, владелец `postgres`.

| Функция                                                    | Назначение                                                                                                                                                                                                                                                                                                                                                           |
| ---------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `api.health()`                                             | `{"ok":true,"service":"waterdelivery","time":<ms>}`                                                                                                                                                                                                                                                                                                                  |
| `api.login_admin(p_login, p_password)`                     | Проверка пароля, выдача нового токена админа, `{"ok":true,"token":...,"me":...}`                                                                                                                                                                                                                                                                                     |
| `api.request_access(p_name, p_device, p_platform)`         | Заявка по имени; при наличии одобренного не-админа с тем же именем — привязка устройства (auto-bind); возвращает `userId` и `pollToken`                                                                                                                                                                                                                              |
| `api.poll_access(p_user_id, p_poll_token)`                 | Статус заявки; после одобрения выдаёт новый токен и `me`; отклонённая/отозванная — `status: rejected`                                                                                                                                                                                                                                                                |
| `api.snapshot(p_token)`                                    | Полный снимок: `rev`, `serverTime`, `me`, `users` (без удалённых), `districts`, `pumps`, `addresses`, `orders` (кроме доставленных старше 60 дней; с пустой датой — остаются), `expenses`, `deductions`, `shifts`, `settings` (settings + разрешённые ключи meta)                                                                                                    |
| `api.sync(p_token, p_mutations, p_known_rev DEFAULT NULL)` | Применяет массив `[{"entity":..., "data":{...}}]`; при ошибке мутации возвращает `{"ok":false,"error":"<entity>: <причина>"}`, ранее применённые мутации сохраняются; если мутаций не было (или они ничего не изменили) и `p_known_rev = rev`, возвращает `{"ok":true,"unchanged":true,"rev":...}` без сборки снимка; иначе — `{"ok":true,"rev":...,"snapshot":...}` |
| `api.orders_history(p_token)`                              | Все доставленные неудалённые заказы (`admin`, `dispatcher`)                                                                                                                                                                                                                                                                                                          |
| `api.admin_requests(p_token)`                              | Заявки `pending` (только `admin`)                                                                                                                                                                                                                                                                                                                                    |
| `api.admin_approve(p_token, p_payload)`                    | Подтверждение заявки/изменение ролей, прав, ставки, куратора (только `admin`); возвращает `rev`                                                                                                                                                                                                                                                                      |
| `api.admin_reject(p_token, p_user_id)`                     | Отклонение заявки (только `admin`)                                                                                                                                                                                                                                                                                                                                   |
| `api.audit(p_token)`                                       | Последние 300 записей журнала (`admin`, `dispatcher`)                                                                                                                                                                                                                                                                                                                |

### Мутации `api.sync`

| `entity`           | Доступ                               | Правила                                                                                                                                                                                                                                     |
| ------------------ | ------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `order`            | диспетчер/админ; курьер — свой заказ | LWW по `updatedAt`; нормализация даты на рабочий день; курьер меняет только `status`, `viewedAt`, `deliveredAt`, `payment`, `paymentDetails`, `note`; `assigned` требует курьера; при `sent`/`delivered`/`viewed` заполняются метки времени |
| `address`          | диспетчер/админ                      | LWW; пустой `id` генерируется; телефоны и синонимы — массивы                                                                                                                                                                                |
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
- `0001_init.sql` — расширение, схемы, таблицы, индексы, триггеры, роль `wd_client`, права.
- `0002_api.sql` — JSON-хелперы, бизнес-функции `app.apply_*`, публичные `api.*`, `SECURITY DEFINER` и гранты.
- `0003_fix_rev.sql` — выделение `app.increment_rev()` для триггеров.
- `0004_fix_snapshot.sql` — `api.snapshot(text)` под `SECURITY DEFINER` с проверкой токена.
- `0005_sync_unchanged.sql` — `api.sync(..., p_known_rev)` пропускает сборку полного снимка, если `rev` не изменился и мутаций не было (`unchanged: true`).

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
