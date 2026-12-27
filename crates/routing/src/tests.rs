use std::collections::HashMap;

use crate::address::{
    clean_query, house_base, query_variants, same_address_text,
};
use crate::cache::{GeoCache, MemoryGeoCache, SqliteGeoCache};
use crate::geo::{city_matches, normalize_geo_key, GeoError, GeoResolver};
use crate::models::{
    clamp_radius, parse_plan_request, LatLng, Leg, PlanInput, PlanOrder, PlanResult, PlanRow,
    Point, Route, Trip,
};
use crate::osrm::RouteRouter;
use crate::planner::{
    serialize_plan_result, serialize_plan_result_pretty, RoutePlanner,
};
use crate::tsp::{
    eval_order, format_hm, nearest_neighbour_from, optimize_order, or_opt_path, parse_hm,
    path_cost, solve_path_tsp, StopEval,
};

// ---------- фейки ----------

struct FakeGeo {
    points: HashMap<String, Point>,
}

impl FakeGeo {
    fn new(items: Vec<(&str, Point)>) -> Self {
        Self {
            points: items.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        }
    }
}

impl GeoResolver for FakeGeo {
    async fn resolve(&self, query: &str, _city: &str) -> Result<Point, GeoError> {
        let q = crate::address::normalize_addr(query);
        let mut best_key = String::new();
        let mut best: Option<&Point> = None;
        for (k, v) in &self.points {
            let nk = crate::address::normalize_addr(k);
            if (q == nk
                || q.starts_with(&format!("{},", nk))
                || q.starts_with(&format!("{} ", nk)))
                && (best.is_none() || nk.chars().count() > best_key.chars().count())
            {
                best_key = nk;
                best = Some(v);
            }
        }
        match best {
            Some(p) => Ok(p.clone()),
            None => Err(GeoError::NotFound),
        }
    }
}

type TimeFn = Box<dyn Fn(&Point, &Point) -> f64 + Send + Sync>;

#[derive(Default)]
struct FakeRouter {
    trip_order: Option<Vec<usize>>,
    trip_err: Option<String>,
    table_err: Option<String>,
    route_err: Option<String>,
    time_fn: Option<TimeFn>,
}

impl FakeRouter {
    fn seconds(&self, a: &Point, b: &Point) -> f64 {
        match &self.time_fn {
            Some(f) => f(a, b),
            None => ((a.lat - b.lat).abs() + (a.lon - b.lon).abs()) * 60000.0,
        }
    }
}

fn manhattan_dist(a: &Point, b: &Point) -> f64 {
    ((a.lat - b.lat).abs() + (a.lon - b.lon).abs()) * 100000.0
}

impl RouteRouter for FakeRouter {
    async fn find_trip(
        &self,
        pts: &[Point],
        _roundtrip: bool,
        _source: &str,
        _destination: &str,
    ) -> anyhow::Result<Trip> {
        if let Some(e) = &self.trip_err {
            return Err(anyhow::anyhow!(e.clone()));
        }
        let Some(order) = &self.trip_order else {
            return Err(anyhow::anyhow!("trip недоступен"));
        };
        if order.len() != pts.len() {
            return Err(anyhow::anyhow!("trip недоступен"));
        }
        let mut t = Trip {
            order: order.clone(),
            ..Trip::default()
        };
        for i in 0..t.order.len().saturating_sub(1) {
            let a = &pts[t.order[i]];
            let b = &pts[t.order[i + 1]];
            t.legs.push(Leg {
                duration: self.seconds(a, b),
                distance: manhattan_dist(a, b),
            });
        }
        Ok(t)
    }

    async fn table_durations(&self, pts: &[Point]) -> anyhow::Result<Vec<Vec<f64>>> {
        if let Some(e) = &self.table_err {
            return Err(anyhow::anyhow!(e.clone()));
        }
        let n = pts.len();
        let mut m = vec![vec![0.0; n]; n];
        for i in 0..n {
            for j in 0..n {
                if i != j {
                    m[i][j] = self.seconds(&pts[i], &pts[j]);
                }
            }
        }
        Ok(m)
    }

