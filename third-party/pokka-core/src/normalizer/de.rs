//! German (de) text normalizer.

use super::common::{
    collapse_ws, is_latin_alnum_or_slash, next_char, normalize_codes_and_phones,
    normalize_fractions_and_math, normalize_numeric_dates, normalize_numeric_ranges,
    normalize_short_model_codes, normalize_unicode_minus, normalize_web_files_versions,
    normalize_zero_padded_hyphen_codes, preceded_by_any_word, prev_char, replace_bounded,
    strip_dot_space_seps, HardTextLang, MathFracWords,
};
use regex::{Captures, Regex};
use std::collections::HashMap;
use std::sync::OnceLock;

const DE_ONES: &[&str] = &[
    "null",
    "eins",
    "zwei",
    "drei",
    "vier",
    "fünf",
    "sechs",
    "sieben",
    "acht",
    "neun",
    "zehn",
    "elf",
    "zwölf",
    "dreizehn",
    "vierzehn",
    "fünfzehn",
    "sechzehn",
    "siebzehn",
    "achtzehn",
    "neunzehn",
];
const DE_TENS: &[&str] = &[
    "", "zehn", "zwanzig", "dreißig", "vierzig", "fünfzig", "sechzig", "siebzig", "achtzig",
    "neunzig",
];
const DE_MONTHS: &[&str] = &[
    "",
    "Januar",
    "Februar",
    "März",
    "April",
    "Mai",
    "Juni",
    "Juli",
    "August",
    "September",
    "Oktober",
    "November",
    "Dezember",
];
const DE_LETTERS: [&str; 26] = [
    "A", "Be", "Ce", "De", "E", "Ef", "Ge", "Ha", "I", "Jott", "Ka", "El", "Em", "En", "O", "Pe",
    "Ku", "Er", "Es", "Te", "U", "Vau", "We", "Ix", "Ypsilon", "Zett",
];
const DE_OBLIQUE_DATE_PREPS: &[&str] = &[
    "am", "zum", "vom", "im", "dem", "den", "seit", "ab", "bis", "nach", "vor",
];

fn de_sub_thousand(n: i128, final_eins: bool) -> String {
    if n < 20 {
        return if n == 1 && !final_eins {
            "ein".to_string()
        } else {
            DE_ONES[n as usize].to_string()
        };
    }
    if n < 100 {
        let (q, r) = (n / 10, n % 10);
        return if r == 0 {
            DE_TENS[q as usize].to_string()
        } else {
            let one = if r == 1 { "ein" } else { DE_ONES[r as usize] };
            format!("{one}und{}", DE_TENS[q as usize])
        };
    }
    let (q, r) = (n / 100, n % 100);
    let h = if q == 1 {
        "einhundert".to_string()
    } else {
        format!("{}hundert", DE_ONES[q as usize])
    };
    if r == 0 {
        h
    } else {
        format!("{h}{}", de_sub_thousand(r, final_eins))
    }
}

pub fn de_int_to_words(n: i128) -> String {
    if n == i128::MIN {
        return n.to_string();
    }
    if n < 0 {
        return format!("minus {}", de_int_to_words(-n));
    }
    if n < 1000 {
        return de_sub_thousand(n, true);
    }
    if n < 1_000_000 {
        let (q, r) = (n / 1000, n % 1000);
        let head = if q == 1 {
            "eintausend".to_string()
        } else {
            format!("{}tausend", de_sub_thousand(q, false))
        };
        return if r == 0 {
            head
        } else {
            format!("{head}{}", de_sub_thousand(r, true))
        };
    }
    if n < 1_000_000_000 {
        let (q, r) = (n / 1_000_000, n % 1_000_000);
        let head = if q == 1 {
            "eine Million".to_string()
        } else {
            format!("{} Millionen", de_int_to_words(q))
        };
        return if r == 0 {
            head
        } else {
            format!("{head} {}", de_int_to_words(r))
        };
    }
    if n < 1_000_000_000_000 {
        let (q, r) = (n / 1_000_000_000, n % 1_000_000_000);
        let head = if q == 1 {
            "eine Milliarde".to_string()
        } else {
            format!("{} Milliarden", de_int_to_words(q))
        };
        return if r == 0 {
            head
        } else {
            format!("{head} {}", de_int_to_words(r))
        };
    }
    de_digits_to_words(&n.to_string())
}

