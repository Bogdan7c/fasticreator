//! Delete — о том, что выбрали последним. Здесь перебраны все пары «выбрал одно, потом другое, нажал Delete»: исчезает только
//! второе, а если его убрать нельзя, не исчезает ничего и окно говорит почему.
use super::{
    EditorApp,
    editing_tests::{Window, seconds},
    transcript_tests,
};
use crate::{
    editor::{CompoundEdit, CopiesEdit, EditorAction, EditorCommand, ParticlesEdit, PinEdit},
    library::{CardKey, LibraryTab},
    media::{
        MediaPath, MediaService, MockMediaProvider, MockScenario, capability::MediaFeature,
        mock::MockOutcome,
    },
    model::{
        creative::{EffectKind, EffectPlacement},
        effects::BuiltInEffect,
        ids::{ClipId, NoteId},
        keyframe::{KeyframeParameter, StyleParameter},
        mask::{Contour, ContourPoint, MaskOwner, MaskTemplate, MaskVector},
        media::{MediaSourceSpec, MediaStreams},
        pattern::Note,
        project::{Clip, LinkPolicy, MaskEdit, NoteEdit, PatternEdit, TrackingEdit},
        settings::FrameSize,
        shape::ShapeKind,
        simulation::{ForcePush, ParticlePreset},
        sound_nodes,
        table::TableSpec,
        time::TimeRange,
        tracking::scene,
    },
    spoken::WordKey,
    state::{
        UiState,
        effect_choice::ChosenEffect,
        key_desk::KeyframeSelection,
        last_choice::{LastChoice, Placed},
        speech_selection::WordSpan,
    },
    ui::inspector::PinRequest,
};
use egui::{Key, Modifiers, Vec2};
use media_engine::transcript::SpeechProgress;
use model_store::Presence;
use sound::{Anchor, Beat};

mod collapsed;
mod elsewhere;
mod let_go;
mod out_of_sight;
mod placed;
mod same_frame;
mod twins;
mod unseen;

const OPACITY: KeyframeParameter = KeyframeParameter::Style(StyleParameter::Opacity);

/// Чем кончается Delete для выбранного.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fate {
    Removed,
    Refused,
}

/// Строка таблицы: как это выбирают, сколько таких вещей осталось и убирает ли их Delete.
struct Row {
    choose: fn(&mut Bench),
    count: fn(&EditorApp, &Hosts) -> usize,
    fate: Fate,
}

/// Из одного списка строятся и сама таблица, и разбор [`LastChoice`]. Новый вид выбора без строки здесь не соберётся.
macro_rules! table {
    ($($name:ident: $pattern:pat => $fate:ident, $choose:expr, $count:expr;)*) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        enum Kind { $($name),* }

        const TABLE: &[(Kind, Row)] = &[$((
            Kind::$name,
            Row { choose: $choose, count: $count, fate: Fate::$fate },
        )),*];

        fn kind_of(choice: LastChoice) -> Kind {
            match choice { $($pattern => Kind::$name),* }
        }
    };
}

