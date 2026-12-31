//! Выделение клипов таймлайна: набор по устойчивым идентификаторам и «главный» клип.
//!
//! Выделение — это состояние интерфейса, а не содержимое проекта: оно не попадает ни в файл
//! проекта, ни в историю правок. Набор хранит клипы **в порядке выделения**, потому что
//! порядок видит пользователь: последний выделенный клип становится главным, и именно его
//! свойства показывает инспектор при множественном выделении.
//!
//! Идентификаторы устойчивы, поэтому выделение переживает перемещение клипа по дорожкам и
//! `Undo`: меняется документ, а не номера объектов. Единственное, что его снимает, — исчезновение
//! клипа из документа или открытие другого проекта.

// Импортируем устойчивый идентификатор клипа: адресация идёт значениями, а не позициями.
use crate::model::ids::{ClipId, TransitionId};
use std::{collections::HashSet, sync::Arc};

// Набор выделенных клипов.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClipSelection {
    // Клипы в порядке выделения: последний элемент — главный клип.
    /// За указателем: клипов бывают тысячи, и тот, кто помнит прежнее выделение, сравнивает его мигом.
    clips: Arc<Vec<ClipId>>,
    /// Те же клипы множеством: о каждом клипе на дорожках спрашивают каждый кадр.
    known: Arc<HashSet<ClipId>>,
    /// Выделенный переход. Выделено всегда что-то одно — клипы или переход, — иначе Delete
    /// удалял бы не то, что подсвечено последним.
    transition: Option<TransitionId>,
}

// Реализация чтения выделения.
impl ClipSelection {
    // Отдаём выделенные клипы в порядке выделения.
    pub fn clips(&self) -> &[ClipId] {
        // Возвращаем срез без копирования: инспектору нужен весь набор.
        &self.clips
    }

    /// То же, чтобы запомнить: набор не копируется, и пока он прежний, указатель тот же.
    pub fn shared_clips(&self) -> Arc<Vec<ClipId>> {
        Arc::clone(&self.clips)
    }

    /// Выделенный переход; клипы при этом не выделены.
    pub const fn transition(&self) -> Option<TransitionId> {
        self.transition
    }

    // Отдаём главный клип: его свойства показывает инспектор.
    #[cfg(test)]
    pub fn primary(&self) -> Option<ClipId> {
        // Главный — последний выделенный клип.
        self.clips.last().copied()
    }

    // Проверяем, выделен ли конкретный клип.
    pub fn contains(&self, clip: ClipId) -> bool {
        // Ищем идентификатор в наборе, а не сравниваем с одним значением.
        self.known.contains(&clip)
    }
}

// Реализация правки выделения: все методы держат порядок и главный клип согласованными.
impl ClipSelection {
    // Снимаем выделение полностью.
    pub fn clear(&mut self) {
        // Пустой набор — это и есть «ничего не выделено».
        self.clips = Arc::default();
        self.known = Arc::default();
        self.transition = None;
    }

    /// Выделяет переход вместо клипов.
    pub fn select_transition(&mut self, transition: TransitionId) {
        self.clear();
        self.transition = Some(transition);
    }

    /// Снимает выделение с перехода, которого больше нет в документе.
    pub fn retain_transition(&mut self, keep: impl Fn(TransitionId) -> bool) {
        self.transition = self.transition.filter(|transition| keep(*transition));
    }

    // Выделяем ровно один клип: прежнее выделение при этом снимается.
    pub fn select_only(&mut self, clip: ClipId) {
        // Заменяем набор одним клипом: он же становится главным.
        self.clear();
        // Новый клип встаёт в конец, то есть становится главным.
        self.add(clip);
    }

    // Добавляем клип к выделению.
    pub fn add(&mut self, clip: ClipId) {
        // Повторное добавление ничего не меняет: в наборе не бывает дубликатов.
        if self.contains(clip) {
            // Клип уже выделен.
            return;
        }
        // Добавленный клип становится главным: пользователь только что указал на него.
        self.transition = None;
        Arc::make_mut(&mut self.clips).push(clip);
        Arc::make_mut(&mut self.known).insert(clip);
    }

    // Убираем клип из выделения.
    pub fn remove(&mut self, clip: ClipId) {
        // Удаляем идентификатор, сохраняя порядок остальных.
        self.retain(|existing| existing != clip);
    }

    // Переключаем выделение клипа: выделен — снимаем, не выделен — выделяем.
    pub fn toggle(&mut self, clip: ClipId) {
        // Разбираем два случая одним ветвлением.
        if self.contains(clip) {
            // Повторный клик по выделенному клипу снимает выделение.
            self.remove(clip);
        } else {
            // Клик по невыделенному клипу добавляет его и делает главным.
            self.add(clip);
        }
    }

