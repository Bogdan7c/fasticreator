//! Когда подпись появляется и уходит.
use super::{CaptionStage, cut::Piece};
use crate::model::{
    project::Caption,
    text::{WordTime, WordTimes},
    time::{TICKS_PER_SECOND, Time, TimeRange},
};

/// Просвет короче этого закрывается: подпись, мигнувшая на миг, раздражает.
const FLICKER: i64 = TICKS_PER_SECOND / 2;
/// Сколько подпись висит после последнего слова.
const LINGER: i64 = TICKS_PER_SECOND * 3 / 10;
/// Меньше этого подпись не показывается, если есть место.
const SHORTEST: i64 = TICKS_PER_SECOND * 8 / 10;
/// Столько остаётся подписи, когда её перебивает другой говорящий.
const INTERRUPTED: i64 = TICKS_PER_SECOND * 4 / 10;

/// Подписи встают на кадры и не накладываются друг на друга.
pub(super) fn timed(pieces: Vec<Piece>, stage: &CaptionStage) -> Vec<Caption> {
    let starts: Vec<i64> = pieces.iter().map(first_moment).collect();
    let mut captions = Vec::with_capacity(pieces.len());
    let mut busy_until = 0;
    for (index, piece) in pieces.into_iter().enumerate() {
        let start = starts[index].max(busy_until);
        let spoken_until = piece.words.last().map_or(start, |(_, _, end)| end.ticks());
        let next = starts.get(index + 1).copied();
        let mut end = match next {
            Some(next) if next - spoken_until < FLICKER => next,
            _ => spoken_until + LINGER,
        };
        end = end.max(start + SHORTEST);
        // Следующая фраза появляется вовремя, но и эту надо успеть увидеть.
        let limit = match next {
            Some(next) => next.max(start + INTERRUPTED),
            None => stage.end.ticks().max(spoken_until),
        };
        end = end.min(limit);
        busy_until = end.max(start);
        let on_frame = |ticks| stage.rate.nearest_frame_start(Time::from_ticks(ticks));
        // Подпись короче кадра не увидит никто: её слова прозвучали под чужой фразой.
        let Ok(timeline) = TimeRange::new(on_frame(start), on_frame(end)) else {
            continue;
        };
        captions.push(caption(piece, timeline));
    }
    captions
}

fn first_moment(piece: &Piece) -> i64 {
    piece
        .words
        .first()
        .map_or(0, |(_, start, _)| start.ticks().max(0))
}

fn caption(piece: Piece, timeline: TimeRange) -> Caption {
    // Время слов считается от начала подписи.
    let local = |at: Time| Time::from_ticks(at.ticks() - timeline.start().ticks());
    let words = piece.words.into_iter().map(|(text, start, end)| WordTime {
        text,
        start: local(start),
        end: local(end.max(start)),
    });
    let words = WordTimes::restore(words.collect(), &piece.text);
    debug_assert!(words.is_some(), "слова собраны вместе с текстом");
    Caption {
        words: words.unwrap_or_default(),
        text: piece.text,
        timeline,
    }
}
