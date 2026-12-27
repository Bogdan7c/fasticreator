//! Номер объекта выдают один раз: ни отмена, ни удаление, ни соседний снимок не дают его второму.
use super::*;
use crate::{
    editor::{
        Basis, CompoundEdit, CopiesEdit, ParticlesEdit, PinEdit, Prepared, SaveState, apply_to,
        gesture::GestureOutcome,
    },
    model::{
        clip_style::StyleEdit,
        copies::Copies,
        creative::{EffectKind, EffectPlacement},
        difference::DocumentObject,
        ids::{CompoundId, NumbersTaken},
        keyframe::{KeyframeParameter, StyleParameter},
        knowledge::Knowledge,
        marker::Marker,
        mask::{MaskOwner, MaskTemplate, MaskVector},
        outside::{OutsideWhat, Socket},
        project::{
            FrameEdit, GapPolicy, LinkPolicy, LookEdit, MaskEdit, OutsideListEdit, Place,
            SequenceId,
        },
        shape::{Shape, ShapeKind, ShapeKnob},
        simulation::{ForcePush, ParticlePreset},
    },
};
use effect_catalog::built_in;
use property::Id;

const LINKS: LinkPolicy = LinkPolicy::PreserveLinks;
const HERE: MaskVector = MaskVector::ZERO;

/// Стена копий, снег и графика с плашкой внутри: в них есть всё, что нумеруют.
pub(super) struct Stage {
    pub(super) controller: Viewer,
    pub(super) wall: ClipId,
    pub(super) snow: ClipId,
    pub(super) compound: CompoundId,
    pub(super) plate: ClipId,
}

/// Создаёт вещь одного вида и отдаёт её имя.
type Issue = fn(&mut Stage) -> String;

impl Stage {
    pub(super) fn new() -> Self {
        let mut project = Project::new(Default::default());
        let frame = project.settings().frame_size();
        let star = || ClipSpec::shape(Shape::new(ShapeKind::Star), range(0.0, 4.0));
        let snow = ParticlePreset::find(Id::new("snow").unwrap()).unwrap();
        let snow = ClipSpec::simulation(snow.name(), snow.simulation(frame), range(0.0, 4.0));
        let [wall, snow, plate] = [star(), snow, star()].map(|spec| {
            let track = project.add_track(TrackKind::Text, "");
            project.add_clip(track, spec).unwrap()
        });
        let step = MaskVector::new(200.0, 200.0);
        let copies = Copies::fitting(step, step.times(3.0));
        project.set_clip_copies(wall, Some(copies)).unwrap();
        let folded = project.fold_into_compound(&[plate], LINKS, &Knowledge::default());
        Self {
            controller: Viewer::new(project),
            wall,
            snow,
            compound: folded.unwrap().compound,
            plate,
        }
    }

    /// Описание перемены называет созданное вместе с номером.
    fn told(&mut self, command: EditorCommand) -> String {
        format!("{:?}", apply_ok(&mut self.controller, command))
    }

    fn add_and_remove_a_title(&mut self) {
        let DocumentChange::Group(parts) = apply_ok(&mut self.controller, title()) else {
            panic!("титр встаёт вместе с дорожкой");
        };
        let clip = parts.iter().find_map(|part| match part {
            DocumentChange::ClipInserted { clip, .. } => Some(*clip),
            _ => None,
        });
        let delete = EditorCommand::DeleteClips {
            clips: vec![clip.unwrap()],
            gap: GapPolicy::Keep,
            links: LINKS,
        };
        apply_ok(&mut self.controller, delete);
    }

    fn free(&self) -> u64 {
        self.controller.document().free_number()
    }
}

fn title() -> EditorCommand {
    EditorCommand::ConnectClip {
        spec: ClipSpec::text("Title", "Anna", range(10.0, 12.0)),
    }
}

