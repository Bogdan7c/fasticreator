//! Результат команды: ревизия документа и структурированное описание изменения.
//!
//! Описание изменения — не текст для пользователя, а данные: по нему слой интерфейса решает,
//! что сделать с выделением, а будущая история правок поймёт, что менять при отмене.

// Импортируем устойчивые идентификаторы: описание называет объекты, которых коснулось изменение.
use crate::model::drawing::DrawingUpdate;
use crate::model::ids::{
    ClipId, CompoundId, LinkGroupId, MarkerId, MaskId, MediaId, NoteId, ObjectId, TableId, TrackId,
    TransitionId,
};
use crate::model::{copies::ZoneNumber, pins::PinNumber, simulation::ForceNumber};
// Импортируем край клипа: обрезка описывает, какой край сдвинулся.
use crate::model::{
    difference::{DocumentObject, ObjectChange, Touched},
    project::{ClipEdge, FoldedPicture, LostOnUnfold, Place, Project},
};
use std::{
    collections::HashSet,
    fmt,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

// Версия документа: растёт только тогда, когда документ действительно изменился.
// Ревизия нужна превью и статистике сохранения: по ней видно, актуален ли чужой расчёт.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocumentRevision(u64);

// Реализация чтения и роста ревизии.
impl DocumentRevision {
    // Ревизия свежего документа: до первой правки ничего не менялось.
    pub const INITIAL: Self = Self(0);

    /// Версия с этим числом: клиент назвал ту, что видел. Была ли такая, скажет [`super::EditorController::standpoint`].
    pub const fn numbered(value: u64) -> Self {
        Self(value)
    }

    /// Число, которым версию называют клиенту.
    pub const fn value(self) -> u64 {
        self.0
    }

    #[cfg(test)]
    pub(super) const fn advanced(self) -> Self {
        Self(self.0 + 1)
    }
}

/// Счёт версий. Он один на весь проект: у веток проекта номера версий не повторяются, поэтому названная клиентом версия
/// всегда одна и та же, в какой бы ветке её ни искали.
#[derive(Debug, Clone)]
pub(super) struct Revisions(Arc<AtomicU64>);

impl Default for Revisions {
    fn default() -> Self {
        Self::after(DocumentRevision::INITIAL)
    }
}

impl Revisions {
    /// Счёт, в котором версия `first` уже занята стоящим документом.
    pub(super) fn after(first: DocumentRevision) -> Self {
        Self(Arc::new(AtomicU64::new(first.value() + 1)))
    }

    /// Следующая версия: документ изменился. Дойти до конца u64 правками нельзя: при миллионе правок в секунду на это уйдёт
    /// больше полумиллиона лет.
    pub(super) fn next(&self) -> DocumentRevision {
        DocumentRevision(self.0.fetch_add(1, Ordering::Relaxed))
    }
}

// Структурированное описание того, что изменилось в документе.
#[derive(Debug, Clone, PartialEq)]
pub enum DocumentChange {
    // Документ не изменился: команда подтвердила уже действующее значение.
    Unchanged,
    // На дорожке появился клип.
    ClipInserted {
        // Дорожка, на которую встал клип.
        track: TrackId,
        // Идентификатор нового клипа.
        clip: ClipId,
    },
    /// Клипы удалены: интерфейс убирает их из выделения.
    ClipsDeleted {
        clips: Vec<ClipId>,
    },
    /// Изменились края или положение нескольких клипов сразу.
    ClipsRearranged,
    /// Клипы пошли в другую сторону.
    ClipsReversed,
    /// Вставлен стоп-кадр: интерфейс выделяет его.
    FrameFrozen {
        clip: ClipId,
    },
    /// Клипы включены или выключены.
    ClipsEnabledChanged,
    ClipPinsChanged {
        clip: ClipId,
    },
    /// Новая булавка: её сразу и держат.
    PinAdded {
        clip: ClipId,
        pin: PinNumber,
    },
    ClipCopiesChanged {
        clip: ClipId,
    },
    /// Новая зона копий: интерфейс открывает её ручки.
    ZoneAdded {
        clip: ClipId,
        zone: ZoneNumber,
    },
    ClipParticlesChanged {
        clip: ClipId,
    },
    /// Новая сила частиц: интерфейс открывает её ручки.
    ForceAdded {
        clip: ClipId,
        force: ForceNumber,
    },
    ClipPhysicsChanged {
        clip: ClipId,
    },
    ClipFadesChanged,
    ClipMotionsChanged,
    ClipVolumeChanged,
    /// Субтитры из речи встали вместо прежних.
    CaptionsPlaced,
    /// С дорожки убрано то, что занимало место под другой клип.
    SpotCleared,
    /// Все субтитры из речи сменили вид.
    CaptionsRestyled,
    /// Исправлен текст речи.
    SpeechFixed,
    /// В файле отслежен новый предмет.
    ObjectTracked {
        object: ObjectId,
    },
    /// Изменился предмет или привязка к нему.
    TrackingChanged,
    TableAdded {
        table: TableId,
    },
    TableChanged,
    /// Инструмент стал другим: имя, ручка или сам звук.
    InstrumentChanged,
    /// Изменились ноты, имя или длина паттерна. Названы новые ноты.
    PatternChanged {
        added: Vec<NoteId>,
    },
    /// Клип играет другое.
    PerformanceChanged {
        clip: ClipId,
    },
    /// Сменился темп, размер или лад.
    MusicChanged,
    ChartAdded {
        compound: CompoundId,
    },
    ChartChanged,
    /// Набирают слова вокруг чисел диаграммы.
    ChartWordsTyped,
    /// Клипы переняли вид скопированного.
    AttributesPasted,
    // Клипы разрезаны: правые половины получили новые идентификаторы.
    /// Клипы собраны в составной: интерфейс выделяет его.
    CompoundFolded {
        clips: Vec<ClipId>,
        picture: FoldedPicture,
    },
    /// Составной клип разобран. `lost` — то, что было назначено ему самому и пропало.
    CompoundBrokenApart {
        clips: Vec<ClipId>,
        lost: Vec<LostOnUnfold>,
    },
    /// Клипы собраны в группу: интерфейс выделяет её.
    ClipsGrouped {
        group: ClipId,
    },
    GroupReleased {
        clips: Vec<ClipId>,
    },
    /// Сменился родитель клипа или то, что облегает плашка.
    FamilyChanged,
    CompoundDetached,
    /// Шаблон встал в монтаж.
    TemplatePlaced {
        clips: Vec<ClipId>,
    },
    /// Графика приняла новое издание своего шаблона.
    TemplateUpdated,
    /// Графика помнит, в какой шаблон её сохранили.
    TemplateMarked,
    CompoundRenamed,
    CompoundRemoved {
        compound: CompoundId,
    },
    /// В библиотеке появилась графика из файла.
    DrawingAdded {
        compound: CompoundId,
    },
    /// Графика стала такой, как её файл.
    DrawingUpdated {
        compound: CompoundId,
        update: DrawingUpdate,
    },
    DrawingFollowed,
    /// Появление и уход графики поставили по-другому.
    GraphicEndsChanged,
    /// У графики появился, переименован или убран вид.
    LooksChanged,
    /// Поменялись форматы кадра или то, как в них стоят клипы.
    FormatsChanged,
    /// Появился новый формат кадра: его и показывают.
    FormatAdded {
        format: property::Id,
    },
    /// Появился новый вид графики: его и открывают.
    LookAdded {
        look: property::Id,
    },
    ClipsSplit {
        rights: Vec<ClipId>,
    },
    // Вставлен модельный clipboard: UI выделяет именно свежие IDs, а не исходные клипы.
    ClipsPasted {
        clips: Vec<ClipId>,
    },
    // Клип переехал: сменились дорожка, время или и то и другое.
    ClipMoved {
        // Идентификатор переехавшего клипа.
        clip: ClipId,
        // Дорожка, на которой клип оказался.
        to_track: TrackId,
    },
    // Край клипа обрезан.
    ClipTrimmed {
        // Идентификатор обрезанного клипа.
        clip: ClipId,
        // Какой край сдвинулся.
        edge: ClipEdge,
    },
    // Изменилась скорость клипа.
    ClipSpeedChanged {
        // Идентификатор клипа.
        clip: ClipId,
    },
    // Изменился внешний вид клипа.
    ClipStyleChanged {
        // Идентификатор клипа.
        clip: ClipId,
    },
    // Изменилась keyframe-дорожка клипа: preview должен пересчитать snapshot по ревизии.
    ClipKeyframesChanged {
        clip: ClipId,
    },
    /// Набирают формулу ручки.
    FormulaTyped {
        clip: ClipId,
    },
    // Изменился собственный текст текстового клипа.
    ClipTextChanged {
        // Идентификатор клипа.
        clip: ClipId,
    },
    // Изменился минимальный style текста, но content/range/transform не были затронуты.
    ClipTextStyleChanged {
        clip: ClipId,
    },
    /// Изменилась фигура: вид, цвет или размер.
    ClipShapeChanged {
        clip: ClipId,
    },
    /// Изменился список ручек, которые графика показывает снаружи.
    OutsideListChanged {
        compound: CompoundId,
    },
    // Изменился ordered stack effects/filters одного клипа.
    ClipEffectsChanged {
        clip: ClipId,
    },
    /// Эффект обновлён во всём проекте.
    EffectUpdated,
    /// Новая маска: интерфейс сразу открывает её для правки.
    MaskAdded {
        clip: ClipId,
        mask: MaskId,
    },
    ClipMasksChanged {
        clip: ClipId,
    },
    // На конкретной границе появился transition.
    TransitionAdded {
        transition: TransitionId,
    },
    // Изменилась длительность перехода.
    TransitionChanged {
        transition: TransitionId,
    },
    // Переход удалён явно или вследствие удаления одного boundary-клипа.
    TransitionRemoved {
        transition: TransitionId,
    },
    // Изменилось состояние дорожки.
    TrackStateChanged {
        // Идентификатор дорожки.
        track: TrackId,
    },
    // В документе появилась новая дорожка.
    TrackInserted {
        // Идентификатор новой дорожки: интерфейс рисует её сразу.
        track: TrackId,
    },
    // В документе появился медиаисточник.
    MediaSourceAdded {
        // Идентификатор нового источника: библиотека сразу адресует им карточку.
        media: MediaId,
    },
    // Медиаисточник ушёл из документа.
    MediaSourceRemoved {
        // Идентификатор удалённого источника.
        media: MediaId,
        // Клипы, которые ушли вместе с ним: сегодня их не бывает, но описание честное.
        clips: Vec<ClipId>,
    },
    // Путь конкретного source изменён, а его ID и клипы остались теми же.
    MediaSourceRelinked {
        // Источник, который теперь указывает на новый файл.
        media: MediaId,
    },
    /// Файл под прежним путём теперь другой.
    MediaSourceRenewed {
        media: MediaId,
    },
    /// Узнали, какое содержимое у файла, который никто не менял.
    MediaSourceRecognized {
        media: MediaId,
    },
    /// Файлам назначен профиль цвета.
    SourceColorSet {
        sources: Vec<MediaId>,
    },
    // Заменены настройки проекта.
    SettingsChanged,
    /// Проект взял размер и частоту кадров у первого видео монтажа.
    ProjectMatchedToClip,
    // На линейке появился маркер.
    MarkerAdded {
        // Идентификатор нового маркера.
        marker: MarkerId,
    },
    // Маркер сдвинулся по линейке.
    MarkerMoved {
        // Идентификатор сдвинутого маркера.
        marker: MarkerId,
    },
    // Маркер снят с линейки.
    MarkerDeleted {
        // Идентификатор удалённого маркера.
        marker: MarkerId,
    },
    // У маркера появилась или сменилась подпись.
    MarkerRenamed {
        // Идентификатор маркера.
        marker: MarkerId,
    },
    // Клипы связаны в одну группу.
    ClipsLinked {
        // Метка группы: интерфейс подсвечивает связанные клипы одним цветом.
        group: LinkGroupId,
    },
    // Связь снята с клипов.
    ClipsUnlinked {
        // Клипы, у которых снята связь.
        clips: Vec<ClipId>,
    },
    /// Принята работа из другой ветки.
    WorkAccepted,
    /// Владелец отменил работу другого клиента.
    WorkReverted,
    // Группа применилась целиком: части идут в порядке команд.
    Group(Vec<DocumentChange>),
}

// Реализация чтения описания изменения.
impl DocumentChange {
    /// Набор текста: буквы одной правки складываются в одну запись истории.
    pub(super) fn is_typing(&self) -> bool {
        match self {
            Self::ClipTextChanged { .. } | Self::ChartWordsTyped | Self::FormulaTyped { .. } => {
                true
            }
            Self::Group(parts) => !parts.is_empty() && parts.iter().all(Self::is_typing),
            _ => false,
        }
    }

    /// Клипы, которые правка и должна была поставить в монтаж, по порядку: главный последний. Половин клипа,
    /// разрезанного по дороге, здесь нет.
    pub fn placed_clips(&self) -> Vec<ClipId> {
        match self {
            Self::ClipInserted { clip, .. } | Self::FrameFrozen { clip } => vec![*clip],
            Self::ClipsPasted { clips } | Self::TemplatePlaced { clips } => clips.clone(),
            Self::Group(parts) => parts.iter().flat_map(Self::placed_clips).collect(),
            _ => Vec::new(),
        }
    }

    // Проверяем, остался ли документ прежним.
    pub fn is_unchanged(&self) -> bool {
        // Сравниваем с единственным вариантом, который ничего не меняет.
        matches!(self, Self::Unchanged)
    }

    // Собираем описание группы: пустые части отбрасываются, одна часть остаётся собой.
    pub(super) fn group(changes: Vec<DocumentChange>) -> Self {
        // Оставляем только части, которые действительно что-то изменили.
        let mut meaningful = changes.into_iter().filter(|change| !change.is_unchanged());
        // Разбираем оставшиеся части по их числу.
        match (meaningful.next(), meaningful.next()) {
            // Ни одна часть ничего не изменила: группа — no-op.
            (None, _) => Self::Unchanged,
            // Единственная настоящая правка описывается собой, без лишней обёртки.
            (Some(only), None) => only,
            // Несколько правок остаются группой в порядке команд.
            (Some(first), Some(second)) => {
                // Собираем список частей, сохраняя порядок применения.
                let mut parts = vec![first, second];
                // Добавляем оставшиеся части группы.
                parts.extend(meaningful);
                // Возвращаем описание группы.
                Self::Group(parts)
            }
        }
    }
}

/// Результат применённой правки: где она сделана, как называется и чем отличаются документы до и после неё.
#[derive(Clone, PartialEq)]
pub struct CommandOutcome {
    revision: DocumentRevision,
    /// Где правка сделана: туда возвращается тот, кто её отменил.
    place: Place,
    change: DocumentChange,
    past: Box<Past>,
}

/// Что правка сделала с документом и с историей.
#[derive(Clone, PartialEq)]
struct Past {
    snapshots: Snapshots,
    is_recorded: bool,
}

/// Документ до правки и после неё. Неизменённое у них общее.
#[derive(Clone, PartialEq)]
pub(super) struct Snapshots {
    pub(super) before: Project,
    pub(super) after: Project,
}

impl CommandOutcome {
    pub(super) fn new(
        revision: DocumentRevision,
        place: Place,
        change: DocumentChange,
        snapshots: Snapshots,
    ) -> Self {
        Self {
            revision,
            place,
            change,
            past: Box::new(Past {
                snapshots,
                is_recorded: false,
            }),
        }
    }

    /// Правка вышла новой версией, и в истории о ней есть запись.
    pub(super) fn recorded(mut self) -> Self {
        self.past.is_recorded = true;
        self
    }

    pub const fn place(&self) -> Place {
        self.place
    }

    /// Версия подтверждённого документа после правки. Шаг открытого жеста её не меняет.
    pub const fn revision(&self) -> DocumentRevision {
        self.revision
    }

    /// Как правка называет себя сама. О последствиях она может и не знать: их перечисляет [`Self::touched`].
    pub const fn change(&self) -> &DocumentChange {
        &self.change
    }

    /// Правка подтвердила то, что уже было.
    pub fn is_unchanged(&self) -> bool {
        self.change.is_unchanged()
    }

    /// Есть ли в истории запись, которая кончается этой версией. У правки, которая ничего не изменила, и у шага жеста версия чужая: она вышла раньше и из
    /// другой правки. Дописать к такой значило бы отменить вместе с итогом постороннее.
    pub const fn is_recorded(&self) -> bool {
        self.past.is_recorded
    }

    /// Что в документе стало другим, вместе с последствиями: ушедшими дорожками, подвинутой серединой графики,
    /// половинами разрезанных клипов. Один клип в разных видах и форматах — это разные строки. Считается сравнением
    /// документов в тот миг, когда об этом спросили.
    pub fn touched(&self) -> Vec<Touched> {
        self.past
            .snapshots
            .after
            .touched_since(&self.past.snapshots.before)
    }

    /// Всё, чего до правки не было. Мест у созданного бывает несколько, а названо оно один раз.
    pub fn created(&self) -> impl Iterator<Item = DocumentObject> {
        let touched = self.touched().into_iter();
        let created = touched.filter(|one| one.change == ObjectChange::Created);
        let mut named = HashSet::new();
        created
            .map(|one| one.object)
            .filter(move |object| named.insert(*object))
    }
}

impl fmt::Debug for CommandOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Документы целиком в сообщении об ошибке не прочесть: вместо них — их разница.
        formatter
            .debug_struct("CommandOutcome")
            .field("revision", &self.revision)
            .field("place", &self.place)
            .field("change", &self.change)
            .field("touched", &self.touched())
            .finish()
    }
}
