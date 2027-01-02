//! Слова о чужих программах: что им можно, чего они просят и что сделали.
use crate::{
    session::door::{ConnectorView, Deed, GateView, Held, Subject, Unwritten, What},
    session::services::media::speech,
    state::connections::StandingEdit,
};
use channel::Why;
use kernel::{Because, Origin, Ruling};
use protocol::{ClientRule, Decision, Grant, Question, Right, RuledRight};
use std::time::{Duration, SystemTime};

pub use super::action_words::{acted, wanted};

pub const ABOUT: &str =
    "Other programs can work in your project next to you. You decide what each one may do.";
pub const SECRET_ONCE: &str =
    "Give these two lines to the program. The secret is shown only once: copy it now.";
pub const CUSTOM: &str = "Its rights were made by hand. Choosing a step replaces them.";
pub const NO_FOLDERS: &str = "No folder: it cannot read or write files on your disk.";
/// Подпись у папки, диск которой не отвечает, и что это значит для программы.
pub const FOLDER_SILENT: &str = "Does not answer";
pub const SILENT_MEANS: &str = "Until it answers, this program is allowed nothing.";
/// Подпись у папки, в которой сейчас нельзя ни читать, ни писать.
pub const FOLDER_OFF: &str = "off";
/// Отнятое действует, а файл списка не записался. Говорят это у самой строки, пока это так.
pub const NOT_SAVED: &str = "Not saved";
/// Пока о строке пишут список.
pub const SAVING: &str = "Saving…";
/// То же у убранной папки и адреса: строка стоит на месте, но ничего уже не открывает.
const REMOVED: &str = "Removed";
const REMOVED_NOT_SAVED: &str = "Removed, not saved";
/// Объяснение один раз на карточку.
pub const NOT_SAVED_MEANS: &str = "The list of connections could not be written. What you took away \
     holds until you close the editor. Do it again once the file can be written.";

/// Подпись у убранной, но ещё стоящей в списке строки.
pub fn removed(view: &ConnectorView, subject: &Subject) -> Option<&'static str> {
    view.held.get(subject).map(|held| match held {
        Held::Writing => REMOVED,
        Held::NotSaved => REMOVED_NOT_SAVED,
    })
}

/// Пишут ли сейчас то, о чём спрашивают.
pub fn is_saving(unwritten: &Unwritten, is_about: impl Fn(&Subject) -> bool) -> bool {
    unwritten.saving.iter().any(is_about)
}

/// Последнее ли показанное по строке из всего, что о ней просили.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Settled,
    /// О строке есть просьба, которую ещё пишут или записать не вышло.
    Unsettled,
}

pub fn row_state(unwritten: &Unwritten, subject: &Subject) -> RowState {
    match unwritten.rows.contains(subject) {
        true => RowState::Unsettled,
        false => RowState::Settled,
    }
}

/// Что из щелчка просить: выбор, отличный от показанного, а по незаписанной строке — любой, иначе щелчок, отменяющий
/// прошенное, пропал бы.
pub fn worth_asking<T: PartialEq>(
    clicked: Option<T>,
    shown: Option<&T>,
    row: RowState,
) -> Option<T> {
    clicked.filter(|choice| row == RowState::Unsettled || shown != Some(choice))
}

/// Есть ли среди отнятого незаписанное, о котором спрашивают.
pub fn is_unsaved(view: &ConnectorView, is_about: impl Fn(&Subject) -> bool) -> bool {
    let mut held = view.held.iter();
    held.any(|(subject, held)| *held == Held::NotSaved && is_about(subject))
}

/// Общий срок на карточке не всё: у части прав он записан свой, и его правят не здесь.
pub const OWN_TERMS: &str =
    "Some rights end sooner: they have a term of their own. See All rights.";
pub const SEE_SETTINGS: &str = "See the editor settings";
pub const CHANGE_SETTINGS: &str = "Change the editor settings";
pub const ABOUT_SETTINGS: &str =
    "Theme, playback, noise and the like. Connections, autosave and disk space stay yours.";
pub const CHANGE_SHELVES: &str = "Change your presets";
pub const EXPORT_VIDEO: &str = "Export video";
pub const OWN_EFFECTS: &str = "Bring its own effects";
pub const NO_RIGHTS_TO_NARROW: &str = "It has no rights to narrow.";
pub const UNTIL_DISCONNECT: &str = "Until it disconnects";
pub const DENIED_BUT_HERE: &str = "Denied for the program, but you allowed it until it disconnects";
pub const NEW_CONNECTIONS_TOO: &str = "New connections of this program too";
pub const ABOUT_SHELVES: &str = "Presets, curves, title styles, templates, LUTs and fonts are shared by all your projects. \
     A removed preset, curve or style is gone for good.";
