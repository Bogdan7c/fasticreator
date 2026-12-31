//! Третий перебор: что человек поставил щелчком внутри клипа, то и выбрано. Delete убирает поставленное, а не клип под ним и не то,
//! частью чего оно стало.
use super::{Bench, Kind, OPACITY, TABLE, kind_of, row};
use crate::{
    app::editing_tests::seconds,
    editor::{CopiesEdit, EditorCommand, ParticlesEdit, PinEdit},
    model::{
        keyframe::KeyframeParameter,
        mask::{ContourEdit, MaskOwner, MaskTemplate, MaskVector},
        pattern::Note,
        project::{Clip, MaskEdit, NoteEdit, PatternEdit, TrackState},
        shape::ShapeKnob,
        simulation::ForcePush,
    },
    state::{
        key_desk::KeyframeSelection,
        last_choice::{LastChoice, Placed},
    },
};
use egui::{Key, Modifiers};
use property::KnobValue;
use sound::{Anchor, Beat};

/// Как это ставят. `None` — внутрь клипа щелчком такого не ставят.
fn road(kind: Kind) -> Option<fn(&mut Bench)> {
    match kind {
        // Ничего не ставит.
        Kind::Nothing => None,
        // Стоит на дорожках или на линейке, а не в клипе.
        Kind::Clips | Kind::Transition | Kind::Marker | Kind::Range => None,
        // Точки, которые ещё не в проекте, перебирает первая таблица: выбрана всегда последняя.
        Kind::Contour | Kind::PenPath => None,
        // Находят поиском, говорят голосом или ввозят.
        Kind::Tracked | Kind::Words => None,
        Kind::Card | Kind::TableCard | Kind::CompoundCard | Kind::ImportCard => None,
        Kind::TableCells => None,
        // Кладут из библиотеки, и открывает его сама библиотека.
        Kind::Effect => None,
        Kind::Keys => Some(|bench| {
            let clip = bench.on_path();
            let at = seconds(1.5);
            let key = KeyframeSelection {
                clip,
                parameter: OPACITY,
                at,
            };
            bench.app().state.place(Placed::Key(key));
            bench.run(EditorCommand::SetClipKeyframe {
                clip,
                parameter: OPACITY,
                at,
                value: 55.0.into(),
            });
        }),
        Kind::Notes => Some(|bench| {
            let bell = bench.hosts.bell;
            bench.at(bell);
            let known = bench.app().document().clip(bell).unwrap();
            let pattern = known.performance().and_then(|own| own.pattern()).unwrap().0;
            let [from, to] = [4, 5].map(|beat| Anchor::Beat(Beat::new(beat, 0, 1)));
            let edit = PatternEdit::Notes(vec![NoteEdit::Add {
                instrument: None,
                note: Note::new(from, to, 64.0),
            }]);
            bench.run(EditorCommand::EditPattern { pattern, edit });
        }),
        Kind::Mask => Some(|bench| {
            let clip = bench.on_path();
            let edit = MaskEdit::Add {
                owner: MaskOwner::Clip,
                template: MaskTemplate::whole_picture(0.3),
            };
            bench.run(EditorCommand::EditClipMask { clip, edit });
        }),
        Kind::MaskPoint => Some(|bench| {
            (row(Kind::MaskPoint).choose)(bench);
            let LastChoice::MaskPoint { mask, .. } = bench.app().state.last_choice() else {
                panic!("точка не выбрана");
            };
            let clip = bench.hosts.path;
            bench
                .app()
                .state
                .place(Placed::MaskPoint { mask, index: 3 });
            let edit = MaskEdit::Points {
                mask,
                edit: ContourEdit::Insert {
                    side: 2,
                    share: 0.5,
                },
            };
            bench.run(EditorCommand::EditClipMask { clip, edit });
        }),
        Kind::Pin => Some(|bench| {
            let clip = bench.on_path();
            bench.app().state.pin_tool.open(clip);
            let place = MaskVector::new(30.0, 0.0);
            let at = seconds(0.0);
            let edit = PinEdit::Add { place, at };
            bench.run(EditorCommand::EditPins { clip, edit });
        }),
        Kind::Zone => Some(|bench| {
            let clip = bench.hosts.wall;
            bench.at(clip);
            let place = MaskVector::new(30.0, 0.0);
            let radius = 80.0;
            let edit = CopiesEdit::AddZone { place, radius };
            bench.run(EditorCommand::EditCopies { clip, edit });
        }),
        Kind::Force => Some(|bench| {
            let clip = bench.hosts.cloud;
            bench.at(clip);
            let edit = ParticlesEdit::AddForce {
                push: ForcePush::ALL[0],
                place: MaskVector::new(30.0, 0.0),
                radius: 80.0,
            };
            bench.run(EditorCommand::EditParticles { clip, edit });
        }),
        Kind::Knot => Some(|bench| {
            let clip = bench.on_path();
            bench.app().state.place(Placed::Knot { clip, index: 1 });
            bench.redraw(|path| path.with_point_on_side(0, 0.5));
        }),
    }
}

