use chrono::{Datelike, Duration, Local, NaiveDate, Weekday};
use std::collections::{BTreeMap, BTreeSet};
use wd_model::{Address, Expense, Order, User};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CourierCash {
    pub bottles: i32,
    pub delivered_count: i32,
    pub cash: f64,
    pub cashless: f64,
    pub terminal: f64,
    pub expenses: f64,
    pub deductions: f64,
    pub salary: f64,
}

#[derive(Debug, Clone, Copy)]
pub struct Tariff {
    pub min: i32,
    pub max: i32,
    pub price: f64,
}

/// Цена за бутыль: индивидуальная цена адреса приоритетнее тарифной сетки.
pub fn price_per_bottle(
    bottles: i32,
    address_price: Option<f64>,
    tariffs_json: Option<&str>,
) -> f64 {
    if let Some(price) = address_price {
        return price;
    }
    if bottles <= 0 {
        return 0.0;
    }
    let Some(raw) = tariffs_json.filter(|s| !s.trim().is_empty()) else {
        return 0.0;
    };
    let Ok(tariffs) = parse_tariffs(raw) else {
        return 0.0;
    };
    for t in tariffs {
        if bottles >= t.min && (t.max == 0 || bottles <= t.max) {
            return t.price;
        }
    }
    0.0
}

pub fn parse_tariffs(raw: &str) -> Result<Vec<Tariff>, serde_json::Error> {
    #[derive(serde::Deserialize)]
    struct RawTariff {
        #[serde(default)]
        min: i32,
        #[serde(default)]
        max: i32,
        #[serde(default)]
        price: f64,
    }
    let items: Vec<RawTariff> = serde_json::from_str(raw)?;
    Ok(items
        .into_iter()
        .map(|t| Tariff {
            min: t.min,
            max: t.max,
            price: t.price,
        })
        .collect())
}

/// Полная стоимость заказа: тариф(кол-во) × бутыли + цена помпы × кол-во помп.
/// Для kind = exchange ("Обмен") — только стоимость помп.
pub fn order_price(
    kind: &str,
    bottles: i32,
    address_price: Option<f64>,
    tariffs_json: Option<&str>,
    pump_price: f64,
    pump_qty: i32,
) -> f64 {
    let pumps = pump_price * f64::from(pump_qty.max(0));
    if kind == "exchange" {
        return pumps;
    }
    let per = price_per_bottle(bottles, address_price, tariffs_json);
    per * f64::from(bottles.max(0)) + pumps
}

pub fn deposit_per_bottle(settings: &BTreeMap<String, String>) -> f64 {
    settings
        .get("deposit")
        .and_then(|v| v.trim().parse::<f64>().ok())
        .unwrap_or(600.0)
}

pub fn pump_price(settings: &BTreeMap<String, String>) -> f64 {
    settings
        .get("pump_price")
        .and_then(|v| v.trim().parse::<f64>().ok())
        .unwrap_or(0.0)
}

