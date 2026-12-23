//! Какие ещё виды кадра нужны окну: их рисует проигрыватель вместе с самим кадром.
use super::EditorApp;
use crate::{
    engine::FrameLook,
    model::{
        creative::EffectInstance,
        effects::EffectTarget,
        ids::{ClipId, EffectId},
        mask::{MaskOwner, MaskShape},
        project::Clip,
        time::Time,
    },
    state::effect_choice::ChosenEffect,
    workspace::scopes::Measured,
};
use media_engine::playback::{ViewPace, ViewTag};

/// Зачем нужен вид.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LookPurpose {
    /// Картинка, которую изображают приборы, если это не сам кадр.
    Measured,
    /// Место, которое считают приборы.
    Reach,
    /// След «до правки».
    Before,
    /// Цвет, каким его видит инструмент, за который взялась рука на кадре.
    ToolInput,
    /// Место маски по цвету, которую сейчас правят.
    MaskPlace,
}

impl LookPurpose {
    pub(crate) const fn tag(self) -> ViewTag {
        ViewTag(self as u8)
    }

    const fn pace(self) -> ViewPace {
        match self {
            Self::Measured | Self::Reach | Self::ToolInput | Self::MaskPlace => {
                ViewPace::EveryFrame
            }
            Self::Before => ViewPace::WhenStill,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct WantedLook {
    pub(super) purpose: LookPurpose,
    pub(super) look: FrameLook,
}

impl WantedLook {
    pub(super) const fn pace(&self) -> ViewPace {
        self.purpose.pace()
    }
}

impl EditorApp {
    /// Виды зависят от выделения и открытой правки, но не от курсора: иначе проигрывание
    /// собирало бы монтаж заново на каждой склейке.
    pub(super) fn wanted_looks(&self) -> Vec<WantedLook> {
        let input = self.state.color_eye().input();
        let input = input.map(|input| WantedLook {
            purpose: LookPurpose::ToolInput,
            look: FrameLook::ToolInput(input.clone()),
        });
        let place = self.color_mask_in_work();
        let place = place.map(|(clip, effect)| WantedLook {
            purpose: LookPurpose::MaskPlace,
            look: FrameLook::Reach(vec![(clip, Some(effect))]),
        });
        let mut looks = self.scope_looks();
        looks.extend(input.into_iter().chain(place));
        looks
    }

    /// Клип и эффект, для которого сейчас выбирают цвета, если их место просят показать.
    pub(super) fn color_mask_in_work(&self) -> Option<(ClipId, EffectId)> {
        let tool = &self.state.mask_tool;
        let edited = tool.edited().filter(|_| tool.shows_place())?;
        let clips = self.state.selection().clips();
        let clip = self.controller.document().sole_subject(clips)?;
        let mut masks = clip.all_masks();
        let (owner, mask) = masks.find(|(_, mask)| mask.id() == edited)?;
        match owner {
            MaskOwner::Effect(effect) if mask.shape() == MaskShape::Color => {
                Some((clip.id(), effect))
            }
            MaskOwner::Effect(_) | MaskOwner::Clip => None,
        }
    }

    fn scope_looks(&self) -> Vec<WantedLook> {
        let scopes = self.workspace.settings().scopes;
        if !scopes.open {
            return Vec::new();
        }
        let opened = self.opened_effects();
        let placed = || -> Vec<(ClipId, EffectId)> {
            let opened = opened.iter();
            opened
                .filter_map(|(clip, effect)| Some((*clip, (*effect)?)))
                .collect()
        };
        let clips = || opened.iter().map(|(clip, _)| *clip).collect();
        let measured = match scopes.measured {
            Measured::Result => None,
            Measured::BeforeCorrection => Some(FrameLook::WithoutEffects(placed())),
            Measured::Source => Some(FrameLook::Bare(clips())),
        };
        let before = scopes.trace_before && measured.is_none();
        let reach = scopes.only_reach && !opened.is_empty();
        [
            measured.map(|look| (LookPurpose::Measured, look)),
            reach.then(|| (LookPurpose::Reach, FrameLook::Reach(opened.clone()))),
            before.then(|| (LookPurpose::Before, FrameLook::WithoutEffects(placed()))),
        ]
        .into_iter()
        .flatten()
        .filter(|(_, look)| look.is_different())
        .map(|(purpose, look)| WantedLook { purpose, look })
        .collect()
    }

    /// Виден ли в момент `at` хоть один из выбранных клипов.
    pub(super) fn is_selection_seen_at(&self, at: Time) -> bool {
        let document = self.controller.document();
        let selected = self.state.selection().clips().iter();
        let mut clips = selected.filter_map(|id| document.clip(*id));
        clips.any(|clip| clip.start() <= at && at < clip.end())
    }

    /// Выбранные клипы с картинкой и открытая у них правка. У остальных клипов это копии той же
    /// общей правки, что открыта у первого.
    fn opened_effects(&self) -> Vec<(ClipId, Option<EffectId>)> {
        let document = self.controller.document();
        let ids = self.state.selection().clips().iter();
        let clips: Vec<&Clip> = ids
            .filter_map(|id| document.clip(*id))
            .filter(|clip| clip.accepts_effects_on(EffectTarget::Picture))
            .collect();
        let Some(first) = clips.first() else {
            return Vec::new();
        };
        let opened = match self.state.effect_choice.of(first) {
            Some(ChosenEffect::Placed(effect)) => first.effects().instance(effect),
            Some(ChosenEffect::Offered) | None => None,
        };
        let copy_on = |clip: &Clip| {
            let opened = opened?;
            if clip.id() == first.id() {
                return Some(opened.id());
            }
            let copy = clip.effects().sharing(opened.shared()?.id);
            copy.map(EffectInstance::id)
        };
        clips
            .iter()
            .map(|clip| (clip.id(), copy_on(clip)))
            .collect()
    }
}
