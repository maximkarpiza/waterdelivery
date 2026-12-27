use crate::util::*;
use rusqlite::params;
use serde_json::{json, Map, Value};

#[derive(Debug, Clone)]
pub struct SyncOp {
    pub seq: i64,
    pub op_id: String,
    pub entity: String,
    pub data: Value,
    pub author_id: String,
    pub author_name: String,
    pub at: i64,
    pub hlc: i64,
}

impl SyncOp {
    pub fn from_value(v: &Value) -> Self {
        Self {
            seq: field_int(v, "seq"),
            op_id: field_text(v, "opId"),
            entity: field_text(v, "entity"),
            data: v.get("data").cloned().unwrap_or(Value::Null),
            author_id: field_text(v, "authorId"),
            author_name: field_text(v, "authorName"),
            at: field_int(v, "at"),
            hlc: field_int(v, "hlc"),
        }
    }
}

pub fn empty_state() -> Value {
    json!({
        "rev": 0,
        "serverTime": now_ms(),
        "me": {},
        "users": [],
        "districts": [],
        "pumps": [],
        "addresses": [],
        "orders": [],
        "expenses": [],
        "deductions": [],
        "shifts": [],
        "settings": {}
    })
}

pub fn build_patch(data: &Value, existing: Option<&Value>, force_keys: &[&str]) -> Value {
    let mut patch = Map::new();
    if let Some(obj) = data.as_object() {
        for (k, v) in obj {
            if k == "history" || k == "_log" {
                continue;
            }
            if let Some(ex) = existing {
                if let Some(old) = ex.get(k) {
                    if json_eq(old, v) {
                        continue;
                    }
                }
            }
            patch.insert(k.clone(), v.clone());
        }
        for key in force_keys {
            if let Some(v) = obj.get(*key) {
                patch.insert(key.to_string(), v.clone());
            }
        }
        if let Some(id) = obj.get("id") {
            patch.insert("id".into(), id.clone());
        }
    }
    Value::Object(patch)
}

pub fn normalize_order_input(
    data: &Value,
    state: &Value,
    me: &Value,
    existing: Option<&Value>,
) -> Result<Value, String> {
    let mut out = data.clone();
    remove_field(&mut out, "history");
    remove_field(&mut out, "_log");
    let id = field_text(&out, "id").trim().to_string();
    if id.is_empty() {
        return Err("нет id заказа".into());
    }
    set_field(&mut out, "id", json!(id));
    let now = now_ms();
    if field_int(&out, "updatedAt") == 0 {
        set_field(&mut out, "updatedAt", json!(now));
    }
    let mut status = field_text(&out, "status").trim().to_string();
    if status.is_empty() {
        status = "new".into();
    }
    set_field(&mut out, "status", json!(status));
    if field_text(&out, "payment").trim().is_empty() {
        set_field(&mut out, "payment", json!("cash"));
    }
    if field_text(&out, "kind").trim().is_empty() {
        set_field(&mut out, "kind", json!("water"));
    }
    let delivery = normalize_delivery_date(&field_text(&out, "deliveryDate"), state);
    set_field(&mut out, "deliveryDate", json!(delivery));
    if field_text(&out, "courierId").trim().is_empty() {
        let courier = match existing {
            Some(ex) => field_text(ex, "courierId"),
            None => String::new(),
        };
        set_field(&mut out, "courierId", json!(courier));
    }
    if status == "assigned" && field_text(&out, "courierId").trim().is_empty() {
        return Err("не указан курьер".into());
    }
    if status == "sent" && field_int(&out, "sentAt") == 0 {
        set_field(&mut out, "sentAt", json!(now));
    }
    if status == "delivered" && field_int(&out, "deliveredAt") == 0 {
        set_field(&mut out, "deliveredAt", json!(now));
    }
    if status == "viewed" && field_int(&out, "viewedAt") == 0 {
        set_field(&mut out, "viewedAt", json!(now));
    }
    if existing.is_none() {
        if field_int(&out, "createdAt") == 0 {
            set_field(&mut out, "createdAt", json!(now));
        }
        if field_text(&out, "createdBy").trim().is_empty() {
            let me_id = field_text(me, "id");
            if !me_id.is_empty() {
                set_field(&mut out, "createdBy", json!(me_id));
            }
        }
    }
    Ok(out)
}

