//! Второй перебор: вещь выбрали, а потом её убрали, сдвинули или ушли от неё другой дорогой. Delete после этого не стирает ничего: ни
//! соседа, который встал на то же место, ни того, что выбирали раньше.
use super::{Bench, Kind, OPACITY, TABLE, notes, row};
use crate::{
    app::editing_tests::seconds,
    editor::{
        CompoundEdit, CopiesEdit, EditorAction, EditorCommand, ParticlesEdit, PinEdit,
        shape_edit::commands_for_shape_knobs, style_edit::EditMoment,
    },
    library::LibraryTab,
    model::{
        ids::ClipId,
        keyframe::{KeyframeParameter, TimeShift},
        mask::ContourEdit,
        media::MediaRemovalPolicy,
        project::{
            Clip, ClipEdge, GapPolicy, LinkPolicy, MaskEdit, NoteEdit, PatternEdit, Project,
            SequenceId, TableEdit, TrackingEdit,
        },
        shape::{PenPath, ShapeKnob},
        time::TimeRange,
    },
    state::last_choice::LastChoice,
};
use egui::{Key, Modifiers};
use property::KnobValue;
use protocol::VariantId;

/// Дорога, после которой выбранного на прежнем месте нет.
type Road = (&'static str, fn(&mut Bench));

/// Свои дороги каждой вещи. Новый вид выбора без ответа здесь не соберётся.
fn roads(kind: Kind) -> &'static [Road] {
    match kind {
        Kind::Nothing => &[],
        Kind::Clips => &[("удалили командой", |bench| {
            bench.run(EditorCommand::DeleteClips {
                clips: vec![bench.hosts.path],
                gap: GapPolicy::Keep,
                links: LinkPolicy::PreserveLinks,
            });
        })],
        Kind::Transition => &[
            ("убрали командой", |bench| {
                let transition = bench.document().transitions()[0].id();
                bench.run(EditorCommand::RemoveTransition { transition });
            }),
            ("удалили клип под ним", |bench| {
                let clips = vec![bench.window.video(0)];
                bench.run(EditorCommand::DeleteClips {
                    clips,
                    gap: GapPolicy::Keep,
                    links: LinkPolicy::PreserveLinks,
                });
            }),
        ],
        Kind::Marker => &[("убрали командой", |bench| {
            let marker = bench.document().markers()[0].id();
            bench.run(EditorCommand::DeleteMarker { marker });
        })],
        Kind::Range => &[("сняли отрезок", |bench| {
            bench.app().state.timeline.range.clear();
        })],
        Kind::Keys => &[
            ("убрали ключ", |bench| {
                let clip = bench.hosts.path;
                bench.run(EditorCommand::DeleteClipKeyframe {
                    clip,
                    parameter: OPACITY,
                    at: seconds(1.0),
                });
            }),
            // Обрезали секунду с начала: на место ключа встал следующий.
            ("обрезали начало", |bench| {
                let clip = bench.hosts.path;
                bench.run(EditorCommand::TrimClip {
                    clip,
                    edge: ClipEdge::Start,
                    at: seconds(9.0),
                });
            }),
            ("сдвинули все ключи", |bench| {
                let clip = bench.hosts.path;
                bench.run(EditorCommand::MoveClipKeyframes {
                    clip,
                    keys: vec![(OPACITY, seconds(1.0)), (OPACITY, seconds(2.0))],
                    by: TimeShift::between(seconds(2.0), seconds(1.0)),
                });
            }),
        ],
        Kind::Notes => &[("убрали ноту", |bench| {
            let bell = bench.hosts.bell;
            let note = notes(bench.app(), bell)[0];
            let known = bench.document().clip(bell).unwrap().performance().unwrap();
            let pattern = known.pattern().unwrap().0;
            let edit = PatternEdit::Notes(vec![NoteEdit::Remove(note)]);
            bench.run(EditorCommand::EditPattern { pattern, edit });
        })],
        Kind::Mask => &[("убрали маску", |bench| {
            let clip = bench.hosts.path;
            let mask = bench.document().clip(clip).unwrap().masks().masks()[0].id();
            let edit = MaskEdit::Remove { mask };
            bench.run(EditorCommand::EditClipMask { clip, edit });
        })],
        // Выбрана вторая точка из четырёх.
        Kind::MaskPoint => &[
            ("убрали точку", |bench| {
                bench.reshape_mask(ContourEdit::Remove { index: 1 });
            }),
            ("убрали соседнюю", |bench| {
                bench.reshape_mask(ContourEdit::Remove { index: 0 });
            }),
            ("вставили перед ней", |bench| {
                bench.reshape_mask(ContourEdit::Insert {
                    side: 0,
                    share: 0.5,
                });
            }),
            ("убрали маску", |bench| {
                let clip = bench.hosts.path;
                let mask = bench.document().clip(clip).unwrap().masks().masks()[1].id();
                let edit = MaskEdit::Remove { mask };
                bench.run(EditorCommand::EditClipMask { clip, edit });
            }),
        ],
        // Обе линии ещё не в проекте: человек бросает их сам.
        Kind::Contour => &[("бросили контур", |bench| {
            bench.app().state.leave_mask();
            bench.app().state.select_nothing();
        })],
        Kind::PenPath => &[("бросили путь", |bench| {
            bench.app().state.draw_tool.put_away();
        })],
        Kind::Pin => &[("вынули булавку", |bench| {
            let clip = bench.hosts.path;
            let edit = PinEdit::Clear;
            bench.run(EditorCommand::EditPins { clip, edit });
        })],
        Kind::Effect => &[("убрали эффект", |bench| {
            let clip = bench.hosts.path;
            let known = bench.document().clip(clip).unwrap();
            let effect = known.effects().instances()[0].id();
            bench.run(EditorCommand::RemoveClipEffect { clip, effect });
        })],
        Kind::Zone => &[
            ("убрали зону", |bench| {
                let clip = bench.hosts.path;
                let known = bench.document().clip(clip).unwrap();
                let zone = known.copies().unwrap().zones().next().unwrap();
                let edit = CopiesEdit::RemoveZone(zone);
                bench.run(EditorCommand::EditCopies { clip, edit });
            }),
            ("убрали копии", |bench| {
                let clip = bench.hosts.path;
                let edit = CopiesEdit::Remove;
                bench.run(EditorCommand::EditCopies { clip, edit });
            }),
        ],
        Kind::Force => &[("убрали силу", |bench| {
            let clip = bench.hosts.cloud;
            let known = bench.document().clip(clip).unwrap();
            let force = known.simulation().unwrap().forces().next().unwrap();
            let edit = ParticlesEdit::RemoveForce(force);
            bench.run(EditorCommand::EditParticles { clip, edit });
        })],
        // Выбрана вторая точка из четырёх.
        Kind::Knot => &[
            ("убрали точку", |bench| {
                bench.redraw(|path| path.without_point(1))
            }),
            ("убрали соседнюю", |bench| {
                bench.redraw(|path| path.without_point(0))
            }),
            ("вставили перед ней", |bench| {
                bench.redraw(|path| path.with_point_on_side(0, 0.5));
            }),
            ("поменяли местами", |bench| {
                bench.redraw(|path| {
                    let mut points = path.points().to_vec();
                    points.swap(0, 1);
                    PenPath::new(points)
                });
            }),
        ],
        Kind::Tracked => &[("убрали предмет", |bench| {
            let objects = bench.document().tracked_objects();
            let object = objects.iter().next().unwrap().id();
            bench.run(EditorCommand::EditTracking(TrackingEdit::Remove { object }));
        })],
        Kind::Words => &[
            ("вырезали то, что до них", |bench| {
                bench.cut(0.0, 0.5)
            }),
            ("вырезали вместе с фразой", |bench| {
                bench.cut(0.5, 3.0)
            }),
        ],
        Kind::Card => &[("убрали файл", |bench| {
            let media = bench.document().media_sources().iter().last().unwrap().id();
            let policy = MediaRemovalPolicy::RefuseWhenInUse;
            bench.run(EditorCommand::RemoveMediaSource { media, policy });
        })],
        Kind::TableCard | Kind::TableCells => &[("убрали таблицу", |bench| {
            let table = bench.document().tables().iter().next().unwrap().id();
            bench.run(EditorCommand::EditTable(TableEdit::Remove(table)));
        })],
        Kind::CompoundCard => &[("убрали графику", |bench| {
            let compound = bench.document().compounds()[0].id();
            let edit = CompoundEdit::Remove { compound };
            bench.run(EditorCommand::Compound(edit));
        })],
        Kind::ImportCard => &[("отменили ввоз", |bench| {
            let import = bench.app().imports.jobs()[0].id();
            bench.app().imports.remove(import);
        })],
    }
}

