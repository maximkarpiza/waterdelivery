# Android-натив в Go+Wails-версии WaterDelivery — отчёт для переноса на Rust + Tauri 2

Дата исследования: 2026-12-27.
Источник: `C:\projects\waterdelivery-go` (не изменялся).
Целевой проект: `C:\projects\waterdelivery-rust`.

Отчёт описывает проектную часть `build/android`, связанный Go-код и точки, которые нужно воспроизвести или осознанно заменить в Tauri 2. В Tauri-части учтены актуальные требования Tauri 2 к Android-плагинам, JNI и путям (проверено по документации и исходникам Tauri).

---

## 0. Краткая карта и общая архитектура

| Слой               | Файлы Go-проекта                                                                                                                   | Роль                                                                                                       |
| ------------------ | ---------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| Android-проект     | `build/android/app/build.gradle`, `build/android/Taskfile.yml`, `build/android/settings.gradle`, `build/android/gradle.properties` | Gradle-сборка APK/AAB, упаковка `libwails.so`                                                              |
| Wails-обвязка      | `build/android/app/src/main/java/com/wails/app/*.java`, `build/android/gen/main_android.gen.go`, `build/android/overlay.json`      | WebView, Wails JS↔Go, системные события, foreground-service Wails, камера/файлы/локация                    |
| Собственный натив  | `build/android/app/src/main/java/ru/ordercontrol/waterdelivery/**`                                                                 | `WaterNativeBridge`, звонки, контакты, уведомления, виджеты, WorkManager, обновление APK                   |
| Манифест и ресурсы | `app/src/main/AndroidManifest.xml`, `app/src/main/res/**`                                                                          | Разрешения, компоненты, layout/widget-ресурсы, звук, иконки                                                |
| JS-обвязка         | `frontend/src/native.ts`, `frontend/src/service.ts`, `frontend/src/MobileApp.vue`, `frontend/src/main.ts`                          | Вызовы `window.WaterNative`, уведомления/виджеты после нового снимка                                       |
| Go-ядро Android    | `android_sync.go`, `bridge_android.go`, `bridge.go`, `call_orders.go`, `calls.go`, `service.go`, `sync_journal.go`, `main.go`      | То же ядро, что на Windows, плюс JNI-вход для WorkManager, чтение `call_records.db`, мост в Google Таблицу |
| Прочее             | `update.go`, `routesort_service.go`, `docs/client.md`, `docs/development.md`, `scripts/publish-release.ps1`                        | Windows-only обновление, RouteSort (на Android отключён), документация и публикация                        |

Поток данных в Go-версии:

```
Android OS
  ├─ PhoneStateReceiver ──> CallSessionStore (SharedPreferences) ──> CallStore ──> filesDir/call_records.db
  │        │                                                           │
  │        └─ SyncScheduler.scheduleCallOrder()                         └─ SyncScheduler.schedule()
  ├─ BootReceiver ──> catchUp(7 дней) + schedule()/scheduleCallOrder()
  └─ MainActivity (Wails)
        ├─ addJavascriptInterface(WaterNativeBridge, "WaterNative")  <── JS: window.WaterNative.*
        ├─ NativeLifecycle.onCreate/onResume/onPermissionsResult ──> catchUp(7 дней), refreshNames, widgets
        └─ Wails WebView ── JS onSnapshotApplied() ──> refreshWidgets / showOrderNotification / showSummaryNotification
                                     │
WorkManager SyncWorker ── JNI NativeSync.sync(context.dataDir) ──> libwails.so (Go newService(dir,false).syncLocked())
                                     │
                                     └─ Go читает dataDir/call_records.db, client_state.db, синкает PG, создаёт call_drafts, шлёт Google-мост
WidgetRefresh.updateAllSync() ── читает kv.snapshot из client_state.db ──> OrdersWidget + UnprocessedWidget
```

> **Критично (баг/несоответствие путей, найден при анализе исходников).**
> Kotlin-класс `CallStore` открывает `File(context.filesDir, "call_records.db")`, то есть на устройстве это
> `/data/user/0/ru.ordercontrol.waterdelivery/files/call_records.db`.
> Go-код (`call_orders.go:62`, `calls.go:111`) читает `filepath.Join(dataDir, "call_records.db")`, где `dataDir` — это
> `/data/user/0/ru.ordercontrol.waterdelivery` (из `android_sync.go` ему передаётся `applicationContext.dataDir.absolutePath`, а на переднем плане `main.go` жёстко использует `/data/user/0/ru.ordercontrol.waterdelivery`).
> То есть Go ищет `.../call_records.db` в корне dataDir, а Kotlin пишет в `.../files/call_records.db`. Тесты Go (`call_orders_test.go`, `calls_test.go`) кладут БД в корень `dir` и эту разницу не ловят. В отчёте пути указаны так, как они заданы в коде. При переносе на Rust нужно **явно выбрать один каталог** (например, `context.dataDir`) и использовать его и в Kotlin, и в Rust-ядре; иначе звонки не будут видны синхронизации/автозаказам. Если в реальном APK это расхождение уже обходится — проверить фактическое расположение файла через `run-as`/`adb`.

---

# 1. Нативные возможности и как они вызываются

## 1.1. Захват входящих, пропущенных и отклонённых звонков

### Компоненты и разрешения

В `AndroidManifest.xml` объявлены разрешения:

```xml
<uses-permission android:name="android.permission.READ_PHONE_STATE" />
<uses-permission android:name="android.permission.READ_CALL_LOG" />
<uses-permission android:name="android.permission.READ_CONTACTS" />
<uses-permission android:name="android.permission.WRITE_CONTACTS" />
<uses-permission android:name="android.permission.GET_ACCOUNTS" />
<uses-permission android:name="android.permission.REQUEST_INSTALL_PACKAGES" />
<uses-permission android:name="android.permission.REQUEST_IGNORE_BATTERY_OPTIMIZATIONS" />
<uses-permission android:name="android.permission.RECEIVE_BOOT_COMPLETED" />
```

`WRITE_CONTACTS` и `GET_ACCOUNTS` в коде проекта не используются. `READ_CALL_LOG` — опасное разрешение (и restricted для Google Play), `READ_PHONE_STATE`/`READ_CONTACTS` — runtime-разрешения, `POST_NOTIFICATIONS` — runtime на Android 13+.

Приёмники:

```xml
<receiver android:name="ru.ordercontrol.waterdelivery.native.PhoneStateReceiver" android:exported="true">
    <intent-filter>
        <action android:name="android.intent.action.PHONE_STATE" />
    </intent-filter>
</receiver>

<receiver android:name="ru.ordercontrol.waterdelivery.native.BootReceiver" android:exported="true">
    <intent-filter>
        <action android:name="android.intent.action.BOOT_COMPLETED" />
        <action android:name="android.intent.action.MY_PACKAGE_REPLACED" />
        <action android:name="android.intent.action.QUICKBOOT_POWERON" />
    </intent-filter>
</receiver>
```

`BootReceiver` дополнительно проверяет action по набору `BOOT_COMPLETED`, `MY_PACKAGE_REPLACED`, `QUICKBOOT_POWERON`, `com.htc.intent.action.QUICKBOOT_POWERON`.

### Машина состояний `PhoneStateReceiver`

Файл `native/PhoneStateReceiver.kt`. На `TelephonyManager.ACTION_PHONE_STATE_CHANGED` берёт `EXTRA_STATE`, `EXTRA_INCOMING_NUMBER`, `subscription` (int, по умолчанию `-1`), вызывает `goAsync()` и обрабатывает в отдельном `Thread`, в конце `pendingResult.finish()`.

| Состояние | Действие                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| --------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `RINGING` | `CallSessionStore.start(subscriptionId, number, now)`                                                                                                                                                                                                                                                                                                                                                                                                            |
| `OFFHOOK` | `markAnsweredSession(subscriptionId)`. Если сессии нет — `store.markOutgoing()` (исходящий звонок). Если сессия есть и номер нормализуем — `CallStore.registerIncoming(..., answered=true, incomingAt=session.startedAt, callLogId=null, durationSec=null)` и `SyncScheduler.scheduleCallOrder(app)`. Если номер не нормализуется (скрытый) — не сохраняет сейчас, ждёт `IDLE`.                                                                                  |
| `IDLE`    | `outgoing = clearOutgoing()`, `sessions = finish(subscriptionId)`. Если не исходящий и сессии есть: спит `CALL_LOG_CATCH_UP_MS = 2500 мс`, затем для каждой `finalizeSession`, затем `CallStore.catchUp(context, 1)`, затем `scheduleCallOrder`. Если исходящий: спит 2500 мс, вызывает `CallStore.resolveCallbacks(context, 24)`; если что-то разрешено (`resolved > 0`) — `scheduleCallOrder`. Если не исходящий — `scheduleCallOrder` также ставится в конце. |

Ключевая особенность: **отвеченный входящий сохраняется сразу в `OFFHOOK`**, не дожидаясь отбоя. На `IDLE` запись только уточняется по системному `CallLog` (длительность, `call_log_id`), чтобы черновик заказа появился быстрее.

### `CallSessionStore`

SharedPreferences-файл `water_native_call_sessions` (`MODE_PRIVATE`).

- Ключ сессии: `session_<subscriptionId>`.
- Значение: 4 поля, склеенные разделителем `\u001F`: `subscriptionId`, `number` (или пусто), `startedAt`, `answered` (`1`/`0`).
- Ключ исходящего звонка: `outgoing_active` = `"1"`.
- `MAX_SESSION_MS = 10 * 60 * 1000` (10 минут); `active()` удаляет просроченные и битые записи.
- `start()`: если активная сессия уже `answered`, ничего не делает; иначе создаёт новую или обновляет существующую: `number = existing.number ?: number`, `startedAt = min(existing.startedAt, at)`.
- `markAnsweredSession(subscriptionId)`: если `subscriptionId >= 0` — ищет сессию с этим id, иначе (или если не нашёл) берёт самую свежую по `startedAt`; помечает `answered=true` и возвращает её (даже если уже была answered). Возврат `null` означает, что активных входящих сессий нет.
- `markOutgoing()`/`clearOutgoing()` — флаг исходящего звонка; `clearOutgoing()` возвращает `true`, только если флаг был установлен.
- `finish(subscriptionId)`: при `subscriptionId < 0` забирает все сессии; иначе сессии этого `subscriptionId`, а если таких нет — сессии с `UNKNOWN_SUBSCRIPTION = -1`; удаляет только выбранные.

### Нормализация номера (`PhoneNormalizer`)

- `null`, пустая строка → `null`.
- `-1`, `-2`, `-3`, `0` → `null`.
- Подстроки (в нижнем регистре) `private`, `unknown`, `restricted`, `скрыт`, `неизвест`, `аноним` → `null`.
- Берутся только цифры, затем удаляется префикс `00`.
- Если цифр `< 10` — возвращаются как есть (без `+7`).
- 10 цифр → `+7XXXXXXXXXX`.
- 11 цифр, первая `8` или `7` → `+7` + последние 10 цифр.
- Иначе → `+<цифры>`.

### Рабочее время (`WorkSchedule`)

`isWorkingAt(epochMillis)` по локальному времени устройства: будни (не суббота/воскресенье), минуты суток в диапазоне `[08:00, 17:00)`. Праздники/производственный календарь здесь не учитываются (в отличие от `normalizeDeliveryDate` в Go).

### Контакты (`ContactLookup`)

- Требует `READ_CONTACTS`.
- Строит карту `нормализованный номер → DISPLAY_NAME` по `ContactsContract.CommonDataKinds.Phone.CONTENT_URI` (колонки `DISPLAY_NAME`, `NUMBER`), первый контакт для номера побеждает.
- Кэш живёт 60 секунд; при истечении TTL или пустом кэше перечитывается весь справочник.
- Используется при вставке звонка (`name`) и в `CallStore.refreshNames()` для строк с пустым `name`.

### `CallStore` и точная схема `call_records.db`

Файл: `call_records.db` (в коде — `filesDir`; см. предупреждение о расхождении путей выше). SQLite без Room, открывается вручную `SQLiteDatabase.openOrCreateDatabase`. Все операции сериализованы `object CallStore` через `synchronized(lock)`.

```sql
CREATE TABLE IF NOT EXISTS call_records (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    phone TEXT,
    name TEXT,
    type TEXT NOT NULL,              -- "incoming" | "missed" | "answered"
    incoming_at INTEGER NOT NULL,     -- epoch ms
    duration_sec INTEGER NOT NULL DEFAULT 0,
    processed INTEGER NOT NULL DEFAULT 0,
    call_log_id INTEGER,
    created_at INTEGER NOT NULL,      -- epoch ms
    resolved_at INTEGER NOT NULL DEFAULT 0
);
ALTER TABLE call_records ADD COLUMN resolved_at INTEGER NOT NULL DEFAULT 0; -- для старых БД, ошибка игнорируется
CREATE INDEX IF NOT EXISTS idx_call_records_phone ON call_records(phone);
CREATE INDEX IF NOT EXISTS idx_call_records_call_log ON call_records(call_log_id);
```

Тип `"incoming"` (`TYPE_INCOMING`) в фактическом коде почти не создаётся: `registerIncoming` пишет `"answered"` или `"missed"`. Константа `TYPE_INCOMING` осталась для совместимости.

JSON одной строки для JS (`StoredCall.toJson`):

```json
{
  "id": 12,
  "phone": "+79990001122",
  "name": "Иван",
  "type": "missed",
  "incomingAt": 1767000000000,
  "durationSec": 0,
  "processed": false,
  "callLogId": null,
  "resolvedAt": 0
}
```

`CallStore.list(context, limit)` сортирует `ORDER BY incoming_at DESC, id DESC`, `limit` зажимается в `1..500` (в `WaterNativeBridge` по умолчанию 50, в UI передаётся 40). `count()` — `SELECT COUNT(*)`.

### Правила вставки, дедупликации и слияния

`registerIncoming(context, numberRaw, answered, incomingAt, callLogId, durationSec): Long?`:

1. Если `!answered && !WorkSchedule.isWorkingAt(incomingAt)` → `null` (пропущенный вне рабочего времени не сохраняется). **Отвеченный сохраняется всегда.**
2. `phone = PhoneNormalizer.normalize(numberRaw)`; `type = answered ? "answered" : "missed"`; `resolved_at = answered ? (incomingAt > 0 ? incomingAt : now) : 0`.
3. Если `callLogId != null` и строка с таким `call_log_id` уже есть → `null` (дубль журнала).
4. `name = ContactLookup.findName(phone)`.
5. `sameCall = findSameCall(phone, incomingAt, 15_000 мс)`: ищет строку с `phone IS ? AND call_log_id IS NULL AND abs(incoming_at - ?) <= 15_000`, последнюю по `id`.
6. Если `sameCall` найдена — **обновляет её**, не вставляя новую:
   - `type = mergedAnswered ? "answered" : "missed"`, где `mergedAnswered = answered || sameCall.type == "answered"`;
   - `duration_sec = duration ?: sameCall.durationSec`;
   - если `mergedAnswered && sameCall.resolvedAt <= 0` — ставит `resolved_at = incomingAt` (или now);
   - `name` — только если у старой записи имя пустое;
   - `call_log_id` — если передан непустой.
7. Иначе вставляет новую строку: `processed=0`, `created_at=now`, `call_log_id` (если есть), `resolved_at` по правилу выше. `insertWithOnConflict(CONFLICT_IGNORE)`; строка без уникальных индексов, кроме PK, поэтому конфликт фактически невозможен.

