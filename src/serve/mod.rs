//! Редактор без окна: открывает проект и держит дверь для чужих программ.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `args` | Ключи запуска |
//! | `connectors` | Список коннекторов из командной строки: на машине без окна другого места для этого нет |
//! | `service` | Сессия и дверь от начала до последнего сохранения |
//! | `following` | Что служба делает, когда настройки сменились у неё на ходу |
//!
//! Правки, история, чтения, журнал и сохранение здесь те же, что в окне: это одно ядро. Кадры, звук и экспорт тоже: видеокарту
//! открывает первая просьба о них, а где её нет, ядро отвечает причиной.
mod args;
mod connectors;
mod following;
mod service;
#[cfg(test)]
mod tests;

pub use connectors::manage as manage_connectors;
#[cfg(test)]
pub(crate) use service::stand::{Headless, grants_of_the_stand};

use crate::{
    black_box::BlackBox,
    config::AppConfig,
    ending::Stop,
    engine::cache_folder::choose_cache_home,
    personal_home::usual_cache,
    session::door::DoorSettings,
    workspace::{SettingsHome, WorkspaceStore, usual_diagnostics_folder},
};
use args::{Asked, Launcher, Line};
use channel::LocalChannel;
use service::Service;
use std::{io::Write as _, path::PathBuf, process::ExitCode};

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
  --engineering      it may order captures and change how the editor computes (speed, memory, spare)
  --network          it may download the models of neural networks
  --read-settings    it may read the settings of the editor
  --change-settings  it may read and change them
  --change-shelves   it may change your presets, curves, title styles, templates and fonts
  --own-effects      it may bring code of its own effects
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
    let home = SettingsHome::load(store(workspace), (&AppConfig::default().background).into());
    let settings = home.now();
    let guests = match launcher {
        Some(launcher) => Guests::Launcher(launcher),
        None => {
            let door = channels(&settings.door, LocalChannel::OF_THIS_SYSTEM);
            if !(door.local || door.web) {
                eprintln!("{NO_CHANNELS}");
                return Ok(ExitCode::from(BAD_USAGE));
            }
            Guests::ThroughDoor(door)
        }
    };
    // Сигнал, пришедший раньше, чем его слушают, убил бы службу без сохранения.
    let stop = Stop::on_signals()?;
    // Готовое у службы и окна общее: копии, маски и физику второй раз не считают.
    let cache = settings.storage.folder.clone();
    choose_cache_home(cache.unwrap_or_else(usual_cache));
    // Журнал заводится раньше сессии: в нём видно, кто и что здесь делал.
    let black_box = BlackBox::start(settings.black_box.recorder(usual_diagnostics_folder()));
    let mut service = Service::open(project, home, black_box)?;
    match guests {
        Guests::Launcher(launcher) => service.talk_to(launcher, &stop)?,
        Guests::ThroughDoor(door) => {
            let addresses = service.open_door(&door, &settings.clients)?;
            tell(&addresses);
        }
    }
    let served = service.serve_until(&stop);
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
fn channels(settings: &DoorSettings, local: LocalChannel) -> DoorSettings {
    DoorSettings {
        local: local == LocalChannel::Here,
        ..settings.clone()
    }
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

/// Файл настроек редактора. В его же папке лежит и список коннекторов.
fn store(file: Option<PathBuf>) -> WorkspaceStore {
    file.map_or_else(WorkspaceStore::from_system, WorkspaceStore::at)
}
