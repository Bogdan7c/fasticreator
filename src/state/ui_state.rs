//! Единое UI-состояние: вкладки, выделение, слайдеры, зум, плейхед.
//! Методы выражают намерение, а не ковыряние в полях из других модулей.

// Импортируем вкладку библиотеки для хранения выбора полосы.
use crate::model::library::LibraryTab;
// Импортируем подраздел библиотеки для левой колонки.
use crate::model::library::LibrarySection;

// Вкладка правой панели свойств.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем разделы инспектора нейтральными именами.
pub enum InspectorTab {
    // Геометрия клипа: масштаб, позиция, поворот.
    Video,
    // Громкость и затухания.
    Audio,
    // Скорость воспроизведения.
    Speed,
    // Появление и исчезновение.
    Animation,
    // Цветокоррекция.
    Adjustment,
}

// Реализация списка вкладок инспектора.
impl InspectorTab {
    // Возвращаем все вкладки слева направо.
    pub fn all() -> Vec<Self> {
        // Собираем вектор из пяти разделов.
        vec![
            // Раздел видео.
            Self::Video,
            // Раздел аудио.
            Self::Audio,
            // Раздел скорости.
            Self::Speed,
            // Раздел анимации.
            Self::Animation,
            // Раздел цветокоррекции.
            Self::Adjustment,
        ]
    }
    // Русская подпись вкладки.
    pub fn label(&self) -> &'static str {
        // Выбираем строку по варианту.
        match self {
            // Подпись видео.
            Self::Video => "Video",
            // Подпись аудио.
            Self::Audio => "Audio",
            // Подпись скорости.
            Self::Speed => "Speed",
            // Подпись анимации.
            Self::Animation => "Animation",
            // Подпись коррекции.
            Self::Adjustment => "Adjustment",
        }
    }
}

// Подвкладка раздела Видео в инспекторе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем подразделы свойств видео.
pub enum VideoSubtab {
    // Основные параметры: размер и позиция.
    Basic,
    // Вырезание фона.
    Cutout,
    // Маски формы.
    Mask,
    // Улучшение картинки.
    Enhance,
}

// Инструмент, которым пользователь действует на клипах таймлайна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineTool {
    // Обычный выбор и снятие выбора с клипа.
    Select,
    // Разрез активного клипа в позиции плейхеда.
    Split,
}

// Визуальный пресет появления выбранного клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationPreset {
    // Плавное появление.
    Fade,
    // Сдвиг из-за края кадра.
    Slide,
    // Увеличение из центра кадра.
    Zoom,
}

impl AnimationPreset {
    // Подпись, которую можно показать прямо на кнопке пресета.
    pub fn label(self) -> &'static str {
        // Выбираем короткое название по виду анимации.
        match self {
            // Подпись плавного появления.
            Self::Fade => "Fade",
            // Подпись сдвига.
            Self::Slide => "Slide",
            // Подпись масштаба.
            Self::Zoom => "Zoom",
        }
    }
}

// Реализация списка подвкладок видео.
impl VideoSubtab {
    // Возвращаем все подвкладки слева направо.
    pub fn all() -> Vec<Self> {
        // Собираем вектор из четырёх подразделов.
        vec![
            // Основное.
            Self::Basic,
            // Вырезание.
            Self::Cutout,
            // Маска.
            Self::Mask,
            // Улучшение.
            Self::Enhance,
        ]
    }
    // Русская подпись подвкладки.
    pub fn label(&self) -> &'static str {
        // Выбираем строку по варианту.
        match self {
            // Подпись основного.
            Self::Basic => "Basic",
            // Подпись вырезания.
            Self::Cutout => "Cutout",
            // Подпись маски.
            Self::Mask => "Mask",
            // Подпись улучшения.
            Self::Enhance => "Enhance",
        }
    }
}

