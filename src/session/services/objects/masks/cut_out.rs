//! `masks.cut_out`: вырезает предмет на всём, что монтаж показывает из файла.
//!
//! Документа служба не меняет: готовое лежит на полке плёнок, и находят его по отпечатку. Поэтому берётся за дело и сама, без просьб: маску, которой не хватает монтажу, досчитывает
//! впрок, а ту, что под рукой, — раньше всех.
//!
//! Предмет вырезают из файла, а не из клипа. Разрезали клип, показали его в другой ветке — плёнка та же, и работа над ней одна.
use super::{
    super::replaced::Rest,
    asks::{Ask, Asks},
    film_of,
    giving_way::giving_way,
    is_replaced,
    known_films::{FilmOf, Lack, Named},
    survey::{Cut, Surveys},
};
use crate::{
    engine::{cutouts::CutoutRecipe, ports::input, to_media_time, to_project_time},
    model::{
        ids::{ClipId, MaskId, MediaId},
        knowledge::Knowledge,
        project::{Clip, Project},
        time::TimeSpan,
    },
    session::{
        services::{models::absent, objects::footage::Part},
        works::{
            craft::{
                About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife,
                Telling, Wanted,
            },
            standing::Situation,
            tools::{Memory, Tools},
            underway::{Underway, left},
        },
    },
};
use kernel::{Frozen, Reading, ReadingAsked, reasons};
use media_engine::{
    cutouts::{Check, Manner, Urgency},
    error::EngineError,
    timeline::{CutoutNeed, ShownTakes},
};
use model_store::Presence;
use operations::{
    reasons::{CLIP_NOT_FOUND, MASK_NOT_FOUND},
    wire::{
        Around, Wire as _,
        ids::{Numbered as _, Ref},
    },
};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{collections::HashSet, sync::Arc, time::Instant};

pub const CUT_OUT: &str = "masks.cut_out";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CutOutInput {
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
    clip: Ref<ClipId>,
    /// Маска-предмет этого клипа: своя, у эффекта или силуэт для частиц.
    mask: Ref<MaskId>,
}

impl CutOutInput {
    /// Та же просьба от своего кода.
    pub fn of(variant: VariantId, clip: ClipId, mask: MaskId) -> Self {
        Self {
            variant: Some(variant),
            clip: Ref::write(&clip),
            mask: Ref::write(&mask),
        }
    }
}

pub struct CutOutErrand {
    variant: VariantId,
    /// По этому клипу и этой маске плёнку находят в документе снова.
    clip: ClipId,
    mask: MaskId,
    /// Клип, каким он был в миг заказа: по нему узнают, на какую из правок смотрят.
    seen: Option<Clip>,
    cut: Arc<Cut>,
    /// С именами сетей вместо папок.
    recipe: Arc<CutoutRecipe>,
    /// Просьба, если велели. `None` — служба взялась сама.
    ask: Option<Ask>,
    ordered: Instant,
}

pub(in crate::session) struct CutOut {
    surveys: Arc<Surveys>,
    asks: Asks,
    /// Сколько поручений составили.
    #[cfg(test)]
    composed: std::sync::atomic::AtomicUsize,
}

impl CutOut {
    pub(super) fn new(surveys: Arc<Surveys>) -> Self {
        Self {
            surveys,
            asks: Asks::default(),
            #[cfg(test)]
            composed: Default::default(),
        }
    }

    /// Ищет клип по всем монтажам, поэтому зовут его, когда за дело уже берутся, а не когда перечисляют дела.
    fn errand(
        &self,
        frozen: &Frozen,
        (clip, mask): (ClipId, MaskId),
        cut: Arc<Cut>,
        (recipe, ask): (Arc<CutoutRecipe>, Option<Ask>),
    ) -> CutOutErrand {
        #[cfg(test)]
        self.composed
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        CutOutErrand {
            variant: frozen.variant,
            clip,
            mask,
            seen: clip_anywhere(&frozen.document, clip).cloned(),
            cut,
            recipe,
            ask,
            ordered: Instant::now(),
        }
    }

    /// Служба без соседней: накидки такой проверке ни к чему.
    #[cfg(test)]
    pub(in crate::session) fn alone() -> Self {
        Self::new(Default::default())
    }

