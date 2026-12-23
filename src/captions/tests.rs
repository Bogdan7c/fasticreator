use super::*;
use crate::model::ids::MediaId;
use crate::state::transcript::{RunId, SaidAt, TranscriptWord};

const WIDE: (u32, u32) = (1920, 1080);
const TALL: (u32, u32) = (1080, 1920);

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Фраза, где каждое слово звучит `pace` секунд без пауз.
/// Откуда слово, субтитрам неважно.
fn said() -> SaidAt {
    SaidAt {
        media: MediaId::from_value(1),
        start: Time::ZERO,
        end: Time::ZERO,
    }
}

fn line(text: &str, start: f64, pace: f64) -> TranscriptLine {
    let words = crate::model::text::words_of(text).enumerate();
    let words: Vec<_> = words
        .map(|(place, text)| TranscriptWord {
            start: seconds(start + pace * place as f64),
            end: seconds(start + pace * (place + 1) as f64),
            text,
            said: said(),
            cut: None,
        })
        .collect();
    TranscriptLine {
        start: seconds(start),
        end: words.last().unwrap().end,
        text: text.to_owned(),
        is_doubtful: false,
        words,
        hums: Vec::new(),
        run: RunId::default(),
    }
}

fn made(lines: &[TranscriptLine], length: CaptionLength, frame: (u32, u32)) -> Vec<Caption> {
    let frame = FrameSize::new(frame.0, frame.1).unwrap();
    let stage = CaptionStage {
        frame,
        rate: FrameRate::whole(50).unwrap(),
        end: seconds(100.0),
    };
    captions(lines, length, &length.fresh_dress(frame), &stage)
}

fn texts(captions: &[Caption]) -> Vec<&str> {
    captions.iter().map(|caption| &*caption.text).collect()
}

fn range(caption: &Caption) -> (f64, f64) {
    let round = |at: Time| (at.as_secs_f64() * 100.0).round() / 100.0;
    (
        round(caption.timeline.start()),
        round(caption.timeline.end()),
    )
}

#[test]
fn a_long_sentence_becomes_even_captions_that_end_on_commas() {
    let text = "Сегодня мы поднимемся на старый маяк, который стоит на краю скалы, \
                и посмотрим, как солнце медленно садится в холодное северное море.";
    let made = made(&[line(text, 0.0, 0.35)], CaptionLength::Phrases, WIDE);
    assert!(made.len() >= 2, "{:?}", texts(&made));
    for caption in &made {
        let lines: Vec<_> = caption.text.lines().collect();
        assert!(lines.len() <= 2, "{lines:?}");
        for line in &lines {
            assert!(line.chars().count() <= 42, "{line}");
            let last = line.split_whitespace().last().unwrap();
            assert!(last.chars().count() > 2, "висит предлог: {line}");
        }
    }
    let ends = made.iter().map(|caption| caption.text.chars().last());
    assert!(ends.into_iter().all(|end| matches!(end, Some(',' | '.'))));
    // Ни одно слово не потерялось и не повторилось.
    let together = texts(&made).join(" ").replace('\n', " ");
    assert_eq!(together, text);
}

#[test]
fn a_new_sentence_and_a_pause_start_a_new_caption() {
    let lines = [
        line(
            "Сегодня очень сильный ветер. Держитесь подальше от края.",
            0.0,
            0.4,
        ),
        line("А вот и вид", 5.0, 0.4),
        line("ради которого мы пришли", 7.5, 0.4),
    ];
    let made = made(&lines, CaptionLength::Phrases, WIDE);
    let expected = [
        "Сегодня очень сильный ветер.",
        "Держитесь подальше от края.",
        "А вот и вид",
        "ради которого мы пришли",
    ];
    assert_eq!(texts(&made), expected);
    // Соседние фразы сменяют друг друга без мигания, а в паузе подпись уходит.
    assert_eq!(range(&made[0]), (0.0, 1.6));
    assert_eq!(range(&made[1]), (1.6, 3.5));
    assert_eq!(range(&made[2]), (5.0, 6.9));
}

#[test]
fn a_very_short_sentence_joins_its_neighbour() {
    let lines = [line("Да. Пошли скорее домой.", 0.0, 0.3)];
    let made = made(&lines, CaptionLength::Phrases, WIDE);
    assert_eq!(texts(&made), ["Да. Пошли скорее домой."]);
}

#[test]
fn vertical_video_gets_a_few_large_words_with_their_times() {
    let lines = [line(
        "вот так выглядит настоящий шторм на северном море",
        1.0,
        0.4,
    )];
    let made = made(&lines, CaptionLength::FewWords, TALL);
    assert!(made.len() >= 3, "{:?}", texts(&made));
    for caption in &made {
        assert!(caption.text.split_whitespace().count() <= 3);
        assert!(!caption.text.contains('\n'), "{:?}", caption.text);
        assert_eq!(caption.words.as_slice()[0].start, Time::ZERO);
    }
    let second = made[1].timeline.start().as_secs_f64();
    let words = made[0].text.split_whitespace().count() as f64;
    assert!((second - (1.0 + 0.4 * words)).abs() < 0.03, "{second}");
}

#[test]
fn a_phrase_without_word_times_is_still_captioned() {
    let mut line = line("слова этой фразы ещё не нашли своего места", 2.0, 0.4);
    line.words.clear();
    let made = made(&[line], CaptionLength::FewWords, WIDE);
    let together = texts(&made).join(" ");
    assert_eq!(together, "слова этой фразы ещё не нашли своего места");
    assert_eq!(range(&made[0]).0, 2.0);
}

#[test]
fn writing_without_spaces_is_not_given_any() {
    let text = "今天我们要爬上古老的灯塔";
    let signs = text.char_indices().map(|(at, sign)| TranscriptWord {
        start: seconds(at as f64 * 0.1),
        end: seconds((at + 3) as f64 * 0.1),
        text: at..at + sign.len_utf8(),
        said: said(),
        cut: None,
    });
    let line = TranscriptLine {
        start: seconds(0.0),
        end: seconds(3.6),
        text: text.to_owned(),
        is_doubtful: false,
        words: signs.collect(),
        hums: Vec::new(),
        run: RunId::default(),
    };
    let made = made(&[line], CaptionLength::Phrases, WIDE);
    assert_eq!(texts(&made), [text]);
}

#[test]
fn two_people_talking_at_once_do_not_get_overlapping_captions() {
    let lines = [
        line("первый говорит долго и спокойно", 0.0, 0.5),
        line("второй перебивает его", 1.0, 0.4),
        line("оба замолчали", 10.0, 0.4),
    ];
    let made = made(&lines, CaptionLength::Phrases, WIDE);
    assert_eq!(made.len(), 3);
    for pair in made.windows(2) {
        assert!(pair[0].timeline.end() <= pair[1].timeline.start());
    }
}

#[test]
fn the_last_caption_leaves_with_the_montage() {
    let frame = FrameSize::new(1920, 1080).unwrap();
    let stage = CaptionStage {
        frame,
        rate: FrameRate::whole(50).unwrap(),
        end: seconds(1.0),
    };
    let length = CaptionLength::Phrases;
    let dress = length.fresh_dress(frame);
    let made = captions(&[line("раз два", 0.0, 0.5)], length, &dress, &stage);
    assert_eq!(range(&made[0]), (0.0, 1.0));
    assert!(captions(&[], length, &dress, &stage).is_empty());
}
