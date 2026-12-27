# Клиент WaterDelivery (Rust + Tauri 2, Windows и Android)

## Структура

```
src-tauri/src/
  main.rs            точка входа
  lib.rs             Tauri setup, плагин water-native, команда wd_api, фоновый синк, JNI NativeSync_sync
  client.rs          Client: конфиг, состояние, вход/выход, sync_journal, enqueue_mutation, mutate_user, история, аудит
  ops.rs             применение операций журнала, патчи, LWW, история заказов, слияние адресов
  cloud.rs           sqlx-вызовы api.*, выбор URL (.amvera.dev/.amvera.tech), пул, ошибки
  store.rs           SQLite-схема и kv-хелперы
  calls.rs           черновики звонков, auto_orders_from_calls, sync_calls, sync_shared_calls, calls_cache
  bridge.rs          Google-мост заказов (Android)
  native.rs          Tauri-плагин water-native (Android), уведомления/виджеты из Rust
  update.rs          обновление Windows (GitHub Releases, докачка, установка)
  autoroute.rs       авто-маршрут заказов (вместе с crates/routing)
  routesort/         планировщик «Маршруты» (порт internal/routesort)
src/                 React + TypeScript
  api.ts, logic.ts, store.tsx, ui.tsx, OrderForm.tsx, OrderModal.tsx, Auth.tsx
  desktop/           DesktopApp, OrdersBoard, AddressesPage, MoneyPages (касса/отчёты), RoutesPage, MiscPages (звонки/история/аудит), StaffPage, SettingsPage
  mobile/MobileApp.tsx
  devMock.ts         мок бэкенда для браузера (вне Tauri)
src-tauri/gen/android/   Android-проект (Kotlin-натив: native, sync, update, widget, WaterNativePlugin)
crates/routing/          геокодер Geoapify→Nominatim, OSRM, TSP, планировщик рейса
```

## Каталог данных

- Windows: `%APPDATA%\ru.ordercontrol.waterdelivery` (совпадает с Go-версией);
- Android: `/data/user/0/ru.ordercontrol.waterdelivery` (= `context.dataDir`, совпадает с Go и Kotlin);
- переопределение: переменная окружения `WD_DATA_DIR`.

## Команда `wd_api`

Фронтенд вызывает `invoke("wd_api", { method, args })`; Rust возвращает JSON-значение (не строку). Ошибки бизнес-логики приходят как `{ok:false,error}` или в `state.lastError`.

| method                                                                                                                                                                                                            | args                      | результат                                                                                                                         |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| `get_state`                                                                                                                                                                                                       | —                         | `State`: `serverUrl, hasToken, snapshot, pendingCount, lastSyncAt, lastError, callDrafts, draftsRev`                              |
| `get_state_stamp`                                                                                                                                                                                                 | —                         | лёгкая метка: `hasToken, pendingCount, lastSyncAt, lastError, snapLen, snapHash (FNV-64), draftsRev`                              |
| `set_server`                                                                                                                                                                                                      | `url`                     | `State`                                                                                                                           |
| `login`                                                                                                                                                                                                           | `login, password`         | `{ok:true, state}` или `{ok:false,error}`; при смене токена локальные данные и очередь очищаются; сразу выполняется синхронизация |
| `logout`                                                                                                                                                                                                          | —                         | `State` (токен обнулён, `api.auth_logout` с таймаутом 3 с)                                                                        |
| `sync`                                                                                                                                                                                                            | —                         | `State`                                                                                                                           |
| `mutate`                                                                                                                                                                                                          | `entity, data`            | `State`; для `user`/`user_create` — вызов `api.auth_*`; иначе `outbox_ops` + синхронизация                                        |
| `mutate_batch`                                                                                                                                                                                                    | `[{entity,data}]`         | `State`; ошибка enqueue прерывает пакет                                                                                           |
| `history`, `refresh_history`                                                                                                                                                                                      | —                         | `{ok, orders}` (доставленные, локально)                                                                                           |
| `audit_log`                                                                                                                                                                                                       | —                         | `{ok, audit}` (последние 300 записей `local_audit`)                                                                               |
| `refresh_calls`                                                                                                                                                                                                   | —                         | `State` (форс `api.calls_since`)                                                                                                  |
| `send_call_draft`, `send_all_call_drafts`, `update_call_draft`, `copy_call_draft`, `delete_call_draft`                                                                                                            | id / data                 | `State`                                                                                                                           |
| `route_plan`                                                                                                                                                                                                      | JSON-строка `PlanRequest` | `PlanResult` авто-маршрута                                                                                                        |
| `rs_preview`, `rs_list_synonyms`, `rs_save_synonym`, `rs_update_synonym`, `rs_delete_synonym`, `rs_suggest`, `rs_suggest_fast`, `rs_sort`, `rs_plan_run`, `rs_reorder_run`, `rs_get_settings`, `rs_save_settings` | см. модели RouteSort      | JSON-модели RouteSort                                                                                                             |
| `check_update`, `start_update_download`, `update_progress`, `install_downloaded_update`                                                                                                                           | info                      | обновление Windows; на Android `check_update`/`start_update_download` проксируются в натив                                        |
| `native`                                                                                                                                                                                                          | `command, payload`        | вызов Android-плагина `water-native`                                                                                              |
| `app_info`                                                                                                                                                                                                        | —                         | `{version, platform, dataDir}`                                                                                                    |

