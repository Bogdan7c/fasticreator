//! Что панель библиотеки просит у приложения.
//!
//! Панель ничего не делает сама: она читает документ и возвращает намерения. Импорт, удаление
//! источника и работа с очередью — не правки документа, поэтому у библиотеки свой язык намерений,
//! а не команды монтажа. Приложение переводит их в команды владельца документа и в вызовы
//! медиаслужбы: так одна и та же кнопка не заводит второй путь правки.
//!
//! Тексты для пользователя здесь не живут: подписи приходят из `ui::notices`.

// Импортируем устойчивые идентификаторы: намерения адресуются значениями.
use crate::captions::CaptionLength;
use crate::effect_library::LutKey;
use crate::library::{CreativeEntry, WorldPiece};
use crate::model::chart::ChartKind;
use crate::model::ids::{CompoundId, MediaId, TableId};
use crate::model::project::{Material, SourceEdit};
use crate::model::shape::ShapeKind;
use crate::model::speech_fixes::SpeechFix;
use crate::model::time::{Time, TimeRange};
use crate::preferences::touched::Touched;
use crate::spoken::gaps::{CutGap, GapKey, GapRules};
use crate::state::effect_note::EffectAction;
use crate::state::speech_selection::WordSpan;
use crate::template_shelf::TemplateKey;
use crate::title_styles::StylePlace;
use crate::ui::source_color::ColorChoice;
use crate::widgets::deed;
use crate::workspace::ProxyWish;
use property::Id;

// Импортируем строку очереди импорта.
use crate::library::ImportId;

/// Что человек просит сделать с речью монтажа.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranscriptAction {
    /// Перевести речь в текст, а если модели нет — сначала её скачать. После неудачи это же
    /// нажатие пробует снова.
    Start,
    /// Остановить скачивание или распознавание. Готовое остаётся.
    Stop,
    /// Выбрать модель по её постоянному имени.
    ChooseModel(String),
    /// Перейти к этому месту монтажа.
    GoTo(Time),
    Select(WordSpan),
    /// Вырезать выделенные слова из монтажа.
    Cut,
    /// Вернуть вырезанные слова.
    Restore,
    /// Оставлять ли музыку целой, когда вырезают слова.
    ToggleKeepMusic,
    /// Открыть выделенные слова для исправления.
    Correct,
    StopCorrecting,
    Fix(SpeechCorrection),
    /// Поставить речь на монтаж субтитрами вместо прежних таких же.
    CreateCaptions(CaptionLength),
    /// Сохранить все субтитры монтажа файлом SRT.
    ExportSubtitles,
    Gaps(GapsAction),
}

/// Что человек просит сделать с паузами и запинками.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GapsAction {
    Open,
    Close,
    SetRules(Touched<GapRules>),
    /// Не трогать это место или снова укоротить его вместе с другими.
    Toggle(GapKey),
    /// Вернуть вырезанную паузу.
    Return(CutGap),
    /// Послушать монтаж, каким он станет.
    Listen,
    StopListening,
    Shorten,
}

/// Исправленные слова.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechCorrection {
    pub media: MediaId,
    pub fix: SpeechFix,
    /// Где это звучит на монтаже.
    pub heard: TimeRange,
}

/// Чью папку показать.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectPlace {
    /// Общую, где лежат все эффекты пользователя.
    Library,
    /// Папку одного эффекта или таблицы.
    Folder(std::path::PathBuf),
}

