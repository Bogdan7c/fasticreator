//! Команды владельца документа для текста, effects/filters и переходов.
//!
//! Этот модуль намеренно отделён от общего монтажа: текстовые presentation-свойства,
//! упорядоченный effect stack и границы переходов имеют собственные инварианты и не должны
//! разрастить `editing.rs`. UI передаёт только typed commands, а здесь проверяются замки,
//! устойчивые IDs и доступный материал.

use crate::model::creative::{EffectKind, EffectPlacement, Transition};
use crate::model::effects::EffectTarget;
use crate::model::ids::{ClipId, EffectId, TransitionId};
use crate::model::media::MediaKind;
use crate::model::time::Time;

use super::{Clip, ClipContent, ClipOpError, EditOutcome, LinkPolicy, Project};
use effect_catalog::{Effect, Role};
use std::sync::Arc;

impl Clip {
    /// Есть ли у клипа то, что меняет эффект: картинка или звук.
    pub fn accepts_effects_on(&self, target: EffectTarget) -> bool {
        match target {
            EffectTarget::Picture => {
                matches!(self.content(), ClipContent::Text { .. })
                    || self.stream() == MediaKind::Video
            }
            EffectTarget::Sound => {
                !matches!(self.content(), ClipContent::Text { .. })
                    && self.stream() == MediaKind::Audio
            }
        }
    }
}

impl Project {
    /// Добавляем effect instance в конец единого ordered stack и выдаём его устойчивый ID.
    pub fn add_clip_effect(
        &mut self,
        clip_id: ClipId,
        kind: EffectKind,
    ) -> Result<EffectId, ClipOpError> {
        self.ensure_effect_target(clip_id, &kind)?;
        let effect = self.ids.effect();
        self.editable_clip_mut(clip_id)?.effects.add(effect, kind);
        Ok(effect)
    }

    /// Включаем/выключаем один instance, не убирая его настройки и позицию из стека.
    pub fn set_clip_effect_enabled(
        &mut self,
        clip_id: ClipId,
        effect: EffectId,
        enabled: bool,
    ) -> Result<EditOutcome, ClipOpError> {
        let changed = self
            .editable_clip_mut(clip_id)?
            .effects
            .set_enabled(effect, enabled)
            .ok_or(ClipOpError::EffectNotFound { effect })?;
        Ok(if changed {
            EditOutcome::Changed
        } else {
            EditOutcome::Unchanged
        })
    }

    /// Заменяем typed parameters одного instance. Unknown kind остаётся отдельным безопасным вариантом.
    pub fn set_clip_effect_kind(
        &mut self,
        clip_id: ClipId,
        effect: EffectId,
        kind: EffectKind,
    ) -> Result<EditOutcome, ClipOpError> {
        self.ensure_effect_target(clip_id, &kind)?;
        let changed = self
            .editable_clip_mut(clip_id)?
            .effects
            .replace_kind(effect, kind)
            .ok_or(ClipOpError::EffectNotFound { effect })?;
        Ok(if changed {
            EditOutcome::Changed
        } else {
            EditOutcome::Unchanged
        })
    }

    /// Меняет код одного эффекта, оставляя его ручки, ключи и маски.
    pub fn change_effect_code(
        &mut self,
        clip_id: ClipId,
        effect: EffectId,
        code: &Arc<Effect>,
    ) -> Result<EditOutcome, ClipOpError> {
        self.ensure_effect_target(clip_id, &EffectKind::from(code))?;
        let stack = &mut self.editable_clip_mut(clip_id)?.effects;
        let changed = stack
            .change_code(effect, code)
            .ok_or(ClipOpError::EffectNotFound { effect })?;
        Ok(EditOutcome::of(changed))
    }

