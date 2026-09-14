//! Вертикальная раскладка дорожек: где стоит каждая строка и что под курсором.
//!
//! Дорожки идут одна за другой без зазоров: зазор задавали бы интервалы раскладки, и высота
//! строки перестала бы совпадать с конфигом. Поэтому положение строки считается арифметикой,
//! а не измерением: верх содержимого прокрутки, дальше суммарная высота предыдущих дорожек.
//!
//! Такой счёт нужен перетаскиванию: пока клип тянут, панель должна знать, на какую дорожку
//! он попадёт, даже если строка ещё не нарисована. Здесь нет ни egui-виджетов, ни документа:
//! только высоты и координаты, поэтому правила проверяются тестами без окна.

// Импортируем границы по вертикали: строки дорожек выражаются ими.
use eframe::egui::Rangef;

// Импортируем конфиг: высоты дорожек берутся из него, а не из констант панели.
use crate::config::AppConfig;
// Импортируем дорожку и её вид.
use crate::model::project::{Track, TrackKind};

// Вертикальная раскладка дорожек внутри содержимого прокрутки.
#[derive(Debug, Clone, Copy)]
pub struct TrackRows<'a> {
    // Дорожки документа в порядке отображения.
    tracks: &'a [Track],
    // Конфиг с высотами дорожек.
    config: &'a AppConfig,
    // Верхняя координата содержимого прокрутки: с неё начинается первая дорожка.
    top: f32,
}

// Реализация раскладки: высоты, границы строк и поиск строки под курсором.
impl<'a> TrackRows<'a> {
    // Собираем раскладку по дорожкам документа.
    pub fn new(tracks: &'a [Track], config: &'a AppConfig, top: f32) -> Self {
        // Запоминаем всё, от чего считается вертикаль.
        Self {
            // Дорожки в порядке отображения.
            tracks,
            // Конфиг с высотами.
            config,
            // Верх содержимого прокрутки.
            top,
        }
    }

    // Отдаём высоту дорожки по её виду: узкие дорожки текста ниже видео и аудио.
    pub fn height_of(&self, track: &Track) -> f32 {
        // Разбираем вид дорожки.
        if track.is_narrow() {
            // Текстовые дорожки компактнее.
            self.config.layout.narrow_track_height
        } else {
            // Видео и аудио занимают полную высоту дорожки.
            self.config.layout.track_height
        }
    }

    // Считаем суммарную высоту всех дорожек: ею задаётся содержимое прокрутки.
    pub fn total_height(&self) -> f32 {
        // Складываем высоты всех дорожек.
        self.tracks.iter().map(|track| self.height_of(track)).sum()
    }

    // Отдаём вертикальные границы строки дорожки по её номеру.
    pub fn span(&self, index: usize) -> Option<Rangef> {
        // Дорожки с таким номером нет.
        let track = self.tracks.get(index)?;
        // Складываем высоты дорожек, стоящих выше.
        let above: f32 = self
            .tracks
            .iter()
            .take(index)
            .map(|track| self.height_of(track))
            .sum();
        // Верх строки считается от верха содержимого прокрутки.
        let top = self.top + above;
        // Возвращаем вертикальные границы строки.
        Some(Rangef::new(top, top + self.height_of(track)))
    }

    // Находим номер дорожки, на которую попадает координата по вертикали.
    pub fn index_at(&self, y: f32) -> Option<usize> {
        // Считаем накопленную высоту, пока не дойдём до нужной строки.
        let mut top = self.top;
        // Перебираем дорожки в порядке отображения.
        for (index, track) in self.tracks.iter().enumerate() {
            // Низ текущей строки.
            let bottom = top + self.height_of(track);
            // Попадание внутрь строки означает, что курсор стоит на этой дорожке.
            if y >= top && y < bottom {
                // Возвращаем номер найденной дорожки.
                return Some(index);
            }
            // Переходим к следующей строке.
            top = bottom;
        }
        // Координата выше первой строки или ниже последней: дорожки под ней нет.
        None
    }

    // Отдаём вид дорожки по её номеру.
    pub fn kind(&self, index: usize) -> Option<TrackKind> {
        // Вид нужен отрисовке предпросмотра: он выбирает цвет плашки.
        self.tracks.get(index).map(Track::kind)
    }
}

// Тесты раскладки: строки идут вплотную, а поиск строки под курсором видит границы.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля раскладки.
    use super::*;
    // Импортируем документ и его настройки: дорожки берутся из настоящего документа.
    use crate::model::project::Project;
    use crate::model::settings::ProjectSettings;

    // Документ с тремя дорожками: видео, текст и звук.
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
    fn rows_follow_each_other_without_gaps() {
        // Документ и конфиг теста.
        let project = three_tracks();
        let config = AppConfig::default();
        // Верх содержимого прокрутки задан числом: раскладка не зависит от окна.
        let rows = TrackRows::new(project.tracks(), &config, 100.0);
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
    }

    // Проверяем поиск дорожки под курсором и промах мимо списка.
    #[test]
    fn index_at_finds_the_row_and_misses_outside() {
        // Документ и конфиг теста.
        let project = three_tracks();
        let config = AppConfig::default();
        // Раскладка начинается с сотой точки.
        let rows = TrackRows::new(project.tracks(), &config, 100.0);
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
}
