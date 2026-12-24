//! Spanish (es) text normalizer.

use super::common::{
    collapse_ws, is_latin_alnum_or_slash, next_char, normalize_codes_and_phones,
    normalize_fractions_and_math, normalize_numeric_dates, normalize_numeric_ranges,
    normalize_short_model_codes, normalize_unicode_minus, normalize_web_files_versions,
    normalize_zero_padded_hyphen_codes, prev_char, replace_bounded, strip_dot_space_seps,
    HardTextLang, MathFracWords,
};
use regex::{Captures, Regex};
use std::collections::HashMap;
use std::sync::OnceLock;

const ES_ONES: &[&str] = &[
    "cero",
    "uno",
    "dos",
    "tres",
    "cuatro",
    "cinco",
    "seis",
    "siete",
    "ocho",
    "nueve",
    "diez",
    "once",
    "doce",
    "trece",
    "catorce",
    "quince",
    "dieciséis",
    "diecisiete",
    "dieciocho",
    "diecinueve",
    "veinte",
    "veintiuno",
    "veintidós",
    "veintitrés",
    "veinticuatro",
    "veinticinco",
    "veintiséis",
    "veintisiete",
    "veintiocho",
    "veintinueve",
];
const ES_TENS: &[&str] = &[
    "",
    "diez",
    "veinte",
    "treinta",
    "cuarenta",
    "cincuenta",
    "sesenta",
    "setenta",
    "ochenta",
    "noventa",
];
const ES_HUNDREDS: &[&str] = &[
    "",
    "ciento",
    "doscientos",
    "trescientos",
    "cuatrocientos",
    "quinientos",
    "seiscientos",
    "setecientos",
    "ochocientos",
    "novecientos",
];
const ES_MONTHS: &[&str] = &[
    "",
    "enero",
    "febrero",
    "marzo",
    "abril",
    "mayo",
    "junio",
    "julio",
    "agosto",
    "septiembre",
    "octubre",
    "noviembre",
    "diciembre",
];
const ES_LETTERS: [&str; 26] = [
    "a",
    "be",
    "ce",
    "de",
    "e",
    "efe",
    "ge",
    "hache",
    "i",
    "jota",
    "ka",
    "ele",
    "eme",
    "ene",
    "o",
    "pe",
    "cu",
    "erre",
    "ese",
    "te",
    "u",
    "uve",
    "doble uve",
    "equis",
    "i griega",
    "zeta",
];

fn es_apocopate(w: String) -> String {
    if let Some(stem) = w.strip_suffix("veintiuno") {
        format!("{stem}veintiún")
    } else if let Some(stem) = w.strip_suffix("uno") {
        format!("{stem}un")
    } else {
        w
    }
}

pub fn es_int_to_words(n: i128) -> String {
    if n == i128::MIN {
        return n.to_string();
    }
    if n < 0 {
        return format!("menos {}", es_int_to_words(-n));
    }
    if n < 30 {
        return ES_ONES[n as usize].to_string();
    }
    if n < 100 {
        let (q, r) = (n / 10, n % 10);
        return if r == 0 {
            ES_TENS[q as usize].to_string()
        } else {
            format!("{} y {}", ES_TENS[q as usize], ES_ONES[r as usize])
        };
    }
    if n == 100 {
        return "cien".to_string();
    }
    if n < 1000 {
        let (q, r) = (n / 100, n % 100);
        return if r == 0 {
            ES_HUNDREDS[q as usize].to_string()
        } else {
            format!("{} {}", ES_HUNDREDS[q as usize], es_int_to_words(r))
        };
    }
    if n < 1_000_000 {
        let (q, r) = (n / 1000, n % 1000);
        let head = if q == 1 {
            "mil".to_string()
        } else {
            format!("{} mil", es_apocopate(es_int_to_words(q)))
        };
        return if r == 0 {
            head
        } else {
            format!("{head} {}", es_int_to_words(r))
        };
    }
    if n < 1_000_000_000_000 {
        let (q, r) = (n / 1_000_000, n % 1_000_000);
        let head = if q == 1 {
            "un millón".to_string()
        } else {
            format!("{} millones", es_apocopate(es_int_to_words(q)))
        };
        return if r == 0 {
            head
        } else {
            format!("{head} {}", es_int_to_words(r))
        };
    }
    es_digits_to_words(&n.to_string())
}

