# Водовоз — WaterDelivery (Rust + Tauri 2 + React)

Единое настольное (Windows) и мобильное (Android) приложение для автоматизации доставки воды: заказы и канбан, адреса и районы, касса/зарплата/отчёты, планировщик рейсов, звонки и черновики заказов, сотрудники и доступы. Клиенты работают с облачной PostgreSQL (Amvera, `api.*`) через журнал операций с локальной SQLite-копией и очередью мутаций — приложение продолжает работать без сети.

Версия 1.0.36. Переписывание Go + Wails 3 v0.2.81 на Rust + Tauri 2 с новым интерфейсом (React + TypeScript + Vite). Функциональная спецификация — в `docs/research/` (отчёты по исходному Go-проекту).

## Структура

```
src/                    React-интерфейс (десктоп + Android, светлая/тёмная тема)
  desktop/              экраны Windows: канбан, адреса, касса, отчёты, маршруты, звонки, сотрудники, настройки
  mobile/               Android-интерфейс (вкладки по ролям, шторы, маршрутная лента)
  api.ts, store.tsx     обёртка Tauri-команды wd_api, состояние, опрос метки, кэш, тема
  devMock.ts            мок бэкенда только для просмотра в обычном браузере (без Tauri)
src-tauri/              Rust-ядро и Tauri-оболочка
  src/client.rs         синхронизация журнала, очередь outbox, вход, сотрудники, снапшоты
  src/ops.rs            применение операций (LWW), патчи, слияние адресов, история заказов
  src/calls.rs          черновики звонков, call_records.db, общая история звонков, Google-мост истории
  src/bridge.rs         мост заказов в Google Таблицу (Android)
  src/routesort/        планировщик «Маршруты» (порт internal/routesort)
  src/autoroute.rs      авто-маршрут заказов (routing.go/geo.go через crate wd-routing)
  src/update.rs         обновление Windows (GitHub Releases, докачка, установка)
  src/native.rs         Tauri-плагин water-native (Android-натив)
  gen/android/          Android-проект Tauri + Kotlin-натив (звонки, виджеты, WorkManager, APK-обновление)
crates/routing/         геокодер (Geoapify → Nominatim), OSRM, TSP, планировщик рейса
migrations/             SQL-миграции облачной БД (0001–0014, совместимы с Go-версией)
docs/                   документация (архитектура, клиент, БД, разработка, дизайн, безопасность, план)
scripts/                генерация строки БД, скриншоты, сборка/публикация
```

## Быстрый старт

```powershell
# 1. Строка подключения wd_client (из ~/.config/waterdelivery/amvera-pg.json) в src-tauri/src/db_url_local.rs
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\gen-db-url.ps1

# 2. Зависимости фронтенда
npm install

# 3. Разработка: Tauri-окно (Windows) или браузер (dev-мок)
npm run tauri dev
npm run dev

# 4. Сборка Windows (NSIS-установщик)
npm run tauri build

# 5. Android APK (debug, arm64-v8a + x86_64), см. docs/development.md
npm run tauri android build -- --debug --apk --target aarch64 --target x86_64
```

Секреты (`~/.config/waterdelivery/amvera-pg.json`, `src-tauri/src/db_url_local.rs`) в git не коммитятся.

## Репозиторий и обновления

- GitHub: <https://github.com/maximkarpiza/waterdelivery> (ветка `main`, релизы `v<версия>`).
- Зеркало релизов: публичная папка Яндекс.Диска <https://yadi.sk/d/s8ZG5O-2b3ELjQ> (`latest.json`, установщик `WaterDelivery-Setup-<версия>.exe`, APK `WaterDelivery-<версия>.apk`).
- Автообновления Windows (`src-tauri/src/update.rs`) и Android (`UpdateManager.kt`) сначала проверяют Яндекс.Диск (`latest.json`), при недоступности — GitHub Releases; файлы скачиваются с того же источника.
- Публикация релиза: `pwsh -File scripts\publish-release.ps1 -Version 1.0.1` (после `npm run tauri build` и сборки APK, артефакты кладутся в `bin/`).
- Первый релиз — `v1.0.0`; история Go/Wails-версии в репозиторий не входит (архив сохранён локально в `~/.config/waterdelivery/archive/`).

## Документация

Начните с [docs/README.md](docs/README.md):

- [architecture.md](docs/architecture.md) — архитектура, потоки данных, синхронизация, роли, правила.
- [database.md](docs/database.md) — облачная БД, функции `api.*`, локальная SQLite, миграции.
- [client.md](docs/client.md) — Windows/Android: экраны, формы, команды `wd_api`, Android-натив.
- [development.md](docs/development.md) — тулчейн, сборка Windows и Android, проверка, релизы.
- [design.md](docs/design.md) — дизайн-система «Водовоз».
- [security.md](docs/security.md) — доступы, токены, риски, 152-ФЗ.
- [plan.md](docs/plan.md) — план и ход переписывания, паритет с Go v0.2.81.
