use std::collections::HashSet;

use crate::address::{
    address_score, meters_between, query_variants, same_address_text, with_city,
};
use crate::geo::{GeoClient, GeoError, GeoResolver};
use crate::models::{LatLng, Leg, PlanInput, PlanOrder, PlanResult, PlanRow, Point};
use crate::osrm::{OsrmClient, RouteRouter};
use crate::tsp::{format_hm, optimize_order, parse_hm, solve_path_tsp, StopEval};

const DEFAULT_SERVICE_MIN: i32 = 10;
const DEFAULT_RADIUS: f64 = 100.0;

const OVERLOAD_NOTE: &str = "больше загрузки";

struct PlanEntry {
    order: PlanOrder,
    qty: i32,
    number: String,
    query: String,
    point: Option<Point>,
    status: String,
    note: String,
}

struct AddressCluster {
    members: Vec<usize>,
    rep: String,
}

struct PlanStop {
    point: Point,
    entries: Vec<usize>,
    qty: i32,
}

struct CandStop {
    point: Point,
    entries: Vec<usize>,
    qty: i32,
    cost: f64,
}

/// Строит один рейс: геокодинг, группировка, отбор по загрузке, порядок
/// объезда с учётом приоритета организаций.
pub struct RoutePlanner<G = GeoClient, R = OsrmClient> {
    pub geo: Option<G>,
    pub router: Option<R>,
    pub service_min: i32,
    pub group_radius: f64,
}

impl<G: GeoResolver, R: RouteRouter> RoutePlanner<G, R> {
    pub fn new(geo: Option<G>, router: Option<R>) -> Self {
        Self {
            geo,
            router,
            service_min: DEFAULT_SERVICE_MIN,
            group_radius: DEFAULT_RADIUS,
        }
    }

    pub fn with_service_min(mut self, service_min: i32) -> Self {
        self.service_min = service_min;
        self
    }

    pub fn with_group_radius(mut self, group_radius: f64) -> Self {
        self.group_radius = group_radius;
        self
    }