fn es_digits_to_words(s: &str) -> String {
    s.bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| ES_ONES[(b - b'0') as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parse European-formatted Spanish decimal or thousands-dotted integer.
/// e.g. `6,1` -> `seis coma uno`, `1.250` -> `mil doscientos cincuenta`, `1.250,50` -> decimal.
fn es_split_num(raw: &str) -> (bool, String, Option<String>) {
    let neg = raw.starts_with('-');
    let body = raw.trim_start_matches(['+', '-']);
    if let Some((ip, fp)) = body.split_once(',') {
        return (neg, strip_dot_space_seps(ip), Some(fp.to_string()));
    }
    if let Some((ip, fp)) = body.split_once('.') {
        // Dot with 3 digits and no other dots: thousands separator unless leading 0 (e.g. `0.250`)
        let is_thousands = fp.len() == 3
            && fp.bytes().all(|b| b.is_ascii_digit())
            && !ip.is_empty()
            && ip.len() <= 3
            && ip != "0";
        if is_thousands || body.matches('.').count() >= 2 {
            return (neg, strip_dot_space_seps(body), None);
        }
        return (neg, strip_dot_space_seps(ip), Some(fp.to_string()));
    }
    (neg, strip_dot_space_seps(body), None)
}

pub fn es_decimal_to_words(num_s: &str) -> String {
    let (neg, ip, fp_opt) = es_split_num(num_s);
    let head = if ip.is_empty() {
        "cero".to_string()
    } else {
        es_int_to_words(ip.parse().unwrap_or(0))
    };
    let val = if let Some(fp) = fp_opt {
        let tail = if fp.len() <= 2 && !fp.starts_with('0') {
            es_int_to_words(fp.parse().unwrap_or(0))
        } else {
            es_digits_to_words(&fp)
        };
        format!("{head} coma {tail}")
    } else {
        head
    };
    if neg {
        format!("menos {val}")
    } else {
        val
    }
}

fn es_currency_to_words(num_s: &str, sing: &str, plur: &str, sub_s: &str, sub_p: &str) -> String {
    let (neg, ip, fp_opt) = es_split_num(num_s);
    let pref = if neg { "menos " } else { "" };
    let n_int: i128 = ip.parse().unwrap_or(0);
    if let Some(fp) = fp_opt {
        if fp.len() == 2 {
            let cents: i128 = fp.parse().unwrap_or(0);
            let unit = if n_int == 1 { sing } else { plur };
            let int_w = if n_int == 1 && !sing.ends_with('a') {
                "un".to_string()
            } else {
                es_int_to_words(n_int)
            };
            if cents == 0 {
                return format!("{pref}{int_w} {unit}");
            }
            if n_int == 0 {
                let c_u = if cents == 1 { sub_s } else { sub_p };
                let c_w = if cents == 1 {
                    "un".to_string()
                } else {
                    es_int_to_words(cents)
                };
                return format!("{pref}{c_w} {c_u}");
            }
            return format!("{pref}{int_w} {unit} con {}", es_int_to_words(cents));
        }
        return format!("{pref}{} {plur}", es_decimal_to_words(num_s));
    }
    let unit = if n_int == 1 { sing } else { plur };
    let int_w = if n_int == 1 && !sing.ends_with('a') {
        "un".to_string()
    } else {
        es_int_to_words(n_int)
    };
    format!("{pref}{int_w} {unit}")
}

fn es_ordinal_to_words(n: u32, fem: bool) -> Option<String> {
    let base = match n {
        1 => "primer",
        2 => "segund",
        3 => "tercer",
        4 => "cuart",
        5 => "quint",
        6 => "sext",
        7 => "séptim",
        8 => "octav",
        9 => "noven",
        10 => "décim",
        11 => "undécim",
        12 => "duodécim",
        20 => "vigésim",
        30 => "trigésim",
        50 => "quincuagésim",
        100 => "centésim",
        _ => return None,
    };
    Some(format!("{base}{}", if fem { "a" } else { "o" }))
}

fn es_format_date(day: u32, month: u32, year: Option<i128>, _prefix: &str) -> String {
    let d_w = es_int_to_words(day as i128);
    let m_w = ES_MONTHS.get(month as usize).copied().unwrap_or("");
    if let Some(y) = year {
        format!("{d_w} de {m_w} de {}", es_int_to_words(y))
    } else {
        format!("{d_w} de {m_w}")
    }
}

fn es_hard_cfg() -> &'static HardTextLang {
    static CFG: OnceLock<HardTextLang> = OnceLock::new();
    CFG.get_or_init(|| HardTextLang {
        dot: "punto",
        version_dot: "punto",
        slash: "barra",
        at: "arroba",
        dash: "guion",
        underscore: "guion bajo",
        colon: "dos puntos",
        plus: "más",
        number_word: "número",
        digits: [
            "cero", "uno", "dos", "tres", "cuatro", "cinco", "seis", "siete", "ocho", "nueve",
        ],
        letters: Some(ES_LETTERS),
        date_preps: &[
            "el", "del", "al", "hasta", "desde", "antes", "después", "día",
        ],
        phone_preps: &[
            "llame",
            "llama",
            "llamar",
            "al",
            "teléfono",
            "tel",
            "número",
        ],
        int_to_words: es_int_to_words,
        format_date: es_format_date,
    })
}

struct EsTables {
    units_sp: HashMap<&'static str, (&'static str, &'static str)>,
    re_numero: Regex,
    re_h_range: Regex,
    re_dur_hm: Regex,
    re_colon_range: Regex,
    re_colon_time: Regex,
    re_million_euro: Regex,
    re_euro: Regex,
    re_dollar: Regex,
    re_pound: Regex,
    re_percent: Regex,
    re_ordinal: Regex,
    re_num_unit: Regex,
    re_unit_standalone: Regex,
    re_gate_code: Regex,
    re_24_7: Regex,
    re_abbrevs: Vec<(Regex, &'static str)>,
    re_num: Regex,
}

fn es_tables() -> &'static EsTables {
    static T: OnceLock<EsTables> = OnceLock::new();
    T.get_or_init(|| {
        let ip = r"(?:\d{1,3}(?:[.\s\u{00a0}]\d{3})+|\d+)";
        let units_sp: HashMap<&'static str, (&'static str, &'static str)> = [
            ("°C", ("grado Celsius", "grados Celsius")),
            ("℃", ("grado Celsius", "grados Celsius")),
            ("°F", ("grado Fahrenheit", "grados Fahrenheit")),
            ("°", ("grado", "grados")),
            ("km/h", ("kilómetro por hora", "kilómetros por hora")),
            ("m/s²", ("metro por segundo al cuadrado", "metros por segundo al cuadrado")),
            ("m/s", ("metro por segundo", "metros por segundo")),
            ("m²", ("metro cuadrado", "metros cuadrados")),
            ("m³", ("metro cúbico", "metros cúbicos")),
            ("kWh", ("kilovatio hora", "kilovatios hora")),
            ("km", ("kilómetro", "kilómetros")),
            ("cm", ("centímetro", "centímetros")),
            ("mm", ("milímetro", "milímetros")),
            ("kg", ("kilogramo", "kilogramos")),
            ("mg", ("miligramo", "miligramos")),
            ("ml", ("mililitro", "mililitros")),
            ("ms", ("milisegundo", "milisegundos")),
            ("Hz", ("hercio", "hercios")),
            ("kHz", ("kilohercio", "kilohercios")),
            ("MHz", ("megahercio", "megahercios")),
            ("GHz", ("gigahercio", "gigahercios")),
            ("KB", ("kilobyte", "kilobytes")),
            ("MB", ("megabyte", "megabytes")),
            ("GB", ("gigabyte", "gigabytes")),
            ("TB", ("terabyte", "terabytes")),
            ("kW", ("kilovatio", "kilovatios")),
            ("MW", ("megavatio", "megavatios")),
            ("dB", ("decibelio", "decibelios")),
            ("m", ("metro", "metros")),
        ]
        .into_iter()
        .collect();

        EsTables {
            units_sp,
            re_numero: Regex::new(r"(?i)\bn\.?º\s*([A-Z0-9]+(?:-[A-Z0-9]+)*)\b").unwrap(),
            re_h_range: Regex::new(r"(?i)\b([01]?\d|2[0-3])\s*[-–—]\s*([01]?\d|2[0-3])\s*h\b")
                .unwrap(),
            re_dur_hm: Regex::new(r"(?i)\b(\d{1,2})\s*h\s*([0-5]\d)\b").unwrap(),
            re_colon_range: Regex::new(
                r"\b([01]?\d|2[0-3]):([0-5]\d)\s*[-–—]\s*([01]?\d|2[0-3]):([0-5]\d)\b"
            )
            .unwrap(),
            re_colon_time: Regex::new(r"\b([01]?\d|2[0-3]):([0-5]\d)\b").unwrap(),
            re_million_euro: Regex::new(&format!(r"(-?{ip}(?:,\d+)?)\s*(M€|Md€|k€)")).unwrap(),
            re_euro: Regex::new(&format!(
                r"(-?{ip}(?:,\d+)?)\s*€|(-?)€\s*({ip}(?:,\d+)?)"
            ))
            .unwrap(),
            re_dollar: Regex::new(&format!(
                r"(-?)(?:US)?\$\s*({ip}(?:[,.]\d+)?)|(-?{ip}(?:[,.]\d+)?)\s*(?:US)?\$"
            ))
            .unwrap(),
            re_pound: Regex::new(&format!(
                r"(-?)£\s*({ip}(?:[,.]\d+)?)|(-?{ip}(?:[,.]\d+)?)\s*£"
            ))
            .unwrap(),
            re_percent: Regex::new(&format!(r"(-?{ip}(?:[,.]\d+)?)\s*%")).unwrap(),
            re_ordinal: Regex::new(r"\b(\d{1,3})\.?([ºª])").unwrap(),
            re_num_unit: Regex::new(&format!(
                r"(-?{ip}(?:[,.]\d+)?)(?:\s*(km/h|m/s²|m/s|°C|℃|°F|°|m²|m³|kWh|kHz|MHz|GHz|Hz|KB|MB|GB|TB|kW|MW|dB|km|cm|mm|kg|mg|ml|ms)|\s+(m))"
            ))
            .unwrap(),
            re_unit_standalone: Regex::new(r"(?i)\b(km/h|m/s)\b").unwrap(),
            re_gate_code: Regex::new(
                r"\b((?i:puerta|andén|vía|sala|vuelo|terminal|piso|planta|mesa|habitación|bloque|asiento|apartamento))\s+(?:([A-Z])(\d{1,4})|(\d{1,4})([A-Z]))\b"
            )
            .unwrap(),
            re_24_7: Regex::new(r"\b24/7\b").unwrap(),
            re_abbrevs: vec![
                (Regex::new(r"\bUS\$").unwrap(), "dólares estadounidenses"),
                (Regex::new(r"(?i)\bc/\s+").unwrap(), "calle "),
                (Regex::new(r"\bSr\.").unwrap(), "Señor"),
                (Regex::new(r"\bSra\.").unwrap(), "Señora"),
                (Regex::new(r"\bSrta\.").unwrap(), "Señorita"),
                (Regex::new(r"\bDr\.").unwrap(), "Doctor"),
                (Regex::new(r"\bDra\.").unwrap(), "Doctora"),
                (Regex::new(r"(?i)\bp\.\s*ej\.").unwrap(), "por ejemplo"),
                (Regex::new(r"(?i)\betc\.").unwrap(), "etcétera"),
            ],
            re_num: Regex::new(&format!(r"(-?{ip})(?:,(\d+))?")).unwrap(),
        }
    })
}

