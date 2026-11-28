//! `osk_engine::Host` for a page: the language data from the packs it
//! fetched ([`Tree`]), read from memory as a kiosk reads
//! `/usr/share/ki-osk`. Nothing learned is kept: a web kiosk's users are
//! passers-by.

use std::sync::Arc;

use osk_core::context::{Splitter, WordList};
use osk_core::emoji::EmojiCatalogue;
use osk_core::ime::{
    CedictPinyinDict, GeezComposer, HangulComposer, Ime, ImeKind, JyutpingComposer, KanaComposer,
    MozcKanaDict, NoopKanaDict, PinyinComposer, PinyinTables, TranslitComposer, ZhuyinComposer,
};
use osk_core::layout::LayoutDef;
use osk_core::offensive::OffensiveWords;
use osk_core::prediction::dialects::Dialects;
use osk_core::prediction::user_words::UserWords;
use osk_core::prediction::{Dictionary, FstDictionary, NgramModel, UsualForms};
use osk_core::text_rules::{RuleFile, Rules};

use crate::tree::Tree;

/// The engine's platform, in a browser.
pub struct WebHost {
    tree: Arc<Tree>,
}

impl WebHost {
    /// The data of `tree`.
    #[must_use]
    pub fn new(tree: Arc<Tree>) -> Self {
        Self { tree }
    }

    fn bytes(&self, path: &str) -> Option<Vec<u8>> {
        self.tree.file(path).map(|b| b.to_vec())
    }

    /// A Pinyin-family dictionary at `path`, when it is here and decodes.
    fn cedict(&self, path: &str) -> Option<CedictPinyinDict> {
        let bytes = self.tree.file(path)?;
        CedictPinyinDict::from_bytes(&bytes)
            .map_err(|e| log::warn!("{path}: {e}"))
            .ok()
    }

    /// The Pinyin tables of the zh-Hans pack: fuzzy and double Pinyin.
    fn pinyin_tables(&self) -> Option<Arc<PinyinTables>> {
        let syllables = self.tree.text("pinyin/syllables.txt")?;
        let schemes = self.tree.text("pinyin/double-pinyin.json")?;
        Some(Arc::new(PinyinTables {
            syllables: osk_data::pinyin::Syllables::parse(&syllables).ok()?,
            schemes: osk_data::pinyin::double::Schemes::parse(&schemes).ok()?,
        }))
    }

    /// The kana-kanji dictionary, with its connection matrix when here.
    fn kana(&self) -> Option<MozcKanaDict> {
        let bytes = self.tree.file("kana/mozc-kanji.bin")?;
        let dict = MozcKanaDict::from_bytes(&bytes)
            .map_err(|e| log::warn!("kana/mozc-kanji.bin: {e}"))
            .ok()?;
        Some(match self.tree.file("kana/mozc-connection.bin") {
            Some(c) => dict.with_connection_bytes(&c),
            None => dict,
        })
    }
}

impl osk_engine::Host for WebHost {
    fn lexicon(&mut self, lang: &str) -> Option<FstDictionary> {
        let bytes = self.bytes(&format!("predict/{lang}.fst"))?;
        FstDictionary::from_bytes(bytes)
            .map_err(|e| log::warn!("predict/{lang}.fst: {e}"))
            .ok()
            .map(|d| d.with_lang(lang))
    }

    fn ngrams(&mut self, lang: &str) -> Option<NgramModel> {
        let bytes = self.tree.file(&format!("predict/{lang}.ngram.bin"))?;
        NgramModel::from_bytes(&bytes)
            .map_err(|e| log::warn!("predict/{lang}.ngram.bin: {e}"))
            .ok()
    }

    fn dialects(&mut self, lang: &str) -> Option<Dialects> {
        let bytes = self.tree.file(&format!("predict/{lang}.dialects.bin"))?;
        Dialects::from_bytes(&bytes)
            .map_err(|e| log::warn!("predict/{lang}.dialects.bin: {e}"))
            .ok()
    }

    fn usual_forms(&mut self, lang: &str) -> Option<UsualForms> {
        let bytes = self.bytes(&format!("predict/{lang}.forms.fst"))?;
        UsualForms::from_bytes(lang, bytes)
            .map_err(|e| log::warn!("predict/{lang}.forms.fst: {e}"))
            .ok()
    }

    /// `lang`'s own rules, then every language's.
    fn text_rules(&mut self, lang: &str) -> Rules {
        let names: &[&str] = if lang == "all" {
            &["all"]
        } else {
            &[lang, "all"]
        };
        let files: Vec<RuleFile> = names
            .iter()
            .filter_map(|name| {
                let rel = format!("rules/{name}.weir");
                let src = self.tree.text(&rel)?;
                RuleFile::parse(&rel, &src)
                    .map_err(|e| log::warn!("{rel}: {e}"))
                    .ok()
            })
            .collect();
        Rules::new(files).unwrap_or_else(|e| {
            log::warn!("text rules: {e}");
            Rules::default()
        })
    }