## Синхронизация журнала

- Фон: первый запуск через 0,5 с, далее каждые 30 с при наличии токена; ручная кнопка «Синхронизировать» (минимум 600 мс индикации).
- `sync_journal`: `auto_orders_from_calls` → `api.sync_push` (до 500 операций; принятые и отклонённые удаляются из `outbox_ops`, текст отказа → `lastError`) → `api.sync_pull` страницами по 500 (снимок при bootstrap/устаревшем курсоре, иначе операции с `seq > appliedSeq`; локальный аудит пишется в `local_audit`) → актуальные `me/users/serverTime` → `rev = applied` → сохранение `kv.snapshot`, `appliedSeq`, `lastSync` → `autoCallLastID` (если пуст) → суточный снимок (только Windows, admin/dispatcher) → уведомления Android → Google-мост заказов (Android) → `sync_calls` → `sync_shared_calls` → обновление виджетов.
- Ответ «требуется авторизация» сбрасывает токен и ставит `lastError = "доступ отозван или устарел, войдите заново"`.
- Локальный аудит: `create/update/delete/merge/save` по сущностям (заказы, адреса, слияние, районы, помпы, траты, вычеты, смены, настройки).

## Интерфейс Windows

- Вход: `AuthScreen` (сегмент «Сотрудник / Администратор», оба входа — `login`), переключатель темы, бренд-панель «Водовоз».
- Оболочка `DesktopApp`: сайдбар с разделами «Работа» (Заказы, Маршруты, Звонки, Адреса), «Деньги» (Касса и зарплата, Отчёты, История), «Команда» (Сотрудники, Аудит), внизу «Настройки», карточка синхронизации, пользователь и выход. Топбар: заголовок, подсказка, «Синхронизировать», тема.
- **Заказы** (`OrdersBoard`): лента рабочих дней (10 вперёд + активный, счётчики, календарь), поиск, «По районам», «По району…», «Авто-маршрут», «Новый заказ». Канбан: «Новые заказы» + курьеры с `permissions.kanban !== false` (пустые скрыты, при перетаскивании показываются все). Статистика столбика, инструменты: отправить назначенные, лимит показа (`send_batch_size`), сортировка по районам, выделить столбик. Карточка: адрес, бутыли, сумма/«безнал», район, теги, примечание, статус-бейдж, телефон, цена за бутыль, `#routeSeq`, чекбокс, кнопка «→» (меню передачи), контекстное меню (правый клик). Drag&drop HTML5: одиночный и групповой, вставка перед карточкой (синяя линия), автопрокрутка у краёв, плавающая панель «Передать». Мультивыбор: чекбокс, Ctrl/Cmd-клик, Shift-диапазон, «Выделить весь столбик», «По району…». Панель выбранных: курьер (передать), «Отправить», «Доставлено», «Вернуть», «На день», «По районам», «Отменить», «Удалить», «Снять».
- **Карточка заказа** (`OrderModal`): состав, сумма, теги, телефон (копировать в Windows / позвонить в Android, право `show_phone`), курьер (Select), оплата/детали/примечание с быстрым сохранением, быстрые статусы (просмотрено/принял/доставлено/отменить/удалить), действия курьера (принял/просмотрено/доставлено/вернуть/↑↓), «Контакт — не клиент» (разово/навсегда), история изменений, временные метки.
- **Форма заказа** (`OrderForm`): адрес с подсказками и автозаполнением (`knownDefaultsForAddress`: defaults → прошлый заказ → карточка адреса → последний звонок), район (по частоте использования), курьер, быстрые даты («Сегодня/Завтра/Послезавтра» с пропуском воскресений/праздников) и календарь, кнопки 1…N, бутыли, оплата, вид (вода/обмен/только помпа), помпы, залог, цена за бутыль (крестик сброса), детали оплаты, сумма, примечание, организация, «Контакт» (чекбокс «Нужен номер» всегда виден; телефон и последний звонок сворачиваются). Сохранение обновляет `defaults` адреса пакетом `order + address`.
- **Адреса**: список с поиском, карточка (canonical, телефоны, синонимы, район, цена, примечание, организация), удаление, объединение дублей (по одинаковому адресу/общему телефону, ручной выбор), районы (добавить/переименовать/удалить).
- **Касса и зарплата**: дата, курьер, 8 показателей (заказы, бутыли, наличные, безнал, терминал, траты, зарплата, «К сдаче»), смена (открыть/закрыть), траты и вычеты (добавить/удалить), доставленные заказы, сводка по всем курьерам.
- **Отчёты**: день/неделя/месяц, 5 показателей, столбчатый график по дням, таблицы по курьерам и районам с долями.
- **Маршруты** (`RoutesPage`): параметры рейса (дата, курьер, начало/конец из `settings.places`, загрузка, город, радиус, возврат), выбор заказов дня (new/assigned, фильтр по курьеру), «Построить рейс» (`rs_plan_run`), список рейсов (остановы, плечи, ↑/↓ → `rs_reorder_run`, «Уточнить» → `rs_suggest_fast` + `rs_suggest` → `rs_save_synonym` + обновление `addressText` заказа), карта Leaflet (полилинии, пины старта/финиша/остановов, tooltip), «Применить» (batch: `courierId`, `routeSeq`, `status = assigned`).
- **Звонки**: общая история (`snap.calls`), поиск, фильтр необработанных пропущенных, обновление (`refresh_calls`).
- **История**: `refresh_history`, фильтры по периоду и поиску, сумма/бутыли.
- **Сотрудники**: карточки (без `u-admin`), роли, ставка, логин, права, привязка помощника; админ создаёт/редактирует/сбрасывает доступ/удаляет/выдаёт админа; диспетчер меняет только ставку.
- **Аудит**: локальный журнал с фильтром по сущности.
- **Настройки**: тарифы (строки min/max/price), залог и помпа (только админ), город/сервис/радиус/ключ Geoapify, праздники (даты YYYY-MM-DD), места старта/финиша, мост `bridge_url` (для Android), тема, обновление Windows (проверка, скачивание с прогрессом и докачкой, установка), сервер и аккаунт.

