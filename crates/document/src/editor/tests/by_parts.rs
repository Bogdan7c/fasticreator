//! Работу берут по частям, в любом порядке, а рядом правят. Что не взяли, то осталось в сравнении: молча не пропадает ничего.
use super::{
    accepting::{ANN, Two},
    dice::{Dice, clips_where, random_command, random_place, reopened, rich_document, runs},
    merging::random_base,
    music::{inserted, note, place as play},
    pairs::{fold, turn},
    *,
};
use crate::{
    editor::{NotAccepted, Signature},
    model::{
        difference::DocumentObject,
        dispute::{Part, Unit},
        effects::BuiltInEffect,
        ids::EffectId,
        keyframe::StyleParameter,
        knowledge::Knowledge,
        performance::Repeats,
        project::{
            CannotChoose, Choice, Clip, ClipSpec, Difference, GapPolicy, LinkPolicy, NewPlay,
            NoteChange, NoteEdit, PatternEdit, Pick, Place, SequenceId, Sides, Track,
            TrackEffectChange, Whose,
        },
        sound_mix::{Balance, Volume},
    },
};
use std::collections::{BTreeMap, BTreeSet};

fn compared(two: &Two) -> Vec<Difference> {
    let sides = Sides {
        base: &two.base,
        ours: two.document(),
        theirs: two.branch.confirmed_document(),
    };
    sides.differences(&Knowledge::default())
}

/// Предлагает ли сравнение взять эту настройку дорожки: саму или вместе со всей дорожкой.
fn is_offered(found: &[Difference], track: TrackId, part: &'static str) -> bool {
    let is_track = |unit: &Unit| {
        let is_part = unit.part == Part::Whole || unit.part == Part::Named(part);
        unit.object == DocumentObject::Track(track) && is_part
    };
    let mut open = found
        .iter()
        .filter(|one| matches!(one.whose, Whose::Theirs | Whose::Disputed));
    open.any(|one| is_track(&one.unit))
}

fn state(track: TrackId, state: TrackState) -> EditorCommand {
    EditorCommand::SetTrackState { track, state }
}

fn delete(clips: Vec<ClipId>) -> EditorCommand {
    EditorCommand::DeleteClips {
        clips,
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    }
}

/// В главной дорожку приглушили, а в ветке убавили и сняли с неё последний клип. Взяли только удаление: громкость ветки ещё ждёт
/// решения, и берётся она потом так же, как взялась бы сразу.
#[test]
fn a_setting_beside_the_accepted_deletion_still_waits() {
    let (mut two, it) = Two::scene();
    let track = it.audio_track;
    let quiet = Volume::from_db(-6.0);
    two.main(state(track, TrackState::Muted(true)));
    two.branch(state(track, TrackState::Volume(quiet)));
    two.branch(delete(vec![it.audio]));
    let gone = Pick::Object(DocumentObject::Clip(it.audio));
    let accepted = two.accept(Choice::Only(vec![gone]));
    // Дорожку никто не убирал: ни взятой, ни оставленной она не названа.
    let named = accepted.taken.iter().map(|unit| unit.object);
    assert!(named.eq([DocumentObject::Clip(it.audio)]));
    assert_eq!((accepted.pulled, accepted.left), (vec![], vec![]));
    let kept = two.document().track(track).unwrap();
    assert!(kept.muted() && kept.clips().is_empty());
    assert_eq!(kept.mix().volume, Volume::default());
    assert!(is_offered(&compared(&two), track, "mix.volume"));
    two.accept(Choice::Everything);
    let kept = two.document().track(track).unwrap();
    assert!(kept.muted());
    assert_eq!(kept.mix().volume, quiet);
}

