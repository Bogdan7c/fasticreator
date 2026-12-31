//! Состояние работы с маркерами линейки: выделение и активный жест перетаскивания.
//!
//! Маркеры принадлежат **документу**: их хранит `Project`, переименование и сдвиг создают записи
//! истории. Здесь живёт только то, что является состоянием интерфейса: какой маркер выбран
//! и каким маркером пользователь сейчас тянет.
//!
//! Жест помнит **стартовые значения**, а не прошлый кадр: сдвиг считается как «старт + полный
//! путь курсора», поэтому после сотни кадров перетаскивания маркер стоит там же, где при одном
//! движении. Это то же правило, что и у перетаскивания клипов (шаг 10).

// Импортируем устойчивый идентификатор маркера: адресация идёт значением, а не позицией.
use crate::model::ids::MarkerId;
// Импортируем точное время: маркер стоит во времени документа, а не в пикселях.
use crate::model::time::Time;

// Активный жест перетаскивания маркера.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MarkerDrag {
    // Маркер, который тянет пользователь.
    marker: MarkerId,
    // Время маркера на момент нажатия.
    start_time: Time,
    // Время под курсором на момент нажатия.
    grab_time: Time,
}

// Реализация чтения и расчёта жеста маркера.
impl MarkerDrag {
    // Начинаем жест: запоминаем стартовые значения.
    pub const fn begin(marker: MarkerId, start_time: Time, grab_time: Time) -> Self {
        // Стартовые значения не меняются до конца жеста.
        Self {
            // Маркер, за который взялись.
            marker,
            // Где он стоял на момент нажатия.
            start_time,
            // Где был курсор на момент нажатия.
            grab_time,
        }
    }

    // Отдаём маркер, который тянут.
    pub const fn marker(&self) -> MarkerId {
        // Возвращаем идентификатор маркера жеста.
        self.marker
    }

    // Считаем сдвиг жеста: от стартового времени до нового времени курсора.
    pub fn shift(&self, pointer_time: Time) -> Time {
        // Сдвиг считается в тиках с насыщением на границе типа.
        Time::from_ticks(pointer_time.ticks().saturating_sub(self.grab_time.ticks()))
    }

    // Считаем новое время маркера: стартовое время плюс сдвиг жеста.
    pub fn target_time(&self, shift: Time) -> Time {
        // Новое время маркера с насыщением на границе типа.
        Time::from_ticks(self.start_time.ticks().saturating_add(shift.ticks()))
    }
}

// Состояние работы с маркерами линейки.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MarkerState {
    // Выбранный маркер: его подсвечивает линейка, с ним работают кнопки.
    selected: Option<MarkerId>,
    // Активный жест перетаскивания: он помнит стартовые значения.
    drag: Option<MarkerDrag>,
    // Маркер, чьё имя правит пользователь: маленькое поле живёт, пока оно открыто.
    editor: Option<MarkerId>,
}

// Реализация выбора и жеста маркера.
impl MarkerState {
    // Отдаём выбранный маркер.
    pub const fn selected(&self) -> Option<MarkerId> {
        // Возвращаем идентификатор выбранного маркера.
        self.selected
    }

    // Выбираем маркер: повторный клик по другому маркеру меняет выбор.
    pub(super) fn select(&mut self, marker: MarkerId) {
        // Запоминаем выбранный маркер.
        self.selected = Some(marker);
    }

    // Снимаем выбор с маркера: так линейка реагирует на клик по пустому месту.
    pub fn clear(&mut self) {
        // Выбранного маркера больше нет.
        self.selected = None;
    }

    // Проверяем, выбран ли конкретный маркер.
    pub fn is_selected(&self, marker: MarkerId) -> bool {
        // Сравниваем с единственным выбранным маркером.
        self.selected == Some(marker)
    }

    // Оставляем в выборе только маркер, который ещё есть в документе.
    pub fn retain(&mut self, keep: impl Fn(MarkerId) -> bool) {
        // Исчезнувший маркер не должен оставаться выбранным.
        if let Some(marker) = self.selected
            && !keep(marker)
        {
            // Снимаем выбор с исчезнувшего маркера.
            self.selected = None;
        }
    }

    // Отдаём активный жест перетаскивания.
    pub const fn drag(&self) -> Option<MarkerDrag> {
        // Возвращаем жест, если он открыт.
        self.drag
    }

    // Начинаем жест: его открывает панель по нажатию на маркер.
    pub fn begin_drag(&mut self, drag: MarkerDrag) {
        // Второй жест поверх открытого не начинается: так панель не путает стартовые значения.
        if self.drag.is_none() {
            // Запоминаем стартовые значения жеста.
            self.drag = Some(drag);
        }
    }

