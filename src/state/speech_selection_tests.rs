use super::*;
use crate::model::{ids::ClipId, text::words_of};
use crate::state::transcript::RunId;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn clip() -> ClipId {
    ClipId::from_value(7)
}

/// Фраза из слов с их краями в секундах. В файле всё стоит там же, где на монтаже.
fn line(text: &str, places: &[(f64, f64)]) -> TranscriptLine {
    let words = words_of(text).zip(places).map(|(text, (start, end))| {
        let (start, end) = (seconds(*start), seconds(*end));
        TranscriptWord {
            start,
            end,
            text,
            said: SaidAt {
                media: MediaId::from_value(1),
                start,
                end,
            },
            cut: None,
        }
    });
    let words: Vec<_> = words.collect();
    TranscriptLine {
        start: words[0].start,
        end: words.last().unwrap().end,
        text: text.to_owned(),
        is_doubtful: false,
        words,
        hums: Vec::new(),
        run: RunId::default(),
    }
}

fn cut(line: &mut TranscriptLine, word: usize, from: f64, to: f64) {
    line.words[word].cut = Some(CutPlace {
        before: clip(),
        from: seconds(from),
        to: seconds(to),
    });
}

fn selected(lines: &[TranscriptLine], from: WordPlace, to: WordPlace) -> SelectedWords<'_> {
    let key = |(row, word): WordPlace| WordKey::of(&lines[row].words[word]);
    let span = WordSpan {
        anchor: key(from),
        head: key(to),
    };
    SelectedWords::find(lines, span).unwrap()
}

fn cut_of(lines: &[TranscriptLine], from: WordPlace, to: WordPlace) -> (f64, f64) {
    let rate = FrameRate::new(25, 1).unwrap();
    let range = selected(lines, from, to).cut_range(rate, seconds(60.0));
    let range = range.unwrap();
    (range.start().as_secs_f64(), range.end().as_secs_f64())
}

#[test]
fn the_longer_pause_stays_and_the_shorter_leaves_with_the_words() {
    // Паузы: 0,2 с перед «два» и 0,8 с после; между «три» и «четыре» — 0,08 с.
    let places = [(1.0, 2.0), (2.2, 3.0), (3.8, 4.0), (4.08, 5.0)];
    let lines = [line("раз два три четыре", &places)];
    // Осталось 0,8 с тишины: 0,04 до шва и 0,76 после.
    assert_eq!(cut_of(&lines, (0, 1), (0, 1)), (2.04, 3.04));
    // Слева длиннее: уходит пауза справа.
    assert_eq!(cut_of(&lines, (0, 2), (0, 2)), (3.76, 4.04));
    // Направление выделения ничего не меняет.
    assert_eq!(
        cut_of(&lines, (0, 2), (0, 1)),
        cut_of(&lines, (0, 1), (0, 2))
    );
}

/// Вырезая реплику, нельзя прихватить сцену без слов рядом с ней.
#[test]
fn a_long_silence_is_not_a_pause() {
    let lines = [
        line("раз", &[(1.0, 2.0)]),
        line("два", &[(10.0, 11.0)]),
        line("три", &[(16.0, 17.0)]),
    ];
    assert_eq!(cut_of(&lines, (1, 0), (1, 0)), (9.96, 11.04));
    // Последнее слово: справа только конец монтажа.
    assert_eq!(cut_of(&lines, (2, 0), (2, 0)), (15.96, 17.04));
}

#[test]
fn a_word_without_silence_around_does_not_touch_its_neighbours() {
    let lines = [line("э я ты", &[(1.0, 1.01), (1.01, 2.0), (2.0, 3.0)])];
    assert_eq!(cut_of(&lines, (0, 1), (0, 1)), (1.0, 2.0));
    // Короче кадра не вырезать.
    let (start, end) = cut_of(&lines, (0, 0), (0, 0));
    assert!((end - start - 0.04).abs() < 1e-6);
    // Фраза без времени слов тоже занимает своё место.
    let mut wordless = line("давно", &[(3.0, 5.0)]);
    wordless.words.clear();
    let lines = [line("раз два", &[(1.0, 2.0), (2.48, 3.0)]), wordless];
    assert_eq!(cut_of(&lines, (0, 1), (0, 1)), (2.48, 3.0));
}

#[test]
fn cut_words_come_back_with_half_of_the_pauses() {
    let mut said = line("раз два три четыре", &[(0.0, 1.0); 4]);
    for (place, word) in said.words.iter_mut().enumerate() {
        word.said.start = seconds(place as f64);
        word.said.end = seconds(place as f64 + 0.5);
        word.start = seconds(if place == 0 { 0.0 } else { 1.0 });
    }
    cut(&mut said, 1, 0.2, 1.0);
    cut(&mut said, 2, 1.4, 2.0);
    let lines = [said];
    let rate = FrameRate::new(25, 1).unwrap();
    let places = |from, to| selected(&lines, (0, from), (0, to)).cut_places(rate);
    let first = places(1, 1);
    assert_eq!(first[0].from, Time::ZERO);
    assert_eq!(first[0].to, seconds(1.2));
    let second = places(2, 2);
    assert_eq!(second[0].from, seconds(1.2));
    assert!(second[0].to > seconds(1000.0), "до самого шва");
    // Оба слова и звучащие вокруг них — одно место.
    let all = places(0, 3);
    assert_eq!(all.len(), 1);
    assert_eq!((all[0].from, all[0].before), (Time::ZERO, clip()));
    // Щелчок по вычеркнутому берёт весь вырезанный кусок, по звучащему — одно слово.
    let piece = piece_of(&lines[0], 2).unwrap();
    assert_eq!(piece.anchor, WordKey::of(&lines[0].words[1]));
    assert_eq!(piece.head, WordKey::of(&lines[0].words[2]));
    let alone = piece_of(&lines[0], 3).unwrap();
    assert_eq!(alone, WordSpan::single(WordKey::of(&lines[0].words[3])));
}

#[test]
fn only_words_heard_in_a_row_can_be_corrected() {
    let mut lines = [
        line(
            "меня завут аня, да",
            &[(1.0, 2.0), (2.0, 3.0), (3.0, 4.0), (4.0, 5.0)],
        ),
        line("нет", &[(6.0, 7.0)]),
    ];
    let words = selected(&lines, (0, 1), (0, 2)).correctable().unwrap();
    assert_eq!(words.text, "завут аня,");
    assert_eq!((words.start, words.end), (seconds(2.0), seconds(4.0)));
    assert!(selected(&lines, (0, 3), (1, 0)).correctable().is_none());
    cut(&mut lines[0], 2, 0.0, 1.0);
    assert!(selected(&lines, (0, 1), (0, 2)).correctable().is_none());
}

#[test]
fn a_word_that_is_gone_is_not_selected() {
    let lines = [line("раз два", &[(1.0, 2.0), (2.0, 3.0)])];
    let mut selection = SpeechSelection::default();
    assert!(selection.words(&lines).is_none());
    selection.correct();
    assert!(!selection.is_correcting(), "исправлять нечего");
    selection.select(WordSpan::single(WordKey::of(&lines[0].words[1])));
    assert_eq!(selection.words(&lines).unwrap().iter().count(), 1);
    assert!(selection.words(&lines[..0]).is_none());
    selection.clear();
    assert!(selection.words(&lines).is_none());
}