    /// Переводит на код `code` все эффекты с его именем, в составных клипах тоже. Запертые
    /// дорожки не меняются.
    pub fn update_effect_everywhere(&mut self, code: &Arc<Effect>) -> EditOutcome {
        let sequences: Vec<_> = self.sequences().map(|(sequence, _)| sequence).collect();
        let mut changed = false;
        for sequence in sequences {
            // Монтажи только что перечислены, поэтому войти можно в каждый.
            let updated = self.in_sequence(sequence, |project| project.update_effect(code));
            changed |= updated == Ok(true);
        }
        EditOutcome::of(changed)
    }

    /// То же в открытом монтаже.
    fn update_effect(&mut self, code: &Arc<Effect>) -> bool {
        match code.role() {
            Role::Clip => self.update_clip_effect(code),
            Role::Cut => self.update_transition(code),
        }
    }

    fn update_transition(&mut self, code: &Arc<Effect>) -> bool {
        let tracks = self.tracks.iter().filter(|track| !track.locked);
        let open: Vec<_> = tracks
            .flat_map(|track| track.clips().iter().map(|clip| clip.id()))
            .collect();
        let mut changed = false;
        for transition in &mut self.transitions {
            let is_it = transition.kind().catalog_id() == Some(code.id());
            if !is_it || !open.contains(&transition.outgoing()) {
                continue;
            }
            if let Some(updated) = transition.kind().with_code(code)
                && updated != *transition.kind()
            {
                transition.set_kind(updated);
                changed = true;
            }
        }
        changed
    }

    fn update_clip_effect(&mut self, code: &Arc<Effect>) -> bool {
        let mut changed = false;
        let tracks = self.tracks.iter_mut().filter(|track| !track.locked);
        for clip in tracks.flat_map(|track| &mut track.clips) {
            let instances = clip.effects.instances().iter();
            let same = instances.filter(|it| it.kind().catalog_id() == Some(code.id()));
            let ids: Vec<_> = same.map(|instance| instance.id()).collect();
            for id in ids {
                changed |= clip.effects.change_code(id, code) == Some(true);
            }
        }
        changed
    }

    /// Удаляем только названный instance; соседние настройки и IDs не меняются.
    pub fn remove_clip_effect(
        &mut self,
        clip_id: ClipId,
        effect: EffectId,
    ) -> Result<EditOutcome, ClipOpError> {
        self.editable_clip_mut(clip_id)?
            .effects
            .remove(effect)
            .ok_or(ClipOpError::EffectNotFound { effect })?;
        Ok(EditOutcome::Changed)
    }

    /// Переставляем instance относительно другого ID или в конец, не используя хрупкий индекс UI.
    pub fn move_clip_effect(
        &mut self,
        clip_id: ClipId,
        effect: EffectId,
        placement: EffectPlacement,
    ) -> Result<EditOutcome, ClipOpError> {
        let stack = &mut self.editable_clip_mut(clip_id)?.effects;
        if stack.instance(effect).is_none() {
            return Err(ClipOpError::EffectNotFound { effect });
        }
        if let EffectPlacement::Before(other) = placement
            && stack.instance(other).is_none()
        {
            return Err(ClipOpError::EffectPlacementNotFound { effect: other });
        }
        let changed = stack
            .move_to(effect, placement)
            .expect("проверенные effect IDs должны остаться в stack");
        Ok(if changed {
            EditOutcome::Changed
        } else {
            EditOutcome::Unchanged
        })
    }

    /// Добавляем переход только на реальную соседнюю границу двух клипов.
    pub fn add_transition(
        &mut self,
        outgoing: ClipId,
        incoming: ClipId,
        duration: Time,
        kind: EffectKind,
    ) -> Result<TransitionId, ClipOpError> {
        ensure_joins_clips(&kind)?;
        self.validate_transition_boundary(outgoing, incoming, duration, true)?;
        if self.transitions.iter().any(|transition| {
            transition.outgoing() == outgoing && transition.incoming() == incoming
        }) {
            return Err(ClipOpError::TransitionBoundaryInvalid);
        }
        let transition = self.ids.transition();
        self.transitions.push(Transition::new(
            transition, outgoing, incoming, duration, kind,
        ));
        Ok(transition)
    }

