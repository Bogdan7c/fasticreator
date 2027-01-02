//! Инструменты, паттерны и ноты: команды, отмена, копии, соавторы и файл.
use super::{
    pairs::{met, scene},
    *,
};
use crate::{
    editor::{Author, PhysicsEdit, Signature},
    model::{
        band::Band,
        creative::{EffectKind, EffectPlacement},
        difference::DocumentObject,
        ear::{Ear, EarSource},
        ids::{InstrumentId, NoteId, PatternId},
        instrument::{Instrument, InstrumentKind},
        keyframe::KeyframeParameter,
        lead::{KnobAddress, Lead, LeadScale, LeadSource, LeadWay},
        music::{Bpm, Key, MeterMark, Music, Scale, TempoMark},
        pattern::{Expression, Note},
        performance::{Hits, Performance, Plays, Repeats},
        physics::{Physics, PhysicsRole},
        project::{
            Clip, ClipOpError, GapPolicy, InstrumentEdit, InstrumentPlace, LinkPolicy, MediaPlace,
            MusicEdit, NewPlay, NewTrackPlace, NoteChange, NoteEdit, PatternEdit, PerformanceEdit,
            Place,
        },
        sound_nodes,
    },
    project_file::{decode, decode_fragment, encode, encode_fragment, schema::FORMAT_VERSION},
};
use effect_catalog::Settings;
use property::{Id, KnobValue};
use sound::{Anchor, Beat, Meter, ProjectTime};
use std::sync::Arc;

pub(super) fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn quarter(at: i64) -> Anchor {
    Anchor::Beat(Beat::new(at, 0, 1))
}

pub(super) fn note(from: i64, pitch: f32) -> Note {
    Note::new(quarter(from), quarter(from + 1), pitch)
}

pub(super) fn place(kind: &str, timeline: TimeRange, plays: NewPlay) -> EditorCommand {
    EditorCommand::PlaceInstrument(Box::new(InstrumentPlace {
        instrument: Instrument::new(InstrumentKind::ours(kind)),
        timeline,
        place: MediaPlace::NewTrack(NewTrackPlace::Bottom),
        plays,
    }))
}

fn melody() -> NewPlay {
    NewPlay::Notes {
        notes: vec![note(0, 60.0), note(1, 63.0), note(2, 67.0)],
        length: None,
        repeats: Repeats::Once,
    }
}

/// Проект с одним колоколом на четыре секунды, то есть на восемь четвертей.
pub(super) struct Band1 {
    pub(super) editor: Viewer,
    pub(super) clip: ClipId,
}

pub(super) fn bell() -> Band1 {
    let mut editor = Viewer::new(Project::new(ProjectSettings::default()));
    apply_ok(&mut editor, place("bell", range(0.0, 4.0), melody()));
    let clip = players(editor.document())[0];
    Band1 { editor, clip }
}

fn players(document: &Project) -> Vec<ClipId> {
    let clips = document.clips_everywhere();
    let playing = clips.filter(|clip| clip.performance().is_some());
    playing.map(Clip::id).collect()
}

fn performance(document: &Project, clip: ClipId) -> &Performance {
    document.clip(clip).unwrap().performance().unwrap()
}

fn pattern_of(document: &Project, clip: ClipId) -> PatternId {
    performance(document, clip).pattern().unwrap().0
}

fn notes_of(document: &Project, clip: ClipId) -> Vec<(NoteId, f32)> {
    let pattern = document.patterns().get(pattern_of(document, clip)).unwrap();
    let notes = pattern.notes().map(|(_, id, note)| (id, note.pitch));
    notes.collect()
}

fn pitches(document: &Project, clip: ClipId) -> Vec<f32> {
    let notes = notes_of(document, clip).into_iter();
    notes.map(|(_, pitch)| pitch).collect()
}

fn to_notes(document: &Project, clip: ClipId, edits: Vec<NoteEdit>) -> EditorCommand {
    EditorCommand::EditPattern {
        pattern: pattern_of(document, clip),
        edit: PatternEdit::Notes(edits),
    }
}

fn repitch(note: NoteId, pitch: f32) -> NoteEdit {
    let change = NoteChange {
        pitch: Some(pitch),
        ..NoteChange::default()
    };
    NoteEdit::Change { note, change }
}

fn turn_knob(instrument: InstrumentId, knob: &str, value: f32) -> EditorCommand {
    EditorCommand::EditInstrument {
        instrument,
        edit: InstrumentEdit::SetKnobs([(id(knob), value.into())].into()),
    }
}

fn delete(clip: ClipId) -> EditorCommand {
    EditorCommand::DeleteClips {
        clips: vec![clip],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    }
}

fn split(clip: ClipId, at: f64) -> EditorCommand {
    EditorCommand::SplitClips {
        clips: vec![clip],
        at: seconds(at),
        links: LinkPolicy::IgnoreLinks,
    }
}

/// Документ, который пережил файл. Равен ли он прежнему, проверяет сам.
pub(super) fn reopened(document: &Project) -> Project {
    assert_eq!(document.breaches(), []);
    let decoded = decode(&encode(document).unwrap()).unwrap();
    assert_eq!(decoded, *document);
    decoded
}

