use std::collections::HashMap;
use std::time::Duration;

use super::models::*;
use super::nearby::{keep_named_groups_together, named_stop_groups, same_stop_seq, NEARBY_SAME_NAME_METERS};
use super::osrm;
use super::positioned::has_order_positions;
use super::service::{cluster_entries, group_stops, meters_between, resolve_err, AddressCluster};
use super::settings::clamp_group_radius;
use super::{Entry, Resolved, RouteSort, Stop};

pub(crate) fn plan_entries(orders: &[PlanOrder]) -> Vec<Entry> {
    let mut entries = Vec::with_capacity(orders.len());
    for o in orders {
        let addr = o.address.trim();
        if addr.is_empty() {
            continue;
        }
        let qty = if o.qty <= 0 { 1 } else { o.qty };
        let number = if o.number.is_empty() {
            o.index.to_string()
        } else {
            o.number.clone()
        };
        entries.push(Entry {
            row: Row {
                index: o.index,
                position: o.position,
                address: addr.to_string(),
                qty,
                empty: false,
            },
            number,
            extra: o.extra,
            ..Default::default()
        });
    }
    entries
}

pub(crate) fn stop_qty(st: &Stop, entries: &[Entry]) -> i32 {
    let mut q = 0;
    for &ei in &st.entries {
        q += entries[ei].row.qty;
    }
    q
}

pub(crate) fn remaining_orders(stops: &[Stop], entries: &[Entry], included: &[bool]) -> Vec<PlanOrder> {
    let mut out = Vec::new();
    for (si, st) in stops.iter().enumerate() {
        if included[si] {
            continue;
        }
        for &ei in &st.entries {
            let e = &entries[ei];
            out.push(PlanOrder {
                address: e.row.address.clone(),
                qty: e.row.qty,
                number: e.number.clone(),
                index: e.row.index,
                extra: e.extra,
                position: e.row.position,
            });
        }
    }
    out
}

// majorityCountryCode returns the country code shared by at least half of the
// resolved points, or "" when the list has no clear country.
pub(crate) fn majority_country_code(res: &[Resolved]) -> String {
    let mut counts: HashMap<String, i32> = HashMap::new();
    for r in res {
        if let Some(p) = &r.point {
            if !p.country_code.is_empty() {
                *counts.entry(p.country_code.to_lowercase()).or_insert(0) += 1;
            }
        }
    }
    let mut majority = String::new();
    let mut best = 0;
    for (cc, n) in counts {
        if n > best {
            majority = cc;
            best = n;
        }
    }
    if majority.is_empty() || best * 2 < res.len() as i32 {
        return String::new();
    }
    majority
}

impl RouteSort {
    // alignClusterCountries re-resolves points that landed in another country
    // than the majority of the list.
    async fn align_cluster_countries(
        &self,
        clusters: &[AddressCluster],
        res: &mut [Resolved],
        overrides: &HashMap<String, String>,
        city: &str,
    ) {
        let majority = majority_country_code(res);
        if majority.is_empty() {
            return;
        }
        for i in 0..res.len() {
            let need = match &res[i].point {
                Some(p) => {
                    !p.country_code.is_empty() && !p.country_code.eq_ignore_ascii_case(&majority)
                }
                None => false,
            };
            if !need {
                continue;
            }
            let r = self
                .resolve(&clusters[i].rep, Some(overrides), city, &majority)
                .await;
            if r.err.is_none() {
                if let Some(p) = &r.point {
                    if p.country_code.eq_ignore_ascii_case(&majority) {
                        res[i] = r;
                    }
                }
            }
        }
    }