/// Дорога туда и обратно.
type Journey = (&'static str, [fn(&mut Bench); 2]);

/// Уйти от вещи и вернуться можно от любой. На каждой остановке Delete не о ней.
const JOURNEYS: [Journey; 2] = [
    (
        "другой монтаж",
        [
            |bench| {
                let compound = bench.document().compounds()[0].id();
                bench.app().open_sequence(SequenceId::Compound(compound));
            },
            |bench| bench.app().open_sequence(SequenceId::Root),
        ],
    ),
    (
        "другая ветка",
        [
            |bench| {
                let variants = bench.app().controller.variants();
                let other = variants
                    .iter()
                    .map(|own| own.id)
                    .find(|id| *id != VariantId::MAIN);
                assert!(bench.app().show_variant(other.unwrap()));
            },
            |bench| assert!(bench.app().show_variant(VariantId::MAIN)),
        ],
    ),
];

impl Bench {
    fn document(&mut self) -> &Project {
        self.app().document()
    }

    /// Меняет путь мимо ручек на кадре.
    #[track_caller]
    pub(super) fn redraw(&mut self, change: fn(&PenPath) -> Option<PenPath>) {
        let clip: ClipId = self.hosts.path;
        let document = self.document();
        let known: &Clip = document.clip(clip).unwrap();
        let path = known.shape().unwrap().path_at(seconds(0.0)).unwrap();
        let form = [(
            ShapeKnob::Form.id(),
            KnobValue::Form(change(&path).unwrap().form()),
        )];
        let moment = EditMoment::new(document, seconds(8.0));
        let command = commands_for_shape_knobs(known, &form, moment).pop();
        self.run(command.unwrap());
    }

    #[track_caller]
    fn reshape_mask(&mut self, edit: ContourEdit) {
        let clip = self.hosts.path;
        let mask = self.document().clip(clip).unwrap().masks().masks()[1].id();
        let edit = MaskEdit::Points { mask, edit };
        self.run(EditorCommand::EditClipMask { clip, edit });
    }

    #[track_caller]
    fn cut(&mut self, from: f64, to: f64) {
        self.run(EditorCommand::RemoveRanges {
            ranges: vec![TimeRange::assume(seconds(from), seconds(to))],
            gap: GapPolicy::Close,
            spared: Vec::new(),
        });
    }

    /// Жмёт Delete дважды. Отвечает, что при этом изменилось.
    fn harm_of_delete(&mut self) -> Vec<String> {
        let mut harm = Vec::new();
        for press in 1..=2 {
            let (document, stood) = (self.document().clone(), self.counts());
            self.app().state.last_notice = None;
            self.window.press(Modifiers::NONE, Key::Delete);
            for ((kind, was), (_, is)) in stood.into_iter().zip(self.counts()) {
                if was != is {
                    harm.push(format!("{press}-й Delete: {kind:?} было {was}, стало {is}"));
                }
            }
            if *self.document() != document {
                harm.push(format!("{press}-й Delete: проект изменился"));
            }
            if self.app().state.last_notice.is_none() {
                harm.push(format!("{press}-й Delete: окно промолчало"));
            }
        }
        harm
    }

    pub(super) fn undo_all(&mut self, before: &Project) {
        for _ in 0..8 {
            if self.document() == before {
                return;
            }
            self.app().apply_actions(vec![EditorAction::Undo]);
        }
        assert!(self.document() == before, "не отменилось");
    }
}

/// Выбрал → вещи на прежнем месте нет → Delete. Потом её вернули отменой → снова Delete.
#[test]
fn delete_leaves_alone_what_took_the_place_of_the_chosen() {
    let mut bench = Bench::new();
    let before = bench.document().clone();
    let mut wrong = Vec::new();
    for (kind, own) in TABLE {
        assert!(
            *kind == Kind::Nothing || !roads(*kind).is_empty(),
            "{kind:?}"
        );
        for (road, leave) in roads(*kind) {
            (own.choose)(&mut bench);
            bench.window.settle();
            leave(&mut bench);
            bench.window.settle();
            let harm = bench.harm_of_delete();
            wrong.extend(
                harm.into_iter()
                    .map(|harm| format!("{kind:?}, {road}: {harm}")),
            );
            bench.undo_all(&before);
            bench.window.settle();
            // Вернувшиеся клипы отмена выделяет, и Delete о них: это видно. Остальное вернулось невыбранным.
            if bench.app().state.last_choice() != LastChoice::Clips {
                let harm = bench.harm_of_delete();
                let told = |harm| format!("{kind:?}, {road} и отменили: {harm}");
                wrong.extend(harm.into_iter().map(told));
            }
            bench.undo_all(&before);
            bench.put_away();
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Выбрал → ушёл в другое место → Delete → вернулся → Delete.
#[test]
fn delete_forgets_the_choice_with_the_place() {
    let mut bench = Bench::new();
    bench.app().controller.make_variant("Try").unwrap();
    bench.window.settle();
    let mut wrong = Vec::new();
    for (kind, _) in TABLE {
        for (journey, stops) in JOURNEYS {
            (row(*kind).choose)(&mut bench);
            bench.window.settle();
            for (stop, go) in ["ушли", "вернулись"].into_iter().zip(stops) {
                go(&mut bench);
                bench.window.settle();
                let harm = bench.harm_of_delete();
                let told = |harm| format!("{kind:?}, {journey}, {stop}: {harm}");
                wrong.extend(harm.into_iter().map(told));
            }
            bench.put_away();
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// У формы пути ключи: сперва четыре точки, потом три. Курсор ушёл к трём, и под номером выбранной теперь соседняя.
#[test]
fn delete_forgets_the_point_when_the_path_becomes_another() {
    let mut bench = Bench::new();
    (row(Kind::Knot).choose)(&mut bench);
    let clip = bench.hosts.path;
    let known = bench.document().clip(clip).unwrap();
    let path = known.shape().unwrap().path_at(seconds(0.0)).unwrap();
    let forms = [(0.0, path.clone()), (1.0, path.without_point(0).unwrap())];
    for (at, path) in forms {
        bench.run(EditorCommand::SetClipKeyframe {
            clip,
            parameter: KeyframeParameter::Shape(ShapeKnob::Form.id()),
            at: seconds(at),
            value: KnobValue::Form(path.form()),
        });
    }
    let last = bench.app().state.last_choice();
    assert_eq!(last, LastChoice::Knot { clip, index: 1 }, "точка на месте");
    bench.window.seek(9.5);
    assert_eq!(bench.harm_of_delete(), Vec::<String>::new());
    bench.window.seek(8.0);
    assert_eq!(bench.harm_of_delete(), Vec::<String>::new());
}

/// Слова видны на своей вкладке. Ушли с неё и вернулись — они выбраны по-прежнему, а пока их не видно, Delete не о них.
#[test]
fn words_are_the_choice_again_when_their_tab_is_back() {
    let mut bench = Bench::new();
    (row(Kind::Words).choose)(&mut bench);
    bench.window.settle();
    bench.app().state.library.select_tab(LibraryTab::Media);
    bench.window.settle();
    assert_eq!(bench.harm_of_delete(), Vec::<String>::new());
    bench.app().state.library.select_tab(LibraryTab::Subtitles);
    bench.window.settle();
    assert_eq!(bench.app().state.last_choice(), LastChoice::Words);
    let hosts = bench.hosts;
    let was = (row(Kind::Words).count)(bench.app(), &hosts);
    bench.window.press(Modifiers::NONE, Key::Delete);
    let is = (row(Kind::Words).count)(bench.app(), &hosts);
    assert_eq!(is, was - 1);
}
