//! Словарь модели: какой номер какому слогу соответствует и какие номера служебные.
use crate::error::{NeuralError, Result};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Deserialize)]
struct TokenizerFile {
    model: Syllables,
    added_tokens: Vec<Added>,
}

#[derive(Deserialize)]
struct Syllables {
    vocab: HashMap<String, u32>,
}

#[derive(Deserialize)]
struct Added {
    id: u32,
    content: String,
}

#[derive(Deserialize)]
struct RulesFile {
    /// Знаки, которые не произносят: ноты, скобки, служебные номера.
    suppress_tokens: Vec<u32>,
    /// С чего текст начинаться не может.
    begin_suppress_tokens: Vec<u32>,
}

/// Словарь.
#[derive(Clone, Debug)]
pub(super) struct Vocabulary {
    /// Байты каждого слога. Одна буква бывает разрезана между соседними слогами.
    syllables: Vec<Box<[u8]>>,
    /// Номер языка и его короткое имя: `ru`.
    languages: BTreeMap<u32, String>,
    pub(super) end: u32,
    pub(super) start: u32,
    pub(super) transcribe: u32,
    pub(super) no_speech: u32,
    /// Первая отметка времени. Дальше они идут подряд с шагом [`super::MARK_SECONDS`].
    pub(super) first_mark: u32,
    pub(super) never: Vec<u32>,
    pub(super) never_first: Vec<u32>,
}

impl Vocabulary {
    /// Читает `tokenizer.json` и `generation_config.json` модели, у которой `size` номеров.
    pub(super) fn read(tokenizer: &[u8], rules: &[u8], size: u32) -> Result<Self> {
        let broken = |error| NeuralError::Weights(format!("словарь: {error}"));
        let tokenizer: TokenizerFile = serde_json::from_slice(tokenizer).map_err(broken)?;
        let rules: RulesFile = serde_json::from_slice(rules).map_err(broken)?;
        let service: HashMap<&str, u32> = tokenizer
            .added_tokens
            .iter()
            .map(|added| (added.content.as_str(), added.id))
            .collect();
        let find = |names: &[&str]| {
            let id = names.iter().find_map(|name| service.get(name).copied());
            id.filter(|id| *id < size)
                .ok_or_else(|| NeuralError::Weights(format!("словарь: нет {names:?}")))
        };
        let start = find(&["<|startoftranscript|>"])?;
        let translate = find(&["<|translate|>"])?;
        let first_mark = find(&["<|notimestamps|>"])? + 1;
        let languages = tokenizer
            .added_tokens
            .iter()
            .filter(|added| (start + 1..translate).contains(&added.id))
            .map(|added| {
                let name = added.content.trim_matches(['<', '|', '>']);
                (added.id, name.to_owned())
            })
            .collect();
        let mut never = rules.suppress_tokens;
        // Эту отметку модель пишет вместо времени, а время нам нужно всегда.
        never.push(first_mark - 1);
        never.retain(|id| *id < size);
        let mut never_first = rules.begin_suppress_tokens;
        never_first.retain(|id| *id < size);
        Ok(Self {
            syllables: syllables(tokenizer.model.vocab, size)?,
            languages,
            end: find(&["<|endoftext|>"])?,
            start,
            transcribe: find(&["<|transcribe|>"])?,
            // У старых моделей тот же номер назывался иначе.
            no_speech: find(&["<|nospeech|>", "<|nocaptions|>"])?,
            first_mark,
            never,
            never_first,
        })
    }

    pub(super) fn language(&self, id: u32) -> &str {
        self.languages.get(&id).map_or("", String::as_str)
    }

    pub(super) fn language_id(&self, name: &str) -> Option<u32> {
        let mut languages = self.languages.iter();
        languages.find_map(|(id, known)| (known == name).then_some(*id))
    }

    pub(super) fn language_ids(&self) -> impl Iterator<Item = u32> {
        self.languages.keys().copied()
    }

    pub(super) const fn is_mark(&self, token: u32) -> bool {
        token >= self.first_mark
    }

    /// Собирает текст из слогов. Служебные номера пропускаются.
    pub(super) fn text(&self, tokens: &[u32]) -> String {
        let bytes: Vec<u8> = tokens
            .iter()
            .filter_map(|token| self.syllables.get(*token as usize))
            .flat_map(|syllable| syllable.iter().copied())
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// В файле каждый байт слога записан печатной буквой; здесь буквы снова становятся байтами.
fn syllables(vocabulary: HashMap<String, u32>, size: u32) -> Result<Vec<Box<[u8]>>> {
    let letters = letters();
    let mut syllables = vec![Box::default(); size as usize];
    for (written, id) in vocabulary {
        let bytes: Option<Vec<u8>> = written
            .chars()
            .map(|letter| letters.get(&letter).copied())
            .collect();
        let place = syllables.get_mut(id as usize);
        let (Some(place), Some(bytes)) = (place, bytes) else {
            return Err(NeuralError::Weights(format!(
                "словарь: непонятный слог {written:?} под номером {id}"
            )));
        };
        *place = bytes.into_boxed_slice();
    }
    Ok(syllables)
}

/// Запись байтов буквами из GPT-2: печатные байты означают сами себя, остальные по порядку
/// получают буквы, начиная с двести пятьдесят шестой.
fn letters() -> HashMap<char, u8> {
    let is_printable = |byte: &u8| matches!(byte, b'!'..=b'~' | 0xA1..=0xAC | 0xAE..=0xFF);
    let same = (0..=u8::MAX).filter(is_printable);
    let moved = (0..=u8::MAX).filter(|byte| !is_printable(byte));
    same.map(|byte| (char::from(byte), byte))
        .chain(('\u{100}'..).zip(moved))
        .collect()
}