    async fn build_route(&self, pts: &[Point]) -> anyhow::Result<Route> {
        if let Some(e) = &self.route_err {
            return Err(anyhow::anyhow!(e.clone()));
        }
        let mut r = Route::default();
        for i in 0..pts.len().saturating_sub(1) {
            r.legs.push(Leg {
                duration: self.seconds(&pts[i], &pts[i + 1]),
                distance: manhattan_dist(&pts[i], &pts[i + 1]),
            });
        }
        for p in pts {
            r.geometry.push(LatLng {
                lat: p.lat,
                lon: p.lon,
            });
        }
        Ok(r)
    }
}

fn test_planner(geo: FakeGeo, router: FakeRouter) -> RoutePlanner<FakeGeo, FakeRouter> {
    RoutePlanner::new(Some(geo), Some(router))
        .with_service_min(10)
        .with_group_radius(100.0)
}

fn point(lat: f64, lon: f64, label: &str, confident: bool) -> Point {
    Point {
        lat,
        lon,
        label: label.to_string(),
        confident,
        ..Point::default()
    }
}

fn confident(lat: f64, lon: f64, label: &str) -> Point {
    point(lat, lon, label, true)
}

// ---------- адресная логика ----------

#[test]
fn test_clean_query_and_variants() {
    let cases = [
        ("Ленина 1, кв 20", "Ленина 1"),
        ("Ленина 1 кв 20", "Ленина 1"),
        ("Соловьяненко 115а 405 Ап", "Соловьяненко 115а"),
        ("Мира 3 (офис 5) этаж 2", "Мира 3"),
        ("Кутузова 25, подъезд 3, ап 14", "Кутузова 25"),
    ];
    for (inp, want) in cases {
        assert_eq!(clean_query(inp), want, "clean_query({:?})", inp);
    }
    assert_eq!(house_base("Киевский 5в-93"), "Киевский 5в");
    let vars = query_variants("Кутузова 25-14");
    assert!(
        vars.len() >= 2 && vars[0].eq_ignore_ascii_case("Кутузова 25"),
        "queryVariants = {:?}, ожидался дом без квартиры первым",
        vars
    );
    assert!(
        same_address_text("Ленина 1 офис 5", "Ленина 1 кв 20"),
        "похожие адреса должны кластеризоваться"
    );
    assert!(
        !same_address_text("Ленина 1", "Мира 1"),
        "разные улицы не должны совпадать"
    );
}

// ---------- геокодинг: clarify ----------

#[tokio::test]
async fn test_plan_clarify_uncertain_and_missing() {
    let geo = FakeGeo::new(vec![
        ("Склад", confident(0.0, 0.0, "Склад")),
        ("Гараж", confident(0.0, 0.0, "Гараж")),
        ("Ленина 1", confident(0.001, 0.0, "Ленина 1")),
        ("Мира 5", confident(0.002, 0.0, "Мира 5")),
        ("Смутная 3", point(0.003, 0.0, "Смутная 3, неточно", false)),
    ]);
    let pl = test_planner(geo, FakeRouter::default());
    let res = pl
        .plan(PlanInput {
            orders: vec![
                PlanOrder {
                    id: "o1".into(),
                    address: "Ленина 1".into(),
                    qty: 1,
                    ..PlanOrder::default()
                },
                PlanOrder {
                    id: "o2".into(),
                    address: "Неведомая 9".into(),
                    qty: 1,
                    ..PlanOrder::default()
                },
                PlanOrder {
                    id: "o3".into(),
                    address: "Смутная 3".into(),
                    qty: 1,
                    ..PlanOrder::default()
                },
                PlanOrder {
                    id: "o4".into(),
                    address: "Мира 5".into(),
                    qty: 1,
                    ..PlanOrder::default()
                },
            ],
            start: "Склад".into(),
            end: "Гараж".into(),
            load: 10,
            ..PlanInput::default()
        })
        .await;
    assert!(res.ok, "ожидался ok, message={:?}", res.message);
    let mut ok_rows = 0;
    let mut clarify_rows = 0;
    for r in &res.rows {
        match r.status.as_str() {
            "ok" => ok_rows += 1,
            "clarify" => {
                clarify_rows += 1;
                assert!(!r.note.is_empty(), "clarify строка без пояснения");
            }
            _ => {}
        }
    }
    assert_eq!(
        (ok_rows, clarify_rows),
        (2, 2),
        "rows={:?}",
        res.rows
    );
    assert!(
        res.remaining.is_empty(),
        "clarify не должны попадать в remaining: {:?}",
        res.remaining
    );
    assert!(
        res.message.contains("Не найдено точно: 2"),
        "message={:?}",
        res.message
    );
    for r in &res.rows {
        if r.id == "o3" {
            assert_eq!(r.status, "clarify", "неточный адрес должен быть clarify");
        }
    }
}

