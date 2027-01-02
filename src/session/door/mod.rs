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
mod gates;
mod private_file;
mod profiles;
mod roles;
mod settings;
#[cfg(test)]
mod tests;
mod view;
mod watch;

pub use access::{Access, Allowed, Level, SettingsAccess};
pub use connectors::{Connector, ConnectorsError, EngineeringAnswer, EngineeringLine};
pub use profiles::Profile;
pub use roles::{RightChoice, RoleId, counts_bytes, needs_folders};
pub use settings::DoorSettings;
pub use view::{ClientView, ConnectorView, DoorQuestion, DoorView, GateView, RoleView};
pub use watch::{Deed, Hurry, OwnerIs, What};

use super::settings::ClientSettings;
use admission::Admission;
use channel::Door;
use gates::Gates;
use kernel::{Answer, DiskFiles, Host, Rights, Session};
use protocol::{
    ClientId, ClientRule, ConnectorId, Delivery, Grant, QuestionId, Refusal, Right, Secret,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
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
    /// Ступень, выбранная на карточке: выдачи [`Access::grants_over`] заменяют всё прежнее.
    ChooseStep {
        connector: ConnectorId,
        grants: Vec<Grant>,
    },
    /// Права целиком, какими их составили, без выбора ступени: прежние прямые запреты остаются.
    SetGrants {
        connector: ConnectorId,
        grants: Vec<Grant>,
    },
    /// Папки программы, когда она носит роль: ступени, с которой их называют, у неё нет.
    SetFolders {
        connector: ConnectorId,
        folders: Vec<String>,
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

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DoorError {
    #[error(transparent)]
    Connectors(#[from] ConnectorsError),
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
    /// `None` — хранить негде.
    pub fn closed(host: &Host, folder: Option<&Path>, owner_is: OwnerIs) -> Self {
        let (settings, clients) = (DoorSettings::default(), ClientSettings::default());
        let session = host.session();
        let door = Door::new(
            session.clone(),
            settings.limits(&clients),
            DELIVERIES.to_vec(),
        );
        Self {
            host: host.clone(),
            session,
            admission: Admission::new(host.clone(), door.clone(), folder),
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
        self.owner_is = OwnerIs::AtTheWindow(Arc::new(wake));
    }

    /// Номер списка программ, что сейчас действует.
    pub fn revision(&self) -> u64 {
        self.admission.revision()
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

    pub fn carry_out(&self, action: DoorAction) -> Result<DoorAnswer, DoorError> {
        self.carry_out_seen(action, None)
    }

    /// То же от окна: `seen` — номер списка, который оно показывало ([`DoorView::revision`]). Список с тех пор сменили —
    /// правка не проходит.
    pub fn carry_out_seen(
        &self,
        action: DoorAction,
        seen: Option<u64>,
    ) -> Result<DoorAnswer, DoorError> {
        let list = &self.admission;
        match action {
            DoorAction::Add { name, profile } => {
                let grants = Access::usual(profile.usual_level()).grants();
                let added = list.change(seen, |known| known.add(&name, profile, grants));
                let (connector, secret) = added?;
                return Ok(DoorAnswer::Secret { connector, secret });
            }
            DoorAction::ReplaceSecret(connector) => {
                let secret = list.change(seen, |known| known.replace_secret(&connector))?;
                return Ok(DoorAnswer::Secret { connector, secret });
            }
            DoorAction::Rename { connector, name } => {
                list.change(seen, |known| known.rename(&connector, &name))?;
            }
            DoorAction::ChooseStep { connector, grants } => {
                let grants = self.host.signed(grants);
                list.change(seen, |known| known.choose_step(&connector, grants))?;
            }
            DoorAction::SetGrants { connector, grants } => {
                let grants = self.host.signed(grants);
                list.change(seen, |known| known.set_grants(&connector, grants))?;
            }
            DoorAction::SetFolders { connector, folders } => {
                list.change(seen, |known| known.set_folders(&connector, folders))?;
            }
            DoorAction::SetUntil { connector, until } => {
                list.change(seen, |known| known.set_until(&connector, until))?;
            }
            DoorAction::SetRight {
                connector,
                right,
                choice,
            } => list.change(seen, |known| known.choose_right(&connector, right, choice))?,
            DoorAction::LimitBytes {
                connector,
                right,
                most,
            } => list.change(seen, |known| known.limit_bytes(&connector, right, most))?,
            DoorAction::SettleEngineering { connector, answer } => {
                list.change(seen, |known| known.settle_engineering(&connector, answer))?;
            }
            DoorAction::Wear { connector, role } => {
                list.change(seen, |known| known.wear(&connector, role))?;
            }
            DoorAction::MakeRole { name, from } => {
                list.change(seen, |known| known.make_role(&name, &from))?;
            }
            DoorAction::RenameRole { role, name } => {
                list.change(seen, |known| known.rename_role(&role, &name))?;
            }
            DoorAction::LimitRoleBytes { role, right, most } => {
                list.change(seen, |known| known.limit_role_bytes(&role, right, most))?;
            }
            DoorAction::SetRoleRight {
                role,
                right,
                choice,
            } => list.change(seen, |known| known.choose_role_right(&role, right, choice))?,
            DoorAction::RemoveRole(role) => list.change(seen, |known| known.remove_role(&role))?,
            DoorAction::SetClientRule {
                client,
                right,
                rule,
            } => {
                let owner = self.watch.as_ref().ok_or(DoorError::Closed)?.owner;
                self.session.set_client_rule(owner, client, right, rule)?;
            }
            DoorAction::LiftNewcomers(connector) => {
                let owner = self.watch.as_ref().ok_or(DoorError::Closed)?.owner;
                self.session.lift_newcomers(owner, &connector)?;
            }
            DoorAction::SetPages { connector, pages } => {
                list.change(seen, |known| known.set_pages(&connector, &pages))?;
            }
            DoorAction::Disconnect(connector) => {
                list.change(seen, |known| {
                    known.edit(&connector, |one| one.is_on = false)
                })?;
            }
            DoorAction::LetIn(connector) => {
                list.change(seen, |known| known.edit(&connector, |one| one.is_on = true))?;
            }
            DoorAction::Remove(connector) => list.change(seen, |known| known.remove(&connector))?,
            DoorAction::Expel(client) => {
                let owner = self.watch.as_ref().ok_or(DoorError::Closed)?.owner;
                self.session.expel(owner, client)?;
            }
            DoorAction::Answer { question, answer } => {
                let owner = self.watch.as_ref().ok_or(DoorError::Closed)?.owner;
                self.session.answer(owner, question, answer)?;
            }
            DoorAction::ForgetTurnedAway => self.door.forget_turned_away(),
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
        let kept = self.admission.change(None, |known| {
            known.remember_seen(|connector| seen.get(connector).copied().map(seconds_since_1970))
        });
        if let Err(error) = kept {
            eprintln!("Когда подключались чужие программы, не записано: {error}");
        }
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
    }
}

impl Drop for DoorDesk {
    fn drop(&mut self) {
        // Ждать здесь некого: кому это важно, закрыл дверь раньше.
        self.cut();
        self.stop_watching();
    }
}

/// Сроки прав и последние дела записаны секундами.
pub fn seconds_since_1970(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}
