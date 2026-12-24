//! French text normalizer.

use super::common::{
    collapse_ws, is_fr_alnum_dot_comma, is_fr_alnum_or_slash, next_char,
    normalize_codes_and_phones, normalize_fractions_and_math, normalize_numeric_dates,
    normalize_numeric_ranges, normalize_short_model_codes, normalize_unicode_minus,
    normalize_web_files_versions, normalize_zero_padded_hyphen_codes, prev_char, replace_bounded,
    spell_out, strip_space_seps, HardTextLang, MathFracWords,
};
use regex::{Captures, Regex};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

const FR_UNITS: &[&str] = &[
    "zéro", "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf", "dix", "onze",
    "douze", "treize", "quatorze", "quinze", "seize", "dix-sept", "dix-huit", "dix-neuf",
];
const FR_TENS: &[&str] = &[
    "",
    "dix",
    "vingt",
    "trente",
    "quarante",
    "cinquante",
    "soixante",
];
const FR_MONTHS: &[&str] = &[
    "",
    "janvier",
    "février",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
];

pub fn fr_int_to_words(n: i128) -> String {
    if n == i128::MIN {
        return n.to_string();
    }
    if n < 0 {
        return format!("moins {}", fr_int_to_words(-n));
    }
    if n < 20 {
        return FR_UNITS[n as usize].to_string();
    }
    if n < 70 {
        let (q, r) = (n / 10, n % 10);
        return match r {
            0 => FR_TENS[q as usize].to_string(),
            1 => format!("{} et un", FR_TENS[q as usize]),
            _ => format!("{}-{}", FR_TENS[q as usize], FR_UNITS[r as usize]),
        };
    }
    if n < 80 {
        let r = n - 60;
        return if r == 11 {
            "soixante et onze".to_string()
        } else {
            format!("soixante-{}", FR_UNITS[r as usize])
        };
    }
    if n < 100 {
        let r = n - 80;
        return if r == 0 {
            "quatre-vingts".to_string()
        } else {
            format!("quatre-vingt-{}", FR_UNITS[r as usize])
        };
    }
    if n < 1000 {
        let (q, r) = (n / 100, n % 100);
        let head = if q == 1 {
            "cent".to_string()
        } else if r == 0 {
            format!("{} cents", FR_UNITS[q as usize])
        } else {
            format!("{} cent", FR_UNITS[q as usize])
        };
        return if r == 0 {
            head
        } else {
            format!("{head} {}", fr_int_to_words(r))
        };
    }
    if n < 1_000_000 {
        let (q, r) = (n / 1000, n % 1000);
        let head = if q == 1 {
            "mille".to_string()
        } else {
            format!("{} mille", fr_int_to_words(q))
        };
        return if r == 0 {
            head
        } else {
            format!("{head} {}", fr_int_to_words(r))
        };
    }
    if n < 1_000_000_000 {
        let (q, r) = (n / 1_000_000, n % 1_000_000);
        let head = if q == 1 {
            "un million".to_string()
        } else {
            format!("{} millions", fr_int_to_words(q))
        };
        return if r == 0 {
            head
        } else {
            format!("{head} {}", fr_int_to_words(r))
        };
    }
    let (q, r) = (n / 1_000_000_000, n % 1_000_000_000);
    let head = if q == 1 {
        "un milliard".to_string()
    } else {
        format!("{} milliards", fr_int_to_words(q))
    };
    if r == 0 {
        head
    } else {
        format!("{head} {}", fr_int_to_words(r))
    }
}

pub fn fr_ordinal_to_words(n: i128, suffix: &str) -> String {
    let suf = suffix.to_lowercase();
    if n == 1 {
        return if matches!(suf.as_str(), "re" | "ère" | "ere") {
            "première".to_string()
        } else {
            "premier".to_string()
        };
    }
    let mut base = fr_int_to_words(n);
    if base.ends_with('e') {
        base.pop();
    } else if base.ends_with('f') {
        base.pop();
        base.push('v');
    } else if base.ends_with("cinq") {
        base.push('u');
    }
    format!("{base}ième")
}

