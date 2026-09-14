//! Состояние таймлайна: инструмент, масштаб, видимое окно времени и флаги режимов.
//! Маркеры линейки — содержимое проекта: они живут в документе, а не здесь.
//! Геометрия (перевод время↔пиксели) живёт рядом в `timeline::view`; здесь только состояние.

// Импортируем точное время документа и отрезок времени, который может быть пустым.
use crate::model::time::{Time, TimeSpan};
// Импортируем состояние активного жеста и рамки выделения: они принадлежат таймлайну.
use super::drag::{Marquee, TimelineDrag};
// Импортируем геометрию видимого окна времени.
use crate::timeline::view::{TimelineView, TimelineZoom, ZOOM_STEP_FACTOR};

// Инструмент, которым пользователь действует на клипах таймлайна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем инструменты нейтральными именами.
pub enum TimelineTool {
    // Обычный выбор и снятие выбора с клипа.
    Select,
    // Разрез активного клипа в позиции плейхеда.
    Split,
}

// Состояние таймлайна как единая область ответственности.
#[derive(Debug, Clone)]
// Объявляем публичную структуру состояния таймлайна.
pub struct TimelineState {
    // Активный инструмент таймлайна.
    pub tool: TimelineTool,
    // Режим масштаба: вписанный проект или масштаб, выбранный пользователем.
    zoom: TimelineZoom,
    // Время на левом краю области времени.
    visible_start: Time,
    // Прилипание клипов к плейхеду и границам.
    pub snapping: bool,
    // Редактирование связанных дорожек.
    pub linked_tracks: bool,
    // Магнит основной дорожки.
    pub main_magnet: bool,
    // Ось предпросмотра на таймлайне.
    pub preview_axis: bool,
    // Активный жест перетаскивания клипа: он помнит стартовые значения жеста.
    drag: Option<TimelineDrag>,
    // Рамка выделения, нарисованная по пустому месту таймлайна.
    marquee: Option<Marquee>,
}

// Реализация начального состояния таймлайна.
impl Default for TimelineState {
    // Возвращаем спокойные стартовые значения.
    fn default() -> Self {
        // Собираем структуру с нейтральными значениями.
        Self {
            // Стартуем с безопасного инструмента выбора.
            tool: TimelineTool::Select,
            // Проект открывается вписанным в ширину дорожек: так видел таймлайн прежний интерфейс.
            zoom: TimelineZoom::Fit,
            // Видимый диапазон начинается с начала проекта.
            visible_start: Time::ZERO,
            // Магнит активен по умолчанию, как в desktop-редакторах.
            snapping: true,
            // Связанные дорожки включены по умолчанию.
            linked_tracks: true,
            // Магнит основной дорожки активен.
            main_magnet: true,
            // Ось предпросмотра включена.
            preview_axis: true,
            // Жест начинается только по нажатию пользователя.
            drag: None,
            // Рамки выделения в покое нет.
            marquee: None,
        }
    }
}

// Реализация намеренных действий таймлайна.
impl TimelineState {
    // Установить активный инструмент таймлайна.
    pub fn select_tool(&mut self, tool: TimelineTool) {
        // Сохраняем инструмент до следующей команды пользователя.
        self.tool = tool;
    }

    // Собираем видимое окно времени для текущего режима масштаба.
    //
    // Ширина области времени приходит снаружи: её знает раскладка панели этого кадра.
    // Держать ширину в состоянии значило бы показывать первый кадр в неверном масштабе.
    pub fn view(&self, project: TimeSpan, body_width: f32) -> TimelineView {
        // Масштаб считается из режима, рабочего диапазона проекта и ширины области времени.
        let pixels_per_second = self.zoom.pixels_per_second(project, body_width);
        // Окно ставится на сохранённое начало с ограничениями по проекту.
        TimelineView::new(self.visible_start, pixels_per_second).scrolled_to(
            self.visible_start,
            project,
            body_width,
        )
    }

    // Ставим видимое окно с ограничениями по рабочему диапазону проекта.
    pub fn scroll_to(&mut self, start: Time, project: TimeSpan, body_width: f32) {
        // Ограничения считает геометрия: состояние их не повторяет.
        let view = self
            .view(project, body_width)
            .scrolled_to(start, project, body_width);
        // Запоминаем начало видимого диапазона.
        self.visible_start = view.visible_start();
    }

    // Сдвигаем видимое окно на пиксели: положительное значение двигает время вперёд.
    pub fn scroll_by_pixels(&mut self, delta_pixels: f32, project: TimeSpan, body_width: f32) {
        // Сдвиг считает окно времени: здесь состояние только запоминает результат.
        let view =
            self.view(project, body_width)
                .scrolled_by_pixels(delta_pixels, project, body_width);
        // Запоминаем новое начало видимого диапазона.
        self.visible_start = view.visible_start();
    }