Следствия:

- повторные звонки с тем же номером в разное время — **отдельные записи** (окно 15 с);
- один звонок, сохранённый при ответе без `call_log_id`, позже дополняется из журнала (окно 60 с в `catchUp`), а не дублируется;
- скрытый номер хранится с `phone = NULL`; `findSameCall` использует `phone IS ?`, поэтому `NULL` сопоставляется с `NULL` по времени; `resolveCallbacks` и `refreshNames` такие строки пропускают;
- `incoming_at` — время начала звонка; `created_at` — время фактической записи.

### Догонка из системного журнала (`CallLogReader`, `CallStore.catchUp`)

`CallLogReader` требует `READ_CALL_LOG`, читает `CallLog.Calls.CONTENT_URI` (`_ID`, `NUMBER`, `DATE`, `TYPE`, `DURATION`), сортировка `DATE DESC`.

Разрешённые типы для сохранения: только `CallLog.Calls.INCOMING_TYPE` (1) и `MISSED_TYPE` (3). Отклонённые (`REJECTED_TYPE`, 5), заблокированные (`BLOCKED_TYPE`, 6), исходящие и прочие не сохраняются.

- `incomingBetween(ctx, from, to)` — типы `IN (INCOMING, MISSED)`.
- `outgoingBetween(ctx, from, to)` — `OUTGOING_TYPE` (2) для проверки перезвонов.
- `findRawEntryForSession(ctx, session)` — ближайшая запись **любого** типа в окне `[startedAt - 5 c, startedAt + 60 c]`, минимальная по `abs(date - startedAt)`.

`CallStore.catchUp(context, hours)`:

1. Без `READ_CALL_LOG` → `0`.
2. `since = now - max(hours, 1) * 3600_000`; берёт входящие/пропущенные из журнала.
3. Сортирует по `date`; **пропускает записи свежее `now - 2 минуты`** (`RECENT_CALL_MS`) — их ещё обрабатывает `PhoneStateReceiver`.
4. Пропускает уже известные `call_log_id`.
5. Ищет `sameCall` по телефону и времени с окном **60 с** (`LINK_WINDOW_MS`): если нашёл — проставляет `call_log_id`, при необходимости `duration_sec`, а если запись журнала `answered` (тип `INCOMING`) или старая запись уже `answered` — переводит в `answered`, ставит `resolved_at`, если был 0. Каждое успешное обновление увеличивает `added`.
6. Иначе вызывает `registerIncoming` с `incomingAt = entry.date`, `answered = entry.answered`, `callLogId = entry.id`, `durationSec = entry.durationSec`. Пустые/вне рабочего времени пропущенные отсеиваются.
7. В конце вызывает `resolveCallbacks(context, hours)`.

`finalizeSession(context, session)` (вызывается на `IDLE` после 2.5 с):

- `rawEntry = findRawEntryForSession`, если есть `READ_CALL_LOG`;
- если `rawEntry != null` и его тип не `INCOMING`/`MISSED` → `null` (отклонённый/заблокированный/исходящий не сохраняется);
- если `!session.answered && hasLog && allowedEntry == null` → `null` (реальный пропущенный доберёт `catchUp`, когда журнал обновится);
- `answered = session.answered || allowedEntry?.answered == true`;
- `matchingEntry = allowedEntry`, если телефон сессии `null` или нормализованные номера совпадают;
- длительность: из `matchingEntry.durationSec`, иначе для отвеченного `(now - startedAt)/1000`, иначе `null`;
- если номер сессии нормализуем — `registerIncoming` с этим номером, `callLogId = matchingEntry?.id`;
- иначе если `matchingEntry != null` и его `id` ещё не известен — `registerIncoming` по данным журнала (номер, `date`, `answered`, длительность);
- иначе если нет `READ_CALL_LOG` — `registerIncoming` с `numberRaw=null`;
- иначе `null`.

### «Пропущен → разрешён»: `resolveCallbacks`, `markProcessed`, `delete`

- `resolveCallbacks(context, hours)`: требует `READ_CALL_LOG`; берёт исходящие за период, фильтрует `durationSec >= 10` (`MIN_CALLBACK_SEC = 10`). Для каждого (по возрастанию времени): нормализует номер; находит все строки `WHERE phone = ? AND type = 'missed' AND processed = 0 AND incoming_at <= entry.date`; переводит их в `answered`, `duration_sec = max(old, entry.durationSec)`, `processed = 1`, `resolved_at = entry.date` (или now). Возвращает число обновлённых строк. Это и есть «успешный перезвон клиенту».
- `markProcessed(context, id)`: только если `id` — существующая строка `type='missed' AND processed=0`. Иначе `0`. Иначе обновляет **все** строки того же телефона (`phone IS (SELECT phone ... WHERE id=?)`) с `type='missed'`, `processed=0`, `incoming_at <= incoming_at(id)`: `processed=1`, `resolved_at=now`. Возвращает число строк.
- `delete(context, id)`: те же условия выбора, но `DELETE` тех же строк. Если `id` не pending-missed — `0`, ничего не удаляет.
- `refreshNames(context)`: требует `READ_CONTACTS`; для строк `phone IS NOT NULL AND trim(COALESCE(name,'')) = ''` ищет имя по контактам и обновляет.

### Триггеры захвата и фоновой догонки

- `NativeLifecycle.onCreate(activity)` (вызывается из `MainActivity.onCreate`):
  - `Notifications.ensureChannel`;
  - `SyncScheduler.schedule(activity)`;
  - `askBatteryExemptionOnce(activity)`;
  - `runCatchUp(activity)`.
- `NativeLifecycle.onResume(activity)` — `runCatchUp(activity)`.
- `NativeLifecycle.onPermissionsResult(activity)` — `runCatchUp(activity)`.
- `runCatchUp`: в одном фоновом `Executor`:
  - если есть `READ_CALL_LOG`: `CallStore.catchUp(context, 24*7)`, `CallStore.refreshNames`, `SyncScheduler.schedule(context)`, `SyncScheduler.scheduleCallOrder(context)`;
  - всегда: `WidgetRefresh.updateAllSync(context)`.
- `askBatteryExemptionOnce`: SharedPreferences `wd_native`, ключ `battery_asked`. Один раз за всё время: если уже в исключениях — ставит флаг и выходит; иначе ставит флаг и открывает `Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS` на `package:<pkg>`. Исключение из оптимизации батареи для точного фонового захвата не гарантируется, но запрашивается.
- `BootReceiver`: `SyncScheduler.schedule(app)` синхронно и отдельный `Thread` с `CallStore.catchUp(app, 24*7)`, `refreshNames`, `scheduleCallOrder`. `goAsync()` не используется (потенциальный риск: процесс могут убить раньше завершения потока).
- `SyncWorker` (WorkManager, см. 1.4): перед JNI делает `CallStore.catchUp(app, 24*7)` и `CallStore.refreshNames(app)`.

### Foreground-service и старая `CallGuardService`

- `CallGuardService` в исходниках **отсутствует**; `docs/client.md` упоминает его в историческом контексте («убран»). Постоянного foreground-сервиса для прослушивания звонков больше нет.
- `com.wails.app.WailsForegroundService` — общий сервис Wails (`android:foregroundServiceType="dataSync"`, канал `wails_foreground`, уведомление «Wails / Running in the background», `START_STICKY`, `NOTIFICATION_ID = 0x57A1`). Запускается только по вызову из Wails-рантайма (`WailsBridge.startForegroundService(json)`, `stopForegroundService()`), а не `NativeLifecycle` и не приложением WaterDelivery. Для переноса на Tauri это не обязательный компонент; постоянный foreground-сервис не нужен, если полагаться на WorkManager + догонку.
- В манифесте также есть разрешения `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_DATA_SYNC`, `FOREGROUND_SERVICE_SPECIAL_USE`.

### Go: черновики заказов из звонков (`call_orders.go`)

Вызывается в `syncJournalLocked()`:

- в самом начале, до отправки очереди `api.sync_push`: `s.autoOrdersFromCallsLocked()`;
- после сохранения снимка, если ключ `autoCallLastID` пуст: ещё раз `autoOrdersFromCallsLocked()`.

Алгоритм `autoOrdersFromCallsLocked()`:

1. Нужны непустой токен и снимок.
2. `readCallRecords(s.dataDir)` читает **из `dataDir/call_records.db`** (см. расхождение путей!) строки `id, phone, name, type, incoming_at, processed, resolved_at` по `ORDER BY id`. Поддерживает старую БД без `resolved_at`.
3. `maxID = последний id`. Если в `kv` нет `autoCallLastID` — записывает туда `maxID` и **выходит**: старая история не импортируется. (`autoCallLastID` дальше не увеличивается при обычной обработке; защита от повторов — таблица `auto_call_done`.)
4. Если `me` не `admin`/`dispatcher` (`isDispatcherUser`) — при `lastID < maxID` обновляет `autoCallLastID = maxID` и выходит: за время без роли диспетчера история не поднимается.
5. `refreshDraftLabelsLocked`: для черновиков `call_id > 0`, не редактированных (`edited=0`), у которых у звонка появилось непустое `name`, пересобирает данные через `buildCallOrderData(state, me, phone, name, day, incomingAt, createdAt)`; сохраняет, если что-то изменилось (кроме `id`, `createdAt`, `updatedAt`); `deliveryDate` сохраняется прежним, `edited` остаётся `0`.
6. Для каждого звонка с `id > lastID`, не отмеченного в `auto_call_done`:
   - `callRecordResolved`: для `missed` — `processed == true || resolved_at > 0`; для остальных — непустой `type`. Неразрешённые пропущенные пропускаются.
   - Атомарно `INSERT OR IGNORE INTO auto_call_done(call_id) VALUES (?)`; если `RowsAffected == 0` — уже обработан другим экземпляром сервиса (фоновый WorkManager), пропустить.
   - Пустой телефон или `incomingAt < now - 7 дней` → пропустить.
   - `callDay` = дата `incomingAt` в фиксированном MSK (UTC+3), формат `YYYY-MM-DD`; `callExcludedBySettings` проверяет `settings.non_clients` и `settings.non_clients_once` (токен `<10 цифр номера>:<incomingAt>`).
   - `day = normalizeDeliveryDate(callDay, state)` — перенос на рабочий день (воскресенья/праздники).
   - Если уже есть `call_drafts(phone, day)` или активный (не `delivered`/`cancelled`, не удалённый) заказ с тем же телефоном и `deliveryDate == day` — пропустить.
   - `buildCallOrderData`:
     - ищет адрес по телефону (`address.phones`), затем по нормализованной подписи контакта (`canonical`/`aliases`);
     - ищет последний изменённый заказ по `addressId`, `addressText` (canonical или label) или телефону;
     - база: `addressId:"", addressText:"", district:"", phone, payment:"cash", paymentDetails:"", deliveryDate:day, kind:"water", bottles:1, pumpId:"", pumpQty:0, priceTotal: тариф по bottles, pricePerBottle:null, isOrg:false, note:"", deposit:0, depositBottles:0, courierId:"", routeSeq:0, status:"new", sentAt/receivedAt/viewedAt/deliveredAt:0, callAuto:true, callAt:callAt, createdBy:me.id, createdAt/updatedAt:now, deleted:false`;
     - если найден прошлый заказ — копирует `addressId`, `addressText`, `district`, `payment`, `paymentDetails`, `kind`, `bottles`, `pumpId`, `pumpQty`, `priceTotal`, `pricePerBottle`, `isOrg`, `note`, `deposit`, `depositBottles`; если прошлого заказа нет, но есть адрес — берёт `address.defaults` (или поля карточки адреса); адресом ставит `canonical`, иначе `label`, иначе `phone`; `district` — из адреса, если пуст;
     - всегда принудительно: `phone`, `courierId=""`, `routeSeq=0`, `status="new"`, `deleted=false`, `deliveryDate=day`, `createdBy=me.id`, `createdAt/updatedAt=now`; `priceTotal` пересчитывается по тарифу, если не найден прошлый заказ/сумма.
   - `insertCallDraftLocked`: `INSERT OR IGNORE INTO call_drafts(id, call_id, phone, day, data, created_at, updated_at, edited) VALUES (?,?,?,?,?,?,?,0)`, уникальный частичный индекс `call_drafts(phone, day) WHERE call_id > 0`; при вставке увеличивает `kv.callDraftsRev`.
7. Черновики остаются в `client_state.db.call_drafts` и в состояние UI попадают как `callDrafts` + `draftsRev`; отправка — `SendCallDraft`/`SendAllCallDrafts` (создают обычную операцию `order`, увеличивают `draftsRev`, удаляют черновик), правка — `UpdateCallDraft` (`edited=1`), копия — `CopyCallDraft` (`call_id=0`, `copyOf`), удаление — `DeleteCallDraft`. При отправке на Android заказ дополнительно уходит в Google-мост через общий путь `syncJournalLocked → orderBridgeAfterSync`.

Схема `client_state.db` (SQLite, WAL, `dataDir/client_state.db`) из `service.go`:

```sql
kv(key TEXT PRIMARY KEY, value TEXT NOT NULL);
outbox(id INTEGER PRIMARY KEY AUTOINCREMENT, entity TEXT NOT NULL, data TEXT NOT NULL, created_at INTEGER NOT NULL); -- устаревшая, не используется
outbox_ops(local_id INTEGER PRIMARY KEY AUTOINCREMENT, op_id TEXT NOT NULL UNIQUE, entity TEXT NOT NULL, entity_id TEXT NOT NULL DEFAULT '', data TEXT NOT NULL, hlc INTEGER NOT NULL DEFAULT 0, created_at INTEGER NOT NULL DEFAULT 0);
local_audit(id INTEGER PRIMARY KEY AUTOINCREMENT, seq INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL DEFAULT 0, user_id TEXT NOT NULL DEFAULT '', user_name TEXT NOT NULL DEFAULT '', entity TEXT NOT NULL DEFAULT '', entity_id TEXT NOT NULL DEFAULT '', action TEXT NOT NULL DEFAULT '', details TEXT NOT NULL DEFAULT '');
auto_call_done(call_id INTEGER PRIMARY KEY);
call_drafts(id TEXT PRIMARY KEY, call_id INTEGER NOT NULL DEFAULT 0, phone TEXT NOT NULL DEFAULT '', day TEXT NOT NULL DEFAULT '', data TEXT NOT NULL, created_at INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0, edited INTEGER NOT NULL DEFAULT 0);
CREATE UNIQUE INDEX idx_call_drafts_call ON call_drafts(phone, day) WHERE call_id > 0;
geocode_cache(query TEXT PRIMARY KEY, lat REAL NOT NULL, lon REAL NOT NULL, label TEXT NOT NULL DEFAULT '', updated_at INTEGER NOT NULL DEFAULT 0);
synced_calls(id TEXT PRIMARY KEY, db_synced_at INTEGER NOT NULL DEFAULT 0, history_synced_at INTEGER NOT NULL DEFAULT 0, name TEXT NOT NULL DEFAULT '', db_sig TEXT NOT NULL DEFAULT '', hist_sig TEXT NOT NULL DEFAULT '');
calls_cache(id TEXT PRIMARY KEY, user_id TEXT NOT NULL DEFAULT '', user_name TEXT NOT NULL DEFAULT '', phone TEXT NOT NULL DEFAULT '', contact_name TEXT NOT NULL DEFAULT '', call_type TEXT NOT NULL DEFAULT '', incoming_at INTEGER NOT NULL DEFAULT 0, duration_sec INTEGER NOT NULL DEFAULT 0, processed INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0);
```

