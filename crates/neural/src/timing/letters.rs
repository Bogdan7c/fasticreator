//! Текст → слова и буквы, которые знает сеть.
use crate::error::{NeuralError, Result};
use std::{collections::HashMap, ops::Range};

/// Номера букв в ответах сети.
pub(super) struct Letters {
    numbers: HashMap<char, u32>,
    /// «Ничего нового не прозвучало».
    pub(super) blank: u32,
    /// Граница слов.
    pub(super) space: u32,
}

/// Как слово звучит.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Sounds {
    /// Буквами с этими номерами.
    Letters(Vec<u32>),
    /// Неизвестно: в тексте цифры или незнакомое письмо. Место такого слова видно по соседям.
    Anything,
}

/// Слово текста.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Spelled {
    /// Какие байты текста оно занимает.
    pub(super) text: Range<usize>,
    pub(super) sounds: Sounds,
}

impl Letters {
    pub(super) fn read(file: &[u8]) -> Result<Self> {
        let names: HashMap<String, u32> = serde_json::from_slice(file)
            .map_err(|error| NeuralError::Weights(format!("буквы: {error}")))?;
        let find = |name: &str| {
            let number = names.get(name).copied();
            number.ok_or_else(|| NeuralError::Weights(format!("среди букв нет {name}")))
        };
        let (blank, space) = (find("<pad>")?, find("|")?);
        let single = |name: &str| {
            let mut letters = name.chars();
            letters.next().filter(|_| letters.next().is_none())
        };
        let numbers = names
            .iter()
            .filter_map(|(name, number)| Some((single(name)?, *number)))
            .filter(|(_, number)| *number != blank && *number != space)
            .collect();
        Ok(Self {
            numbers,
            blank,
            space,
        })
    }

    /// Делит текст на слова. Знаки препинания остаются при своём слове.
    pub(super) fn spell(&self, text: &str) -> Vec<Spelled> {
        let mut words: Vec<Range<usize>> = Vec::new();
        let mut is_new = true;
        // Знаки до первого слова.
        let mut lead = None;
        for (at, letter) in text.char_indices() {
            let end = at + letter.len_utf8();
            if letter.is_whitespace() {
                is_new = true;
                continue;
            }
            if !letter.is_alphanumeric() && is_new {
                // Отдельно стоящее тире и закрывающая кавычка — хвост прошлого слова, открывающая —
                // начало следующего. Различает их пробел после знака.
                let is_alone = text[end..].chars().next().is_none_or(char::is_whitespace);
                match words.last_mut().filter(|_| is_alone) {
                    Some(word) => word.end = end,
                    None => {
                        lead.get_or_insert(at);
                    }
                }
                continue;
            }
            match words.last_mut() {
                Some(word) if !is_new && !stands_alone(letter) => word.end = end,
                _ => words.push(lead.take().unwrap_or(at)..end),
            }
            is_new = false;
        }
        words
            .into_iter()
            .map(|word| Spelled {
                sounds: self.sounds(&text[word.clone()]),
                text: word,
            })
            .collect()
    }

    fn sounds(&self, word: &str) -> Sounds {
        if word.chars().any(char::is_numeric) {
            return Sounds::Anything;
        }
        let letters: Vec<u32> = word
            .trim_matches(is_sign)
            .chars()
            .flat_map(char::to_lowercase)
            .map(plain)
            .filter(|letter| !is_sign(*letter) || matches!(letter, '\'' | '-'))
            .filter_map(|letter| self.numbers.get(&letter).copied())
            .collect();
        if letters.is_empty() {
            Sounds::Anything
        } else {
            Sounds::Letters(letters)
        }
    }
}

/// Апострофы и дефисы пишут по-разному, а сеть знает по одному.
const fn plain(letter: char) -> char {
    match letter {
        '’' | '‘' | 'ʼ' | '`' | '´' => '\'',
        '‐' | '‑' => '-',
        other => other,
    }
}

/// Знак препинания. Значки, которые в индийском и арабском письме меняют звук буквы, к ним не
/// относятся.
const fn is_sign(letter: char) -> bool {
    letter.is_ascii_punctuation()
        || matches!(letter, '\u{a1}'..='\u{bf}' | '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205e}' | '\u{3000}'..='\u{303f}')
}

/// Китайское и японское письмо обходится без пробелов: каждый знак там сам себе слово.
const fn stands_alone(letter: char) -> bool {
    matches!(letter, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letters() -> Letters {
        let names = ["<pad>", "|", "п", "я", "т", "ь", "'", "-", "а", "二", "人"];
        let numbers: HashMap<_, _> = names.iter().zip(0..).collect();
        Letters::read(&serde_json::to_vec(&numbers).unwrap()).unwrap()
    }

    fn words(text: &str) -> Vec<(&str, Option<usize>)> {
        let words = letters().spell(text);
        let length = |sounds| match sounds {
            Sounds::Letters(letters) => Some(letters.len()),
            Sounds::Anything => None,
        };
        words
            .into_iter()
            .map(|word| (&text[word.text], length(word.sounds)))
            .collect()
    }

    #[test]
    fn punctuation_stays_with_its_word() {
        assert_eq!(
            words("— «Пять», пят’я — та-та!  а …"),
            [
                ("— «Пять»,", Some(4)),
                ("пят’я —", Some(5)),
                ("та-та!", Some(5)),
                ("а …", Some(1)),
            ]
        );
    }

    #[test]
    fn digits_and_foreign_letters_sound_like_anything() {
        assert_eq!(
            words("пять 2024 5-я ひ %"),
            [
                ("пять", Some(4)),
                ("2024", None),
                ("5-я", None),
                ("ひ %", None)
            ]
        );
    }

    #[test]
    fn signs_without_spaces_are_separate_words() {
        assert_eq!(words("二人。"), [("二", Some(1)), ("人。", Some(1))]);
        assert_eq!(words(" … "), []);
    }

    #[test]
    fn a_wrong_file_is_an_error() {
        assert!(Letters::read(b"{\"a\": 1}").is_err());
        assert!(Letters::read(b"nonsense").is_err());
    }
}
