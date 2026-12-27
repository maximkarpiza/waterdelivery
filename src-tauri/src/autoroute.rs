use crate::util::*;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use wd_routing::{
    clamp_radius, parse_plan_request, serialize_plan_result, GeoCache, GeoClient, MemoryGeoCache,
    OsrmClient, PlanResult, RoutePlanner, SqliteGeoCache,
};

fn load_plan_orders(snapshot: &Value, req: &wd_routing::PlanRequest) -> Vec<wd_routing::PlanOrder> {
    let empty = Vec::new();
    let orders = snapshot.get("orders").and_then(Value::as_array).unwrap_or(&empty);
    let addresses = snapshot.get("addresses").and_then(Value::as_array).unwrap_or(&empty);

    let mut selected: Vec<&Value> = orders
        .iter()
        .filter(|o| {
            if o.get("deleted").and_then(Value::as_bool) == Some(true) {
                return false;
            }
            let status = o.get("status").and_then(Value::as_str).unwrap_or("");
            if status == "cancelled" || status == "canceled" {
                return false;
            }
            if !req.order_ids.is_empty() {
                let id = o.get("id").and_then(Value::as_str).unwrap_or("");
                return req.order_ids.iter().any(|x| x == id);
            }
            let date = o.get("deliveryDate").and_then(Value::as_str).unwrap_or("");
            if date != req.date.trim() {
                return false;
            }
            if status != "new" && status != "assigned" {
                return false;
            }
            let courier = req.courier_id.trim();
            if !courier.is_empty() {
                let oc = o.get("courierId").and_then(Value::as_str).unwrap_or("");
                if !oc.is_empty() && oc != courier {
                    return false;
                }
            }
            true
        })
        .collect();
    selected.sort_by_key(|o| o.get("createdAt").and_then(Value::as_i64).unwrap_or(0));

    selected
        .into_iter()
        .enumerate()
        .map(|(i, o)| {
            let address_id = o.get("addressId").and_then(Value::as_str).unwrap_or("");
            let addr = addresses
                .iter()
                .find(|a| a.get("id").and_then(Value::as_str) == Some(address_id));
            let mut address = o.get("addressText").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if address.is_empty() {
                if let Some(a) = addr {
                    address = a.get("canonical").and_then(Value::as_str).unwrap_or("").trim().to_string();
                }
            }
            let is_org = o.get("isOrg").and_then(Value::as_bool).unwrap_or(false)
                || addr
                    .and_then(|a| a.get("isOrg"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
            wd_routing::PlanOrder {
                id: o.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                address,
                qty: o.get("bottles").and_then(Value::as_i64).unwrap_or(0) as i32,
                number: (i + 1).to_string(),
                is_org,
                ..Default::default()
            }
        })
        .collect()
}

/// Авто-маршрут заказов (порт routing.go/geo.go): геокодинг, кластеризация,
/// отбор под загрузку, OSRM /trip → TSP → /route, ETA.
pub async fn route_plan(snapshot: Option<Value>, db_path: &Path, body: &str) -> Value {
    let req = match parse_plan_request(body) {
        Ok(r) => r,
        Err(_) => return err_json("некорректный json запроса"),
    };
    let Some(snap) = snapshot else {
        return err_json("нет данных для маршрута — сначала синхронизируйтесь");
    };
    let me = snap.get("me").cloned().unwrap_or(Value::Null);
    if !is_dispatcher_user(&me) {
        return err_json("нет доступа");
    }

    let loaded = load_plan_orders(&snap, &req);
    let has_source = !req.remaining.is_empty() || !req.order_ids.is_empty() || !req.date.trim().is_empty();
    if !has_source {
        return err_json("укажи дату");
    }
    if loaded.is_empty() && req.remaining.is_empty() {
        let msg = if req.date.trim().is_empty() {
            "Список адресов пуст".to_string()
        } else {
            format!("Нет заказов на {}", req.date.trim())
        };
        let empty = PlanResult { ok: true, message: msg, ..Default::default() };
        return serialize_plan_result(&empty)
            .map(|s| serde_json::from_str(&s).unwrap_or_else(|_| err_json("ошибка сериализации")))
            .unwrap_or_else(|e| err_json(&e.to_string()));
    }

    let settings = snap.get("settings").cloned().unwrap_or(Value::Null);
    let setting = |key: &str| -> String {
        settings.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string()
    };
    let city = setting("city");
    let service_min = setting("service_min")
        .parse::<i32>()
        .ok()
        .filter(|v| (0..=240).contains(v))
        .unwrap_or(10);
    let group_radius = setting("group_radius")
        .parse::<f64>()
        .map(clamp_radius)
        .unwrap_or(100.0);
    let geo_key = setting("geoapify_key");

    let cache: Arc<dyn GeoCache> = match SqliteGeoCache::open(db_path) {
        Ok(c) => Arc::new(c),
        Err(_) => Arc::new(MemoryGeoCache::default()),
    };
    let geo = GeoClient::new(Some(cache), &geo_key);
    let router = OsrmClient::new();
    let planner = RoutePlanner::new(Some(geo), Some(router))
        .with_service_min(service_min)
        .with_group_radius(group_radius);

    let mut req = req;
    if req.city.trim().is_empty() {
        req.city = city;
    }
    let input = req.into_plan_input(loaded);
    let result = planner.plan(input).await;
    match serialize_plan_result(&result) {
        Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| err_json(&e.to_string())),
        Err(e) => err_json(&e.to_string()),
    }
}
