//! Владелец документа: единственная точка монтажных изменений.
//!
//! Контроллер держит `Project` и применяет команды. Он не знает, кто их отправил:
//! кнопка, shortcut или контекстное меню идут одним путём и получают один результат.
//! Декодер, превью и медиасервисы сюда не входят: контроллер документа не владеет воспроизведением.

// Импортируем типы документа, которые нужны применению команд.
use crate::model::project::{EditOutcome, Project};

// Импортируем типизированные команды монтажа.
use super::command::EditorCommand;
// Импортируем причины отказа команд.
use super::error::CommandError;
// Импортируем описание изменения и ревизию через реэкспорт модуля.
use super::{CommandOutcome, DocumentRevision};
// Импортируем описание изменения документа.
use super::outcome::DocumentChange;

// Владелец документа проекта: хранит его и применяет команды монтажа.
#[derive(Debug)]
pub struct EditorController {
    // Единственный документ, который контроллер меняет командами.
    document: Project,
    // Ревизия документа: растёт только на настоящем изменении.
    revision: DocumentRevision,
}

// Реализация владельца документа.
impl EditorController {
    // Открываем контроллер над готовым документом: документ приходит из набора или файла проекта.
    pub const fn new(document: Project) -> Self {
        // До первой команды документ стоит на начальной ревизии.
        Self {
            document,
            revision: DocumentRevision::INITIAL,
        }
    }

    // Отдаём документ только для чтения: изменяемого доступа наружу у контроллера нет.
    pub const fn document(&self) -> &Project {
        // Возвращаем документ без копирования и без права на правку.
        &self.document
    }

    // Отдаём текущую ревизию документа: по ней превью и сохранение проверяют актуальность (шаги 04, 06).
    #[allow(dead_code)]
    pub const fn revision(&self) -> DocumentRevision {
        // Возвращаем ревизию, на которой стоит документ.
        self.revision
    }

    // Применяем команду к документу и описываем произошедшее.
    // Отказ не оставляет частичных изменений: документ либо меняется целиком, либо не меняется.
    pub fn apply(&mut self, command: EditorCommand) -> Result<CommandOutcome, CommandError> {
        // Применяем команду к единственному документу владельца.
        let change = apply_one(&mut self.document, command)?;
        // Дополняем изменение ревизией документа.
        Ok(self.finish(change))
    }

    // Завершаем команду: ревизия растёт только тогда, когда документ действительно изменился.
    fn finish(&mut self, change: DocumentChange) -> CommandOutcome {
        // No-op не двигает ревизию: иначе превью и статистика сохранения обманывались бы.
        if !change.is_unchanged() {
            // Документ изменился: переходим на следующую ревизию.
            self.revision = self.revision.advanced();
        }
        // Возвращаем результат вместе с актуальной ревизией.
        CommandOutcome::new(self.revision, change)
    }
}