#[test]
fn an_instrument_comes_as_a_clip_and_leaves_with_it() {
    let Band1 { mut editor, clip } = bell();
    let placed = editor.document().clone();
    let own = placed.clip(clip).unwrap();
    assert_eq!((own.name(), own.stream()), ("Bell", MediaKind::Audio));
    // Четыре секунды при 120 — это два такта на четыре четверти.
    let pattern = placed.patterns().get(pattern_of(&placed, clip)).unwrap();
    assert_eq!(pattern.length, quarter(8));
    assert_eq!(pitches(&placed, clip), [60.0, 63.0, 67.0]);
    reopened(&placed);

    apply_ok(&mut editor, delete(clip));
    let emptied = editor.document();
    assert!(emptied.band().is_empty(), "ничьих инструментов не остаётся");
    editor.undo().unwrap();
    assert_eq!(*editor.document(), placed);
    editor.undo().unwrap();
    assert!(editor.document().band().is_empty());
    editor.redo().unwrap();
    assert_eq!(*editor.document(), placed, "номера те же");
}

#[test]
fn a_pack_of_notes_changes_whole_or_not_at_all() {
    let Band1 { mut editor, clip } = bell();
    let known = notes_of(editor.document(), clip);
    let longer = NoteChange {
        to: Some(Anchor::Time(ProjectTime::from_ticks(
            sound::TICKS_PER_SECOND * 3,
        ))),
        strength: Some(1.5),
        expression: vec![(id("pan"), Some(KnobValue::Number(-20.0)))],
        ..NoteChange::default()
    };
    let edits = vec![
        NoteEdit::Add {
            instrument: None,
            note: note(3, 72.0),
        },
        NoteEdit::Change {
            note: known[0].0,
            change: longer,
        },
        NoteEdit::Remove(known[1].0),
    ];
    let command = to_notes(editor.document(), clip, edits.clone());
    let done = apply_ok(&mut editor, command);
    let DocumentChange::PatternChanged { added } = done else {
        panic!("{done:?}");
    };
    let after = editor.document().clone();
    assert_eq!(pitches(&after, clip), [60.0, 67.0, 72.0]);
    let pattern = after.patterns().get(pattern_of(&after, clip)).unwrap();
    let (_, changed) = pattern.note(known[0].0).unwrap();
    assert_eq!((changed.strength, changed.expression.len()), (1.5, 1));
    assert!(pattern.note(added[0]).is_some());

    // Последняя правка пачки негодная: не меняется ничего.
    let backwards = NoteChange {
        to: Some(quarter(0)),
        ..NoteChange::default()
    };
    let refused = [
        (NoteEdit::Remove(known[1].0), ClipOpError::NoteNotFound),
        (
            NoteEdit::Change {
                note: known[2].0,
                change: backwards,
            },
            ClipOpError::NoteRejected,
        ),
    ];
    for (last, reason) in refused {
        let pack = vec![NoteEdit::Remove(known[0].0), last];
        let command = to_notes(&after, clip, pack);
        let error = editor.apply(command).unwrap_err();
        assert_eq!(error, CommandError::Clip(reason));
        assert_eq!(*editor.document(), after);
    }
    reopened(&after);
}

#[test]
fn a_cut_shares_the_pattern_and_a_copy_does_not() {
    let Band1 { mut editor, clip } = bell();
    let before = editor.document().band().clone();
    apply_ok(&mut editor, split(clip, 1.25));
    let halves = players(editor.document());
    let document = editor.document();
    assert_eq!(*document.band(), before, "разрез нот не трогает");
    let [left, right] = [0, 1].map(|at| performance(document, halves[at]));
    assert_eq!(left, right);
    // Окно правой половины продолжает левую.
    let source = document.clip(halves[1]).unwrap().source_start();
    let from = Time::from_ticks(Performance::ORIGIN.ticks() + seconds(1.25).ticks());
    assert_eq!(source, from);

    // Обе половины уехали в копию вместе: и там у них один паттерн, но уже свой.
    let fragment = document.copy_clip_fragment(&halves).unwrap();
    let fragment = decode_fragment(&encode_fragment(&fragment).unwrap()).unwrap();
    let paste = EditorCommand::PasteClipFragment {
        fragment,
        at: seconds(10.0),
        links: LinkPolicy::PreserveLinks,
    };
    apply_ok(&mut editor, paste);
    let document = editor.document().clone();
    let all = players(&document);
    let copies: Vec<_> = all.iter().filter(|id| !halves.contains(id)).collect();
    let [one, other] = [0, 1].map(|at| performance(&document, *copies[at]));
    assert_eq!(one, other);
    assert_ne!(one.instrument(), performance(&document, clip).instrument());
    let known = notes_of(&document, *copies[0]);
    let command = to_notes(&document, *copies[0], vec![repitch(known[0].0, 48.0)]);
    apply_ok(&mut editor, command);
    let instrument = one.instrument();
    apply_ok(&mut editor, turn_knob(instrument, "metal", 95.0));
    let document = editor.document();
    assert_eq!(pitches(document, clip), [60.0, 63.0, 67.0]);
    assert_eq!(pitches(document, *copies[1]), [48.0, 63.0, 67.0]);
    let metal = KeyframeParameter::Instrument(id("metal"));
    let metal_of = |clip: ClipId| {
        let clip = document.clip(clip).unwrap();
        clip.parameter_at(metal, clip.start()).unwrap()
    };
    assert_eq!(metal_of(*copies[1]), 95.0.into());
    assert_ne!(metal_of(clip), 95.0.into());
    reopened(document);
}

