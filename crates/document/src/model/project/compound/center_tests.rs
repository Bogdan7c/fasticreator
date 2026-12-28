use super::*;
use crate::model::{
    keyframe::StyleParameter,
    outside::OutsideValue,
    project::{ClipSpec, LinkPolicy, OutsideEdit, TrackKind},
    shape::{Shape, ShapeKind},
    text::TextEdit,
    time::TimeRange,
};
use property::KnobValue;

/// Графика из звезды и титра правее неё: середина зависит от длины текста.
struct Badge {
    project: Project,
    compound: CompoundId,
    title: ClipId,
    copy: ClipId,
}

impl Badge {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let span = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(4.0).unwrap()).unwrap();
        let mut put = |spec| {
            let track = project.add_track(TrackKind::Text, "");
            project.add_clip(track, spec).unwrap()
        };
        let star = put(ClipSpec::shape(Shape::new(ShapeKind::Star), span));
        let title = put(ClipSpec::text("Title", "Anna Petrovskaya-Vodkina", span));
        let held = TextEdit::Hold(Some(crate::model::pivot::PivotSpot::LEFT));
        project
            .edit_clip_text(title, held, &Knowledge::default())
            .unwrap();
        let folded = project
            .fold_into_compound(
                &[star, title],
                LinkPolicy::PreserveLinks,
                &Knowledge::default(),
            )
            .unwrap();
        project.tie_together(&Knowledge::default());
        let copy = folded.clips[0];
        let mut badge = Self {
            project,
            compound: folded.compound,
            title,
            copy,
        };
        badge.put_pivot(badge.middle());
        badge
    }

    fn put_pivot(&mut self, pivot: MaskVector) {
        self.project
            .set_clip_pivot(self.copy, pivot, Time::ZERO, &Knowledge::default())
            .unwrap();
    }

    fn middle(&self) -> MaskVector {
        let clip = self.project.clip(self.copy).unwrap();
        let tracks = self.project.tracks();
        self.project
            .middle_of(tracks, clip, &Knowledge::default())
            .unwrap()
    }

    fn pivot(&self) -> MaskVector {
        self.project.clip(self.copy).unwrap().style().pivot
    }

    fn change(&mut self, edit: impl FnOnce(&mut Self)) {
        let before = self.project.clone();
        edit(self);
        self.project.tie_together(&Knowledge::default());
        self.project.keep_centered(&before, &Knowledge::default());
    }

    /// Другой текст внутри: он меняет все копии.
    fn write_inside(&mut self, text: &str) {
        let (title, text) = (self.title, text.to_owned());
        let inside = SequenceId::Compound(self.compound);
        let edited = self.project.in_sequence(inside, |project| {
            project
                .edit_clip_text(title, TextEdit::Write(text), &Knowledge::default())
                .unwrap();
        });
        edited.unwrap();
    }
}

#[test]
fn the_pivot_follows_the_middle_when_a_copy_gets_its_own_words() {
    let mut badge = Badge::new();
    let before = badge.middle();
    badge.change(|badge| {
        let id = badge.project.face_of(badge.compound)[0].id;
        let words = OutsideValue::Words("Li".to_owned());
        let edit = OutsideEdit::Put(vec![(id, words)]);
        badge.project.edit_outside(badge.copy, edit).unwrap();
    });
    assert!(badge.middle().minus(before).length() > 50.0);
    assert!(badge.pivot().minus(badge.middle()).length() < 0.01);
}

/// Копия графики лежит в другой графике и к середине показа сжимается к своей точке вращения. Середина наружной зависит от этой
/// точки, поэтому первой переезжает вложенная, и одной правки хватает обеим.
#[test]
fn a_pivot_moves_through_nested_graphics_at_once() {
    let mut badge = Badge::new();
    let (nothing, policy) = (Knowledge::default(), LinkPolicy::PreserveLinks);
    for (at, scale) in [(0.0, 100.0), (2.0, 1.0)] {
        let at = Time::try_from_secs_f64(at).unwrap();
        let scale = KnobValue::Number(scale);
        let parameter = StyleParameter::Scale.into();
        let keyed = badge
            .project
            .set_clip_keyframe(badge.copy, parameter, at, scale);
        keyed.unwrap();
    }
    let folded = badge
        .project
        .fold_into_compound(&[badge.copy], policy, &nothing);
    badge.copy = folded.unwrap().clips[0];
    badge.project.tie_together(&nothing);
    badge.put_pivot(badge.middle());
    let before = badge.pivot();
    badge.change(|badge| badge.write_inside("Li"));
    assert!(badge.pivot().minus(before).length() > 50.0);
    assert!(badge.pivot().minus(badge.middle()).length() < 0.01);
}

