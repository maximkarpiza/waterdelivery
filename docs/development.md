# Разработка и сборка

## Тулчейн (проверено на этой машине)

| Инструмент        | Версия / путь                                                                                                                       |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| Rust              | 1.98.0 (`x86_64-pc-windows-msvc`, `aarch64-linux-android`, `x86_64-linux-android`, `armv7-linux-androideabi`, `i686-linux-android`) |
| Tauri CLI         | 2.11.4 (`cargo tauri`), tauri crate 2.13.1                                                                                          |
| Node / npm        | 24.19 / npm 11                                                                                                                      |
| JDK               | 21 (`C:\Program Files\Microsoft\jdk-21.0.342.101-hotspot`)                                                                          |
| Android SDK / NDK | `C:\Android\sdk`, NDK `27.0.12077973`, платформы 36                                                                                 |
| WebView2          | установлен (Windows)                                                                                                                |
| NSIS              | кэш Tauri (`%LOCALAPPDATA%\tauri\NSIS`)                                                                                             |

Переменные окружения для Android: `ANDROID_HOME=C:\Android\sdk`, `NDK_HOME=C:\Android\sdk\ndk\27.0.12077973` (Tauri также находит NDK сам), `JAVA_HOME` — JDK 21.

## Секреты и строка подключения

```powershell
# создаёт src-tauri/src/db_url_local.rs из ~/.config/waterdelivery/amvera-pg.json
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\gen-db-url.ps1
```

`src-tauri/src/db_url_local.rs` включён в `.gitignore`. Строка имеет вид `postgresql://wd_client:<пароль>@<host>:5432/waterdelivery?sslmode=prefer`; при старте проверяются оба домена Amvera (`.amvera.dev` и `.amvera.tech`). Для отладки можно переопределить `WD_DB_URL` или ввести строку в «Настройки → Сервер».

## Фронтенд

```powershell
npm install
npm run dev          # Vite на http://127.0.0.1:1420 (без Tauri работает devMock)
npm run build        # tsc --noEmit + vite build → dist/
```

- В браузере (без Tauri) `src/api.ts` переключается на `src/devMock.ts` — вымышленные данные для визуальной проверки; в собранном приложении используется только Rust-бэкенд.
- Скриншоты для проверки: `node scripts/shot.mjs` (нужен запущенный `npm run dev` и глобальный playwright; сохраняет в `docs/screenshots/`).
- Vite не следит за `target/`, `crates/`, `src-tauri/`, `docs/`.

## Windows

```powershell
# отладочный запуск окна
npm run tauri dev

# релизная сборка (frontend + Rust release + NSIS-установщик)
npm run tauri build
# результат: target/release/WaterDelivery.exe и
#           target/release/bundle/nsis/WaterDelivery_1.0.34_x64-setup.exe
```

Установщик NSIS ставится для текущего пользователя; данные приложения лежат в `%APPDATA%\ru.ordercontrol.waterdelivery` и переживают переустановку/обновление. Тихая установка: `WaterDelivery_1.0.34_x64-setup.exe /S`.

Проверки Rust:

```powershell
cargo check                     # постоянных тестов нет: временные писать и удалять после проверки
cargo check
```

## Android

Первичная инициализация (уже выполнена, `src-tauri/gen/android` в репозитории):

```powershell
cargo tauri android init --ci
pwsh -NoProfile -ExecutionPolicy Bypass -File scripts\sync-android.ps1   # Kotlin-натив и ресурсы из Go-версии
```

После `sync-android.ps1` в проекте уже лежат: `MainActivity.kt` (TauriActivity + NativeLifecycle), `WaterNativePlugin.kt`, каталоги `native/`, `sync/`, `update/`, `widget/`, ресурсы виджетов/уведомлений и фирменные иконки приложения из Go-версии (`mipmap-*/ic_launcher*.png`, адаптивная `mipmap-anydpi-v26/ic_launcher*.xml`, градиентный фон `drawable/ic_launcher_bg.xml`; шаблонные иконки Tauri удаляются); манифест и `app/build.gradle.kts` (minSdk 26, WorkManager, core-ktx) настроены. Если `gen/android` пересоздаётся, повторите `sync-android.ps1` и заново примените правки манифеста/Gradle/MainActivity (см. `docs/client.md`).

Сборка универсального debug APK (arm64-v8a + x86_64, подпись debug-ключом — совместима с установленной Go-версией и её обновлениями):

```powershell
$env:ANDROID_HOME = "C:\Android\sdk"
$env:NDK_HOME = "C:\Android\sdk\ndk\27.0.12077973"
cargo tauri android build --debug --apk --target aarch64 --target x86_64
# APK: src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk (~74-77 МБ)
# в проекте: bin/WaterDelivery-1.0.34.apk
```

Профили Cargo задаются только в корневом `Cargo.toml` воркспейса (`[profile.dev] strip = "debuginfo"`, `[profile.release] opt-level = "s", strip = true`) — иначе `.so` содержат отладочные символы (~224 МБ каждая) и APK раздувается до ~700 МБ. Если APK после переупаковки остался аномально большим, удалите `src-tauri/gen/android/app/build/outputs/apk` и `.../intermediates/apk` и пересоберите (Gradle иногда оставляет «хвост» старого файла).

Установка на устройство/эмулятор:

```powershell
adb install -r bin\WaterDelivery-1.0.34.apk
adb shell am start -n ru.ordercontrol.waterdelivery/.MainActivity
adb logcat -s RustStdoutStderr:V Tauri:V AndroidRuntime:E
```