/// Оригинал удалили, а скопированный клип всё равно играет: ноты он везёт с собой.
#[test]
fn a_copy_outlives_its_original_and_its_project() {
    let Band1 { mut editor, clip } = bell();
    let fragment = editor.document().copy_clip_fragment(&[clip]).unwrap();
    apply_ok(&mut editor, delete(clip));
    let mut other = Viewer::new(Project::new(ProjectSettings::default()));
    for editor in [&mut editor, &mut other] {
        let paste = EditorCommand::PasteClipFragment {
            fragment: fragment.clone(),
            at: Time::ZERO,
            links: LinkPolicy::PreserveLinks,
        };
        apply_ok(editor, paste);
        let copy = players(editor.document())[0];
        assert_eq!(pitches(editor.document(), copy), [60.0, 63.0, 67.0]);
        reopened(editor.document());
    }
}

/// Ключи ручки — у клипа, а постоянное значение — у инструмента: вторая половина слышит его, но не ключи.
#[test]
fn keys_belong_to_the_clip_and_constants_to_the_instrument() {
    let Band1 { mut editor, clip } = bell();
    apply_ok(&mut editor, split(clip, 2.0));
    let halves = players(editor.document());
    let knob = KeyframeParameter::Instrument(id("brightness"));
    for (at, value) in [(0.0, 10.0), (1.0, 90.0)] {
        let command = EditorCommand::SetClipKeyframe {
            clip,
            parameter: knob,
            at: seconds(at),
            value: KnobValue::Number(value),
        };
        apply_ok(&mut editor, command);
    }
    let instrument = performance(editor.document(), clip).instrument();
    apply_ok(&mut editor, turn_knob(instrument, "brightness", 30.0));
    let shown = |document: &Project, clip: ClipId, at: f64| {
        let clip = document.clip(clip).unwrap();
        let value = clip.parameter_at(knob, seconds(at)).unwrap();
        value.number().unwrap()
    };
    let document = editor.document();
    assert_eq!(shown(document, clip, 0.5), 50.0);
    assert_eq!(shown(document, halves[1], 2.5), 30.0);
    // Открытый проект отвечает о ручках до всякой правки.
    let opened = reopened(document);
    assert_eq!(shown(&opened, clip, 0.5), 50.0);
    assert_eq!(shown(&opened, halves[1], 2.5), 30.0);

    // Сняли анимацию: ручка осталась на значении, и слышат его обе половины.
    let stop = EditorCommand::StopClipAnimation {
        clip,
        parameter: knob,
        value: 70.0.into(),
    };
    apply_ok(&mut editor, stop);
    let document = editor.document();
    assert_eq!(shown(document, clip, 0.5), 70.0);
    assert_eq!(shown(document, halves[1], 2.5), 70.0);
    let stored = document.instruments().get(instrument).unwrap();
    assert_eq!(stored.value(id("brightness")), Some(&70.0.into()));
    editor.undo().unwrap();
    assert_eq!(shown(editor.document(), halves[1], 2.5), 30.0);
}

const ANN: Author = Author::new(1);
const BOB: Author = Author::new(2);

/// Двое правят разные ноты одного паттерна: обе правки целы, и каждый отменяет свою.
#[test]
fn two_authors_play_one_pattern() {
    let Band1 { editor, clip } = bell();
    let start = editor.confirmed_document().clone();
    let known = notes_of(&start, clip);
    let mut editor = EditorController::new(start.clone());
    let seen = editor.revision();
    let by = |author| Signature::of(author);
    let mut send = |author, command: EditorCommand| {
        let stand = editor.standpoint(author, seen).unwrap();
        let prepared = stand.prepare(Place::MAIN, &[], |batch| {
            batch.run(command.clone())?;
            Ok::<_, CommandError>(())
        });
        let (ready, ()) = prepared.unwrap();
        editor.publish(ready, &by(author)).unwrap()
    };
    send(ANN, to_notes(&start, clip, vec![repitch(known[0].0, 48.0)]));
    let add = NoteEdit::Add {
        instrument: None,
        note: note(5, 75.0),
    };
    let bob = send(
        BOB,
        to_notes(&start, clip, vec![repitch(known[1].0, 65.0), add]),
    );
    // Отчёт называет ноты, а не паттерн целиком.
    let touched: Vec<_> = bob.touched().iter().map(|one| one.object).collect();
    assert!(
        touched.contains(&DocumentObject::Note(known[1].0)),
        "{touched:?}"
    );
    assert!(!touched.contains(&DocumentObject::Note(known[0].0)));
    let document = editor.confirmed_document();
    assert_eq!(pitches(document, clip), [48.0, 65.0, 67.0, 75.0]);
    editor.undo_by(&by(ANN)).unwrap();
    let document = editor.confirmed_document();
    assert_eq!(pitches(document, clip), [60.0, 65.0, 67.0, 75.0]);
    reopened(document);
}