    /// Ставит выделение из готового набора: так работает рамка. Отвечает, поменялось ли оно: рамка спрашивает каждый кадр, а новых клипов
    /// касается редко.
    pub fn set_all(
        // Собственный набор выделения.
        &mut self,
        // Клипы, которых коснулась рамка.
        clips: &[ClipId],
        // Добавить к текущему выделению или заменить его.
        additive: bool,
    ) -> bool {
        // Без модификатора рамка заменяет выделение целиком.
        let kept: &[ClipId] = if additive { &self.clips } else { &[] };
        let mut known = HashSet::with_capacity(kept.len() + clips.len());
        // Порядок пришедших клипов сохраняется: главным станет последний добавленный. Уже выделенные пропускаются.
        let chosen: Vec<ClipId> = kept
            .iter()
            .chain(clips)
            .copied()
            .filter(|clip| known.insert(*clip))
            .collect();
        let is_same = chosen == *self.clips;
        // Клипы вытесняют переход, а пустая добавка его не касается.
        let drops_transition = self.transition.is_some() && !(additive && is_same);
        if is_same && !drops_transition {
            return false;
        }
        self.transition = None;
        self.clips = Arc::new(chosen);
        self.known = Arc::new(known);
        true
    }

    // Оставляем в выделении только те клипы, которые прошли проверку.
    pub fn retain(&mut self, keep: impl Fn(ClipId) -> bool) {
        // Проверку задаёт вызывающий код: он знает, что сейчас есть в документе.
        if self.clips.iter().any(|clip| !keep(*clip)) {
            Arc::make_mut(&mut self.clips).retain(|clip| keep(*clip));
            self.known = Arc::new(self.clips.iter().copied().collect());
        }
    }
}

// Тесты выделения: порядок, главный клип и операции над набором.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля выделения.
    use super::*;
    use crate::test_support::DirectIds;
    // Импортируем счётчик идентификаторов документа.
    use crate::model::ids::IdAllocator;

    // Заводим три разных идентификатора клипов: они же проверяются в тестах.
    fn three_clips() -> (ClipId, ClipId, ClipId) {
        // Счётчик выдаёт значения так же, как их выдаёт документ.
        let mut ids = IdAllocator::default();
        // Возвращаем три разных клипа.
        (ids.clip(), ids.clip(), ids.clip())
    }

    // Проверяем, что порядок выделения задаёт главный клип.
    #[test]
    fn last_selected_clip_is_the_primary_one() {
        // Берём три клипа.
        let (first, second, third) = three_clips();
        // Создаём пустое выделение.
        let mut selection = ClipSelection::default();
        // Добавляем клипы по одному.
        selection.add(first);
        selection.add(second);
        // Главным становится последний добавленный.
        assert_eq!(selection.primary(), Some(second));
        // Порядок выделения сохраняется.
        assert_eq!(selection.clips(), &[first, second]);
        // Переключение меняет набор и главного клипа.
        selection.toggle(third);
        assert_eq!(selection.primary(), Some(third));
        // Повторное переключение снимает выделение с клипа.
        selection.toggle(third);
        assert!(!selection.contains(third));
        // Главным снова становится предыдущий клип.
        assert_eq!(selection.primary(), Some(second));
    }

    // Проверяем, что рамка заменяет выделение и умеет добавлять к нему.
    #[test]
    fn marquee_replaces_or_extends_the_selection() {
        // Берём три клипа.
        let (first, second, third) = three_clips();
        // Начинаем с одиночного выделения.
        let mut selection = ClipSelection::default();
        selection.select_only(first);
        // Рамка без модификатора заменяет выделение.
        selection.set_all(&[second, third], false);
        assert_eq!(selection.clips(), &[second, third]);
        // Рамка с модификатором добавляет клипы к текущему выделению.
        selection.set_all(&[first], true);
        assert_eq!(selection.clips(), &[second, third, first]);
        // Главный клип — последний добавленный.
        assert_eq!(selection.primary(), Some(first));
        // Повторное добавление уже выделенного клипа ничего не меняет.
        let before = selection.shared_clips();
        assert!(!selection.set_all(&[first], true));
        assert!(!selection.set_all(&[second, third, first], false));
        assert!(Arc::ptr_eq(&before, &selection.shared_clips()));
        assert_eq!(selection.clips(), &[second, third, first]);
    }

    // Проверяем, что исчезнувший клип не остаётся в выделении.
    #[test]
    fn selection_drops_clips_that_left_the_document() {
        // Берём три клипа.
        let (kept, removed, _) = three_clips();
        // Выделяем оба.
        let mut selection = ClipSelection::default();
        selection.set_all(&[kept, removed], false);
        // Убираем один клип из документа и чистим выделение тем же правилом.
        selection.remove(removed);
        // В наборе остаётся только существующий клип.
        assert_eq!(selection.clips(), &[kept]);
        // Проверка «оставить только существующие» тоже работает.
        selection.retain(|clip| clip != kept);
        assert!(selection.clips().is_empty());
    }
}
