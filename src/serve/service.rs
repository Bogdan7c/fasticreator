//! Сама служба: сессия с проектом, дверь и забота о том, чтобы работа не пропала.
use super::{args::Launcher, stop::Stop};
use crate::{
    model::{project::Project, settings::ProjectSettings},
    personal_home::Home,
    project_file::FILE_EXTENSION,
    refusal_words::{load_error_text, write_error_text},
    saving::AUTOSAVE_INTERVAL,
    session::{
        ClientSettings, Keeper,
        door::{Access, DoorDesk, DoorSettings, GateView, OwnerIs},
        project::{
            NotWritten, ProjectActions, ProjectFile, ProjectHome, ReplacesItself, autosave,
            has_nothing_to_lose, write,
        },
    },
    workspace::WorkspaceSettings,
};
use anyhow::Context as _;
use kernel::{Cause, Host, Opened};
use protocol::{ConnectorId, FileState};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Кем ядро знает программу, которая нас запустила.
const LAUNCHER: &str = "launcher";

/// Где лежит работа, для которой так и не назвали файла.
const UNSAVED_FOLDER: &str = "Unsaved projects";

/// Сколько ждать чужой записи в тот же файл, прежде чем сказать, что сохранить не вышло. Не настройка: запись идёт
/// мгновения, а дольше системная служба ждать не станет и убьёт нас.
const WRITING_TAKES: Duration = Duration::from_secs(20);

pub(super) struct Service {
    host: Host,
    home: ProjectHome,
    desk: DoorDesk,
    /// Без него не вышли бы сроки у жестов, вопросов и ушедших клиентов.
    _keeper: Keeper,
}

impl Service {
    /// `folder` — где лежит список коннекторов.
    pub fn open(
        project: Option<PathBuf>,
        settings: &WorkspaceSettings,
        folder: Option<&Path>,
    ) -> anyhow::Result<Self> {
        let home = ProjectHome::default();
        let opened = match project {
            Some(path) => {
                let file = ProjectFile::read(path.clone());
                let file = file.map_err(|error| anyhow::anyhow!(load_error_text(&error)));
                let file = file.with_context(|| format!("{} cannot be opened", path.display()))?;
                let (opened, place) = file.split();
                home.settle(Some(place));
                opened
            }
            None => Opened::new(Project::new(ProjectSettings::default())),
        };
        let replaces = Arc::new(ReplacesItself::new(home.clone()));
        let actions = Arc::new(ProjectActions::new(home.clone(), replaces.clone()));
        let history = settings.history.limits();
        let host = crate::session::start(opened, &settings.clients, history, actions)?;
        replaces.serve(&host);
        Ok(Self {
            _keeper: Keeper::of_dues(host.clone())?,
            desk: DoorDesk::closed(&host, folder, OwnerIs::Away),
            host,
            home,
        })
    }

    /// Открывает каналы и отдаёт их адреса. Включённый канал, который не открылся, — отказ: молча служить некому.
    pub fn open_door(
        &mut self,
        door: &DoorSettings,
        clients: &ClientSettings,
    ) -> anyhow::Result<Vec<String>> {
        self.desk.follow(door, clients);
        let view = self.desk.view();
        if let Some(problem) = view.problem {
            anyhow::bail!("nobody can connect: {problem}");
        }
        let mut addresses = Vec::new();
        for gate in [view.local, view.web] {
            match gate {
                GateView::Off => {}
                GateView::Open(address) => addresses.push(address),
                GateView::Failed(why) => anyhow::bail!("a channel cannot be opened: {why}"),
            }
        }
        Ok(addresses)
    }

    /// Говорит с тем, кто запустил, через stdin и stdout. Он закрыл свой конец — пора заканчивать.
    pub fn talk_to(&mut self, launcher: Launcher, stop: &Stop) -> anyhow::Result<()> {
        let connector = ConnectorId::new(LAUNCHER).map_err(|error| anyhow::anyhow!("{error:?}"))?;
        let access = Access {
            folders: launcher.folders,
            ..Access::usual(launcher.level)
        };
        self.desk.vouch(&connector, access.grants());
        let door = self.desk.door_for_streams()?;
        let asks = stop.another();
        std::thread::Builder::new()
            .name("stdin".to_owned())
            .spawn(move || {
                let end = door.converse(std::io::stdin(), std::io::stdout(), connector);
                if let Err(error) = end {
                    eprintln!("The talk through stdin did not start: {error}");
                }
                // Некому просить — служба уже заканчивает.
                let _ = asks.send(());
            })?;
        Ok(())
    }

    /// Служит, пока не попросят закончить, и сохраняет проект.
    pub fn serve_until(mut self, stop: &Stop, saves_itself: bool) -> anyhow::Result<()> {
        while !stop.is_asked_within(AUTOSAVE_INTERVAL) {
            if saves_itself && let Err(why) = autosave(&self.host, &self.home) {
                eprintln!("The project was not saved: {}", words(&why));
            }
        }
        // Сначала уходят гости: после последнего сохранения править уже некому.
        self.desk.close();
        self.save_for_the_last_time()
    }

    fn save_for_the_last_time(&self) -> anyhow::Result<()> {
        self.wait_for_writing();
        if has_nothing_to_lose(self.host.file_state()) {
            return Ok(autosave(&self.host, &self.home)?);
        }
        let Some(path) = self.home.path() else {
            return self.save_aside();
        };
        if let Err(why) = write(&self.host, &self.home, &path, Cause::kernel()) {
            eprintln!("{} was not saved: {}", path.display(), words(&why));
            return self.save_aside();
        }
        Ok(())
    }

    /// Файла у работы нет или в него не пишется. Она ложится в личную папку, а не пропадает.
    fn save_aside(&self) -> anyhow::Result<()> {
        let folder = Home::Own.folder().context("there is no personal folder")?;
        let folder = folder.join(UNSAVED_FOLDER);
        std::fs::create_dir_all(&folder)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let name = format!("{now}-{}.{FILE_EXTENSION}", std::process::id());
        let path = folder.join(name);
        // Для записи это новое место, каким бы ни был прежний файл.
        write(&self.host, &self.home, &path, Cause::kernel())?;
        eprintln!("The project is kept in {}", path.display());
        Ok(())
    }

    /// Чужая просьба сохранить могла начаться раньше, чем закрыли дверь.
    fn wait_for_writing(&self) {
        let until = std::time::Instant::now() + WRITING_TAKES;
        while self.host.file_state() == FileState::Saving && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Почему проект не лёг в файл — словами для того, кто читает терминал.
fn words(why: &NotWritten) -> String {
    match why {
        NotWritten::File(error) => write_error_text(error),
        other => other.to_string(),
    }
}
