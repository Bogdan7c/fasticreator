//! Вертикальная раскладка дорожек: где стоит каждая строка и что под курсором.
//!
//! Дорожки идут одна за другой без зазоров: зазор задавали бы интервалы раскладки, и высота
//! строки перестала бы совпадать с конфигом. Поэтому положение строки считается арифметикой,
//! а не измерением: верх содержимого прокрутки, дальше накопленная высота предыдущих дорожек.
//!
//! Накопленные высоты лежат в одном массиве (`offsets`), где `offsets[i]` — верх строки `i`,
//! а последний элемент — низ последней строки. Из него за O(log n) считается и место строки,
//! и строка под курсором, и список строк, попавших в видимую часть прокрутки. Это и есть
//! виртуализация: панель рисует столько дорожек, сколько видно, а не все дорожки документа,
//! поэтому проект на тысячу дорожек стоит панели столько же, сколько проект на двадцать.
//!
//! Такой счёт нужен ещё и перетаскиванию: пока клип тянут, панель должна знать, на какую
//! дорожку он попадёт, даже если строка ещё не нарисована. Здесь нет ни egui-виджетов,
//! ни документа: только высоты и координаты, поэтому правила проверяются тестами без окна.

// Импортируем границы по вертикали: строки дорожек выражаются ими.
use egui::Rangef;

// Импортируем конфиг: высоты дорожек берутся из него, а не из констант панели.
use crate::config::AppConfig;
// Импортируем дорожку: её вид выбирает высоту строки.
use crate::model::project::{Track, TrackKind};

// Отдаём высоту строки дорожки по её виду: узкие дорожки текста ниже видео и аудио.
pub fn row_height(track: &Track, config: &AppConfig) -> f32 {
    // Разбираем вид дорожки.
    if track.is_narrow() {
        // Текстовые дорожки компактнее.
        config.layout.narrow_track_height
    } else {
        // Видео и аудио занимают полную высоту дорожки.
        config.layout.track_height
    }
}

// Заполняем накопленные высоты строк: `offsets[i]` — верх строки `i` в координатах содержимого.
//
// Массив готовит тот, кто владеет прокруткой: буфер живёт у панели, а не у раскладки, потому
// что раскладка обязана оставаться дешёвой копией и не выделять память под себя.
///
/// Дорожка, для которой `is_hidden` отвечает «да», высоты не получает: место под курсором её обходит.
///
/// Высоту даёт дорожка из `before_drag`, документа до жеста. Узкая дорожка слоёв, с которой увели
/// последний слой, стала бы высокой прямо под рукой, и клип скакал бы между двумя строками.
pub fn fill_row_offsets(
    tracks: &[Track],
    before_drag: &[Track],
    config: &AppConfig,
    is_hidden: impl Fn(&Track) -> bool,
    offsets: &mut Vec<f32>,
) {
    // Переиспользуем буфер панели: содержимое прошлого кадра больше не нужно.
    offsets.clear();
    // Мест нужно на одно больше числа дорожек: у последней строки тоже есть низ.
    offsets.reserve(tracks.len() + 1);
    // Верх первой строки совпадает с верхом содержимого прокрутки.
    offsets.push(0.0);
    // Накапливаем высоту по порядку отображения дорожек.
    let mut accumulated = 0.0;
    for (row, track) in tracks.iter().enumerate() {
        // Следующая строка начинается ровно там, где кончилась предыдущая.
        if !is_hidden(track) {
            let before = before_drag.get(row);
            let known = before.filter(|before| before.id() == track.id());
            accumulated += row_height(known.unwrap_or(track), config);
        }
        offsets.push(accumulated);
    }
}

/// Раздвигает строки: под дорожкой `index` появляется место высотой `height` для полосок
/// выделенного клипа.
pub fn make_room(offsets: &mut [f32], index: usize, height: f32) {
    for offset in offsets.iter_mut().skip(index + 1) {
        *offset += height;
    }
}

/// Строка таймлайна под указателем.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowUnderPointer {
    Track(usize),
    AboveAll,
    BelowAll,
}

// Вертикальная раскладка дорожек внутри содержимого прокрутки.
//
// Копия раскладки ничего не владеет: и дорожки, и накопленные высоты живут у вызывающего кода.
#[derive(Debug, Clone, Copy)]
pub struct TrackRows<'a> {
    // Дорожки документа в порядке отображения.
    tracks: &'a [Track],
    // Верхняя координата содержимого прокрутки: с неё начинается первая дорожка.
    top: f32,
    // Накопленные высоты строк в координатах содержимого прокрутки.
    offsets: &'a [f32],
    /// Место под одной из дорожек, которое уже добавил [`make_room`]: её номер и высота.
    room: Option<(usize, f32)>,
}

