//! Единая точка монтажных изменений.
//!
//! Владелец документа — [`EditorController`]: он хранит `Project`, применяет типизированные
//! команды, ведёт историю правок и контрольную точку сохранения. Интерфейс получает документ
//! только на чтение ([`EditorController::document`]) и отправляет действия ([`EditorAction`]):
//! прямых правок из панелей нет, второго пути изменений тоже.
//!
//! Границы модуля:
//! - контроллер владеет документом, историей изменений документа и признаком несохранённых правок;
//! - история хранит снимки состояний, а не обратные команды, поэтому Undo возвращает документ
//!   буквально: те же идентификаторы и те же диапазоны. Если после правки документ менял другой автор, отмена
//!   становится слиянием и чужого не трогает;
//! - жест пользователя — состояние редактирования: пока он открыт, история ждёт подтверждения;
//! - медиасервисы (декодер, анализ, seek) сюда не входят: декодер не владеет монтажом,
//!   и Undo/Redo к нему не обращаются;
//! - выделение, hover и активный жест интерфейса как таковой живут в состоянии окна,
//!   а не в содержимом файла проекта.

/// Работа из ветки входит в документ.
mod acceptance;
// Подмодуль действий интерфейса: единый маршрут кнопки, shortcut и меню.
mod action;
mod applying;
/// Правка от прежней версии: готовят её в стороне, пока документ идёт дальше.
mod aside;
/// Кто правит документ и как называет свою операцию.
mod author;
// Пакет команд: общий итог, номера и отказ.
mod batch;
// Снимки, которые держат рядом с историей ради её правок.
mod beside;
// На каких ответах расчётов стоит правка.
mod basis;
/// Дела, которые выпуск версии оставляет на потом.
mod chores;
// Подмодуль типизированных команд монтажа.
mod command;
mod compounds;
mod family;
// Подмодуль владельца документа: применение команд, жесты и история.
/// Спор двух авторов: что было, что стало и что предложено.
mod conflict;
mod controller;
// Подмодуль причин отказа команд.
mod error;
/// Посчитанное до выпуска версии.
mod foreseen;
// Подмодуль жеста пользователя: начало, подтверждение и отмена редактирования.
mod gesture;
/// Жест, который двигают в стороне от документа.
mod gesture_draft;
mod ground;
// Подмодуль истории правок: снимки состояний, Undo/Redo и граница памяти.
/// Правка цвета прямо на кадре.
pub mod color_grip;
pub mod color_match;
pub mod color_pick;
/// Правка вида клипа с учётом ключевых кадров.
pub mod copies_edit;
pub mod follow_edit;
mod history;
/// Шаг по истории, который не трогает чужого.
mod history_step;
pub mod instrument_edit;
pub mod mask_edit;
pub mod particles_edit;
pub mod physics_edit;
pub mod pin_edit;
pub mod shape_edit;
pub mod speed_edit;
pub mod style_edit;
pub mod text_edit;
/// Правка перехода вместе с переходом связанного звука.
pub mod transition_edit;
pub mod volume_edit;
// Подмодуль описания изменения документа и ревизии.
mod outcome;
mod property_edits;
mod publish;
mod rebase;
mod rehearsal;
mod reverting;
// Подмодуль контрольной точки сохранения и признака несохранённых правок.
mod savepoint;
/// Последние версии документа: кто и что в каждой записал.
mod versions;
mod weights;
// Подмодуль тестов контроллера: собирается только для cargo test.
#[cfg(test)]
pub(crate) mod tests;

// Отдаём наружу действия интерфейса.
pub use action::EditorAction;
// Отдаём наружу команды и причины отказа команд.
pub use command::EditorCommand;
pub use compounds::CompoundEdit;
pub use copies_edit::CopiesEdit;
pub use family::FamilyEdit;
pub use particles_edit::ParticlesEdit;
pub use physics_edit::PhysicsEdit;
pub use pin_edit::PinEdit;
// Отдаём наружу причины отказа команд.
pub use error::CommandError;
// Отдаём наружу итоги жеста и причину отказа его начала.
pub use gesture::{GestureError, GestureOutcome, GestureStamp, StampError};
// Всё, что нужно нескольким клиентам одного документа.
pub use acceptance::{Acceptance, NotAccepted, Work};
pub use aside::{Outdated, Ready, Standpoint, Unprepared};
pub use author::{Author, Operation, Signature};
pub use chores::{Chore, Done, Leftovers, Subject as ChoreSubject};
pub use conflict::{Cause, Conflict, Contested};
pub use gesture_draft::{FinishedGesture, GestureDraft, SeenGesture};
// Отдаём наружу историю правок: итоги Undo/Redo и причину отказа.
pub use history::{
    Direction, HistoryError, HistoryLimits, HistoryOutcome, HistorySize, PastEdit, PastWork,
};
pub use history_step::{HistoryStep, PreparedStep};
pub use versions::{LastWrite, Records, Write};
// Отдаём наружу описание изменения и ревизию документа.
pub use outcome::{CommandOutcome, DocumentChange, DocumentRevision};
// Отдаём наружу состояние сохранности документа для интерфейса и метку записи.
pub use savepoint::{
    AutosaveBegin, AutosaveScope, CountBegin, DocumentOrigin, SaveBegin, SaveState, SaveTarget,
    SaveTicket,
};
// Отдаём наружу владельца документа.
pub use basis::{Basis, apply_batch_to, apply_to};
pub use batch::Batch;
pub use beside::Beside;
pub use controller::{EditorController, Former, Opening, Sprout};
pub use publish::{Edited, Prepared};
pub use rehearsal::Rehearsal;
pub use reverting::{Reverted, Reverting, Unwanted};