pub fn fr_decimal_to_words(num_s: &str) -> String {
    let neg = num_s.starts_with('-');
    let s = strip_space_seps(num_s.trim_start_matches(['+', '-']));
    let sep = if s.contains(',') {
        Some(',')
    } else if s.contains('.') {
        Some('.')
    } else {
        None
    };
    let val = if let Some(sep_c) = sep {
        let (ip, fp) = s.split_once(sep_c).unwrap();
        let head = if ip.is_empty() {
            "zéro".to_string()
        } else {
            fr_int_to_words(ip.parse::<i128>().unwrap_or(0))
        };
        let tail = if fp.len() <= 2 && !fp.starts_with('0') {
            fr_int_to_words(fp.parse::<i128>().unwrap_or(0))
        } else {
            fp.bytes()
                .filter(u8::is_ascii_digit)
                .map(|b| FR_UNITS[(b - b'0') as usize])
                .collect::<Vec<_>>()
                .join(" ")
        };
        format!("{head} virgule {tail}")
    } else {
        fr_int_to_words(s.parse::<i128>().unwrap_or(0))
    };
    if neg {
        format!("moins {val}")
    } else {
        val
    }
}

fn fr_digits_to_words(s: &str) -> String {
    s.bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| FR_UNITS[(b - b'0') as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

fn fr_format_date(day: u32, month: u32, year: Option<i128>, _prefix: &str) -> String {
    let d_w = if day == 1 {
        "premier".to_string()
    } else {
        fr_int_to_words(day as i128)
    };
    let m_w = FR_MONTHS.get(month as usize).copied().unwrap_or("");
    if let Some(y) = year {
        format!("{d_w} {m_w} {}", fr_int_to_words(y))
    } else {
        format!("{d_w} {m_w}")
    }
}

fn fr_hard_cfg() -> &'static HardTextLang {
    static CFG: OnceLock<HardTextLang> = OnceLock::new();
    CFG.get_or_init(|| HardTextLang {
        dot: "point",
        version_dot: "point",
        slash: "slash",
        at: "arobase",
        dash: "tiret",
        underscore: "tiret bas",
        colon: "deux points",
        plus: "plus",
        number_word: "numéro",
        digits: [
            "zéro", "un", "deux", "trois", "quatre", "cinq", "six", "sept", "huit", "neuf",
        ],
        letters: None,
        date_preps: &[
            "le", "du", "au", "d'ici", "avant", "après", "depuis", "jusqu'au",
        ],
        phone_preps: &[
            "appelez",
            "appeler",
            "téléphonez",
            "le",
            "au",
            "numéro",
            "tél",
        ],
        int_to_words: fr_int_to_words,
        format_date: fr_format_date,
    })
}

fn fr_currency_to_words(num_s: &str, sing: &str, plur: &str, sub_s: &str, sub_p: &str) -> String {
    let neg = num_s.starts_with('-');
    let prefix = if neg { "moins " } else { "" };
    let s = strip_space_seps(num_s.trim_start_matches(['+', '-']));
    let sep = if s.contains(',') {
        Some(',')
    } else if s.contains('.') {
        Some('.')
    } else {
        None
    };
    if let Some(sep_c) = sep {
        let (ip, fp) = s.split_once(sep_c).unwrap();
        let n_int: i128 = if ip.is_empty() {
            0
        } else {
            ip.parse().unwrap_or(0)
        };
        if fp.len() == 2 {
            let cents: i128 = fp.parse().unwrap_or(0);
            let unit = if n_int == 1 { sing } else { plur };
            if cents == 0 {
                return format!("{prefix}{} {unit}", fr_int_to_words(n_int));
            }
            if n_int == 0 {
                let c_unit = if cents == 1 { sub_s } else { sub_p };
                return format!("{prefix}{} {c_unit}", fr_int_to_words(cents));
            }
            return format!(
                "{prefix}{} {unit} {}",
                fr_int_to_words(n_int),
                fr_int_to_words(cents)
            );
        }
        return format!("{prefix}{} {plur}", fr_decimal_to_words(&s));
    }
    let n_int: i128 = s.parse().unwrap_or(0);
    let unit = if n_int == 1 { sing } else { plur };
    format!("{prefix}{} {unit}", fr_int_to_words(n_int))
}

struct FrTables {
    initialisms: HashSet<&'static str>,
    units_sp: HashMap<&'static str, (&'static str, &'static str)>,
    re_h_range: Regex,
    re_colon_range: Regex,
    re_colon_time: Regex,
    re_time: Regex,
    re_numero: Regex,
    re_million_euro: Regex,
    re_euro: Regex,
    re_dollar: Regex,
    re_pound: Regex,
    re_chf: Regex,
    re_percent: Regex,
    re_ordinal: Regex,
    re_num_unit: Regex,
    re_unit: Regex,
    re_gate_code: Regex,
    re_24_7: Regex,
    re_abbrevs: Vec<(Regex, &'static str)>,
    re_init: Regex,
    re_num: Regex,
}

fn fr_tables() -> &'static FrTables {
    static T: OnceLock<FrTables> = OnceLock::new();
    T.get_or_init(|| {
        let ip = r"(?:\d{1,3}(?:[ \u{00a0}\u{202f}]\d{3})+|\d+)";
        let units_sp: HashMap<&'static str, (&'static str, &'static str)> = [
            ("°C", ("degré Celsius", "degrés Celsius")),
            ("℃", ("degré Celsius", "degrés Celsius")),
            ("°F", ("degré Fahrenheit", "degrés Fahrenheit")),
            ("°", ("degré", "degrés")),
            ("km/h", ("kilomètre par heure", "kilomètres par heure")),
            ("m/s²", ("mètre par seconde au carré", "mètres par seconde au carré")),
            ("m/s", ("mètre par seconde", "mètres par seconde")),
            ("m²", ("mètre carré", "mètres carrés")),
            ("m³", ("mètre cube", "mètres cubes")),
            ("kWh", ("kilowattheure", "kilowattheures")),
            ("km", ("kilomètre", "kilomètres")),
            ("cm", ("centimètre", "centimètres")),
            ("mm", ("millimètre", "millimètres")),
            ("kg", ("kilogramme", "kilogrammes")),
            ("mg", ("milligramme", "milligrammes")),
            ("ml", ("millilitre", "millilitres")),
            ("ms", ("milliseconde", "millisecondes")),
            ("Hz", ("hertz", "hertz")),
            ("kHz", ("kilohertz", "kilohertz")),
            ("MHz", ("mégahertz", "mégahertz")),
            ("GHz", ("gigahertz", "gigahertz")),
            ("KB", ("kilooctet", "kilooctets")),
            ("MB", ("mégaoctet", "mégaoctets")),
            ("GB", ("gigaoctet", "gigaoctets")),
            ("TB", ("téraoctet", "téraoctets")),
            ("Go", ("gigaoctet", "gigaoctets")),
            ("Mo", ("mégaoctet", "mégaoctets")),
            ("Ko", ("kilooctet", "kilooctets")),
            ("kW", ("kilowatt", "kilowatts")),
            ("MW", ("mégawatt", "mégawatts")),
            ("dB", ("décibel", "décibels")),
            ("m", ("mètre", "mètres")),
        ]
        .into_iter()
        .collect();

        FrTables {
            initialisms: [
                "SNCF", "TGV", "RATP", "ONU", "UE", "PDG", "TVA", "PIB", "SMIC", "RSA", "CAF",
                "EDF", "GDF", "AFP", "TF1", "BFM", "FBI", "CIA", "API", "GPU", "CPU", "URL", "PDF",
                "USB", "GPS", "ADN", "IRM", "VIP", "USA", "UK", "AI", "IA", "LLM", "TTS", "TV",
                "CD", "DVD", "SMS",
            ]
            .into_iter()
            .collect(),
            units_sp,
            re_h_range: Regex::new(
                r"(?i)\b([01]?\d|2[0-3])\s*h(?:\s*([0-5]\d))?\s*[-–—]\s*([01]?\d|2[0-3])\s*h(?:\s*([0-5]\d))?\b"
            )
            .unwrap(),
            re_colon_range: Regex::new(
                r"\b([01]?\d|2[0-3]):([0-5]\d)\s*[-–—]\s*([01]?\d|2[0-3]):([0-5]\d)\b"
            )
            .unwrap(),
            re_colon_time: Regex::new(r"\b([01]?\d|2[0-3]):([0-5]\d)\b").unwrap(),
            re_time: Regex::new(r"(?i)([01]?\d|2[0-3])\s*h(?:\s*([0-5]\d))?").unwrap(),
            re_numero: Regex::new(r"(?i)\bn°\s*([A-Z0-9]+(?:-[A-Z0-9]+)*)\b").unwrap(),
            re_million_euro: Regex::new(&format!(r"(-?{ip}(?:[,.]\d+)?)\s*(M€|Md€|k€|M\$|US\$)")).unwrap(),
            re_euro: Regex::new(&format!(
                r"(-?{ip}(?:[,.]\d+)?)\s*€|(-?)€\s*({ip}(?:[,.]\d+)?)"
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
            re_percent: Regex::new(&format!(r"(-?{ip})(?:[,.](\d+))?\s*%")).unwrap(),
            re_ordinal: Regex::new(r"(?i)\b(\d+)(er|re|ère|ere|e|ème|eme)\b").unwrap(),
            re_num_unit: Regex::new(&format!(
                r"(-?{ip}(?:[,.]\d+)?)(?:\s*(km/h|m/s²|m/s|°C|℃|°F|°|m²|m³|kWh|kHz|MHz|GHz|Hz|KB|MB|GB|TB|Go|Mo|Ko|kW|MW|dB|km|cm|mm|kg|mg|ml|ms)|\s+(m))"
            ))
            .unwrap(),
            re_unit: Regex::new(r"(?i)\b(km/h|m/s)\b").unwrap(),
            re_gate_code: Regex::new(
                r"\b((?i:porte|voie|quai|salle|vol|ligne|terminal|bâtiment|chambre|bureau|place|appartement|siège))\s+(?:([A-Z])(\d{1,4})|(\d{1,4})([A-Z]))\b"
            )
            .unwrap(),
            re_24_7: Regex::new(r"\b24/7\b").unwrap(),
            re_abbrevs: vec![
                (Regex::new(r"\bM\.").unwrap(), "Monsieur"),
                (Regex::new(r"\bMme\.?").unwrap(), "Madame"),
                (Regex::new(r"\bMlle\.?").unwrap(), "Mademoiselle"),
                (Regex::new(r"\bDr\.").unwrap(), "Docteur"),
                (Regex::new(r"\bProf\.").unwrap(), "Professeur"),
                (Regex::new(r"\bSt\.").unwrap(), "Saint"),
                (Regex::new(r"\bSte\.").unwrap(), "Sainte"),
            ],
            re_init: Regex::new(r"\b([A-Z]{2,5})\b").unwrap(),
            re_num: Regex::new(&format!(r"(-?{ip})(?:[,.](\d+))?")).unwrap(),
        }
    })
}

fn fr_speak_hm(hh: i128, mm: Option<i128>) -> String {
    let head = match hh {
        0 => "zéro heure".to_string(),
        1 => "une heure".to_string(),
        _ => format!("{} heures", fr_int_to_words(hh)),
    };
    match mm {
        None | Some(0) => head,
        Some(m) => format!("{head} {}", fr_int_to_words(m)),
    }
}

pub fn normalize_fr(text: &str) -> String {
    let t = fr_tables();
    let cfg = fr_hard_cfg();

    // 0. Unicode minus, URLs/emails/filenames/versions, numeric dates, codes & phones
    let s = normalize_unicode_minus(text);
    let s = normalize_web_files_versions(&s, cfg);
    let s = normalize_numeric_dates(&s, cfg, false);
    // Handle `n° <code|digits>` before long-ID rule
    let s = t
        .re_numero
        .replace_all(&s, |c: &Captures| {
            let body = &c[1];
            if body.bytes().all(|b| b.is_ascii_digit()) {
                if body.len() >= 5 || (body.len() >= 2 && body.starts_with('0')) {
                    format!("numéro {}", fr_digits_to_words(body))
                } else {
                    format!("numéro {}", fr_int_to_words(body.parse().unwrap_or(0)))
                }
            } else {
                let spoken = body
                    .split('-')
                    .map(|seg| cfg.speak_code_segment(seg))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("numéro {spoken}")
            }
        })
        .into_owned();
    let s = normalize_codes_and_phones(&s, cfg);
    let s = normalize_zero_padded_hyphen_codes(&s, cfg);

    // 1. Time ranges (`9 h-17 h`, `14:00-16:00`), colon times (`14:30`, `18:00`), and `10h15` / `2 h 15`
    let s = t
        .re_h_range
        .replace_all(&s, |c: &Captures| {
            let h1: i128 = c[1].parse().unwrap_or(0);
            let m1 = c.get(2).and_then(|m| m.as_str().parse().ok());
            let h2: i128 = c[3].parse().unwrap_or(0);
            let m2 = c.get(4).and_then(|m| m.as_str().parse().ok());
            format!("{} à {}", fr_speak_hm(h1, m1), fr_speak_hm(h2, m2))
        })
        .into_owned();
    let s = t
        .re_colon_range
        .replace_all(&s, |c: &Captures| {
            let h1: i128 = c[1].parse().unwrap_or(0);
            let m1: i128 = c[2].parse().unwrap_or(0);
            let h2: i128 = c[3].parse().unwrap_or(0);
            let m2: i128 = c[4].parse().unwrap_or(0);
            format!(
                "{} à {}",
                fr_speak_hm(h1, Some(m1)),
                fr_speak_hm(h2, Some(m2))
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
        |c| {
            let hh: i128 = c[1].parse().unwrap_or(0);
            let mm: i128 = c[2].parse().unwrap_or(0);
            fr_speak_hm(hh, Some(mm))
        },
    );
    let s = replace_bounded(
        &t.re_time,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_fr_alnum_dot_comma)
                && !next_char(src, end).is_some_and(|c| {
                    c.is_ascii_alphanumeric() || ('\u{00C0}'..='\u{00FF}').contains(&c)
                })
        },
        |c| {
            let hh: i128 = c[1].parse().unwrap_or(0);
            let mm = c.get(2).and_then(|m| m.as_str().parse().ok());
            fr_speak_hm(hh, mm)
        },
    );

    // 2. Numeric ranges & fractions/math
    let s = normalize_numeric_ranges(&s, "à", false, fr_decimal_to_words);
    const FR_MATH: MathFracWords = MathFracWords {
        and_half: "et demi",
        half: "un demi",
        quarter: "un quart",
        three_quarters: "trois quarts",
        third: "un tiers",
        two_thirds: "deux tiers",
        plus: "plus",
        minus: "moins",
        times: "fois",
        by: "par",
        equals: "égale",
        plus_minus: "plus ou moins",
        gte: "supérieur ou égal à",
        lte: "inférieur ou égal à",
    };
    let s = normalize_fractions_and_math(&s, &FR_MATH, true);

    // 3. Currencies (`1,5 M€`, `Md€`, `k€`, `€`, `$`, `£`, `CHF`)
    let s = replace_bounded(
        &t.re_million_euro,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_fr_alnum_or_slash),
        |c| {
            let suf = match &c[2] {
                "M€" => "millions d'euros",
                "Md€" => "milliards d'euros",
                "k€" => "mille euros",
                "M$" => "millions de dollars",
                _ => "dollars américains",
            };
            format!("{} {suf}", fr_decimal_to_words(&c[1]))
        },
    );
    let s = replace_bounded(
        &t.re_euro,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_fr_alnum_or_slash),
        |c| {
            let num = if let Some(m1) = c.get(1) {
                m1.as_str().to_string()
            } else {
                format!("{}{}", &c[2], &c[3])
            };
            fr_currency_to_words(&num, "euro", "euros", "centime", "centimes")
        },
    );
    let s = replace_bounded(
        &t.re_dollar,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_fr_alnum_or_slash),
        |c| {
            let num = if let Some(m2) = c.get(2) {
                format!("{}{}", &c[1], m2.as_str())
            } else {
                c[3].to_string()
            };
            fr_currency_to_words(&num, "dollar", "dollars", "cent", "cents")
        },
    );
    let s = replace_bounded(
        &t.re_pound,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_fr_alnum_or_slash),
        |c| {
            let num = if let Some(m2) = c.get(2) {
                format!("{}{}", &c[1], m2.as_str())
            } else {
                c[3].to_string()
            };
            fr_currency_to_words(&num, "livre", "livres", "penny", "pence")
        },
    );
    let s = replace_bounded(
        &t.re_chf,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_fr_alnum_or_slash),
        |c| {
            fr_currency_to_words(
                &c[1],
                "franc suisse",
                "francs suisses",
                "centime",
                "centimes",
            )
        },
    );

    // 4. Percentages, ordinals, units, gate codes, abbreviations, initialisms
    let s = replace_bounded(
        &t.re_percent,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_fr_alnum_or_slash),
        |c| {
            let num = match c.get(2) {
                Some(fp) => format!("{},{}", &c[1], fp.as_str()),
                None => c[1].to_string(),
            };
            format!("{} pour cent", fr_decimal_to_words(&num))
        },
    );
    let s = t
        .re_ordinal
        .replace_all(&s, |c: &Captures| {
            fr_ordinal_to_words(c[1].parse().unwrap_or(0), &c[2])
        })
        .into_owned();
    let s = replace_bounded(
        &t.re_num_unit,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_fr_alnum_or_slash)
                && !next_char(src, end).is_some_and(|c| c.is_alphanumeric())
        },
        |c| {
            let num_s = &c[1];
            let unit = c.get(2).or_else(|| c.get(3)).unwrap().as_str();
            let &(sing, plur) = t.units_sp.get(unit).unwrap();
            let clean = strip_space_seps(num_s).replace(',', ".");
            let val_f: f64 = clean.parse().unwrap_or(0.0);
            let label = if val_f.abs() < 2.0 && !clean.contains('.') {
                sing
            } else {
                plur
            };
            format!("{} {label}", fr_decimal_to_words(num_s))
        },
    );
    let s = t
        .re_unit
        .replace_all(&s, |c: &Captures| {
            if c[1].eq_ignore_ascii_case("km/h") {
                "kilomètres par heure".to_string()
            } else {
                "mètres par seconde".to_string()
            }
        })
        .into_owned();
    let s = t
        .re_gate_code
        .replace_all(&s, |c: &Captures| {
            if let (Some(let_), Some(dig)) = (c.get(2), c.get(3)) {
                format!(
                    "{} {} {}",
                    &c[1],
                    let_.as_str(),
                    fr_int_to_words(dig.as_str().parse().unwrap_or(0))
                )
            } else {
                let dig = c.get(4).unwrap().as_str();
                let let_ = c.get(5).unwrap().as_str();
                format!(
                    "{} {} {let_}",
                    &c[1],
                    fr_int_to_words(dig.parse().unwrap_or(0))
                )
            }
        })
        .into_owned();
    let s = normalize_short_model_codes(&s, cfg);
    let s = t
        .re_24_7
        .replace_all(
            &s,
            "vingt-quatre heures sur vingt-quatre, sept jours sur sept",
        )
        .into_owned();

    let mut s = s;
    for (re, repl) in &t.re_abbrevs {
        s = replace_bounded(
            re,
            &s,
            |src, _, end| {
                let rest = &src[end..];
                let trimmed = rest.trim_start();
                rest.len() > trimmed.len()
                    && trimmed.chars().next().is_some_and(|c| {
                        c.is_ascii_uppercase() || ('\u{00C0}'..='\u{00DE}').contains(&c)
                    })
            },
            |_| (*repl).to_string(),
        );
    }
    let s = t
        .re_init
        .replace_all(&s, |c: &Captures| {
            if t.initialisms.contains(&c[1]) {
                spell_out(&c[1])
            } else {
                c[1].to_string()
            }
        })
        .into_owned();
    let s = replace_bounded(
        &t.re_num,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_fr_alnum_or_slash)
                && (!next_char(src, end).is_some_and(is_fr_alnum_or_slash)
                    || src[start..end].contains(['.', ',']))
        },
        |c| {
            let ip = &c[1];
            if let Some(fp) = c.get(2) {
                if next_char(&s, fp.end()).is_some_and(is_fr_alnum_or_slash) {
                    let number = fr_int_to_words(strip_space_seps(ip).parse().unwrap_or(0));
                    return format!("{number}{}", &c[0][ip.len()..]);
                }
                return fr_decimal_to_words(&format!("{ip},{}", fp.as_str()));
            }
            let clean = strip_space_seps(ip);
            let n: i128 = clean.parse().unwrap_or(0);
            if n.abs() >= 1_000_000_000_000 {
                return fr_digits_to_words(&clean);
            }
            fr_int_to_words(n)
        },
    );
    collapse_ws(&s)
}
