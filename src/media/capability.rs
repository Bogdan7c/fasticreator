//! Возможности медиасервиса: что исполнитель умеет и почему остальное недоступно.
//! Возможности объявляет исполнитель, а не интерфейс: панель показывает названную причину,
//! а не догадывается, почему кнопка не работает.

// Раздел работы медиасервиса: тот же набор, что у видов запроса.
// Таблицы вида «раздел → значение» адресуются номером раздела, а не строкой имени.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaFeature {
    // Разбор источника: длительность, потоки, пригодность материала.
    SourceAnalysis,
    // Миниатюры источника на заданном времени.
    Thumbnails,
    // Форма волны звука по диапазону источника.
    Waveform,
    // Длительные задачи: анализ, автосубтитры и экспорт.
    LongTasks,
}

// Нумерация разделов: ей пользуется только тестовый исполнитель для таблиц «раздел → значение».
#[cfg(test)]
impl MediaFeature {
    // Число разделов: размер таблиц.
    pub const COUNT: usize = 4;

    // Номер раздела совпадает с порядком в перечислении.
    pub const fn index(self) -> usize {
        match self {
            Self::SourceAnalysis => 0,
            Self::Thumbnails => 1,
            Self::Waveform => 2,
            Self::LongTasks => 3,
        }
    }
}

// Причина недоступности раздела: интерфейс объясняет ей отказ, а не молчаливым запретом.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnavailableReason {
    // Раздел требует настоящего медиадвижка, который пока не подключён.
    EngineMissing,
    // Раздел не реализован в этом исполнителе.
    NotImplemented,
}

// Возможность раздела: доступен он или нет, и почему.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    // Раздел доступен: запросы этого вида исполнитель принимает.
    Supported,
    // Раздел недоступен: причина обязательна, иначе интерфейс не сможет её объяснить.
    Unsupported(UnavailableReason),
}

// Реализация чтения возможности.
impl Capability {
    // Проверяем доступность раздела.
    pub const fn is_supported(self) -> bool {
        // Доступен только явно поддержанный раздел.
        matches!(self, Self::Supported)
    }
}

// Возможности исполнителя: по одной возможности на каждый раздел работы.
// Объявленные возможности не украшение: служба отказывает в запросе недоступного раздела.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaCapabilities {
    // Разбор источника.
    source_analysis: Capability,
    // Миниатюры.
    thumbnails: Capability,
    // Форма волны.
    waveform: Capability,
    // Длительные задачи.
    long_tasks: Capability,
}

// Реализация сборки и чтения таблицы возможностей.
impl MediaCapabilities {
    // Все разделы доступны: так объявляет себя исполнитель, который умеет всё заявленное.
    pub const fn all_supported() -> Self {
        // Каждый раздел получает доступную возможность.
        Self {
            // Разбор источника.
            source_analysis: Capability::Supported,
            // Миниатюры.
            thumbnails: Capability::Supported,
            // Форма волны.
            waveform: Capability::Supported,
            // Длительные задачи.
            long_tasks: Capability::Supported,
        }
    }

    // Читаем возможность раздела.
    pub const fn of(&self, feature: MediaFeature) -> Capability {
        // Разбираем раздел по видам: каждый смотрит на своё поле.
        match feature {
            // Разбор источника.
            MediaFeature::SourceAnalysis => self.source_analysis,
            // Миниатюры.
            MediaFeature::Thumbnails => self.thumbnails,
            // Форма волны.
            MediaFeature::Waveform => self.waveform,
            // Длительные задачи.
            MediaFeature::LongTasks => self.long_tasks,
        }
    }

    // Объявляем возможность одного раздела, не меняя остальные.
    // Так сценарий мока и настоящий исполнитель называют недоступное с причиной.
    pub fn with(self, feature: MediaFeature, capability: Capability) -> Self {
        // Копируем таблицу и подменяем одно поле: остальные возможности остаются прежними.
        match feature {
            // Разбор источника.
            MediaFeature::SourceAnalysis => Self {
                source_analysis: capability,
                ..self
            },
            // Миниатюры.
            MediaFeature::Thumbnails => Self {
                thumbnails: capability,
                ..self
            },
            // Форма волны.
            MediaFeature::Waveform => Self {
                waveform: capability,
                ..self
            },
            // Длительные задачи.
            MediaFeature::LongTasks => Self {
                long_tasks: capability,
                ..self
            },
        }
    }
}