// Применяем одну команду к документу.
// Функция не знает про ревизию и историю: их ведёт владелец документа.
fn apply_one(
    // Документ, к которому применяется команда: живой или временная копия группы.
    document: &mut Project,
    // Команда монтажа.
    command: EditorCommand,
) -> Result<DocumentChange, CommandError> {
    // Разбираем команду по видам: каждая описывает одно намерение.
    match command {
        // Группу применяем на копии документа: части не должны расходиться.
        EditorCommand::Group(parts) => apply_parts(document, parts),
        // Вставка клипа: дорожка, источник и время проверяются владельцем документа.
        EditorCommand::InsertClip { track, spec } => document
            .add_clip(track, spec)
            .map(|clip| DocumentChange::ClipInserted { track, clip })
            .map_err(CommandError::Clip),
        // Удаление клипа: описание изменения помнит, какой именно клип исчез.
        EditorCommand::DeleteClip { clip } => document
            .delete_clip(clip)
            .map(|removed| DocumentChange::ClipDeleted { clip: removed.id() })
            .map_err(CommandError::Clip),
        // Разрез клипа: левая часть сохраняет идентификатор, правая получает новый.
        EditorCommand::SplitClip { clip, at } => document
            .split_clip(clip, at)
            .map(|right| DocumentChange::ClipSplit { left: clip, right })
            .map_err(CommandError::Clip),
        // Переезд клипа: описание называет клип и дорожку, на которой он оказался.
        EditorCommand::MoveClip {
            clip,
            to_track,
            start,
        } => document
            .move_clip(clip, to_track, start)
            .map(|outcome| edited(outcome, DocumentChange::ClipMoved { clip, to_track }))
            .map_err(CommandError::Clip),
        // Обрезка края: описание называет клип и сдвинутый край.
        EditorCommand::TrimClip { clip, edge, at } => document
            .trim_clip(clip, edge, at)
            .map(|outcome| edited(outcome, DocumentChange::ClipTrimmed { clip, edge }))
            .map_err(CommandError::Clip),
        // Правка свойств клипа: стиль приходит готовым значением.
        EditorCommand::SetClipStyle { clip, style } => document
            .set_clip_style(clip, style)
            .map(|outcome| edited(outcome, DocumentChange::ClipStyleChanged { clip }))
            .map_err(CommandError::Clip),
        // Правка скорости клипа.
        EditorCommand::SetClipSpeed { clip, speed } => document
            .set_clip_speed(clip, speed)
            .map(|outcome| edited(outcome, DocumentChange::ClipSpeedChanged { clip }))
            .map_err(CommandError::Clip),
        // Правка состояния дорожки: видимость, блокировка или звук.
        EditorCommand::SetTrackState { track, state } => document
            .set_track_state(track, state)
            .map(|outcome| edited(outcome, DocumentChange::TrackStateChanged { track }))
            .map_err(CommandError::Clip),
        // Замена настроек проекта: настройки приходят уже проверенными.
        EditorCommand::SetProjectSettings { settings } => Ok(edited(
            // Настройки проверяются конструкторами `ProjectSettings`, а не здесь.
            document.set_settings(settings),
            // Подпись изменения: настройки проекта заменены.
            DocumentChange::SettingsChanged,
        )),
        // Новый маркер на линейке.
        EditorCommand::AddMarker { at } => document
            .add_marker(at)
            .map(|marker| DocumentChange::MarkerAdded { marker })
            .map_err(CommandError::Marker),
        // Сдвиг маркера по линейке.
        EditorCommand::MoveMarker { marker, at } => document
            .move_marker(marker, at)
            .map(|outcome| edited(outcome, DocumentChange::MarkerMoved { marker }))
            .map_err(CommandError::Marker),
        // Снятие маркера с линейки.
        EditorCommand::DeleteMarker { marker } => document
            .delete_marker(marker)
            .map(|removed| DocumentChange::MarkerDeleted {
                marker: removed.id(),
            })
            .map_err(CommandError::Marker),
    }
}

// Применяем группу команд на копии документа: либо все части, либо ни одна.
fn apply_parts(
    // Документ, который меняется только при полном успехе группы.
    document: &mut Project,
    // Части группы в порядке применения.
    parts: Vec<EditorCommand>,
) -> Result<DocumentChange, CommandError> {
    // Копия документа отделяет попытку группы от настоящего документа.
    // Копия делается на явную групповую команду, а не на каждый кадр отрисовки.
    let mut staged = document.clone();
    // Собираем описания изменений частей в порядке команд.
    let mut changes = Vec::with_capacity(parts.len());
    // Применяем части по порядку к копии документа.
    for (part, command) in parts.into_iter().enumerate() {
        // Разбираем результат части, называя её номер при отказе.
        match apply_one(&mut staged, command) {
            // Часть применилась: запоминаем её изменение.
            Ok(change) => changes.push(change),
            // Отказ любой части отменяет группу целиком: копия просто выбрасывается.
            Err(cause) => {
                return Err(CommandError::Group {
                    part,
                    cause: Box::new(cause),
                });
            }
        }
    }
    // Схлопываем изменения частей в одно описание.
    let change = DocumentChange::group(changes);
    // Копия становится документом только после успеха всех частей группы.
    if !change.is_unchanged() {
        // Переносим готовый результат в живой документ одним присваиванием.
        *document = staged;
    }
    // Возвращаем описание изменения группы.
    Ok(change)
}

// Превращаем итог правки в описание изменения: no-op остаётся no-op.
fn edited(
    // Итог правки значения из модели документа.
    outcome: EditOutcome,
    // Описание изменения, если значение действительно поменялось.
    change: DocumentChange,
) -> DocumentChange {
    // Разбираем два честных исхода правки.
    match outcome {
        // Значение изменилось: описываем изменение для интерфейса и истории.
        EditOutcome::Changed => change,
        // Значение уже было таким: документ остался прежним.
        EditOutcome::Unchanged => DocumentChange::Unchanged,
    }
}
