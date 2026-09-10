//! Медиаисточники документа: файлы, из которых берут материал клипы.
//! Источник живёт в документе отдельно от клипа: один файл может дать много клипов,
//! а клип хранит только ссылку на источник по устойчивому `MediaId`.

// Импортируем причину отказа модели: источник тоже валидируется.
use crate::model::error::ModelError;
// Импортируем устойчивый идентификатор источника.
use crate::model::ids::MediaId;
// Импортируем точное время: длительность источника — это время документа.
use crate::model::time::Time;

// Вид содержимого источника: определяет, что можно делать с материалом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
// Перечисляем виды источников нейтральными именами.
pub enum MediaKind {
    // Видеофайл: у него есть собственные кадры и длительность.
    Video,
    // Звуковой файл: у него есть собственная длительность.
    Audio,
}

// Медиаисточник: файл и его собственные данные, которые не зависят от монтажа.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaSource {
    // Устойчивый идентификатор источника внутри документа.
    id: MediaId,
    // Имя источника для библиотеки и подписей.
    name: String,
    // Вид содержимого источника.
    kind: MediaKind,
    // Длительность источника: сколько материала в нём есть вообще.
    duration: Time,
}

// Реализация создания и чтения источника.
impl MediaSource {
    // Создаём источник с проверкой имени и длительности.
    pub fn new(
        // Идентификатор, выданный владельцем документа.
        id: MediaId,
        // Имя источника для интерфейса.
        name: &str,
        // Вид содержимого: видео или звук.
        kind: MediaKind,
        // Полная длительность источника.
        duration: Time,
    ) -> Result<Self, ModelError> {
        // Пустое имя нельзя показать в библиотеке: отказываем честно.
        if name.trim().is_empty() {
            return Err(ModelError::EmptyMediaName);
        }
        // Источник без длительности не содержит материала.
        if duration.ticks() <= 0 {
            return Err(ModelError::ZeroMediaDuration);
        }
        // Собираем проверенный источник: вид содержимого сохраняем вместе с материалом.
        Ok(Self {
            // Идентификатор пришёл от владельца документа.
            id,
            // Имя копируем в owned-строку.
            name: name.to_string(),
            // Вид содержимого определяет дальнейшую работу с материалом.
            kind,
            // Длительность источника сохраняем как точное время.
            duration,
        })
    }

    // Отдаём идентификатор источника.
    pub const fn id(&self) -> MediaId {
        // Возвращаем идентификатор, выданный документом.
        self.id
    }

    // Отдаём длительность источника: это длительность источника, а не длина клипа.
    pub const fn duration(&self) -> Time {
        // Возвращаем полное время материала.
        self.duration
    }

    // Отдаём вид содержимого источника.
    pub const fn kind(&self) -> MediaKind {
        // Вид материала решает, на какую дорожку имеет право встать клип.
        self.kind
    }
}

// Реестр источников документа: владеет источниками и следит за уникальностью идентификаторов.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaLibrary {
    // Источники в порядке добавления: порядок не влияет на адресацию, она идёт по идентификатору.
    sources: Vec<MediaSource>,
}

// Реализация наполнения и поиска по реестру.
impl MediaLibrary {
    // Добавляем источник, не допуская повторного идентификатора.
    pub fn add(&mut self, source: MediaSource) -> Result<(), ModelError> {
        // Повторный идентификатор сломал бы адресацию клипов на источник.
        if self.get(source.id()).is_some() {
            return Err(ModelError::DuplicateMediaId);
        }
        // Кладём источник в конец списка.
        self.sources.push(source);
        // Явно подтверждаем успешное добавление.
        Ok(())
    }

    // Находим источник по идентификатору.
    pub fn get(&self, id: MediaId) -> Option<&MediaSource> {
        // Линейный поиск достаточен: реестр небольшой, а порядок добавления сохраняется.
        self.sources.iter().find(|source| source.id() == id)
    }
}

// Тесты медиаисточников: валидация и уникальность идентификаторов.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля источников.
    use super::*;
    // Импортируем счётчик идентификаторов документа.
    use crate::model::ids::IdAllocator;

    // Проверяем, что источник с пустым именем или нулевой длительностью отклоняется.
    #[test]
    // Тест валидации источника.
    fn invalid_sources_are_rejected() {
        // Создаём счётчик идентификаторов.
        let mut ids = IdAllocator::default();
        // Собираем корректную длительность для проверок.
        let duration = Time::try_from_secs_f64(4.0).unwrap();
        // Пустое имя не описывает источник.
        assert_eq!(
            MediaSource::new(ids.media(), "   ", MediaKind::Video, duration),
            Err(ModelError::EmptyMediaName)
        );
        // Нулевая длительность не описывает материал.
        assert_eq!(
            MediaSource::new(ids.media(), "clip.mp4", MediaKind::Video, Time::ZERO),
            Err(ModelError::ZeroMediaDuration)
        );
    }

    // Проверяем, что реестр не принимает источник с занятым идентификатором.
    #[test]
    // Тест уникальности идентификаторов источников.
    fn duplicate_source_id_is_rejected() {
        // Создаём счётчик и один идентификатор.
        let mut ids = IdAllocator::default();
        // Запоминаем идентификатор первого источника.
        let media_id = ids.media();
        // Готовим длительность для обоих источников.
        let duration = Time::try_from_secs_f64(4.0).unwrap();
        // Создаём реестр источников.
        let mut library = MediaLibrary::default();
        // Первый источник добавляется успешно.
        let first = MediaSource::new(media_id, "first.mp4", MediaKind::Video, duration).unwrap();
        assert_eq!(library.add(first), Ok(()));
        // Второй источник с тем же идентификатором отклоняется.
        let second = MediaSource::new(media_id, "second.mp4", MediaKind::Audio, duration).unwrap();
        assert_eq!(library.add(second), Err(ModelError::DuplicateMediaId));
        // В реестре остался ровно один источник.
        assert!(library.get(media_id).is_some());
    }
}
