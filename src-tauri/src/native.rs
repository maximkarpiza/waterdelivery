use serde_json::{json, Value};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Manager, Wry};

#[cfg(target_os = "android")]
use tauri::plugin::PluginHandle;

pub struct WaterNative {
    #[cfg(target_os = "android")]
    handle: PluginHandle<Wry>,
    #[cfg(not(target_os = "android"))]
    _marker: std::marker::PhantomData<fn()>,
}

#[cfg(target_os = "android")]
unsafe impl Send for WaterNative {}
#[cfg(target_os = "android")]
unsafe impl Sync for WaterNative {}

pub fn init() -> TauriPlugin<Wry> {
    Builder::new("water-native")
        .setup(|app, api| {
            #[cfg(target_os = "android")]
            {
                let handle = api.register_android_plugin(
                    "ru.ordercontrol.waterdelivery",
                    "WaterNativePlugin",
                )?;
                app.manage(WaterNative { handle });
            }
            #[cfg(not(target_os = "android"))]
            {
                let _ = (app, api);
                app.manage(WaterNative { _marker: std::marker::PhantomData });
            }
            Ok(())
        })
        .build()
}

pub async fn call_mobile(app: &AppHandle, command: &str, payload: Value) -> Result<Value, String> {
    #[cfg(target_os = "android")]
    {
        let native = app.state::<WaterNative>();
        native
            .handle
            .run_mobile_plugin_async::<Value>(command, payload)
            .await
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, command, payload);
        Err("Команда доступна только на Android".to_string())
    }
}

pub async fn notify(app: Option<AppHandle>, title: String, body: String, id: Option<i64>) -> Result<Value, String> {
    let Some(app) = app else { return Err("нет приложения".into()) };
    call_mobile(&app, "showNotification", json!({"title": title, "body": body, "id": id})).await
}

#[allow(clippy::too_many_arguments)]
pub async fn notify_order(
    app: Option<AppHandle>,
    address: Option<String>,
    bottles: Option<i64>,
    phone: Option<String>,
    note: Option<String>,
    id: Option<i64>,
) -> Result<Value, String> {
    let Some(app) = app else { return Err("нет приложения".into()) };
    call_mobile(
        &app,
        "showOrderNotification",
        json!({"address": address, "bottles": bottles, "phone": phone, "note": note, "id": id}),
    )
    .await
}

pub async fn notify_summary(app: Option<AppHandle>, id: Option<i64>) -> Result<Value, String> {
    let Some(app) = app else { return Err("нет приложения".into()) };
    call_mobile(&app, "showSummaryNotification", json!({"id": id})).await
}

pub async fn refresh_widgets(app: Option<AppHandle>) {
    #[cfg(target_os = "android")]
    if let Some(app) = app {
        if let Err(e) = call_mobile(&app, "refreshWidgets", json!({})).await {
            log::warn!("refreshWidgets: {}", e);
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = app;
}

/// Уведомления Android при синхронизации: новые отправленные заказы курьеру,
/// новые заказы у диспетчера (сводка).
pub async fn notify_snapshot_changes(app: Option<AppHandle>, old: Option<&Value>, new: &Value) {
    #[cfg(target_os = "android")]
    {
        let Some(app) = app else { return };
        use std::collections::HashMap;
        let mut old_status: HashMap<String, String> = HashMap::new();
        let mut old_ids = std::collections::HashSet::new();
        if let Some(prev) = old.and_then(|v| v.get("orders")).and_then(Value::as_array) {
            for o in prev {
                if let Some(id) = o.get("id").and_then(Value::as_str) {
                    old_ids.insert(id.to_string());
                    old_status.insert(id.to_string(), o.get("status").and_then(Value::as_str).unwrap_or("").to_string());
                }
            }
        }
        let me = new.get("me").cloned().unwrap_or(Value::Null);
        let me_id = me.get("id").and_then(Value::as_str).unwrap_or("");
        let roles: Vec<String> = me
            .get("roles")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let orders = new.get("orders").and_then(Value::as_array).cloned().unwrap_or_default();

        if roles.iter().any(|r| r == "courier") && !me_id.is_empty() {
            let mut sent = 0;
            for o in &orders {
                if sent >= 3 {
                    break;
                }
                if o.get("deleted").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                if o.get("courierId").and_then(Value::as_str) != Some(me_id) {
                    continue;
                }
                if o.get("status").and_then(Value::as_str) != Some("sent") {
                    continue;
                }
                let id = o.get("id").and_then(Value::as_str).unwrap_or("");
                if old_status.get(id).map(|s| s.as_str()) == Some("sent") {
                    continue;
                }
                let _ = notify_order(
                    Some(app.clone()),
                    o.get("addressText").and_then(Value::as_str).map(String::from),
                    o.get("bottles").and_then(Value::as_i64),
                    o.get("phone").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from),
                    o.get("note").and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from),
                    None,
                )
                .await;
                sent += 1;
            }
        }

        if roles.iter().any(|r| r == "admin" || r == "dispatcher") {
            let fresh = orders
                .iter()
                .filter(|o| {
                    if o.get("deleted").and_then(Value::as_bool) == Some(true) {
                        return false;
                    }
                    let id = o.get("id").and_then(Value::as_str).unwrap_or("");
                    !old_ids.contains(id)
                })
                .count();
            if fresh > 0 {
                let _ = notify_summary(Some(app.clone()), None).await;
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = (app, old, new);
}

/// Команды, доступные только на Android (проксируются в Kotlin-плагин).
pub async fn call_android(app: &AppHandle, command: &str, payload: Value) -> Result<Value, String> {
    call_mobile(app, command, payload).await
}
