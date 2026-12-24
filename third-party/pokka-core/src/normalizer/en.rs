//! English (US/GB/AU) text normalizer.

use super::common::{
    collapse_ws, is_ascii_alnum_or_slash, next_char, normalize_codes_and_phones,
    normalize_fractions_and_math, normalize_numeric_dates, normalize_numeric_ranges,
    normalize_short_model_codes, normalize_unicode_minus, normalize_web_files_versions,
    normalize_zero_padded_hyphen_codes, prev_char, replace_bounded, spell_out, HardTextLang,
    MathFracWords,
};
use regex::{Captures, Regex};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

const EN_ONES: &[&str] = &[
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const EN_TENS: &[&str] = &[
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const EN_SCALES: &[&str] = &["", "thousand", "million", "billion", "trillion"];

const EN_MONTHS: &[&str] = &[
    "",
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub fn en_int_to_words(n: i128, neg_word: &str) -> String {
    if n == i128::MIN {
        return n.to_string();
    }
    if n < 0 {
        return format!("{neg_word} {}", en_int_to_words(-n, neg_word));
    }
    if n < 20 {
        return EN_ONES[n as usize].to_string();
    }
    if n < 100 {
        let (q, r) = (n / 10, n % 10);
        return if r == 0 {
            EN_TENS[q as usize].to_string()
        } else {
            format!("{}-{}", EN_TENS[q as usize], EN_ONES[r as usize])
        };
    }
    if n < 1000 {
        let (q, r) = (n / 100, n % 100);
        return if r == 0 {
            format!("{} hundred", EN_ONES[q as usize])
        } else {
            format!(
                "{} hundred {}",
                EN_ONES[q as usize],
                en_int_to_words(r, neg_word)
            )
        };
    }
    let mut parts = Vec::new();
    let mut rem = n;
    let mut idx = 0usize;
    while rem > 0 {
        let chunk = rem % 1000;
        rem /= 1000;
        if chunk > 0 {
            let w = en_int_to_words(chunk, neg_word);
            let sc = EN_SCALES.get(idx).copied().unwrap_or("");
            if sc.is_empty() {
                parts.push(w);
            } else {
                parts.push(format!("{w} {sc}"));
            }
        }
        idx += 1;
    }
    parts.reverse();
    parts.join(" ")
}

pub fn en_ordinal_to_words(n: i128) -> String {
    let base = en_int_to_words(n, "negative");
    let (prefix, sep, last) = if let Some((p, l)) = base.rsplit_once('-') {
        (p, "-", l)
    } else if let Some((p, l)) = base.rsplit_once(' ') {
        (p, " ", l)
    } else {
        ("", "", base.as_str())
    };
    let ord = match last {
        "one" => "first".to_string(),
        "two" => "second".to_string(),
        "three" => "third".to_string(),
        "five" => "fifth".to_string(),
        "eight" => "eighth".to_string(),
        "nine" => "ninth".to_string(),
        "twelve" => "twelfth".to_string(),
        _ if last.ends_with('y') => format!("{}ieth", &last[..last.len() - 1]),
        _ => format!("{last}th"),
    };
    if prefix.is_empty() {
        ord
    } else {
        format!("{prefix}{sep}{ord}")
    }
}

pub fn en_decimal_to_words(num_str: &str, neg_word: &str) -> String {
    let neg = num_str.starts_with('-');
    let pos = num_str.starts_with('+');
    let s = num_str.trim_start_matches(['+', '-']).replace(',', "");
    let val = if let Some((ip, fp)) = s.split_once('.') {
        let head = if ip.is_empty() {
            "zero".to_string()
        } else {
            en_int_to_words(ip.parse::<i128>().unwrap_or(0), neg_word)
        };
        let digits: Vec<&str> = fp
            .bytes()
            .filter(u8::is_ascii_digit)
            .map(|b| EN_ONES[(b - b'0') as usize])
            .collect();
        format!("{head} point {}", digits.join(" "))
    } else {
        en_int_to_words(s.parse::<i128>().unwrap_or(0), neg_word)
    };
    if neg {
        format!("{neg_word} {val}")
    } else if pos {
        format!("plus {val}")
    } else {
        val
    }
}

pub fn en_year_to_words(year: i128) -> String {
    if year < 0 {
        return en_int_to_words(year, "negative");
    }
    if year == 2000 {
        return "two thousand".to_string();
    }
    if (2001..=2009).contains(&year) {
        return format!("two thousand {}", EN_ONES[(year - 2000) as usize]);
    }
    if (2010..=2099).contains(&year) {
        return format!("twenty {}", en_int_to_words(year - 2000, "negative"));
    }
    let (hi, lo) = (year / 100, year % 100);
    if lo == 0 {
        format!("{} hundred", en_int_to_words(hi, "negative"))
    } else if lo < 10 {
        format!(
            "{} oh {}",
            en_int_to_words(hi, "negative"),
            EN_ONES[lo as usize]
        )
    } else {
        format!(
            "{} {}",
            en_int_to_words(hi, "negative"),
            en_int_to_words(lo, "negative")
        )
    }
}

pub fn en_digits_to_words(s: &str) -> String {
    s.bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| EN_ONES[(b - b'0') as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

fn en_int_default(n: i128) -> String {
    en_int_to_words(n, "negative")
}

fn en_decimal_default(s: &str) -> String {
    en_decimal_to_words(s, "negative")
}

fn en_format_date(day: u32, month: u32, year: Option<i128>, _prefix: &str) -> String {
    let m_name = EN_MONTHS.get(month as usize).copied().unwrap_or("");
    let d_ord = en_ordinal_to_words(day as i128);
    if let Some(y) = year {
        format!("{m_name} {d_ord}, {}", en_year_to_words(y))
    } else {
        format!("{m_name} {d_ord}")
    }
}

fn en_hard_cfg() -> &'static HardTextLang {
    static CFG: OnceLock<HardTextLang> = OnceLock::new();
    CFG.get_or_init(|| HardTextLang {
        dot: "dot",
        version_dot: "point",
        slash: "slash",
        at: "at",
        dash: "dash",
        underscore: "underscore",
        colon: "colon",
        plus: "plus",
        number_word: "number",
        digits: [
            "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
        ],
        letters: None,
        date_preps: &[
            "on", "by", "until", "before", "after", "since", "from", "dated", "due",
        ],
        phone_preps: &["call", "dial", "phone", "text", "ring", "at", "number"],
        int_to_words: en_int_default,
        format_date: en_format_date,
    })
}

fn en_unit_code_digits_to_words(digits: &str) -> String {
    if digits.len() >= 2 && digits.starts_with('0') {
        return digits
            .bytes()
            .filter(u8::is_ascii_digit)
            .map(|b| {
                if b == b'0' {
                    "oh"
                } else {
                    EN_ONES[(b - b'0') as usize]
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
    }
    let n = digits.parse::<i128>().unwrap_or(0);
    if digits.len() <= 2 {
        return en_int_to_words(n, "negative");
    }
    let (hi, lo) = (n / 100, n % 100);
    let hi_words = if digits.len() == 3 {
        EN_ONES[hi as usize].to_string()
    } else if lo == 0 && hi % 10 == 0 {
        return format!("{} thousand", EN_ONES[(hi / 10) as usize]);
    } else {
        en_int_to_words(hi, "negative")
    };
    if lo == 0 {
        format!("{hi_words} hundred")
    } else if lo < 10 {
        format!("{hi_words} oh {}", EN_ONES[lo as usize])
    } else {
        format!("{hi_words} {}", en_int_to_words(lo, "negative"))
    }
}

struct EnTables {
    initialisms: HashSet<&'static str>,
    pronounceable: HashSet<&'static str>,
    short_caps: HashSet<&'static str>,
    alnum_map: HashMap<&'static str, &'static str>,
    compound_units: HashMap<&'static str, &'static str>,
    units_sp: HashMap<&'static str, (&'static str, &'static str)>,

    re_phone: Regex,
    re_duration_hm: Regex,
    re_time_range: Regex,
    re_time: Regex,
    re_hour_ampm: Regex,
    re_currency_range: Regex,
    re_currency: Regex,
    re_percent: Regex,
    re_day_range: Regex,
    re_month_range: Regex,
    re_month_abbrev: Regex,
    re_day_abbrev: Regex,
    re_month_day_ord: Regex,
    re_ordinal: Regex,
    re_decade: Regex,
    re_num_unit: Regex,
    re_unit_compound: Regex,
    re_alnum: Regex,
    re_unit_code_ctx: Regex,
    re_fraction: Regex,
    re_24_7: Regex,
    re_number: Regex,
    re_dotted_init: Regex,
    re_allcaps: Regex,
    re_alpha2: Regex,
    re_title_abbrevs: Vec<(Regex, &'static str, TitleCond)>,
}

#[derive(Clone, Copy)]
enum TitleCond {
    Always,
    FollowedByUpper,
    StreetSuffix,
    FollowedByDigit,
    NotFollowedByAlnum,
}

fn en_tables() -> &'static EnTables {
    static T: OnceLock<EnTables> = OnceLock::new();
    T.get_or_init(|| {
        let initialisms: HashSet<&'static str> = [
            "AI", "API", "ATM", "AWS", "BBC", "BGP", "BPM", "BYU", "CBS", "CD", "CDC", "CEO",
            "CFO", "CIA", "CLI", "CNN", "COO", "CPU", "CSS", "CST", "CTO", "CVS", "DC", "DDP",
            "DIY", "DMV", "DNA", "DNS", "DOJ", "DOT", "DVD", "ECG", "EEG", "EKG", "EMA", "EMT",
            "EPA", "ESPN", "EST", "ETA", "EU", "FAA", "FAQ", "FBI", "FCC", "FDA", "FDIC", "FM",
            "FPS", "FTC", "FYI", "GCP", "GDP", "GMT", "GOP", "GPS", "GPU", "GUI", "HBO", "HD",
            "HDD", "HIV", "HMO", "HR", "HTML", "HTTP", "HTTPS", "IBM", "ICU", "ID", "IMF", "IPO",
            "IQ", "IRA", "IRS", "ISP", "JFK", "KGB", "KPI", "KPH", "LCD", "LED", "LGBT", "LLC",
            "LLM", "LP", "MBA", "MD", "MIT", "ML", "MLB", "MLS", "MPH", "MRI", "MST", "MTV",
            "NAACP", "NBA", "NBC", "NCAA", "NFL", "NGO", "NHL", "NIH", "NLP", "NPR", "NSA", "NSF",
            "NY", "NYC", "NYPD", "NYU", "PBS", "PC", "PCM", "PDF", "PGA", "PHD", "PHP", "POW",
            "PR", "PST", "PTSD", "PVC", "RGB", "RNA", "ROI", "RPM", "RSVP", "RTX", "RV", "SDK",
            "SEC", "SF", "SMS", "SQL", "SSD", "SSH", "SSL", "SUV", "TBA", "TBD", "TCP", "TLS",
            "TMI", "TSA", "TTS", "TV", "UCLA", "UDP", "UFO", "UK", "UN", "UPS", "URL", "US", "USA",
            "USB", "USDA", "USPS", "UTC", "UV", "VA", "VC", "VCR", "VHS", "VIP", "VPN", "VS",
            "WHO", "WTO", "WWII", "XML",
        ]
        .into_iter()
        .collect();

        let pronounceable: HashSet<&'static str> = [
            "AIDS", "ASAP", "ASCII", "AWOL", "BASIC", "COBOL", "COVID", "DARPA", "FEMA", "FIFA",
            "FLAC", "FORTRAN", "GIF", "ICANN", "JPEG", "LASER", "NAFTA", "NASA", "NATO", "NORAD",
            "OPEC", "OSHA", "PIN", "POTUS", "RADAR", "RAM", "ROM", "SCOTUS", "SCUBA", "SIM",
            "SONAR", "STEM", "SWAT", "UNESCO", "UNICEF", "YAML", "ZIP",
        ]
        .into_iter()
        .collect();

        let short_caps: HashSet<&'static str> = [
            "A", "I", "AM", "AN", "AS", "AT", "BE", "BY", "DO", "GO", "HE", "HI", "IF", "IN",
            "IS", "IT", "ME", "MY", "NO", "OF", "OH", "OK", "ON", "OR", "SO", "TO", "UP", "WE",
            "ALL", "AND", "ANY", "ARE", "BAD", "BIG", "BUT", "CAN", "DAY", "DID", "END", "FAR",
            "FOR", "GET", "GOD", "GOT", "HAD", "HAS", "HER", "HIM", "HIS", "HOT", "HOW", "ITS",
            "LET", "MAN", "MAY", "NEW", "NOT", "NOW", "OFF", "OLD", "ONE", "OUR", "OUT", "OWN",
            "PUT", "RAN", "RED", "RUN", "SAW", "SAY", "SEA", "SEE", "SET", "SHE", "SIT", "SIX",
            "SUN", "TEN", "THE", "TOO", "TOP", "TRY", "TWO", "USE", "WAR", "WAS", "WAY", "WHO",
            "WHY", "WIN", "WON", "YES", "YET", "YOU", "ACT", "BOOK", "CHAPTER", "PART", "SCENE",
            "STOP", "HELP", "WAIT", "LOOK", "HERE", "THERE", "WHAT", "WHEN", "WHERE", "LOVE",
            "LIVE", "GOOD", "BEST", "FREE", "REAL", "TRUE", "NEWS", "TIME", "LIFE", "WORK", "HOME",
            "BACK", "DOWN", "OVER", "JUST", "ONLY", "VERY", "MUCH", "MORE", "MOST", "SOME", "SUCH",
            "THAN", "THAT", "THEM", "THEN", "THEY", "THIS", "WANT", "WELL", "WERE", "WILL", "WITH",
            "YOUR", "FROM", "HAVE", "BEEN", "INTO", "LIKE", "MAKE", "MADE", "SAID", "SAYS", "TOLD",
            "CALL", "CAME", "COME", "DONE", "EACH", "EVEN", "EVER", "FIND", "FIVE", "FOUR", "GAVE",
            "GIVE", "GOES", "GONE", "HALF", "HAND", "HARD", "HEAD", "HEAR", "HIGH", "HOLD", "KEEP",
            "KIND", "KNEW", "KNOW", "LAST", "LEFT", "LESS", "LONG", "MEAN", "MIND", "MOVE", "MUST",
            "NAME", "NEAR", "NEED", "NEXT", "NINE", "NONE", "ONCE", "OPEN", "PLAY", "READ", "REST",
            "ROOM", "SAME", "SEEM", "SEEN", "SEND", "SENT", "SHOW", "SIDE", "SOON", "SURE", "TAKE",
            "TALK", "TELL", "TOOK", "TURN", "UPON", "USED", "YEAR", "ZERO", "OKAY", "YEAH",
            "HELLO", "PLEASE", "THANKS", "SORRY", "NEVER",
        ]
        .into_iter()
        .collect();

        let alnum_map: HashMap<&'static str, &'static str> = [
            ("Q1", "Q one"),
            ("Q2", "Q two"),
            ("Q3", "Q three"),
            ("Q4", "Q four"),
            ("F1", "F one"),
            ("MP3", "M P three"),
            ("MP4", "M P four"),
            ("CO2", "C O two"),
            ("H2O", "H two O"),
            ("B2B", "B two B"),
            ("B2C", "B two C"),
            ("3D", "three D"),
            ("2D", "two D"),
            ("4K", "four K"),
            ("8K", "eight K"),
            ("5G", "five G"),
            ("4G", "four G"),
            ("3G", "three G"),
            ("FP16", "F P sixteen"),
            ("FP32", "F P thirty-two"),
            ("BF16", "B F sixteen"),
            ("INT8", "int eight"),
        ]
        .into_iter()
        .collect();

        let compound_units: HashMap<&'static str, &'static str> = [
            ("km/h", "kilometers per hour"),
            ("kph", "kilometers per hour"),
            ("mph", "miles per hour"),
            ("mi/h", "miles per hour"),
            ("m/s", "meters per second"),
            ("m/s²", "meters per second squared"),
            ("ft/s", "feet per second"),
            ("g/cm3", "grams per cubic centimeter"),
            ("kg/m3", "kilograms per cubic meter"),
        ]
        .into_iter()
        .collect();

        let units_sp: HashMap<&'static str, (&'static str, &'static str)> = [
            ("°C", ("degree Celsius", "degrees Celsius")),
            ("℃", ("degree Celsius", "degrees Celsius")),
            ("°F", ("degree Fahrenheit", "degrees Fahrenheit")),
            ("℉", ("degree Fahrenheit", "degrees Fahrenheit")),
            ("°", ("degree", "degrees")),
            ("km/h", ("kilometer per hour", "kilometers per hour")),
            ("kph", ("kilometer per hour", "kilometers per hour")),
            ("mph", ("mile per hour", "miles per hour")),
            ("m/s²", ("meter per second squared", "meters per second squared")),
            ("m/s", ("meter per second", "meters per second")),
            ("m²", ("square meter", "square meters")),
            ("m³", ("cubic meter", "cubic meters")),
            ("km²", ("square kilometer", "square kilometers")),
            ("kWh", ("kilowatt hour", "kilowatt hours")),
            ("Wh", ("watt hour", "watt hours")),
            ("km", ("kilometer", "kilometers")),
            ("cm", ("centimeter", "centimeters")),
            ("mm", ("millimeter", "millimeters")),
            ("kg", ("kilogram", "kilograms")),
            ("mg", ("milligram", "milligrams")),
            ("ml", ("milliliter", "milliliters")),
            ("ms", ("millisecond", "milliseconds")),
            ("Hz", ("hertz", "hertz")),
            ("kHz", ("kilohertz", "kilohertz")),
            ("MHz", ("megahertz", "megahertz")),
            ("GHz", ("gigahertz", "gigahertz")),
            ("KB", ("kilobyte", "kilobytes")),
            ("MB", ("megabyte", "megabytes")),
            ("GB", ("gigabyte", "gigabytes")),
            ("TB", ("terabyte", "terabytes")),
            ("Mbps", ("megabit per second", "megabits per second")),
            ("Gbps", ("gigabit per second", "gigabits per second")),
            ("kW", ("kilowatt", "kilowatts")),
            ("MW", ("megawatt", "megawatts")),
            ("GW", ("gigawatt", "gigawatts")),
            ("dB", ("decibel", "decibels")),
            ("oz", ("ounce", "ounces")),
            ("lb", ("pound", "pounds")),
            ("lbs", ("pound", "pounds")),
            ("ft", ("foot", "feet")),
            ("yd", ("yard", "yards")),
            ("m", ("meter", "meters")),
        ]
        .into_iter()
        .collect();

        let re_title_abbrevs = vec![
            (Regex::new(r"\bDr\.").unwrap(), "Doctor", TitleCond::FollowedByUpper),
            (Regex::new(r"\bMr\.").unwrap(), "Mister", TitleCond::FollowedByUpper),
            (Regex::new(r"\bMrs\.").unwrap(), "Missus", TitleCond::FollowedByUpper),
            (Regex::new(r"\bMs\.").unwrap(), "Miz", TitleCond::FollowedByUpper),
            (Regex::new(r"\bProf\.").unwrap(), "Professor", TitleCond::FollowedByUpper),
            (Regex::new(r"\bRev\.").unwrap(), "Reverend", TitleCond::FollowedByUpper),
            (Regex::new(r"\bGen\.").unwrap(), "General", TitleCond::FollowedByUpper),
            (Regex::new(r"\bCol\.").unwrap(), "Colonel", TitleCond::FollowedByUpper),
            (Regex::new(r"\bCapt\.").unwrap(), "Captain", TitleCond::FollowedByUpper),
            (Regex::new(r"\bLt\.").unwrap(), "Lieutenant", TitleCond::FollowedByUpper),
            (Regex::new(r"\bSgt\.").unwrap(), "Sergeant", TitleCond::FollowedByUpper),
            (Regex::new(r"\bSen\.").unwrap(), "Senator", TitleCond::FollowedByUpper),
            (Regex::new(r"\bRep\.").unwrap(), "Representative", TitleCond::FollowedByUpper),
            (Regex::new(r"\bGov\.").unwrap(), "Governor", TitleCond::FollowedByUpper),
            (Regex::new(r"\bPres\.").unwrap(), "President", TitleCond::FollowedByUpper),
            (Regex::new(r"\bSt\.").unwrap(), "Saint", TitleCond::FollowedByUpper),
            (Regex::new(r"\s+St\.").unwrap(), " Street", TitleCond::StreetSuffix),
            (Regex::new(r"\s+Ave\.").unwrap(), " Avenue", TitleCond::StreetSuffix),
            (Regex::new(r"\s+Blvd\.").unwrap(), " Boulevard", TitleCond::StreetSuffix),
            (Regex::new(r"\s+Rd\.").unwrap(), " Road", TitleCond::StreetSuffix),
            (Regex::new(r"\bJr\.").unwrap(), "Junior", TitleCond::Always),
            (Regex::new(r"\bSr\.").unwrap(), "Senior", TitleCond::Always),
            (Regex::new(r"(?i)\bvs\.").unwrap(), "versus", TitleCond::Always),
            (Regex::new(r"(?i)\betc\.").unwrap(), "et cetera", TitleCond::Always),
            (Regex::new(r"(?i)\be\.g\.").unwrap(), "for example", TitleCond::Always),
            (Regex::new(r"(?i)\bi\.e\.").unwrap(), "that is", TitleCond::Always),
            (Regex::new(r"(?i)\bapprox\.").unwrap(), "approximately", TitleCond::Always),
            (Regex::new(r"\bNo\.").unwrap(), "Number", TitleCond::FollowedByDigit),
            (Regex::new(r"\bno\.").unwrap(), "number", TitleCond::FollowedByDigit),
            (Regex::new(r"\bVol\.").unwrap(), "Volume", TitleCond::FollowedByDigit),
            (Regex::new(r"\bFig\.").unwrap(), "Figure", TitleCond::FollowedByDigit),
            (Regex::new(r"\bPh\.D\.").unwrap(), "P H D", TitleCond::NotFollowedByAlnum),
            (Regex::new(r"\bInc\.").unwrap(), "Incorporated", TitleCond::Always),
            (Regex::new(r"\bCorp\.").unwrap(), "Corporation", TitleCond::Always),
            (Regex::new(r"\bLtd\.").unwrap(), "Limited", TitleCond::Always),
        ];

        EnTables {
            initialisms,
            pronounceable,
            short_caps,
            alnum_map,
            compound_units,
            units_sp,
            re_phone: Regex::new(r"\b(\d{3})-(\d{3})-(\d{4})\b").unwrap(),
            re_duration_hm: Regex::new(r"\b(\d{1,2})\s*h\s*([0-5]\d)(?:\s*m(?:in)?)?\b").unwrap(),
            re_time_range: Regex::new(
                r"\b([01]?\d|2[0-3]):([0-5]\d)\s*[-–—]\s*([01]?\d|2[0-3]):([0-5]\d)\b"
            )
            .unwrap(),
            re_time: Regex::new(
                r"(?i)\b([01]?\d|2[0-3]):([0-5]\d)(?:\s*(a\.?m\.?|p\.?m\.?))?"
            )
            .unwrap(),
            re_hour_ampm: Regex::new(r"(?i)\b([1-9]|1[0-2])\s*(a\.?m\.?|p\.?m\.?)").unwrap(),
            re_currency_range: Regex::new(
                r"([$€£¥])\s*(\d{1,3}(?:,\d{3})+|\d+(?:\.\d+)?)\s*[-–—]\s*(\d{1,3}(?:,\d{3})+|\d+(?:\.\d+)?)\b"
            )
            .unwrap(),
            re_currency: Regex::new(
                r"(?i)([+-])?(?:(US|CA|AU|HK|NZ))?([$€£¥])\s*(\d{1,3}(?:,\d{3})+|\d+)(?:\.(\d+))?(?:\s*(million|billion|trillion|thousand|bn|tn|m|k|b))?\b"
            )
            .unwrap(),
            re_percent: Regex::new(r"([+-]?\d{1,3}(?:,\d{3})+|[+-]?\d+)(?:\.(\d+))?\s*%").unwrap(),
            re_day_range: Regex::new(
                r"\b(Mon|Tues?|Wed|Thurs?|Thu|Fri|Sat|Sun)\.?\s*[-–—]\s*(Mon|Tues?|Wed|Thurs?|Thu|Fri|Sat|Sun)(\.?)"
            )
            .unwrap(),
            re_month_range: Regex::new(
                r"\b(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sept?|Oct|Nov|Dec)\.?\s*[-–—]\s*(Jan|Feb|Mar|Apr|May|Jun|Jul|Aug|Sept?|Oct|Nov|Dec)(\.?)"
            )
            .unwrap(),
            re_month_abbrev: Regex::new(r"\b(Jan|Feb|Mar|Apr|Jun|Jul|Aug|Sept?|Oct|Nov|Dec)(\.?)")
                .unwrap(),
            re_day_abbrev: Regex::new(r"\b(Mon|Tues?|Wed|Thurs?|Thu|Fri|Sat|Sun)(\.?)").unwrap(),
            re_month_day_ord: Regex::new(
                r"\b(January|February|March|April|May|June|July|August|September|October|November|December)\s+([1-9]|[12]\d|3[01])\b"
            )
            .unwrap(),
            re_ordinal: Regex::new(r"(?i)\b(\d+)(st|nd|rd|th)\b").unwrap(),
            re_decade: Regex::new(r"\b(1[5-9]\d0|20[0-2]0)s\b").unwrap(),
            re_num_unit: Regex::new(
                r"([+-]?\d{1,3}(?:,\d{3})+|[+-]?\d+(?:\.\d+)?)(?:\s*(km/h|m/s²|m/s|mph|kph|°C|℃|°F|℉|°|m²|m³|km²|kWh|Wh|kHz|MHz|GHz|Hz|KB|MB|GB|TB|Mbps|Gbps|kW|MW|GW|dB|km|cm|mm|kg|mg|ml|ms|oz|lbs|lb|ft|yd)|\s+(m))"
            )
            .unwrap(),
            re_unit_compound: Regex::new(
                r"(?i)\b(km/h|kph|mph|m/s²|m/s|ft/s|mi/h|g/cm3|kg/m3)\b"
            )
            .unwrap(),
            re_alnum: Regex::new(
                r"\b(Q[1-4]|F1|MP3|MP4|CO2|H2O|B2B|B2C|3D|4K|5G|4G|3G|2D|8K|FP16|FP32|BF16|INT8)\b"
            )
            .unwrap(),
            re_unit_code_ctx: Regex::new(
                r"\b((?i:Suites?|Ste\.?|Apt\.?|Apartments?|Rooms?|Rm\.?|Units?|Gates?|Buildings?|Bldg\.?|Floors?|Fl\.?|Terminals?|Concourses?|Sections?|Sec\.?|Lots?|Box(?:es)?|Numbers?|Flights?|Rows?|Seats?|Aisles?|Bays?|Docks?|Piers?|Tracks?|Platforms?|Cabins?|Wards?|Halls?|Wings?|Blocks?|Towers?|Levels?|Lockers?|Desks?|Exits?|Routes?|Spaces?|Stalls?|Zones?|Doors?))\s+(?:(\d{1,4})([A-Z])|([A-Z])(\d{1,4}))"
            )
            .unwrap(),
            re_fraction: Regex::new(r"\b([1-9])/(2|3|4|5|6|8|10)\b").unwrap(),
            re_24_7: Regex::new(r"\b24/7\b").unwrap(),
            re_number: Regex::new(r"([+-]?\d{1,3}(?:,\d{3})+|[+-]?\d+)(?:\.(\d+))?").unwrap(),
            re_dotted_init: Regex::new(r"\b(?:[A-Z]\.){2,5}").unwrap(),
            re_allcaps: Regex::new(r"\b([A-Z]{2,6})\b").unwrap(),
            re_alpha2: Regex::new(r"[A-Za-z]{2,}").unwrap(),
            re_title_abbrevs,
        }
    })
}

fn expand_en_month(abbr: &str) -> &'static str {
    match abbr {
        "Jan" => "January",
        "Feb" => "February",
        "Mar" => "March",
        "Apr" => "April",
        "May" => "May",
        "Jun" => "June",
        "Jul" => "July",
        "Aug" => "August",
        "Sep" | "Sept" => "September",
        "Oct" => "October",
        "Nov" => "November",
        "Dec" => "December",
        _ => "",
    }
}

fn expand_en_day(abbr: &str) -> &'static str {
    match abbr {
        "Mon" => "Monday",
        "Tue" | "Tues" => "Tuesday",
        "Wed" => "Wednesday",
        "Thu" | "Thur" | "Thurs" => "Thursday",
        "Fri" => "Friday",
        "Sat" => "Saturday",
        "Sun" => "Sunday",
        _ => "",
    }
}

fn en_full_month_prefix(s: &str) -> bool {
    EN_MONTHS[1..].iter().any(|m| {
        s.strip_prefix(m).is_some_and(|rest| {
            !rest
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
        })
    })
}

fn followed_by_day_or_year(rest: &str) -> bool {
    let trimmed = rest.trim_start();
    if rest.len() == trimmed.len() {
        return false;
    }
    let digits_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_len == 0 {
        return false;
    }
    let num_str = &trimmed[..digits_len];
    let after = &trimmed[digits_len..];
    if after.starts_with('.') && after.as_bytes().get(1).is_some_and(|b| b.is_ascii_digit()) {
        return false;
    }
    if after.starts_with(['%', ':', '/']) {
        return false;
    }
    if digits_len <= 2 {
        let valid_ord = after.is_empty()
            || !after.as_bytes()[0].is_ascii_alphanumeric()
            || ["st", "nd", "rd", "th"].iter().any(|suf| {
                after.len() >= 2
                    && after[..2].eq_ignore_ascii_case(suf)
                    && !after
                        .as_bytes()
                        .get(2)
                        .is_some_and(|b| b.is_ascii_alphanumeric())
            });
        return valid_ord && num_str.parse::<u32>().is_ok_and(|d| (1..=31).contains(&d));
    }
    if digits_len == 4 {
        let boundary = after.is_empty() || !after.as_bytes()[0].is_ascii_alphanumeric();
        return boundary
            && num_str
                .parse::<u32>()
                .is_ok_and(|y| (1500..=2099).contains(&y));
    }
    false
}

fn preceded_by_day_num(prefix: &str) -> bool {
    let mut s = prefix.trim_end();
    if s.len() == prefix.len() {
        return false;
    }
    if let Some(before_of) = s.strip_suffix("of").or_else(|| s.strip_suffix("OF")) {
        if before_of
            .chars()
            .next_back()
            .is_some_and(|c| c.is_whitespace())
        {
            s = before_of.trim_end();
        }
    }
    for suf in ["st", "nd", "rd", "th", "ST", "ND", "RD", "TH"] {
        if let Some(stem) = s.strip_suffix(suf) {
            if stem.as_bytes().last().is_some_and(|b| b.is_ascii_digit()) {
                s = stem;
                break;
            }
        }
    }
    let bytes = s.as_bytes();
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    let digits = &s[i..];
    if digits.is_empty() || digits.len() > 2 {
        return false;
    }
    if i > 0
        && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'/' || bytes[i - 1] == b'.')
    {
        return false;
    }
    digits.parse::<u32>().is_ok_and(|d| (1..=31).contains(&d))
}

