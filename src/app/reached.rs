//! До чего окно достучалось в ядре: проверка нажимает на управление и смотрит, какие имена языка оно исполнило, о ком, сколько раз и чем это кончилось.
//!
//! Записывают это двери, через которые окно правит документ, заказывает работы и меняет настройки, полки и ветки: их немного, и мимо них оно до ядра не
//! доходит. Пишут после ответа: просьба, в которой отказали, не исполнение. Окно проверки рисует и исполняет в одном потоке, поэтому записи соседних проверок не
//! смешиваются.
use crate::{
    editor::{CommandOutcome, EditorCommand},
    preferences::tree::tree_of,
    session::works::Ticket,
    shelves::{Deed, Exported, NotDone},
    state::player::{ShuttleDirection, TransportAction},
    widgets::deed::word,
    workspace::{WorkspaceSettings, changed_settings},
};
use kernel::Refused;
use operations::Operation;
use serde::Serialize;
use serde_json::Value;
use std::{cell::RefCell, collections::BTreeSet, fmt::Debug, fs::OpenOptions, io::Write as _};

thread_local! {
    static REACHED: RefCell<Vec<Reached>> = const { RefCell::new(Vec::new()) };
}

/// Одна просьба окна.
#[derive(Clone, Debug)]
pub(super) struct Reached {
    pub(super) name: String,
    /// Все слова её входа: объекты («clip:12»), имена настроек, вещей на полках и видов. По ним видно, о ком она.
    pub(super) words: BTreeSet<String>,
    pub(super) end: End,
}

/// Чем просьба кончилась.
#[derive(Clone, Debug)]
pub(super) enum End {
    Done,
    /// Приняли, но менять было нечего.
    Same,
    /// Кадр под рукой. Записью истории всё движение станет один раз, когда руку отпустят.
    Shown,
    Refused(String),
    /// Работу заказали. Взяли ли её, знает билет.
    Asked(Ticket),
    /// Просьба ушла хозяину полок, ответит он позже.
    Handed,
}

impl End {
    pub(super) fn of<Answer, Why: Debug>(answer: &Result<Answer, Why>) -> Self {
        match answer {
            Ok(_) => Self::Done,
            Err(why) => Self::Refused(format!("{why:?}")),
        }
    }
}

/// Окно исполняет это имя, и говорить о ком не о чем: просмотр, запись голоса.
pub(super) fn note(name: &str) {
    note_about(name, [], End::Done);
}