pub fn is_holiday_iso(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    b.iter()
        .enumerate()
        .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

pub fn parse_holidays(raw: Option<&str>) -> BTreeSet<String> {
    let Some(raw) = raw.filter(|s| !s.trim().is_empty()) else {
        return BTreeSet::new();
    };
    let Ok(values) = serde_json::from_str::<Vec<serde_json::Value>>(raw) else {
        return BTreeSet::new();
    };
    values
        .into_iter()
        .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
        .filter(|s| is_holiday_iso(s))
        .collect()
}

pub fn holidays(settings: &BTreeMap<String, String>) -> BTreeSet<String> {
    parse_holidays(settings.get("holidays").map(String::as_str))
}

/// Воскресенье — нерабочий день; плюс даты из settings.holidays.
pub fn is_non_working_date(date: NaiveDate, holidays: &BTreeSet<String>) -> bool {
    date.weekday() == Weekday::Sun || holidays.contains(&date.format("%Y-%m-%d").to_string())
}

/// Ближайший рабочий день, начиная с указанной даты (включительно).
pub fn workday_date(date: NaiveDate, holidays: &BTreeSet<String>) -> NaiveDate {
    let mut d = date;
    for _ in 0..366 {
        if !is_non_working_date(d, holidays) {
            return d;
        }
        d += Duration::days(1);
    }
    d
}

pub fn parse_iso_date(iso: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(iso.trim(), "%Y-%m-%d").ok()
}

pub fn workday_date_iso(iso: &str, holidays: &BTreeSet<String>) -> String {
    match parse_iso_date(iso) {
        Some(d) => workday_date(d, holidays).format("%Y-%m-%d").to_string(),
        None => iso.to_string(),
    }
}

pub fn workday_date_or_today(iso: &str, holidays: &BTreeSet<String>) -> String {
    let d = parse_iso_date(iso).unwrap_or_else(|| Local::now().date_naive());
    workday_date(d, holidays).format("%Y-%m-%d").to_string()
}

pub fn previous_workday(date: NaiveDate, holidays: &BTreeSet<String>) -> NaiveDate {
    let mut d = date - Duration::days(1);
    for _ in 0..366 {
        if !is_non_working_date(d, holidays) {
            return d;
        }
        d -= Duration::days(1);
    }
    d
}

pub fn next_workday(date: NaiveDate, holidays: &BTreeSet<String>) -> NaiveDate {
    let mut d = date + Duration::days(1);
    for _ in 0..366 {
        if !is_non_working_date(d, holidays) {
            return d;
        }
        d += Duration::days(1);
    }
    d
}

/// Касса курьера за день: только доставленные заказы за дату.
/// Наличные = сумма заказов + залог; безнал/терминал = сумма заказов;
/// касса = наличные − траты; зарплата = бутыли × ставка. Помпы и залоги в зарплату не входят.
pub fn courier_cash<'a>(
    orders: impl IntoIterator<Item = &'a Order>,
    expenses: impl IntoIterator<Item = &'a Expense>,
    deductions: impl IntoIterator<Item = &'a wd_model::Deduction>,
    user_id: &str,
    date: &str,
    rate: f64,
) -> CourierCash {
    let mut out = CourierCash::default();
    for o in orders {
        if o.deleted
            || o.courier_id != user_id
            || o.status != "delivered"
            || o.delivery_date != date
        {
            continue;
        }
        out.delivered_count += 1;
        if o.kind != "pump" {
            out.bottles += o.bottles;
        }
        match o.payment.as_str() {
            "cash" => out.cash += o.price_total + o.deposit,
            "cashless" => out.cashless += o.price_total,
            "terminal" => out.terminal += o.price_total,
            _ => {}
        }
    }
    out.expenses = expenses
        .into_iter()
        .filter(|e| !e.deleted && e.user_id == user_id && e.date == date)
        .map(|e| e.amount)
        .sum();
    out.deductions = deductions
        .into_iter()
        .filter(|d| !d.deleted && d.user_id == user_id && d.date == date)
        .map(|d| d.amount)
        .sum();
    out.cash -= out.expenses;
    out.salary = rate * f64::from(out.bottles);
    out
}

pub fn has_role(user: &User, role: &str) -> bool {
    user.roles.iter().any(|r| r == role)
}

pub fn is_admin(user: &User) -> bool {
    has_role(user, "admin")
}

pub fn is_dispatcher(user: &User) -> bool {
    has_role(user, "admin") || has_role(user, "dispatcher")
}

