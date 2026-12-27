// Solve returns the visit cycle for the duration matrix.
// durations[i][j] is the travel time from node i to node j (seconds); the
// matrix may be asymmetric. Node 0 is the fixed start and finish.
pub fn solve(durations: &[Vec<f64>]) -> Vec<i32> {
    let n = durations.len();
    if n <= 1 {
        return vec![0];
    }
    for row in durations {
        if row.len() != n {
            return vec![0];
        }
    }
    if n <= 15 {
        return held_karp(durations);
    }
    or_opt(durations, &nearest_neighbour_from(durations, 0))
}

fn held_karp(d: &[Vec<f64>]) -> Vec<i32> {
    let n = d.len();
    let m = n - 1;
    let full = (1usize << m) - 1;
    let inf = f64::INFINITY;

    let mut dp = vec![vec![inf; m]; 1 << m];
    let mut parent = vec![vec![0usize; m]; 1 << m];

    for j in 0..m {
        dp[1 << j][j] = d[0][j + 1];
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
                let c = dp[mask][j] + d[j + 1][k + 1];
                if c < dp[nm][k] {
                    dp[nm][k] = c;
                    parent[nm][k] = j;
                }
            }
        }
    }

    let mut last = 0usize;
    let mut best = inf;
    for j in 0..m {
        let c = dp[full][j] + d[j + 1][0];
        if c < best {
            best = c;
            last = j;
        }
    }

    let mut order: Vec<i32> = Vec::with_capacity(m);
    let mut mask = full;
    let mut j = last;
    while mask != 0 {
        order.push((j + 1) as i32);
        let pj = parent[mask][j];
        mask ^= 1 << j;
        j = pj;
    }
    let mut tour = Vec::with_capacity(n);
    tour.push(0);
    for i in (0..order.len()).rev() {
        tour.push(order[i]);
    }
    tour
}

// SolvePath returns an open visit order starting at start.
pub fn solve_path(durations: &[Vec<f64>], start: i32) -> Vec<i32> {
    let n = durations.len();
    if n <= 1 {
        return vec![0];
    }
    for row in durations {
        if row.len() != n {
            return vec![0];
        }
    }
    let mut start = start;
    if start < 0 || start as usize >= n {
        start = 0;
    }
    if n <= 15 {
        return held_karp_path(durations, start as usize);
    }
    or_opt_path(
        durations,
        &nearest_neighbour_from(durations, start as usize),
    )
}

fn held_karp_path(d: &[Vec<f64>], start: usize) -> Vec<i32> {
    let n = d.len();
    let rest: Vec<usize> = (0..n).filter(|&i| i != start).collect();
    let m = rest.len();
    let full = (1usize << m) - 1;
    let inf = f64::INFINITY;

    let mut dp = vec![vec![inf; m]; 1 << m];
    let mut parent = vec![vec![0usize; m]; 1 << m];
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
    for j in 0..m {
        let c = dp[full][j];
        if c < best {
            best = c;
            last = j;
        }
    }

    let mut rev: Vec<i32> = Vec::with_capacity(m);
    let mut mask = full;
    let mut j = last;
    while mask != 0 {
        rev.push(rest[j] as i32);
        let pj = parent[mask][j];
        mask ^= 1 << j;
        j = pj;
    }
    let mut out = Vec::with_capacity(n);
    out.push(start as i32);
    for i in (0..rev.len()).rev() {
        out.push(rev[i]);
    }
    out
}

fn nearest_neighbour_from(d: &[Vec<f64>], start: usize) -> Vec<i32> {
    let n = d.len();
    let mut visited = vec![false; n];
    let mut tour = Vec::with_capacity(n);
    let mut cur = start;
    visited[cur] = true;
    tour.push(cur as i32);
    while tour.len() < n {
        let mut next = 0usize;
        let mut best = f64::INFINITY;
        for j in 0..n {
            if !visited[j] && d[cur][j] < best {
                best = d[cur][j];
                next = j;
            }
        }
        visited[next] = true;
        tour.push(next as i32);
        cur = next;
    }
    tour
}

fn path_cost(d: &[Vec<f64>], tour: &[i32]) -> f64 {
    let mut sum = 0.0;
    for i in 0..tour.len().saturating_sub(1) {
        sum += d[tour[i] as usize][tour[i + 1] as usize];
    }
    sum
}

