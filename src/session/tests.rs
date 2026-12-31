//! Настройки сессии и её сторож.
use super::*;
use crate::model::{
    fixtures::{Fixture, FixtureId},
    project::Place,
    time::Time,
};
use kernel::{Package, reasons};
use protocol::{CapabilityKind, Request, RequestId, ServerMessage};
use std::{sync::mpsc, time::Duration};

/// Дольше этого новость до окна не идёт: проверка обязана упасть, а не зависнуть.
const PATIENCE: Duration = Duration::from_secs(60);

fn host() -> Host {
    let film = Fixture::load(FixtureId::MixedMedia).into_project();
    open(film, &ClientSettings::default(), HistoryLimits::default()).unwrap()
}

/// Правку делает не окно, а окно всё равно просят перерисоваться: без этого чужая работа появилась бы на экране только
/// вместе с движением мыши.
#[test]
fn someone_elses_edit_wakes_the_window() {
    let host = host();
    let window = connect_window(&host.session()).unwrap();
    let other = connect_window(&host.session()).unwrap();
    let (woken, wakes) = mpsc::channel();
    let keeper = Keeper::start(host.clone(), window.ear, move || {
        let _ = woken.send(());
    })
    .unwrap();
    let marker = crate::editor::EditorCommand::AddMarker {
        at: Time::try_from_secs_f64(1.0).unwrap(),
    };
    let place = Package::at(Place::MAIN);
    let taking = |batch: &mut crate::editor::Batch| batch.take(marker.clone()).map(drop);
    host.session().run(other.link, &place, taking).unwrap();
    wakes.recv_timeout(PATIENCE).unwrap();
    // Конец сторожа — конец его потоков: иначе проверка повисла бы здесь. Окно они больше не будят и не держат.
    drop(keeper);
    // Правка могла прозвенеть не один раз, поэтому прежние звонки сперва вычитывают.
    while wakes.try_recv().is_ok() {}
    assert_eq!(wakes.try_recv(), Err(mpsc::TryRecvError::Disconnected));
}

/// Нелепое число из файла прижато к краю, а не принято на веру и не роняет программу.
#[test]
fn silly_limits_from_the_file_are_clamped() {
    let zero = "attempts = 0\nevents_waiting = 0\nobjects_told = 0";
    let zero: ClientSettings = toml::from_str(zero).unwrap();
    assert_eq!(zero.of_session().attempts.get(), 1);
    assert_eq!(zero.of_session().objects_told, 1);
    assert_eq!(zero.of_clients().events.waiting.get(), 64);
    let huge: ClientSettings = toml::from_str("commands_in_edit = 4294967295").unwrap();
    assert_eq!(huge.of_session().commands_in_edit, 1_000_000);
    assert_ne!(huge, Default::default());
    let tiny: ClientSettings = toml::from_str("picture_side = 0\nsound_seconds = 0").unwrap();
    let tiny = tiny.of_engine();
    assert_eq!((tiny.picture_side.get(), tiny.sound.as_secs()), (16, 1));
    let huge: ClientSettings = toml::from_str("engine_rest_seconds = 4294967295").unwrap();
    assert_eq!(huge.of_engine().rest_after.as_secs(), 3_600);
    let none = "all_leases_megabytes = 0\nengine_waiting = 0\nexports_kept = 0\n\
                silent_export_seconds = 0\nstory_rows = 0\nstory_rows_most = 0\nstory_seconds = 0";
    let none: ClientSettings = toml::from_str(none).unwrap();
    assert_eq!(none.of_clients().leases.bytes_in_all, 1 << 20);
    assert_eq!(none.of_engine().waiting.get(), 1);
    assert_eq!(none.exports_kept(), 1);
    assert_eq!(none.silent_export().as_secs(), 10);
    let told = none.of_diagnostics();
    let told = (told.rows.get(), told.most_rows.get(), told.seconds.get());
    assert_eq!(told, (1, 1, 1));
    // Страница помещается в сообщение, какой бы длинной её ни просили.
    let tight = "message_megabytes = 1\nstory_rows_most = 10000";
    let tight: ClientSettings = toml::from_str(tight).unwrap();
    assert_eq!(tight.of_diagnostics().most_rows.get(), 512);
    assert!(toml::from_str::<ClientSettings>("guest = 1").is_err());
}

/// Описание для чужих разработчиков не отстаёт от программы: каждое действие стоит в нём со всем, что принимает, а каждый
/// ресурс и каждое чтение движка — по имени.
#[test]
fn everything_outside_the_document_is_in_the_guide() {
    const GUIDE: &str = include_str!("../../docs/core/clients.md");
    let host = host();
    let owner = connect_window(&host.session()).unwrap().link;
    let answer = host
        .session()
        .handle(owner, RequestId(1), Request::Capabilities);
    let ServerMessage::Capabilities { list, .. } = answer else {
        panic!("ждали списка: {answer:?}");
    };
    let of_kind = |kind| list.iter().filter(move |one| one.kind == kind);
    let mut actions = 0;
    for action in of_kind(CapabilityKind::Action).chain(of_kind(CapabilityKind::Job)) {
        actions += 1;
        let start = format!("| `{}` |", action.id);
        let row = GUIDE.lines().find(|line| line.starts_with(&start));
        let row = row.unwrap_or_else(|| panic!("в описании нет {}", action.id));
        // У действия без входа полей нет вовсе.
        let fields = action.input["properties"].as_object().into_iter();
        for field in fields.flat_map(|own| own.keys()) {
            assert!(row.contains(&format!("`{field}`")), "нет {field} в: {row}");
        }
    }
    assert!(actions >= 6, "действий мало: {actions}");
    let resources = of_kind(CapabilityKind::Resource);
    let readings = of_kind(CapabilityKind::Query).filter(|one| {
        let mut owners = [
            "cache.",
            "diagnostics.",
            "drawing.problems",
            "engine.",
            "media.imports",
            "models.",
            "speech.gaps",
            "speech.status",
            "speech.words",
            "table.problems",
            "voice.status",
        ]
        .into_iter();
        owners.any(|owner| one.id.starts_with(owner))
    });
    let named: Vec<&str> = resources
        .chain(readings)
        .map(|one| one.id.as_str())
        .collect();
    assert!(named.len() >= 10, "{named:?}");
    for name in named {
        assert!(
            GUIDE.contains(&format!("`{name}`")),
            "в описании нет {name}"
        );
    }
}

/// Одно действие зовут по имени, чьё бы оно ни было, а незнакомое не достаётся никому.
#[test]
fn actions_of_several_owners_are_one_list() {
    let engine = EnginePorts::absent(works::fake::settings()).unwrap();
    let project = ProjectActions::new(Default::default(), Arc::<project::Errands>::default());
    let all = AllActions::of(vec![Arc::new(project), engine.exports.clone()]);
    let ids: Vec<String> = all.list().into_iter().map(|own| own.id).collect();
    let mut once = ids.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), ids.len(), "одно имя у двух хозяев: {ids:?}");
    // Движка нет — причину называет хозяин именно этого действия.
    let refusal = all.ready("export.video").unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::ENGINE_NOT_HERE));
    let refusal = all.ready("project.dance").unwrap_err();
    assert_eq!(refusal.reason.as_deref(), Some(reasons::ACTION_UNKNOWN));
}
