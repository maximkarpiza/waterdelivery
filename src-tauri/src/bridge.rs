use crate::util::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;
use tauri::AppHandle;

fn sheet_tab_name(date: &str) -> String {
    let parts: Vec<&str> = date.trim().split('-').collect();
    if parts.len() != 3 || parts[0].len() != 4 || parts[1].len() != 2 || parts[2].len() != 2 {
        return String::new();
    }
    format!("{}.{}.{}", parts[2], parts[1], &parts[0][2..])
}

fn order_bridge_comment(o: &Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    match field_text(o, "payment").trim() {
        "cashless" => parts.push("Безнал".into()),
        "terminal" => parts.push("Терминал".into()),
        _ => {}
    }
    let note = field_text(o, "note").trim().to_string();
    if !note.is_empty() {
        parts.push(note.clone());
    }
    let phone = field_text(o, "phone").trim().to_string();
    if field_bool(o, "sendPhone") && !phone.is_empty() && !note.contains(&phone) {
        parts.push(format!("тел {}", phone));
    }
    parts.join(" ").trim().to_string()
}

/// Отправляет изменённые этим клиентом заказы в Google Таблицу через Apps Script
/// (переходный период, только Android-сборка).
#[cfg(target_os = "android")]
pub fn bridge_orders_after_sync(app: Option<AppHandle>, snapshot: &Value, rows: &[(String, String)]) {
    let _ = app;
    let mut seen = HashSet::new();
    let mut ids: Vec<String> = Vec::new();
    for (entity, data) in rows {
        if entity != "order" {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(data) {
            let id = field_text(&v, "id");
            if !id.is_empty() && seen.insert(id.clone()) {
                ids.push(id);
            }
        }
    }
    if ids.is_empty() {
        return;
    }
    let bridge_url = field_text(field(snapshot, "settings"), "bridge_url").trim().to_string();
    if bridge_url.is_empty() {
        return;
    }
    let wanted: HashSet<String> = ids.into_iter().collect();
    let mut tabs: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for o in snapshot.get("orders").and_then(Value::as_array).map(|a| a.as_slice()).unwrap_or(&[]) {
        let id = field_text(o, "id");
        if !wanted.contains(&id) || field_bool(o, "deleted") || field_text(o, "status") == "cancelled" {
            continue;
        }
        if id.starts_with("imp-") || field_text(o, "createdBy").trim() == "import" {
            continue;
        }
        let addr = field_text(o, "addressText").trim().to_string();
        if addr.is_empty() {
            continue;
        }
        let tab = sheet_tab_name(&field_text(o, "deliveryDate"));
        if tab.is_empty() {
            continue;
        }
        tabs.entry(tab).or_default().push(json!({
            "address": addr,
            "bottles": field_int(o, "bottles"),
            "comment": order_bridge_comment(o),
            "district": field_text(o, "district"),
            "otherDay": false
        }));
    }
    if tabs.is_empty() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let Ok(client) = reqwest::Client::builder().timeout(Duration::from_secs(20)).build() else { return };
        for (tab, orders) in tabs {
            let body = json!({"tab": tab, "orders": orders});
            match client.post(&bridge_url).json(&body).send().await {
                Ok(resp) => {
                    let status = resp.status();
                    if let Ok(result) = resp.json::<Value>().await {
                        if result.get("ok").and_then(Value::as_bool) == Some(false) {
                            log::warn!("google sheet bridge: {}: error={}", tab, field_text(&result, "error"));
                        }
                    } else if !status.is_success() {
                        log::warn!("google sheet bridge: {}: HTTP {}", tab, status.as_u16());
                    }
                }
                Err(e) => log::warn!("google sheet bridge: {}: {}", tab, e),
            }
        }
    });
}