    // Меняем масштаб вокруг точки экрана, сохраняя время под ней на месте.
    pub fn zoom_around(
        &mut self,
        factor: f32,
        anchor_x: f32,
        project: TimeSpan,
        // Ширина области времени в этом кадре: от неё зависят пределы масштаба.
        body_width: f32,
    ) {
        // Вписанный масштаб перед ручным зумом нужно превратить в конкретное значение:
        // иначе проект остался бы вписанным и зум не изменился бы вовсе.
        let current = self.view(project, body_width);
        // Считаем новое окно: время под якорем остаётся на месте, начало ограничено проектом.
        let zoomed = current.zoomed_by(factor, anchor_x, project, body_width);
        // Режим вписывания снимается: пользователь выбрал масштаб сам.
        self.zoom = TimelineZoom::manual(zoomed.pixels_per_second());
        // Запоминаем начало видимого диапазона после зума.
        self.visible_start = zoomed.visible_start();
    }

    // Ставим масштаб напрямую: так работает ползунок зума, который задаёт значение, а не шаг.
    pub fn zoom_to(
        &mut self,
        pixels_per_second: f32,
        anchor_x: f32,
        project: TimeSpan,
        body_width: f32,
    ) {
        // Нечисловое значение ползунка не должно менять вид.
        if !pixels_per_second.is_finite() || pixels_per_second <= 0.0 {
            return;
        }
        // Текущий масштаб нужен, чтобы получить множитель перехода.
        let current = self.view(project, body_width).pixels_per_second();
        // Множитель перехода к заданному масштабу; нулевого текущего масштаба не бывает.
        let factor = pixels_per_second / current;
        // Дальше расчёт общий со шагом зума: якорь остаётся на месте.
        self.zoom_around(factor, anchor_x, project, body_width);
    }

    // Приблизить таймлайн вокруг якоря.
    pub fn zoom_in(&mut self, anchor_x: f32, project: TimeSpan, body_width: f32) {
        // Один шаг приближения — общий множитель шага.
        self.zoom_around(ZOOM_STEP_FACTOR, anchor_x, project, body_width);
    }

    // Отдалить таймлайн вокруг якоря.
    pub fn zoom_out(&mut self, anchor_x: f32, project: TimeSpan, body_width: f32) {
        // Один шаг отдаления — обратный множитель шага.
        self.zoom_around(1.0 / ZOOM_STEP_FACTOR, anchor_x, project, body_width);
    }

    // Вписать рабочий диапазон проекта в ширину области времени.
    pub fn fit(&mut self, project: TimeSpan) {
        // Вписанный режим сам пересчитывает масштаб от ширины тела при каждом кадре.
        self.zoom = TimelineZoom::Fit;
        // Проект показывается с начала: после вписывания вид не должен остаться сдвинутым.
        self.visible_start = project.start();
    }

    // Проверяем, вписан ли проект: от этого зависит вид ползунка зума.
    pub fn is_fitted(&self) -> bool {
        // Режим вписывания — единственный, который пересчитывает масштаб сам.
        self.zoom.is_fitted()
    }

    // Переключить привязку клипов к важным позициям таймлайна.
    pub fn toggle_snapping(&mut self) {
        // Инвертируем только флаг, которым владеет UI.
        self.snapping = !self.snapping;
    }
    // Переключить режим редактирования связанных дорожек.
    pub fn toggle_linked_tracks(&mut self) {
        // Инвертируем флаг связанных дорожек.
        self.linked_tracks = !self.linked_tracks;
    }
    // Переключить магнит основной дорожки.
    pub fn toggle_main_magnet(&mut self) {
        // Инвертируем флаг магнита.
        self.main_magnet = !self.main_magnet;
    }
    // Переключить ось предпросмотра.
    pub fn toggle_preview_axis(&mut self) {
        // Инвертируем флаг оси.
        self.preview_axis = !self.preview_axis;
    }

    // Отдаём активный жест перетаскивания.
    pub fn drag(&self) -> Option<&TimelineDrag> {
        // Возвращаем жест без изменяемого доступа.
        self.drag.as_ref()
    }

    // Отдаём активный жест на изменение: панель обновляет предпросмотр каждый кадр.
    pub fn drag_mut(&mut self) -> Option<&mut TimelineDrag> {
        // Возвращаем жест на изменение, если он открыт.
        self.drag.as_mut()
    }

