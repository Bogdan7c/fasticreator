//! Миры: где тела в каждом из мест, откуда смотрят документ, и что из этого вправе взять клип.
use super::{
    Knowledge,
    asking::{Question, Reading, Told},
};
use crate::model::{
    ear::HeardSounds,
    ids::ClipId,
    physics::Bodies,
    project::{Place, Project},
    steadiness::SteadyPictures,
    time::Time,
};
use std::{fmt, sync::Arc};

/// Посчитанный мир вместе с тем, из чего он сделан.
pub(super) struct KnownWorld {
    /// Чтение, для которого его считали. Место этого чтения и есть место мира.
    pub(super) made_of: Project,
    /// Предметы отпускают там, куда их привели звук и выправленный кадр.
    pub(super) steady: SteadyPictures,
    pub(super) heard: HeardSounds,
    /// `None` — в этом монтаже никто не падает.
    pub(super) bodies: Option<Arc<dyn Bodies>>,
}

impl KnownWorld {
    /// Об этом ли документе и о тех ли остальных ответах. Снимки делят неизменённое, поэтому почти всегда сверяют
    /// указатели.
    fn answers_about(&self, document: &Project, now: &Knowledge) -> bool {
        self.steady == *now.steady_pictures()
            && self.heard == *now.heard()
            && self.made_of.place() == document.place()
            && self.made_of == *document
    }
}

/// Миры всех мест, за которыми следят: по одному на место. Клиент, который смотрит внутрь графики, и клиент, который
/// правит главный монтаж, спрашивают о разных телах и друг другу не мешают.
#[derive(Clone)]
pub(super) enum Worlds {
    Known(Vec<Arc<KnownWorld>>),
    /// Падения не ждут: все стоят там, откуда их отпустили.
    Released,
}

impl Default for Worlds {
    fn default() -> Self {
        Self::Known(Vec::new())
    }
}

impl Worlds {
    /// Мир встаёт вместо прежнего мира того же места. Вместе с ним уходят миры мест, которых в документе больше нет.
    pub(super) fn with(&self, world: KnownWorld) -> Self {
        let place = world.made_of.place();
        let others = self.known().iter().filter(|known| {
            let own = known.made_of.place();
            own != place && world.made_of.check_place(own).is_ok()
        });
        let others: Vec<_> = others.cloned().collect();
        Self::Known(others.into_iter().chain([Arc::new(world)]).collect())
    }

    pub(super) fn only_of(&self, places: &[Place]) -> Self {
        let watched = self.known().iter();
        let watched = watched.filter(|known| places.contains(&known.made_of.place()));
        Self::Known(watched.cloned().collect())
    }

    /// Окончательный мир этого самого документа.
    pub(super) fn exactly_of(&self, document: &Project, now: &Knowledge) -> Self {
        if matches!(self, Self::Released) {
            return Self::Released;
        }
        let own = self.known().iter();
        let own = own.filter(|world| world.answers_about(document, now));
        Self::Known(own.cloned().collect())
    }

    /// Мир для чтения из места `place`. Пока его не посчитали, показу годится прошлый мир того же монтажа: в другом
    /// виде или формате падают те же вещи.
    pub(super) fn of(&self, place: Place) -> Option<&Arc<KnownWorld>> {
        let known = self.known();
        let own = known.iter().find(|world| world.made_of.place() == place);
        own.or_else(|| {
            let mut latest = known.iter().rev();
            latest.find(|world| world.made_of.place().sequence == place.sequence)
        })
    }

    pub(super) fn known(&self) -> &[Arc<KnownWorld>] {
        match self {
            Self::Known(worlds) => worlds,
            Self::Released => &[],
        }
    }
}

/// Тела, какими их вправе видеть клип.
#[derive(Clone, Default)]
pub struct SeenBodies {
    pub(super) world: SeenWorld,
    pub(super) reading: Reading,
}

#[derive(Clone, Default)]
pub(super) enum SeenWorld {
    #[default]
    NotReady,
    Released,
    Known(Arc<KnownWorld>),
}

impl SeenBodies {
    /// Тела целиком — для рисования, оно читает их в видеопамяти само.
    pub fn stage(&self) -> Option<&Arc<dyn Bodies>> {
        match &self.world {
            SeenWorld::Known(world) => world.bodies.as_ref(),
            SeenWorld::NotReady | SeenWorld::Released => None,
        }
    }

    /// Ответ о клипе `clip` в момент `at`. `None` — он ни с кем не падает или ответа ещё нет.
    pub(in crate::model) fn ask<T>(
        &self,
        (clip, at): (ClipId, Time),
        question: impl FnOnce(&dyn Bodies) -> Told<T>,
    ) -> Option<T> {
        let told = match &self.world {
            SeenWorld::Known(world) => world.bodies.as_deref().map_or(Told::Exact(None), question),
            SeenWorld::Released => Told::Exact(None),
            SeenWorld::NotReady => Told::NotReady,
        };
        let seen = self.reading.admit(told, || Question::Fall { clip, at });
        seen.take()
    }
}

/// Клип не становится другим от того, посчитали его падение или ещё нет.
impl PartialEq for SeenBodies {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Тела приходят и уходят, а описание клипа входит в имя закреплённой физики. Слово менять нельзя: с другим готовые
/// расчёты рядом с проектами перестали бы находиться.
impl fmt::Debug for SeenBodies {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("BodyBoard")
    }
}
