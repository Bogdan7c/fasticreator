//! Монтаж одной версии для кадров и звука: собран как для файла и помнится до следующей.
use super::{input, studio::go_on, workshop::Kit};
use crate::{
    cutouts::CutoutRecipe,
    frame_look::FrameLook,
    journal::{self, Sought, Store, WhyRebuilt},
    model::{knowledge::KnowledgeRevision, project::Place, time::TimeRange},
    plan::Purpose,
    smooth_frames::SmoothRecipe,
    solids::SolidsWorks,
    sound_graphs::SoundChoices,
    timeline::to_project_time,
    whole_montage::{Assembly, AssemblyError, Show, WholeMontage},
};
use kernel::{Frozen, Learned, ProjectTurn, reasons};
use media_engine::{
    denoise::NoiseLook, detail::DetailLook, error::EngineError, stacks::Lack, time::MediaRange,
    timeline::Timeline,
};
use protocol::{Refusal, RefusalCode, Revision, VariantId};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};
use trace::{Causes, PlanTrace, RevisionId};

/// Какой монтаж нужен.
pub(super) struct Need {
    pub frozen: Frozen,
    pub place: Place,
    pub purpose: Purpose,
    pub show: Show,
}

/// Всё, от чего зависит собранное. Прежний ключ — прежний и монтаж.
#[derive(PartialEq)]
pub(super) struct MontageKey {
    project: ProjectTurn,
    variant: VariantId,
    revision: Revision,
    knowledge: KnowledgeRevision,
    place: Place,
    purpose: Purpose,
    looks: Looks,
}

/// Столько видов одной версии помнят разом: прибор берёт кадр и место, которое в нём считать. Не настройка: больше двух за одну просьбу
/// не бывает.
const VIEWS: usize = 2;

impl MontageKey {
    /// Из-за чего прежний монтаж не годится. `None` — прежнего не было.
    fn differs_from(&self, known: Option<&Self>) -> WhyRebuilt {
        match known {
            Some(known) if known.project != self.project => WhyRebuilt::Opened,
            Some(known) if known.revision != self.revision => WhyRebuilt::Edited,
            Some(known) if known.knowledge != self.knowledge => WhyRebuilt::Answered,
            Some(known) if known.looks != self.looks => WhyRebuilt::Shelved,
            Some(_) => WhyRebuilt::Viewed,
            None => WhyRebuilt::Opened,
        }
    }
}

/// Как человек просил улучшать и считать: с другим выбором нашлись бы другие готовые копии.
#[derive(PartialEq)]
struct Looks {
    recipe: CutoutRecipe,
    smooth: SmoothRecipe,
    noise: NoiseLook,
    detail: DetailLook,
    sound: SoundChoices,
    kept_physics: Option<PathBuf>,
}

impl MontageKey {
    pub fn of(need: &Need, kit: &Kit) -> Self {
        Self {
            project: need.frozen.project,
            variant: need.frozen.variant,
            revision: need.frozen.revision,
            knowledge: need.frozen.knowledge.revision(),
            place: need.place,
            purpose: need.purpose,
            looks: Looks::of(kit),
        }
    }
}

impl Looks {
    fn of(kit: &Kit) -> Self {
        let shelves = &kit.shelves;
        Self {
            recipe: shelves.recipe.as_ref().clone(),
            smooth: SmoothRecipe::of(&shelves.smooth),
            noise: shelves.clean.look(),
            detail: shelves.detail.look(),
            sound: *shelves.sounds.choices(),
            kept_physics: shelves.physics.beside_project.clone(),
        }
    }
}

/// Последний собранный монтаж и своя физика. Чужой — окна — порт не занимает: там помнят миры, которые человек вернёт
/// отменой.
#[derive(Default)]
pub(super) struct Montages {
    solids: Option<SolidsWorks>,
    last: Option<(MontageKey, Views)>,
}

/// Виды одной версии: картинка с каким-то взглядом или звук.
type Views = Vec<(Show, Arc<WholeMontage>)>;

impl Montages {
    pub fn ready(
        &mut self,
        need: Need,
        kit: &Kit,
        stop: &AtomicBool,
    ) -> Result<Arc<WholeMontage>, Refusal> {
        go_on(stop)?;
        let key = MontageKey::of(&need, kit);
        let why = key.differs_from(self.last.as_ref().map(|(known, _)| known));
        let version = RevisionId::new(key.revision.0);
        let views = match self.last.take() {
            Some((known, views)) if known == key => views,
            // Прежняя версия больше не нужна.
            _ => Vec::new(),
        };
        let (_, views) = self.last.insert((key, views));
        if let Some((_, montage)) = views.iter().find(|(show, _)| *show == need.show) {
            journal::looked(Store::Montage, Sought::Found);
            return Ok(Arc::clone(montage));
        }
        journal::looked(Store::Montage, Sought::Missed);
        let rebuilding = journal::rebuilding(why, PlanTrace::fresh(), version);
        let Frozen {
            document,
            knowledge,
            ..
        } = need.frozen;
        let seen = document.seen_from(need.place, &knowledge);
        let project =
            seen.map_err(|gone| Refusal::from(operations::fault_of_place(gone)).in_field("place"))?;
        let solids = match &self.solids {
            Some(solids) => solids.clone(),
            None => self.solids.insert(kit.own_physics()?).clone(),
        };
        let montage = WholeMontage::assemble(Assembly {
            gpu: &kit.gpu,
            project,
            knowledge: &knowledge,
            shelves: kit.shelves.clone(),
            solids: &solids,
            purpose: need.purpose,
            show: need.show.clone(),
            cancel: stop,
            because: Causes::UNKNOWN.with(RevisionId::new(need.frozen.revision.0)),
        });
        let mut montage = montage.map_err(|error| not_assembled(&error))?;
        if let Some(heard) = montage.heard.take() {
            kit.overheard.note(Learned {
                about: need.frozen.project,
                told: knowledge.with_heard(heard),
                seen: knowledge,
            });
        }
        let montage = Arc::new(montage);
        rebuilding.is_handed_over();
        if views.len() == VIEWS {
            views.remove(0);
        }
        views.push((need.show, Arc::clone(&montage)));
        Ok(montage)
    }