// ---------- выбор заказов в рейс, остаток, больше загрузки ----------

#[tokio::test]
async fn test_plan_selection_and_remaining() {
    let geo = FakeGeo::new(vec![
        ("Склад", confident(0.0, 0.0, "Склад")),
        ("Гараж", confident(0.0, 0.0, "Гараж")),
        ("Дом 1", confident(0.001, 0.0, "Дом 1")),
        ("Дом 2", confident(0.002, 0.0, "Дом 2")),
        ("Дом 3", confident(0.003, 0.0, "Дом 3")),
    ]);
    let pl = test_planner(geo, FakeRouter::default());
    let orders = vec![
        PlanOrder {
            id: "o1".into(),
            address: "Дом 1".into(),
            qty: 1,
            number: "1".into(),
            ..PlanOrder::default()
        },
        PlanOrder {
            id: "o2".into(),
            address: "Дом 2".into(),
            qty: 1,
            number: "2".into(),
            ..PlanOrder::default()
        },
        PlanOrder {
            id: "o3".into(),
            address: "Дом 3".into(),
            qty: 1,
            number: "3".into(),
            ..PlanOrder::default()
        },
    ];
    let res = pl
        .plan(PlanInput {
            orders: orders.clone(),
            start: "Склад".into(),
            end: "Гараж".into(),
            load: 2,
            ..PlanInput::default()
        })
        .await;
    assert!(
        res.ok && res.rows.len() == 2 && res.remaining.len() == 1,
        "первый рейс: ok={} rows={} remaining={} msg={:?}",
        res.ok,
        res.rows.len(),
        res.remaining.len(),
        res.message
    );
    assert_eq!(res.rows[0].id, "o1", "порядок отбора по удалённости");
    assert_eq!(res.rows[1].id, "o2", "порядок отбора по удалённости");
    assert_eq!(res.remaining[0].id, "o3");
    assert_eq!(res.remaining[0].number, "3");

    // Следующий рейс по remaining.
    let res2 = pl
        .plan(PlanInput {
            orders: res.remaining.clone(),
            start: "Гараж".into(),
            end: "Гараж".into(),
            load: 2,
            ..PlanInput::default()
        })
        .await;
    assert!(
        res2.ok && res2.rows.len() == 1 && res2.remaining.is_empty(),
        "второй рейс: ok={} rows={} remaining={}",
        res2.ok,
        res2.rows.len(),
        res2.remaining.len()
    );
    assert!(res2.start.is_some());
    assert_eq!(res2.rows[0].id, "o3");
}

#[tokio::test]
async fn test_plan_oversized_order() {
    let geo = FakeGeo::new(vec![
        ("Склад", confident(0.0, 0.0, "Склад")),
        ("Дом 1", confident(0.001, 0.0, "Дом 1")),
        ("Дом 2", confident(0.002, 0.0, "Дом 2")),
    ]);
    let pl = test_planner(geo, FakeRouter::default());
    let res = pl
        .plan(PlanInput {
            orders: vec![
                PlanOrder {
                    id: "big".into(),
                    address: "Дом 1".into(),
                    qty: 5,
                    ..PlanOrder::default()
                },
                PlanOrder {
                    id: "small".into(),
                    address: "Дом 2".into(),
                    qty: 2,
                    ..PlanOrder::default()
                },
            ],
            start: "Склад".into(),
            load: 3,
            ..PlanInput::default()
        })
        .await;
    assert!(res.ok, "message={:?}", res.message);
    assert!(
        res.rows.len() == 1 && res.rows[0].id == "small",
        "rows={:?}",
        res.rows
    );
    assert!(
        res.remaining.len() == 1 && res.remaining[0].id == "big",
        "remaining={:?}",
        res.remaining
    );
    assert_eq!(res.remaining[0].status, "overload");
    assert_eq!(res.remaining[0].note, "больше загрузки");
    assert!(
        res.message.contains("Больше загрузки"),
        "message={:?}",
        res.message
    );
}