Ключи `kv`: `config` (JSON `{dbUrl, token}`), `snapshot` (JSON), `history`, `lastSync`, `appliedSeq`, `autoCallLastID`, `callDraftsRev`, `calls_shared_since`, `calls_shared_fetch_at`, `snapshotPutAt`, `dbUrlResolved` и др. `calls_cache` и `call_drafts` — Android-специфичные, `calls_cache` накапливается навсегда.

---

## 1.2. Уведомления (`native/Notifications.kt`)

- Один канал `CHANNEL_ID = "water_orders_v2"`, имя «Заказы и сводки», важность `IMPORTANCE_HIGH`, описание «Уведомления о новых заказах и сводках», звук `android.resource://<package>/raw/water_notify` (файл `res/raw/water_notify.ogg`, 9238 байт) с `AudioAttributes.USAGE_NOTIFICATION_EVENT` / `CONTENT_TYPE_SONIFICATION`. Старый канал `water_orders` при создании канала удаляется. Смена ID канала нужна, потому что Android не меняет звук у уже созданного канала.
- `ensureChannel(context)` вызывается при старте (`NativeLifecycle.onCreate`) и перед каждым `notify`.
- `hasPermission(context)`: на Android 13+ проверяет `POST_NOTIFICATIONS`, затем `NotificationManagerCompat.areNotificationsEnabled()`.
- `notify(context, title, body, id)`:
  - без разрешения возвращает `false`;
  - `PendingIntent` на `com.wails.app.MainActivity` с `FLAG_ACTIVITY_NEW_TASK | CLEAR_TOP | SINGLE_TOP`, requestCode = `id`, флаги `UPDATE_CURRENT | IMMUTABLE`;
  - `NotificationCompat.Builder`: small icon `R.drawable.ic_stat_water` (векторная белая «капля/волна»), заголовок по умолчанию `WaterDelivery`, `BigTextStyle`, `PRIORITY_HIGH`, `setSound`, `autoCancel=true`;
  - `NotificationManagerCompat.notify(id, ...)`; `SecurityException` → `false`.
- Важно: у `showOrderNotification` и `showSummaryNotification` свои дефолтные ID:
  - `showNotification` — `1001`;
  - `showSummaryNotification` — `1002`;
  - `showOrderNotification` — `1003`.
    Если в payload не передан `id`, все заказы курьера используют один `1003` и перезаписывают друг друга (до 3 вызовов подряд из `onSnapshotApplied`). Это текущее поведение, не обязательно сохранять как есть.
- `notifySummary(context, id)` читает `SnapshotStore.readOrderSummary`:
  - заголовок: `summary.todayActive > 0 ? "Заказы на сегодня: N" : "Заказов на сегодня нет"`;
  - текст при активных: `Новые: <newCount>, в доставке: <inDeliveryCount>, доставлено: <deliveredToday> (<date>)`;
  - текст без активных: `Доставлено сегодня: <deliveredToday> (<date>)`.

Форматы payload/ответов `WaterNativeBridge` — см. раздел 2.

---

## 1.3. Виджеты (`widget/*`, `native/SnapshotStore.kt`, layout/xml/drawable)

### Общая логика

- `WidgetRefresh.updateAllSync(context)`: читает `OrderSummary` один раз, затем `OrdersWidgetProvider.render(context)` и `UnprocessedWidgetProvider.render(context, summary)`, возвращает summary.
- `WidgetRefresh.updateAll(context)` — то же в single-thread executor.
- `WidgetProvider` (абстрактный базовый `AppWidgetProvider`): `onUpdate` и `onEnabled` → `WidgetRefresh.updateAll(context)`.
- `widgetTargets(context, providerClass)` берёт `AppWidgetManager.getAppWidgetIds(ComponentName(context, provider))`; если ids пусты — `null`.
- Виджеты обновляются:
  - системой при добавлении/обновлении (`onUpdate`);
  - из JS после каждого изменения снимка: `WaterNative.refreshWidgets`;
  - из `NativeLifecycle.runCatchUp` при старте/возврате/выдаче разрешений;
  - из `SyncWorker` после фоновой JNI-синхронизации (при коде 0/1);
  - через `getWidgetSummary`/`getOrderSummary` — только чтение.

### Виджет 1×1 «Мои заказы» (`OrdersWidgetProvider`, `widget_orders.xml`)

`res/xml/orders_widget_info.xml`:

```xml
<appwidget-provider
    android:minWidth="40dp" android:minHeight="40dp"
    android:targetCellWidth="1" android:targetCellHeight="1"
    android:updatePeriodMillis="0"
    android:initialLayout="@layout/widget_orders"
    android:resizeMode="none"
    android:widgetCategory="home_screen"
    android:previewLayout="@layout/widget_orders"
    android:description="@string/widget_orders_description"/>
```

`widget_orders.xml`: `FrameLayout` `widget_orders_root`, фон `bg_widget_orders` (синий диагональный градиент `#1E88E5 → #0D47A1`, радиус 24dp, белая полупрозрачная обводка, радиальный блик), внутри `ImageView widget_orders_icon` (иконка `ic_widget_order`: белая капля 48×48 viewport, внутри синяя телефонная трубка; `scaleType=fitCenter`).

Данные виджета **не зависят от снимка**: статическая иконка-кнопка. Клик по корню открывает `MainActivity` (`NEW_TASK | CLEAR_TOP | SINGLE_TOP`), `PendingIntent` requestCode `100`, `UPDATE_CURRENT | IMMUTABLE`.

### Виджет 2×2 «Звонки за сегодня» (`UnprocessedWidgetProvider`, `widget_unprocessed.xml`)

`res/xml/unprocessed_widget_info.xml`: `minWidth/Height=110dp`, `targetCell 2×2`, `updatePeriodMillis=0`, `resizeMode=none`, `home_screen`, `description="Звонки за сегодня"`.

`widget_unprocessed.xml`: вертикальный `LinearLayout` (`padding=12dp`, фон меняется кодом):

- шапка: `widget_badge_icon` 14dp, `widget_title` («Звонки», allCaps, bold 10sp, letterSpacing 0.08), `widget_chevron` 16dp;
- распорка;
- `widget_count` 36sp bold `sans-serif-medium`;
- `widget_label` 12sp;
- `widget_breakdown` (горизонтальный, по умолчанию `gone`): `widget_answered` («Взял %1$d», зелёный `#2E7D32`, 10sp bold) и `widget_missed` («Не взял %1$d», красный `#C62828`, 10sp bold).

Код `render(context, summary)`:

- `count = summary.todayActive`, `hasActive = count > 0`;
- `widget_count = count.toString()`;
- `widget_label = statusLabel(count)`:
  - `count == 0` → «Всё доставлено»;
  - `count % 10 == 1 && count % 100 != 11` → «Жду один заказ»;
  - `count % 10 in 2..4 && count % 100 !in 12..14` → «Жду пару заказов»;
  - иначе → «Много жду заказов»;
- `widget_answered` текст `Взял <newCount>`, видим при `newCount > 0`;
- `widget_missed` текст `Не взял <inDeliveryCount>`, видим при `inDeliveryCount > 0`;
- `widget_breakdown` видим, только если `hasActive && (newCount > 0 || inDeliveryCount > 0)`;
- иконки: `ic_widget_phone_alert` (красная трубка) / `ic_widget_check` (зелёная галочка); шеврон `ic_widget_chevron_alert` / `ic_widget_chevron` (зелёные/красные, stroke 2.2);
- фон корня: `bg_widget_alert` (светло-красный градиент с обводкой `#33C62828`) / `bg_widget_calm` (светло-зелёный с обводкой `#332E7D32`);
- цвета текста: `widget_alert_text` `#B71C1C` / `widget_calm_text` `#1B5E20`; `widget_title` — `widget_alert_muted` `#99B71C1C` / `widget_calm_muted` `#991B5E20`;
- клик по корню → `MainActivity`, requestCode `200`.

Нюанс: имена `widget_answered`/`widget_missed` и строки «Взял»/«Не взял» в виджете фактически показывают **newCount** (новые заказы) и **inDeliveryCount** (в доставке), а не статистику звонков. Заголовок «Звонки» и описание «Звонки за сегодня» — дань названию, данные берутся из заказов на сегодня.

### `SnapshotStore`: чтение `client_state.db`

`findStateDb(context)` ищет файл `client_state.db` (непустой) в порядке:

1. `context.dataDir/client_state.db`;
2. `filesDir.parent/client_state.db` (обычно тот же dataDir);
3. `applicationInfo.dataDir/client_state.db`;
4. `dataDir/files/client_state.db`;
5. `filesDir/client_state.db`;
6. если ничего не найдено — обходит `dataDir`, `filesDir`, `filesDir.parent`: файл в корне или вложенные каталоги `files`, `app_data`, `data`.

`readSnapshot(context)`:

- открывает БД `OPEN_READONLY` первые 3 попытки, 4-ю — `OPEN_READWRITE`; между попытками `Thread.sleep(50*(attempt+1))`;
- читает `SELECT value FROM kv WHERE key='snapshot'` **кусками по 512 КиБ** через `length(CAST(value AS BLOB))` и `substr(CAST(value AS BLOB), offset+1, len)`, чтобы не упереться в лимит `CursorWindow` (~2 МБ); собирает UTF-8 JSON;
- синхронизировано `synchronized(lock)`.

`readOrderSummary(context, now = System.currentTimeMillis())`:

- `date` = локальная дата устройства `YYYY-MM-DD` (не MSK, в отличие от Go);
- нет снимка → `OrderSummary(0,0,0,0,date,sourceFound=false)`;
- для каждого элемента `snapshot.orders`: `deleted=true` пропускается; `deliveryDate != date` пропускается; `status = order.status || "new"`:
  - `cancelled` — не считается;
  - `delivered` — `deliveredToday++`;
  - `new` — `todayActive++`, `newCount++`;
  - `assigned`, `sent`, `received`, `viewed` — `todayActive++`, `inDeliveryCount++`;
  - любой другой статус — `todayActive++`;
- JSON: `{ok:true, todayActive, newCount, inDeliveryCount, deliveredToday, date, sourceFound}`.

Все ресурсы виджетов перечислены в `app/src/main/res`: цвета `widget_calm_text` `#1B5E20`, `widget_alert_text` `#B71C1C`, `widget_calm_muted` `#991B5E20`, `widget_alert_muted` `#99B71C1C`, `widget_answered_text` `#2E7D32`, `widget_missed_text` `#C62828`; строки — см. `res/values/strings.xml`. Mipmap-иконки лаунчера: adaptive `ic_launcher`/`ic_launcher_round` с фоном `ic_launcher_bg` (градиент `#05202A → #073443 → #0B4B5C` + бирюзовый блик) и `ic_launcher_foreground` в mdpi…xxxhdpi.

---

## 1.4. Фоновая синхронизация WorkManager → JNI → Go (Rust-аналог)

Файл `sync/SyncWorker.kt`.

### `SyncWorker`

```kotlin
class SyncWorker(context: Context, params: WorkerParameters) : Worker(context, params) {
    override fun doWork(): Result {
        return try {
            try {
                CallStore.catchUp(applicationContext, CALL_LOG_LOOKBACK_HOURS) // 24*7 часов
                CallStore.refreshNames(applicationContext)
            } catch (_: Throwable) {}
            when (NativeSync.sync(applicationContext.dataDir.absolutePath)) {
                1, 0 -> {
                    try { WidgetRefresh.updateAllSync(applicationContext) } catch (_: Throwable) {}
                    Result.success()
                }
                else -> Result.retry()
            }
        } catch (_: Throwable) { Result.retry() }
    }
}
```

### JNI-мост `NativeSync`

```kotlin
object NativeSync {
    init {
        try { System.loadLibrary("wails") } catch (_: Throwable) {}
    }
    @JvmStatic
    external fun sync(dataDir: String): Int
}
```

Go-сторона (`android_sync.go`, `//go:build android`):

```go
//export Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync
func Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync(env *C.JNIEnv, _ C.jclass, dataDir C.jstring) C.jint {
    cstr := C.wd_jstring_dup(env, dataDir)
    if cstr == nil { return -1 }
    defer C.free(unsafe.Pointer(cstr))
    dir := C.GoString(cstr)
    svc, err := newService(dir, false) // без фоновой горутины backgroundSync
    if err != nil { return -1 }
    defer svc.Close()
    svc.mu.Lock()
    defer svc.mu.Unlock()
    if svc.cfg.Token == "" || svc.resolvedURLLocked() == "" { return 0 }
    if svc.syncLocked() { return 1 }
    return -1
}
```

Коды возврата:

- `1` — `syncLocked()` вернул `true` (успешная синхронизация);
- `0` — нет токена или не resolved URL БД; Worker считает это успехом (без retry), просто обновляет виджеты;
- `-1` — ошибка открытия БД/сервиса или `syncLocked()` вернул `false` (сеть/сервер/ошибка) → Worker возвращает `Result.retry()`.

Что делает `syncLocked()` (Go):

- `autoOrdersFromCallsLocked()` (черновики из звонков);
- `api.sync_push` очереди `outbox_ops` (до 500), удаляет принятые/отклонённые, копит принятые строки для Google-моста;
- `api.sync_pull` страницами по 500, применяет операции журнала к `kv.snapshot`, обновляет `appliedSeq`, `lastSync`;
- сохраняет `snapshot` в `kv`;
- `notifySnapshotChanges` (пустая заглушка), `orderBridgeAfterSync` (Google-мост заказов), `syncCallsLocked` (PG `api.sync_calls` + Google-мост звонков), `syncSharedCallsLocked` (не чаще 5 мин, `api.calls_since` → `calls_cache`), `refreshNativeWidgets` (пустая заглушка);
- суточный `sync_snapshot_put` на Android отключён (`runtime.GOOS != "android"`).

Отдельный Go-сервис в фоне **не запускает** `backgroundSync` (`background:false`). На переднем плане `NewService(dataDir())` запускает горутину: первый синк через 0.5 с, далее каждые 30 с при наличии токена.

### `SyncScheduler`

```kotlin
object SyncScheduler {
    private const val PERIODIC = "water_sync_periodic"
    private const val IMMEDIATE = "water_sync_now"
    private const val CALL_ORDER = "water_sync_call_order"

    fun schedule(context: Context) {
        val constraints = Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()
        val periodic = PeriodicWorkRequestBuilder<SyncWorker>(15, TimeUnit.MINUTES, 5, TimeUnit.MINUTES)
            .setConstraints(constraints).build()
        WorkManager.getInstance(app).enqueueUniquePeriodicWork(PERIODIC, ExistingPeriodicWorkPolicy.KEEP, periodic)
        val immediate = OneTimeWorkRequestBuilder<SyncWorker>().setConstraints(constraints).build()
        WorkManager.getInstance(app).enqueueUniqueWork(IMMEDIATE, ExistingWorkPolicy.KEEP, immediate)
    }

    fun scheduleCallOrder(context: Context) {
        val request = OneTimeWorkRequestBuilder<SyncWorker>().build() // без сетевого ограничения
        WorkManager.getInstance(app).enqueueUniqueWork(CALL_ORDER, ExistingWorkPolicy.REPLACE, request)
    }
}
```

