//! Команды владельца документа для текста, effects/filters и переходов.
//!
//! Этот модуль намеренно отделён от общего монтажа: текстовые presentation-свойства,
//! упорядоченный effect stack и границы переходов имеют собственные инварианты и не должны
//! разрастить `editing.rs`. UI передаёт только typed commands, а здесь проверяются замки,
//! устойчивые IDs и доступный материал.

use crate::model::creative::{
    EffectKind, EffectPlacement, FolderContent, FolderEdit, FolderOrder, MissingPlace,
};
use crate::model::effect_name::EffectName;
use crate::model::effects::EffectTarget;
use crate::model::ids::{ClipId, EffectId, FolderId};
use crate::model::media::MediaKind;
use color::LutInput;

use super::{Clip, ClipContent, ClipOpError, EditOutcome, Project};
use effect_catalog::{Effect, KnobValues, Role};
use std::sync::Arc;

pub(super) fn missing_place(missing: MissingPlace) -> ClipOpError {
    match missing {
        MissingPlace::Effect(effect) => ClipOpError::EffectPlacementNotFound { effect },
        MissingPlace::Folder(_) => ClipOpError::EffectFolderNotFound,
    }
}

impl Clip {
    /// Рисует ли картинку сам редактор: титр, фигура или частицы. Своего потока у таких клипов нет.
    fn is_drawn(&self) -> bool {
        matches!(
            self.content(),
            ClipContent::Text { .. }
                | ClipContent::Shape(_)
                | ClipContent::Simulation(_)
                | ClipContent::Matter
        )
    }

    /// Есть ли у клипа то, что меняет эффект: картинка или звук.
    pub fn accepts_effects_on(&self, target: EffectTarget) -> bool {
        match target {
            // Группа ведёт клипы, но своей картинки, которую можно менять, у неё нет.
            EffectTarget::Picture if self.is_group() => false,
            EffectTarget::Picture => self.is_drawn() || self.stream() == MediaKind::Video,
            EffectTarget::Sound => !self.is_drawn() && self.stream() == MediaKind::Audio,
        }
    }
}

impl Project {
    /// Добавляем effect instance в конец единого ordered stack и выдаём его устойчивый ID.
    pub(crate) fn add_clip_effect(
        &mut self,
        clip_id: ClipId,
        kind: EffectKind,
    ) -> Result<EffectId, ClipOpError> {
        self.place_clip_effect(clip_id, kind, EffectPlacement::Last)
    }

    /// Новый эффект на названном месте стека: от порядка зависит картинка.
    pub(crate) fn place_clip_effect(
        &mut self,
        clip_id: ClipId,
        kind: EffectKind,
        placement: EffectPlacement,
    ) -> Result<EffectId, ClipOpError> {
        self.ensure_effect_target(clip_id, &kind)?;
        // Номер берём заранее: неудачная попытка его просто не использует.
        let effect = self.ids.effect();
        let stack = &mut self.editable_clip_mut(clip_id)?.effects;
        stack
            .place(effect, kind, placement)
            .map_err(missing_place)?;
        Ok(effect)
    }

    /// Включаем/выключаем один instance, не убирая его настройки и позицию из стека.
    pub(crate) fn set_clip_effect_enabled(
        &mut self,
        clip_id: ClipId,
        effect: EffectId,
        enabled: bool,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_shared(clip_id, effect, |project| {
            let changed = project
                .editable_clip_mut(clip_id)?
                .effects
                .set_enabled(effect, enabled)
                .ok_or(ClipOpError::EffectNotFound { effect })?;
            Ok(if changed {
                EditOutcome::Changed
            } else {
                EditOutcome::Unchanged
            })
        })
    }

    /// Даёт правке своё имя или возвращает ей имя эффекта.
    pub(crate) fn rename_clip_effect(
        &mut self,
        clip_id: ClipId,
        effect: EffectId,
        name: Option<EffectName>,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_shared(clip_id, effect, |project| {
            let stack = &mut project.editable_clip_mut(clip_id)?.effects;
            let is_changed = stack
                .rename(effect, name)
                .ok_or(ClipOpError::EffectNotFound { effect })?;
            Ok(if is_changed {
                EditOutcome::Changed
            } else {
                EditOutcome::Unchanged
            })
        })
    }

