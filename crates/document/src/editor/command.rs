//! Типизированные команды монтажа: то, что интерфейс отправляет владельцу документа.
//!
//! Команда описывает намерение, а не устройство хранения: панель не знает, на какой дорожке
//! лежит клип и в каком поле хранится значение. Объекты адресуются устойчивыми идентификаторами,
//! поэтому команда, собранная до изменения документа, не попадёт «в соседний» объект.

use crate::file_stamp::ContentMark;
use crate::model::motion_blur::ClipBlur;
use crate::model::project::ClipEnds;
use crate::model::project::LaidArea;
use effect_catalog::Effect;
use effect_catalog::KnobValues;
use std::sync::Arc;

use crate::model::clip_style::{ClipStyle, StyleEdit};
use crate::model::creative::{EffectKind, EffectPlacement, FolderContent, FolderEdit, Joint};
use crate::model::effect_name::EffectName;
use crate::model::keyframe::{Bend, Easing, KeyframeParameter, RepeatWay, TimeShift};
use crate::model::lead::Lead;
use crate::model::mask::MaskVector;
use crate::model::project::ShareTarget;
use crate::model::project::{HandCare, KnobTake};
use crate::model::project::{NewRow, TakenSpot};
use crate::model::shape::ShapeEdit;
use crate::model::sound_care::VoiceCare;
use crate::model::speed_curve::SpeedRendering;
use crate::model::steadiness::Steadiness;
use crate::model::text::TextEdit;
use color::LutInput;
// Импортируем устойчивые идентификаторы: команды работают только по ним.
use crate::model::ids::{
    ClipId, CompoundId, EffectId, FolderId, InstrumentId, MarkerId, MaskId, MediaId, PatternId,
    TrackId, TransitionId,
};
// Импортируем описание источника и политику его удаления: импорт и чистка библиотеки.
use crate::model::media::{FileContent, MediaRemovalPolicy, MediaSourceSpec};
// Импортируем типы документа, которые команда несёт: край клипа, описание вставки,
// скорость, состояние дорожки.
use crate::model::project::{
    Caption, CaptionDress, CaptionEdit, ClipClipboard, ClipEdge, ClipFades, ClipPace, ClipSpec,
    CutPlace, FineTrim, GapPolicy, InstrumentEdit, InstrumentPlace, LinkPolicy, MaskEdit, Material,
    MediaPlace, MotionEdit, MusicEdit, OtherTakes, OutsideEdit, OutsideListEdit, PathEdit,
    PatternEdit, PerformanceEdit, PlaceAxes, SourceEdit, TableEdit, TakePlace, TrackEffectChange,
    TrackState, TrackingEdit,
};
// Импортируем настройки проекта: команда заменяет их целиком.
use crate::model::settings::SettingsEdit;
use crate::model::source_color::SourceColor;
use crate::model::speech_fixes::SpeechFix;
// Импортируем точное время: границы и позиции команд — время документа, а не пиксели.
use crate::model::outside::OutsideValue;
use crate::model::time::{Time, TimeRange};
use property::{Id, KnobValue};