#[tokio::test]
async fn test_plan_no_fit() {
    let geo = FakeGeo::new(vec![
        ("Склад", confident(0.0, 0.0, "Склад")),
        ("Дом 1", confident(0.001, 0.0, "Дом 1")),
    ]);
    let pl = test_planner(geo, FakeRouter::default());
    let res = pl
        .plan(PlanInput {
            orders: vec![PlanOrder {
                id: "big".into(),
                address: "Дом 1".into(),
                qty: 10,
                ..PlanOrder::default()
            }],
            start: "Склад".into(),
            load: 5,
            ..PlanInput::default()
        })
        .await;
    assert!(
        res.ok && res.rows.is_empty() && res.remaining.len() == 1,
        "res={:?}",
        res
    );
    assert!(
        res.message.contains("не влезло ни одного адреса"),
        "message={:?}",
        res.message
    );
}

// ---------- группировка ближе 100 м ----------

#[tokio::test]
async fn test_plan_grouping() {
    let geo = FakeGeo::new(vec![
        ("Склад", confident(0.0, 0.0, "Склад")),
        ("Дом A", confident(0.001, 0.0, "Дом A")),
        ("Дом A2", confident(0.001, 0.0002, "Дом A2")), // ~22 м от A
        ("Дом B", confident(0.01, 0.0, "Дом B")),
    ]);
    let orders = vec![
        PlanOrder {
            id: "a".into(),
            address: "Дом A".into(),
            qty: 1,
            ..PlanOrder::default()
        },
        PlanOrder {
            id: "a2".into(),
            address: "Дом A2".into(),
            qty: 1,
            ..PlanOrder::default()
        },
        PlanOrder {
            id: "b".into(),
            address: "Дом B".into(),
            qty: 1,
            ..PlanOrder::default()
        },
    ];
    let pl = test_planner(geo, FakeRouter::default());

    // Группа A+A2 (2 бут.) не разрывается между рейсами: при load=2 едет целиком.
    let res = pl
        .plan(PlanInput {
            orders: orders.clone(),
            start: "Склад".into(),
            load: 2,
            ..PlanInput::default()
        })
        .await;
    assert_eq!(
        res.rows.len(),
        2,
        "в первом рейсе должны быть оба адреса группы: {:?}",
        res.rows
    );
    assert_eq!(res.rows[0].id, "a");
    assert_eq!(res.rows[1].id, "a2");
    assert!(res.rows[1].same_visit, "группа должна быть одним остановом");
    assert!(
        res.remaining.len() == 1 && res.remaining[0].id == "b",
        "остаток={:?}",
        res.remaining
    );

    // Не влезающую целиком группу делим: при load=1 берём один заказ.
    let res2 = pl
        .plan(PlanInput {
            orders,
            start: "Склад".into(),
            load: 1,
            ..PlanInput::default()
        })
        .await;
    assert!(
        res2.rows.len() == 1 && res2.rows[0].id == "a",
        "при load=1 ожидался один заказ из группы: {:?}",
        res2.rows
    );
    assert_eq!(res2.remaining.len(), 2);
}

// ---------- ETA ----------

#[tokio::test]
async fn test_plan_service_time_and_start_time() {
    let geo = FakeGeo::new(vec![
        ("Склад", confident(0.0, 0.0, "Склад")),
        ("Дом A", confident(0.005, 0.0, "Дом A")), // 5 мин
        ("Дом B", confident(0.015, 0.0, "Дом B")), // 10 мин от A
    ]);
    let pl = test_planner(geo, FakeRouter::default());
    let res = pl
        .plan(PlanInput {
            orders: vec![
                PlanOrder {
                    id: "a".into(),
                    address: "Дом A".into(),
                    qty: 1,
                    ..PlanOrder::default()
                },
                PlanOrder {
                    id: "b".into(),
                    address: "Дом B".into(),
                    qty: 1,
                    ..PlanOrder::default()
                },
            ],
            start: "Склад".into(),
            load: 5,
            start_time: "09:00".into(),
            ..PlanInput::default()
        })
        .await;
    assert!(res.ok && res.rows.len() == 2, "res={:?}", res);
    assert_eq!(
        (res.rows[0].id.as_str(), res.rows[0].eta.as_str()),
        ("a", "09:05"),
        "rows={:?}",
        res.rows
    );
    assert_eq!(
        (res.rows[1].id.as_str(), res.rows[1].eta.as_str()),
        ("b", "09:25"),
        "ETA B={:?}",
        res.rows[1].eta
    );
    let found = res
        .rows
        .iter()
        .any(|r| r.id == "b" && (r.leg_duration - 600.0).abs() < 0.01);
    assert!(found, "legDuration до B должен быть 600с: {:?}", res.rows);
}

