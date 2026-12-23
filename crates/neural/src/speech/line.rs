//! Текст одного куска звука, пока он пишется: слоги, попытки и проверка, не бред ли вышел.
use super::{
    MARK_SECONDS,
    model::TOKENS,
    rules::{self, Chance},
    run::Written,
    vocabulary::Vocabulary,
};
use crate::timing::Word;
use std::ops::Range;

/// Насколько смело выбираются слоги в каждой следующей попытке.
const HEATS: [f32; 6] = [0.0, 0.2, 0.4, 0.6, 0.8, 1.0];
/// Текст ходит по кругу, если одно и то же подряд повторилось столько раз и заняло столько
/// слогов. Короткое «да, да, да, да» под это не попадает.
///
/// Исходная программа судит по тому, во сколько раз сжимается текст, но кириллица сжимается
/// сильнее латиницы, а человек может честно сказать одну фразу дважды.
const LOOP_TURNS: usize = 4;
const LOOP_LENGTH: usize = 32;
/// Средний логарифм вероятности слога, ниже которого модель скорее гадала.
const GUESSING: f32 = -1.0;
/// Вероятность тишины, при которой догадки не нужны.
const SILENCE: f32 = 0.6;
/// С такой уверенностью язык куска принимается без оглядки на соседей.
const SURE_LANGUAGE: f32 = 0.5;

/// Фраза и её место от начала куска, в секундах.
#[derive(Clone, Debug, PartialEq)]
pub struct Phrase {
    pub seconds: Range<f32>,
    pub text: String,
    /// Слова по порядку. Пусто, если их не искали или не нашли.
    pub words: Vec<Word>,
}

impl Phrase {
    /// Отметки самой модели приблизительны: когда слова найдены, фраза длится от первого до
    /// последнего.
    pub(super) fn set_words(&mut self, words: Vec<Word>) {
        if let (Some(first), Some(last)) = (words.first(), words.last()) {
            self.seconds = first.seconds.start..last.seconds.end;
        }
        self.words = words;
    }
}

/// Что сказано в куске звука.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    /// Короткое имя языка: `ru`.
    pub language: String,
    pub phrases: Vec<Phrase>,
    /// Голос между словами, которого нет в тексте: «эээ». Секунды от начала куска.
    pub hums: Vec<Range<f32>>,
    /// Модель гадала: текст стоит показать, но проверить.
    pub is_doubtful: bool,
}

/// Текст в работе.
pub(super) struct Line {
    /// Служебное начало: начало, язык, задание. Язык неизвестен, пока модель его не услышит.
    language: Option<u32>,
    written: Vec<u32>,
    /// Сколько слогов вместе со служебными уже прочитал декодер.
    place: u32,
    attempt: usize,
    /// Сумма логарифмов вероятности написанного.
    likelihood: f32,
    silence: f32,
    /// Отметка, на которой кончается звук.
    last_mark: u32,
    chance: Chance,
}

/// Служебных слогов перед текстом.
const PROMPT: u32 = 3;

impl Line {
    pub(super) const fn new(language: Option<u32>, last_mark: u32) -> Self {
        Self {
            language,
            written: Vec::new(),
            place: 0,
            attempt: 0,
            likelihood: 0.0,
            silence: 0.0,
            last_mark,
            chance: Chance::new(0x9E37_79B9_7F4A_7C15),
        }
    }

    pub(super) const fn language(&self) -> Option<u32> {
        self.language
    }

    /// Что декодер должен прочитать сейчас.
    pub(super) fn next(&self, vocabulary: &Vocabulary) -> Written {
        let token = match self.place {
            0 => Some(vocabulary.start),
            1 => self.language,
            2 => Some(vocabulary.transcribe),
            _ => self.written.last().copied(),
        };
        Written {
            // Язык и последний слог к своему месту всегда известны.
            token: token.unwrap_or(vocabulary.start),
            place: self.place,
        }
    }

