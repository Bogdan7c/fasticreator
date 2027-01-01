//! Маски вырезанных предметов и накидки перед поверхностями.
//!
//! | Модуль | Что в нём |
//! | --- | --- |
//! | [`cut_out`] | `masks.cut_out`: вырезает предмет на всём, что показывает монтаж |
//! | [`pick`] | `masks.pick`: вырезает предмет, на который показали точками или рамкой |
//! | [`showing`] | Каким показанный предмет ложится в документ: одно для руки и для программы |
//! | [`cover`] | `tracking.surface.cover`: что проходит перед поверхностью, на которой лежит клип |
//! | [`survey`] | Какие маски и накидки есть в документе и какие из них показывают |
//! | [`asks`] | О каких плёнках просят: просьба и собственный почин — одно дело |
//! | [`giving_way`] | Счёт, который уступает показу и отпускает плёнки перед экспортом и очисткой кеша |
//! | [`known_films`] | Память о том, как идёт каждая |
//! | [`progress`] | Чтения о ходе |
//! | [`cutting`] | Чем и как вырезать |
//!
//! Плёнки масок и накидки пишет движок прямо из видеопамяти на полку. Через службы они не проходят: здесь знают только, какие нужны и сколько готово.
mod asks;
pub mod cover;
pub mod cut_out;
pub mod cutting;
mod giving_way;
mod known_films;
pub mod outlook;
pub mod pick;
mod progress;
pub mod showing;
mod survey;

pub(in crate::session) use cut_out::cutting_models_absent;
pub use known_films::{FilmOf, FilmState, KnownFilms};

use super::Served;
use crate::{
    engine::{cache_gate::CacheGates, cache_kind::CacheKind},
    model::{ids::MediaId, project::Project},
    session::works::underway::Underway,
};
use giving_way::Shelf;
use kernel::{ProjectTurn, Waker};
use media_engine::{
    cutouts::{Manner, cut_out as cut_out_film},
    error::EngineError,
    timeline::{CutoutNeed, Veil},
    veils::cover_up as cover_up_film,
};
use protocol::{Refusal, VariantId};
use std::{path::Path, sync::Arc};
use survey::Surveys;

pub(super) fn all() -> Vec<Served> {
    let surveys = Arc::<Surveys>::default();
    vec![
        Served::by(cut_out::CutOut::new(Arc::clone(&surveys))),
        Served::by(cover::Cover::new(surveys)),
        Served::by(pick::Pick),
    ]
}

/// Досчитывает одну плёнку. Предпоследнее — нужна ли она ещё, последнее слышит готовую долю.
pub(in crate::session) type Cutter =
    Box<dyn Fn(&CutoutNeed, Manner, &dyn Fn() -> bool, &dyn Fn(f32)) -> Result<(), EngineError>>;
/// Готовит одну накидку. Второе слышит готовую долю и отвечает, нужна ли она ещё.
pub(in crate::session) type Coverer =
    Box<dyn Fn(&Veil, &mut dyn FnMut(f32) -> bool) -> Result<(), EngineError>>;

