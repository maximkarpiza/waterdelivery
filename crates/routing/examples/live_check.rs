// Живая проверка планировщика маршрута (Nominatim + OSRM).
// Запуск: cargo run -p wd-routing --example live_check
use wd_routing::{GeoClient, OsrmClient, PlanInput, PlanOrder, RoutePlanner};

#[tokio::main]
async fn main() {
    let planner = RoutePlanner::new(Some(GeoClient::new(None, "")), Some(OsrmClient::new()))
        .with_service_min(10)
        .with_group_radius(100.0);
    let input = PlanInput {
        orders: vec![
            PlanOrder {
                id: "1".into(),
                address: "Донецк, Артёма 50".into(),
                qty: 2,
                number: "1".into(),
                ..Default::default()
            },
            PlanOrder {
                id: "2".into(),
                address: "Донецк, Университетская 2".into(),
                qty: 4,
                number: "2".into(),
                ..Default::default()
            },
            PlanOrder {
                id: "3".into(),
                address: "Донецк, Артёма 1".into(),
                qty: 1,
                number: "3".into(),
                ..Default::default()
            },
        ],
        start: "Донецк, Артёма 1".into(),
        end: String::new(),
        load: 10,
        city: "Донецк".into(),
        start_time: "09:00".into(),
        group_radius: None,
    };
    let res = planner.plan(input).await;
    println!("ok={} message={:?}", res.ok, res.message);
    println!("rows={} remaining={} time={:.0}с dist={:.0}м", res.rows.len(), res.remaining.len(), res.total_time, res.total_dist);
    for r in &res.rows {
        println!("  {} {} status={} eta={} qty={}", r.number, r.address, r.status, r.eta, r.qty);
    }
}