const ISSUES: [(&str, Issue); 10] = [
    ("клип", |stage| stage.told(title())),
    ("маркер", |stage| {
        stage.told(EditorCommand::AddMarker { at: seconds(7.0) })
    }),
    ("половина разрезанного", |stage| {
        stage.told(EditorCommand::SplitClips {
            clips: vec![stage.wall],
            at: seconds(2.0),
            links: LINKS,
        })
    }),
    ("маска", |stage| {
        let owner = MaskOwner::Clip;
        let template = MaskTemplate::whole_picture(0.5);
        stage.told(EditorCommand::EditClipMask {
            clip: stage.wall,
            edit: MaskEdit::Add { owner, template },
        })
    }),
    ("булавка", |stage| {
        stage.told(EditorCommand::EditPins {
            clip: stage.wall,
            edit: PinEdit::Add {
                place: HERE,
                at: Time::ZERO,
            },
        })
    }),
    ("зона копий", |stage| {
        stage.told(EditorCommand::EditCopies {
            clip: stage.wall,
            edit: CopiesEdit::AddZone {
                place: HERE,
                radius: 50.0,
            },
        })
    }),
    ("сила частиц", |stage| {
        stage.told(EditorCommand::EditParticles {
            clip: stage.snow,
            edit: ParticlesEdit::AddForce {
                push: ForcePush::Blow,
                place: HERE,
                radius: 50.0,
            },
        })
    }),
    ("формат", |stage| {
        stage.told(EditorCommand::Frames(FrameEdit::Add {
            size: FrameSize::new(1080, 1920).unwrap(),
            name: String::new(),
        }))
    }),
    ("вид графики", |stage| {
        let (compound, edit) = (stage.compound, LookEdit::Add { like: None });
        stage.told(EditorCommand::Compound(CompoundEdit::Look {
            compound,
            edit,
        }));
        // Вместе со вторым видом имя получает и первый: оно тоже новое.
        let entry = stage.controller.document().compound(compound).unwrap();
        let looks: Vec<_> = entry.looks().iter().map(|look| look.id()).collect();
        format!("{looks:?}")
    }),
    ("вынесенная ручка", |stage| {
        let compound = stage.compound;
        let what = OutsideWhat::Knob(KeyframeParameter::Shape(ShapeKnob::FillColor.id()));
        let clip = stage.plate;
        stage.told(EditorCommand::EditOutsideList {
            compound,
            edit: OutsideListEdit::Show(Socket { clip, what }),
        });
        let entry = stage.controller.document().compound(compound).unwrap();
        format!("{:?}", entry.outside().last().unwrap().id)
    }),
];

/// Отменили и сделали то же самое заново: вещь новая, и чужое место за ней не числится.
#[test]
fn an_undone_number_is_never_issued_again() {
    for (kind, issue) in ISSUES {
        let mut stage = Stage::new();
        let first = issue(&mut stage);
        stage.controller.undo().unwrap();
        let second = issue(&mut stage);
        assert_ne!(first, second, "{kind}");
        // Повтор возвращает ту самую вещь, а не похожую.
        let redone = stage.controller.document().clone();
        stage.controller.undo().unwrap();
        stage.controller.redo().unwrap();
        assert_eq!(*stage.controller.document(), redone, "{kind}");
    }
}

/// Соседние копии документа делят один счётчик: одинаковые правки дают в них разные номера.
#[test]
fn neighbouring_copies_share_one_counter() {
    for (kind, issue) in ISSUES {
        let mut stage = Stage::new();
        let mut neighbour = Stage {
            controller: Viewer::new(stage.controller.document().clone()),
            ..stage
        };
        let (own, other) = (issue(&mut stage), issue(&mut neighbour));
        assert_ne!(own, other, "{kind}");
        assert_eq!(stage.free(), neighbour.free(), "{kind}");
    }
}

/// Под рукой вещь появилась и исчезла: жест ничего не сделал, её номера снова свободны, и следующая правка идёт как обычно.
#[test]
fn an_empty_gesture_leaves_its_numbers_free() {
    let mut stage = Stage::new();
    let free = stage.free();
    stage.controller.begin_gesture().unwrap();
    stage.add_and_remove_a_title();
    let committed = stage.controller.commit_gesture();
    assert_eq!(committed, GestureOutcome::NothingChanged);
    assert_eq!(stage.free(), free);
    let marker = stage.told(EditorCommand::AddMarker { at: seconds(7.0) });
    let expected = MarkerId::from_value(free);
    assert!(marker.contains(&format!("{expected:?}")), "{marker}");
}