// Единое состояние всего интерфейса.
#[derive(Debug, Clone)]
// Объявляем публичную структуру состояния.
pub struct UiState {
    // Выбранный раздел верхней полосы библиотеки.
    pub library_tab: LibraryTab,
    // Выбранный подраздел левой колонки библиотеки.
    pub library_section: LibrarySection,
    // Выбранная карточка библиотеки для рамки, может отсутствовать.
    pub selected_card: Option<usize>,
    // Число колонок сетки миниатюр: 1 или 2.
    pub grid_columns: usize,
    // Строка поиска в библиотеке.
    pub library_search: String,
    // Выбранный раздел правой панели.
    pub inspector_tab: InspectorTab,
    // Выбранная подвкладка раздела Видео.
    pub video_subtab: VideoSubtab,
    // Равномерный масштаб клипа (пропорции закрыты).
    pub uniform_scale: bool,
    // Название проекта из верхнего бара.
    pub project_name: String,
    // Идёт ли воспроизведение (пока только крутит плейхед-заглушку).
    pub is_playing: bool,
    // Время предыдущего кадра egui для расчёта реального шага воспроизведения.
    last_playback_instant: Option<f64>,
    // Позиция плейхеда в секундах.
    pub playhead_secs: f64,
    // Масштаб холста в процентах.
    pub preview_zoom: f32,
    // Пикселей на секунду на таймлайне (зум дорожек).
    pub pixels_per_second: f32,
    // Выделенный клип как пара (дорожка, клип), может отсутствовать.
    pub selected_clip: Option<(usize, usize)>,
    // Масштаб клипа в процентах из секции Видео.
    pub clip_scale: f32,
    // Позиция клипа по X.
    pub pos_x: f32,
    // Позиция клипа по Y.
    pub pos_y: f32,
    // Поворот клипа в градусах.
    pub rotation: f32,
    // Прозрачность клипа в процентах.
    pub opacity: f32,
    // Громкость клипа в процентах из секции Аудио.
    pub clip_volume: f32,
    // Скорость клипа множителем.
    pub clip_speed: f32,
    // Экспозиция цветокоррекции выбранного клипа.
    pub exposure: f32,
    // Насыщенность цветокоррекции выбранного клипа.
    pub saturation: f32,
    // Включено ли смешивание с нижними дорожками.
    pub blend: bool,
    // Включена ли стабилизация кадра.
    pub stabilize: bool,
    // Включено ли шумоподавление.
    pub denoise: bool,
    // Включён ли автоматический рефрейминг.
    pub auto_reframe: bool,
    // Активный пресет появления, если пользователь выбрал его.
    pub animation_preset: Option<AnimationPreset>,
    // Активный инструмент таймлайна.
    pub timeline_tool: TimelineTool,
    // Включено ли прилипание клипов к плейхеду и границам.
    pub snapping: bool,
    // Включено ли редактирование связанных дорожек.
    pub linked_tracks: bool,
    pub main_magnet: bool,
    pub preview_axis: bool,
    // Маркеры, явно созданные пользователем на линейке.
    pub markers_secs: Vec<f64>,
    // Последнее объяснение отклонённой команды монтажа для видимого UI-отклика.
    pub last_notice: Option<String>,
}