fn tour_cost(d: &[Vec<f64>], tour: &[i32]) -> f64 {
    let mut sum = 0.0;
    let n = tour.len();
    for i in 0..n {
        sum += d[tour[i] as usize][tour[(i + 1) % n] as usize];
    }
    sum
}

fn or_opt_path(d: &[Vec<f64>], start_tour: &[i32]) -> Vec<i32> {
    let n = start_tour.len();
    let mut tour = start_tour.to_vec();
    loop {
        let best = path_cost(d, &tour);
        let mut improved = false;
        for l in 1..=3 {
            let mut i = 1;
            while i + l <= n && !improved {
                let seg: Vec<i32> = tour[i..i + l].to_vec();
                let mut rest: Vec<i32> = Vec::with_capacity(n - l);
                rest.extend_from_slice(&tour[..i]);
                rest.extend_from_slice(&tour[i + l..]);
                let mut p = 1;
                while p <= rest.len() {
                    let mut cand: Vec<i32> = Vec::with_capacity(n);
                    cand.extend_from_slice(&rest[..p]);
                    cand.extend_from_slice(&seg);
                    cand.extend_from_slice(&rest[p..]);
                    if path_cost(d, &cand) < best - 1e-9 {
                        tour = cand;
                        improved = true;
                        break;
                    }
                    p += 1;
                }
                i += 1;
            }
            if improved {
                break;
            }
        }
        if !improved {
            return tour;
        }
    }
}

