use super::*;
use crate::{
    model::{
        ids::{ClipId, MediaId},
        text::words_of,
    },
    state::transcript::TranscriptWord,
};

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

fn rate() -> FrameRate {
    FrameRate::new(25, 1).unwrap()
}

/// Фраза куска `run`. В файле всё стоит там же, где на монтаже.
fn line(run: u32, text: &str, places: &[(f64, f64)]) -> TranscriptLine {
    let words = words_of(text).zip(places).map(|(text, (start, end))| {
        let (start, end) = (seconds(*start), seconds(*end));
        let media = MediaId::from_value(run.into());
        TranscriptWord {
            start,
            end,
            text,
            said: SaidAt { media, start, end },
            cut: None,
        }
    });
    let words: Vec<_> = words.collect();
    TranscriptLine {
        start: seconds(places[0].0),
        end: seconds(places[places.len() - 1].1),
        text: text.to_owned(),
        is_doubtful: false,
        words,
        hums: Vec::new(),
        run: RunId(run),
    }
}

/// Паузы длиннее половины секунды, остаётся 0,2.
fn rules() -> GapRules {
    GapRules {
        shortens_pauses: true,
        longer_than: seconds(0.5),
        leave: seconds(0.2),
        cuts_hums: true,
    }
}

type Gap = (GapKind, f64, f64, f64);

fn gaps(lines: &[TranscriptLine], rules: &GapRules) -> Vec<Gap> {
    let round = |time: Time| (time.as_secs_f64() * 100.0).round() / 100.0;
    let found = FoundGaps::find(lines, &[], rules, rate()).open.into_iter();
    found
        .map(|gap| {
            let cut = (round(gap.cut.start()), round(gap.cut.end()));
            (gap.kind, round(gap.length), cut.0, cut.1)
        })
        .collect()
}

#[test]
fn a_long_pause_loses_its_middle() {
    let lines = [
        line(1, "раз два", &[(1.0, 1.5), (1.9, 2.4)]),
        line(1, "три", &[(4.4, 5.0)]),
    ];
    assert_eq!(gaps(&lines, &rules()), [(GapKind::Pause, 2.0, 2.52, 4.28)]);
    let strict = GapRules {
        longer_than: seconds(0.3),
        leave: Time::ZERO,
        ..rules()
    };
    assert_eq!(
        gaps(&lines, &strict),
        [
            (GapKind::Pause, 0.4, 1.52, 1.88),
            (GapKind::Pause, 2.0, 2.4, 4.4),
        ]
    );
}

/// Боль чужих редакторов: после «удалить все паузы» они находят на том же месте новые.
#[test]
fn a_shortened_pause_is_not_offered_again() {
    for leave in [0.0, 0.1, 0.2, 0.33, 0.5] {
        let rules = GapRules {
            longer_than: Time::ZERO,
            leave: seconds(leave),
            ..rules()
        };
        for pause in [0.6, 0.617, 1.234] {
            let before = line(1, "раз два", &[(1.003, 1.5), (1.5 + pause, 3.0)]);
            let found = FoundGaps::find(&[before], &[], &rules, rate());
            let removed = found.open[0].cut.duration().as_secs_f64();
            assert!(pause - removed >= leave - 1e-6, "{pause} {leave}");
            let next = 1.5 + pause - removed;
            let after = line(1, "раз два", &[(1.003, 1.5), (next, 3.0)]);
            assert_eq!(gaps(&[after], &rules), [], "{pause} {leave}");
        }
    }
}

#[test]
fn silence_between_different_clips_is_not_a_pause() {
    let lines = [
        line(1, "раз", &[(1.0, 2.0)]),
        line(2, "два", &[(9.0, 10.0)]),
    ];
    assert_eq!(gaps(&lines, &rules()), []);
}

#[test]
fn someone_else_speaking_is_not_a_pause() {
    let answer = |start, end| line(2, "ага", &[(start, end)]);
    let question = line(1, "раз два", &[(1.0, 2.0), (6.0, 7.0)]);
    // Ответ делит молчание на две паузы.
    let both = [question.clone(), answer(3.0, 4.0)];
    assert_eq!(
        gaps(&both, &rules()),
        [
            (GapKind::Pause, 1.0, 2.12, 2.88),
            (GapKind::Pause, 2.0, 4.12, 5.88),
        ]
    );
    // Ответ заполнил её целиком.
    assert_eq!(gaps(&[question, answer(1.5, 6.5)], &rules()), []);
}

#[test]
fn a_shared_silence_is_cut_once() {
    let places = [(1.0, 2.0), (4.0, 5.0)];
    let lines = [line(1, "раз два", &places), line(2, "три пять", &places)];
    assert_eq!(gaps(&lines, &rules()).len(), 1);
}

