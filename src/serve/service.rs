//! Сама служба: сессия с проектом, дверь и забота о том, чтобы работа не пропала.
use super::{
    args::Launcher,
    stop::{Ending, Stop},
};
use crate::{
    engine::{
        format_trials::FormatTrials,
        ports::{OwnCard, exports::Finished},
    },
    export::{ExportDesk, ExportRunner, HELPER_LEAVES_WITHIN, HelperProcess},
    model::{project::Project, settings::ProjectSettings},
    personal_home::Home,
    project_file::{AtomicProjectWriter, FILE_EXTENSION, ProjectRecord, save_document},
    refusal_words::{load_error_text, write_error_text},
    saving::Autosaving,
    session::{
        ClientSettings, EnginePorts, Keeper,
        door::{DoorDesk, DoorSettings, GateView, OwnerIs},
        project::{
            Destination, NotWritten, ProjectActions, ProjectFile, ProjectHome, ReplacesItself,
            autosave, has_nothing_to_lose, write,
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
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

/// Кем ядро знает программу, которая нас запустила.
const LAUNCHER: &str = "launcher";

/// Где лежит работа, для которой так и не назвали файла.
const UNSAVED_FOLDER: &str = "Unsaved projects";

/// Сколько ждать начатого чужими программами, прежде чем беречь работу в стороне. Не настройка: просьбы исполняются мгновения,
/// а дольше системная служба ждать не станет и убьёт нас.
const STARTED_WORK_TAKES: Duration = Duration::from_secs(20);

/// Как часто смотреть, закончилось ли начатое.
const LOOKS_EVERY: Duration = Duration::from_millis(5);

/// Как часто смотреть, дописалось ли видео. Не настройка: заканчивать службе некуда спешить, а человек этого не видит.
const EXPORT_LOOKS_EVERY: Duration = Duration::from_millis(100);

pub(super) struct Service {
    host: Host,
    home: ProjectHome,
    /// Кадры, звук и экспорт. Видеокарту открывает первая просьба о них.
    pub(super) engine: EnginePorts,
    pub(super) desk: DoorDesk,
    /// Сколько ждать начатого в конце.
    pub(super) patience: Duration,
    /// Сколько ждать экспорт, который молчит.
    pub(super) silence: Duration,
    /// Сколько ждать помощника, которому велели остановиться.
    pub(super) helper_leaves_within: Duration,
    /// Куда класть работу, которой нет места в файле. `None` — личной папки у пользователя нет.
    pub(super) aside: Option<PathBuf>,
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
        let runner = Box::new(HelperProcess::new(Arc::new(|| ())));
        Self::open_with(ProjectHome::default(), runner, project, settings, folder)
    }

    /// `home` пишет проект на диск, `runner` — видео в файл.
    pub(super) fn open_with(
        home: ProjectHome,
        runner: Box<dyn ExportRunner>,
        project: Option<PathBuf>,
        settings: &WorkspaceSettings,
        folder: Option<&Path>,
    ) -> anyhow::Result<Self> {
        // Проект отдают сессии сразу, а не меняют на него пустой: первая же версия принадлежит ему, и сценарий может на неё
        // рассчитывать.
        let opened = match project {
            Some(path) => {
                let file = ProjectFile::read(path.clone());
                let file = file.map_err(|error| anyhow::anyhow!(load_error_text(&error)));
                let file = file.with_context(|| format!("{} cannot be opened", path.display()))?;
                let (opened, at) = file.split();
                home.begin_at(at);
                opened
            }
            None => Opened::new(Project::new(ProjectSettings::default())),
        };
        let replaces = Arc::new(ReplacesItself::new(home.clone()));
        let actions = Arc::new(ProjectActions::new(home.clone(), replaces.clone()));
        let history = settings.history.limits();
        let desk = ExportDesk::new(runner, settings.clients.exports_kept());
        let mut engine = EnginePorts::new(Arc::new(own_card(settings)), desk, &settings.clients);
        let host = crate::session::start(opened, &settings.clients, history, actions, &engine)?;
        replaces.serve(&host);
        engine.carry_exports(&host, Finished::IsForgotten)?;
        Ok(Self {
            _keeper: Keeper::of_dues(host.clone())?,
            desk: DoorDesk::closed(&host, folder, OwnerIs::Away),
            host,
            home,
            engine,
            patience: STARTED_WORK_TAKES,
            silence: settings.clients.silent_export(),
            helper_leaves_within: HELPER_LEAVES_WITHIN,
            aside: Home::Own.folder().map(|own| own.join(UNSAVED_FOLDER)),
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
        let grants = launcher.extras.grants(launcher.level, launcher.folders);
        self.desk.vouch(&connector, grants);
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
                let _ = asks.send(Ending::LeftAlone);
            })?;
        Ok(())
    }

    /// Служит, пока не попросят закончить, и сохраняет проект.
    pub fn serve_until(mut self, stop: &Stop, autosaving: Autosaving) -> anyhow::Result<()> {
        let ending = loop {
            if let Some(ending) = stop.within(autosaving.every) {
                break ending;
            }
            if autosaving.is_on
                && let Err(why) = autosave(&self.host, &self.home)
            {
                eprintln!("The project was not saved: {}", words(&why));
            }
        };
        // Кадров и звука ждать уже незачем, а дальше уходят гости: на правку, которая выйдет после этого, квитанции никто не
        // получит.
        self.engine.pause();
        self.desk.shut();
        self.wait_for_started_work(stop);
        let saved = self.save_for_the_last_time();
        if ending == Ending::LeftAlone {
            self.finish_exports(stop);
        }
        self.engine.close();
        self.wait_for_helper(stop);
        saved?;
        match ending {
            Ending::Asked | Ending::LeftAlone => Ok(()),
            Ending::Deaf(why) => {
                anyhow::bail!(
                    "the project is safe, but the service had to stop: \
                     the signals of the system are not heard any more ({why})"
                )
            }
        }
    }

    /// Ждёт, пока доделают правки и записи, начатые до закрытия двери. Попросили закончить второй раз — ждать перестают.
    fn wait_for_started_work(&self, stop: &Stop) {
        let until = Instant::now() + self.patience;
        let is_busy = || !self.desk.is_empty() || self.host.file_state() == FileState::Saving;
        while is_busy() && Instant::now() < until {
            if stop.within(LOOKS_EVERY).is_some() {
                return;
            }
        }
    }

    /// Запустивший нас ушёл, а видео просил дописать и без него. Остальные его экспорты ядро уже остановило. Система просит
    /// закончить — ждать перестают: недописанное уберёт помощник. Перестают и тогда, когда помощник слишком долго молчит: сам
    /// по себе зависший не кончится никогда.
    fn finish_exports(&self, stop: &Stop) {
        let (mut heard, mut since) = (self.engine.exports_heard(), Instant::now());
        while self.engine.has_exports() {
            if stop.within(EXPORT_LOOKS_EVERY).is_some() {
                return;
            }
            let now_heard = self.engine.exports_heard();
            if now_heard != heard {
                (heard, since) = (now_heard, Instant::now());
            } else if since.elapsed() >= self.silence {
                eprintln!(
                    "The export said nothing for {} s, so it was stopped",
                    self.silence.as_secs()
                );
                return;
            }
        }
    }

    /// Помощнику велели остановиться: ждёт, пока он уберёт недописанное. Кто не слышит, того за это время добивают.
    fn wait_for_helper(&self, stop: &Stop) {
        let until = Instant::now() + self.helper_leaves_within;
        while self.engine.is_export_running() && Instant::now() < until {
            if stop.within(LOOKS_EVERY).is_some() {
                return;
            }
        }
    }

    fn save_for_the_last_time(&self) -> anyhow::Result<()> {
        if has_nothing_to_lose(self.host.file_state()) {
            // Работа человека в файле; остаться мог один счёт номеров.
            if let Err(why) = autosave(&self.host, &self.home) {
                eprintln!("The counter of numbers was not saved: {}", words(&why));
            }
            return Ok(());
        }
        let done = write(
            &self.host,
            &self.home,
            Destination::OwnFile,
            Cause::kernel(),
        );
        let why = match done {
            // Файла так и не назвали: работа ляжет в личную папку, и это не ошибка.
            Err(NotWritten::NoFile) => {
                let kept = self.save_aside()?;
                eprintln!("The project is kept in {}", kept.display());
                return Ok(());
            }
            Ok(()) if has_nothing_to_lose(self.host.file_state()) => return Ok(()),
            Ok(()) => "it was changed while it was being saved".to_owned(),
            Err(why) => words(&why),
        };
        let own = self.home.path().unwrap_or_default();
        let kept = self.save_aside().context("the project is lost")?;
        anyhow::bail!(
            "{} does not have the last changes: {why}. The whole project is kept in {}",
            own.display(),
            kept.display()
        )
    }

    /// Кладёт копию в личную папку. Ни идущей записи, ни её исполнителя она не касается: занятый или зависший диск проекта ей
    /// не помеха.
    fn save_aside(&self) -> anyhow::Result<PathBuf> {
        let folder = self.aside.as_deref();
        let folder = folder.context("there is no personal folder")?;
        std::fs::create_dir_all(folder)?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let name = format!("{now}-{}.{FILE_EXTENSION}", std::process::id());
        let path = folder.join(name);
        // Весь проект, вместе с рабочими ветками: непринятая работа больше нигде не лежит.
        let whole = self.host.whole();
        // Личности у копии нет: она появится, когда копию откроют, и с прежним проектом её не спутают.
        let record = ProjectRecord::of_project(&whole.document, None);
        let record = record.with_variants(&whole.variants);
        let saved = save_document(record, &path, &AtomicProjectWriter::new());
        saved.map_err(|error| anyhow::anyhow!(write_error_text(&error)))?;
        Ok(path)
    }
}

/// Видеокарта службы: улучшать кадры, считать звук и писать недостающее просят те же настройки, что у окна.
fn own_card(settings: &WorkspaceSettings) -> OwnCard {
    let render_cache = settings.render_cache;
    OwnCard::new(
        settings.footage_looks(),
        settings.sound_graphs.choices(),
        move |gpu| render_cache.style(&FormatTrials::of_card(&gpu.card())),
    )
}

/// Почему проект не лёг в файл — словами для того, кто читает терминал.
fn words(why: &NotWritten) -> String {
    match why {
        NotWritten::File(error) => write_error_text(error),
        other => other.to_string(),
    }
}
