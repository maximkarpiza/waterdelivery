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

| Команда                                  | Аналог старого сервиса | Назначение                                                                                                                                                               |
| ---------------------------------------- | ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `get_state`                              | `GetState`             | Текущее состояние: `serverUrl`, `hasToken`, `snapshot`, `pendingCount`, `lastSyncAt`, `lastError`                                                                        |
| `set_server(serverUrl)`                  | `SetServer`            | Сохранить URL подключения (для новой системы — строка PostgreSQL; пустое значение использует `WD_DB_URL` / URL, вшитый при сборке)                                       |
| `request_access(name, device, platform)` | `RequestAccess`        | Заявка на доступ (`api.request_access`)                                                                                                                                  |
| `poll_access(userId, pollToken)`         | `PollAccess`           | Опрос заявки; после одобрения сохраняет токен и синхронизирует снимок                                                                                                    |
| `admin_login_password(login, password)`  | `AdminLoginPassword`   | Вход администратора (`api.login_admin`), сохранение токена, синхронизация                                                                                                |
| `admin_login(token)`                     | `AdminLogin`           | Вход по токену                                                                                                                                                           |
| `logout`                                 | `Logout`               | Очистка токена (снимок и очередь остаются)                                                                                                                               |
| `sync`                                   | `Sync`                 | Отправить outbox (до 500 мутаций) и получить снимок                                                                                                                      |
| `mutate(entity, data)`                   | `Mutate`               | Добавить мутацию в outbox и синхронизировать                                                                                                                             |
| `mutate_batch(mutationsJson)`            | `MutateBatch`          | Добавить пачку мутаций в outbox и синхронизировать                                                                                                                       |
| `history`                                | `History`              | Локальный кэш истории доставленных заказов                                                                                                                               |
| `refresh_history`                        | `RefreshHistory`       | Загрузить историю (`api.orders_history`) и сохранить локально                                                                                                            |
| `admin_requests`                         | `AdminRequests`        | Заявки `pending`                                                                                                                                                         |
| `admin_approve(data)`                    | `AdminApprove`         | Подтверждение заявки и синхронизация                                                                                                                                     |
| `admin_reject(userId)`                   | `AdminReject`          | Отклонение заявки и синхронизация                                                                                                                                        |
| `audit_log`                              | `AuditLog`             | Журнал аудита (`api.audit`)                                                                                                                                              |
| `route_plan(body)`                       | `RoutePlan`            | Построение маршрута (`crates/routing`): заказы и настройки из локального снимка, геокодер Geoapify→Nominatim с кэшем в `client_state.db`, OSRM/`TSP + 2-opt/Or-opt`, ETA |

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

- `App.vue` и `style.css` перенесены из Wails-десктопа; импорт сервиса заменён на `./service`. Поверх подключён `redesign.css` — упрощённая оболочка (v0.1.1):
  - **Вход**: один компактный экран с переключателем «Сотрудник / Администратор»; поле подключения к БД скрыто в раскрывающемся блоке «Настройки подключения».
  - **Навигация**: левая боковая панель (Заказы, Адреса, Касса, Отчёты, Заявки, Настройки), внизу — индикатор синхронизации (клик = синхронизировать) и пользователь с кнопкой выхода. На узких экранах панель становится верхней строкой.
  - **Заказы**: шапка с датой/количеством и двумя действиями («Маршрут», «+ Новый заказ»), поиск, канбан; карточки показывают только адрес, бутыли, сумму, район, заметку и короткие метки (обмен/помпа). Пустые колонки курьеров скрыты, пока нет заказов или перетаскивания; в пустой день выводится одна спокойная заглушка. Дни — компактной полосой под канбаном.
  - Остальные разделы (адреса, касса, отчёты, заявки, настройки, модалки) используют прежнюю логику, но приведены к новым отступам, типографике и спокойным границам.
- Во вкладках «Касса», «Отчёты», «Заявки», «Настройки», «Адреса» логика прежняя; настройки приведены к спокойному виду: редко используемые блоки («Подключение к базе», «Адреса старта и финиша», «Карты», «Нерабочие дни», «Оформление») свёрнуты в раскрывающиеся секции, убраны выбор 10 акцентных цветов и поле устаревшего моста в Google Таблицу; в карточке заказа секции отделены тонкими линиями.
- Фоновая синхронизация: при запуске приложения (через 0.5 с) и далее каждые 30 секунд при наличии токена выполняется `sync_inner` (очередь + снимок).
- Экраны: заказы/канбан, карточка заказа, адреса, районы, касса/траты/вычеты/смены, отчёты, история, пользователи и заявки на доступ, настройки, аудит, маршрут.
- Адаптация под телефон/планшет и Android-навигация — при дальнейшей доработке Tauri Mobile.

## Android-натив (Tauri Mobile)

- Проект Android: `src-tauri/gen/android` (пакет `ru.ordercontrol.waterdelivery`); сборка: `npx tauri android build --debug --apk --target aarch64` → `src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk` (строка подключения `wd_client` вшивается через `WD_CLIENT_DATABASE_URL`).
- Rust-плагин `water-native` (`src-tauri/src/water_native.rs`, `.plugin(water_native::init())`) регистрирует Kotlin `WaterNativePlugin`; из JS доступны команды `invoke`: `notify`, `notify_order`, `notify_summary`, `refresh_widgets`, `get_widget_summary`, `get_order_summary`, `check_update`, `download_install_update`, `open_install_permission`, `can_install`, `request_native_permissions`, `get_native_permissions`, `sync_calls`, `list_calls`, `mark_call_processed`.
- Kotlin-модули (`gen/android/app/src/main/java/ru/ordercontrol/waterdelivery/`):
  - `native/PhoneStateReceiver.kt`, `CallStore.kt`, `CallLogReader.kt`, `CallSessionStore.kt`, `PhoneNormalizer.kt`, `WorkSchedule.kt`, `ContactLookup.kt` — перехват звонков RINGING→OFFHOOK→IDLE, журнал вызовов/контакты, локальная SQLite `filesDir/call_records.db`; отвеченный звонок пишется всегда, пропущенный — в рабочее время (будни 08:00–17:00), повторный звонок склеивается с открытой записью.
  - `native/Notifications.kt` — канал `water_orders`, уведомления о новых заказах/сводке. Rust сам вызывает `notify_order` курьеру при появлении нового `sent`-заказа и `notify_summary` диспетчеру при новых заказах после синхронизации.
  - `native/SnapshotStore.kt`, `widget/OrdersWidgetProvider.kt`, `widget/UnprocessedWidgetProvider.kt` — два виджета (1×1 заказ и 2×2 счётчик), читают `client_state.db` (`kv.snapshot`); обновляются после синхронизации и `onResume`.
  - `update/UpdateManager.kt` — проверка GitHub Releases (`MaxKarpyza/waterdelivery`), скачивание APK с проверкой версии, установка через FileProvider (`REQUEST_INSTALL_PACKAGES`); в интерфейсе Android при запуске выполняется проверка и показывается баннер «Доступно обновление» с кнопкой «Обновить».
  - `request_native_permissions` запрашивает `READ_PHONE_STATE`, `READ_CALL_LOG`, `READ_CONTACTS`, `POST_NOTIFICATIONS` и др. при запуске Android-приложения.
- Ограничения: на реальном устройстве/эмуляторе пока не проверялись вызовы, разрешения, виджеты и установка APK (нужен подключённый телефон); автозапуск фоновой синхронизации при закрытом приложении (WorkManager/foreground service) ещё не реализован — синхронизация идёт при открытом приложении и раз в 30 секунд.