- Периодическая работа: интервал 15 минут, flex 5 минут, constraint `CONNECTED`; новая не создаётся, пока существующая (`KEEP`).
- Немедленная `water_sync_now`: one-time, `CONNECTED`, `KEEP`.
- `water_sync_call_order`: one-time **без constraint**, `REPLACE` — чтобы черновик/заказ из звонка обработался даже офлайн (если есть токен и URL; иначе `NativeSync` вернёт 0 и черновик ждать не будет). Ставится из `PhoneStateReceiver` (ответ/IDLE/перезвон), `NativeLifecycle.runCatchUp`, `BootReceiver`, `WaterNativeBridge.markCallProcessed` (при `changed > 0`).
- `schedule()` ставится из `NativeLifecycle.onCreate`, `runCatchUp`, `BootReceiver`.
- Работа сохраняется WorkManager в собственной БД и переживает перезагрузку; `BootReceiver` дополнительно догоняет звонки и пересоздаёт расписание.
- WorkManager инициализируется автоматически через `androidx.startup.InitializationProvider` (`WorkManagerInitializer`), кастомного `Application` нет.

Итог: **фоновая синхронизация без запуска Activity**: WorkManager поднимает процесс приложения → `SyncWorker.doWork()` → Kotlin обновляет звонки → `System.loadLibrary("wails")` → JNI-вызов Go → Go открывает `client_state.db` и сеть → возвращает код → Kotlin обновляет виджеты. WebView/Activity/JS для этого не нужны.

---

## 1.5. Обновление APK (`update/UpdateManager.kt`)

Репозиторий: `REPO = "maximkarpiza/waterdelivery"` (константа в коде; комментарий говорит о `MaxKarpyza`, но URL строится из `maximkarpiza`). Текущая версия берётся из `com.wails.app.BuildConfig.VERSION_NAME` / `VERSION_CODE` (namespace `com.wails.app`, значения из `app/build.gradle`: `0.2.81` / `82`).

### Проверка версии

`UpdateManager.check(force=false): UpdateCheckResult`:

1. Основной путь: `GET https://api.github.com/repos/maximkarpiza/waterdelivery/releases/latest`, заголовки:
   - `Accept: application/vnd.github+json`
   - `User-Agent: WaterDelivery (Android)`
   - connect/read timeout 15 с.
2. Если HTTP не 200 → `Failure("HTTP")`, затем fallback `checkViaRedirect`. Если `IOException` (сеть) → `NoNetwork` — fallback **не** вызывается. Прочие исключения → `Failure(сообщение)`, затем fallback.
3. Разбор JSON:
   - `tag_name.trim()`, снять `v`/`V`; пусто → `Failure("Нет тега релиза")`.
   - `tagCode = tag.substringAfterLast('.').toIntOrNull()` (для `0.2.82` → `82`).
   - `compareWithCurrent(tag, tagCode)`: если обе версии парсятся как числа через точку (без `-`/`+` суффиксов) — сравнивает по сегментам; иначе `tagCode.compareTo(BuildConfig.VERSION_CODE)` (если `tagCode != null`); иначе `null`.
   - `!force && (cmp == null || cmp <= 0)` → `UpToDate`.
   - `force && cmp != null && cmp < 0` → `Failure("На GitHub версия <tag> старее установленной (<current>)")`.
   - `force` при равной версии разрешает переустановку.
4. Ассеты (`assets[]`): ищет `.apk`; `expected = "WaterDelivery-$tag.apk"`. Приоритет: имя равно `expected` (без учёта регистра) или оканчивается на `-$tag.apk`. Если такого нет — берёт первый `.apk` как fallback.
5. `UpdateInfo`: `versionName=tag`, `versionCode=tagCode ?: 0`, `notes=body.trim()`, `apkName`, `apkUrl` (`browser_download_url`), `sizeBytes`.

Fallback `checkViaRedirect(force)`:

- `GET https://github.com/maximkarpiza/waterdelivery/releases/latest` без авто-редиректов, ждёт 3xx и `Location`, содержащий `/tag/`;
- `rawTag` после `/tag/`, `tag = rawTag` без `v`/`V`; `tagCode` аналогично;
- те же правила `force`/сравнения; при доступном обновлении:
  - `notes = ""`, `sizeBytes = 0`;
  - `apkName = "WaterDelivery-$tag.apk"`;
  - `apkUrl = "https://github.com/maximkarpiza/waterdelivery/releases/download/<releaseRef>/WaterDelivery-<tag>.apk"`, где `releaseRef` сохраняет исходный `v`/`V` или добавляет `v`.

`resultToJson(result)`:

- всегда `currentVersionName`, `currentVersionCode`;
- `Available`: `status:"available"`, `available:true`, `info:{versionName,versionCode,notes,apkName,apkUrl,sizeBytes}` и те же поля «плоско»;
- `UpToDate`: `status:"up_to_date"`, `available:false`;
- `NoNetwork`: `status:"no_network"`, `available:false`, `error:"Нет сети"`;
- `Failure`: `status:"error"`, `available:false`, `error:<reason>`.

### Скачивание

`download(context, info): File` (вызывается из `downloadAndInstallUpdate`):

- каталог `filesDir/updates` (`mkdirs`);
- имя: `info.apkName` после последнего `/` или `\`, иначе `update.apk`;
- файл `<dir>/<apkName>.part` → переименование в `<dir>/<apkName>`;
- существующий целевой файл удаляется;
- до 3 попыток: удалить `.part`, `downloadFile`, `renameTo` (иначе `copyTo` + удалить `.part`), `verify`; `FatalUpdateException` (ошибка проверки) удаляет part/target и сразу бросает `IOException`; обычные ошибки — пауза `1000*(attempt+1)` мс, последняя → `IOException("Не удалось скачать обновление: ...")`.
- `downloadFile`: ручной цикл редиректов до 5, connect 15 с, read 30 с, `Accept: */*`, только HTTP 200 (не 206), буфер 64 КиБ, без докачки/Range.
- `verify(context, file, info)`:
  - файл существует и непуст;
  - `packageManager.getPackageArchiveInfo(path, 0)` не `null` («APK не читается»);
  - `archive.packageName == context.packageName` («APK другого приложения»);
  - версия: если обе `versionName` парсятся — `compareVersions(archiveVersionName, info.versionName) >= 0`; иначе если `info.versionCode > 0` — `archive.longVersionCode >= info.versionCode`; иначе `true`;
  - ошибка → `FatalUpdateException("Скачанная версия APK старее ожидаемой")`.
- Криптографическая подпись/хеш не проверяются (только TLS GitHub + package/version); совместимость подписи при установке проверяет Android.

### Установка

`ApkInstaller`:

- `canInstall(context)`: API 26+ `packageManager.canRequestPackageInstalls()`, иначе `true`.
- `openInstallPermission(context)`: `Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES`, `Uri.parse("package:<pkg>")`, `FLAG_ACTIVITY_NEW_TASK`.
- `install(activity, apk)`:
  - `FileProvider.getUriForFile(activity, "<pkg>.fileprovider", apk)`;
  - MIME `application/vnd.android.package-archive`;
  - два интента: `ACTION_VIEW` и `ACTION_INSTALL_PACKAGE`, оба с `setDataAndType(uri, mime)`, `ClipData.newUri(...)`, `FLAG_GRANT_READ_URI_PERMISSION | FLAG_ACTIVITY_NEW_TASK`;
  - выбирает первый, у которого `resolveActivity(packageManager) != null`; если ни одного — `false`;
  - запускает **из Activity**, при необходимости через `runOnUiThread`, ждёт `CountDownLatch(4 с)`; возвращает `true`, если `startActivity` не бросил исключение.

`FileProvider`:

```xml
<provider
    android:name="androidx.core.content.FileProvider"
    android:authorities="${applicationId}.fileprovider"
    android:exported="false"
    android:grantUriPermissions="true">
    <meta-data android:name="android.support.FILE_PROVIDER_PATHS"
        android:resource="@xml/file_paths" />
</provider>
```

`res/xml/file_paths.xml`:

```xml
<paths>
  <external-path name="my_images" path="." />
  <cache-path name="my_cache_images" path="." />
  <files-path name="updates" path="updates/" />
</paths>
```

APK лежит в `filesDir/updates`, поэтому подходит `files-path updates/`. `external-path`/`cache-path` — общий шаблон Wails.

`WaterNativeBridge.downloadAndInstallUpdate`:

- `resolveUpdateInfo(args)`: если `apkUrl` непустой — берёт поля из payload; иначе вызывает `UpdateManager.check(force=false)` и при `Available` берёт `info`, иначе бросает `IOException(error из resultToJson)`.
- скачивает APK; если `!canInstall` → `{ok:false, status:"install_permission_required", error:"Нужно разрешение на установку приложений", apkPath, versionName}`; если `install()` вернул `false` → `{ok:false, status:"install_not_started", error:"Системный установщик не открылся — попробуйте ещё раз или установите APK из файла", apkPath, versionName}`; иначе `{ok:true,status:"install_started",apkPath,versionName}`. Исключение → `{ok:false,status:"error",error}`.

### UI-сценарий

`MobileApp.vue`:

- при `onMounted`: `Svc.RequestNativePermissions()` → `refresh()` → `checkAppUpdate()` (обычная проверка, баннер);
- «Ещё» → «Принудительно обновить»: `CheckUpdate(true)`, `CanInstall()`, при отказе `OpenInstallPermission()` и выход; иначе `DownloadInstallUpdate(info)`; при `install_permission_required` открывает настройки;
- обычная кнопка установки баннера: `installUpdate()` → `DownloadInstallUpdate(updateInfo)`.

Важно: `update.go` в Go-проекте — **Windows-only** (`//go:build windows`), он не участвует в Android-сборке. `service.ts` выбирает нативный `WaterNative.checkUpdate`/`downloadAndInstallUpdate`, если объект есть, и только иначе вызывает Wails-биндинги (`Wails.CheckUpdate`, `Wails.DownloadInstallUpdate`). Android-обновление полностью реализовано в Kotlin.

---

## 1.6. Разрешения, тема, звонок и прочие мосты

### `requestNativePermissions` / `getNativePermissions`

`permissionStatusJson()`:

```json
{
  "ok": true,
  "readPhoneState": true,
  "readCallLog": true,
  "readContacts": true,
  "postNotifications": true,
  "installPackages": false
}
```

- `postNotifications` для API < 33 всегда `true`.
- `installPackages` — специальное разрешение (`canRequestPackageInstalls`), не runtime-диалог.
- `requestNativePermissions`: формирует список `READ_PHONE_STATE`, `READ_CALL_LOG`, `READ_CONTACTS`, `POST_NOTIFICATIONS` (только API 33+); вызывает `ActivityCompat.requestPermissions(activity, array, REQUEST_CODE = 7421)` через `activity.runOnUiThread` (JS-поток не UI); **сразу** возвращает `permissionStatusJson()` (состояние до ответа пользователя). После ответа `MainActivity.onRequestPermissionsResult` для `7421` вызывает `NativeLifecycle.onPermissionsResult` → `runCatchUp`.
- `getNativePermissions` просто возвращает статус.

`MainActivity.onRequestPermissionsResult`:

- `CAMERA_PERMISSION_REQUEST (7010)` — обработка камеры Wails;
- иначе `WailsBridge.onRequestPermissionsResult`;
- если `requestCode == WaterNativeBridge.REQUEST_CODE (7421)` — `NativeLifecycle.onPermissionsResult(this)`.

### `setTheme`

`WaterNative.setTheme({dark})` вызывает `MainActivity.applyTheme(dark)`:

- фон корневого `main_container`: тёмный `#0f1720`, светлый `#eef3f7`;
- `WindowCompat.getInsetsController(...).setAppearanceLightStatusBars(!dark)` и `...NavigationBars(!dark)`.

На старте `MainActivity.applySystemBarInsets()` выставляет отступы под системные бары/вырез/IME и вызывает `applyTheme(systemDark)` по системной теме. `MobileApp.vue` хранит `wd-theme` (`system`/`light`/`dark`) в `localStorage`, при смене вызывает `SetTheme(dark)`.

### `dial` (телефон)

`WaterNative.dial({phone})`:

- берёт `phone.trim()`, оставляет только цифры и `+`;
- пусто → `{ok:false,error:"Пустой номер"}`;
- `Intent(Intent.ACTION_DIAL, Uri.parse("tel:" + Uri.encode(phone)))` с `FLAG_ACTIVITY_NEW_TASK`, `context.startActivity`;
- `{ok:true}` или `{ok:false,error:"Не удалось открыть набор номера"}`.
- Разрешение `CALL_PHONE` не нужно. `MobileApp.dialPhone` при ошибке/отсутствии моста делает fallback `window.location.href = "tel:" + phone`; `App.vue` (Windows) при отсутствии/ошибке `dial` копирует номер в буфер.

### Open URL и прочие Wails-мосты

В собственном `WaterNativeBridge` метода открытия URL нет. В общем Wails-мосте `WailsBridge.java` есть `openURL(String)`, `share(json)`, `setClipboardText/getClipboardText`, `showToast`, `vibrate`, `haptic`, `getLocation` (с запросом `ACCESS_FINE_LOCATION`/`ACCESS_COARSE_LOCATION`), `authenticate` (BiometricPrompt), `postNotification` (канал `wails_default`), `secureSet/Get/Delete` (EncryptedSharedPreferences), `setBrightness`, `setStatusBar`, `setOrientation`, `speak`, `getScreenInfoJson`, `getDeviceInfoJson`, `getPowerJson`, `getNetworkJson`, `setKeepAwake`, `setTorch`, `setMotion`, `setProximity`, `setKeyboardWatch`, `setScreenProtect`, `launchCameraCapture`/`captureVideo` (через `MainActivity`), файловый пикер. Это возможности Wails-рантайма, не проекта WaterDelivery; в Tauri 2 им соответствуют официальные плагины (`opener`, `clipboard-manager`, `dialog`, `geolocation`, `biometric`, `notification`, `haptics` и т. п.) либо отказ от них, если фронтенд WaterDelivery их не вызывает.

Системные события Wails (`android:BatteryChanged`, `android:NetworkChanged`, `android:ScreenLocked/Unlocked`, `android:ThemeChanged`) регистрируются в `MainActivity.onStart` и снимаются в `onStop`.

---

## 1.7. Google-мост на Android (`bridge.go`, `bridge_android.go`, `calls.go`)

Мост шлёт данные в Apps Script Web App старой OrderControl. URL берётся из `snapshot.settings.bridge_url` (строковая настройка; задаётся миграцией `0008_bridge_default.sql`, пустое значение выключает отправку; из UI Windows поле убрано). В Android-сборке (`//go:build android`) заказы отправляются через `orderBridgeAfterSync`; в десктопной — пустая заглушка `bridge_desktop.go`.

### Заказы

Когда:

- в конце успешного `syncJournalLocked()` после `api.sync_push`/`pull`;
- только для `order`-строк из `outbox_ops`, которые **приняты сервером в этом же цикле** (`accepted[r.OpID]`); `orderIDsFromOutbox` извлекает `data.id` (уникальные);
- вызов: `orderBridgeAfterSync(snapshot, bridgeRows)` → `bridgeOrders(snapshot, orderIDs)`;
- срабатывает и для обычных мутаций заказа, и для `SendCallDraft`/`SendAllCallDrafts` (они создают операцию `order` и синкаются).

Что отправляет:

- парсит `snapshot.orders` и `snapshot.settings.bridge_url`; пусто → выход;
- пропускает заказы, которых нет в `orderIDs`, а также `deleted=true`, `status=="cancelled"`, импортированные из таблицы (`id` начинается с `imp-` или `createdBy=="import"`), с пустым `addressText` или некорректной датой;
- `tab = sheetTabName(deliveryDate)`: `YYYY-MM-DD` → `DD.MM.YY` (например `2026-12-19` → `19.12.26`);
- группирует по вкладкам; элемент заказа:

```json
{
  "address": "<addressText.trim()>",
  "bottles": 2,
  "comment": "<см. ниже>",
  "district": "<district>",
  "otherDay": false
}
```

`comment` (`orderBridgeComment`), части через пробел:

1. `payment == "cashless"` → `Безнал`; `payment == "terminal"` → `Терминал`;
2. `note.trim()`, если не пусто;
3. если `sendPhone == true`, `phone` не пуст и `note` ещё не содержит телефон → `тел <phone>`.

Тело запроса на каждую вкладку:

```json
{
  "tab": "19.12.26",
  "orders": [
    {
      "address": "ул. Ленина, 1",
      "bottles": 2,
      "comment": "Безнал тел +79990001122",
      "district": "Центр",
      "otherDay": false
    }
  ]
}
```

HTTP:

- `POST <bridge_url>`, `Content-Type: application/json`, клиент с таймаутом 20 с;
- выполняется в отдельной горутине (не блокирует синхронизацию);
- читает до 4096 байт ответа, ожидает `{ok,error}`; ошибки/не-200 только логирует в logcat/Go log;
- без очереди, ретраев и без отметки отправки: при ошибке заказ повторно не отправится, пока он снова не попадёт в принятые операции.

### История звонков

Вызывается в `syncCallsLocked()` после `syncJournalLocked()` (и на Android, и технически на других ОС, но там `call_records.db` пуста). Для каждого локального звонка, который `callShareable` (`type != "missed" || processed == true`) и имеет непустой телефон:

- `id = "<user_id>:<local_id>:<incomingAt>"`; `user_id`/`user_name` из `snapshot.me` (fallback `device`/`operatorID`);
- сигнатура `callSyncSig` = `type|durationSec|processed|name|phone`;
- если звонок новый/изменённый и `bridge_url` не пуст, отправляет:

```json
{
  "action": "sync",
  "operator": "<имя сотрудника>",
  "push": [
    {
      "id": "u-1:12:1767000000000",
      "phone": "+79990001122",
      "address": "<name из call_records>",
      "district": "",
      "bottles": "",
      "comment": "Звонок: отвечен · 35 с",
      "processedAt": 1767000000000
    }
  ]
}
```

`comment` (`callHistoryComment`): `Звонок: отвечен` / `Звонок: пропущен` / `Звонок: <type>`; при `durationSec > 0` добавляется ` · N с`; при `processed`: для `missed` — ` · заказ принят`, иначе ` · обработан`.

- До 100 элементов на синк; клиент с таймаутом 12 с; ответ `{ok:true, accepted:[id...]}`; только для принятых сохраняются `hist_synced_at = now`, `hist_sig`, `name`. Непринятые/ошибка будут повторяться при следующей синхронизации (в пределах локальной БД).
- Параллельно `uploadCallsDBLocked` шлёт до 100 звонков в `api.sync_calls` и при успехе сохраняет `db_synced_at`/`db_sig`.

Включение: только Android-сборка для заказов (`//go:build android`); для звонков — наличие `call_records.db`; фактически отправка включается непустым `settings.bridge_url` в облаке. Тумблера в приложении нет.

---

## 1.8. `routesort_service.go` и Android

`routesort_service.go` — тонкие методы-обёртки `Service` над `rsapp.Service` (RouteSort). В `newService` (`service.go:126-130`) RouteSort создаётся только при `runtime.GOOS != "android"`:

```go
if runtime.GOOS != "android" {
    if rs, rsErr := rsapp.New(filepath.Join(dir, "routesort")); rsErr == nil {
        s.routeSort = rs
    }
}
```

Поэтому на Android `s.routeSort == nil`, и все методы `routesort_service.go` возвращают пустые значения/ошибку `модуль сортировки маршрутов недоступен`:

- `Paste() ""`, `CopyText() false`, `Preview() PreviewResult{}`;
- `ListSynonyms/Suggest/SuggestFast` → `nil, errRouteSortUnavailable`;
- `SaveSynonym/UpdateSynonym/DeleteSynonym/SaveSettings` → ошибка;
- `Sort` → `SortResult{Message: errRouteSortUnavailable.Error()}`;
- `PlanRun`/`ReorderRun` → `PlanResult{Message: ...}`;
- `GetSettings` → пустые настройки.

Для переноса на Tauri это значит: Android-версия не обязана включать RouteSort и его SQLite-хранилище, если только не требуется новая функциональность. Не путать с `routing.go`/`geo.go` (`RoutePlan`) — это отдельный авто-маршрут.

---

# 2. Сигнатуры `WaterNativeBridge` и способы вызова

## 2.1. Регистрация моста

`MainActivity.setupWebView()` (Java, `com.wails.app`):

```java
webView.addJavascriptInterface(new ru.ordercontrol.waterdelivery.WaterNativeBridge(this), "WaterNative");
```

То есть в JS доступен `window.WaterNative`; методы синхронные, `@JavascriptInterface`, принимают одну строку JSON и возвращают строку JSON. Исключения внутри методов в основном перехватываются и превращаются в `{ok:false,error}`. `WaterNativeBridge` получает `activity`, `context = activity.applicationContext`.

## 2.2. Полный перечень методов

| Метод                      | Payload (JSON-строка)                                               | Успешный ответ                                                                                                        | Ошибка/особенности                                                                                                                                                         |
| -------------------------- | ------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `showNotification`         | `{title?:string, body?:string, id?:int}`                            | `{ok:true, posted:boolean, permission:boolean}`                                                                       | `{ok:false,error:"Ошибка уведомления"}`. `id` по умолчанию `1001`; `posted=false`, если канал/разрешение запрещают; `permission = Notifications.hasPermission`             |
| `showOrderNotification`    | `{address?:string,bottles?:int,phone?:string,note?:string,id?:int}` | `{ok:true, posted, permission}`                                                                                       | заголовок «Новый заказ»; тело — части `address`, `Бутыли: N` (если `bottles>0`), `phone`, `note` через `, `; если пусто — «Поступил новый заказ»; `id` по умолчанию `1003` |
| `showSummaryNotification`  | `{id?:int}`                                                         | объект `OrderSummary` (`ok, todayActive, newCount, inDeliveryCount, deliveredToday, date, sourceFound`) плюс `posted` | если JSON payload битый — работает с дефолтным `id=1002`; ошибка → `{ok:false,error:"Ошибка уведомления"}`                                                                 |
| `refreshWidgets`           | `{}`                                                                | `{ok:true, summary:{...OrderSummary...}}`                                                                             | `{ok:false,error:"Ошибка обновления виджетов"}`                                                                                                                            |
| `getWidgetSummary`         | `{}`                                                                | `{...OrderSummary...}` (с `ok:true`)                                                                                  | `{ok:false,error:"Ошибка чтения сводки"}`                                                                                                                                  |
| `getOrderSummary`          | `{}`                                                                | то же                                                                                                                 | то же                                                                                                                                                                      |
| `checkUpdate`              | `{force?:bool}`                                                     | см. `UpdateManager.resultToJson`: `{currentVersionName,currentVersionCode,status,available,...}`                      | `{status:"error",available:false,error:"Ошибка проверки"}`                                                                                                                 |
| `downloadAndInstallUpdate` | `{versionName,versionCode,notes,apkName,apkUrl,sizeBytes,force?}`   | `{ok:true,status:"install_started",apkPath,versionName}`                                                              | `{ok:false,status:"install_permission_required"/"install_not_started"/"error",...}`                                                                                        |
| `openInstallPermission`    | `{}`                                                                | `{ok:true}`                                                                                                           | `{ok:false,error:"Не удалось открыть настройки"}`                                                                                                                          |
| `canInstall`               | `{}`                                                                | `{ok:true, granted:boolean}`                                                                                          | —                                                                                                                                                                          |
| `requestNativePermissions` | `{}`                                                                | `permissionStatusJson()` (состояние до ответа)                                                                        | запускает системный диалог; после ответа `NativeLifecycle.onPermissionsResult`                                                                                             |
| `getNativePermissions`     | `{}`                                                                | `permissionStatusJson()`                                                                                              | —                                                                                                                                                                          |
| `syncCalls`                | `{hours?:int}` (по умолчанию `1`)                                   | `{ok:true, added:int, total:int}`                                                                                     | `{ok:false,error:"Ошибка чтения журнала звонков"}`. Вызывает `CallStore.catchUp`                                                                                           |
| `listCalls`                | `{limit?:int}` (по умолчанию `50`)                                  | `{ok:true, calls:[StoredCall...]}`                                                                                    | `{ok:false,error:"Ошибка чтения звонков"}`                                                                                                                                 |
| `markCallProcessed`        | `{id:long}`                                                         | `{ok:true, changed:int}`                                                                                              | при `changed>0` ставит `SyncScheduler.scheduleCallOrder(context)`; ошибка → `{ok:false,error:"Ошибка отметки звонка"}`                                                     |
| `deleteCall`               | `{id:long}`                                                         | `{ok:true, removed:int}`                                                                                              | `{ok:false,error:"Ошибка удаления звонка"}`                                                                                                                                |
| `setTheme`                 | `{dark:bool}`                                                       | `{ok:true}`                                                                                                           | `{ok:false,error:"Ошибка темы"}`                                                                                                                                           |
| `dial`                     | `{phone:string}`                                                    | `{ok:true}`                                                                                                           | `{ok:false,error:"Пустой номер"}` / `"Не удалось открыть набор номера"`                                                                                                    |

Все методы возвращают JSON-строку. В `WaterNativeBridge` нет методов для работы с контактами, чтения журнала звонков напрямую (кроме `syncCalls/listCalls`), открытия URL, запроса произвольных разрешений.

## 2.3. Как вызывает JS

`frontend/src/native.ts`:

```ts
function bridge(): any { return (window as any).WaterNative || null; }

function callNative(method: string, payload: AnyObj = {}) {
  const n = bridge();
  if (!n || typeof n[method] !== "function") return;
  try { n[method](JSON.stringify(payload)); } catch { /* ... */ }
}