table! {
    Nothing: LastChoice::Nothing => Refused, |bench| bench.app().state.select_nothing(), |_, _| 0;
    Clips: LastChoice::Clips => Removed,
        |bench| { let path = bench.hosts.path; bench.app().state.select_clip(path) },
        |app, hosts| usize::from(app.document().clip(hosts.path).is_some());
    Transition: LastChoice::Transition(_) => Removed,
        |bench| {
            let transition = bench.app().document().transitions()[0].id();
            bench.app().state.select_transition(transition);
        },
        |app, _| usize::from(!app.document().transitions().is_empty());
    Marker: LastChoice::Marker(_) => Removed,
        |bench| {
            let marker = bench.app().document().markers()[0].id();
            bench.app().state.select_marker(marker);
        },
        |app, _| app.document().markers().len();
    Range: LastChoice::Range => Removed,
        |bench| {
            let quiet = TimeRange::assume(seconds(17.0), seconds(17.3));
            bench.app().state.select_range(quiet);
        },
        |app, _| usize::from(app.selected_range().is_some());
    Keys: LastChoice::Keys => Removed,
        |bench| {
            let clip = bench.on_path();
            let at = seconds(1.0);
            let key = KeyframeSelection { clip, parameter: OPACITY, at };
            bench.app().state.choose_keys(vec![key]);
        },
        |app, hosts| on(app, hosts.path, |clip| {
            clip.keyframe_track(OPACITY).map_or(0, |track| track.keys().len())
        });
    Notes: LastChoice::Notes => Removed,
        |bench| {
            let bell = bench.hosts.bell;
            bench.at(bell);
            let note = notes(bench.app(), bell)[0];
            bench.app().state.choose_notes(vec![note]);
        },
        |app, hosts| notes(app, hosts.bell).len();
    Mask: LastChoice::Mask(_) => Removed,
        |bench| {
            let clip = bench.on_path();
            let mask = bench.app().document().clip(clip).unwrap().masks().masks()[0].id();
            bench.app().state.edit_mask(mask);
        },
        |app, hosts| on(app, hosts.path, |clip| clip.masks().masks().len());
    MaskPoint: LastChoice::MaskPoint { .. } => Removed,
        |bench| {
            let clip = bench.on_path();
            let mask = bench.app().document().clip(clip).unwrap().masks().masks()[1].id();
            bench.app().state.edit_mask(mask);
            bench.app().state.choose_placed(Placed::MaskPoint { mask, index: 1 });
        },
        |app, hosts| on(app, hosts.path, |clip| {
            let masks = clip.masks().masks().iter();
            masks.map(|mask| mask.contour().points().len()).sum()
        });
    Contour: LastChoice::Contour => Removed,
        |bench| {
            let clip = bench.on_path();
            let state = &mut bench.app().state;
            state.draw_mask(clip, MaskOwner::Clip);
            for x in [0.0, 40.0] {
                state.place_contour_point(MaskVector::new(x, 0.0));
            }
        },
        |app, _| app.state.mask_tool.draft().map_or(0, |draft| draft.points().len());
    PenPath: LastChoice::PenPath => Removed,
        |bench| {
            let pen = bench.take_a_pen();
            for x in [0.0, 40.0] {
                pen.place_pen_point(seconds(8.0), MaskVector::new(x, 0.0));
            }
        },
        |app, _| app.state.draw_tool.pen().map_or(0, |pen| pen.points().len());
    Pin: LastChoice::Pin { .. } => Removed,
        |bench| {
            let clip = bench.on_path();
            let pins = bench.app().document().clip(clip).unwrap().pins().unwrap();
            let pin = pins.numbers().next();
            bench.app().follow_pin_request(PinRequest::Choose { clip, pin });
        },
        |app, hosts| on(app, hosts.path, |clip| {
            clip.pins().map_or(0, |pins| pins.numbers().count())
        });
    Effect: LastChoice::Effect { .. } => Removed,
        |bench| {
            let clip = bench.on_path();
            bench.window.open_inspector_tab("Color");
            let known = bench.app().document().clip(clip).unwrap();
            let effect = known.effects().instances()[0].id();
            bench.app().state.choose_effect(clip, ChosenEffect::Placed(effect));
        },
        |app, hosts| on(app, hosts.path, |clip| clip.effects().instances().len());
    Zone: LastChoice::Zone { .. } => Removed,
        |bench| {
            let clip = bench.hosts.wall;
            bench.at(clip);
            bench.window.open_inspector_tab("Shape");
            let known = bench.app().document().clip(clip).unwrap();
            let zone = known.copies().unwrap().zones().next().unwrap();
            bench.app().state.choose_zone(clip, zone);
        },
        |app, hosts| on(app, hosts.wall, |clip| {
            clip.copies().map_or(0, |copies| copies.zones().count())
        });
    Force: LastChoice::Force { .. } => Removed,
        |bench| {
            let cloud = bench.hosts.cloud;
            bench.at(cloud);
            bench.window.open_inspector_tab("Particles");
            let known = bench.app().document().clip(cloud).unwrap();
            let force = known.simulation().unwrap().forces().next().unwrap();
            bench.app().state.choose_force(cloud, force);
        },
        |app, hosts| on(app, hosts.cloud, |clip| {
            clip.simulation().map_or(0, |own| own.forces().count())
        });
    Knot: LastChoice::Knot { .. } => Removed,
        |bench| {
            let clip = bench.on_path();
            bench.free_the_frame().choose_knot(clip, 1);
        },
        |app, hosts| on(app, hosts.path, |clip| {
            let path = clip.shape().and_then(|shape| shape.path_at(seconds(0.0)));
            path.map_or(0, |path| path.points().len())
        });
    Tracked: LastChoice::Tracked(_) => Removed,
        |bench| {
            let film = bench.hosts.film;
            bench.at(film);
            let object = bench.app().document().tracked_objects().iter().next().unwrap().id();
            bench.app().state.choose_tracked(object);
        },
        |app, _| app.document().tracked_objects().iter().count();
    Words: LastChoice::Words => Removed,
        |bench| {
            let state = &mut bench.app().state;
            state.library.select_tab(LibraryTab::Subtitles);
            let word = WordKey::of(&state.transcript.lines[0].words[1]);
            state.choose_words(WordSpan::single(word));
        },
        |app, _| {
            let words = app.state.transcript.lines.iter().flat_map(|line| &line.words);
            words.filter(|word| word.cut.is_none()).count()
        };
    Card: LastChoice::Card(CardKey::Source(_)) => Removed,
        |bench| {
            let media = bench.app().document().media_sources().iter().last().unwrap().id();
            bench.choose_card(CardKey::Source(media));
        },
        |app, _| app.document().media_sources().len();
    TableCard: LastChoice::Card(CardKey::Table(_)) => Removed,
        |bench| {
            let table = bench.app().document().tables().iter().next().unwrap().id();
            bench.choose_card(CardKey::Table(table));
        },
        |app, _| app.document().tables().iter().count();
    CompoundCard: LastChoice::Card(CardKey::Compound(_)) => Removed,
        |bench| {
            let compound = bench.app().document().compounds()[0].id();
            bench.choose_card(CardKey::Compound(compound));
        },
        |app, _| app.document().compounds().len();
    ImportCard: LastChoice::Card(CardKey::Import(_)) => Refused,
        |bench| {
            let import = bench.app().imports.jobs()[0].id();
            bench.choose_card(CardKey::Import(import));
        },
        |app, _| app.imports.jobs().len();
    TableCells: LastChoice::TableCells => Refused,
        |bench| {
            let table = bench.app().document().tables().iter().next().unwrap().id();
            bench.app().open_table(table);
        },
        |app, _| {
            let rows = app.document().tables().iter().map(|table| table.sheet().rows().len());
            rows.sum()
        };
}