/// Счётчик не часть документа: добавили и убрали — документ прежний, и сохранять нечего.
#[test]
fn a_spent_number_does_not_change_the_document() {
    let mut stage = Stage::new();
    let before = stage.controller.document().clone();
    let free = stage.free();
    stage.add_and_remove_a_title();
    assert!(stage.free() > free);
    assert_eq!(*stage.controller.document(), before);
    assert_eq!(stage.controller.save_state(), SaveState::NeverSaved);
}

/// Отказ, проба на копии и брошенный жест номеров не тратят, а кадры одного жеста зовут новый клип одинаково.
#[test]
fn a_trial_spends_no_numbers() {
    let mut stage = Stage::new();
    let free = stage.free();
    let missing = EditorCommand::SplitClips {
        clips: vec![ClipId::from_value(9_999)],
        at: seconds(2.0),
        links: LINKS,
    };
    assert!(stage.controller.apply(missing).is_err());

    let mut attempt = stage.controller.document().clone();
    apply_to(
        &mut attempt,
        Place::MAIN,
        title(),
        Basis::Final(&Knowledge::default()),
    )
    .unwrap();
    assert!(attempt.free_number() > free);

    stage.controller.begin_gesture().unwrap();
    // Номер булавке взяли раньше, чем узнали, что такого клипа нет.
    let refused = EditorCommand::EditPins {
        clip: ClipId::from_value(9_999),
        edit: PinEdit::Add {
            place: HERE,
            at: Time::ZERO,
        },
    };
    assert!(stage.controller.apply(refused).is_err());
    assert_eq!(stage.free(), free);
    let mut seen = Vec::new();
    for _ in 0..3 {
        stage.controller.preview(title()).unwrap();
        seen.push(format!("{:?}", stage.controller.document().tracks()));
    }
    assert!(seen.windows(2).all(|frames| frames[0] == frames[1]));
    assert_eq!(stage.controller.cancel_gesture(), GestureOutcome::Cancelled);
    assert_eq!(stage.free(), free);
}

/// Пока рука держала новый титр, соседняя копия раздавала свои номера. Титр остаётся, а номер у него свой.
#[test]
fn a_gesture_gives_way_when_its_numbers_are_taken() {
    let mut stage = Stage::new();
    let mut neighbour = Viewer::new(stage.controller.document().clone());
    let before = stage.controller.document().clone();
    stage.controller.begin_gesture().unwrap();
    // Один титр рука уже поставила, второй ещё показывает.
    apply_ok(&mut stage.controller, title());
    let marker = EditorCommand::AddMarker { at: seconds(7.0) };
    stage.controller.preview(marker).unwrap();
    apply_ok(&mut neighbour, title());

    let committed = stage.controller.commit_gesture();
    assert!(matches!(committed, GestureOutcome::Committed(_)));
    let clips = |document: &Project| -> Vec<ClipId> {
        let tracks = document.tracks().iter();
        let clips = tracks.flat_map(|track| track.clips()).map(|clip| clip.id());
        clips.filter(|clip| before.clip(*clip).is_none()).collect()
    };
    let (own, other) = (
        clips(stage.controller.document()),
        clips(neighbour.document()),
    );
    assert_eq!((own.len(), other.len()), (1, 1));
    assert_ne!(own, other);
    assert_eq!(stage.controller.document().markers().len(), 1);
    stage.controller.undo().unwrap();
    assert_eq!(
        *stage.controller.document(),
        before,
        "жест отменяется целиком"
    );
}

fn turned(clip: ClipId, parameter: StyleParameter, value: f64) -> EditorCommand {
    EditorCommand::EditClipStyle {
        clip,
        edits: vec![StyleEdit::Number(parameter, value)],
    }
}

