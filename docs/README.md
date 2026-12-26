# Документация WaterDelivery (Go + Wails 3)

| Документ                                             | Содержание                                                                                       |
| ---------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| [architecture.md](architecture.md)                   | Архитектура Go + Wails 3, компоненты, потоки данных, синхронизация, роли, бизнес-правила.        |
| [database.md](database.md)                           | Облачная БД Amvera PostgreSQL: схема, функции `api.*`, права, миграции, бэкапы, подключение.     |
| [client.md](client.md)                               | Клиент Windows/Android: Wails-сервис, локальный SQLite `client_state.db`, экраны, Android-натив. |
| [development.md](development.md)                     | Тулчейн, окружение, сборка Windows/Android, тесты, релизы.                                       |
| [security.md](security.md)                           | Защита БД и клиентов, роли, риски прямого доступа, 152-ФЗ.                                       |
| [migration.md](migration.md)                         | История перехода (SQLite → PostgreSQL, Rust/Tauri → Go/Wails).                                   |
| [idea.md](idea.md), [tech-task.md](tech-task.md)     | Исходные требования и идеи заказчика.                                                            |
| [design.md](design.md), [mockups.html](mockups.html) | Дизайн-система и интерактивные макеты.                                                           |
