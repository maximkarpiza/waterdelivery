use std::sync::OnceLock;

use regex::Regex;

use crate::models::Point;

fn addr_token_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[\p{L}\p{N}]+(?:[-/][\p{L}\p{N}]+)*").unwrap())
}

fn paren_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\([^)]*\)").unwrap())
}

fn house_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(\d+\p{L}?)-\d+").unwrap())
}

const ADDRESS_NOISE: &[&str] = &[
    "улица",
    "ул",
    "проспект",
    "просп",
    "пр",
    "переулок",
    "пер",
    "бульвар",
    "бул",
    "площадь",
    "пл",
    "проезд",
    "шоссе",
    "ш",
    "набережная",
    "наб",
    "микрорайон",
    "мкр",
    "квартал",
    "район",
    "город",
    "г",
    "поселок",
    "пос",
    "село",
    "деревня",
    "станица",
    "корпус",
    "корп",
    "строение",
    "стр",
    "владение",
    "вл",
];

const OFFICE_WORDS: &[&str] = &[
    "ап",
    "апп",
    "апартаменты",
    "квартира",
    "кв",
    "офис",
    "оф",
    "кабинет",
    "каб",
    "комната",
    "комн",
    "ком",
    "помещение",
    "пом",
    "павильон",
    "пав",
    "бутик",
    "секция",
    "секц",
    "этаж",
    "подъезд",
    "подьезд",
];

const ROOM_SUFFIX_WORDS: &[&str] = &["ап", "апп", "апартаменты"];

pub fn normalize_addr(s: &str) -> String {
    s.trim().to_lowercase().replace('ё', "е")
}

fn is_number_token(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_numeric())
}

fn starts_with_digit(s: &str) -> bool {
    s.chars().next().is_some_and(|c| c.is_numeric())
}

fn is_word_token(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(|c| c.is_numeric())
}

fn is_address_noise(s: &str) -> bool {
    ADDRESS_NOISE.contains(&s)
}

fn is_office_word(s: &str) -> bool {
    OFFICE_WORDS.contains(&s)
}

fn is_room_suffix_word(s: &str) -> bool {
    ROOM_SUFFIX_WORDS.contains(&s)
}

fn tokenize(s: &str) -> Vec<String> {
    addr_token_re()
        .find_iter(s)
        .map(|m| m.as_str().to_string())
        .collect()
}

/// Убирает «кв/офис/этаж/подъезд/ап» и скобки, чтобы геокодер получил
/// «Соловьяненко 115а» вместо «Соловьяненко 115а 405 Ап».
pub fn clean_query(s: &str) -> String {
    let no_parens = paren_re().replace_all(s, " ");
    let toks = tokenize(&no_parens);
    let mut out: Vec<&str> = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        let low = normalize_addr(&toks[i]);
        let next = toks
            .get(i + 1)
            .map(|t| normalize_addr(t))
            .unwrap_or_default();
        if is_room_suffix_word(&next) || (is_office_word(&low) && is_number_token(&next)) {
            i += 2;
            continue;
        }
        if is_office_word(&low) {
            i += 1;
            continue;
        }
        out.push(&toks[i]);
        i += 1;
    }
    out.join(" ")
}

/// Возвращает крайнюю справа пару «улица дом».
pub fn street_house(s: &str) -> String {
    let toks = tokenize(&normalize_addr(s));
    if toks.len() < 2 {
        return String::new();
    }
    for i in (0..toks.len() - 1).rev() {
        let (w, n) = (&toks[i], &toks[i + 1]);
        if is_word_token(w)
            && w.chars().count() >= 3
            && starts_with_digit(n)
            && !is_address_noise(w)
            && !is_office_word(w)
        {
            return format!("{} {}", w, n);
        }
    }
    String::new()
}

/// Убирает суффикс квартиры у номера дома: «Киевский 5в-93» → «Киевский 5в».
pub fn house_base(s: &str) -> String {
    house_suffix_re()
        .replace_all(&clean_query(s), "$1")
        .to_string()
}

/// Варианты запроса: полный очищенный, дом без квартиры, «улица + дом».
pub fn query_variants(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(3);
    let mut seen: Vec<String> = Vec::new();
    let mut add = |v: String| {
        let v = v.trim().to_string();
        if v.is_empty() {
            return;
        }
        let nk = normalize_addr(&v);
        if seen.contains(&nk) {
            return;
        }
        seen.push(nk);
        out.push(v);
    };
    let clean = clean_query(s);
    let base = house_base(s);
    if base != clean {
        add(base);
        add(clean);
    } else {
        add(clean);
        add(base);
    }
    add(street_house(s));
    out
}

/// Сводит адрес к словам, которые его идентифицируют.
pub fn address_tokens(s: &str) -> Vec<String> {
    let no_parens = paren_re().replace_all(s, " ");
    let toks = tokenize(&no_parens);
    let mut out: Vec<String> = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        let low = normalize_addr(&toks[i]);
        let next = toks
            .get(i + 1)
            .map(|t| normalize_addr(t))
            .unwrap_or_default();
        if is_room_suffix_word(&next) || (is_office_word(&low) && is_number_token(&next)) {
            i += 2;
            continue;
        }
        if is_address_noise(&low) || is_office_word(&low) {
            i += 1;
            continue;
        }
        out.push(low);
        i += 1;
    }
    out
}

pub fn tokens_match(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (a, b) = if a.chars().count() > b.chars().count() {
        (b, a)
    } else {
        (a, b)
    };
    if a.chars().count() < 4 {
        return false;
    }
    b.starts_with(a)
}

/// Два адреса описывают одно место (минимум два общих слова).
pub fn same_address_text(a: &str, b: &str) -> bool {
    let ta = address_tokens(a);
    let tb = address_tokens(b);
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    let mut used = vec![false; ta.len()];
    let mut matches = 0;
    for y in &tb {
        for (i, x) in ta.iter().enumerate() {
            if used[i] || !tokens_match(x, y) {
                continue;
            }
            used[i] = true;
            matches += 1;
            break;
        }
    }
    matches >= 2
}

/// Предпочитает адреса, в которых есть улица и дом.
pub fn address_score(s: &str) -> i32 {
    let mut sc = clean_query(s).chars().count() as i32;
    if !street_house(s).is_empty() {
        sc += 1000;
    }
    sc
}

pub fn first_address_token(addr: &str) -> String {
    address_tokens(addr).into_iter().next().unwrap_or_default()
}

pub fn with_city(q: &str, city: &str) -> String {
    let city = city.trim();
    if city.is_empty() {
        return q.to_string();
    }
    if normalize_addr(q).contains(&normalize_addr(city)) {
        return q.to_string();
    }
    format!("{}, {}", q, city)
}

/// Расстояние по формуле равнопромежуточной проекции (метры), достаточно
/// точное для группировки остановов.
pub fn meters_between(a: &Point, b: &Point) -> f64 {
    let dy = (b.lat - a.lat) * 110540.0;
    let dx = (b.lon - a.lon) * 111320.0 * (a.lat * std::f64::consts::PI / 180.0).cos();
    dx.hypot(dy)
}
