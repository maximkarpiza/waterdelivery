use serde_json::Value;
use wd_model::{Address, Deduction, District, Expense, Order, Pump, Shift, Snapshot};

/// Last-write-wins: входящая запись применяется, если она не старше текущей.
pub fn should_apply(existing_updated_at: i64, incoming_updated_at: i64) -> bool {
    incoming_updated_at >= existing_updated_at
}

fn upsert_by_id<T, I, U>(items: &mut Vec<T>, incoming: T, id: I, updated: U) -> bool
where
    I: Fn(&T) -> &str,
    U: Fn(&T) -> i64,
{
    let incoming_id = id(&incoming).to_string();
    let incoming_updated = updated(&incoming);
    if let Some(existing) = items.iter_mut().find(|e| id(e) == incoming_id) {
        if updated(existing) > incoming_updated {
            return false;
        }
        *existing = incoming;
        return true;
    }
    items.push(incoming);
    true
}

/// Локальное применение мутации к снимку (черновик; серверная логика — в SQL-функциях).
/// Возвращает true, если снимок изменился.
pub fn apply_local_snapshot(
    snapshot: &mut Snapshot,
    entity: &str,
    data: &Value,
) -> Result<bool, String> {
    match entity {
        "order" => {
            let item: Order = serde_json::from_value(data.clone()).map_err(|e| e.to_string())?;
            Ok(upsert_by_id(
                &mut snapshot.orders,
                item,
                |o| o.id.as_str(),
                |o| o.updated_at,
            ))
        }
        "address" => {
            let item: Address = serde_json::from_value(data.clone()).map_err(|e| e.to_string())?;
            Ok(upsert_by_id(
                &mut snapshot.addresses,
                item,
                |a| a.id.as_str(),
                |a| a.updated_at,
            ))
        }
        "district" => {
            let item: District = serde_json::from_value(data.clone()).map_err(|e| e.to_string())?;
            Ok(upsert_by_id(
                &mut snapshot.districts,
                item,
                |d| d.id.as_str(),
                |d| d.updated_at,
            ))
        }
        "pump" => {
            let item: Pump = serde_json::from_value(data.clone()).map_err(|e| e.to_string())?;
            Ok(upsert_by_id(
                &mut snapshot.pumps,
                item,
                |p| p.id.as_str(),
                |p| p.updated_at,
            ))
        }
        "expense" => {
            let item: Expense = serde_json::from_value(data.clone()).map_err(|e| e.to_string())?;
            Ok(upsert_by_id(
                &mut snapshot.expenses,
                item,
                |e| e.id.as_str(),
                |e| e.updated_at,
            ))
        }
        "deduction" => {
            let item: Deduction =
                serde_json::from_value(data.clone()).map_err(|e| e.to_string())?;
            Ok(upsert_by_id(
                &mut snapshot.deductions,
                item,
                |d| d.id.as_str(),
                |d| d.updated_at,
            ))
        }
        "shift" => {
            let item: Shift = serde_json::from_value(data.clone()).map_err(|e| e.to_string())?;
            if let Some(existing) = snapshot
                .shifts
                .iter_mut()
                .find(|s| s.user_id == item.user_id && s.date == item.date)
            {
                if existing.updated_at > item.updated_at {
                    return Ok(false);
                }
                *existing = item;
            } else {
                snapshot.shifts.push(item);
            }
            Ok(true)
        }
        "setting" => {
            let key = data.get("key").and_then(Value::as_str).ok_or("нет ключа")?;
            let value = data
                .get("value")
                .and_then(Value::as_str)
                .ok_or("нет значения")?;
            snapshot.settings.insert(key.to_string(), value.to_string());
            Ok(true)
        }
        _ => Err(format!("неизвестная сущность: {entity}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lww_keeps_newer_and_applies_equal() {
        assert!(!should_apply(100, 99));
        assert!(should_apply(100, 100));
        assert!(should_apply(100, 101));
    }

    #[test]
    fn stale_order_update_is_ignored() {
        let mut snap = Snapshot::default();
        let fresh = json!({"id":"o1","status":"new","updatedAt":200});
        let stale = json!({"id":"o1","status":"delivered","updatedAt":100});
        assert!(apply_local_snapshot(&mut snap, "order", &fresh).unwrap());
        assert!(!apply_local_snapshot(&mut snap, "order", &stale).unwrap());
        assert_eq!(snap.orders.len(), 1);
        assert_eq!(snap.orders[0].status, "new");
    }

    #[test]
    fn setting_is_stored_in_settings_map() {
        let mut snap = Snapshot::default();
        apply_local_snapshot(
            &mut snap,
            "setting",
            &json!({"key":"holidays","value":"[]"}),
        )
        .unwrap();
        assert_eq!(
            snap.settings.get("holidays").map(String::as_str),
            Some("[]")
        );
    }
}