    #[cfg(test)]
    pub(in crate::session) fn composed(&self) -> usize {
        self.composed.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// Клип любого монтажа, открыт тот или нет.
fn clip_anywhere(document: &Project, clip: ClipId) -> Option<&Clip> {
    let montages = document.sequences();
    let mut clips = montages.flat_map(|(_, montage)| montage.clips());
    clips.find(|own| own.id() == clip)
}

impl Craft for CutOut {
    type Input = CutOutInput;
    type Errand = CutOutErrand;

    fn described(&self) -> Described {
        Described {
            id: CUT_OUT,
            summary: "Вырезает предмет на всём, что монтаж показывает из его файла. Само это начинается без просьб, если так выбрано в настройках; просьба ставит маску первой. Как \
                      идёт каждая, говорит masks.progress.",
            doing: "Cutting out an object",
            occupation: Occupation::Ahead("masks"),
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                CLIP_NOT_FOUND,
                MASK_NOT_FOUND,
                reasons::MASKS_NOT_SHOWN,
                reasons::MASKS_MODEL_ABSENT,
                reasons::ENGINE_NOT_HERE,
                reasons::ENGINE_FAILED,
            ],
        }
    }

    fn variant_of(&self, input: &CutOutInput) -> Option<VariantId> {
        input.variant
    }

    fn order(
        &self,
        input: CutOutInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<CutOutErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let clip = input::field(input.clip, &around, "clip")?;
        let mask = input::field(input.mask, &around, "mask")?;
        let absent = |reason, field: &str| {
            let refusal = Refusal::new(RefusalCode::NotFound).because(reason);
            refusal.in_field(field)
        };
        if clip_anywhere(&frozen.document, clip).is_none() {
            return Err(absent(CLIP_NOT_FOUND, "clip").with("clip", clip.name()));
        }
        let recipe = asking
            .settings
            .objects
            .cutting
            .recipe_by_names(asking.models);
        let survey = self.surveys.of(frozen.variant, &frozen.document, &recipe);
        let known = survey.mask(clip, mask);
        let known =
            known.ok_or_else(|| absent(MASK_NOT_FOUND, "mask").with("mask", mask.name()))?;
        let cut = known.cut.as_ref().ok_or_else(|| {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            let refusal = refusal.because(reasons::MASKS_NOT_SHOWN);
            refusal.in_field("mask").with("mask", mask.name())
        })?;
        let ask = self.asks.take(cut.print);
        let how = (Arc::new(recipe), Some(ask));
        let errand = self.errand(&frozen, (clip, mask), Arc::clone(cut), how);
        Ok(Ordered::about(frozen, errand))
    }

    /// Плёнки, которых не хватает: сначала та, на которую смотрят, потом те, о которых просили, потом остальные; ветка под глазами раньше других.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, CutOutErrand>> {
        let memory = now.memory;
        let films = &memory.objects.masks().cutouts;
        self.asks.wakes(&memory.afresh);
        let replaced = films.replaced();
        replaced.wakes(&memory.afresh);
        let cutting = &now.settings.objects.cutting;
        let known_models = &memory.models;
        let recipe = cutting.recipe_by_names(known_models.catalogue());
        let networks = cutting.networks(known_models.catalogue());
        let mut networks = networks.iter();
        let has_networks = networks.all(|model| known_models.presence(model) == Presence::Ready);
        let has_means = has_networks && !films.lacks_card();
        let looked_at = memory.attention.looked_at().mask;
        let mut documents: Vec<&'a Frozen> = now.open.documents.iter().collect();
        documents.sort_by_key(|frozen| frozen.variant != now.open.shown);
        let open: Vec<_> = documents.iter().map(|frozen| frozen.variant).collect();
        self.surveys.keep(&open);
        let seen = now.open.documents.iter();
        let seen = seen.map(|frozen| (frozen.variant, frozen.revision));

        let (mut named, mut wanted) = (Vec::new(), Vec::new());
        let mut known = HashSet::new();
        for frozen in documents {
            let survey = self.surveys.of(frozen.variant, &frozen.document, &recipe);
            for own in &survey.masks {
                let of = FilmOf {
                    variant: frozen.variant,
                    clip: own.clip,
                    mask: Some(own.mask),
                };
                let is_asked = films.is_asked(of);
                let is_next = own.cut.is_some()
                    && has_means
                    && !films.is_stopped(of)
                    && (cutting.starts_at_once || is_asked);
                named.push(Named {
                    of,
                    film: own.cut.as_ref().map(|cut| cut.print),
                    is_next,
                });
                let Some(cut) = own.cut.as_ref().filter(|_| is_next) else {
                    continue;
                };
                let is_looked_at = frozen.variant == now.open.shown && looked_at == Some(own.mask);
                let turn = match (is_looked_at, is_asked) {
                    (true, _) => Turn::LookedAt,
                    (false, true) => Turn::Asked,
                    (false, false) => Turn::Ahead,
                };
                wanted.push((turn, frozen, (own.clip, own.mask), Arc::clone(cut)));
            }
        }
        films.names(now.open.project, named);
        films.has_named(now.open.project, seen);
        // Сортировка устойчивая: остальные остаются в порядке монтажа.
        wanted.sort_by_key(|(turn, ..)| *turn);
        wanted.retain(|(.., cut)| {
            let is_ours = !self.asks.is_asked(cut.print) && !films.is_left_to_ask(cut.print);
            known.insert(cut.print) && is_ours
        });
        let sources = wanted.iter();
        let sources =
            sources.filter_map(|(_, frozen, _, cut)| film_of(&frozen.document, cut.source));
        replaced.only(sources, now.settings.objects.files_checked_every);
        let recipe = Arc::new(recipe);
        let wanted = wanted.into_iter().filter_map(|(turn, frozen, of, cut)| {
            let source = film_of(&frozen.document, cut.source);
            let rest = source.map_or(Rest::Untouched, |source| replaced.rest_of(source));
            // Ролик ещё меняют: возьмутся, как только перестанут.
            let mark = rest.mark()?;
            let key = format!("{:016x}-{}{mark}", cut.print, films.turn_of(cut.print));
            let recipe = Arc::clone(&recipe);
            let own = Wanted::new(key, move || {
                let errand = self.errand(frozen, of, cut, (recipe, None));
                Ordered::ahead(frozen.clone(), errand)
            });
            Some(match turn {
                Turn::LookedAt | Turn::Asked => own.overtaking(),
                Turn::Ahead => own,
            })
        });
        wanted.collect()
    }

