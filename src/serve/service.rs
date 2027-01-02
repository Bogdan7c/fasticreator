//! Сама служба: сессия с проектом, дверь и забота о том, чтобы работа не пропала.
use super::{
    args::Launcher,
    following::{Following, Obeys, lock},
};
use crate::{
    black_box::BlackBox,
    config::AppConfig,
    drawings::fonts_with,
    effect_trial::Sought,
    ending::{AtTheEnd, DISK_ANSWERS_WITHIN, Ending, Kept, LastSave, NotSafe, Stop, WhyAside},
    engine::{
        ahead::{
            CardNotes, CostsOfCard, KnownFrames, KnownProxies, NotesOfCard, frames::FrameShelves,
        },
        cache_care::CacheCare,
        cache_folder::cache_home,
        frame_costs::FrameCosts,
        models::{ModelLibrary, StoredModels},
        ports::{OwnCard, Workshop as _, exports::OwnerReads},
        speech::Hearing,
    },
    export::{ExportDesk, ExportRunner, HELPER_LEAVES_WITHIN, HelperProcess},
    model::{project::Project, settings::ProjectSettings},
    personal_home::{drafts_home, models_home},
    project_file::{AtomicProjectWriter, FileTrouble},
    refusal_words::{load_error_text, not_kept_text, write_error_text},
    session::{
        ClientSettings, EnginePorts, Keeper, ProgramPorts,
        door::{DoorDesk, DoorSettings, GateView, OwnerIs},
        project::{
            Beside, Ended, LOOKS_EVERY, NotWritten, ProjectActions, ProjectHome, ReplacesItself,
            SafePlaces, Scribe, StoreError, Told,
        },
        screen::NoScreen,
        services::{
            ahead::{Ahead, Makers},
            media::{Bin, Ear, Means, Media, clean_voices::Cleaner, voice::by_network},
            objects::{ObjectMeans, Objects},
        },
        window::NoWindow,
        works::{
            Afresh, DraftBook, Examine, ModelShelf, Tools, attention::Attention, examine_files,
        },
    },
    shelves::{ShelfHands, ShelfPlaces, ShelvesHome, ShelvesPort, words::not_done},
    terminal::say,
    workspace::{SettingsHome, SettingsKeeper, SettingsPort, as_asked, chosen_in},
};
use anyhow::Context as _;
use kernel::{Host, NoEdits, Opened};
use lettering::Fonts;
use protocol::{ConnectorId, FileState};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Кем ядро знает программу, которая нас запустила.
const LAUNCHER: &str = "launcher";

/// Сколько ждать начатого чужими программами. Не настройка: просьбы исполняются мгновения. Подтверждённое к этому времени уже
/// сбережено, и если система ждать не станет, пропадёт только то, на что ещё никто не получил квитанции.
const STARTED_WORK_TAKES: Duration = Duration::from_secs(20);

/// Как часто смотреть, дописалось ли видео. Не настройка: заканчивать службе некуда спешить, а человек этого не видит.
const EXPORT_LOOKS_EVERY: Duration = Duration::from_millis(100);

#[cfg(test)]
pub(super) mod stand;

pub(super) struct Service {
    pub(super) host: Host,
    pub(super) home: ProjectHome,
    /// Кадры, звук и экспорт. Видеокарту открывает первая просьба о них.
    pub(super) engine: EnginePorts,
    pub(super) desk: Arc<Mutex<DoorDesk>>,
    settings: SettingsHome,
    shelves: ShelvesHome,
    /// Записывает, кто и что здесь делал.
    black_box: Option<BlackBox>,
    /// Открыты ли каналы. С тем, кто запустил, говорят и без них.
    has_channels: bool,
    /// Сколько ждать начатого в конце.
    pub(super) patience: Duration,
    /// Сколько ждать экспорт, который молчит.
    pub(super) silence: Duration,
    /// Сколько ждать помощника, которому велели остановиться.
    pub(super) helper_leaves_within: Duration,
    pub(super) last_save: LastSave,
    /// Сколько ждать диска в последний раз.
    pub(super) disk_answers_within: Duration,
    /// Без него не вышли бы сроки у жестов, вопросов и ушедших клиентов.
    _keeper: Keeper,
    /// Пишет настройки на диск и замечает, что их сменили в другом месте.
    settings_keeper: Option<SettingsKeeper>,
    /// Замечает, что на полки человека положили что-то в другом месте.
    shelf_hands: Option<ShelfHands>,
}

