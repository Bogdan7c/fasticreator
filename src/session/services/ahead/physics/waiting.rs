//! Чего ждёт файл с физикой. О ещё не вырезанный предмет никто не стукнется, и расчёт без него вышел бы другим: такой не пишут.
//!
//! Ждут в пределах самой работы: «Стоп» и правку она слышит, как и всегда. Недостающее делают другие службы, и если за него никто не возьмётся, работа кончается отказом, а не файлом. Что именно
//! вырезать ради физики, решает не она: перечень один у службы масок, экспорта и готовых кадров (`MontagePicture::felt_tracks` движка).
use super::{
    known::Working,
    recorder::{Assembled, Bodies, Montage},
};
use crate::{
    engine::solids::MontagePhysics,
    model::{ids::ClipId, knowledge::Knowledge, project::Project},
    project_file::unresolved_sources,
    session::{
        services::objects::masks::{
            cutting_models_absent,
            outlook::{AskedClip, Outlook},
        },
        works::underway::{Underway, left},
    },
};
use kernel::{ProjectTurn, reasons};
use media_engine::stacks::{Absent, Lack};
use operations::wire::ids::Numbered as _;
use protocol::{Refusal, RefusalCode, Revision, VariantId};
use std::{collections::BTreeSet, time::Duration};

/// Как часто смотреть, не готово ли. Не настройка: делают это минутами, а долю на глаз чаще и не показать.
const LOOKS_EVERY: Duration = Duration::from_millis(100);

/// Чего не хватает.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needed {
    /// Силуэта вырезанного предмета.
    ObjectMask,
    /// Накидки: что проходит перед поверхностью.
    Cover,
    /// Пути камеры.
    SteadyPath,
}

impl Needed {
    fn of(lack: Lack) -> Self {
        match lack {
            Lack::Cover => Self::Cover,
            Lack::SteadyPath => Self::SteadyPath,
            // Остальное силуэта не меняет, и среди недостающего расчёту его не бывает.
            Lack::ObjectMask | Lack::ImprovedCopy | Lack::SmoothFrame | Lack::Physics => {
                Self::ObjectMask
            }
        }
    }

    /// Так его зовут программам.
    pub const fn name(self) -> &'static str {
        match self {
            Self::ObjectMask => "object_mask",
            Self::Cover => "cover",
            Self::SteadyPath => "steady_path",
        }
    }
}

/// То, без чего запись не начинают.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Awaited {
    pub what: Needed,
    /// На каком клипе.
    pub clip: ClipId,
    /// Какая доля готова, от нуля до единицы.
    pub share: f32,
}

/// Чей монтаж пишут и какой он был в миг просьбы.
#[derive(Clone, Copy)]
pub(super) struct Whose {
    pub project: ProjectTurn,
    pub variant: VariantId,
    pub revision: Revision,
}

/// Тела, для которых на месте всё.
pub(super) struct Whole<'a> {
    pub bodies: Box<dyn Bodies>,
    /// Каким монтаж был в миг просьбы.
    asked: Montage<'a>,
    /// Ответы, с которыми тела собрали. Среди них бывают те, которых ждали уже здесь.
    knowledge: Knowledge,
}

impl Whole<'_> {
    /// Те же ли ответы и теперь. Путь камеры уточняют, когда приходят края кадра, и предмет на нём стоит уже чуть иначе.
    pub fn is_still_so(&self, underway: &Underway<'_>) -> bool {
        let steady = underway.tools().objects.memory().steady();
        let now = steady.learned(self.asked.document, self.asked.knowledge);
        now.steady_pictures() == self.knowledge.steady_pictures()
    }
}

/// Собирает тела, когда на месте всё, от чего зависит расчёт.
pub(super) fn whole<'a>(
    asked: Montage<'a>,
    whose: Whose,
    underway: &Underway<'_>,
    working: &Working<'_>,
) -> Result<Whole<'a>, Refusal> {
    forms_are_here(asked)?;
    let objects = underway.tools().objects.memory();
    loop {
        // Раньше сборки: что появится, пока собирают, то было не зря.
        let seen = objects.masks().grown();
        let knowledge = objects.steady().learned(asked.document, asked.knowledge);
        let montage = Montage {
            knowledge: &knowledge,
            ..asked
        };
        let absent = match (underway.tools().ahead.recorder)(montage, underway)? {
            Assembled::Whole(bodies) => {
                working.waits_for(None);
                return Ok(Whole {
                    bodies,
                    asked,
                    knowledge,
                });
            }
            Assembled::NotYet(absent) => absent,
        };
        let search = Search {
            asked,
            whose,
            underway,
            seen,
            knowledge: &knowledge,
        };
        while let Some(awaited) = search.awaited(&absent)? {
            working.waits_for(Some(awaited));
            // Делают другие, и до их конца эта работа сама о себе не расскажет: молчание приняли бы за зависание.
            underway.step();
            underway.wait_for_news_within(LOOKS_EVERY);
            if underway.should_stop() {
                return Err(left());
            }
        }
        if underway.should_stop() {
            return Err(left());
        }
    }
}

