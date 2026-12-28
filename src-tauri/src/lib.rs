mod autoroute;
mod bridge;
mod calls;
mod client;
mod cloud;
mod crypto;
mod native;
mod ops;
mod routesort;
mod store;
#[cfg(not(target_os = "android"))]
mod update;
mod util;

use client::Client;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tokio::sync::Mutex;

type Shared = Arc<Mutex<Client>>;
static CLIENT: OnceLock<Shared> = OnceLock::new();
static CLIENT_INIT: std::sync::Mutex<()> = std::sync::Mutex::new(());
static SYNC_GATE: OnceLock<Mutex<()>> = OnceLock::new();
static SYNC_NOTIFY: OnceLock<tokio::sync::Notify> = OnceLock::new();

fn sync_gate() -> &'static Mutex<()> {
    SYNC_GATE.get_or_init(|| Mutex::new(()))
}

fn sync_notify() -> &'static tokio::sync::Notify {
    SYNC_NOTIFY.get_or_init(tokio::sync::Notify::new)
}

/// Разбудить фоновую синхронизацию (не блокирует UI).
pub fn wake_sync() {
    sync_notify().notify_one();
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn resolve_data_dir(app: &AppHandle) -> PathBuf {
    if let Ok(d) = std::env::var("WD_DATA_DIR") {
        if !d.trim().is_empty() {
            return PathBuf::from(d);
        }
    }
    #[cfg(target_os = "android")]
    {
        let _ = app;
        PathBuf::from("/data/user/0/ru.ordercontrol.waterdelivery")
    }
    #[cfg(not(target_os = "android"))]
    {
        app.path()
            .app_data_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
    }
}

pub fn ensure_client(app: &AppHandle) -> Result<Shared, String> {
    if let Some(shared) = CLIENT.get() {
        return Ok(shared.clone());
    }
    let _guard = CLIENT_INIT.lock().map_err(|_| "не удалось инициализировать состояние".to_string())?;
    if let Some(shared) = CLIENT.get() {
        return Ok(shared.clone());
    }
    let dir = resolve_data_dir(app);
    let client = Client::new(&dir, Some(app.clone()))?;
    let shared: Shared = Arc::new(Mutex::new(client));
    let _ = CLIENT.set(shared.clone());
    Ok(shared)
}

fn arg(args: &[Value], i: usize) -> Value {
    args.get(i).cloned().unwrap_or(Value::Null)
}

fn arg_str(args: &[Value], i: usize) -> String {
    match args.get(i) {
        Some(Value::String(s)) => s.clone(),
        Some(v) => util::text_of(v),
        None => String::new(),
    }
}

fn rs_error() -> Value {
    json!({"ok": false, "error": "модуль сортировки маршрутов недоступен"})
}

async fn dispatch(app: &AppHandle, method: &str, args: Vec<Value>) -> Result<Value, String> {
    let shared = ensure_client(app)?;
    let mut c = shared.lock().await;
    c.refresh_from_db();
    let result = match method {
        "get_state" => c.state(),
        "get_state_stamp" => c.state_stamp(),
        "set_server" => {
            c.cfg.db_url = arg_str(&args, 0).trim().trim_end_matches('/').to_string();
            c.reset_pool();
            c.save_config();
            c.state()
        }
        "wake_sync" => {
            if !c.cfg.token.is_empty() {
                wake_sync();
            }
            json!({"ok": true})
        }
        "login" => {
            let _g = sync_gate().lock().await;
            c.login(&arg_str(&args, 0), &arg_str(&args, 1)).await
        }
        "logout" => {
            let _g = sync_gate().lock().await;
            c.logout().await
        }
        "sync" => {
            if !c.cfg.token.is_empty() {
                wake_sync();
            }
            c.state()
        }
        "mutate" => {
            let entity = arg_str(&args, 0);
            let data = arg(&args, 1);
            if entity == "user" || entity == "user_create" {
                let _g = sync_gate().lock().await;
                c.mutate_user(&entity, &data).await;
            } else {
                match c.enqueue_mutation(&entity, &data) {
                    Ok(()) => wake_sync(),
                    Err(e) => c.last_err = e,
                }
            }
            c.state()
        }
        "mutate_batch" => {
            let list = arg(&args, 0);
            let items = list.as_array().cloned().unwrap_or_default();
            let has_user = items.iter().any(|it| {
                let e = util::field_text(it, "entity");
                e == "user" || e == "user_create"
            });
            let gate = if has_user {
                Some(sync_gate().lock().await)
            } else {
                None
            };
            let mut batch: Vec<(String, Value)> = Vec::new();
            let mut batch_err: Option<String> = None;
            for item in items {
                let entity = util::field_text(&item, "entity");
                let data = item.get("data").cloned().unwrap_or(Value::Null);
                if entity.is_empty() || data.is_null() || !data.is_object() {
                    continue;
                }
                if entity == "user" || entity == "user_create" {
                    if !batch.is_empty() {
                        if let Err(e) = c.enqueue_mutations_batch(&batch) {
                            batch_err = Some(e);
                            batch.clear();
                            break;
                        }
                        batch.clear();
                    }
                    c.mutate_user(&entity, &data).await;
                    continue;
                }
                batch.push((entity, data));
            }
            if batch_err.is_none() && !batch.is_empty() {
                if let Err(e) = c.enqueue_mutations_batch(&batch) {
                    batch_err = Some(e);
                }
            }
            drop(gate);
            if let Some(e) = batch_err {
                c.last_err = e;
                return Ok(c.state());
            }
            wake_sync();
            c.state()
        }
        "history" => c.history(),
        "refresh_history" => c.refresh_history_local(),
        "audit_log" => c.audit_log(),
        "refresh_calls" => {
            let _g = sync_gate().lock().await;
            if !c.cfg.token.is_empty() {
                c.sync_shared_calls(true).await;
            }
            c.state()
        }
        "send_call_draft" => {
            let _g = sync_gate().lock().await;
            let id = arg_str(&args, 0);
            let res = c.send_call_draft(&id).await;
            drop(_g);
            wake_sync();
            res
        }
        "send_all_call_drafts" => {
            let _g = sync_gate().lock().await;
            let res = c.send_all_call_drafts().await;
            drop(_g);
            wake_sync();
            res
        }
        "update_call_draft" => {
            let data = arg(&args, 0);
            c.update_call_draft(&data)
        }
        "copy_call_draft" => {
            let id = arg_str(&args, 0);
            c.copy_call_draft(&id)
        }
        "delete_call_draft" => {
            let id = arg_str(&args, 0);
            c.delete_call_draft(&id)
        }
        "route_plan" => {
            let body = match args.first() {
                Some(Value::String(s)) => s.clone(),
                Some(v) => v.to_string(),
                None => String::new(),
            };
            let snapshot = c.snapshot.clone();
            let db_path = c.db_path.clone();
            drop(c);
            autoroute::route_plan(snapshot, &db_path, &body).await
        }
        "rs_preview" => match &c.routesort {
            Some(rs) => rs.preview(&arg_str(&args, 0)),
            None => rs_error(),
        },
        "rs_list_synonyms" => match &c.routesort {
            Some(rs) => match rs.list_synonyms() {
                Ok(v) => Value::Array(v),
                Err(e) => json!({"ok": false, "error": e}),
            },
            None => rs_error(),
        },
        "rs_save_synonym" => match &c.routesort {
            Some(rs) => match rs.save_synonym(&arg_str(&args, 0), &arg_str(&args, 1)) {
                Ok(()) => json!({"ok": true}),
                Err(e) => json!({"ok": false, "error": e}),
            },
            None => rs_error(),
        },
        "rs_update_synonym" => match &c.routesort {
            Some(rs) => match rs.update_synonym(&arg_str(&args, 0), &arg_str(&args, 1)) {
                Ok(()) => json!({"ok": true}),
                Err(e) => json!({"ok": false, "error": e}),
            },
            None => rs_error(),
        },
        "rs_delete_synonym" => match &c.routesort {
            Some(rs) => match rs.delete_synonym(&arg_str(&args, 0)) {
                Ok(()) => json!({"ok": true}),
                Err(e) => json!({"ok": false, "error": e}),
            },
            None => rs_error(),
        },
        "rs_suggest" => match &c.routesort {
            Some(rs) => match rs.suggest(&arg_str(&args, 0), &arg_str(&args, 1)).await {
                Ok(v) => Value::Array(v),
                Err(e) => json!({"ok": false, "error": e}),
            },
            None => rs_error(),
        },
        "rs_suggest_fast" => match &c.routesort {
            Some(rs) => match rs.suggest_fast(&arg_str(&args, 0), &arg_str(&args, 1)).await {
                Ok(v) => Value::Array(v),
                Err(e) => json!({"ok": false, "error": e}),
            },
            None => rs_error(),
        },
        "rs_sort" => match &c.routesort {
            Some(rs) => rs.sort(arg(&args, 0)).await,
            None => rs_error(),
        },
        "rs_plan_run" => match &c.routesort {
            Some(rs) => rs.plan_run(arg(&args, 0)).await,
            None => rs_error(),
        },
        "rs_reorder_run" => match &c.routesort {
            Some(rs) => rs.reorder_run(arg(&args, 0)).await,
            None => rs_error(),
        },
        "rs_get_settings" => match &c.routesort {
            Some(rs) => rs.get_settings(),
            None => json!({}),
        },
        "rs_save_settings" => match &c.routesort {
            Some(rs) => match rs.save_settings(arg(&args, 0)) {
                Ok(()) => json!({"ok": true}),
                Err(e) => json!({"ok": false, "error": e}),
            },
            None => rs_error(),
        },
        "refresh_calls_native" => c.state(),
        "ack_call" => {
            let _g = sync_gate().lock().await;
            let id = arg_str(&args, 0);
            let action = arg_str(&args, 1);
            c.ack_shared_call(&id, &action).await
        }
        "get_user_passwords" => c.get_user_passwords().await,
        "check_update" => {
            #[cfg(not(target_os = "android"))]
            {
                update::check_update().await
            }
            #[cfg(target_os = "android")]
            {
                native::call_android(app, "checkUpdate", json!({})).await?
            }
        }
        "start_update_download" => {
            #[cfg(not(target_os = "android"))]
            {
                update::start_update_download(&arg(&args, 0))
            }
            #[cfg(target_os = "android")]
            {
                let info = arg(&args, 0);
                native::call_android(app, "downloadAndInstallUpdate", info).await?
            }
        }
        "update_progress" => {
            #[cfg(not(target_os = "android"))]
            {
                update::update_progress()
            }
            #[cfg(target_os = "android")]
            {
                json!({"ok": true, "status": "idle", "percent": 0, "ready": false})
            }
        }
        "install_downloaded_update" => {
            #[cfg(not(target_os = "android"))]
            {
                update::install_downloaded_update(app)
            }
            #[cfg(target_os = "android")]
            {
                json!({"ok": false, "error": "Доступно только в Windows"})
            }
        }
        "native" => {
            let command = arg_str(&args, 0);
            let payload = arg(&args, 1);
            drop(c);
            native::call_android(app, &command, payload).await?
        }
        "app_info" => {
            json!({
                "version": env!("CARGO_PKG_VERSION"),
                "platform": if cfg!(target_os = "android") { "android" } else { "windows" },
                "dataDir": c.data_dir.to_string_lossy(),
            })
        }
        other => json!({"ok": false, "error": format!("неизвестный метод: {}", other)}),
    };
    Ok(result)
}

#[tauri::command]
async fn wd_api(app: AppHandle, method: String, args: Vec<Value>) -> Result<Value, String> {
    dispatch(&app, &method, args).await
}

/// Фоновая синхронизация из WorkManager через JNI (без запуска приложения).
/// Возвращает: 1 — синхронизировано, 0 — нет доступа/нечего, -1 — ошибка.
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "system" fn Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    data_dir: jni::objects::JString,
) -> jni::sys::jint {
    let dir: String = match env.get_string(&data_dir) {
        Ok(s) => s.into(),
        Err(_) => return -1,
    };
    let path = PathBuf::from(dir);
    let mut client = match Client::new(&path, None) {
        Ok(c) => c,
        Err(_) => return -1,
    };
    if client.cfg.token.is_empty() || client.resolved_url().is_empty() {
        return 0;
    }
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(_) => return -1,
    };
    if !runtime.block_on(client.sync_journal()) {
        return -1;
    }
    if let Some(snap) = client.snapshot.clone() {
        let me = snap.get("me").cloned().unwrap_or(json!({}));
        if util::is_dispatcher_user(&me) {
            let bridge_ok = runtime.block_on(crate::bridge::flush_order_bridge(&snap, &client.db_path));
            if !bridge_ok {
                return -1;
            }
        }
    }
    1
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(native::init())
        .setup(|app| {
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let dir = resolve_data_dir(&handle);
                loop {
                    let mut ok = true;
                    {
                        // Отдельный клиент для сети: UI-команды не ждут сетевые запросы.
                        let _g = sync_gate().lock().await;
                        if let Ok(mut w) = Client::new(&dir, Some(handle.clone())) {
                            if !w.cfg.token.is_empty() {
                                ok = w.sync_journal().await;
                                if !w.cfg.token.is_empty() && ok {
                                    if let Some(snap) = w.snapshot.clone() {
                                        let me = snap.get("me").cloned().unwrap_or(json!({}));
                                        if util::is_dispatcher_user(&me) {
                                            let bridge_ok = crate::bridge::flush_order_bridge(&snap, &w.db_path).await;
                                            if !bridge_ok {
                                                ok = false;
                                            }
                                        }
                                    }
                                }
                                if w.cfg.token.is_empty() {
                                    ok = true;
                                }
                            }
                            w.kv_set("lastError", &w.last_err);
                            w.kv_set_int("workerSyncAt", now_ms());
                        }
                    }
                    // после сетевой ошибки пробуем чаще, чтобы связь сама восстановилась
                    let delay = if ok { 30 } else { 5 };
                    let sleep = tokio::time::sleep(Duration::from_secs(delay));
                    tokio::select! {
                        _ = sleep => {}
                        _ = sync_notify().notified() => {}
                    }
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![wd_api])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