fn or_opt(d: &[Vec<f64>], start_tour: &[i32]) -> Vec<i32> {
    let n = start_tour.len();
    let mut tour = start_tour.to_vec();
    loop {
        let best = tour_cost(d, &tour);
        let mut improved = false;
        for l in 1..=2 {
            let mut i = 1;
            while i + l <= n && !improved {
                let seg: Vec<i32> = tour[i..i + l].to_vec();
                let mut rest: Vec<i32> = Vec::with_capacity(n - l);
                rest.extend_from_slice(&tour[..i]);
                rest.extend_from_slice(&tour[i + l..]);
                let mut p = 1;
                while p <= rest.len() {
                    let mut cand: Vec<i32> = Vec::with_capacity(n);
                    cand.extend_from_slice(&rest[..p]);
                    cand.extend_from_slice(&seg);
                    cand.extend_from_slice(&rest[p..]);
                    if tour_cost(d, &cand) < best - 1e-9 {
                        tour = cand;
                        improved = true;
                        break;
                    }
                    p += 1;
                }
                i += 1;
            }
            if improved {
                break;
            }
        }
        if !improved {
            return tour;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};

    fn cost_of(d: &[Vec<f64>], tour: &[i32]) -> f64 {
        let mut sum = 0.0;
        for i in 0..tour.len() {
            sum += d[tour[i] as usize][tour[(i + 1) % tour.len()] as usize];
        }
        sum
    }

    fn path_cost_of(d: &[Vec<f64>], tour: &[i32]) -> f64 {
        let mut sum = 0.0;
        for i in 0..tour.len().saturating_sub(1) {
            sum += d[tour[i] as usize][tour[i + 1] as usize];
        }
        sum
    }

    fn check_cycle(tour: &[i32], n: usize) {
        assert_eq!(tour.len(), n);
        assert_eq!(tour[0], 0);
        let mut seen = vec![false; n];
        for &v in tour {
            assert!(
                v >= 0 && (v as usize) < n && !seen[v as usize],
                "bad node {v}"
            );
            seen[v as usize] = true;
        }
    }

    #[test]
    fn symmetric_square() {
        let s = 2f64.sqrt();
        let d = vec![
            vec![0.0, 1.0, s, 1.0],
            vec![1.0, 0.0, 1.0, s],
            vec![s, 1.0, 0.0, 1.0],
            vec![1.0, s, 1.0, 0.0],
        ];
        let tour = solve(&d);
        check_cycle(&tour, 4);
        assert!((cost_of(&d, &tour) - 4.0).abs() < 1e-9);
    }

    #[test]
    fn asymmetric_matches_brute_force() {
        let d = vec![
            vec![0.0, 7.0, 2.0, 9.0, 4.0, 6.0],
            vec![3.0, 0.0, 8.0, 1.0, 5.0, 2.0],
            vec![9.0, 4.0, 0.0, 6.0, 7.0, 3.0],
            vec![2.0, 6.0, 5.0, 0.0, 8.0, 1.0],
            vec![4.0, 3.0, 9.0, 2.0, 0.0, 7.0],
            vec![5.0, 8.0, 1.0, 4.0, 6.0, 0.0],
        ];
        let n = d.len();
        let mut order = vec![1i32, 2, 3, 4, 5];
        let mut best_cost = f64::INFINITY;
        let mut best_order: Vec<i32> = Vec::new();
        fn permute(
            k: usize,
            order: &mut Vec<i32>,
            d: &[Vec<f64>],
            best_cost: &mut f64,
            best_order: &mut Vec<i32>,
        ) {
            if k == order.len() {
                let mut tour = vec![0i32];
                tour.extend_from_slice(order);
                let c = cost_of(d, &tour);
                if c < *best_cost {
                    *best_cost = c;
                    *best_order = tour;
                }
                return;
            }
            for i in k..order.len() {
                order.swap(k, i);
                permute(k + 1, order, d, best_cost, best_order);
                order.swap(k, i);
            }
        }
        permute(0, &mut order, &d, &mut best_cost, &mut best_order);
        let tour = solve(&d);
        check_cycle(&tour, n);
        assert!((cost_of(&d, &tour) - best_cost).abs() < 1e-9);
    }

    #[test]
    fn large_deterministic() {
        const N: usize = 20;
        let mut rng = StdRng::seed_from_u64(42);
        let mut d = vec![vec![0.0; N]; N];
        for i in 0..N {
            for j in 0..N {
                if i != j {
                    d[i][j] = (rng.gen_range(1..=1000)) as f64;
                }
            }
        }
        let tour = solve(&d);
        check_cycle(&tour, N);
    }

    #[test]
    fn trivial() {
        assert_eq!(solve(&[]), vec![0]);
        assert_eq!(solve(&[vec![0.0]]), vec![0]);
        let tour = solve(&[vec![0.0, 5.0], vec![3.0, 0.0]]);
        check_cycle(&tour, 2);
    }

    #[test]
    fn solve_path_matches_brute_force() {
        let d = vec![
            vec![0.0, 7.0, 2.0, 9.0, 4.0, 6.0],
            vec![3.0, 0.0, 8.0, 1.0, 5.0, 2.0],
            vec![9.0, 4.0, 0.0, 6.0, 7.0, 3.0],
            vec![2.0, 6.0, 5.0, 0.0, 8.0, 1.0],
            vec![4.0, 3.0, 9.0, 2.0, 0.0, 7.0],
            vec![5.0, 8.0, 1.0, 4.0, 6.0, 0.0],
        ];
        let start = 2i32;
        let n = d.len();
        let mut order = vec![0i32, 1, 3, 4, 5];
        let mut best = f64::INFINITY;
        let mut best_order: Vec<i32> = Vec::new();
        fn permute_path(
            k: usize,
            order: &mut Vec<i32>,
            d: &[Vec<f64>],
            start: i32,
            best: &mut f64,
            best_order: &mut Vec<i32>,
        ) {
            if k == order.len() {
                let mut tour = vec![start];
                tour.extend_from_slice(order);
                let c = path_cost_of(d, &tour);
                if c < *best {
                    *best = c;
                    *best_order = tour;
                }
                return;
            }
            for i in k..order.len() {
                order.swap(k, i);
                permute_path(k + 1, order, d, start, best, best_order);
                order.swap(k, i);
            }
        }
        permute_path(0, &mut order, &d, start, &mut best, &mut best_order);
        let tour = solve_path(&d, start);
        assert_eq!(tour.len(), n);
        assert_eq!(tour[0], start);
        let mut seen = vec![false; n];
        for &v in &tour {
            assert!(!seen[v as usize]);
            seen[v as usize] = true;
        }
        assert!((path_cost_of(&d, &tour) - best).abs() < 1e-9);
    }

    #[test]
    fn solve_path_large() {
        const N: usize = 22;
        let mut rng = StdRng::seed_from_u64(7);
        let mut d = vec![vec![0.0; N]; N];
        for i in 0..N {
            for j in 0..N {
                if i != j {
                    d[i][j] = (rng.gen_range(1..=1000)) as f64;
                }
            }
        }
        let tour = solve_path(&d, 0);
        assert_eq!(tour.len(), N);
        assert_eq!(tour[0], 0);
        assert!(path_cost_of(&d, &tour) < cost_of(&d, &solve(&d)));
    }
}