    // Начинаем жест перетаскивания.
    pub fn begin_drag(&mut self, drag: TimelineDrag) {
        // Запоминаем стартовые значения: они не меняются до конца жеста.
        self.drag = Some(drag);
    }

    // Завершаем жест и забираем его у состояния.
    pub fn end_drag(&mut self) -> Option<TimelineDrag> {
        // Отдаём жест вызывающему коду: он решает, подтвердить его или отменить.
        self.drag.take()
    }

    // Отдаём рамку выделения.
    pub fn marquee(&self) -> Option<&Marquee> {
        // Возвращаем рамку без изменяемого доступа.
        self.marquee.as_ref()
    }

    // Отдаём рамку выделения на изменение: панель двигает её за курсором.
    pub fn marquee_mut(&mut self) -> Option<&mut Marquee> {
        // Возвращаем рамку на изменение, если она нарисована.
        self.marquee.as_mut()
    }

    // Начинаем рамку выделения.
    pub fn begin_marquee(&mut self, marquee: Marquee) {
        // Запоминаем точку нажатия: первый угол рамки не меняется.
        self.marquee = Some(marquee);
    }

    // Завершаем рамку выделения и забираем её у состояния.
    pub fn end_marquee(&mut self) -> Option<Marquee> {
        // Отдаём рамку вызывающему коду: он решает, что с ней делать.
        self.marquee.take()
    }

    // Проверяем, идёт ли сейчас жест или рисование рамки.
    pub fn is_interacting(&self) -> bool {
        // Любое из двух означает, что таймлайн занят вводом.
        self.drag.is_some() || self.marquee.is_some()
    }

    // Снимаем незавершённый жест и рамку без последствий для документа.
    //
    // Так таймлайн реагирует на события, которые рвут жест извне: смену проекта и потерю фокуса
    // окна. Документ при этом не трогается: отмену или подтверждение решает владелец документа.
    pub fn cancel_interaction(&mut self) {
        // Жеста больше нет.
        self.drag = None;
        // Рамки больше нет.
        self.marquee = None;
    }
}