export function onSnapshotApplied(oldSnap, newSnap) {
  const n = bridge();
  if (!n || !newSnap) return;
  callNative("refreshWidgets", {});
  ...
  if (roles.includes("courier") && meId) {
    // до 3 заказов: !deleted, courierId === meId, status === "sent",
    // у которых в oldSnap статус этого id не был "sent"
    callNative("showOrderNotification", {
      address: o.addressText || "", bottles: Number(o.bottles) || 0,
      phone: o.phone || "", note: o.note || "",
    });
  }
  if (roles.includes("admin") || roles.includes("dispatcher")) {
    const fresh = orders.filter(o => o && !o.deleted && !oldIds.has(String(o.id || ""))).length;
    if (fresh > 0) callNative("showSummaryNotification", {});
  }
}
```

- `onSnapshotApplied(prevSnapshot, s.snapshot)` вызывается из `MobileApp.vue` в `applyState()` при изменении `snapshot` после `GetState()` (опрос каждые 4 с через `GetStateStamp`; в фоне WebView не опрашивает).
- `refreshWidgets` вызывается на каждом новом снимке.
- Уведомление о новом заказе курьеру — только для переходов в `status === "sent"` (новый sent-заказ тоже считается: проверяется только `oldStatus.get(id) === "sent"`), до 3 штук.
- Уведомление-сводка админу/диспетчеру — если в новом снимке есть хотя бы один заказ, которого не было в старом (не удалённый), независимо от статуса/даты.
- `callNative` не ждёт результат; методы `WaterNative` синхронны, поэтому в Wails это работает без `await`.

`frontend/src/service.ts`:

```ts
async function nativeCall(method: string, payload: AnyObj = {}): Promise<any> {
  const n = (window as any).WaterNative || null;
  if (!n || typeof n[method] !== "function")
    return { ok: false, error: "доступно только на Android" };
  try {
    const raw = await n[method](JSON.stringify(payload));
    return typeof raw === "string" ? JSON.parse(raw) : raw;
  } catch (e: any) {
    return { ok: false, error: String(e?.message || e || "ошибка") };
  }
}

export const CheckUpdate = (force = false) => {
  const n = (window as any).WaterNative || null;
  if (n && typeof n.checkUpdate === "function")
    return nativeCall("checkUpdate", force ? { force: true } : {});
  return Wails.CheckUpdate();
};
export const DownloadInstallUpdate = (info: any) => {
  const n = (window as any).WaterNative || null;
  if (n && typeof n.downloadAndInstallUpdate === "function")
    return nativeCall("downloadAndInstallUpdate", {
      versionName: info?.versionName ?? "",
      versionCode: info?.versionCode ?? 0,
      notes: info?.notes ?? "",
      apkName: info?.apkName ?? "",
      apkUrl: info?.apkUrl ?? "",
      sizeBytes: info?.sizeBytes ?? 0,
    });
  return Wails.DownloadInstallUpdate(JSON.stringify(info));
};
export const RequestNativePermissions = () =>
  nativeCall("requestNativePermissions");
export const ListCalls = (limit = 40) => nativeCall("listCalls", { limit });
export const SyncCalls = (hours = 24) => nativeCall("syncCalls", { hours });
export const MarkCallProcessed = (id: number) =>
  nativeCall("markCallProcessed", { id });
