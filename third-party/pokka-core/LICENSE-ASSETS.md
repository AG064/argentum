# Pokka v5 Stage 1 Dictionary Assets — Licenses & Attribution

All bundled dictionary assets in this directory are derived exclusively from
permissively licensed open-source projects (zero GPL):

1. `en_us.json.gz` & `en_gb.json.gz`
   - Source: `hexgrad/misaki` (`us_gold.json`, `us_silver.json`, `gb_gold.json`, `gb_silver.json`)
   - License: Apache License 2.0 (https://github.com/hexgrad/misaki/blob/main/LICENSE)

2. `fr_ipa.json.gz`
   - Source: `open-dict-data/ipa-dict` (`data/fr_FR.txt`)
   - License: MIT License (https://github.com/open-dict-data/ipa-dict/blob/master/LICENSE)

3. `ru_stress.json.gz`
   - Source: `Den4ikAI/ruaccent` (`ruaccent/accentuator` dictionary tables)
   - License: MIT License (https://huggingface.co/ruaccent/accentuator)

4. `zh_phrases.json.gz`
   - Source: `mozillazg/phrase-pinyin-data` (`large_pinyin.txt`) + curated overrides
   - License: MIT License (https://github.com/mozillazg/phrase-pinyin-data/blob/master/LICENSE)

5. `en_pos.bin.gz`
   - Description: Compact int8 Averaged Perceptron English POS tagger (`PPOS` v1) for Misaki heteronym disambiguation (built via `post-training/build_en_pos_tagger.py`)
   - Teacher model: `spaCy en_core_web_sm` 3.8.0 (Explosion AI, trained on commercially licensed OntoNotes 5)
     - License: MIT License (https://github.com/explosion/spacy-models/releases/tag/en_core_web_sm-3.8.0)
   - Unlabeled English distillation text: Public Domain works (pre-1928 Project Gutenberg English prose & science, plus U.S. Presidential State of the Union & Inaugural Addresses under 17 U.S.C. § 105)
   - Asset License: Apache License 2.0 / MIT compatible (zero GPL, zero CC-BY-SA)