#[test]
fn a_phrase_without_words_is_never_cut() {
    let mut unknown = line(1, "где-то тут", &[(2.0, 5.0)]);
    unknown.words.clear();
    let lines = [
        line(1, "раз", &[(0.0, 1.8)]),
        unknown,
        line(1, "два", &[(7.0, 8.0)]),
    ];
    assert_eq!(gaps(&lines, &rules()), []);
}

#[test]
fn a_hum_leaves_with_the_shorter_pause() {
    let hum = |silence: (f64, f64)| {
        let start = 2.0 + silence.0;
        let next = start + 0.6 + silence.1;
        let mut line = line(1, "раз два", &[(1.0, 2.0), (next, next + 1.0)]);
        line.hums = vec![range(start, start + 0.6)];
        [line]
    };
    // Остаётся более длинная тишина, 0,4 с: поровну у обоих слов, сколько у них есть.
    let found = gaps(&hum((0.4, 0.12)), &rules());
    assert_eq!(found, [(GapKind::Hum, 0.6, 2.28, 3.0)]);
    // Длинная заодно укорачивается, а при выключенных паузах остаётся как была.
    let found = gaps(&hum((1.0, 0.4)), &rules());
    assert_eq!(found, [(GapKind::Hum, 0.6, 2.12, 3.92)]);
    let only_hums = GapRules {
        shortens_pauses: false,
        ..rules()
    };
    let found = gaps(&hum((1.0, 0.4)), &only_hums);
    assert_eq!(found, [(GapKind::Hum, 0.6, 2.6, 3.6)]);
    // Сказано слитно: тишины нет, и оставлять нечего.
    let found = gaps(&hum((0.0, 0.0)), &rules());
    assert_eq!(found, [(GapKind::Hum, 0.6, 2.0, 2.6)]);
}

#[test]
fn a_kept_hum_divides_the_pause() {
    let mut line = line(1, "раз два", &[(1.0, 2.0), (4.0, 5.0)]);
    line.hums = vec![range(3.0, 3.6)];
    let rules = GapRules {
        cuts_hums: false,
        ..rules()
    };
    assert_eq!(gaps(&[line], &rules), [(GapKind::Pause, 1.0, 2.12, 2.88)]);
}

/// Чужую речь поверх запинки вырезать нельзя.
#[test]
fn a_hum_under_another_voice_stays() {
    let mut thinking = line(1, "раз два", &[(1.0, 2.0), (3.0, 4.0)]);
    thinking.hums = vec![range(2.2, 2.8)];
    let lines = [thinking, line(2, "ага", &[(2.4, 2.6)])];
    assert_eq!(gaps(&lines, &rules()), []);
}

#[test]
fn nothing_is_found_when_everything_is_off() {
    let mut line = line(1, "раз два", &[(1.0, 2.0), (6.0, 7.0)]);
    line.hums = vec![range(3.0, 3.6)];
    let off = GapRules {
        shortens_pauses: false,
        cuts_hums: false,
        ..rules()
    };
    assert_eq!(gaps(&[line], &off), []);
}

#[test]
fn a_skipped_place_stays_skipped_after_other_cuts() {
    let lines = |shift: f64| {
        [line(
            1,
            "раз два три",
            &[
                (1.0, 2.0),
                (4.0 - shift, 5.0 - shift),
                (7.0 - shift, 8.0 - shift),
            ],
        )]
    };
    let found = |shift| {
        let mut lines = lines(shift);
        // В файле слова остались на своих местах.
        for (word, original) in lines[0]
            .words
            .iter_mut()
            .zip(self::line(1, "раз два три", &[(1.0, 2.0), (4.0, 5.0), (7.0, 8.0)]).words)
        {
            word.said = original.said;
        }
        FoundGaps::find(&lines, &[], &rules(), rate())
    };
    let before = found(0.0);
    let skipped = HashSet::from([before.open[1].key]);
    let after = found(1.8);
    let chosen: Vec<_> = after.chosen(&skipped).collect();
    assert_eq!(after.open.len(), 1);
    assert!(chosen.is_empty());
}

#[test]
fn silent_cuts_can_be_returned_and_cut_words_are_not_repeated() {
    let clip = ClipId::from_value;
    let missing = |before, to| CutPlace {
        before: clip(before),
        from: Time::ZERO,
        to: seconds(to),
    };
    let mut line = line(1, "раз два три", &[(1.0, 2.0), (3.0, 3.0), (3.0, 4.0)]);
    line.words[1].cut = Some(missing(8, 1.0));
    let seams = [(2.2, missing(7, 1.5)), (3.0, missing(8, 1.0))];
    let seams = seams.map(|(at, missing)| Seam {
        at: seconds(at),
        missing,
    });
    let found = FoundGaps::find(&[line.clone()], &seams, &rules(), rate());
    let [cut] = found.cut[..] else {
        panic!("{:?}", found.cut);
    };
    assert_eq!(cut.after, WordKey::of(&line.words[0]));
    assert_eq!(cut.length(), seconds(1.5));
    assert_eq!(cut.place, missing(7, 1.5));
}
