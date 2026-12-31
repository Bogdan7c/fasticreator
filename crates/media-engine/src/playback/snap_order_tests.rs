//! Заказ на снимки не мешает кадрам, которые снимает: запас остаётся запасом, а на паузе лишний раз ничего не рисуют.
#![allow(clippy::unwrap_used)]
use super::{
    Motion, PictureSources, PlaybackPhase, SourcesChange, Stills, blank_picture, failed_frame,
    session::{Drawn, PictureJob, PictureWork, Session, SoundReadiness},
};
use crate::{
    error::EngineError,
    snaps::{SnapOrder, SnapPoint, SnapRoom},
    test_support::{CANVAS, clip, gpu, range, segment, solid, timeline},
    timeline::{VisualContent, VisualStyle},
};
use std::{
    collections::BTreeSet,
    sync::Arc,
    time::{Duration, Instant},
};

/// Проигрыватель без потоков: кадры «рисует» проверка и считает, сколько у неё попросили.
struct Table {
    session: Session,
    blank: gpu::Texture,
    ordered: Vec<PictureJob>,
}

fn order(points: &[SnapPoint]) -> SnapOrder {
    SnapOrder {
        points: points.iter().copied().collect(),
        clip: None,
        longest_side: 64.try_into().unwrap(),
        most_numbers: 1 << 20,
        room: SnapRoom::of(1 << 20),
        every: 1.try_into().unwrap(),
        turn: 0,
        sound: None,
    }
}

fn sources(snaps: Option<SnapOrder>) -> PictureSources {
    PictureSources {
        snaps: snaps.map(Arc::new),
        ..PictureSources::default()
    }
}

impl Table {
    fn new() -> Self {
        let content = VisualContent::Media(segment(solid("808080"), 0.0));
        let mut shown = clip(1, content, VisualStyle::default());
        shown.range = range(0.0, 100.0);
        let montage = timeline(vec![vec![shown]]);
        Self {
            session: Session::new(Arc::new(montage), CANVAS),
            blank: blank_picture(&gpu()).unwrap(),
            ordered: Vec::new(),
        }
    }

    /// Рисует всё, что просят прямо сейчас. Отвечает, сколько кадров это было.
    fn draw(&mut self) -> usize {
        let before = self.ordered.len();
        let now = Instant::now();
        while let PictureWork::Render(job) = self.session.picture_work(now) {
            let no_picture = EngineError::Encode("не рисуют".to_owned());
            let picture = failed_frame(&job, &self.blank, no_picture);
            let drawn = Drawn {
                picture,
                finished: now,
            };
            self.session.picture_done(&job, drawn, now);
            self.ordered.push(job);
        }
        self.ordered.len() - before
    }

    fn play(&mut self) {
        let now = Instant::now();
        self.session.play(1.0, now);
        let start = self.session.start_number();
        self.session.sound_ready(start, SoundReadiness::Silent, now);
        assert_eq!(self.draw(), 3, "запас из трёх кадров");
        assert_eq!(self.session.phase(), PlaybackPhase::Playing);
    }

    fn last_is_snapped(&self) -> bool {
        self.ordered.last().unwrap().snaps.is_some()
    }
}

/// Съёмка началась, осталась ради звука и кончилась — а проигрывание этого не заметило: ни кадр, ни звук заново не собирали.
#[test]
fn a_change_of_order_keeps_the_frames_that_are_ready() {
    let mut table = Table::new();
    table.play();
    let content = table.session.content_number();
    let steps = [Some(order(&[SnapPoint::Frame])), Some(order(&[])), None];
    for step in steps {
        let change = table.session.draw_from(sources(step));
        assert_eq!(change, SourcesChange::KeepsFrames);
        assert_eq!(table.draw(), 0, "запас выбросили");
    }
    assert_eq!(table.session.content_number(), content);
    // А другое место, откуда берут саму картинку, стоит всего запаса.
    let other = PictureSources {
        stills: Stills::ExactAfter(Duration::from_secs(1)),
        ..sources(None)
    };
    assert_eq!(table.session.draw_from(other), SourcesChange::Redraws);
    assert_eq!(table.draw(), 3);
}

/// На паузе следующего кадра не будет: ради заказа рисуют стоящий, хотя по счёту до него ещё далеко. Снятый заказ и заказ одного
/// звука не рисуют ничего.
#[test]
fn a_still_frame_is_drawn_once_for_an_order_and_never_skipped() {
    let mut table = Table::new();
    assert_eq!(table.draw(), 1);
    assert!(!table.last_is_snapped());
    let rare = SnapOrder {
        every: u32::MAX.try_into().unwrap(),
        ..order(&[SnapPoint::Frame])
    };
    let change = table.session.draw_from(sources(Some(rare.clone())));
    assert_eq!((change, table.draw()), (SourcesChange::Redraws, 1));
    assert!(table.last_is_snapped(), "единственный кадр не сняли");
    // Тот же заказ с новым номером — просьба снять стоящий кадр ещё раз.
    let again = SnapOrder { turn: 1, ..rare };
    let change = table.session.draw_from(sources(Some(again)));
    assert_eq!((change, table.draw()), (SourcesChange::Redraws, 1));
    for quiet in [Some(order(&[])), None] {
        let change = table.session.draw_from(sources(quiet));
        assert_eq!((change, table.draw()), (SourcesChange::KeepsFrames, 0));
    }
}

/// Прореживание касается только проигрывания.
#[test]
fn played_frames_are_thinned_out() {
    let mut table = Table::new();
    let third = SnapOrder {
        every: 3.try_into().unwrap(),
        ..order(&[SnapPoint::Frame])
    };
    let change = PictureSources::default().change_to(&sources(Some(third.clone())), Motion::Plays);
    assert_eq!(change, SourcesChange::KeepsFrames);
    table.session.draw_from(sources(Some(third)));
    table.play();
    let taken: BTreeSet<bool> = table
        .ordered
        .iter()
        .map(|job| {
            let number = job.trace.frame.unwrap().number();
            let is_third = number.is_multiple_of(3);
            assert!(!job.is_playing() || job.snaps.is_some() == is_third);
            is_third
        })
        .collect();
    assert_eq!(taken.len(), 2, "среди трёх подряд третий ровно один");
}
