//! Shared multilingual text normalizer (NORMALIZER_VERSION = "5.0.2").
//! Covers EN (US/GB/AU), FR, ES, PT, DE, CS, ZH, YUE, IT, RU, inline override protection,
//! and Unicode cleanup.

mod common;
mod cs;
mod de;
mod en;
mod es;
mod fr;
mod pt;
mod zh;

use common::collapse_ws;
use regex::{Captures, Regex};
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

pub use cs::{cs_decimal_to_words, cs_int_to_words, normalize_cs};
pub use de::{de_decimal_to_words, de_int_to_words, normalize_de};
pub use en::{
    en_decimal_to_words, en_digits_to_words, en_int_to_words, en_ordinal_to_words,
    en_year_to_words, normalize_en,
};
pub use es::{es_decimal_to_words, es_int_to_words, normalize_es};
pub use fr::{fr_decimal_to_words, fr_int_to_words, fr_ordinal_to_words, normalize_fr};
pub use pt::{normalize_pt, pt_decimal_to_words, pt_int_to_words};
pub use zh::{normalize_yue, normalize_zh, zh_int_to_words};

pub const NORMALIZER_VERSION: &str = "5.0.2";

// Unicode decimal digits occur in consecutive groups of ten. Convert them
// only for rules that interpret numbers, leaving other scripts untouched.
fn ascii_decimal(c: char) -> char {
    use unicode_general_category::{get_general_category, GeneralCategory::DecimalNumber};
    if c.is_ascii() || get_general_category(c) != DecimalNumber {
        return c;
    }
    let mut first = c as u32;
    while char::from_u32(first - 1).is_some_and(|prev| get_general_category(prev) == DecimalNumber)
    {
        first -= 1;
    }
    char::from_digit((c as u32 - first) % 10, 10).unwrap()
}

pub fn clean_text(text: &str, language: &str) -> String {
    let keep_joiners = matches!(language, "fa" | "ur" | "ar" | "hi" | "bn" | "th");
    let latin_apos = matches!(
        language,
        "en" | "fr" | "es" | "de" | "it" | "pt" | "nl" | "cs" | "pl" | "sv" | "tr" | "id" | "vi"
    );
    let nfc: String = text.nfc().collect();
    static EMOJI: OnceLock<Regex> = OnceLock::new();
    let emoji = EMOJI.get_or_init(|| {
        Regex::new(concat!(
            r"\p{Extended_Pictographic}[\u{fe0e}\u{fe0f}\p{Emoji_Modifier}]*(?:\u{200d}\p{Extended_Pictographic}[\u{fe0e}\u{fe0f}\p{Emoji_Modifier}]*)+|",
            r"[#*0-9]\u{fe0f}?\u{20e3}|[\p{Extended_Pictographic}\p{Regional_Indicator}\p{Emoji_Modifier}\u{2700}-\u{27bf}\u{fe0e}\u{fe0f}\u{0640}]"
        ))
        .unwrap()
    });
    let nfc = emoji.replace_all(&nfc, "");
    let mut step1 = String::with_capacity(nfc.len());
    for ch in nfc.chars() {
        if ch.is_control()
            || unicode_general_category::get_general_category(ch)
                == unicode_general_category::GeneralCategory::Format
        {
            if keep_joiners && matches!(ch, '\u{200C}' | '\u{200D}') {
                step1.push(ch);
            } else if ch.is_whitespace() {
                step1.push(' ');
            }
            continue;
        }
        if latin_apos && (ch == '\u{2019}' || ch == '\u{2018}') {
            step1.push('\'');
        } else {
            step1.push(ch);
        }
    }
    let collapsed = collapse_ws(&step1);
    collapsed.nfc().collect()
}

// ============================================================================
// Conservative percent & km/h expansions for IT, RU
// ============================================================================