fn de_digits_to_words(s: &str) -> String {
    s.bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| DE_ONES[(b - b'0') as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

fn de_ordinal_stem(n: u32) -> String {
    match n {
        1 => "erst".to_string(),
        3 => "dritt".to_string(),
        7 => "siebt".to_string(),
        8 => "acht".to_string(),
        2..=19 => format!("{}t", de_int_to_words(n as i128)),
        _ => format!("{}st", de_int_to_words(n as i128)),
    }
}

fn de_ordinal_for_prefix(n: u32, prefix: &str) -> String {
    let stem = de_ordinal_stem(n);
    if preceded_by_any_word(prefix, DE_OBLIQUE_DATE_PREPS) {
        format!("{stem}en")
    } else {
        format!("{stem}er")
    }
}

fn de_year_to_words(y: i128) -> String {
    if (1100..=1999).contains(&y) {
        let (hi, lo) = (y / 100, y % 100);
        if lo == 0 {
            format!("{}hundert", de_sub_thousand(hi, false))
        } else {
            format!(
                "{}hundert{}",
                de_sub_thousand(hi, false),
                de_sub_thousand(lo, true)
            )
        }
    } else {
        de_int_to_words(y)
    }
}

fn de_split_num(raw: &str) -> (bool, String, Option<String>) {
    let neg = raw.starts_with('-');
    let body = raw.trim_start_matches(['+', '-']);
    if let Some((ip, fp)) = body.split_once(',') {
        return (neg, strip_dot_space_seps(ip), Some(fp.to_string()));
    }
    if let Some((ip, fp)) = body.split_once('.') {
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

pub fn de_decimal_to_words(num_s: &str) -> String {
    let (neg, ip, fp_opt) = de_split_num(num_s);
    let head = if ip.is_empty() {
        "null".to_string()
    } else {
        de_int_to_words(ip.parse().unwrap_or(0))
    };
    let val = if let Some(fp) = fp_opt {
        format!("{head} Komma {}", de_digits_to_words(&fp))
    } else {
        head
    };
    if neg {
        format!("minus {val}")
    } else {
        val
    }
}

fn de_currency_to_words(num_s: &str, unit: &str, sub: &str) -> String {
    let (neg, ip, fp_opt) = de_split_num(num_s);
    let pref = if neg { "minus " } else { "" };
    let n_int: i128 = ip.parse().unwrap_or(0);
    let int_w = if n_int == 1 {
        "ein".to_string()
    } else {
        de_int_to_words(n_int)
    };
    if let Some(fp) = fp_opt {
        if fp.len() == 2 {
            let cents: i128 = fp.parse().unwrap_or(0);
            if cents == 0 {
                return format!("{pref}{int_w} {unit}");
            }
            if n_int == 0 {
                let cw = if cents == 1 {
                    "ein".to_string()
                } else {
                    de_int_to_words(cents)
                };
                return format!("{pref}{cw} {sub}");
            }
            return format!("{pref}{int_w} {unit} {}", de_int_to_words(cents));
        }
        return format!("{pref}{} {unit}", de_decimal_to_words(num_s));
    }
    format!("{pref}{int_w} {unit}")
}

fn de_format_date(day: u32, month: u32, year: Option<i128>, prefix: &str) -> String {
    let d_ord = de_ordinal_for_prefix(day, prefix);
    let m_w = DE_MONTHS.get(month as usize).copied().unwrap_or("");
    if let Some(y) = year {
        format!("{d_ord} {m_w} {}", de_year_to_words(y))
    } else {
        format!("{d_ord} {m_w}")
    }
}

fn de_hard_cfg() -> &'static HardTextLang {
    static CFG: OnceLock<HardTextLang> = OnceLock::new();
    CFG.get_or_init(|| HardTextLang {
        dot: "Punkt",
        version_dot: "Punkt",
        slash: "Slash",
        at: "at",
        dash: "Bindestrich",
        underscore: "Unterstrich",
        colon: "Doppelpunkt",
        plus: "plus",
        number_word: "Nummer",
        digits: [
            "null", "eins", "zwei", "drei", "vier", "fünf", "sechs", "sieben", "acht", "neun",
        ],
        letters: Some(DE_LETTERS),
        date_preps: DE_OBLIQUE_DATE_PREPS,
        phone_preps: &[
            "rufen", "unter", "die", "telefon", "tel", "nummer", "wählen",
        ],
        int_to_words: de_int_to_words,
        format_date: de_format_date,
    })
}

struct DeTables {
    units_sp: HashMap<&'static str, (&'static str, &'static str)>,
    re_nummer: Regex,
    re_day_month: Regex,
    re_uhr_range: Regex,
    re_colon_range: Regex,
    re_colon_uhr: Regex,
    re_dur_std_min: Regex,
    re_million_euro: Regex,
    re_euro: Regex,
    re_dollar: Regex,
    re_pound: Regex,
    re_chf: Regex,
    re_percent: Regex,
    re_num_unit: Regex,
    re_unit_standalone: Regex,
    re_gate_code: Regex,
    re_24_7: Regex,
    re_abbrevs: Vec<(Regex, &'static str)>,
    re_num: Regex,
}

fn de_tables() -> &'static DeTables {
    static T: OnceLock<DeTables> = OnceLock::new();
    T.get_or_init(|| {
        let ip = r"(?:\d{1,3}(?:[.\s\u{00a0}]\d{3})+|\d+)";
        let units_sp: HashMap<&'static str, (&'static str, &'static str)> = [
            ("°C", ("Grad Celsius", "Grad Celsius")),
            ("℃", ("Grad Celsius", "Grad Celsius")),
            ("°F", ("Grad Fahrenheit", "Grad Fahrenheit")),
            ("°", ("Grad", "Grad")),
            ("km/h", ("Kilometer pro Stunde", "Kilometer pro Stunde")),
            ("m/s²", ("Meter pro Quadratsekunde", "Meter pro Quadratsekunde")),
            ("m/s", ("Meter pro Sekunde", "Meter pro Sekunde")),
            ("m²", ("Quadratmeter", "Quadratmeter")),
            ("m³", ("Kubikmeter", "Kubikmeter")),
            ("kWh", ("Kilowattstunde", "Kilowattstunden")),
            ("km", ("Kilometer", "Kilometer")),
            ("cm", ("Zentimeter", "Zentimeter")),
            ("mm", ("Millimeter", "Millimeter")),
            ("kg", ("Kilogramm", "Kilogramm")),
            ("mg", ("Milligramm", "Milligramm")),
            ("ml", ("Milliliter", "Milliliter")),
            ("ms", ("Millisekunde", "Millisekunden")),
            ("Hz", ("Hertz", "Hertz")),
            ("kHz", ("Kilohertz", "Kilohertz")),
            ("MHz", ("Megahertz", "Megahertz")),
            ("GHz", ("Gigahertz", "Gigahertz")),
            ("KB", ("Kilobyte", "Kilobyte")),
            ("MB", ("Megabyte", "Megabyte")),
            ("GB", ("Gigabyte", "Gigabyte")),
            ("TB", ("Terabyte", "Terabyte")),
            ("kW", ("Kilowatt", "Kilowatt")),
            ("MW", ("Megawatt", "Megawatt")),
            ("dB", ("Dezibel", "Dezibel")),
            ("Std.", ("Stunde", "Stunden")),
            ("Min.", ("Minute", "Minuten")),
            ("Sek.", ("Sekunde", "Sekunden")),
            ("m", ("Meter", "Meter")),
        ]
        .into_iter()
        .collect();

        DeTables {
            units_sp,
            re_nummer: Regex::new(r"\bNr\.\s*([A-Z0-9]+(?:-[A-Z0-9]+)*)\b").unwrap(),
            re_day_month: Regex::new(
                r"\b([1-9]|[12]\d|3[01])\.\s*(Januar|Februar|März|April|Mai|Juni|Juli|August|September|Oktober|November|Dezember)\b"
            )
            .unwrap(),
            re_uhr_range: Regex::new(r"\b([01]?\d|2[0-3])\s*[-–—]\s*([01]?\d|2[0-3])\s*Uhr\b")
                .unwrap(),
            re_colon_range: Regex::new(
                r"\b([01]?\d|2[0-3]):([0-5]\d)\s*[-–—]\s*([01]?\d|2[0-3]):([0-5]\d)(?:\s*Uhr)?\b"
            )
            .unwrap(),
            re_colon_uhr: Regex::new(r"\b([01]?\d|2[0-3]):([0-5]\d)(?:\s*Uhr)?\b").unwrap(),
            re_dur_std_min: Regex::new(r"\b(\d{1,2})\s*Std\.\s*([0-5]?\d)\s*Min\.").unwrap(),
            re_million_euro: Regex::new(&format!(
                r"(-?{ip}(?:,\d+)?)\s*(?:(Mio\.|Mrd\.|Tsd\.)\s*(€|US\$|\$|£|CHF)|(M€|Md€|k€))"
            ))
            .unwrap(),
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
            re_chf: Regex::new(&format!(r"(-?{ip}(?:[,.]\d+)?)\s*CHF\b")).unwrap(),
            re_percent: Regex::new(&format!(r"(-?{ip}(?:[,.]\d+)?)\s*%")).unwrap(),
            re_num_unit: Regex::new(&format!(
                r"(-?{ip}(?:[,.]\d+)?)(?:\s*(km/h|m/s²|m/s|°C|℃|°F|°|m²|m³|kWh|kHz|MHz|GHz|Hz|KB|MB|GB|TB|kW|MW|dB|km|cm|mm|kg|mg|ml|ms|Std\.|Min\.|Sek\.)|\s+(m))"
            ))
            .unwrap(),
            re_unit_standalone: Regex::new(r"(?i)\b(km/h|m/s)\b").unwrap(),
            re_gate_code: Regex::new(
                r"\b((?i:Gate|Gleis|Raum|Zimmer|Tisch|Flug|Terminal|Ebene|Block|Platz|Wohnung))\s+(?:([A-Z])(\d{1,4})|(\d{1,4})([A-Z]))\b"
            )
            .unwrap(),
            re_24_7: Regex::new(r"\b24/7\b").unwrap(),
            re_abbrevs: vec![
                (Regex::new(r"\bUS\$").unwrap(), "US-Dollar"),
                (Regex::new(r"\bDr\.").unwrap(), "Doktor"),
                (Regex::new(r"\bProf\.").unwrap(), "Professor"),
                (Regex::new(r"\bz\.\s*B\.").unwrap(), "zum Beispiel"),
                (Regex::new(r"\bca\.").unwrap(), "circa"),
                (Regex::new(r"\busw\.").unwrap(), "und so weiter"),
                (Regex::new(r"\bbzw\.").unwrap(), "beziehungsweise"),
                (Regex::new(r"\bd\.\s*h\.").unwrap(), "das heißt"),
            ],
            re_num: Regex::new(&format!(r"(-?{ip})(?:,(\d+))?")).unwrap(),
        }
    })
}

fn de_speak_time(hh: i128, mm: i128) -> String {
    let hw = if hh == 1 {
        "ein".to_string()
    } else {
        de_int_to_words(hh)
    };
    if mm == 0 {
        format!("{hw} Uhr")
    } else {
        format!("{hw} Uhr {}", de_int_to_words(mm))
    }
}

pub fn normalize_de(text: &str) -> String {
    let t = de_tables();
    let cfg = de_hard_cfg();

    let s = normalize_unicode_minus(text);
    let s = normalize_web_files_versions(&s, cfg);
    let s = normalize_numeric_dates(&s, cfg, false);

    // `Nr. 7`, `Nr. 773102`, `Nr. 3B` before long-ID pass
    let s = t
        .re_nummer
        .replace_all(&s, |c: &Captures| {
            let body = &c[1];
            if body.bytes().all(|b| b.is_ascii_digit()) {
                if body.len() >= 5 || (body.len() >= 2 && body.starts_with('0')) {
                    format!("Nummer {}", de_digits_to_words(body))
                } else {
                    format!("Nummer {}", de_int_to_words(body.parse().unwrap_or(0)))
                }
            } else {
                let spoken = body
                    .split('-')
                    .map(|seg| cfg.speak_code_segment(seg))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("Nummer {spoken}")
            }
        })
        .into_owned();

    // `<day>. <Month>` (e.g. `für den 22. Februar` -> `für den zweiundzwanzigsten Februar`)
    let s = replace_bounded(
        &t.re_day_month,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(|c| c.is_alphanumeric() || c == '.'),
        |c| {
            let d: u32 = c[1].parse().unwrap_or(1);
            let start = c.get(0).unwrap().start();
            format!("{} {}", de_ordinal_for_prefix(d, &s[..start]), &c[2])
        },
    );

    let s = normalize_codes_and_phones(&s, cfg);
    let s = normalize_zero_padded_hyphen_codes(&s, cfg);

    // Durations & times
    let s = t
        .re_dur_std_min
        .replace_all(&s, |c: &Captures| {
            let h: i128 = c[1].parse().unwrap_or(0);
            let m: i128 = c[2].parse().unwrap_or(0);
            let hw = if h == 1 {
                "eine Stunde".to_string()
            } else {
                format!("{} Stunden", de_int_to_words(h))
            };
            let mw = if m == 1 {
                "eine Minute".to_string()
            } else {
                format!("{} Minuten", de_int_to_words(m))
            };
            format!("{hw} {mw}")
        })
        .into_owned();
    let s = t
        .re_uhr_range
        .replace_all(&s, |c: &Captures| {
            format!(
                "{} bis {} Uhr",
                de_int_to_words(c[1].parse().unwrap_or(0)),
                de_int_to_words(c[2].parse().unwrap_or(0))
            )
        })
        .into_owned();
    let s = t
        .re_colon_range
        .replace_all(&s, |c: &Captures| {
            format!(
                "{} bis {}",
                de_speak_time(c[1].parse().unwrap_or(0), c[2].parse().unwrap_or(0)),
                de_speak_time(c[3].parse().unwrap_or(0), c[4].parse().unwrap_or(0))
            )
        })
        .into_owned();
    let s = replace_bounded(
        &t.re_colon_uhr,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_alphanumeric() || c == ':')
                && !next_char(src, end).is_some_and(|c| c.is_alphanumeric() || c == ':')
        },
        |c| de_speak_time(c[1].parse().unwrap_or(0), c[2].parse().unwrap_or(0)),
    );

    // Numeric ranges & fractions/math
    let s = normalize_numeric_ranges(&s, "bis", false, de_decimal_to_words);
    const DE_MATH: MathFracWords = MathFracWords {
        and_half: "einhalb",
        half: "einhalb",
        quarter: "ein Viertel",
        three_quarters: "drei Viertel",
        third: "ein Drittel",
        two_thirds: "zwei Drittel",
        plus: "plus",
        minus: "minus",
        times: "mal",
        by: "mal",
        equals: "gleich",
        plus_minus: "plus minus",
        gte: "größer oder gleich",
        lte: "kleiner oder gleich",
    };
    let s = normalize_fractions_and_math(&s, &DE_MATH, true);

    // Currencies (`3,5 Mio. €`, `3,5 Mrd. €`, `85 Tsd. €`, `4,2 Mio. US$`, `1,5 M€`)
    let s = replace_bounded(
        &t.re_million_euro,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_latin_alnum_or_slash),
        |c| {
            let num_w = de_decimal_to_words(&c[1]);
            if let Some(compact) = c.get(4) {
                let suf = match compact.as_str() {
                    "M€" => "Millionen Euro",
                    "Md€" => "Milliarden Euro",
                    _ => "tausend Euro",
                };
                format!("{num_w} {suf}")
            } else {
                let sc = match &c[2] {
                    "Mio." => "Millionen",
                    "Mrd." => "Milliarden",
                    _ => "tausend",
                };
                let cur = match &c[3] {
                    "€" => "Euro",
                    "US$" => "US-Dollar",
                    "$" => "Dollar",
                    "£" => "Pfund",
                    _ => "Franken",
                };
                format!("{num_w} {sc} {cur}")
            }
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
            de_currency_to_words(&num, "Euro", "Cent")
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
            de_currency_to_words(&num, "Dollar", "Cent")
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
            de_currency_to_words(&num, "Pfund", "Pence")
        },
    );
    let s = replace_bounded(
        &t.re_chf,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_latin_alnum_or_slash),
        |c| de_currency_to_words(&c[1], "Franken", "Rappen"),
    );

    // Percentages & units
    let s = replace_bounded(
        &t.re_percent,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_latin_alnum_or_slash),
        |c| format!("{} Prozent", de_decimal_to_words(&c[1])),
    );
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
            let (_, ip, fp) = de_split_num(num_s);
            let is_one = fp.is_none() && ip == "1";
            let num_w = if is_one {
                if matches!(unit, "Std." | "Min." | "Sek." | "ms" | "kWh") {
                    "eine".to_string()
                } else {
                    "ein".to_string()
                }
            } else {
                de_decimal_to_words(num_s)
            };
            format!("{num_w} {}", if is_one { sing } else { plur })
        },
    );
    let s = t
        .re_unit_standalone
        .replace_all(&s, |c: &Captures| {
            if c[1].eq_ignore_ascii_case("km/h") {
                "Kilometer pro Stunde".to_string()
            } else {
                "Meter pro Sekunde".to_string()
            }
        })
        .into_owned();

    // Gate/seat codes, model codes, 24/7, abbreviations
    let s = t
        .re_gate_code
        .replace_all(&s, |c: &Captures| {
            if let (Some(let_), Some(dig)) = (c.get(2), c.get(3)) {
                format!(
                    "{} {} {}",
                    &c[1],
                    cfg.letter_name(let_.as_str().chars().next().unwrap()),
                    de_int_to_words(dig.as_str().parse().unwrap_or(0))
                )
            } else {
                let dig = c.get(4).unwrap().as_str();
                let let_ = c.get(5).unwrap().as_str();
                format!(
                    "{} {} {}",
                    &c[1],
                    de_int_to_words(dig.parse().unwrap_or(0)),
                    cfg.letter_name(let_.chars().next().unwrap())
                )
            }
        })
        .into_owned();
    let s = normalize_short_model_codes(&s, cfg);
    let s = t
        .re_24_7
        .replace_all(&s, "vierundzwanzig sieben")
        .into_owned();
    let mut s = s;
    for (re, repl) in &t.re_abbrevs {
        s = re.replace_all(&s, *repl).into_owned();
    }

    // Remaining numbers (years 1100..=1999 when bare 4-digit, else cardinal/decimal)
    let s = replace_bounded(
        &t.re_num,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_latin_alnum_or_slash)
                && !next_char(src, end).is_some_and(is_latin_alnum_or_slash)
        },
        |c| {
            if let Some(fp) = c.get(2) {
                de_decimal_to_words(&format!("{},{}", &c[1], fp.as_str()))
            } else {
                de_decimal_to_words(&c[1])
            }
        },
    );

    collapse_ws(&s)
}