/// Кто с кем спорит: нота — со своей же нотой, другой инструмент — с ручкой прежнего, но не с нотами.
#[test]
fn disputes_are_about_a_note_and_about_an_instrument() {
    let Band1 { mut editor, clip } = bell();
    let instrument = performance(editor.document(), clip).instrument();
    let rename = |name: &str| EditorCommand::EditInstrument {
        instrument,
        edit: InstrumentEdit::Rename(name.to_owned()),
    };
    // Имя, данное человеком, вместе с самим инструментом не меняется.
    apply_ok(&mut editor, rename("Morning"));
    let start = editor.confirmed_document().clone();
    let known = notes_of(&start, clip);
    let pattern = pattern_of(&start, clip);
    let repitched = |at: usize, pitch| to_notes(&start, clip, vec![repitch(known[at].0, pitch)]);
    let become_kind = EditorCommand::EditInstrument {
        instrument,
        edit: InstrumentEdit::BecomeKind(InstrumentKind::ours("pad")),
    };
    let longer = EditorCommand::EditPattern {
        pattern,
        edit: PatternEdit::SetLength(quarter(4)),
    };
    let tempo = EditorCommand::EditMusic(MusicEdit::Tempo(Bpm::new(90.0).unwrap()));
    let key = Key::new(2, Scale::named("major").unwrap()).unwrap();
    let key = EditorCommand::EditMusic(MusicEdit::Key(key));
    let round = EditorCommand::EditPerformance {
        clip,
        edit: PerformanceEdit::SetRepeats(Repeats::Round),
    };
    let independent = [
        repitched(0, 50.0),
        repitched(1, 51.0),
        become_kind.clone(),
        longer,
        rename("Dawn"),
        tempo.clone(),
        key,
        round,
    ];
    let both = |one: &EditorCommand, other: &EditorCommand| {
        met(&start, [one, other].map(|one| (Place::MAIN, one.clone())))
    };
    for (at, one) in independent.iter().enumerate() {
        for other in &independent[at + 1..] {
            let merged = both(one, other);
            let merged =
                merged.unwrap_or_else(|disputes| panic!("{one:?}, {other:?}: {disputes:?}"));
            reopened(&merged);
        }
    }
    let knob = |name, value| turn_knob(instrument, name, value);
    let merged = both(&knob("metal", 90.0), &knob("drop", 30.0)).unwrap();
    let merged = merged.instruments().get(instrument).unwrap().clone();
    assert_eq!(merged.value(id("metal")), Some(&90.0.into()));
    assert_eq!(merged.value(id("drop")), Some(&30.0.into()));

    let slower = EditorCommand::EditMusic(MusicEdit::Tempo(Bpm::new(70.0).unwrap()));
    let disputed = [
        (repitched(0, 50.0), repitched(0, 52.0)),
        (
            repitched(0, 50.0),
            to_notes(&start, clip, vec![NoteEdit::Remove(known[0].0)]),
        ),
        (become_kind, knob("metal", 90.0)),
        (knob("metal", 90.0), knob("metal", 10.0)),
        (delete(clip), repitched(0, 50.0)),
        (tempo, slower),
    ];
    for (one, other) in disputed {
        assert!(both(&one, &other).is_err(), "{one:?} и {other:?}");
    }
}

/// Каждый унёс по половине: вместе с последней ушли и ноты.
#[test]
fn a_merge_leaves_no_ownerless_pattern() {
    let Band1 { mut editor, clip } = bell();
    apply_ok(&mut editor, split(clip, 2.0));
    let start = editor.confirmed_document().clone();
    let halves = players(&start);
    let both = [halves[0], halves[1]].map(|clip| (Place::MAIN, delete(clip)));
    let merged = met(&start, both).unwrap();
    assert!(merged.band().is_empty());
}

/// Всё, чего программа не знает, лежит в проекте, пока его не поймёт другая.
#[test]
fn unknown_things_survive_the_file() {
    let Band1 { mut editor, clip } = bell();
    let mut document = editor.document().clone();
    let bytes = encode(&document).unwrap();
    let mut file: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let project = &mut file["project"];
    let instrument = &mut project["instruments"][0];
    instrument["provider"] = "clap".into();
    instrument["kind"] = "org.example.organ".into();
    instrument["state"] = "AAEC/w==".into();
    instrument["output"] = "brass bus".into();
    instrument["values"]["drawbar"] = 7.0.into();
    let note = &mut project["patterns"][0]["parts"][0]["notes"][0];
    note["expression"]["bow"] = "up".into();
    let strange = serde_json::to_vec(&file).unwrap();
    document = decode(&strange).unwrap();
    let again = reopened(&document);
    let instrument = performance(&again, clip).instrument();
    let organ = again.instruments().get(instrument).unwrap();
    assert_eq!(organ.kind.provider, "clap");
    assert_eq!(organ.state.as_deref(), Some([0, 1, 2, 255].as_slice()));
    assert_eq!(organ.output.as_deref(), Some("brass bus"));
    assert_eq!(organ.values().get(&id("drawbar")), Some(&7.0.into()));
    assert!(organ.node().is_none());
    assert!(again.not_understood_by(instrument).is_empty());
    let pattern = again.patterns().get(pattern_of(&again, clip)).unwrap();
    let mut notes = pattern.notes();
    assert!(notes.any(|(_, _, note)| note.expression.contains_key(&id("bow"))));
    // Ноты незнакомого инструмента по-прежнему правят, а ручек у него здесь нет.
    let known = notes_of(&again, clip);
    let mut other = Viewer::new(again.clone());
    apply_ok(
        &mut other,
        to_notes(&again, clip, vec![repitch(known[1].0, 40.0)]),
    );
    let refused = other.apply(turn_knob(instrument, "drawbar", 1.0));
    let reason = ClipOpError::EffectKnobNotFound {
        knob: id("drawbar"),
    };
    assert_eq!(refused.unwrap_err(), CommandError::Clip(reason));
    reopened(other.document());
    // Знакомый инструмент играет их ноты, а чего в них не понимает, называет.
    let edit = InstrumentEdit::BecomeKind(InstrumentKind::ours("bell"));
    apply_ok(
        &mut other,
        EditorCommand::EditInstrument { instrument, edit },
    );
    let strange = other.document().not_understood_by(instrument);
    assert_eq!(strange.into_iter().collect::<Vec<_>>(), [id("bow")]);
    editor.undo().unwrap();
}

