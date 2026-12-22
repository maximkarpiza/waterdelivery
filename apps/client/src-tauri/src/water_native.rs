use serde_json::{json, Value};
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Manager, Runtime};

#[cfg(target_os = "android")]
use tauri::plugin::PluginHandle;

pub struct WaterNative<R: Runtime> {
    #[cfg(target_os = "android")]
    handle: PluginHandle<R>,
    #[cfg(not(target_os = "android"))]
    _marker: std::marker::PhantomData<fn() -> R>,
}

impl<R: Runtime> WaterNative<R> {
    #[cfg(target_os = "android")]
    pub async fn refresh_widgets(&self) -> Result<Value, String> {
        self.handle
            .run_mobile_plugin_async::<Value>("refreshWidgets", json!({}))
            .await
            .map_err(|e| e.to_string())
    }
}

async fn call_mobile<R: Runtime>(
    app: &AppHandle<R>,
    command: &str,
    payload: Value,
) -> Result<Value, String> {
    #[cfg(target_os = "android")]
    {
        let native = app.state::<WaterNative<R>>();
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

pub async fn notify<R: Runtime>(
    app: AppHandle<R>,
    title: String,
    body: String,
    id: Option<i32>,
) -> Result<Value, String> {
    let payload = json!({"title": title, "body": body, "id": id});
    call_mobile(&app, "showNotification", payload).await
}

pub async fn notify_order<R: Runtime>(
    app: AppHandle<R>,
    address: Option<String>,
    bottles: Option<i32>,
    phone: Option<String>,
    note: Option<String>,
    id: Option<i32>,
) -> Result<Value, String> {
    let payload = json!({
        "address": address,
        "bottles": bottles,
        "phone": phone,
        "note": note,
        "id": id,
    });
    call_mobile(&app, "showOrderNotification", payload).await
}

pub async fn notify_summary<R: Runtime>(
    app: AppHandle<R>,
    id: Option<i32>,
) -> Result<Value, String> {
    call_mobile(&app, "showSummaryNotification", json!({"id": id})).await
}

pub async fn refresh_widgets<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    call_mobile(&app, "refreshWidgets", json!({})).await
}

pub async fn get_widget_summary<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    call_mobile(&app, "getWidgetSummary", json!({})).await
}

pub async fn get_order_summary<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    call_mobile(&app, "getOrderSummary", json!({})).await
}

pub async fn check_update<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    call_mobile(&app, "checkUpdate", json!({})).await
}

#[allow(clippy::too_many_arguments)]
pub async fn download_install_update<R: Runtime>(
    app: AppHandle<R>,
    version_name: Option<String>,
    version_code: Option<i32>,
    notes: Option<String>,
    apk_name: Option<String>,
    apk_url: Option<String>,
    size_bytes: Option<i64>,
) -> Result<Value, String> {
    let payload = json!({
        "versionName": version_name,
        "versionCode": version_code,
        "notes": notes,
        "apkName": apk_name,
        "apkUrl": apk_url,
        "sizeBytes": size_bytes,
    });
    call_mobile(&app, "downloadAndInstallUpdate", payload).await
}

pub async fn open_install_permission<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    call_mobile(&app, "openInstallPermission", json!({})).await
}

pub async fn can_install<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    call_mobile(&app, "canInstall", json!({})).await
}

pub async fn request_native_permissions<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    call_mobile(&app, "requestNativePermissions", json!({})).await
}

pub async fn get_native_permissions<R: Runtime>(app: AppHandle<R>) -> Result<Value, String> {
    call_mobile(&app, "getNativePermissions", json!({})).await
}

pub async fn sync_calls<R: Runtime>(
    app: AppHandle<R>,
    hours: Option<i32>,
) -> Result<Value, String> {
    call_mobile(&app, "syncCalls", json!({"hours": hours})).await
}

pub async fn list_calls<R: Runtime>(
    app: AppHandle<R>,
    limit: Option<i32>,
) -> Result<Value, String> {
    call_mobile(&app, "listCalls", json!({"limit": limit})).await
}

pub async fn mark_call_processed<R: Runtime>(
    app: AppHandle<R>,
    id: i64,
) -> Result<Value, String> {
    call_mobile(&app, "markCallProcessed", json!({"id": id})).await
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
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
                app.manage(WaterNative::<R> {
                    _marker: std::marker::PhantomData::<fn() -> R>,
                });
            }
            Ok(())
        })
        .build()
}

