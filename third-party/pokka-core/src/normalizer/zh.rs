//! Mandarin (zh) and Cantonese (yue) text normalizers.

use super::common::{collapse_ws, next_char, prev_char, replace_bounded};
use regex::{Captures, Regex};
use std::sync::OnceLock;

const ZH_DIGITS: [char; 10] = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];

fn cjk_int_to_words(n: i128, is_yue: bool) -> String {
    let neg_ch = if is_yue { "負" } else { "负" };
    let wan_ch = if is_yue { "萬" } else { "万" };
    let yi_ch = if is_yue { "億" } else { "亿" };
    if n == i128::MIN {
        return n.to_string();
    }
    if n < 0 {
        return format!("{neg_ch}{}", cjk_int_to_words(-n, is_yue));
    }
    if n < 10 {
        return ZH_DIGITS[n as usize].to_string();
    }
    if n < 20 {
        return if n == 10 {
            "十".to_string()
        } else {
            format!("十{}", ZH_DIGITS[(n - 10) as usize])
        };
    }
    if n < 100 {
        let (q, r) = (n / 10, n % 10);
        return if r == 0 {
            format!("{}十", ZH_DIGITS[q as usize])
        } else {
            format!("{}十{}", ZH_DIGITS[q as usize], ZH_DIGITS[r as usize])
        };
    }
    if n < 1000 {
        let (q, r) = (n / 100, n % 100);
        if r == 0 {
            return format!("{}百", ZH_DIGITS[q as usize]);
        }
        if r < 10 {
            return format!("{}百零{}", ZH_DIGITS[q as usize], ZH_DIGITS[r as usize]);
        }
        if r < 20 {
            let tail = if r > 10 {
                ZH_DIGITS[(r - 10) as usize].to_string()
            } else {
                String::new()
            };
            return format!("{}百一十{tail}", ZH_DIGITS[q as usize]);
        }
        return format!("{}百{}", ZH_DIGITS[q as usize], cjk_int_to_words(r, is_yue));
    }
    if n < 10_000 {
        let (q, r) = (n / 1000, n % 1000);
        if r == 0 {
            return format!("{}千", ZH_DIGITS[q as usize]);
        }
        if r < 100 {
            return format!(
                "{}千零{}",
                ZH_DIGITS[q as usize],
                cjk_int_to_words(r, is_yue)
            );
        }
        return format!("{}千{}", ZH_DIGITS[q as usize], cjk_int_to_words(r, is_yue));
    }
    if n < 100_000_000 {
        let (q, r) = (n / 10_000, n % 10_000);
        let head = format!("{}{wan_ch}", cjk_int_to_words(q, is_yue));
        if r == 0 {
            return head;
        }
        if r < 1000 {
            return format!("{head}零{}", cjk_int_to_words(r, is_yue));
        }
        return format!("{head}{}", cjk_int_to_words(r, is_yue));
    }
    let (q, r) = (n / 100_000_000, n % 100_000_000);
    let head = format!("{}{yi_ch}", cjk_int_to_words(q, is_yue));
    if r == 0 {
        return head;
    }
    if r < 10_000_000 {
        return format!("{head}零{}", cjk_int_to_words(r, is_yue));
    }
    format!("{head}{}", cjk_int_to_words(r, is_yue))
}

pub fn zh_int_to_words(n: i128) -> String {
    cjk_int_to_words(n, false)
}

fn cjk_decimal(s: &str, is_yue: bool) -> String {
    let clean = s.replace(',', "");
    let neg = clean.starts_with('-');
    let body = clean.trim_start_matches(['+', '-']);
    let neg_ch = if is_yue { "負" } else { "负" };
    let dot_ch = if is_yue { "點" } else { "点" };
    let out = if let Some((ip, fp)) = body.split_once('.') {
        let digs: String = fp
            .bytes()
            .filter(u8::is_ascii_digit)
            .map(|b| ZH_DIGITS[(b - b'0') as usize])
            .collect();
        format!(
            "{}{dot_ch}{digs}",
            cjk_int_to_words(ip.parse().unwrap_or(0), is_yue)
        )
    } else {
        cjk_int_to_words(body.parse().unwrap_or(0), is_yue)
    };
    if neg {
        format!("{neg_ch}{out}")
    } else {
        out
    }
}

