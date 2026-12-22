# WaterDelivery (Rust + Tauri + Amvera PostgreSQL)

Новая кодовая база сервиса автоматизации фирмы по доставке воды: единое приложение на Rust + Tauri 2 для Windows и Android, облачная БД Amvera Managed PostgreSQL без собственного API-сервера, офлайн-копия базы на клиенте.

Старая кодовая база (Go + Wails 3 + Kotlin/Compose) заменяется; локальный архив: `~/.config/waterdelivery/archive/waterdelivery-go-2026-12-22.bundle` и `.zip`.

## Структура

```
crates/
  model/     serde-модели: пользователи, заказы, адреса, справочники, снимок
  domain/    бизнес-правила: цены, тарифы, залог, касса, зарплата, рабочие дни
  sync/      слияние снимка, last-write-wins, локальное применение мутаций
  db/        вызовы api.* PostgreSQL (sqlx), миграции
  admin/     CLI wd-admin: миграции, роли, пароль админа, импорт SQLite → PostgreSQL
migrations/  SQL-схема PostgreSQL и функции api.* (PL/pgSQL)
apps/client/ Tauri 2-приложение (Vue 3 + TypeScript, адаптация фронтенда десктопа)
docs/        документация проекта
```

## Документация

Оглавление — [docs/README.md](docs/README.md). Кратко: [архитектура](docs/architecture.md), [БД и RPC](docs/database.md), [клиент](docs/client.md), [разработка](docs/development.md), [безопасность](docs/security.md), [ход миграции](docs/migration.md).

## Быстрый старт

Требуются Rust (stable, MSVC), Node.js 20+, PostgreSQL-клиент (`psql`, `pg_dump`) для бэкапов, переменные окружения с доступом к БД Amvera (см. [docs/development.md](docs/development.md)). Секреты не хранятся в репозитории.

```powershell
cargo test --workspace              # unit-тесты ядра
cargo run -p wd-admin -- migrate    # применить миграции (DATABASE_URL — роль postgres)
cargo build -p waterdelivery-client # Windows-приложение
```

Подробности запуска и сборки — [docs/development.md](docs/development.md).
