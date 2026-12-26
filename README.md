# WaterDelivery (Go + Wails 3 + Amvera PostgreSQL)

Единое настольное и мобильное приложение для автоматизации доставки воды: Windows и Android из одной кодовой базы Go + Wails 3. Клиенты работают напрямую с облачной PostgreSQL (Amvera, `msk1`) через функции `api.*`, с локальной офлайн-копией и очередью мутаций в SQLite.

## Структура

```
main.go            запуск Wails 3 (Windows / Android)
service.go         сервис синхронизации: client_state.db, pgx, методы для UI
routing.go, geo.go планировщик маршрутов, геокод (Geoapify/Nominatim), OSRM, TSP
android_sync.go    JNI-синхронизация для фонового WorkManager (Android)
frontend/          Vue 3 + TypeScript + Vite + Tailwind CSS
build/             конфиги Wails, Windows NSIS, Android Gradle + Kotlin-натив
migrations/        SQL-миграции и функции api.* для PostgreSQL
docs/              документация
scripts/           вспомогательные скрипты (генерация строки БД)
```

## Документация

Начните с [docs/README.md](docs/README.md): архитектура, база данных, клиент Windows/Android, разработка, безопасность, миграция.

## Быстрый старт

```powershell
# строка подключения облачной БД (wd_client) в локальный db_url_local.go
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\gen-db-url.ps1

# фронтенд
cd frontend
npm install
npm run build
cd ..

# Windows-сборка
wails3 task windows:build

# Android (эмулятор x86_64) — подробнее в docs/development.md
```

Секреты (`~/.config/waterdelivery/amvera-pg.json`) не коммитятся.