// Намерение панели библиотеки.
#[derive(Debug, Clone, PartialEq)]
pub enum LibraryAction {
    /// Поставить материал в монтаж.
    PlaceSource {
        material: Material,
        edit: SourceEdit,
    },
    /// Нужна ли файлу лёгкая копия.
    SetProxyWish {
        media: MediaId,
        wish: ProxyWish,
    },
    // Открыть диалог выбора файлов и поставить выбранные файлы в очередь импорта.
    ImportFiles,
    /// Выбрать файлы SVG и сделать из них графику.
    ImportDrawing,
    /// Поставить графику из файла на курсор.
    PlaceDrawing(CompoundId),
    /// Поставить свой шаблон на курсор.
    PlaceTemplate(TemplateKey),
    RenameTemplate {
        key: TemplateKey,
        name: String,
    },
    RemoveTemplate(TemplateKey),
    OpenTemplateFolder,
    // Убрать источник из библиотеки: политика удаления решается приложением.
    DeleteSource {
        // Источник, который убирают.
        media: MediaId,
    },
    /// Убрать составной клип, который нигде не стоит.
    DeleteCompound {
        compound: CompoundId,
    },
    OpenTable(TableId),
    /// Взять таблицу из другого файла.
    RelinkTable(TableId),
    DeleteTable(TableId),
    /// Войти в составной клип, не ставя его в монтаж.
    OpenCompound {
        compound: CompoundId,
    },
    /// Назначить файлам профиль цвета.
    SetSourceColor(ColorChoice),
    // Попросить системный диалог выбрать replacement для offline source.
    RelinkSource {
        // Source сохраняет свой ID и клипы; меняется только document path.
        media: MediaId,
    },
    // Повторить разбор отказавшего файла.
    RetryImport {
        // Строка очереди, разбор которой повторяют.
        import: ImportId,
    },
    // Отменить разбор файла: строка уходит из очереди.
    CancelImport {
        // Строка очереди, разбор которой прекращают.
        import: ImportId,
    },
    // Создать ручной title из отдельного текстового provider.
    CreateTitle,
    /// Поставить фигуру в середину кадра.
    CreateShape(ShapeKind),
    /// Частицы из готового набора.
    CreateParticles(property::Id),
    /// Сила, земля или стена.
    CreateWorldPiece(WorldPiece),
    /// Диаграмма под курсором. Таблицу, которой не назвали, выбирает приложение.
    CreateChart {
        kind: ChartKind,
        table: Option<TableId>,
    },
    /// Титр с бегущим числом.
    CreateCounter,
    /// Поставить инструмент у плейхеда.
    PlaceInstrument(Id),
    CreateStyledTitle(StylePlace),
    // Создать ручной subtitle: он не смешивается с title catalog.
    CreateSubtitle,
    // Выбрать файл таблицы цвета и назначить его клипу.
    PickLutFile,
    /// Положить таблицу из папки на выбранный клип.
    AddLut {
        table: LutKey,
    },
    /// Положить эффект отдельным слоем в текущий момент.
    AddEffectLayer {
        entry: CreativeEntry,
    },
    Transcript(TranscriptAction),
    /// Показать эффект в просмотре. Просьба действует один кадр: мышь ушла — показ окончен.
    PreviewEffect {
        entry: CreativeEntry,
    },
    /// Добавить эффект в избранное или убрать оттуда.
    ToggleFavorite {
        effect: Id,
    },
    /// Пункт меню эффекта, который лежит в библиотеке.
    UseEffect {
        effect: Id,
        action: EffectAction,
    },
    /// Показать папку эффектов или папку одного из них.
    OpenEffectFolder(EffectPlace),
    /// Повторить оборвавшуюся пробу эффекта из папки `folder`.
    CheckEffectAgain {
        folder: String,
    },
    /// Положить эффект на выбранный клип.
    AddClipEffect {
        effect: Id,
    },
    /// Поставить переход на склейку выбранных клипов.
    AddTransition {
        effect: Id,
    },
}

