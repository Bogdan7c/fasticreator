//! Маски вырезанных предметов и накидки глазами приложения: какие показывает монтаж и что из них уже есть.
//!
//! Какие именно нужны, решает собранный монтаж: клип бывает выключен, спрятан за соло, нужен одной формой для частиц или только затем, чтобы о него стукались. Свой список
//! рядом с монтажом рано или поздно разошёлся бы с ним, и маску, без которой кадр не показать, никто бы не посчитал.
use crate::{
    automation::SoundAutomation,
    cutouts::CutoutRecipe,
    effect_permits::EffectPermits,
    model::{
        ids::MediaId,
        knowledge::Knowledge,
        project::{Clip, Project},
    },
    plan::PlaybackPlan,
    refusal::EngineRefusal,
    shelves::{FootageLooks, Shelves},
    smooth_frames::SmoothRecipe,
    timeline::build_timeline,
};
use media_engine::{
    cutouts::{self, SeenShape},
    denoise::NoiseLook,
    detail::DetailLook,
    error::EngineError,
    smooth::SmoothLook,
    stacks::{Absent, Lack},
    time::{FrameRate, Frames, MediaRange, MediaTime},
    timeline::{Cutout, ShownTakes, Takes, Timeline, VeilNeed},
};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, sync::Arc};

/// Предметы вырезают из исходных кадров: как те чистят и сглаживают, на маски не влияет, и подойдёт любой ответ.
fn looks_that_do_not_matter() -> FootageLooks {
    FootageLooks {
        noise: NoiseLook::default(),
        detail: DetailLook::default(),
        smooth: SmoothRecipe {
            look: SmoothLook::default(),
            shutter: 0.0,
        },
    }
}

/// Всё, что монтаж показывает через маски и накидки. Есть ли оно уже на диске, здесь не знают.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShownMasks {
    pub cutouts: Vec<ShownTakes>,
    pub veils: Vec<VeilNeed>,
}

impl ShownMasks {
    /// То же вместе с другим монтажом: предмет, который показывают оба, один.
    pub fn join(&mut self, other: Self) {
        for own in other.cutouts {
            let mut known = self.cutouts.iter_mut();
            match known.find(|known| known.takes == own.takes && known.frame_rate == own.frame_rate)
            {
                None => self.cutouts.push(own),
                Some(known) => {
                    let spans = own.spans.into_iter();
                    let new: Vec<_> = spans.filter(|span| !known.spans.contains(span)).collect();
                    known.spans.extend(new);
                }
            }
        }
        self.veils.extend(other.veils);
    }
}

/// Собирает монтаж и спрашивает у него. На диск не ходит. `knowledge` — готовые пути камеры: накидка и маска, которая едет за предметом, лежат в выправленном кадре. `offline` —
/// файлы, которых нет на месте: вырезать из них нечего. `recipe` — чем вырезать.
pub fn masks_shown(
    project: &Project,
    knowledge: &Knowledge,
    offline: &HashSet<MediaId>,
    recipe: &CutoutRecipe,
) -> Result<ShownMasks, String> {
    let timeline = montage_of_masks(project, knowledge, offline, recipe)?;
    Ok(ShownMasks {
        cutouts: timeline.takes_to_make(),
        veils: timeline.veils_to_make(),
    })
}

/// Часть монтажа, которая ляжет в файл.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilmPart {
    start_ticks: i64,
    end_ticks: i64,
    /// Кадров в секунду у файла, дробью: у него бывает своя частота.
    frame_rate: [u32; 2],
}

impl FilmPart {
    pub const fn new(range: MediaRange, frame_rate: FrameRate) -> Self {
        Self {
            start_ticks: range.start.ticks(),
            end_ticks: range.end.ticks(),
            frame_rate: [frame_rate.numerator, frame_rate.denominator],
        }
    }
}