/// То же о соло, которое на дорожке уже стояло: сняли его в ветке — снимется и в главной, а не «вернётся» отсюда.
#[test]
fn a_solo_taken_off_beside_the_accepted_deletion_still_waits() {
    let it = super::pairs::scene();
    let track = it.audio_track;
    let mut editor = EditorController::new(it.document.clone());
    let solo = |on| state(track, TrackState::Solo(on));
    editor.apply(Place::MAIN, solo(true)).unwrap();
    let mut two = Two::from(editor.confirmed_document().clone());
    let quiet = TrackState::Volume(Volume::from_db(-6.0));
    two.main(state(track, TrackState::Muted(true)));
    two.branch(solo(false));
    two.branch(state(track, quiet));
    two.branch(delete(vec![it.audio]));
    let gone = Pick::Object(DocumentObject::Clip(it.audio));
    two.accept(Choice::Only(vec![gone]));
    // Начало ветки пережило и файл: проект могли закрыть между двумя приёмами.
    two.base = crate::editor::Sprout::tidied_base(reopened_as_is(&two.base));
    assert!(is_offered(&compared(&two), track, "mix.solo"));
    two.accept(Choice::Everything);
    assert!(!two.document().track(track).unwrap().mix().solo);
}

fn melody() -> NewPlay {
    NewPlay::Notes {
        notes: vec![note(0, 60.0), note(1, 63.0)],
        length: None,
        repeats: Repeats::Round,
    }
}

/// Клип, паттерн и графика есть у обеих сторон, а начало о них не знает: часть работы приняли, и начало отступило. Правили их
/// по-разному, и общими они не считаются: сделанное в ветке сравнение показывает, спором или нет, но не прячет.
#[test]
fn what_both_have_and_edited_apart_is_not_agreed() {
    type Edit = fn(&Project, f64) -> (Place, EditorCommand);
    let title: Edit = |document, value| {
        let new = clips_where(document, |clip| clip.start() == seconds(70.0))[0];
        (Place::MAIN, turn(new, StyleParameter::Opacity, value))
    };
    let pitch: Edit = |document, value| {
        let (pattern, own) = document.band().patterns().iter().next().unwrap();
        let change = NoteChange {
            pitch: Some(value as f32),
            ..NoteChange::default()
        };
        let note = own.notes().next().unwrap().1;
        let edit = PatternEdit::Notes(vec![NoteEdit::Change { note, change }]);
        (Place::MAIN, EditorCommand::EditPattern { pattern, edit })
    };
    let inside: Edit = |document, value| {
        let graphic = SequenceId::Compound(document.compounds()[0].id());
        let clip = document.montage(graphic).unwrap().clips().next().unwrap();
        (
            Place::of(graphic),
            turn(clip.id(), StyleParameter::Opacity, value),
        )
    };
    let spec = ClipSpec::text("New", "Hello", range(70.0, 72.0));
    let (_, it) = Two::scene();
    let made: [(EditorCommand, Edit); 3] = [
        (EditorCommand::ConnectClip { spec }, title),
        (play("bell", range(60.0, 64.0), melody()), pitch),
        (fold(it.title), inside),
    ];
    for (make, edit) in made {
        let name = format!("{make:?}");
        let (mut two, _) = Two::scene();
        two.main(make);
        let older = two.base.clone();
        let mut two = Two::from(two.document().clone());
        two.base = older;
        let (place, ours) = edit(two.document(), 62.0);
        two.main.apply(place, ours).unwrap();
        let (place, theirs) = edit(two.branch.confirmed_document(), 67.0);
        two.branch.apply(place, theirs).unwrap();
        let found = compared(&two);
        let open = |one: &Difference| matches!(one.whose, Whose::Theirs | Whose::Disputed);
        assert!(found.iter().any(open), "{name}: {found:#?}");
        // И взять всё разом, не спросив, нельзя: сделанное рукой пропало бы.
        assert!(matches!(two.refusal(), NotAccepted::Conflict(_)), "{name}");
    }
}

