//! Czech (cs) text normalizer.
//! Covers currencies (Kč, ,-, €, $, mld., mil.), percentages (including attached
//! adjectival compounds like `5% šance` -> `pětiprocentní šance`), units & fractions,
//! dates/times/decades/centuries, prepositional declension & ordinals, math/ratios,
//! and codes/abbreviations (including bgub/pokka#3).

use super::common::{
    collapse_ws, is_latin_alnum_or_slash, next_char, normalize_codes_and_phones,
    normalize_numeric_dates, normalize_numeric_ranges, normalize_unicode_minus,
    normalize_web_files_versions, normalize_zero_padded_hyphen_codes, preceded_by_any_word,
    prev_char, replace_bounded, strip_space_seps, HardTextLang,
};
use regex::{Captures, Regex};
use std::collections::HashMap;
use std::sync::OnceLock;

const CS_ONES: &[&str] = &[
    "nula",
    "jedna",
    "dva",
    "tři",
    "čtyři",
    "pět",
    "šest",
    "sedm",
    "osm",
    "devět",
    "deset",
    "jedenáct",
    "dvanáct",
    "třináct",
    "čtrnáct",
    "patnáct",
    "šestnáct",
    "sedmnáct",
    "osmnáct",
    "devatenáct",
];
const CS_TENS: &[&str] = &[
    "",
    "deset",
    "dvacet",
    "třicet",
    "čtyřicet",
    "padesát",
    "šedesát",
    "sedmdesát",
    "osmdesát",
    "devadesát",
];
const CS_HUNDREDS: &[&str] = &[
    "",
    "sto",
    "dvě stě",
    "tři sta",
    "čtyři sta",
    "pět set",
    "šest set",
    "sedm set",
    "osm set",
    "devět set",
];
const CS_MONTHS_GEN: &[&str] = &[
    "",
    "ledna",
    "února",
    "března",
    "dubna",
    "května",
    "června",
    "července",
    "srpna",
    "září",
    "října",
    "listopadu",
    "prosince",
];
const CS_LETTERS: [&str; 26] = [
    "á",
    "bé",
    "cé",
    "dé",
    "é",
    "ef",
    "gé",
    "há",
    "í",
    "jé",
    "ká",
    "el",
    "em",
    "en",
    "ó",
    "pé",
    "kvé",
    "er",
    "es",
    "té",
    "ú",
    "vé",
    "dvojité vé",
    "iks",
    "ypsilon",
    "zet",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum CsGender {
    Masc,
    Fem,
    Neut,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CsCase {
    Nom,
    GenLoc, // bez 2 -> dvou, o 2 -> dvou, z 5 -> pěti, ze 16 -> šestnácti
    Dat,    // ke 3 -> třem, rovná 5 -> pěti, k 2 -> dvěma
    Ins,    // s 5 -> pěti, se 40 -> čtyřiceti, děleno 2 -> dvěma
}

pub fn cs_int_to_words(n: i128) -> String {
    cs_int_gender(n, CsGender::Masc, false)
}

fn cs_int_gender(n: i128, gender: CsGender, one_masc_jeden: bool) -> String {
    if n == i128::MIN {
        return n.to_string();
    }
    if n < 0 {
        return format!("minus {}", cs_int_gender(-n, gender, one_masc_jeden));
    }
    if n == 1 {
        return match gender {
            CsGender::Masc => {
                if one_masc_jeden {
                    "jeden"
                } else {
                    "jedna"
                }
            }
            CsGender::Fem => "jedna",
            CsGender::Neut => "jedno",
        }
        .to_string();
    }
    if n == 2 {
        return match gender {
            CsGender::Masc => "dva",
            CsGender::Fem | CsGender::Neut => "dvě",
        }
        .to_string();
    }
    if n < 20 {
        return CS_ONES[n as usize].to_string();
    }
    if n < 100 {
        let (q, r) = (n / 10, n % 10);
        return if r == 0 {
            CS_TENS[q as usize].to_string()
        } else {
            let rw = match r {
                1 => match gender {
                    CsGender::Masc if one_masc_jeden => "jeden",
                    CsGender::Neut => "jedno",
                    _ => "jedna",
                },
                2 => match gender {
                    CsGender::Masc => "dva",
                    CsGender::Fem | CsGender::Neut => "dvě",
                },
                _ => CS_ONES[r as usize],
            };
            format!("{} {rw}", CS_TENS[q as usize])
        };
    }
    if n < 1000 {
        let (q, r) = (n / 100, n % 100);
        return if r == 0 {
            CS_HUNDREDS[q as usize].to_string()
        } else {
            format!(
                "{} {}",
                CS_HUNDREDS[q as usize],
                cs_int_gender(r, gender, one_masc_jeden)
            )
        };
    }
    if n < 1_000_000 {
        let (q, r) = (n / 1000, n % 1000);
        let head = match q {
            1 => "tisíc".to_string(),
            2..=4 => format!("{} tisíce", cs_int_gender(q, CsGender::Masc, true)),
            _ => format!("{} tisíc", cs_int_gender(q, CsGender::Masc, true)),
        };
        return if r == 0 {
            head
        } else {
            format!("{head} {}", cs_int_gender(r, gender, one_masc_jeden))
        };
    }
    if n < 1_000_000_000 {
        let (q, r) = (n / 1_000_000, n % 1_000_000);
        let head = match q {
            1 => "milion".to_string(),
            2..=4 => format!("{} miliony", cs_int_gender(q, CsGender::Masc, true)),
            _ => format!("{} milionů", cs_int_gender(q, CsGender::Masc, true)),
        };
        return if r == 0 {
            head
        } else {
            format!("{head} {}", cs_int_gender(r, gender, one_masc_jeden))
        };
    }
    if n < 1_000_000_000_000 {
        let (q, r) = (n / 1_000_000_000, n % 1_000_000_000);
        let head = match q {
            1 => "miliarda".to_string(),
            2..=4 => format!("{} miliardy", cs_int_gender(q, CsGender::Fem, false)),
            _ => format!("{} miliard", cs_int_gender(q, CsGender::Fem, false)),
        };
        return if r == 0 {
            head
        } else {
            format!("{head} {}", cs_int_gender(r, gender, one_masc_jeden))
        };
    }
    cs_digits_to_words(&n.to_string())
}

fn cs_int_case(n: i128, case: CsCase) -> String {
    if case == CsCase::Nom || n < 0 {
        return cs_int_to_words(n);
    }
    match (n, case) {
        (1, CsCase::GenLoc) => "jednoho".to_string(),
        (1, CsCase::Dat) => "jednomu".to_string(),
        (1, CsCase::Ins) => "jedním".to_string(),
        (2, CsCase::GenLoc) => "dvou".to_string(),
        (2, CsCase::Dat | CsCase::Ins) => "dvěma".to_string(),
        (3, CsCase::GenLoc) => "tří".to_string(),
        (3, CsCase::Dat) => "třem".to_string(),
        (3, CsCase::Ins) => "třemi".to_string(),
        (4, CsCase::GenLoc) => "čtyř".to_string(),
        (4, CsCase::Dat) => "čtyřem".to_string(),
        (4, CsCase::Ins) => "čtyřmi".to_string(),
        (5, _) => "pěti".to_string(),
        (6, _) => "šesti".to_string(),
        (7, _) => "sedmi".to_string(),
        (8, _) => "osmi".to_string(),
        (9, _) => "devíti".to_string(),
        (10, _) => "deseti".to_string(),
        (11..=19, _) => format!("{}i", CS_ONES[n as usize]),
        (20, _) => "dvaceti".to_string(),
        (30, _) => "třiceti".to_string(),
        (40, _) => "čtyřiceti".to_string(),
        (50, _) => "padesáti".to_string(),
        (60, _) => "šedesáti".to_string(),
        (70, _) => "sedmdesáti".to_string(),
        (80, _) => "osmdesáti".to_string(),
        (90, _) => "devadesáti".to_string(),
        (21..=99, _) => {
            let (q, r) = (n / 10, n % 10);
            format!("{} {}", cs_int_case(q * 10, case), cs_int_case(r, case))
        }
        (100, _) => "sto".to_string(),
        _ if n % 1000 == 0 && n < 1_000_000 => {
            let q = n / 1000;
            let suf = match case {
                CsCase::Dat => "tisícům",
                CsCase::Ins => "tisíci",
                _ => "tisíc",
            };
            if q == 1 {
                suf.to_string()
            } else {
                format!("{} {suf}", cs_int_case(q, case))
            }
        }
        _ => cs_int_to_words(n),
    }
}

/// Compounding prefix for Czech attached adjectives (`5%` -> `pětiprocentní`,
/// `20m` -> `dvacetimetrový`, `12V` -> `dvanáctivoltová`, `16GB` -> `šestnáctigigabajtová`).
fn cs_compound_stem(n: u32) -> Option<String> {
    let s = match n {
        1 => "jedno",
        2 => "dvou",
        3 => "tří",
        4 => "čtyř",
        5 => "pěti",
        6 => "šesti",
        7 => "sedmi",
        8 => "osmi",
        9 => "devíti",
        10 => "deseti",
        11 => "jedenácti",
        12 => "dvanácti",
        13 => "třinácti",
        14 => "čtrnácti",
        15 => "patnácti",
        16 => "šestnácti",
        17 => "sedmnácti",
        18 => "osmnácti",
        19 => "devatenácti",
        20 => "dvaceti",
        25 => "pětadvaceti",
        30 => "třiceti",
        40 => "čtyřiceti",
        50 => "padesáti",
        60 => "šedesáti",
        70 => "sedmdesáti",
        80 => "osmdesáti",
        90 => "devadesáti",
        100 => "sto",
        _ => return None,
    };
    Some(s.to_string())
}

#[derive(Clone, Copy)]
enum CsOrdForm {
    FemNom,  // první, druhá, třetí, čtvrtá
    GenMasc, // prvního, druhého, třetího, čtvrtého, desátého, devatenáctého
    LocNeut, // prvním, druhém, třetím, čtvrtém
    FemIns,  // první, druhou, třetí, čtvrtou, devátou, jedenáctou
    LocPlur, // devadesátých (v 90. letech)
}

fn cs_ordinal(n: u32, form: CsOrdForm) -> String {
    // Soft stems (`první`, `třetí`, `tisící`) vs hard stems (`druhý`, `čtvrtý`, `pátý`, ...)
    let soft = matches!(n, 1 | 3);
    if soft {
        let base = if n == 1 { "prvn" } else { "třet" };
        return match form {
            CsOrdForm::FemNom | CsOrdForm::FemIns => format!("{base}í"),
            CsOrdForm::GenMasc => format!("{base}ího"),
            CsOrdForm::LocNeut => format!("{base}ím"),
            CsOrdForm::LocPlur => format!("{base}ích"),
        };
    }
    let hard_stem: Option<String> = match n {
        2 => Some("druh".into()),
        4 => Some("čtvrt".into()),
        5 => Some("pát".into()),
        6 => Some("šest".into()),
        7 => Some("sedm".into()),
        8 => Some("osm".into()),
        9 => Some("devát".into()),
        10 => Some("desát".into()),
        11 => Some("jedenáct".into()),
        12 => Some("dvanáct".into()),
        13 => Some("třináct".into()),
        14 => Some("čtrnáct".into()),
        15 => Some("patnáct".into()),
        16 => Some("šestnáct".into()),
        17 => Some("sedmnáct".into()),
        18 => Some("osmnáct".into()),
        19 => Some("devatenáct".into()),
        20 => Some("dvacát".into()),
        30 => Some("třicát".into()),
        40 => Some("čtyřicát".into()),
        50 => Some("padesát".into()),
        60 => Some("šedesát".into()),
        70 => Some("sedmdesát".into()),
        80 => Some("osmdesát".into()),
        90 => Some("devadesát".into()),
        21..=29 | 31 => {
            let tens = (n / 10) * 10;
            let ones = n % 10;
            return format!("{} {}", cs_ordinal(tens, form), cs_ordinal(ones, form));
        }
        _ => None,
    };
    if let Some(stem) = hard_stem {
        let suf = match form {
            CsOrdForm::FemNom => "á",
            CsOrdForm::GenMasc => "ého",
            CsOrdForm::LocNeut => "ém",
            CsOrdForm::FemIns => "ou",
            CsOrdForm::LocPlur => "ých",
        };
        format!("{stem}{suf}")
    } else {
        cs_int_to_words(n as i128)
    }
}

fn cs_digits_to_words(s: &str) -> String {
    s.bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| CS_ONES[(b - b'0') as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

/// Czech decimal: `1,5` -> `jedna celá pět`, `0,25` -> `nula celá dvacet pět`,
/// `5,8` -> `pět celých osm`, `2,4` -> `dva celé čtyři` / `dvě celé čtyři`.
pub fn cs_decimal_to_words(num_s: &str) -> String {
    let neg = num_s.starts_with('-');
    let body = strip_space_seps(num_s.trim_start_matches(['+', '-']));
    let sep = if body.contains(',') {
        Some(',')
    } else if body.contains('.') {
        Some('.')
    } else {
        None
    };
    let val = if let Some(sc) = sep {
        let (ip, fp) = body.split_once(sc).unwrap();
        let n_int: i128 = if ip.is_empty() {
            0
        } else {
            ip.parse().unwrap_or(0)
        };
        let (head, cela) = match n_int {
            0 => ("nula".to_string(), "celá"),
            1 => ("jedna".to_string(), "celá"),
            2 => ("dvě".to_string(), "celé"),
            3 | 4 => (cs_int_to_words(n_int), "celé"),
            _ => (cs_int_to_words(n_int), "celých"),
        };
        let tail = if fp.len() <= 2 && !fp.starts_with('0') {
            cs_int_to_words(fp.parse().unwrap_or(0))
        } else {
            cs_digits_to_words(fp)
        };
        format!("{head} {cela} {tail}")
    } else {
        cs_int_to_words(body.parse().unwrap_or(0))
    };
    if neg {
        format!("minus {val}")
    } else {
        val
    }
}

/// Czech plural selection for integer `n`: (1, 2..=4, 0 or 5+)
fn cs_plural<'a>(n: i128, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    let a = n.abs();
    if a == 1 {
        one
    } else if (2..=4).contains(&a) {
        few
    } else {
        many
    }
}

fn cs_format_date(day: u32, month: u32, year: Option<i128>, _prefix: &str) -> String {
    let d_w = cs_ordinal(day, CsOrdForm::GenMasc);
    let m_w = CS_MONTHS_GEN.get(month as usize).copied().unwrap_or("");
    if let Some(y) = year {
        format!("{d_w} {m_w} {}", cs_int_to_words(y))
    } else {
        format!("{d_w} {m_w}")
    }
}

fn cs_hard_cfg() -> &'static HardTextLang {
    static CFG: OnceLock<HardTextLang> = OnceLock::new();
    CFG.get_or_init(|| HardTextLang {
        dot: "tečka",
        version_dot: "tečka",
        slash: "lomeno",
        at: "zavináč",
        dash: "pomlčka",
        underscore: "podtržítko",
        colon: "dvojtečka",
        plus: "plus",
        number_word: "číslo",
        digits: [
            "nula", "jedna", "dva", "tři", "čtyři", "pět", "šest", "sedm", "osm", "devět",
        ],
        letters: Some(CS_LETTERS),
        date_preps: &["dne", "od", "do", "ke", "k", "před", "po", "v", "ve", "na"],
        phone_preps: &["tel", "telefon", "volejte", "číslo"],
        int_to_words: cs_int_to_words,
        format_date: cs_format_date,
    })
}

fn cs_roman_to_u32(s: &str) -> Option<u32> {
    match s {
        "I" => Some(1),
        "II" => Some(2),
        "III" => Some(3),
        "IV" => Some(4),
        "V" => Some(5),
        "VI" => Some(6),
        "VII" => Some(7),
        "VIII" => Some(8),
        "IX" => Some(9),
        "X" => Some(10),
        "XI" => Some(11),
        "XII" => Some(12),
        "XIV" => Some(14),
        "XV" => Some(15),
        "XVI" => Some(16),
        _ => None,
    }
}

struct CsTables {
    /// Unit map: unit -> (1, 2..4, 5+, decimal gen.sg, gender for 1/2)
    units: HashMap<
        &'static str,
        (
            &'static str,
            &'static str,
            &'static str,
            &'static str,
            CsGender,
        ),
    >,
    re_tel: Regex,
    re_psc: Regex,
    re_paragraf: Regex,
    re_cislo: Regex,
    re_spaced_date_full: Regex,
    re_date_range: Regex,
    re_decade: Regex,
    re_pol_stol: Regex,
    re_stol: Regex,
    re_hour_ord_pair: Regex,
    re_day_tohoto: Regex,
    re_ord_miste: Regex,
    re_ord_fem_noun: Regex,
    re_royal_roman: Regex,
    re_24_7: Regex,
    re_ratio_map: Regex,
    re_div_eq: Regex,
    re_sqrt_eq: Regex,
    re_pi_r2_eq: Regex,
    re_pow_neg: Regex,
    re_pow_pos: Regex,
    re_cmp_num: Regex,
    re_math_eq: Regex,
    re_math_add: Regex,
    re_pm: Regex,
    re_pi_approx: Regex,
    re_house_slash: Regex,
    re_score_colon: Regex,
    re_colon_time: Regex,
    re_hour_range: Regex,
    re_dur_hm: Regex,
    re_kc_per_kwh: Regex,
    re_mld_kc: Regex,
    re_mil_usd: Regex,
    re_kc_dash: Regex,
    re_kc: Regex,
    re_eur: Regex,
    re_usd: Regex,
    re_pct_attached: Regex,
    re_pct: Regex,
    re_attached_unit_adj: Regex,
    re_half_unit: Regex,
    re_num_unit: Regex,
    re_mult_x: Regex,
    re_one_of_n: Regex,
    re_prep_num: Regex,
    re_alnum_codes: Regex,
    re_3_plus_kk: Regex,
    re_chem: Regex,
    re_single_letter_num: Regex,
    re_abbrevs: Vec<(Regex, &'static str)>,
    re_num: Regex,
}

fn cs_tables() -> &'static CsTables {
    static T: OnceLock<CsTables> = OnceLock::new();
    T.get_or_init(|| {
        let ip = r"(?:\d{1,3}(?:[ \u{00a0}]\d{3})+|\d+)";
        let units: HashMap<
            &'static str,
            (&'static str, &'static str, &'static str, &'static str, CsGender),
        > = [
            ("°C", ("stupeň Celsia", "stupně Celsia", "stupňů Celsia", "stupně Celsia", CsGender::Masc)),
            ("℃", ("stupeň Celsia", "stupně Celsia", "stupňů Celsia", "stupně Celsia", CsGender::Masc)),
            ("°", ("stupeň", "stupně", "stupňů", "stupně", CsGender::Masc)),
            ("km/h", ("kilometr v hodině", "kilometry v hodině", "kilometrů v hodině", "kilometru v hodině", CsGender::Masc)),
            ("m/s²", ("metr za sekundu na druhou", "metry za sekundu na druhou", "metrů za sekundu na druhou", "metru za sekundu na druhou", CsGender::Masc)),
            ("m/s", ("metr za sekundu", "metry za sekundu", "metrů za sekundu", "metru za sekundu", CsGender::Masc)),
            ("m²", ("metr čtvereční", "metry čtvereční", "metrů čtverečních", "metru čtverečního", CsGender::Masc)),
            ("m³", ("metr krychlový", "metry krychlové", "metrů krychlových", "metru krychlového", CsGender::Masc)),
            ("kWh", ("kilowatthodina", "kilowatthodiny", "kilowatthodin", "kilowatthodiny", CsGender::Fem)),
            ("GHz", ("gigahertz", "gigahertzy", "gigahertzů", "gigahertzu", CsGender::Masc)),
            ("MHz", ("megahertz", "megahertzy", "megahertzů", "megahertzu", CsGender::Masc)),
            ("kHz", ("kilohertz", "kilohertzy", "kilohertzů", "kilohertzu", CsGender::Masc)),
            ("Hz", ("hertz", "hertzy", "hertzů", "hertzu", CsGender::Masc)),
            ("TB", ("terabajt", "terabajty", "terabajtů", "terabajtu", CsGender::Masc)),
            ("GB", ("gigabajt", "gigabajty", "gigabajtů", "gigabajtu", CsGender::Masc)),
            ("MB", ("megabajt", "megabajty", "megabajtů", "megabajtu", CsGender::Masc)),
            ("KB", ("kilobajt", "kilobajty", "kilobajtů", "kilobajtu", CsGender::Masc)),
            ("ms", ("milisekunda", "milisekundy", "milisekund", "milisekundy", CsGender::Fem)),
            ("km", ("kilometr", "kilometry", "kilometrů", "kilometru", CsGender::Masc)),
            ("cm", ("centimetr", "centimetry", "centimetrů", "centimetru", CsGender::Masc)),
            ("mm", ("milimetr", "milimetry", "milimetrů", "milimetru", CsGender::Masc)),
            ("kg", ("kilogram", "kilogramy", "kilogramů", "kilogramu", CsGender::Masc)),
            ("mg", ("miligram", "miligramy", "miligramů", "miligramu", CsGender::Masc)),
            ("ml", ("mililitr", "mililitry", "mililitrů", "mililitru", CsGender::Masc)),
            ("kW", ("kilowatt", "kilowatty", "kilowattů", "kilowattu", CsGender::Masc)),
            ("dB", ("decibel", "decibely", "decibelů", "decibelu", CsGender::Masc)),
            ("m", ("metr", "metry", "metrů", "metru", CsGender::Masc)),
            ("g", ("gram", "gramy", "gramů", "gramu", CsGender::Masc)),
            ("l", ("litr", "litry", "litrů", "litru", CsGender::Masc)),
            ("V", ("volt", "volty", "voltů", "voltu", CsGender::Masc)),
        ]
        .into_iter()
        .collect();

        CsTables {
            units,
            re_tel: Regex::new(r"(?i)\bTel\.\s*(\d{3})\s+(\d{3})\s+(\d{3})\b").unwrap(),
            re_psc: Regex::new(r"\bPSČ\s+(\d{3})\s+(\d{2})\b").unwrap(),
            re_paragraf: Regex::new(r"§\s*(\d+)(?:\s+odst\.\s*(\d+))?").unwrap(),
            re_cislo: Regex::new(r"(?i)\bč\.\s*(\d+)\b").unwrap(),
            re_spaced_date_full: Regex::new(
                r"\b([1-9]|[12]\d|3[01])\.\s*([1-9]|1[0-2])\.\s*((?:19|20)\d{2})\b"
            )
            .unwrap(),
            re_date_range: Regex::new(
                r"(?i)\b(od)\s+([1-9]|[12]\d|3[01])\.\s+(do)\s+([1-9]|[12]\d|3[01])\.\s*([1-9]|1[0-2])\."
            )
            .unwrap(),
            re_decade: Regex::new(r"\b([2-9]0)\.\s*(letech|léta|let)\b").unwrap(),
            re_pol_stol: Regex::new(r"\b([12])\.\s*pol\.\s*(\d{1,2})\.\s*stol\.").unwrap(),
            re_stol: Regex::new(r"\b(\d{1,2})\.\s*stol\.").unwrap(),
            re_hour_ord_pair: Regex::new(
                r"(?i)\b(mezi)\s+([1-9]|1\d|2[0-4])\.\s+a\s+([1-9]|1\d|2[0-4])\.\s+(hodinou)\b"
            )
            .unwrap(),
            re_day_tohoto: Regex::new(
                r"\b([1-9]|[12]\d|3[01])\.\s+(tohoto|příštího|minulého)\s+(měsíce)\b"
            )
            .unwrap(),
            re_ord_miste: Regex::new(r"(?i)\b(na|v|ve|o|při)\s+([1-9]|[12]\d|3[01])\.\s+(místě|patře|kole|dni|roce)\b").unwrap(),
            re_ord_fem_noun: Regex::new(r"\b([1-9]|1\d|20)\.\s+(světová|třída|část|polovina|liga|čtvrtina)\b").unwrap(),
            re_royal_roman: Regex::new(r"(?i)\b(Karla|Jana|Václava|Jiřího|Petra|Františka|Josefa|Ludvíka|Rudolfa|Ferdinanda|Alžběty|Jindřicha)\s+(I|II|III|IV|V|VI|VII|VIII|IX|X|XI|XII|XIV|XV|XVI)\.").unwrap(),
            re_24_7: Regex::new(r"\b24/7\b").unwrap(),
            re_ratio_map: Regex::new(&format!(r"\b(\d+)\s+:\s+({ip})\b")).unwrap(),
            re_div_eq: Regex::new(r"\b(\d+)\s*:\s*(\d+)\s*=\s*(\d+)\b").unwrap(),
            re_sqrt_eq: Regex::new(r"√(\d+)(?:\s*=\s*(\d+))?").unwrap(),
            re_pi_r2_eq: Regex::new(r"π([a-zA-Z])²(?:\s*=\s*(\d+))?").unwrap(),
            re_pow_neg: Regex::new(r"\b(\d+)⁻([¹²³⁴⁵⁶⁷⁸⁹])").unwrap(),
            re_pow_pos: Regex::new(r"\b(\d+)([²³])").unwrap(),
            re_cmp_num: Regex::new(r"\b([a-zA-Z])\s*(≥|≤)\s*(\d+)\b").unwrap(),
            re_math_eq: Regex::new(r"\s*=\s*(\d+)\b").unwrap(),
            re_math_add: Regex::new(r"\b(\d+)\s+\+\s+(\d+)\b").unwrap(),
            re_pm: Regex::new(r"±\s*(\d+)").unwrap(),
            re_pi_approx: Regex::new(r"π\s*≈\s*(\d+(?:,\d+)?)").unwrap(),
            re_house_slash: Regex::new(r"\b(\d{1,4})/(\d{1,3})\b").unwrap(),
            re_score_colon: Regex::new(r"\b(\d{1,2}):(\d)\b").unwrap(),
            re_colon_time: Regex::new(r"\b([01]?\d|2[0-3]):([0-5]\d)\b").unwrap(),
            re_hour_range: Regex::new(r"\b([01]?\d|2[0-3])\s*[-–—]\s*([01]?\d|2[0-3])\s*h\b").unwrap(),
            re_dur_hm: Regex::new(r"\b(\d{1,2})\s*h\s*([0-5]?\d)\s*min\b").unwrap(),
            re_kc_per_kwh: Regex::new(&format!(r"({ip}(?:,\d+)?)\s*Kč/kWh\b")).unwrap(),
            re_mld_kc: Regex::new(&format!(r"({ip}(?:,\d+)?)\s*mld\.\s*Kč")).unwrap(),
            re_mil_usd: Regex::new(&format!(r"({ip}(?:,\d+)?)\s*mil\.\s*(Kč|€|\$)")).unwrap(),
            re_kc_dash: Regex::new(&format!(r"({ip}),-")).unwrap(),
            re_kc: Regex::new(&format!(r"(-?{ip}(?:,\d+)?)\s*Kč")).unwrap(),
            re_eur: Regex::new(&format!(r"(-?{ip}(?:,\d+)?)\s*€")).unwrap(),
            re_usd: Regex::new(&format!(r"(-?{ip}(?:,\d+)?)\s*\$")).unwrap(),
            re_pct_attached: Regex::new(r"\b(\d{1,3})%\s+([a-zA-Zá-žÁ-Ž])").unwrap(),
            re_pct: Regex::new(&format!(r"(-?{ip}(?:,\d+)?)\s*%")).unwrap(),
            re_attached_unit_adj: Regex::new(r"\b(\d{1,3})(m|V|GB|MB|TB)\s+([a-zA-Zá-žÁ-Ž]+)").unwrap(),
            re_half_unit: Regex::new(r"\b(\d+),5\s*(l|km|kg|m|hodin\w*)\b").unwrap(),
            re_num_unit: Regex::new(&format!(
                r"(-?{ip}(?:,\d+)?)\s*(km/h|m/s²|m/s|°C|℃|°|m²|m³|kWh|GHz|MHz|kHz|Hz|TB|GB|MB|KB|ms|km|cm|mm|kg|mg|ml|kW|dB|m|g|l|V)"
            ))
            .unwrap(),
            re_mult_x: Regex::new(r"\b(\d+(?:,\d+)?)×").unwrap(),
            re_one_of_n: Regex::new(r"\b1\s+z\s+(\d+)\b").unwrap(),
            re_prep_num: Regex::new(r"(?i)\b(s|se|k|ke|bez|o|z|ze|před|mezi)\s+(\d{1,3})\b").unwrap(),
            re_alnum_codes: Regex::new(r"\b(5G|4G|3G|3D|2D|4K|8K)\b").unwrap(),
            re_3_plus_kk: Regex::new(r"(?i)\b(\d)\+kk\b").unwrap(),
            re_chem: Regex::new(r"\b(CO₂|H₂O|CO2|H2O)").unwrap(),
            re_single_letter_num: Regex::new(r"\b([A-Z])(\d{1,2})\b").unwrap(),
            re_abbrevs: vec![
                (Regex::new(r"\bnapř\.").unwrap(), "například"),
                (Regex::new(r"\bNapř\.").unwrap(), "Například"),
                (Regex::new(r"\bTzv\.").unwrap(), "Takzvaná"),
                (Regex::new(r"\btzv\.").unwrap(), "takzvaná"),
                (Regex::new(r"\bodst\.").unwrap(), "odstavec"),
                (Regex::new(r"\bTel\.").unwrap(), "telefon"),
                (Regex::new(r"\btel\.").unwrap(), "telefon"),
                (Regex::new(r"\bPSČ\b").unwrap(), "pé es čé"),
            ],
            re_num: Regex::new(&format!(r"(-?{ip})(?:,(\d+))?")).unwrap(),
        }
    })
}

fn cs_speak_kc(num_s: &str) -> String {
    let neg = num_s.starts_with('-');
    let pref = if neg { "minus " } else { "" };
    let body = strip_space_seps(num_s.trim_start_matches(['+', '-']));
    if let Some((ip, fp)) = body.split_once(',') {
        let n_int: i128 = ip.parse().unwrap_or(0);
        let hal: i128 = fp.parse().unwrap_or(0);
        let unit = cs_plural(n_int, "koruna", "koruny", "korun");
        let int_w = cs_int_gender(n_int, CsGender::Fem, false);
        if hal == 0 {
            format!("{pref}{int_w} {unit}")
        } else {
            format!("{pref}{int_w} {unit} {}", cs_int_to_words(hal))
        }
    } else {
        let n_int: i128 = body.parse().unwrap_or(0);
        let unit = cs_plural(n_int, "koruna", "koruny", "korun");
        format!(
            "{pref}{} {unit}",
            cs_int_gender(n_int, CsGender::Fem, false)
        )
    }
}

fn cs_speak_eur(num_s: &str) -> String {
    let neg = num_s.starts_with('-');
    let pref = if neg { "minus " } else { "" };
    let body = strip_space_seps(num_s.trim_start_matches(['+', '-']));
    if let Some((ip, fp)) = body.split_once(',') {
        let n_int: i128 = ip.parse().unwrap_or(0);
        let cents: i128 = fp.parse().unwrap_or(0);
        let unit = cs_plural(n_int, "euro", "eura", "eur");
        let int_w = cs_int_gender(n_int, CsGender::Neut, false);
        if cents == 0 {
            format!("{pref}{int_w} {unit}")
        } else {
            let cu = cs_plural(cents, "cent", "centy", "centů");
            format!("{pref}{int_w} {unit} {} {cu}", cs_int_to_words(cents))
        }
    } else {
        let n_int: i128 = body.parse().unwrap_or(0);
        let unit = cs_plural(n_int, "euro", "eura", "eur");
        format!(
            "{pref}{} {unit}",
            cs_int_gender(n_int, CsGender::Neut, false)
        )
    }
}

fn cs_speak_usd(num_s: &str) -> String {
    let neg = num_s.starts_with('-');
    let pref = if neg { "minus " } else { "" };
    let body = strip_space_seps(num_s.trim_start_matches(['+', '-']));
    if let Some((ip, fp)) = body.split_once(',') {
        let n_int: i128 = ip.parse().unwrap_or(0);
        let cents: i128 = fp.parse().unwrap_or(0);
        let unit = cs_plural(n_int, "dolar", "dolary", "dolarů");
        let int_w = cs_int_gender(n_int, CsGender::Masc, true);
        if cents == 0 {
            format!("{pref}{int_w} {unit}")
        } else {
            let cu = cs_plural(cents, "cent", "centy", "centů");
            format!("{pref}{int_w} {unit} {} {cu}", cs_int_to_words(cents))
        }
    } else {
        let n_int: i128 = body.parse().unwrap_or(0);
        let unit = cs_plural(n_int, "dolar", "dolary", "dolarů");
        format!(
            "{pref}{} {unit}",
            cs_int_gender(n_int, CsGender::Masc, true)
        )
    }
}

pub fn normalize_cs(text: &str) -> String {
    let t = cs_tables();
    let cfg = cs_hard_cfg();

    // 0. Unicode minus, fractions ½/¼/¾, URLs/emails/filenames/versions
    let s = normalize_unicode_minus(text)
        .replace('½', "půl")
        .replace('¼', "čtvrt")
        .replace('¾', "tři čtvrtiny")
        .replace('⅓', "třetina")
        .replace('⅔', "dvě třetiny");
    let s = normalize_web_files_versions(&s, cfg);

    // 1. Czech-specific phone (`Tel. 777 123 456`), postal code (`PSČ 110 00`), `§ 12 odst. 3`, `č. 5`
    let s = t
        .re_tel
        .replace_all(&s, |c: &Captures| {
            format!(
                "telefon {}, {}, {}",
                cs_int_to_words(c[1].parse().unwrap_or(0)),
                cs_int_to_words(c[2].parse().unwrap_or(0)),
                cs_int_to_words(c[3].parse().unwrap_or(0))
            )
        })
        .into_owned();
    let s = t
        .re_psc
        .replace_all(&s, |c: &Captures| {
            let p1 = cs_int_to_words(c[1].parse().unwrap_or(0));
            let p2 = if c[2].starts_with('0') {
                cs_digits_to_words(&c[2])
            } else {
                cs_int_to_words(c[2].parse().unwrap_or(0))
            };
            format!("pé es čé {p1} {p2}")
        })
        .into_owned();
    let s = t
        .re_paragraf
        .replace_all(&s, |c: &Captures| {
            let p = cs_int_to_words(c[1].parse().unwrap_or(0));
            if let Some(o) = c.get(2) {
                format!(
                    "paragraf {p}, odstavec {}",
                    cs_int_to_words(o.as_str().parse().unwrap_or(0))
                )
            } else {
                format!("paragraf {p}")
            }
        })
        .into_owned();
    let s = t
        .re_cislo
        .replace_all(&s, |c: &Captures| {
            let d = &c[1];
            if d.len() >= 5 || (d.len() >= 2 && d.starts_with('0')) {
                format!("číslo {}", cs_digits_to_words(d))
            } else {
                format!("číslo {}", cs_int_to_words(d.parse().unwrap_or(0)))
            }
        })
        .into_owned();

    // 2. Spaced Czech dates (`1. 5. 2024`, `Od 3. do 7. 6.`), decades, centuries, ordinal hours/places/royals
    let s = t
        .re_spaced_date_full
        .replace_all(&s, |c: &Captures| {
            let d: u32 = c[1].parse().unwrap_or(1);
            let m: u32 = c[2].parse().unwrap_or(1);
            let y: i128 = c[3].parse().unwrap_or(2000);
            cs_format_date(d, m, Some(y), "")
        })
        .into_owned();
    let s = t
        .re_date_range
        .replace_all(&s, |c: &Captures| {
            let d1: u32 = c[2].parse().unwrap_or(1);
            let d2: u32 = c[4].parse().unwrap_or(1);
            let m: u32 = c[5].parse().unwrap_or(1);
            let mw = CS_MONTHS_GEN.get(m as usize).copied().unwrap_or("");
            format!(
                "{} {} {} {} {mw}",
                &c[1],
                cs_ordinal(d1, CsOrdForm::GenMasc),
                &c[3],
                cs_ordinal(d2, CsOrdForm::GenMasc)
            )
        })
        .into_owned();
    let s = normalize_numeric_dates(&s, cfg, false);

    let s = t
        .re_decade
        .replace_all(&s, |c: &Captures| {
            let n: u32 = c[1].parse().unwrap_or(90);
            format!("{} {}", cs_ordinal(n, CsOrdForm::LocPlur), &c[2])
        })
        .into_owned();
    let s = t
        .re_pol_stol
        .replace_all(&s, |c: &Captures| {
            let p: u32 = c[1].parse().unwrap_or(1);
            let st: u32 = c[2].parse().unwrap_or(19);
            let pw = if p == 1 { "první" } else { "druhé" };
            format!(
                "{pw} polovině {} století",
                cs_ordinal(st, CsOrdForm::GenMasc)
            )
        })
        .into_owned();
    let s = t
        .re_stol
        .replace_all(&s, |c: &Captures| {
            let st: u32 = c[1].parse().unwrap_or(19);
            format!("{} století", cs_ordinal(st, CsOrdForm::GenMasc))
        })
        .into_owned();
    let s = t
        .re_hour_ord_pair
        .replace_all(&s, |c: &Captures| {
            let h1: u32 = c[2].parse().unwrap_or(1);
            let h2: u32 = c[3].parse().unwrap_or(2);
            format!(
                "{} {} a {} {}",
                &c[1],
                cs_ordinal(h1, CsOrdForm::FemIns),
                cs_ordinal(h2, CsOrdForm::FemIns),
                &c[4]
            )
        })
        .into_owned();
    let s = t
        .re_day_tohoto
        .replace_all(&s, |c: &Captures| {
            let d: u32 = c[1].parse().unwrap_or(1);
            format!("{} {} {}", cs_ordinal(d, CsOrdForm::GenMasc), &c[2], &c[3])
        })
        .into_owned();
    let s = t
        .re_ord_miste
        .replace_all(&s, |c: &Captures| {
            let n: u32 = c[2].parse().unwrap_or(1);
            format!("{} {} {}", &c[1], cs_ordinal(n, CsOrdForm::LocNeut), &c[3])
        })
        .into_owned();
    let s = t
        .re_ord_fem_noun
        .replace_all(&s, |c: &Captures| {
            let n: u32 = c[1].parse().unwrap_or(1);
            format!("{} {}", cs_ordinal(n, CsOrdForm::FemNom), &c[2])
        })
        .into_owned();
    let s = t
        .re_royal_roman
        .replace_all(&s, |c: &Captures| {
            if let Some(n) = cs_roman_to_u32(&c[2]) {
                let ord = cs_ordinal(n, CsOrdForm::GenMasc);
                let mut chs = ord.chars();
                let cap = match chs.next() {
                    Some(first) => format!("{}{}", first.to_uppercase(), chs.as_str()),
                    None => ord,
                };
                format!("{} {cap}", &c[1])
            } else {
                c[0].to_string()
            }
        })
        .into_owned();

    // 3. Codes, phones, `24/7`, chemical formulas, `3+kk`, `5G`/`3D`, `A4`/`D1`
    let s = normalize_codes_and_phones(&s, cfg);
    let s = normalize_zero_padded_hyphen_codes(&s, cfg);
    let s = t.re_24_7.replace_all(&s, "dvacet čtyři sedm").into_owned();
    let s = t
        .re_chem
        .replace_all(&s, |c: &Captures| match &c[1] {
            "CO₂" | "CO2" => "cé ó dvě".to_string(),
            _ => "há dvě ó".to_string(),
        })
        .into_owned();
    let s = t
        .re_3_plus_kk
        .replace_all(&s, |c: &Captures| {
            format!("{} plus ká ká", cs_int_to_words(c[1].parse().unwrap_or(0)))
        })
        .into_owned();
    let s = t
        .re_alnum_codes
        .replace_all(&s, |c: &Captures| match &c[1] {
            "5G" => "pět gé".to_string(),
            "4G" => "čtyři gé".to_string(),
            "3G" => "tři gé".to_string(),
            "3D" => "tři dé".to_string(),
            "2D" => "dva dé".to_string(),
            "4K" => "čtyři ká".to_string(),
            "8K" => "osm ká".to_string(),
            other => other.to_string(),
        })
        .into_owned();
    let s = replace_bounded(
        &t.re_single_letter_num,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_alphanumeric())
                && !next_char(src, end).is_some_and(|c| c.is_alphanumeric())
        },
        |c| {
            let letter = cfg.letter_name(c[1].chars().next().unwrap());
            let num = cs_int_to_words(c[2].parse().unwrap_or(0));
            format!("{letter} {num}")
        },
    );

    // 4. Math & ratios (from Issue #3)
    let s = t
        .re_pi_r2_eq
        .replace_all(&s, |c: &Captures| {
            let var = cfg.letter_name(c[1].chars().next().unwrap());
            if let Some(rhs) = c.get(2) {
                let n: i128 = rhs.as_str().parse().unwrap_or(0);
                format!(
                    "pí {var} na druhou se rovná {}",
                    cs_int_case(n, CsCase::Dat)
                )
            } else {
                format!("pí {var} na druhou")
            }
        })
        .into_owned();
    let s = t
        .re_pi_approx
        .replace_all(&s, |c: &Captures| {
            format!("pí je přibližně {}", cs_decimal_to_words(&c[1]))
        })
        .into_owned();
    let s = t
        .re_div_eq
        .replace_all(&s, |c: &Captures| {
            let a: i128 = c[1].parse().unwrap_or(0);
            let b: i128 = c[2].parse().unwrap_or(0);
            let r: i128 = c[3].parse().unwrap_or(0);
            format!(
                "{} děleno {} se rovná {}",
                cs_int_to_words(a),
                cs_int_case(b, CsCase::Ins),
                cs_int_case(r, CsCase::Dat)
            )
        })
        .into_owned();
    let s = t
        .re_ratio_map
        .replace_all(&s, |c: &Captures| {
            let a: i128 = c[1].parse().unwrap_or(1);
            let b: i128 = strip_space_seps(&c[2]).parse().unwrap_or(0);
            format!("{} ku {}", cs_int_to_words(a), cs_int_case(b, CsCase::Dat))
        })
        .into_owned();
    let s = t
        .re_sqrt_eq
        .replace_all(&s, |c: &Captures| {
            let a: i128 = c[1].parse().unwrap_or(0);
            let prep = if matches!(a, 6 | 7 | 16 | 17 | 60..=79) {
                "ze"
            } else {
                "z"
            };
            let head = format!("odmocnina {prep} {}", cs_int_case(a, CsCase::GenLoc));
            if let Some(rhs) = c.get(2) {
                format!(
                    "{head} se rovná {}",
                    cs_int_case(rhs.as_str().parse().unwrap_or(0), CsCase::Dat)
                )
            } else {
                head
            }
        })
        .into_owned();
    let s = t
        .re_pow_neg
        .replace_all(&s, |c: &Captures| {
            let base = cs_int_to_words(c[1].parse().unwrap_or(0));
            let exp: u32 = match &c[2] {
                "¹" => 1,
                "²" => 2,
                "³" => 3,
                "⁴" => 4,
                "⁵" => 5,
                "⁶" => 6,
                "⁷" => 7,
                "⁸" => 8,
                _ => 9,
            };
            format!("{base} na minus {}", cs_ordinal(exp, CsOrdForm::FemIns))
        })
        .into_owned();
    let s = t
        .re_pow_pos
        .replace_all(&s, |c: &Captures| {
            let base = cs_int_to_words(c[1].parse().unwrap_or(0));
            let exp = if &c[2] == "²" { "druhou" } else { "třetí" };
            format!("{base} na {exp}")
        })
        .into_owned();
    let s = t
        .re_cmp_num
        .replace_all(&s, |c: &Captures| {
            let var = cfg.letter_name(c[1].chars().next().unwrap());
            let op = if &c[2] == "≥" {
                "je větší nebo rovno"
            } else {
                "je menší nebo rovno"
            };
            let n: i128 = c[3].parse().unwrap_or(0);
            format!("{var} {op} {}", cs_int_case(n, CsCase::Dat))
        })
        .into_owned();
    let s = t
        .re_math_add
        .replace_all(&s, |c: &Captures| {
            format!(
                "{} plus {}",
                cs_int_to_words(c[1].parse().unwrap_or(0)),
                cs_int_to_words(c[2].parse().unwrap_or(0))
            )
        })
        .into_owned();
    let s = t
        .re_math_eq
        .replace_all(&s, |c: &Captures| {
            format!(
                " se rovná {}",
                cs_int_case(c[1].parse().unwrap_or(0), CsCase::Dat)
            )
        })
        .into_owned();
    let s = t
        .re_pm
        .replace_all(&s, |c: &Captures| format!("plus minus {}", &c[1]))
        .into_owned();

    // 5. Times, durations, house numbers (`Dlouhá 12/5`), scores (`3:2`)
    let s = t
        .re_hour_range
        .replace_all(&s, |c: &Captures| {
            let h1: i128 = c[1].parse().unwrap_or(0);
            let h2: i128 = c[2].parse().unwrap_or(0);
            format!(
                "od {} do {} hodin",
                cs_int_case(h1, CsCase::GenLoc),
                cs_int_case(h2, CsCase::GenLoc)
            )
        })
        .into_owned();
    let s = t
        .re_dur_hm
        .replace_all(&s, |c: &Captures| {
            let h: i128 = c[1].parse().unwrap_or(0);
            let m: i128 = c[2].parse().unwrap_or(0);
            let hw = match h {
                1 => "jednu hodinu".to_string(),
                2..=4 => format!("{} hodiny", cs_int_gender(h, CsGender::Fem, false)),
                _ => format!("{} hodin", cs_int_to_words(h)),
            };
            let mw = match m {
                1 => "jednu minutu".to_string(),
                2..=4 => format!("{} minuty", cs_int_gender(m, CsGender::Fem, false)),
                _ => format!("{} minut", cs_int_to_words(m)),
            };
            format!("{hw} {mw}")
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
            let hw = cs_int_to_words(hh);
            if mm == 0 {
                format!("{hw} hodin")
            } else if mm < 10 {
                format!("{hw} nula {}", CS_ONES[mm as usize])
            } else {
                format!("{hw} {}", cs_int_to_words(mm))
            }
        },
    );
    let s = replace_bounded(
        &t.re_score_colon,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_alphanumeric() || c == ':')
                && !next_char(src, end).is_some_and(|c| c.is_alphanumeric() || c == ':')
        },
        |c| {
            format!(
                "{} {}",
                cs_int_to_words(c[1].parse().unwrap_or(0)),
                cs_int_to_words(c[2].parse().unwrap_or(0))
            )
        },
    );
    let s = replace_bounded(
        &t.re_house_slash,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_alphanumeric() || c == '/')
                && !next_char(src, end).is_some_and(|c| c.is_alphanumeric() || c == '/')
        },
        |c| {
            format!(
                "{} lomeno {}",
                cs_int_to_words(c[1].parse().unwrap_or(0)),
                cs_int_to_words(c[2].parse().unwrap_or(0))
            )
        },
    );

    // 6. Numeric ranges (ascending -> `až`, descending like `3-1` -> score `tři jedna`)
    let s = normalize_numeric_ranges(&s, "až", true, cs_decimal_to_words);

    // 7. Currencies (`4,90 Kč/kWh`, `2,5 mld. Kč`, `3 mil. $`, `499,-`, `Kč`, `€`, `$`)
    let s = t
        .re_kc_per_kwh
        .replace_all(&s, |c: &Captures| {
            format!("{} za kilowatthodinu", cs_speak_kc(&c[1]))
        })
        .into_owned();
    let s = t
        .re_mld_kc
        .replace_all(&s, |c: &Captures| {
            let body = strip_space_seps(&c[1]);
            if let Some(ip) = body.strip_suffix(",5") {
                let n: i128 = ip.parse().unwrap_or(0);
                return format!(
                    "{} a půl miliardy korun",
                    cs_int_gender(n, CsGender::Fem, false)
                );
            }
            if body.contains(',') {
                format!("{} miliardy korun", cs_decimal_to_words(&body))
            } else {
                let n: i128 = body.parse().unwrap_or(0);
                let u = cs_plural(n, "miliarda", "miliardy", "miliard");
                format!("{} {u} korun", cs_int_gender(n, CsGender::Fem, false))
            }
        })
        .into_owned();
    let s = t
        .re_mil_usd
        .replace_all(&s, |c: &Captures| {
            let body = strip_space_seps(&c[1]);
            let cur = match &c[2] {
                "Kč" => "korun",
                "€" => "eur",
                _ => "dolarů",
            };
            if let Some(ip) = body.strip_suffix(",5") {
                let n: i128 = ip.parse().unwrap_or(0);
                return format!(
                    "{} a půl milionu {cur}",
                    cs_int_gender(n, CsGender::Masc, true)
                );
            }
            if body.contains(',') {
                format!("{} milionu {cur}", cs_decimal_to_words(&body))
            } else {
                let n: i128 = body.parse().unwrap_or(0);
                let u = cs_plural(n, "milion", "miliony", "milionů");
                format!("{} {u} {cur}", cs_int_gender(n, CsGender::Masc, true))
            }
        })
        .into_owned();
    let s = t
        .re_kc_dash
        .replace_all(&s, |c: &Captures| cs_speak_kc(&c[1]))
        .into_owned();
    let s = replace_bounded(
        &t.re_kc,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_latin_alnum_or_slash),
        |c| cs_speak_kc(&c[1]),
    );
    let s = replace_bounded(
        &t.re_eur,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_latin_alnum_or_slash),
        |c| cs_speak_eur(&c[1]),
    );
    let s = replace_bounded(
        &t.re_usd,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_latin_alnum_or_slash),
        |c| cs_speak_usd(&c[1]),
    );

    // 8. Percentages (attached adjectival `5% šance` -> `pětiprocentní šance` vs spaced `37 %`)
    let s = t
        .re_pct_attached
        .replace_all(&s, |c: &Captures| {
            let n: u32 = c[1].parse().unwrap_or(0);
            if let Some(stem) = cs_compound_stem(n) {
                format!("{stem}procentní {}", &c[2])
            } else {
                format!("{} procent {}", cs_int_to_words(n as i128), &c[2])
            }
        })
        .into_owned();
    let s = replace_bounded(
        &t.re_pct,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_latin_alnum_or_slash),
        |c| {
            let raw = &c[1];
            if raw.contains(',') {
                format!("{} procenta", cs_decimal_to_words(raw))
            } else {
                let n: i128 = strip_space_seps(raw).parse().unwrap_or(0);
                let u = cs_plural(n, "procento", "procenta", "procent");
                format!("{} {u}", cs_int_gender(n, CsGender::Neut, false))
            }
        },
    );

    // 9. Attached compound unit adjectives (`20m bazén`, `12V baterie`, `16GB paměť`)
    let s = t
        .re_attached_unit_adj
        .replace_all(&s, |c: &Captures| {
            let n: u32 = c[1].parse().unwrap_or(0);
            let unit = &c[2];
            let noun = &c[3];
            if let Some(stem) = cs_compound_stem(n) {
                let fem = noun.ends_with(['e', 'a', 'ě', 'ť', 'ž', 'š', 'č']);
                let adj = match unit {
                    "m" => {
                        if fem {
                            "metrová"
                        } else {
                            "metrový"
                        }
                    }
                    "V" => {
                        if fem {
                            "voltová"
                        } else {
                            "voltový"
                        }
                    }
                    "GB" => {
                        if fem {
                            "gigabajtová"
                        } else {
                            "gigabajtový"
                        }
                    }
                    "MB" => {
                        if fem {
                            "megabajtová"
                        } else {
                            "megabajtový"
                        }
                    }
                    _ => {
                        if fem {
                            "terabajtová"
                        } else {
                            "terabajtový"
                        }
                    }
                };
                format!("{stem}{adj} {noun}")
            } else {
                c[0].to_string()
            }
        })
        .into_owned();

    // 10. Natural `1,5 l` -> `jeden a půl litru` and general number + unit
    let s = t
        .re_half_unit
        .replace_all(&s, |c: &Captures| {
            let n: i128 = c[1].parse().unwrap_or(1);
            let u = match &c[2] {
                "l" => "litru",
                "km" => "kilometru",
                "kg" => "kilogramu",
                "m" => "metru",
                other => other,
            };
            format!("{} a půl {u}", cs_int_gender(n, CsGender::Masc, true))
        })
        .into_owned();
    let s = replace_bounded(
        &t.re_num_unit,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_latin_alnum_or_slash)
                && !next_char(src, end).is_some_and(|c| c.is_alphanumeric())
        },
        |c| {
            let num_s = &c[1];
            let unit = &c[2];
            let &(one, few, many, dec_gen, gender) = t.units.get(unit).unwrap();
            if num_s.contains(',') {
                format!("{} {dec_gen}", cs_decimal_to_words(num_s))
            } else {
                let n: i128 = strip_space_seps(num_s).parse().unwrap_or(0);
                let label = cs_plural(n, one, few, many);
                format!("{} {label}", cs_int_gender(n, gender, true))
            }
        },
    );

    // 11. Multipliers (`3×` -> `třikrát`, `2,5×` -> `dvaapůlkrát`) & `1 z 5` -> `jeden z pěti`
    let s = t
        .re_mult_x
        .replace_all(&s, |c: &Captures| {
            let raw = &c[1];
            if raw == "2,5" {
                "dvaapůlkrát".to_string()
            } else if raw == "1,5" {
                "jedenapůlkrát".to_string()
            } else if raw.contains(',') {
                format!("{} krát", cs_decimal_to_words(raw))
            } else {
                let n: i128 = raw.parse().unwrap_or(0);
                match n {
                    1 => "jednou".to_string(),
                    2 => "dvakrát".to_string(),
                    3 => "třikrát".to_string(),
                    4 => "čtyřikrát".to_string(),
                    5 => "pětkrát".to_string(),
                    _ => format!("{}krát", cs_int_to_words(n)),
                }
            }
        })
        .into_owned();
    let s = t
        .re_one_of_n
        .replace_all(&s, |c: &Captures| {
            let n: i128 = c[1].parse().unwrap_or(0);
            format!("jeden z {}", cs_int_case(n, CsCase::GenLoc))
        })
        .into_owned();

    // 12. Preposition + integer declension (`S 5 lidmi`, `Ke 3 domům`, `Bez 2 bodů`, `Se 40 dětmi`, `O 2 ženách`, `Před 100 lety`)
    let s = replace_bounded(
        &t.re_prep_num,
        &s,
        |src, _, end| {
            // Do not decline if followed by `,` (decimal like `o 1,5`), `.` (ordinal), or `:`
            !next_char(src, end).is_some_and(|c| matches!(c, ',' | '.' | ':' | '/'))
        },
        |c| {
            let prep = &c[1];
            let n: i128 = c[2].parse().unwrap_or(0);
            let case = match prep.to_lowercase().as_str() {
                "s" | "se" | "před" | "mezi" => CsCase::Ins,
                "k" | "ke" => CsCase::Dat,
                "bez" | "o" | "z" | "ze" => CsCase::GenLoc,
                _ => CsCase::Nom,
            };
            format!("{prep} {}", cs_int_case(n, case))
        },
    );

    // 13. Abbreviations (`např.`, `Tzv.`, `odst.`, `Tel.`, `PSČ`)
    let mut s = s;
    for (re, repl) in &t.re_abbrevs {
        s = re.replace_all(&s, *repl).into_owned();
    }

    // 14. Remaining numbers & decimals
    let s = replace_bounded(
        &t.re_num,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_latin_alnum_or_slash)
                && !next_char(src, end).is_some_and(is_latin_alnum_or_slash)
        },
        |c| {
            let ip = &c[1];
            if let Some(fp) = c.get(2) {
                return cs_decimal_to_words(&format!("{ip},{}", fp.as_str()));
            }
            let clean = strip_space_seps(ip);
            let n: i128 = clean.parse().unwrap_or(0);
            // Czech years 1800..=1999 after `roce` read naturally as `devatenáct set osmdesát devět`
            let start = c.get(0).unwrap().start();
            if (1800..=1999).contains(&n)
                && !ip.contains(' ')
                && preceded_by_any_word(&s[..start], &["roce", "roku"])
            {
                let (hi, lo) = (n / 100, n % 100);
                if lo == 0 {
                    return format!("{} set", cs_int_to_words(hi));
                }
                return format!("{} set {}", cs_int_to_words(hi), cs_int_to_words(lo));
            }
            cs_int_to_words(n)
        },
    );

    collapse_ws(&s)
}
