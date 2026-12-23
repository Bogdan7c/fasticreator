//! Случайный монтаж по тексту: вырезать отрезок, вернуть вырезанное, исправить слово.
use super::{Dice, Window, seconds};
use crate::{
    editor::{EditorAction, EditorCommand},
    model::{
        project::{Clip, CutPlace, GapPolicy, TrackKind},
        speech_fixes::SpeechFix,
        time::{Time, TimeRange},
    },
};

pub(super) fn edit_by_text(window: &mut Window, dice: &mut Dice) -> String {
    let document = window.app().document();
    let rate = document.settings().frame_rate();
    let moment = |dice: &mut Dice, end: f64| {
        let at = seconds(f64::from(dice.between(0.0, end as f32)));
        rate.nearest_frame_start(at)
    };
    let end = document.content_duration().as_secs_f64();
    let sounds = document.tracks().iter();
    let sounds = sounds.filter(|track| track.kind() == TrackKind::Audio);
    let mut spared: Vec<_> = sounds.map(|track| track.id()).collect();
    spared.retain(|_| dice.roll(3) == 0);
    let range = |dice: &mut Dice| {
        let start = moment(dice, end);
        let length = moment(dice, 1.0).max(rate.frame_duration());
        let end = Time::from_ticks(start.ticks() + length.ticks());
        TimeRange::new(start, rate.nearest_frame_start(end)).unwrap()
    };
    // Слово или сразу все паузы: места по порядку и друг на друга не заходят.
    let ranges = |dice: &mut Dice| {
        let mut ranges: Vec<_> = (0..=dice.roll(3)).map(|_| range(dice)).collect();
        ranges.sort_by_key(|range| range.start());
        let mut reached = Time::ZERO;
        ranges.retain(|range| {
            let is_free = range.start() >= reached;
            if is_free {
                reached = range.end();
            }
            is_free
        });
        ranges
    };
    let command = match dice.roll(5) {
        0 | 1 => EditorCommand::RemoveRanges {
            ranges: ranges(dice),
            gap: GapPolicy::Close,
            spared,
        },
        2 | 3 => {
            let clips = document.tracks().iter().flat_map(|track| {
                let pairs = track.clips().windows(2);
                pairs.filter(|pair| pair[0].cut_before(&pair[1]) > Some(Time::ZERO))
            });
            let cut: Vec<_> = clips.map(|pair| Clip::id(&pair[0])).collect();
            if cut.is_empty() {
                return "restore: nothing is cut".to_owned();
            }
            let inner = moment(dice, 0.5);
            let from = dice.pick(&[Time::ZERO, inner]);
            let after = from.ticks() + rate.frame_duration().ticks();
            let to = dice.pick(&[
                seconds(1000.0),
                rate.nearest_frame_start(Time::from_ticks(after)),
            ]);
            let count = 1 + dice.roll(cut.len());
            let places = cut.into_iter().take(count);
            let places = places.map(|before| CutPlace { before, from, to });
            EditorCommand::RestoreCuts {
                places: places.collect(),
                spared,
            }
        }
        _ => {
            let media = document.media_sources()[0].id();
            let start = moment(dice, 7.0);
            let length = seconds(f64::from(dice.between(0.05, 2.0)));
            let end = Time::from_ticks(start.ticks() + length.ticks());
            let text = dice.pick(&["слово", "два слова", "é 👨‍👩‍👧 да"]);
            let Some(fix) = SpeechFix::new(start, end, text) else {
                return "fix: nothing".to_owned();
            };
            EditorCommand::FixSpeech {
                media,
                fix,
                heard: range(dice),
            }
        }
    };
    let told = format!("{command:?}");
    window
        .app()
        .apply_actions(vec![EditorAction::Command(command)]);
    window.settle();
    told
}