pub const DOWNLOAD_MODELS: &str = "Download models";
pub const ABOUT_MODELS: &str = "Neural networks from the editor’s own list. The editor goes online for them, and some take gigabytes of your disk.";
pub const NOBODY: &str = "Nothing is connected yet.";
pub const ENGINEERING_NOW: &str = "Captures, speed and memory settings now need “Engineering”";
pub const ALL_RIGHTS: &str = "All rights…";
pub const HIDE_RIGHTS: &str = "Hide rights";
pub const NEWCOMERS_LIMITED: &str = "New connections of this program stay limited";
/// Потолок живёт в памяти ядра: перезапуск редактора начинает без него.
pub const NEWCOMERS_FORGOTTEN: &str = "Restarting the editor forgets this.";
pub const WEARING_DROPS: &str =
    "A role replaces this program’s own “Yes” and “Ask”. Its “No”, time and folders stay.";
pub const NO_FOLDER_YET: &str = "Add a folder first: files are allowed only inside folders.";
/// Строки об одном праве говорят разное: переключатель не показывает ни одного ответа.
pub const MIXED_ANSWERS: &str = "Mixed: the answer differs from place to place";
pub const MIXED_LIMITS: &str = "Mixed";
pub const TIME_IS_OVER: &str = "Its time is over";
pub const STILL_KEPT_OUT: &str = "Its time or folders still keep it out";
pub const FOLDER_UNREADABLE: &str = "A folder of it cannot be read, so it is closed";
pub const BYTES_SPENT: &str = "Everything it was allowed to take is taken";
pub const LIFT_NEWCOMERS: &str = "Lift for new ones";
pub const TAKE_OFF_ROLE: &str = "Take off the role";
pub const MAKE_ROLE: &str = "Make a role from these rights";
pub const DELETE_ROLE: &str = "Delete role";
pub const NO_ROLE: &str = "No role";
pub const ABOUT_ROLES: &str =
    "One set of rights for several programs: change it here and it changes for all of them.";

/// Группы прав, как они стоят в полном списке: наблюдение, изменения, инженерные, внешние.
pub const GROUPS: [(&str, &[Right]); 4] = [
    (
        "Sees",
        &[
            Right::ReadProject,
            Right::ReadContent,
            Right::ReadFrames,
            Right::ReadSound,
            Right::ReadSources,
            Right::ReadSettings,
            Right::ReadTelemetry,
            Right::ReadDeep,
        ],
    ),
    (
        "Changes",
        &[
            Right::EditOwnVariant,
            Right::EditDirectly,
            Right::Merge,
            Right::SaveProject,
            Right::Export,
            Right::ControlPlayback,
            Right::ChangeSettings,
            Right::ChangeShelves,
        ],
    ),
    ("Engineering", &[Right::Engineering, Right::CompileShaders]),
    (
        "Outside",
        &[
            Right::ReadFiles,
            Right::WriteFiles,
            Right::Network,
            Right::Microphone,
            Right::RunPrograms,
        ],
    ),
];

/// Имя права в списке. У права, которое есть и на первом уровне, название то же самое: одно право — одно имя.
pub const fn title(right: Right) -> &'static str {
    match right {
        Right::ReadProject => "Project structure",
        Right::ReadContent => "Texts and names",
        Right::ReadFrames => "Frames",
        Right::ReadSound => "Sound",
        Right::ReadSources => "Original files",
        Right::ReadSettings => SEE_SETTINGS,
        Right::ReadTelemetry => "Speed counters",
        Right::ReadDeep => "Inside the engine",
        Right::EditOwnVariant => "Its own variant",
        Right::EditDirectly => "Your variants",
        Right::Merge => "Merge variants",
        Right::SaveProject => "Save project",
        Right::Export => EXPORT_VIDEO,
        Right::ControlPlayback => "Playback, pointing",
        Right::ChangeSettings => CHANGE_SETTINGS,
        Right::ChangeShelves => CHANGE_SHELVES,
        Right::Engineering => "Captures and speed",
        Right::CompileShaders => OWN_EFFECTS,
        Right::ReadFiles => "Read files",
        Right::WriteFiles => "Write files",
        Right::Network => DOWNLOAD_MODELS,
        Right::Microphone => "Microphone",
        Right::RunPrograms => "Run programs",
        _ => "Another right",
    }
}