    /// Чего-то не хватило: к следующей просьбе оно могло появиться на диске, и собирать надо заново. Сорвавшийся расчёт помнили бы вместе с
    /// его миром, и повторять просьбу было бы незачем: такую физику начинают с чистого листа.
    pub fn look_again(&mut self, kit: &Kit) {
        let views = self.last.take().map(|(_, views)| views);
        let mut views = views.iter().flatten();
        if views.any(|(_, montage)| montage.has_broken_physics()) {
            self.solids = None;
        }
        kit.shelves.forget_files();
    }

    pub fn rest(&mut self) {
        *self = Self::default();
    }
}

/// Монтаж, каким его показало бы окно: по нему решают, чего не хватает. Физика — та же, что у показа: вернётся окно — найдёт этот мир готовым.
pub fn montage_for_plans(
    frozen: &Frozen,
    place: Place,
    kit: &Kit,
    stop: &AtomicBool,
) -> Result<Timeline, Refusal> {
    let mut montages = Montages {
        solids: kit.solids.clone(),
        last: None,
    };
    let need = Need {
        frozen: frozen.clone(),
        place,
        purpose: Purpose::Editing,
        show: Show::Picture(FrameLook::Finished),
    };
    let whole = montages.ready(need, kit, stop)?;
    Ok(whole.timeline.clone())
}

fn not_assembled(error: &AssemblyError) -> Refusal {
    match error {
        AssemblyError::Unheard(EngineError::Cancelled) => Refusal::new(RefusalCode::Unavailable),
        AssemblyError::Unheard(error) => input::engine_failed(error),
        AssemblyError::Unreadable(_) => Refusal::new(RefusalCode::Failed)
            .because(reasons::ENGINE_FAILED)
            .with("why", "unreadable_project"),
    }
}

/// Чего не хватило нарисованному кадру: те же имена, что в `lacking` ресурсов.
pub fn names_of_lacks(lacks: &BTreeSet<Lack>) -> Vec<String> {
    let mut lacking = Lacking::default();
    lacking.note_lacks(lacks);
    lacking.names()
}

/// Чего не хватило готовому виду. Имена постоянные: их видит клиент.
#[derive(Default)]
pub(super) struct Lacking(BTreeSet<&'static str>);

impl Lacking {
    /// Файла нет на месте или он не прочитался: клип пропущен.
    pub const SOURCE: &str = "source";
    /// Путь камеры без тряски ещё не посчитан: клип показан, как он снят.
    pub const STEADY_PATH: &str = "steady_path";
    /// Минута голоса ещё не вычищена: она звучит с шумом.
    pub const CLEAN_VOICE: &str = "clean_voice";
    /// Физика не посчиталась: предметы в кадре стоят там, где их застал отказ.
    pub const PHYSICS: &str = "physics";
    /// По той же причине нет ударов, на которые отвечает звук.
    pub const STRIKES: &str = "strikes";

    /// Чего не хватает клипам этого отрезка.
    pub fn of(montage: &WholeMontage, within: MediaRange) -> Self {
        let mut lacking = Self::default();
        let [start, end] = [within.start, within.end].map(to_project_time);
        // У пустого отрезка и клипов нет.
        let Ok(within) = TimeRange::new(start, end) else {
            return lacking;
        };
        lacking.note(montage.misses_files(within), Self::SOURCE);
        lacking.note(montage.is_unsteady(within), Self::STEADY_PATH);
        lacking
    }

    pub fn note(&mut self, is_lacking: bool, what: &'static str) {
        if is_lacking {
            self.0.insert(what);
        }
    }

    pub fn note_lacks(&mut self, lacks: &BTreeSet<Lack>) {
        self.0.extend(lacks.iter().map(|lack| match lack {
            Lack::ImprovedCopy => "improved_copy",
            Lack::SmoothFrame => "smooth_frame",
            Lack::ObjectMask => "object_mask",
            Lack::Cover => "cover",
            Lack::SteadyPath => Self::STEADY_PATH,
            Lack::Physics => Self::PHYSICS,
        }));
    }

    pub fn join(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn names(&self) -> Vec<String> {
        self.0.iter().map(|name| (*name).to_owned()).collect()
    }

    /// Отказ тому, кто черновика не хочет. «Позже»: недостающее готовят, и ту же просьбу стоит повторить.
    pub fn refusal(&self) -> Refusal {
        Refusal::new(RefusalCode::NotReady)
            .because(reasons::RESOURCE_LACKING)
            .with("lacking", self.names())
    }
}
