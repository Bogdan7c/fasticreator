//! Устойчивые идентификаторы документа.
//! Идентификатор не зависит от позиции объекта в векторе: перестановка дорожек и клипов,
//! разрез, удаление и сохранение проекта не меняют уже выданные значения.

// Объявляем тип идентификатора вместе с его смыслом.
macro_rules! document_id {
    // Принимаем имя типа и описание, которое попадёт в документацию.
    ($name:ident, $what:literal) => {
        #[doc = concat!("Устойчивый идентификатор: ", $what)]
        #[doc = ""]
        #[doc = "Новое значение выдаёт только владелец документа (`IdAllocator` внутри `Project`)."]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(u64);

        // Реализация доступа к выданному значению.
        impl $name {
            // Отдаём числовое значение: нужно отладке, тестам и будущему формату проекта.
            #[allow(dead_code)]
            // Не все виды идентификаторов читаются в интерфейсе сегодня, но значение обязано быть доступно.
            pub const fn value(self) -> u64 {
                // Возвращаем сохранённое число без изменений.
                self.0
            }

            /// Идентификатор из уже выданного числа: его вернули файл, движок или помощник.
            /// Сочинять новые так нельзя: занятость номера знает только документ.
            pub const fn from_value(value: u64) -> Self {
                // Запоминаем значение как есть: проверку уникальности держит IdAllocator.
                Self(value)
            }
        }
    };
}

// Объявляем идентификатор клипа: экземпляра содержимого на таймлайне.
document_id!(ClipId, "клип на таймлайне");
// Объявляем идентификатор дорожки: полосы таймлайна со своим набором клипов.
document_id!(TrackId, "дорожка таймлайна");
// Объявляем идентификатор медиаисточника: файла или иного источника содержимого.
document_id!(MediaId, "медиаисточник документа");
// Объявляем идентификатор маркера: отмеченной точки на общей линейке времени.
document_id!(MarkerId, "маркер линейки таймлайна");
// Объявляем идентификатор связи клипов: группы экземпляров одного материала.
//
// Связь — это не дорожка и не близость на таймлайне: видео и его звук лежат на разных дорожках
// и всё равно обязаны двигаться вместе. Поэтому связь адресуется собственным значением,
// а не «соседним клипом на другой дорожке».
document_id!(LinkGroupId, "связь клипов одного материала");
// Объявляем identifier одного effect instance в стеке клипа.
document_id!(EffectId, "экземпляр эффекта клипа");
document_id!(FolderId, "папка правок клипа");
document_id!(ShareId, "правка, общая для нескольких клипов");
document_id!(MaskId, "маска клипа или эффекта");
// Объявляем identifier перехода на границе двух клипов.
document_id!(TransitionId, "переход на границе клипов");
document_id!(
    MotionId,
    "движение клипа: появление, уход или то, что идёт всё время"
);
document_id!(CompoundId, "составной клип: монтаж внутри монтажа");
document_id!(ObjectId, "предмет, отслеженный в файле");
document_id!(TableId, "таблица проекта");

// Вид объекта документа: нужен там, где идентификатор пришёл извне документа.
// Файл проекта называет вид явно, потому что один счётчик выдаёт номера всем видам сразу.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdKind {
    // Идентификатор медиаисточника.
    MediaSource,
    // Идентификатор дорожки.
    Track,
    // Идентификатор клипа.
    Clip,
    // Идентификатор маркера линейки.
    Marker,
    // Идентификатор связи клипов: файл проекта называет его отдельным видом.
    LinkGroup,
    // Идентификатор конкретного instance effect: порядок стека не служит его адресом.
    Effect,
    EffectFolder,
    SharedEffect,
    Mask,
    // Идентификатор перехода между конкретными клипами.
    Transition,
    Motion,
    Compound,
    TrackedObject,
    Table,
}

// Первое выданное значение: ноль оставляем свободным, чтобы он не был настоящим идентификатором.
const FIRST_ID: u64 = 1;

// Выдаёт идентификаторы всем видам объектов документа и хранится вместе с документом.
// Один счётчик на все виды гарантирует, что значения не повторяются и не зависят от позиции в векторе.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdAllocator {
    // Следующее значение, которое будет выдано.
    next_value: u64,
}

// Свежий счётчик начинает выдачу с первого значения.
impl Default for IdAllocator {
    // Возвращаем счётчик, готовый к первой выдаче.
    fn default() -> Self {
        // Начинаем с единицы: ноль никогда не станет идентификатором.
        Self {
            next_value: FIRST_ID,
        }
    }
}

// Реализация выдачи идентификаторов по видам объектов.
impl IdAllocator {
    /// Номер, который будет выдан следующим: он и все после него свободны.
    pub(crate) const fn next(&self) -> u64 {
        self.next_value
    }

    /// Счётчик, который не выдаст ничего, что уже выдал любой из двоих.
    #[must_use]
    pub(crate) fn max(self, other: Self) -> Self {
        if self.next_value < other.next_value {
            other
        } else {
            self
        }
    }

    // Выдаём идентификатор клипа.
    pub(crate) fn clip(&mut self) -> ClipId {
        // Заворачиваем очередное значение в тип клипа.
        ClipId::from_value(self.take())
    }