fn preceded_by_word_in(prefix: &str, words: &[&str]) -> bool {
    let trimmed = prefix.trim_end();
    if trimmed.len() == prefix.len() {
        return false;
    }
    let bytes = trimmed.as_bytes();
    let mut i = bytes.len();
    while i > 0 && bytes[i - 1].is_ascii_alphabetic() {
        i -= 1;
    }
    if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
        return false;
    }
    let w = &trimmed[i..];
    words.iter().any(|cand| w.eq_ignore_ascii_case(cand))
}

fn keep_sentence_period(has_dot: bool, rest: &str) -> bool {
    if !has_dot {
        return false;
    }
    let trimmed = rest.trim_start();
    if trimmed.is_empty() {
        return true;
    }
    if rest.len() > trimmed.len() {
        if let Some(ch) = trimmed.chars().next() {
            if ch.is_ascii_uppercase() && !en_full_month_prefix(trimmed) {
                return true;
            }
        }
    }
    false
}

fn followed_by_at_time(rest: &str) -> bool {
    let trimmed = rest.trim_start();
    if trimmed.len() == rest.len() {
        return false;
    }
    let Some(after_at) = trimmed
        .strip_prefix("at")
        .or_else(|| trimmed.strip_prefix("At"))
    else {
        return false;
    };
    let after_sp = after_at.trim_start();
    if after_sp.len() == after_at.len() {
        return false;
    }
    if after_sp
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_digit())
    {
        return true;
    }
    const TIME_WORDS: &[&str] = &[
        "noon", "midnight", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
        "ten", "eleven", "twelve",
    ];
    let w_len = after_sp
        .bytes()
        .take_while(|b| b.is_ascii_alphabetic())
        .count();
    let w = &after_sp[..w_len];
    TIME_WORDS.iter().any(|tw| w.eq_ignore_ascii_case(tw))
}