// Реализация начального состояния для первого кадра.
impl Default for UiState {
    // Возвращаем спокойные стартовые значения.
    fn default() -> Self {
        // Собираем структуру с нейтральными значениями.
        Self {
            // Стартуем с раздела медиа.
            library_tab: LibraryTab::Media,
            // Стартуем с локальных файлов.
            library_section:
                LibrarySection::Local,
            // Карточка изначально не выбрана.
            selected_card: None,
            // Сетка стартует с двух колонок.
            grid_columns: 3,
            // Поиск изначально пустой.
            library_search: String::new(),
            // Инспектор стартует с видео.
            inspector_tab: InspectorTab::Video,
            // Подвкладка видео стартует с основного.
            video_subtab: VideoSubtab::Basic,
            // Равномерный масштаб включён.
            uniform_scale: true,
            // Название проекта по умолчанию.
            project_name: String::from("Untitled"),
            // Воспроизведение выключено.
            is_playing: false,
            // До первого запуска времени кадра ещё нет.
            last_playback_instant: None,
            // Плейхед стоит на той же позиции, что и на референсе.
            playhead_secs: 50.5,
            // Масштаб холста 100 процентов (по размеру).
            preview_zoom: 100.0,
            // Зум таймлайна показывает около девяти минут на ширине окна.
            pixels_per_second: 2.0,
            // Выделяем первый клип первой дорожки для рамки.
            selected_clip: Some((2, 0)),
            // Масштаб клипа 100 процентов.
            clip_scale: 100.0,
            // Позиция X ноль.
            pos_x: 0.0,
            // Позиция Y ноль.
            pos_y: 0.0,
            // Поворот ноль градусов.
            rotation: 0.0,
            // Прозрачность 100 процентов.
            opacity: 100.0,
            // Громкость клипа 100 процентов.
            clip_volume: 100.0,
            // Скорость клипа обычная единица.
            clip_speed: 1.0,
            // Экспозиция стартует с нейтрального значения.
            exposure: 0.0,
            // Насыщенность стартует с нейтрального значения.
            saturation: 0.0,
            // Смешивание включено как на референсе.
            blend: true,
            // Остальные тяжёлые эффекты по умолчанию выключены.
            stabilize: false,
            // Шумоподавление по умолчанию выключено.
            denoise: false,
            // Автоперекадрирование по умолчанию выключено.
            auto_reframe: false,
            // До выбора анимация не назначена.
            animation_preset: None,
            // Стартуем с безопасного инструмента выбора.
            timeline_tool:
                TimelineTool::Select,
            // Магнит активен по умолчанию, как в desktop-редакторах.
            snapping: true,
            // Связанные дорожки включены по умолчанию.
            linked_tracks: true,
            main_magnet: true,
            preview_axis: true,
            // Маркеров в новом проекте нет.
            markers_secs: Vec::new(),
            // До первой команды у интерфейса нет служебного сообщения.
            last_notice: None,
        }
    }
}