/// Клипы, на которых лежит всё, что перебирает таблица.
#[derive(Clone, Copy)]
struct Hosts {
    /// Путь пера: точки, ключи, маска, булавка и эффект.
    path: ClipId,
    /// Стена копий с зоной. Точек у пути, размноженного в стену, на кадре нет, поэтому это другой клип.
    wall: ClipId,
    cloud: ClipId,
    bell: ClipId,
    film: ClipId,
}

struct Bench {
    window: Window,
    hosts: Hosts,
}

fn on(app: &EditorApp, clip: ClipId, count: impl Fn(&Clip) -> usize) -> usize {
    app.document().clip(clip).map_or(0, count)
}

fn notes(app: &EditorApp, bell: ClipId) -> Vec<NoteId> {
    let document = app.document();
    let pattern = document.clip(bell).and_then(Clip::performance);
    let pattern = pattern.and_then(|own| own.pattern());
    let pattern = pattern.and_then(|(pattern, _)| document.patterns().get(pattern));
    let notes = pattern.into_iter().flat_map(|pattern| pattern.notes());
    notes.map(|(_, note, _)| note).collect()
}

impl Bench {
    fn app(&mut self) -> &mut EditorApp {
        self.window.app()
    }

    /// Выделяет клип, если выделен не он: часть выбирают на клипе, который уже открыт.
    fn at(&mut self, clip: ClipId) {
        if self.app().state.selection().clips() != [clip] {
            self.app().state.select_clip(clip);
            // Ряды ключей, сетка нот и ручки на кадре появляются со следующим кадром.
            self.window.settle();
        }
    }

    /// На кадре работает что-то одно: пока открыт инструмент, других ручек там нет, и выбрать за них ничего нельзя.
    fn free_the_frame(&mut self) -> &mut UiState {
        let state = &mut self.app().state;
        state.mask_tool.close();
        state.pin_tool.close();
        state.draw_tool.put_away();
        state
    }

