// ---------- TSP (Held-Karp <=15, иначе nearest neighbour + Or-opt) ----------

pub(crate) const ORG_ORDER_PENALTY: f64 = 120.0;

/// Оценка останова для оптимизатора порядка.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct StopEval {
    pub org: bool,
}

pub(crate) fn solve_path_tsp(d: &[Vec<f64>]) -> Vec<usize> {
    let n = d.len();
    if n <= 1 {
        return vec![0];
    }
    if d.iter().any(|row| row.len() != n) {
        return vec![0];
    }
    if n <= 15 {
        return held_karp_path(d, 0);
    }
    or_opt_path(d, &nearest_neighbour_from(d, 0))
}

pub(crate) fn held_karp_path(d: &[Vec<f64>], start: usize) -> Vec<usize> {
    let n = d.len();
    let rest: Vec<usize> = (0..n).filter(|&i| i != start).collect();
    let m = rest.len();
    let full = (1usize << m) - 1;
    let inf = f64::INFINITY;
    let mut dp = vec![vec![inf; m]; 1usize << m];
    let mut parent = vec![vec![0usize; m]; 1usize << m];
    for j in 0..m {
        dp[1 << j][j] = d[start][rest[j]];
    }
    for mask in 1..=full {
        for j in 0..m {
            if mask & (1 << j) == 0 || dp[mask][j].is_infinite() {
                continue;
            }
            for k in 0..m {
                if mask & (1 << k) != 0 {
                    continue;
                }
                let nm = mask | (1 << k);
                let c = dp[mask][j] + d[rest[j]][rest[k]];
                if c < dp[nm][k] {
                    dp[nm][k] = c;
                    parent[nm][k] = j;
                }
            }
        }
    }
    let mut last = 0usize;
    let mut best = inf;
    for (j, &c) in dp[full].iter().enumerate() {
        if c < best {
            best = c;
            last = j;
        }
    }
    let mut rev = Vec::with_capacity(m);
    let mut mask = full;
    let mut j = last;
    while mask != 0 {
        rev.push(rest[j]);
        let pj = parent[mask][j];
        mask ^= 1 << j;
        j = pj;
    }
    let mut out = Vec::with_capacity(n);
    out.push(start);
    out.extend(rev.iter().rev());
    out
}

pub(crate) fn nearest_neighbour_from(d: &[Vec<f64>], start: usize) -> Vec<usize> {
    let n = d.len();
    let mut visited = vec![false; n];
    let mut tour = Vec::with_capacity(n);
    let mut cur = start;
    visited[cur] = true;
    tour.push(cur);
    while tour.len() < n {
        let mut next: Option<usize> = None;
        let mut best = f64::INFINITY;
        for j in 0..n {
            if !visited[j] && d[cur][j] < best {
                best = d[cur][j];
                next = Some(j);
            }
        }
        // Недостижимые узлы: берём первый непосещённый, чтобы не зациклиться.
        let next = next.unwrap_or_else(|| (0..n).find(|&j| !visited[j]).unwrap_or(0));
        visited[next] = true;
        tour.push(next);
        cur = next;
    }
    tour
}

pub(crate) fn or_opt_path(d: &[Vec<f64>], tour: &[usize]) -> Vec<usize> {
    let n = tour.len();
    if n <= 2 {
        return tour.to_vec();
    }
    let mut out = tour.to_vec();
    for _ in 0..500 {
        let best = path_cost(d, &out);
        let mut improved = false;
        for l in 1..=3 {
            if l >= n || improved {
                break;
            }
            let mut i = 1;
            while i + l <= n && !improved {
                let seg = out[i..i + l].to_vec();
                let mut rest = Vec::with_capacity(n - l);
                rest.extend_from_slice(&out[..i]);
                rest.extend_from_slice(&out[i + l..]);
                for p in 1..=rest.len() {
                    if p == i {
                        continue;
                    }
                    let mut cand = Vec::with_capacity(n);
                    cand.extend_from_slice(&rest[..p]);
                    cand.extend_from_slice(&seg);
                    cand.extend_from_slice(&rest[p..]);
                    let c = path_cost(d, &cand);
                    if c < best - 1e-9 {
                        out = cand;
                        improved = true;
                        break;
                    }
                }
                i += 1;
            }
        }
        if !improved {
            return out;
        }
    }
    out
}

