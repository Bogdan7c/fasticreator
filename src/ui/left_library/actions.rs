//! Что панель библиотеки просит у приложения.
//!
//! Панель ничего не делает сама: она читает документ и возвращает намерения. Импорт, удаление
//! источника и работа с очередью — не правки документа, поэтому у библиотеки свой язык намерений,
//! а не команды монтажа. Приложение переводит их в команды владельца документа и в вызовы
//! медиаслужбы: так одна и та же кнопка не заводит второй путь правки.
//!
//! Тексты для пользователя здесь не живут: подписи приходят из `ui::notices`.

// Импортируем устойчивые идентификаторы: намерения адресуются значениями.
use crate::model::creative::{EffectKind, TransitionKind};
use crate::model::ids::MediaId;
use crate::model::ids::TransitionId;
use crate::model::time::Time;

// Импортируем строку очереди импорта.
use crate::library::ImportId;

// Намерение панели библиотеки.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryAction {
    // Открыть диалог выбора файлов и поставить выбранные файлы в очередь импорта.
    ImportFiles,
    // Убрать источник из библиотеки: политика удаления решается приложением.
    DeleteSource {
        // Источник, который убирают.
        media: MediaId,
    },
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
    CreateManualText,
    // Создать ручной subtitle: он не смешивается с title catalog.
    CreateManualSubtitle,
    // Запустить synthetic auto-caption task; текст появится только после completion executor-а.
    StartAutoCaptionMock,
    // Добавить typed effect/filter выбранному visual-клипу.
    AddClipEffect {
        kind: EffectKind,
    },
    // Добавить typed transition на boundary двух выбранных клипов.
    AddTransition {
        kind: TransitionKind,
    },
    // Поменять длительность сохранённого transition после проверки boundary моделью.
    SetTransitionDuration {
        transition: TransitionId,
        duration: Time,
    },
    // Удалить transition явно. Удаление клипа очищает его отдельно в модели.
    RemoveTransition {
        transition: TransitionId,
    },
}