// ---------- приоритет организаций ----------

#[tokio::test]
async fn test_plan_org_priority() {
    let geo = FakeGeo::new(vec![
        ("Склад", confident(0.0, 0.0, "Склад")),
        ("Орг", confident(0.001, 0.001, "Орг")),
        ("Дом", confident(0.001, -0.001, "Дом")),
    ]);
    let pl = test_planner(geo, FakeRouter::default());
    let res = pl
        .plan(PlanInput {
            orders: vec![
                PlanOrder {
                    id: "home".into(),
                    address: "Дом".into(),
                    qty: 1,
                    ..PlanOrder::default()
                },
                PlanOrder {
                    id: "org".into(),
                    address: "Орг".into(),
                    qty: 1,
                    is_org: true,
                    ..PlanOrder::default()
                },
            ],
            start: "Склад".into(),
            load: 5,
            start_time: "09:00".into(),
            ..PlanInput::default()
        })
        .await;
    assert!(res.ok && res.rows.len() == 2, "res={:?}", res);
    assert!(
        res.rows[0].is_org && res.rows[0].id == "org",
        "организация должна идти раньше домашнего адреса: {:?}",
        res.rows
    );
}

// ---------- ошибки планировщика и fallback без маршрутизатора ----------

#[tokio::test]
async fn test_plan_errors() {
    let geo = FakeGeo::new(vec![
        ("Склад", confident(0.0, 0.0, "Склад")),
        ("Точка", confident(0.001, 0.0, "Точка")),
        ("Неточно", point(0.002, 0.0, "Неточно, примерное", false)),
    ]);
    let pl = test_planner(geo, FakeRouter::default());
    let order = PlanOrder {
        id: "o1".into(),
        address: "Точка".into(),
        qty: 1,
        ..PlanOrder::default()
    };

    let res = pl
        .plan(PlanInput {
            orders: vec![order.clone()],
            start: "Склад".into(),
            load: 0,
            ..PlanInput::default()
        })
        .await;
    assert!(!res.ok);
    assert_eq!(res.message, "Укажи, сколько бутылей берём в рейс");

    let res = pl
        .plan(PlanInput {
            orders: vec![PlanOrder {
                address: "   ".into(),
                qty: 1,
                ..PlanOrder::default()
            }],
            start: "Склад".into(),
            load: 5,
            ..PlanInput::default()
        })
        .await;
    assert!(!res.ok);
    assert_eq!(res.message, "Список адресов пуст");

    let res = pl
        .plan(PlanInput {
            orders: vec![order.clone()],
            start: "Нет такого".into(),
            load: 5,
            ..PlanInput::default()
        })
        .await;
    assert!(!res.ok);
    assert!(
        res.message.contains("Не удалось найти начало рейса"),
        "message={:?}",
        res.message
    );

    let res = pl
        .plan(PlanInput {
            orders: vec![order.clone()],
            start: "Неточно".into(),
            load: 5,
            ..PlanInput::default()
        })
        .await;
    assert!(!res.ok);
    assert!(
        res.message.contains("Уточни начало рейса"),
        "message={:?}",
        res.message
    );

    let res = pl
        .plan(PlanInput {
            orders: vec![order.clone()],
            start: "Склад".into(),
            end: "Нет такого".into(),
            load: 5,
            ..PlanInput::default()
        })
        .await;
    assert!(!res.ok);
    assert!(
        res.message.contains("Не удалось найти конец рейса"),
        "message={:?}",
        res.message
    );

    let res = pl
        .plan(PlanInput {
            orders: vec![order],
            start: "Склад".into(),
            end: "Неточно".into(),
            load: 5,
            ..PlanInput::default()
        })
        .await;
    assert!(!res.ok);
    assert!(
        res.message.contains("Уточни конец рейса"),
        "message={:?}",
        res.message
    );
}

