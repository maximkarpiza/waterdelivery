use super::models::*;
use super::plan::stop_qty;
use super::service::{group_stops, meters_between};
use super::{Entry, RouteSort, Stop};

// hasOrderPositions reports whether at least one order carries an explicit
// route position from the pasted list.
pub(crate) fn has_order_positions(entries: &[Entry]) -> bool {
    entries.iter().any(|e| e.row.position > 0)
}

#[derive(Clone)]
struct OrderedStop {
    st: Stop,
    is_new: bool,
    #[allow(dead_code)]
    position: i32,
}

fn stop_display_label(st: &Stop, entries: &[Entry]) -> String {
    let mut label = st.point.label.clone();
    if label.is_empty() {
        if let Some(&first) = st.entries.first() {
            label = entries[first].row.address.clone();
        }
    }
    label
}

impl RouteSort {
    // planPositionedRun keeps the order defined by pasted positions and inserts
    // new addresses (without a position) into the cheapest gaps.
    pub(crate) async fn plan_positioned_run(
        &self,
        req: &PlanRequest,
        entries: Vec<Entry>,
        clarify_rows: Vec<SortRow>,
        clarify_msg: &str,
        city: &str,
        radius: i32,
    ) -> PlanResult {
        let mut pos_entries: Vec<Entry> = Vec::new();
        let mut new_entries: Vec<Entry> = Vec::new();
        for e in &entries {
            if e.status == "clarify" {
                continue;
            }
            if e.row.position > 0 {
                pos_entries.push(e.clone());
            } else {
                new_entries.push(e.clone());
            }
        }
        pos_entries.sort_by_key(|e| e.row.position);
        let pos_stops = group_stops(&pos_entries, radius as f64);
        let new_stops = group_stops(&new_entries, radius as f64);
        if pos_stops.is_empty() && new_stops.is_empty() {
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
            .resolve_run_ends(req, city, &clarify_rows, clarify_msg)
            .await
        {
            Ok(v) => v,
            Err(fail) => return fail,
        };
        let start = start_res.point.clone().unwrap();
        let end = end_res.point.clone().unwrap();
        let capacity = req.load;

        let mut used = 0;
        let mut oversized: Vec<String> = Vec::new();
        let mut base_idx: Vec<usize> = Vec::new();
        let mut base_included = vec![false; pos_stops.len()];
        for i in 0..pos_stops.len() {
            let q = stop_qty(&pos_stops[i], &pos_entries);
            if q > capacity {
                oversized.push(format!(
                    "{} ({} бут.)",
                    stop_display_label(&pos_stops[i], &pos_entries),
                    q
                ));
                continue;
            }
            if used + q > capacity {
                break;
            }
            used += q;
            base_idx.push(i);
            base_included[i] = true;
        }

        struct NewCand {
            idx: usize,
            qty: i32,
            cost: f64,
        }
        let mut cands: Vec<NewCand> = Vec::new();
        for i in 0..new_stops.len() {
            let q = stop_qty(&new_stops[i], &new_entries);
            if q > capacity {
                oversized.push(format!(
                    "{} ({} бут.)",
                    stop_display_label(&new_stops[i], &new_entries),
                    q
                ));
                continue;
            }
            let cost = meters_between(&start, &new_stops[i].point);
            cands.push(NewCand {
                idx: i,
                qty: q,
                cost,
            });
        }
        cands.sort_by(|a, b| {
            b.cost
                .partial_cmp(&a.cost)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut new_idx: Vec<usize> = Vec::new();
        let mut new_included = vec![false; new_stops.len()];
        for c in &cands {
            if used + c.qty > capacity {
                continue;
            }
            used += c.qty;
            new_idx.push(c.idx);
            new_included[c.idx] = true;
        }

        let oversized_note = if oversized.is_empty() {
            String::new()
        } else {
            format!(" Больше загрузки: {}.", oversized.join(", "))
        };

        let mut remaining: Vec<PlanOrder> = Vec::new();
        let append_stop = |remaining: &mut Vec<PlanOrder>, st: &Stop, src: &[Entry]| {
            for &ei in &st.entries {
                let e = &src[ei];
                remaining.push(PlanOrder {
                    address: e.row.address.clone(),
                    qty: e.row.qty,
                    number: e.number.clone(),
                    index: e.row.index,
                    extra: e.extra,
                    position: e.row.position,
                });
            }
        };
        for i in 0..pos_stops.len() {
            if !base_included[i] {
                append_stop(&mut remaining, &pos_stops[i], &pos_entries);
            }
        }
        for i in 0..new_stops.len() {
            if !new_included[i] {
                append_stop(&mut remaining, &new_stops[i], &new_entries);
            }
        }

        if base_idx.is_empty() && new_idx.is_empty() {
            return PlanResult {
                start: start_res.point.clone(),
                end: end_res.point.clone(),
                remaining,
                message: format!(
                    "В рейс на {} бутылей не влезло ни одного адреса{}",
                    capacity, oversized_note
                ),
                ..Default::default()
            };
        }

        let mut base_ord: Vec<OrderedStop> = Vec::with_capacity(base_idx.len());
        let mut base_pos: Vec<i32> = Vec::with_capacity(base_idx.len());
        for &i in &base_idx {
            let st = pos_stops[i].clone();
            let pos = st
                .entries
                .first()
                .map(|&ei| pos_entries[ei].row.position)
                .unwrap_or(0);
            base_ord.push(OrderedStop {
                st,
                is_new: false,
                position: pos,
            });
            base_pos.push(pos);
        }
        let mut new_ord: Vec<OrderedStop> = Vec::with_capacity(new_idx.len());
        for &i in &new_idx {
            new_ord.push(OrderedStop {
                st: new_stops[i].clone(),
                is_new: true,
                position: 0,
            });
        }

        let mat = self
            .positioned_cost_matrix(&start, &end, &base_ord, &new_ord)
            .await;
        let seq = order_with_insertions(&base_pos, new_ord.len(), &mat);
        let mut final_stops: Vec<OrderedStop> = Vec::with_capacity(seq.len());
        for &item in &seq {
            if item < base_ord.len() {
                final_stops.push(base_ord[item].clone());
            } else {
                final_stops.push(new_ord[item - base_ord.len()].clone());
            }
        }

        let mut points: Vec<Point> = Vec::with_capacity(final_stops.len() + 2);
        points.push(start.clone());
        for st in &final_stops {
            points.push(st.st.point.clone());
        }
        points.push(end.clone());

        let route_res = self.osrm.build_route(&points).await;
        let (legs, geometry, route_err) = match route_res {
            Ok(route) => (route.legs, route.geometry, None),
            Err(e) => (Vec::new(), Vec::new(), Some(e)),
        };
        let mut result = PlanResult {
            start: start_res.point.clone(),
            end: end_res.point.clone(),
            remaining,
            geometry,
            ..Default::default()
        };
        for (si, st) in final_stops.iter().enumerate() {
            let mut leg_dur = 0.0;
            let mut leg_dist = 0.0;
            if route_err.is_none() && si < legs.len() {
                let l = &legs[si];
                leg_dur = l.duration;
                leg_dist = l.distance;
            }
            let src: &[Entry] = if st.is_new { &new_entries } else { &pos_entries };
            for (j, &ei) in st.st.entries.iter().enumerate() {
                let e = &src[ei];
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
        for leg in &legs {
            result.total_time += leg.duration;
            result.total_dist += leg.distance;
        }
        result.rows.extend(clarify_rows);

        let inserted: usize = (0..new_stops.len())
            .filter(|&i| new_included[i])
            .map(|i| new_stops[i].entries.len())
            .sum();
        let mut msg = String::new();
        if !result.remaining.is_empty() {
            let left: i32 = result.remaining.iter().map(|o| o.qty).sum();
            msg.push_str(&format!(
                " Осталось: {} адресов, {} бутылей.",
                result.remaining.len(),
                left
            ));
        }
        if inserted > 0 {
            msg.push_str(&format!(" Встроено новых адресов: {}.", inserted));
        }
        if !oversized_note.is_empty() {
            msg.push_str(&oversized_note);
        }
        if !clarify_msg.is_empty() {
            msg.push_str(clarify_msg);
        }
        if let Some(e) = &route_err {
            msg.push_str(" Маршрут по дорогам недоступен: ");
            msg.push_str(e);
        }
        result.message = msg.trim().to_string();
        result
    }

    // positionedCostMatrix returns a square travel-cost matrix for the node
    // order [start, base stops..., end, added stops...].
    async fn positioned_cost_matrix(
        &self,
        start: &Point,
        end: &Point,
        base: &[OrderedStop],
        added: &[OrderedStop],
    ) -> Vec<Vec<f64>> {
        let mut pts: Vec<Point> = Vec::with_capacity(base.len() + added.len() + 2);
        pts.push(start.clone());
        for st in base {
            pts.push(st.st.point.clone());
        }
        pts.push(end.clone());
        for st in added {
            pts.push(st.st.point.clone());
        }
        let n = pts.len();
        let mut mat = vec![vec![0.0; n]; n];
        if let Ok(d) = self.osrm.table_durations(&pts).await {
            if d.len() == n && d.iter().all(|r| r.len() == n) {
                for i in 0..n {
                    for j in 0..n {
                        if i == j {
                            continue;
                        }
                        let mut v = d[i][j];
                        if v < 0.0 || v.is_infinite() || v.is_nan() {
                            v = 1e12;
                        }
                        mat[i][j] = v;
                    }
                }
                return mat;
            }
        }
        for i in 0..n {
            for j in 0..n {
                if i != j {
                    mat[i][j] = meters_between(&pts[i], &pts[j]);
                }
            }
        }
        mat
    }
}

// orderWithInsertions keeps the base order and inserts every added stop into
// the cheapest gap.
pub(crate) fn order_with_insertions(
    base_pos: &[i32],
    added_count: usize,
    cost: &[Vec<f64>],
) -> Vec<usize> {
    let base_count = base_pos.len();
    let end_node = base_count + 1;
    let mut seq: Vec<usize> = Vec::with_capacity(base_count + added_count + 2);
    seq.push(0);
    for i in 0..base_count {
        seq.push(i + 1);
    }
    seq.push(end_node);
    let mut remaining = vec![true; added_count];
    let mut left = added_count;
    while left > 0 {
        let mut best_added: isize = -1;
        let mut best_gap: isize = -1;
        let mut best_cost = f64::INFINITY;
        for ai in 0..added_count {
            if !remaining[ai] {
                continue;
            }
            let node = base_count + 2 + ai;
            for g in 0..seq.len().saturating_sub(1) {
                let a = seq[g];
                let b = seq[g + 1];
                if a >= 1
                    && a <= base_count
                    && b >= 1
                    && b <= base_count
                    && base_pos[a - 1] == base_pos[b - 1]
                    && base_pos[a - 1] > 0
                {
                    continue;
                }
                let delta = cost[a][node] + cost[node][b] - cost[a][b];
                if delta < best_cost - 1e-9 {
                    best_cost = delta;
                    best_added = ai as isize;
                    best_gap = g as isize;
                }
            }
        }
        if best_added < 0 {
            break;
        }
        let node = base_count + 2 + best_added as usize;
        seq.insert(best_gap as usize + 1, node);
        remaining[best_added as usize] = false;
        left -= 1;
    }
    let mut out = Vec::with_capacity(base_count + added_count);
    for node in seq {
        if node == 0 || node == end_node {
            continue;
        }
        if node <= base_count {
            out.push(node - 1);
        } else {
            out.push(base_count + (node - (base_count + 2)));
        }
    }
    out
}