Отладка WebView: `chrome://inspect` (WebView отлаживаемый в debug-сборке). Проверка `.so` и JNI-символа:

```powershell
unzip -l bin\WaterDelivery-1.0.34.apk | Select-String "libwaterdelivery_lib.so"
```

Требования к нативу:

- `libwaterdelivery_lib.so` должна содержать `Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync` (WorkManager → Rust без Activity);
- `client_state.db` — в `/data/user/0/ru.ordercontrol.waterdelivery/` (Tauri `app_data_dir` = `activity.dataDir`), `call_records.db` — в `files/` (читается Rust из `files/`, поддерживается и корень);
- при обновлении с Go-версии данные и сессия сохраняются (та же схема `client_state.db`, тот же `applicationId` и debug-подпись). Проверено: подпись Go `WaterDelivery-0.2.81.apk` и нового APK совпадает (`CN=Android Debug`, SHA-256 `00a379657e2829bcb51b9f026327694fc15464e535cb16bb536fbcd7ed8d4fc0`), `versionCode` 1000000 > 83 — Android ставит новый APK как обновление, а не как новое приложение.
- Проверено на эмуляторе (Android 15, x86_64): установка `adb install -r` поверх, сохранение сессии и входа в облако (`api.sync_pull`), реальные вкладки «Звонки / Заказы / Ещё», системные разрешения выданы; `scripts/android-cdp.mjs` — вход и снимки через CDP.

## Git и релизы (GitHub)

- Репозиторий: <https://github.com/maximkarpiza/waterdelivery>, ветка `main`; тег релиза `v<версия>`. В v1.0.0 ветка `main` переписана «с чистого листа» (orphan-история): Go/Wails-версия и её теги/релизы из GitHub удалены, локальный архив — в `~/.config/waterdelivery/archive/`.
- Первый коммит и публикация:
  ```powershell
  git init -b main; git add -A; git commit -m "..."; git remote add origin https://github.com/maximkarpiza/waterdelivery.git
  git push -u origin main --force
  ```
- Выпуск обновления (после изменения кода поднять версию в `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, затем `npm run tauri build` и сборка APK):
  ```powershell
  pwsh -File scripts\publish-release.ps1 -Version 1.0.34
  ```
  Скрипт создаёт GitHub Release `v<версия>` с ассетами `bin\WaterDelivery-Setup-<версия>.exe` и `bin\WaterDelivery-<версия>.apk`, затем вызывает `scripts\publish-yandex.ps1`.
- **Зеркало Яндекс.Диска (равноправно с GitHub)**: `scripts\publish-yandex.ps1` загружает оба файла и `latest.json` в публичную папку `disk:/WaterDelivery` (`https://yadi.sk/d/s8ZG5O-2b3ELjQ`); токен и настройки — `~/.config/waterdelivery/yandex-disk.json` (в git не коммитить). Приложение сначала проверяет `latest.json` на Яндекс.Диске (через публичный API `cloud-api.yandex.net/v1/disk/public/resources/download`), при недоступности — GitHub Releases.
- Windows: `WaterDelivery-Setup-<версия>.exe` — его ищет `src-tauri/src/update.rs` (и fallback по `*.exe` с `waterdelivery`/`setup`); скачивание с Range-докачкой в `%TEMP%\WaterDelivery-Setup-<версия>.exe`, установка `/S`; ссылка `yandex://<файл>` превращается в свежую ссылку через публичный API Яндекса.
- Android: `WaterDelivery-<версия>.apk` — его ищет `UpdateManager.kt` (сначала Яндекс.Диск, затем `releases/latest`; сравнение `versionName`/`versionCode`); `apkUrl` вида `yandex://<файл>` разрешается в свежую ссылку перед каждой попыткой скачивания.
- Версия хранится в `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`.
- Не коммитить: `src-tauri/src/db_url_local.rs`, `bin/`, `dist/`, `target/`, `node_modules/`, `src-tauri/gen/android/app/src/main/jniLibs/` и сборочные каталоги Android; исходники `src-tauri/gen/android/` (Kotlin, манифест, ресурсы, Gradle) — коммитятся.

## Типичные проблемы

| Симптом                              | Причина / решение                                                                                                                                                                                                          |
| ------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Vite EBUSY ... target/...`          | Vite пытался следить за `target/`; в `vite.config.ts` добавлены `ignored` для `target`, `crates`, `src-tauri`, `docs`. Не копируйте файлы в `public/` при запущенном dev-сервере.                                          |
| `нет доступа` / пустое подключение   | Не сгенерирован `db_url_local.rs` или не задан `WD_DB_URL`.                                                                                                                                                                |
| Android: `state not managed`         | Не используется — клиент инициализируется лениво через `ensure_client`, натив в фоне открывает `client_state.db` самостоятельно (как Go).                                                                                  |
| Android: звонки не создают черновики | Проверьте разрешения (`READ_PHONE_STATE`, `READ_CALL_LOG`, `READ_CONTACTS`, `POST_NOTIFICATIONS`), что роль — диспетчер/админ, и наличие `files/call_records.db` (`adb shell run-as ru.ordercontrol.waterdelivery ls -R`). |
| APK не ставится поверх старого       | Подпись должна совпадать (сборка debug тем же `~/.android/debug.keystore`); `applicationId` менять нельзя.                                                                                                                 |
| Windows-установщик не скачивается    | Проверьте `latest.json` в публичной папке Яндекс.Диска (`disk:/WaterDelivery`) и/или релиз GitHub с asset `WaterDelivery-Setup-<версия>.exe`; при недоступности одного источника обновление берётся из другого.            |