// Тесты состояния таймлайна: масштаб, вписывание, прокрутка и границы.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля состояния.
    use super::*;
    // Импортируем отрезок времени для рабочего диапазона проекта.
    use TimeSpan;

    // Секунды в точное время документа.
    fn secs(value: f64) -> Time {
        // Ошибка перевода означает ошибку теста, а не ожидаемое поведение.
        Time::try_from_secs_f64(value).expect("секунды теста заданы верно")
    }

    // Состояние таймлайна теста: ширина области времени приходит в каждый вызов.
    fn state() -> TimelineState {
        // Состояние по умолчанию: проект открывается вписанным в ширину.
        TimelineState::default()
    }

    // Ширина области времени теста: как у окна приёмки.
    const WIDTH: f32 = 1200.0;

    // Проверяем стартовое поведение: проект вписан, действий пользователя не требуется.
    #[test]
    fn project_starts_fitted() {
        // Состояние с шириной тела как у окна приёмки.
        let state = state();
        assert!(state.is_fitted());
        // Девятиминутный проект вписывается целиком: видимый диапазон не короче проекта.
        let project = TimeSpan::of_project(secs(540.0));
        let view = state.view(project, WIDTH);
        assert!(view.visible_range(WIDTH).end() >= secs(539.0));
        // Начало видимого диапазона стоит на начале проекта.
        assert_eq!(view.visible_start(), Time::ZERO);
    }

    // Проверяем приёмку шага: десять секундных клипов при двух пикселях на секунду
    // укладываются в двадцать точек и совпадают с линейкой.
    #[test]
    fn manual_zoom_keeps_real_clip_widths() {
        // Расширяем проект до десяти секунд и вписываем его в тело шириной 1200: 120 px/s.
        let project = TimeSpan::of_project(secs(10.0));
        let mut state = state();
        // Пользователь выставляет масштаб 2 px/s: проект становится узкой полосой в начале.
        state.zoom = TimelineZoom::manual(2.0);
        let view = state.view(project, WIDTH);
        assert_eq!(view.pixels_per_second(), 2.0);
        // Секундный клип занимает ровно две точки: декоративная минимальная ширина больше не влияет.
        assert!(
            (view.width_of(Time::from_ticks(crate::model::time::TICKS_PER_SECOND)) - 2.0).abs()
                < 0.001
        );
        // Десятый клип стоит на двадцатой точке от начала области времени.
        assert!((view.x_for_time(secs(10.0)) - 20.0).abs() < 0.001);
    }

    // Проверяем зум: он сохраняет время под якорем и снимает режим вписывания.
    #[test]
    fn zoom_keeps_the_anchor_and_leaves_fit_mode() {
        // Час проекта и якорь в середине видимой части.
        let project = TimeSpan::of_project(secs(3600.0));
        let mut state = state();
        state.zoom = TimelineZoom::manual(20.0);
        // Ставим видимое окно на середину проекта.
        state.scroll_to(secs(1800.0), project, WIDTH);
        // Время под якорем до зума.
        let before = state.view(project, WIDTH).time_at_x(600.0);
        // Приближаем вокруг середины области времени.
        state.zoom_in(600.0, project, WIDTH);
        // Режим вписывания снят: пользователь выбрал масштаб сам.
        assert!(!state.is_fitted());
        // Время под якорем осталось прежним с точностью до тика.
        let after = state.view(project, WIDTH).time_at_x(600.0);
        assert!((after.ticks() - before.ticks()).abs() <= 1);
        // Масштаб вырос ровно на шаг.
        assert!((state.view(project, WIDTH).pixels_per_second() - 24.0).abs() < 0.01);
    }

    // Проверяем, что зум не оставляет проект за пределами допустимого начала.
    #[test]
    fn zoomed_view_stays_inside_the_project() {
        // Минутный проект: зум у его конца обязан упереться в конец проекта.
        let project = TimeSpan::of_project(secs(60.0));
        let mut state = state();
        state.zoom = TimelineZoom::manual(100.0);
        // Ставим окно в конец проекта.
        state.scroll_to(secs(59.0), project, WIDTH);
        // Приближаем у правого края: начало не должно уехать правее конца проекта.
        state.zoom_in(1190.0, project, WIDTH);
        let view = state.view(project, WIDTH);
        assert!(view.visible_start() <= project.end());
        // Видимый диапазон не уходит за конец проекта.
        assert!(view.visible_range(WIDTH).end().ticks() <= project.end().ticks() + 1);
    }

    // Проверяем прокрутку: за пределы проекта окно не уходит ни влево, ни вправо.
    #[test]
    fn scrolling_is_clamped_to_the_project() {
        // Минутный проект.
        let project = TimeSpan::of_project(secs(60.0));
        let mut state = state();
        // Видимая часть короче проекта: только тогда прокрутка вообще возможна.
        state.zoom = TimelineZoom::manual(100.0);
        // Пытаемся уехать далеко вперёд.
        state.scroll_by_pixels(100_000.0, project, WIDTH);
        // Видимый диапазон упирается в конец проекта.
        assert!(
            state
                .view(project, WIDTH)
                .visible_range(WIDTH)
                .end()
                .ticks()
                <= project.end().ticks() + 1
        );
        // Пытаемся уехать далеко назад.
        state.scroll_by_pixels(-100_000.0, project, WIDTH);
        assert_eq!(state.view(project, WIDTH).visible_start(), Time::ZERO);
    }

    // Проверяем вписывание: после него проект снова виден целиком и с начала.
    #[test]
    fn fit_returns_to_the_whole_project() {
        // Девятиминутный проект.
        let project = TimeSpan::of_project(secs(540.0));
        let mut state = state();
        // Пользователь уехал в середину проекта с крупным масштабом.
        state.zoom = TimelineZoom::manual(50.0);
        state.scroll_to(secs(300.0), project, WIDTH);
        // Нажимает «вписать».
        state.fit(project);
        assert!(state.is_fitted());
        // Вид вернулся к началу проекта, а диапазон снова виден целиком.
        assert_eq!(state.view(project, WIDTH).visible_start(), Time::ZERO);
        assert!(state.view(project, WIDTH).visible_range(1200.0).end() >= secs(539.0));
    }

    // Проверяем выдуманный ввод: состояние остаётся согласованным.
    #[test]
    fn invented_input_keeps_state_consistent() {
        // Проект на десять секунд.
        let project = TimeSpan::of_project(secs(10.0));
        let mut state = state();
        // Схлопнутая панель не ломает геометрию: окно остаётся согласованным.
        let collapsed = state.view(project, 0.0);
        assert!(collapsed.pixels_per_second() > 0.0);
        // Нечисловой множитель зума не меняет окно.
        let before = state.view(project, WIDTH);
        state.zoom_around(f32::NAN, 100.0, project, WIDTH);
        assert_eq!(state.view(project, WIDTH), before);
        // Отрицательное начало прокрутки не принимается.
        state.scroll_to(secs(-100.0), project, WIDTH);
        assert_eq!(state.view(project, WIDTH).visible_start(), Time::ZERO);
    }
}
