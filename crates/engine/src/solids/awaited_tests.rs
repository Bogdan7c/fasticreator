//! Предмет, о который стукаются, ещё вырезают. Показ рисует то, что есть, а в файл, в готовые кадры и в ролик такое падение не попадает: с недостающим силуэтом оно другое.
#![allow(clippy::unwrap_used)]
use super::{
    DocumentPrint, MontagePhysics, Stock,
    tests::{Stage, choice, range, seconds},
};
use crate::{
    automation::SoundAutomation,
    effect_permits::EffectPermits,
    mask_making::{FilmPart, masks_shown_in},
    model::{
        ids::ClipId,
        knowledge::Knowledge,
        mask::{ClueSide, MaskObject, MaskOwner, MaskTemplate, ObjectClue, ObjectEdge},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        physics::{MatterKind, Physics, PhysicsKnob, PhysicsRole},
        project::{ClipSpec, LinkPolicy, MaskEdit, Project, Speed, TrackKind},
        settings::{FrameRate, FrameSize},
        time::Time,
    },
    plan::{PlaybackPlan, Purpose},
    shelves::Shelves,
    test_support::{DirectEdits as _, TempDir},
    timeline::build_timeline,
    whole_montage::{ForFile, bodies_for_file},
};
use media_engine::{
    cutouts::put_film,
    stacks::{Absent, Lack, Survey},
    test_support::{gpu, range as file_range},
    time::{MediaRange, MediaTime},
    timeline::{ShownTakes, Timeline},
};
use std::{collections::HashSet, sync::atomic::AtomicBool};

/// Ящик падает шесть секунд, а первые две под ним ролик, в котором вырезан пол. Ролик уходит с экрана, ящик падает дальше, и всё это время видно, был ли пол.
pub(crate) struct Ahead {
    _folder: TempDir,
    stage: Stage,
    pub(crate) shelves: Shelves,
    pub(crate) floor: ClipId,
}

/// Сколько ролик виден.
pub(crate) const SHOWN: f64 = 2.0;

impl Ahead {
    pub(crate) fn new(name: &str) -> Self {
        let folder = TempDir::new(name);
        let mut stage = Stage::new();
        stage.square(PhysicsRole::Solid, [0.0, -300.0]);
        let floor = add_floor(&mut stage.project, &folder);
        Self {
            shelves: Shelves::within(folder.file("cache")),
            _folder: folder,
            stage,
            floor,
        }
    }

    pub(crate) const fn project(&self) -> &Project {
        &self.stage.project
    }

    /// Вырезает пол на этом куске ролика: предмет занимает нижнюю четверть кадра.
    pub(crate) fn cuts(&self, from: f64, until: f64) {
        let plan = PlaybackPlan::snapshot(self.project()).unwrap();
        for shown in self.timeline_of(&plan).takes_to_make() {
            put_film(&shown.takes, file_range(from, until), |_, y| y > 0.75).unwrap();
        }
    }

    fn timeline_of(&self, plan: &PlaybackPlan) -> Timeline {
        let (automation, permits) = (SoundAutomation::default(), EffectPermits::default());
        build_timeline(plan, &HashSet::new(), &automation, &self.shelves, &permits)
    }

    /// Монтаж вместе с падением, каким его рисуют впрок и пишут в ролик.
    fn falling(&self) -> Timeline {
        let stock = Stock {
            offline: HashSet::new(),
            shelves: self.shelves.clone(),
            permits: EffectPermits::default(),
            purpose: Purpose::Final,
        };
        let maker = Some(self.stage.works.maker(stock));
        let plan = PlaybackPlan::snapshot_with(self.project(), &Knowledge::default(), maker);
        self.timeline_of(&plan.unwrap())
    }

    /// Чего не хватает телам для файла рядом с проектом. Дорога у всех одна: и у кнопки окна, и у службы без него.
    fn absent_for_file(&self) -> Vec<Absent> {
        let bodies = bodies_for_file(
            (&gpu(), self.shelves.clone()),
            &self.stage.works,
            (self.project().clone(), &Knowledge::default()),
            self.print(),
            &AtomicBool::new(false),
        );
        match bodies.unwrap() {
            ForFile::Nobody => panic!("ящик падает"),
            ForFile::NotYet(absent) => absent.into_iter().collect(),
            ForFile::Whole(_) => Vec::new(),
        }
    }

    fn print(&self) -> DocumentPrint {
        let physics = MontagePhysics::of_document(self.project()).unwrap();
        physics.document_print()
    }
}

/// Ролик с вырезанным полом. Самих кадров здесь никто не читает: форму даёт маска.
fn add_floor(project: &mut Project, folder: &TempDir) -> ClipId {
    let file = folder.file("floor.mp4");
    std::fs::write(&file, "видео").unwrap();
    let streams = MediaStreams::only(MediaKind::Video);
    let spec = MediaSourceSpec::new("floor.mp4", streams, seconds(20.0))
        .with_frame_rate(FrameRate::whole(30).unwrap())
        .with_video_frame_size(FrameSize::new(1920, 1080).unwrap())
        .with_path(file.to_str().unwrap());
    let media = project.add_source(spec).unwrap();
    let track = project.add_track(TrackKind::Video, "V1");
    let clip = ClipSpec::media("Пол", media, range(0.0, SHOWN), Time::ZERO, Speed::NORMAL);
    let clip = clip.with_physics(Physics::new(PhysicsRole::Obstacle));
    let clip = project.add_clip(track, clip).unwrap();
    let object = MaskObject {
        shown_at: Time::ZERO,
        frame: Some([0.0, 0.75, 1.0, 1.0]),
        clues: vec![ObjectClue {
            at: [0.5, 0.9],
            side: ClueSide::Object,
        }],
        reading: None,
        edge: ObjectEdge::Soft,
        fixes: Vec::new(),
    };
    let cut_out = MaskEdit::Add {
        owner: MaskOwner::Clip,
        template: MaskTemplate::cut_out(object),
    };
    project.edit_clip_mask(clip, cut_out).unwrap();
    clip
}

