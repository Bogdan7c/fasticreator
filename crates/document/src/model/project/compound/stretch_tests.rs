use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    keyframe::StyleParameter,
    motion::{Cycle, CycleKind, MotionKind, MovePreset, Subject},
    project::{ClipEdge, ClipSpec, LinkPolicy, MotionEdit, TrackKind},
    shape::{Shape, ShapeKind},
};
use property::KnobValue;

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Плашка на четыре секунды: приезжает за секунду и уезжает за секунду. Имя появляется позже неё, на
/// половине секунды, ключами прозрачности до полутора секунд, и кончается раньше, на трёх с половиной.
struct Lower {
    project: Project,
    compound: CompoundId,
    copy: ClipId,
    plate: ClipId,
    name: ClipId,
}

impl Lower {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let mut put = |spec| {
            let track = project.add_track(TrackKind::Text, "");
            project.add_clip(track, spec).unwrap()
        };
        let span = |from, to| TimeRange::new(secs(from), secs(to)).unwrap();
        let plate = put(ClipSpec::shape(
            Shape::new(ShapeKind::Rectangle),
            span(0.0, 4.0),
        ));
        let name = put(ClipSpec::text("Title", "Anna", span(0.5, 3.5)));
        for edge in Edge::BOTH {
            let mut movement = MovePreset::Slide.movement(Subject::Picture);
            movement.duration = secs(1.0);
            let kind = MotionKind::Move { edge, movement };
            let added =
                project.edit_clip_motion(plate, MotionEdit::Add(kind), &Knowledge::default());
            added.unwrap();
        }
        for (at, value) in [(0.0, 0.0), (1.0, 100.0)] {
            let opacity = StyleParameter::Opacity.into();
            project
                .set_clip_keyframe(name, opacity, secs(at), KnobValue::Number(value))
                .unwrap();
        }
        let folded = project
            .fold_into_compound(
                &[plate, name],
                LinkPolicy::PreserveLinks,
                &Knowledge::default(),
            )
            .unwrap();
        project.tie_together(&Knowledge::default());
        Self {
            project,
            compound: folded.compound,
            copy: folded.clips[0],
            plate,
            name,
        }
    }

    fn trim(&mut self, edge: ClipEdge, at: f64) {
        self.project.trim_clip(self.copy, edge, secs(at)).unwrap();
        self.project.follow_compounds();
        self.project.tie_together(&Knowledge::default());
    }

    fn copy(&self) -> &Clip {
        self.project.clip(self.copy).unwrap()
    }

    /// Начало и конец детали в содержимом, которое показывает копия.
    fn seen(&self, part: ClipId) -> (f64, f64) {
        let own = self.project.content_of(self.copy(), Time::ZERO);
        let common = self.project.opened_at(SequenceId::Compound(self.compound));
        let content = own.unwrap_or_else(|| common.unwrap());
        let clip = content.clip(part).unwrap();
        (clip.start().as_secs_f64(), clip.end().as_secs_f64())
    }

    fn keys_of_name(&self) -> Vec<f64> {
        let content = self.project.content_of(self.copy(), Time::ZERO).unwrap();
        let name = content.clip(self.name).unwrap();
        let track = name.keyframe_track(StyleParameter::Opacity.into()).unwrap();
        let keys = track.keys().into_iter();
        keys.map(|key| key.at.as_secs_f64()).collect()
    }
}

#[test]
fn the_calm_part_is_found_between_the_entrance_and_the_exit() {
    let lower = Lower::new();
    let ends = lower.project.graphic_ends(lower.compound).unwrap();
    // Имя доигрывает появление на полутора секундах, плашка уезжает с третьей.
    assert_eq!((ends.entrance, ends.exit), (secs(1.5), secs(1.0)));
}

/// Клип вдвое длиннее: появление и уход той же длины, а середина ждёт.
#[test]
fn a_longer_copy_only_waits_longer() {
    let mut lower = Lower::new();
    lower.trim(ClipEdge::End, 8.0);
    assert_eq!(lower.copy().content_length(), Some(secs(8.0)));
    assert_eq!(lower.seen(lower.plate), (0.0, 8.0));
    // Имя кончается за полсекунды до конца, как и раньше.
    assert_eq!(lower.seen(lower.name), (0.5, 7.5));
    assert_eq!(lower.keys_of_name(), [0.0, 1.0]);
    // Сама графика и её длина прежние.
    let length = lower.project.compound(lower.compound).unwrap().length();
    assert_eq!(length, secs(4.0));
    // Вернули длину — содержимое снова общее.
    lower.trim(ClipEdge::End, 4.0);
    assert_eq!(lower.copy().content_length(), None);
    assert!(lower.copy().dressing().is_none());
}

/// Сжатая копия не теряет ухода. Когда покоя не осталось, оба края ужимаются поровну.
#[test]
fn a_shorter_copy_keeps_its_exit() {
    let mut lower = Lower::new();
    lower.trim(ClipEdge::End, 3.0);
    assert_eq!(lower.seen(lower.plate), (0.0, 3.0));
    assert_eq!(lower.seen(lower.name), (0.5, 2.5));
    assert_eq!(lower.keys_of_name(), [0.0, 1.0]);
    lower.trim(ClipEdge::End, 1.25);
    let (from, to) = lower.seen(lower.name);
    assert!((from - 0.25).abs() < 1e-6 && (to - 1.0).abs() < 1e-6);
    // Прошли через короткий клип и вернулись: ничего не испортилось.
    lower.trim(ClipEdge::End, 8.0);
    assert_eq!(lower.seen(lower.name), (0.5, 7.5));
}

