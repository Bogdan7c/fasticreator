//! Замер «до и после»: одни и те же числа одной сцены из любой сборки, строкой JSON.
//!
//! `FASTICREATOR_COST_PROJECT=<файл> cargo test --release -p engine scene_cost -- --ignored --nocapture`.
//! Запускать по одному: видеокарта у замеров общая. Чередует сборки, сводит числа и судит `tools/budgets`.
//!
//! Части называет `FASTICREATOR_COST_PARTS`: `start`, `edit`, `frame`, `play`. Прежняя сборка меряет их теми же [`clock`] и [`pictures`]. Чего
//! она не знала, лежит в части `new` и идёт отдельным запуском: иначе весь прогон нынешней выходил бы дороже ни за что.
#![allow(clippy::unwrap_used)]
mod clock;
mod pictures;

use super::frames::timeline_of;
use super::task::OpenMontage;
use crate::{
    editor::{CommandOutcome, CompoundEdit, DocumentChange, EditorCommand, EditorController},
    model::{
        ids::ClipId,
        project::{FrameEdit, LinkPolicy, LookEdit, Place, Project, SequenceId},
        readings::Readings,
        settings::FrameAspectPreset,
    },
    plan::PlaybackPlan,
    shelves::{FootageLooks, Shelves},
};
use clock::{Answer, Clock, is_asked, resident};
use gpu::TransferDirection;
use media_engine::Gpu;
use pictures::Pictures;
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::{Duration, Instant},
};

/// Клиент, который правит документ и сразу читает его со своего места, как окно каждый кадр.
struct Client {
    editor: EditorController,
    place: Place,
    readings: Readings,
    seen: Arc<Project>,
}

impl Client {
    fn new(project: &Project, place: Place) -> Self {
        let mut client = Self {
            editor: EditorController::new(project.clone()),
            place,
            readings: Readings::default(),
            seen: Arc::new(project.clone()),
        };
        client.read();
        client
    }

    fn read(&mut self) {
        let (document, knowledge) = (self.editor.document(), self.editor.knowledge());
        self.seen = self.readings.read(document, self.place, knowledge).unwrap();
    }

    fn turn(&mut self, clip: ClipId, number: usize) -> CommandOutcome {
        let mut style = self.seen.clip(clip).unwrap().style().clone();
        style.opacity = (number % 90) as f32 + 5.0;
        let command = EditorCommand::SetClipStyle { clip, style };
        let outcome = self.editor.apply(self.place, command).unwrap();
        self.read();
        outcome
    }

    /// Ползунок под мышью: правка видна, а запись в истории одна.
    fn dragged(&mut self, clock: &Clock, clip: ClipId) -> Vec<Duration> {
        self.editor.begin_gesture(self.place).unwrap();
        let spent = clock.timed(300, |number| drop(self.turn(clip, number)));
        self.editor.commit_gesture();
        spent
    }
}

/// Тот же монтаж с вертикальным форматом, и показан он.
fn with_a_format(project: &Project) -> (Project, Place) {
    let mut editor = EditorController::new(project.clone());
    let add = FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: String::new(),
    };
    let added = editor.apply(Place::MAIN, EditorCommand::Frames(add));
    let DocumentChange::FormatAdded { format } = *added.unwrap().change() else {
        panic!("формат не появился");
    };
    let place = Place {
        format: Some(format),
        ..Place::MAIN
    };
    (editor.document().clone(), place)
}

/// Первые клипы каждой дорожки собраны в один составной со вторым видом, и открыт этот вид.
fn with_a_look(project: &Project) -> (Project, Place) {
    const FOLDED: usize = 50;
    let mut editor = EditorController::new(project.clone());
    let mut apply = |edit| editor.apply(Place::MAIN, EditorCommand::Compound(edit));
    let tracks = project.tracks().iter();
    let clips = tracks.flat_map(|track| track.clips().iter().take(FOLDED));
    let folded = apply(CompoundEdit::Fold {
        clips: clips.map(|clip| clip.id()).collect(),
        links: LinkPolicy::IgnoreLinks,
        center: None,
    });
    assert!(folded.is_ok(), "{folded:?}");
    let compound = editor.document().compounds().last().unwrap().id();
    let add = LookEdit::Add { like: None };
    let add = CompoundEdit::Look {
        compound,
        edit: add,
    };
    let added = editor.apply(Place::MAIN, EditorCommand::Compound(add));
    let DocumentChange::LookAdded { look } = *added.unwrap().change() else {
        panic!("вид не появился");
    };
    let place = Place {
        look: Some(look),
        ..Place::of(SequenceId::Compound(compound))
    };
    (editor.document().clone(), place)
}

