use super::models::Row;

fn atoi(s: &str) -> Option<i64> {
    s.trim().parse::<i64>().ok()
}

// Parse turns pasted text into rows. Line numbers are 1-based and preserved,
// including empty lines, so the resulting numbers map back to spreadsheet rows.
pub fn parse(text: &str) -> Vec<Row> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut rows: Vec<Row> = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        let (addr, qty, pos) = split_line(line);
        rows.push(Row {
            index: (i + 1) as i32,
            position: pos,
            address: addr.clone(),
            qty,
            empty: addr.is_empty(),
        });
    }
    while rows.last().map_or(false, |r| r.empty) {
        rows.pop();
    }
    rows
}

fn split_line(line: &str) -> (String, i32, i32) {
    if line.contains('\t') {
        let parts: Vec<&str> = line.split('\t').map(|p| p.trim()).collect();
        let first = parts[0];
        if first.is_empty() {
            if parts.len() >= 3 {
                if let Some((a, q)) = address_qty_columns(&parts[1..]) {
                    return (a, q, 0);
                }
            }
        } else if let Some(n) = positive_int(first) {
            if let Some((a, q)) = address_qty_columns(&parts[1..]) {
                return (a, q, n);
            }
        }
    }
    let (addr, qty) = split_address_qty(line);
    (addr, qty, 0)
}

fn address_qty_columns(parts: &[&str]) -> Option<(String, i32)> {
    let mut addr = String::new();
    let mut qty = 0i32;
    let mut found = false;
    for p in parts {
        if p.is_empty() {
            continue;
        }
        if !found {
            if is_integer(p) {
                return None;
            }
            addr = (*p).to_string();
            found = true;
            continue;
        }
        if let Some(n) = small_int(p) {
            qty = n;
            break;
        }
    }
    if !found {
        return None;
    }
    if qty == 0 {
        if let Some(i) = addr.rfind(';') {
            if i > 0 {
                if let Some(n) = small_int(&addr[i + 1..]) {
                    qty = n;
                    addr = addr[..i].trim().to_string();
                }
            }
        }
    }
    if qty <= 0 {
        qty = 1;
    }
    Some((addr, qty))
}

fn split_address_qty(line: &str) -> (String, i32) {
    let mut addr = String::new();
    let mut qty = 0i32;
    for part in line.split('\t') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if addr.is_empty() {
            addr = p.to_string();
            continue;
        }
        if let Some(n) = small_int(p) {
            qty = n;
            break;
        }
    }
    if qty == 0 {
        if let Some(i) = addr.rfind(';') {
            if i > 0 {
                if let Some(n) = small_int(&addr[i + 1..]) {
                    qty = n;
                    addr = addr[..i].trim().to_string();
                }
            }
        }
    }
    if qty <= 0 {
        qty = 1;
    }
    (addr, qty)
}

fn small_int(s: &str) -> Option<i32> {
    match atoi(s) {
        Some(n) if n > 0 && n <= 999 => Some(n as i32),
        _ => None,
    }
}

fn positive_int(s: &str) -> Option<i32> {
    match atoi(s) {
        Some(n) if n > 0 && n <= 1_000_000 => Some(n as i32),
        _ => None,
    }
}

fn is_integer(s: &str) -> bool {
    atoi(s).is_some()
}

// NonEmpty returns only the address rows.
pub fn non_empty(rows: &[Row]) -> Vec<Row> {
    rows.iter().filter(|r| !r.empty).cloned().collect()
}
