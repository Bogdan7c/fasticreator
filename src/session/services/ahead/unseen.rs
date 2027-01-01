//! Монтаж, которого окно не показало.
//!
//! Чего не хватает, планы решают по монтажу, который им показывает окно, и помехи называет тоже оно. Свёрнутое кадров не рисует и молчит, а проект тем временем правят чужие программы и
//! доделывают службы. Тогда монтаж собирает сама служба, обычной работой, а о помехах спрашивает тех, кто мешает. Заговорит окно — покажет монтаж само, и дальше верят ему.
use super::{
    KnownAhead,
    turns::{Answers, Obstacles},
};
use crate::{
    engine::{
        ahead::{
            OnScreen,
            frames::{SeenVersion, Shown},
        },
        ports::montage_for_plans,
    },
    model::{
        knowledge::Knowledge,
        project::{Place, Project},
    },
    session::{
        services::objects::ObjectMemory,
        works::{
            attention::Attention,
            craft::Made,
            standing::Situation,
            underway::{Underway, left},
        },
    },
};
use kernel::{Frozen, reasons};
use media_engine::timeline::Timeline;
use protocol::{Refusal, RefusalCode};
use serde_json::Map;
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Как часто смотреть, дочитаны ли файлы. Не настройка: о конце чтения не звонит никто, а ждёт его только работа впрок.
const LOOKS_AT_READING_EVERY: Duration = Duration::from_millis(500);

