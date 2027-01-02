//! До чего окно достучалось в ядре: проверка нажимает на управление и смотрит, какое имя языка оно исполнило.
//!
//! Записывают это двери, через которые окно правит документ, заказывает работы и меняет настройки, полки и ветки: их немного, и мимо них оно до ядра не
//! доходит. Окно проверки рисует и исполняет в одном потоке, поэтому записи соседних проверок не смешиваются.
use crate::{
    editor::EditorCommand,
    shelves::Deed,
    state::player::TransportAction,
    workspace::{WorkspaceSettings, changed_settings},
};
use operations::Operation;
use std::{cell::RefCell, collections::BTreeSet, fs::OpenOptions, io::Write as _};

thread_local! {
    static REACHED: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
}

/// Окно исполняет это имя.
pub(super) fn note(name: &str) {
    REACHED.with_borrow_mut(|reached| reached.insert(name.to_owned()));
    write_down(name);
}

/// В этот файл окна всех проверок пишут, что исполнили: так видно, какая проверка до какого имени доходит.
pub(super) const WRITTEN_TO: &str = "FASTICREATOR_REACHED";

/// Строка журнала: имя проверки, табуляция, имя языка. Потоки проверок зовутся именами самих проверок.
fn write_down(name: &str) {
    let Some(path) = std::env::var_os(WRITTEN_TO) else {
        return;
    };
    let whose = std::thread::current();
    let line = format!("{}\t{name}\n", whose.name().unwrap_or_default());
    let file = OpenOptions::new().append(true).create(true).open(path);
    file.and_then(|mut file| file.write_all(line.as_bytes()))
        .expect("журнал исполненного");
}

/// Окно правит документ. Несколько правок одним пакетом — это имена каждой из них.
pub(super) fn note_command(command: &EditorCommand) {
    if let EditorCommand::Group(commands) = command {
        commands.iter().for_each(note_command);
    } else {
        note(Operation::write(command).name());
    }
}

/// Так в журнале названа настройка, которую меняет только человек за окном: программе до неё не достучаться, и имени у неё нет.
pub(super) const OWNER_ONLY: &str = "(решает только владелец)";

/// Окно сменило настройки: какие именно, видно по ним самим.
pub(super) fn note_settings(before: &WorkspaceSettings, now: &WorkspaceSettings) {
    for setting in changed_settings(before, now) {
        note(if setting.is_closed() {
            OWNER_ONLY
        } else {
            "settings.set"
        });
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
        // На полку таблица цвета не ложится: в проект её положит следующая правка. Пустую папку шаблонов заводят, чтобы человек положил в неё файлы.
        Deed::ReadTable { .. } | Deed::PrepareTemplatesFolder | Deed::Panic => {}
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
