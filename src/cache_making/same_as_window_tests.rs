//! Общая проверка помощников: монтаж и полки у них обязаны быть теми же, что у окна. Настроек помощник не читает, и
//! потерянная по дороге молча увела бы его к другим готовым копиям: файл и кадры впрок разошлись бы с показом.
#![allow(clippy::unwrap_used)]
use crate::model::knowledge::Knowledge;
use crate::test_support::DirectEdits;
use crate::{
    engine::{
        automation::SoundAutomation,
        build_timeline,
        cutouts::CutoutRecipe,
        effect_permits::EffectPermits,
        plan::PlaybackPlan,
        shelves::{FootageLooks, Shelves},
        sound_graphs::{SoundChoices, SoundGraphs},
    },
    model::{
        detail::DetailCare,
        mask::{ClueSide, MaskObject, MaskOwner, MaskTemplate, ObjectClue, ObjectEdge},
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::{ClipSpec, MaskEdit, Project, Speed, TrackKind},
        settings::{FrameRate, ProjectSettings},
        speed_curve::{FrameFill, SpeedRendering},
        time::{Time, TimeRange},
    },
    test_support::TempDir,
};
use media_engine::{
    stacks::Survey,
    timeline::{CutoutNeed, Timeline},
};
use std::sync::Arc;

type Change = fn(&mut FootageLooks, &mut CutoutRecipe);

/// Всё, что человек выбирает в окне и что меняет сам монтаж. Каждая настройка идёт отдельно: вместе они прикрыли бы
/// потерю друг друга.
const CHOICES: [(&str, Change); 5] = [
    ("шум", |looks, _| looks.noise.neighbours += 1),
    ("детали", |looks, _| looks.detail.calm += 1),
    ("плавность", |looks, _| {
        looks.smooth.look.samples += 1;
    }),
    ("затвор", |looks, _| looks.smooth.shutter = 0.75),
    ("вырезание", |_, recipe| recipe.detail += 1),
];

/// `assemble` проводит монтаж и полки окна тем же путём, каким их получает помощник, и отдаёт то, что он собрал.
pub(crate) fn every_choice_reaches_the_helper(
    name: &str,
    assemble: impl Fn(&Project, &Shelves) -> (Timeline, Shelves),
) {
    let folder = TempDir::new(name);
    let project = improved_everywhere(&folder);
    let window = |change: Change| {
        let (mut looks, mut recipe) = (FootageLooks::usual(), CutoutRecipe::default());
        change(&mut looks, &mut recipe);
        let mut shelves = Shelves::of_system(looks);
        shelves.recipe = Arc::new(recipe);
        shelves.physics.beside_project = Some(folder.path().join("kept"));
        shelves.sounds = SoundGraphs::on_processor(SoundChoices {
            longest_tail: std::time::Duration::from_secs(7),
            ..SoundChoices::default()
        });
        shelves
    };
    let usual = Shown::of(&in_window(&project, &window(|_, _| {})));
    for (choice, change) in CHOICES {
        let window = window(change);
        let shown = Shown::of(&in_window(&project, &window));
        assert!(shown != usual, "{choice}: на монтаже выбора не видно");
        let (timeline, shelves) = assemble(&project, &window);
        assert!(
            Shown::of(&timeline) == shown,
            "{choice}: помощник собрал другой монтаж"
        );
        // Закреплённая физика и настройки звука на этом монтаже не видны. Словами сверяются все полки, в том числе будущие.
        assert_eq!(format!("{shelves:?}"), format!("{window:?}"), "{choice}");
    }
}

/// Замедленный клип с вырезанным предметом, которому убирают шум и прибавляют детали.
fn improved_everywhere(folder: &TempDir) -> Project {
    let seconds = |value: f64| Time::try_from_secs_f64(value).unwrap();
    // Что внутри файла, здесь никто не читает: важно, что он есть.
    let path = folder.file("street.mp4");
    std::fs::write(&path, "видео").unwrap();
    let mut project = Project::new(ProjectSettings::default());
    let streams = MediaStreams::only(MediaKind::Video);
    let file = MediaSourceSpec::new("street.mp4", streams, seconds(20.0))
        .with_frame_rate(FrameRate::whole(30).unwrap())
        .with_path(path.to_str().unwrap());
    let media = project.add_source(file).unwrap();
    let video = project.add_track(TrackKind::Video, "V1");
    let range = TimeRange::new(Time::ZERO, seconds(2.0)).unwrap();
    let half = Speed::from_multiplier(0.5).unwrap();
    let clip = ClipSpec::media("street.mp4", media, range, Time::ZERO, half);
    let clip = project.add_clip(video, clip).unwrap();
    let smooth = SpeedRendering {
        frames: FrameFill::Smooth,
        ..Default::default()
    };
    project.set_clip_speed_rendering(clip, smooth).unwrap();
    let mut style = project.clip(clip).unwrap().style().clone();
    style.denoise = 100;
    style.detail = DetailCare {
        strength: 100,
        ..Default::default()
    };
    project
        .set_clip_style(clip, style, &Knowledge::default())
        .unwrap();
    let object = MaskObject {
        shown_at: Time::ZERO,
        frame: Some([0.1, 0.2, 0.8, 0.9]),
        clues: vec![ObjectClue {
            at: [0.4, 0.5],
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
    project
}

fn in_window(project: &Project, shelves: &Shelves) -> Timeline {
    let plan = PlaybackPlan::snapshot(project).unwrap();
    let (automation, permits) = (SoundAutomation::default(), EffectPermits::default());
    build_timeline(&plan, &Default::default(), &automation, shelves, &permits)
}

/// По чему узнают монтаж: отпечатки кадров и маски, которых он ждёт. Чем вырезать, в отпечаток не входит.
#[derive(PartialEq)]
struct Shown {
    survey: Survey,
    cutouts: Vec<CutoutNeed>,
}

impl Shown {
    fn of(timeline: &Timeline) -> Self {
        Self {
            survey: Survey::of(timeline),
            cutouts: timeline.cutouts_to_make(),
        }
    }
}
