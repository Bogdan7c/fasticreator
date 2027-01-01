//! Устойчивые идентификаторы документа.
//! Идентификатор не зависит от позиции объекта в векторе: перестановка дорожек и клипов,
//! разрез, удаление и сохранение проекта не меняют уже выданные значения.

mod twins;

use super::{copies::ZoneNumber, pins::PinNumber, simulation::ForceNumber};
use property::Id;
use std::{
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use twins::{Issue, Twins};

// Объявляем тип идентификатора вместе с его смыслом.
macro_rules! document_id {
    // Принимаем имя типа и описание, которое попадёт в документацию.
    ($name:ident, $what:literal) => {
        #[doc = concat!("Устойчивый идентификатор: ", $what)]
        #[doc = ""]
        #[doc = "Новое значение выдаёт только владелец документа (`IdAllocator` внутри `Project`)."]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(u64);

        essence::essence! { struct $name(number) }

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
document_id!(InstrumentId, "инструмент проекта");
document_id!(PatternId, "паттерн с нотами");
document_id!(NoteId, "нота паттерна");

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
    Instrument,
    Pattern,
    Note,
}

// Первое выданное значение: ноль оставляем свободным, чтобы он не был настоящим идентификатором.
const FIRST_ID: u64 = 1;

/// С этого номера зовут то, чего в документе нет. Проекту до него не дойти, а движок ещё сдвигает номер клипа на
/// двадцать разрядов, чтобы раздать номера его звукам: больший туда не поместился бы.
const FIRST_TEMPORARY_ID: u64 = 1 << 42;

/// Выдаёт номера всем видам объектов проекта: один счётчик на все виды, поэтому номера не повторяются между ними.
///
/// Счётчик один на проект и лежит вне снимков: его делят документ, его история и все копии. Отмена его не возвращает,
/// и номер убранного клипа не достанется другому.
///
/// Правка берёт номера в черновик, а выданными они становятся вместе с ней ([`Self::confirm`]). Брошенная проба номеров
/// не тратит. Шаг открытого жеста номера уже показал, поэтому они сразу за ним ([`Self::hold`]): следующая правка руки
/// зовёт созданное по номеру, и достаться чужому он не может.
#[derive(Debug, Clone)]
pub struct IdAllocator {
    /// Первый номер, которого в проекте ещё не выдавали.
    free: Arc<AtomicU64>,
    draft: Option<Draft>,
    /// Среди номеров документа есть те, что держит открытый жест: брошенный, он их вернёт.
    is_held: bool,
}

/// Номера неподтверждённой правки. Раздаются по возрастанию: сперва те, что за ней уже числятся, потом новые, от `from`
/// до `next`, не включая его.
#[derive(Debug, Clone)]
struct Draft {
    own: Numbers,
    from: u64,
    next: u64,
    /// Есть, пока одну правку делают в разных видах графики.
    twins: Option<Twins>,
}

impl Draft {
    fn next(&self) -> u64 {
        self.own.first().unwrap_or(self.next)
    }

    fn skip_to(&mut self, next: u64) {
        self.own.skip_to(next);
        self.next = self.next.max(next);
    }
}

/// Номера, которые правка уже получила, по возрастанию. С ними её повторяют, и созданное зовётся как в прошлый раз.
#[derive(Debug, Clone, Default)]
pub(crate) struct Numbers(Vec<Range<u64>>);

impl Numbers {
    pub(crate) fn add(&mut self, other: Self) {
        self.0.extend(other.0);
        self.0.sort_unstable_by_key(|run| run.start);
    }

    pub(crate) fn runs(&self) -> impl Iterator<Item = Range<u64>> {
        self.0.iter().cloned()
    }

    fn first(&self) -> Option<u64> {
        self.0.first().map(|run| run.start)
    }

    fn skip_to(&mut self, next: u64) {
        self.0.retain_mut(|run| {
            run.start = run.start.max(next);
            !run.is_empty()
        });
    }
}

/// Пока правку готовили, её номера достались другой: готовить надо заново.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumbersTaken;

// Свежий счётчик начинает выдачу с первого значения.
impl Default for IdAllocator {
    // Возвращаем счётчик, готовый к первой выдаче.
    fn default() -> Self {
        // Начинаем с единицы: ноль никогда не станет идентификатором.
        Self::starting_at(FIRST_ID)
    }
}

// Реализация выдачи идентификаторов по видам объектов.
impl IdAllocator {
    fn starting_at(free: u64) -> Self {
        Self {
            free: Arc::new(AtomicU64::new(free)),
            draft: None,
            is_held: false,
        }
    }

    /// Номера для собранного только на показ или расчёт. С номерами проекта они не совпадают и от его счётчика не
    /// зависят: одно и то же, собранное дважды, названо одинаково.
    pub(crate) fn temporary() -> Self {
        Self::starting_at(FIRST_TEMPORARY_ID)
    }

    /// Номер, который будет выдан следующим: он и все после него свободны.
    pub(crate) fn next(&self) -> u64 {
        // Нужна только неповторимость номера: сами правки публикует владелец документа.
        let free = || self.free.load(Ordering::Relaxed);
        self.draft.as_ref().map_or_else(free, Draft::next)
    }

    /// Новые номера черновика.
    pub(crate) fn drafted(&self) -> Range<u64> {
        self.draft
            .as_ref()
            .map_or(0..0, |draft| draft.from..draft.next)
    }

    /// Счёт, общий с `other`: номера, выданные здесь, считаются выданными и там.
    pub(crate) fn joined_with(&self, other: &Self) -> Self {
        other.free.fetch_max(self.next(), Ordering::Relaxed);
        other.clone()
    }

    /// Начинает черновик, если его ещё нет. Всё, что посчитают от копий этого документа, начнёт с того же номера.
    pub(crate) fn open_draft(&mut self) {
        self.draft_mut();
    }

    fn draft_mut(&mut self) -> &mut Draft {
        let free = &self.free;
        self.draft.get_or_insert_with(|| {
            let from = free.load(Ordering::Relaxed);
            Draft {
                own: Numbers::default(),
                from,
                next: from,
                twins: None,
            }
        })
    }

    /// Начинает черновик правки, которую уже делали: её номера `own` раздаются первыми.
    pub(crate) fn draft_again(&mut self, own: &Numbers) {
        self.draft_mut().own = own.clone();
    }

    /// Пропускает номера до `next`: их носит то, что вливают в проект.
    pub(crate) fn skip_to(&mut self, next: u64) {
        self.draft_mut().skip_to(next);
    }

    /// Правку подтвердили: её номера выданы навсегда. Отказ — их успела занять правка соседнего снимка, и документ с
    /// ними показывать нельзя.
    pub(crate) fn confirm(&mut self) -> Result<(), NumbersTaken> {
        self.claim()?;
        self.is_held = false;
        Ok(())
    }

    /// Номера черновика теперь за открытым жестом: другим их не выдадут, а вернуть их он ещё может ([`Self::give_back`]).
    /// Отдаёт те, которых у правки раньше не было.
    pub(crate) fn hold(&mut self) -> Result<Numbers, NumbersTaken> {
        let issued = self.claim()?;
        self.is_held = true;
        Ok(issued)
    }

    fn claim(&mut self) -> Result<Numbers, NumbersTaken> {
        let taken = self.draft.take().filter(|draft| draft.next > draft.from);
        let Some(Draft { from, next, .. }) = taken else {
            return Ok(Numbers::default());
        };
        let (ordering, failure) = (Ordering::Relaxed, Ordering::Relaxed);
        let claimed = self.free.compare_exchange(from, next, ordering, failure);
        let run = from..next;
        claimed
            .map(|_| Numbers(vec![run]))
            .map_err(|_| NumbersTaken)
    }

    /// Жест ничего не оставил: его номера снова свободны, кроме тех, после которых уже выдавали.
    pub(crate) fn give_back(&self, held: Numbers) {
        for run in held.0.into_iter().rev() {
            let (ordering, failure) = (Ordering::Relaxed, Ordering::Relaxed);
            let returned = self
                .free
                .compare_exchange(run.end, run.start, ordering, failure);
            if returned.is_err() {
                return;
            }
        }
    }

    /// Созданное в этой копии выпускает другая, вместе со своими номерами: здесь о них больше не думают.
    pub(crate) fn leave_draft(&mut self) {
        self.draft = None;
        self.is_held = false;
    }

    /// Документ становится проектом: всё, что в нём уже пронумеровано, считается выданным.
    pub(crate) fn adopt(&mut self) {
        if let Some(draft) = self.draft.take() {
            self.free.fetch_max(draft.next, Ordering::Relaxed);
        }
        if std::mem::take(&mut self.is_held) {
            // Снимок сняли под рукой. Со сдвинутого счётчика жест своих номеров уже не вернёт, даже если его бросят.
            self.free.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub(crate) const fn has_draft(&self) -> bool {
        self.draft.is_some()
    }

    // Выдаём идентификатор клипа.
    pub(crate) fn clip(&mut self) -> ClipId {
        // Заворачиваем очередное значение в тип клипа.
        ClipId::from_value(self.take("clip"))
    }

    // Выдаём идентификатор дорожки.
    pub(crate) fn track(&mut self) -> TrackId {
        // Заворачиваем очередное значение в тип дорожки.
        TrackId::from_value(self.take("track"))
    }

    // Выдаём идентификатор медиаисточника.
    pub(crate) fn media(&mut self) -> MediaId {
        // Заворачиваем очередное значение в тип источника.
        MediaId::from_value(self.take("media"))
    }

    // Выдаём идентификатор маркера линейки.
    pub(crate) fn marker(&mut self) -> MarkerId {
        // Заворачиваем очередное значение в тип маркера.
        MarkerId::from_value(self.take("marker"))
    }

    // Выдаём идентификатор связи клипов.
    pub(crate) fn group(&mut self) -> LinkGroupId {
        // Заворачиваем очередное значение в тип связи: номера не повторяются между видами.
        LinkGroupId::from_value(self.take("group"))
    }

    // Выдаём идентификатор instance effect.
    pub(crate) fn effect(&mut self) -> EffectId {
        EffectId::from_value(self.take("effect"))
    }

    pub(crate) fn folder(&mut self) -> FolderId {
        FolderId::from_value(self.take("folder"))
    }

    pub(crate) fn share(&mut self) -> ShareId {
        ShareId::from_value(self.take("share"))
    }

    pub(crate) fn mask(&mut self) -> MaskId {
        MaskId::from_value(self.take("mask"))
    }

    pub(crate) fn motion(&mut self) -> MotionId {
        MotionId::from_value(self.take("motion"))
    }

    // Выдаём идентификатор перехода.
    pub(crate) fn transition(&mut self) -> TransitionId {
        TransitionId::from_value(self.take("transition"))
    }

    pub(crate) fn compound(&mut self) -> CompoundId {
        CompoundId::from_value(self.take("compound"))
    }

    pub(crate) fn table(&mut self) -> TableId {
        TableId::from_value(self.take("table"))
    }

    pub(crate) fn instrument(&mut self) -> InstrumentId {
        InstrumentId::from_value(self.take("instrument"))
    }

    pub(crate) fn pattern(&mut self) -> PatternId {
        PatternId::from_value(self.take("pattern"))
    }

    pub(crate) fn note(&mut self) -> NoteId {
        NoteId::from_value(self.take("note"))
    }

    pub(crate) fn object(&mut self) -> ObjectId {
        ObjectId::from_value(self.take("object"))
    }

    pub(crate) fn pin(&mut self) -> PinNumber {
        PinNumber::issued(self.take("pin"))
    }

    pub(crate) fn zone(&mut self) -> ZoneNumber {
        ZoneNumber::issued(self.take("zone"))
    }

    pub(crate) fn force(&mut self) -> ForceNumber {
        ForceNumber::issued(self.take("force"))
    }

    /// Имя вида, формата или вынесенной ручки: `sort` и номер. `None` — из `sort` имени не сложить.
    pub(crate) fn name(&mut self, sort: &str) -> Option<Id> {
        Id::new(&format!("{sort}-{}", self.take("name")))
    }

    /// Счётчик прочитанного файла. `highest_met` — наибольший номер, который в нём встретился, `next_in_file` — что о
    /// счётчике записано: выданные и уже убранные номера видны только там. `None` — номеров больше не осталось.
    pub(crate) fn resumed(highest_met: Option<u64>, next_in_file: Option<u64>) -> Option<Self> {
        let after_met = match highest_met {
            Some(highest) => highest.checked_add(1)?,
            None => FIRST_ID,
        };
        let free = next_in_file.map_or(after_met, |next| next.max(after_met));
        (free < u64::MAX).then(|| Self::starting_at(free))
    }

    /// Номер в имени, которое выдал [`Self::name`].
    pub(crate) fn number_in(name: Id) -> Option<u64> {
        name.as_str().rsplit_once('-')?.1.parse().ok()
    }

    /// Номер копии эффекта `source`. В другом виде графики копия того же эффекта получит его же.
    /// Свой инструмент копии: у каждого вида графики он под одним номером.
    pub(crate) fn instrument_like(&mut self, source: InstrumentId) -> InstrumentId {
        InstrumentId::from_value(self.take_like("instrument", source.value()))
    }

    pub(crate) fn pattern_like(&mut self, source: PatternId) -> PatternId {
        PatternId::from_value(self.take_like("pattern", source.value()))
    }

    pub(crate) fn note_like(&mut self, source: NoteId) -> NoteId {
        NoteId::from_value(self.take_like("note", source.value()))
    }

    pub(crate) fn effect_like(&mut self, source: EffectId) -> EffectId {
        EffectId::from_value(self.take_like("effect", source.value()))
    }

    pub(crate) fn folder_like(&mut self, source: FolderId) -> FolderId {
        FolderId::from_value(self.take_like("folder", source.value()))
    }

    pub(crate) fn mask_like(&mut self, source: MaskId) -> MaskId {
        MaskId::from_value(self.take_like("mask", source.value()))
    }

    pub(crate) fn motion_like(&mut self, source: MotionId) -> MotionId {
        MotionId::from_value(self.take_like("motion", source.value()))
    }

    /// Правку будут делать в нескольких видах графики: номера нового запоминаются.
    pub(crate) fn watch_twins(&mut self) {
        self.draft_mut().twins = Some(Twins::default());
    }

    /// Ту же правку делают в следующем виде.
    pub(crate) fn start_over(&mut self) {
        let twins = self.draft.as_mut().and_then(|draft| draft.twins.as_mut());
        if let Some(twins) = twins {
            twins.start_over();
        }
    }

    /// Виды кончились: следующая правка номеров этой не повторяет.
    pub(crate) fn forget_twins(&mut self) {
        if let Some(draft) = &mut self.draft {
            draft.twins = None;
        }
    }

    fn take(&mut self, sort: &'static str) -> u64 {
        self.issue(Issue { sort, source: None })
    }

    fn take_like(&mut self, sort: &'static str, source: u64) -> u64 {
        let source = Some(source);
        self.issue(Issue { sort, source })
    }

    #[expect(
        clippy::expect_used,
        reason = "счётчик u64 правками не исчерпать, а молчать о повторе номера нельзя"
    )]
    fn issue(&mut self, issue: Issue) -> u64 {
        let draft = self.draft_mut();
        let known = draft.twins.as_mut().and_then(|twins| twins.known(issue));
        if let Some(known) = known {
            return known;
        }
        let value = draft.next();
        let next = value.checked_add(1);
        draft.skip_to(next.expect("счётчик идентификаторов документа исчерпан"));
        if let Some(twins) = &mut draft.twins {
            twins.give(issue, value);
        }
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

    /// Отброшенная проба номеров не тратит, а подтверждённая отдаёт их навсегда, даже если снимок до неё вернули.
    #[test]
    fn a_number_is_issued_when_its_edit_is_confirmed() {
        let mut document = IdAllocator::default();
        let before = document.clone();
        assert_eq!(document.clone().clip(), document.clone().clip());
        let first = document.clip();
        assert_eq!(document.confirm(), Ok(()));
        // Отмена вернула прежний снимок.
        let mut document = before;
        assert_ne!(document.clip(), first);
    }

    /// Из двух правок, начатых от одного места, подтверждается одна. Другая начинает заново и номеров не повторяет.
    #[test]
    fn neighbours_never_share_a_number() {
        let mut own = IdAllocator::default();
        let mut neighbour = own.clone();
        assert_eq!(own.clip(), neighbour.clip(), "обе пока черновики");
        assert_eq!(own.confirm(), Ok(()));
        assert_eq!(neighbour.confirm(), Err(NumbersTaken));
        let again = neighbour.clip();
        assert_eq!(again.value(), FIRST_ID + 1);
        assert_eq!(neighbour.confirm(), Ok(()));
        assert_eq!(own.next(), FIRST_ID + 2);
    }

    /// Ничего не пронумеровав, соседу помешать нельзя.
    #[test]
    fn an_edit_without_new_objects_never_conflicts() {
        let mut own = IdAllocator::default();
        own.open_draft();
        let mut neighbour = own.clone();
        neighbour.clip();
        assert_eq!(neighbour.confirm(), Ok(()));
        assert_eq!(own.confirm(), Ok(()));
    }

    #[test]
    fn a_file_continues_after_everything_it_has_ever_numbered() {
        let next = |met, in_file| IdAllocator::resumed(met, in_file).map(|ids| ids.next());
        assert_eq!(next(None, None), Some(FIRST_ID));
        assert_eq!(next(Some(7), None), Some(8), "старый файл счётчика не знал");
        assert_eq!(
            next(Some(7), Some(20)),
            Some(20),
            "убранные номера помнит файл"
        );
        assert_eq!(next(Some(30), Some(20)), Some(31), "файл правили руками");
        assert_eq!(next(Some(u64::MAX), None), None);
        assert_eq!(next(None, Some(u64::MAX)), None);
    }
}
