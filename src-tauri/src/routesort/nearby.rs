use super::address::{address_tokens, tokens_match};
use super::service::meters_between;
use super::{Entry, Stop};

// nearbySameNameMeters is how close stops on the same street or named place
// must be to be treated as one group on the route.
pub(crate) const NEARBY_SAME_NAME_METERS: f64 = 1000.0;

// firstAddressToken returns the leading meaningful word of an address.
pub(crate) fn first_address_token(addr: &str) -> String {
    let toks = address_tokens(addr);
    toks.into_iter().next().unwrap_or_default()
}

// namedStopGroups partitions stops into groups that share a street/place name
// and lie within limit metres of the group's first stop.
pub(crate) fn named_stop_groups(stops: &[Stop], entries: &[Entry], limit: f64) -> Vec<Vec<usize>> {
    let n = stops.len();
    let mut keys: Vec<String> = vec![String::new(); n];
    for i in 0..n {
        if let Some(&ei) = stops[i].entries.first() {
            keys[i] = first_address_token(&entries[ei].row.address);
        }
    }
    let mut assigned = vec![false; n];
    let mut groups: Vec<Vec<usize>> = Vec::with_capacity(n);
    for i in 0..n {
        if assigned[i] {
            continue;
        }
        assigned[i] = true;
        let mut g = vec![i];
        if !keys[i].is_empty() {
            for j in i + 1..n {
                if assigned[j] || keys[j].is_empty() || !tokens_match(&keys[i], &keys[j]) {
                    continue;
                }
                if meters_between(&stops[i].point, &stops[j].point) <= limit {
                    assigned[j] = true;
                    g.push(j);
                }
            }
        }
        groups.push(g);
    }
    groups
}

// keepNamedGroupsTogether makes every multi-stop group consecutive in the
// visit sequence.
pub(crate) fn keep_named_groups_together(seq: &[usize], group_of: &[Vec<usize>]) -> Vec<usize> {
    let mut max_stop: i32 = -1;
    for g in group_of {
        for &si in g {
            if si as i32 > max_stop {
                max_stop = si as i32;
            }
        }
    }
    if max_stop < 0 {
        return seq.to_vec();
    }
    let mut gid = vec![-1i32; (max_stop + 1) as usize];
    let mut multi = 0;
    for (gi, g) in group_of.iter().enumerate() {
        if g.len() < 2 {
            continue;
        }
        for &si in g {
            if si < gid.len() {
                gid[si] = gi as i32;
            }
        }
        multi += 1;
    }
    if multi == 0 {
        return seq.to_vec();
    }
    let mut placed = vec![false; group_of.len()];
    let mut out = Vec::with_capacity(seq.len());
    for &si in seq {
        if si >= gid.len() || gid[si] < 0 {
            out.push(si);
            continue;
        }
        let gi = gid[si] as usize;
        if gi >= placed.len() || placed[gi] {
            continue;
        }
        placed[gi] = true;
        for &other in seq {
            if other < gid.len() && gid[other] == gi as i32 {
                out.push(other);
            }
        }
    }
    out
}

pub(crate) fn same_stop_seq(a: &[usize], b: &[usize]) -> bool {
    a == b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routesort::models::{Point, Row};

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
    fn nearby_named_stops_stay_together() {
        let p_vishn = Point {
            lat: 48.0234525,
            lon: 37.785701,
            ..Default::default()
        };
        let p_far = Point {
            lat: 48.0249757,
            lon: 37.7933438,
            ..Default::default()
        };
        let p_other = Point {
            lat: 48.02128,
            lon: 37.78830,
            ..Default::default()
        };
        let entries = vec![
            entry("Вишн. Дет. Инф. Реаним."),
            entry("Порт-артурная 119"),
            entry("Вишневского роддом 5э лаборатория"),
            entry("Мира 1"),
        ];
        let stops = vec![
            Stop {
                point: p_vishn,
                entries: vec![0],
            },
            Stop {
                point: p_other.clone(),
                entries: vec![1],
            },
            Stop {
                point: p_far,
                entries: vec![2],
            },
            Stop {
                point: p_other,
                entries: vec![3],
            },
        ];
        let groups = named_stop_groups(&stops, &entries, NEARBY_SAME_NAME_METERS);
        let got = keep_named_groups_together(&[0, 1, 2, 3], &groups);
        assert_eq!(got, vec![0, 2, 1, 3]);
    }

    #[test]
    fn named_stops_do_not_group_unrelated() {
        let near = Point {
            lat: 48.01,
            lon: 37.8,
            ..Default::default()
        };
        let far = Point {
            lat: 48.023,
            lon: 37.8,
            ..Default::default()
        };
        let other = Point {
            lat: 48.0101,
            lon: 37.8001,
            ..Default::default()
        };
        let entries = vec![
            entry("Куйбышева 211"),
            entry("Куйбышева 250"),
            entry("Церетели 14"),
        ];
        let stops = vec![
            Stop {
                point: near,
                entries: vec![0],
            },
            Stop {
                point: far,
                entries: vec![1],
            },
            Stop {
                point: other,
                entries: vec![2],
            },
        ];
        let groups = named_stop_groups(&stops, &entries, NEARBY_SAME_NAME_METERS);
        for g in &groups {
            assert_eq!(g.len(), 1, "unexpected group {g:?}");
        }
    }
}