fn normalize_conservative_percent_units(text: &str, language: &str) -> String {
    static RES: OnceLock<(Regex, Regex, Regex)> = OnceLock::new();
    let (re_kmh, re_ru_kmh, re_pct) = RES.get_or_init(|| {
        (
            Regex::new(r"(?i)\bkm/h\b").unwrap(),
            Regex::new(r"(?i)\b(?:km/h|км/ч)\b").unwrap(),
            Regex::new(r"(\d+(?:[,.]\d+)?)\s*%").unwrap(),
        )
    });
    let s = match language {
        "it" => {
            let a = re_kmh.replace_all(text, "chilometri all'ora");
            re_pct.replace_all(&a, "$1 per cento").into_owned()
        }
        "ru" => re_ru_kmh.replace_all(text, "километров в час").into_owned(),
        _ => text.to_string(),
    };
    collapse_ws(&s)
}

// ============================================================================
// Public entry point
// ============================================================================

pub fn normalize_text<F>(
    text: &str,
    language: &str,
    en_is_known: F,
    variety: Option<&str>,
    preserve_overrides: bool,
) -> String
where
    F: Fn(&str) -> bool,
{
    static STASH_RES: OnceLock<(Regex, Regex, Regex)> = OnceLock::new();
    let (re_reserved, re_en_fr_ov, re_cjk_ov) = STASH_RES.get_or_init(|| {
        (
            Regex::new(r"<(?:\||zh:|ja:|ko:|yue:|en:|fr:)[^>\s]{1,32}>").unwrap(),
            Regex::new(r"\[[^\[\]]+\]\(/[^/]+/\)").unwrap(),
            Regex::new(r"\[(?:[a-züê:]+[1-6]|[ぁ-ゖァ-ヺー]+)\]").unwrap(),
        )
    });

    let mut s = clean_text(text, language);
    if s.is_empty() {
        return s;
    }

    // Stash reserved tags & inline overrides behind PUA sentinels
    let mut saved: Vec<(String, String)> = Vec::new();
    let stash = |re: &Regex, input: &str, saved: &mut Vec<(String, String)>| -> String {
        re.replace_all(input, |c: &Captures| {
            let idx = saved.len();
            let mut tag = String::with_capacity(6);
            tag.push('\u{E000}');
            for shift in [12u32, 8, 4, 0] {
                let nib = ((idx >> shift) & 0xF) as u32;
                tag.push(char::from_u32(0xE010 + nib).unwrap());
            }
            tag.push('\u{E001}');
            saved.push((tag.clone(), c[0].to_string()));
            tag
        })
        .into_owned()
    };

    if s.contains('<') {
        s = stash(re_reserved, &s, &mut saved);
    }
    if preserve_overrides {
        let pat = if matches!(language, "en" | "fr") {
            re_en_fr_ov
        } else {
            re_cjk_ov
        };
        s = stash(pat, &s, &mut saved);
    }

    if matches!(
        language,
        "en" | "fr" | "es" | "pt" | "de" | "cs" | "zh" | "yue"
    ) && !s.is_ascii()
    {
        s = s.chars().map(ascii_decimal).collect();
    }
    s = match language {
        "en" => normalize_en(&s, en_is_known, variety),
        "fr" => normalize_fr(&s),
        "es" => normalize_es(&s),
        "pt" => normalize_pt(&s),
        "de" => normalize_de(&s),
        "cs" => normalize_cs(&s),
        "zh" => normalize_zh(&s),
        "yue" => normalize_yue(&s),
        "it" | "ru" => normalize_conservative_percent_units(&s, language),
        _ => s,
    };

    for (tag, orig) in saved {
        s = s.replace(&tag, &orig);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm_en(s: &str) -> String {
        normalize_text(s, "en", |_| false, Some("en-US"), true)
    }

    fn norm_lang(lang: &str, s: &str) -> String {
        normalize_text(s, lang, |_| false, None, true)
    }

    #[test]
    fn unit_code_normalization_and_preservations() {
        assert_eq!(
            norm_en("Dr. Chen scheduled the follow-up at 3:45 PM on Oct. 14, 2026 in Suite 402B."),
            "Doctor Chen scheduled the follow-up at three forty-five P M on October fourteenth, twenty twenty-six in Suite four oh two B."
        );

        assert_eq!(norm_en("Apt 12A"), "Apt twelve A");
        assert_eq!(norm_en("Apt. 4B"), "Apt. four B");
        assert_eq!(norm_en("Apartment 3C"), "Apartment three C");
        assert_eq!(norm_en("Room 101A"), "Room one oh one A");
        assert_eq!(norm_en("Room 400B"), "Room four hundred B");
        assert_eq!(norm_en("Room 412B"), "Room four twelve B");
        assert_eq!(norm_en("Room 05A"), "Room oh five A");
        assert_eq!(norm_en("Unit 7B"), "Unit seven B");
        assert_eq!(norm_en("Gate 14B"), "Gate fourteen B");
        assert_eq!(norm_en("Gate B14"), "Gate B fourteen");
        assert_eq!(norm_en("Building 4A"), "Building four A");
        assert_eq!(norm_en("Bldg. 2C"), "Bldg. two C");
        assert_eq!(norm_en("Floor 5B"), "Floor five B");
        assert_eq!(norm_en("Terminal 2E"), "Terminal two E");
        assert_eq!(norm_en("Section 108C"), "Section one oh eight C");
        assert_eq!(norm_en("Lot 42A"), "Lot forty-two A");
        assert_eq!(norm_en("Box 19B"), "Box nineteen B");
        assert_eq!(norm_en("No. 402B"), "Number four oh two B");
        assert_eq!(norm_en("Flight 1204B"), "Flight twelve oh four B");
        assert_eq!(norm_en("Flight 1200A"), "Flight twelve hundred A");
        assert_eq!(norm_en("Flight 2000A"), "Flight two thousand A");
        assert_eq!(norm_en("Suite 32B"), "Suite thirty-two B");

        assert_eq!(
            norm_en("3D 4K 8K 5G 4G MP3"),
            "three D four K eight K five G four G M P three"
        );
        assert_eq!(norm_en("1080p 720p H264"), "1080p 720p H264");
        assert_eq!(
            norm_en("1st 2nd 3rd 4th 21st"),
            "first second third fourth twenty-first"
        );
        assert_eq!(
            norm_en("100ms 24kHz 3.5kg 50mg 10km 2GB 16MB 48GB"),
            "one hundred milliseconds twenty-four kilohertz three point five kilograms fifty milligrams ten kilometers two gigabytes sixteen megabytes forty-eight gigabytes"
        );
        assert_eq!(norm_en("a 32B parameter model"), "a 32B parameter model");
        assert_eq!(norm_en("32B"), "32B");
        assert_eq!(
            norm_en("10am and 3pm in the 2020s"),
            "ten A M and three P M in the twenty twenties"
        );
        assert_eq!(
            norm_en("Q3 revenue was $1,482.50, up 37.5%."),
            "Q three revenue was one thousand four hundred eighty-two dollars and fifty cents, up thirty-seven point five percent."
        );
        assert_eq!(norm_en("Suite 402BC"), "Suite 402BC");
    }

    #[test]
    fn calendar_abbreviation_and_date_normalization() {
        assert_eq!(
            norm_en("Meeting on Mon, Oct. 15, 2026 at 3:30 PM."),
            "Meeting on Monday, October fifteenth, twenty twenty-six at three thirty P M"
        );
        assert_eq!(
            norm_en("Meeting on Mon Oct 15 at 3pm."),
            "Meeting on Monday October fifteenth at three P M"
        );
        assert_eq!(
            norm_en("Born Jan 3rd, 1998 and graduated Dec 2026."),
            "Born January third, nineteen ninety-eight and graduated December twenty twenty-six."
        );
        assert_eq!(
            norm_en("Submitted on 15 Oct 2026 and 3rd Jan."),
            "Submitted on fifteen October twenty twenty-six and third January."
        );
        assert_eq!(
            norm_en("See you in Oct. We will review in Jan."),
            "See you in October. We will review in January."
        );
        assert_eq!(
            norm_en("Q4 runs Oct–Dec; Q1 runs Jan-Mar."),
            "Q four runs October through December; Q one runs January through March."
        );
        assert_eq!(
            norm_en("Open Mon-Fri, 9am to 5pm; closed Sat–Sun."),
            "Open Monday through Friday, nine A M to five P M; closed Saturday through Sunday."
        );
        assert_eq!(
            norm_en("Due by Fri at 5pm; let's meet on Wed or next Sun."),
            "Due by Friday at five P M; let's meet on Wednesday or next Sunday."
        );
        assert_eq!(
            norm_en("Tues. at noon works, or Thurs. morning."),
            "Tuesday at noon works, or Thursday morning."
        );
        assert_eq!(
            norm_en("October 1, 2026 and May 2026."),
            "October first, twenty twenty-six and May twenty twenty-six."
        );
        assert_eq!(
            norm_en("The Sun rose while Jan Smith and Jun Takahashi sat quietly."),
            "The Sun rose while Jan Smith and Jun Takahashi sat quietly."
        );
        assert_eq!(
            norm_en("Rate is 5.9% APR and do not mar the finish."),
            "Rate is five point nine percent APR and do not mar the finish."
        );
        assert_eq!(
            norm_en("He met Jan. They will wed in the sun."),
            "He met Jan. They will wed in the sun."
        );
    }

    #[test]
    fn hard_text_en_fr_es_pt_de() {
        // EN hard sentences: dates, phones, codes, versions, URLs, filenames, ranges, math
        assert_eq!(
            norm_en("Order 48213907 ships on 14/03 and arrives in 3-5 days."),
            "Order four eight two one three nine zero seven ships on March fourteenth and arrives in three to five days."
        );
        assert_eq!(
            norm_en("Call 020 7946 0018 between 9-5 to confirm booking AB-4471-Z."),
            "Call zero two zero, seven nine four six, zero zero one eight between nine to five to confirm booking A B, four four seven one, Z."
        );
        assert_eq!(
            norm_en("Refund of €42 for order #773102 was issued on 09/10."),
            "Refund of forty-two euros for order number seven seven three one zero two was issued on October ninth."
        );
        assert_eq!(
            norm_en("Your flight BA-2490 departs at 07:05 from gate B12."),
            "Your flight B A, two four nine zero departs at seven oh five from gate B twelve."
        );
        assert_eq!(
            norm_en("Version 2.4.1 adds 3 fixes and 12 new icons."),
            "Version two point four point one adds three fixes and twelve new icons."
        );
        assert_eq!(
            norm_en("The speed limit is 80-100 km/h on that road."),
            "The speed limit is eighty to one hundred kilometers per hour on that road."
        );
        assert_eq!(
            norm_en("The sum 12 + 8 = 20 is correct."),
            "The sum twelve plus eight equals twenty is correct."
        );
        assert_eq!(
            norm_en("The train leaves at 14:30 from platform 3 and takes 2h 15."),
            "The train leaves at fourteen thirty from platform three and takes two hours fifteen."
        );
        assert_eq!(
            norm_en("Check report_final_v3.pdf at status.example.com."),
            "Check report underscore final underscore V three dot P D F at status dot example dot com."
        );
        // Fractions must NOT be turned into dates, and missing-space periods (`date.It's`) must NOT match TLDs!
        assert_eq!(
            norm_en("Add 3/4 cup and 1/2 teaspoon."),
            "Add three quarters cup and one half teaspoon."
        );
        assert_eq!(
            norm_en("This is not even a date.It's just two people."),
            "This is not even a date.It's just two people."
        );

        // FR hard sentences
        assert_eq!(
            norm_lang("fr", "Versez un acompte de 250 € d'ici le 15/11/2026 pour bloquer la chambre 201."),
            "Versez un acompte de deux cent cinquante euros d'ici le quinze novembre deux mille vingt-six pour bloquer la chambre deux cent un."
        );
        assert_eq!(
            norm_lang("fr", "Sa ligne directe est le +33 6 77 90 04 56."),
            "Sa ligne directe est le plus trois trois, six, sept sept, neuf zéro, zéro quatre, cinq six."
        );
        assert_eq!(
            norm_lang("fr", "Le TGV part à 14:30 de la voie 3 et met 2 h 15."),
            "Le T G V part à quatorze heures trente de la voie trois et met deux heures quinze."
        );
        assert_eq!(
            norm_lang("fr", "Le colis pèse 2,4 kg et coûte 12,50 € à envoyer."),
            "Le colis pèse deux virgule quatre kilogrammes et coûte douze euros cinquante à envoyer."
        );

        // ES hard sentences
        assert_eq!(
            norm_lang("es", "El pedido 48213907 se envía el 14/03 y llega en 3-5 días."),
            "El pedido cuatro ocho dos uno tres nueve cero siete se envía el catorce de marzo y llega en tres a cinco días."
        );
        assert_eq!(
            norm_lang("es", "El paquete pesa 2,4 kg y su envío cuesta 12,50 €."),
            "El paquete pesa dos coma cuatro kilogramos y su envío cuesta doce euros con cincuenta."
        );
        assert_eq!(
            norm_lang("es", "El tren sale a las 14:30 del andén 3 y tarda 2 h 15."),
            "El tren sale a las catorce treinta del andén tres y tarda dos horas quince."
        );

        // PT hard sentences
        assert_eq!(
            norm_lang("pt", "Seu modelo de 6,1 polegadas custa R$ 4.999, ou R$ 208,29 por mês."),
            "Seu modelo de seis vírgula um polegadas custa quatro mil novecentos e noventa e nove reais, ou duzentos e oito reais e vinte e nove centavos por mês."
        );
        assert_eq!(
            norm_lang("pt", "O pacote pesa 2,4 kg e o envio custa R$ 12,50."),
            "O pacote pesa dois vírgula quatro quilogramas e o envio custa doze reais e cinquenta centavos."
        );
        assert_eq!(
            norm_lang("pt", "O trem sai às 14:30 da plataforma 3 e leva 2h15."),
            "O trem sai às quatorze e trinta da plataforma três e leva duas horas e quinze."
        );

        // DE hard sentences
        assert_eq!(
            norm_lang("de", "Der Zug fährt um 14:30 Uhr von Gleis 3 ab und braucht 2 Std. 15 Min."),
            "Der Zug fährt um vierzehn Uhr dreißig von Gleis drei ab und braucht zwei Stunden fünfzehn Minuten"
        );
        assert_eq!(
            norm_lang("de", "Leisten Sie bis zum 15.11.2026 eine Anzahlung von 250 €, um Zimmer 201 zu reservieren."),
            "Leisten Sie bis zum fünfzehnten November zweitausendsechsundzwanzig eine Anzahlung von zweihundertfünfzig Euro, um Zimmer zweihunderteins zu reservieren."
        );
        assert_eq!(
            norm_lang("de", "Heute Nacht sinkt die Temperatur auf −12 °C, also deck die Pflanzen ab."),
            "Heute Nacht sinkt die Temperatur auf minus zwölf Grad Celsius, also deck die Pflanzen ab."
        );
        assert_eq!(
            norm_lang(
                "de",
                "Tisch Nr. 7 ist für den 22. Februar um 20:00 Uhr reserviert."
            ),
            "Tisch Nummer sieben ist für den zweiundzwanzigsten Februar um zwanzig Uhr reserviert."
        );
    }

    #[test]
    fn czech_issue_3_normalization() {
        let cs = |s: &str| norm_lang("cs", s);

        // Peníze
        assert_eq!(cs("Rohlík za 5,30 Kč"), "Rohlík za pět korun třicet");
        assert_eq!(cs("Káva 1 Kč"), "Káva jedna koruna");
        assert_eq!(cs("Zbývají 2 Kč"), "Zbývají dvě koruny");
        assert_eq!(cs("Cena 499,-"), "Cena čtyři sta devadesát devět korun");
        assert_eq!(
            cs("Celkem 1 234,50 Kč"),
            "Celkem tisíc dvě stě třicet čtyři korun padesát"
        );
        assert_eq!(
            cs("Stojí 19,99 €"),
            "Stojí devatenáct eur devadesát devět centů"
        );
        assert_eq!(cs("Dluh 2,5 mld. Kč"), "Dluh dvě a půl miliardy korun");
        assert_eq!(cs("Zisk 3 mil. $"), "Zisk tři miliony dolarů");
        assert_eq!(
            cs("Proud za 4,90 Kč/kWh"),
            "Proud za čtyři koruny devadesát za kilowatthodinu"
        );

        // Procenta
        assert_eq!(cs("5% šance"), "pětiprocentní šance");
        assert_eq!(cs("Šance 37 %"), "Šance třicet sedm procent");
        assert_eq!(cs("S 20% slevou"), "S dvacetiprocentní slevou");
        assert_eq!(cs("Růst o 1,5 %"), "Růst o jedna celá pět procenta");
        assert_eq!(cs("Úrok 0,25 %"), "Úrok nula celá dvacet pět procenta");
        assert_eq!(cs("Sleva 10–15 %"), "Sleva deset až patnáct procent");
        assert_eq!(cs("Před 100 lety"), "Před sto lety");

        // Jednotky
        assert_eq!(cs("Voda 57 °C"), "Voda padesát sedm stupňů Celsia");
        assert_eq!(cs("Venku −3 °C"), "Venku minus tři stupně Celsia");
        assert_eq!(cs("Úhel 360°"), "Úhel tři sta šedesát stupňů");
        assert_eq!(cs("20m bazén"), "dvacetimetrový bazén");
        assert_eq!(cs("Hloubka 20 m"), "Hloubka dvacet metrů");
        assert_eq!(cs("Jel 130 km/h"), "Jel sto třicet kilometrů v hodině");
        assert_eq!(
            cs("Zrychlení 10 m/s²"),
            "Zrychlení deset metrů za sekundu na druhou"
        );
        assert_eq!(cs("Byt 54 m²"), "Byt padesát čtyři metrů čtverečních");
        assert_eq!(cs("Písek, 2 m³"), "Písek, dva metry krychlové");
        assert_eq!(cs("1,5 l mléka"), "jeden a půl litru mléka");
        assert_eq!(cs("½ lžičky soli"), "půl lžičky soli");
        assert_eq!(cs("12V baterie"), "dvanáctivoltová baterie");
        assert_eq!(cs("Baterie 5 kWh"), "Baterie pět kilowatthodin");
        assert_eq!(cs("16GB paměť"), "šestnáctigigabajtová paměť");

        // Čas a datum
        assert_eq!(cs("Sraz v 8:05"), "Sraz v osm nula pět");
        assert_eq!(cs("Oběd ve 12:30"), "Oběd ve dvanáct třicet");
        assert_eq!(cs("Otevřeno 8–16 h"), "Otevřeno od osmi do šestnácti hodin");
        assert_eq!(cs("Trvá 1 h 20 min"), "Trvá jednu hodinu dvacet minut");
        assert_eq!(
            cs("Dne 1. 5. 2024"),
            "Dne prvního května dva tisíce dvacet čtyři"
        );
        assert_eq!(cs("Od 3. do 7. 6."), "Od třetího do sedmého června");
        assert_eq!(cs("V roce 1989"), "V roce devatenáct set osmdesát devět");
        assert_eq!(cs("V 90. letech"), "V devadesátých letech");
        assert_eq!(
            cs("V 1. pol. 19. stol."),
            "V první polovině devatenáctého století"
        );
        assert_eq!(cs("Podpora 24/7"), "Podpora dvacet čtyři sedm");
        assert_eq!(
            cs("10. tohoto měsíce mezi 2. a 4. hodinou"),
            "desátého tohoto měsíce mezi druhou a čtvrtou hodinou"
        );

        // Skloňování a řadové číslovky
        assert_eq!(cs("S 5 lidmi"), "S pěti lidmi");
        assert_eq!(cs("Ke 3 domům"), "Ke třem domům");
        assert_eq!(cs("Bez 2 bodů"), "Bez dvou bodů");
        assert_eq!(cs("Se 40 dětmi"), "Se čtyřiceti dětmi");
        assert_eq!(cs("O 2 ženách"), "O dvou ženách");
        assert_eq!(cs("Na 1. místě"), "Na prvním místě");
        assert_eq!(cs("Za Karla IV."), "Za Karla Čtvrtého");
        assert_eq!(cs("2. světová válka"), "druhá světová válka");
        assert_eq!(cs("3× denně"), "třikrát denně");
        assert_eq!(cs("2,5× denně"), "dvaapůlkrát denně");
        assert_eq!(cs("1 z 5 lidí"), "jeden z pěti lidí");

        // Matematika a poměry
        assert_eq!(cs("πr² = 5"), "pí er na druhou se rovná pěti");
        assert_eq!(cs("2 + 3 = 5"), "dva plus tři se rovná pěti");
        assert_eq!(cs("6 : 2 = 3"), "šest děleno dvěma se rovná třem");
        assert_eq!(cs("√16 = 4"), "odmocnina ze šestnácti se rovná čtyřem");
        assert_eq!(cs("x ≥ 3"), "iks je větší nebo rovno třem");
        assert_eq!(cs("10⁻³"), "deset na minus třetí");
        assert_eq!(cs("π ≈ 3,14"), "pí je přibližně tři celé čtrnáct");
        assert_eq!(cs("¾ lidí"), "tři čtvrtiny lidí");
        assert_eq!(cs("Odchylka ±2 mm"), "Odchylka plus minus dva milimetry");
        assert_eq!(cs("Mapa 1 : 50 000"), "Mapa jedna ku padesáti tisícům");
        assert_eq!(cs("Vyhráli 3:2"), "Vyhráli tři dva");

        // Kódy, označení a zkratky
        assert_eq!(
            cs("Tel. 777 123 456"),
            "telefon sedm set sedmdesát sedm, sto dvacet tři, čtyři sta padesát šest"
        );
        assert_eq!(cs("PSČ 110 00"), "pé es čé sto deset nula nula");
        assert_eq!(cs("Dlouhá 12/5"), "Dlouhá dvanáct lomeno pět");
        assert_eq!(cs("§ 12 odst. 3"), "paragraf dvanáct, odstavec tři");
        assert_eq!(cs("Byt 3+kk"), "Byt tři plus ká ká");
        assert_eq!(cs("Papír A4"), "Papír á čtyři");
        assert_eq!(cs("Po D1"), "Po dé jedna");
        assert_eq!(cs("Verze 2.1.3"), "Verze dva tečka jedna tečka tři");
        assert_eq!(cs("Emise CO₂"), "Emise cé ó dvě");
        assert_eq!(cs("Vzorec H₂O"), "Vzorec há dvě ó");
        assert_eq!(cs("Síť 5G"), "Síť pět gé");
        assert_eq!(cs("3D tisk"), "tři dé tisk");
        assert_eq!(cs("info@firma.cz"), "info zavináč firma tečka cé zet");
        assert_eq!(cs("Ovoce, např. jablka"), "Ovoce, například jablka");
        assert_eq!(cs("Tzv. chyba č. 5"), "Takzvaná chyba číslo pět");
    }

    #[test]
    fn mandarin_and_cantonese_normalization() {
        let nzh = |s: &str| normalize_text(s, "zh", |_| false, None, true);
        let nyue = |s: &str| normalize_text(s, "yue", |_| false, None, true);

        assert_eq!(
            nzh("So, it's not as tall as Taipei 101, 高度435公尺。"),
            "So, it's not as tall as Taipei 101, 高度四百三十五公尺。"
        );
        assert_eq!(
            nzh("2020-2025年代码042122"),
            "二零二零到二零二五年代码零四二一二二"
        );
        assert_eq!(nzh("2026/05/12 14:30"), "二零二六年五月十二日 十四点三十分");
        assert_eq!(nzh("09:05和09:00"), "九点零五分和九点整");
        assert_eq!(nzh("-5°C到25℃"), "零下五摄氏度到二十五摄氏度");
        assert_eq!(nzh("¥1,200和$50和HK$100"), "一千二百元和五十美元和一百港元");
        assert_eq!(
            nzh("120km/h和50kg和10cm"),
            "一百二十公里每小时和五十公斤和十厘米"
        );
        assert_eq!(
            nzh("15%-20%和-3.5%"),
            "百分之十五到百分之二十和负百分之三点五"
        );
        assert_eq!(nzh("占比1/3，共10-20人"), "占比三分之一，共十到二十人");
        assert_eq!(
            nzh("我有2个苹果，第2个很大，共12个"),
            "我有两个苹果，第二个很大，共十二个"
        );
        assert_eq!(
            nyue("展覽吸引咗300幾間參展商，包括11個國家。"),
            "展覽吸引咗三百幾間參展商，包括十一個國家。"
        );
        assert_eq!(
            nyue("仲會鼓勵員工多d搭公共交通工具，快D出發！"),
            "仲會鼓勵員工多啲搭公共交通工具，快啲出發！"
        );
        assert_eq!(
            nyue("有2個選擇，第2個平d，收HK$1,500，跌-2.5%。"),
            "有兩個選擇，第二個平啲，收一千五百港元，跌負百分之二點五。"
        );
        assert_eq!(nyue("3D電影同HD電視"), "3D電影同HD電視");
    }
}