pub(crate) fn path_cost(d: &[Vec<f64>], tour: &[usize]) -> f64 {
    let mut sum = 0.0;
    for i in 0..tour.len().saturating_sub(1) {
        let a = tour[i];
        let b = tour[i + 1];
        if a < d.len() && b < d.len() && a < d[a].len() && b < d[a].len() {
            sum += d[a][b];
        }
    }
    sum
}

// ---------- порядок с приоритетом организаций ----------

/// Оценивает последовательность остановов: время в пути + штрафы за нарушение
/// приоритета организаций.
pub(crate) fn eval_order(seq: &[usize], dur: &[Vec<f64>], sw: &[StopEval]) -> f64 {
    let m = sw.len();
    if seq.is_empty() {
        if m + 1 < dur.len() && !dur[0].is_empty() {
            return dur[0][m + 1];
        }
        return 0.0;
    }
    let mut prev = 0usize;
    let mut cost = 0.0;
    let mut non_org = 0usize;
    for &si in seq {
        let node = si + 1;
        if prev < dur.len() && node < dur[prev].len() {
            cost += dur[prev][node];
        }
        let w = sw[si];
        if w.org && non_org > 0 {
            cost += non_org as f64 * ORG_ORDER_PENALTY;
        }
        if !w.org {
            non_org += 1;
        }
        prev = node;
    }
    let end_node = m + 1;
    if prev < dur.len() && end_node < dur[prev].len() {
        cost += dur[prev][end_node];
    }
    cost
}

/// Улучшает базовый порядок локальным поиском (2-opt + Or-opt) с минимизацией
/// времени в пути и штрафа за нарушение приоритета организаций.
pub(crate) fn optimize_order(seq: &[usize], dur: &[Vec<f64>], sw: &[StopEval]) -> Vec<usize> {
    let n = seq.len();
    if n <= 1 {
        return seq.to_vec();
    }
    let mut out = seq.to_vec();
    let mut best = eval_order(&out, dur, sw);
    for _ in 0..200 {
        let mut improved = false;
        // 2-opt: разворот отрезка.
        for i in 0..n.saturating_sub(1) {
            if improved {
                break;
            }
            for j in i + 1..n {
                let mut cand = out.clone();
                cand[i..=j].reverse();
                let c = eval_order(&cand, dur, sw);
                if c < best - 1e-9 {
                    out = cand;
                    best = c;
                    improved = true;
                    break;
                }
            }
        }
        if improved {
            continue;
        }
        // Or-opt: перенос отрезка длиной 1..3 в другое место.
        for l in 1..=3 {
            if l >= n || improved {
                break;
            }
            let mut i = 0;
            while i + l <= n && !improved {
                let seg = out[i..i + l].to_vec();
                let mut rest = Vec::with_capacity(n - l);
                rest.extend_from_slice(&out[..i]);
                rest.extend_from_slice(&out[i + l..]);
                for pos in 0..=rest.len() {
                    if pos == i {
                        continue;
                    }
                    let mut cand = Vec::with_capacity(n);
                    cand.extend_from_slice(&rest[..pos]);
                    cand.extend_from_slice(&seg);
                    cand.extend_from_slice(&rest[pos..]);
                    let c = eval_order(&cand, dur, sw);
                    if c < best - 1e-9 {
                        out = cand;
                        best = c;
                        improved = true;
                        break;
                    }
                }
                i += 1;
            }
        }
        if !improved {
            break;
        }
    }
    out
}

// ---------- время ----------

/// Разбирает «HH:MM» (или «H») в секунды от начала суток.
pub fn parse_hm(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut parts = s.splitn(2, ':');
    let h: i64 = parts.next()?.trim().parse().ok()?;
    if !(0..=24).contains(&h) {
        return None;
    }
    let m: i64 = match parts.next() {
        Some(v) => {
            let m: i64 = v.trim().parse().ok()?;
            if !(0..=59).contains(&m) {
                return None;
            }
            m
        }
        None => 0,
    };
    if h == 24 && m != 0 {
        return None;
    }
    Some(h * 3600 + m * 60)
}

pub fn format_hm(sec: f64) -> String {
    let sec = if sec < 0.0 { 0.0 } else { sec };
    let total = (sec / 60.0).round() as i64;
    let h = total / 60;
    let m = total % 60;
    format!("{:02}:{:02}", h, m)
}