fn append_order_history(order: &mut Value, op: &SyncOp, changed: &Map<String, Value>) {
    if changed.is_empty() {
        return;
    }
    let mut history = order
        .get("history")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let at = if op.at == 0 { now_ms() } else { op.at };
    history.push(json!({
        "at": at,
        "authorId": op.author_id,
        "authorName": op.author_name,
        "seq": op.seq,
        "changes": Value::Object(changed.clone()),
    }));
    if history.len() > 50 {
        let skip = history.len() - 50;
        history = history.split_off(skip);
    }
    set_field(order, "history", Value::Array(history));
}

fn apply_order_patch(state: &mut Value, data: &Value, op: &SyncOp) {
    let mut orders = state
        .get("orders")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let id = field_text(data, "id").trim().to_string();
    if id.is_empty() {
        return;
    }
    let idx = find_entity_index(&orders, &id);
    let created = idx.is_none();
    let mut order = match idx {
        Some(i) => orders[i].clone(),
        None => json!({"id": id}),
    };
    let mut changed: Map<String, Value> = Map::new();
    if let Some(obj) = data.as_object() {
        for (k, v) in obj {
            if k == "history" || k == "_log" {
                continue;
            }
            set_field(&mut order, k, v.clone());
            if k != "id" && k != "updatedAt" {
                changed.insert(k.clone(), v.clone());
            }
        }
    }
    let now = if op.at == 0 { now_ms() } else { op.at };
    if field_text(&order, "status").trim().is_empty() {
        set_field(&mut order, "status", json!("new"));
    }
    if field_text(&order, "payment").trim().is_empty() {
        set_field(&mut order, "payment", json!("cash"));
    }
    if field_text(&order, "kind").trim().is_empty() {
        set_field(&mut order, "kind", json!("water"));
    }
    let dd = field_text(&order, "deliveryDate");
    if dd.trim().is_empty() {
        set_field(&mut order, "deliveryDate", json!(business_today()));
    } else {
        let norm = normalize_delivery_date(&dd, state);
        set_field(&mut order, "deliveryDate", json!(norm));
    }
    let status = field_text(&order, "status");
    if status == "sent" && field_int(&order, "sentAt") == 0 {
        set_field(&mut order, "sentAt", json!(now));
    }
    if status == "delivered" && field_int(&order, "deliveredAt") == 0 {
        set_field(&mut order, "deliveredAt", json!(now));
    }
    if status == "viewed" && field_int(&order, "viewedAt") == 0 {
        set_field(&mut order, "viewedAt", json!(now));
    }
    if created {
        if field_int(&order, "createdAt") == 0 {
            set_field(&mut order, "createdAt", json!(now));
        }
        if field_text(&order, "createdBy").trim().is_empty() {
            set_field(&mut order, "createdBy", json!(op.author_id));
        }
    }
    append_order_history(&mut order, op, &changed);
    if let Some(i) = idx {
        orders[i] = order.clone();
    } else {
        orders.push(order.clone());
    }
    set_field(state, "orders", Value::Array(orders));
    // Курьер видит только свои заказы
    let me = state.get("me").cloned().unwrap_or(Value::Null);
    if !me.is_null() && !is_dispatcher_user(&me) && has_role(&me, "courier") {
        let my_id = field_text(&me, "id");
        if field_text(&order, "courierId") != my_id {
            let mut orders = state
                .get("orders")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            orders.retain(|o| field_text(o, "id") != id);
            set_field(state, "orders", Value::Array(orders));
        }
    }
}

fn apply_address_patch(state: &mut Value, data: &Value) {
    let mut addresses = state
        .get("addresses")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let id = field_text(data, "id").trim().to_string();
    if id.is_empty() {
        return;
    }
    let idx = find_entity_index(&addresses, &id);
    let mut addr = match idx {
        Some(i) => addresses[i].clone(),
        None => json!({"id": id}),
    };
    if let Some(obj) = data.as_object() {
        for (k, v) in obj {
            set_field(&mut addr, k, v.clone());
        }
    }
    if addr.get("canonical").is_some() {
        let c = field_text(&addr, "canonical").trim().to_string();
        set_field(&mut addr, "canonical", json!(c));
    }
    if !addr.get("phones").map(|v| v.is_array()).unwrap_or(false) {
        set_field(&mut addr, "phones", json!([]));
    }
    if !addr.get("aliases").map(|v| v.is_array()).unwrap_or(false) {
        set_field(&mut addr, "aliases", json!([]));
    }
    if !addr.get("defaults").map(|v| v.is_object()).unwrap_or(false) {
        set_field(&mut addr, "defaults", json!({}));
    }
    if let Some(i) = idx {
        addresses[i] = addr;
    } else {
        addresses.push(addr);
    }
    set_field(state, "addresses", Value::Array(addresses));
}