// Реализация намеренных действий вместо прямого доступа к полям.
impl UiState {
    // Создать состояние и задать имя проекта без раскрытия служебных часов плеера.
    pub fn with_project_name(project_name: String) -> Self {
        // Собираем обычное состояние со всеми корректными transient-значениями.
        let mut state = Self::default();
        // Заменяем только заданное при создании имя проекта.
        state.project_name = project_name;
        // Возвращаем согласованное состояние интерфейса.
        state
    }
    // Выбрать раздел библиотеки осмысленным методом.
    pub fn select_library_tab(
        &mut self,
        tab: LibraryTab,
    ) {
        // Записываем новую вкладку в состояние.
        self.library_tab = tab;
        // Сбрасываем выбор карточки, сетка сменилась.
        self.selected_card = None;
    }
    // Выбрать подраздел левой колонки осмысленным методом.
    pub fn select_library_section(
        &mut self,
        section: LibrarySection,
    ) {
        // Записываем новый подраздел в состояние.
        self.library_section = section;
    }
    // Выбрать подвкладку видео осмысленным методом.
    pub fn select_video_subtab(
        &mut self, subtab: VideoSubtab
    ) {
        // Записываем новую подвкладку в состояние.
        self.video_subtab = subtab;
    }
    // Выбрать раздел инспектора осмысленным методом.
    pub fn select_inspector_tab(
        &mut self,
        tab: InspectorTab,
    ) {
        // Записываем новую вкладку инспектора.
        self.inspector_tab = tab;
    }
    // Выбрать карточку библиотеки по индексу в сетке.
    pub fn select_card(&mut self, index: usize) {
        // Запоминаем индекс карточки для рамки.
        self.selected_card = Some(index);
    }
    // Проверить, выбрана ли карточка с таким индексом.
    pub fn is_card_selected(&self, index: usize) -> bool {
        // Сравниваем с хранимым индексом.
        self.selected_card == Some(index)
    }
    // Переключить вид сетки между одной и двумя колонками.
    pub fn toggle_grid_view(&mut self) {
        // Меняем две колонки на одну и наоборот.
        self.grid_columns = if self.grid_columns == 1 { 3 } else { 1 };
    }
    // Установить плейхед в секунды с границами проекта.
    pub fn set_playhead(
        &mut self, seconds: f64, duration: f64
    ) {
        // Ограничиваем позицию от нуля до длительности проекта.
        self.playhead_secs = seconds.clamp(0.0, duration.max(0.0));
    }
    // Вписать весь проект в доступную ширину дорожек.
    pub fn fit_timeline(
        &mut self, width: f32, duration: f64
    ) {
        // Делим ширину на длительность для масштаба.
        let scale = (width / duration.max(0.1) as f32).clamp(0.5, 16.0);
        // Записываем масштаб с теми же пределами, что у зума.
        self.pixels_per_second = scale;
    }
    // Переключить воспроизведение и сбросить часы до следующего кадра.
    pub fn toggle_playback(&mut self) {
        // Инвертируем флаг воспроизведения.
        self.is_playing = !self.is_playing;
        // Первый кадр после паузы не должен добавлять время простоя.
        self.last_playback_instant = None;
    }
    // Продвинуть плейхед по абсолютному времени egui и вернуть необходимость перерисовки.
    pub fn tick_playback(
        &mut self,
        instant_secs: f64,
        duration: f64,
    ) -> bool {
        // При паузе очищаем часы, чтобы не накопить простой между запусками.
        if !self.is_playing {
            self.last_playback_instant = None;
            return false;
        }
        // Первый кадр только запоминает время, но не скачет вперёд.
        let Some(previous_instant) = self.last_playback_instant
        else {
            self.last_playback_instant = Some(instant_secs);
            return true;
        };
        // Сохраняем время текущего кадра до раннего выхода на конце медиа.
        self.last_playback_instant = Some(instant_secs);
        // Защищаем состояние от отрицательного шага при смене системных часов.
        let elapsed = (instant_secs - previous_instant).max(0.0);
        // Переводим плейхед на рассчитанную позицию с ограничением длиной медиа.
        self.set_playhead(self.playhead_secs + elapsed, duration);
        // Автоматически останавливаемся точно на последнем кадре.
        if self.playhead_secs >= duration.max(0.0) {
            self.is_playing = false;
            self.last_playback_instant = None;
            return false;
        }
        // Пока плеер активен, UI должен запросить следующий кадр.
        true
    }
    // Перейти на заданное число кадров вперёд или назад с частотой 30 fps.
    pub fn step_frames(
        &mut self, frame_count: i32, duration: f64
    ) {
        // Один кадр занимает одну тридцатую секунды.
        let step_secs = f64::from(frame_count) / 30.0;
        // Останавливаем воспроизведение: ручной seek имеет приоритет.
        self.is_playing = false;
        // Ставим позицию через единый метод с ограничением границ.
        self.set_playhead(self.playhead_secs + step_secs, duration);
    }
    // Установить активный инструмент таймлайна.
    pub fn select_timeline_tool(
        &mut self,
        tool: TimelineTool,
    ) {
        // Сохраняем инструмент до следующей команды пользователя.
        self.timeline_tool = tool;
    }
    // Переключить привязку клипов к важным позициям таймлайна.
    pub fn toggle_snapping(&mut self) {
        // Инвертируем только флаг, которым владеет UI.
        self.snapping = !self.snapping;
    }
    // Переключить режим редактирования связанных дорожек.
    pub fn toggle_linked_tracks(&mut self) {
        self.linked_tracks = !self.linked_tracks;
    }
    pub fn toggle_main_magnet(&mut self) {
        self.main_magnet = !self.main_magnet;
    }
    pub fn toggle_preview_axis(&mut self) {
        self.preview_axis = !self.preview_axis;
    }
    // Создать уникальный маркер на текущей позиции плейхеда.
    pub fn add_marker(&mut self) {
        // Не плодим идентичные маркеры при повторном клике.
        if self.marker_exists(self.playhead_secs) {
            return;
        }
        // Сохраняем позицию маркера для отрисовки на линейке.
        self.markers_secs.push(self.playhead_secs);
    }
    // Проверить, есть ли маркер в пределах одного кадра от переданной позиции.
    fn marker_exists(&self, position_secs: f64) -> bool {
        // Ищем маркер в пределах одного кадра при частоте 30 fps.
        self.markers_secs
            .iter()
            .any(|marker| (marker - position_secs).abs() < 1.0 / 30.0)
    }
    // Сбросить параметры выбранного клипа до нейтрального визуального состояния.
    pub fn reset_clip_style(&mut self) {
        // Возвращаем масштаб к исходному размеру.
        self.clip_scale = 100.0;
        // Возвращаем горизонтальную позицию в центр.
        self.pos_x = 0.0;
        // Возвращаем вертикальную позицию в центр.
        self.pos_y = 0.0;
        // Снимаем поворот.
        self.rotation = 0.0;
        // Возвращаем полную непрозрачность.
        self.opacity = 100.0;
        // Возвращаем нейтральную экспозицию.
        self.exposure = 0.0;
        // Возвращаем нейтральную насыщенность.
        self.saturation = 0.0;
        // Снимаем выбранный пресет анимации.
        self.animation_preset = None;
    }
    // Установить или снять повторно нажатый пресет анимации.
    pub fn toggle_animation_preset(
        &mut self, preset: AnimationPreset
    ) {
        // Повторный клик снимает тот же пресет, другой клик заменяет его.
        self.animation_preset = (self.animation_preset != Some(preset)).then_some(preset);
    }
    // Сохранить короткое понятное сообщение после успешной или отклонённой команды.
    pub fn notify(&mut self, text: impl Into<String>) {
        // Заменяем прошлое сообщение актуальным результатом последнего действия.
        self.last_notice = Some(text.into());
    }
    // Выделить клип по индексам дорожки и клипа.
    pub fn select_clip(&mut self, track: usize, clip: usize) {
        // Запоминаем пару индексов как выделение.
        self.selected_clip = Some((track, clip));
    }
    // Снять выделение с клипа.
    pub fn clear_selection(&mut self) {
        // Убираем выделение полностью.
        self.selected_clip = None;
    }
    // Проверить, выделен ли конкретный клип.
    pub fn is_clip_selected(&self, track: usize, clip: usize) -> bool {
        // Сравниваем с хранимой парой индексов.
        self.selected_clip == Some((track, clip))
    }
    // Приблизить таймлайн, увеличив пиксели на секунду.
    pub fn zoom_in_timeline(&mut self) {
        // Умножаем зум на 1.2 с верхним пределом рабочего диапазона.
        self.pixels_per_second = (self.pixels_per_second * 1.2).min(16.0);
    }
    // Отдалить таймлайн, уменьшив пиксели на секунду.
    pub fn zoom_out_timeline(&mut self) {
        // Делим зум на 1.2 с нижним пределом рабочего диапазона.
        self.pixels_per_second = (self.pixels_per_second / 1.2).max(0.5);
    }
    // Перевести секунды в строку времени ЧЧ:ММ:СС:Кадр.
    pub fn format_timecode(seconds: f64) -> String {
        // Отбрасываем дробную часть для целых секунд.
        let whole = seconds.max(0.0).floor() as u64;
        // Считаем часы делением на 3600.
        let hours = whole / 3600;
        // Считаем минуты из остатка.
        let minutes = (whole % 3600) / 60;
        // Считаем секунды из остатка минуты.
        let secs = whole % 60;
        // Считаем кадры из дробной части при 30 fps.
        let frames = ((seconds.max(0.0).fract() * 30.0).floor() as u64).min(29);
        // Собираем строку с ведущими нулями.
        format!("{:02}:{:02}:{:02}:{:02}", hours, minutes, secs, frames)
    }
    // Перевести секунды в короткую строку ММ:СС для тесных мест.
    pub fn format_timecode_short(seconds: f64) -> String {
        // Отбрасываем дробную часть для целых секунд.
        let whole = seconds.max(0.0).floor() as u64;
        // Считаем минуты делением на 60.
        let minutes = whole / 60;
        // Считаем секунды из остатка минуты.
        let secs = whole % 60;
        // Собираем короткую строку с ведущими нулями.
        format!("{:02}:{:02}", minutes, secs)
    }
}