fn cjk_num_boundary_ok(src: &str, start: usize, end: usize) -> bool {
    let bad_prev_char =
        prev_char(src, start).is_some_and(|c| c.is_ascii_alphanumeric() || c == '.');
    let bad_prev_latin_sp = {
        let mut chs = src[..start].chars().rev();
        matches!((chs.next(), chs.next()), (Some(sp), Some(lat)) if sp.is_whitespace() && lat.is_ascii_alphabetic())
    };
    let bad_next_char = next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric() || c == '.');
    let bad_next_sp_latin = {
        let mut chs = src[end..].chars();
        matches!((chs.next(), chs.next()), (Some(sp), Some(lat)) if sp.is_whitespace() && lat.is_ascii_alphabetic())
    };
    !bad_prev_char && !bad_prev_latin_sp && !bad_next_char && !bad_next_sp_latin
}

struct CjkRes {
    yr_range: Regex,
    iso_date: Regex,
    yr: Regex,
    time_hms: Regex,
    time_hm: Regex,
    temp: Regex,
    currency: Regex,
    unit: Regex,
    pct_range: Regex,
    pct: Regex,
    frac: Regex,
    num_range: Regex,
    two_clf: Regex,
    num: Regex,
    yue_d: Regex,
}

fn cjk_res() -> &'static CjkRes {
    static RES: OnceLock<CjkRes> = OnceLock::new();
    RES.get_or_init(|| CjkRes {
        yr_range: Regex::new(r"(\d{4})\s*[-–—~]\s*(\d{4})年").unwrap(),
        iso_date: Regex::new(r"(\d{4})[/-](\d{1,2})[/-](\d{1,2})").unwrap(),
        yr: Regex::new(r"(\d{4})年").unwrap(),
        time_hms: Regex::new(r"(\d{1,2}):(\d{2}):(\d{2})").unwrap(),
        time_hm: Regex::new(r"(\d{1,2}):(\d{2})").unwrap(),
        temp: Regex::new(r"(-?\d+(?:\.\d+)?)\s*(°C|℃|°F|℉)").unwrap(),
        currency: Regex::new(
            r"(HK\$|US\$|¥|￥|\$)(\d{1,3}(?:,\d{3})*(?:\.\d+)?|\d+(?:\.\d+)?)",
        )
        .unwrap(),
        unit: Regex::new(r"(-?\d+(?:\.\d+)?)\s*(km/h|km|kg|mg|ml|cm|mm)").unwrap(),
        pct_range: Regex::new(r"(-?\d+(?:\.\d+)?)\s*%\s*[-–—~]\s*(-?\d+(?:\.\d+)?)\s*%").unwrap(),
        pct: Regex::new(r"(-?\d+(?:\.\d+)?)\s*%").unwrap(),
        frac: Regex::new(r"(\d+)/(\d+)").unwrap(),
        num_range: Regex::new(r"(\d+(?:\.\d+)?)\s*[-–—~]\s*(\d+(?:\.\d+)?)").unwrap(),
        two_clf: Regex::new(r"2(个|個|位|名|家|间|間|件|本|张|張|条|條|只|隻|辆|輛|台|臺|部|架|座|栋|棟|棵|朵|杯|瓶|碗|盘|盤|盒|包|袋|箱|块|塊|片|段|次|遍|回|趟|场|場|顿|頓|天|周|週|岁|歲|年|倍|种|種|类|類|项|項|点|點|小时|小時|分钟|分鐘|公里|米|厘米|公斤|斤|克|元|蚊|美元|港元|万|萬|亿|億|千|百)").unwrap(),
        num: Regex::new(r"(-?(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d+)?)").unwrap(),
        yue_d: Regex::new(
            r"([多快好少大細早遲平貴靚近遠高矮長短新舊有呢嗰果邊乜仲慢靜輕重甜淡醒叻])[dD]",
        )
        .unwrap(),
    })
}