    /// Строит один рейс и возвращает остаток заказов для следующего вызова.
    pub async fn plan(&self, input: PlanInput) -> PlanResult {
        if input.load <= 0 {
            return fail_plan("Укажи, сколько бутылей берём в рейс");
        }
        let mut entries: Vec<PlanEntry> = Vec::with_capacity(input.orders.len());
        for (i, o) in input.orders.iter().enumerate() {
            let addr = o.address.trim();
            if addr.is_empty() {
                continue;
            }
            let qty = if o.qty <= 0 { 1 } else { o.qty };
            let number = if o.number.is_empty() {
                (i + 1).to_string()
            } else {
                o.number.clone()
            };
            entries.push(PlanEntry {
                order: o.clone(),
                qty,
                number,
                query: String::new(),
                point: None,
                status: "ok".to_string(),
                note: String::new(),
            });
        }
        if entries.is_empty() {
            return fail_plan("Список адресов пуст");
        }
        let city = input.city.trim().to_string();
        let service_min = if self.service_min <= 0 {
            DEFAULT_SERVICE_MIN
        } else {
            self.service_min
        };
        let service_sec = (service_min * 60) as f64;
        let radius = input.group_radius.unwrap_or(self.group_radius);
        let radius = if radius <= 0.0 {
            DEFAULT_RADIUS
        } else {
            radius
        };
        let start_sec = parse_hm(&input.start_time).unwrap_or(9 * 60 * 60);

        // 1. Кластеризация похожих адресов до геокодинга.
        let clusters = cluster_entries(&entries);
        for cl in &clusters {
            let (pt, query, _err) = self.resolve(&cl.rep, &city).await;
            for &m in &cl.members {
                entries[m].point = pt.clone();
                entries[m].query = query.clone();
            }
        }

        // 2. Неуверенные и ненайденные адреса не маршрутизируем — в «уточнить».
        let mut clarify_rows: Vec<PlanRow> = Vec::new();
        let mut clarify_count = 0usize;
        for e in entries.iter_mut() {
            if e.point.is_none() {
                e.status = "clarify".to_string();
                e.note = "не найден — уточни адрес".to_string();
            } else if e.point.as_ref().is_some_and(|pt| !pt.confident) {
                let label = e
                    .point
                    .as_ref()
                    .map(|pt| pt.label.clone())
                    .unwrap_or_default();
                let label = if label.is_empty() {
                    e.order.address.clone()
                } else {
                    label
                };
                e.status = "clarify".to_string();
                e.note = format!("нашли неточно: {} — уточни точный адрес", label);
            }
            if e.status != "clarify" {
                continue;
            }
            let mut row = PlanRow {
                id: e.order.id.clone(),
                number: e.number.clone(),
                address: e.order.address.clone(),
                query: e.query.clone(),
                qty: e.qty,
                status: "clarify".to_string(),
                note: e.note.clone(),
                is_org: e.order.is_org,
                ..PlanRow::default()
            };
            if let Some(pt) = &e.point {
                row.lat = pt.lat;
                row.lon = pt.lon;
                row.label = pt.label.clone();
            }
            clarify_rows.push(row);
            clarify_count += 1;
        }
        let clarify_msg = if clarify_count > 0 {
            format!(
                " Не найдено точно: {} адрес(ов) — уточни их и пересчитай рейс.",
                clarify_count
            )
        } else {
            String::new()
        };

        // 3. Точки ближе радиуса — один останов.
        let stops = group_plan_stops(&entries, radius);

        // 4. Начало и конец рейса.
        let (start_opt, _q, start_err) = self.resolve(input.start.trim(), &city).await;
        let Some(start_pt) = start_opt else {
            return fail_with_rows(
                format!(
                    "Не удалось найти начало рейса: {}{}",
                    resolve_err_text(start_err.as_ref()),
                    clarify_msg
                ),
                clarify_rows,
            );
        };
        if !start_pt.confident {
            return fail_with_rows(
                format!("Уточни начало рейса: нашли неточно «{}»{}", start_pt.label, clarify_msg),
                clarify_rows,
            );
        }
        let mut end_pt = start_pt.clone();
        if !input.end.trim().is_empty() {
            let (end_opt, _q, end_err) = self.resolve(input.end.trim(), &city).await;
            let Some(ep) = end_opt else {
                return fail_with_rows(
                    format!(
                        "Не удалось найти конец рейса: {}{}",
                        resolve_err_text(end_err.as_ref()),
                        clarify_msg
                    ),
                    clarify_rows,
                );
            };
            if !ep.confident {
                return fail_with_rows(
                    format!("Уточни конец рейса: нашли неточно «{}»{}", ep.label, clarify_msg),
                    clarify_rows,
                );
            }
            end_pt = ep;
        }

        // 5. Отбор остановов в рейс по удалённости от старта, пока хватает загрузки.
        let capacity = input.load;
        let mut oversized: Vec<String> = Vec::new();
        let mut oversized_entries: HashSet<usize> = HashSet::new();
        let mut cands: Vec<CandStop> = Vec::with_capacity(stops.len());
        for st in &stops {
            if st.qty <= capacity {
                cands.push(CandStop {
                    cost: meters_between(&start_pt, &st.point),
                    point: st.point.clone(),
                    entries: st.entries.clone(),
                    qty: st.qty,
                });
                continue;
            }
            // Группа не влезает целиком — делим её по заказам.
            for &ei in &st.entries {
                let q = entries[ei].qty;
                if q > capacity {
                    oversized_entries.insert(ei);
                    let pt_label = entries[ei]
                        .point
                        .as_ref()
                        .map(|p| p.label.as_str())
                        .unwrap_or("");
                    let label = if !pt_label.is_empty() {
                        pt_label.to_string()
                    } else {
                        entries[ei].order.address.clone()
                    };
                    oversized.push(format!("{} ({} бут.)", label, q));
                    continue;
                }
                let pt = entries[ei].point.clone().unwrap_or_default();
                cands.push(CandStop {
                    cost: meters_between(&start_pt, &pt),
                    point: pt,
                    entries: vec![ei],
                    qty: q,
                });
            }
        }
        cands.sort_by(|a, b| a.cost.partial_cmp(&b.cost).unwrap_or(std::cmp::Ordering::Equal));

        let mut used = 0;
        let mut selected: Vec<CandStop> = Vec::with_capacity(cands.len());
        let mut included_entry = vec![false; entries.len()];
        for c in cands {
            if used + c.qty <= capacity {
                used += c.qty;
                for &ei in &c.entries {
                    included_entry[ei] = true;
                }
                selected.push(c);
            }
        }

        let mut remaining: Vec<PlanOrder> = Vec::new();
        for i in 0..entries.len() {
            let e = &entries[i];
            if e.status == "clarify" || included_entry[i] {
                continue;
            }
            let mut o = e.order.clone();
            o.qty = e.qty;
            o.number = e.number.clone();
            if let Some(pt) = &e.point {
                o.lat = pt.lat;
                o.lon = pt.lon;
                o.label = pt.label.clone();
            }
            if oversized_entries.contains(&i) {
                o.status = "overload".to_string();
                o.note = OVERLOAD_NOTE.to_string();
            }
            remaining.push(o);
        }
        let oversized_note = if !oversized.is_empty() {
            format!(" Больше загрузки: {}.", oversized.join(", "))
        } else {
            String::new()
        };

        if selected.is_empty() {
            let msg = format!(
                "В рейс на {} бутылей не влезло ни одного адреса{}{}",
                capacity, oversized_note, clarify_msg
            );
            return PlanResult {
                ok: true,
                start: Some(start_pt),
                end: Some(end_pt),
                rows: clarify_rows,
                remaining,
                geometry: Vec::new(),
                message: msg.trim().to_string(),
                ..PlanResult::default()
            };
        }

        // 6. Маршрут по дорогам: /trip, иначе /table + TSP, геометрия /route.
        let m = selected.len();
        let mut points: Vec<Point> = Vec::with_capacity(m + 2);
        points.push(start_pt.clone());
        for st in &selected {
            points.push(st.point.clone());
        }
        points.push(end_pt.clone());
        let end_node = m + 1;

        let mut trip_order: Option<Vec<usize>> = None;
        let mut legs: Vec<Leg> = Vec::new();
        let mut geometry: Vec<LatLng> = Vec::new();
        let mut base_seq: Option<Vec<usize>> = None;
        let mut route_note = String::new();
        let mut trip_ok = false;
        let mut trip_err: Option<anyhow::Error> = None;
        let mut table_err: Option<anyhow::Error> = None;
        let mut dur: Option<Vec<Vec<f64>>> = None;

        if let Some(router) = self.router.as_ref() {
            match router.find_trip(&points, false, "first", "last").await {
                Ok(trip) if trip.order.len() == points.len() => {
                    let mut seq = Vec::with_capacity(m);
                    let mut valid = true;
                    for &pos in &trip.order {
                        if pos > 0 && pos < end_node {
                            seq.push(pos - 1);
                        }
                    }
                    if seq.len() != m {
                        valid = false;
                    }
                    if seq.iter().any(|&si| si >= m) {
                        valid = false;
                    }
                    if valid {
                        base_seq = Some(seq);
                        legs = trip.legs.clone();
                        geometry = trip.geometry.clone();
                        trip_order = Some(trip.order);
                        trip_ok = true;
                    }
                }
                Ok(_) => {}
                Err(e) => trip_err = Some(e),
            }

            match router.table_durations(&points).await {
                Ok(mat) if mat.len() == points.len() => {
                    let mut ok = true;
                    let mut clean: Vec<Vec<f64>> = Vec::with_capacity(mat.len());
                    for (i, mat_row) in mat.iter().enumerate() {
                        if mat_row.len() != points.len() {
                            ok = false;
                            break;
                        }
                        let mut row = mat_row.clone();
                        for (j, v) in row.iter_mut().enumerate() {
                            if i != j && *v <= 0.0 {
                                *v = 1e9;
                            }
                        }
                        clean.push(row);
                    }
                    if ok {
                        dur = Some(clean);
                    }
                }
                Ok(_) => {}
                Err(e) => table_err = Some(e),
            }
        } else {
            trip_err = Some(anyhow::anyhow!("маршрутизатор не настроен"));
        }

        if base_seq.is_none() {
            if let Some(d) = dur.as_ref() {
                let mut sub: Vec<Vec<f64>> = Vec::with_capacity(m + 1);
                for row in &d[..=m] {
                    sub.push(row[..=m].to_vec());
                }
                let tour = solve_path_tsp(&sub);
                let mut seq: Vec<usize> = tour
                    .into_iter()
                    .filter(|&ni| ni > 0)
                    .map(|ni| ni - 1)
                    .collect();
                if seq.len() != m {
                    seq = (0..m).collect();
                }
                base_seq = Some(seq);
            } else {
                if let Some(e) = &trip_err {
                    route_note = format!("Порядок без оптимизации: {}", e);
                }
                if let Some(e) = &table_err {
                    route_note.push_str(&format!("; матрица недоступна: {}", e));
                }
                base_seq = Some((0..m).collect());
            }
        }
        let base_seq = base_seq.unwrap_or_default();

        // 7. Приоритет организаций и локальный поиск порядка.
        let mut eval_stops: Vec<StopEval> = Vec::with_capacity(m);
        for st in &selected {
            let mut ev = StopEval::default();
            for &ei in &st.entries {
                if entries[ei].order.is_org {
                    ev.org = true;
                }
            }
            eval_stops.push(ev);
        }
        let final_seq: Vec<usize> = if let Some(d) = dur.as_ref() {
            optimize_order(&base_seq, d, &eval_stops)
        } else {
            base_seq.clone()
        };

        let mut final_nodes: Vec<usize> = Vec::with_capacity(m + 2);
        final_nodes.push(0);
        for &si in &final_seq {
            final_nodes.push(si + 1);
        }
        final_nodes.push(end_node);

        let same_as_trip = trip_ok && trip_order.as_deref() == Some(final_nodes.as_slice());
        let mut build_err: Option<anyhow::Error> = None;
        if !(same_as_trip && legs.len() == m + 1) {
            legs = Vec::new();
            geometry = Vec::new();
            if let Some(router) = self.router.as_ref() {
                let ordered: Vec<Point> =
                    final_nodes.iter().map(|&ni| points[ni].clone()).collect();
                match router.build_route(&ordered).await {
                    Ok(rt) if rt.legs.len() == m + 1 => {
                        legs = rt.legs;
                        geometry = rt.geometry;
                    }
                    Ok(_) => {}
                    Err(e) => build_err = Some(e),
                }
            }
            if legs.is_empty() {
                legs = vec![Leg::default(); m + 1];
                if let Some(d) = dur.as_ref() {
                    for i in 0..final_nodes.len().saturating_sub(1) {
                        let from = final_nodes[i];
                        let to = final_nodes[i + 1];
                        legs[i] = Leg {
                            duration: d[from][to],
                            distance: 0.0,
                        };
                    }
                }
                if let Some(e) = &build_err {
                    if !route_note.is_empty() {
                        route_note.push(' ');
                    }
                    route_note.push_str(&format!("Маршрут по дорогам недоступен: {}", e));
                }
            }
        }

        let mut total_time = 0.0;
        let mut total_dist = 0.0;
        for l in &legs {
            total_time += l.duration;
            total_dist += l.distance;
        }

        // 8. Строки в порядке объезда и ETA.
        let mut rows: Vec<PlanRow> = Vec::with_capacity(m + clarify_rows.len());
        let mut t = start_sec as f64;
        for (pos, &si) in final_seq.iter().enumerate() {
            let st = &selected[si];
            let leg = legs.get(pos).cloned().unwrap_or_default();
            t += leg.duration;
            let arrival = t;
            for (j, &ei) in st.entries.iter().enumerate() {
                let e = &entries[ei];
                let pt = e.point.clone().unwrap_or_default();
                let mut row = PlanRow {
                    id: e.order.id.clone(),
                    number: e.number.clone(),
                    address: e.order.address.clone(),
                    query: e.query.clone(),
                    qty: e.qty,
                    status: "ok".to_string(),
                    lat: pt.lat,
                    lon: pt.lon,
                    label: pt.label,
                    is_org: e.order.is_org,
                    eta: format_hm(arrival),
                    ..PlanRow::default()
                };
                if j == 0 {
                    row.leg_duration = leg.duration;
                    row.leg_distance = leg.distance;
                } else {
                    row.same_visit = true;
                }
                rows.push(row);
            }
            t = arrival + service_sec;
        }
        rows.extend(clarify_rows);

        let mut msg = String::new();
        if !remaining.is_empty() {
            let n = remaining.len();
            let left: i32 = remaining.iter().map(|o| o.qty).sum();
            msg = format!("Осталось: {} адресов, {} бутылей.", n, left);
        }
        let msg = [msg, oversized_note, clarify_msg, route_note]
            .join(" ")
            .trim()
            .to_string();

        PlanResult {
            ok: true,
            start: Some(start_pt),
            end: Some(end_pt),
            rows,
            remaining,
            total_time,
            total_dist,
            geometry,
            message: msg,
        }
    }