// Реализация раскладки: высоты, границы строк, видимые строки и поиск строки под курсором.
impl<'a> TrackRows<'a> {
    // Собираем раскладку по дорожкам документа и готовым накопленным высотам.
    pub fn new(
        // Дорожки документа в порядке отображения.
        tracks: &'a [Track],
        // Верх содержимого прокрутки в экранных координатах.
        top: f32,
        // Накопленные высоты строк, подготовленные [`fill_row_offsets`].
        offsets: &'a [f32],
    ) -> Self {
        // Запоминаем всё, от чего считается вертикаль.
        Self {
            // Дорожки в порядке отображения.
            tracks,
            // Верх содержимого прокрутки.
            top,
            // Накопленные высоты строк.
            offsets,
            room: None,
        }
    }

    /// Говорит, под какой дорожкой строки раздвинуты: клипы туда не заходят.
    pub const fn with_room(mut self, index: usize, height: f32) -> Self {
        self.room = Some((index, height));
        self
    }

    /// Раздвинутое место под дорожкой.
    pub fn room(&self) -> Option<Rangef> {
        let (index, height) = self.room?;
        let top = self.span(index)?.max;
        Some(Rangef::new(top, top + height))
    }

    // Считаем суммарную высоту всех дорожек: ею задаётся содержимое прокрутки.
    pub fn total_height(&self) -> f32 {
        // Низ последней строки и есть высота содержимого.
        self.offsets.last().copied().unwrap_or(0.0)
    }

    // Отдаём вертикальные границы строки дорожки по её номеру.
    pub fn span(&self, index: usize) -> Option<Rangef> {
        // Верх строки берётся из накопленных высот: складывать предыдущие строки не нужно.
        let top = *self.offsets.get(index)?;
        // Низ строки — следующий элемент массива.
        let mut bottom = *self.offsets.get(index + 1)?;
        if let Some((_, height)) = self.room.filter(|(row, _)| *row == index) {
            bottom -= height;
        }
        // Переводим координаты содержимого в экранные.
        Some(Rangef::new(self.top + top, self.top + bottom))
    }

    /// Что под указателем, включая пустое место над верхней дорожкой и под нижней:
    /// туда уводят клип, чтобы завести ему новую дорожку.
    pub fn row_under(&self, y: f32) -> RowUnderPointer {
        match self.index_at(y) {
            Some(index) => RowUnderPointer::Track(index),
            None if y < self.top => RowUnderPointer::AboveAll,
            None => RowUnderPointer::BelowAll,
        }
    }

    // Находим номер дорожки, на которую попадает координата по вертикали.
    pub fn index_at(&self, y: f32) -> Option<usize> {
        // Переводим экранную координату в координаты содержимого прокрутки.
        let content = y - self.top;
        // Строка — та, чей верх не выше координаты; граница строк принадлежит следующей дорожке.
        let index = self
            .offsets
            .partition_point(|offset| *offset <= content)
            .checked_sub(1)?;
        // Координата ниже последней строки: дорожки под ней нет.
        if index >= self.tracks.len() {
            // Ниже содержимого дорожек не бывает.
            return None;
        }
        // Возвращаем номер найденной дорожки.
        Some(index)
    }

    // Отдаём номера строк, попавших в видимую часть прокрутки: остальные не рисуются.
    //
    // `viewport` приходит от прокрутки в координатах содержимого, а не в экранных: прокрутка
    // не знает про экранный верх панели.
    pub fn visible_rows(&self, viewport: Rangef) -> core::ops::Range<usize> {
        // Число дорожек: границей служит оно, а не длина буфера высот.
        let count = self.tracks.len();
        // Первая видимая строка — та, что пересекает верхнюю границу вида. Строка выше уже ушла.
        let first = self
            .offsets
            .partition_point(|offset| *offset < viewport.min)
            .saturating_sub(1)
            .min(count);
        // Строка, начинающаяся ниже вида, уже не рисуется; она и все следующие отсекаются.
        let end = self
            .offsets
            .partition_point(|offset| *offset <= viewport.max)
            .min(count);
        // Пустой вид не должен давать перевёрнутый диапазон.
        first..end.max(first)
    }

    // Отдаём вид дорожки по её номеру.
    pub fn kind(&self, index: usize) -> Option<TrackKind> {
        // Вид нужен отрисовке предпросмотра: он выбирает цвет плашки.
        self.tracks.get(index).map(Track::kind)
    }
}

