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

## Мобильный интерфейс Android (`MobileApp.vue`, `mobile.css`)

На Android (по `User-Agent`) `main.ts` монтирует отдельный `MobileApp.vue` вместо десктопного `App.vue`; ядро, сервис и данные общие. Никакого drag-and-drop и правого клика — только касания, крупные кнопки (min-height 44px), нижняя навигация и нижние шторки.

- **Вход**: «Сотрудник» (заявка + опрос) / «Администратор» (логин/пароль).
- **Шапка**: пользователь, роль, индикатор «На связи / Нет связи / Очередь», кнопка синхронизации. Тёмная/светлая тема не требуется — мобильный экран светлый, с safe-area под статус-бар и жесты.
- **Диспетчер**: дата (`‹ 22.12.2026 вт ›`, «Сегодня») — дата и день недели всегда в одну строку без переноса, фильтры-чипы по статусу и курьеру, кнопки «Звонки» и «+ Новый заказ», список карточек. Карточка: адрес, статус, бутыли/сумма/оплата/курьер, примечание; кнопки «Назначить» и «Отправить». Нажатие на карточку открывает шторку: выбор курьера чипами (сразу назначает), «Отправить курьеру», «Редактировать», «В новые», «Отменить». Новый заказ/редактирование — шторка с подсказками адресов из базы, количеством, помпами, залогом, оплатой, ценой и примечанием.
- **Курьер**: вкладки «Доставки» и «Касса и смена». Карточки маршрута с номером, адресом, статусом, суммами; кнопки «Принял» (`received`) и «Доставлено» (`delivered`); шторка — оплата, примечание, сохранить. Касса: заказы, бутыли, наличные, безнал, терминал, траты, зарплата, «К сдаче», добавление траты и отметки смены «Загрузился / Закончил».
- **Помощник**: адреса заказов привязанного курьера; касание по карточке ставит/снимает локальную отметку «отнёс» (localStorage по пользователю и дате).
- **Ещё**: профиль, синхронизация, выход; админу — заявки (одобрить/отклонить), сотрудники, ключ Geoapify; диспетчеру — сводка подключения. Админские одобрения идут через `admin_approve` / `admin_reject`.
- **Звонки**: кнопка «Звонки» у диспетчера показывает журнал вызовов из нативного `call_records.db` (`invoke("list_calls")`).
- Сессия и данные — в корневой `client_state.db`; обновление APK поверх сохраняет вход. Проверено на эмуляторе: вход Максима, синхронизация, карточка заказа, назначение курьера касанием (`courier_id` и статус `assigned` в БД), кнопка «Отправить курьеру» в шторке.

- **Прокрутка**: скроллится не `body`, а контейнер `.m-app` (`height: 100dvh; overflow-y: auto`) при `html/body overflow: hidden`; шапка `.m-header` — `position: sticky; top: 0` с непрозрачным фоном и `padding-top: env(safe-area-inset-top)`, поэтому при прокрутке содержимое уходит под шапку и не заезжает под статус-бар/камеру. Снизу учтён `safe-area-inset-bottom` под жесты.

## Android-натив (Tauri Mobile)

- Проект Android: `src-tauri/gen/android` (пакет `ru.ordercontrol.waterdelivery`, `minSdk = 26`); сборка: `npx tauri android build --debug --apk --target aarch64` → `src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk` (строка подключения `wd_client` вшивается через `WD_CLIENT_DATABASE_URL`).
- Rust-плагин `water-native` (`src-tauri/src/water_native.rs`, `.plugin(water_native::init())`) регистрирует Kotlin `WaterNativePlugin`; из JS доступны команды `invoke`: `notify`, `notify_order`, `notify_summary`, `refresh_widgets`, `get_widget_summary`, `get_order_summary`, `check_update`, `download_install_update`, `open_install_permission`, `can_install`, `request_native_permissions`, `get_native_permissions`, `sync_calls`, `list_calls`, `mark_call_processed`.
- **Постоянный фоновый захват звонков** (`native/PhoneStateReceiver.kt`, `CallStore.kt`, `CallLogReader.kt`, `CallSessionStore.kt`, `PhoneNormalizer.kt`, `WorkSchedule.kt`, `ContactLookup.kt`):
  - RINGING→OFFHOOK→IDLE, отвеченный звонок пишется всегда, пропущенный — в рабочее время (будни 08:00–17:00), повторный звонок склеивается с открытой записью; данные в `filesDir/call_records.db`.
  - `CallGuardService.kt` — foreground-сервис (`specialUse`, постоянное уведомление канала `water_call_guard`, `START_STICKY`, перезапуск по `AlarmManager` при `onTaskRemoved`), каждые 60 секунд добирает пропущенные звонки из журнала (`CallStore.catchUp`).
  - `BootReceiver.kt` — автозапуск сервиса и планировщика синхронизации при `BOOT_COMPLETED`, `MY_PACKAGE_REPLACED`, `QUICKBOOT_POWERON`; после загрузки Android сервис работает без запуска приложения (первый запуск после разблокировки экрана).
  - `MainActivity` запускает сервис/планировщик и один раз предлагает исключить приложение из оптимизации батареи (`REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`).