    // resolveRunEnds resolves the run start and finish addresses.
    pub(crate) async fn resolve_run_ends(
        &self,
        req: &PlanRequest,
        city: &str,
        clarify_rows: &[SortRow],
        clarify_msg: &str,
    ) -> Result<(Resolved, Resolved), PlanResult> {
        let start_res = self.resolve(&req.start, None, city, "").await;
        if start_res.err.is_some() || start_res.point.is_none() {
            return Err(PlanResult {
                message: format!(
                    "Не удалось найти начало рейса: {}",
                    resolve_err(&start_res.err)
                ),
                ..Default::default()
            });
        }
        if !start_res.point.as_ref().unwrap().confident {
            let label = start_res.point.as_ref().unwrap().label.clone();
            return Err(PlanResult {
                rows: clarify_rows.to_vec(),
                message: format!("Уточни начало рейса: нашли неточно «{}»{}", label, clarify_msg),
                ..Default::default()
            });
        }
        let mut end_res = start_res.clone();
        if !req.end.trim().is_empty() {
            end_res = self.resolve(&req.end, None, city, "").await;
            if end_res.err.is_some() || end_res.point.is_none() {
                return Err(PlanResult {
                    message: format!(
                        "Не удалось найти конец рейса: {}",
                        resolve_err(&end_res.err)
                    ),
                    ..Default::default()
                });
            }
            if !end_res.point.as_ref().unwrap().confident {
                let label = end_res.point.as_ref().unwrap().label.clone();
                return Err(PlanResult {
                    rows: clarify_rows.to_vec(),
                    message: format!("Уточни конец рейса: нашли неточно «{}»{}", label, clarify_msg),
                    ..Default::default()
                });
            }
        }
        Ok((start_res, end_res))
    }

    // PlanRun assigns as many orders as fit into one run and returns the rest.
    pub async fn plan_run(&self, req: serde_json::Value) -> serde_json::Value {
        let req: PlanRequest = serde_json::from_value(req).unwrap_or_default();
        let result = match tokio::time::timeout(Duration::from_secs(240), self.plan_run_inner(req))
            .await
        {
            Ok(r) => r,
            Err(_) => PlanResult {
                message: "Время ожидания истекло".to_string(),
                ..Default::default()
            },
        };
        serde_json::to_value(result).unwrap_or(serde_json::Value::Null)
    }

