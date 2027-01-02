//! Дверь глазами программы: настройки, коннекторы с их правами и секретами, открытые каналы и всё, что о них показывает окно.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `settings` | Раздел `[door]` файла настроек: выключатели, адрес, пределы |
//! | `connectors`, `private_file` | Список коннекторов в файле, открытом только владельцу |
//! | `admission` | Список, пропуска двери и права ядра меняются вместе |
//! | `access`, `profiles` | Права ступенями, как их выбирает человек, и заготовки под разные программы |
//! | `roles` | Именованные наборы прав и то, что выходит по каждому праву вместе с причиной |
//! | `watch` | Последние дела подключённых и вопросы владельцу, когда окна нет |
//! | `gates` | Открытые каналы и причина, почему какой-то не открылся |
//! | `view` | Готовое состояние для окна |
//!
//! Сами каналы — крейт [`channel`], права проверяет ядро. Здесь решают только, что из этого включено.
mod access;
mod admission;
mod connectors;
mod errand;
mod gates;
mod holds;
mod meet;
mod private_file;
mod profiles;
mod reading;
mod roles;
mod settings;
#[cfg(test)]
mod tests;
mod view;
mod watch;

pub use access::{Access, Allowed, Level, SettingsAccess};
pub use connectors::{Connector, ConnectorsError, EngineeringAnswer, EngineeringLine};
pub use holds::{Held, Subject, Unwritten};
pub use profiles::Profile;
pub use roles::{RightChoice, RoleId, counts_bytes, needs_folders};
pub use settings::DoorSettings;
pub use view::{ClientView, ConnectorView, DoorQuestion, DoorView, GateView, RoleView};
pub use watch::{Deed, Hurry, OwnerIs, What};

use super::settings::ClientSettings;
use admission::Admission;
use channel::Door;
use gates::Gates;
use kernel::{Answer, DiskFiles, Files, Host, Rights, Session};
use protocol::{
    ClientId, ClientRule, ConnectorId, Delivery, Grant, QuestionId, Refusal, Right, Secret,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, TryRecvError},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use watch::{Urgency, Watch};

/// Просьба владельца. Настройки каналов меняют не здесь, а в файле настроек: [`DoorDesk::follow`].
#[derive(Debug, Clone, PartialEq)]
pub enum DoorAction {
    /// Завести коннектор с правами его профиля. В ответе — секрет, который больше никто не покажет.
    Add {
        name: String,
        profile: Profile,
    },
    Rename {
        connector: ConnectorId,
        name: String,
    },
    /// Ступень, выбранная на карточке. Что она выдаёт, решают в миг записи по записанному.
    ChooseStep {
        connector: ConnectorId,
        level: Level,
    },
    /// Права целиком, какими их составили, без выбора ступени: прежние прямые запреты остаются.
    SetGrants {
        connector: ConnectorId,
        grants: Vec<Grant>,
    },
    /// Просьба называет одну папку или адрес, а не весь список: прежняя страница не вернёт убранного другим щелчком.
    AddFolder {
        connector: ConnectorId,
        folder: String,
    },
    RemoveFolder {
        connector: ConnectorId,
        folder: String,
    },
    /// Когда кончаются права программы, носящей роль. `None` — пока не отключат.
    SetUntil {
        connector: ConnectorId,
        until: Option<u64>,
    },
    /// Своё слово коннектора об одном праве.
    SetRight {
        connector: ConnectorId,
        right: Right,
        choice: RightChoice,
    },
    /// То же о нескольких правах, названных одним щелчком: записываются все или ни одно.
    SetRights {
        connector: ConnectorId,
        choices: Vec<(Right, RightChoice)>,
    },
    /// Сколько байт по этому праву можно отдать всего. `None` — без предела.
    LimitBytes {
        connector: ConnectorId,
        right: Right,
        most: Option<u64>,
    },
    /// Решение об инженерном праве коннектора из прежней версии.
    SettleEngineering {
        connector: ConnectorId,
        answer: EngineeringAnswer,
    },
    /// Надеть роль или снять.
    Wear {
        connector: ConnectorId,
        role: Option<RoleId>,
    },
    /// Новая роль из того, что сейчас можно этому коннектору; он её и наденет.
    MakeRole {
        name: String,
        from: ConnectorId,
    },
    RenameRole {
        role: RoleId,
        name: String,
    },
    SetRoleRight {
        role: RoleId,
        right: Right,
        choice: RightChoice,
    },
    /// Сколько всего байт можно отдать по праву роли.
    LimitRoleBytes {
        role: RoleId,
        right: Right,
        most: Option<u64>,
    },
    RemoveRole(RoleId),
    /// Урезать одно подключение или разрешить ему, пока оно не отключится.
    SetClientRule {
        client: ClientId,
        right: Right,
        rule: ClientRule,
    },
    /// Снять урезание с будущих подключений коннектора.
    LiftNewcomers(ConnectorId),
    /// Страницы браузера, которым можно стучаться от его имени.
    AddPage {
        connector: ConnectorId,
        page: String,
    },
    RemovePage {
        connector: ConnectorId,
        page: String,
    },
    SetPages {
        connector: ConnectorId,
        pages: Vec<String>,
    },
    /// Отключить: связь рвётся сразу, и вернуться он не сможет, пока его не включат.
    Disconnect(ConnectorId),
    /// Снова пускать, с прежними правами и секретом.
    LetIn(ConnectorId),
    /// Новый секрет вместо прежнего. Подключённые по прежнему отключаются.
    ReplaceSecret(ConnectorId),
    Remove(ConnectorId),
    /// Отключить один клиент. Коннектор остаётся, и другой клиент по нему войдёт.
    Expel(ClientId),
    Answer {
        question: QuestionId,
        answer: Answer,
    },
    ForgetTurnedAway,
}

