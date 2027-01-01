//! До чего окно достучалось в ядре: проверка нажимает на управление и смотрит, какое имя языка оно исполнило.
//!
//! Записывают это двери, через которые окно правит документ, заказывает работы и меняет настройки, полки и ветки: их немного, и мимо них оно до ядра не
//! доходит. Окно проверки рисует и исполняет в одном потоке, поэтому записи соседних проверок не смешиваются.
use crate::{editor::EditorCommand, shelves::Deed, state::player::TransportAction};
use operations::Operation;
use std::{cell::RefCell, collections::BTreeSet};

thread_local! {
    static REACHED: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

/// Окно исполняет это имя.
pub(super) fn note(name: &str) {
    REACHED.with_borrow_mut(|reached| reached.insert(name.to_owned()));
}

/// Окно правит документ. Несколько правок одним пакетом — это имена каждой из них.
pub(super) fn note_command(command: &EditorCommand) {
    if let EditorCommand::Group(commands) = command {
        commands.iter().for_each(note_command);
    } else {
        note(Operation::write(command).name());
    }
}

/// Окно просит хозяина полок.
pub(super) fn note_deed(deed: &Deed) {
    match deed {
        Deed::Put { .. } => note("shelf.put"),
        Deed::Rename { .. } => note("shelf.rename"),
        Deed::Remove { .. } => note("shelf.remove"),
        Deed::Import { .. } => note("shelf.import"),
        Deed::Export { .. } => note("shelf.export"),
        // На полку таблица цвета не ложится: в проект её положит следующая правка.
        Deed::ReadTable { .. } | Deed::Panic => {}
    }
}

/// Окно ведёт просмотр. Вид кадра и звук монитора — дело самого окна.
pub(super) fn note_transport(action: TransportAction, is_playing: bool) {
    match action {
        TransportAction::Pause => note("player.pause"),
        TransportAction::TogglePlayback if is_playing => note("player.pause"),
        TransportAction::TogglePlayback
        | TransportAction::Play(_)
        | TransportAction::Shuttle(_) => note("player.play"),
        TransportAction::Seek(_)
        | TransportAction::GoToStart
        | TransportAction::GoToEnd
        | TransportAction::StepFrames(_)
        | TransportAction::BeginScrub { .. }
        | TransportAction::UpdateScrub(_)
        | TransportAction::EndScrub(_) => note("player.seek"),
        TransportAction::FitToView
        | TransportAction::SetPreviewZoom(_)
        | TransportAction::ToggleAudioMonitoring => {}
    }
}

/// Всё, что записано с прошлого раза.
pub(super) fn take() -> BTreeSet<String> {
    REACHED.with_borrow_mut(std::mem::take)
}
