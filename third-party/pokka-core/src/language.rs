use std::collections::HashSet;
use unicode_script::{Script, UnicodeScript};

pub fn detect(text: &str) -> Option<&'static str> {
    use Script::*;
    let mut counts = [0usize; 256];
    for c in text.chars() {
        counts[c.script() as usize] += 1;
    }
    let n = |s: Script| counts[s as usize];
    let dominant = |s| n(s) >= 2 && n(s) >= n(Latin);
    let has = |set: &str| text.contains(|c: char| set.contains(c));
    if n(Hangul) >= 2 {
        return Some("ko");
    }
    if n(Hiragana) + n(Katakana) > 0 {
        return Some("ja");
    }
    if n(Thai) >= 2 {
        return Some("th");
    }
    if n(Devanagari) >= 2 {
        return Some("hi");
    }
    if n(Bengali) >= 2 {
        return Some("bn");
    }
    if dominant(Han) {
        return Some(if has("嘅喺唔咗佢哋嘢畀係咁") {
            "yue"
        } else {
            "zh"
        });
    }
    if dominant(Cyrillic) {
        return Some(if has("іїєґІЇЄҐ") { "uk" } else { "ru" });
    }
    if dominant(Arabic) {
        return Some(if has("ٹڈڑںےھہ") {
            "ur"
        } else if has("پچژگکی") {
            "fa"
        } else {
            "ar"
        });
    }
    let lower = text.to_lowercase();
    let words: HashSet<_> = lower
        .split(|c: char| !matches!(c,'a'..='z'|'à'..='ö'|'ø'..='ÿ'|'œ'|'\''))
        .collect();
    let mut best = None;
    let mut score = 0;
    for (lang, stop, hints) in LATIN {
        let value = 4 * stop
            .split_whitespace()
            .filter(|w| words.contains(w))
            .count()
            + 3 * hints.chars().filter(|&c| lower.contains(c)).count();
        if value > score {
            best = Some(*lang);
            score = value;
        }
    }
    best
}
const LATIN: &[(&str, &str, &str)] = &[
    (
        "en",
        "and from have that the there they this with would",
        "",
    ),
    (
        "fr",
        "avec c'est dans des est les mais nous pour sont une vous",
        "àçèêîôùûœ",
    ),
    (
        "es",
        "como con está las los más para pero por que una",
        "¡¿ñ",
    ),
    (
        "de",
        "auf das der die ein eine für ich ist mit nicht und",
        "ßäöü",
    ),
    ("it", "anche che con della gli non per questo sono una", ""),
    (
        "pt",
        "com como está mais não para por que são uma você",
        "ãçõ",
    ),
    ("nl", "dat een het maar met naar niet ook van voor zijn", ""),
    (
        "pl",
        "ale bardzo jak jest może nie przez się tego tylko",
        "ąćęłńśźż",
    ),
    (
        "cs",
        "ale byl jako jsem jsou který nebo není před také",
        "čďěňřšťůž",
    ),
    ("sv", "att den det för har inte med och som till var", "äåö"),
    ("tr", "ama bir bu daha gibi ile için olan ve çok", "ğİış"),
    (
        "id",
        "adalah akan dan dari dengan ini pada tidak untuk yang",
        "",
    ),
    (
        "vi",
        "các của không một người những này trong với được",
        "âêôăđơưạảấầẩẫậắằẳẵặẹẻẽếềểễệỉịọỏốồổỗộớờởỡợụủứừửữựỳỵỷỹ",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_and_stopwords() {
        for (text, lang) in [
            ("廣東話係唔係好好聽", "yue"),
            ("银行行长", "zh"),
            ("مرحبا", "ar"),
            ("یہ اردو ہے", "ur"),
            ("สวัสดี", "th"),
            ("বাংলা", "bn"),
            ("Привіт", "uk"),
            ("Bonjour, les amis sont dans la maison.", "fr"),
        ] {
            assert_eq!(detect(text), Some(lang));
        }
        assert_eq!(detect("1234"), None);
    }
}