#[tokio::test]
async fn test_plan_router_unavailable_fallback() {
    let geo = FakeGeo::new(vec![
        ("Склад", confident(0.0, 0.0, "Склад")),
        ("Дом 1", confident(0.001, 0.0, "Дом 1")),
        ("Дом 2", confident(0.002, 0.0, "Дом 2")),
    ]);
    let router = FakeRouter {
        trip_err: Some("trip упал".into()),
        table_err: Some("table упал".into()),
        route_err: Some("route упал".into()),
        ..FakeRouter::default()
    };
    let pl = test_planner(geo, router);
    let res = pl
        .plan(PlanInput {
            orders: vec![
                PlanOrder {
                    id: "o1".into(),
                    address: "Дом 1".into(),
                    qty: 1,
                    ..PlanOrder::default()
                },
                PlanOrder {
                    id: "o2".into(),
                    address: "Дом 2".into(),
                    qty: 1,
                    ..PlanOrder::default()
                },
            ],
            start: "Склад".into(),
            load: 5,
            start_time: "09:00".into(),
            ..PlanInput::default()
        })
        .await;
    assert!(res.ok && res.rows.len() == 2, "res={:?}", res);
    assert_eq!(res.rows[0].id, "o1");
    assert_eq!(res.rows[1].id, "o2");
    assert_eq!(res.rows[0].eta, "09:00");
    assert!(res.message.contains("Порядок без оптимизации: trip упал"));
    assert!(res.message.contains("матрица недоступна: table упал"));
    assert!(res.message.contains("Маршрут по дорогам недоступен: route упал"));
    assert_eq!(res.total_time, 0.0);
}

#[tokio::test]
async fn test_plan_uses_trip_legs_when_order_unchanged() {
    let geo = FakeGeo::new(vec![
        ("Склад", confident(0.0, 0.0, "Склад")),
        ("Дом A", confident(0.001, 0.0, "Дом A")),
        ("Дом B", confident(0.002, 0.0, "Дом B")),
    ]);
    // /trip вернул порядок start, B, A, end; оптимизатор оставляет его
    // (стоимость равна), поэтому плечи /trip должны сохраниться без /route.
    let router = FakeRouter {
        trip_order: Some(vec![0, 2, 1, 3]),
        route_err: Some("route не должен вызываться".into()),
        ..FakeRouter::default()
    };
    let pl = test_planner(geo, router);
    let res = pl
        .plan(PlanInput {
            orders: vec![
                PlanOrder {
                    id: "o1".into(),
                    address: "Дом A".into(),
                    qty: 1,
                    ..PlanOrder::default()
                },
                PlanOrder {
                    id: "o2".into(),
                    address: "Дом B".into(),
                    qty: 1,
                    ..PlanOrder::default()
                },
            ],
            start: "Склад".into(),
            load: 5,
            ..PlanInput::default()
        })
        .await;
    assert!(res.ok && res.rows.len() == 2, "res={:?}", res);
    assert_eq!(res.rows[0].id, "o2");
    assert_eq!(res.rows[1].id, "o1");
    assert!(
        !res.message.contains("route не должен вызываться"),
        "message={:?}",
        res.message
    );
    assert!(res.rows[0].leg_distance > 0.0);
}

// ---------- TSP / Or-opt ----------

fn line_matrix(xs: &[f64]) -> Vec<Vec<f64>> {
    let n = xs.len();
    let mut d = vec![vec![0.0; n]; n];
    for i in 0..n {
        for j in 0..n {
            d[i][j] = (xs[i] - xs[j]).abs();
        }
    }
    d
}