/// Кто собирает такой монтаж: каким его показало бы окно. Место в документе уже выбрано.
pub type Assembling =
    Arc<dyn Fn(&Frozen, Place, &Underway<'_>) -> Result<Timeline, Refusal> + Send + Sync>;

/// Настоящий: на видеокарте показа и по его полкам.
pub fn by_the_workshop() -> Assembling {
    Arc::new(|frozen, place, underway| {
        let kit = underway.kit()?;
        montage_for_plans(frozen, place, &kit, underway.stop_flag().as_atomic())
    })
}

/// Какой монтаж: и какие правки в нём, и с какими ответами служб его собрали.
#[derive(Clone, PartialEq)]
struct MontageOf {
    version: SeenVersion,
    answers: Answers,
}

/// Монтаж, который надо показать планам вместо окна.
pub struct Look {
    frozen: Frozen,
    about: MontageOf,
    /// Каким кадр был в окне: размера свёрнутое не меняет.
    shown: Shown,
}

/// Чего служба ждёт от окна и с каких пор.
#[derive(Default)]
pub(super) struct Unseen(Mutex<Noticed>);

#[derive(Default)]
struct Noticed {
    about: Option<(MontageOf, Instant)>,
    /// Которая это новость. По числу узнают поручение.
    number: u64,
}

impl Unseen {
    /// Что показать планам вместо окна, и под каким ключом. `None` — оно показало само, или его ещё ждут, или окна и не было. Помехи, о которых оно молчит, к возвращению отсюда — нынешние.
    pub fn look(&self, now: &Situation<'_>, open: &Frozen) -> Option<(String, Look)> {
        let (known, attention) = (&now.memory.ahead, &now.memory.attention);
        // Окна не было вовсе: сами ни за что не берутся.
        known.preparing.obstacles().shows?;
        let look = Look::at(known, open);
        let (number, noticed_at) = self.notices(look.as_ref().map(|look| &look.about));
        // Молчит окно и тогда, когда рисовать ему нечего: увидев новость, оно заговорит, и на это ему дают столько же, сколько верят сказанному.
        let grace = noticed_at.map(|at| attention.trust().saturating_sub(at.elapsed()));
        let left = grace.filter(|left| !left.is_zero());
        if let Some(left) = left.max(attention.heard_for()) {
            if look.is_some() || known.preparing.obstacles().are_passing() {
                attention.looks_again_in(left);
            }
            return None;
        }
        revise(known, attention, &now.memory.objects, open);
        look.map(|look| (format!("look:{number}"), look))
    }

    /// Которая это новость и когда её заметили. `None` — всё показано.
    fn notices(&self, about: Option<&MontageOf>) -> (u64, Option<Instant>) {
        let mut noticed = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_known = noticed.about.as_ref().map(|(known, _)| known) == about;
        if !is_known {
            noticed.number += 1;
            noticed.about = about.map(|about| (about.clone(), Instant::now()));
        }
        (noticed.number, noticed.about.as_ref().map(|(_, at)| *at))
    }
}

/// Называет помехи вместо замолчавшего окна. Правка под рукой и проба кончились вместе с кадрами, а чем заняты остальные, знают они сами. Открытые настройки так и остаются открытыми, а
/// проверка по исходникам — заказанной.
fn revise(known: &KnownAhead, attention: &Attention, objects: &ObjectMemory, open: &Frozen) {
    let (document, knowledge) = (&open.document, &open.knowledge);
    let is_steadying = objects.steady().coming(document, knowledge).is_some();
    let told = known.preparing.obstacles();
    // Спросить некого — верят тому, что окно сказало последним.
    let reads_files = attention.is_reading().unwrap_or(told.reads_files);
    // Окно могло заговорить в этот самый миг: тогда последнее слово за ним.
    let is_silent = || attention.heard_for().is_none();
    known.preparing.revises(is_silent, |told| Obstacles {
        shows_a_try: false,
        reads_files,
        is_steadying,
        ..told
    });
    if reads_files {
        attention.looks_again_in(LOOKS_AT_READING_EVERY);
    }
}

impl Look {
    /// `None` — этот монтаж планам уже показали, или его в окне и не было.
    fn at(known: &KnownAhead, open: &Frozen) -> Option<Self> {
        let told = known.preparing.obstacles();
        // Окна нет, или оно ещё не показало этого проекта: решать за него рано.
        let _ = told.shows.filter(|project| *project == open.project)?;
        let (last, shown) = known.frames.last_shown()?;
        let place = if last.variant == open.variant {
            last.place
        } else {
            Place::MAIN
        };
        let about = MontageOf {
            version: SeenVersion {
                variant: open.variant,
                revision: open.revision,
                place,
            },
            answers: Answers::of(&open.knowledge),
        };
        let own = Self {
            frozen: open.clone(),
            about,
            shown,
        };
        own.is_unseen(known).then_some(own)
    }

    /// Не показали ли планам этого же или чего новее.
    fn is_unseen(&self, known: &KnownAhead) -> bool {
        let MontageOf { version, answers } = &self.about;
        let Some((last, _)) = known.frames.last_shown() else {
            return false;
        };
        if last.variant != version.variant || last.revision < version.revision {
            return true;
        }
        last.revision == version.revision && !known.preparing.is_shown_with(answers)
    }

    /// Собирает монтаж и показывает его планам.
    pub(super) fn shows(
        &self,
        assembling: &Assembling,
        underway: &Underway<'_>,
    ) -> Result<Made, Refusal> {
        let settings = underway.settings();
        // Чужая программа правит и десять раз в секунду: собирать каждую её версию незачем.
        if !underway.wait_until_free(settings.calm) {
            return Err(left());
        }
        let Frozen {
            document,
            knowledge,
            ..
        } = &self.frozen;
        let (place, seen) = seen_at(document, knowledge, self.about.version.place)?;
        let montage = Arc::new(assembling(&self.frozen, place, underway)?);
        let known = &underway.tools().ahead.known;
        let shelves = underway.tools().workshop.shelves()?;
        let shelves = shelves.improving(settings.looks);
        known.hears_of(underway.project(), |known| {
            let Some(style) = known.writes_with(&settings.ahead) else {
                return;
            };
            // Пока собирали, окно могло вернуться и показать монтаж само.
            if !self.is_unseen(known) {
                return;
            }
            known.proxies.seek(Some(&montage), &settings.proxies);
            let footage = Some((&montage, &seen));
            known.footage.seek(footage, &shelves, style.format);
            let version = SeenVersion {
                place,
                ..self.about.version
            };
            let on_screen = OnScreen {
                montage: &montage,
                document: &seen,
                version,
                shown: self.shown,
            };
            known.frames.seek(Some(on_screen), &settings.ahead, style);
            known.preparing.has_shown(self.about.answers.clone());
        });
        Ok(Made::told(Map::new()))
    }
}

/// Монтаж, каким его видно из этого места. Места не стало вместе с графикой или видом — смотрят на главный, как и окно.
fn seen_at(
    document: &Project,
    knowledge: &Knowledge,
    place: Place,
) -> Result<(Place, Project), Refusal> {
    let from = |place| {
        let seen = document.seen_from(place, knowledge).ok()?;
        Some((place, seen))
    };
    from(place)
        .or_else(|| from(Place::MAIN))
        .ok_or_else(|| Refusal::new(RefusalCode::Failed).because(reasons::ENGINE_FAILED))
}