// Команда монтажа: одно осмысленное изменение документа.
// Команды пригодны для истории правок: они сравнимы, клонируемы и не зависят от состояния UI.
#[derive(Debug, Clone, PartialEq)]
pub enum EditorCommand {
    /// Положить клип поверх монтажа: на свободную верхнюю дорожку либо на новую.
    ConnectClip {
        spec: ClipSpec,
    },
    /// Правка составного клипа.
    Compound(super::CompoundEdit),
    /// Родитель клипа, группа, плашка по размеру текста.
    Family(super::FamilyEdit),
    /// Поставить материал библиотеки: вставить, перезаписать, добавить в конец, подсоединить.
    PlaceSource {
        material: Material,
        edit: SourceEdit,
        at: Time,
        links: LinkPolicy,
    },
    /// Поставить материал библиотеки вместе с его звуком: видео со звуком встаёт
    /// связанной парой клипов, остальное — одним клипом. В истории это одна правка.
    InsertMedia {
        /// Основной клип: картинка видеофайла или звук звукового.
        spec: ClipSpec,
        place: MediaPlace,
    },
    // Добавить медиаисточник в документ: источник приходит из импорта после разбора файла.
    AddMediaSource {
        // Описание источника: имя файла, подтверждённые вид и длительность, путь к файлу.
        spec: MediaSourceSpec,
    },
    // Убрать медиаисточник из документа по политике удаления.
    //
    // Политика едет вместе с командой, а не берётся из глобального состояния: команда
    // воспроизводима для истории, а решение о судьбе используемого материала видно в одном месте.
    RemoveMediaSource {
        // Источник, который убирают из библиотеки.
        media: MediaId,
        // Политика: она решает, что делать, если материал уже стоит на таймлайне.
        policy: MediaRemovalPolicy,
    },
    // Перепривязать существующий source к файлу, выбранному системным диалогом.
    // Команда несёт target path явно: Undo/Redo возвращают прежнюю привязку.
    RelinkMediaSource {
        // Устойчивый источник, а не номер карточки библиотеки.
        media: MediaId,
        // Новый путь, проверяемый owner-ом source.
        path: String,
    },
    /// Файл под прежним путём переписали: всё посчитанное по нему устарело, а длина и потоки у него новые. Клипы остаются на местах.
    RenewMediaSource {
        media: MediaId,
        /// Что в нём теперь. `None` — прочесть его не вышло.
        found: Option<FileContent>,
    },
    /// Записать примету содержимого файла, которой в проекте ещё не было. Файл при этом не меняли: посчитанное по нему верно.
    RecognizeMediaSource {
        media: MediaId,
        mark: ContentMark,
    },
    /// Назначить файлам профиль цвета: изменятся все их клипы.
    SetSourceColor {
        sources: Vec<MediaId>,
        color: SourceColor,
    },
    /// Удалить клипы: `gap` решает судьбу освободившегося места, `links` — судьбу пар.
    DeleteClips {
        clips: Vec<ClipId>,
        gap: GapPolicy,
        links: LinkPolicy,
    },
    /// Разрезать клипы в одной точке: связанные половины останутся парами.
    SplitClips {
        clips: Vec<ClipId>,
        at: Time,
        links: LinkPolicy,
    },
    /// Отрезать у клипов всё до точки (`Start`) или после неё (`End`).
    TrimClipsTo {
        clips: Vec<ClipId>,
        edge: ClipEdge,
        at: Time,
        gap: GapPolicy,
        links: LinkPolicy,
    },
    /// Сомкнуть пустое место дорожки, в котором лежит точка.
    CloseGap {
        track: TrackId,
        at: Time,
        links: LinkPolicy,
    },
    /// Пустить клипы назад или снова вперёд.
    SetClipsReversed {
        clips: Vec<ClipId>,
        reversed: bool,
        links: LinkPolicy,
    },
    /// Вставить стоп-кадр картинки и раздвинуть монтаж на его длину.
    FreezeFrame {
        clip: ClipId,
        at: Time,
        duration: Time,
        links: LinkPolicy,
    },
    /// Вырезать отрезки времени на всех незаблокированных дорожках.
    RemoveRanges {
        /// По порядку; друг на друга не заходят.
        ranges: Vec<TimeRange>,
        gap: GapPolicy,
        /// Дорожки, которые правка не трогает: музыка под вырезанной речью.
        spared: Vec<TrackId>,
    },
    /// Записать, что на самом деле сказано в этом месте файла.
    FixSpeech {
        media: MediaId,
        fix: SpeechFix,
        /// Где это звучит в открытом монтаже.
        heard: TimeRange,
    },
    /// Вернуть вырезанное между двумя кусками одного материала и раздвинуть монтаж.
    RestoreCuts {
        places: Vec<CutPlace>,
        spared: Vec<TrackId>,
    },
    /// Сдвинуть склейку, материал внутри клипа или клип между соседями.
    FineTrim {
        trim: FineTrim,
        by: Time,
    },
    /// Выключить клипы, не убирая их с дорожек, или включить обратно.
    SetClipsEnabled {
        clips: Vec<ClipId>,
        enabled: bool,
        links: LinkPolicy,
    },
    /// Плавное нарастание и затухание звука.
    SetClipFades {
        clip: ClipId,
        fades: ClipFades,
    },
    /// Движения картинки без ключей: появление, уход и то, что идёт всё время.
    EditClipMotion {
        clip: ClipId,
        edit: MotionEdit,
    },
    /// Держатся ли ключи появления и ухода за края клипа.
    SetClipEnds {
        clip: ClipId,
        ends: ClipEnds,
    },
    /// Смазаны ли клипы, когда движутся по кадру.
    SetClipsBlur {
        clips: Vec<ClipId>,
        blur: ClipBlur,
    },
    /// Насколько ровным сделать голос клипа.
    SetClipVoiceCare {
        clip: ClipId,
        care: VoiceCare,
    },
    /// Как убирать тряску камеры. `None` — показать клип как снят.
    SetClipSteadiness {
        clip: ClipId,
        steadiness: Option<Steadiness>,
    },
    /// Перенести на клипы вид, эффекты и ключевые кадры скопированного клипа.
    PasteClipAttributes {
        fragment: ClipClipboard,
        clips: Vec<ClipId>,
    },
    /// Перенести на клипы только правки картинки скопированного клипа.
    PasteClipEffects {
        fragment: ClipClipboard,
        clips: Vec<ClipId>,
    },
    /// Наполняет графику первой строкой таблицы, а за ней кладёт по копии на каждую следующую.
    PlaceRows {
        clip: ClipId,
        rows: Vec<Vec<(Id, OutsideValue)>>,
        links: LinkPolicy,
    },
    // Вставить ранее скопированный фрагмент: новые IDs выдаёт только Project.
    PasteClipFragment {
        // Непрозрачная полная копия клипов, созданная моделью при Copy.
        fragment: ClipClipboard,
        // Новое начало самого раннего клипа фрагмента.
        at: Time,
        // Едут ли связанные клипы, когда главная дорожка раздвигается.
        links: LinkPolicy,
    },
    // Переместить клип на другую дорожку и/или другое время.
    // Команда подключена перетаскиванием клипа на таймлайне (шаг 10).
    MoveClip {
        // Клип, который переезжает.
        clip: ClipId,
        // Дорожка назначения: может совпадать с текущей.
        to_track: TrackId,
        // Новое начало клипа на таймлайне.
        start: Time,
    },
    /// Поставить клипы на новую дорожку: так уходят те, кому не хватило места.
    ///
    /// Дорожку и переезд делает одна команда, поэтому отмена убирает и то и другое.
    MoveToNewTrack(NewRow),
    /// Расчистить промежуток дорожки под клипы `keep`: их переезд идёт следом в той же правке.
    ClearSpot {
        spot: TakenSpot,
        keep: Vec<ClipId>,
        links: LinkPolicy,
    },
    // Обрезать край клипа.
    // Команда подключена ручками обрезки по краям плашки (шаг 10).
    TrimClip {
        // Клип, у которого двигают край.
        clip: ClipId,
        // Какой край обрезают.
        edge: ClipEdge,
        // Новая позиция края на таймлайне.
        at: Time,
    },
    /// Поменять названные свойства вида. Остальные остаются такими, какими их застанет правка.
    EditClipStyle {
        clip: ClipId,
        edits: Vec<StyleEdit>,
    },
    /// Задать вид клипа целиком. Чужую правку соседнего свойства это сотрёт: для отдельных свойств есть
    /// [`Self::EditClipStyle`].
    SetClipStyle {
        clip: ClipId,
        style: ClipStyle,
    },
    // Добавить или обновить ключ параметра в локальном времени клипа.
    SetClipKeyframe {
        // Клип, которому принадлежит дорожка.
        clip: ClipId,
        // Явно названный параметр: команда не зависит от поля хранения style.
        parameter: KeyframeParameter,
        // Локальное время ключа от начала клипа.
        at: Time,
        // Значение ручки в точке ключа.
        value: KnobValue,
    },
    /// Поставить клип в момент `at` в место `place`: добавить или обновить точку его пути.
    SetClipPathPoint {
        clip: ClipId,
        at: Time,
        place: MaskVector,
        /// Как путь пройдёт через новую точку. У прежней изгиб остаётся своим.
        bend: Bend,
    },
    /// Поправить сам путь: его изгиб, место целиком или скорость.
    EditClipPath {
        clip: ClipId,
        edit: PathEdit,
    },
    /// Собрать место клипа в одну ручку или развести на две.
    SetClipPlaceAxes {
        clip: ClipId,
        axes: PlaceAxes,
    },
    /// Перенести точку, вокруг которой клип растёт и вертится. Картинка в момент `seen_at` не
    /// двигается.
    SetClipPivot {
        clip: ClipId,
        pivot: MaskVector,
        seen_at: Time,
    },
    /// Содержимое клипа переехало внутри него на `by`, а на экране должно остаться, где было.
    HoldClipInPlace {
        clip: ClipId,
        by: MaskVector,
    },
    // Удалить один ключ. После последнего ручка остаётся на его значении.
    DeleteClipKeyframe {
        clip: ClipId,
        parameter: KeyframeParameter,
        at: Time,
    },
    /// Сдвинуть несколько ключей разом; занятое место отказывается моделью.
    MoveClipKeyframes {
        clip: ClipId,
        keys: Vec<(KeyframeParameter, Time)>,
        by: TimeShift,
    },
    /// Кто ведёт ручку. `None` — снять связь, и ручка вернётся к своему значению.
    LeadClipKnob {
        clip: ClipId,
        parameter: KeyframeParameter,
        lead: Option<Box<Lead>>,
    },
    /// Положить в клип движение, снятое рукой.
    RecordClipKnobs {
        clip: ClipId,
        takes: Vec<KnobTake>,
        care: HandCare,
    },
    /// Превратить движение ведомой ручки в обычные ключи.
    BakeClipLead {
        clip: ClipId,
        parameter: KeyframeParameter,
    },
    /// Что идёт после последнего ключа ручки. `None` — значение стоит.
    RepeatClipKeyframes {
        clip: ClipId,
        parameter: KeyframeParameter,
        way: Option<RepeatWay>,
    },
    /// Изменить плавность хода от ключа к следующему.
    SetClipKeyframeEasing {
        clip: ClipId,
        parameter: KeyframeParameter,
        at: Time,
        easing: Easing,
    },
    /// Снять всю анимацию ручки и оставить её на значении `value`.
    StopClipAnimation {
        clip: ClipId,
        parameter: KeyframeParameter,
        value: KnobValue,
    },
    /// Задать ход клипов по материалу: одну скорость или кривую с точками. Картинка и её звук
    /// передаются вместе, иначе они разойдутся.
    SetClipSpeeds {
        paces: Vec<ClipPace>,
        /// Подъедут ли следующие клипы, если эти стали короче.
        gap: GapPolicy,
        links: LinkPolicy,
    },
    /// Как показывать и озвучивать клип, у которого скорость не обычная.
    SetClipSpeedRendering {
        clip: ClipId,
        rendering: SpeedRendering,
    },
    /// Правит титр: его текст, вид или анимацию букв.
    EditClipText {
        clip: ClipId,
        edit: TextEdit,
    },
    /// Ставит рамку фигуры туда, куда её дотянули в момент `at`; `area` — в точках самого клипа.
    FrameClipShape {
        clip: ClipId,
        area: LaidArea,
        at: Time,
    },
    /// Правит фигуру: её вид или ручки.
    EditClipShape {
        clip: ClipId,
        edit: ShapeEdit,
    },
    /// Прикалывает картинку, вынимает булавки и правит их ручки.
    EditPins {
        clip: ClipId,
        edit: super::PinEdit,
    },
    /// Повторяет клип много раз, снова оставляет один и правит ручки копий.
    EditCopies {
        clip: ClipId,
        edit: super::CopiesEdit,
    },
    /// Включает физику клипа, выключает её и правит её ручки.
    EditPhysics {
        clip: ClipId,
        edit: super::PhysicsEdit,
    },
    /// Правит частицы: ручки, силы и клипы, на которые они смотрят.
    EditParticles {
        clip: ClipId,
        edit: super::ParticlesEdit,
    },
    /// Меняет постоянные цвета графики снаружи: ключ — цвет, каким он лежит внутри.
    RepaintClip {
        clip: ClipId,
        colors: KnobValues,
    },
    /// Меняет список ручек, которые графика показывает снаружи.
    EditOutsideList {
        compound: CompoundId,
        edit: OutsideListEdit,
    },
    /// Меняет вынесенные ручки у одной копии графики.
    EditOutside {
        clip: ClipId,
        edit: OutsideEdit,
    },
    /// Возвращает графике цвета, с которыми её сделали, и снимает с них ключи.
    ResetPaint {
        clip: ClipId,
    },
    /// Поставить субтитры из речи вместо прежних таких же.
    PlaceCaptions {
        captions: Vec<Caption>,
        dress: Box<CaptionDress>,
    },
    /// Сменить вид всех субтитров из речи сразу.
    EditCaptions {
        edits: Vec<CaptionEdit>,
    },
    // Добавить typed effect/filter instance в ordered stack visual-клипа.
    /// Кладёт эффект отдельным слоем: он меняет всё, что лежит под ним.
    AddEffectLayer {
        effect: EffectKind,
        range: TimeRange,
        place: MediaPlace,
    },
    AddClipEffect {
        clip: ClipId,
        kind: EffectKind,
        placement: EffectPlacement,
    },
    // Включить или выключить один сохранённый instance без потери параметров.
    SetClipEffectEnabled {
        clip: ClipId,
        effect: EffectId,
        enabled: bool,
    },
    /// Дать правке своё имя; `None` возвращает имя эффекта.
    RenameClipEffect {
        clip: ClipId,
        effect: EffectId,
        name: Option<EffectName>,
    },
    /// Поставить названные ручки эффекта. Остальные остаются такими, какими их застанет правка.
    SetClipEffectKnobs {
        clip: ClipId,
        effect: EffectId,
        values: KnobValues,
    },
    /// Сказать таблице цвета, что ей подают на вход.
    SetClipLutInput {
        clip: ClipId,
        effect: EffectId,
        input: LutInput,
    },
    /// Поставить вместо эффекта другой или этот же, но со всеми ручками сразу. Его ключи и маски остаются.
    SetClipEffectKind {
        clip: ClipId,
        effect: EffectId,
        kind: EffectKind,
    },
    /// Сменить код эффекта, оставив его ручки, ключи и маски.
    ChangeEffectCode {
        clip: ClipId,
        effect: EffectId,
        code: Arc<Effect>,
    },
    /// Перевести на этот код все эффекты проекта с таким же именем.
    UpdateEffectEverywhere {
        code: Arc<Effect>,
    },
    // Убрать только названный instance из стека.
    RemoveClipEffect {
        clip: ClipId,
        effect: EffectId,
    },
    /// Кладёт титр за предмет, который вырезает эта маска клипа.
    PutTitleBehind {
        clip: ClipId,
        mask: MaskId,
        text: String,
    },
    /// Правит маски клипа или его эффектов.
    EditClipMask {
        clip: ClipId,
        edit: MaskEdit,
    },
    /// Отслеженные предметы и клипы, которые за ними едут.
    EditTracking(TrackingEdit),
    /// Таблицы проекта и их ячейки.
    EditTable(TableEdit),
    /// Ставит инструмент клипом вместе с его паттерном.
    PlaceInstrument(Box<InstrumentPlace>),
    /// Правит инструмент: слышно это во всех его клипах.
    EditInstrument {
        instrument: InstrumentId,
        edit: InstrumentEdit,
    },
    /// Правит паттерн и его ноты.
    EditPattern {
        pattern: PatternId,
        edit: PatternEdit,
    },
    /// Меняет то, что клип играет: ноты или удары, один раз или по кругу.
    EditPerformance {
        clip: ClipId,
        edit: PerformanceEdit,
    },
    /// Темп, размер и лад.
    EditMusic(MusicEdit),
    /// Новая папка правок с первой правкой внутри.
    AddEffectFolder {
        clip: ClipId,
        content: FolderContent,
    },
    EditEffectFolder {
        clip: ClipId,
        folder: FolderId,
        edit: FolderEdit,
    },
    /// Сделать правку общей для нескольких клипов или для всех клипов файла.
    ShareClipEffect {
        clip: ClipId,
        effect: EffectId,
        target: ShareTarget,
    },
    /// Новая общая правка сразу на нескольких клипах.
    AddSharedEffect {
        clips: Vec<ClipId>,
        kind: EffectKind,
    },
    /// Оставить правку на клипе, но больше ни с кем не делить.
    DetachClipEffect {
        clip: ClipId,
        effect: EffectId,
    },
    /// Убрать общую правку со всех клипов и у файла.
    RemoveSharedEffect {
        clip: ClipId,
        effect: EffectId,
    },
    // Поменять порядок по смысловой позиции, а не по хрупкому номеру строки UI.
    MoveClipEffect {
        clip: ClipId,
        effect: EffectId,
        placement: EffectPlacement,
    },
    // Добавить переход на склейку двух клипов или на край одного.
    AddTransition {
        joint: Joint,
        duration: Time,
        kind: EffectKind,
    },
    // Сменить вид перехода, не трогая место и длительность.
    SetTransitionKind {
        transition: TransitionId,
        kind: EffectKind,
    },
    // Править длительность transition с повторной проверкой доступного материала.
    SetTransitionDuration {
        transition: TransitionId,
        duration: Time,
    },
    // Снять переход по устойчивому ID.
    RemoveTransition {
        transition: TransitionId,
    },
    /// Поставить записанный голос: файл в библиотеку, клип на монтаж, прежние дубли
    /// под ним выключить, а под сказанными позже — его.
    AddVoiceTake {
        source: MediaSourceSpec,
        place: TakePlace,
        takes: OtherTakes,
    },
    /// Изменить эффекты целой звуковой дорожки.
    ChangeTrackEffects {
        track: TrackId,
        change: TrackEffectChange,
    },
    // Задать состояние дорожки: видимость, блокировку или звук.
    SetTrackState {
        // Дорожка, состояние которой меняется.
        track: TrackId,
        // Какое именно состояние и его целевое значение.
        state: TrackState,
    },
    /// Поменять названные настройки проекта: кадр, частоту кадров, звук, смаз.
    EditProjectSettings {
        edits: Vec<SettingsEdit>,
    },
    // Поставить маркер на линейке.
    AddMarker {
        // Время маркера на таймлайне.
        at: Time,
    },
    // Сдвинуть существующий маркер.
    // Команду подключило перетаскивание маркера по линейке (шаг 11).
    MoveMarker {
        // Маркер, который сдвигают.
        marker: MarkerId,
        // Новое время маркера.
        at: Time,
    },
    // Удалить маркер с линейки.
    // Команду подключило удаление маркера кнопкой тулбара (шаг 11).
    DeleteMarker {
        // Маркер, который удаляют.
        marker: MarkerId,
    },
    // Задать подпись маркера.
    // Пустая строка стирает подпись: это осмысленное действие, а не ошибка.
    RenameMarker {
        // Маркер, чью подпись меняют.
        marker: MarkerId,
        // Новое имя маркера.
        name: String,
    },
    // Связать клипы в одну группу: пара видео и звука двигается и режется вместе.
    //
    // Связь пока ставит документ (набор данных и тесты): импорт приносит материал по файлу за раз,
    // а пары видео и звука связывает редактор — панель связывания ждёт шага 17. Команда готова,
    // покрыта тестами и уже применяется при вставке материала с двумя потоками (шаг 12).
    #[allow(dead_code)]
    LinkClips {
        // Клипы будущей группы: связь ставится явно по идентификаторам.
        clips: Vec<ClipId>,
    },
    // Снять связь с клипов.
    //
    // Идёт той же парой, что и связывание: обе правки ставит редактор, а не импорт.
    #[allow(dead_code)]
    UnlinkClips {
        // Клипы, у которых снимается связь.
        clips: Vec<ClipId>,
    },
    /// Форматы кадра: список, зоны площадок и то, как клипы в них стоят.
    Frames(crate::model::project::FrameEdit),
    // Группа команд: применяется целиком или не применяется вовсе.
    // Нужна для правок нескольких объектов одним действием (шаги 11 и 15).
    // Группу собирает монтажный сценарий, а не одиночная кнопка.
    #[allow(dead_code)]
    Group(
        // Части группы в порядке применения.
        Vec<EditorCommand>,
    ),
}

impl EditorCommand {
    /// Меняет ли команда только положение и края клипов. Расчистка места под переезд — часть переезда.
    pub(super) fn only_moves_clips(&self) -> bool {
        matches!(
            self,
            Self::MoveClip { .. }
                | Self::MoveToNewTrack(_)
                | Self::ClearSpot { .. }
                | Self::TrimClip { .. }
        )
    }
}