## Интерфейс Android (`MobileApp`)

- Каркас: липкая шапка (имя, статус синхронизации, кнопка), баннер обновления, прокручиваемая область, фиксированная нижняя навигация, safe-area, тёмная/светлая/системная тема.
- Роли/вкладки: диспетчер/админ — «Звонки» (первая, бейдж черновиков), «Заказы»; курьер — «Доставки», «Касса»; помощник — «Помощник»; всегда «Ещё». Последняя вкладка запоминается (`wd-active-tab:<id>`).
- «Звонки»: черновики (`callDrafts`), «Отправить все», карточки с действиями «Отправить / Изменить / Копировать / Удалить».
- «Заказы»: панель даты (стрелки, «Сегодня»), фильтры статуса/курьера, «Звонки», «глаз» (лимит показа), «Новый заказ»; ветки «Новые» и курьеров (сворачиваемые, `wd-collapsed-branches:<id>`, аватар, остановки/бутыли, прогресс), строки с номером, статусом, метой, тегами, заметкой и круглой кнопкой (отправить/напомнить/назначить/доставлено).
- «Доставки»: сводка маршрута, лента-таймлайн, ↑/↓, круглая кнопка «Доставлено», доставленные приглушены; партии `send_batch_size`.
- «Касса»: 8 плиток и «+ Трата».
- «Помощник»: отметки в `localStorage` (`wd-helper-<uid>-<date>`).
- «Ещё»: профиль, синхронизация, выход, тема, принудительное обновление APK, администрирование (сотрудники, ключ Geoapify), «Подключение», выход.
- Шторы: карточка заказа (телефон/звонок, распределение, действия курьера, оплата/примечание, «не клиент», история), форма заказа/черновика (та же `OrderForm`), журнал звонков (локальные + общие, «Заказ принят», «Удалить», «Позвонить»), лимит показа, трата, сотрудник.
- Нативные вызовы: `requestNativePermissions` при запуске, `checkUpdate` (обычный и `force`), `downloadAndInstallUpdate`, `openInstallPermission`, `listCalls`, `markCallProcessed`, `deleteCall`, `dial`, `setTheme`.