/// Поставил — выбрано поставленное. Delete возвращает всё, каким оно было, а второй уже ни о чём.
#[test]
fn delete_takes_what_was_just_placed_inside_the_clip() {
    let mut bench = Bench::new();
    let before = bench.app().document().clone();
    let mut wrong = Vec::new();
    for (kind, own) in TABLE {
        let Some(place) = road(*kind) else { continue };
        // Прежде выбрано другое: снять его должно само поставленное.
        (row(Kind::Clips).choose)(&mut bench);
        bench.window.settle();
        let (stood, hosts) = (bench.counts(), bench.hosts);
        place(&mut bench);
        let last = bench.app().state.last_choice();
        if kind_of(last) != *kind {
            wrong.push(format!("{kind:?}: выбрано {last:?}"));
        }
        let placed = (own.count)(bench.app(), &hosts);
        for press in 1..=2 {
            bench.window.press(Modifiers::NONE, Key::Delete);
            let left = bench.counts();
            if left != stood {
                wrong.push(format!("{kind:?}, {press}-й Delete: {left:?}"));
            }
        }
        assert_eq!(placed, count_of(&stood, *kind) + 1, "{kind:?} не встала");
        bench.undo_all(&before);
        bench.put_away();
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

fn count_of(counts: &[(Kind, usize)], kind: Kind) -> usize {
    counts.iter().find(|(own, _)| *own == kind).unwrap().1
}

/// Поставить отказали: дорожка заперта. Соседняя точка под тем же номером выбранной не становится.
#[test]
fn what_was_not_placed_is_not_chosen() {
    let mut bench = Bench::new();
    let clip = bench.on_path();
    let document = bench.app().document();
    let track = document.track_of_clip(clip).unwrap().id();
    let state = TrackState::Lock(true);
    bench.run(EditorCommand::SetTrackState { track, state });
    bench.app().state.place(Placed::Knot { clip, index: 1 });
    let known: &Clip = bench.app().document().clip(clip).unwrap();
    let path = known.shape().unwrap().path_at(seconds(0.0)).unwrap();
    let longer = path.with_point_on_side(0, 0.5).unwrap();
    bench.app().apply_command(EditorCommand::SetClipKeyframe {
        clip,
        parameter: KeyframeParameter::Shape(ShapeKnob::Form.id()),
        at: seconds(0.0),
        value: KnobValue::Form(longer.form()),
    });
    bench.window.settle();
    assert_eq!(bench.app().state.last_choice(), LastChoice::Clips);

    // Правки за щелчком не последовало вовсе: следующей она не достанется.
    bench.app().state.place(Placed::Knot { clip, index: 1 });
    bench.window.settle();
    let at = seconds(3.0);
    bench.run(EditorCommand::AddMarker { at });
    let last = bench.app().state.last_choice();
    assert!(matches!(last, LastChoice::Marker(_)), "{last:?}");
}
