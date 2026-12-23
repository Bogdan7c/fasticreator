//! Буквы текста и оценки сети → место каждого слова.
//!
//! Перебираются все способы разложить буквы по рядам, от первого ряда до последнего, и берётся
//! самый вероятный (алгоритм Витерби). Числа ниже подобраны на записях, где границы слов
//! проставлены заранее: средняя ошибка на них — 21 мс.
use super::{HOP, letters::Sounds};
use crate::speech::RATE;
use std::ops::Range;

/// Чем платит ряд, в котором слышно не то, что в тексте: Whisper пропускает «эээ» и оговорки, и
/// соседние слова не должны на них растягиваться. Логарифм вероятности.
const SKIPPED: f32 = 4.0;
/// Чем платит ряд слова, про которое неизвестно, как оно звучит. Меньше, чем за пропуск: иначе
/// такое слово сжалось бы до одного ряда.
const UNKNOWN: f32 = 0.2;
/// Сеть отмечает букву одним рядом, ближе к её середине: слово начинается раньше первой отметки
/// и кончается позже последней. Секунды.
const LEAD: f32 = 0.05;
const TAIL: f32 = 0.1;
/// Слова ближе этого друг к другу сказаны слитно: граница посередине. Секунды.
const TOGETHER: f32 = 0.3;
const ROW_SECONDS: f32 = HOP as f32 / RATE as f32;
/// Так плохо, что этот путь не выберут никогда.
const IMPOSSIBLE: f32 = -1e30;

/// Оценки сети: логарифмы вероятности, ряд за рядом. В ряду сначала «ничего нового», потом
/// граница слов, буквы текста, номер самой вероятной буквы и её оценка.
#[derive(Clone, Copy)]
pub(super) struct Scores<'a> {
    pub(super) numbers: &'a [f32],
    pub(super) width: usize,
}

impl Scores<'_> {
    /// Номер самой вероятной буквы ряда.
    pub(super) const fn best_letter(self, row: &[f32]) -> u32 {
        row[row.len() - 2] as u32
    }
}

/// Чем занят один шаг текста.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Между словами: тишина, граница или то, чего в тексте нет.
    Gap,
    /// Между буквами слова ничего нового.
    Pause,
    /// Буква слова, номер столбца оценок.
    Letter { word: usize, column: usize },
    /// Слово, которое звучит неизвестно как.
    Anything { word: usize },
}

impl Step {
    fn score(self, row: &[f32]) -> f32 {
        let best = row[row.len() - 1];
        match self {
            Self::Gap => row[0].max(row[1]).max(best - SKIPPED),
            Self::Pause => row[0],
            Self::Letter { column, .. } => row[column],
            Self::Anything { .. } => best - UNKNOWN,
        }
    }

    const fn word(self) -> Option<usize> {
        match self {
            Self::Letter { word, .. } | Self::Anything { word } => Some(word),
            Self::Gap | Self::Pause => None,
        }
    }
}

struct Plan {
    steps: Vec<Step>,
    /// Шаг можно пропустить.
    is_optional: Vec<bool>,
}

impl Plan {
    fn new(words: &[Sounds], wanted: &[u32]) -> Self {
        let mut plan = Self {
            steps: Vec::new(),
            is_optional: Vec::new(),
        };
        plan.push(Step::Gap, true);
        for (word, sounds) in words.iter().enumerate() {
            if word > 0 {
                plan.push(Step::Gap, false);
            }
            let letters = match sounds {
                Sounds::Letters(letters) => letters,
                Sounds::Anything => {
                    plan.push(Step::Anything { word }, false);
                    continue;
                }
            };
            for (place, letter) in letters.iter().enumerate() {
                if place > 0 {
                    // Две одинаковые буквы подряд без паузы слились бы в одну.
                    plan.push(Step::Pause, letters[place - 1] != *letter);
                }
                let column = wanted.iter().position(|wanted| wanted == letter);
                let step = column.map_or(Step::Anything { word }, |column| Step::Letter {
                    word,
                    column,
                });
                plan.push(step, false);
            }
        }
        plan.push(Step::Gap, true);
        plan
    }

    fn push(&mut self, step: Step, is_optional: bool) {
        self.steps.push(step);
        self.is_optional.push(is_optional);
    }
}

/// Места слов в секундах. `None`: слов больше, чем уместилось бы в этот звук, — текст не от него.
pub(super) fn place(
    words: &[Sounds],
    wanted: &[u32],
    scores: Scores<'_>,
) -> Option<Vec<Range<f32>>> {
    if words.is_empty() {
        return Some(Vec::new());
    }
    let plan = Plan::new(words, wanted);
    let path = best_path(&plan, scores)?;
    let mut rows: Vec<Option<Range<usize>>> = vec![None; words.len()];
    for (row, step) in path.into_iter().enumerate() {
        if let Some(word) = plan.steps[step].word() {
            let start = rows[word].as_ref().map_or(row, |rows| rows.start);
            rows[word] = Some(start..row + 1);
        }
    }
    // Каждое слово обязано занять хоть один ряд, поэтому пустых здесь не бывает.
    let rows: Vec<_> = rows.into_iter().collect::<Option<_>>()?;
    Some(spread(&rows))
}

