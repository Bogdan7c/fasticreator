//! Эффект положен сразу на несколько клипов, а ручки открыты у одного из них: разговор об эффектах сужен до него.
//! Выделение при этом остаётся прежним, а копии эффекта на остальных клипах ничем с ним не связаны.
use super::{InspectorSelection, SelectionItem};
use crate::model::ids::{ClipId, EffectId};

impl<'project> InspectorSelection<'project> {
    pub(crate) const fn with_narrowed(mut self, narrowed: Option<(ClipId, EffectId)>) -> Self {
        self.narrowed = narrowed;
        self
    }

    /// Только тот клип, чьи эффекты открыты отдельно от остальных выделенных. `None` — показывают всех: сужать нечего, или
    /// эффекта на клипе уже нет.
    pub(crate) fn narrowed(&self) -> Option<Self> {
        let (clip, effect) = self.narrowed?;
        if self.items.len() < 2 {
            return None;
        }
        let own = self
            .items
            .iter()
            .find(|item| item.id == clip && item.clip.effects().instance(effect).is_some())?;
        Some(self.only(vec![*own]))
    }

    /// То же выделение, но из одних `items`.
    pub(super) fn only(&self, items: Vec<SelectionItem<'project>>) -> Self {
        let mut part = Self::from_items(self.document, items, self.moment);
        part.pivot_subject = self.pivot_subject;
        part.curves = self.curves;
        part.sound = self.sound.clone();
        part.recording = self.recording;
        part.narrowed = self.narrowed;
        part.with_document_before_drag(self.before_drag)
            .with_policies(self.gap, self.links)
    }
}
