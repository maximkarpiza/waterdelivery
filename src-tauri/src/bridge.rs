use crate::store;
use crate::util::*;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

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

fn ensure_table(db_path: &Path) {
    if let Ok(conn) = store::open(db_path) {
        let _ = conn.execute(
            "CREATE TABLE IF NOT EXISTS bridge_outbox (order_id TEXT PRIMARY KEY, updated_at INTEGER NOT NULL DEFAULT 0)",
            [],
        );
    }
}

/// Кладёт принятые операции заказов в постоянную очередь моста.
/// Очередь переживает сетевые ошибки, перезапуск приложения и чинится при следующей синхронизации.
pub fn enqueue_bridge_orders(db_path: &Path, rows: &[(String, String)]) {
    let mut ids: HashSet<String> = HashSet::new();
    for (entity, data) in rows {
        if entity != "order" {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(data) {
            // В Google Таблицу уходят только заказы, отправленные из черновика звонка.
            let draft = field_bool(&v, "callAuto")
                || v.get("_full")
                    .map(|f| field_bool(f, "callAuto"))
                    .unwrap_or(false);
            if !draft {
                continue;
            }
            let id = field_text(&v, "id");
            if !id.is_empty() {
                ids.insert(id);
            }
        }
    }
    if ids.is_empty() {
        return;
    }
    ensure_table(db_path);
    if let Ok(conn) = store::open(db_path) {
        for id in ids {
            let _ = conn.execute(
                "INSERT INTO bridge_outbox(order_id, updated_at) VALUES (?1, ?2) ON CONFLICT(order_id) DO UPDATE SET updated_at = excluded.updated_at",
                rusqlite::params![id, now_ms()],
            );
        }
    }
}

fn pending_ids(db_path: &Path) -> Vec<String> {
    ensure_table(db_path);
    let Ok(conn) = store::open(db_path) else { return Vec::new() };
    let Ok(mut stmt) = conn.prepare("SELECT order_id FROM bridge_outbox ORDER BY updated_at ASC, order_id ASC") else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else { return Vec::new() };
    rows.flatten().collect()
}

fn remove_ids(db_path: &Path, ids: &[String]) {
    if ids.is_empty() {
        return;
    }
    if let Ok(conn) = store::open(db_path) {
        for id in ids {
            let _ = conn.execute("DELETE FROM bridge_outbox WHERE order_id = ?1", rusqlite::params![id]);
        }
    }
}

/// Отправляет накопившиеся заказы в Google Таблицу через Apps Script.
/// Возвращает true, если очередь пуста или отправлять некуда (URL не задан).
pub async fn flush_order_bridge(snapshot: &Value, db_path: &Path) -> bool {
    let pending = pending_ids(db_path);
    if pending.is_empty() {
        return true;
    }
    let bridge_url = field_text(field(snapshot, "settings"), "bridge_url").trim().to_string();
    if bridge_url.is_empty() {
        return true;
    }
    let orders = snapshot.get("orders").and_then(Value::as_array).cloned().unwrap_or_default();
    let by_id: HashMap<String, Value> = orders
        .into_iter()
        .filter_map(|o| {
            let id = field_text(&o, "id");
            if id.is_empty() { None } else { Some((id, o)) }
        })
        .collect();
    let mut tabs: BTreeMap<String, Vec<(String, Value)>> = BTreeMap::new();
    let mut skipped: Vec<String> = Vec::new();
    for id in pending {
        let Some(o) = by_id.get(&id) else {
            skipped.push(id);
            continue;
        };
        if field_bool(o, "deleted")
            || field_text(o, "status") == "cancelled"
            || id.starts_with("imp-")
            || field_text(o, "createdBy").trim() == "import"
            || !field_bool(o, "callAuto")
        {
            skipped.push(id);
            continue;
        }
        let addr = field_text(o, "addressText").trim().to_string();
        let tab = sheet_tab_name(&field_text(o, "deliveryDate"));
        if addr.is_empty() || tab.is_empty() {
            skipped.push(id);
            continue;
        }
        let payload = json!({
            "address": addr,
            "bottles": field_int(o, "bottles"),
            "comment": order_bridge_comment(o),
            "district": field_text(o, "district"),
            "otherDay": false
        });
        tabs.entry(tab).or_default().push((id, payload));
    }
    remove_ids(db_path, &skipped);
    if tabs.is_empty() {
        return true;
    }
    let Ok(client) = reqwest::Client::builder().timeout(Duration::from_secs(20)).build() else {
        return false;
    };
    let mut all_ok = true;
    for (tab, pairs) in tabs {
        let ids: Vec<String> = pairs.iter().map(|(id, _)| id.clone()).collect();
        let orders: Vec<Value> = pairs.into_iter().map(|(_, v)| v).collect();
        let body = json!({"tab": tab, "orders": orders});
        let ok = match client.post(&bridge_url).json(&body).send().await {
            Ok(resp) => {
                let status = resp.status();
                if !status.is_success() {
                    log::warn!("google sheet bridge: {}: HTTP {}", tab, status.as_u16());
                    false
                } else {
                    let text = resp.text().await.unwrap_or_default();
                    match serde_json::from_str::<Value>(&text) {
                        Ok(v) if v.get("ok").and_then(Value::as_bool) == Some(false) => {
                            log::warn!("google sheet bridge: {}: error={}", tab, field_text(&v, "error"));
                            false
                        }
                        _ => true,
                    }
                }
            }
            Err(e) => {
                log::warn!("google sheet bridge: {}: {}", tab, e);
                false
            }
        };
        if ok {
            remove_ids(db_path, &ids);
        } else {
            all_ok = false;
        }
    }
    all_ok
}