fn apply_address_merge(state: &mut Value, data: &Value, op: &SyncOp) {
    let mut addresses = state
        .get("addresses")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let from_id = field_text(data, "fromId");
    let to_id = field_text(data, "toId");
    if from_id.is_empty() || to_id.is_empty() || from_id == to_id {
        return;
    }
    let Some(from_idx) = find_entity_index(&addresses, &from_id) else {
        return;
    };
    let Some(to_idx) = find_entity_index(&addresses, &to_id) else {
        return;
    };
    let from_addr = addresses[from_idx].clone();
    let to_addr = addresses[to_idx].clone();
    if bool_of(field(&from_addr, "deleted")) || bool_of(field(&to_addr, "deleted")) {
        return;
    }
    let mut to = to_addr;
    let from = from_addr;
    let canonical_norm = norm_addr_text(&field_text(&to, "canonical"));
    let mut seen_alias = std::collections::HashSet::new();
    let mut aliases: Vec<Value> = Vec::new();
    let mut collect_alias =
        |v: &Value, aliases: &mut Vec<Value>, seen: &mut std::collections::HashSet<String>| {
            let alias = text_of(v).trim().to_string();
            let norm = norm_addr_text(&alias);
            if !alias.is_empty() && norm != canonical_norm && !seen.contains(&norm) {
                seen.insert(norm);
                aliases.push(json!(alias));
            }
        };
    if let Some(list) = to.get("aliases").and_then(Value::as_array) {
        for a in list {
            collect_alias(a, &mut aliases, &mut seen_alias);
        }
    }
    collect_alias(field(&from, "canonical"), &mut aliases, &mut seen_alias);
    if let Some(list) = from.get("aliases").and_then(Value::as_array) {
        for a in list {
            collect_alias(a, &mut aliases, &mut seen_alias);
        }
    }
    let mut phones: Vec<Value> = Vec::new();
    let mut seen_phone = std::collections::HashSet::new();
    for src in [to.get("phones"), from.get("phones")] {
        if let Some(list) = src.and_then(Value::as_array) {
            for p in list {
                let phone = text_of(p).trim().to_string();
                if !phone.is_empty() && seen_phone.insert(phone.clone()) {
                    phones.push(json!(phone));
                }
            }
        }
    }
    let primary_phone = field_text(data, "primaryPhone").trim().to_string();
    if !primary_phone.is_empty() {
        if let Some(pos) = phones
            .iter()
            .position(|p| text_of(p).trim() == primary_phone)
        {
            let v = phones.remove(pos);
            phones.insert(0, v);
        } else {
            phones.insert(0, json!(primary_phone));
        }
    }
    if field_text(&to, "districtId").is_empty() && !field_text(&from, "districtId").is_empty() {
        let v = field(&from, "districtId").clone();
        set_field(&mut to, "districtId", v);
    }
    if to
        .get("pricePerBottle")
        .map(|v| v.is_null())
        .unwrap_or(true)
        && from
            .get("pricePerBottle")
            .map(|v| !v.is_null())
            .unwrap_or(false)
    {
        let v = field(&from, "pricePerBottle").clone();
        set_field(&mut to, "pricePerBottle", v);
    }
    if !bool_of(field(&to, "isOrg")) && bool_of(field(&from, "isOrg")) {
        set_field(&mut to, "isOrg", json!(true));
    }
    let mut now = field_int(data, "updatedAt");
    if now == 0 {
        now = op.at;
    }
    if now == 0 {
        now = now_ms();
    }
    // Переносим заказы со старого адреса на новый
    let mut orders = state
        .get("orders")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for order in orders.iter_mut() {
        if field_text(order, "addressId") != from_id {
            continue;
        }
        set_field(order, "addressId", json!(to_id));
        let canonical = field(&to, "canonical").clone();
        set_field(order, "addressText", canonical.clone());
        if field_text(order, "district").is_empty() {
            let d = field_text(&to, "districtId");
            set_field(order, "district", json!(d));
        }
        set_field(order, "updatedAt", json!(now));
        let mut changes = Map::new();
        changes.insert("addressId".into(), json!(to_id));
        changes.insert("addressText".into(), canonical);
        append_order_history(order, op, &changes);
    }
    set_field(&mut to, "phones", Value::Array(phones));
    set_field(&mut to, "aliases", Value::Array(aliases));
    set_field(&mut to, "updatedAt", json!(now));
    addresses[to_idx] = to;
    let mut deleted_from = from;
    set_field(&mut deleted_from, "deleted", json!(true));
    set_field(&mut deleted_from, "updatedAt", json!(now));
    addresses[from_idx] = deleted_from;
    set_field(state, "addresses", Value::Array(addresses));
    set_field(state, "orders", Value::Array(orders));
}