// Тесты раскладки: строки идут вплотную, поиск строки видит границы, вид строк отсекается
// по видимой части прокрутки.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля раскладки.
    use super::*;
    use crate::test_support::DirectEdits;
    // Импортируем документ и его настройки: дорожки берутся из настоящего документа.
    use crate::model::project::Project;
    use crate::model::settings::ProjectSettings;

    // Документ с тремя дорожками: видео, текст и звук.
    const fn all_shown(_: &Track) -> bool {
        false
    }

    fn three_tracks() -> Project {
        // Документ с настройками по умолчанию.
        let mut project = Project::new(ProjectSettings::default());
        // Видеодорожка идёт первой.
        project.add_track(TrackKind::Video, "V1");
        // Текстовая дорожка узкая.
        project.add_track(TrackKind::Text, "T1");
        // Звуковая дорожка замыкает список.
        project.add_track(TrackKind::Audio, "A1");
        // Возвращаем готовый документ.
        project
    }

    // Проверяем, что строки идут вплотную и высота каждой берётся из конфига.
    #[test]
    fn room_under_a_track_moves_the_rows_below_and_not_the_track() {
        let project = three_tracks();
        let config = AppConfig::default();
        let mut offsets = Vec::new();
        fill_row_offsets(
            project.tracks(),
            project.tracks(),
            &config,
            all_shown,
            &mut offsets,
        );
        let plain = TrackRows::new(project.tracks(), 10.0, &offsets);
        let spans = [0, 1, 2].map(|row| plain.span(row).unwrap());
        let total = plain.total_height();
        let mut moved = offsets.clone();
        make_room(&mut moved, 1, 30.0);
        let rows = TrackRows::new(project.tracks(), 10.0, &moved).with_room(1, 30.0);
        assert_eq!(rows.span(0), Some(spans[0]));
        assert_eq!(rows.span(1), Some(spans[1]));
        assert_eq!(rows.span(2).unwrap().min, spans[2].min + 30.0);
        let room = Rangef::new(spans[1].max, spans[1].max + 30.0);
        assert_eq!(rows.room(), Some(room));
        assert_eq!(rows.total_height(), total + 30.0);
        // Клип, брошенный на полоски, ложится на дорожку над ними.
        assert_eq!(rows.index_at(room.center()), Some(1));
    }

    #[test]
    fn rows_follow_each_other_without_gaps() {
        // Документ и конфиг теста.
        let project = three_tracks();
        let config = AppConfig::default();
        // Накопленные высоты строк считаются из документа.
        let mut offsets = Vec::new();
        fill_row_offsets(
            project.tracks(),
            project.tracks(),
            &config,
            all_shown,
            &mut offsets,
        );
        // Верх содержимого прокрутки задан числом: раскладка не зависит от окна.
        let rows = TrackRows::new(project.tracks(), 100.0, &offsets);
        // Первая строка начинается от верха содержимого.
        assert_eq!(
            rows.span(0),
            Some(Rangef::new(100.0, 100.0 + config.layout.track_height))
        );
        // Вторая строка идёт вплотную за первой и короче: это текстовая дорожка.
        let second = rows.span(1).expect("вторая дорожка существует");
        assert_eq!(second.min, 100.0 + config.layout.track_height);
        assert_eq!(second.span(), config.layout.narrow_track_height);
        // Третья строка начинается ровно там, где кончилась вторая.
        let third = rows.span(2).expect("третья дорожка существует");
        assert_eq!(third.min, second.max);
        // Суммарная высота равна низу последней строки минус верх содержимого.
        assert_eq!(rows.total_height(), third.max - 100.0);
        // Высоты строк монотонны: на этом стоит двоичный поиск по ним.
        assert!(offsets.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    // Проверяем поиск дорожки под курсором и промах мимо списка.
    #[test]
    fn index_at_finds_the_row_and_misses_outside() {
        // Документ и конфиг теста.
        let project = three_tracks();
        let config = AppConfig::default();
        // Накопленные высоты строк считаются из документа.
        let mut offsets = Vec::new();
        fill_row_offsets(
            project.tracks(),
            project.tracks(),
            &config,
            all_shown,
            &mut offsets,
        );
        // Раскладка начинается с сотой точки.
        let rows = TrackRows::new(project.tracks(), 100.0, &offsets);
        // Верх первой строки принадлежит первой дорожке.
        assert_eq!(rows.index_at(100.0), Some(0));
        // Середина первой строки — тоже первая дорожка.
        assert_eq!(
            rows.index_at(100.0 + config.layout.track_height / 2.0),
            Some(0)
        );
        // Ровно на границе строк начинает вторая дорожка.
        assert_eq!(rows.index_at(100.0 + config.layout.track_height), Some(1));
        // Выше содержимого дорожки нет.
        assert_eq!(rows.index_at(99.0), None);
        // Ниже последней строки дорожки тоже нет.
        let bottom = 100.0 + rows.total_height();
        assert_eq!(rows.index_at(bottom), None);
    }

    // Проверяем, что список видимых строк зависит от прокрутки, а не от числа дорожек.
    #[test]
    fn visible_rows_are_limited_by_viewport() {
        // Документ с тремя дорожками: две полные и одна узкая.
        let project = three_tracks();
        let config = AppConfig::default();
        // Накопленные высоты строк.
        let mut offsets = Vec::new();
        fill_row_offsets(
            project.tracks(),
            project.tracks(),
            &config,
            all_shown,
            &mut offsets,
        );
        // Раскладка начинается с нуля: видимая часть тоже задаётся в координатах содержимого.
        let rows = TrackRows::new(project.tracks(), 0.0, &offsets);
        // Высокий вид показывает все строки.
        let all = Rangef::new(0.0, rows.total_height());
        assert_eq!(rows.visible_rows(all), 0..3);
        // Вид высотой в одну дорожку показывает первую строку и задевает вторую.
        let first_row = Rangef::new(0.0, config.layout.track_height);
        assert_eq!(rows.visible_rows(first_row), 0..2);
        // Прокрутка вниз: верхние строки больше не рисуются.
        let scrolled = Rangef::new(config.layout.track_height, config.layout.track_height + 1.0);
        assert_eq!(rows.visible_rows(scrolled), 0..2);
        // Вид ниже содержимого не рисует ничего.
        let below = Rangef::new(rows.total_height() + 10.0, rows.total_height() + 50.0);
        assert_eq!(rows.visible_rows(below), 3..3);
        // Пустой документ не даёт ни одной видимой строки.
        let empty = Project::new(ProjectSettings::default());
        let mut empty_offsets = Vec::new();
        fill_row_offsets(
            empty.tracks(),
            empty.tracks(),
            &config,
            all_shown,
            &mut empty_offsets,
        );
        let empty_rows = TrackRows::new(empty.tracks(), 0.0, &empty_offsets);
        assert_eq!(empty_rows.visible_rows(Rangef::new(0.0, 500.0)), 0..0);
        assert_eq!(empty_rows.total_height(), 0.0);
        assert_eq!(empty_rows.span(0), None);
    }

    // Проверяем, что буфер высот переиспользуется: панель не выделяет его заново каждый кадр.
    #[test]
    fn offsets_buffer_is_reused() {
        // Документ и конфиг теста.
        let project = three_tracks();
        let config = AppConfig::default();
        // Буфер заполняется дважды: состав строк между кадрами не меняется.
        let mut offsets = Vec::new();
        fill_row_offsets(
            project.tracks(),
            project.tracks(),
            &config,
            all_shown,
            &mut offsets,
        );
        // Запоминаем выделенную ёмкость после первого заполнения.
        let capacity = offsets.capacity();
        // Второе заполнение не должно менять ни числа элементов, ни ёмкости.
        fill_row_offsets(
            project.tracks(),
            project.tracks(),
            &config,
            all_shown,
            &mut offsets,
        );
        assert_eq!(offsets.len(), project.tracks().len() + 1);
        assert_eq!(offsets.capacity(), capacity);
        // Первый элемент всегда ноль: он задаёт верх содержимого прокрутки.
        assert_eq!(offsets.first().copied(), Some(0.0));
    }

    /// Свёрнутая дорожка места не занимает, и рука на неё не попадает.
    #[test]
    fn a_hidden_row_takes_no_place() {
        let project = three_tracks();
        let config = AppConfig::default();
        let mut offsets = Vec::new();
        let is_title = |track: &Track| track.kind() == TrackKind::Text;
        fill_row_offsets(
            project.tracks(),
            project.tracks(),
            &config,
            is_title,
            &mut offsets,
        );
        let rows = TrackRows::new(project.tracks(), 0.0, &offsets);
        assert_eq!(rows.total_height(), 2.0 * config.layout.track_height);
        assert_eq!(rows.index_at(config.layout.track_height), Some(2));
        assert_eq!(rows.span(1).map(Rangef::span), Some(0.0));
    }
}