    /// Карточку выбирают там, где её видно.
    fn choose_card(&mut self, card: CardKey) {
        let state = &mut self.app().state;
        state.library.select_tab(LibraryTab::Media);
        state.choose_card(card);
    }

    fn on_path(&mut self) -> ClipId {
        let path = self.hosts.path;
        self.at(path);
        path
    }

    #[track_caller]
    fn run(&mut self, command: EditorCommand) {
        let app = self.app();
        let before = app.controller.revision();
        app.apply_actions(vec![EditorAction::Command(command)]);
        let refusal = &app.state.last_notice;
        assert_ne!(app.controller.revision(), before, "отказ: {refusal:?}");
        self.window.settle();
    }

    #[track_caller]
    fn chosen(&mut self) -> ClipId {
        self.app().state.selection().clips()[0]
    }

    fn new() -> Self {
        let (mut window, speech, _) = transcript_tests::window(Presence::Ready);
        window.harness.set_size(Vec2::new(1700.0, 1300.0));
        window.click("Transcribe");
        let phrases = [("раз два три", 1.0), ("четыре пять", 5.0)];
        transcript_tests::say(&speech, &phrases);
        speech.state().progress = Some(SpeechProgress::Ready);
        window.settle();
        let film = window.video(0);
        let hosts = Hosts {
            path: film,
            wall: film,
            cloud: film,
            bell: film,
            film,
        };
        let mut bench = Self { window, hosts };
        bench.fill_the_film();
        bench.window.seek(8.0);
        bench.draw_a_path();
        bench.build_a_wall();
        bench.blow_a_cloud();
        bench.ring_a_bell();
        bench.fill_the_library();
        // Ключи выбирают в рядах: свёрнутых не видно.
        bench.app().state.timeline.keys.open();
        bench.app().state.select_nothing();
        bench.window.settle();
        bench
    }

    /// Переход на склейке, маркер и предмет, найденный в ролике.
    fn fill_the_film(&mut self) {
        let film = self.hosts.film;
        self.window.seek(4.0);
        self.app().state.select_clip(film);
        self.window.press(Modifiers::CTRL, Key::B);
        self.app()
            .add_library_transition(crate::test_support::knob("wipe"));
        self.run(EditorCommand::AddMarker { at: seconds(7.0) });
        // Предмет едет по другому ролику: у того, где говорят, размер кадра неизвестен.
        let streams = MediaStreams {
            video: true,
            audio: false,
        };
        let frame = FrameSize::new(1920, 1080).unwrap();
        let spec = MediaSourceSpec::new("car.mp4", streams, seconds(10.0));
        let spec = spec.with_video_frame_size(frame);
        self.run(EditorCommand::AddMediaSource { spec });
        let media = self.app().document().media_sources()[1].id();
        self.app().state.choose_card(CardKey::Source(media));
        self.window.press(Modifiers::NONE, Key::E);
        self.hosts.film = self.chosen();
        self.run(EditorCommand::EditTracking(TrackingEdit::Add {
            object: Box::new(scene::object_spec(media)),
            attach: None,
            at: seconds(8.0),
            lay: None,
            when_hidden: Default::default(),
        }));
    }

    /// Перо предлагает вкладка графики.
    fn take_a_pen(&mut self) -> &mut UiState {
        let state = self.free_the_frame();
        state.library.select_tab(LibraryTab::Graphics);
        state.draw_tool.pick(ShapeKind::Path);
        state
    }

    fn draw_a_path(&mut self) {
        let pen = self.take_a_pen();
        for (x, y) in [(-90.0, 0.0), (0.0, -60.0), (90.0, 0.0), (0.0, 60.0)] {
            pen.place_pen_point(seconds(8.0), MaskVector::new(x, y));
        }
        self.window.settle();
        self.window.press(Modifiers::NONE, Key::Enter);
        let clip = self.chosen();
        self.hosts.path = clip;
        self.run(EditorCommand::AddClipEffect {
            clip,
            kind: EffectKind::from(BuiltInEffect::GaussianBlur),
            placement: EffectPlacement::Last,
        });
        let (place, at) = (MaskVector::ZERO, seconds(0.0));
        let edit = PinEdit::Add { place, at };
        self.run(EditorCommand::EditPins { clip, edit });
        // У второй маски контур из четырёх точек: их выбирают по одной.
        let corners = [(-60.0, -60.0), (60.0, -60.0), (60.0, 60.0), (-60.0, 60.0)];
        let corners = corners.map(|(x, y)| ContourPoint::corner(MaskVector::new(x, y)));
        let contour = Contour::new(corners.to_vec()).unwrap();
        for template in [
            MaskTemplate::whole_picture(0.5),
            MaskTemplate::drawn(&contour),
        ] {
            let owner = MaskOwner::Clip;
            let edit = MaskEdit::Add { owner, template };
            self.run(EditorCommand::EditClipMask { clip, edit });
        }
        for (at, value) in [(1.0, 40.0), (2.0, 80.0)] {
            self.run(EditorCommand::SetClipKeyframe {
                clip,
                parameter: OPACITY,
                at: seconds(at),
                value: f32::into(value),
            });
        }
    }