    /// Находим направленную boundary для двух выбранных клипов без раскрытия storage дорожек UI.
    pub fn transition_boundary_for(
        &self,
        first: ClipId,
        second: ClipId,
    ) -> Result<(ClipId, ClipId), ClipOpError> {
        if self.clip(first).is_none() || self.clip(second).is_none() {
            return Err(ClipOpError::ClipNotFound);
        }
        self.tracks
            .iter()
            .flat_map(|track| track.clips.windows(2))
            .find_map(|pair| {
                let outgoing = pair[0].id();
                let incoming = pair[1].id();
                ((outgoing == first && incoming == second)
                    || (outgoing == second && incoming == first))
                    .then_some((outgoing, incoming))
            })
            .ok_or(ClipOpError::TransitionBoundaryInvalid)
    }

    /// Меняем длительность перехода после той же проверки доступного материала, что и при add.
    pub fn set_transition_duration(
        &mut self,
        transition_id: TransitionId,
        duration: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        let transition = self
            .transitions
            .iter()
            .find(|item| item.id() == transition_id)
            .cloned()
            .ok_or(ClipOpError::TransitionNotFound {
                transition: transition_id,
            })?;
        self.validate_transition_boundary(
            transition.outgoing(),
            transition.incoming(),
            duration,
            true,
        )?;
        let target = self
            .transitions
            .iter_mut()
            .find(|item| item.id() == transition_id)
            .expect("проверенный transition не может исчезнуть без другой команды");
        if target.duration() == duration {
            return Ok(EditOutcome::Unchanged);
        }
        target.set_duration(duration);
        Ok(EditOutcome::Changed)
    }

    /// Удаляем transition по устойчивому ID.
    pub fn remove_transition(
        &mut self,
        transition_id: TransitionId,
    ) -> Result<EditOutcome, ClipOpError> {
        let position = self
            .transitions
            .iter()
            .position(|transition| transition.id() == transition_id)
            .ok_or(ClipOpError::TransitionNotFound {
                transition: transition_id,
            })?;
        self.transitions.remove(position);
        Ok(EditOutcome::Changed)
    }

    /// Убираем transitions, у которых вместе с удалённым клипом исчезла одна сторона границы.
    pub(super) fn remove_transitions_for_clip(&mut self, clip_id: ClipId) {
        self.transitions.retain(|transition| {
            transition.outgoing() != clip_id && transition.incoming() != clip_id
        });
    }

    /// Удаляем связи, которые перестали быть настоящими границами после монтажа.
    ///
    /// Move, trim, split и смена скорости меняют геометрию клипа вне transition API. Их
    /// владелец вызывает этот метод уже после успешной правки: сохранять устаревшую связь,
    /// ожидая следующего открытия файла, означало бы временно сломать документный инвариант.
    pub(super) fn remove_invalid_transitions(&mut self) {
        // Временно забираем вектор, чтобы проверка могла заимствовать Project только для чтения.
        let transitions = std::mem::take(&mut self.transitions);
        self.transitions = transitions
            .into_iter()
            .filter(|transition| {
                self.validate_transition_for_restore(
                    transition.outgoing(),
                    transition.incoming(),
                    transition.duration(),
                )
                .is_ok()
            })
            .collect();
    }

