use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::task::JoinSet;

use super::address::{address_score, query_variants, same_address_text, suggest_query_variants};
use super::geocode::{city_matches, expected_city, GeocodeError};
use super::models::*;
use super::osrm;
use super::parser;
use super::settings::clamp_group_radius;
use super::store;
use super::tsp;
use super::{Entry, Resolved, RouteSort, ServiceState, Stop};

#[derive(Clone, Debug)]
pub(crate) struct ExtraItem {
    pub number: String,
    pub address: String,
}

#[derive(Clone, Debug)]
pub(crate) struct AddressCluster {
    pub members: Vec<usize>,
    pub rep: String,
}

fn eq_fold(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn contains_fold(ss: &[String], s: &str) -> bool {
    ss.iter().any(|v| eq_fold(v, s))
}

pub(crate) fn with_city(q: &str, city: &str) -> String {
    if city.is_empty() {
        return q.to_string();
    }
    if normalize_key(q).contains(&normalize_key(city)) {
        return q.to_string();
    }
    format!("{}, {}", q, city)
}

// numberExtras attaches extra addresses to source lines: the first address
// after line 10 becomes "10-2", the second "10-3".
pub(crate) fn number_extras(extras: &[Extra], total_lines: i32) -> Vec<ExtraItem> {
    let mut out = Vec::with_capacity(extras.len());
    let mut counts: HashMap<i32, i32> = HashMap::new();
    for ex in extras {
        let addr = ex.address.trim();
        if addr.is_empty() || ex.anchor < 1 || ex.anchor > total_lines {
            continue;
        }
        let c = counts.entry(ex.anchor).or_insert(0);
        *c += 1;
        out.push(ExtraItem {
            number: format!("{}-{}", ex.anchor, *c + 1),
            address: addr.to_string(),
        });
    }
    out
}

fn save_auto_synonym_arc(store: &Arc<Mutex<store::Store>>, pasted: &str, base: &str) {
    if let Ok(s) = store.lock() {
        if let Ok(Some(_)) = s.synonym(pasted) {
            return;
        }
        let _ = s.save_synonym(pasted, base);
    }
}

pub(crate) async fn resolve_with(
    store: Arc<Mutex<store::Store>>,
    geo: Arc<super::geocode::Client>,
    state: Arc<Mutex<ServiceState>>,
    pasted: &str,
    overrides: Option<&HashMap<String, String>>,
    city: &str,
    country_code: &str,
) -> Resolved {
    let mut base = pasted.to_string();
    let mut overridden = false;
    if let Some(ov) = overrides.and_then(|m| m.get(pasted)) {
        let t = ov.trim();
        if !t.is_empty() {
            base = t.to_string();
            overridden = true;
        }
    }
    if !overridden {
        if let Ok(s) = store.lock() {
            if let Ok(Some(syn)) = s.synonym(pasted) {
                base = syn;
            }
        }
    }

    let mut bases = query_variants(&base);
    if !contains_fold(&bases, base.trim()) {
        bases.insert(0, base.trim().to_string());
    }
    let queries: Vec<String> = bases.iter().map(|b| with_city(b, city)).collect();
    let expected = if city.is_empty() {
        expected_city(&queries[0])
    } else {
        city.to_string()
    };

    if country_code.is_empty() {
        for (i, q) in queries.iter().enumerate() {
            let hit = store
                .lock()
                .ok()
                .and_then(|s| s.cached_point(q).ok().flatten());
            if let Some(p) = hit {
                if city_matches(&p.city, &expected) {
                    if i > 0 && bases[i] != pasted {
                        save_auto_synonym_arc(&store, pasted, &bases[i]);
                    }
                    if let Ok(mut st) = state.lock() {
                        st.bias = Some(p.clone());
                    }
                    return Resolved {
                        query: q.clone(),
                        point: Some(p),
                        err: None,
                    };
                }
            }
        }
    }

    match geo.geocode_variants(&queries, city, country_code).await {
        Err(err) => Resolved {
            query: queries[0].clone(),
            point: None,
            err: Some(err),
        },
        Ok((p, mut idx)) => {
            if idx >= queries.len() {
                idx = 0;
            }
            let query = queries[idx].clone();
            if let Ok(s) = store.lock() {
                let _ = s.save_point(&query, &p);
            }
            if bases[idx] != pasted {
                save_auto_synonym_arc(&store, pasted, &bases[idx]);
            }
            if let Ok(mut st) = state.lock() {
                st.bias = Some(p.clone());
            }
            Resolved {
                query,
                point: Some(p),
                err: None,
            }
        }
    }
}

pub(crate) fn group_stops(entries: &[Entry], radius: f64) -> Vec<Stop> {
    let mut stops: Vec<Stop> = Vec::with_capacity(entries.len());
    for (i, e) in entries.iter().enumerate() {
        let p = match &e.res.point {
            Some(p) => p,
            None => continue,
        };
        if e.status == "clarify" {
            continue;
        }
        let mut merged = false;
        for st in stops.iter_mut() {
            if meters_between(&st.point, p) <= radius {
                st.entries.push(i);
                merged = true;
                break;
            }
        }
        if !merged {
            stops.push(Stop {
                point: p.clone(),
                entries: vec![i],
            });
        }
    }
    stops
}

// metersBetween is an equirectangular approximation, plenty accurate at the
// distances used for stop grouping.
pub(crate) fn meters_between(a: &Point, b: &Point) -> f64 {
    let dy = (b.lat - a.lat) * 110540.0;
    let dx = (b.lon - a.lon) * 111320.0 * (a.lat * std::f64::consts::PI / 180.0).cos();
    dx.hypot(dy)
}

// rotateToDepot moves the depot (node 0) to the front of a closed cycle.
pub(crate) fn rotate_to_depot(mut t: osrm::Trip) -> osrm::Trip {
    if t.order.is_empty() || t.order[0] == 0 {
        return t;
    }
    let mut k: Option<usize> = None;
    for (i, &n) in t.order.iter().enumerate() {
        if n == 0 {
            k = Some(i);
            break;
        }
    }
    let Some(k) = k else {
        return t;
    };
    if k == 0 {
        return t;
    }
    let mut ord = Vec::with_capacity(t.order.len());
    ord.extend_from_slice(&t.order[k..]);
    ord.extend_from_slice(&t.order[..k]);
    t.order = ord;
    if t.legs.len() == t.order.len() {
        let mut legs = Vec::with_capacity(t.legs.len());
        legs.extend_from_slice(&t.legs[k..]);
        legs.extend_from_slice(&t.legs[..k]);
        t.legs = legs;
    }
    t
}

// clusterEntries groups pasted addresses that describe the same place before
// geocoding.
pub(crate) fn cluster_entries(
    entries: &[Entry],
    overrides: &HashMap<String, String>,
) -> Vec<AddressCluster> {
    let mut cs: Vec<AddressCluster> = Vec::with_capacity(entries.len());
    for i in 0..entries.len() {
        let addr = &entries[i].row.address;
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
    for c in cs.iter_mut() {
        for &m in &c.members {
            if let Some(ov) = overrides.get(&entries[m].row.address) {
                let t = ov.trim();
                if !t.is_empty() {
                    c.rep = t.to_string();
                    break;
                }
            }
        }
    }
    cs
}

pub(crate) fn index_of(pts: &[Point], p: &Point) -> usize {
    for (i, q) in pts.iter().enumerate() {
        if q.lat == p.lat && q.lon == p.lon {
            return i;
        }
    }
    0
}

// countryMajority returns the most common country code among resolved points
// together with its display name and how many points carry it.
pub(crate) fn country_majority(entries: &[Entry]) -> (String, String, i32) {
    let mut counts: HashMap<String, i32> = HashMap::new();
    let mut names: HashMap<String, String> = HashMap::new();
    for e in entries {
        let Some(p) = &e.res.point else { continue };
        if p.country_code.is_empty() {
            continue;
        }
        let cc = p.country_code.to_lowercase();
        *counts.entry(cc.clone()).or_insert(0) += 1;
        names.entry(cc).or_insert_with(|| p.country.clone());
    }
    let mut code = String::new();
    let mut name = String::new();
    let mut count = 0;
    for (cc, n) in counts {
        if n > count {
            code = cc.clone();
            name = names.get(&cc).cloned().unwrap_or_default();
            count = n;
        }
    }
    (code, name, count)
}

pub(crate) fn resolve_err(err: &Option<GeocodeError>) -> String {
    match err {
        None => "адрес не найден".to_string(),
        Some(e) => e.to_string(),
    }
}

impl RouteSort {
    pub(crate) async fn resolve(
        &self,
        pasted: &str,
        overrides: Option<&HashMap<String, String>>,
        city: &str,
        country_code: &str,
    ) -> Resolved {
        resolve_with(
            self.store.clone(),
            self.geo.clone(),
            self.state.clone(),
            pasted,
            overrides,
            city,
            country_code,
        )
        .await
    }

    // resolveClusters geocodes unique addresses (in parallel with a Geoapify key).
    pub(crate) async fn resolve_clusters(
        &self,
        clusters: &[AddressCluster],
        overrides: &HashMap<String, String>,
        city: &str,
    ) -> Vec<Resolved> {
        let len = clusters.len();
        if len == 0 {
            return vec![];
        }
        let mut workers = if self.geo.key().is_empty() { 1 } else { 5 };
        if workers > len {
            workers = len;
        }
        if workers <= 1 {
            let mut out = Vec::with_capacity(len);
            for c in clusters {
                out.push(self.resolve(&c.rep, Some(overrides), city, "").await);
            }
            return out;
        }
        let next = Arc::new(AtomicUsize::new(0));
        let out = Arc::new(Mutex::new(vec![Resolved::default(); len]));
        let mut set = JoinSet::new();
        for _ in 0..workers {
            let next = next.clone();
            let out = out.clone();
            let store = self.store.clone();
            let geo = self.geo.clone();
            let state = self.state.clone();
            let clusters = clusters.to_vec();
            let overrides = overrides.clone();
            let city = city.to_string();
            set.spawn(async move {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= clusters.len() {
                        break;
                    }
                    let r = resolve_with(
                        store.clone(),
                        geo.clone(),
                        state.clone(),
                        &clusters[i].rep,
                        Some(&overrides),
                        &city,
                        "",
                    )
                    .await;
                    if let Ok(mut g) = out.lock() {
                        g[i] = r;
                    }
                }
            });
        }
        while set.join_next().await.is_some() {}
        match Arc::try_unwrap(out) {
            Ok(m) => m.into_inner().unwrap_or_default(),
            Err(a) => a.lock().map(|g| g.clone()).unwrap_or_default(),
        }
    }

    // Sort geocodes the pasted addresses, builds the time matrix and returns
    // the optimal visit order.
    pub async fn sort(&self, req: serde_json::Value) -> serde_json::Value {
        let req: SortRequest = serde_json::from_value(req).unwrap_or_default();
        let result = match tokio::time::timeout(Duration::from_secs(240), self.sort_inner(req))
            .await
        {
            Ok(r) => r,
            Err(_) => SortResult {
                message: "Время ожидания истекло".to_string(),
                ..Default::default()
            },
        };
        serde_json::to_value(result).unwrap_or(serde_json::Value::Null)
    }

    async fn sort_inner(&self, req: SortRequest) -> SortResult {
        let _op = self.op.lock().await;
        let rows = parser::parse(&req.text);
        let active = parser::non_empty(&rows);
        if active.is_empty() {
            return SortResult {
                message: "Список адресов пуст — вставь адреса из буфера обмена".to_string(),
                ..Default::default()
            };
        }
        let city = req.city.trim().to_string();

        let extras = number_extras(&req.extras, rows.len() as i32);
        let mut entries: Vec<Entry> = Vec::with_capacity(active.len() + extras.len());
        for row in active {
            entries.push(Entry {
                number: row.index.to_string(),
                row,
                ..Default::default()
            });
        }
        for ex in extras {
            entries.push(Entry {
                row: Row {
                    address: ex.address,
                    ..Default::default()
                },
                number: ex.number,
                extra: true,
                ..Default::default()
            });
        }

        let mut unresolved = 0i32;
        let mut not_found = 0i32;
        let mut network_err = 0i32;
        let mut first_err: Option<GeocodeError> = None;

        let clusters = cluster_entries(&entries, &req.overrides);
        let cluster_res = self.resolve_clusters(&clusters, &req.overrides, &city).await;
        for ci in 0..clusters.len() {
            for &m in &clusters[ci].members {
                entries[m].res = cluster_res[ci].clone();
            }
        }

        for i in 0..entries.len() {
            entries[i].status = "ok".to_string();
            if let Some(e) = entries[i].res.err.clone() {
                entries[i].status = "unresolved".to_string();
                unresolved += 1;
                if e.is_not_found() {
                    not_found += 1;
                } else {
                    network_err += 1;
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }

        if unresolved > 0
            && unresolved == entries.len() as i32
            && not_found == entries.len() as i32
            && entries.len() >= 3
        {
            return SortResult {
                garbage: true,
                message: "Это не адреса — скопируй заново".to_string(),
                ..Default::default()
            };
        }
        if unresolved > 0 {
            let mut msg = format!("Не удалось распознать {} адрес(ов) — уточни их", unresolved);
            if network_err > 0 {
                if let Some(e) = &first_err {
                    msg = format!("Геокодер недоступен: {}", e);
                }
            }
            return self.table_result(&entries, &msg);
        }

        let mut majority_country = String::new();
        let (cc, _name, best) = country_majority(&entries);
        if !cc.is_empty() && best * 2 >= entries.len() as i32 {
            majority_country = cc;
            for i in 0..entries.len() {
                let need = match &entries[i].res.point {
                    Some(p) => {
                        !p.country_code.is_empty()
                            && !p.country_code.eq_ignore_ascii_case(&majority_country)
                    }
                    None => false,
                };
                if !need {
                    continue;
                }
                let r = self
                    .resolve(
                        &entries[i].row.address,
                        Some(&req.overrides),
                        &city,
                        &majority_country,
                    )
                    .await;
                if r.err.is_none() {
                    if let Some(p) = &r.point {
                        if p.country_code.eq_ignore_ascii_case(&majority_country) {
                            entries[i].res = r;
                        }
                    }
                }
            }
        }

        let mut clarify = 0i32;
        for i in 0..entries.len() {
            let p = match &entries[i].res.point {
                Some(p) => p.clone(),
                None => continue,
            };
            let mut note = String::new();
            if !p.confident {
                note = format!("Нашли неточно: {} — уточни точный адрес", p.label);
            } else if !majority_country.is_empty()
                && !p.country_code.is_empty()
                && !p.country_code.eq_ignore_ascii_case(&majority_country)
            {
                note = format!("Нашли в другой стране: {} — уточни точный адрес", p.label);
            }
            if note.is_empty() {
                continue;
            }
            entries[i].status = "clarify".to_string();
            entries[i].note = note;
            clarify += 1;
        }
        if clarify > 0 {
            return self.table_result(
                &entries,
                &format!("Не найдено точно: {} адрес(ов) — уточни их", clarify),
            );
        }

        let mut depot: Option<Point> = None;
        if !req.depot.trim().is_empty() {
            let r = self.resolve(&req.depot, None, &city, &majority_country).await;
            if r.err.is_some() || r.point.is_none() {
                return self.table_result(
                    &entries,
                    &format!(
                        "Не удалось распознать точку загрузки: {}",
                        resolve_err(&r.err)
                    ),
                );
            }
            if !r.point.as_ref().unwrap().confident {
                return self.table_result(&entries, "Точку загрузки найдено неточно — уточни адрес");
            }
            depot = r.point;
        }

        let mut city_count: HashMap<String, i32> = HashMap::new();
        let mut city_name: HashMap<String, String> = HashMap::new();
        for e in &entries {
            if let Some(p) = &e.res.point {
                if p.city.is_empty() {
                    continue;
                }
                let k = normalize_key(&p.city);
                *city_count.entry(k.clone()).or_insert(0) += 1;
                city_name.entry(k).or_insert_with(|| p.city.clone());
            }
        }
        let mut majority = String::new();
        let mut best = 0i32;
        for (k, n) in &city_count {
            if *n > best {
                best = *n;
                majority = k.clone();
            }
        }
        let mut suspicious = 0i32;
        if !majority.is_empty() && best * 2 >= entries.len() as i32 {
            for i in 0..entries.len() {
                let p = match &entries[i].res.point {
                    Some(p) => p.clone(),
                    None => continue,
                };
                if p.city.is_empty() || normalize_key(&p.city) == majority {
                    continue;
                }
                entries[i].status = "suspicious".to_string();
                entries[i].note = format!(
                    "Город: {}, ожидался {}",
                    p.city,
                    city_name.get(&majority).cloned().unwrap_or_default()
                );
                suspicious += 1;
            }
        }

        let radius = req
            .group_radius
            .map(clamp_group_radius)
            .unwrap_or_else(|| state_group_radius(self));
        let stops = group_stops(&entries, radius as f64);
        let mut nodes: Vec<Point> = Vec::with_capacity(stops.len() + 1);
        if let Some(d) = &depot {
            nodes.push(d.clone());
        }
        for st in &stops {
            nodes.push(st.point.clone());
        }
        let roundtrip = req
            .return_to_depot
            .unwrap_or_else(|| state_return_to_depot(self));

        if nodes.len() == 1 {
            let p = nodes[0].clone();
            let mut res = SortResult {
                numbers: vec![],
                geometry: vec![LatLng { lat: p.lat, lon: p.lon }],
                circular: roundtrip,
                roundtrip,
                ..Default::default()
            };
            for st in &stops {
                for &i in &st.entries {
                    let e = &entries[i];
                    res.rows.push(SortRow {
                        number: e.number.clone(),
                        index: e.row.index,
                        extra: e.extra,
                        address: e.row.address.clone(),
                        query: e.res.query.clone(),
                        lat: p.lat,
                        lon: p.lon,
                        label: p.label.clone(),
                        status: e.status.clone(),
                        note: e.note.clone(),
                        ..Default::default()
                    });
                    if e.extra {
                        res.extra_numbers.push(e.number.clone());
                    } else {
                        res.numbers.push(e.row.index);
                    }
                }
            }
            return res;
        }

        let stop_offset: usize = if depot.is_some() { 1 } else { 0 };
        let mut result = SortResult {
            depot: depot.clone(),
            circular: roundtrip,
            roundtrip,
            ..Default::default()
        };

        let mut order: Vec<usize> = Vec::new();
        let mut legs: Vec<osrm::Leg> = Vec::new();
        let mut geometry: Vec<LatLng> = Vec::new();

        match self.osrm.find_trip(&nodes, roundtrip, "first", "any").await {
            Ok(mut trip) => {
                if roundtrip && depot.is_some() {
                    trip = rotate_to_depot(trip);
                }
                let mut nodes_in_trip = trip.order;
                if stop_offset == 1 && !nodes_in_trip.is_empty() && nodes_in_trip[0] == 0 {
                    nodes_in_trip.remove(0);
                }
                for ni in nodes_in_trip {
                    if ni >= stop_offset as i32 {
                        order.push((ni - stop_offset as i32) as usize);
                    }
                }
                legs = trip.legs;
                geometry = trip.geometry;
            }
            Err(_) => {
                let mut durations = match self.osrm.table_durations(&nodes).await {
                    Ok(d) => d,
                    Err(e) => {
                        return self.table_result(
                            &entries,
                            &format!("Не удалось построить матрицу времени: {}", e),
                        )
                    }
                };
                for i in 0..durations.len() {
                    for j in 0..durations[i].len() {
                        if i != j && durations[i][j] <= 0.0 {
                            durations[i][j] = 1e9;
                        }
                    }
                }
                let tour = if roundtrip {
                    tsp::solve(&durations)
                } else {
                    tsp::solve_path(&durations, 0)
                };
                for &ni in &tour[stop_offset..] {
                    order.push((ni - stop_offset as i32) as usize);
                }
                let mut route_pts: Vec<Point> = Vec::with_capacity(nodes.len() + 1);
                for &ni in &tour {
                    route_pts.push(nodes[ni as usize].clone());
                }
                if roundtrip {
                    route_pts.push(nodes[tour[0] as usize].clone());
                }
                let mut route_err: Option<String> = None;
                match self.osrm.build_route(&route_pts).await {
                    Ok(route) => {
                        legs = route.legs;
                        geometry = route.geometry;
                    }
                    Err(e) => route_err = Some(e),
                }
                if legs.is_empty() {
                    for i in 0..route_pts.len().saturating_sub(1) {
                        let a = index_of(&nodes, &route_pts[i]);
                        let b = index_of(&nodes, &route_pts[i + 1]);
                        result.total_time += durations[a][b];
                    }
                    result.message =
                        "Маршрут по дорогам недоступен — показаны только точки.".to_string();
                    if let Some(e) = &route_err {
                        result.message.push(' ');
                        result.message.push_str(e);
                    }
                }
            }
        }

        result.geometry = geometry;

        for (pos, &node) in order.iter().enumerate() {
            let st = &stops[node];
            let trip_pos = pos + stop_offset;
            let mut leg_idx = trip_pos as i32 - 1;
            if leg_idx < 0 && roundtrip {
                leg_idx = legs.len() as i32 - 1;
            }
            let mut leg_dur = 0.0;
            let mut leg_dist = 0.0;
            if leg_idx >= 0 && (leg_idx as usize) < legs.len() {
                let l = &legs[leg_idx as usize];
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
                    status: e.status.clone(),
                    note: e.note.clone(),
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
                }
                if e.extra {
                    result.extra_numbers.push(e.number.clone());
                } else {
                    result.numbers.push(e.row.index);
                }
                result.rows.push(row);
            }
        }

        for leg in &legs {
            result.total_time += leg.duration;
            result.total_dist += leg.distance;
        }

        if stops.len() == 1 && depot.is_some() {
            result.message = format!(
                "{} Все адреса в одной точке — маршрут только туда и обратно.",
                result.message
            )
            .trim()
            .to_string();
        }
        if suspicious > 0 {
            result.message = format!(
                "{} {} адрес(ов) в другом городе — проверь карту.",
                result.message, suspicious
            )
            .trim()
            .to_string();
        }
        result
    }

    fn table_result(&self, entries: &[Entry], message: &str) -> SortResult {
        let mut res = SortResult {
            message: message.to_string(),
            ..Default::default()
        };
        for e in entries {
            let mut row = SortRow {
                number: e.number.clone(),
                index: e.row.index,
                extra: e.extra,
                address: e.row.address.clone(),
                query: e.res.query.clone(),
                status: e.status.clone(),
                note: e.note.clone(),
                ..Default::default()
            };
            if let Some(p) = &e.res.point {
                row.lat = p.lat;
                row.lon = p.lon;
                row.label = p.label.clone();
            }
            res.rows.push(row);
        }
        res
    }

    // Suggest offers address candidates for the «уточнить» dialog.
    pub async fn suggest(
        &self,
        text: &str,
        city: &str,
    ) -> Result<Vec<serde_json::Value>, String> {
        let bias = self.state.lock().ok().and_then(|s| s.bias.clone());
        let city = city.trim().to_string();
        let res = tokio::time::timeout(
            Duration::from_secs(12),
            self.suggest_by_variants(text, &city, bias.as_ref(), false),
        )
        .await;
        let pts = match res {
            Ok(Ok(p)) => p,
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err("context deadline exceeded".to_string()),
        };
        Ok(pts
            .into_iter()
            .map(|p| serde_json::to_value(p).unwrap_or(serde_json::Value::Null))
            .collect())
    }

    // SuggestFast answers with Photon only, for a quick first pick list.
    pub async fn suggest_fast(
        &self,
        text: &str,
        city: &str,
    ) -> Result<Vec<serde_json::Value>, String> {
        let bias = self.state.lock().ok().and_then(|s| s.bias.clone());
        let city = city.trim().to_string();
        let res = tokio::time::timeout(
            Duration::from_secs(8),
            self.suggest_by_variants(text, &city, bias.as_ref(), true),
        )
        .await;
        let pts = match res {
            Ok(Ok(p)) => p,
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err("context deadline exceeded".to_string()),
        };
        Ok(pts
            .into_iter()
            .map(|p| serde_json::to_value(p).unwrap_or(serde_json::Value::Null))
            .collect())
    }

    async fn suggest_by_variants(
        &self,
        text: &str,
        city: &str,
        bias: Option<&Point>,
        photon_only: bool,
    ) -> Result<Vec<Point>, String> {
        let variants = suggest_query_variants(text);
        if variants.is_empty() {
            return Ok(vec![]);
        }
        let mut last_err: Option<String> = None;
        for v in variants {
            let res = if photon_only {
                self.geo.suggest_photon(&v, city, bias, 8).await
            } else {
                self.geo.suggest_near(&v, city, bias, 8).await
            };
            match res {
                Ok(pts) if !pts.is_empty() => return Ok(pts),
                Ok(_) => {}
                Err(e) => {
                    last_err = Some(e.to_string());
                    break;
                }
            }
        }
        match last_err {
            Some(e) => Err(e),
            None => Ok(vec![]),
        }
    }
}

fn state_group_radius(rt: &RouteSort) -> i32 {
    rt.state
        .lock()
        .map(|s| s.group_radius)
        .unwrap_or(100)
}

fn state_return_to_depot(rt: &RouteSort) -> bool {
    rt.state.lock().map(|s| s.return_to_depot).unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(addr: &str) -> Entry {
        Entry {
            row: Row {
                address: addr.to_string(),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn number_extras_cases() {
        let extras = vec![
            Extra { anchor: 10, address: "Адрес А".into() },
            Extra { anchor: 2, address: "Адрес Б".into() },
            Extra { anchor: 10, address: "Адрес В".into() },
            Extra { anchor: 10, address: "   ".into() },
            Extra { anchor: 0, address: "Адрес Г".into() },
            Extra { anchor: 5, address: "Адрес Д".into() },
            Extra { anchor: 11, address: "Мимо".into() },
        ];
        let got = number_extras(&extras, 10);
        let want = [
            ("10-2", "Адрес А"),
            ("2-2", "Адрес Б"),
            ("10-3", "Адрес В"),
            ("5-2", "Адрес Д"),
        ];
        assert_eq!(got.len(), want.len());
        for (i, (num, addr)) in want.iter().enumerate() {
            assert_eq!(got[i].number, *num);
            assert_eq!(got[i].address, *addr);
        }
    }

    #[test]
    fn group_stops_merges_same_point() {
        let p = Point { lat: 48.01, lon: 37.8, city: "Донецк".into(), ..Default::default() };
        let q = Point { lat: 48.02, lon: 37.81, city: "Донецк".into(), ..Default::default() };
        let near = Point { lat: 48.0105, lon: 37.80001, city: "Донецк".into(), ..Default::default() };
        let mut entries = vec![
            entry("Мира 1"),
            entry("Мира 2"),
            entry("Мира 1"),
            entry("Мира 1а"),
        ];
        entries[0].res.point = Some(p.clone());
        entries[1].res.point = Some(q);
        entries[2].res.point = Some(p);
        entries[3].res.point = Some(near);
        let stops = group_stops(&entries, 100.0);
        assert_eq!(stops.len(), 2);
        assert_eq!(stops[0].entries, vec![0, 2, 3]);
        assert_eq!(stops[1].entries, vec![1]);
    }

    #[test]
    fn group_stops_keeps_far_points() {
        let a = Point { lat: 48.01, lon: 37.8, ..Default::default() };
        let b = Point { lat: 48.01, lon: 37.80202, ..Default::default() };
        let mut entries = vec![entry("a"), entry("b")];
        entries[0].res.point = Some(a);
        entries[1].res.point = Some(b);
        let stops = group_stops(&entries, 100.0);
        assert_eq!(stops.len(), 2);
    }

    #[test]
    fn cluster_entries_cases() {
        let entries = vec![
            entry("Соловьяненко 115а 405 Ап"),
            entry("Соловьяненко 115а 407 Ап"),
            entry("Мира 3е-43"),
            entry("Куйб Налог 413"),
            entry("Куйб налог 510 Куйбышева 143а"),
            entry("Куйбышевская налоговая 204"),
        ];
        let cs = cluster_entries(&entries, &HashMap::new());
        assert_eq!(cs.len(), 3);
        let want = [vec![0, 1], vec![2], vec![3, 4, 5]];
        for (i, w) in want.iter().enumerate() {
            assert_eq!(&cs[i].members, w);
        }
        assert_eq!(cs[2].rep, "Куйб налог 510 Куйбышева 143а");
    }

    #[test]
    fn hospital_cluster() {
        let entries = vec![
            entry("Вишневского Роддом 21 Каб."),
            entry("Вишневского Роддом Ординаторская просп. Панфилова, 3"),
            entry("Вишневского роддом 22к"),
        ];
        let cs = cluster_entries(&entries, &HashMap::new());
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].members.len(), 3);
    }
}