pub(super) fn note_about(name: &str, words: impl IntoIterator<Item = String>, end: End) {
    if !matches!(end, End::Refused(_)) {
        write_down(name);
    }
    let words = words.into_iter().map(|own| word(&own)).collect();
    let name = name.to_owned();
    REACHED.with_borrow_mut(|reached| reached.push(Reached { name, words, end }));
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

/// Слова входа: строки и имена полей, на любой глубине.
fn words_in(input: &Value, words: &mut BTreeSet<String>) {
    match input {
        Value::String(word) => {
            words.insert(word.clone());
        }
        Value::Array(items) => items.iter().for_each(|item| words_in(item, words)),
        Value::Object(fields) => {
            for (name, value) in fields {
                words.insert(name.clone());
                words_in(value, words);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

fn words_of(input: &impl Serialize) -> BTreeSet<String> {
    let input = serde_json::to_value(input).expect("вход просьбы записывается");
    let mut words = BTreeSet::new();
    words_in(&input, &mut words);
    words
}

/// Правка до того, как её отдали: имена и слова каждой, если правок в ней несколько.
pub(super) struct Written(Vec<(String, BTreeSet<String>)>);

pub(super) fn written(command: &EditorCommand) -> Written {
    fn gather(command: &EditorCommand, into: &mut Written) {
        if let EditorCommand::Group(commands) = command {
            commands.iter().for_each(|own| gather(own, into));
        } else {
            let (name, input) = Operation::write(command).print();
            into.0.push((name, words_of(&input)));
        }
    }
    let mut written = Written(Vec::new());
    gather(command, &mut written);
    written
}

/// Документ ответил на правку.
pub(super) fn note_edit(written: Written, answer: &Result<CommandOutcome, Refused>) {
    let end = match answer {
        Ok(outcome) if outcome.is_unchanged() => End::Same,
        answer => End::of(answer),
    };
    note_each(written, &end);
}

/// Документ показал кадр под рукой.
pub(super) fn note_frame<Frame>(written: Written, answer: &Result<Frame, Refused>) {
    let end = match answer {
        Ok(_) => End::Shown,
        Err(why) => End::Refused(format!("{why:?}")),
    };
    note_each(written, &end);
}

fn note_each(written: Written, end: &End) {
    for (name, words) in written.0 {
        note_about(&name, words, end.clone());
    }
}

/// Окно заказало работу. `input` пуст, когда её вход станет известен только из итога прежней.
pub(super) fn note_work(name: &str, input: &Value, ticket: &Ticket) {
    note_about(name, words_of(input), End::Asked(ticket.clone()));
}

/// Так в журнале названа настройка, которую меняет только человек за окном: программе до неё не достучаться, и имени у неё нет.
pub(super) const OWNER_ONLY: &str = "(решает только владелец)";

/// Окно сменило настройки: какие именно, видно по ним самим. `action` — чем: поставило значение или вернуло обычное.
pub(super) fn note_settings(before: &WorkspaceSettings, now: &WorkspaceSettings, action: &str) {
    for setting in changed_settings(before, now) {
        let name = if setting.is_closed() {
            OWNER_ONLY
        } else {
            action
        };
        // Новое значение тоже в счёт: по нему видно, какой эффект попал в любимые.
        let mut words = words_of(setting.value_in(&tree_of(now)));
        words.insert(setting.name.clone());
        note_about(name, words, End::Done);
    }
}

/// Окно просит хозяина полок.
pub(super) fn note_deed(deed: &Deed) {
    let name = match deed {
        Deed::Put { .. } => "shelf.put",
        Deed::Rename { .. } => "shelf.rename",
        Deed::Remove { .. } => "shelf.remove",
        Deed::Import { .. } => "shelf.import",
        Deed::Export { .. } => "shelf.export",
        // На полку таблица цвета не ложится: в проект её положит следующая правка. Пустую папку шаблонов заводят, чтобы человек положил в неё файлы.
        Deed::ReadTable { .. } | Deed::PrepareTemplatesFolder | Deed::Panic => return,
    };
    let item = match deed {
        Deed::Put { item, .. }
        | Deed::Rename { item, .. }
        | Deed::Remove { item, .. }
        | Deed::Export {
            what: Exported::Item { item, .. },
            ..
        } => Some(item),
        _ => None,
    };
    // Набор настроек зовётся вместе со своим эффектом: «Тепло» есть и у цвета, и у свечения.
    let words = item.map(|item| item.effect.iter().chain([&item.name]).cloned());
    let words = words.into_iter().flatten();
    let effect = match deed {
        Deed::Export {
            what: Exported::Effect { id, .. },
            ..
        } => Some(id.as_str().to_owned()),
        _ => None,
    };
    note_about(name, words.chain(effect), End::Handed);
}

/// Вместо имени у отказа полок: имя уже записано, когда просьба ушла.
pub(super) const SHELF: &str = "полка";

/// Хозяин полок отказал. О какой из просьб речь, знает тот, кто её ждал.
pub(super) fn note_refused_by_shelf(why: &NotDone) {
    note_about(SHELF, [], End::Refused(format!("{why:?}")));
}

/// Человек нажал на запись голоса: началась ли она.
pub(super) fn note_voice(has_begun: bool) {
    let end = match has_begun {
        true => End::Done,
        false => End::Refused("запись не началась".to_owned()),
    };
    note_about("voice.record", [], end);
}

/// Окно ведёт просмотр. Вид кадра и звук монитора — дело самого окна.
pub(super) fn note_transport(action: TransportAction, is_playing: bool) {
    match action {
        TransportAction::Pause | TransportAction::Shuttle(ShuttleDirection::Stop) => {
            note("player.pause")
        }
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

/// Всё, что записано с прошлого раза, по порядку.
pub(super) fn take() -> Vec<Reached> {
    REACHED.with_borrow_mut(std::mem::take)
}
