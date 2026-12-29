//! Что кладут на полки и как это берут из монтажа. Берут всегда из подтверждённого снимка: незаконченный жест на полку не попадёт.
//! Окно и чужая программа называют одно и то же место монтажа и получают одно и то же.
use super::order::NotDone;
use crate::model::{
    creative::EffectKind,
    ids::{ClipId, CompoundId},
    keyframe::Easing,
    knowledge::Knowledge,
    motion::MotionKind,
    project::{Clip, Project, SequenceId},
    text::{TextStyle, TextTemplate},
    time::Time,
};
use effect_catalog::{EffectFiles, KnobValues};
use property::Id;
use protocol::{ObjectId, ShelfName};

/// Вещь, которую кладут на полку. Имя у неё отдельно.
#[derive(Debug, Clone)]
pub enum Content {
    Preset(KnobValues),
    Curve(Easing),
    Style {
        style: TextStyle,
        motions: Vec<MotionKind>,
    },
    Effect(EffectFiles),
    /// Графика со всем, что ей нужно: см. [`Project::parcel_of`].
    Template(Project),
}

impl Content {
    pub const fn shelf(&self) -> ShelfName {
        match self {
            Self::Preset(_) => ShelfName::EffectPresets,
            Self::Curve(_) => ShelfName::Curves,
            Self::Style { .. } => ShelfName::TitleStyles,
            Self::Effect(_) => ShelfName::Effects,
            Self::Template(_) => ShelfName::Templates,
        }
    }
}

/// Взятое из монтажа.
#[derive(Debug, Clone)]
pub struct Taken {
    pub content: Content,
    /// Чьи это настройки или чей код. `None` — вещь не об эффекте.
    pub effect: Option<Id>,
    /// Графика, из которой сделан шаблон, и её имя.
    pub graphic: Option<(CompoundId, String)>,
}

/// Подтверждённый документ и ответы служб, по которым его меряют.
#[derive(Clone, Copy)]
pub struct Source<'a> {
    pub document: &'a Project,
    pub knowledge: &'a Knowledge,
}

