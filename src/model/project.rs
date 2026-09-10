//! Проект и таймлайн: типы дорожек и клипов как чистые данные.
//! Никакого egui здесь нет, только то, что потом отдаст бэкенд.

// Тип дорожки: чем она является по смыслу монтажа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем виды дорожек нейтральными именами.
pub enum TrackKind {
    // Основная видеодорожка с миниатюрами.
    Video,
    // Узкая дорожка подписей и заголовков.
    Text,
    // Аудиодорожка с волной.
    Audio,
}

// Клип: один прямоугольник на таймлайне.
#[derive(Debug, Clone)]
// Объявляем публичную структуру клипа.
pub struct Clip {
    // Человекочитаемое имя, например "Клип 1".
    pub name: String,
    // Начало клипа на таймлайне в секундах.
    pub start_secs: f64,
    // Длительность клипа в секундах.
    pub duration_secs: f64,
}

// Ошибка команды монтажа с причиной, которую UI может обработать без догадок.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipOpError {
    // Дорожки с переданным индексом больше нет.
    TrackNotFound,
    // Клип с переданным индексом больше нет.
    ClipNotFound,
    // Заблокированную дорожку нельзя менять командами таймлайна.
    TrackLocked,
    // Плейхед находится за пределами клипа и разрезать нечего.
    SplitPointOutsideClip,
}

// Реализация удобного конструктора для клипа.
impl Clip {
    // Создаём клип по имени, началу и длительности.
    pub fn new(
        name: &str, start_secs: f64, duration_secs: f64
    ) -> Self {
        // Собираем структуру, выделение хранится отдельно в UI-состоянии.
        Self {
            // Копируем имя в owned-строку.
            name: name.to_string(),
            // Сохраняем начало без изменений.
            start_secs,
            // Сохраняем длительность без изменений.
            duration_secs,
        }
    }
    // Конец клипа: начало плюс длительность.
    pub fn end_secs(&self) -> f64 {
        // Складываем начало и безопасную длительность.
        self.start_secs + self.safe_duration()
    }
    // Внутренний доступ к длительности с защитой от отрицательных значений.
    fn safe_duration(&self) -> f64 {
        // Если длительность отрицательная, считаем её нулевой.
        self.duration_secs.max(0.0)
    }
}

// Дорожка: заголовок слева плюс список клипов справа.
#[derive(Debug, Clone)]
// Объявляем публичную структуру дорожки.
pub struct Track {
    // Тип дорожки определяет высоту и цвет.
    pub kind: TrackKind,
    // Подпись дорожки, например "В1" или "А1".
    pub name: String,
    // Клипы на этой дорожке слева направо.
    pub clips: Vec<Clip>,
    // Видна ли дорожка (глаз в заголовке).
    pub visible: bool,
    // Заблокирована ли дорожка (замок в заголовке).
    pub locked: bool,
    // Приглушена ли дорожка (только для аудио).
    pub muted: bool,
}

// Реализация конструктора для дорожки.
impl Track {
    // Создаём пустую дорожку заданного типа и имени.
    pub fn new(kind: TrackKind, name: &str) -> Self {
        // Собираем структуру с пустым списком клипов.
        Self {
            // Сохраняем тип дорожки.
            kind,
            // Копируем имя в owned-строку.
            name: name.to_string(),
            // Начинаем с пустого списка клипов.
            clips: Vec::new(),
            // Новая дорожка видима по умолчанию.
            visible: true,
            // Новая дорожка не заблокирована.
            locked: false,
            // Новая дорожка не приглушена.
            muted: false,
        }
    }
    // Проверяем, узкая ли это дорожка (текст или эффект).
    pub fn is_narrow(&self) -> bool {
        // Текстовые дорожки компактнее видео и аудио.
        self.kind == TrackKind::Text
    }
}

// Проект: весь таймлайн как список дорожек сверху вниз.
#[derive(Debug, Clone)]
// Объявляем публичную структуру проекта.
pub struct Project {
    // Дорожки в порядке отображения сверху вниз.
    pub tracks: Vec<Track>,
    // Полная длительность проекта в секундах для линейки.
    pub duration_secs: f64,
}