/// Файла, который даёт форму, нет на диске: силуэта не будет, сколько ни жди, а без него падение другое.
fn forms_are_here(montage: Montage<'_>) -> Result<(), Refusal> {
    let Some(physics) = MontagePhysics::of(montage.document, montage.knowledge) else {
        return Ok(());
    };
    let lost = unresolved_sources(montage.document);
    let mut forms = physics.sources(montage.document);
    match forms.find(|own| lost.contains(&own.id())) {
        None => Ok(()),
        Some(form) => Err(not_whole(FILE_MISSING)
            .with("media", form.id().name())
            .with("media_name", form.name())),
    }
}

/// Кто и когда сделает недостающее.
#[derive(Clone, Copy)]
struct Search<'a> {
    asked: Montage<'a>,
    whose: Whose,
    underway: &'a Underway<'a>,
    /// Сколько масок и накидок было, когда собирали тела.
    seen: [u64; 2],
    /// Ответы, с которыми их собирали.
    knowledge: &'a Knowledge,
}

impl Search<'_> {
    /// Чего ждать. `None` — ждать больше нечего, и пора собирать снова. Отказ важнее ожидания: без одного не помогут и остальные.
    fn awaited(&self, absent: &BTreeSet<Absent>) -> Result<Option<Awaited>, Refusal> {
        let mut waits = None;
        let mut is_ready = None;
        for Absent { clip, lack } in absent {
            let (what, clip) = (Needed::of(*lack), ClipId::from_value(*clip));
            match self.outlook(what, clip) {
                Outlook::Coming(share) => {
                    waits.get_or_insert(Awaited { what, clip, share });
                }
                Outlook::Ready => {
                    is_ready.get_or_insert((what, clip));
                }
                Outlook::NotStarted => return Err(self.nobody_starts(what, clip)),
                Outlook::Failed(error) => {
                    eprintln!("Физика не записана, силуэта не будет: {error}");
                    return Err(self.without(what, clip, FAILED));
                }
            }
        }
        if waits.is_some() {
            return Ok(waits);
        }
        match is_ready {
            // Говорят, что готово, а на диске этого нет: стёрли мимо программы. Круг за кругом собирать одно и то же незачем.
            Some((what, clip)) if !self.has_news(what) => Err(self.without(what, clip, LOST)),
            _ => Ok(None),
        }
    }

    /// Прибавилось ли готового с тех пор, как собирали тела.
    fn has_news(&self, what: Needed) -> bool {
        let objects = self.underway.tools().objects.memory();
        let asked = self.asked;
        match what {
            Needed::ObjectMask | Needed::Cover => objects.masks().grown() != self.seen,
            Needed::SteadyPath => {
                let now = objects.steady().learned(asked.document, asked.knowledge);
                now.steady_pictures() != self.knowledge.steady_pictures()
            }
        }
    }

    fn outlook(&self, what: Needed, clip: ClipId) -> Outlook {
        let objects = self.underway.tools().objects.memory();
        let Montage {
            document,
            knowledge,
            ..
        } = self.asked;
        let asked = AskedClip {
            project: self.whose.project,
            variant: self.whose.variant,
            revision: self.whose.revision,
            clip,
        };
        match what {
            Needed::ObjectMask => objects.masks().cutouts.outlook(asked),
            Needed::Cover => objects.masks().covers.outlook(asked),
            // Неудача — тоже ответ: клип показывают, как он снят, и таким его увидит расчёт.
            Needed::SteadyPath => match objects.steady().coming(document, knowledge) {
                Some(share) => Outlook::Coming(share),
                None => Outlook::Ready,
            },
        }
    }

    /// Сами за это не возьмутся. Нет сетей — называют их: скачать их человек может сразу.
    fn nobody_starts(&self, what: Needed, clip: ClipId) -> Refusal {
        let absent = match what {
            Needed::ObjectMask => cutting_models_absent(self.underway),
            Needed::Cover | Needed::SteadyPath => None,
        };
        absent.unwrap_or_else(|| self.without(what, clip, NOT_STARTED))
    }

    fn without(&self, what: Needed, clip: ClipId, why: &str) -> Refusal {
        let refusal = not_whole(why)
            .with("what", what.name())
            .with("clip", clip.name());
        // Номер человеку ничего не скажет.
        match name_of(self.asked.document, clip) {
            Some(name) => refusal.with("clip_name", name),
            None => refusal,
        }
    }
}

fn name_of(document: &Project, clip: ClipId) -> Option<&str> {
    let mut clips = document.clips_everywhere();
    clips.find(|own| own.id() == clip).map(|own| own.name())
}

/// Почему недостающего не будет. Сами за него не возьмутся: так выбрано в настройках, или человек остановил.
pub const NOT_STARTED: &str = "not_started";
/// Взялись, и не вышло.
pub const FAILED: &str = "failed";
/// Было готово и пропало с диска.
pub const LOST: &str = "lost";
/// Нет файла, по картинке которого узнают форму.
pub const FILE_MISSING: &str = "file_missing";

fn not_whole(why: &str) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Unavailable);
    refusal.because(reasons::PHYSICS_NOT_WHOLE).with("why", why)
}