/// Пол не вырезан вовсе, вырезан до половины, вырезан весь: файл начинают только с последним.
#[test]
fn a_fall_goes_to_a_file_only_with_every_outline_it_meets() {
    let scene = Ahead::new("awaited-file");
    let outline = Absent {
        clip: scene.floor.value(),
        lack: Lack::ObjectMask,
    };
    assert_eq!(scene.absent_for_file(), [outline], "пола нет совсем");
    scene.cuts(0.0, SHOWN / 2.0);
    assert_eq!(
        scene.absent_for_file(),
        [outline],
        "пол вырезан до половины"
    );
    scene.cuts(SHOWN / 2.0, SHOWN);
    assert_eq!(scene.absent_for_file(), []);
}

/// Кусок, где ролика уже нет, выглядит готовым, а ящик в нём стоит не там. Впрок такой не рисуют, пока пол не вырезан до конца.
#[test]
fn frames_after_the_obstacle_wait_for_it_too() {
    let scene = Ahead::new("awaited-frames");
    let waiting = || {
        let survey = Survey::of(&scene.falling());
        let late = MediaTime::from_secs_f64(SHOWN + 1.0);
        let late = survey.parts.iter().filter(|part| part.range.start >= late);
        late.map(|part| part.is_waiting()).collect::<Vec<_>>()
    };
    scene.cuts(0.0, SHOWN / 2.0);
    let parts = waiting();
    assert!(
        !parts.is_empty() && parts.iter().all(|own| *own),
        "{parts:?}"
    );
    scene.cuts(SHOWN / 2.0, SHOWN);
    assert!(waiting().iter().all(|own| !own));
}

/// Что просят вырезать ради этого куска монтажа. Так просит экспорт.
fn asked(project: &Project, shelves: &Shelves, from: f64, to: f64) -> Vec<MediaRange> {
    let (knowledge, offline) = (Knowledge::default(), HashSet::new());
    let piece = MediaRange::new(MediaTime::from_secs_f64(from), MediaTime::from_secs_f64(to));
    let rate = media_engine::time::FrameRate {
        numerator: 30,
        denominator: 1,
    };
    let part = FilmPart::new(piece, rate);
    let shown = masks_shown_in(part, project, &knowledge, &offline, &shelves.recipe).unwrap();
    let needs = shown.cutouts.iter().flat_map(ShownTakes::needs);
    needs.map(|need| need.span).collect()
}

/// Просят ли вырезать пол целиком.
fn is_whole(spans: &[MediaRange]) -> bool {
    [0.0, SHOWN - 0.1].into_iter().all(|at| {
        let at = MediaTime::from_secs_f64(at);
        spans.iter().any(|span| span.contains(at))
    })
}

/// Ролик пишут с четвёртой секунды, а пол был в первых двух. Вырезать его нужно всё равно и целиком: падение считают с начала.
#[test]
fn a_late_piece_of_the_film_asks_for_the_early_obstacle() {
    let scene = Ahead::new("awaited-piece");
    let spans = asked(scene.project(), &scene.shelves, 4.0, 5.0);
    assert!(is_whole(&spans), "{spans:?}");
}

/// То же, но вырезан пол внутри графики, и стукаются о неё.
#[test]
fn an_outline_inside_a_graphic_is_asked_for_too() {
    let mut scene = Ahead::new("awaited-graphic");
    let project = &mut scene.stage.project;
    project.set_clip_physics(scene.floor, None).unwrap();
    let folded = project.fold_into_compound(&[scene.floor], LinkPolicy::PreserveLinks);
    let graphic = folded.unwrap().clips[0];
    let physics = Physics::new(PhysicsRole::Obstacle);
    project.set_clip_physics(graphic, Some(physics)).unwrap();
    let spans = asked(scene.project(), &scene.shelves, 4.0, 5.0);
    assert!(is_whole(&spans), "{spans:?}");
}

/// Предмет рассыпается песком, а сам он выключен: на кадре его нет, и форма его нужна одному песку.
#[test]
fn an_outline_that_only_sand_takes_is_asked_for_too() {
    let mut scene = Ahead::new("awaited-sand");
    let project = &mut scene.stage.project;
    project.set_clip_physics(scene.floor, None).unwrap();
    let frame = project.settings().frame_size();
    let sand = ClipSpec::matter(MatterKind::Sand, frame, range(0.0, 6.0));
    let sand = scene.stage.put(sand, [0.0, 0.0]);
    scene
        .stage
        .set(sand, PhysicsKnob::ComesFrom, choice("object"));
    let project = &mut scene.stage.project;
    project.set_matter_object(sand, Some(scene.floor)).unwrap();
    let hidden = project.set_clips_enabled(&[scene.floor], false, LinkPolicy::IgnoreLinks);
    hidden.unwrap();
    let spans = asked(scene.project(), &scene.shelves, 4.0, 5.0);
    assert!(is_whole(&spans), "{spans:?}");
}
