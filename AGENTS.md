# Правила для агентов в waterdelivery (Go + Wails 3)

Проект: сервис автоматизации фирмы по доставке воды. Единая кодовая база на Go + Wails 3 для Windows и Android; облачная БД — Amvera Managed PostgreSQL, собственного API-сервера нет.

## Документация (обязательно)

- Любое изменение поведения, API-вызовов БД, схемы, модулей, сборки или релизов фиксировать в `docs/` вместе с кодом.
- `docs/README.md` — оглавление; `docs/architecture.md` — архитектура и потоки данных; `docs/database.md` — БД и функции `api.*`; `docs/client.md` — клиент Windows/Android; `docs/development.md` — сборка и запуск; `docs/migration.md` — история перехода; `docs/security.md` — безопасность; `docs/design.md` — дизайн.

## Структура

- `main.go` — запуск Wails 3 (окно Windows и Android-активность).
- `service.go` — сервис Wails: SQLite-кэш `client_state.db`, синхронизация с PostgreSQL через `pgx`, методы для фронтенда.
- `routing.go`, `geo.go` — планировщик маршрута, геокодер (Geoapify → Nominatim) и OSRM.
- `android_sync.go` — JNI-функция фоновой синхронизации для WorkManager.
- `frontend/` — Vue 3 + TypeScript + Vite + Tailwind CSS (десктоп и мобильный интерфейс).
- `build/` — Wails-конфигурация сборки, включая Android-проект Wails и Kotlin-натив (звонки, уведомления, виджеты, обновление APK).
- `migrations/` — SQL-миграции облачной БД (применены в Amvera).
- `scripts/gen-db-url.ps1` — генерация локального `db_url_local.go` со строкой подключения `wd_client` (файл в `.gitignore`).

## Сборка после изменений

- Go: `go build .` (Windows), `go test .`.
- Фронтенд: `cd frontend; npm run build`.
- Windows: `wails3 task windows:build` (или `wails3 build`), установщик — `wails3 task windows:package`.
- Android: см. `docs/development.md` (компиляция `libwails.so` под NDK и `gradlew assembleDebug`).
- После изменений обязательно собирать затронутую платформу.

## Версия

- Формат `MAJOR.MINOR.PATCH`; каждое изменение увеличивает `PATCH` на 1; при 100 → `MINOR+1`, `PATCH=0`.
- Версия хранится в `build/config.yml`, `build/android/app/build.gradle` и `docs/development.md`.

## Секреты

- `~/.config/waterdelivery/amvera-pg.json` — строка подключения `wd_client`, пароли, ключи. В git не коммитить; `db_url_local.go` в `.gitignore`.
- Роль `wd_client` не имеет доступа к таблицам, только `EXECUTE` на `api.*`.