    // Завершаем жест и забираем его у состояния.
    pub fn end_drag(&mut self) -> Option<MarkerDrag> {
        // Отдаём жест вызывающему коду: он решает, подтвердить его или отменить.
        self.drag.take()
    }

    // Проверяем, идёт ли сейчас перетаскивание маркера.
    pub const fn is_dragging(&self) -> bool {
        // Жест открыт или закрыт.
        self.drag.is_some()
    }

    // Отдаём маркер, чьё имя сейчас правит пользователь.
    pub const fn editor(&self) -> Option<MarkerId> {
        // Возвращаем открытого редактора имени, если он есть.
        self.editor
    }

    // Открываем редактор имени маркера: так работает двойной клик по линейке.
    pub(super) fn open_editor(&mut self, marker: MarkerId) {
        // Запоминаем маркер, чьё имя правится.
        self.editor = Some(marker);
        // Правимый маркер считается выбранным: подсветка и удаление работают с ним.
        self.selected = Some(marker);
    }

    // Закрываем редактор имени: так работают Enter, Escape и клик мимо.
    pub fn close_editor(&mut self) {
        // Поля имени больше нет.
        self.editor = None;
    }

    // Снимаем незавершённое перетаскивание и закрываем редактор имени маркера.
    pub fn cancel_interaction(&mut self) {
        // Жеста больше нет.
        self.drag = None;
        // Поля имени больше нет.
        self.editor = None;
    }
}

// Тесты состояния маркеров: выбор, повторное нажатие и расчёт жеста.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля состояния.
    use super::*;

    // Секунды в точное время документа: тесты читаются в привычных величинах.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста, а не ожидаемое поведение.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Идентификатор маркера для тестов.
    fn marker(value: u64) -> MarkerId {
        // Собираем идентификатор из значения.
        MarkerId::from_value(value)
    }

    // Проверяем выбор маркера: он заменяется и снимается.
    #[test]
    // Тест выбора маркера.
    fn selection_replaces_and_clears() {
        // Пустое состояние работы с маркерами.
        let mut state = MarkerState::default();
        // Ничего не выбрано на старте.
        assert_eq!(state.selected(), None);
        // Выбираем первый маркер.
        state.select(marker(1));
        assert!(state.is_selected(marker(1)));
        // Выбор другого маркера заменяет прежний.
        state.select(marker(2));
        assert!(!state.is_selected(marker(1)));
        assert!(state.is_selected(marker(2)));
        // Клик по пустому месту снимает выбор.
        state.clear();
        assert_eq!(state.selected(), None);
    }

    // Проверяем, что исчезнувший маркер не остаётся выбранным.
    #[test]
    // Тест очистки выбора после удаления.
    fn selection_drops_markers_that_left_the_document() {
        // Выбираем маркер.
        let mut state = MarkerState::default();
        state.select(marker(7));
        // Документ больше не содержит этот маркер.
        state.retain(|_| false);
        assert_eq!(state.selected(), None);
    }

    // Проверяем расчёт жеста: сдвиг считается от стартовых значений, а не от прошлого кадра.
    #[test]
    // Тест расчёта перетаскивания маркера.
    fn drag_shift_is_counted_from_the_press_point() {
        // Маркер стоял на второй секунде, курсор нажали на второй секунде.
        let drag = MarkerDrag::begin(marker(1), secs(2.0), secs(2.0));
        // Курсор ушёл на пятую секунду: сдвиг жеста — три секунды.
        assert_eq!(drag.shift(secs(5.0)), secs(3.0));
        // Новое время маркера — пять секунд.
        assert_eq!(drag.target_time(drag.shift(secs(5.0))), secs(5.0));
        // Курсор вернулся на стартовое место: сдвиг нулевой.
        assert_eq!(drag.shift(secs(2.0)), Time::ZERO);
    }

    // Проверяем, что второй жест не начинается поверх открытого.
    #[test]
    // Тест защиты от второго жеста.
    fn second_drag_does_not_replace_the_first() {
        // Состояние с уже открытым жестом.
        let mut state = MarkerState::default();
        state.begin_drag(MarkerDrag::begin(marker(1), secs(1.0), secs(1.0)));
        // Второй жест приходит из другого места панели.
        state.begin_drag(MarkerDrag::begin(marker(2), secs(9.0), secs(9.0)));
        // Стартовые значения остались от первого жеста.
        assert_eq!(state.drag().map(|drag| drag.marker()), Some(marker(1)));
        // Завершение забирает жест у состояния.
        assert!(state.end_drag().is_some());
        assert!(!state.is_dragging());
    }
}