// Тесты состояния: проверяем переходы, а не только поля.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля состояния.
    use super::*;
    // Проверяем переключение воспроизведения туда и обратно.
    #[test]
    // Тест тумблера воспроизведения.
    fn playback_toggles() {
        // Создаём состояние по умолчанию.
        let mut state = UiState::default();
        // Запоминаем стартовый флаг.
        let was = state.is_playing;
        // Переключаем один раз.
        state.toggle_playback();
        // Утверждаем, что флаг инвертировался.
        assert_eq!(state.is_playing, !was);
    }
    // Проверяем пользовательский путь play, автоматического движения и покадровой паузы.
    #[test]
    fn player_advances_playhead_and_steps_frames() {
        // Создаём состояние на позиции, совпадающей с демонстрационным роликом.
        let mut state = UiState::default();
        // Включаем воспроизведение через ту же команду, что использует кнопка Player.
        state.toggle_playback();
        // Первый кадр только запоминает часы UI.
        assert!(state.tick_playback(100.0, 184.0));
        // Второй кадр спустя половину секунды должен продвинуть позицию.
        assert!(state.tick_playback(100.5, 184.0));
        // Утверждаем синхронное продвижение плейхеда на полсекунды.
        assert!((state.playhead_secs - 51.0).abs() < f64::EPSILON);
        // Покадровая команда останавливает playback и делает точный один кадр шага.
        state.step_frames(1, 184.0);
        // Утверждаем остановку по явной ручной команде пользователя.
        assert!(!state.is_playing);
        // Утверждаем позицию на один кадр правее автоматического состояния.
        assert!((state.playhead_secs - (51.0 + 1.0 / 30.0)).abs() < f64::EPSILON);
    }
    // Проверяем выделение и снятие выделения клипа.
    #[test]
    // Тест выделения клипа.
    fn clip_selection_works() {
        // Создаём состояние по умолчанию.
        let mut state = UiState::default();
        // Выделяем клип 1 на дорожке 2.
        state.select_clip(2, 1);
        // Утверждаем, что метод проверки видит выделение.
        assert!(state.is_clip_selected(2, 1));
        // Снимаем выделение.
        state.clear_selection();
        // Утверждаем, что выделение пропало.
        assert!(!state.is_clip_selected(2, 1));
    }
    // Проверяем границы зума таймлайна.
    #[test]
    // Тест пределов приближения.
    fn zoom_stays_within_limits() {
        // Создаём состояние по умолчанию.
        let mut state = UiState::default();
        // Приближаем много раз подряд.
        for _ in 0..50 {
            // Каждый шаг увеличивает зум.
            state.zoom_in_timeline();
        }
        // Утверждаем верхний предел 16.
        assert!(state.pixels_per_second <= 16.0);
        // Отдаляем много раз подряд.
        for _ in 0..100 {
            // Каждый шаг уменьшает зум.
            state.zoom_out_timeline();
        }
        // Утверждаем нижний предел 0.5.
        assert!(state.pixels_per_second >= 0.5);
    }
    // Проверяем форматирование строки времени.
    #[test]
    // Тест строки времени.
    fn timecode_formats() {
        // Форматируем 4 секунды.
        let row = UiState::format_timecode(4.0);
        // Утверждаем точный формат.
        assert_eq!(row, "00:00:04:00");
    }
    // Проверяем выбор подраздела библиотеки.
    #[test]
    // Тест подраздела левой колонки.
    fn library_section_is_selected() {
        // Создаём состояние по умолчанию.
        let mut state = UiState::default();
        // Выбираем подраздел полки.
        state
            .select_library_section(LibrarySection::Library);
        // Утверждаем, что подраздел запомнился.
        assert_eq!(state.library_section, LibrarySection::Library);
    }
    // Проверяем выбор подвкладки видео.
    #[test]
    // Тест подвкладки инспектора.
    fn video_subtab_is_selected() {
        // Создаём состояние по умолчанию.
        let mut state = UiState::default();
        // Выбираем подвкладку маски.
        state.select_video_subtab(VideoSubtab::Mask);
        // Утверждаем, что подвкладка запомнилась.
        assert_eq!(state.video_subtab, VideoSubtab::Mask);
    }
    // Проверяем короткий формат строки времени.
    #[test]
    // Тест короткой строки для тесных мест.
    fn short_timecode_formats() {
        // Форматируем 65 секунд.
        let row =
            UiState::format_timecode_short(
                65.0,
            );
        // Утверждаем формат минуты и секунды.
        assert_eq!(row, "01:05");
    }
    // Проверяем выбор карточки библиотеки.
    #[test]
    // Тест рамки выбранной карточки.
    fn library_card_is_selected() {
        // Создаём состояние по умолчанию.
        let mut state = UiState::default();
        // Выбираем третью карточку.
        state.select_card(2);
        // Утверждаем, что проверка видит выбор.
        assert!(state.is_card_selected(2));
        // Утверждаем, что соседняя не выбрана.
        assert!(!state.is_card_selected(1));
    }
    // Проверяем переключение вида сетки туда и обратно.
    #[test]
    // Тест тумблера колонок сетки.
    fn grid_view_toggles() {
        // Создаём состояние по умолчанию.
        let mut state = UiState::default();
        // Запоминаем стартовое число колонок.
        let was = state.grid_columns;
        // Переключаем один раз.
        state.toggle_grid_view();
        // Утверждаем, что число колонок сменилось.
        assert_ne!(state.grid_columns, was);
        // Переключаем второй раз.
        state.toggle_grid_view();
        // Утверждаем возврат к стартовому значению.
        assert_eq!(state.grid_columns, was);
    }
    // Проверяем установку плейхеда с обрезкой по границам.
    #[test]
    // Тест клика по линейке времени.
    fn playhead_clamps_to_bounds() {
        // Создаём состояние по умолчанию.
        let mut state = UiState::default();
        // Ставим плейхед в середину проекта.
        state.set_playhead(30.0, 60.0);
        // Утверждаем точную позицию.
        assert_eq!(state.playhead_secs, 30.0);
        // Ставим плейхед за конец проекта.
        state.set_playhead(999.0, 60.0);
        // Утверждаем обрезку по длительности.
        assert_eq!(state.playhead_secs, 60.0);
        // Ставим плейхед до начала проекта.
        state.set_playhead(-5.0, 60.0);
        // Утверждаем обрезку по нулю.
        assert_eq!(state.playhead_secs, 0.0);
    }
    // Проверяем вписывание проекта в ширину.
    #[test]
    // Тест кнопки вписывания таймлайна.
    fn timeline_fits_width() {
        // Создаём состояние по умолчанию.
        let mut state = UiState::default();
        // Вписываем девятиминутный рабочий диапазон в 1200 пикселей.
        state.fit_timeline(1200.0, 540.0);
        // Утверждаем масштаб около двух пикселей на секунду.
        assert!((state.pixels_per_second - 1200.0 / 540.0).abs() < f32::EPSILON);
    }
}