fn normalize_cjk_chinese(text: &str, is_yue: bool) -> String {
    let re = cjk_res();
    let dot_ch = if is_yue { "點" } else { "点" };
    let two_ch = if is_yue { "兩" } else { "两" };
    let neg_ch = if is_yue { "負" } else { "负" };
    let digits_str = |s: &str| -> String {
        s.bytes()
            .filter(u8::is_ascii_digit)
            .map(|b| ZH_DIGITS[(b - b'0') as usize])
            .collect()
    };

    // 1. Year ranges & ISO dates & 4-digit years
    let s = re
        .yr_range
        .replace_all(text, |c: &Captures| {
            format!("{}到{}年", digits_str(&c[1]), digits_str(&c[2]))
        })
        .into_owned();
    let s = replace_bounded(
        &re.iso_date,
        &s,
        |src, start, end| {
            !prev_char(src, start)
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '/' || c == '-')
                && !next_char(src, end)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '/' || c == '-')
        },
        |c| {
            let mo: u32 = c[2].parse().unwrap_or(0);
            let dy: u32 = c[3].parse().unwrap_or(0);
            if (1..=12).contains(&mo) && (1..=31).contains(&dy) {
                format!(
                    "{}年{}月{}日",
                    digits_str(&c[1]),
                    cjk_int_to_words(mo as i128, is_yue),
                    cjk_int_to_words(dy as i128, is_yue)
                )
            } else {
                c[0].to_string()
            }
        },
    );
    let s = re
        .yr
        .replace_all(&s, |c: &Captures| format!("{}年", digits_str(&c[1])))
        .into_owned();

    // 2. Clock times (HH:MM:SS and HH:MM)
    let s = replace_bounded(
        &re.time_hms,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_ascii_alphanumeric() || c == ':')
                && !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric() || c == ':')
        },
        |c| {
            let hh: i128 = c[1].parse().unwrap_or(99);
            let mm: i128 = c[2].parse().unwrap_or(99);
            let ss: i128 = c[3].parse().unwrap_or(99);
            if (0..=23).contains(&hh) && (0..=59).contains(&mm) && (0..=59).contains(&ss) {
                let mm_s = if mm > 0 && mm < 10 {
                    format!("零{}", cjk_int_to_words(mm, is_yue))
                } else {
                    cjk_int_to_words(mm, is_yue)
                };
                let ss_s = if ss > 0 && ss < 10 {
                    format!("零{}", cjk_int_to_words(ss, is_yue))
                } else {
                    cjk_int_to_words(ss, is_yue)
                };
                format!("{}{dot_ch}{mm_s}分{ss_s}秒", cjk_int_to_words(hh, is_yue))
            } else {
                c[0].to_string()
            }
        },
    );
    let s = replace_bounded(
        &re.time_hm,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_ascii_alphanumeric() || c == ':')
                && !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric() || c == ':')
        },
        |c| {
            let hh: i128 = c[1].parse().unwrap_or(99);
            let mm: i128 = c[2].parse().unwrap_or(99);
            if (0..=23).contains(&hh) && (0..=59).contains(&mm) {
                let h_w = if hh == 2 {
                    two_ch.to_string()
                } else {
                    cjk_int_to_words(hh, is_yue)
                };
                if mm == 0 {
                    format!("{h_w}{dot_ch}整")
                } else if mm < 10 {
                    format!("{h_w}{dot_ch}零{}分", cjk_int_to_words(mm, is_yue))
                } else {
                    format!("{h_w}{dot_ch}{}分", cjk_int_to_words(mm, is_yue))
                }
            } else {
                c[0].to_string()
            }
        },
    );

    // 3. Temperatures (-5°C / 25℃ / 72°F)
    let s = re
        .temp
        .replace_all(&s, |c: &Captures| {
            let raw = &c[1];
            let unit = match &c[2] {
                "°C" | "℃" => {
                    if is_yue {
                        "攝氏度"
                    } else {
                        "摄氏度"
                    }
                }
                _ => {
                    if is_yue {
                        "華氏度"
                    } else {
                        "华氏度"
                    }
                }
            };
            if let Some(pos) = raw.strip_prefix('-') {
                format!("零下{}{unit}", cjk_decimal(pos, is_yue))
            } else {
                format!("{}{unit}", cjk_decimal(raw, is_yue))
            }
        })
        .into_owned();

    // 4. Currency (HK$, US$, $, ¥, ￥)
    let s = replace_bounded(
        &re.currency,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_ascii_alphanumeric())
                && !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric())
        },
        |c| {
            let unit = match &c[1] {
                "HK$" => "港元",
                "US$" | "$" => "美元",
                _ => "元",
            };
            format!("{}{unit}", cjk_decimal(&c[2], is_yue))
        },
    );

    // 5. Common metric units attached to numbers (before Latin guard skips them)
    let s = replace_bounded(
        &re.unit,
        &s,
        |src, start, end| {
            !prev_char(src, start).is_some_and(|c| c.is_ascii_alphanumeric() || c == '.')
                && !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric())
        },
        |c| {
            let u = match &c[2] {
                "km/h" => {
                    if is_yue {
                        "公里每小時"
                    } else {
                        "公里每小时"
                    }
                }
                "km" => "公里",
                "kg" => "公斤",
                "mg" => "毫克",
                "ml" => "毫升",
                "cm" => "厘米",
                "mm" => "毫米",
                other => other,
            };
            format!("{}{u}", cjk_decimal(&c[1], is_yue))
        },
    );

    // 6. Percentage ranges & percentages
    let s = re
        .pct_range
        .replace_all(&s, |c: &Captures| {
            format!(
                "百分之{}到百分之{}",
                cjk_decimal(&c[1], is_yue),
                cjk_decimal(&c[2], is_yue)
            )
        })
        .into_owned();
    let s = re
        .pct
        .replace_all(&s, |c: &Captures| {
            let raw = &c[1];
            if let Some(pos) = raw.strip_prefix('-') {
                format!("{neg_ch}百分之{}", cjk_decimal(pos, is_yue))
            } else {
                format!("百分之{}", cjk_decimal(raw, is_yue))
            }
        })
        .into_owned();

    // 7. Fractions (a/b -> b分之a)
    let s = replace_bounded(
        &re.frac,
        &s,
        |src, start, end| {
            !prev_char(src, start)
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '/' || c == '.')
                && !next_char(src, end)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '/' || c == '.')
        },
        |c| {
            format!(
                "{}分之{}",
                cjk_int_to_words(c[2].parse().unwrap_or(0), is_yue),
                cjk_int_to_words(c[1].parse().unwrap_or(0), is_yue)
            )
        },
    );

    // 8. Numeric ranges (10-20 -> 十到二十)
    let s = replace_bounded(
        &re.num_range,
        &s,
        |src, start, end| {
            cjk_num_boundary_ok(src, start, end)
                && !prev_char(src, start).is_some_and(|c| c == '-' || c == '/')
                && !next_char(src, end).is_some_and(|c| c == '-' || c == '/')
        },
        |c| {
            format!(
                "{}到{}",
                cjk_decimal(&c[1], is_yue),
                cjk_decimal(&c[2], is_yue)
            )
        },
    );

    // 9. Standalone "2" before common classifiers -> 两 / 兩 (not 第2, 12, 2.5, etc.)
    let s = replace_bounded(
        &re.two_clf,
        &s,
        |src, start, _end| {
            !prev_char(src, start)
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '第')
        },
        |c| format!("{two_ch}{}", &c[1]),
    );

    // 10. Remaining numbers (including comma-grouped integers like 1,200)
    let s = replace_bounded(&re.num, &s, cjk_num_boundary_ok, |c| {
        let raw = &c[1];
        let body = raw.trim_start_matches('-');
        if !raw.contains('.')
            && !raw.contains(',')
            && ((body.starts_with('0') && body.len() >= 2) || body.len() > 9)
        {
            let pref = if raw.starts_with('-') { neg_ch } else { "" };
            format!("{pref}{}", digits_str(body))
        } else {
            cjk_decimal(raw, is_yue)
        }
    });

    // 11. Cantonese colloquial HK shorthand: 多d / 快d / 呢d -> 多啲 / 快啲 / 呢啲
    let s = if is_yue {
        replace_bounded(
            &re.yue_d,
            &s,
            |src, _start, end| !next_char(src, end).is_some_and(|c| c.is_ascii_alphanumeric()),
            |c| format!("{}啲", &c[1]),
        )
    } else {
        s
    };

    collapse_ws(&s)
}

pub fn normalize_zh(text: &str) -> String {
    normalize_cjk_chinese(text, false)
}

pub fn normalize_yue(text: &str) -> String {
    normalize_cjk_chinese(text, true)
}