#[test]
fn test_or_opt_improves_nearest_neighbour() {
    // Узел 0 — старт; NN идёт 0->1(2)->2(-2)->3(100)->4(101) = 109,
    // оптимум 0->2(-2)->1(2)->3->4 = 105.
    let d = line_matrix(&[0.0, 2.0, -2.0, 100.0, 101.0]);
    let nn = nearest_neighbour_from(&d, 0);
    assert_eq!(path_cost(&d, &nn), 109.0, "nn={:?}", nn);
    let improved = or_opt_path(&d, &nn);
    let got = path_cost(&d, &improved);
    assert!(
        (got - 105.0).abs() <= 1e-9,
        "Or-opt cost={}, want 105 ({:?})",
        got,
        improved
    );
}

#[test]
fn test_solve_path_tsp() {
    let d = line_matrix(&[0.0, 2.0, -2.0, 100.0, 101.0]);
    let tour = solve_path_tsp(&d);
    assert_eq!(tour.len(), 5, "tour={:?}", tour);
    assert_eq!(tour[0], 0, "tour={:?}", tour);
    let mut seen = [false; 5];
    for &n in &tour {
        assert!(!seen[n], "повтор узла в tour={:?}", tour);
        seen[n] = true;
    }
    let got = path_cost(&d, &tour);
    assert!(
        (got - 105.0).abs() <= 1e-9,
        "Held-Karp cost={}, want 105 ({:?})",
        got,
        tour
    );

    // >15 узлов: nearest neighbour + Or-opt, все узлы по одному разу.
    let mut xs: Vec<f64> = (0..17).map(|i| i as f64 * 3.0).collect();
    xs[1] = 1000.0;
    xs[2] = -1000.0;
    let big = line_matrix(&xs);
    let big_tour = solve_path_tsp(&big);
    assert_eq!(big_tour.len(), 17, "bigTour={:?}", big_tour);
    assert_eq!(big_tour[0], 0, "bigTour={:?}", big_tour);
    let mut seen = [false; 17];
    for &n in &big_tour {
        seen[n] = true;
    }
    assert_eq!(seen.iter().filter(|&&v| v).count(), 17, "bigTour={:?}", big_tour);
    let nn_cost = path_cost(&big, &nearest_neighbour_from(&big, 0));
    let got = path_cost(&big, &big_tour);
    assert!(
        got <= nn_cost + 1e-9,
        "Or-opt ухудшил NN: {} > {}",
        got,
        nn_cost
    );
}

#[test]
fn test_optimize_order_prioritizes_org() {
    // Два останова на одной линии: дом ближе к старту, организация дальше.
    // Оптимизатор должен поставить организацию первой, несмотря на лишний пробег.
    let d = line_matrix(&[0.0, 1.0, 2.0, 0.0]);
    let sw = [StopEval { org: false }, StopEval { org: true }];
    let base = [0usize, 1];
    let base_cost = eval_order(&base, &d, &sw);
    let opt = optimize_order(&base, &d, &sw);
    let opt_cost = eval_order(&opt, &d, &sw);
    assert!(
        opt_cost < base_cost,
        "оптимизация не улучшила штраф: base={} opt={} ({:?})",
        base_cost,
        opt_cost,
        opt
    );
    assert_eq!(opt[0], 1, "организация должна идти первой: {:?}", opt);
}

// ---------- кэш геокодера ----------

#[test]
fn test_geo_cache() {
    let p = Point {
        lat: 48.1,
        lon: 37.9,
        label: "Ленина 1".into(),
        confident: true,
        ..Point::default()
    };
    let mem = MemoryGeoCache::new();
    mem.put("ленина 1", &p);
    let got = mem.get("ленина 1").expect("должно быть в кэше");
    assert_eq!(got.lat, 48.1);
    assert_eq!(got.lon, 37.9);
    assert_eq!(got.label, "Ленина 1");
    assert!(got.confident);
    assert!(mem.get("нет такого").is_none());

    let sq = SqliteGeoCache::open_in_memory().unwrap();
    sq.put("ленина 1", &p);
    let got = sq.get("ленина 1").expect("должно быть в SQLite кэше");
    assert_eq!(got.lat, 48.1);
    assert_eq!(got.lon, 37.9);
    assert_eq!(got.label, "Ленина 1");
    assert!(got.confident);
    assert!(sq.get("нет такого").is_none());
}

// ---------- время ----------