export const DeleteCall = (id: number) => nativeCall("deleteCall", { id });
export const OpenInstallPermission = () => nativeCall("openInstallPermission");
export const CanInstall = () => nativeCall("canInstall");
export const GetNativePermissions = () => nativeCall("getNativePermissions");
export const GetWidgetSummary = () => nativeCall("getWidgetSummary");
export const GetOrderSummary = () => nativeCall("getOrderSummary");
export const RefreshWidgets = () => nativeCall("refreshWidgets");
export const SetTheme = (dark: boolean) => nativeCall("setTheme", { dark });
export const Dial = (phone: string) => nativeCall("dial", { phone });
```

`MobileApp.vue` при монтировании использует `Svc.RequestNativePermissions()`, `Svc.ListCalls(40)` при открытии «Звонки», `Svc.MarkCallProcessed`, `Svc.DeleteCall`, `Svc.Dial` (с fallback `tel:`), `Svc.CheckUpdate(true/false)`, `Svc.CanInstall`, `Svc.OpenInstallPermission`, `Svc.DownloadInstallUpdate`. `App.vue` (Windows-интерфейс) тоже умеет `n.dial` и `Svc.CheckUpdate`, но в Android выбирается `MobileApp.vue` по `navigator.userAgent` (`main.ts`).

## 2.4. JNI и Go

Единственная собственная JNI-функция проекта: `Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync` (`android_sync.go`), вызывается из Kotlin `NativeSync.sync(dataDir: String): Int`. Wails генерирует множество собственных JNI-функций для `WailsBridge` (`nativeInit`, `nativeServeAsset`, `nativeEmitEvent`, ...), но они относятся к Wails и в Tauri не переносятся.

---

# 3. Манифест, ресурсы, Gradle и сборка Go-версии

## 3.1. Манифест

`build/android/app/src/main/AndroidManifest.xml`:

- `package` не указан; `namespace = 'com.wails.app'` в `app/build.gradle`; `applicationId = "ru.ordercontrol.waterdelivery"`.
  - Классы Wails: `com.wails.app.MainActivity`, `com.wails.app.WailsForegroundService`.
  - `R` и `BuildConfig` — в пакете `com.wails.app` (`import com.wails.app.R`, `import com.wails.app.BuildConfig`).
  - Компонент запуска: `ru.ordercontrol.waterdelivery/com.wails.app.MainActivity`.
- `<application android:allowBackup="true" android:icon="@mipmap/ic_launcher" android:label="@string/app_name" android:roundIcon="@mipmap/ic_launcher_round" android:supportsRtl="true" android:theme="@style/Theme.WailsApp" tools:targetApi="31">`.
- `MainActivity`: `exported=true`, `launchMode=singleTask`, `configChanges=orientation|screenSize|keyboardHidden|uiMode`, `windowSoftInputMode=adjustResize`, intent-filter `MAIN`/`LAUNCHER`.
- `PhoneStateReceiver`, `BootReceiver`, `OrdersWidgetProvider`, `UnprocessedWidgetProvider`, `FileProvider`, `WailsForegroundService` — см. разделы 1.1, 1.3, 1.5.
- `<queries>`: `android.media.action.IMAGE_CAPTURE`, `android.media.action.VIDEO_CAPTURE` (для камеры Wails).
- `uses-feature android.software.leanback required=false`.

Полный набор `uses-permission` из исходного манифеста:

```
INTERNET, VIBRATE, ACCESS_NETWORK_STATE, USE_BIOMETRIC, POST_NOTIFICATIONS,
ACCESS_FINE_LOCATION, ACCESS_COARSE_LOCATION, CAMERA,
FOREGROUND_SERVICE, FOREGROUND_SERVICE_DATA_SYNC, FOREGROUND_SERVICE_SPECIAL_USE,
READ_PHONE_STATE, READ_CALL_LOG, READ_CONTACTS, WRITE_CONTACTS, GET_ACCOUNTS,
REQUEST_INSTALL_PACKAGES, REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, RECEIVE_BOOT_COMPLETED
```

Объединённый debug-манифест дополнительно содержит (из зависимостей): `USE_FINGERPRINT`, `WAKE_LOCK`, permission `ru.ordercontrol.waterdelivery.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION`, `InitializationProvider` с `WorkManagerInitializer`, сервисы WorkManager (`SystemAlarmService`, `SystemJobService`, `SystemForegroundService`), его receivers (`RescheduleReceiver`, `ForceStopRunnable$BroadcastReceiver`, `ConstraintProxyUpdateReceiver`, `DiagnosticsReceiver`), `androidx.profileinstaller.ProfileInstallReceiver`, `MultiInstanceInvalidationService` из Room.

## 3.2. `app/build.gradle`

```groovy
plugins { id 'com.android.application' }

android {
    namespace = 'com.wails.app'
    compileSdk = 36
    buildFeatures { buildConfig = true }
    defaultConfig {
        applicationId = "ru.ordercontrol.waterdelivery"
        minSdk = 26
        targetSdk = 36
        versionCode = 82
        versionName = "0.2.81"
        ndk { abiFilters 'arm64-v8a', 'x86_64' }
    }
    signingConfigs {
        release {
            if (hasKeystore) {
                storeFile = file(System.getenv("ANDROID_KEYSTORE_FILE"))
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
            }
        }
    }
    buildTypes {
        release {
            minifyEnabled = false
            signingConfig = hasKeystore ? signingConfigs.release : signingConfigs.debug
        }
        debug { debuggable = true }
    }
    compileOptions { sourceCompatibility = JavaVersion.VERSION_11; targetCompatibility = JavaVersion.VERSION_11 }
    sourceSets { main { jniLibs.srcDirs = ['src/main/jniLibs']; assets.srcDirs = ['src/main/assets'] } }
    packagingOptions { doNotStrip '*/arm64-v8a/libwails.so'; doNotStrip '*/x86_64/libwails.so' }
}
```

- `hasKeystore` проверяется по непустому `ANDROID_KEYSTORE_FILE`. Если переменной нет, **release подписывается debug-ключом**.
- `minifyEnabled = false` (ProGuard-правила есть, но не применяются; `proguard-rules.pro` содержит keep для `native`-методов и `WailsBridge`/`WailsJSBridge`). При включении R8 нужно сохранить JNI-классы/`@JavascriptInterface`.
- В конце `tasks.configureEach` для `assembleDebug`/`assembleRelease` (`doLast`) переименовывает `app/build/outputs/apk/<variant>/app-<variant>.apk` в `WaterDelivery-<versionName>.apk` (удаляя старый dst).
- Явного плагина Kotlin нет (`org.jetbrains.kotlin.android` не подключён): AGP **9.0.1** использует встроенную поддержку Kotlin (built-in Kotlin), поэтому отдельная версия Kotlin в проекте не задана. Gradle wrapper — **9.2.1**.

Зависимости:

```
androidx.appcompat:appcompat:1.7.1
androidx.core:core-ktx:1.15.0
androidx.webkit:webkit:1.12.1
com.google.android.material:material:1.12.0
androidx.biometric:biometric:1.1.0
androidx.security:security-crypto:1.1.0-alpha06
androidx.work:work-runtime-ktx:2.9.1
```

Корневой `build.gradle`: `id 'com.android.application' version '9.0.1' apply false`.
`settings.gradle`: `google()`, `mavenCentral()`, `gradlePluginPortal()`; `FAIL_ON_PROJECT_REPOS`; `rootProject.name = "WailsApp"`, `include ':app'`.
`gradle.properties`: `android.useAndroidX=true`, `android.nonTransitiveRClass=true`, `org.gradle.jvmargs=-Xmx2048m -Dfile.encoding=UTF-8`.

## 3.3. Сборка `libwails.so` и APK (Go + Wails 3)

### Overlay и Go shared library

1. `build/config.yml`: `productName: WaterDelivery`, `productIdentifier: ru.ordercontrol.waterdelivery`, `version: "0.2.81"`.
2. `wails3 android overlay:gen -out build/android/overlay.json -config build/config.yml` генерирует `build/android/gen/main_android.gen.go` и `overlay.json` (заменяет `main_android.gen.go` в корне на версию с `//go:build android`):

```go
//go:build android
package main
import "github.com/wailsapp/wails/v3/pkg/application"
func init() {
    // In c-shared build mode main() не вызывается автоматически
    application.RegisterAndroidMain(main)
}
```

3. Go собирается как `c-shared` под Android NDK clang (API-уровень из `Taskfile.yml`: `MIN_SDK: "21"` — это только target clang для `libwails.so`, не `minSdk` приложения; в `app/build.gradle minSdk=26`). `CGO_ENABLED=1`, `GOOS=android`.

ARM64 (реальные устройства):

```powershell
$ndk = 'C:\Android\sdk\ndk\27.0.12077973\toolchains\llvm\prebuilt\windows-x86_64\bin'
$env:GOOS = 'android'; $env:GOARCH = 'arm64'; $env:CGO_ENABLED = '1'
$env:CC = "$ndk\aarch64-linux-android26-clang.cmd"
$env:CXX = "$ndk\aarch64-linux-android26-clang++.cmd"
go build -buildmode=c-shared -overlay build/android/overlay.json -tags android,debug -buildvcs=false `
  -o build/android/app/src/main/jniLibs/arm64-v8a/libwails.so .
```

x86_64 (эмулятор):

```powershell
$env:GOARCH = 'amd64'
$env:CC = "$ndk\x86_64-linux-android26-clang.cmd"
$env:CXX = "$ndk\x86_64-linux-android26-clang++.cmd"
go build -buildmode=c-shared -overlay build/android/overlay.json -tags android,debug -buildvcs=false `
  -o build/android/app/src/main/jniLibs/x86_64/libwails.so .
```

`Taskfile.yml` делает то же самое:

- `build`: `go mod tidy`, overlay, сборка фронтенда, `compile:go:shared` для `ARCH = HOST_ARCH` (на x86_64 хосте — `amd64` → `x86_64`; в `compile:go:shared` `amd64|x86_64` → `JNI_DIR=x86_64`, `GOARCH=amd64`; `arm64` → `arm64-v8a`). Флаги: debug `-tags android,debug -buildvcs=false -gcflags=all="-l"`; production `-tags production,android -trimpath -buildvcs=false -ldflags="-w -s"`.
- `compile:go:all-archs`: arm64 + amd64.
- `package`: production + arm64 по умолчанию, затем `assembleRelease`.
- `package:fat`: production + arm64, затем `compile:go:shared ARCH=amd64 PRODUCTION=true`, затем `assembleRelease` (fat APK с двумя ABI).
- `assemble:apk`: `./gradlew assembleDebug`, копирует свежий `app/build/outputs/apk/debug/WaterDelivery-*.apk` в `bin/WaterDelivery.apk`.
- `assemble:apk:release`: `./gradlew assembleRelease`, копирует `app/build/outputs/apk/release/WaterDelivery-*.apk` в `bin/WaterDelivery.apk`.
- `bundle` / `bundle:fat`: `bundleRelease` → AAB; debug — `bundleDebug`.
- `run`: `ensure-emulator`, `build`, `assemble:apk`, `adb uninstall ru.ordercontrol.waterdelivery`, `adb install bin/WaterDelivery.apk`, `adb shell am start -n ru.ordercontrol.waterdelivery/com.wails.app.MainActivity`.
- `run:device`: `build` arm64, `assemble:apk`, установка на первое физическое устройство.
- `deploy-emulator` / `deploy-device`: `package`, установка, запуск.
- `ensure-emulator`: ищет запущенный эмулятор, иначе первый AVD или создаёт `wails` из установленного system image; запускает и ждёт `sys.boot_completed`.

Практический результат из `docs/development.md`: debug APK `build/android/app/build/outputs/apk/debug/WaterDelivery-0.2.81.apk`; универсальный debug содержит обе `libwails.so` (`arm64-v8a`, `x86_64`). `jniLibs` копируются в APK, `doNotStrip` не даёт Gradle снять символы.

### Публикация

`scripts/publish-release.ps1`:

- берёт версию из `build/config.yml`, тег `v<Version>`;
- источник APK жёстко: `build/android/app/build/outputs/apk/debug/WaterDelivery-$Version.apk` (то есть публикуется **debug-APK**, подписанный debug-ключом, если не переопределяли);
- копирует `bin/WaterDelivery-amd64-installer.exe` → `WaterDelivery-Setup-$Version.exe` и APK → `WaterDelivery-$Version.apk`;
- `gh release create $tag ... --repo maximkarpiza/waterdelivery --title ... --notes ...`, предварительно проверяя, что релиз уже не существует, и что оба артефакта есть.

Имена ассетов критичны для `UpdateManager.kt`: APK должно называться `WaterDelivery-<versionName>.apk`; тег релиза — `v<versionName>` (или `V`).

---

# 4. Что важно учесть при переносе на Rust + Tauri 2

## 4.1. Рекомендуемая раскладка

1. **Rust-ядро** (отдельный crate или модули в `src-tauri`): БД `client_state.db`, синхронизация, SQLite (`rusqlite` bundled или `sqlx` sqlite), HTTP (`reqwest` с rustls, без OpenSSL), чтение `call_records.db`, `call_drafts`, Google-мост, логика звонков. Не зависит от Tauri `AppHandle`/`State` в фоновой функции.
2. **Tauri 2 Android-плагин** (например, `tauri-plugin-waternative`) с Kotlin-частью в `android/src/main/java/...`:
   - `@TauriPlugin class WaterNativePlugin(activity: Activity) : Plugin(activity)` с `@Command`-методами для JS (см. ниже);
   - `PhoneStateReceiver`, `CallSessionStore`, `CallStore`, `CallLogReader`, `ContactLookup`, `PhoneNormalizer`, `WorkSchedule`, `Notifications`, виджеты, `UpdateManager`/`ApkInstaller`, `SyncWorker`/`NativeSync`/`SyncScheduler`, `BootReceiver`;
   - ресурсы (layout виджетов, drawable, xml, raw `water_notify.ogg`, strings/colors), манифест-компоненты в `android/src/main/AndroidManifest.xml` плагина; имена классов в манифесте плагина — полные, чтобы не зависеть от namespace приложения; `R` — из namespace плагина.
   - альтернатива: положить Kotlin прямо в `src-tauri/gen/android/app/src/main/java/...` (проще, но `gen/android` — генерируемый проект; при перегенерации/обновлении Tauri можно потерять ручные правки; для долгосрочного варианта лучше локальный плагин или отдельный Android-модуль, подключаемый в `gen/android/settings.gradle`).
3. **JNI-обёртка Worker→Rust** — в основном crate приложения (`src-tauri/src/lib.rs`), который компилируется в cdylib, а не только в rlib плагина (см. 4.2).
4. **JS-фасад** вместо `window.WaterNative`: `invoke("plugin:waternative|...")`; сохранить JSON-контракты, чтобы минимизировать правки `MobileApp.vue`/`service.ts`/`native.ts`.

## 4.2. JNI из Kotlin в Rust для WorkManager (без Activity и WebView)

- Tauri 2 официально поддерживает вызов Rust из мобильного Kotlin-плагина через JNI: в Kotlin `System.loadLibrary("<имя_библиотеки_приложения>")` + `external fun`; в Rust `#[no_mangle] pub extern "system" fn Java_<пакет>_<Класс>_<метод>(env: JNIEnv, _class: JClass, ...) -> jint`. Для Tauri-приложения библиотека называется по `[lib] name` из `Cargo.toml` (в шаблоне Tauri часто `app_lib` → `libapp_lib.so`, а не `libwails.so`). Точное имя проверить в собранном APK (`unzip -l ... | grep '\.so'`) и в `gen/android` Gradle.
- Не использовать `wails`. Класс/метод лучше переименовать в нейтральные `ru.ordercontrol.waterdelivery.sync.NativeSync.sync`, тогда символ: `Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync`. Подчёркивания в именах Java кодируются в JNI как `_1`, поэтому в новых именах классов/методов лучше избегать `_` или учитывать это правило.
- **Экспорт символа.** Если JNI-функция лежит только в rlib-зависимости (плагине), линковщик cdylib может не включить/не экспортировать её без ссылки из основного crate. Надёжно: определить `#[unsafe(no_mangle)] pub extern "system" fn ...` в `src-tauri/src/...` (crate, дающий cdylib) и из неё вызвать `core::sync_from_data_dir(path)`. Проверить `llvm-nm -D --defined-only lib<name>.so | grep Java_...` (или `nm -D`), что символ в динамической таблице. Учитывать `strip`/LTO/`panic = "abort"`: не полагаться на `catch_unwind`, если профиль ставит abort; лучше явно проверять ошибки и не паниковать на границе JNI (при panic через FFI — abort процесса).
- **Kotlin:**
  ```kotlin
  object NativeSync {
      init { System.loadLibrary("app_lib") } // имя = lib<name>.so приложения Tauri
      @JvmStatic external fun sync(dataDir: String): Int
  }
  ```
  `System.loadLibrary` в `init` сработает и в процессе, поднятом только под WorkManager, без Activity/WebView. `lib<name>.so` должно быть упаковано для всех ABI APK (`arm64-v8a`, `x86_64`).