/// Непрозрачность и поворот.
fn look_of(document: &Project, clip: ClipId) -> (f32, f32) {
    let style = document.clip(clip).unwrap().style();
    (style.opacity, style.rotation)
}

/// Ставит чужой титр рядом с жестом и отдаёт его клип.
type AddForeign = fn(&mut Stage, &mut Viewer) -> ClipId;

/// Рука поставила титр и крутит его, а рядом кто-то ставит свой. Правки руки остаются на её титре, чей бы номер ни вышел.
#[test]
fn a_gesture_never_loses_what_it_created() {
    let foreign: [(&str, AddForeign); 2] = [
        (
            "чужая правка этого же проекта",
            |stage, _| {
                let done = stage.controller.apply_beside_gesture(title()).unwrap();
                only_clip(&done)
            },
        ),
        ("соседняя копия", |_, neighbour| {
            only_clip(&neighbour.apply(title()).unwrap())
        }),
    ];
    for (who, add) in foreign {
        let mut stage = Stage::new();
        let mut neighbour = Viewer::new(stage.controller.document().clone());
        stage.controller.begin_gesture().unwrap();
        let mine = only_clip(&stage.controller.apply(title()).unwrap());
        apply_ok(
            &mut stage.controller,
            turned(mine, StyleParameter::Opacity, 20.0),
        );
        let other = add(&mut stage, &mut neighbour);
        assert_ne!(mine, other, "{who}");
        let turn = turned(mine, StyleParameter::Rotation, 33.0);
        stage.controller.preview(turn).unwrap();
        add(&mut stage, &mut neighbour);

        let GestureOutcome::Committed(done) = stage.controller.commit_gesture() else {
            panic!("{who}: рука двигалась");
        };
        let named: Vec<_> = done.touched().iter().map(|one| one.object).collect();
        assert!(named.contains(&DocumentObject::Clip(mine)), "{who}");
        assert!(!named.contains(&DocumentObject::Clip(other)), "{who}");
        let own = stage.controller.document();
        assert_eq!(look_of(own, mine), (20.0, 33.0), "{who}");
        let mut holders = [own, neighbour.document()].into_iter();
        let holder = holders.find(|document| document.clip(other).is_some());
        assert_eq!(look_of(holder.unwrap(), other), (100.0, 0.0), "{who}");
    }
}

/// Клип, который поставила правка. Половины разрезанного сюда не входят.
fn only_clip(done: &CommandOutcome) -> ClipId {
    let clips = done.change().placed_clips();
    assert_eq!(clips.len(), 1, "{done:?}");
    clips[0]
}

/// Чужая правка убрала клип, который крутят. Жест снят целиком: ни половины сделанного рукой, ни тихой потери. Рука узнаёт
/// причину, а чужая правка остаётся.
#[test]
fn a_gesture_that_no_longer_fits_is_dropped_with_a_reason() {
    let mut stage = Stage::new();
    let free = stage.free();
    let (wall, snow) = (stage.wall, stage.snow);
    stage.controller.begin_gesture().unwrap();
    // Номера берут два разных шага: вернуть надо все.
    apply_ok(&mut stage.controller, title());
    apply_ok(&mut stage.controller, title());
    apply_ok(
        &mut stage.controller,
        turned(snow, StyleParameter::Rotation, 10.0),
    );
    let turn = |angle| turned(wall, StyleParameter::Rotation, angle);
    stage.controller.preview(turn(15.0)).unwrap();
    let delete = EditorCommand::DeleteClips {
        clips: vec![wall],
        gap: GapPolicy::Keep,
        links: LINKS,
    };
    stage.controller.apply_beside_gesture(delete).unwrap();
    let left = stage.controller.confirmed_document().clone();
    assert_eq!(*stage.controller.document(), left);

    let refused = stage.controller.preview(turn(30.0)).unwrap_err();
    assert_eq!(stage.controller.apply(title()).unwrap_err(), refused);
    let committed = stage.controller.commit_gesture();
    assert_eq!(committed, GestureOutcome::Lost(refused));
    assert_eq!(*stage.controller.document(), left);
    assert_eq!(stage.free(), free);
    // Дальше всё как обычно, и отменяется только чужое.
    stage.controller.undo().unwrap();
    assert!(stage.controller.document().clip(wall).is_some());
    assert_eq!(look_of(stage.controller.document(), snow), (100.0, 0.0));
}