fn expand_en_calendar_abbrevs(input: &str, t: &EnTables) -> String {
    let s = replace_bounded(
        &t.re_day_range,
        input,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_ascii_alnum_or_slash)
                && !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric())
        },
        |c| {
            let has_dot = !c[3].is_empty();
            let rest = &input[c.get(0).unwrap().end()..];
            let dot = if keep_sentence_period(has_dot, rest) {
                "."
            } else {
                ""
            };
            format!(
                "{} through {}{dot}",
                expand_en_day(&c[1]),
                expand_en_day(&c[2])
            )
        },
    );
    let s = replace_bounded(
        &t.re_month_range,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_ascii_alnum_or_slash)
                && !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric())
        },
        |c| {
            let has_dot = !c[3].is_empty();
            let rest = &s[c.get(0).unwrap().end()..];
            let dot = if keep_sentence_period(has_dot, rest) {
                "."
            } else {
                ""
            };
            format!(
                "{} through {}{dot}",
                expand_en_month(&c[1]),
                expand_en_month(&c[2])
            )
        },
    );

    const MONTH_PREPS: &[&str] = &[
        "in", "by", "on", "of", "from", "since", "until", "before", "after", "during", "through",
        "for",
    ];
    let s = replace_bounded(
        &t.re_month_abbrev,
        &s,
        |src, start, end| {
            if prev_char(src, start).is_some_and(is_ascii_alnum_or_slash)
                || next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric())
            {
                return false;
            }
            let matched = &src[start..end];
            let has_dot = matched.ends_with('.');
            let abbr = matched.trim_end_matches('.');
            let prefix = &src[..start];
            let rest = &src[end..];
            if followed_by_day_or_year(rest) || preceded_by_day_num(prefix) {
                return true;
            }
            if has_dot {
                if matches!(abbr, "Jan" | "Jun" | "Mar") {
                    return preceded_by_word_in(prefix, MONTH_PREPS);
                }
                return true;
            }
            false
        },
        |c| {
            let full = expand_en_month(&c[1]);
            let has_dot = !c[2].is_empty();
            let rest = &s[c.get(0).unwrap().end()..];
            if keep_sentence_period(has_dot, rest) {
                format!("{full}.")
            } else {
                full.to_string()
            }
        },
    );

    const DAY_PREPS: &[&str] = &[
        "on", "every", "next", "last", "this", "by", "until", "before", "after",
    ];
    let s = replace_bounded(
        &t.re_day_abbrev,
        &s,
        |src, start, end| {
            if prev_char(src, start).is_some_and(is_ascii_alnum_or_slash)
                || next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric())
            {
                return false;
            }
            let matched = &src[start..end];
            let has_dot = matched.ends_with('.');
            let abbr = matched.trim_end_matches('.');
            let prefix = &src[..start];
            let rest = &src[end..];
            let after_comma = rest.strip_prefix(',').unwrap_or(rest);
            let after_sep = after_comma.trim_start();
            let has_sep = after_sep.len() < after_comma.len();
            if has_sep && en_full_month_prefix(after_sep) {
                return true;
            }
            if rest.starts_with(',') && followed_by_day_or_year(after_comma) {
                return true;
            }
            if followed_by_at_time(rest) {
                return true;
            }
            if has_dot
                && matches!(
                    abbr,
                    "Mon" | "Tue" | "Tues" | "Thu" | "Thur" | "Thurs" | "Fri"
                )
            {
                return true;
            }
            preceded_by_word_in(prefix, DAY_PREPS)
        },
        |c| {
            let full = expand_en_day(&c[1]);
            let has_dot = !c[2].is_empty();
            let rest = &s[c.get(0).unwrap().end()..];
            if keep_sentence_period(has_dot, rest) {
                format!("{full}.")
            } else {
                full.to_string()
            }
        },
    );

    replace_bounded(
        &t.re_month_day_ord,
        &s,
        |src, _, end| {
            let rest = &src[end..];
            if rest
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '%' | ':' | '/' | '°'))
            {
                return false;
            }
            if rest.starts_with('.') && rest.as_bytes().get(1).is_some_and(|b| b.is_ascii_digit()) {
                return false;
            }
            true
        },
        |c| {
            let day: i128 = c[2].parse().unwrap_or(1);
            format!("{} {}", &c[1], en_ordinal_to_words(day))
        },
    )
}