/// Проект до музыки открывается с обычной, а в карте темпа бывает и несколько перемен.
#[test]
fn an_older_project_gets_the_usual_music() {
    let document = scene().document;
    let mut file: serde_json::Value = serde_json::from_slice(&encode(&document).unwrap()).unwrap();
    assert_eq!(file["version"], FORMAT_VERSION);
    file["version"] = 51.into();
    file["project"].as_object_mut().unwrap().remove("music");
    let older = decode(&serde_json::to_vec(&file).unwrap()).unwrap();
    assert_eq!(older, document);
    assert_eq!(*older.music(), Music::default());

    let mark = |quarter, bpm| TempoMark {
        from: Beat::new(quarter, 0, 1),
        bpm: Bpm::new(bpm).unwrap(),
    };
    let meters = vec![
        MeterMark {
            bar: 0,
            meter: Meter::COMMON,
        },
        MeterMark {
            bar: 4,
            meter: Meter::new(6, 8).unwrap(),
        },
    ];
    let key = Key::new(9, Scale::from_steps([1, 2, 3]).unwrap()).unwrap();
    let music = Music::restored(vec![mark(0, 120.0), mark(16, 87.5)], meters, key).unwrap();
    let mut editor = Viewer::new(document.with_music(music.clone()));
    assert_eq!(*reopened(editor.document()).music(), music);
    // Один темп на всю песню стирает перемены.
    apply_ok(
        &mut editor,
        EditorCommand::EditMusic(MusicEdit::Tempo(Bpm::new(100.0).unwrap())),
    );
    assert_eq!(editor.document().music().tempos().len(), 1);
}

/// Обработка звука — обычный эффект: её крутят, ведут ключами и хранят.
#[test]
fn a_sound_node_is_a_clip_effect() {
    let test = test_document();
    let mut editor = test.controller;
    let echo = sound_nodes::effect(id("echo")).unwrap();
    let kind = EffectKind::Catalog(Settings::new(Arc::clone(echo)));
    let add = |clip| EditorCommand::AddClipEffect {
        clip,
        kind: kind.clone(),
        placement: EffectPlacement::Last,
    };
    apply_ok(&mut editor, add(test.audio_clip));
    let clip = editor.document().clip(test.audio_clip).unwrap();
    let effect = clip.effects().instances()[0].id();
    let key = echo.knobs()[0].id();
    let parameter = KeyframeParameter::Effect { effect, key };
    let command = EditorCommand::SetClipKeyframe {
        clip: test.audio_clip,
        parameter,
        at: seconds(1.0),
        value: echo.knobs()[0].default(),
    };
    apply_ok(&mut editor, command);
    let again = reopened(editor.document());
    let clip = again.clip(test.audio_clip).unwrap();
    assert_eq!(clip.effects().instances()[0].kind().label(), "Echo");
    assert!(clip.keyframe_track(parameter).is_some());
    // На картинку звуковая обработка не ложится.
    assert!(editor.apply(add(test.video_clip)).is_err());
}

/// Ящик падает, барабан отвечает, а титр прыгает под барабан.
struct Struck {
    editor: Viewer,
    crate_: ClipId,
    title: ClipId,
    drum: ClipId,
}

/// Клип, который поставила команда.
pub(super) fn inserted(change: &DocumentChange) -> ClipId {
    match change {
        DocumentChange::ClipInserted { clip, .. } => *clip,
        DocumentChange::Group(parts) => parts.iter().rev().map(inserted).next().unwrap(),
        other => panic!("{other:?}"),
    }
}

pub(super) fn embody(clip: ClipId) -> EditorCommand {
    let physics = Physics::new(PhysicsRole::Solid);
    EditorCommand::EditPhysics {
        clip,
        edit: PhysicsEdit::Add(Box::new(physics)),
    }
}

fn struck() -> Struck {
    let mut editor = Viewer::new(Project::new(ProjectSettings::default()));
    let mut titled = |words: &str| {
        let spec = ClipSpec::text(words, words, range(0.0, 4.0));
        let done = apply_ok(&mut editor, EditorCommand::ConnectClip { spec });
        inserted(&done)
    };
    let [crate_, title] = ["Crate", "Title"].map(&mut titled);
    apply_ok(&mut editor, embody(crate_));
    let hits = NewPlay::Hits(Hits::of(vec![crate_]));
    apply_ok(&mut editor, place("drum", range(0.0, 4.0), hits));
    let drum = players(editor.document())[0];
    Struck {
        editor,
        crate_,
        title,
        drum,
    }
}