/// У наружной копии свой текст, а открыта сейчас вложенная графика: её монтаж лежит не с остальными. Копия всё равно видит её
/// содержимое, и мерить есть что.
#[test]
fn a_copy_with_its_own_words_sees_the_graphic_that_is_open() {
    let mut badge = Badge::new();
    let (nothing, policy) = (Knowledge::default(), LinkPolicy::PreserveLinks);
    let folded = badge
        .project
        .fold_into_compound(&[badge.copy], policy, &nothing);
    let folded = folded.unwrap();
    badge.project.tie_together(&nothing);
    let id = badge.project.face_of(folded.compound)[0].id;
    let words = OutsideEdit::Put(vec![(id, OutsideValue::Words("Li".to_owned()))]);
    badge.project.edit_outside(folded.clips[0], words).unwrap();
    let copy = badge.project.clip(folded.clips[0]).unwrap();
    let inside = SequenceId::Compound(badge.compound);
    let opened = badge.project.opened_at(inside).unwrap();
    let seen = [&badge.project, &opened].map(|project| {
        let content = project.content_of(copy, Time::ZERO).unwrap();
        let montage = content.montage(inside).expect("вложенная графика на месте");
        let parts = montage.clips().count();
        (
            parts,
            ruler::graphic_area(project, copy, Time::ZERO, &nothing),
        )
    });
    assert_eq!(seen[0].0, 2);
    assert_eq!(seen[0], seen[1]);
}

/// Правка внутри двигает точку, а картинка увеличенной копии остаётся на месте.
#[test]
fn an_edit_inside_moves_the_pivot_and_not_the_picture() {
    let mut badge = Badge::new();
    let mut style = badge.project.clip(badge.copy).unwrap().style().clone();
    crate::model::keyframe::StyleParameter::Scale.write(&mut style, 200.0);
    badge
        .project
        .set_clip_style(badge.copy, style, &Knowledge::default())
        .unwrap();
    let corner = MaskVector::new(100.0, 40.0);
    let seen = |badge: &Badge| {
        let clip = badge.project.clip(badge.copy).unwrap();
        clip.style().on_frame(corner)
    };
    let before = seen(&badge);
    badge.change(|badge| badge.write_inside("Li"));
    assert!(badge.pivot().minus(badge.middle()).length() < 0.01);
    assert!(seen(&badge).minus(before).length() < 0.01);
}

#[test]
fn a_pivot_placed_by_hand_stays() {
    let mut badge = Badge::new();
    let own = MaskVector::new(-300.0, 20.0);
    badge.put_pivot(own);
    badge.change(|badge| badge.write_inside("Li"));
    assert_eq!(badge.pivot(), own);
}

#[test]
fn an_edit_elsewhere_measures_nothing() {
    let mut badge = Badge::new();
    let before = badge.project.clone();
    assert!(badge.project.shares_content(&before, badge.compound));
    let track = badge.project.add_track(TrackKind::Text, "");
    let span = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(1.0).unwrap()).unwrap();
    let spec = ClipSpec::text("Other", "Other", span);
    badge.project.add_clip(track, spec).unwrap();
    assert!(
        badge
            .project
            .moved_centers(SequenceId::Root, &before, &Knowledge::default())
            .is_empty()
    );
}

/// Титр, который держат за левый край, стал длиннее: крутится он по-прежнему вокруг своей середины, а
/// буквы с места не сошли.
#[test]
fn a_held_title_turns_around_its_new_middle() {
    let mut badge = Badge::new();
    let span = TimeRange::new(Time::ZERO, Time::try_from_secs_f64(1.0).unwrap()).unwrap();
    let track = badge.project.add_track(TrackKind::Text, "");
    let spec = ClipSpec::text("Name", "Anna", span);
    let title = badge.project.add_clip(track, spec).unwrap();
    let held = TextEdit::Hold(Some(crate::model::pivot::PivotSpot::LEFT));
    badge
        .project
        .edit_clip_text(title, held, &Knowledge::default())
        .unwrap();
    badge.copy = title;
    badge.put_pivot(badge.middle());
    let left_edge = |badge: &Badge| {
        let area = crate::model::ruler::area_on_frame(
            &badge.project,
            &[title],
            Time::ZERO,
            &Knowledge::default(),
        )
        .unwrap();
        area.center.x - area.size.x / 2.0
    };
    let before = (left_edge(&badge), badge.pivot());
    badge.change(|badge| {
        let words = TextEdit::Write("Anna Petrovskaya".to_owned());
        badge
            .project
            .edit_clip_text(title, words, &Knowledge::default())
            .unwrap();
    });
    assert!(badge.pivot().minus(before.1).length() > 50.0);
    assert!(badge.pivot().minus(badge.middle()).length() < 0.01);
    assert!((left_edge(&badge) - before.0).abs() < 0.01);
}

/// Замер: правка внутри графики, у которой сто копий, и у каждой своё имя.
#[test]
#[ignore = "замер, а не проверка"]
fn a_hundred_copies_are_measured() {
    let mut badge = Badge::new();
    let id = badge.project.face_of(badge.compound)[0].id;
    let copied = badge.project.copy_clip_fragment(&[badge.copy]).unwrap();
    for index in 1..100_i64 {
        let start = Time::from_ticks(index * 5 * crate::model::time::TICKS_PER_SECOND);
        let policy = LinkPolicy::PreserveLinks;
        let copy = badge.project.paste_clip_fragment(&copied, start, policy);
        let copy = copy.unwrap()[0];
        let words = OutsideValue::Words(format!("Person {index}"));
        let edit = OutsideEdit::Put(vec![(id, words)]);
        badge.project.tie_together(&Knowledge::default());
        badge.project.edit_outside(copy, edit).unwrap();
    }
    badge.project.tie_together(&Knowledge::default());
    let before = badge.project.clone();
    badge.write_inside("Somebody else");
    badge.project.tie_together(&Knowledge::default());
    let started = std::time::Instant::now();
    badge.project.keep_centered(&before, &Knowledge::default());
    eprintln!("ЗАМЕР {:?}", started.elapsed());
}