    /// Находим изменяемый clip и проверяем замок его дорожки до выдачи mutable reference.
    pub(super) fn editable_clip_mut(&mut self, clip_id: ClipId) -> Result<&mut Clip, ClipOpError> {
        let (track_index, clip_index) = self
            .tracks
            .iter()
            .enumerate()
            .find_map(|(track_index, track)| {
                track
                    .clips
                    .iter()
                    .position(|clip| clip.id() == clip_id)
                    .map(|clip_index| (track_index, clip_index))
            })
            .ok_or(ClipOpError::ClipNotFound)?;
        if self.tracks[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        Ok(&mut self.tracks[track_index].clips[clip_index])
    }

    /// Клип должен уметь то, что меняет эффект: картинку или звук. Неизвестный эффект
    /// принимается любым клипом: он только хранится.
    fn ensure_effect_target(&self, clip_id: ClipId, kind: &EffectKind) -> Result<(), ClipOpError> {
        let clip = self.clip(clip_id).ok_or(ClipOpError::ClipNotFound)?;
        if kind.role() == Some(Role::Cut) {
            return Err(ClipOpError::EffectUnsupportedForClip);
        }
        match kind.target() {
            Some(target) if !clip.accepts_effects_on(target) => {
                Err(ClipOpError::EffectUnsupportedForClip)
            }
            _ => Ok(()),
        }
    }

    /// Клип, который примет эффект, если выделены `selected`: сам выделенный или его пара.
    /// Так звуковой эффект, назначенный видео, попадает на связанный с ним звук.
    pub fn effect_receiver(&self, selected: &[ClipId], target: EffectTarget) -> Option<ClipId> {
        let accepts = |id: &ClipId| {
            self.clip(*id)
                .is_some_and(|clip| clip.accepts_effects_on(target))
        };
        selected.iter().copied().find(accepts).or_else(|| {
            selected
                .iter()
                .flat_map(|id| self.linked_partners(*id))
                .find(accepts)
        })
    }

    /// Та же склейка у связанных клипов: у видео это склейка его звука.
    pub fn linked_cut(&self, (outgoing, incoming): (ClipId, ClipId)) -> Option<(ClipId, ClipId)> {
        let partners = self.linked_partners(incoming);
        self.linked_partners(outgoing).into_iter().find_map(|left| {
            partners.iter().find_map(|right| {
                let cut = self.transition_boundary_for(left, *right).ok()?;
                // Склейка без зазора: иначе сводить нечего.
                (self.clip(cut.0)?.end() == self.clip(cut.1)?.start()).then_some(cut)
            })
        })
    }

    /// Переход и, если связь действует, переход на той же склейке связанного звука.
    pub fn transition_with_partner(
        &self,
        transition: TransitionId,
        links: LinkPolicy,
    ) -> Vec<&Transition> {
        let mut pair: Vec<&Transition> = self
            .transitions
            .iter()
            .filter(|item| item.id() == transition)
            .collect();
        let partner_cut = pair
            .first()
            .filter(|_| links.keeps_partners())
            .and_then(|item| self.linked_cut((item.outgoing(), item.incoming())));
        if let Some(cut) = partner_cut {
            let on_cut = |item: &&Transition| (item.outgoing(), item.incoming()) == cut;
            pair.extend(self.transitions.iter().filter(on_cut));
        }
        pair
    }

    /// Склейка, к которой относится переход при таком выделении. Два соседних клипа называют
    /// её сами; у одного клипа берётся его склейка, ближайшая к моменту `near`.
    pub fn transition_cut(
        &self,
        selected: &[ClipId],
        near: Time,
    ) -> Result<(ClipId, ClipId), ClipOpError> {
        if let [first, second] = selected
            && let Ok(boundary) = self.transition_boundary_for(*first, *second)
        {
            return Ok(boundary);
        }
        self.tracks
            .iter()
            .flat_map(|track| track.clips.windows(2))
            .filter(|pair| pair[0].end() == pair[1].start())
            .filter(|pair| pair.iter().any(|clip| selected.contains(&clip.id())))
            .min_by_key(|pair| pair[0].end().ticks().abs_diff(near.ticks()))
            .map(|pair| (pair[0].id(), pair[1].id()))
            .ok_or(ClipOpError::TransitionBoundaryInvalid)
    }

    /// Меняет вид перехода или его ручки, сохраняя место и длительность.
    pub fn set_transition_kind(
        &mut self,
        transition_id: TransitionId,
        kind: EffectKind,
    ) -> Result<EditOutcome, ClipOpError> {
        ensure_joins_clips(&kind)?;
        let index = self
            .transitions
            .iter()
            .position(|item| item.id() == transition_id)
            .ok_or(ClipOpError::TransitionNotFound {
                transition: transition_id,
            })?;
        let outgoing = self.transitions[index].outgoing();
        if self
            .tracks
            .iter()
            .any(|track| track.locked && track.clip(outgoing).is_some())
        {
            return Err(ClipOpError::TrackLocked);
        }
        if *self.transitions[index].kind() == kind {
            return Ok(EditOutcome::Unchanged);
        }
        self.transitions[index].set_kind(kind);
        Ok(EditOutcome::Changed)
    }

    /// Проверяем именно boundary: два клипа рядом, та же unlocked дорожка и честный запас длины.
    pub(super) fn validate_transition_for_restore(
        &self,
        outgoing: ClipId,
        incoming: ClipId,
        duration: Time,
    ) -> Result<(), ClipOpError> {
        self.validate_transition_boundary(outgoing, incoming, duration, false)
    }

    fn validate_transition_boundary(
        &self,
        outgoing: ClipId,
        incoming: ClipId,
        duration: Time,
        respect_lock: bool,
    ) -> Result<(), ClipOpError> {
        if duration <= Time::ZERO {
            return Err(ClipOpError::TransitionDurationUnavailable);
        }
        let track = self
            .tracks
            .iter()
            .find(|track| track.clip(outgoing).is_some() && track.clip(incoming).is_some())
            .ok_or(ClipOpError::TransitionBoundaryInvalid)?;
        if respect_lock && track.locked {
            return Err(ClipOpError::TrackLocked);
        }
        let outgoing_index = track
            .clips
            .iter()
            .position(|clip| clip.id() == outgoing)
            .ok_or(ClipOpError::TransitionBoundaryInvalid)?;
        let incoming_clip = track
            .clips
            .get(outgoing_index.saturating_add(1))
            .filter(|clip| clip.id() == incoming)
            .ok_or(ClipOpError::TransitionBoundaryInvalid)?;
        let outgoing_clip = &track.clips[outgoing_index];
        // У слоя нет картинки, которую можно было бы сменить другой.
        if outgoing_clip.is_adjustment() || incoming_clip.is_adjustment() {
            return Err(ClipOpError::EffectUnsupportedForClip);
        }
        if outgoing_clip.end() != incoming_clip.start()
            || duration > outgoing_clip.duration()
            || duration > incoming_clip.duration()
        {
            return Err(ClipOpError::TransitionDurationUnavailable);
        }
        Ok(())
    }
}

/// Соединить клипы умеет только эффект, который для этого сделан. Отсутствующий эффект хранится,
/// каким бы он ни был.
fn ensure_joins_clips(kind: &EffectKind) -> Result<(), ClipOpError> {
    match kind.role() {
        Some(Role::Cut) | None => Ok(()),
        Some(Role::Clip) => Err(ClipOpError::TransitionKindInvalid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::effects::BuiltInEffect;
    use crate::model::project::{ClipSpec, Project, TrackKind};
    use crate::model::settings::ProjectSettings;
    use crate::model::time::TimeRange;
    use crate::test_support::tuned;

    fn tint(percent: i32) -> EffectKind {
        tuned(BuiltInEffect::Tint, "strength", percent as f32)
    }

    fn time(seconds: f64) -> Time {
        Time::try_from_secs_f64(seconds).expect("корректное время теста")
    }

    fn range(start: f64, end: f64) -> TimeRange {
        TimeRange::new(time(start), time(end)).expect("непустой диапазон теста")
    }

    fn project_with_two_text_clips() -> (Project, ClipId, ClipId) {
        let mut project = Project::new(ProjectSettings::default());
        let track = project.add_track(TrackKind::Text, "T1");
        let left = project
            .add_clip(track, ClipSpec::text("Title", "One", range(0.0, 3.0)))
            .expect("первый текстовый клип");
        let right = project
            .add_clip(
                track,
                ClipSpec::subtitle("Subtitle", "Two", range(3.0, 6.0)),
            )
            .expect("второй текстовый клип");
        (project, left, right)
    }

    #[test]
    fn effect_edit_keeps_text_and_timing_while_instance_id_stays_stable() {
        let (mut project, clip, _) = project_with_two_text_clips();
        let before = project.clip(clip).expect("клип").timeline();
        let effect = project
            .add_clip_effect(clip, tint(20))
            .expect("effect добавлен");

        assert_eq!(
            project
                .set_clip_effect_kind(clip, effect, tint(70))
                .expect("настройка effect"),
            EditOutcome::Changed
        );
        let instance = project
            .clip(clip)
            .unwrap()
            .effects()
            .instance(effect)
            .unwrap();
        assert_eq!(instance.id(), effect);
        assert_eq!(instance.kind(), &tint(70));
        assert_eq!(project.clip(clip).unwrap().timeline(), before);
        assert_eq!(
            project.set_clip_effect_enabled(clip, effect, true).unwrap(),
            EditOutcome::Unchanged
        );
        assert_eq!(
            project.remove_clip_effect(clip, effect).unwrap(),
            EditOutcome::Changed
        );
        assert_eq!(
            project
                .set_clip_effect_enabled(clip, effect, false)
                .unwrap_err(),
            ClipOpError::EffectNotFound { effect }
        );
    }

    #[test]
    fn deleting_a_boundary_clip_removes_its_transition_and_long_duration_is_refused() {
        let (mut project, left, right) = project_with_two_text_clips();
        assert_eq!(
            project
                .add_transition(
                    left,
                    right,
                    time(4.0),
                    crate::test_support::transition("cross_dissolve")
                )
                .unwrap_err(),
            ClipOpError::TransitionDurationUnavailable
        );
        let transition = project
            .add_transition(
                left,
                right,
                time(2.0),
                crate::test_support::transition("cross_dissolve"),
            )
            .expect("переход на границе");
        assert_eq!(project.transitions()[0].id(), transition);
        project.delete_clip(left).expect("удаляем исходящий клип");
        assert!(project.transitions().is_empty());
    }

    #[test]
    fn geometry_edit_removes_a_transition_that_stops_being_a_boundary() {
        let (mut project, left, right) = project_with_two_text_clips();
        project
            .add_transition(
                left,
                right,
                time(1.0),
                crate::test_support::transition("cross_dissolve"),
            )
            .expect("переход на исходной границе");

        project
            .trim_clip(left, crate::model::project::ClipEdge::End, time(2.0))
            .expect("обрезка исходящего клипа");

        assert!(
            project.transitions().is_empty(),
            "переход не может остаться на разорванной границе"
        );
    }

    #[test]
    fn short_split_and_move_remove_invalid_transition_boundaries() {
        let (mut split_project, left, right) = project_with_two_text_clips();
        split_project
            .add_transition(
                left,
                right,
                time(1.0),
                crate::test_support::transition("cross_dissolve"),
            )
            .expect("переход до разреза");
        split_project
            .split_clip(left, time(2.5))
            .expect("разрез исходящего клипа");
        assert!(
            split_project.transitions().is_empty(),
            "оставшиеся полсекунды короче перехода"
        );

        let (mut move_project, left, right) = project_with_two_text_clips();
        move_project
            .add_transition(
                left,
                right,
                time(1.0),
                crate::test_support::transition("cross_dissolve"),
            )
            .expect("переход до переезда");
        let track = move_project.tracks()[0].id();
        move_project
            .move_clip(right, track, time(4.0))
            .expect("переезд входящего клипа");
        assert!(move_project.transitions().is_empty());
    }
}