#[derive(Clone, Copy)]
enum Defaults {
    Named,
    Dated,
}

fn apply_simple_entity_patch(
    state: &mut Value,
    collection: &str,
    data: &Value,
    kind: Defaults,
) -> String {
    let mut list = state
        .get(collection)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let id = field_text(data, "id").trim().to_string();
    if id.is_empty() {
        return String::new();
    }
    let idx = find_entity_index(&list, &id);
    let mut item = match idx {
        Some(i) => list[i].clone(),
        None => json!({"id": id}),
    };
    if let Some(obj) = data.as_object() {
        for (k, v) in obj {
            set_field(&mut item, k, v.clone());
        }
    }
    let now = now_ms();
    match kind {
        Defaults::Named => {
            if item.get("name").is_some() {
                let name = field_text(&item, "name").trim().to_string();
                set_field(&mut item, "name", json!(name));
            }
            if field_int(&item, "updatedAt") == 0 {
                set_field(&mut item, "updatedAt", json!(now));
            }
        }
        Defaults::Dated => {
            if field_text(&item, "date").is_empty() {
                set_field(&mut item, "date", json!(business_today()));
            }
            if field_int(&item, "createdAt") == 0 {
                set_field(&mut item, "createdAt", json!(now));
            }
            if field_int(&item, "updatedAt") == 0 {
                set_field(&mut item, "updatedAt", json!(now));
            }
        }
    }
    if let Some(i) = idx {
        list[i] = item;
    } else {
        list.push(item);
    }
    set_field(state, collection, Value::Array(list));
    id
}