    fn word_list(&mut self, lang: &str) -> Option<WordList> {
        if !Splitter::new(lang).wants_word_list() {
            return None;
        }
        let primary = lang.split(['-', '_']).next().unwrap_or(lang);
        let text = self.tree.text(&format!("wordbreak/{primary}.txt"))?;
        WordList::parse(&text)
            .map_err(|e| log::warn!("wordbreak/{primary}.txt: {e}"))
            .ok()
    }

    /// The composers, each with its dictionary when its pack is here: a
    /// layout that composes always composes (Pinyin types its letters,
    /// kana stays kana).
    fn composer(&mut self, layout: &LayoutDef) -> Option<Box<dyn Ime + Send>> {
        let composer: Box<dyn Ime + Send> = match layout.ime? {
            ImeKind::Pinyin => match self.cedict("pinyin/cedict.bin") {
                Some(dict) => Box::new(
                    PinyinComposer::<CedictPinyinDict>::new(dict).with_tables(self.pinyin_tables()),
                ),
                None => Box::new(PinyinComposer::default()),
            },
            ImeKind::Zhuyin => match self.cedict("zhuyin/cedict.bin") {
                Some(dict) => Box::new(ZhuyinComposer::<CedictPinyinDict>::new(dict)),
                None => Box::new(ZhuyinComposer::default()),
            },
            ImeKind::Jyutping => match self.cedict("jyutping/cedict.bin") {
                Some(dict) => Box::new(JyutpingComposer::new(dict)),
                None => Box::new(PinyinComposer::default()),
            },
            ImeKind::Kana => match self.kana() {
                Some(dict) => Box::new(KanaComposer::new(dict)),
                None => Box::new(KanaComposer::new(NoopKanaDict)),
            },
            ImeKind::Hangul => Box::new(HangulComposer::new()),
            // Where the layout names its language's model (Amharic's,
            // Tigrinya's), the strip offers its words.
            ImeKind::Geez => {
                let mut composer = GeezComposer::new();
                if let Some(lang) = layout.prediction_lang.clone() {
                    if let Some(lexicon) = self.lexicon(&lang) {
                        composer = composer.with_lexicon(Box::new(lexicon));
                    }
                    if let Some(ngrams) = self.ngrams(&lang) {
                        composer = composer.with_ngrams(Arc::new(ngrams));
                    }
                }
                Box::new(composer)
            }
            // Latin letters to the language's script; without its table the
            // layout types its Latin letters.
            ImeKind::Translit => {
                let lang = layout.prediction_lang.clone().unwrap_or(layout.id.clone());
                let rel = format!("translit/{lang}.txt");
                let mut scheme = osk_data::translit::Scheme::parse(&self.tree.text(&rel)?)
                    .map_err(|e| log::warn!("{rel}: {e}"))
                    .ok()?;
                // The English words the language writes in its script, read
                // as English spells them, where its pack has them.
                let english = format!("translit/{lang}.english.txt");
                if let Some(text) = self.tree.text(&english) {
                    match scheme.clone().with_english(&text) {
                        Ok(with) => scheme = with,
                        Err(e) => log::warn!("{english}: {e}"),
                    }
                }
                let lexicon = self
                    .lexicon(&lang)
                    .map(|d| Box::new(d) as Box<dyn Dictionary>);
                let composer = TranslitComposer::new(Arc::new(scheme), lexicon);
                // The readings ranked after the word written before them.
                match self.ngrams(&lang) {
                    Some(ngrams) => Box::new(composer.with_ngrams(Arc::new(ngrams))),
                    None => Box::new(composer),
                }
            }
        };
        Some(composer)
    }

    fn emoji(&mut self) -> Option<EmojiCatalogue> {
        let json = self.tree.text("emoji/catalogue.json")?;
        EmojiCatalogue::from_json(&json)
            .map_err(|e| log::warn!("emoji/catalogue.json: {e}"))
            .ok()
    }

    /// `lang`'s list and English's, from the `offensive` pack.
    fn offensive(&mut self, lang: &str) -> Option<OffensiveWords> {
        let english = self.tree.text("offensive/en.txt")?;
        let own = (lang != "en")
            .then(|| self.tree.text(&format!("offensive/{lang}.txt")))
            .flatten();
        let mut lists = vec![english];
        lists.extend(own);
        let lists: Vec<&str> = lists.iter().map(String::as_str).collect();
        Some(OffensiveWords::from_lists(&lists))
    }

    fn learned_words(&mut self, _: &str) -> Option<UserWords> {
        None
    }

    fn keep_learned_words(&mut self, _: &str, _: &mut UserWords, _: bool) {}
}