    async fn resolve(
        &self,
        addr: &str,
        city: &str,
    ) -> (Option<Point>, String, Option<GeoError>) {
        let addr = addr.trim();
        if addr.is_empty() {
            return (None, String::new(), Some(GeoError::NotFound));
        }
        let mut variants = query_variants(addr);
        let has_addr = variants
            .iter()
            .any(|v| v.to_lowercase() == addr.to_lowercase());
        if !has_addr {
            variants.insert(0, addr.to_string());
        }
        let first_query = with_city(&variants[0], city);
        let Some(geo) = self.geo.as_ref() else {
            return (None, first_query, Some(GeoError::NotFound));
        };
        let mut last_err: Option<GeoError> = None;
        for v in &variants {
            let q = with_city(v, city);
            match geo.resolve(&q, city).await {
                Ok(pt) => return (Some(pt), q, None),
                Err(e) => {
                    if e != GeoError::NotFound && last_err.is_none() {
                        last_err = Some(e);
                    }
                }
            }
        }
        (
            None,
            first_query,
            Some(last_err.unwrap_or(GeoError::NotFound)),
        )
    }
}

fn fail_plan(msg: &str) -> PlanResult {
    PlanResult {
        ok: false,
        message: msg.to_string(),
        ..PlanResult::default()
    }
}