/// Чем служба достаёт до помощников, сети и чужих файлов. В проверках у неё подставные.
pub(super) struct Hands {
    /// Пишет видео в файл.
    pub runner: Box<dyn ExportRunner>,
    pub models: Arc<dyn ModelLibrary>,
    pub examine: Examine,
    /// Где помечают черновики файлов, которые пишут службы.
    pub drafts: DraftBook,
    /// Кто пробует эффекты и пишет плёнки кеша.
    pub makers: Makers,
    /// Кто чистит голоса клипов.
    pub cleaner: Cleaner,
    /// Кто слушает речь.
    pub ear: Ear,
    /// Корзина системы.
    pub bin: Bin,
    /// Кеш, на полки которого службы кладут готовое.
    pub cache: CacheCare,
    /// Чем службы ищут предметы.
    pub objects: ObjectMeans,
}

impl Service {
    pub fn open(
        project: Option<PathBuf>,
        settings: SettingsHome,
        black_box: BlackBox,
    ) -> anyhow::Result<Self> {
        let cache = CacheCare::of(cache_home().clone());
        let hands = Hands {
            runner: Box::new(HelperProcess::new(Arc::new(|| ()))),
            models: Arc::new(StoredModels::new(models_home())?),
            examine: examine_files(AppConfig::default().media.still_time()?),
            drafts: DraftBook::at(drafts_home()),
            makers: Makers::of_helpers(),
            cleaner: by_network(),
            ear: Arc::new(Hearing::default()),
            bin: Arc::new(crate::desktop::move_to_trash),
            objects: ObjectMeans::default(),
            cache,
        };
        let shelves = ShelvesHome::new(ShelfPlaces::of(&settings), Fonts::shared().clone());
        let homes = (settings, shelves);
        Self::open_with(ProjectHome::default(), hands, project, homes, black_box)
    }