    // Выдаём идентификатор дорожки.
    pub(crate) fn track(&mut self) -> TrackId {
        // Заворачиваем очередное значение в тип дорожки.
        TrackId::from_value(self.take())
    }

    // Выдаём идентификатор медиаисточника.
    pub(crate) fn media(&mut self) -> MediaId {
        // Заворачиваем очередное значение в тип источника.
        MediaId::from_value(self.take())
    }

    // Выдаём идентификатор маркера линейки.
    pub(crate) fn marker(&mut self) -> MarkerId {
        // Заворачиваем очередное значение в тип маркера.
        MarkerId::from_value(self.take())
    }

    // Выдаём идентификатор связи клипов.
    pub(crate) fn group(&mut self) -> LinkGroupId {
        // Заворачиваем очередное значение в тип связи: номера не повторяются между видами.
        LinkGroupId::from_value(self.take())
    }

    // Выдаём идентификатор instance effect.
    pub(crate) fn effect(&mut self) -> EffectId {
        EffectId::from_value(self.take())
    }

    pub(crate) fn folder(&mut self) -> FolderId {
        FolderId::from_value(self.take())
    }

    pub(crate) fn share(&mut self) -> ShareId {
        ShareId::from_value(self.take())
    }

    pub(crate) fn mask(&mut self) -> MaskId {
        MaskId::from_value(self.take())
    }

    pub(crate) fn motion(&mut self) -> MotionId {
        MotionId::from_value(self.take())
    }

    // Выдаём идентификатор перехода.
    pub(crate) fn transition(&mut self) -> TransitionId {
        TransitionId::from_value(self.take())
    }

    pub(crate) fn compound(&mut self) -> CompoundId {
        CompoundId::from_value(self.take())
    }

    pub(crate) fn table(&mut self) -> TableId {
        TableId::from_value(self.take())
    }

    pub(crate) fn object(&mut self) -> ObjectId {
        ObjectId::from_value(self.take())
    }

    // Продолжаем выдачу после самого большого идентификатора уже собранного документа.
    // Так документ, прочитанный из файла, получает новые номера, не повторяя прежние.
    pub(crate) fn after(highest_issued: Option<u64>) -> Option<Self> {
        // Считаем следующее значение в зависимости от того, были ли в документе объекты.
        let next_value = match highest_issued {
            // Следующее значение идёт сразу за самым большим выданным.
            // Исчерпание u64 здесь означает, что свободных номеров больше нет.
            Some(value) => value.checked_add(1)?,
            // Документ без объектов начинает выдачу с первого значения.
            None => FIRST_ID,
        };
        // Собираем счётчик, продолжающий нумерацию прочитанного документа.
        Some(Self { next_value })
    }

    // Забираем очередное значение из счётчика.
    #[expect(
        clippy::expect_used,
        reason = "счётчик u64 правками не исчерпать, а молчать о повторе номера нельзя"
    )]
    fn take(&mut self) -> u64 {
        // Запоминаем значение, которое выдаём прямо сейчас.
        let value = self.next_value;
        // Сдвигаем счётчик вперёд: выданное значение больше не повторится.
        self.next_value = value
            // Проверяем переполнение, чтобы идентификаторы не начали повторяться.
            .checked_add(1)
            // Исчерпание u64 недостижимо на практике, но молчать об этом нельзя.
            .expect("счётчик идентификаторов документа исчерпан");
        // Возвращаем выданное значение.
        value
    }
}

// Тесты идентификаторов: устойчивость значений и различие видов.
#[cfg(test)]
// Модуль тестов собирается только для cargo test.
mod tests {
    // Импортируем всё из родительского модуля идентификаторов.
    use super::*;

    // Проверяем, что выданные идентификаторы не повторяются.
    #[test]
    // Тест уникальности значений.
    fn allocator_never_repeats_values() {
        // Создаём свежий счётчик документа.
        let mut ids = IdAllocator::default();
        // Выдаём по паре идентификаторов каждого вида.
        let first_clip = ids.clip();
        let second_clip = ids.clip();
        let track = ids.track();
        let media = ids.media();
        // Утверждаем, что два клипа получили разные значения.
        assert_ne!(first_clip, second_clip);
        // Утверждаем, что значения разных видов тоже не совпадают.
        assert_ne!(first_clip.value(), track.value());
        assert_ne!(track.value(), media.value());
        // Утверждаем, что каждое выданное значение отличается от нуля.
        assert_ne!(first_clip.value(), 0);
        assert_ne!(media.value(), 0);
    }

    // Проверяем, что перестановка объектов не меняет выданные идентификаторы.
    #[test]
    // Тест независимости идентификатора от порядка.
    fn identifiers_survive_reordering() {
        // Создаём счётчик и выдаём значения по порядку.
        let mut allocator = IdAllocator::default();
        // Запоминаем идентификаторы двух клипов.
        let first = allocator.clip();
        // Второй клип получает следующее значение.
        let second = allocator.clip();
        // Копия идентификатора равна оригиналу: значение не зависит от места в векторе.
        let copied = first;
        // Утверждаем равенство копии и оригинала.
        assert_eq!(copied, first);
        // Утверждаем, что значения различаются и не переиспользуются.
        assert_ne!(first, second);
        // Утверждаем, что первое значение осталось прежним после выдачи второго.
        assert_eq!(first.value(), FIRST_ID);
    }
}