/// В графику положили звук, и взяли только его: звуковую половину её копии документ завёл сам. Номер этой половины выдан вместе с
/// принятым, и следующее принятие на него не натыкается.
#[test]
fn what_the_accepted_part_made_is_numbered_once() {
    let mut two = Two::from(rich_document());
    let graphic = two.document().compounds()[0].id();
    let inside = Place::of(SequenceId::Compound(graphic));
    let bell = play("bell", range(1.0, 3.0), melody());
    let placed = two.branch.apply(inside, bell).unwrap();
    let bell = Pick::Object(DocumentObject::Clip(inserted(placed.change())));
    // Свою половину ветка тут же убрала в другую графику, и взять её оттуда нельзя.
    let copies =
        |document: &Project| clips_where(document, |clip| clip.compound() == Some(graphic));
    let folded = EditorCommand::Compound(CompoundEdit::Fold {
        clips: copies(two.branch.confirmed_document()),
        links: LinkPolicy::PreserveLinks,
        center: None,
    });
    two.branch(folded);
    let before = clips_where(two.document(), |_| true);
    two.accept(Choice::Only(vec![bell]));
    let halves = clips_where(two.document(), |clip| !before.contains(&clip.id()));
    assert_eq!(halves.len(), 1, "у копии графики появился звук");
    let title = clips_where(&two.base, |clip| clip.text_presentation().is_some())[0];
    two.branch(turn(title, StyleParameter::Opacity, 40.0));
    let opacity = Pick::Object(DocumentObject::Clip(title));
    let accepted = two.prepare(Choice::Only(vec![opacity])).unwrap();
    let released = two.main.publish(accepted.ready, &Signature::of(ANN));
    assert!(released.is_ok(), "{released:?}");
}

/// Дорожка у обеих сторон пустая и настроенная, и начало её помнит. В ветке настройку вернули, и дорожка ушла, а рукой на неё
/// положили клип. Убирать её никто не просил, и спорить не о чем.
#[test]
fn a_track_that_left_by_itself_is_not_disputed_with_a_clip_on_it() {
    let (mut two, it) = Two::scene();
    let track = it.text_track;
    two.main(state(track, TrackState::Muted(true)));
    two.branch(state(track, TrackState::Visibility(false)));
    two.branch(delete(vec![it.title]));
    let gone = Pick::Object(DocumentObject::Clip(it.title));
    two.accept(Choice::Only(vec![gone]));
    two.branch(state(track, TrackState::Visibility(true)));
    assert!(two.branch.confirmed_document().track(track).is_none());
    two.main(EditorCommand::MoveClip {
        clip: it.other_title,
        to_track: track,
        start: seconds(30.0),
    });
    two.main(state(track, TrackState::Muted(false)));
    let refusal = two.refusal();
    assert_eq!(refusal, NotAccepted::Cannot(CannotChoose::Nothing));
    // И в свою ветку свежее берётся так же, без спора.
    let sides = Sides {
        base: &two.base,
        ours: two.branch.confirmed_document(),
        theirs: two.document(),
    };
    let merged = sides.merge(&Knowledge::default()).unwrap();
    let kept = merged.track(track).unwrap();
    assert_eq!(kept.clips()[0].id(), it.other_title);
}

/// Документ после файла, каким его прочитали, без уборки.
fn reopened_as_is(document: &Project) -> Project {
    let bytes = crate::project_file::encode(document).unwrap();
    crate::project_file::decode(&bytes).unwrap()
}