/// Левый край ведёт себя так же: появление всегда стоит в начале клипа.
#[test]
fn the_left_edge_moves_the_entrance_with_it() {
    let mut lower = Lower::new();
    lower.trim(ClipEdge::Start, 1.0);
    assert_eq!(lower.copy().source_start(), Time::ZERO);
    assert_eq!(lower.copy().content_length(), Some(secs(3.0)));
    assert_eq!(lower.seen(lower.name), (0.5, 2.5));
}

/// Разрезанная копия — куски одного целого: слева появление, справа уход, и дальше их режут, как видео.
#[test]
fn a_cut_copy_is_two_pieces_of_the_same_content() {
    let mut lower = Lower::new();
    lower.trim(ClipEdge::End, 8.0);
    let right = lower.project.split_clip(lower.copy, secs(5.0)).unwrap();
    lower.project.tie_together(&Knowledge::default());
    let right = lower.project.clip(right).unwrap();
    assert_eq!(right.content_length(), Some(secs(8.0)));
    assert_eq!(right.source_start(), secs(5.0));
    lower.trim(ClipEdge::End, 3.0);
    assert_eq!(lower.copy().content_length(), Some(secs(8.0)));
}

/// Движение без конца — не появление: в середине оно продолжается.
#[test]
fn a_pulse_does_not_count_as_an_entrance() {
    let mut lower = Lower::new();
    let before = lower.project.graphic_ends(lower.compound);
    let (compound, plate) = (lower.compound, lower.plate);
    lower
        .project
        .in_sequence(SequenceId::Compound(compound), |project| {
            let pulse = MotionKind::Cycle(Cycle::new(CycleKind::Pulse, Subject::Picture));
            project
                .edit_clip_motion(plate, MotionEdit::Add(pulse), &Knowledge::default())
                .unwrap();
        })
        .unwrap();
    assert_eq!(lower.project.graphic_ends(compound), before);
}

/// Графика внутри графики растягивается вместе с внешней, и её края тоже целы.
#[test]
fn a_graphic_inside_a_graphic_is_stretched_too() {
    let mut lower = Lower::new();
    let folded = lower
        .project
        .fold_into_compound(
            &[lower.copy],
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    lower.project.tie_together(&Knowledge::default());
    let (inner, outer) = (lower.copy, folded.clips[0]);
    lower
        .project
        .trim_clip(outer, ClipEdge::End, secs(9.0))
        .unwrap();
    let outer = lower.project.clip(outer).unwrap();
    let content = lower.project.content_of(outer, Time::ZERO).unwrap();
    let nested = content.clip(inner).unwrap();
    assert_eq!(nested.content_length(), Some(secs(9.0)));
    let deepest = content.content_of(nested, Time::ZERO).unwrap();
    assert_eq!(deepest.clip(lower.name).unwrap().end(), secs(8.5));
}

/// Кто края беречь не просил, получает прежнее поведение: внутри всё как у всех.
#[test]
fn a_loose_copy_is_cut_like_footage() {
    let mut lower = Lower::new();
    let loose = lower.project.set_clip_ends(lower.copy, ClipEnds::Loose);
    loose.unwrap();
    lower.trim(ClipEdge::End, 3.0);
    assert_eq!(lower.copy().content_length(), None);
    assert_eq!(lower.seen(lower.plate), (0.0, 4.0));
}

/// Отметки, поставленные рукой, важнее подсказки.
#[test]
fn marks_placed_by_hand_win() {
    let mut lower = Lower::new();
    let ends = EndLengths {
        entrance: secs(2.0),
        exit: secs(2.0),
    };
    let placed = lower.project.set_graphic_ends(lower.compound, Some(ends));
    assert_eq!(placed, Ok(EditOutcome::Changed));
    lower.trim(ClipEdge::End, 6.0);
    // Имя кончалось внутри ухода: оно и осталось за полсекунды до конца.
    assert_eq!(lower.seen(lower.name), (0.5, 5.5));
}

/// Где внутри стоять курсору, когда входят в растянутую копию: на том же месте картинки.
#[test]
fn a_moment_of_a_copy_leads_to_the_same_picture_inside() {
    let mut lower = Lower::new();
    lower.trim(ClipEdge::End, 8.0);
    let copy = lower.copy();
    for (outside, inside) in [(1.0, 1.0), (7.5, 3.5), (8.0, 4.0)] {
        assert_eq!(
            lower.project.shared_moment(copy, secs(outside)),
            secs(inside)
        );
    }
    let middle = lower.project.shared_moment(copy, secs(4.25));
    assert!((secs(1.5)..=secs(3.0)).contains(&middle));
}

/// Разобранная растянутая копия оставляет на дорожках то, что было видно.
#[test]
fn a_stretched_copy_breaks_apart_as_it_was_seen() {
    let mut lower = Lower::new();
    lower.trim(ClipEdge::End, 8.0);
    let clips = lower
        .project
        .unfold_compounds(
            &[lower.copy],
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap()
        .clips;
    let mut spans: Vec<_> = clips
        .iter()
        .filter_map(|id| lower.project.clip(*id))
        .map(|clip| (clip.start().as_secs_f64(), clip.end().as_secs_f64()))
        .collect();
    spans.sort_by(|one, other| one.0.total_cmp(&other.0));
    assert_eq!(spans, [(0.0, 8.0), (0.5, 7.5)]);
}

#[test]
fn a_montage_without_rest_has_no_calm_part() {
    let all = vec![(Time::ZERO, secs(2.0)), (secs(1.0), secs(4.0))];
    assert_eq!(longest_calm(all, secs(4.0)), None);
    let some = vec![(Time::ZERO, secs(1.0)), (secs(3.0), secs(4.0))];
    assert_eq!(longest_calm(some, secs(4.0)), Some((secs(1.0), secs(3.0))));
}
