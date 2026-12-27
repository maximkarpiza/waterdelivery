# План переписывания на Rust + Tauri 2 (v1.0.0)

Исходная точка: `C:\projects\waterdelivery-go` — Go 1.27 + Wails 3 v0.2.81, Vue 3, Android-натив на Kotlin. Цель: с нуля собрать Windows + Android приложение на Rust + Tauri 2 с новым интерфейсом на React + TypeScript + Vite, сохранив функциональность и совместимость с облачной БД и существующими установками.

Согласованные решения (вопросы заказчику перед стартом, 27.12.2026):

| Вопрос             | Решение                                                                                   |
| ------------------ | ----------------------------------------------------------------------------------------- |
| Стартовая база     | с нуля (Go-проект — спецификация; отчёты в `docs/research/`)                              |
| Фронтенд           | React + TypeScript + Vite                                                                 |
| Редизайн           | новая система, светлая по умолчанию + тёмная, «Водовоз»                                   |
| Паритет            | полный с Go v0.2.81                                                                       |
| Облако             | можно работать с текущей БД (`amvera-pg.json`), миграции — при необходимости              |
| Версия и артефакты | v1.0.0; Android — только собрать APK; Windows — собрать и установить поверх старой версии |

## Этапы

1. **Исследование** — 5 параллельных отчётов по Go-проекту: `docs/research/backend-sync.md`, `frontend-desktop.md`, `frontend-mobile.md`, `android-native.md`, `routing.md`.
2. **Каркас** — `package.json`, Vite, Tauri 2 (`src-tauri/`), воркспейс Cargo (`crates/routing`, `src-tauri`), иконки, шрифты, миграции, генерация `db_url_local.rs`.
3. **Rust-ядро**:
   - `cloud.rs` — sqlx-вызовы `api.*`, выбор домена `.amvera.dev ↔ .amvera.tech`, пул, таймауты.
   - `store.rs` — SQLite-схема `client_state.db` (совместима с Go: `kv`, `outbox_ops`, `local_audit`, `auto_call_done`, `call_drafts`, `geocode_cache`, `synced_calls`, `calls_cache`).
   - `ops.rs` — операции журнала, LWW по `seq`, патчи, слияние адресов, история заказов (до 50), нормализация дат/рабочих дней.
   - `client.rs` — состояние, вход/выход, `sync_push`/`sync_pull`, суточный снимок (Windows admin/dispatcher), очередь, сотрудники через `api.auth_*`, аудит, история.
   - `calls.rs` — `call_records.db` (Kotlin пишет в `files/`, поддержаны также корень каталога данных и старые БД без `resolved_at`), авто-черновики из звонков, `api.sync_calls`/`api.calls_since`, Google-мост истории звонков, `calls_cache`.
   - `bridge.rs` — мост заказов в Google Таблицу (только Android).
   - `autoroute.rs` + `crates/routing` — авто-маршрут заказов (перенесённый и проверенный модуль: геокодер, OSRM, TSP, кластеризация, ETA).
   - `routesort/` — планировщик «Маршруты» (порт `internal/routesort`: парсер, геокодер Geoapify/Photon/Nominatim, OSRM, TSP, кластеризация, позиции, синонимы, настройки; 36 юнит-тестов).
   - `update.rs` — обновление Windows через GitHub Releases: проверка, скачивание с Range-докачкой, прогресс, тихая установка NSIS.
   - `native.rs` — Tauri-плагин `water-native` для Android-натива.
   - `lib.rs` — команда `wd_api(method, args)`, фоновая синхронизация раз в 30 с, JNI-функция для WorkManager.
4. **Фронтенд** (React 19 + TS):
   - Дизайн-система (`styles.css`, `extra.css`, `mobile.css`), темы, Manrope, lucide-иконки.
   - `store.tsx` — кэш `wd-state-cache-v1`, опрос метки `get_state_stamp` раз в 4 с, мутации с защитой от гонок, тема `wd-theme`, тосты и подтверждения.
   - Экраны Windows: вход, канбан (drag&drop, мультивыбор, панель выбранных, передача «→»/перетаскиванием, контекстное меню, районный выбор, лимит партий, авто-маршрут), адреса (дубли/слияние/районы), касса и зарплата, отчёты, маршруты (Leaflet-карта, уточнение адресов, применение), звонки, история, сотрудники, аудит, настройки + обновления.
   - Экраны Android: вход, вкладки «Звонки» (черновики), «Заказы» (ветки курьеров), «Доставки» (маршрутная лента), «Касса», «Помощник», «Ещё» (тема, обновление APK, администрирование, подключение), нижние шторы (карточка заказа, форма, журнал звонков, лимит, трата, сотрудник).
   - `devMock.ts` — мок для просмотра в браузере; `scripts/shot.mjs` — скриншоты.
5. **Android** — `tauri android init`, перенос Kotlin-натива (звонки `CallStore`/`PhoneStateReceiver`/`CallLogReader`/`CallSessionStore`, контакты, уведомления, виджеты, WorkManager→JNI→Rust, обновление APK через FileProvider, тема, dial), ресурсы, манифест, Gradle (WorkManager, minSdk 26), сборка универсального debug APK (arm64-v8a + x86_64) с тем же `applicationId` и debug-подписью (установка поверх Go-версии).
6. **Сборка и установка Windows** — NSIS-установщик, установка поверх старой версии с сохранением данных (`%APPDATA%\ru.ordercontrol.waterdelivery`).
7. **Документация** — `docs/architecture.md`, `database.md`, `client.md`, `development.md`, `design.md`, `security.md`, `plan.md`, `README.md`, `AGENTS.md`.

## Сделано