// Реализация конструкторов проекта.
impl Project {
    // Создаём пустой проект заданной длительности.
    #[allow(dead_code)]
    // Разрешаем неиспользование: конструктор нужен будущему бэкенду.
    pub fn empty(duration_secs: f64) -> Self {
        // Собираем структуру без дорожек.
        Self {
            // Начинаем с пустого списка дорожек.
            tracks: Vec::new(),
            // Сохраняем длительность для линейки времени.
            duration_secs,
        }
    }
    // Создаём демонстрационный проект с фейковыми клипами.
    pub fn demo() -> Self {
        let caption = Track::new(TrackKind::Text, "");
        let effect = Track::new(TrackKind::Text, "");
        let mut video = Track::new(TrackKind::Video, "Cover");
        video.clips.push(Clip::new(
            "Charlie Puth & Selena Gomez - We Don't Talk Anymore [Official Live Performance].mp4",
            0.0,
            184.0,
        ));
        let mut audio = Track::new(TrackKind::Audio, "");
        audio.clips.push(Clip::new(
            "[Non Copyrighted Music] @JoakimKarud - Great Days [R&B].mp3",
            0.0,
            184.0,
        ));
        Self {
            tracks: vec![caption, effect, video, audio],
            // Линейка показывает девятиминутный рабочий диапазон референса.
            duration_secs: 540.0,
        }
    }
    // Считаем общее число клипов во всех дорожках.
    pub fn clip_count(&self) -> usize {
        // Суммируем длины списков клипов по дорожкам.
        self.tracks.iter().map(|track| track.clips.len()).sum()
    }
    // Вернуть длину первого медиа-клипа, если в проекте есть что воспроизводить.
    pub fn active_media_duration(&self) -> Option<f64> {
        // Находим первую видеодорожку без привязки к её позиции в списке.
        self.tracks
            .iter()
            .find(|track| track.kind == TrackKind::Video)
            // Берём первый клип найденной видеодорожки.
            .and_then(|track| track.clips.first())
            // Возвращаем безопасную ненулевую длительность клипа.
            .map(Clip::safe_duration)
            // Не выдаём несуществующее или нулевое медиа за доступное для плеера.
            .filter(|duration| *duration > 0.0)
    }
    // Переключить видимость дорожки через её владельца-модель.
    pub fn toggle_track_visibility(
        &mut self,
        track_index: usize,
    ) -> Result<(), ClipOpError> {
        // Находим дорожку, иначе сообщаем точную причину отказа.
        let Some(track) = self.tracks.get_mut(track_index) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Инвертируем флаг видимости найденной дорожки.
        track.visible = !track.visible;
        // Явно подтверждаем успешное изменение.
        Ok(())
    }
    // Переключить блокировку дорожки через её владельца-модель.
    pub fn toggle_track_lock(
        &mut self,
        track_index: usize,
    ) -> Result<(), ClipOpError> {
        // Находим дорожку, иначе сообщаем точную причину отказа.
        let Some(track) = self.tracks.get_mut(track_index) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Инвертируем флаг блокировки найденной дорожки.
        track.locked = !track.locked;
        // Явно подтверждаем успешное изменение.
        Ok(())
    }
    // Переключить приглушение аудиодорожки через её владельца-модель.
    pub fn toggle_track_mute(
        &mut self,
        track_index: usize,
    ) -> Result<(), ClipOpError> {
        // Находим дорожку, иначе сообщаем точную причину отказа.
        let Some(track) = self.tracks.get_mut(track_index) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Инвертируем флаг приглушения найденной дорожки.
        track.muted = !track.muted;
        // Явно подтверждаем успешное изменение.
        Ok(())
    }
    // Удалить выбранный клип, если дорожка существует и не заблокирована.
    pub fn delete_clip(
        &mut self,
        track_index: usize,
        clip_index: usize,
    ) -> Result<Clip, ClipOpError> {
        // Находим дорожку, иначе сообщаем точную причину отказа.
        let Some(track) = self.tracks.get_mut(track_index) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Не даём изменить клипы на заблокированной дорожке.
        if track.locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Проверяем границу вектора до удаления, чтобы не паниковать.
        if clip_index >= track.clips.len() {
            return Err(ClipOpError::ClipNotFound);
        }
        // Удаляем и возвращаем именно тот клип, который выбрал пользователь.
        Ok(track.clips.remove(clip_index))
    }
    // Разрезать клип в позиции плейхеда и вернуть индекс правой части.
    pub fn split_clip(
        &mut self,
        track_index: usize,
        clip_index: usize,
        position_secs: f64,
    ) -> Result<usize, ClipOpError> {
        // Находим дорожку, иначе сообщаем точную причину отказа.
        let Some(track) = self.tracks.get_mut(track_index) else {
            return Err(ClipOpError::TrackNotFound);
        };
        // Не даём изменить клипы на заблокированной дорожке.
        if track.locked {
            return Err(ClipOpError::TrackLocked);
        }
        // Находим клип, иначе сообщаем точную причину отказа.
        let Some(source_clip) = track.clips.get(clip_index)
        else {
            return Err(ClipOpError::ClipNotFound);
        };
        // Копируем нужные поля до изменения вектора, чтобы не держать заимствование.
        let clip_name = source_clip.name.clone();
        // Запоминаем начало исходной части.
        let original_start = source_clip.start_secs;
        // Запоминаем конец исходной части.
        let original_end = source_clip.end_secs();
        // Нельзя резать точно по границе: обе части должны содержать хотя бы кадр.
        if position_secs <= original_start || position_secs >= original_end
        {
            return Err(ClipOpError::SplitPointOutsideClip);
        }
        // Создаём правую часть до изменения левой, сохраняя имя и конец клипа.
        let right_clip =
            Clip::new(&clip_name, position_secs, original_end - position_secs);
        // Укорачиваем левую часть ровно до позиции разреза.
        track.clips[clip_index].duration_secs =
            position_secs - original_start;
        // Вставляем правую часть рядом с левой, сохраняя порядок на таймлайне.
        let right_index = clip_index + 1;
        track.clips.insert(right_index, right_clip);
        // Возвращаем индекс новой части, чтобы UI мог выделить её.
        Ok(right_index)
    }
}