pub fn normalize_en<F>(text: &str, is_known_word: F, variety: Option<&str>) -> String
where
    F: Fn(&str) -> bool,
{
    let t = en_tables();
    let cfg = en_hard_cfg();
    let neg_word = if matches!(variety, Some("en-GB") | Some("en-AU")) {
        "minus"
    } else {
        "negative"
    };

    // 0. Unicode minus, URLs/emails/filenames/versions, numeric dates
    let s = normalize_unicode_minus(text);
    let s = normalize_web_files_versions(&s, cfg);
    let s = normalize_numeric_dates(&s, cfg, true);

    // 1. Phone numbers (US 3-3-4 first for exact backward compatibility, then intl/UK/EU/codes/IDs)
    let s = t
        .re_phone
        .replace_all(&s, |c: &Captures| {
            format!(
                "{}, {}, {}",
                en_digits_to_words(&c[1]),
                en_digits_to_words(&c[2]),
                en_digits_to_words(&c[3])
            )
        })
        .into_owned();
    let s = normalize_codes_and_phones(&s, cfg);
    let s = normalize_zero_padded_hyphen_codes(&s, cfg);

    // 2. Durations (2h 15), Time ranges (14:00-16:00), Times (HH:MM [am/pm] and H AM/PM)
    let s = t
        .re_duration_hm
        .replace_all(&s, |c: &Captures| {
            let h: i128 = c[1].parse().unwrap_or(0);
            let m: i128 = c[2].parse().unwrap_or(0);
            let h_unit = if h == 1 { "hour" } else { "hours" };
            let m_w = if m == 0 {
                String::new()
            } else {
                format!(" {}", en_int_to_words(m, "negative"))
            };
            format!("{} {h_unit}{m_w}", en_int_to_words(h, "negative"))
        })
        .into_owned();
    let s = t
        .re_time_range
        .replace_all(&s, |c: &Captures| {
            format!("{}:{} to {}:{}", &c[1], &c[2], &c[3], &c[4])
        })
        .into_owned();
    let s = replace_bounded(
        &t.re_time,
        &s,
        |src, _, end| !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric()),
        |c| {
            let hh: i128 = c[1].parse().unwrap_or(0);
            let mm: i128 = c[2].parse().unwrap_or(0);
            let ampm = c.get(3).map(|m| m.as_str());
            let hw = en_int_to_words(hh, "negative");
            let mut out = if mm == 0 {
                if ampm.is_none() {
                    format!("{hw} o'clock")
                } else {
                    hw
                }
            } else if mm < 10 {
                format!("{hw} oh {}", EN_ONES[mm as usize])
            } else {
                format!("{hw} {}", en_int_to_words(mm, "negative"))
            };
            if let Some(ap) = ampm {
                let suf = if ap.to_ascii_lowercase().starts_with('a') {
                    "A M"
                } else {
                    "P M"
                };
                out.push(' ');
                out.push_str(suf);
            }
            out
        },
    );
    let s = replace_bounded(
        &t.re_hour_ampm,
        &s,
        |src, _, end| !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric()),
        |c| {
            let hh: i128 = c[1].parse().unwrap_or(0);
            let suf = if c[2].to_ascii_lowercase().starts_with('a') {
                "A M"
            } else {
                "P M"
            };
            format!("{} {suf}", en_int_to_words(hh, "negative"))
        },
    );

    // 2.5. Currency ranges ($40-60), numeric ranges (3-5, 80-100 km/h, 9-5), and basic math
    let s = t
        .re_currency_range
        .replace_all(&s, |c: &Captures| {
            let plur = match &c[1] {
                "$" => "dollars",
                "€" => "euros",
                "£" => "pounds",
                _ => "yen",
            };
            format!(
                "{} to {} {plur}",
                en_decimal_to_words(&c[2], neg_word),
                en_decimal_to_words(&c[3], neg_word)
            )
        })
        .into_owned();
    let s = normalize_numeric_ranges(&s, "to", false, en_decimal_default);
    const EN_MATH: MathFracWords = MathFracWords {
        and_half: "and a half",
        half: "one half",
        quarter: "one quarter",
        three_quarters: "three quarters",
        third: "one third",
        two_thirds: "two thirds",
        plus: "plus",
        minus: "minus",
        times: "times",
        by: "by",
        equals: "equals",
        plus_minus: "plus or minus",
        gte: "greater than or equal to",
        lte: "less than or equal to",
    };
    let s = normalize_fractions_and_math(&s, &EN_MATH, false);

    // 3. Currencies
    let s = replace_bounded(
        &t.re_currency,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_ascii_alnum_or_slash),
        |c| {
            let sign = c.get(1).map(|m| m.as_str());
            let cur_pref = c.get(2).map(|m| m.as_str());
            let sym = &c[3];
            let int_part = &c[4];
            let frac_part = c.get(5).map(|m| m.as_str());
            let scale_raw = c.get(6).map(|m| m.as_str());
            let prefix = match sign {
                Some("-") => format!("{neg_word} "),
                Some("+") => "plus ".to_string(),
                _ => String::new(),
            };
            let cur_adj = match cur_pref.map(|p| p.to_ascii_uppercase()).as_deref() {
                Some("US") => "U S ",
                Some("CA") => "Canadian ",
                Some("AU") => "Australian ",
                Some("HK") => "Hong Kong ",
                Some("NZ") => "New Zealand ",
                _ => "",
            };
            let (sing, plur, sub_s, sub_p) = match sym {
                "$" => ("dollar", "dollars", "cent", "cents"),
                "€" => ("euro", "euros", "cent", "cents"),
                "£" => ("pound", "pounds", "penny", "pence"),
                _ => ("yen", "yen", "", ""),
            };
            let n_int: i128 = int_part.replace(',', "").parse().unwrap_or(0);
            if let Some(sc_raw) = scale_raw {
                let sc_lower = sc_raw.to_ascii_lowercase();
                let sc = match sc_lower.as_str() {
                    "k" | "thousand" => "thousand",
                    "m" | "million" => "million",
                    "b" | "bn" | "billion" => "billion",
                    "tn" | "trillion" => "trillion",
                    other => other,
                };
                let num_str = match frac_part {
                    Some(fp) => format!("{int_part}.{fp}"),
                    None => int_part.to_string(),
                };
                return format!(
                    "{prefix}{} {sc} {cur_adj}{plur}",
                    en_decimal_to_words(&num_str, neg_word),
                );
            }
            if let Some(fp) = frac_part {
                if !sub_p.is_empty() && fp.len() == 2 {
                    let cents: i128 = fp.parse().unwrap_or(0);
                    let unit = if n_int == 1 { sing } else { plur };
                    if cents == 0 {
                        return format!(
                            "{prefix}{} {cur_adj}{unit}",
                            en_int_to_words(n_int, neg_word)
                        );
                    }
                    let c_unit = if cents == 1 { sub_s } else { sub_p };
                    if n_int == 0 {
                        return format!("{prefix}{} {c_unit}", en_int_to_words(cents, neg_word));
                    }
                    return format!(
                        "{prefix}{} {cur_adj}{unit} and {} {c_unit}",
                        en_int_to_words(n_int, neg_word),
                        en_int_to_words(cents, neg_word)
                    );
                }
                return format!(
                    "{prefix}{} {cur_adj}{plur}",
                    en_decimal_to_words(&format!("{int_part}.{fp}"), neg_word)
                );
            }
            let unit = if n_int == 1 { sing } else { plur };
            format!(
                "{prefix}{} {cur_adj}{unit}",
                en_int_to_words(n_int, neg_word)
            )
        },
    );

    // 4. Percentages
    let s = replace_bounded(
        &t.re_percent,
        &s,
        |src, start, _| !prev_char(src, start).is_some_and(is_ascii_alnum_or_slash),
        |c| {
            let num = match c.get(2) {
                Some(fp) => format!("{}.{}", &c[1], fp.as_str()),
                None => c[1].to_string(),
            };
            format!("{} percent", en_decimal_to_words(&num, neg_word))
        },
    );

    // 4.5. Contextual month/day abbreviations and date day ordinals
    let s = expand_en_calendar_abbrevs(&s, t);

    // 5. Ordinals
    let s = t
        .re_ordinal
        .replace_all(&s, |c: &Captures| {
            let n: i128 = c[1].parse().unwrap_or(0);
            en_ordinal_to_words(n)
        })
        .into_owned();

    // 6. Decades
    let s = t
        .re_decade
        .replace_all(&s, |c: &Captures| {
            let yr: i128 = c[1].parse().unwrap_or(0);
            let (hi, lo) = (yr / 100, yr % 100);
            if lo == 0 {
                format!("{} hundreds", en_int_to_words(hi, "negative"))
            } else {
                let tens = EN_TENS[(lo / 10) as usize];
                let pl = if let Some(stem) = tens.strip_suffix('y') {
                    format!("{stem}ies")
                } else {
                    format!("{tens}s")
                };
                format!("{} {pl}", en_int_to_words(hi, "negative"))
            }
        })
        .into_owned();

    // 7. Number + unit
    let s = replace_bounded(
        &t.re_num_unit,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_ascii_alnum_or_slash)
                && !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric())
        },
        |c| {
            let num_s = &c[1];
            let unit = c.get(2).or_else(|| c.get(3)).unwrap().as_str();
            let &(sing, plur) = t.units_sp.get(unit).unwrap();
            let val_f: f64 = num_s.replace(',', "").parse().unwrap_or(0.0);
            let words = en_decimal_to_words(num_s, neg_word);
            let label = if (val_f.abs() - 1.0).abs() < 1e-9 {
                sing
            } else {
                plur
            };
            format!("{words} {label}")
        },
    );

    // 8. Standalone compound units
    let s = t
        .re_unit_compound
        .replace_all(&s, |c: &Captures| {
            t.compound_units
                .get(c[1].to_ascii_lowercase().as_str())
                .copied()
                .unwrap_or(&c[1])
                .to_string()
        })
        .into_owned();

    // 9. Contextual abbreviations
    let mut s = s;
    for (re, repl, cond) in &t.re_title_abbrevs {
        s = replace_bounded(
            re,
            &s,
            |src, start, end| match cond {
                TitleCond::Always => true,
                TitleCond::FollowedByUpper => {
                    let rest = &src[end..];
                    let trimmed = rest.trim_start();
                    rest.len() > trimmed.len()
                        && trimmed
                            .chars()
                            .next()
                            .is_some_and(|c| c.is_ascii_uppercase())
                }
                TitleCond::StreetSuffix => {
                    prev_char(src, start).is_some_and(|c| c.is_ascii_alphanumeric())
                        && match next_char(src, end) {
                            None => true,
                            Some(c) => c.is_whitespace() || matches!(c, ',' | ';' | ':' | ')'),
                        }
                }
                TitleCond::FollowedByDigit => {
                    let rest = src[end..].trim_start();
                    rest.chars().next().is_some_and(|c| c.is_ascii_digit())
                }
                TitleCond::NotFollowedByAlnum => {
                    !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric())
                }
            },
            |_| (*repl).to_string(),
        );
    }

    // 10. Acronyms, dotted initialisms, alphanumeric codes
    let alpha_words: Vec<&str> = t.re_alpha2.find_iter(&s).map(|m| m.as_str()).collect();
    let shouted = alpha_words.len() >= 3
        && (alpha_words
            .iter()
            .filter(|w| w.chars().all(|c| c.is_ascii_uppercase()))
            .count() as f64
            / alpha_words.len() as f64)
            >= 0.6;

    let s = t
        .re_dotted_init
        .replace_all(&s, |c: &Captures| {
            let letters: String = c[0].chars().filter(|&ch| ch != '.').collect();
            spell_out(&letters)
        })
        .into_owned();
    let s = t
        .re_alnum
        .replace_all(&s, |c: &Captures| {
            t.alnum_map.get(&c[1]).copied().unwrap_or(&c[1]).to_string()
        })
        .into_owned();
    let s = replace_bounded(
        &t.re_unit_code_ctx,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_ascii_alnum_or_slash)
                && !next_char(src, end).is_some_and(is_ascii_alnum_or_slash)
        },
        |c| {
            let label = &c[1];
            if let (Some(digits), Some(letter)) = (c.get(2), c.get(3)) {
                format!(
                    "{label} {} {}",
                    en_unit_code_digits_to_words(digits.as_str()),
                    letter.as_str()
                )
            } else {
                let letter = c.get(4).unwrap().as_str();
                let digits = c.get(5).unwrap().as_str();
                format!("{label} {letter} {}", en_unit_code_digits_to_words(digits))
            }
        },
    );
    let s = normalize_short_model_codes(&s, cfg);
    let s = t
        .re_allcaps
        .replace_all(&s, |c: &Captures| {
            let w = &c[1];
            if t.pronounceable.contains(w) {
                return w.to_string();
            }
            if t.initialisms.contains(w) {
                if shouted && matches!(w, "ID" | "US" | "VS") {
                    return w.to_string();
                }
                return spell_out(w);
            }
            if shouted || t.short_caps.contains(w) {
                return w.to_string();
            }
            if is_known_word(w) || is_known_word(&w.to_ascii_lowercase()) {
                return w.to_string();
            }
            if !w
                .chars()
                .any(|ch| matches!(ch, 'A' | 'E' | 'I' | 'O' | 'U' | 'Y'))
            {
                return spell_out(w);
            }
            w.to_string()
        })
        .into_owned();

    // 11. 24/7 and simple fractions (1/2, 3/4, ...)
    let s = t.re_24_7.replace_all(&s, "twenty-four seven").into_owned();
    let s = replace_bounded(
        &t.re_fraction,
        &s,
        |src, start, end| {
            let bad_prev = start >= 2
                && src.as_bytes()[start - 1] == b'/'
                && src.as_bytes()[start - 2].is_ascii_digit();
            let bad_next = next_char(src, end) == Some('/');
            !bad_prev && !bad_next
        },
        |c| {
            let num: i128 = c[1].parse().unwrap_or(1);
            let den: i128 = c[2].parse().unwrap_or(2);
            let (sing, plur) = match den {
                2 => ("half", "halves"),
                3 => ("third", "thirds"),
                4 => ("quarter", "quarters"),
                5 => ("fifth", "fifths"),
                6 => ("sixth", "sixths"),
                8 => ("eighth", "eighths"),
                _ => ("tenth", "tenths"),
            };
            format!(
                "{} {}",
                en_int_to_words(num, "negative"),
                if num == 1 { sing } else { plur }
            )
        },
    );

    // 12. Remaining numbers, decimals, bare years (1500..=2099)
    let s = replace_bounded(
        &t.re_number,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(is_ascii_alnum_or_slash)
                && !next_char(src, end).is_some_and(is_ascii_alnum_or_slash)
        },
        |c| {
            let int_part = &c[1];
            if let Some(fp) = c.get(2) {
                return en_decimal_to_words(&format!("{int_part}.{}", fp.as_str()), neg_word);
            }
            if !int_part.contains(',') && !int_part.starts_with(['-', '+']) && int_part.len() == 4 {
                if let Ok(yr) = int_part.parse::<i128>() {
                    if (1500..=2099).contains(&yr) {
                        return en_year_to_words(yr);
                    }
                }
            }
            let pos = int_part.starts_with('+');
            let clean = int_part.replace(',', "");
            let n: i128 = clean.parse().unwrap_or(0);
            if n.abs() >= 1_000_000_000_000_000 {
                return en_digits_to_words(int_part);
            }
            let words = en_int_to_words(n, neg_word);
            if pos {
                format!("plus {words}")
            } else {
                words
            }
        },
    );

    collapse_ws(&s)
}