pub(super) fn led_by_sound() -> Option<Box<Lead>> {
    let source = LeadSource::Sound(Ear::new(EarSource::Everything, (20.0, 20_000.0)));
    let scale = LeadScale::Numbers {
        from: [0.0, 1.0],
        to: [0.0, 90.0],
    };
    Some(Box::new(Lead::new(source, LeadWay::Instead, scale)))
}

#[test]
fn a_hit_never_waits_for_its_own_sound() {
    let Struck {
        mut editor,
        crate_,
        title,
        drum,
    } = struck();
    let lead = |clip, parameter: KeyframeParameter| EditorCommand::LeadClipKnob {
        clip,
        parameter,
        lead: led_by_sound(),
    };
    let turn = KeyframeParameter::Style(crate::model::keyframe::StyleParameter::Rotation);
    // Титр в физике не участвует: пусть крутится под барабан сколько угодно.
    apply_ok(&mut editor, lead(title, turn));
    let refused = |editor: &mut Viewer, command: EditorCommand| {
        let before = editor.document().clone();
        let error = editor.apply(command).unwrap_err();
        assert_eq!(*editor.document(), before);
        error
    };
    // Удар → звук → тот же удар.
    let error = refused(&mut editor, lead(crate_, turn));
    assert_eq!(error, CommandError::Clip(ClipOpError::LeadRejected));
    // А вспыхнуть под звук собственного удара ящик вправе: падать это ему не мешает.
    let glow = KeyframeParameter::Style(crate::model::keyframe::StyleParameter::Opacity);
    apply_ok(&mut editor, lead(crate_, glow));
    // Звук слышит сам себя.
    let own = KeyframeParameter::Instrument(id("decay"));
    let error = refused(&mut editor, lead(drum, own));
    assert_eq!(error, CommandError::Clip(ClipOpError::LeadRejected));
    // Тот же круг в обход связи: титр, который крутится под барабан, стал телом и вправе задеть ящик.
    let error = refused(&mut editor, embody(title));
    assert!(matches!(error, CommandError::Broken(_)), "{error:?}");
    // И через ручку соседа: ящик едет за титром.
    let address = KnobAddress {
        clip: title,
        knob: turn,
    };
    let reader = KnobAddress {
        clip: crate_,
        knob: turn,
    };
    assert!(!editor.document().can_lead(address, reader));
    let again = reopened(editor.document());
    assert_eq!(performance(&again, drum).hits().unwrap().of, [crate_]);
}

#[test]
fn an_instrument_goes_from_notes_to_hits_and_back() {
    let Struck {
        mut editor, crate_, ..
    } = struck();
    apply_ok(&mut editor, place("bell", range(0.0, 4.0), melody()));
    let bell = *players(editor.document()).last().unwrap();
    let set = |edit| EditorCommand::EditPerformance { clip: bell, edit };
    apply_ok(
        &mut editor,
        set(PerformanceEdit::PlayHits(Hits::of(vec![crate_]))),
    );
    let document = editor.document();
    let own = performance(document, bell);
    assert!(matches!(own.plays(), Plays::Hits(_)));
    // Ноты ждут, и сборка неиспользуемого их не трогает.
    let (resting, _) = own.resting().unwrap();
    assert!(document.patterns().get(resting).is_some());
    reopened(document);
    apply_ok(&mut editor, set(PerformanceEdit::PlayNotes));
    assert_eq!(pitches(editor.document(), bell), [60.0, 63.0, 67.0]);
    // Удаляют того, чьи удары слушали: клип остаётся, а отвечать ему не на что.
    apply_ok(
        &mut editor,
        set(PerformanceEdit::PlayHits(Hits::of(vec![crate_]))),
    );
    apply_ok(&mut editor, delete(crate_));
    let own = performance(editor.document(), bell);
    assert_eq!(own.hits().unwrap().of, []);
    reopened(editor.document());
    let refused = set(PerformanceEdit::PlayHits(Hits::of(Vec::new())));
    assert!(editor.apply(refused).is_err());
}

#[test]
fn another_instrument_plays_the_same_notes() {
    let Band1 { mut editor, clip } = bell();
    let instrument = performance(editor.document(), clip).instrument();
    apply_ok(&mut editor, turn_knob(instrument, "brightness", 80.0));
    let edit = InstrumentEdit::BecomeKind(InstrumentKind::ours("pad"));
    apply_ok(
        &mut editor,
        EditorCommand::EditInstrument { instrument, edit },
    );
    let document = editor.document();
    assert_eq!(pitches(document, clip), [60.0, 63.0, 67.0]);
    let pad = document.instruments().get(instrument).unwrap();
    assert_eq!(pad.name, "Pad");
    assert_eq!(pad.value(id("brightness")), Some(&80.0.into()));
    reopened(document);
}