    /// `home` пишет проект на диск, `hands` делают всё, что достаёт до мира снаружи.
    pub(super) fn open_with(
        home: ProjectHome,
        hands: Hands,
        project: Option<PathBuf>,
        (settings_home, shelves_home): (SettingsHome, ShelvesHome),
        black_box: BlackBox,
    ) -> anyhow::Result<Self> {
        let Hands {
            runner,
            models,
            examine,
            drafts,
            makers,
            cleaner,
            ear,
            bin,
            cache,
            objects,
        } = hands;
        let settings = settings_home.now();
        // Проект отдают сессии сразу, а не меняют на него пустой: первая же версия принадлежит ему, и сценарий может на неё
        // рассчитывать.
        let opened = match project {
            Some(path) => {
                let file = home.read(path.clone());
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
        let gates = cache.gates().clone();
        let desk = ExportDesk::new(runner, settings.clients.exports_kept(), gates);
        let card = OwnCard::new(settings.footage_looks(), settings.sound_graphs.choices());
        let models = ModelShelf::new(models);
        let file = home.clone();
        let card = as_asked(&settings_home, models.known(), Arc::new(card), move || {
            file.path()
        });
        let card = Arc::new(card);
        let attention = Attention::new(desk.clone());
        let shop = Arc::clone(&card);
        let notes: NotesOfCard = Arc::new(move || {
            let own = shop.for_file().ok()?;
            Some(CardNotes::beside(own.trials))
        });
        let proxies = KnownProxies::of_system(settings.proxies.scale(), notes);
        let shop = Arc::clone(&card);
        let costs: CostsOfCard = Arc::new(move || {
            let own = shop.for_file().ok()?;
            Some(FrameCosts::of_card(own.trials.card()))
        });
        let frames = KnownFrames::new(FrameShelves::of_system(), costs);
        let beside = Beside::of(home.clone());
        let known = (proxies, frames);
        let ahead = Ahead::new(makers, known, beside.clone(), cache.gates(), &attention);
        let effects = ahead.known.effects.clone();
        let physics = ahead.known.physics.clone();
        let afresh = Afresh::default();
        let fonts = fonts_with(shelves_home.fonts_folder().map(std::path::Path::to_owned));
        let tools = Tools {
            ahead,
            objects: Objects::new(objects, cache.gates()),
            workshop: card,
            models,
            examine,
            heard: Default::default(),
            attention,
            drafts,
            media: Media::new(
                Means {
                    fonts,
                    cache,
                    cleaner,
                    ear,
                    bin,
                },
                &afresh,
            ),
            afresh,
        };
        let chosen = chosen_in(&settings_home);
        let mut engine = EnginePorts::new(tools, chosen, desk, &settings.clients);
        engine.follow(&black_box);
        let program = ProgramPorts::of(Arc::new(SettingsPort::new(settings_home.clone())))
            .and(Arc::new(ShelvesPort::new(shelves_home.clone())))
            .and(Arc::new(NoWindow))
            .and_told_by(Arc::new(NoScreen));
        let clients = &settings.clients;
        let host = crate::session::start(opened, clients, history, actions, &engine, program)?;
        home.is_carried_by(&host);
        black_box.watch_project(&host);
        settings_home.serve(&host);
        shelves_home.serve(&host);
        // О полке, которую не прочесть, узнаёт тот, кто читает терминал: окна здесь нет. А эффекты из папки сами не пробуют: библиотеки, которая их ждёт, здесь тоже нет, но
        // попросить проверить их может программа.
        shelves_home.followed_by(move |shelves| {
            effects.seek(Sought::Folder, shelves.seen().contents.effects.for_trial());
            for about in shelves.take_complaints() {
                say(format_args!("{}", not_done(&about)));
            }
        });
        replaces.serve(&host);
        beside.serve(&host, &physics);
        engine.carry_exports(&host, OwnerReads::TheTerminal)?;
        engine.start_works(&host)?;
        match home.trouble() {
            Some(FileTrouble::OpenElsewhere) => eprintln!(
                "The project is already open in another window, so nothing is written to its file \
                 while that window has it"
            ),
            Some(FileTrouble::LockUnreadable) => eprintln!(
                "The lock beside the project belongs to another user and cannot be read, so \
                 nothing is written to the project"
            ),
            Some(FileTrouble::ChangedOutside { .. }) | None => {}
        }
        home.keep_copies_in(near_known_projects(SafePlaces::usual(), &settings_home));
        let last_save = LastSave::new(host.clone(), home.clone(), AtTheEnd::SaveTheFile);
        // Список коннекторов лежит рядом с настройками.
        let folder = settings_home.folder();
        let desk = DoorDesk::closed(&host, folder.as_deref(), OwnerIs::Away);
        Ok(Self {
            _keeper: Keeper::of_dues(host.clone())?,
            settings_keeper: Some(SettingsKeeper::start(settings_home.clone())?),
            settings: settings_home,
            shelf_hands: Some(ShelfHands::start(
                &shelves_home,
                (&AppConfig::default().background).into(),
            )?),
            shelves: shelves_home,
            black_box: Some(black_box),
            has_channels: false,
            desk: Arc::new(Mutex::new(desk)),
            host,
            home,
            engine,
            patience: STARTED_WORK_TAKES,
            silence: settings.clients.silent_export(),
            helper_leaves_within: HELPER_LEAVES_WITHIN,
            last_save,
            disk_answers_within: DISK_ANSWERS_WITHIN,
        })
    }

    /// Открывает каналы и отдаёт их адреса. Включённый канал, который не открылся, — отказ: молча служить некому.
    pub fn open_door(
        &mut self,
        door: &DoorSettings,
        clients: &ClientSettings,
    ) -> anyhow::Result<Vec<String>> {
        let mut desk = lock(&self.desk);
        desk.follow(door, clients);
        self.has_channels = true;
        let view = desk.view();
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
        let mut desk = lock(&self.desk);
        desk.vouch(&connector, grants);
        let door = desk.door_for_streams()?;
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
    pub fn serve_until(mut self, stop: &Stop) -> anyhow::Result<()> {
        let writer = Arc::new(AtomicProjectWriter::new());
        let scribe = Scribe::start(self.host.clone(), self.home.clone(), writer, tell)?;
        let following = Following::start(
            &self.settings,
            Obeys {
                scribe,
                black_box: self.black_box.take(),
                door: self.has_channels.then(|| Arc::clone(&self.desk)),
            },
        );
        let ending = stop.wait();
        // Сначала перестают принимать: просьба, на которую ответили бы «готово» после последней записи, осталась бы только в памяти.
        self.host.refuse_edits(NoEdits::Ending);
        self.settings.stop_accepting();
        self.shelves.stop_accepting();
        self.settings_keeper = None;
        self.shelf_hands = None;
        // Дальше настройки уже никого не касаются: с этого мига открывать каналы и сохранять по сроку некому.
        let Obeys {
            scribe, black_box, ..
        } = following.stop();
        // Кадров и звука ждать уже незачем.
        self.engine.pause();
        // Подтверждённое бережётся раньше, чем чего-нибудь ждут: сколько будет ждать система, неизвестно. О неудаче скажет вторая
        // запись: к ней доделают и то, что успели начать.
        drop(self.save(stop));
        self.settings.write_last(&|| stop.is_asked_again());
        self.shelves.finish(&|| stop.is_asked_again());
        lock(&self.desk).shut();
        self.wait_for_started_work(stop);
        let saved = self.save(stop);
        if ending == Ending::LeftAlone {
            self.finish_exports(stop);
        }
        self.engine.close();
        self.wait_for_helper(stop);
        // Файл отпускают последним: до этого мига его могли ещё дописывать.
        self.home.let_go();
        scribe.leave();
        if let Some(mut black_box) = black_box {
            black_box.stop();
        }
        self.explain(saved?)?;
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

    fn save(&mut self, stop: &Stop) -> anyhow::Result<Kept> {
        let is_hurried = || stop.is_asked_again();
        let kept = self.last_save.keep(self.disk_answers_within, &is_hurried);
        kept.map_err(|why| match why {
            NotSafe::Nowhere(why) => {
                anyhow::anyhow!("the project is lost: {}", not_kept_text(&why))
            }
            NotSafe::UntilRestart { copy, why } => anyhow::anyhow!(
                "the project is kept only until the computer restarts, in {}: {}",
                copy.display(),
                not_kept_text(&why)
            ),
            NotSafe::OnlyByHand { copy } => anyhow::anyhow!(
                "the project is kept in {}, but no folder remembers it: open it from there",
                copy.display()
            ),
        })
    }

    /// Говорит, где теперь лежит работа. Копия вместо своего файла — ошибка, если файл у проекта есть.
    fn explain(&self, kept: Kept) -> anyhow::Result<()> {
        let Kept::Aside { copy, why } = kept else {
            return Ok(());
        };
        let copy = copy.display();
        let Some(own) = self.home.path() else {
            say(format_args!("The project is kept in {copy}"));
            return Ok(());
        };
        let why = match &why {
            WhyAside::NotWritten(why) => words(why),
            why => why.to_string(),
        };
        anyhow::bail!(
            "{} does not have the last changes: {why}. The whole project is kept in {copy}",
            own.display(),
        )
    }

    /// Ждёт, пока доделают правки и записи, начатые до закрытия двери. Попросили закончить второй раз — ждать перестают.
    fn wait_for_started_work(&self, stop: &Stop) {
        let until = Instant::now() + self.patience;
        let is_busy =
            || !lock(&self.desk).is_empty() || self.host.file_state() == FileState::Saving;
        while is_busy() && Instant::now() < until && !stop.is_asked_again() {
            std::thread::sleep(LOOKS_EVERY);
        }
    }

    /// Запустивший нас ушёл, а видео просил дописать и без него. Остальные его экспорты ядро уже остановило. Система просит
    /// закончить — ждать перестают: недописанное уберёт помощник. За молчащим помощником экспорт смотрит сам, а здесь ждут, чтобы он успел его
    /// закрыть. Не вышел и тогда — держать из-за него службу незачем.
    fn finish_exports(&self, stop: &Stop) {
        let patience = self.silence + self.helper_leaves_within;
        let (mut heard, mut since) = (self.engine.exports_heard(), Instant::now());
        while self.engine.has_exports() && !stop.is_asked_again() {
            std::thread::sleep(EXPORT_LOOKS_EVERY);
            let now_heard = self.engine.exports_heard();
            if now_heard != heard {
                (heard, since) = (now_heard, Instant::now());
            } else if since.elapsed() >= patience {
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
        while self.engine.is_export_running() && Instant::now() < until && !stop.is_asked_again() {
            std::thread::sleep(LOOKS_EVERY);
        }
    }
}

/// Где служба ищет копии прошлых запусков, кроме обычных мест: рядом с проектами, которые открывали на этом компьютере. Личная папка бывает и закрыта, и тогда
/// копия ложилась туда, а после перезапуска о ней больше никто не помнит.
pub(super) fn near_known_projects(places: SafePlaces, settings: &SettingsHome) -> SafePlaces {
    let (memory, wanted) = (settings.memory(), settings.now());
    let places = places.near(memory.recent.listed(wanted.recent));
    places.keeping_discarded(wanted.unsaved_work.keeps_discarded())
}

/// Рассказывает о неудавшемся автосохранении тому, кто читает терминал. Удачное молчит.
fn tell(told: Told) {
    let why = match told {
        Told::Ended(Ended {
            stored: Err(StoreError::NotStored(why)),
            is_counter: false,
            ..
        }) => StoreError::NotStored(why).into(),
        Told::Stuck(_, trouble, _) => NotWritten::NotOurs(trouble),
        Told::NotSafe(why) => {
            match &why {
                NotSafe::Nowhere(why) | NotSafe::UntilRestart { why, .. } => {
                    say(format_args!(
                        "No safety copy of the work: {}",
                        not_kept_text(why)
                    ));
                }
                NotSafe::OnlyByHand { copy } => say(format_args!(
                    "A safety copy of the work is in {}. No folder remembers it, so open it from there",
                    copy.display()
                )),
            }
            return;
        }
        Told::SafeAgain => {
            say(format_args!("A safety copy of the work is kept again"));
            return;
        }
        // Остальное — ответы окну, в котором нажимают Ctrl+S: у службы его нет.
        Told::Ended(_)
        | Told::PutAside { .. }
        | Told::AllInFile(_)
        | Told::NotNext(_)
        | Told::FileChecked(_)
        | Told::DiskIsSilent(_)
        | Told::IsFree => return,
    };
    say(format_args!("The project was not saved: {}", words(&why)));
}

/// Почему проект не лёг в файл — словами для того, кто читает терминал.
fn words(why: &NotWritten) -> String {
    match why {
        NotWritten::File(error) => write_error_text(error),
        other => other.to_string(),
    }
}