- [x] Спецификации (5 отчётов, `docs/research/`).
- [x] Каркас проекта, иконки из нового фирменного знака, шрифты Manrope.
- [x] Rust-ядро: облако, SQLite, журнал/LWW, звонки, мосты, обновление Windows, авто-маршрут, RouteSort (36 тестов).
- [x] React-интерфейс Windows и Android, дизайн-система, скриншоты.
- [x] Android-проект Tauri, Kotlin-натив, APK.
- [x] Windows-сборка и установка поверх старой версии.
- [x] Документация.

## Проверка (27.12.2026)

- **Rust**: `cargo test -p waterdelivery` — 39 тестов (36 RouteSort + 3 ops) пройдены; `cargo check` без ошибок.
- **Облако**: `cargo run -p waterdelivery --example cloud_smoke` — `api.health` ok; `.amvera.dev` из этой сети не резолвится, зеркало `.amvera.tech` подключилось; `api.auth_login` администратора, `api.sync_pull` и `api.auth_logout` отработали.
- **Frontend**: `tsc --noEmit` и `vite build` без ошибок; скриншоты всех экранов Windows и Android (dev-мок) в `docs/screenshots/` (`d-*`, `m-*`).
- **Windows**: NSIS-установщик 1.0.0 (5.79 МиБ) установлен поверх удалённой Go-версии 0.2.5; данные (`%APPDATA%\ru.ordercontrol.waterdelivery\client_state.db`, 34 МБ) сохранены. Запущенное установленное приложение подхватило сессию и показывает «На связи», синхронизация с облаком идёт. (Скриншоты реальных экранов в публичный репозиторий не выкладываются.)
- **Android**: debug APK 1.0.0 (arm64-v8a + x86_64, debug-подпись совпадает с Go-версией 0.2.81 по SHA-256, versionCode 1000000 > 83 → ставится обновлением поверх, данные и сессия сохраняются). На эмуляторе Android 15 (x86_64): установка `adb install -r` прошла, приложение вошло в реальное облако (пользователь «Администратор», «На связи», вкладки «Звонки / Заказы / Ещё»), проверены вход, переключение вкладок, сохранение сессии при переустановке.
- **APK для пользователя**: финальный облегчённый APK (73,5 МБ, `bin/WaterDelivery-1.0.0.apk`, SHA-256 `D7FCC475494671D3F46A37BF2F430FCEA27EA6DB60611EAE0BDE0D685CE5CAAE`) отправлен в «Избранное» Telegram Desktop.
- **GitHub**: Go-версия удалена из репозитория `maximkarpiza/waterdelivery` (ветка `main` заменена новой историей, старые теги и релизы удалены); опубликован релиз `v1.0.0` с `WaterDelivery-Setup-1.0.0.exe` и `WaterDelivery-1.0.0.apk` — через него работают автообновления Windows и Android.

## 1.0.1 (27.12.2026)

- В APK 1.0.0 попали шаблонные иконки Tauri (в `gen/android/.../res` не были скопированы фирменные иконки из Go-версии). В 1.0.1 возвращены фирменные иконки: adaptive `mipmap-anydpi-v26/ic_launcher*.xml` + `drawable/ic_launcher_bg.xml` (петрольный градиент) + `ic_launcher*.png` во всех плотностях; шаблонные `drawable/ic_launcher_background.xml` и `drawable-v24/ic_launcher_foreground.xml` удалены.
- `scripts/sync-android.ps1` теперь копирует иконки при синхронизации из Go-версии. `versionCode` 1000001, подпись прежняя (Android Debug).

## 1.0.2 (27.12.2026)

- Исправлено открытие настроек разрешения «Установка неизвестных приложений» при самообновлении Android: `ApkInstaller.openInstallPermission` теперь вызывается на UI-потоке из Activity и перебирает интенты (`ACTION_MANAGE_UNKNOWN_APP_SOURCES` с пакетом → без пакета → `ACTION_APPLICATION_DETAILS_SETTINGS` → `ACTION_SECURITY_SETTINGS` → `ACTION_SETTINGS`). Если настройки не открылись, запускается системный установщик (он сам показывает окно разрешения). Ошибка открытия настроек больше не проглатывается — показывается подсказка.
- Новая нативная команда `installDownloadedApk` для запасного запуска установщика. `scripts/sync-android.ps1` берёт `UpdateManager.kt` из Go-архива (правка продублирована там).

## 1.0.3 (27.12.2026)

- Поднята версия для проверки автообновления (без изменений кода): Windows и Android видят релиз `v1.0.3` и обновляются из приложения.

## Осознанные отличия от Go v0.2.81

- Визуальный язык полностью новый (см. `design.md`); название в интерфейсе — «Водовоз», процесс/установщик и `applicationId` — прежние (`WaterDelivery`, `ru.ordercontrol.waterdelivery`).
- «Заявки» и отдельный «админ-пароль» не выводятся в UI: в Go они уже были отключены (вход по логину/паролю, сотрудников создаёт администратор).
- Авто-маршрут (`route_plan`) доступен кнопкой в канбане (в Go UI он был мёртвым); планировщик «Маршруты» сохранён.
- Звонки: Rust читает `call_records.db` и из `files/` (куда пишет Kotlin), и из корня данных — в Go путь расходился, и черновики на Android могли не создаваться.
- Кнопка «→» на карточке канбана открывает меню передачи; также работают drag&drop и панель выбранных.
- Обновления Windows — собственный механизм (GitHub Releases, докачка), без tauri-plugin-updater.
- Лимит показа партий, «не клиент», «Нужен номер», автозаполнение адреса, рабочие дни/праздники, касса/отчёты — по правилам Go-версии.