- **Rust:**
  ```rust
  #[cfg(target_os = "android")]
  #[unsafe(no_mangle)] // в edition 2021: #[no_mangle]
  pub extern "system" fn Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync(
      mut env: jni::JNIEnv,
      _class: jni::objects::JClass,
      data_dir: jni::objects::JString,
  ) -> jni::sys::jint {
      let dir = match env.get_string(&data_dir) { Ok(s) => s.into(), Err(_) => return -1 };
      match water_core::sync_blocking(std::path::Path::new(&dir)) { Ok(_) => 1, Err(_) => -1 }
  }
  ```
  (точные типы `jni` 0.21: `JNIEnv<'_>`, `JClass<'_>`, `JString<'_>`; сигнатура должна совпадать с Kotlin `external fun sync(String): Int`).
- **Никакого Tauri runtime в Worker.** WorkManager запускает процесс приложения без `MainActivity`; `setup`/WebView/`AppHandle`/`PathResolver`/Tauri state могут быть не инициализированы. Rust-функция должна:
  - принять `data_dir` строкой из Kotlin (`applicationContext.dataDir.absolutePath`) и не зависеть от Tauri path API;
  - инициализировать логирование (`android_logger`) идемпотентно; не падать, если уже инициализировано;
  - использовать глобальный headless-core (`OnceLock<Mutex<Core>>` или пул по `data_dir`), чтобы при живом foreground-процессе Worker и UI-команды делили одно соединение/блокировку; при холодном старте ядро инициализируется первым вызовом;
  - не вызывать `tauri::command`/плагины, требующие Activity;
  - при необходимости уведомлений из фона (сейчас их нет) — отдельный JNI-вызов в Kotlin после `sync`, а не попытка достучаться до WebView.
- **Коды возврата и retry** сохранить как в Go: `0` — нет токена/URL (успех без синка), `1` — успех, `-1` — ошибка/retry. Можно улучшить: возвращать разные отрицательные коды или строку ошибки для логов, но Kotlin-маппинг `1,0 -> success`, иначе `retry` оставить, иначе WorkManager будет бесконечно ретраить конфигурационные ошибки.
- **ABI**: в APK должны быть `lib<name>.so` для `arm64-v8a` и `x86_64`. Tauri по умолчанию собирает 4 ABI (`aarch64`, `armv7`, `i686`, `x86_64`); для паритета с Go ограничить `--target aarch64 --target x86_64` (или `abiFilters` в Gradle, если нужно). Проверить, что JNI-символ есть в обеих `.so`.

## 4.3. Общий доступ к `client_state.db`, `call_records.db` и путям

- **Путь `app_data_dir` в Tauri 2.** В актуальных исходниках Tauri (`crates/tauri/src/path/android.rs`, `mod.rs`) `app_data_dir()` на Android вызывает `PathPlugin.getDataDir()` (`activity.dataDir`), то есть `/data/user/0/<applicationId>` — без добавления `<identifier>` (если не задан `app.appDirectoriesOverride`). Это совпадает с `context.dataDir` и с тем, где Go-версия держит `client_state.db` (`/data/user/0/ru.ordercontrol.waterdelivery/client_state.db`). Нужно зафиксировать версию Tauri и проверить путь на устройстве; не задавать `appDirectoriesOverride`, иначе `SnapshotStore`/Worker разойдутся с ядром. В Rust-ядре лучше не хардкодить `/data/user/0/...` (Go так делает, но это ломается в work profile/другом пользователе): получать `app.path().app_data_dir()` на переднем плане и `context.dataDir` в Kotlin, передавать один и тот же путь.
- **`call_records.db`: исправить расхождение.** Выбрать, например, `<dataDir>/call_records.db` (как ожидает Go-код и где его ищут тесты) либо `<dataDir>/files/call_records.db` (как сейчас пишет Kotlin). Затем:
  - `CallStore` в Kotlin открывает `File(File(context.dataDir, "call_records.db"))` (или наоборот Rust читает `files/`);
  - Rust-ядро читает тот же путь;
  - миграция существующих установок: если на устройстве уже есть `files/call_records.db`, при первом запуске перенести/скопировать её в новый путь (или читать оба пути, объединяя по `id`/`incoming_at`), иначе потеряется локальная история звонков.
- **Конкурентный доступ.** Kotlin пишет `call_records.db` из `PhoneStateReceiver` / Worker / main, Rust читает и может писать `auto_call_done`? Нет, `auto_call_done` в `client_state.db`; Rust только читает `call_records.db` (в Go) — в Rust-версии можно оставить так. Для `call_records.db` включить WAL + `PRAGMA busy_timeout` (в Go `readLocalCalls` ставит `busy_timeout=2000`), в Kotlin `SQLiteDatabase` по умолчанию busy timeout может блокировать; лучше использовать общий подход/ретраи.
- **`client_state.db`.** Rust-ядро должно сохранить совместимую схему и семантику `kv.snapshot` + `outbox_ops` + `auto_call_done` + `call_drafts` + `synced_calls` + `calls_cache`, если важна миграция существующих установок без потери офлайн-очереди, черновиков и звонков. Иначе — одноразовая миграция/сброс при обновлении. `kv.config` содержит `dbUrl` и `token` в открытом JSON — при переписывании можно сохранить для совместимости или перенести токен в защищённое хранилище (Android Keystore), но тогда предусмотреть миграцию.
- **SQLite-драйвер.** Go использовал WASM-драйвер `ncruces/go-sqlite3` из-за SIGSYS на `lstat` в `modernc.org/sqlite` на Android 15; в Rust это ограничение Go-драйверов не относится. Подойдут `rusqlite` с bundled SQLite (сборка C через NDK) или `sqlx` sqlite. Обязательно `WAL`, `busy_timeout`, одна writer-блокировка/пул; не держать транзакцию на время сетевых запросов (в Go `syncLocked` держит мьютекс сервиса на весь синк, но SQLite-транзакции короткие).
- **Снимок для Kotlin-виджетов.** Вариант 1 (паритет): Kotlin `SnapshotStore` продолжает читать `kv.snapshot` из `client_state.db` кусками (как сейчас); Rust пишет `kv.snapshot` в той же БД. Вариант 2 (проще и надёжнее): Rust после каждого изменения снимка атомарно пишет компактный `<dataDir>/widget_summary.json` (через `.tmp` + `rename`), а Kotlin `SnapshotStore`/виджеты читают его; `getOrderSummary`/`getWidgetSummary`/`showSummaryNotification` используют тот же JSON. Это избавляет от парсинга мегабайтного JSON и `CursorWindow`-трюков, но добавляет новый файл; старый `SnapshotStore` можно оставить fallback'ом. В любом случае сводка должна строиться по локальной дате устройства для `deliveryDate == today` и тем же правилам статусов.
- **`call_records.db` в Rust.** Если ядро на Rust читает `call_records` напрямую, оно должно поддерживать старую БД без `resolved_at` (как Go: проверка колонки и `COALESCE`), сортировку `ORDER BY id`, фильтрацию по `auto_call_done`. Если Rust-ядро и Kotlin-хранилище остаются раздельными, JNI-функция Worker получает `dataDir`; Rust сам вычисляет путь к `call_records.db` по согласованному правилу.

## 4.4. Фоновая синхронизация

- Перенести `SyncWorker`/`SyncScheduler` в Kotlin-часть Tauri-плагина почти без изменений (WorkManager 2.9.x, `CoroutineWorker` не обязателен — синхронный `Worker` проще; JNI-вызов блокирующий, Worker выполняется в фоновом потоке WorkManager).
- Сохранить расписание: периодическая работа 15 мин + flex 5 мин с `NetworkType.CONNECTED`, немедленная one-time `KEEP`, и `water_sync_call_order` без constraint с `REPLACE`; имена `water_sync_periodic`, `water_sync_now`, `water_sync_call_order` можно оставить (полезно при обновлении с Go-версии: WorkManager может сохранить старые задачи с классом `SyncWorker` из прежнего пакета — старый воркер после обновления может не найти класс; стоит отменить/пересоздать работы при первом запуске новой версии, либо сохранить имя класса/пакета `ru.ordercontrol.waterdelivery.sync.SyncWorker` и `NativeSync`, чтобы старые задачи продолжили работать). Это важный нюанс обновления: WorkManager хранит имя класса воркера в своей БД; если класс переименован/удалён, задача упадёт при следующем запуске. Либо оставить тот же FQCN воркера в Kotlin-плагине, либо при старте вызвать `WorkManager.cancelAllWork`/`cancelUniqueWork` для старых имён и заново `schedule()`.
- В `SyncWorker` перед JNI оставить догонку `CallStore.catchUp(7 дней)` и `refreshNames`; после успеха — `WidgetRefresh.updateAllSync`. Ошибки JNI/сети → `Result.retry()` (WorkManager сам сделает backoff).
- Ограничения Android: периодическая работа не гарантирует точные 15 минут (Doze, батарея, OEM-оптимизации); WorkManager может откладывать. Для звонков критичны также события `PHONE_STATE` и догонка из `CallLog` при следующем запуске. Запрос исключения из оптимизации батареи (`ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`) оставить один раз, как в Go, либо заменить на ссылку в настройки.
- `BootReceiver` можно оставить; лучше использовать `goAsync()` (или `WorkManager` one-time) вместо «голого» `Thread`, чтобы система не убила процесс до завершения `catchUp`.
- Если Rust-ядро обрабатывает синк быстрее 10 минут (лимит WorkManager Worker) — всё в порядке. Учитывать, что сетевой синк может идти 45+ с на запрос; таймауты и отмену по `Result.retry` продумать (в Go `pgCallLocked` — 45 с, HTTP-клиент GitHub — 15/30 с, Google-мост — 20/12 с; для Rust задать явные таймауты и общий лимит).

## 4.5. Уведомления

- Канал, звук и внешний вид уведомлений Android запоминает на уровне системы: **не менять `id` существующего канала `water_orders_v2` и его звук** для уже установленных пользователей; если нужен новый звук — создавать новый ID (как это сделали при переходе с `water_orders` на `water_orders_v2`). В Kotlin-плагине перенести `Notifications.kt` почти без изменений, заменив `MainActivity::class.java` на Tauri-активити (или использовать `packageManager.getLaunchIntentForPackage(packageName)` — безопаснее, не зависит от класса Tauri Activity). `PendingIntent` оставить `FLAG_IMMUTABLE | FLAG_UPDATE_CURRENT`.
- Small icon — обязательно монокромный белый на прозрачном (`ic_stat_water`), иначе на части Android будет белый квадрат; перенести вектор в ресурсы плагина/приложения.
- На Android 13+ запрос `POST_NOTIFICATIONS` — через runtime API. В Tauri-плагине запрос разрешений можно делать через `Plugin.requestPermissions`/`ActivityCompat.requestPermissions` и обрабатывать результат в плагине; JS-команда может возвращать текущий статус, а после ответа пользователя нужно оповещать фронтенд (событие/повторный запрос `getNativePermissions`) или просто обновлять статус при следующем опросе.
- `requestNativePermissions` в Go-версии запрашивает 4 разрешения одним вызовом; Android покажет до 4 диалогов подряд. В Tauri можно так же (через `ActivityCompat.requestPermissions`), но лучше запрашивать по мере надобности и объяснять пользователю, зачем `READ_CALL_LOG`.
- `NotificationManagerCompat.areNotificationsEnabled()` + `POST_NOTIFICATIONS` — сохранить семантику `posted=false` при отказе, не считать это ошибкой.
- Уведомления в текущей архитектуре инициируются только из JS при новом снимке на переднем плане. В Tauri `onSnapshotApplied` вызывается после `invoke`-получения состояния; если хочется уведомлять о новых заказах в фоне (при синке WorkManager), нужно добавить нативный вызов уведомления из Kotlin после JNI-синка или из Rust через JNI — это новое поведение, а не паритет.
- Дефолтные ID `1001/1002/1003` лучше сохранить или исправить перезапись заказов (выдавать уникальные ID на заказ), но изменение поведения согласовать.

## 4.6. Виджеты

- В Tauri нет встроенного аналога AppWidgetProvider — переносить `WidgetProvider/*`, layout'ы, drawable, xml-метаданные, строки и цвета как ресурсы Android-модуля/плагина. `RemoteViews` работают только с ограниченным набором layout'ов/виджетов; текущие `LinearLayout`, `TextView`, `ImageView`, `FrameLayout` допустимы; `setInt(..., "setBackgroundResource", ...)` и `setImageViewResource` — тоже.
- `android:updatePeriodMillis="0"` оставить: периодическое обновление системой не используется, обновление только по `onUpdate`/`onEnabled` и явному `refreshWidgets`/после Worker.
- Клик должен вести на Tauri `MainActivity` (`Intent(context, MainActivity::class.java)` или launch intent пакета) с теми же флагами; `PendingIntent` requestCode `100`/`200` (`UPDATE_CURRENT | IMMUTABLE`), иначе после обновления приложения интент может вести на старый класс.
- `WidgetRefresh.updateAllSync` должен быть потокобезопасен и вызываться из Worker/JS/приёмников; executor на один поток можно оставить.
- **R-класс.** В Go-проекте namespace `com.wails.app`, и Kotlin импортирует `com.wails.app.R`. В Tauri-плагине R будет в namespace плагина (например, `ru.ordercontrol.waterdelivery.native.R`), а в `gen/android/app` — в namespace приложения. Импорты надо поправить; XML-ссылки внутри ресурсов плагина разрешаются через его же R при сборке AAR. Если ресурсы положить в `gen/android/app/src/main/res`, R будет `ru.ordercontrol.waterdelivery.R`.
- `SnapshotStore.findStateDb` и `readSnapshot` (или новая `widget_summary.json`) должны знать фактический путь Tauri-данных и уметь пережить отсутствие/блокировку БД. Если Rust пишет `kv.snapshot` в той же SQLite WAL, чтение `OPEN_READONLY` из Kotlin должно видеть WAL (SQLite на Android это умеет при наличии `-wal`/`-shm`; не открывать БД в immutable-режиме). Если оставляете `CursorWindow`-обход — перенести его без изменений.
- После обновления APK лаунчер может сам вызвать `onUpdate`; на `BOOT_COMPLETED` WorkManager/launcher обновят виджет; `BootReceiver` в Go-версии не вызывает `WidgetRefresh` напрямую (только через `scheduleCallOrder` → Worker), это можно улучшить.

## 4.7. Обновление APK

