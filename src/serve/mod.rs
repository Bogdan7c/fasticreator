//! Редактор без окна: открывает проект и держит дверь для чужих программ.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `args` | Ключи запуска |
//! | `connectors` | Список коннекторов из командной строки: на машине без окна другого места для этого нет |
//! | `service` | Сессия, дверь, автосохранение и последнее сохранение |
//! | `stop` | Когда пора заканчивать: сигнал системы или закрытый stdin |
//!
//! Правки, история, чтения, журнал и сохранение здесь те же, что в окне: это одно ядро. Кадры, звук и экспорт тоже: видеокарту
//! открывает первая просьба о них, а где её нет, ядро отвечает причиной.
mod args;
mod connectors;
mod service;
mod stop;
#[cfg(test)]
mod tests;

pub use connectors::manage as manage_connectors;

use crate::{
    black_box::BlackBox,
    config::AppConfig,
    engine::cache_folder::choose_cache_home,
    personal_home::usual_cache,
    session::door::DoorSettings,
    workspace::{LoadOutcome, WorkspaceSettings, WorkspaceStore, usual_diagnostics_folder},
};
use args::{Asked, Launcher, Line};
use channel::LocalChannel;
use service::Service;
use std::{io::Write as _, path::PathBuf, process::ExitCode};
use stop::Stop;

pub const FLAG: &str = "--serve";
pub const CONNECTORS_FLAG: &str = "--connectors";

const USAGE: &str = "\
Usage: fasticreator --serve [<project file>] [options]

Opens the project without a window and lets other programs work on it. SIGTERM, Ctrl+C and, with --stdin,
the end of the input save the project and exit.

  --stdin            talk to the program that started this one: one JSON message per line, answers to stdout
  --level <level>    what that program may do: watch, suggest or edit (the default)
  --folder <folder>  where it may read and write files; can be repeated
  --export           it may export videos without asking
  --diagnostics      it may read the records of the black box
  --workspace <file> settings from this file

Without --stdin the local channel is open, and only connectors may use it: see fasticreator --connectors --help.
";

/// Служит, пока не попросят закончить. Проект к этому времени сохранён.
pub fn run(args: &[String]) -> anyhow::Result<ExitCode> {
    let asked = match args::read(args) {
        Ok(Asked::Help) => {
            print!("{USAGE}");
            return Ok(ExitCode::SUCCESS);
        }
        Ok(Asked::Run(line)) => line,
        Err(why) => {
            eprintln!("{why}\n\n{USAGE}");
            return Ok(ExitCode::from(BAD_USAGE));
        }
    };
    let Line {
        project,
        launcher,
        workspace,
    } = asked;
    let (settings, folder) = settings(workspace);
    let guests = match launcher {
        Some(launcher) => Guests::Launcher(launcher),
        None => match channels(&settings.door, LocalChannel::OF_THIS_SYSTEM) {
            Ok(door) => Guests::ThroughDoor(door),
            Err(why) => {
                eprintln!("{why}");
                return Ok(ExitCode::from(BAD_USAGE));
            }
        },
    };
    // Сигнал, пришедший раньше, чем его слушают, убил бы службу без сохранения.
    let stop = Stop::on_signals()?;
    // Готовое у службы и окна общее: копии, маски и физику второй раз не считают.
    let cache = settings.storage.folder.clone();
    choose_cache_home(cache.unwrap_or_else(usual_cache));
    // Журнал заводится раньше сессии: в нём видно, кто и что здесь делал.
    let mut black_box = BlackBox::start(settings.black_box.recorder(usual_diagnostics_folder()));
    let mut service = Service::open(project, &settings, folder.as_deref())?;
    service.engine.follow(&black_box);
    match guests {
        Guests::Launcher(launcher) => service.talk_to(launcher, &stop)?,
        Guests::ThroughDoor(door) => {
            let addresses = service.open_door(&door, &settings.clients)?;
            tell(&addresses);
        }
    }
    let served = service.serve_until(&stop, settings.autosaving());
    black_box.stop();
    served.map(|()| ExitCode::SUCCESS)
}

/// С кем служба говорит.
enum Guests {
    /// С тем, кто её запустил, через stdin и stdout.
    Launcher(Launcher),
    /// С коннекторами, через эти каналы.
    ThroughDoor(DoorSettings),
}

/// Какие каналы открывает служба. Локальный — всегда, ради него её и зовут; веб-канал — если его включили в настройках. Где
/// локального не бывает, хватает и веб-канала.
fn channels(settings: &DoorSettings, local: LocalChannel) -> Result<DoorSettings, &'static str> {
    let is_here = local == LocalChannel::Here;
    if !is_here && !settings.web {
        return Err(NO_CHANNELS);
    }
    Ok(DoorSettings {
        local: is_here,
        ..settings.clone()
    })
}

const NO_CHANNELS: &str = "\
This system has no local channel, so nobody could connect. Turn the web channel on, `web = true` in the
[door] section of the settings file, or talk through --stdin.";

/// Говорит адреса каналов тому, кто запустил, по одному в строке. Он мог и не слушать: служить это не мешает.
fn tell(addresses: &[String]) {
    let mut lines = addresses.join("\n");
    lines.push('\n');
    let mut out = std::io::stdout().lock();
    if let Err(error) = out.write_all(lines.as_bytes()).and_then(|()| out.flush()) {
        eprintln!("The addresses were not told: {error}");
    }
}

/// Чем заканчивает программа, которую позвали непонятно.
const BAD_USAGE: u8 = 2;

/// Настройки редактора и папка, в которой они лежат: там же и список коннекторов.
fn settings(file: Option<PathBuf>) -> (WorkspaceSettings, Option<PathBuf>) {
    let store = file.map_or_else(WorkspaceStore::from_system, WorkspaceStore::at);
    let loaded = store.load(&AppConfig::default().layout);
    if let LoadOutcome::Rejected { error, .. } = &loaded {
        eprintln!("The settings were not read, the usual ones are in use: {error:?}");
    }
    (loaded.into_settings(), store.folder())
}