    async fn plan_run_inner(&self, req: PlanRequest) -> PlanResult {
        let _op = self.op.lock().await;
        if req.load <= 0 {
            return PlanResult {
                message: "Укажи, сколько бутылей берём в рейс".to_string(),
                ..Default::default()
            };
        }
        let mut entries = plan_entries(&req.orders);
        if entries.is_empty() {
            return PlanResult {
                message: "Список адресов пуст".to_string(),
                ..Default::default()
            };
        }
        let city = req.city.trim().to_string();

        let clusters = cluster_entries(&entries, &req.overrides);
        let mut cluster_res = self.resolve_clusters(&clusters, &req.overrides, &city).await;
        self.align_cluster_countries(&clusters, &mut cluster_res, &req.overrides, &city)
            .await;
        for ci in 0..clusters.len() {
            for &m in &clusters[ci].members {
                entries[m].res = cluster_res[ci].clone();
            }
        }

        let majority_cc = majority_country_code(&cluster_res);
        let mut clarify_rows: Vec<SortRow> = Vec::new();
        let mut clarify = 0i32;
        for ci in 0..clusters.len() {
            let r = &cluster_res[ci];
            let note = match &r.point {
                None => "Не найден — уточни адрес".to_string(),
                Some(p) => {
                    if !p.confident {
                        let mut label = p.label.clone();
                        if label.is_empty() {
                            label = clusters[ci].rep.clone();
                        }
                        format!("Нашли неточно: {} — уточни точный адрес", label)
                    } else if !majority_cc.is_empty()
                        && !p.country_code.is_empty()
                        && !p.country_code.eq_ignore_ascii_case(&majority_cc)
                    {
                        let mut label = p.label.clone();
                        if label.is_empty() {
                            label = clusters[ci].rep.clone();
                        }
                        format!("Нашли в другой стране: {} — уточни точный адрес", label)
                    } else {
                        continue;
                    }
                }
            };
            for &m in &clusters[ci].members {
                entries[m].status = "clarify".to_string();
                entries[m].note = note.clone();
                let e = &entries[m];
                let mut row = SortRow {
                    number: e.number.clone(),
                    index: e.row.index,
                    extra: e.extra,
                    address: e.row.address.clone(),
                    query: e.res.query.clone(),
                    qty: e.row.qty,
                    status: "clarify".to_string(),
                    note: note.clone(),
                    ..Default::default()
                };
                if let Some(p) = &e.res.point {
                    row.lat = p.lat;
                    row.lon = p.lon;
                    row.label = p.label.clone();
                }
                clarify_rows.push(row);
                clarify += 1;
            }
        }
        let clarify_msg = if clarify > 0 {
            format!(
                " Не найдено точно: {} адрес(ов) — уточни их и пересчитай рейс.",
                clarify
            )
        } else {
            String::new()
        };

        let radius = req
            .group_radius
            .map(clamp_group_radius)
            .unwrap_or_else(|| self.state.lock().map(|s| s.group_radius).unwrap_or(100));
        if has_order_positions(&entries) {
            return self
                .plan_positioned_run(&req, entries, clarify_rows, &clarify_msg, &city, radius)
                .await;
        }

        let stops = group_stops(&entries, radius as f64);
        if stops.is_empty() {
            if !clarify_rows.is_empty() {
                return PlanResult {
                    rows: clarify_rows,
                    message: clarify_msg.trim().to_string(),
                    ..Default::default()
                };
            }
            return PlanResult {
                message: "Список адресов пуст".to_string(),
                ..Default::default()
            };
        }

        let (start_res, end_res) = match self
            .resolve_run_ends(&req, &city, &clarify_rows, &clarify_msg)
            .await
        {
            Ok(v) => v,
            Err(fail) => return fail,
        };
        let start_point = start_res.point.clone().unwrap();
        let end_point = end_res.point.clone().unwrap();

        let capacity = req.load;
        let mut in_set = vec![false; stops.len()];
        let mut oversized: Vec<String> = Vec::new();
        let mut oversized_stop = vec![false; stops.len()];
        for si in 0..stops.len() {
            let q = stop_qty(&stops[si], &entries);
            if q > capacity {
                oversized_stop[si] = true;
                let mut label = stops[si].point.label.clone();
                if label.is_empty() {
                    label = entries[stops[si].entries[0]].row.address.clone();
                }
                oversized.push(format!("{} ({} бут.)", label, q));
            }
        }
        let group_of = named_stop_groups(&stops, &entries, NEARBY_SAME_NAME_METERS);
        struct Cand {
            stops: Vec<usize>,
            qty: i32,
            cost: f64,
        }
        let mut cands: Vec<Cand> = Vec::with_capacity(stops.len());
        for g in &group_of {
            let mut members: Vec<usize> = Vec::with_capacity(g.len());
            let mut gq = 0;
            for &si in g {
                if oversized_stop[si] {
                    continue;
                }
                members.push(si);
                gq += stop_qty(&stops[si], &entries);
            }
            if members.is_empty() {
                continue;
            }
            if gq <= capacity {
                let mut cost = meters_between(&start_point, &stops[members[0]].point);
                for &si in &members[1..] {
                    let d = meters_between(&start_point, &stops[si].point);
                    if d < cost {
                        cost = d;
                    }
                }
                cands.push(Cand {
                    stops: members,
                    qty: gq,
                    cost,
                });
                continue;
            }
            for &si in &members {
                let q = stop_qty(&stops[si], &entries);
                cands.push(Cand {
                    stops: vec![si],
                    qty: q,
                    cost: meters_between(&start_point, &stops[si].point),
                });
            }
        }
        cands.sort_by(|a, b| {
            b.cost
                .partial_cmp(&a.cost)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let mut used = 0;
        let mut included: Vec<usize> = Vec::with_capacity(cands.len());
        for c in &cands {
            if used + c.qty <= capacity {
                for &si in &c.stops {
                    included.push(si);
                    in_set[si] = true;
                }
                used += c.qty;
            }
        }

        let oversized_note = if oversized.is_empty() {
            String::new()
        } else {
            format!(" Больше загрузки: {}.", oversized.join(", "))
        };

        if included.is_empty() {
            return PlanResult {
                start: start_res.point.clone(),
                end: end_res.point.clone(),
                remaining: remaining_orders(&stops, &entries, &in_set),
                message: format!(
                    "В рейс на {} бутылей не влезло ни одного адреса{}",
                    capacity, oversized_note
                ),
                ..Default::default()
            };
        }

        let mut points: Vec<Point> = Vec::with_capacity(included.len() + 2);
        points.push(start_point.clone());
        for &si in &included {
            points.push(stops[si].point.clone());
        }
        points.push(end_point.clone());

        let mut order: Vec<i32>;
        let mut legs: Vec<osrm::Leg> = Vec::new();
        let mut geometry: Vec<LatLng> = Vec::new();
        let mut trip_note = String::new();
        match self.osrm.find_trip(&points, false, "first", "last").await {
            Ok(trip) => {
                order = trip.order;
                legs = trip.legs;
                geometry = trip.geometry;
            }
            Err(e) => {
                trip_note = format!("Порядок без оптимизации: {}", e);
                order = (0..points.len() as i32).collect();
                match self.osrm.build_route(&points).await {
                    Ok(route) => {
                        legs = route.legs;
                        geometry = route.geometry;
                    }
                    Err(re) => {
                        trip_note.push_str(&format!("; маршрут недоступен: {}", re));
                    }
                }
            }
        }

        let mut seq: Vec<usize> = Vec::with_capacity(included.len());
        for &pos in &order {
            if pos > 0 && pos < points.len() as i32 - 1 {
                seq.push(included[(pos - 1) as usize]);
            }
        }
        let grouped = keep_named_groups_together(&seq, &group_of);
        if !same_stop_seq(&seq, &grouped) {
            let mut pos_included: HashMap<usize, usize> = HashMap::new();
            for (i, &si) in included.iter().enumerate() {
                pos_included.insert(si, i + 1);
            }
            let mut new_order: Vec<i32> = Vec::with_capacity(points.len());
            new_order.push(0);
            for &si in &grouped {
                new_order.push(pos_included.get(&si).copied().unwrap_or(0) as i32);
            }
            new_order.push(points.len() as i32 - 1);
            let route_pts: Vec<Point> = new_order
                .iter()
                .map(|&pos| points[pos as usize].clone())
                .collect();
            match self.osrm.build_route(&route_pts).await {
                Ok(route) => {
                    order = new_order;
                    legs = route.legs;
                    geometry = route.geometry;
                }
                Err(e) => {
                    trip_note.push_str(&format!(" Не удалось перестроить маршрут: {}", e));
                }
            }
        }

        let mut result = PlanResult {
            start: start_res.point.clone(),
            end: end_res.point.clone(),
            remaining: remaining_orders(&stops, &entries, &in_set),
            geometry,
            ..Default::default()
        };
        for leg in &legs {
            result.total_time += leg.duration;
            result.total_dist += leg.distance;
        }

        for (rp, &pos) in order.iter().enumerate() {
            if pos <= 0 || pos >= points.len() as i32 - 1 {
                continue;
            }
            let si = included[(pos - 1) as usize];
            let st = &stops[si];
            let mut leg_dur = 0.0;
            let mut leg_dist = 0.0;
            if rp >= 1 && rp - 1 < legs.len() {
                let l = &legs[rp - 1];
                leg_dur = l.duration;
                leg_dist = l.distance;
            }
            for (j, &ei) in st.entries.iter().enumerate() {
                let e = &entries[ei];
                let mut row = SortRow {
                    number: e.number.clone(),
                    index: e.row.index,
                    extra: e.extra,
                    address: e.row.address.clone(),
                    query: e.res.query.clone(),
                    qty: e.row.qty,
                    status: "ok".to_string(),
                    ..Default::default()
                };
                if let Some(p) = &e.res.point {
                    row.lat = p.lat;
                    row.lon = p.lon;
                    row.label = p.label.clone();
                }
                if j == 0 {
                    row.leg_duration = leg_dur;
                    row.leg_distance = leg_dist;
                } else {
                    row.same_visit = true;
                }
                result.rows.push(row);
            }
        }
        result.rows.extend(clarify_rows);

        if !result.remaining.is_empty() {
            let n = result.remaining.len();
            let left: i32 = result.remaining.iter().map(|o| o.qty).sum();
            result.message = format!(
                "{} Осталось: {} адресов, {} бутылей.",
                result.message, n, left
            )
            .trim()
            .to_string();
        }
        if !oversized_note.is_empty() {
            result.message = format!("{}{}", result.message, oversized_note)
                .trim()
                .to_string();
        }
        if !clarify_msg.is_empty() {
            result.message = format!("{}{}", result.message, clarify_msg)
                .trim()
                .to_string();
        }
        if !trip_note.is_empty() {
            result.message = format!("{} {}", result.message, trip_note)
                .trim()
                .to_string();
        }
        result
    }

    // ReorderRun rebuilds a run for the order the user arranged by hand.
    pub async fn reorder_run(&self, req: serde_json::Value) -> serde_json::Value {
        let req: ReorderRequest = serde_json::from_value(req).unwrap_or_default();
        let result =
            match tokio::time::timeout(Duration::from_secs(120), self.reorder_run_inner(req)).await
            {
                Ok(r) => r,
                Err(_) => PlanResult {
                    message: "Время ожидания истекло".to_string(),
                    ..Default::default()
                },
            };
        serde_json::to_value(result).unwrap_or(serde_json::Value::Null)
    }

    async fn reorder_run_inner(&self, req: ReorderRequest) -> PlanResult {
        let _op = self.op.lock().await;
        let mut routed: Vec<SortRow> = Vec::new();
        let mut clarify: Vec<SortRow> = Vec::new();
        for r in req.rows {
            if r.status == "clarify" {
                clarify.push(r);
            } else {
                routed.push(r);
            }
        }
        if routed.is_empty() {
            return PlanResult {
                rows: clarify,
                message: "В рейсе нет адресов для маршрута".to_string(),
                ..Default::default()
            };
        }
        let city = req.city.trim().to_string();
        let start_res = self.resolve(&req.start, None, &city, "").await;
        if start_res.err.is_some() || start_res.point.is_none() {
            let mut rows = routed;
            rows.extend(clarify);
            return PlanResult {
                rows,
                message: format!(
                    "Не удалось найти начало рейса: {}",
                    resolve_err(&start_res.err)
                ),
                ..Default::default()
            };
        }
        let mut end_res = start_res.clone();
        if !req.end.trim().is_empty() {
            end_res = self.resolve(&req.end, None, &city, "").await;
            if end_res.err.is_some() || end_res.point.is_none() {
                let mut rows = routed;
                rows.extend(clarify);
                return PlanResult {
                    rows,
                    message: format!(
                        "Не удалось найти конец рейса: {}",
                        resolve_err(&end_res.err)
                    ),
                    ..Default::default()
                };
            }
        }
        let mut res = PlanResult {
            start: start_res.point.clone(),
            end: end_res.point.clone(),
            ..Default::default()
        };
        let radius = req
            .group_radius
            .map(clamp_group_radius)
            .unwrap_or_else(|| self.state.lock().map(|s| s.group_radius).unwrap_or(100));
        let limit = radius as f64;

        struct RStop {
            point: Point,
            rows: Vec<SortRow>,
        }
        let mut stops: Vec<RStop> = Vec::with_capacity(routed.len());
        for row in routed {
            let p = Point {
                lat: row.lat,
                lon: row.lon,
                label: row.label.clone(),
                ..Default::default()
            };
            let merge = stops
                .last()
                .map_or(false, |s| meters_between(&s.point, &p) <= limit);
            if merge {
                if let Some(last) = stops.last_mut() {
                    last.rows.push(row);
                }
            } else {
                stops.push(RStop {
                    point: p,
                    rows: vec![row],
                });
            }
        }

        let mut points: Vec<Point> = Vec::with_capacity(stops.len() + 2);
        points.push(start_res.point.clone().unwrap());
        for st in &stops {
            points.push(st.point.clone());
        }
        points.push(end_res.point.clone().unwrap());

        let route_res = self.osrm.build_route(&points).await;
        for (si, st) in stops.iter().enumerate() {
            let mut leg_dur = 0.0;
            let mut leg_dist = 0.0;
            if let Ok(route) = &route_res {
                if si < route.legs.len() {
                    leg_dur = route.legs[si].duration;
                    leg_dist = route.legs[si].distance;
                }
            }
            for (j, row) in st.rows.iter().enumerate() {
                let mut row = row.clone();
                row.leg_duration = 0.0;
                row.leg_distance = 0.0;
                row.same_visit = j > 0;
                if j == 0 {
                    row.leg_duration = leg_dur;
                    row.leg_distance = leg_dist;
                }
                res.rows.push(row);
            }
        }
        match route_res {
            Ok(route) => {
                res.geometry = route.geometry;
                for i in 0..route.legs.len() {
                    if i <= stops.len() {
                        res.total_time += route.legs[i].duration;
                        res.total_dist += route.legs[i].distance;
                    }
                }
            }
            Err(e) => {
                res.message = format!("Маршрут по дорогам недоступен: {}", e);
            }
        }
        res.rows.extend(clarify);
        res
    }
}