// Тесты модели: проверяем демо-проект и границы клипов.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля проекта.
    use super::*;
    // Проверяем, что демо соответствует единственной дорожке референса.
    #[test]
    // Тест полноты демонстрационного проекта.
    fn demo_has_four_tracks_and_source_clip() {
        // Строим демо-проект.
        let project = Project::demo();
        // Утверждаем число дорожек.
        assert_eq!(project.tracks.len(), 4);
        assert_eq!(project.clip_count(), 2);
    }
    // Проверяем, что конец клипа считается как начало плюс длительность.
    #[test]
    // Тест арифметики границ клипа.
    fn clip_end_is_start_plus_duration() {
        // Создаём клип с 2 секунд длиной 3 секунды.
        let clip = Clip::new("Check", 2.0, 3.0);
        // Утверждаем, что конец равен 5 секундам.
        assert_eq!(clip.end_secs(), 5.0);
    }
    // Проверяем, что узкими считаются только текст и эффект.
    #[test]
    // Тест классификации узких дорожек.
    fn only_text_tracks_are_narrow() {
        // Создаём текстовую дорожку.
        let text = Track::new(TrackKind::Text, "T1");
        // Утверждаем, что текст узкий.
        assert!(text.is_narrow());
        // Создаём видеодорожку.
        let video = Track::new(TrackKind::Video, "V1");
        // Утверждаем, что видео не узкое.
        assert!(!video.is_narrow());
    }
    // Проверяем, что пустой проект создаётся без дорожек.
    #[test]
    // Тест конструктора пустого проекта для будущего бэкенда.
    fn empty_project_has_no_tracks() {
        // Создаём пустой проект на 30 секунд.
        let project = Project::empty(30.0);
        // Утверждаем отсутствие дорожек.
        assert!(project.tracks.is_empty());
        // Утверждаем сохранённую длительность.
        assert_eq!(project.duration_secs, 30.0);
    }
    // Проверяем, что отрицательная длительность клипа гасится в ноль.
    #[test]
    // Тест защиты от отрицательной длительности.
    fn negative_duration_clamps_to_zero() {
        // Создаём клип с отрицательной длительностью.
        let clip = Clip::new("Broken", 5.0, -3.0);
        // Утверждаем, что конец равен началу.
        assert_eq!(clip.end_secs(), 5.0);
    }
    // Проверяем полный пользовательский сценарий разреза и удаления клипа.
    #[test]
    fn user_splits_then_deletes_right_half() {
        // Собираем видимый пользователю исходный таймлайн.
        let mut project = Project::demo();
        // Разрезаем ролик посередине, как это делает кнопка Split.
        let right_index = project.split_clip(2, 0, 50.5).unwrap();
        assert_eq!(project.tracks[2].clips.len(), 2);
        let removed = project.delete_clip(2, right_index).unwrap();
        assert_eq!(removed.start_secs, 50.5);
        assert_eq!(project.tracks[2].clips.len(), 1);
    }
    // Проверяем, что блокировка не даёт сломать содержимое дорожки.
    #[test]
    fn locked_track_rejects_clip_edits() {
        // Создаём демо-проект с исходным роликом.
        let mut project = Project::demo();
        // Блокируем видимую дорожку пользователя.
        project.toggle_track_lock(2).unwrap();
        let error = project.delete_clip(2, 0).unwrap_err();
        assert_eq!(error, ClipOpError::TrackLocked);
        assert_eq!(project.clip_count(), 2);
    }
}