    /// Ставит названные ручки эффекта. Остальные остаются такими, какие у него сейчас.
    pub(crate) fn set_clip_effect_knobs(
        &mut self,
        clip: ClipId,
        effect: EffectId,
        values: &KnobValues,
    ) -> Result<EditOutcome, ClipOpError> {
        let mut kind = self.effect_kind(clip, effect)?.clone();
        for (knob, value) in values {
            let missing = ClipOpError::EffectKnobNotFound { knob: *knob };
            kind = kind.with_value(*knob, value).ok_or(missing)?;
        }
        self.set_clip_effect_kind(clip, effect, kind)
    }

    /// Говорит таблице цвета, что ей подают на вход.
    pub(crate) fn set_clip_lut_input(
        &mut self,
        clip: ClipId,
        effect: EffectId,
        input: LutInput,
    ) -> Result<EditOutcome, ClipOpError> {
        let EffectKind::Lut(settings) = self.effect_kind(clip, effect)? else {
            return Err(ClipOpError::LutExpected);
        };
        let kind = EffectKind::Lut(settings.with_input(input));
        self.set_clip_effect_kind(clip, effect, kind)
    }

    fn effect_kind(&self, clip: ClipId, effect: EffectId) -> Result<&EffectKind, ClipOpError> {
        let clip = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        let known = clip.effects().instance(effect);
        known
            .map(|known| known.kind())
            .ok_or(ClipOpError::EffectNotFound { effect })
    }

    /// Заменяем typed parameters одного instance. Unknown kind остаётся отдельным безопасным вариантом.
    pub(crate) fn set_clip_effect_kind(
        &mut self,
        clip_id: ClipId,
        effect: EffectId,
        kind: EffectKind,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_shared(clip_id, effect, |project| {
            project.ensure_effect_target(clip_id, &kind)?;
            let changed = project
                .editable_clip_mut(clip_id)?
                .effects
                .replace_kind(effect, kind)
                .ok_or(ClipOpError::EffectNotFound { effect })?;
            Ok(if changed {
                EditOutcome::Changed
            } else {
                EditOutcome::Unchanged
            })
        })
    }

    /// Меняет код одного эффекта, оставляя его ручки, ключи и маски.
    pub(crate) fn change_effect_code(
        &mut self,
        clip_id: ClipId,
        effect: EffectId,
        code: &Arc<Effect>,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_shared(clip_id, effect, |project| {
            project.ensure_effect_target(clip_id, &EffectKind::from(code))?;
            let stack = &mut project.editable_clip_mut(clip_id)?.effects;
            let changed = stack
                .change_code(effect, code)
                .ok_or(ClipOpError::EffectNotFound { effect })?;
            Ok(EditOutcome::of(changed))
        })
    }

    /// Переводит на код `code` все эффекты с его именем, в составных клипах тоже. Запертые
    /// дорожки не меняются.
    pub(crate) fn update_effect_everywhere(&mut self, code: &Arc<Effect>) -> EditOutcome {
        let sequences: Vec<_> = self.sequences().map(|(sequence, _)| sequence).collect();
        let mut changed = false;
        for sequence in sequences {
            // Монтажи только что перечислены, поэтому войти можно в каждый.
            let updated = self.in_sequence(sequence, |project| project.update_effect(code));
            changed |= updated == Ok(true);
        }
        for source in self.media.sources_mut() {
            changed |= source.corrections_mut().update_code(code);
        }
        EditOutcome::of(changed)
    }

    /// То же в открытом монтаже.
    fn update_effect(&mut self, code: &Arc<Effect>) -> bool {
        match code.role() {
            Role::Clip => self.update_clip_effect(code),
            Role::Cut => {
                let on_cuts = self.update_transitions(code);
                self.update_motion_effects(code) || on_cuts
            }
        }
    }