- Tauri-плагин `tauri-plugin-updater` не стоит использовать «как есть»: он рассчитан на свой формат подписи/манифеста обновлений, а текущий процесс раздаёт APK через GitHub Releases с именем `WaterDelivery-<version>.apk` и принудительной переустановкой той же версии. Проще перенести `UpdateManager.kt`/`ApkInstaller.kt` в Kotlin-плагин и вызывать их командами `checkUpdate`/`downloadAndInstallUpdate`/`openInstallPermission`/`canInstall` либо переписать проверку/скачивание на Rust (`reqwest`), оставив Kotlin только установку (FileProvider/PendingIntent/Activity). Оба варианта рабочие; Kotlin-вариант — минимальный риск, Rust-вариант — меньше дублирования, если ядро всё равно на Rust, но проверка APK через `PackageManager.getPackageArchiveInfo` потребует JNI/Platform API.
- **Имя и формат релиза** сохранить: тег `v<versionName>` (например `v0.2.82`), ассет `WaterDelivery-0.2.82.apk`; `versionName` в APK должна быть `0.2.82`, `versionCode` — увеличиваться (сейчас 82; следующий минимум 83). `UpdateManager` сравнивает в первую очередь `versionName` по сегментам, `versionCode` — fallback и проверка `archive.longVersionCode >= info.versionCode`. Несогласованность `versionName`/`versionCode` с тегом сломает принудительное обновление.
- **Подпись.** Android не установит обновление поверх приложения с другой подписью. Текущий Go-релиз, судя по `publish-release.ps1`, публикует debug-собранный APK (`outputs/apk/debug`), если скрипт не менялся; release-сборка без `ANDROID_KEYSTORE_FILE` тоже подписывается debug-ключом. Перед первым Tauri-релизом проверить сертификат установленного APK (`apksigner verify --print-certs WaterDelivery-0.2.81.apk`) и подписывать Tauri-APK тем же ключом; иначе пользователям придётся удалять приложение (с потерей данных). Настроить release `signingConfig` в `gen/android/app/build.gradle.kts`/`keystore.properties` (по документации Tauri «Android Code Signing»), а не полагаться на debug-подпись Tauri.
- **`applicationId`** обязательно оставить `ru.ordercontrol.waterdelivery`: иначе это другое приложение, без доступа к старым данным и без обновления поверх. `versionCode`/`versionName` — синхронизировать с `tauri.conf.json`/`tauri.properties`/Gradle.
- **FileProvider.** В Go-манифесте authority `ru.ordercontrol.waterdelivery.fileprovider`, paths `files-path updates/`. В Tauri-приложении проверить итоговый merged manifest: Tauri/плагины могут уже объявлять `androidx.core.content.FileProvider` с authority `${applicationId}.fileprovider` (например, для файловых плагинов). Если authority совпадает с чужим провайдером, будет ошибка манифест-мерджера/конфликт; тогда сменить authority на уникальный, например `${applicationId}.waterupdates`, и обновить `FileProvider.getUriForFile(...)`. `<provider>` и `<paths>` можно объявить в манифесте/ресурсах плагина с `${applicationId}` placeholder — он подставится applicationId приложения.
- **Установка только из Activity.** `ACTION_VIEW`/`ACTION_INSTALL_PACKAGE` с `FileProvider` URI запускать с UI-потока Activity (в Tauri-команде плагина `activity.runOnUiThread`); из фонового потока/application context на Android 10+ диалог установки может не появиться. `ApkInstaller.install` уже это учитывает; при порте на Rust-команду нужно передать Activity/выполнить на UI-потоке.
- **Разрешение установки.** Манифест: `REQUEST_INSTALL_PACKAGES`; проверка `canRequestPackageInstalls()`; при отказе — `ACTION_MANAGE_UNKNOWN_APP_SOURCES` с `package:<pkg>`. Это специальный доступ, не runtime-разрешение. После возврата из настроек пользователь должен повторить установку (в Go UI — повторное нажатие/принудительное обновление).
- **Сеть/проверка.** Сохранить `User-Agent "WaterDelivery (Android)"`, GitHub API `Accept: application/vnd.github+json`, fallback на `github.com/.../releases/latest` по `Location` (на случай rate limit/HTML), таймауты, до 3 попыток скачивания, проверку `packageName` и версии. Добавить проверку размера/`Content-Length` и, желательно, SHA-256 из релиза (новая возможность), но не ломать совместимость с текущими релизами без хеша. Скачивать в `filesDir/updates`, не в `cache` (система может очистить).
- **Публикация.** Обновить `publish-release.ps1`/аналог: APK Tauri должен попадать в `build/.../WaterDelivery-<version>.apk` или сразу копироваться под этим именем; ассет релиза — `WaterDelivery-<version>.apk`; Windows-установщик остаётся `WaterDelivery-Setup-<version>.exe`. Проверить, что Tauri-сборка не добавляет `-debug`/`-universal` в имя релизного ассета.

## 4.8. Разрешения, манифест и Tauri-плагин

- В Tauri 2 Android-плагин — это Kotlin-класс `@TauriPlugin class ... : Plugin(activity)` с `@Command`-методами и регистрацией в Rust через `api.register_android_plugin("<package>", "<ClassName>")` в `setup` плагина. JS вызывает команды через `invoke("plugin:<name>|<command>", payload)`. **Права Tauri ACL**: для плагина нужно объявить permission-файл (например, `permissions/default.toml` с allow-командами) и сослаться на набор в capability приложения; иначе вызовы будут отклонены с «plugin command not allowed». Для app-level команд (`#[tauri::command]`) достаточно `invoke_handler`, но смешивать оба подхода не обязательно: можно все собственные команды сделать app-level, а Kotlin-плагин держать для нативной инициализации/событий/разрешений. Практичнее: команды `checkUpdate`, `listCalls`, `dial` и т. д. — app-level Rust-команды, вызывающие Kotlin через `PluginHandle::run_mobile_plugin`/JNI, либо `@Command` в плагине с permission-файлом.
- **Асинхронность.** В Tauri `invoke` всегда возвращает Promise. Переписать `nativeCall`/`callNative`: `callNative` должен возвращать Promise (или использовать `void invoke(...).catch(...)`) и обрабатывать ошибки, а места, где важен порядок (например, `RequestNativePermissions` перед синком, `DownloadInstallUpdate`), — `await`. В Go-версии `requestNativePermissions` возвращал статус до ответа; в Tauri можно вернуть текущий статус и отправить событие после ответа пользователя, а `MobileApp` обновит статус при следующем обращении.
- **Манифест-компоненты в плагине.** AAR-манифест плагина мерджится в приложение; можно объявить все `uses-permission`, `receiver`, `service`, `provider` там. Использовать полные имена классов (`ru.ordercontrol.waterdelivery.native.PhoneStateReceiver` и т. п.), потому что относительные имена в библиотеке могут разрешаться от namespace плагина/приложения по-разному. Для `PhoneStateReceiver`/`BootReceiver`/widget-провайдеров сохранить `android:exported="true"` (Android 12+ иначе manifest merger error/не работает). Для WorkManager зависимости (`androidx.work:work-runtime-ktx`) подключить в Gradle плагина; `androidx.startup` подтянет инициализатор.
- **Tauri MainActivity** должна иметь `launchMode=singleTask` и `configChanges` (orientation|screenSize|keyboardHidden|uiMode), совместимые с текущим поведением; Tauri генерирует свой манифест — проверить, что системные события темы/поворота не пересоздают Activity неожиданно. `Intent` уведомлений/виджетов должен открывать Tauri MainActivity (или launch intent пакета), а не `com.wails.app.MainActivity`.
- **Спецразрешения.** `REQUEST_INSTALL_PACKAGES` и `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS` — особые доступы; на Android 11+ `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS` требует обоснования для Play, но для sideload-APK работает. `READ_CALL_LOG` — restricted permission для Play (не для прямой раздачи APK). `RECEIVE_BOOT_COMPLETED` — normal. `POST_NOTIFICATIONS` — runtime 33+.
- **`queries`** для камеры нужны только если сохраняете камеру Wails-функционал; для `ACTION_DIAL`, `ACTION_VIEW` (установщик) и `FileProvider` package visibility не мешает (явные/системные интенты), но проверьте на Android 11+.
- **Tauri capabilities** должны разрешить frontend-окну вызывать ваши команды; если оставляете `window.WaterNative`-подобный фасад, он будет работать только в Android WebView, а на Windows нужно сохранить ветку вызовов Rust-команд (в Go-версии на Windows `service.ts` падает в `Wails.*`). В Tauri оба клиента могут использовать один `invoke`-путь, а нативный Android-мост подключается только на Android.

## 4.9. Сборка Tauri 2 под Android (что повторить)

Ориентир по документации Tauri 2 (версии и точные пути зависят от установленного Tauri CLI; проверить после `android init`):

1. Требования: Rust targets `aarch64-linux-android`, `x86_64-linux-android` (при необходимости остальные), Android SDK/NDK, JDK, `cargo tauri`/`npm run tauri`.
2. Инициализация: `cargo tauri android init` (создаёт `src-tauri/gen/android` — Gradle-проект с `app` и подключаемыми Android-библиотеками плагинов). После этого при необходимости прописать `minSdk = 26`, `targetSdk = 36`, `compileSdk = 36`, `versionCode`/`versionName`, `abiFilters`/flavors, signingConfig и зависимости WorkManager.
3. Идентификатор приложения в `tauri.conf.json`: `"identifier": "ru.ordercontrol.waterdelivery"`, `"productName": "WaterDelivery"`, `"version": "0.2.82"` (или текущая следующая). Проверить, что итоговый `applicationId` — `ru.ordercontrol.waterdelivery`, а `versionName`/`versionCode` соответствуют APK.
4. Разработка/отладка: `cargo tauri android dev` (или `npm run tauri android dev`) на эмуляторе/устройстве.
5. Сборка APK: `cargo tauri android build --apk --target aarch64 --target x86_64` (в CLI Tauri 2 `--target` принимает `aarch64`, `armv7`, `i686`, `x86_64`; без `--target` собираются все четыре). Без `--split-per-abi` получается универсальный APK со всеми выбранными ABI. Для Google Play — `--aab` (AAB). Debug-вариант — `-d`/`--debug`.
6. Итоговый APK Tauri обычно лежит в `src-tauri/gen/android/app/build/outputs/apk/...` (например, `universal/release/app-universal-release.apk`; точный путь/имя смотреть в выводе Gradle). **Переименовать/скопировать** его в `WaterDelivery-<versionName>.apk` и загрузить в GitHub Release под этим именем.
7. Подпись: release-сборка Tauri должна использовать тот же keystore, что и установленный Go-APK; без настроенной подписи Tauri обычно собирает неподписанный/подписанный debug-ключом APK, который не установится поверх. Проверить `apksigner verify --print-certs`.
8. Проверить содержимое APK: `unzip -l WaterDelivery-<ver>.apk | grep -E 'lib/(arm64-v8a|x86_64)/lib.*\.so'` — должны быть Rust-библиотека приложения для обоих ABI; `aapt dump badging`/`apkanalyzer` — package/version/permissions; `aapt dump xmltree ... AndroidManifest.xml` — все receiver/service/provider и `exported`.
9. Для фонового JNI проверить `nm -D`/`llvm-nm -D` на `.so`: наличие `Java_..._NativeSync_sync`. Если Tauri-шаблон задаёт `strip = true`/LTO — убедиться, что символ не удалён; при необходимости добавить `#[used]`/ссылку из основного кода или изменить профиль.

## 4.10. Чек-лист приёмки после переноса

- [ ] `ru.ordercontrol.waterdelivery` устанавливается поверх Go-версии с той же подписью; данные (`client_state.db`, звонки) на месте.
- [ ] Входящий звонок в рабочие часы: `RINGING → OFFHOOK` создаёт строку в `call_records.db` (сразу), `IDLE` уточняет `duration_sec`/`call_log_id`; пропущенный вне 08:00–17:00/выходные не сохраняется; отклонённый/заблокированный не сохраняется; пропущенный в рабочие часы сохраняется `missed, processed=0, resolved_at=0`.
- [ ] Скрытый номер (`-1`, `private`, пустой) не ломает обработку; сохраняется с `phone=NULL` при наличии сессии.
- [ ] Исходящий перезвон ≥ 10 с переводит все более ранние pending-missed того же номера в `answered/processed=1/resolved_at`; исходящий < 10 с — нет.
- [ ] «Заказ принят» помечает выбранный и все более ранние pending-missed того же номера; `auto_call_done` не даёт создать дубль; черновик появляется в `callDrafts` и не уходит в облако до «Отправить».
- [ ] Повторный звонок с того же номера в тот же день не создаёт второй черновик при наличии неотправленного черновика или активного заказа; звонок с тем же номером в другой день/после удаления — creates.
- [ ] `call_records.db` читается Go/Rust из того же пути, куда пишет Kotlin (проверить `run-as ru.ordercontrol.waterdelivery ls -R`).
- [ ] WorkManager-периодическая задача существует (`adb shell dumpsys jobscheduler | grep waterdelivery` / WorkManager diagnostics), выполняется без Activity; `SyncWorker` возвращает success/retry по кодам JNI.
- [ ] При отсутствии токена/URL воркер не зацикливается (код 0 → success); при сетевой ошибке — retry/backoff.
- [ ] Уведомления: канал `water_orders_v2`, звук `water_notify.ogg`, запрос `POST_NOTIFICATIONS` на 13+, `posted=false` при отказе; уведомление курьеру при переходе заказа в `sent`; сводка админу/диспетчеру при новых заказах; клик открывает Tauri MainActivity.
- [ ] Оба виджета добавляются на домашний экран, показывают корректные значения/цвета/плюрализацию, обновляются после синка в фоне и из JS; клики открывают приложение.
- [ ] Обновление: `checkUpdate(false)` видит релиз `v0.2.82`, `force=true` переустанавливает ту же версию, скачивание переживает обрыв (3 попытки), `canInstall=false` ведёт в настройки, установка открывает системный диалог и обновляет приложение; FileProvider authority не конфликтует.
- [ ] Google-мост: после принятого `order`-op уходит `POST {tab, orders}` с датой `DD.MM.YY` и комментарием (Безнал/Терминал/тел); пустой `bridge_url` отключает; импортированные/удалённые/отменённые не уходят; звонки уходят `{action:"sync",operator,push}` только для shareable и с `accepted`.
- [ ] RouteSort на Android не вызывается/не падает (или реализован явно, если нужен).
- [ ] `call_records.db` обновляется после `BootReceiver`/`MY_PACKAGE_REPLACED` и после выдачи разрешений; `NativeLifecycle`-аналог в Tauri вызывается на старте/возврате/после permissions.

---

# Приложение: основные источники (относительно `C:\projects\waterdelivery-go`)

- `build/android/app/src/main/AndroidManifest.xml`
- `build/android/app/build.gradle`, `build/android/build.gradle`, `build/android/settings.gradle`, `build/android/gradle.properties`, `build/android/gradle/wrapper/gradle-wrapper.properties`, `build/android/app/proguard-rules.pro`
- `build/android/Taskfile.yml`, `build/config.yml`, `build/android/overlay.json`, `build/android/gen/main_android.gen.go`
- `build/android/app/src/main/java/ru/ordercontrol/waterdelivery/WaterNativeBridge.kt`
- `build/android/app/src/main/java/ru/ordercontrol/waterdelivery/native/*.kt`
- `build/android/app/src/main/java/ru/ordercontrol/waterdelivery/sync/SyncWorker.kt`
- `build/android/app/src/main/java/ru/ordercontrol/waterdelivery/update/UpdateManager.kt`
- `build/android/app/src/main/java/ru/ordercontrol/waterdelivery/widget/*.kt`
- `build/android/app/src/main/java/com/wails/app/MainActivity.java`, `WailsBridge.java`, `WailsForegroundService.java`
- `build/android/app/src/main/res/**`
- `frontend/src/native.ts`, `frontend/src/service.ts`, `frontend/src/MobileApp.vue`, `frontend/src/App.vue`, `frontend/src/main.ts`
- `android_sync.go`, `bridge_android.go`, `bridge.go`, `bridge_desktop.go`, `call_orders.go`, `calls.go`, `service.go`, `sync_journal.go`, `main.go`, `update.go`, `routesort_service.go`
- `docs/client.md`, `docs/development.md`, `docs/migration.md`
- `scripts/publish-release.ps1`
- Tauri 2 docs: Mobile Plugin Development (`https://tauri.app/develop/plugins/develop-mobile`), CLI (`https://tauri.app/reference/cli/`), Distribute/Building APK (`https://tauri.app/distribute/`); исходники `tauri-apps/tauri` `crates/tauri/src/path/android.rs`, `path/mod.rs`, `crates/tauri/mobile/android/.../PathPlugin.kt`.