/// Сложенный в составной клип инструмент играет там же, а отделённая копия — своими нотами.
#[test]
fn a_compound_clip_carries_its_instruments() {
    let Band1 { mut editor, clip } = bell();
    let spec = ClipSpec::text("Name", "Name", range(0.0, 4.0));
    let title = apply_ok(&mut editor, EditorCommand::ConnectClip { spec });
    let title = inserted(&title);
    let fold = EditorCommand::Compound(crate::editor::CompoundEdit::Fold {
        clips: vec![clip, title],
        links: LinkPolicy::IgnoreLinks,
        center: None,
    });
    apply_ok(&mut editor, fold);
    let document = editor.document().clone();
    assert_eq!(document.band().patterns().iter().count(), 1);
    reopened(&document);
    let outer: Vec<_> = document
        .tracks()
        .iter()
        .flat_map(|one| one.clips())
        .collect();
    let outer: Vec<ClipId> = outer.iter().map(|clip| clip.id()).collect();
    let fragment = document.copy_clip_fragment(&outer).unwrap();
    let paste = EditorCommand::PasteClipFragment {
        fragment,
        at: seconds(20.0),
        links: LinkPolicy::PreserveLinks,
    };
    apply_ok(&mut editor, paste);
    let pasted = editor.document().tracks().iter();
    let mut pasted = pasted.flat_map(|one| one.clips()).map(Clip::id);
    let copy = pasted.find(|id| !outer.contains(id)).unwrap();
    let apart = crate::editor::CompoundEdit::MakeIndependent { clip: copy };
    apply_ok(&mut editor, EditorCommand::Compound(apart));
    let document = editor.document();
    assert_eq!(document.band().patterns().iter().count(), 2);
    assert_eq!(document.band().instruments().iter().count(), 2);
    reopened(document);
    let undone = editor.undo().unwrap();
    drop(undone);
    let _: &Band = editor.document().band();
}

/// Свойства ноты принимаются любые: что из них понимает инструмент, решает он сам.
#[test]
fn a_note_takes_any_named_property() {
    let Band1 { mut editor, clip } = bell();
    let mut own = note(4, 60.0);
    own.expression = Expression::from([(id("vendor_sway"), KnobValue::Flag(true))]);
    let add = NoteEdit::Add {
        instrument: None,
        note: own.clone(),
    };
    let command = to_notes(editor.document(), clip, vec![add]);
    apply_ok(&mut editor, command);
    let again = reopened(editor.document());
    let pattern = again.patterns().get(pattern_of(&again, clip)).unwrap();
    assert!(pattern.notes().any(|(_, _, note)| *note == own));
}

/// В графику с булавками положили инструмент: снаружи встаёт её звук, и картиночного на нём нет.
#[test]
fn a_new_sound_half_takes_nothing_of_the_picture() {
    let mut editor = Viewer::new(Project::new(ProjectSettings::default()));
    let spec = ClipSpec::text("Name", "Name", range(0.0, 4.0));
    let title = inserted(&apply_ok(&mut editor, EditorCommand::ConnectClip { spec }));
    let fold = EditorCommand::Compound(crate::editor::CompoundEdit::Fold {
        clips: vec![title],
        links: LinkPolicy::IgnoreLinks,
        center: None,
    });
    apply_ok(&mut editor, fold);
    let outer = editor.document().tracks()[0].clips()[0].clone();
    let pin = EditorCommand::EditPins {
        clip: outer.id(),
        edit: crate::editor::PinEdit::Add {
            place: crate::model::mask::MaskVector::ZERO,
            at: Time::ZERO,
        },
    };
    apply_ok(&mut editor, pin);
    let inside = crate::model::project::SequenceId::Compound(outer.compound().unwrap());
    editor.go_to(Place::of(inside)).unwrap();
    apply_ok(&mut editor, place("bell", range(0.0, 4.0), melody()));
    let document = reopened(editor.confirmed_document());
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    let streams: Vec<_> = clips.map(Clip::stream).collect();
    assert_eq!(streams, [MediaKind::Video, MediaKind::Audio]);
}

/// Где на монтаже начинаются и кончаются ноты, в секундах.
fn heard(document: &Project, clip: ClipId) -> Vec<(f64, f64, f32)> {
    let clip = document.clip(clip).unwrap();
    let (pattern, _) = clip.performance().unwrap().pattern().unwrap();
    let pattern = document.patterns().get(pattern).unwrap();
    let played = document.played_notes(clip).into_iter();
    let seconds = |at: Time| (at.as_secs_f64() * 1000.0).round() / 1000.0;
    let told = played.map(|one| {
        let (_, note) = pattern.note(one.note).unwrap();
        let (from, to) = (one.timeline.start(), one.timeline.end());
        (seconds(from), seconds(to), note.pitch)
    });
    told.collect()
}

fn tempo(bpm: f64) -> EditorCommand {
    EditorCommand::EditMusic(MusicEdit::Tempo(Bpm::new(bpm).unwrap()))
}