## Android-натив (`src-tauri/gen/android`)

- Пакет `ru.ordercontrol.waterdelivery`, `minSdk 26`, `targetSdk 36`; `MainActivity : TauriActivity` вызывает `NativeLifecycle.onCreate/onResume/onRequestPermissionsResult`.
- `WaterNativePlugin` (`@TauriPlugin`, регистрируется в Rust `native::init()` как `water-native`): `showNotification`, `showOrderNotification`, `showSummaryNotification`, `refreshWidgets`, `getWidgetSummary`, `getOrderSummary`, `checkUpdate`, `downloadAndInstallUpdate`, `openInstallPermission`, `canInstall`, `requestNativePermissions` (+ `@PermissionCallback`), `getNativePermissions`, `syncCalls`, `listCalls`, `markCallProcessed`, `deleteCall`, `setTheme`, `dial`, `appInfo`.
- `native/`: `PhoneStateReceiver` (RINGING/OFFHOOK/IDLE), `CallSessionStore`, `CallStore` (`files/call_records.db`, дедупликация, перезвоны ≥ 10 с, `markProcessed`, `delete`, `refreshNames`), `CallLogReader`, `ContactLookup`, `PhoneNormalizer`, `WorkSchedule`, `Notifications` (канал `water_orders_v2`, звук `raw/water_notify.ogg`, иконка `ic_stat_water`), `SnapshotStore` (читает `kv.snapshot` из `client_state.db` кусками по 512 КиБ), `BootReceiver`, `NativeLifecycle`.
- `sync/SyncWorker.kt`: WorkManager раз в 15 минут (сеть) и немедленная задача после звонка; перед JNI — `CallStore.catchUp(7 дней)` и `refreshNames`; `NativeSync.sync(dataDir)` → JNI `Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync` в `libwaterdelivery_lib.so`; после успеха — `WidgetRefresh.updateAllSync`.
- `widget/`: `OrdersWidgetProvider` (1×1 «Мои заказы»), `UnprocessedWidgetProvider` (2×2 «Звонки за сегодня» — новые/в доставке/доставлено), `WidgetRefresh`.
- `update/UpdateManager.kt` + `ApkInstaller`: проверка GitHub Releases (`maximkarpiza/waterdelivery`), сравнение версий, `force`, скачивание APK `WaterDelivery-<версия>.apk` в `filesDir/updates`, установка через FileProvider с UI-потока Activity, разрешение «неизвестные источники».
- Сборка: см. `docs/development.md`.
