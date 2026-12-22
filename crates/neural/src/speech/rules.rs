//! Какой слог написать следующим. Правила те же, что в исходной программе OpenAI
//! (`whisper/decoding.py`): отметки времени ходят парами и не идут назад, непроизносимое
//! не пишется.
use super::vocabulary::Vocabulary;

/// Первая фраза начинается не позже, чем через секунду: иначе модель любит пропускать начало.
const LATEST_START: u32 = 50;

/// Выбранный слог и логарифм его вероятности.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Choice {
    pub(super) token: u32,
    pub(super) likelihood: f32,
}

/// Случайные числа для повторных попыток. Начало задаётся снаружи, поэтому одна и та же запись
/// всегда даёт один и тот же текст.
#[derive(Clone, Debug)]
pub(super) struct Chance(u64);

impl Chance {
    pub(super) const fn new(seed: u64) -> Self {
        // Ноль этот генератор не покидает никогда.
        Self(seed | 1)
    }

    /// От нуля до единицы.
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Убирает то, чего сейчас писать нельзя. `last_mark` — отметка, на которой кончается звук.
pub(super) fn forbid(scores: &mut [f32], written: &[u32], vocabulary: &Vocabulary, last_mark: u32) {
    const NEVER: f32 = f32::NEG_INFINITY;
    let marks = vocabulary.first_mark as usize;
    let end = vocabulary.end as usize;
    for token in &vocabulary.never {
        scores[*token as usize] = NEVER;
    }
    let past_the_sound = (last_mark as usize + 1).min(scores.len());
    scores[past_the_sound..].fill(NEVER);
    let is_mark = |token: Option<&u32>| token.is_some_and(|token| vocabulary.is_mark(*token));
    let Some(last) = written.last() else {
        for token in &vocabulary.never_first {
            scores[*token as usize] = NEVER;
        }
        // Текст всегда начинается с отметки времени.
        scores[..marks].fill(NEVER);
        let late = (marks + LATEST_START as usize + 1).min(scores.len());
        scores[late..].fill(NEVER);
        return;
    };
    let after_mark = is_mark(Some(last));
    let before = written.len().checked_sub(2).map(|index| &written[index]);
    let after_pair = after_mark && (before.is_none() || is_mark(before));
    if after_pair {
        // Конец прошлой фразы и начало новой уже есть, дальше только слова.
        scores[marks..].fill(NEVER);
    } else if after_mark {
        // Фраза закрыта: либо начало следующей, либо конец текста.
        scores[..end].fill(NEVER);
    }
    if let Some(mark) = written
        .iter()
        .rev()
        .find(|token| vocabulary.is_mark(**token))
    {
        // Новая фраза может начаться ровно там, где кончилась прошлая, но пустой быть не может.
        let allowed = *mark as usize + usize::from(!after_mark || after_pair);
        scores[marks..allowed.min(past_the_sound)].fill(NEVER);
    }
}

/// Выбирает слог. При нулевой `heat` берёт самый вероятный, чем она выше, тем смелее пробует
/// остальные.
pub(super) fn choose(
    scores: &mut [f32],
    vocabulary: &Vocabulary,
    heat: f32,
    chance: &mut Chance,
) -> Choice {
    let (text, marks) = scores.split_at(vocabulary.first_mark as usize);
    // Если все отметки вместе вероятнее любого слова, фраза здесь кончилась.
    if log_sum(marks) > highest(text) {
        scores[..vocabulary.first_mark as usize].fill(f32::NEG_INFINITY);
    }
    let token = if heat > 0.0 {
        sample(scores, heat, chance)
    } else {
        most_likely(scores)
    };
    Choice {
        token: token as u32,
        likelihood: scores[token] - log_sum(scores),
    }
}

/// Доля вероятности, которая досталась одному номеру.
pub(super) fn probability(scores: &[f32], token: u32) -> f32 {
    (scores[token as usize] - log_sum(scores)).exp()
}

fn highest(scores: &[f32]) -> f32 {
    scores.iter().copied().fold(f32::NEG_INFINITY, f32::max)
}

fn most_likely(scores: &[f32]) -> usize {
    let best = scores.iter().enumerate();
    best.max_by(|(_, one), (_, other)| one.total_cmp(other))
        .map_or(0, |(token, _)| token)
}

/// Логарифм суммы экспонент. Наибольшее вынесено за скобку, чтобы экспонента не переполнилась.
fn log_sum(scores: &[f32]) -> f32 {
    let top = highest(scores);
    if top == f32::NEG_INFINITY {
        return top;
    }
    top + scores
        .iter()
        .map(|score| (score - top).exp())
        .sum::<f32>()
        .ln()
}

fn sample(scores: &[f32], heat: f32, chance: &mut Chance) -> usize {
    let top = highest(scores);
    let share = |score: &f32| ((score - top) / heat).exp();
    let mut left = chance.next() * scores.iter().map(share).sum::<f32>();
    for (token, score) in scores.iter().enumerate() {
        left -= share(score);
        if left < 0.0 {
            return token;
        }
    }
    // Сюда приводит только округление: сумма кончилась на волос раньше.
    most_likely(scores)
}