/// Снимок сняли посреди жеста и открыли проектом. Жест бросили, но номер его титра уже чужой.
#[test]
fn a_snapshot_under_the_hand_keeps_its_numbers() {
    let mut stage = Stage::new();
    stage.controller.begin_gesture().unwrap();
    let kept = only_clip(&stage.controller.apply(title()).unwrap());
    let neighbour = Viewer::new(stage.controller.document().clone());
    assert_eq!(stage.controller.cancel_gesture(), GestureOutcome::Cancelled);
    let new = only_clip(&stage.controller.apply(title()).unwrap());
    assert!(neighbour.document().clip(kept).is_some());
    assert_ne!(new, kept);
}

/// Две правки готовят на одном снимке, пока документ никто не держит. Подтвердить с одинаковыми номерами можно одну, а
/// другую готовят заново, и в проекте всё названо по-разному.
#[test]
fn an_edit_prepared_on_a_snapshot_is_confirmed_once() {
    let stage = Stage::new();
    let nothing = Knowledge::default();
    let snapshot = stage.controller.confirmed_document();
    let prepare = |snapshot: &Project, command| {
        Prepared::on(snapshot, Place::MAIN, command, Basis::Final(&nothing)).unwrap()
    };
    let marker = || EditorCommand::AddMarker { at: seconds(7.0) };
    let (first, second) = (prepare(snapshot, title()), prepare(snapshot, marker()));
    let DocumentChange::MarkerAdded { marker: clashing } = *second.change() else {
        panic!("маркер добавлен");
    };
    let first = first.confirm().unwrap();
    assert_eq!(second.confirm().unwrap_err(), NumbersTaken);
    let second = prepare(&first.document, marker()).confirm().unwrap();
    let markers: Vec<_> = second.document.markers().iter().map(Marker::id).collect();
    assert!(markers.len() == 1 && markers[0] != clashing, "{markers:?}");
    let clip = first.change.placed_clips()[0];
    assert!(second.document.clip(clip).is_some());
    assert!(markers[0].value() > clip.value());
}

/// Виды режут каждый сам, и у того, где эффектов больше, номеров уходит больше. Следующая вещь их не занимает.
#[test]
fn every_look_has_numbers_of_its_own() {
    let mut stage = Stage::new();
    let (compound, plate) = (stage.compound, stage.plate);
    stage
        .controller
        .enter_sequence(SequenceId::Compound(compound))
        .unwrap();
    let edit = LookEdit::Add { like: None };
    stage.told(EditorCommand::Compound(CompoundEdit::Look {
        compound,
        edit,
    }));
    let looks = |stage: &Stage| {
        let entry = stage.controller.document().compound(compound).unwrap();
        entry.looks().to_vec()
    };
    let second = looks(&stage)[1].id();
    stage.controller.wear_look(Some(second)).unwrap();
    let correction = built_in::effect(Id::new("correction").unwrap()).unwrap();
    for _ in 0..3 {
        let settings = effect_catalog::Settings::new(std::sync::Arc::clone(correction));
        stage.told(EditorCommand::AddClipEffect {
            clip: plate,
            kind: EffectKind::Catalog(settings),
            placement: EffectPlacement::Last,
        });
    }
    stage.controller.wear_look(None).unwrap();
    stage.told(EditorCommand::SplitClips {
        clips: vec![plate],
        at: seconds(2.0),
        links: LINKS,
    });
    let looks = looks(&stage);
    let highest = looks[1].clips().flat_map(|clip| {
        let effects = clip.effects().instances().iter();
        effects.map(|effect| effect.id().value())
    });
    let highest = highest.max().expect("у второго вида свои эффекты");
    assert!(stage.free() > highest, "{} {highest}", stage.free());
}
