use std::collections::HashMap;

fn token_ranges(s: &str) -> Vec<(usize, usize)> {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].1.is_alphanumeric() {
            let start = chars[i].0;
            i += 1;
            while i < chars.len() {
                let c = chars[i].1;
                if c.is_alphanumeric() {
                    i += 1;
                } else if (c == '-' || c == '/')
                    && i + 1 < chars.len()
                    && chars[i + 1].1.is_alphanumeric()
                {
                    i += 1;
                } else {
                    break;
                }
            }
            let end = if i < chars.len() { chars[i].0 } else { s.len() };
            out.push((start, end));
        } else {
            i += 1;
        }
    }
    out
}

fn tokens(s: &str) -> Vec<&str> {
    token_ranges(s).into_iter().map(|(a, b)| &s[a..b]).collect()
}

fn strip_parens(s: &str) -> String {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].1;
        if c == '(' {
            if let Some(rel) = chars[i + 1..].iter().position(|&(_, ch)| ch == ')') {
                i = i + 1 + rel + 1;
                out.push(' ');
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

// addressNoise are words that describe the kind of object rather than the
// address itself; they are dropped before comparing or geocoding.
fn is_address_noise(w: &str) -> bool {
    matches!(
        w,
        "улица"
            | "ул"
            | "проспект"
            | "просп"
            | "пр"
            | "переулок"
            | "пер"
            | "бульвар"
            | "бул"
            | "площадь"
            | "пл"
            | "проезд"
            | "шоссе"
            | "ш"
            | "набережная"
            | "наб"
            | "микрорайон"
            | "мкр"
            | "квартал"
            | "район"
            | "город"
            | "г"
            | "поселок"
            | "пос"
            | "село"
            | "деревня"
            | "станица"
            | "корпус"
            | "корп"
            | "строение"
            | "стр"
            | "владение"
            | "вл"
    )
}

// officeWords mark a room, office or apartment number that is not part of the
// street address.
fn is_office_word(w: &str) -> bool {
    matches!(
        w,
        "ап" | "апп"
            | "апартаменты"
            | "квартира"
            | "кв"
            | "офис"
            | "оф"
            | "кабинет"
            | "каб"
            | "комната"
            | "комн"
            | "ком"
            | "помещение"
            | "пом"
            | "павильон"
            | "пав"
            | "бутик"
            | "секция"
            | "секц"
            | "этаж"
            | "подъезд"
            | "подьезд"
    )
}

pub(crate) fn normalize_addr(s: &str) -> String {
    s.trim().to_lowercase().replace('ё', "е")
}

fn is_number_token(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    s.chars().all(|c| c.is_numeric())
}

fn starts_with_digit(s: &str) -> bool {
    match s.chars().next() {
        Some(c) => c.is_numeric(),
        None => false,
    }
}

fn is_word_token(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    s.chars().all(|c| !c.is_numeric())
}

// cleanQuery drops office/apartment qualifiers from an address so the
// geocoder sees "Соловьяненко 115а" instead of "Соловьяненко 115а 405 Ап".
pub(crate) fn clean_query(s: &str) -> String {
    let stripped = strip_parens(s);
    let toks = tokens(&stripped);
    let mut out: Vec<&str> = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        let low = normalize_addr(toks[i]);
        let next = if i + 1 < toks.len() {
            normalize_addr(toks[i + 1])
        } else {
            String::new()
        };
        if is_office_word(&next) || (is_office_word(&low) && is_number_token(&next)) {
            i += 2;
            continue;
        }
        if is_office_word(&low) {
            i += 1;
            continue;
        }
        out.push(toks[i]);
        i += 1;
    }
    out.join(" ")
}

// streetHouse returns the rightmost "street house" pair in the address.
pub(crate) fn street_house(s: &str) -> String {
    let norm = normalize_addr(s);
    let toks = tokens(&norm);
    if toks.len() >= 2 {
        for i in (0..toks.len() - 1).rev() {
            let w = toks[i];
            let n = toks[i + 1];
            if is_word_token(w)
                && w.chars().count() >= 3
                && starts_with_digit(n)
                && !is_address_noise(w)
                && !is_office_word(w)
            {
                return format!("{} {}", w, n);
            }
        }
    }
    String::new()
}

// queryVariants are fallbacks tried when the full address is not found.
pub(crate) fn query_variants(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(3);
    let mut seen: HashMap<String, bool> = HashMap::new();
    let mut add = |v: &str| {
        let v = v.trim();
        let key = normalize_addr(v);
        if v.is_empty() || seen.contains_key(&key) {
            return;
        }
        seen.insert(key, true);
        out.push(v.to_string());
    };
    let clean = clean_query(s);
    let base = house_base(s);
    if base != clean {
        add(&base);
        add(&clean);
    } else {
        add(&clean);
        add(&base);
    }
    add(&street_house(s));
    out
}

// houseBase drops the room/office suffix from a house number:
// "Киевский 5в-93" -> "Киевский 5в".
pub(crate) fn house_base(s: &str) -> String {
    let cleaned = clean_query(s);
    let chars: Vec<(usize, char)> = cleaned.char_indices().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].1.is_ascii_digit() {
            let start_byte = chars[i].0;
            let mut j = i;
            while j < chars.len() && chars[j].1.is_ascii_digit() {
                j += 1;
            }
            let prefix_end_char = if j < chars.len() && chars[j].1.is_alphabetic() {
                j + 1
            } else {
                j
            };
            if prefix_end_char + 1 < chars.len()
                && chars[prefix_end_char].1 == '-'
                && chars[prefix_end_char + 1].1.is_ascii_digit()
            {
                let mut m = prefix_end_char + 1;
                while m < chars.len() && chars[m].1.is_ascii_digit() {
                    m += 1;
                }
                let prefix_end_byte = chars[prefix_end_char].0;
                out.push_str(&cleaned[start_byte..prefix_end_byte]);
                i = m;
                continue;
            }
        }
        out.push(chars[i].1);
        i += 1;
    }
    out
}