impl Source<'_> {
    /// Берёт для полки `shelf` то, что показывает `from`. `at` — время в монтаже, где это лежит: у анимированного по нему и берут
    /// значения; без него — начало клипа.
    pub fn take(
        self,
        shelf: ShelfName,
        from: &ObjectId,
        at: Option<Time>,
    ) -> Result<Taken, NotDone> {
        let taken = match (shelf, from) {
            (ShelfName::TitleStyles, ObjectId::Clip(id)) => self.style(ClipId::from_value(*id), at),
            (ShelfName::Templates, ObjectId::Clip(id)) => self.template(ClipId::from_value(*id)),
            (ShelfName::EffectPresets, _) => self.preset(from, at),
            (ShelfName::Effects, _) => self.code(from),
            // Таблицу и шрифт на полку кладут только файлом.
            (ShelfName::Luts | ShelfName::Fonts, _) => return Err(NotDone::Cannot),
            _ => None,
        };
        taken.ok_or(NotDone::NothingToTake)
    }

    fn style(self, id: ClipId, at: Option<Time>) -> Option<Taken> {
        let clip = self.clip(id)?;
        let local = clip.local_time(at.unwrap_or_else(|| clip.start()));
        let title = clip.text_presentation()?;
        // Имя у вещи на полке отдельное.
        let template = TextTemplate::of(String::new(), title, clip.motions().kinds(), local);
        Some(Taken {
            content: Content::Style {
                style: template.style,
                motions: template.motions,
            },
            effect: None,
            graphic: None,
        })
    }

    fn template(self, id: ClipId) -> Option<Taken> {
        let montage = self.montage_with(id)?;
        let compound = montage.clip(id)?.compound()?;
        let name = montage.compound(compound)?.name().to_owned();
        let parcel = montage.parcel_of(id, self.knowledge).ok()?;
        Some(Taken {
            content: Content::Template(parcel),
            effect: None,
            graphic: Some((compound, name)),
        })
    }

    fn preset(self, from: &ObjectId, at: Option<Time>) -> Option<Taken> {
        let mut settings = None;
        // У эффекта на клипе ручки бывают с ключами: берут то, что видно в этот миг.
        if let ObjectId::Effect(id) = from {
            let mut clips = self.document.clips_everywhere();
            settings = clips.find_map(|clip| {
                let mut placed = clip.effects().instances().iter();
                let placed = placed.find(|own| own.id().value() == *id)?;
                placed.settings_at(clip.local_time(at.unwrap_or_else(|| clip.start())))
            });
        }
        let settings = match settings {
            Some(settings) => settings,
            None => self.effect(from)?.settings()?.clone(),
        };
        let effect = settings.effect();
        let shown = effect.knobs().iter();
        let shown = shown.filter_map(|knob| Some((knob.id(), settings.value(knob.id())?.clone())));
        let values: KnobValues = shown.collect();
        (!values.is_empty()).then(|| Taken {
            content: Content::Preset(values),
            effect: Some(effect.id()),
            graphic: None,
        })
    }

    fn code(self, from: &ObjectId) -> Option<Taken> {
        let kind = self.effect(from)?;
        Some(Taken {
            content: Content::Effect(code_of(&kind)?.clone()),
            effect: kind.catalog_id(),
            graphic: None,
        })
    }

    /// Эффект, который стоит на клипе, дорожке или файле, на склейке или на краю клипа.
    fn effect(self, from: &ObjectId) -> Option<EffectKind> {
        let document = self.document;
        match from {
            ObjectId::Effect(id) => {
                let clips = document.clips_everywhere().map(Clip::effects);
                let tracks = document.tracks().iter().map(|track| track.effects());
                let files = document.media_sources().iter();
                let mut stacks = clips
                    .chain(tracks)
                    .chain(files.map(|own| own.corrections()));
                stacks.find_map(|stack| {
                    let mut placed = stack.instances().iter();
                    let placed = placed.find(|own| own.id().value() == *id)?;
                    Some(placed.kind().clone())
                })
            }
            ObjectId::Transition(id) => {
                let montages = self.montages();
                let mut found = montages.filter_map(|montage| {
                    let mut transitions = montage.transitions().iter();
                    let own = transitions.find(|own| own.id().value() == *id)?;
                    Some(own.kind().clone())
                });
                found.next()
            }
            ObjectId::Motion(id) => document.clips_everywhere().find_map(|clip| {
                let mut motions = clip.motions().as_slice().iter();
                let motion = motions.find(|own| own.id().value() == *id)?;
                match motion.kind() {
                    MotionKind::Join { effect, .. } => Some(effect.clone()),
                    _ => None,
                }
            }),
            _ => None,
        }
    }

    fn clip(self, id: ClipId) -> Option<Clip> {
        let mut clips = self.document.clips_everywhere();
        clips.find(|clip| clip.id() == id).cloned()
    }

    /// Каждый монтаж проекта открытым: клип и склейка видны только в своём.
    fn montages(self) -> impl Iterator<Item = Project> {
        let document = self.document.clone();
        let graphics: Vec<_> = document.compounds().iter().map(|own| own.id()).collect();
        let inner = graphics.into_iter().map(SequenceId::Compound);
        std::iter::once(SequenceId::Root)
            .chain(inner)
            .filter_map(move |place| document.opened_at(place).ok())
    }

    /// Монтаж, в котором лежит этот клип.
    fn montage_with(self, id: ClipId) -> Option<Project> {
        if self.document.clip(id).is_some() {
            return Some(self.document.clone());
        }
        let mut montages = self.montages();
        montages.find(|montage| montage.clip(id).is_some())
    }
}

/// Код эффекта. У таблицы цвета и у эффекта, которого программа не знает и копии которого нет, его нет.
pub fn code_of(kind: &EffectKind) -> Option<&EffectFiles> {
    match kind {
        EffectKind::Catalog(settings) => Some(settings.effect().files()),
        EffectKind::Unknown(effect) => effect.copy.as_deref(),
        EffectKind::Lut(_) => None,
    }
}