/// Настройки, которые здесь крутят, — под теми же именами, какими их зовёт сравнение.
fn settings_of(track: &Track) -> [(&'static str, String); 6] {
    let mix = track.mix();
    [
        ("muted", track.muted().to_string()),
        ("visible", track.visible().to_string()),
        ("locked", track.locked().to_string()),
        ("mix.solo", mix.solo.to_string()),
        ("mix.volume", format!("{:?}", mix.volume)),
        ("mix.balance", format!("{:?}", mix.balance)),
    ]
}

fn effects_of(track: &Track) -> BTreeSet<EffectId> {
    let effects = track.effects().instances().iter();
    effects.map(|effect| effect.id()).collect()
}

/// Настройки дорожек, о которых ветка и главная уже договорились: какими они были в начале и какими их взяли. Считает их сама
/// проверка, а не начало ветки.
type Agreed = BTreeMap<(TrackId, &'static str), String>;

fn all_settings(document: &Project) -> Agreed {
    let tracks = document.tracks().iter();
    let settings = tracks
        .flat_map(|track| settings_of(track).map(|(part, value)| ((track.id(), part), value)));
    settings.collect()
}

struct Studio {
    two: Two,
    agreed: Agreed,
    /// Эффекты, которые положили в ветке.
    effects: BTreeMap<EffectId, TrackId>,
    dice: Dice,
    told: String,
}

impl Studio {
    fn new(run: u64) -> Self {
        let document = rich_document();
        Self {
            agreed: all_settings(&document),
            two: Two::from(document),
            effects: BTreeMap::new(),
            dice: Dice::new(run + 1_700_000),
            told: format!("прогон {run}\n"),
        }
    }

    fn turn(&mut self, track: TrackId) -> EditorCommand {
        let on = self.dice.roll(2) == 0;
        let level = [-6.0, 0.0, 3.0][self.dice.roll(3)];
        match self.dice.roll(8) {
            0 => state(track, TrackState::Muted(on)),
            1 => state(track, TrackState::Visibility(on)),
            2 | 3 => state(track, TrackState::Solo(on)),
            4 | 5 => state(track, TrackState::Volume(Volume::from_db(level))),
            6 => state(
                track,
                TrackState::Balance(Balance::from_percent(level * 10.0)),
            ),
            _ => EditorCommand::ChangeTrackEffects {
                track,
                change: TrackEffectChange::Add(BuiltInEffect::HighPass.into()),
            },
        }
    }

    /// Правка дорожки: настройка, удаление всего, что на ней лежит, или чужой клип, переехавший на неё.
    fn edit(&mut self, seen: &Project) -> Option<EditorCommand> {
        let tracks: Vec<TrackId> = seen.tracks().iter().map(Track::id).collect();
        let track = self.dice.pick(&tracks)?;
        let own = seen.track(track)?;
        let clips: Vec<ClipId> = own.clips().iter().map(Clip::id).collect();
        Some(match self.dice.roll(6) {
            0 | 1 if !clips.is_empty() => delete(clips),
            2 => {
                let alike = clips_where(seen, |_| true).into_iter();
                let alike = alike.filter(|clip| {
                    let track = seen.track_of_clip(*clip);
                    track.is_some_and(|track| track.kind() == own.kind())
                });
                EditorCommand::MoveClip {
                    clip: self.dice.pick(&alike.collect::<Vec<_>>())?,
                    to_track: track,
                    start: self.dice.moment(60.0),
                }
            }
            _ => self.turn(track),
        })
    }

    fn work_in_branch(&mut self) {
        let before = self.two.branch.confirmed_document().clone();
        let Some(command) = self.edit(&before) else {
            return;
        };
        self.told.push_str(&format!("ветка {command:?}\n"));
        if self.two.branch.apply(Place::MAIN, command).is_err() {
            return;
        }
        let after = self.two.branch.confirmed_document().clone();
        for track in after.tracks() {
            let was = before.track(track.id());
            let fresh = effects_of(track).into_iter();
            let fresh =
                fresh.filter(|effect| was.is_none_or(|was| !effects_of(was).contains(effect)));
            self.effects
                .extend(fresh.map(|effect| (effect, track.id())));
        }
    }

    fn work_by_hand(&mut self) {
        let seen = self.two.document().clone();
        if let Some(command) = self.edit(&seen) {
            self.told.push_str(&format!("рука {command:?}\n"));
            let _ = self.two.main.apply(Place::MAIN, command);
        }
    }

    /// Берёт одну часть или объект, всё, кроме них, или всё сразу.
    fn accept(&mut self) -> bool {
        let found = compared(&self.two);
        let open: Vec<Unit> = found
            .iter()
            .filter(|one| one.whose == Whose::Theirs)
            .map(|one| one.unit)
            .collect();
        let Some(unit) = self.dice.pick(&open) else {
            return false;
        };
        let pick = [Pick::Part(unit), Pick::Object(unit.object)][self.dice.roll(2)];
        let choice = match self.dice.roll(5) {
            0..3 => Choice::Only(vec![pick]),
            3 => Choice::Except(vec![pick]),
            _ => Choice::Everything,
        };
        self.told.push_str(&format!("берут {choice:?}\n"));
        let before = self.two.document().clone();
        let accepted = match self.two.prepare(choice) {
            Ok(accepted) => accepted,
            Err(NotAccepted::Conflict(_) | NotAccepted::Cannot(CannotChoose::Nothing)) => {
                return false;
            }
            Err(error) => panic!("{}{error:?}", self.told),
        };
        self.two.release(&accepted);
        let taken = |track, part| {
            let mut taken = accepted.taken.iter();
            taken.any(|unit| {
                let is_part = unit.part == Part::Whole || unit.part == Part::Named(part);
                unit.object == DocumentObject::Track(track) && is_part
            })
        };
        let after = self.two.document();
        // Чего не брали, того рука у себя не увидит.
        for track in after.tracks() {
            let Some(was) = before.track(track.id()) else {
                continue;
            };
            for (now, was) in settings_of(track).into_iter().zip(settings_of(was)) {
                assert!(
                    now == was || taken(track.id(), now.0),
                    "{}{:?}: само стало {now:?} вместо {was:?}",
                    self.told,
                    track.id()
                );
            }
        }
        let branch = all_settings(self.two.branch.confirmed_document());
        let main = all_settings(self.two.document());
        // Договорились о том, что взяли, и о том, что обе стороны и так сделали одинаково.
        let settled = branch.into_iter().filter(|((track, part), value)| {
            taken(*track, *part) || main.get(&(*track, *part)) == Some(value)
        });
        let settled: Vec<_> = settled.collect();
        self.agreed.extend(settled);
        self.effects.retain(|effect, _| {
            let unit = DocumentObject::Effect(*effect);
            !accepted.taken.iter().any(|taken| taken.object == unit)
        });
        true
    }

    /// Всё, чего ветка хочет, а главная ещё не взяла, сравнение предлагает.
    fn check(&self) {
        let found = compared(&self.two);
        let (main, branch) = (self.two.document(), self.two.branch.confirmed_document());
        let by_hand = all_settings(main);
        for ((track, part), wanted) in all_settings(branch) {
            let known = self.agreed.get(&(track, part));
            if known == Some(&wanted) || by_hand.get(&(track, part)) == Some(&wanted) {
                continue;
            }
            assert!(
                is_offered(&found, track, part),
                "{}{track:?} {part} = {wanted} пропало: {found:#?}",
                self.told
            );
        }
        for (effect, track) in &self.effects {
            let has = |document: &Project| {
                let track = document.track(*track);
                track.is_some_and(|track| effects_of(track).contains(effect))
            };
            if !has(branch) || has(main) {
                continue;
            }
            let is_told = found.iter().any(|one| {
                let is_open = matches!(one.whose, Whose::Theirs | Whose::Disputed);
                let whole = [
                    DocumentObject::Effect(*effect),
                    DocumentObject::Track(*track),
                ];
                is_open && whole.contains(&one.unit.object)
            });
            assert!(is_told, "{}{effect:?} пропал", self.told);
        }
    }
}

/// Случайные правки прямо в документе: номера у него с веткой общие, и дважды один не выдадут.
fn random_edits(dice: &mut Dice, editor: &mut EditorController, edits: usize) -> String {
    let mut told = String::new();
    for _ in 0..edits {
        let document = editor.confirmed_document().clone();
        let place = random_place(dice, &document);
        let seen = document.seen_from(place, &Knowledge::default()).unwrap();
        if let Some(command) = random_command(dice, &seen) {
            told.push_str(&format!("{place:?} {command:?}\n"));
            let _ = editor.apply(place, command);
        }
    }
    told
}

/// Работают с обеих сторон как угодно, а берут по частям. Часть, которую предложило сравнение и не взяло принятие, оно
/// предлагает и дальше: сама она или то, внутри чего она лежит.
#[test]
fn random_parts_that_were_not_taken_are_still_offered() {
    let [accepted, checked] = take_at_random(runs());
    assert!(accepted > 20 && checked > 20, "{accepted} {checked}");
}

/// Редкие случаи, на которых эта проверка уже падала. 123: половину звука графики завёл пересчёт, и её номер просили второй раз.
/// 731: с дорожки унесли последний клип оба, и общее начало её потеряло.
#[test]
fn rare_parts_that_were_not_taken_are_still_offered() {
    let [accepted, _] = take_at_random([123, 731]);
    assert!(accepted > 0);
}

/// Сколько раз приняли и сколько невзятых частей после этого нашли.
fn take_at_random(runs: impl IntoIterator<Item = u64>) -> [usize; 2] {
    let (mut accepted, mut checked) = (0, 0);
    for run in runs {
        let mut dice = Dice::new(run + 1_900_000);
        let mut two = Two::from(random_base(&mut dice));
        for step in 0..8 {
            let work = random_edits(&mut dice, &mut two.branch, 2);
            let by_hand = random_edits(&mut dice, &mut two.main, 1);
            let theirs = two.branch.confirmed_document().clone();
            let found = compared(&two);
            let is_theirs = |one: &&Difference| one.whose == Whose::Theirs;
            let open: Vec<Unit> = found.iter().filter(is_theirs).map(|one| one.unit).collect();
            let Some(unit) = dice.pick(&open) else {
                continue;
            };
            let picks = vec![[Pick::Part(unit), Pick::Object(unit.object)][dice.roll(2)]];
            let choice = [Choice::Only(picks.clone()), Choice::Except(picks)][dice.roll(2)].clone();
            let told = format!(
                "прогон {run}, шаг {step}\nв ветке\n{work}рукой\n{by_hand}берут {choice:?}\n"
            );
            let Ok(taken) = two.prepare(choice) else {
                continue;
            };
            let ready = taken.ready.clone();
            let released = two.main.publish(ready, &Signature::of(ANN));
            assert!(released.is_ok(), "{told}{released:?}");
            two.base = taken.base.clone();
            accepted += 1;
            let after = compared(&two);
            let still = after
                .iter()
                .filter(|one| matches!(one.whose, Whose::Theirs | Whose::Disputed));
            let still: Vec<Unit> = still.map(|one| one.unit).collect();
            // У вида графики кривая берётся целиком, под каким бы именем её ни назвали.
            let taken_units: BTreeSet<Unit> = taken.taken.iter().map(|unit| unit.curve()).collect();
            let waits = open
                .iter()
                .filter(|unit| !taken_units.contains(&unit.curve()));
            // Дорожка, с которой в ветке унесли последний клип, ушла сама: осталась она у принявшего — ждать тут нечего.
            let waits = waits.filter(|unit| match unit.object {
                DocumentObject::Track(track) => theirs.track_anywhere(track).is_some(),
                _ => true,
            });
            for unit in waits {
                let is_told = still.iter().any(|own| {
                    own.object == unit.object
                        && (own.part == Part::Whole
                            || own.part == unit.part
                            || own.curve() == unit.curve())
                });
                assert!(is_told, "{told}{unit:?} пропало: {after:#?}\n{taken:#?}");
                checked += 1;
            }
        }
    }
    [accepted, checked]
}

/// Дорожку настраивают с обеих сторон, снимают с неё последний клип, кладут другой, а работу берут по частям. Что не взято, то
/// сравнение предлагает снова, и рука чужого у себя не находит.
#[test]
fn random_settings_of_tracks_are_never_forgotten() {
    let mut accepted = 0;
    for run in runs() {
        let mut studio = Studio::new(run);
        for _ in 0..30 {
            match studio.dice.roll(5) {
                0 | 1 => studio.work_in_branch(),
                2 => studio.work_by_hand(),
                _ => accepted += usize::from(studio.accept()),
            }
            studio.check();
            let document = studio.two.document();
            assert_eq!(reopened(document).as_ref(), Ok(document), "{}", studio.told);
        }
    }
    assert!(accepted > 30, "{accepted}");
}