fn apply_shift_patch(state: &mut Value, data: &Value) -> String {
    let mut list = state
        .get("shifts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let user_id = field_text(data, "userId");
    let date = field_text(data, "date");
    if user_id.is_empty() || date.is_empty() {
        return String::new();
    }
    let idx = find_shift_index(&list, &user_id, &date);
    let mut item = match idx {
        Some(i) => list[i].clone(),
        None => json!({"userId": user_id, "date": date}),
    };
    if let Some(obj) = data.as_object() {
        for (k, v) in obj {
            set_field(&mut item, k, v.clone());
        }
    }
    if field_int(&item, "updatedAt") == 0 {
        set_field(&mut item, "updatedAt", json!(now_ms()));
    }
    if let Some(i) = idx {
        list[i] = item;
    } else {
        list.push(item);
    }
    set_field(state, "shifts", Value::Array(list));
    format!("{}|{}", user_id, date)
}

fn apply_setting_patch(state: &mut Value, data: &Value) -> String {
    let key = field_text(data, "key").trim().to_string();
    if key.is_empty() {
        return String::new();
    }
    let value = text_of(field(data, "value"));
    if !state
        .get("settings")
        .map(|v| v.is_object())
        .unwrap_or(false)
    {
        set_field(state, "settings", json!({}));
    }
    if let Some(settings) = state.get_mut("settings").and_then(Value::as_object_mut) {
        settings.insert(key.clone(), json!(value));
    }
    key
}

/// Применяет операцию журнала к материализованному состоянию.
/// Если передан conn — пишет запись в local_audit.
pub fn apply_op_to_state(
    state: &mut Value,
    op: &SyncOp,
    conn: Option<&rusqlite::Connection>,
) -> Result<(), String> {
    let data = &op.data;
    if !data.is_object() {
        return Err("некорректные данные операции".into());
    }
    let entity_id: String;
    let mut action = "update";
    match op.entity.as_str() {
        "order" => {
            entity_id = field_text(data, "id");
            let orders = state
                .get("orders")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if find_entity_index(&orders, &entity_id).is_none() {
                action = "create";
            }
            if bool_of(field(data, "deleted")) {
                action = "delete";
            }
            let mut st = state.clone();
            apply_order_patch(&mut st, data, op);
            *state = st;
        }
        "address" => {
            entity_id = field_text(data, "id");
            let addresses = state
                .get("addresses")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if find_entity_index(&addresses, &entity_id).is_none() {
                action = "create";
            }
            if bool_of(field(data, "deleted")) {
                action = "delete";
            }
            apply_address_patch(state, data);
        }
        "address_merge" => {
            entity_id = format!(
                "{}->{}",
                field_text(data, "fromId"),
                field_text(data, "toId")
            );
            action = "merge";
            apply_address_merge(state, data, op);
        }
        "district" => {
            entity_id = apply_simple_entity_patch(state, "districts", data, Defaults::Named);
            action = "update";
        }
        "pump" => {
            entity_id = apply_simple_entity_patch(state, "pumps", data, Defaults::Named);
            action = "update";
        }
        "expense" => {
            entity_id = apply_simple_entity_patch(state, "expenses", data, Defaults::Dated);
            action = "save";
        }
        "deduction" => {
            entity_id = apply_simple_entity_patch(state, "deductions", data, Defaults::Dated);
            action = "save";
        }
        "shift" => {
            entity_id = apply_shift_patch(state, data);
            action = "save";
        }
        "setting" => {
            entity_id = apply_setting_patch(state, data);
            action = "save";
        }
        other => return Err(format!("неизвестная сущность: {}", other)),
    }
    if let Some(conn) = conn {
        let details = if op.entity == "order" {
            field_text(data, "status")
        } else {
            String::new()
        };
        let _ = conn.execute(
            "INSERT INTO local_audit(seq, at, user_id, user_name, entity, entity_id, action, details) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![op.seq, op.at, op.author_id, op.author_name, op.entity, entity_id, action, details],
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(entity: &str, data: Value) -> SyncOp {
        SyncOp {
            seq: 1,
            op_id: "op-1".into(),
            entity: entity.into(),
            data,
            author_id: "u1".into(),
            author_name: "Тест".into(),
            at: 1000,
            hlc: 0,
        }
    }

    #[test]
    fn order_create_and_history() {
        let mut state = empty_state();
        let o = op(
            "order",
            json!({"id": "o1", "addressText": "Ленина 1", "bottles": 2, "deliveryDate": "2026-12-27", "status": "new"}),
        );
        apply_op_to_state(&mut state, &o, None).unwrap();
        assert_eq!(state["orders"].as_array().unwrap().len(), 1);
        assert_eq!(state["orders"][0]["bottles"], 2);
        assert_eq!(state["orders"][0]["history"].as_array().unwrap().len(), 1);
        let o2 = op("order", json!({"id": "o1", "status": "delivered"}));
        apply_op_to_state(&mut state, &o2, None).unwrap();
        assert_eq!(state["orders"][0]["status"], "delivered");
        assert!(field_int(&state["orders"][0], "deliveredAt") > 0);
    }

    #[test]
    fn address_merge_moves_orders() {
        let mut state = empty_state();
        state["addresses"] = json!([
            {"id": "a1", "canonical": "Ленина 1", "phones": ["+79990000001"], "aliases": ["Ленина 1а"], "districtId": "d1"},
            {"id": "a2", "canonical": "Ленина 1 к1", "phones": ["+79990000002"], "aliases": []}
        ]);
        state["orders"] = json!([{"id": "o1", "addressId": "a1", "addressText": "Ленина 1", "status": "new", "deliveryDate": "2026-12-27"}]);
        let m = op("address_merge", json!({"fromId": "a1", "toId": "a2"}));
        apply_op_to_state(&mut state, &m, None).unwrap();
        assert_eq!(state["orders"][0]["addressId"], "a2");
        assert_eq!(state["addresses"][0]["deleted"], true);
        assert!(state["addresses"][1]["phones"].as_array().unwrap().len() == 2);
    }

    #[test]
    fn setting_patch_stores_text() {
        let mut state = empty_state();
        let o = op("setting", json!({"key": "deposit", "value": 150}));
        apply_op_to_state(&mut state, &o, None).unwrap();
        assert_eq!(state["settings"]["deposit"], "150");
    }
}