/// Самый вероятный путь: номер шага для каждого ряда.
fn best_path(plan: &Plan, scores: Scores<'_>) -> Option<Vec<usize>> {
    let count = plan.steps.len();
    let mut totals = vec![IMPOSSIBLE; count];
    let mut next = totals.clone();
    // На сколько шагов назад лежит лучший предыдущий.
    let mut backs = Vec::with_capacity(scores.numbers.len() / scores.width * count);
    for (number, row) in scores.numbers.chunks_exact(scores.width).enumerate() {
        for (step, kind) in plan.steps.iter().enumerate() {
            let (total, back) = if number == 0 {
                // Начать можно с первого слова или с тишины перед ним.
                (if step < 2 { 0.0 } else { IMPOSSIBLE }, 0)
            } else {
                let mut best = (totals[step], 0);
                if step >= 1 && totals[step - 1] > best.0 {
                    best = (totals[step - 1], 1);
                }
                if step >= 2 && plan.is_optional[step - 1] && totals[step - 2] > best.0 {
                    best = (totals[step - 2], 2);
                }
                best
            };
            next[step] = total + kind.score(row);
            backs.push(back as u8);
        }
        std::mem::swap(&mut totals, &mut next);
    }
    // Кончить можно последним словом или тишиной после него.
    let mut step = if totals[count - 1] > totals[count - 2] {
        count - 1
    } else {
        count - 2
    };
    // Невозможное число могло немного подрасти, но до настоящих ему далеко.
    if totals[step] < IMPOSSIBLE / 2.0 {
        return None;
    }
    let mut path: Vec<usize> = backs
        .chunks_exact(count)
        .rev()
        .map(|backs| {
            let here = step;
            step -= usize::from(backs[here]);
            here
        })
        .collect();
    path.reverse();
    Some(path)
}

/// Ряды отметок → секунды: слово шире своих отметок, но на соседа не залезает.
fn spread(rows: &[Range<usize>]) -> Vec<Range<f32>> {
    let seconds = |row: usize| row as f32 * ROW_SECONDS;
    // Граница соседних слов: конец первого и начало второго.
    let border = |left: &Range<usize>, right: &Range<usize>| {
        let (end, start) = (seconds(left.end), seconds(right.start));
        let middle = f32::midpoint(end, start);
        if start - end <= TOGETHER {
            (middle, middle)
        } else {
            (end + TAIL, start - LEAD)
        }
    };
    (0..rows.len())
        .map(|word| {
            let own = &rows[word];
            let start = match word.checked_sub(1) {
                Some(left) => border(&rows[left], own).1,
                None => (seconds(own.start) - LEAD).max(0.0),
            };
            let end = match rows.get(word + 1) {
                Some(right) => border(own, right).0,
                None => seconds(own.end) + TAIL,
            };
            start..end
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Столбцы: пусто, граница, буквы 10 и 11, номер самой вероятной и её оценка.
    const WANTED: [u32; 4] = [0, 1, 10, 11];

    /// Ряды, где уверенно звучит названное: `.` пусто, ` ` граница, `a`, `b`, `?` — чужая буква.
    fn scores(heard: &str) -> Vec<f32> {
        heard
            .chars()
            .flat_map(|heard| {
                let mut row = [-9.0; 6];
                row[5] = -0.1;
                if let Some(column) = ['.', ' ', 'a', 'b'].iter().position(|own| *own == heard) {
                    row[column] = -0.1;
                }
                row
            })
            .collect()
    }

    fn placed(words: &[Sounds], heard: &str) -> Option<Vec<[i32; 2]>> {
        let scores = scores(heard);
        let scores = Scores {
            numbers: &scores,
            width: 6,
        };
        let words = place(words, &WANTED, scores)?;
        let hundredths = |seconds: f32| (seconds * 100.0).round() as i32;
        Some(
            words
                .into_iter()
                .map(|word| [hundredths(word.start), hundredths(word.end)])
                .collect(),
        )
    }

    fn letters(letters: &[u32]) -> Sounds {
        Sounds::Letters(letters.to_vec())
    }

    #[test]
    fn words_stand_where_their_letters_sound() {
        let words = [letters(&[10, 11]), letters(&[11])];
        // Через паузу у каждого слова свой запас, вплотную граница посередине.
        let far = placed(&words, "....a.b....................b....");
        assert_eq!(far.unwrap(), [[3, 24], [49, 66]]);
        let near = placed(&words, "....a.b...b....");
        assert_eq!(near.unwrap(), [[3, 17], [17, 32]]);
    }

    #[test]
    fn a_double_letter_needs_a_pause_between() {
        let words = [letters(&[10, 10])];
        assert_eq!(placed(&words, ".....a..a...").unwrap(), [[5, 28]]);
    }

    #[test]
    fn a_sound_missing_from_the_text_moves_nobody() {
        let words = [letters(&[10]), letters(&[11])];
        let clean = placed(&words, "...a...........................b...");
        let noisy = placed(&words, "...a..........??.?.............b...");
        assert_eq!(noisy, clean);
    }

    #[test]
    fn a_number_takes_the_place_between_its_neighbours() {
        let words = [letters(&[10]), Sounds::Anything, letters(&[11])];
        let words = placed(&words, "...a..... ?..?..? .....b...").unwrap();
        assert_eq!(words, [[1, 14], [14, 40], [40, 58]]);
    }

    #[test]
    fn too_long_a_text_has_no_place() {
        assert_eq!(placed(&[letters(&[10, 11, 10, 11])], "ab"), None);
        assert_eq!(placed(&[], "ab").unwrap(), <[[i32; 2]; 0]>::default());
    }
}