/// Что именно станет видно или возможно: у чувствительных прав это сказано заранее.
pub const fn reveals(right: Right) -> Option<&'static str> {
    Some(match right {
        Right::ReadContent => {
            "Your titles, captions, spoken words, table cells, file names and paths."
        }
        Right::ReadFrames => "Pictures of your video, as you see them.",
        Right::ReadSound => "Your voice and music.",
        Right::ReadSources => "Whole copies of your original files.",
        Right::ReadDeep => "Pictures between effects and the full journal of what the editor did.",
        Right::Engineering => {
            "Captures from inside, clearing and measuring the cache, speed and memory settings."
        }
        Right::Network => "The editor goes online for it.",
        Right::Microphone => "Whatever your microphone hears.",
        Right::RunPrograms => "Other programs started on this computer.",
        _ => return None,
    })
}

/// Откуда взялся ответ ядра — словами окна.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Сказал владелец об этом коннекторе.
    Own,
    Role(String),
    /// Право на файлы разрешено, но у программы нет ни одной папки, поэтому не действует.
    NeedsFolder,
    /// Никто не называл: права нет.
    NotGiven,
}

impl Source {
    /// `worn` — имя роли, которую носит программа.
    pub fn of(ruling: &Ruling, worn: Option<&str>) -> Self {
        match (ruling.because, ruling.origin, worn) {
            (Because::NeedsFolder, ..) => Self::NeedsFolder,
            (_, Some(Origin::Own), _) => Self::Own,
            (_, Some(Origin::Role), Some(role)) => Self::Role(role.to_owned()),
            _ => Self::NotGiven,
        }
    }
}

/// Решение о праве и его причина полной фразой. `Ask` значит «каждый раз»: этого переключатель сам не говорит.
pub fn reason(decision: Decision, source: &Source) -> String {
    match (decision, source) {
        (Decision::Ask, Source::Role(name)) => format!("Role “{name}” asks you each time"),
        (Decision::Allow, Source::Role(name)) => format!("Allowed by role “{name}”"),
        (Decision::Deny, Source::Role(name)) => format!("Denied by role “{name}”"),
        (_, Source::NeedsFolder) => NO_FOLDER_YET.to_owned(),
        (Decision::Ask, _) => "You are asked each time".to_owned(),
        (_, Source::NotGiven) => "Not given".to_owned(),
        (Decision::Allow, Source::Own) => "Allowed by you".to_owned(),
        (Decision::Deny, Source::Own) => "Denied by you".to_owned(),
    }
}

/// Почему папка программы лежит без дела: право на файлы выключено переключателем или ролью, и новая папка его не включит.
pub fn folder_unused(ruling: &Ruling) -> Option<&'static str> {
    let is_off = ruling.decision == Decision::Deny
        && matches!(ruling.because, Because::Denied | Because::NotGranted);
    match ruling.right {
        Right::ReadFiles if is_off => Some("Reading files is off. Turn it on to use this folder."),
        Right::WriteFiles if is_off => Some("Writing files is off. Turn it on to use this folder."),
        _ => None,
    }
}

/// Причина под переключателем — только когда он сам её не показывает. `worn` — роль, которую носит программа:
/// при ней переключатель может стоять на «Role» и ничего не говорить о том, что из роли выходит.
pub fn shown_reason(ruling: &Ruling, worn: Option<&str>) -> Option<String> {
    // Отказ по сроку, месту или счёту переключатель не объясняет никогда.
    let kept_out = match ruling.because {
        Because::Expired => Some(TIME_IS_OVER),
        Because::FolderUnreadable => Some(FOLDER_UNREADABLE),
        Because::BytesSpent => Some(BYTES_SPENT),
        _ => None,
    };
    if let Some(why) = kept_out.filter(|_| ruling.decision == Decision::Deny) {
        return Some(why.to_owned());
    }
    let source = Source::of(ruling, worn);
    let told = || reason(ruling.decision, &source);
    match (&source, ruling.decision, worn) {
        (Source::Role(_) | Source::NeedsFolder, _, _) | (_, Decision::Ask, _) => Some(told()),
        // Свой запрет поверх роли: роль могла это разрешать.
        (Source::Own, Decision::Deny, Some(role)) => {
            Some(format!("{}, over role “{role}”", told()))
        }
        (Source::NotGiven, _, Some(role)) => Some(format!("Role “{role}” does not give it")),
        _ => None,
    }
}