/// Чем просьба кончилась.
#[derive(Debug, Clone, PartialEq)]
pub enum DoorAnswer {
    Done,
    /// Секрет показывают один раз.
    Secret {
        connector: ConnectorId,
        secret: Secret,
    },
}

/// Что вышло из [`DoorDesk::ask`].
pub enum Asked {
    Ready(Result<DoorAnswer, DoorError>),
    /// Итог принесёт поток хозяина списка; окно к тому времени будят.
    Pending(Pending),
}

/// Просьба о списке, которую исполняет поток хозяина.
pub struct Pending(Receiver<Result<DoorAnswer, ConnectorsError>>);

impl Pending {
    /// Итог, если он уже есть. Не ждёт.
    pub fn ready(&self) -> Option<Result<DoorAnswer, DoorError>> {
        match self.0.try_recv() {
            Ok(answer) => Some(answer.map_err(DoorError::from)),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(DoorError::Silent)),
        }
    }

    /// Ждёт итога не дольше `within`. Окну так ждать нельзя.
    fn wait(&self, within: Duration) -> Result<DoorAnswer, DoorError> {
        match self.0.recv_timeout(within) {
            Ok(answer) => Ok(answer?),
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                Err(DoorError::Silent)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DoorError {
    #[error(transparent)]
    Connectors(#[from] ConnectorsError),
    /// Диск со списком коннекторов молчит: просьба ещё исполняется.
    #[error("the connector list has not answered yet; the request is still being carried out")]
    Silent,
    /// Ядро отказало.
    #[error("the program has already left, or its question is closed")]
    Core(Box<Refusal>),
    /// Дверь сейчас закрыта: ни клиентов, ни вопросов нет.
    #[error("the door is closed")]
    Closed,
}

impl From<Refusal> for DoorError {
    fn from(refusal: Refusal) -> Self {
        Self::Core(Box::new(refusal))
    }
}

/// Сколько ждать начатого, когда программа закрывается. Не настройка: дольше человек ждать окна не станет, а ядро начатую
/// правку доделает и без связи.
const LAST_WORDS: Duration = Duration::from_secs(5);

/// Сколько ждущий итога ждёт диска со списком. Не настройка: столько же ждут чужой записи этого файла.
const LIST_ANSWERS_WITHIN: Duration = Duration::from_secs(4);

/// Сколько из этого отдают на последние новости тому, кто слушает медленно. Обещаний здесь нет: не успел — связь рвут.
const LAST_NEWS_WITHIN: Duration = Duration::from_secs(1);

/// Чужая программа живёт в своём процессе: видеопамять ей не отдать, поэтому кадр и звук едут байтами.
const DELIVERIES: [Delivery; 1] = [Delivery::Raw];

pub struct DoorDesk {
    host: Host,
    session: Session,
    door: Door,
    settings: DoorSettings,
    clients: ClientSettings,
    admission: Arc<Admission>,
    /// Где лежит список коннекторов.
    folder: Option<PathBuf>,
    gates: Gates,
    owner_is: OwnerIs,
    /// Кому отзыв из другой программы нужен без задержки: [`Self::watch_closely`].
    urgency: Urgency,
    /// Есть, только пока открыт хоть один канал.
    watch: Option<Watch>,
}

impl DoorDesk {
    /// Дверь, в которую никто не войдёт, пока не позовут [`follow`](Self::follow). `folder` — где лежит список коннекторов;
    /// `None` — хранить негде. Возвращается, когда список прочитан или диск с ним замолчал ([`is_read`](Self::is_read)); окно
    /// так не ждёт — [`closed_at_the_window`](Self::closed_at_the_window).
    pub fn closed(host: &Host, folder: Option<&Path>, owner_is: OwnerIs) -> Self {
        let desk = Self::closed_over(Arc::new(DiskFiles), host, folder, owner_is);
        desk.admission.catch_up(LIST_ANSWERS_WITHIN);
        desk
    }

    /// То же для окна: список читает поток хозяина, а окно увидит его, когда тот прочтётся.
    pub fn closed_at_the_window(host: &Host, folder: Option<&Path>, owner_is: OwnerIs) -> Self {
        Self::closed_over(Arc::new(DiskFiles), host, folder, owner_is)
    }

    /// Прочитан ли список.
    pub fn is_read(&self) -> bool {
        self.admission.is_read()
    }

    /// Всё ли, о чём просили, сделано: проверкам окна ждать больше нечего.
    #[cfg(test)]
    pub fn is_at_rest(&self) -> bool {
        self.admission.is_at_rest()
    }

    /// Есть ли отнятое, которое действует, а в файл не записалось.
    pub fn is_unsaved(&self) -> bool {
        self.admission.is_unsaved()
    }

    /// То же над названным диском: на нём смотрят папки программ.
    fn closed_over(
        files: Arc<dyn Files>,
        host: &Host,
        folder: Option<&Path>,
        owner_is: OwnerIs,
    ) -> Self {
        let (settings, clients) = (DoorSettings::default(), ClientSettings::default());
        let session = host.session();
        let door = Door::new(
            session.clone(),
            settings.limits(&clients),
            DELIVERIES.to_vec(),
        );
        let admission = Admission::new(host.clone(), door.clone(), folder, files);
        if let OwnerIs::AtTheWindow(wake) = &owner_is {
            admission.wake_by(Arc::clone(wake));
        }
        Self {
            host: host.clone(),
            session,
            admission,
            folder: folder.map(Path::to_owned),
            door,
            settings,
            clients,
            gates: Gates::default(),
            owner_is,
            urgency: Urgency::default(),
            watch: None,
        }
    }

    /// Кого будить, когда в двери что-то переменится.
    pub fn wake_by(&mut self, wake: impl Fn() + Send + Sync + 'static) {
        let wake = Arc::new(wake);
        self.admission.wake_by(wake.clone());
        self.owner_is = OwnerIs::AtTheWindow(wake);
    }

    /// Приводит каналы к настройкам: открывает включённые, закрывает выключенные, меняет пределы.
    pub fn follow(&mut self, settings: &DoorSettings, clients: &ClientSettings) {
        if self.settings == *settings && self.clients == *clients {
            return;
        }
        self.door.set_limits(settings.limits(clients));
        self.settings = settings.clone();
        self.clients = *clients;
        // Сторож нужен раньше гостей: иначе первый вошёл бы незамеченным.
        if (settings.local || settings.web) && self.watch.is_none() {
            match self.start_watch() {
                Ok(watch) => self.watch = Some(watch),
                Err(error) => eprintln!("Сторож двери не запустился: {error:#}"),
            }
        }
        self.gates.follow(&self.door, settings);
        if !self.gates.has_open() {
            self.stop_watching();
        }
    }

    /// Служба говорит с тем, кто её запустил, через stdin и stdout: им нужен сторож, а каналы могут быть закрыты.
    pub fn door_for_streams(&mut self) -> anyhow::Result<Door> {
        if self.watch.is_none() {
            self.watch = Some(self.start_watch()?);
        }
        Ok(self.door.clone())
    }

    fn start_watch(&self) -> anyhow::Result<Watch> {
        let folder = self.folder.as_deref();
        Watch::start(
            &self.session,
            &self.admission,
            folder,
            self.owner_is.clone(),
            &self.urgency,
        )
    }

    /// Пока отданное живо, список прав сверяют не реже раза в секунду, даже если новость о перемене на диске потерялась.
    pub fn watch_closely(&self) -> Hurry {
        let hurry = self.urgency.take();
        if let Some(watch) = &self.watch {
            watch.wake();
        }
        hurry
    }

    /// Права того, за кого ручается сама программа: секрета у него нет, и в список он не попадает.
    pub fn vouch(&self, connector: &ConnectorId, grants: Vec<Grant>) {
        self.host
            .set_rights(connector, Rights::read(&DiskFiles, grants));
    }

    /// Просьба того, кто ждёт итога: командной строки, службы, проверок. Окно так не ждёт — [`ask`](Self::ask).
    pub fn carry_out(&self, action: DoorAction) -> Result<DoorAnswer, DoorError> {
        self.carry_out_seen(action, None)
    }

    /// То же с номером списка, который видел просящий ([`DoorView::revision`]): список с тех пор сменили — правка не проходит.
    pub fn carry_out_seen(
        &self,
        action: DoorAction,
        seen: Option<u64>,
    ) -> Result<DoorAnswer, DoorError> {
        match self.ask(action, seen) {
            Asked::Ready(answer) => answer,
            Asked::Pending(pending) => pending.wait(LIST_ANSWERS_WITHIN),
        }
    }

    /// Просьба владельца, без ожидания диска. То, что просьба отнимает, отнято уже к возврату; список правит поток хозяина,
    /// и итог приходит потом. Остальные просьбы говорят только с ядром и дверью и готовы сразу.
    pub fn ask(&self, action: DoorAction, seen: Option<u64>) -> Asked {
        if !errand::is_of_the_list(&action) {
            return Asked::Ready(self.tell_the_core(action));
        }
        // Выдачи подписывают открытым проектом тем, что он есть сейчас.
        let action = match action {
            DoorAction::SetGrants { connector, grants } => DoorAction::SetGrants {
                connector,
                grants: self.host.signed(grants),
            },
            action => action,
        };
        Asked::Pending(Pending(self.admission.ask(action, seen)))
    }

    /// Просьбы, которые списка не правят.
    fn tell_the_core(&self, action: DoorAction) -> Result<DoorAnswer, DoorError> {
        let owner = || {
            let watch = self.watch.as_ref();
            watch.map(|watch| watch.owner).ok_or(DoorError::Closed)
        };
        match action {
            DoorAction::SetClientRule {
                client,
                right,
                rule,
            } => self
                .session
                .set_client_rule(owner()?, client, right, rule)?,
            DoorAction::LiftNewcomers(connector) => {
                self.session.lift_newcomers(owner()?, &connector)?;
            }
            DoorAction::Expel(client) => self.session.expel(owner()?, client)?,
            DoorAction::Answer { question, answer } => {
                self.session.answer(owner()?, question, answer)?;
            }
            DoorAction::ForgetTurnedAway => self.door.forget_turned_away(),
            // Просьбы о списке сюда не приходят ([`errand::is_of_the_list`]).
            _ => {}
        }
        Ok(DoorAnswer::Done)
    }

    fn stop_watching(&mut self) {
        self.remember_seen();
        self.watch = None;
    }

    /// Дописывает, когда кого видели.
    fn remember_seen(&self) {
        let seen = self.watch.as_ref().map(Watch::seen).unwrap_or_default();
        if seen.is_empty() {
            return;
        }
        let seen = seen.into_iter();
        let seen = seen.map(|(connector, at)| (connector, seconds_since_1970(at)));
        self.admission.remember_seen(seen.collect());
    }

    /// Может ли сюда кто-нибудь войти прямо сейчас.
    pub fn is_open(&self) -> bool {
        self.watch.is_some()
    }

    /// Все ли, кого пустили, закончили начатое.
    pub fn is_empty(&self) -> bool {
        self.door.wait_until_empty(Duration::ZERO)
    }

    /// Прощается со всеми и закрывает каналы. Квитанции на то, что выйдет после этого, уже никто не получит. Следующий
    /// [`follow`](Self::follow) откроет дверь снова.
    pub fn shut(&mut self) {
        self.door.part_with_all(LAST_NEWS_WITHIN);
        self.cut();
    }

    fn cut(&mut self) {
        self.settings = DoorSettings::default();
        self.gates = Gates::default();
        self.door.end_all();
    }

    /// То же, и ждёт, пока начатое доделают.
    pub fn close(&mut self) {
        self.shut();
        if !self.door.wait_until_empty(LAST_WORDS) {
            eprintln!("Чужая программа не закончила вовремя: её просьбу доделает ядро");
        }
        self.stop_watching();
        self.admission.catch_up(LIST_ANSWERS_WITHIN);
    }
}

impl Drop for DoorDesk {
    fn drop(&mut self) {
        // Ждать здесь некого, кроме записи начатого: кому это важно, закрыл дверь раньше.
        self.cut();
        self.stop_watching();
        self.admission.catch_up(LIST_ANSWERS_WITHIN);
    }
}

/// Сроки прав и последние дела записаны секундами.
pub fn seconds_since_1970(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}