fn es_speak_time(hh: i128, mm: i128) -> String {
    let hw = if hh == 1 {
        "una".to_string()
    } else {
        es_int_to_words(hh)
    };
    if mm == 0 {
        if hh == 1 {
            "una en punto".to_string()
        } else {
            format!("{hw} horas")
        }
    } else if mm < 10 {
        format!("{hw} cero {}", ES_ONES[mm as usize])
    } else {
        format!("{hw} {}", es_int_to_words(mm))
    }
}

pub fn normalize_es(text: &str) -> String {
    let t = es_tables();
    let cfg = es_hard_cfg();

    let s = normalize_unicode_minus(text);
    let s = normalize_web_files_versions(&s, cfg);
    let s = normalize_numeric_dates(&s, cfg, false);

    // `n.º 7`, `n.º 773102`, `n.º 3B`, `n.º A12` before long-ID pass
    let s = t
        .re_numero
        .replace_all(&s, |c: &Captures| {
            let body = &c[1];
            if body.bytes().all(|b| b.is_ascii_digit()) {
                if body.len() >= 5 || (body.len() >= 2 && body.starts_with('0')) {
                    format!("número {}", es_digits_to_words(body))
                } else {
                    format!("número {}", es_int_to_words(body.parse().unwrap_or(0)))
                }
            } else {
                let spoken = body
                    .split('-')
                    .map(|seg| cfg.speak_code_segment(seg))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("número {spoken}")
            }
        })
        .into_owned();

    let s = normalize_codes_and_phones(&s, cfg);
    let s = normalize_zero_padded_hyphen_codes(&s, cfg);

    // Time ranges, durations, colon times
    let s = t
        .re_h_range
        .replace_all(&s, |c: &Captures| {
            format!(
                "{} a {} horas",
                es_int_to_words(c[1].parse().unwrap_or(0)),
                es_int_to_words(c[2].parse().unwrap_or(0))
            )
        })
        .into_owned();
    let s = t
        .re_dur_hm
        .replace_all(&s, |c: &Captures| {
            let h: i128 = c[1].parse().unwrap_or(0);
            let m: i128 = c[2].parse().unwrap_or(0);
            let h_unit = if h == 1 { "hora" } else { "horas" };
            let hw = if h == 1 {
                "una".to_string()
            } else {
                es_int_to_words(h)
            };
            if m == 0 {
                format!("{hw} {h_unit}")
            } else {
                format!("{hw} {h_unit} {}", es_int_to_words(m))
            }
        })
        .into_owned();
    let s = t
        .re_colon_range
        .replace_all(&s, |c: &Captures| {
            format!(
                "{} a {}",
                es_speak_time(c[1].parse().unwrap_or(0), c[2].parse().unwrap_or(0)),
                es_speak_time(c[3].parse().unwrap_or(0), c[4].parse().unwrap_or(0))
            )
        })
        .into_owned();
    let s = replace_bounded(
        &t.re_colon_time,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_alphanumeric() || c == ':')
                && !next_char(src, end).is_some_and(|c| c.is_alphanumeric() || c == ':')
        },
        |c| es_speak_time(c[1].parse().unwrap_or(0), c[2].parse().unwrap_or(0)),
    );

    // Numeric ranges & fractions/math
    let s = normalize_numeric_ranges(&s, "a", false, es_decimal_to_words);
    const ES_MATH: MathFracWords = MathFracWords {
        and_half: "y medio",
        half: "medio",
        quarter: "un cuarto",
        three_quarters: "tres cuartos",
        third: "un tercio",
        two_thirds: "dos tercios",
        plus: "más",
        minus: "menos",
        times: "por",
        by: "por",
        equals: "es igual a",
        plus_minus: "más menos",
        gte: "mayor o igual a",
        lte: "menor o igual a",
    };
    let s = normalize_fractions_and_math(&s, &ES_MATH, true);

    // Currencies
    let s = replace_bounded(
        &t.re_million_euro,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_latin_alnum_or_slash),
        |c| {
            let suf = match &c[2] {
                "M€" => "millones de euros",
                "Md€" => "mil millones de euros",
                _ => "mil euros",
            };
            format!("{} {suf}", es_decimal_to_words(&c[1]))
        },
    );
    let s = replace_bounded(
        &t.re_euro,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_latin_alnum_or_slash),
        |c| {
            let num = if let Some(m1) = c.get(1) {
                m1.as_str().to_string()
            } else {
                format!("{}{}", &c[2], &c[3])
            };
            es_currency_to_words(&num, "euro", "euros", "céntimo", "céntimos")
        },
    );
    let s = replace_bounded(
        &t.re_dollar,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_latin_alnum_or_slash),
        |c| {
            let num = if let Some(m2) = c.get(2) {
                format!("{}{}", &c[1], m2.as_str())
            } else {
                c[3].to_string()
            };
            es_currency_to_words(&num, "dólar", "dólares", "centavo", "centavos")
        },
    );
    let s = replace_bounded(
        &t.re_pound,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_latin_alnum_or_slash),
        |c| {
            let num = if let Some(m2) = c.get(2) {
                format!("{}{}", &c[1], m2.as_str())
            } else {
                c[3].to_string()
            };
            es_currency_to_words(&num, "libra", "libras", "penique", "peniques")
        },
    );

    // Percentages & ordinals
    let s = replace_bounded(
        &t.re_percent,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_latin_alnum_or_slash),
        |c| format!("{} por ciento", es_decimal_to_words(&c[1])),
    );
    let s = t
        .re_ordinal
        .replace_all(&s, |c: &Captures| {
            let n: u32 = c[1].parse().unwrap_or(0);
            let fem = &c[2] == "ª";
            es_ordinal_to_words(n, fem).unwrap_or_else(|| es_int_to_words(n as i128))
        })
        .into_owned();

    // Number + unit & standalone compound units
    let s = replace_bounded(
        &t.re_num_unit,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_latin_alnum_or_slash)
                && !next_char(src, end).is_some_and(|c| c.is_alphanumeric())
        },
        |c| {
            let num_s = &c[1];
            let unit = c.get(2).or_else(|| c.get(3)).unwrap().as_str();
            let &(sing, plur) = t.units_sp.get(unit).unwrap();
            let (_, ip, fp) = es_split_num(num_s);
            let is_one = fp.is_none() && ip == "1";
            let num_w = if is_one {
                "un".to_string()
            } else {
                es_decimal_to_words(num_s)
            };
            format!("{num_w} {}", if is_one { sing } else { plur })
        },
    );
    let s = t
        .re_unit_standalone
        .replace_all(&s, |c: &Captures| {
            if c[1].eq_ignore_ascii_case("km/h") {
                "kilómetros por hora".to_string()
            } else {
                "metros por segundo".to_string()
            }
        })
        .into_owned();

    // Gate/seat codes (`puerta B12`, `asiento 14C`), model codes, 24/7 & abbreviations
    let s = t
        .re_gate_code
        .replace_all(&s, |c: &Captures| {
            if let (Some(let_), Some(dig)) = (c.get(2), c.get(3)) {
                format!(
                    "{} {} {}",
                    &c[1],
                    cfg.letter_name(let_.as_str().chars().next().unwrap()),
                    es_int_to_words(dig.as_str().parse().unwrap_or(0))
                )
            } else {
                let dig = c.get(4).unwrap().as_str();
                let let_ = c.get(5).unwrap().as_str();
                format!(
                    "{} {} {}",
                    &c[1],
                    es_int_to_words(dig.parse().unwrap_or(0)),
                    cfg.letter_name(let_.chars().next().unwrap())
                )
            }
        })
        .into_owned();
    let s = normalize_short_model_codes(&s, cfg);
    let s = t.re_24_7.replace_all(&s, "veinticuatro siete").into_owned();
    let mut s = s;
    for (re, repl) in &t.re_abbrevs {
        s = re.replace_all(&s, *repl).into_owned();
    }

    // Remaining numbers & decimals
    let s = replace_bounded(
        &t.re_num,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_latin_alnum_or_slash)
                && !next_char(src, end).is_some_and(is_latin_alnum_or_slash)
        },
        |c| {
            if let Some(fp) = c.get(2) {
                es_decimal_to_words(&format!("{},{}", &c[1], fp.as_str()))
            } else {
                es_decimal_to_words(&c[1])
            }
        },
    );

    collapse_ws(&s)
}