    /// О плёнке, на которой упали, говорит она сама: её счёт кончается и тогда, когда рушится его поток.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Вход — сама плёнка: предмет, сети и куски файла, которые показывают. Остальной монтаж вправе меняться.
    fn inputs(&self, errand: &CutOutErrand, document: &Project, _: &Knowledge) -> Inputs {
        let survey = self.surveys.of(errand.variant, document, &errand.recipe);
        let known = survey.mask(errand.clip, errand.mask);
        let film = known.and_then(|own| own.cut.as_ref());
        let film = film.map(|cut| ("film".to_owned(), cut.print));
        Inputs::of(film).with_files(document.media_source(errand.cut.source))
    }

    fn make(&self, errand: &CutOutErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let own = &underway.tools().objects;
        let cutouts = &own.memory.masks.cutouts;
        let print = errand.cut.print;
        let lacks = |lack| move |_: &Refusal| cutouts.lacks(print, lack);
        let shown = with_folders(&errand.cut.shown, underway);
        let shown = shown.inspect_err(lacks(Lack::Networks))?;
        let visit = cutouts.card_visit();
        let cut_out = (own.means.masks.cut_out)(underway);
        let cut_out = cut_out.inspect_err(lacks(Lack::Card(visit)))?;
        if let Some(error) = cutouts.failure_since(print, errand.ordered) {
            return Err(failed(&error, errand.cut.source));
        }
        let film = cutouts.begin(print, Ask::cause(errand.ask.as_ref()));
        let mut needs = shown.needs();
        put_first(&mut needs, &shown, errand, underway.tools());
        let manner = Manner {
            order: underway.settings().objects.cutting.order,
            urgency: Urgency::Background,
            // Просят — значит, готовому не верят.
            check: if errand.ask.is_some() || cutouts.is_suspect(print) {
                Check::EveryFrame
            } else {
                Check::Index
            },
        };
        let count = needs.len().max(1) as f32;
        let outcome = giving_way(underway, cutouts.shelf(), |is_wanted| {
            for (done, need) in needs.iter().enumerate() {
                let report = |share: f32| {
                    let whole = (done as f32 + share) / count;
                    film.report(whole);
                    underway.report_in_loop(whole);
                };
                cut_out(need, manner, is_wanted, &report)?;
            }
            Ok(())
        });
        if outcome.as_ref().err() == Some(&EngineError::Cancelled) {
            return Err(left());
        }
        if is_replaced(cutouts, &outcome, underway) {
            film.leaves();
        } else {
            film.end(outcome.as_ref());
        }
        // О готовом сказали, и полка снова свободна.
        drop(outcome.map_err(|error| {
            // Подробности с путями остаются владельцу.
            eprintln!("Маска не вышла: {error}");
            failed(&error, errand.cut.source)
        })?);
        // Плёнка весит много: пора посмотреть, умещается ли кеш в предел.
        underway.tools().media.memory.cache.has_grown();
        let parts = shown.spans.iter().map(|span| {
            let [start, end] = [span.start, span.end].map(to_project_time);
            Part::write(TimeSpan::new(start, end))
        });
        let mut told = Map::new();
        told.insert("parts".to_owned(), json!(parts.collect::<Vec<_>>()));
        Ok(Made::told(told))
    }