#[test]
fn test_parse_and_format_hm() {
    assert_eq!(parse_hm("09:30"), Some(9 * 3600 + 30 * 60));
    assert_eq!(parse_hm("9"), Some(9 * 3600));
    assert_eq!(parse_hm("25:00"), None);
    assert_eq!(format_hm((9 * 3600 + 5 * 60) as f64), "09:05");
}

// ---------- JSON-модели и хелперы ----------

#[test]
fn test_plan_request_json_and_input() {
    let json = r#"{
        "date": " 2026-12-19 ",
        "courierId": " c1 ",
        "start": " Склад ",
        "end": "",
        "load": 10,
        "city": " Киров ",
        "orderIds": ["o1"],
        "startTime": "09:00",
        "remaining": [{"id":"o1","address":"Ленина 1","qty":2,"isOrg":true}],
        "groupRadius": 5000
    }"#;
    let req = parse_plan_request(json).unwrap();
    assert_eq!(req.date, " 2026-12-19 ");
    assert_eq!(req.load, 10);
    assert_eq!(req.order_ids, vec!["o1"]);
    assert!(req.remaining[0].is_org);
    assert_eq!(req.remaining[0].qty, 2);
    assert_eq!(req.group_radius, Some(5000));
    let input = req.into_plan_input(vec![PlanOrder {
        id: "loaded".into(),
        address: "Дом 5".into(),
        ..PlanOrder::default()
    }]);
    assert_eq!(input.orders.len(), 1);
    assert_eq!(input.orders[0].id, "o1", "remaining имеет приоритет");
    assert_eq!(input.start, "Склад");
    assert_eq!(input.city, "Киров");
    assert_eq!(input.group_radius, Some(1000.0), "радиус ограничен 1000");

    let req2 = parse_plan_request(r#"{"load":3}"#).unwrap();
    let input2 = req2.into_plan_input(vec![PlanOrder {
        id: "loaded".into(),
        address: "Дом 5".into(),
        ..PlanOrder::default()
    }]);
    assert_eq!(input2.orders[0].id, "loaded");
    assert_eq!(input2.group_radius, None);
    assert_eq!(clamp_radius(-5.0), 0.0);
    assert_eq!(clamp_radius(250.0), 250.0);
    assert_eq!(clamp_radius(2000.0), 1000.0);
}

#[test]
fn test_result_json_serialization() {
    let res = PlanResult {
        ok: true,
        ..PlanResult::default()
    };
    let json = serialize_plan_result(&res).unwrap();
    assert!(json.contains("\"totalTime\":0"), "json={}", json);
    assert!(json.contains("\"rows\":[]"), "json={}", json);
    assert!(json.contains("\"remaining\":[]"), "json={}", json);
    assert!(json.contains("\"geometry\":[]"), "json={}", json);
    let back: PlanResult = serde_json::from_str(&json).unwrap();
    assert_eq!(back, res);
    let pretty = serialize_plan_result_pretty(&res).unwrap();
    assert!(pretty.contains('\n'));

    let row = PlanRow {
        leg_duration: 600.0,
        leg_distance: 1200.0,
        same_visit: true,
        is_org: true,
        eta: "09:05".into(),
        ..PlanRow::default()
    };
    let s = serde_json::to_string(&row).unwrap();
    assert!(s.contains("\"legDuration\":600"), "s={}", s);
    assert!(s.contains("\"legDistance\":1200"), "s={}", s);
    assert!(s.contains("\"sameVisit\":true"), "s={}", s);
    assert!(s.contains("\"isOrg\":true"), "s={}", s);
    assert!(s.contains("\"eta\":\"09:05\""), "s={}", s);

    let pt = Point {
        lat: 1.0,
        lon: 2.0,
        label: "x".into(),
        confident: false,
        ..Point::default()
    };
    let s = serde_json::to_string(&pt).unwrap();
    assert!(!s.contains("confident"), "s={}", s);
    assert!(!s.contains("city"), "s={}", s);
}

#[test]
fn test_city_matches_and_geo_key() {
    assert!(city_matches("", "Киров"));
    assert!(city_matches("Киров", ""));
    assert!(city_matches("Киров", "киров"));
    assert!(city_matches("город Киров", "Киров"));
    assert!(!city_matches("Москва", "Киров"));
    assert_eq!(normalize_geo_key("  Ленина   Ёжик "), "ленина ежик");
}