fn fail_with_rows(msg: String, rows: Vec<PlanRow>) -> PlanResult {
    PlanResult {
        ok: false,
        rows,
        message: msg,
        ..PlanResult::default()
    }
}

fn resolve_err_text(err: Option<&GeoError>) -> String {
    match err {
        None => "адрес не найден".to_string(),
        Some(e) => e.to_string(),
    }
}

fn cluster_entries(entries: &[PlanEntry]) -> Vec<AddressCluster> {
    let mut cs: Vec<AddressCluster> = Vec::with_capacity(entries.len());
    for (i, e) in entries.iter().enumerate() {
        let addr = &e.order.address;
        let mut merged = false;
        for c in cs.iter_mut() {
            if same_address_text(&c.rep, addr) {
                c.members.push(i);
                if address_score(addr) > address_score(&c.rep) {
                    c.rep = addr.clone();
                }
                merged = true;
                break;
            }
        }
        if !merged {
            cs.push(AddressCluster {
                members: vec![i],
                rep: addr.clone(),
            });
        }
    }
    cs
}

fn group_plan_stops(entries: &[PlanEntry], radius: f64) -> Vec<PlanStop> {
    let mut stops: Vec<PlanStop> = Vec::with_capacity(entries.len());
    for (i, e) in entries.iter().enumerate() {
        if e.status != "ok" {
            continue;
        }
        let Some(pt) = e.point.as_ref() else {
            continue;
        };
        let mut merged = false;
        for st in stops.iter_mut() {
            if meters_between(&st.point, pt) <= radius {
                st.entries.push(i);
                st.qty += e.qty;
                merged = true;
                break;
            }
        }
        if !merged {
            stops.push(PlanStop {
                point: pt.clone(),
                entries: vec![i],
                qty: e.qty,
            });
        }
    }
    stops
}

/// Строит рейс со значениями по умолчанию для сервиса и радиуса группировки.
pub async fn plan_route<G: GeoResolver, R: RouteRouter>(
    input: PlanInput,
    geo: Option<G>,
    router: Option<R>,
) -> PlanResult {
    RoutePlanner::new(geo, router).plan(input).await
}

/// Сериализует результат планирования в JSON.
pub fn serialize_plan_result(result: &PlanResult) -> Result<String, serde_json::Error> {
    serde_json::to_string(result)
}

/// Сериализует результат планирования в читаемый JSON.
pub fn serialize_plan_result_pretty(result: &PlanResult) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(result)
}