/// Собирает исполнителя для одной работы: видеокарту и полки берут один раз на работу.
pub(in crate::session) type Hire<Worker> =
    Arc<dyn Fn(&Underway<'_>) -> Result<Worker, Refusal> + Send + Sync>;

/// Кто вырезает и накрывает.
#[derive(Clone)]
pub struct MaskTools {
    cut_out: Hire<Cutter>,
    cover_up: Hire<Coverer>,
}

/// Как идёт каждая маска и накидка. Копия — та же самая память.
#[derive(Clone)]
pub struct MaskMemory {
    pub cutouts: KnownFilms,
    pub covers: KnownFilms,
}

impl MaskMemory {
    /// Речь теперь об этом проекте.
    pub(super) fn opens(&self, project: ProjectTurn) {
        self.cutouts.opens(project);
        self.covers.opens(project);
    }

    /// Другое число — на диске прибавилось готового, и кадр, который его ждал, теперь другой.
    pub fn grown(&self) -> [u64; 2] {
        [self.cutouts.grown(), self.covers.grown()]
    }

    /// Экспорт дописал плёнки сам. Какие, видно на полке: картинку собирают заново по ней.
    pub(in crate::session) fn has_more(&self) {
        self.cutouts.has_grown();
        self.covers.has_grown();
    }

    /// Делают ли сейчас что-нибудь для этой ветки, или вот-вот возьмутся.
    pub fn is_any_coming(&self, project: ProjectTurn, variant: VariantId) -> bool {
        self.cutouts.is_any_coming(project, variant) || self.covers.is_any_coming(project, variant)
    }
}

impl Default for MaskTools {
    /// Настоящие исполнители: на видеокарте и общей очереди нейросетей.
    fn default() -> Self {
        Self::made_by(Arc::new(cutter_on_card), Arc::new(coverer_on_card))
    }
}

impl MaskTools {
    pub(in crate::session) const fn made_by(
        cut_out: Hire<Cutter>,
        cover_up: Hire<Coverer>,
    ) -> Self {
        Self { cut_out, cover_up }
    }

    /// То же, но вырезает вот это: хода и остановки оно не знает.
    #[cfg(test)]
    pub(in crate::session) fn cut_by(
        self,
        cut: impl Fn(&CutoutNeed) -> Result<(), EngineError> + Clone + Send + Sync + 'static,
    ) -> Self {
        Self {
            cut_out: Arc::new(move |_| {
                let cut = cut.clone();
                Ok(Box::new(move |need, _, _, _| cut(need)))
            }),
            ..self
        }
    }
}

impl MaskMemory {
    /// `gates` — полки кеша: по ним узнают, что готовое стёрли.
    pub(super) fn beside(gates: &CacheGates) -> Self {
        let shelf = |kind| Shelf::of(gates, kind);
        Self {
            // Готовые кадры маски видны, пока считают остальные, а накидка — только целиком.
            cutouts: KnownFilms::new(shelf(CacheKind::Cutouts), true),
            covers: KnownFilms::new(shelf(CacheKind::Covers), false),
        }
    }

    pub(super) fn card_is_here(&self) {
        self.cutouts.card_is_here();
        self.covers.card_is_here();
    }

    pub(super) fn tells(&self, window: &Waker) {
        self.cutouts.tells(window.clone());
        self.covers.tells(window.clone());
    }
}

fn cutter_on_card(underway: &Underway<'_>) -> Result<Cutter, Refusal> {
    let kit = underway.kit()?;
    Ok(Box::new(move |need, manner, is_wanted, report| {
        let shelf = &kit.shelves.cutouts;
        let mut need = need.clone();
        let cutout = Arc::make_mut(&mut need.cutout);
        cutout.shelf = shelf.clone();
        cut_out_film((&kit.gpu, &kit.neural), &need, manner, is_wanted, report)
    }))
}

fn coverer_on_card(underway: &Underway<'_>) -> Result<Coverer, Refusal> {
    let kit = underway.kit()?;
    let limit = underway.settings().objects.shelf_limit;
    Ok(Box::new(move |veil, watch| {
        let veil = Veil {
            shelf: kit.shelves.veils.clone(),
            ..veil.clone()
        };
        cover_up_film(&kit.gpu, &veil, limit, watch)
    }))
}

/// Файл, по которому делают плёнку. `None` — его нет на месте.
fn film_of(document: &Project, source: MediaId) -> Option<&Path> {
    document.media_source(source)?.asset_path().map(Path::new)
}

/// Заменили ли ролик посреди дела. За ним уже смотрят, и служба возьмётся снова сама, как только его перестанут менять. Смотреть некому — это обычная неудача.
fn is_replaced<T>(
    films: &KnownFilms,
    outcome: &Result<T, EngineError>,
    underway: &Underway<'_>,
) -> bool {
    let Err(EngineError::SourceChanged(film)) = outcome else {
        return false;
    };
    let every = underway.settings().objects.files_checked_every;
    films.replaced().note(film, every)
}
