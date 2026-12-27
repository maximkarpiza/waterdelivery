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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_keeps_positions() {
        let text = "Донецк, ул. Артёма 100\n\n\tДонецк, пр. Мира 5 \t 555\n";
        let rows = parse(text);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].index, 1);
        assert_eq!(rows[0].address, "Донецк, ул. Артёма 100");
        assert!(rows[1].empty && rows[1].index == 2);
        assert_eq!(rows[2].address, "Донецк, пр. Мира 5");
    }

    #[test]
    fn parse_crlf() {
        let rows = parse("a\r\nb\r\n");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].address, "b");
    }

    #[test]
    fn non_empty_rows() {
        let rows = parse("x\n\ny");
        let got = non_empty(&rows);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].address.trim(), "x");
    }

    #[test]
    fn parse_route_positions() {
        let text = [
            "1\tАртема 98-412\t1",
            "2\tАртема 98-411\t1",
            "2\tАртема 98-125\t2",
            "3\tМира 25-73\t1",
            "",
            "\tВатутина 5-55\t2",
            "4\tМира 11а; 4",
        ]
        .join("\n");
        let rows = parse(&text);
        assert_eq!(rows.len(), 7);
        assert_eq!(rows[0].position, 1);
        assert_eq!(rows[0].address, "Артема 98-412");
        assert_eq!(rows[0].qty, 1);
        assert_eq!(rows[1].position, 2);
        assert_eq!(rows[2].position, 2);
        assert_eq!(rows[2].qty, 2);
        assert!(rows[4].empty);
        assert_eq!(rows[5].position, 0);
        assert_eq!(rows[5].address, "Ватутина 5-55");
        assert_eq!(rows[5].qty, 2);
        assert_eq!(rows[6].position, 4);
        assert_eq!(rows[6].address, "Мира 11а");
        assert_eq!(rows[6].qty, 4);
    }

    #[test]
    fn parse_quantity() {
        let rows = parse("Мира 3\t2\nКуйбышева 147-34\nАртема 110\t3\t+79493052566\nМира 11а; 4\n");
        assert_eq!(rows.len(), 4);
        let want = [
            ("Мира 3", 2),
            ("Куйбышева 147-34", 1),
            ("Артема 110", 3),
            ("Мира 11а", 4),
        ];
        for (i, (a, q)) in want.iter().enumerate() {
            assert_eq!(rows[i].address, *a, "row {i}");
            assert_eq!(rows[i].qty, *q, "row {i}");
        }
    }
}
