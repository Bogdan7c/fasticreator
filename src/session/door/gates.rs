//! Открытые каналы: что включено в настройках и почему что-то не открылось.
use super::settings::DoorSettings;
use channel::{Door, LocalDoor, LocalPlace, OpenError, WebDoor, WebPlace};
use std::path::PathBuf;

/// Папка внутри личной: по этому имени редактор находят чужие программы.
const FOLDER: &str = "fasticreator";

/// Личная папка этой системы: папка запуска, а где её нет — временная. В Windows — папка программ этого компьютера. Имена те же,
/// по которым ищет библиотека `client`.
const PERSONAL_FOLDERS: &[&str] = if cfg!(windows) {
    &["LOCALAPPDATA"]
} else {
    &["XDG_RUNTIME_DIR", "TMPDIR"]
};

/// Папка канала, когда её не выбрали.
pub(super) fn usual_folder() -> Option<PathBuf> {
    let named = |name: &&str| std::env::var_os(name).filter(|folder| !folder.is_empty());
    let personal = PERSONAL_FOLDERS.iter().find_map(named)?;
    Some(PathBuf::from(personal).join(FOLDER))
}

/// Один канал.
#[derive(Default)]
pub(super) enum Gate<Opened> {
    #[default]
    Off,
    Open(Opened),
    Failed(String),
}

#[derive(Default)]
pub(super) struct Gates {
    pub local: Gate<LocalDoor>,
    pub web: Gate<WebDoor>,
    local_place: Option<LocalPlace>,
    web_place: Option<WebPlace>,
}

impl Gates {
    pub fn follow(&mut self, door: &Door, settings: &DoorSettings) {
        let local = settings.local.then(|| local_place(settings));
        match local {
            Some(Err(why)) => {
                self.local_place = None;
                self.local = Gate::Failed(why);
            }
            place => {
                let place = place.and_then(Result::ok);
                if place != self.local_place {
                    // Прежний закрывают раньше, чем открывают новый: место у них бывает одно.
                    self.local = Gate::Off;
                    self.local_place.clone_from(&place);
                    self.local = place.map_or(Gate::Off, |place| of(door.open_local(&place)));
                }
            }
        }
        let web = settings.web.then(|| settings.web_place());
        if web != self.web_place {
            self.web = Gate::Off;
            self.web_place = web;
            self.web = web.map_or(Gate::Off, |place| of(door.open_web(place)));
        }
    }

    pub fn has_open(&self) -> bool {
        matches!(self.local, Gate::Open(_)) || matches!(self.web, Gate::Open(_))
    }
}

fn of<Opened>(opened: Result<Opened, OpenError>) -> Gate<Opened> {
    opened.map_or_else(|error| Gate::Failed(error.to_string()), Gate::Open)
}

/// У каждого запущенного редактора свой канал: по номеру процесса они не спорят об имени.
fn local_place(settings: &DoorSettings) -> Result<LocalPlace, String> {
    let folder = settings.folder.clone().or_else(usual_folder);
    let folder = folder.ok_or("this session has no private folder: name one in the settings")?;
    Ok(LocalPlace {
        folder,
        name: format!("editor-{}.{}", std::process::id(), LocalPlace::EXTENSION),
    })
}