    fn build_a_wall(&mut self) {
        self.app().create_shape(ShapeKind::Ellipse);
        self.window.settle();
        let clip = self.chosen();
        self.hosts.wall = clip;
        for edit in [
            CopiesEdit::Add(Box::default()),
            CopiesEdit::AddZone {
                place: MaskVector::ZERO,
                radius: 100.0,
            },
        ] {
            self.run(EditorCommand::EditCopies { clip, edit });
        }
    }

    fn blow_a_cloud(&mut self) {
        self.app().create_particles(ParticlePreset::all()[0].id());
        self.window.settle();
        let clip = self.chosen();
        self.hosts.cloud = clip;
        let edit = ParticlesEdit::AddForce {
            push: ForcePush::ALL[0],
            place: MaskVector::ZERO,
            radius: 100.0,
        };
        self.run(EditorCommand::EditParticles { clip, edit });
    }

    /// Инструмент с раскрытой сеткой и двумя нотами.
    fn ring_a_bell(&mut self) {
        let own = &mut self.app().state.timeline.notes.choices;
        own.height = Some(162.0);
        let bell = sound_nodes::offered_instruments().next().unwrap().id();
        self.app().place_instrument(bell, seconds(8.0), None);
        self.window.settle();
        let clip = self.chosen();
        self.hosts.bell = clip;
        let known = self.app().document().clip(clip).unwrap();
        let own = known.performance().unwrap();
        let (pattern, instrument) = (own.pattern().unwrap().0, own.instrument());
        for beat in 0..2 {
            let [from, to] = [beat, beat + 1].map(|beat| Anchor::Beat(Beat::new(beat, 0, 1)));
            let edit = PatternEdit::Notes(vec![NoteEdit::Add {
                instrument: Some(instrument),
                note: Note::new(from, to, 60.0),
            }]);
            self.run(EditorCommand::EditPattern { pattern, edit });
        }
    }

    /// Материал и графика, которые нигде не стоят, таблица и файл, который не дочитали.
    fn fill_the_library(&mut self) {
        let streams = MediaStreams {
            video: true,
            audio: false,
        };
        let spec = MediaSourceSpec::new("spare.mp4", streams, seconds(3.0));
        self.run(EditorCommand::AddMediaSource { spec });
        self.app().add_table(TableSpec {
            name: "People".to_owned(),
            sheet: sheets::read_cells("Name\nOne\nTwo").unwrap().sheet,
            file: None,
            mark: None,
        });
        self.app().close_table();
        // Клип свернули в графику, а саму графику с дорожек убрали: в библиотеке осталась карточка.
        self.app().create_shape(ShapeKind::Ellipse);
        self.window.settle();
        let clips = vec![self.chosen()];
        self.run(EditorCommand::Compound(CompoundEdit::Fold {
            clips,
            links: LinkPolicy::IgnoreLinks,
            center: None,
        }));
        self.window.press(Modifiers::NONE, Key::Delete);
        self.begin_an_import();
    }

    fn begin_an_import(&mut self) {
        let silent = MockScenario::default()
            .with_outcome(MediaFeature::SourceAnalysis, MockOutcome::PendingForever);
        self.app().media = MediaService::new(Box::new(MockMediaProvider::new(silent)));
        let path = MediaPath::new("/tmp/unfinished.mp4").unwrap();
        self.app().enqueue_imports(&[path]);
        self.window.settle();
        assert_eq!(self.app().imports.jobs().len(), 1, "файл дочитали");
    }