    fn readings(&self) -> Vec<Telling> {
        vec![super::progress::of_masks()]
    }

    fn read(&self, asked: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        super::progress::read(asked, &memory.objects.masks().cutouts, &memory.attention)
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        crate::session::services::objects::trials::cut_out()
    }
}

pub(super) fn failed(error: &EngineError, source: MediaId) -> Refusal {
    input::engine_failed(error).with("media", source.name())
}

/// Чей черёд.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Turn {
    LookedAt,
    Asked,
    Ahead,
}

/// Отказ, если сетей, которые вырезают предметы, на этом компьютере нет. `None` — они на месте.
pub(in crate::session) fn cutting_models_absent(underway: &Underway<'_>) -> Option<Refusal> {
    let models = &underway.tools().models;
    let cutting = &underway.settings().objects.cutting;
    let networks = cutting.networks(models.known().catalogue());
    // Взгляд нужен на обе: недостающие называют разом.
    let looked = networks
        .each_ref()
        .map(|model| (model, models.look_at(model)));
    let (model, _) = looked.iter().find(|(_, now)| *now != Presence::Ready)?;
    let refusal = absent(reasons::MASKS_MODEL_ABSENT, &networks, models.known());
    Some(refusal.with("model", model.id.as_str()))
}

/// Тот же предмет, но сети названы папками на этом компьютере. Модель могли удалить мимо программы, поэтому смотрят на диск.
fn with_folders(shown: &ShownTakes, underway: &Underway<'_>) -> Result<ShownTakes, Refusal> {
    if let Some(refusal) = cutting_models_absent(underway) {
        return Err(refusal);
    }
    let models = &underway.tools().models;
    let cutting = &underway.settings().objects.cutting;
    let networks = cutting.networks(models.known().catalogue());
    let [holder, edge] = networks.map(|model| models.known().folder(&model));
    Ok(ShownTakes {
        takes: shown.takes.each(|cutout| {
            cutout.follower.clone_from(&holder);
            if let Some(care) = &mut cutout.edge {
                care.model.clone_from(&edge);
            }
        }),
        ..shown.clone()
    })
}

/// Первой считают ту правку, на которую сейчас смотрят.
fn put_first(needs: &mut [CutoutNeed], shown: &ShownTakes, errand: &CutOutErrand, tools: &Tools) {
    let at = tools.attention.looked_at().moment;
    let seen = errand.seen.as_ref();
    let Some(clip) = seen.filter(|clip| clip.timeline().contains(at)) else {
        return;
    };
    let seen = shown.takes.main_at(to_media_time(clip.frame_moment_at(at)));
    needs.sort_by_key(|need| Some(&need.cutout) != seen);
}