impl LibraryAction {
    /// Ставит новое под курсор времени: что выделено, ему не важно. Тогда это сказано и на плитке.
    pub const fn at_playhead(&self) -> Option<&'static str> {
        match self {
            Self::AddEffectLayer { .. } | Self::CreateChart { .. } => Some(deed::UNDER_PLAYHEAD),
            _ => None,
        }
    }

    /// Имена языка, до которых доводит нажатие. Пусто — оно открывает что-то в самом окне и проекта не трогает.
    pub fn leads_to(&self) -> &'static [&'static str] {
        match self {
            Self::PlaceSource { .. } => &["material.place"],
            Self::SetProxyWish { .. } | Self::ToggleFavorite { .. } => &["settings.set"],
            Self::ImportFiles | Self::ImportDrawing | Self::RetryImport { .. } => &["media.import"],
            Self::PlaceTemplate(_) => &["template.accept"],
            Self::RenameTemplate { .. } => &["shelf.rename"],
            Self::RemoveTemplate(_) => &["shelf.remove"],
            Self::DeleteSource { .. } => &["media.remove"],
            Self::DeleteCompound { .. } => &["graphic.remove"],
            Self::RelinkTable(_) => &["table.refresh"],
            Self::DeleteTable(_) => &["table.remove"],
            Self::SetSourceColor(_) => &["media.set_color"],
            Self::RelinkSource { .. } => &["media.source.relink"],
            Self::CreateTitle
            | Self::CreateSubtitle
            | Self::CreateStyledTitle(_)
            | Self::CreateCounter
            | Self::PlaceDrawing(_)
            | Self::CreateParticles(_)
            | Self::CreateWorldPiece(_) => &["clip.connect"],
            // Пером сперва рисуют: линия ляжет на монтаж, когда её закончат.
            Self::CreateShape(ShapeKind::Path) => &[],
            Self::CreateShape(_) => &["clip.connect"],
            Self::PlaceInstrument(_) => &["instrument.place"],
            Self::CreateChart { .. } => &["chart.add", "clip.connect"],
            Self::PickLutFile | Self::AddLut { .. } | Self::AddClipEffect { .. } => {
                &["effect.add", "effect.add_layer"]
            }
            Self::AddEffectLayer { .. } => &["effect.add_layer"],
            Self::UseEffect { action, .. } => action.leads_to(),
            // На свободном краю клипа переход — это движение самого клипа.
            Self::AddTransition { .. } => &["transition.add", "motion.add"],
            Self::Transcript(action) => action.leads_to(),
            Self::CancelImport { .. }
            | Self::OpenTemplateFolder
            | Self::OpenTable(_)
            | Self::OpenCompound { .. }
            | Self::PreviewEffect { .. }
            | Self::OpenEffectFolder(_)
            | Self::CheckEffectAgain { .. } => &[],
        }
    }
}

impl TranscriptAction {
    /// Имена языка, до которых доводит нажатие.
    pub const fn leads_to(&self) -> &'static [&'static str] {
        match self {
            Self::Start => &["speech.transcribe", "models.fetch"],
            Self::Stop => &["speech.stop"],
            Self::ChooseModel(_) => crate::widgets::deed::OWNER_ONLY,
            Self::ToggleKeepMusic => &["settings.set"],
            Self::Cut => &["timeline.remove_ranges"],
            Self::Restore => &["timeline.restore_cuts"],
            Self::Correct | Self::Fix(_) => &["media.fix_speech"],
            Self::CreateCaptions(_) => &["captions.place"],
            Self::ExportSubtitles => &["captions.export"],
            Self::Gaps(action) => action.leads_to(),
            Self::GoTo(_) => &["player.seek"],
            Self::Select(_) | Self::StopCorrecting => &[],
        }
    }
}

impl GapsAction {
    /// Имена языка, до которых доводит нажатие.
    pub const fn leads_to(&self) -> &'static [&'static str] {
        match self {
            Self::SetRules(_) => &["settings.set"],
            Self::Return(_) => &["timeline.restore_cuts"],
            Self::Shorten => &["timeline.remove_ranges"],
            Self::Toggle(_) => &["player.seek"],
            Self::Listen => &["player.play", "player.seek"],
            Self::StopListening => &["player.pause"],
            Self::Open | Self::Close => &[],
        }
    }
}
