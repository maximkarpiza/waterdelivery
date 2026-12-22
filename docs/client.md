# Клиент (Tauri 2: Windows и Android)

## Структура

```
apps/client/
  package.json, vite.config.ts, tsconfig.json, index.html
  src/
    App.vue       # интерфейс диспетчера (перенесён с Wails-десктопа, ~5 тыс. строк)
    service.ts    # шим: функции сервиса → Tauri invoke
    main.ts, style.css
    public/fonts/ # шрифты
  src-tauri/
    Cargo.toml, build.rs, tauri.conf.json
    capabilities/default.json
    icons/         # иконки Windows
    src/main.rs, src/lib.rs   # команды Tauri, состояние, локальная SQLite, синхронизация
```

## Команды Tauri (`src-tauri/src/lib.rs`)

| Команда                                  | Аналог старого сервиса | Назначение                                                                                                                         |
| ---------------------------------------- | ---------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| `get_state`                              | `GetState`             | Текущее состояние: `serverUrl`, `hasToken`, `snapshot`, `pendingCount`, `lastSyncAt`, `lastError`                                  |
| `set_server(serverUrl)`                  | `SetServer`            | Сохранить URL подключения (для новой системы — строка PostgreSQL; пустое значение использует `WD_DB_URL` / URL, вшитый при сборке) |
| `request_access(name, device, platform)` | `RequestAccess`        | Заявка на доступ (`api.request_access`)                                                                                            |
| `poll_access(userId, pollToken)`         | `PollAccess`           | Опрос заявки; после одобрения сохраняет токен и синхронизирует снимок                                                              |
| `admin_login_password(login, password)`  | `AdminLoginPassword`   | Вход администратора (`api.login_admin`), сохранение токена, синхронизация                                                          |
| `admin_login(token)`                     | `AdminLogin`           | Вход по токену                                                                                                                     |
| `logout`                                 | `Logout`               | Очистка токена (снимок и очередь остаются)                                                                                         |
| `sync`                                   | `Sync`                 | Отправить outbox (до 500 мутаций) и получить снимок                                                                                |
| `mutate(entity, data)`                   | `Mutate`               | Добавить мутацию в outbox и синхронизировать                                                                                       |
| `mutate_batch(mutationsJson)`            | `MutateBatch`          | Добавить пачку мутаций в outbox и синхронизировать                                                                                 |
| `history`                                | `History`              | Локальный кэш истории доставленных заказов                                                                                         |
| `refresh_history`                        | `RefreshHistory`       | Загрузить историю (`api.orders_history`) и сохранить локально                                                                      |
| `admin_requests`                         | `AdminRequests`        | Заявки `pending`                                                                                                                   |
| `admin_approve(data)`                    | `AdminApprove`         | Подтверждение заявки и синхронизация                                                                                               |
| `admin_reject(userId)`                   | `AdminReject`          | Отклонение заявки и синхронизация                                                                                                  |
| `audit_log`                              | `AuditLog`             | Журнал аудита (`api.audit`)                                                                                                        |
| `route_plan(body)`                       | `RoutePlan`            | Построение маршрута (пока заглушка: перенос геокодинга/OSRM/оптимизации — следующий этап)                                          |

## Локальное состояние и офлайн

- Файл `client_state.db` в каталоге данных приложения (`app_data_dir`, Windows: `%APPDATA%\ru.ordercontrol.waterdelivery\`):
  - `kv(key, value)` — конфиг (`{"dbUrl":..., "token":...}`), снимок (`snapshot`), история (`history`), `lastSync`;
  - `outbox(id, entity, data, created_at)` — очередь мутаций.
- При старте приложение восстанавливает конфиг, снимок и историю из SQLite; интерфейс работает без сети. При наличии токена команды `mutate`/`sync` отправляют очередь в `api.sync`; при ошибке сети/БД мутации остаются в outbox, ошибка показывается в `lastError`.
- Ответ `ok: false` от `api.sync` (например, нарушение прав) сохраняется в `lastError`; мутации не удаляются, пока сервер не подтвердит пачку.
- Токен устройства хранится в локальной SQLite (как в прежнем десктопе). При отзыве доступа сервер вернёт ошибку авторизации.

## Подключение к БД

Порядок выбора строки подключения (`Client::resolved_url`):

1. Значение из настроек, если начинается с `postgres://` или `postgresql://`.
2. Переменная окружения `WD_DB_URL`.
3. Адрес, вшитый при сборке через `WD_CLIENT_DATABASE_URL` (`option_env!`).
4. Иначе — ошибка «не настроено подключение к базе данных».

Для рабочей сборки Windows/Android URL `wd_client` передаётся при сборке через `WD_CLIENT_DATABASE_URL` (не коммитится). Для разработки удобно использовать `WD_DB_URL` в окружении. Текущий экран входа/настроек ещё показывает поле «Адрес сервера» со старым значением по умолчанию — его можно оставить пустым (тогда используется URL из окружения/сборки) или ввести строку PostgreSQL; переименование поля в UI — в списке доработок.

## Интерфейс

- `App.vue` и `style.css` перенесены из Wails-десктопа; импорт сервиса заменён на `./service`.
- Экраны: заказы/канбан, карточка заказа, адреса, районы, касса/траты/вычеты/смены, отчёты, история, пользователи и заявки на доступ, настройки, аудит, маршрут.
- Адаптация под телефон/планшет и Android-навигация — при подключении Tauri Mobile.

## Android (следующий этап)

- `tauri android init` в `apps/client`, сборка APK из той же кодовой базы.
- Kotlin-плагины Tauri Mobile (перенос из старого `android/`):
  - перехват звонков (`PhoneStateReceiver`, `CallSync`, `CallRules`), журнал вызовов, контакты;
  - уведомления о новых заказах, фоновая синхронизация (WorkManager/foreground service);
  - виджеты `OrdersWidgetProvider` и `UnprocessedWidgetProvider`;
  - автообновление APK через GitHub Releases (`REQUEST_INSTALL_PACKAGES`, `FileProvider`).
- Проверка на реальных устройствах (включая MIUI): разрешения, звонки, фон, установка обновлений.