    /// Принимает оценки следующего слога. `usual` — язык соседних кусков. Ответ появляется,
    /// когда текст дописан.
    pub(super) fn accept(
        &mut self,
        scores: &mut [f32],
        vocabulary: &Vocabulary,
        usual: Option<u32>,
    ) -> Option<Heard> {
        let read = self.place;
        self.place += 1;
        if read == 0 {
            self.silence = rules::probability(scores, vocabulary.no_speech);
            if self.language.is_none() {
                self.language = hear_language(scores, vocabulary, usual);
            }
        }
        if read + 1 < PROMPT {
            return None;
        }
        rules::forbid(scores, &self.written, vocabulary, self.last_mark);
        let heat = HEATS[self.attempt];
        let choice = rules::choose(scores, vocabulary, heat, &mut self.chance);
        self.likelihood += choice.likelihood;
        let is_finished = choice.token == vocabulary.end;
        if !is_finished {
            self.written.push(choice.token);
        }
        let is_looping = self.is_looping(vocabulary);
        if is_finished || is_looping || self.place >= TOKENS {
            self.finish(vocabulary, is_looping)
        } else {
            None
        }
    }

    fn finish(&mut self, vocabulary: &Vocabulary, is_looping: bool) -> Option<Heard> {
        let language = self.language.map_or("", |id| vocabulary.language(id));
        let is_guess = self.likelihood / (self.written.len() + 1) as f32 <= GUESSING;
        if is_guess && self.silence > SILENCE {
            return Some(Heard {
                language: language.to_owned(),
                ..Heard::default()
            });
        }
        let is_doubtful = is_guess || is_looping;
        if is_doubtful && self.attempt + 1 < HEATS.len() {
            // Звук уже услышан, поэтому новая попытка — это только написать заново.
            self.attempt += 1;
            self.written.clear();
            self.place = 0;
            self.likelihood = 0.0;
            return None;
        }
        Some(Heard {
            hums: Vec::new(),
            language: language.to_owned(),
            phrases: self.phrases(vocabulary),
            is_doubtful,
        })
    }

    /// Повторяется ли конец текста раз за разом. Отметки времени не в счёт: они растут и тогда,
    /// когда слова стоят на месте.
    fn is_looping(&self, vocabulary: &Vocabulary) -> bool {
        let is_word = |token: &&u32| !vocabulary.is_mark(**token);
        let words: Vec<u32> = self.written.iter().filter(is_word).copied().collect();
        (1..=words.len() / LOOP_TURNS).any(|turn| {
            let length = (turn * LOOP_TURNS).max(LOOP_LENGTH);
            let tail = &words[words.len().saturating_sub(length)..];
            tail.len() == length && tail[turn..] == tail[..length - turn]
        })
    }

    fn phrases(&self, vocabulary: &Vocabulary) -> Vec<Phrase> {
        let seconds = |mark: u32| (mark - vocabulary.first_mark) as f32 * MARK_SECONDS;
        let mut phrases = Vec::new();
        let mut start = 0.0;
        // Текст без закрывающей отметки длится до конца звука.
        let closed = self.written.iter().chain([&self.last_mark]);
        let mut words = Vec::new();
        for token in closed {
            if !vocabulary.is_mark(*token) {
                words.push(*token);
                continue;
            }
            let end = seconds(*token);
            let text = vocabulary.text(&words).trim().to_owned();
            if !text.is_empty() {
                phrases.push(Phrase {
                    seconds: start..end,
                    text,
                    words: Vec::new(),
                });
            }
            words.clear();
            start = end;
        }
        phrases
    }
}

/// Самый вероятный язык. В коротком или шумном куске модель легко ошибается, поэтому неуверенный
/// ответ уступает языку соседей.
fn hear_language(scores: &[f32], vocabulary: &Vocabulary, usual: Option<u32>) -> Option<u32> {
    let score = |id: &u32| scores[*id as usize];
    let ids = || vocabulary.language_ids();
    let best = ids().max_by(|one, other| score(one).total_cmp(&score(other)))?;
    let total: f32 = ids().map(|id| (score(&id) - score(&best)).exp()).sum();
    if 1.0 / total >= SURE_LANGUAGE {
        return Some(best);
    }
    usual.or(Some(best))
}