    fn update_clip_effect(&mut self, code: &Arc<Effect>) -> bool {
        let mut changed = false;
        let tracks = self.tracks_mut().iter_mut().filter(|track| !track.locked);
        for clip in tracks.flat_map(|track| &mut track.clips) {
            changed |= clip.effects.update_code(code);
        }
        changed
    }

    /// Удаляем только названный instance; соседние настройки и IDs не меняются.
    pub(crate) fn remove_clip_effect(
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
    pub(crate) fn move_clip_effect(
        &mut self,
        clip_id: ClipId,
        effect: EffectId,
        placement: EffectPlacement,
    ) -> Result<EditOutcome, ClipOpError> {
        let stack = &mut self.editable_clip_mut(clip_id)?.effects;
        let is_moved = stack
            .move_to(effect, placement)
            .ok_or(ClipOpError::EffectNotFound { effect })?;
        is_moved.map(EditOutcome::of).map_err(missing_place)
    }

    /// Новая папка: вокруг готовой правки или с новой правкой внутри, в конце списка.
    pub(crate) fn add_effect_folder(
        &mut self,
        clip_id: ClipId,
        content: FolderContent,
    ) -> Result<FolderId, ClipOpError> {
        let effect = match content {
            FolderContent::Existing(effect) => effect,
            FolderContent::New(kind) => self.add_clip_effect(clip_id, kind)?,
        };
        let folder = self.ids.folder();
        let stack = &mut self.editable_clip_mut(clip_id)?.effects;
        if !stack.wrap(effect, folder, EffectName::of_new_folder()) {
            return Err(ClipOpError::EffectNotFound { effect });
        }
        Ok(folder)
    }

    pub(crate) fn edit_effect_folder(
        &mut self,
        clip_id: ClipId,
        folder: FolderId,
        edit: FolderEdit,
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip_id)?;
        // Звуковые эффекты идут только друг за другом: складывать изменения звука не умеем.
        if edit == FolderEdit::Order(FolderOrder::SideBySide)
            && !clip.accepts_effects_on(EffectTarget::Picture)
        {
            return Err(ClipOpError::EffectUnsupportedForClip);
        }
        let is_edited = clip
            .effects
            .edit_folder(folder, edit)
            .ok_or(ClipOpError::EffectFolderNotFound)?;
        is_edited.map(EditOutcome::of).map_err(missing_place)
    }

    /// Находим изменяемый clip и проверяем замок его дорожки до выдачи mutable reference.
    pub(super) fn editable_clip_mut(&mut self, clip_id: ClipId) -> Result<&mut Clip, ClipOpError> {
        let (track_index, clip_index) = self
            .tracks()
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
        if self.tracks()[track_index].locked {
            return Err(ClipOpError::TrackLocked);
        }
        Ok(&mut self.tracks_mut()[track_index].clips[clip_index])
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::effects::BuiltInEffect;
    use crate::model::knowledge::Knowledge;
    use crate::model::project::{ClipSpec, Project, TrackKind};
    use crate::model::settings::ProjectSettings;
    use crate::model::time::{Time, TimeRange};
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
                    crate::test_support::cut(left, right),
                    time(4.0),
                    crate::test_support::transition("cross_dissolve")
                )
                .unwrap_err(),
            ClipOpError::TransitionDurationUnavailable
        );
        let transition = project
            .add_transition(
                crate::test_support::cut(left, right),
                time(2.0),
                crate::test_support::transition("cross_dissolve"),
            )
            .expect("переход на границе");
        assert_eq!(project.transitions()[0].id(), transition);
        project
            .delete_clip(left, &Knowledge::default())
            .expect("удаляем исходящий клип");
        assert!(project.transitions().is_empty());
    }

    #[test]
    fn geometry_edit_removes_a_transition_that_stops_being_a_boundary() {
        let (mut project, left, right) = project_with_two_text_clips();
        project
            .add_transition(
                crate::test_support::cut(left, right),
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
                crate::test_support::cut(left, right),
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
                crate::test_support::cut(left, right),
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
