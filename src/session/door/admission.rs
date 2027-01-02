//! Кого пускать и что ему можно: список коннекторов, пропуска двери и права в ядре, всегда вместе.
//!
//! Файл списка один на все запущенные редакторы. Поменял его другой — здесь это действует так же, как своя правка: отключённый
//! там перестаёт входить и сюда.
use super::{
    connectors::{Connector, Connectors, ConnectorsError},
    roles::{self, Role},
};
use channel::Door;
use kernel::{Charter, DiskFiles, Host, RealPath, Rights};
use protocol::ConnectorId;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Права коннектора, как их прочли при последней их перемене: всё, что про них показывает окно, берётся отсюда.
#[derive(Clone, Default)]
pub(super) struct CardRights {
    pub rights: Rights,
    /// Папки программы с настоящими путями, прочитанными тогда же. `None` — папку не прочесть.
    pub folders: Vec<(String, Option<RealPath>)>,
}

impl CardRights {
    fn read(charter: &Charter) -> Self {
        let real = |folder: &String| {
            let path = RealPath::find(&DiskFiles, Path::new(folder));
            (folder.clone(), path.ok())
        };
        Self {
            folders: charter.folders.iter().flatten().map(real).collect(),
            rights: roles::read_rights(charter.clone()),
        }
    }
}

pub(super) struct Admission {
    host: Host,
    door: Door,
    list: Mutex<Listed>,
}

struct Listed {
    connectors: Connectors,
    /// Права, которые ядро уже знает.
    told: BTreeMap<ConnectorId, Charter>,
    /// Права каждого коннектора из списка, и выключенного, с папками такими, какими их прочли. Окно берёт их отсюда: само оно
    /// диск не читает и не расходится с ядром.
    read: BTreeMap<ConnectorId, (Charter, CardRights)>,
    /// Список поменялся, а окну об этом ещё не сказали.
    is_unshown: bool,
}

impl Admission {
    /// `folder` — где лежит список; `None` — хранить негде.
    pub fn new(host: Host, door: Door, folder: Option<&Path>) -> Arc<Self> {
        let mut listed = Listed {
            connectors: Connectors::load(folder),
            told: BTreeMap::new(),
            read: BTreeMap::new(),
            is_unshown: false,
        };
        listed.apply(&host, &door);
        let admission = Arc::new(Self {
            host,
            door,
            list: Mutex::new(listed),
        });
        // Дверь живёт внутри допуска, поэтому обратно он держится слабо.
        let known = Arc::downgrade(&admission);
        admission.door.renew_passes_by(move || {
            if let Some(admission) = known.upgrade() {
                admission.renew();
            }
        });
        admission
    }

    fn lock(&self) -> MutexGuard<'_, Listed> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Меняет список. Новое действует сразу: чьё право отобрано, у того обрывается и начатое. `seen` — какой список видел
    /// просящий: сменили его с тех пор — правка не проходит, иначе старый снимок вернул бы отозванное.
    pub fn change<T>(
        &self,
        seen: Option<u64>,
        how: impl FnOnce(&mut Connectors) -> Result<T, ConnectorsError>,
    ) -> Result<T, ConnectorsError> {
        let mut listed = self.lock();
        listed.connectors.expect(seen);
        let done = how(&mut listed.connectors);
        listed.connectors.expect(None);
        listed.apply(&self.host, &self.door);
        done
    }

    /// Не поменял ли список другой редактор. Отвечает, показывать ли его заново.
    pub fn refresh(&self) -> bool {
        self.renew();
        std::mem::take(&mut self.lock().is_unshown)
    }

    /// То же, когда список понадобился самой двери: показать его заново велят позже, при очередном [`refresh`](Self::refresh).
    fn renew(&self) {
        let mut listed = self.lock();
        if listed.connectors.refresh() {
            listed.apply(&self.host, &self.door);
            listed.is_unshown = true;
        }
    }

    pub fn list(&self) -> Vec<Connector> {
        self.lock().connectors.list().to_vec()
    }

    /// Права коннектора, какими их прочли при последней их перемене. Диск здесь не читают: окно берёт это каждый кадр.
    pub fn rights(&self, id: &ConnectorId) -> CardRights {
        let listed = self.lock();
        let read = listed.read.get(id);
        read.map(|(_, known)| known.clone()).unwrap_or_default()
    }

    pub fn roles(&self) -> Vec<Role> {
        self.lock().connectors.roles().to_vec()
    }

    /// Номер того списка, что сейчас действует.
    pub fn revision(&self) -> u64 {
        self.lock().connectors.revision()
    }

    pub fn problem(&self) -> Option<String> {
        let listed = self.lock();
        listed.connectors.problem().map(ToString::to_string)
    }
}

impl Listed {
    /// Приводит ядро и дверь к списку. С теми, кого по нему не пустили бы, связь рвётся здесь же.
    fn apply(&mut self, host: &Host, door: &Door) {
        self.read_changed();
        let is_on = self.connectors.list().iter().filter(|one| one.is_on);
        let wanted: BTreeMap<_, _> = is_on
            .filter_map(|one| {
                let (charter, _) = self.read.get(&one.id)?;
                Some((one.id.clone(), charter.clone()))
            })
            .collect();
        // У выключенных и убранных прав нет и в ядре: то, что держалось на прежних, кончается.
        for gone in self.told.keys().filter(|id| !wanted.contains_key(id)) {
            host.set_rights(gone, Rights::default());
        }
        for (id, charter) in &wanted {
            if self.told.get(id) != Some(charter)
                && let Some((_, known)) = self.read.get(id)
            {
                host.set_rights(id, known.rights.clone());
            }
        }
        self.told = wanted;
        let passes = self.connectors.list().iter();
        door.set_passes(passes.filter_map(Connector::pass).collect());
    }

    /// Читает права тех, у кого записанное поменялось: папки смотрят на диске только тогда.
    fn read_changed(&mut self) {
        let mut former = std::mem::take(&mut self.read);
        let roles = self.connectors.roles();
        for connector in self.connectors.list() {
            let charter = roles::charter(connector, roles);
            let read = match former.remove(&connector.id) {
                Some((known, read)) if known == charter => read,
                _ => CardRights::read(&charter),
            };
            self.read.insert(connector.id.clone(), (charter, read));
        }
    }
}
