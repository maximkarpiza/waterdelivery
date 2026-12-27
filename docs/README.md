# Документация WaterDelivery / «Водовоз» (Rust + Tauri 2 + React)

| Документ                           | Содержание                                                                                                                       |
| ---------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| [architecture.md](architecture.md) | Архитектура Rust + Tauri 2, компоненты, потоки данных, синхронизация, роли, бизнес-правила, модули                               |
| [database.md](database.md)         | Облачная БД Amvera PostgreSQL (`api.*`, `sync.*`), локальная SQLite, миграции                                                    |
| [client.md](client.md)             | Клиент Windows/Android: команда `wd_api`, экраны, формы, Android-натив                                                           |
| [development.md](development.md)   | Тулчейн, сборка Windows и Android, тесты, релизы, типичные проблемы                                                              |
| [design.md](design.md)             | Дизайн-система «Водовоз»: токены, темы, экраны                                                                                   |
| [security.md](security.md)         | Доступы, токены, локальные данные, риски, 152-ФЗ                                                                                 |
| [plan.md](plan.md)                 | План и ход переписывания, осознанные отличия от Go v0.2.81                                                                       |
| [research/](research/)             | Отчёты-спецификации по исходному Go-проекту (`backend-sync`, `frontend-desktop`, `frontend-mobile`, `android-native`, `routing`) |
| [screenshots/](screenshots/)       | Скриншоты нового интерфейса (Windows светлая/тёмная, Android)                                                                    |

Скриншоты сделаны в dev-режиме на мок-данных (`scripts/shot.mjs`).