    /// Возвращает всё, как было: инструменты закрыты, ничего не выбрано.
    fn put_away(&mut self) {
        if self.app().imports.jobs().is_empty() {
            self.begin_an_import();
        }
        let state = &mut self.app().state;
        state.mask_tool.close();
        state.pin_tool.close();
        state.draw_tool.put_away();
        state.track_tool.close_object();
        state.tables.close();
        state.library.clear_card();
        state.timeline.range.clear();
        state.select_nothing();
        self.window.settle();
        // Вырезанный отрезок уводит курсор к себе, а клипы стоят здесь.
        self.window.seek(8.0);
    }

    fn counts(&mut self) -> Vec<(Kind, usize)> {
        let hosts = self.hosts;
        let app = &*self.app();
        let counts = TABLE
            .iter()
            .map(|(kind, row)| (*kind, (row.count)(app, &hosts)));
        counts.collect()
    }
}

fn row(kind: Kind) -> &'static Row {
    &TABLE.iter().find(|(own, _)| *own == kind).unwrap().1
}

/// Что уходит вместе с выбранным, потому что было его частью.
const fn parts_of(chosen: Kind) -> &'static [Kind] {
    match chosen {
        Kind::Clips => &[
            Kind::Keys,
            Kind::Mask,
            Kind::MaskPoint,
            Kind::Contour,
            Kind::Pin,
            Kind::Effect,
            Kind::Knot,
        ],
        Kind::TableCard => &[Kind::TableCells],
        // Слова вырезают вместе со временем, где они звучат: края отрезка показывали бы уже на другое.
        Kind::Words => &[Kind::Range],
        _ => &[],
    }
}

/// Стоит на таймлайне: пока вместо него открыта таблица, этого не видно и не стереть.
const fn is_covered_by_a_table(chosen: Kind) -> bool {
    matches!(
        chosen,
        Kind::Clips | Kind::Transition | Kind::Marker | Kind::Range | Kind::Keys | Kind::Notes
    )
}

/// Каждую вещь из таблицы выбирают после каждой другой.
#[test]
fn delete_takes_the_last_choice_whatever_was_chosen_before() {
    let mut bench = Bench::new();
    let before = bench.app().document().clone();
    let mut wrong = Vec::new();
    for (first, _) in TABLE {
        for (second, own) in TABLE {
            (row(*first).choose)(&mut bench);
            bench.window.settle();
            (own.choose)(&mut bench);
            bench.window.settle();
            let last = bench.app().state.last_choice();
            assert_eq!(kind_of(last), *second, "после {first:?}");
            let is_covered = *first == Kind::TableCells && is_covered_by_a_table(*second);
            let is_removed = own.fate == Fate::Removed && !is_covered;
            let stood = bench.counts();
            bench.app().state.last_notice = None;
            bench.window.press(Modifiers::NONE, Key::Delete);
            let left = bench.counts();
            let told = bench.app().state.last_notice.clone().unwrap_or_default();
            if told.contains("out of sight") {
                wrong.push(format!(
                    "{first:?}, {second:?}: вещь на экране, а окно её не видит"
                ));
            }
            // Второе нажатие стирает разве что следующую точку того же контура: прежний выбор целью не становится.
            bench.window.press(Modifiers::NONE, Key::Delete);
            for ((kind, was), (_, is)) in left.iter().zip(bench.counts()) {
                if is != *was && *kind != *second {
                    wrong.push(format!(
                        "{first:?}, {second:?}: второй Delete тронул {kind:?}"
                    ));
                }
            }
            for ((kind, was), (_, is)) in stood.into_iter().zip(left) {
                let expected = if is_removed && parts_of(*second).contains(&kind) {
                    0
                } else {
                    was - usize::from(is_removed && kind == *second)
                };
                if is != expected {
                    wrong.push(format!(
                        "{first:?}, {second:?}: {kind:?} было {was}, стало {is}"
                    ));
                }
            }
            if !is_removed && bench.app().state.last_notice.is_none() {
                wrong.push(format!("{first:?}, {second:?}: окно промолчало"));
            }
            for _ in 0..2 {
                if bench.app().document() != &before {
                    bench.app().apply_actions(vec![EditorAction::Undo]);
                }
            }
            assert!(
                bench.app().document() == &before,
                "{second:?}: не отменилось"
            );
            bench.put_away();
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