- **Фоновая синхронизация Android** (`sync/SyncWorker.kt`): WorkManager (периодически раз в 15 минут + сразу при старте/загрузке) вызывает JNI-функцию Rust `Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync` (`lib.rs`), которая использует тот же `Client::sync_inner`: читает `client_state.db` (`config.token`, `dbUrlResolved`), шлёт outbox в `api.sync`, обновляет снимок и чистит очередь. JDBC не используется. Для работы `dbUrlResolved` сохраняется Rust-клиентом при подключении к БД.
- Уведомления/виджеты: `native/Notifications.kt` (канал `water_orders`), `native/SnapshotStore.kt`, `widget/OrdersWidgetProvider.kt`, `widget/UnprocessedWidgetProvider.kt` (виджеты читают `client_state.db` → `kv.snapshot`). Rust вызывает `notify_order` курьеру при новом `sent`-заказе и `notify_summary` диспетчеру при новых заказах после синхронизации.
- Автообновление Android: `update/UpdateManager.kt` проверяет GitHub Releases (`MaxKarpyza/waterdelivery`), ищет APK-ассет `WaterDelivery-<версия>.apk`, скачивает и ставит через FileProvider; в интерфейсе Android баннер обновления. Если в релизе нет APK, обновление не предлагается.
- **Проверено на эмуляторе `utopia_api35` (Android 15)**: foreground-сервис запускается, пропущенный звонок сохраняется в `call_records.db`; после перезагрузки и разблокировки `BootReceiver` сам поднимает сервис, WorkManager через JNI обновляет `lastSync`/снимок без запуска приложения, входящий звонок после перезагрузки сохраняется.
- **Важно про путь БД на Android**: Tauri `app_data_dir` — корень данных приложения (`/data/user/0/ru.ordercontrol.waterdelivery`), поэтому UI, фоновый WorkManager и виджеты используют один файл `<dataDir>/client_state.db` (не `files/client_state.db`). Состояние клиента в Rust инициализируется лениво через `OnceLock` по `AppHandle` при первой команде, чтобы на Android не было гонки `setup`/WebView (`state not managed`).
- **Сохранение сессии при обновлениях**: токен, снимок и очередь лежат в `client_state.db` (Android — корень данных приложения, Windows — `%APPDATA%\ru.ordercontrol.waterdelivery`), отдельно от устанавливаемых файлов программы, поэтому обновление APK/установщика не сбрасывает вход. На Android обновление должно ставиться поверх с тем же `applicationId` и той же подписью (debug-сборки на этом ПК подписаны одним debug-ключом; для будущих release-сборок нужен постоянный keystore). Установка через `adb install -r` сохраняет данные; проверено `0.1.8 → 0.1.9` — токен и пользователь сохранились, повторный вход не потребовался.
- **Устойчивость SQLite**: `busy_timeout=5s` при открытии/создании `client_state.db`, `PRAGMA journal_mode=WAL` выполняется отдельно; фронтенд `refresh()` перехватывает ошибки и повторяет опрос каждые 4 секунды, не застревая на экране входа.
- Ограничения: на реальных телефонах (MIUI и др.) автозапуск может требовать разрешения «Автозапуск» в прошивке; release-подпись APK/AAB не настраивалась (по решению заказчика); звонки пока сохраняются локально (без выгрузки в облачную БД).

## Автообновление Windows и ручные релизы

- `tauri-plugin-updater` + `tauri-plugin-process`; endpoint: `https://github.com/maximkarpiza/waterdelivery/releases/latest/download/latest.json`, публичный ключ — в `apps/client/src-tauri/tauri.conf.json` (`plugins.updater.pubkey`), приватный ключ и пароль — в `~/.config/waterdelivery/tauri-updater.key` и `amvera-pg.json` (не в git).
- `bundle.createUpdaterArtifacts: true`; сборка с `TAURI_SIGNING_PRIVATE_KEY`/`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` создаёт `.exe.sig`.
- В интерфейсе при запуске выполняется проверка обновления; при наличии новой версии вверху показывается баннер «Доступно обновление X» с кнопками «Обновить» (скачать, установить, перезапустить) и «Позже». Проверено на копии `0.1.2`: баннер увидел релиз `0.1.3`.
- Ручной релиз: `pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\publish-release.ps1 -Version <версия> -Notes "..."` (сборка Windows, подпись, генерация `latest.json`, `gh release create/upload`). Для Android можно добавить `-ApkPath <путь>` — APK будет приложен как `WaterDelivery-<версия>.apk`. Опубликованы релизы `v0.1.2` и `v0.1.3`.

## Маршруты

- `crates/routing`: геокодер Geoapify→Nominatim, OSRM `/trip`→`/table`+TSP→`/route`, группировка остановов, отбор под загрузку, ETA, приоритет организаций; кэш геокодера в `client_state.db` (`geocode_cache`).
- Команда Tauri `route_plan` берёт заказы и настройки (`city`, `service_min`, `group_radius`, `geoapify_key`) из локального снимка и вызывает планировщик.
- Живая проверка: `cargo run -p wd-routing --example live_check` — три адреса в Донецке, Nominatim + OSRM: `ok=true`, 402 с, 4094 м, ETA 09:02/09:14.