/// То же, но только ради части, которая ляжет в файл.
pub fn masks_shown_in(
    part: FilmPart,
    project: &Project,
    knowledge: &Knowledge,
    offline: &HashSet<MediaId>,
    recipe: &CutoutRecipe,
) -> Result<ShownMasks, String> {
    let timeline = montage_of_masks(project, knowledge, offline, recipe)?;
    let [numerator, denominator] = part.frame_rate;
    let rate = FrameRate {
        numerator,
        denominator,
    };
    let [start, end] = [part.start_ticks, part.end_ticks].map(MediaTime::from_ticks);
    let frames = Frames::of_film(MediaRange::new(start, end), rate);
    Ok(ShownMasks {
        cutouts: timeline.takes_for(&frames),
        veils: timeline.veils_for(&frames),
    })
}

fn montage_of_masks(
    project: &Project,
    knowledge: &Knowledge,
    offline: &HashSet<MediaId>,
    recipe: &CutoutRecipe,
) -> Result<Timeline, String> {
    let plan = PlaybackPlan::snapshot_with(project, knowledge, None)
        .map_err(|error| format!("The project cannot be read: {error:?}"))?;
    let shelves = shelves_for(recipe);
    // Ни звук, ни проверка эффектов на накидки не влияют, а маска непроверенного эффекта досчитается зря, но верно.
    let (automation, permits) = (SoundAutomation::default(), EffectPermits::default());
    Ok(build_timeline(
        &plan,
        offline,
        &automation,
        &shelves,
        &permits,
    ))
}

/// Чего не хватило готовому файлу, словами движка.
pub fn absent_error(absent: Absent) -> EngineError {
    let Absent { clip, lack } = absent;
    match lack {
        Lack::Cover => EngineError::NotCovered { clip },
        Lack::SteadyPath => EngineError::NotSteadied { clip },
        // Остальное силуэта не меняет, и среди недостающего расчёту его не бывает.
        Lack::ObjectMask | Lack::ImprovedCopy | Lack::SmoothFrame | Lack::Physics => {
            EngineError::NotCutOut { clip }
        }
    }
}

/// Отказ готовому файлу словами человека: клип, из-за которого он не вышел, зовут по имени, в каком бы монтаже он ни лежал.
pub fn refusal_in(project: &Project, error: &EngineError) -> EngineRefusal {
    let named = |number: u64| {
        let mut clips = project.sequences().flat_map(|(_, montage)| montage.clips());
        let clip = clips.find(|clip| clip.id().value() == number);
        clip.map_or_else(|| format!("clip {number}"), |clip| clip.name().to_owned())
    };
    match error {
        EngineError::NotCutOut { clip } => EngineRefusal::NotCutOut {
            clip: named(*clip),
            number: Some(*clip),
        },
        EngineError::NotCovered { clip } => EngineRefusal::NotCovered {
            clip: named(*clip),
            number: Some(*clip),
        },
        EngineError::NotSteadied { clip } => EngineRefusal::NotSteadied {
            clip: named(*clip),
            number: Some(*clip),
        },
        other => other.into(),
    }
}

/// Клип, на котором вырезан этот предмет: по нему человек узнаёт, какая маска не вышла. `recipe` — тот, с которым её искали.
pub fn clip_cut_by(project: &Project, cutout: &Cutout, recipe: &CutoutRecipe) -> Option<u64> {
    let shelves = shelves_for(recipe);
    let is_cut = |clip: &&Clip| {
        let source = clip.media_source().and_then(|id| project.media_source(id));
        let objects = clip.all_masks().filter_map(|(_, mask)| mask.object());
        let mut takes = objects.filter_map(|object| shelves.takes(source?, object));
        takes.any(|takes| takes.has(cutout))
    };
    let mut clips = project.sequences().flat_map(|(_, montage)| montage.clips());
    clips.find(is_cut).map(|clip| clip.id().value())
}

/// Полки, с которыми монтаж собирают ради одних масок.
pub fn shelves_for(recipe: &CutoutRecipe) -> Shelves {
    Shelves {
        recipe: Arc::new(recipe.clone()),
        ..Shelves::of_system(looks_that_do_not_matter())
    }
}

/// Готовые кадры масок: что от предмета видно и с чего начинают его правку. Читает плёнки с диска, даже когда их ещё пишут.
#[derive(Clone, Default)]
pub struct CutoutFrames {
    /// Единственный посчитанный кадр: его задаёт проверка.
    #[cfg(any(test, feature = "test-support"))]
    staged: Option<fake::StagedFrame>,
}

