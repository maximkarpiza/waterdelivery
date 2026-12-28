# Правила для агентов в waterdelivery-rust (Rust + Tauri 2 + React)

Проект: сервис автоматизации доставки воды. Единая кодовая база для Windows и Android: Rust (Tauri 2) + React/TypeScript; облачная БД — Amvera Managed PostgreSQL, собственного API-сервера нет. Версия 1.0.0 — переписывание Go + Wails 3 v0.2.81.

## Документация (обязательно)

- Любое изменение поведения, API-вызовов БД, схемы, модулей, сборки или релизов фиксировать в `docs/` вместе с кодом.
- `docs/README.md` — оглавление; `docs/architecture.md` — архитектура и потоки данных; `docs/database.md` — БД и `api.*`; `docs/client.md` — клиент и Android-натив; `docs/development.md` — сборка; `docs/design.md` — дизайн; `docs/security.md`; `docs/plan.md`.
- `docs/research/` — спецификации исходного Go-проекта (не изменять, кроме исправления опечаток).

## Структура

- `src/` — React 19 + TypeScript + Vite (Windows и Android-интерфейс, `devMock.ts` только для браузера).
- `src-tauri/src/` — Rust-ядро (`client.rs`, `ops.rs`, `cloud.rs`, `store.rs`, `calls.rs`, `bridge.rs`, `native.rs`, `update.rs`, `autoroute.rs`, `routesort/`, `lib.rs`).
- `crates/routing/` — геокодер/OSRM/TSP/планировщик рейса.
- `src-tauri/gen/android/` — Android-проект Tauri + Kotlin-натив (`native/`, `sync/`, `update/`, `widget/`, `WaterNativePlugin.kt`, `MainActivity.kt`).
- `migrations/` — SQL-миграции облачной БД (0001–0014, совместимы с Go-версией).
- `scripts/` — `gen-db-url.ps1`, `sync-android.ps1`, `shot.mjs`.

## Сборка после изменений

- Frontend: `npm run build` (включает `tsc --noEmit`).
- Rust: `cargo check`.
- Windows: `npm run tauri build` → `target/release/bundle/nsis/WaterDelivery_<версия>_x64-setup.exe`.
- Android: `cargo tauri android build --debug --apk --target aarch64 --target x86_64` (окружение: `ANDROID_HOME=C:\Android\sdk`, `NDK_HOME=C:\Android\sdk\ndk\27.0.12077973`); APK кладётся в `bin/WaterDelivery-<версия>.apk`.
- После изменений обязательно собирать затронутую платформу.

## Тесты

- Постоянных (общих) тестов в репозитории нет: не добавлять `#[cfg(test)]`, `tests/`, `*.test.*`/`*.spec.*` в коммиты.
- Для проверки функциональности писать временные тесты/скрипты, запускать их и удалять после проверки — в git они не попадают.

## Публикация

- Push в `origin/main` и релиз на GitHub разрешено делать после каждой правки без отдельного подтверждения (явное разрешение пользователя для этого проекта).
- Релизы (Windows Setup + Android APK + `latest.json`) публиковать **и на GitHub, и в публичную папку Яндекс.Диска** `disk:/WaterDelivery` на равных (`scripts/publish-yandex.ps1`, вызывается из `scripts/publish-release.ps1`). Ключ и публичная ссылка — `~/.config/waterdelivery/yandex-disk.json` (в git не коммитить).

## Версия

- Формат `MAJOR.MINOR.PATCH`; каждое изменение увеличивает `PATCH` на 1; при 100 → `MINOR+1`, `PATCH=0`.
- Версия хранится в `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `docs/development.md`.

## Секреты

- `~/.config/waterdelivery/amvera-pg.json` — строка подключения `wd_client` и пароли. В git не коммитить; `src-tauri/src/db_url_local.rs` генерируется `scripts/gen-db-url.ps1` и в `.gitignore`.
- Роль `wd_client` не имеет доступа к таблицам, только `EXECUTE` на `api.*`.
- `applicationId` / идентификатор `ru.ordercontrol.waterdelivery` и схема `client_state.db` должны оставаться совместимыми с Go-версией (обновление поверх, сохранение данных).