fn first_clip(project: &Project) -> ClipId {
    let mut tracks = project.tracks().iter();
    let first = tracks.find_map(|track| track.clips().first());
    first.unwrap().id()
}

/// Открыть, прочитать, поправить, отменить, потянуть.
fn edits(clock: &Clock, bytes: &[u8], project: &Project, answer: &mut Answer) {
    let clip = first_clip(project);
    let decode = || crate::project_file::decode(bytes).unwrap();
    answer.times("open", clock.timed(20, |_| drop(decode())));
    let copy = |_| drop(std::hint::black_box(project.clone()));
    answer.times("clone", clock.timed(200, copy));
    let encode = |_| drop(crate::project_file::encode(project).unwrap());
    answer.times("encode", clock.timed(20, encode));
    let plan = |_| drop(PlaybackPlan::snapshot(project).unwrap());
    answer.times("plan", clock.timed(20, plan));
    let mut client = Client::new(project, Place::MAIN);
    let command = |number| drop(client.turn(clip, number));
    answer.times("command", clock.timed(200, command));
    let undo = |_| {
        client.editor.undo().unwrap();
        client.read();
    };
    answer.times("undo", clock.timed(100, undo));
    answer.times("drag", client.dragged(clock, clip));
}

/// То, чего прежняя сборка не знала: список изменённого, форматы и виды графики.
fn new_edits(clock: &Clock, project: &Project, answer: &mut Answer) {
    let clip = first_clip(project);
    let mut client = Client::new(project, Place::MAIN);
    let outcomes: Vec<_> = (0..200).map(|number| client.turn(clip, number)).collect();
    // Список изменённого просят не при каждой правке, поэтому и цена у него своя.
    let touched = |number: usize| assert_eq!(outcomes[number].touched().len(), 1);
    answer.times("touched", clock.timed(outcomes.len(), touched));
    let (formatted, vertical) = with_a_format(project);
    let mut client = Client::new(&formatted, vertical);
    answer.times("drag_format", client.dragged(clock, clip));
    let (looked, light) = with_a_look(project);
    let mut client = Client::new(&looked, light);
    answer.times("drag_look", client.dragged(clock, clip));
}

fn pictures_of(gpu: &Gpu, project: &Project) -> Pictures {
    let shelves = Shelves::of_system(FootageLooks::usual());
    let montage = OpenMontage::of(project, &shelves).unwrap();
    let Ok(timeline) = timeline_of(gpu, &montage, &AtomicBool::new(false)) else {
        panic!("монтаж не собрался");
    };
    Pictures::of(gpu.clone(), timeline)
}

#[test]
#[ignore = "замер, а не проверка"]
fn scene_cost() {
    let clock = Clock::from_environment();
    let path = std::env::var("FASTICREATOR_COST_PROJECT").unwrap();
    let mut answer = Answer::about(&path);
    let gpu = media_engine::test_support::gpu();
    // От файла на диске до первого кадра. Прогрева до этого места нет нарочно.
    let opened = Instant::now();
    let bytes = std::fs::read(&path).unwrap();
    let project: Project = crate::project_file::decode(&bytes).unwrap();
    let mut pictures = pictures_of(&gpu, &project);
    let (_, first) = pictures.draw(&clock, 0);
    answer.times("ready", vec![clock.since(opened)]);
    answer.times("first", vec![first]);
    if is_asked("edit") {
        edits(&clock, &bytes, &project, &mut answer);
    }
    if is_asked("new") {
        new_edits(&clock, &project, &mut answer);
    }
    if is_asked("frame") {
        pictures.warm_up(&clock);
        let before = gpu.transfers();
        pictures.one_by_one(&clock, &mut answer);
        let moved = gpu.transfers().since(&before);
        let moved = TransferDirection::ALL.map(|direction| moved.total(direction));
        let count: u64 = moved.iter().map(|moved| moved.count).sum();
        let bytes: u64 = moved.iter().map(|moved| moved.bytes).sum();
        answer.number("copies", count as f64);
        answer.number("copied_mb", bytes as f64 / 1e6);
        pictures.jumps(&clock, &mut answer);
    }
    answer.number("gpu_mb", gpu.memory().total() as f64 / 1e6);
    answer.number("rss_mb", resident());
    if is_asked("play") {
        pictures.play(&mut answer);
    }
    answer.print();
}