impl CutoutFrames {
    /// Форма предмета на кадре файла: с неё начинается правка. `None` — кадр ещё не посчитан.
    pub fn shape_at(&self, takes: &Takes, moment: MediaTime) -> Option<SeenShape> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(staged) = &self.staged {
            return staged.at(moment);
        }
        cutouts::shape_at(takes, moment)
    }

    /// То, что от предмета видно на экране.
    pub fn edge_at(&self, takes: &Takes, moment: MediaTime) -> Option<SeenShape> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(staged) = &self.staged {
            return staged.at(moment);
        }
        cutouts::edge_at(takes, moment)
    }

    /// Готов ли этот кадр у одного показа до конца.
    fn has_frame(&self, take: &Cutout, moment: MediaTime) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(staged) = &self.staged {
            return staged.is_ready();
        }
        cutouts::is_cut_out(take, moment)
    }

    /// Виден ли на этом кадре уже последний показ, а не тот, что был до правки.
    pub fn is_up_to_date(&self, takes: &Takes, moment: MediaTime) -> bool {
        let main = takes.main_at(moment);
        main.is_some_and(|take| self.has_frame(take, moment))
    }
}

/// Работа для проверок окна: ничего не считает, а ход задаёт тест.
#[cfg(any(test, feature = "test-support"))]
#[expect(clippy::unwrap_used, reason = "это часть тестов")]
pub mod fake {
    use super::*;
    use media_engine::{
        cutouts::Manner,
        timeline::{CutoutNeed, Veil},
    };
    use std::sync::{Mutex, MutexGuard};

    /// Чем ответить на просьбу посчитать.
    #[derive(Clone, Debug, PartialEq)]
    pub enum MakingProgress {
        /// Готовая доля, от нуля до единицы.
        Working(f32),
        Ready,
        Failed(EngineError),
    }

    pub struct FakeMaskState {
        /// Маски, которые считают прямо сейчас, и как.
        pub cutting: Vec<(CutoutNeed, Manner)>,
        /// Всё, за что брались, по порядку.
        pub begun: Vec<CutoutNeed>,
        /// Один ответ на все маски. `None` — работа только началась.
        pub progress: Option<MakingProgress>,
        /// Сколько раз спросили, нужны ли маски ещё.
        pub steps: u64,
        /// То же о накидках.
        pub veiling: Vec<Arc<Veil>>,
        pub veil_progress: Option<MakingProgress>,
        /// Единственный посчитанный кадр.
        pub seen: Option<SeenShape>,
        /// Готов ли он вместе с последней правкой.
        pub is_frame_ready: bool,
    }

    /// Копия указывает на ту же работу: одна у приложения, другая у теста.
    #[derive(Clone)]
    pub struct FakeMaskMaking(Arc<Mutex<FakeMaskState>>);

    impl Default for FakeMaskMaking {
        fn default() -> Self {
            Self(Arc::new(Mutex::new(FakeMaskState {
                cutting: Vec::new(),
                begun: Vec::new(),
                progress: None,
                steps: 0,
                veiling: Vec::new(),
                veil_progress: None,
                seen: None,
                is_frame_ready: false,
            })))
        }
    }

    impl FakeMaskMaking {
        pub fn state(&self) -> MutexGuard<'_, FakeMaskState> {
            self.0.lock().unwrap()
        }

        /// Окно читает кадры отсюда, а не с диска.
        pub fn frames(&self) -> CutoutFrames {
            CutoutFrames {
                staged: Some(StagedFrame(self.clone())),
            }
        }
    }

    #[derive(Clone)]
    pub(super) struct StagedFrame(FakeMaskMaking);

    impl StagedFrame {
        pub fn at(&self, moment: MediaTime) -> Option<SeenShape> {
            let seen = self.0.state().seen.clone();
            seen.filter(|shape| shape.seen.contains(moment))
        }

        pub fn is_ready(&self) -> bool {
            self.0.state().is_frame_ready
        }
    }
}