/// Смена темпа двигает то, что стоит по сетке. Свободная нота и сам клип стоят на месте.
#[test]
fn notes_on_the_grid_follow_the_tempo_and_free_ones_do_not() {
    let Band1 { mut editor, clip } = bell();
    let at =
        |seconds: i64| Anchor::Time(ProjectTime::from_ticks(sound::TICKS_PER_SECOND * seconds));
    let add = NoteEdit::Add {
        instrument: None,
        note: Note::new(at(3), at(4), 90.0),
    };
    let command = to_notes(editor.document(), clip, vec![add]);
    apply_ok(&mut editor, command);
    let usual = [
        (0.0, 0.5, 60.0),
        (0.5, 1.0, 63.0),
        (1.0, 1.5, 67.0),
        (3.0, 4.0, 90.0),
    ];
    assert_eq!(heard(editor.document(), clip), usual);
    apply_ok(&mut editor, tempo(60.0));
    let slow = [
        (0.0, 1.0, 60.0),
        (1.0, 2.0, 63.0),
        (2.0, 3.0, 67.0),
        (3.0, 4.0, 90.0),
    ];
    assert_eq!(heard(editor.document(), clip), slow);
    assert_eq!(
        editor.document().clip(clip).unwrap().timeline(),
        range(0.0, 4.0)
    );
}

/// Разрез и подрезка меняют окно: ноты в проекте те же, а половины играют ровно то, что играл целый клип.
#[test]
fn a_cut_and_a_trim_move_the_window_and_not_the_notes() {
    let Band1 { mut editor, clip } = bell();
    let whole = editor.document().band().clone();
    apply_ok(&mut editor, split(clip, 0.75));
    let right = players(editor.document())[1];
    let document = editor.document();
    assert_eq!(heard(document, clip), [(0.0, 0.5, 60.0), (0.5, 0.75, 63.0)]);
    assert_eq!(
        heard(document, right),
        [(0.75, 1.0, 63.0), (1.0, 1.5, 67.0)]
    );
    let notes = document.played_notes(document.clip(right).unwrap());
    assert!(notes[0].is_held_over && !notes[1].is_held_over);
    let trim = EditorCommand::TrimClip {
        clip: right,
        edge: ClipEdge::Start,
        at: seconds(1.25),
    };
    apply_ok(&mut editor, trim);
    assert_eq!(heard(editor.document(), right), [(1.25, 1.5, 67.0)]);
    // Вытянули обратно, ещё левее первой ноты: там тихо, а ноты стоят где стояли.
    apply_ok(&mut editor, delete(clip));
    let stretch = EditorCommand::TrimClip {
        clip: right,
        edge: ClipEdge::Start,
        at: Time::ZERO,
    };
    apply_ok(&mut editor, stretch);
    let all = [(0.0, 0.5, 60.0), (0.5, 1.0, 63.0), (1.0, 1.5, 67.0)];
    assert_eq!(heard(editor.document(), right), all);
    assert_eq!(*editor.document().band(), whole);
}

/// Быстрый клип играет ноты чаще, развёрнутый — от последней к первой.
#[test]
fn speed_and_reverse_move_notes_on_the_timeline() {
    let Band1 { mut editor, clip } = bell();
    let pace = |multiplier: f32| EditorCommand::SetClipSpeeds {
        paces: vec![crate::model::project::ClipPace {
            clip,
            speed: Speed::from_multiplier(multiplier).unwrap().into(),
        }],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    };
    apply_ok(&mut editor, pace(2.0));
    let fast = [(0.0, 0.25, 60.0), (0.25, 0.5, 63.0), (0.5, 0.75, 67.0)];
    assert_eq!(heard(editor.document(), clip), fast);
    apply_ok(&mut editor, pace(1.0));
    let reverse = EditorCommand::SetClipsReversed {
        clips: vec![clip],
        reversed: true,
        links: LinkPolicy::IgnoreLinks,
    };
    apply_ok(&mut editor, reverse);
    let backwards = [(2.5, 3.0, 67.0), (3.0, 3.5, 63.0), (3.5, 4.0, 60.0)];
    assert_eq!(heard(editor.document(), clip), backwards);
}

/// По кругу паттерн идёт до конца клипа, а нота длиннее круга звучит и в следующем.
#[test]
fn a_round_pattern_fills_the_clip() {
    let Band1 { mut editor, clip } = bell();
    let pattern = pattern_of(editor.document(), clip);
    let shorter = EditorCommand::EditPattern {
        pattern,
        edit: PatternEdit::SetLength(quarter(2)),
    };
    apply_ok(&mut editor, shorter);
    let round = EditorCommand::EditPerformance {
        clip,
        edit: PerformanceEdit::SetRepeats(Repeats::Round),
    };
    apply_ok(&mut editor, round);
    // Третья нота стоит за концом круга и ждёт, пока его не вытянут.
    let starts: Vec<_> = heard(editor.document(), clip)
        .iter()
        .map(|one| one.0)
        .collect();
    assert_eq!(starts, [0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5]);
    let known = notes_of(editor.document(), clip);
    let longer = NoteChange {
        to: Some(quarter(5)),
        ..NoteChange::default()
    };
    let edit = NoteEdit::Change {
        note: known[0].0,
        change: longer,
    };
    let command = to_notes(editor.document(), clip, vec![edit]);
    apply_ok(&mut editor, command);
    apply_ok(&mut editor, split(clip, 2.0));
    let right = players(editor.document())[1];
    let held: Vec<_> = heard(editor.document(), right)
        .into_iter()
        .filter(|one| one.0 == 2.0)
        .map(|one| (one.1, one.2))
        .collect();
    // Нота звучит две с половиной секунды, а круг длится одну: в точке разреза слышны сразу три.
    assert_eq!(held, [(2.5, 60.0), (3.5, 60.0), (4.0, 60.0)]);
    reopened(editor.document());
}