// addressTokens reduces an address to the words that identify it.
pub(crate) fn address_tokens(s: &str) -> Vec<String> {
    let stripped = strip_parens(s);
    let toks = tokens(&stripped);
    let mut out: Vec<String> = Vec::with_capacity(toks.len());
    let mut i = 0;
    while i < toks.len() {
        let low = normalize_addr(toks[i]);
        let next = if i + 1 < toks.len() {
            normalize_addr(toks[i + 1])
        } else {
            String::new()
        };
        if is_office_word(&next) || (is_office_word(&low) && is_number_token(&next)) {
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

pub(crate) fn tokens_match(a: &str, b: &str) -> bool {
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

// sameAddressText reports whether two pasted addresses describe the same place.
pub(crate) fn same_address_text(a: &str, b: &str) -> bool {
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

// addressScore prefers addresses that still contain a street and house.
pub(crate) fn address_score(s: &str) -> i32 {
    let mut sc = clean_query(s).chars().count() as i32;
    if !street_house(s).is_empty() {
        sc += 1000;
    }
    sc
}

// addressPrefix returns the leading "street house" part of an address.
pub(crate) fn address_prefix(s: &str) -> String {
    let toks = tokens(s);
    for i in 0..toks.len().saturating_sub(1) {
        let w = normalize_addr(toks[i]);
        let n = toks[i + 1];
        if is_word_token(&w)
            && w.chars().count() >= 3
            && starts_with_digit(n)
            && !is_address_noise(&w)
            && !is_office_word(&w)
        {
            return toks[..i + 2].join(" ");
        }
    }
    String::new()
}

// stripTrailingNumbers drops number tokens from the end of an address.
pub(crate) fn strip_trailing_numbers(s: &str) -> String {
    let mut toks: Vec<&str> = s.split_whitespace().collect();
    while toks.len() > 1 && starts_with_digit(toks[toks.len() - 1]) {
        toks.pop();
    }
    toks.join(" ")
}

// suggestQueryVariants lists the spellings tried for address suggestions.
pub(crate) fn suggest_query_variants(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(4);
    let mut seen: HashMap<String, bool> = HashMap::new();
    let mut add = |v: &str| {
        let v = v.trim();
        let key = normalize_addr(v);
        if v.chars().count() < 2 || seen.contains_key(&key) {
            return;
        }
        seen.insert(key, true);
        out.push(v.to_string());
    };
    let clean = clean_query(s);
    let p = address_prefix(s);
    if !p.is_empty() {
        add(&p);
        add(&house_base(&p));
    }
    add(&clean);
    add(&house_base(s));
    add(&strip_trailing_numbers(&clean));
    out.truncate(4);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_query_drops_office_words() {
        let cases = [
            ("Соловьяненко 115а 405 Ап", "Соловьяненко 115а"),
            ("Соловьяненко 115а 407 Ап", "Соловьяненко 115а"),
            ("Артема 112-59 код 20", "Артема 112-59 код 20"),
            ("кв 20 Заречная 112-59", "Заречная 112-59"),
            ("Панфилова 21-101 7 корпус", "Панфилова 21-101 7 корпус"),
        ];
        for (input, want) in cases {
            assert_eq!(clean_query(input), want, "clean_query({input:?})");
        }
    }

    #[test]
    fn query_variants_house_first() {
        let cases: [(&str, &[&str]); 4] = [
            ("Кутузова 25-14", &["Кутузова 25", "Кутузова 25-14"]),
            ("Мира 3е-43", &["Мира 3е", "Мира 3е-43"]),
            ("Киевский 5в-93", &["Киевский 5в", "Киевский 5в-93"]),
            ("Артёма 159", &["Артёма 159"]),
        ];
        for (input, want) in cases {
            let got = query_variants(input);
            let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
            assert_eq!(got, want, "query_variants({input:?})");
        }
    }

    #[test]
    fn same_address_text_cases() {
        let cases = [
            ("Соловьяненко 115а 405 Ап", "Соловьяненко 115а 407 Ап", true),
            ("Куйб налог 510 Куйбышева 143а", "Куйб Налог 413", true),
            ("Куйб Налог 413", "Куйбышевская налоговая 204", true),
            ("Куйбышева 143а", "Куйб налог 510 Куйбышева 143а", true),
            ("Куйбышева 147-34", "Куйб налог 510 Куйбышева 143а", false),
            ("Мира 3е-43", "Мира 11а катюша", false),
            ("Киевский 35-45", "Киевский 18-56", false),
            ("Артёма 98-103", "Артёма 185а-134", false),
        ];
        for (a, b, want) in cases {
            assert_eq!(
                same_address_text(a, b),
                want,
                "same_address_text({a:?}, {b:?})"
            );
        }
    }

    #[test]
    fn suggest_query_variants_cases() {
        let cases: [(&str, &[&str]); 4] = [
            (
                "Артема 112-59 код 20",
                &[
                    "Артема 112-59",
                    "Артема 112",
                    "Артема 112-59 код 20",
                    "Артема 112 код 20",
                ],
            ),
            (
                "Щорса 110-206 Вниз Елки",
                &[
                    "Щорса 110-206",
                    "Щорса 110",
                    "Щорса 110-206 Вниз Елки",
                    "Щорса 110 Вниз Елки",
                ],
            ),
            (
                "Вишневского роддом 22к",
                &["Вишневского роддом 22к", "Вишневского роддом"],
            ),
            ("Мира", &["Мира"]),
        ];
        for (input, want) in cases {
            let got = suggest_query_variants(input);
            let want: Vec<String> = want.iter().map(|s| s.to_string()).collect();
            assert_eq!(got, want, "suggest_query_variants({input:?})");
        }
    }
}