/// Долг/аванс адреса и цена по адресу (для карточки заказа).
pub fn address_for<'a>(addresses: &'a [Address], id: &str) -> Option<&'a Address> {
    addresses.iter().find(|a| a.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wd_model::{Deduction, Expense, Order};

    const TARIFFS: &str = r#"[{"min":1,"max":1,"price":300},{"min":2,"max":2,"price":275},{"min":3,"max":0,"price":250}]"#;

    #[test]
    fn price_uses_tariff_grid() {
        assert_eq!(price_per_bottle(1, None, Some(TARIFFS)), 300.0);
        assert_eq!(price_per_bottle(2, None, Some(TARIFFS)), 275.0);
        assert_eq!(price_per_bottle(3, None, Some(TARIFFS)), 250.0);
        assert_eq!(price_per_bottle(10, None, Some(TARIFFS)), 250.0);
        assert_eq!(price_per_bottle(0, None, Some(TARIFFS)), 0.0);
        assert_eq!(price_per_bottle(1, None, None), 0.0);
    }

    #[test]
    fn address_price_overrides_tariff() {
        assert_eq!(price_per_bottle(5, Some(100.0), Some(TARIFFS)), 100.0);
        assert_eq!(price_per_bottle(5, Some(0.0), Some(TARIFFS)), 0.0);
    }

    #[test]
    fn order_price_water_exchange_and_pumps() {
        assert_eq!(
            order_price("water", 2, None, Some(TARIFFS), 400.0, 0),
            550.0
        );
        assert_eq!(
            order_price("water", 2, None, Some(TARIFFS), 400.0, 1),
            950.0
        );
        assert_eq!(
            order_price("exchange", 5, None, Some(TARIFFS), 400.0, 1),
            400.0
        );
        assert_eq!(
            order_price("exchange", 5, None, Some(TARIFFS), 400.0, 0),
            0.0
        );
    }

    fn order(
        id: &str,
        courier: &str,
        date: &str,
        bottles: i32,
        total: f64,
        payment: &str,
        kind: &str,
    ) -> Order {
        Order {
            id: id.into(),
            courier_id: courier.into(),
            status: "delivered".into(),
            delivery_date: date.into(),
            bottles,
            price_total: total,
            payment: payment.into(),
            kind: kind.into(),
            ..Default::default()
        }
    }

    #[test]
    fn courier_cash_counts_only_cash_and_subtracts_expenses() {
        let orders = vec![
            Order {
                deposit: 600.0,
                ..order("o1", "u1", "2026-12-19", 2, 550.0, "cash", "water")
            },
            order("o2", "u1", "2026-12-19", 1, 300.0, "cashless", "water"),
            order("o3", "u1", "2026-12-19", 1, 0.0, "cash", "exchange"),
            Order {
                status: "sent".into(),
                ..order("o4", "u1", "2026-12-19", 5, 1250.0, "cash", "water")
            },
            order("o5", "u2", "2026-12-19", 3, 750.0, "cash", "water"),
            order("o6", "u1", "2026-12-20", 4, 1000.0, "cash", "water"),
        ];
        let expenses = vec![
            Expense {
                id: "e1".into(),
                user_id: "u1".into(),
                amount: 200.0,
                date: "2026-12-19".into(),
                ..Default::default()
            },
            Expense {
                id: "e2".into(),
                user_id: "u2".into(),
                amount: 500.0,
                date: "2026-12-19".into(),
                ..Default::default()
            },
        ];
        let deductions = vec![Deduction {
            id: "d1".into(),
            user_id: "u1".into(),
            amount: 50.0,
            date: "2026-12-19".into(),
            ..Default::default()
        }];
        let cash = courier_cash(&orders, &expenses, &deductions, "u1", "2026-12-19", 50.0);
        assert_eq!(cash.bottles, 4);
        assert_eq!(cash.delivered_count, 3);
        assert_eq!(cash.cash, 950.0);
        assert_eq!(cash.cashless, 300.0);
        assert_eq!(cash.terminal, 0.0);
        assert_eq!(cash.expenses, 200.0);
        assert_eq!(cash.deductions, 50.0);
        assert_eq!(cash.salary, 200.0);
    }

    #[test]
    fn prices_come_from_settings() {
        let mut settings = BTreeMap::new();
        settings.insert("deposit".into(), "600".into());
        settings.insert("pump_price".into(), "400".into());
        assert_eq!(deposit_per_bottle(&settings), 600.0);
        assert_eq!(pump_price(&settings), 400.0);
        let empty = BTreeMap::new();
        assert_eq!(pump_price(&empty), 0.0);
        assert_eq!(deposit_per_bottle(&empty), 600.0);
    }

    #[test]
    fn parse_holidays_ignores_malformed_entries() {
        let h = parse_holidays(Some(r#"["2026-12-21"," 2026-12-31 ","bad",null]"#));
        assert_eq!(
            h.into_iter().collect::<Vec<_>>(),
            vec!["2026-12-21", "2026-12-31"]
        );
        assert!(parse_holidays(Some("not-json")).is_empty());
    }

    #[test]
    fn workday_skips_sunday_and_holidays_but_keeps_saturday() {
        let holidays: BTreeSet<String> = ["2026-12-21", "2026-12-31"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(workday_date_iso("2026-12-19", &holidays), "2026-12-19");
        assert_eq!(
            workday_date_iso("2026-12-20", &BTreeSet::new()),
            "2026-12-21"
        );
        assert_eq!(workday_date_iso("2026-12-20", &holidays), "2026-12-22");
        assert_eq!(workday_date_iso("2026-12-31", &holidays), "2027-01-01");
    }

    #[test]
    fn previous_and_next_workday_skip_non_working_dates() {
        let holidays: BTreeSet<String> = ["2026-12-21"].into_iter().map(String::from).collect();
        assert_eq!(
            previous_workday(NaiveDate::from_ymd_opt(2026, 12, 22).unwrap(), &holidays)
                .format("%Y-%m-%d")
                .to_string(),
            "2026-12-19"
        );
        assert_eq!(
            next_workday(NaiveDate::from_ymd_opt(2026, 12, 19).unwrap(), &holidays)
                .format("%Y-%m-%d")
                .to_string(),
            "2026-12-22"
        );
    }
}