/// Где и докуда действует то, что вышло, и где выходит иначе. `None` — без оговорок.
pub fn reach(ruling: &Ruling, now: u64) -> Option<String> {
    if ruling.decision == Decision::Deny {
        return None;
    }
    let mut parts = Vec::new();
    // Строк одного ответа бывает несколько: говорить надо обо всех вместе, а не о первой.
    let deciding = together(
        ruling
            .grants
            .iter()
            .filter(|own| own.decision == ruling.decision),
    );
    parts.extend(deciding.as_ref().and_then(|grant| limits(grant, now)));
    for (decision, told) in [
        (Decision::Deny, "No in some variants"),
        (Decision::Ask, "asks in some variants"),
    ] {
        let mut other = ruling.grants.iter();
        let is_narrower = |own: &Grant| own.decision == decision && !own.scope.variants.is_empty();
        if decision != ruling.decision && other.any(is_narrower) {
            parts.push(told.to_owned());
        }
    }
    let most = deciding.and_then(|grant| grant.scope.most_bytes);
    if let (Some(most), Some(left)) = (most, ruling.bytes_left)
        && left < most
    {
        parts.push(format!("{} left", about_size(left)));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Что открывают несколько строк вместе. Предел есть, только когда он есть у каждой: строка без него открывает всё. `None` —
/// строк нет.
fn together<'a>(mut rows: impl Iterator<Item = &'a Grant>) -> Option<Grant> {
    let mut all = rows.next()?.clone();
    for row in rows {
        let scope = &mut all.scope;
        widen(&mut scope.folders, &row.scope.folders);
        widen(&mut scope.variants, &row.scope.variants);
        scope.most_bytes = scope
            .most_bytes
            .zip(row.scope.most_bytes)
            .map(|(one, other)| one.max(other));
        scope.until = scope
            .until
            .zip(row.scope.until)
            .map(|(one, other)| one.max(other));
    }
    Some(all)
}

/// Пустой список мест значит «везде»: вместе с ним ограниченный ничего не добавляет.
fn widen<T: Clone + PartialEq>(places: &mut Vec<T>, more: &[T]) {
    if places.is_empty() || more.is_empty() {
        places.clear();
        return;
    }
    for place in more {
        if !places.contains(place) {
            places.push(place.clone());
        }
    }
}

/// Остаток не обязан быть круглым: мелкое отбрасывают, обещать лишнего нельзя.
fn about_size(bytes: u64) -> String {
    match bytes >> 20 {
        0 => format!("{bytes} B"),
        megabytes => format!("{megabytes} MB"),
    }
}

/// Пределы выдачи словами. `None` — их нет.
pub fn limits(grant: &Grant, now: u64) -> Option<String> {
    let scope = &grant.scope;
    if grant.decision == Decision::Deny {
        return None;
    }
    let mut parts = Vec::new();
    match scope.folders.len() {
        0 => {}
        1 => parts.push(format!("only in {}", scope.folders[0])),
        folders => parts.push(format!("only in {folders} folders")),
    }
    if !scope.variants.is_empty() {
        parts.push("only in some variants".to_owned());
    }
    if let Some(most) = scope.most_bytes {
        parts.push(format!("up to {}", size(most)));
    }
    if let Some(until) = scope.until {
        parts.push(left(until, now));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Объём крупнейшей мерой, в которой он целый.
pub fn size(bytes: u64) -> String {
    const STEPS: [(u64, &str); 3] = [(1 << 30, "GB"), (1 << 20, "MB"), (1 << 10, "KB")];
    // Только целой мерой без остатка: свой предел в 1536 МБ не должен читаться как «1 GB».
    let step = STEPS
        .iter()
        .find(|(step, _)| bytes >= *step && bytes.is_multiple_of(*step));
    match step {
        Some((step, unit)) => format!("{} {unit}", bytes / step),
        None => format!("{bytes} B"),
    }
}

/// Что владелец решил об одном подключении, одной строкой. `program` — что выходит по этому праву коннектору.
pub fn ruled(right: Right, decided: ClientRule, program: Option<&Ruling>) -> String {
    let name = title(right);
    let is_denied =
        program.is_some_and(|own| own.decision == Decision::Deny && own.origin.is_some());
    let is_kept_out =
        program.is_some_and(|own| own.decision != Decision::Allow && !own.can_be_lifted);
    match decided {
        ClientRule::AllowWhileHere if is_kept_out => {
            format!("{name}: you allowed it, but its time or folders still keep it out")
        }
        ClientRule::AllowWhileHere if is_denied => {
            format!("{name}: denied for the program, but you allowed it until it disconnects")
        }
        ClientRule::AllowWhileHere => format!("{name}: you allowed it until it disconnects"),
        ClientRule::Deny => format!("{name}: you denied this connection"),
        ClientRule::Ask => format!("{name}: this connection asks you"),
        _ => format!("{name}: as the program"),
    }
}

/// Чем урезаны новые подключения программы и сколько это держится.
pub fn newcomers(rules: &[RuledRight]) -> String {
    let told = rules.iter().map(|own| {
        let answer = match own.rule {
            ClientRule::Ask => "asks you",
            _ => "denied",
        };
        format!("{} {answer}", title(own.right))
    });
    let told = told.collect::<Vec<_>>().join(", ");
    format!("{NEWCOMERS_LIMITED}: {told}. {NEWCOMERS_FORGOTTEN}")
}

pub fn worn_by(names: &[String]) -> String {
    match names {
        [] => "Nobody wears it".to_owned(),
        names => format!("Worn by {}", names.join(", ")),
    }
}

/// Чего просят у владельца, после имени программы. `branch` — ветка, о которой спрашивают, как её зовёт человек.
pub fn wish(question: &Question, branch: Option<&str>) -> String {
    let branch = branch.map_or_else(String::new, |name| format!(" “{name}”"));
    let what = match question.right {
        Right::ReadProject => "wants to see the project",
        Right::ReadContent => "wants to read your texts and file names",
        Right::ReadFrames => "wants to see frames of your video",
        Right::ReadSound => "wants to hear your sound",
        Right::ReadSources => "wants to copy your original files",
        Right::ReadSettings => "wants to see the editor settings",
        Right::ReadTelemetry | Right::ReadDeep => "wants to see how the editor works inside",
        Right::EditOwnVariant => "wants to change its own variant",
        Right::EditDirectly => "wants to change your variant",
        Right::Merge => "wants to merge work into your variant",
        Right::SaveProject => "wants to save the project",
        Right::Export => "wants to export a video",
        Right::ControlPlayback => "wants to control the window and playback",
        Right::ChangeSettings => "wants to change the editor settings",
        Right::ChangeShelves => "wants to change your presets, styles or templates",
        Right::Engineering => "wants to test and measure the editor",
        Right::CompileShaders => "wants to add its own effect",
        Right::ReadFiles => "wants to read a file",
        Right::WriteFiles => "wants to write a file",
        Right::Network => "wants to use the network",
        Right::Microphone => "wants to use the microphone",
        Right::RunPrograms => "wants to run another program",
        _ => "asks for permission",
    };
    // Ветку называют только у правок: остальное от неё не зависит в глазах человека.
    let branch = match question.right {
        Right::EditOwnVariant | Right::EditDirectly | Right::Merge => branch,
        _ => String::new(),
    };
    match &question.path {
        Some(path) => format!("{what}{branch}: {path}"),
        None => format!("{what}{branch}"),
    }
}

/// Что сверх названного дела открывает ответ: у правок — что срок открывает всю ветку, у расшифровки — что разовое согласие
/// слушает и добавленное позже.
pub fn consent(question: &Question, minutes: u64) -> Option<String> {
    if question.action.as_deref() == Some(speech::TRANSCRIBE) {
        let listens = "Once: it also listens to what you add until it has finished.";
        return Some(listens.to_owned());
    }
    let covers = match question.right {
        Right::EditOwnVariant | Right::EditDirectly => "any change to this variant",
        Right::Merge => "every merge into this variant",
        _ => return None,
    };
    Some(format!(
        "“Allow for {minutes} min” covers {covers}, not only this one."
    ))
}

/// Как зовут правку. Программа могла назвать её сама, а не назвала — вместо имени стоят команды: «marker.add, clip.move».
pub fn edit(label: &str) -> String {
    let commands: Option<Vec<_>> = label.split(", ").map(command).collect();
    match commands.as_deref() {
        Some([only]) => only.clone(),
        Some([first, rest @ ..]) => format!("{first} and {} more", rest.len()),
        Some([]) | None => label.to_owned(),
    }
}

/// Команда словами: «Marker added». `None` — это не команда, а чьё-то имя.
fn command(name: &str) -> Option<String> {
    let is_word = |word: &str| {
        let mut letters = word.bytes();
        !word.is_empty() && letters.all(|letter| letter.is_ascii_lowercase() || letter == b'_')
    };
    let (object, deed) = name.split_once('.')?;
    if !is_word(object) || !is_word(deed) {
        return None;
    }
    let verb = match deed.split('_').next().unwrap_or_default() {
        "add" | "insert" | "make" | "paste" | "place" => "added",
        "remove" | "delete" | "clear" | "dissolve" => "removed",
        "move" | "shift" => "moved",
        "rename" => "renamed",
        "split" => "split",
        _ => "changed",
    };
    let object = object.replace('_', " ");
    Some(crate::ui::variants::words::raised(&format!(
        "{object} {verb}"
    )))
}

/// Когда правку сделали и чего она коснулась: «2 min ago · Marker at 0:05». Двух одинаково названных иначе не различить.
pub fn details(edit: &StandingEdit, now: SystemTime) -> Option<String> {
    let made_at = edit.made_at;
    let when = made_at.map(|at| ago(now.duration_since(at).unwrap_or_default()));
    let what = Some(edit.touched.clone()).filter(|touched| !touched.is_empty());
    let details: Vec<String> = when.into_iter().chain(what).collect();
    (!details.is_empty()).then(|| details.join(" · "))
}

/// Вещи одной строкой. `in_all` — сколько их всего вместе с неназванными.
pub fn touched(mut names: Vec<String>, in_all: u64) -> String {
    let named = u64::try_from(names.len()).unwrap_or(u64::MAX);
    // Картинку и звук одного файла зовут одинаково: второй раз имя ничего не добавит.
    let mut known = std::collections::HashSet::new();
    names.retain(|name| known.insert(name.clone()));
    let names = names.join(", ");
    match in_all.saturating_sub(named) {
        0 => names,
        rest if names.is_empty() => format!("{rest} objects"),
        rest => format!("{names} and {rest} more"),
    }
}

pub fn undo_all(count: usize) -> String {
    format!("Undo all {count}")
}

pub fn what_to_undo(variant: &str) -> String {
    format!("What it changed in “{variant}”, latest first. Your own changes stay.")
}

pub fn nothing_to_undo(variant: &str) -> String {
    format!("Nothing of its own is left in “{variant}”.")
}

pub fn deed(deed: &Deed, now: SystemTime) -> String {
    let what = match &deed.what {
        What::Edited { label, objects, .. } => match objects {
            0 | 1 => edit(label),
            _ => format!("{} · {objects} objects", edit(label)),
        },
        What::SteppedBack { .. } => "Took back its own change".to_owned(),
        What::Acted { action, shelf } => {
            acted(action, *shelf).unwrap_or_else(|| "Used the editor".to_owned())
        }
    };
    let past = now.duration_since(deed.at).unwrap_or_default();
    format!("Last: {what} · {}", ago(past))
}

pub fn ago(past: Duration) -> String {
    let minutes = past.as_secs() / 60;
    match minutes {
        0 => "just now".to_owned(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}

/// Сколько права ещё действуют.
pub fn left(until: u64, now: u64) -> String {
    match until.saturating_sub(now) / 60 {
        0 if until <= now => "over".to_owned(),
        0 => "less than a minute left".to_owned(),
        minutes @ 1..60 => format!("{minutes} min left"),
        minutes @ 60..1440 => format!("{} h left", minutes / 60),
        minutes => format!("{} days left", minutes / 1440),
    }
}

pub fn gate(gate: &GateView, closed: &str) -> String {
    match gate {
        GateView::Off => closed.to_owned(),
        GateView::Open(address) => format!("Open at {address}"),
        GateView::Failed(why) => format!("Not open: {why}"),
    }
}

pub const fn turned_away(why: Why) -> &'static str {
    match why {
        Why::NotAdmitted => "Wrong name or secret",
        Why::ForeignPage => "This page is not on any list",
        Why::ForeignHost => "A site pretended to be this computer",
        Why::NotOurs => "Not a program for this editor",
        Why::Late => "Did not introduce itself in time",
        Why::Malformed => "Sent something unreadable",
        Why::Crowded => "Too many programs at once",
        Why::ForeignUser => "Another user of this computer",
        Why::RefusedByKernel => "Speaks another version",
    }
}

/// Право, в котором отказали, словами просьбы: по ним человек решает, не дать ли его.
pub fn refused(times: u64) -> String {
    match times {
        1 => "1 request refused".to_owned(),
        _ => format!("{times} requests refused"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Все сочетания «ответ × источник», без роли и с ролью: фраза целиком и то, что пишут под переключателем.
    #[test]
    fn every_answer_and_source_is_told_in_a_whole_phrase() {
        use Decision::{Allow, Ask, Deny};
        let role = || Source::Role("Colorist".to_owned());
        let asked = "You are asked each time";
        let role_asks = "Role “Colorist” asks you each time";
        let role_allows = "Allowed by role “Colorist”";
        let role_denies = "Denied by role “Colorist”";
        let over_role = "Denied by you, over role “Colorist”";
        let not_in_role = "Role “Colorist” does not give it";
        // Ответ, источник, полная фраза, под переключателем без роли и при роли.
        let table = [
            (Allow, Source::Own, "Allowed by you", None, None),
            (Ask, Source::Own, asked, Some(asked), Some(asked)),
            (Deny, Source::Own, "Denied by you", None, Some(over_role)),
            (
                Allow,
                role(),
                role_allows,
                Some(role_allows),
                Some(role_allows),
            ),
            (Ask, role(), role_asks, Some(role_asks), Some(role_asks)),
            (
                Deny,
                role(),
                role_denies,
                Some(role_denies),
                Some(role_denies),
            ),
            (
                Allow,
                Source::NotGiven,
                "Not given",
                None,
                Some(not_in_role),
            ),
            (Ask, Source::NotGiven, asked, Some(asked), Some(asked)),
            (Deny, Source::NotGiven, "Not given", None, Some(not_in_role)),
            (
                Deny,
                Source::NeedsFolder,
                NO_FOLDER_YET,
                Some(NO_FOLDER_YET),
                Some(NO_FOLDER_YET),
            ),
        ];
        for (decision, source, whole, alone, worn) in table {
            assert_eq!(reason(decision, &source), whole, "{decision:?} {source:?}");
            let origin = match source {
                Source::Own | Source::NeedsFolder => Some(Origin::Own),
                Source::Role(_) => Some(Origin::Role),
                Source::NotGiven => None,
            };
            let because = match source {
                Source::NeedsFolder => Because::NeedsFolder,
                _ => Because::Granted,
            };
            let told = |worn| shown_reason(&ruling(decision, because, origin), worn);
            // Без роли то, что идёт из роли, не бывает.
            if !matches!(source, Source::Role(_)) {
                assert_eq!(told(None).as_deref(), alone, "{decision:?} {source:?}");
            }
            let told = told(Some("Colorist"));
            assert_eq!(told.as_deref(), worn, "{decision:?} {source:?} при роли");
        }
    }

    fn ruling(decision: Decision, because: Because, origin: Option<Origin>) -> Ruling {
        Ruling {
            right: Right::Export,
            decision,
            because,
            origin,
            grants: Vec::new(),
            bytes_left: None,
            can_be_lifted: false,
        }
    }

    /// Вышедший срок ни причиной «вы запретили», ни обещанием разрешить «пока здесь» не называют.
    #[test]
    fn an_ended_right_is_called_ended_and_is_not_offered_to_a_connection() {
        let ended = ruling(Decision::Deny, Because::Expired, Some(Origin::Own));
        assert_eq!(shown_reason(&ended, None).as_deref(), Some(TIME_IS_OVER));
        assert_eq!(
            shown_reason(&ended, Some("Colorist")).as_deref(),
            Some(TIME_IS_OVER)
        );
        let told = ruled(Right::Export, ClientRule::AllowWhileHere, Some(&ended));
        assert!(told.contains("still keep it out"), "{told}");
    }

    /// Составной ответ называет и главное, и где выходит иначе.
    #[test]
    fn a_right_that_differs_between_variants_says_so() {
        let grant = |decision, variants: &[u64]| Grant {
            right: Right::ReadSound,
            decision,
            scope: protocol::Scope {
                variants: variants
                    .iter()
                    .map(|own| protocol::VariantId(*own))
                    .collect(),
                ..protocol::Scope::default()
            },
        };
        let mut said = ruling(Decision::Allow, Because::Granted, Some(Origin::Own));
        said.grants = vec![grant(Decision::Deny, &[1]), grant(Decision::Allow, &[])];
        assert_eq!(reach(&said, 0).as_deref(), Some("No in some variants"));
        said.grants = vec![grant(Decision::Allow, &[2])];
        assert_eq!(reach(&said, 0).as_deref(), Some("only in some variants"));
    }

    /// Подпись говорит обо всех строках, а не о первой: из второй папки тоже можно, и про первую «только» сказать нельзя.
    #[test]
    fn two_rows_of_one_right_are_told_together() {
        let grant = |folders: &[&str]| Grant {
            right: Right::WriteFiles,
            decision: Decision::Allow,
            scope: protocol::Scope {
                folders: folders.iter().map(|own| (*own).to_owned()).collect(),
                ..protocol::Scope::default()
            },
        };
        let mut said = ruling(Decision::Allow, Because::Granted, Some(Origin::Own));
        said.grants = vec![grant(&["/a"]), grant(&["/b"])];
        assert_eq!(reach(&said, 0).as_deref(), Some("only in 2 folders"));
        said.grants = vec![grant(&["/a"]), grant(&["/a"])];
        assert_eq!(reach(&said, 0).as_deref(), Some("only in /a"));
        said.grants = vec![grant(&["/a"]), grant(&[])];
        assert_eq!(reach(&said, 0), None);
    }

    #[test]
    fn a_size_is_told_without_losing_a_part_of_it() {
        assert_eq!(size(1 << 30), "1 GB");
        assert_eq!(size(1536 << 20), "1536 MB");
        assert_eq!(size(100 << 20), "100 MB");
        assert_eq!(size(1500), "1500 B");
    }

    #[test]
    fn every_right_is_asked_for_in_its_own_words() {
        let told = |right: &Right| {
            let question: Question = serde_json::from_value(serde_json::json!({
                "id": 1, "client": 1, "right": right, "expires_in_ms": 1000,
            }))
            .unwrap();
            wish(&question, None)
        };
        for right in Right::ALL {
            assert_ne!(told(right), "asks for permission", "{right:?}");
        }
    }

    #[test]
    fn the_three_rights_to_edit_are_told_apart_and_name_the_variant() {
        let asked = |right: Right, action: &str| -> Question {
            serde_json::from_value(serde_json::json!({
                "id": 1, "client": 1, "right": right, "action": action, "expires_in_ms": 1000,
            }))
            .unwrap()
        };
        let told = |right| wish(&asked(right, "edit.apply"), Some("Main"));
        assert_eq!(
            [Right::EditOwnVariant, Right::EditDirectly, Right::Merge].map(told),
            [
                "wants to change its own variant “Main”",
                "wants to change your variant “Main”",
                "wants to merge work into your variant “Main”",
            ],
        );
        assert_eq!(told(Right::Export), "wants to export a video");
        let covers = consent(&asked(Right::EditDirectly, "edit.apply"), 5).unwrap();
        assert!(
            covers.contains("5 min") && covers.contains("any change"),
            "{covers}"
        );
        assert!(consent(&asked(Right::Export, "export.video"), 5).is_none());
        let listens = consent(&asked(Right::ReadSound, "speech.transcribe"), 5).unwrap();
        assert!(listens.contains("also listens"), "{listens}");
    }

    #[test]
    fn an_edit_without_a_name_is_told_by_its_commands() {
        assert_eq!(edit("marker.add"), "Marker added");
        assert_eq!(edit("clip.set_look"), "Clip changed");
        assert_eq!(edit("effect_folder.remove"), "Effect folder removed");
        assert_eq!(
            edit("clip.move, clip.trim, title.write"),
            "Clip moved and 2 more"
        );
        assert_eq!(edit("Tighter cut"), "Tighter cut");
        assert_eq!(edit("Fix v1.2, again"), "Fix v1.2, again");
    }

    #[test]
    fn equal_edits_are_told_apart_by_time_and_things() {
        let named =
            |names: &[&str], in_all| touched(names.iter().map(|&own| own.into()).collect(), in_all);
        assert_eq!(named(&["Marker at 0:05"], 1), "Marker at 0:05");
        assert_eq!(
            named(&["talk.mp4", "talk.mp4", "Track V1"], 3),
            "talk.mp4, Track V1"
        );
        assert_eq!(
            named(&["one.mp4", "two.mp4"], 9),
            "one.mp4, two.mp4 and 7 more"
        );
        assert_eq!(named(&[], 0), "");
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(600);
        let edit = |made_at, touched: &str| StandingEdit {
            revision: protocol::Revision(1),
            words: "Marker added".to_owned(),
            made_at,
            touched: touched.to_owned(),
        };
        let early = Some(SystemTime::UNIX_EPOCH + Duration::from_secs(480));
        let told = |made_at, touched| details(&edit(made_at, touched), now);
        assert_eq!(
            told(early, "Marker at 0:05").unwrap(),
            "2 min ago · Marker at 0:05"
        );
        assert_eq!(told(early, "").unwrap(), "2 min ago");
        assert_eq!(told(None, ""), None);
    }

    #[test]
    fn time_is_told_in_the_largest_whole_measure() {
        assert_eq!(ago(Duration::from_secs(59)), "just now");
        assert_eq!(ago(Duration::from_secs(60)), "1 min ago");
        assert_eq!(ago(Duration::from_secs(7_300)), "2 h ago");
        assert_eq!(left(100, 200), "over");
        assert_eq!(left(230, 200), "less than a minute left");
        assert_eq!(left(200 + 86_400 * 3, 200), "3 days left");
    }
}
