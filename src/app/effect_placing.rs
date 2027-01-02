//! Эффект из библиотеки встаёт на клипы: на один или сразу на все выделенные, одной правкой.
//!
//! Кому он достанется, решает документ (`effect_receivers`). Щелчок, бросок и показ под мышью спрашивают здесь одно и то же,
//! поэтому показанное совпадает с тем, что случится.
use super::{EditorApp, creative_actions::EffectDestination};
use crate::{
    editor::EditorCommand,
    model::{
        creative::{EffectKind, EffectPlacement},
        effects::EffectTarget,
        ids::{ClipId, EffectId},
        lut::{LutSettings, fitting_input},
        project::{EffectReceivers, Project},
        source_color::SourceColor,
    },
    ui::notices,
};
use color::Lut;
use std::{collections::HashMap, sync::Arc};

/// Что кладут.
#[derive(Debug, Clone)]
pub(super) enum Placing {
    Effect(EffectKind),
    /// Таблице цвета вход подбирают под каждый клип: снимать их могли по-разному.
    Table(Arc<Lut>),
}

impl Placing {
    pub(super) fn target(&self) -> EffectTarget {
        match self {
            // Незнакомый эффект только хранится, и место ему у картинки.
            Self::Effect(kind) => kind.target().unwrap_or(EffectTarget::Picture),
            Self::Table(_) => EffectTarget::Picture,
        }
    }

    /// Эффект для клипа, снятого с цветом `source`.
    pub(super) fn kind_on(&self, source: SourceColor) -> EffectKind {
        match self {
            Self::Effect(kind) => kind.clone(),
            Self::Table(table) => {
                let input = fitting_input(table, source);
                EffectKind::Lut(LutSettings::new(Arc::clone(table), input))
            }
        }
    }
}

/// Чем снят каждый из клипов `clips`. Клипа без своего файла в ответе нет.
fn colors_of(document: &Project, clips: &[ClipId]) -> HashMap<ClipId, SourceColor> {
    let all = document.tracks().iter().flat_map(|track| track.clips());
    let wanted: std::collections::HashSet<_> = clips.iter().collect();
    all.filter(|clip| wanted.contains(&clip.id()))
        .filter_map(|clip| {
            let source = document.media_source(clip.media_source()?)?;
            Some((clip.id(), source.color()))
        })
        .collect()
}

impl EditorApp {
    /// Клипы, которые получат эффект, если выделены `selected`, и те, что останутся без него.
    pub(super) fn planned_receivers(
        &self,
        selected: &[ClipId],
        target: EffectTarget,
    ) -> EffectReceivers {
        let document = self.controller.document();
        let lost = self.save.unresolved_sources();
        let receivers = document.effect_receivers(selected, target, lost);
        if receivers.is_several() {
            return receivers;
        }
        // Один клип берёт эффект как всегда: замку откажет само ядро своими словами.
        EffectReceivers {
            clips: document
                .effect_receiver(selected, target)
                .into_iter()
                .collect(),
            skipped: Vec::new(),
        }
    }

    /// Одна команда на всех получателей, поэтому и отмена одна. `None` — получать некому.
    pub(super) fn addition(&self, clips: &[ClipId], placing: &Placing) -> Option<EditorCommand> {
        let colors = match placing {
            Placing::Effect(_) => HashMap::new(),
            Placing::Table(_) => colors_of(self.controller.document(), clips),
        };
        let mut commands = clips.iter().map(|clip| {
            let color = colors.get(clip).copied().unwrap_or(SourceColor::AsRecorded);
            EditorCommand::AddClipEffect {
                clip: *clip,
                kind: placing.kind_on(color),
                placement: EffectPlacement::Last,
            }
        });
        let first = commands.next()?;
        let mut rest = commands.peekable();
        Some(match rest.peek() {
            None => first,
            Some(_) => EditorCommand::Group(std::iter::once(first).chain(rest).collect()),
        })
    }

    /// Кладёт эффект на выделенные. Первым в `selected` стоит клип, на который смотрят или бросили: его ручки открываются в
    /// инспекторе. Отдаёт поставленный на него эффект; `None` — он его не получил, и почему, уже сказано.
    pub(super) fn add_effect(
        &mut self,
        selected: &[ClipId],
        placing: &Placing,
    ) -> Option<EffectId> {
        let target = placing.target();
        let receivers = self.planned_receivers(selected, target);
        let document = self.controller.document();
        let aimed = selected.first().and_then(|aimed| {
            let mut clips = receivers.clips.iter().copied();
            clips.find(|clip| document.is_same_clip(*aimed, *clip))
        });
        // Клип под рукой эффект не получил — открываются ручки у первого получившего.
        let Some(shown) = aimed.or_else(|| receivers.clips.first().copied()) else {
            let is_nothing_chosen = selected.is_empty();
            let text = notices::no_receiver_text(is_nothing_chosen, target, &receivers.skipped);
            self.state.notify(text);
            return None;
        };
        let command = self.addition(&receivers.clips, placing)?;
        let added = self.open_added(command, shown)?;
        // Пока служба читала таблицу, могли выбрать другое: тогда инспектор не трогают.
        if !self.answers_late() {
            self.state.narrow_to_effect(shown, added);
        }
        let got = receivers.clips.len();
        if let Some(text) = notices::skipped_effect_text(got, &receivers.skipped, target) {
            self.state.notify(text);
        }
        aimed.map(|_| added)
    }

    /// Кому бросок на `aimed` достанется: среди выделенных — всем выделенным, мимо выделения — только ему.
    pub(super) fn drop_destination(&self, aimed: ClipId) -> EffectDestination {
        let selection = self.state.selection();
        let mut clips = vec![aimed];
        if selection.contains(aimed) {
            let others = selection.clips().iter().copied();
            clips.extend(others.filter(|clip| *clip != aimed));
        }
        EffectDestination::Clips(clips)
    }
}

#[cfg(test)]
#[path = "effect_placing_tests.rs"]
mod tests;
