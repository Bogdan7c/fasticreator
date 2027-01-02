//! Коннекторы, которые завёл владелец: кто они, что им можно и отпечаток секрета. Файл `connectors.json` рядом с настройками,
//! открытый только владельцу. Самого секрета в нём нет.
//!
//! Не прочиталось — не разрешено: испорченный файл не пускает никого, и поверх него не пишут, пока владелец не разберётся.
use super::{
    access::{Access, Level},
    private_file,
    profiles::Profile,
    roles::{self, Places, RightChoice, Role, RoleId},
};
use channel::{Origin, Pass, SecretPrint};
use protocol::{ConnectorId, Decision, Grant, Right, Scope, Secret};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fmt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) const FILE_NAME: &str = "connectors.json";
/// Версия файла: чужую не читают наугад. Во второй появились роли.
const VERSION: u32 = 2;
/// Прежнюю читают без потерь и переписывают нынешней при первой правке.
const WITHOUT_ROLES: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connector {
    pub id: ConnectorId,
    /// Как его зовёт владелец.
    pub name: String,
    pub profile: Profile,
    /// Отключённого не пускают, но права и секрет его целы.
    pub is_on: bool,
    /// Свои выдачи, в порядке, в котором их сверяет ядро. За ними идут выдачи роли о том, о чём своих нет.
    pub grants: Vec<Grant>,
    /// Когда кончаются права коннектора: секунды от начала 1970 года. Принадлежит ему, а не выдачам: роль кончается с ним.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// Папки этой программы: в них действуют права на файлы, не назвавшие своих папок, — и свои, и из роли.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<RoleId>,
    #[serde(default, skip_serializing_if = "EngineeringLine::is_settled")]
    pub engineering: EngineeringLine,
    /// Адреса страниц, которым можно стучаться от его имени.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<String>,
    /// Когда он подключался в последний раз: секунды от начала 1970 года.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<u64>,
    secret_sha256: Print,
}

/// Ждёт ли коннектор из прежней версии решения об инженерном праве. Настройки скорости и памяти он менял одним правом
/// на настройки, а съёмку нутра заказывал одним правом читать его; теперь для этого нужно ещё инженерное, и само оно не
/// прибавляется. Пока владелец не решил, окно это говорит.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineeringLine {
    #[default]
    Settled,
    Undecided,
}

impl EngineeringLine {
    // Так просит serde: по ссылке.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn is_settled(&self) -> bool {
        *self == Self::Settled
    }

    /// Что сказать о коннекторе из файла без ролей: спрашивать есть о чём, только если он мог то, что теперь инженерное.
    fn after_upgrade(grants: &[Grant]) -> Self {
        let loses_without = [Right::ChangeSettings, Right::ReadDeep];
        let did_engineer = grants
            .iter()
            .any(|grant| loses_without.contains(&grant.right) && grant.decision != Decision::Deny);
        let is_named = grants.iter().any(|grant| grant.right == Right::Engineering);
        if did_engineer && !is_named {
            Self::Undecided
        } else {
            Self::Settled
        }
    }
}

/// Отпечаток секрета, как он записан в файле. В `Debug` его не видно: тот попадает и в журнал, и в чужие отчёты.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
struct Print(String);

impl Print {
    fn of(secret: &Secret) -> Self {
        Self(SecretPrint::of(secret).to_string())
    }
}

impl fmt::Debug for Print {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("Print(hidden)")
    }
}

impl Connector {
    /// Тот же ли у него ключ, что у `other`.
    pub(super) fn has_the_secret_of(&self, other: &Self) -> bool {
        self.secret_sha256 == other.secret_sha256
    }

    /// `None` — пускать нельзя: выключен или отпечаток испорчен.
    pub(super) fn pass(&self) -> Option<Pass> {
        let secret = SecretPrint::read(&self.secret_sha256.0).ok()?;
        let pages = self.pages.iter();
        self.is_on.then(|| Pass {
            connector: self.id.clone(),
            secret,
            pages: pages.filter_map(|page| Origin::new(page).ok()).collect(),
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    roles: Vec<Role>,
    connectors: Vec<Connector>,
}

/// Всё, что лежит в файле: коннекторы и роли, которые они носят.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Listing {
    pub connectors: Vec<Connector>,
    pub roles: Vec<Role>,
}

/// Почему со списком не вышло.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConnectorsError {
    /// Файл есть, но прочитать его нельзя. Поверх него не пишут.
    #[error("{} cannot be read: {why}", path.display())]
    Unreadable { path: PathBuf, why: String },
    #[error("{} cannot be written: {why}", path.display())]
    NotWritten { path: PathBuf, why: String },
    #[error("there is no such connector")]
    NotFound,
    #[error("a connector needs a name")]
    NoName,
    #[error("“{0}” is not an address of a page, like https://example.com or http://localhost:5173")]
    NotAPage(String),
    #[error("the system gave no random numbers for a secret")]
    NoRandomness,
    #[error("there is no such role")]
    NoSuchRole,
    #[error("a role needs a name of its own")]
    RoleName,
    #[error("files are allowed only in folders: add a folder first")]
    NoFolder,
    #[error("the list was changed elsewhere in the meantime: look again and repeat")]
    ChangedElsewhere,
    #[error("this program's rights cannot become a role without changing what it may do")]
    RoleWouldChange,
    #[error("two connections cannot have one identifier: {0}")]
    SameId(String),
}

/// Список вместе со своим файлом.
#[derive(Default)]
pub(super) struct Connectors {
    listing: Listing,
    /// `None` — хранить негде: список живёт до закрытия программы.
    path: Option<PathBuf>,
    problem: Option<ConnectorsError>,
    /// Что лежало в файле в последний раз.
    in_file: Option<InFile>,
    /// Растёт с каждой переменой списка, своей или чужой.
    revision: u64,
    /// Какой список видел тот, чью правку сейчас исполняют.
    expected: Option<u64>,
}

/// Содержимое файла или почему его не взять. `Ok(None)` — файла нет.
type InFile = Result<Option<Vec<u8>>, String>;

impl Connectors {
    pub fn load(folder: Option<&Path>) -> Self {
        let mut connectors = Self {
            path: folder.map(|folder| folder.join(FILE_NAME)),
            ..Self::default()
        };
        connectors.refresh();
        connectors
    }

    /// Тот же список без файла: на нём пробуют просьбу, прежде чем отдать её файлу.
    pub fn over(listing: Listing) -> Self {
        Self {
            listing,
            ..Self::default()
        }
    }

    pub fn listing(&self) -> &Listing {
        &self.listing
    }

    /// Перечитывает файл, если его поменяли без нас. Отвечает, поменялось ли что-нибудь.
    pub fn refresh(&mut self) -> bool {
        let Some(path) = &self.path else {
            return false;
        };
        let in_file = private_file::read(path).map_err(|error| error.to_string());
        if self.in_file.as_ref() == Some(&in_file) {
            return false;
        }
        let listing = match &in_file {
            Ok(Some(bytes)) => read_list(bytes),
            Ok(None) => Ok(Listing::default()),
            Err(why) => Err(why.clone()),
        };
        (self.listing, self.problem) = match listing {
            Ok(listing) => (listing, None),
            Err(why) => {
                let path = path.clone();
                let problem = ConnectorsError::Unreadable { path, why };
                (Listing::default(), Some(problem))
            }
        };
        self.in_file = Some(in_file);
        self.revision += 1;
        true
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Следующие правки пройдут, только пока список тот, который видел просящий. `None` — правит тот, кто смотрит на сам
    /// список.
    pub fn expect(&mut self, seen: Option<u64>) {
        self.expected = seen;
    }

    #[cfg(test)]
    pub fn list(&self) -> &[Connector] {
        &self.listing.connectors
    }

    #[cfg(test)]
    pub fn roles(&self) -> &[Role] {
        &self.listing.roles
    }

    pub fn problem(&self) -> Option<&ConnectorsError> {
        self.problem.as_ref()
    }

    /// Меняет список и записывает его. Не записалось — всё остаётся как было: права, которых нет в файле, после перезапуска
    /// исчезли бы. От чтения до записи список занят: правка, сделанная тем временем другой программой, иначе пропала бы.
    fn change<T>(
        &mut self,
        how: impl FnOnce(&mut Listing) -> Result<T, ConnectorsError>,
    ) -> Result<T, ConnectorsError> {
        let turn = self.path.as_deref().map(private_file::Turn::wait);
        let _turn = turn.transpose().map_err(|error| self.not_written(&error))?;
        self.refresh();
        if let Some(problem) = &self.problem {
            return Err(problem.clone());
        }
        // Под замком и после перечитывания: раньше этого мига чужая правка ещё могла не дойти.
        if self.expected.is_some_and(|seen| seen != self.revision) {
            return Err(ConnectorsError::ChangedElsewhere);
        }
        let mut listing = self.listing.clone();
        let done = how(&mut listing)?;
        self.write(&listing)?;
        self.listing = listing;
        Ok(done)
    }

    fn write(&mut self, listing: &Listing) -> Result<(), ConnectorsError> {
        check_ids(&listing.connectors).map_err(ConnectorsError::SameId)?;
        let Some(path) = &self.path else {
            self.revision += 1;
            return Ok(());
        };
        let file = File {
            version: VERSION,
            roles: listing.roles.clone(),
            connectors: listing.connectors.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&file).map_err(|error| error.to_string());
        let written = bytes.and_then(|bytes| {
            let written = private_file::replace(path, &bytes);
            written.map(|()| bytes).map_err(|error| error.to_string())
        });
        let bytes = written.map_err(|why| self.not_written(&why))?;
        self.in_file = Some(Ok(Some(bytes)));
        self.revision += 1;
        Ok(())
    }

    fn not_written(&self, why: &impl ToString) -> ConnectorsError {
        ConnectorsError::NotWritten {
            path: self.path.clone().unwrap_or_default(),
            why: why.to_string(),
        }
    }

    /// Заводит коннектор и отдаёт его секрет: больше его никто не покажет.
    pub fn add(
        &mut self,
        name: &str,
        profile: Profile,
        grants: Vec<Grant>,
    ) -> Result<(ConnectorId, Secret), ConnectorsError> {
        let name = plain_name(name)?;
        let secret = new_secret()?;
        let id = new_id(&name)?;
        let mut connector = Connector {
            id: id.clone(),
            name,
            profile,
            is_on: true,
            grants,
            until: None,
            folders: Vec::new(),
            role: None,
            engineering: EngineeringLine::Settled,
            pages: Vec::new(),
            last_seen: None,
            secret_sha256: Print::of(&secret),
        };
        roles::remember_bounds(&mut connector);
        self.change(|listing| {
            listing.connectors.push(connector);
            Ok(())
        })?;
        Ok((id, secret))
    }

    pub fn edit(
        &mut self,
        id: &ConnectorId,
        how: impl FnOnce(&mut Connector),
    ) -> Result<(), ConnectorsError> {
        self.change(|listing| {
            how(listing.connector(id)?);
            Ok(())
        })
    }

    pub fn rename(&mut self, id: &ConnectorId, name: &str) -> Result<(), ConnectorsError> {
        let name = plain_name(name)?;
        self.edit(id, |connector| connector.name = name)
    }

    /// Все страницы разом: так их называет тот, кто заводит коннектор из командной строки.
    pub fn set_pages(&mut self, id: &ConnectorId, pages: &[String]) -> Result<(), ConnectorsError> {
        let pages = pages.iter().map(|page| as_a_browser_names_it(page));
        let pages = pages.collect::<Result<Vec<_>, _>>()?;
        self.edit(id, |connector| connector.pages = pages)
    }

    pub fn add_page(&mut self, id: &ConnectorId, page: &str) -> Result<(), ConnectorsError> {
        let page = as_a_browser_names_it(page)?;
        self.edit(id, |connector| {
            if !connector.pages.contains(&page) {
                connector.pages.push(page);
            }
        })
    }

    pub fn remove_page(&mut self, id: &ConnectorId, page: &str) -> Result<(), ConnectorsError> {
        self.edit(id, |connector| connector.pages.retain(|own| own != page))
    }

    /// Прежний секрет с этого мига не годится.
    pub fn replace_secret(&mut self, id: &ConnectorId) -> Result<Secret, ConnectorsError> {
        let secret = new_secret()?;
        let print = Print::of(&secret);
        self.edit(id, |connector| connector.secret_sha256 = print)?;
        Ok(secret)
    }

    /// `seen` — когда коннектор подключался в последний раз, если подключался.
    pub fn remember_seen(
        &mut self,
        seen: impl Fn(&ConnectorId) -> Option<u64>,
    ) -> Result<(), ConnectorsError> {
        self.change(|listing| {
            for connector in &mut listing.connectors {
                connector.last_seen = seen(&connector.id).or(connector.last_seen);
            }
            Ok(())
        })
    }

    pub fn remove(&mut self, id: &ConnectorId) -> Result<(), ConnectorsError> {
        self.change(|listing| {
            let list = &mut listing.connectors;
            let known = list.iter().position(|one| one.id == *id);
            list.remove(known.ok_or(ConnectorsError::NotFound)?);
            Ok(())
        })
    }

    /// Ступень, выбранная на карточке. Строят её по записанному в миг записи, а не по тому, что показывала страница: иначе
    /// щелчок по прежней странице вернул бы отнятое предыдущим. Она заменяет строки ступеней и папок — это карточка и
    /// обещает; «нет», поставленное своим переключателем права, и срок программы не её. `sign` подписывает выдачи проектом.
    pub fn choose_step(
        &mut self,
        id: &ConnectorId,
        level: Level,
        sign: impl FnOnce(Vec<Grant>) -> Vec<Grant>,
    ) -> Result<(), ConnectorsError> {
        self.edit(id, |connector| {
            let before = Access::read(&roles::own(connector));
            let access = Access::stepped(before.as_ref(), level, connector);
            let grants = sign(access.grants_over(before.as_ref(), &connector.grants));
            connector.grants = keeping_switched_denials(&connector.grants, grants);
            // У «No access» разрешающих строк нет, и срок программы взять не с чего: он остаётся прежним.
            let mut grants = connector.grants.iter();
            if grants.any(|grant| grant.decision != Decision::Deny) {
                roles::remember_term(connector);
            }
            connector.decide_engineering_if_named();
        })
    }

    /// Права целиком, какими их составили, без выбора ступени: прежние прямые запреты остаются.
    pub fn set_grants(
        &mut self,
        id: &ConnectorId,
        grants: Vec<Grant>,
    ) -> Result<(), ConnectorsError> {
        self.edit(id, |connector| {
            let former = connector.folders.clone();
            connector.grants = keeping_denials(&connector.grants, grants);
            roles::remember_bounds(connector);
            // Выдачи без единой папки о списке не говорят: папки принадлежат программе и остаются, пока их не уберут по имени.
            if connector.folders.is_empty() {
                connector.folders = former;
            }
            connector.decide_engineering_if_named();
        })
    }

    /// Добавляет папку к тем, что записаны: остальные просьба не называет.
    pub fn add_folder(&mut self, id: &ConnectorId, folder: &str) -> Result<(), ConnectorsError> {
        self.edit(id, |connector| {
            let mut folders = connector.folders.clone();
            if !folders.iter().any(|own| own == folder) {
                folders.push(folder.to_owned());
            }
            refolder(connector, folders);
        })
    }

    pub fn remove_folder(&mut self, id: &ConnectorId, folder: &str) -> Result<(), ConnectorsError> {
        self.edit(id, |connector| {
            let folders = connector.folders.iter().filter(|own| *own != folder);
            let folders = folders.cloned().collect();
            refolder(connector, folders);
        })
    }

    pub fn set_until(
        &mut self,
        id: &ConnectorId,
        until: Option<u64>,
    ) -> Result<(), ConnectorsError> {
        // Свои сроки строк (файл правят и руками) правка не называет и не трогает: карточка говорит, что они есть.
        self.edit(id, |connector| connector.until = until)
    }

    /// Своё слово коннектора об одном праве.
    pub fn choose_right(
        &mut self,
        id: &ConnectorId,
        right: Right,
        choice: RightChoice,
    ) -> Result<(), ConnectorsError> {
        self.choose_rights(id, &[(right, choice)])
    }

    /// То же о нескольких правах, названных одним щелчком: записываются все или ни одно.
    pub fn choose_rights(
        &mut self,
        id: &ConnectorId,
        choices: &[(Right, RightChoice)],
    ) -> Result<(), ConnectorsError> {
        self.change(|listing| {
            let connector = listing.connector(id)?;
            let places = Places::Folders(&connector.folders);
            for (right, choice) in choices {
                if !roles::choose(&mut connector.grants, *right, *choice, places) {
                    return Err(ConnectorsError::NoFolder);
                }
            }
            connector.decide_engineering_if_named();
            Ok(())
        })
    }

    /// Предел отданного по праву: байты. `None` — без предела.
    pub fn limit_bytes(
        &mut self,
        id: &ConnectorId,
        right: Right,
        most: Option<u64>,
    ) -> Result<(), ConnectorsError> {
        self.edit(id, |connector| limit(&mut connector.grants, right, most))
    }

    pub fn limit_role_bytes(
        &mut self,
        id: &RoleId,
        right: Right,
        most: Option<u64>,
    ) -> Result<(), ConnectorsError> {
        self.change(|listing| {
            limit(&mut listing.role(id)?.grants, right, most);
            Ok(())
        })
    }

    pub fn settle_engineering(
        &mut self,
        id: &ConnectorId,
        answer: EngineeringAnswer,
    ) -> Result<(), ConnectorsError> {
        self.change(|listing| {
            let connector = listing.connector(id)?;
            if answer == EngineeringAnswer::Allow {
                let right = Right::Engineering;
                // Папки этому праву не нужны, поэтому отказать тут нечему.
                let allow = RightChoice::Allow;
                roles::choose(&mut connector.grants, right, allow, Places::NotNamed);
            }
            connector.engineering = EngineeringLine::Settled;
            Ok(())
        })
    }

    /// Надевает роль на коннектор или снимает её.
    pub fn wear(&mut self, id: &ConnectorId, role: Option<RoleId>) -> Result<(), ConnectorsError> {
        self.change(|listing| {
            if let Some(role) = &role {
                listing.role(role)?;
            }
            dress(listing.connector(id)?, role);
            Ok(())
        })
    }

    /// Заводит роль из того, что сейчас можно коннектору, и надевает её на него: права при этом не меняются. Что роли не
    /// выразить без изменения смысла — свои запреты, свой срок или свои папки у отдельного права, ветки, — остаётся у
    /// самой программы.
    pub fn make_role(&mut self, name: &str, from: &ConnectorId) -> Result<RoleId, ConnectorsError> {
        let name = plain_name(name).map_err(|_| ConnectorsError::RoleName)?;
        let id = RoleId(new_id(&name)?.as_str().to_owned());
        let made = id.clone();
        self.change(|listing| {
            listing.name_is_free(&name, &id)?;
            let connector = listing.connectors.iter().find(|one| one.id == *from);
            let connector = connector.ok_or(ConnectorsError::NotFound)?.clone();
            let before = allowed_now(&connector, &listing.roles);
            let (grants, kept) = split_for_role(&connector, &listing.roles);
            listing.roles.push(Role {
                id: id.clone(),
                name,
                grants,
            });
            let changed = listing.connector(from)?;
            changed.role = Some(id);
            changed.grants = kept;
            // Обязательная сверка: роль — только другая запись тех же прав.
            let changed = changed.clone();
            if allowed_now(&changed, &listing.roles) != before {
                return Err(ConnectorsError::RoleWouldChange);
            }
            Ok(())
        })?;
        Ok(made)
    }

    pub fn rename_role(&mut self, id: &RoleId, name: &str) -> Result<(), ConnectorsError> {
        let name = plain_name(name).map_err(|_| ConnectorsError::RoleName)?;
        self.change(|listing| {
            listing.name_is_free(&name, id)?;
            listing.role(id)?.name = name;
            Ok(())
        })
    }

    pub fn choose_role_right(
        &mut self,
        id: &RoleId,
        right: Right,
        choice: RightChoice,
    ) -> Result<(), ConnectorsError> {
        self.change(|listing| {
            let role = listing.role(id)?;
            // Папки роли не нужны: файлы по ней открыты в папках того, кто её носит.
            if !roles::choose(&mut role.grants, right, choice, Places::NotNamed) {
                return Err(ConnectorsError::NoFolder);
            }
            Ok(())
        })
    }

    /// Убирает роль. Кто её носил, остаётся при своих выдачах: ролевые права кончаются, как при отзыве.
    pub fn remove_role(&mut self, id: &RoleId) -> Result<(), ConnectorsError> {
        self.change(|listing| {
            listing.role(id)?;
            listing.roles.retain(|role| role.id != *id);
            let worn = listing.connectors.iter_mut();
            for connector in worn.filter(|connector| connector.role.as_ref() == Some(id)) {
                dress(connector, None);
            }
            Ok(())
        })
    }
}

/// Что владелец решил об инженерном праве коннектора из прежней версии.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineeringAnswer {
    Allow,
    KeepAsIs,
}

impl Connector {
    /// Владелец назвал инженерное право сам — спрашивать о нём больше нечего.
    fn decide_engineering_if_named(&mut self) {
        let mut grants = self.grants.iter();
        if grants.any(|grant| grant.right == Right::Engineering) {
            self.engineering = EngineeringLine::Settled;
        }
    }
}

/// Страницы записывают так, как их назовёт браузер.
pub(super) fn as_a_browser_names_it(page: &str) -> Result<String, ConnectorsError> {
    let origin = Origin::new(page.trim().trim_end_matches('/'));
    let origin = origin.map_err(|_| ConnectorsError::NotAPage(page.to_owned()))?;
    Ok(origin.to_string())
}

/// Ставит программе новый список папок.
fn refolder(connector: &mut Connector, folders: Vec<String>) {
    let is_step = connector.role.is_none()
        && Access::read(&roles::own(connector)).is_some_and(|own| own.level > Level::NoAccess);
    let added = folders
        .iter()
        .filter(|folder| !connector.folders.contains(folder));
    let added: Vec<String> = added.cloned().collect();
    roles::move_to(connector, folders);
    // У ступени файлы идут вместе с нею: то из чтения и записи, о чём своей строки нет, добавленная папка открывает.
    if is_step {
        open_unsaid_files(connector, added);
    }
}

/// Ступень не снимает «нет», поставленное своим переключателем права.
fn keeping_switched_denials(former: &[Grant], grants: Vec<Grant>) -> Vec<Grant> {
    let is_kept =
        |old: &&Grant| old.decision == Decision::Deny && Access::has_own_switch(old.right);
    let kept: Vec<Grant> = former.iter().filter(is_kept).cloned().collect();
    let is_denied = |right| kept.iter().any(|old| old.right == right);
    let grants = grants.into_iter().filter(|grant| !is_denied(grant.right));
    let mut grants: Vec<Grant> = grants.collect();
    grants.extend(kept);
    grants
}

/// Новые выдачи вместе с прежними прямыми запретами. Смена срока или папок запрет не снимает; переключатель отдельного
/// права — снимает, ведь человек включил именно его.
/// Надевает роль на коннектор или снимает её — одним кодом и когда снимают с одного, и когда роль удаляют у всех.
fn dress(connector: &mut Connector, role: Option<RoleId>) {
    // Свои «да» и «спрашивай» перекрыли бы роль, а человек только что выбрал её. Запреты, срок и папки — его ограничения именно для этой программы, и роль их не снимает. Окно говорит об этом до
    // нажатия.
    if role.is_some() && connector.role != role {
        connector
            .grants
            .retain(|grant| grant.decision == Decision::Deny);
    }
    connector.role = role;
}

/// Ступень без папок файловых выдач не заводит, поэтому добавленная папка открывает их здесь — и только в себе: остальные названы не этим действием. То из чтения и записи, о чём у программы уже
/// есть своя строка, — запрет, свои пределы — не трогают.
fn open_unsaid_files(connector: &mut Connector, added: Vec<String>) {
    if added.is_empty() {
        return;
    }
    let scope = Scope {
        folders: added,
        ..Scope::default()
    };
    for right in [Right::ReadFiles, Right::WriteFiles] {
        if !connector.grants.iter().any(|own| own.right == right) {
            let scope = scope.clone();
            let decision = Decision::Allow;
            connector.grants.push(Grant {
                right,
                decision,
                scope,
            });
        }
    }
}

fn keeping_denials(former: &[Grant], grants: Vec<Grant>) -> Vec<Grant> {
    let named: BTreeSet<Right> = grants.iter().map(|grant| grant.right).collect();
    let is_kept = |old: &&Grant| {
        old.decision == Decision::Deny
            && !(Access::has_own_switch(old.right) && named.contains(&old.right))
    };
    let kept: Vec<Grant> = former.iter().filter(is_kept).cloned().collect();
    let is_denied = |right| kept.iter().any(|old| old.right == right);
    let grants = grants.into_iter().filter(|grant| !is_denied(grant.right));
    let mut grants: Vec<Grant> = grants.collect();
    grants.extend(kept);
    grants
}

/// Что сейчас можно программе по каждому праву — словами ядра. Порядок папок смысла не меняет.
fn allowed_now(connector: &Connector, roles: &[Role]) -> Vec<(Right, Decision, Vec<Grant>)> {
    let charter = roles::charter(connector, roles);
    let rights = roles::rights_as_written(charter);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let rulings = rights.rulings(now.as_secs()).into_iter();
    rulings
        .map(|mut ruling| {
            for grant in &mut ruling.grants {
                grant.scope.folders.sort();
            }
            (ruling.right, ruling.decision, ruling.grants)
        })
        .collect()
}

/// Делит права программы на то, что уходит в новую роль, и то, что остаётся у неё самой. Право переезжает целиком: оставь
/// программа хоть одну строку о нём, слово роли для неё пропало бы.
fn split_for_role(connector: &Connector, roles: &[Role]) -> (Vec<Grant>, Vec<Grant>) {
    let same_folders = |folders: &[String]| {
        let theirs: BTreeSet<&String> = folders.iter().collect();
        folders.is_empty() || theirs == connector.folders.iter().collect()
    };
    let is_common = |grant: &Grant| {
        let scope = &grant.scope;
        grant.decision != Decision::Deny
            && scope.variants.is_empty()
            && scope.project.is_none()
            && (scope.until.is_none() || scope.until == connector.until)
            && same_folders(&scope.folders)
    };
    let stays: BTreeSet<Right> = connector
        .grants
        .iter()
        .filter(|grant| !is_common(grant))
        .map(|grant| grant.right)
        .collect();
    let spoken: BTreeSet<Right> = connector.grants.iter().map(|own| own.right).collect();
    let (kept, moved): (Vec<Grant>, Vec<Grant>) = connector
        .grants
        .iter()
        .cloned()
        .partition(|grant| stays.contains(&grant.right));
    let worn = roles::worn(connector, roles).into_iter();
    let of_former = worn.flat_map(|role| role.grants.iter());
    let of_former = of_former.filter(|grant| !spoken.contains(&grant.right));
    let moved = moved.into_iter().map(|mut grant| {
        grant.scope.until = None;
        grant.scope.folders.clear();
        grant
    });
    (moved.chain(of_former.cloned()).collect(), kept)
}

/// Файл правят и руками: два коннектора под одним номером смешали бы права одного с секретом другого.
fn check_ids(connectors: &[Connector]) -> Result<(), String> {
    let mut known = BTreeSet::new();
    let twin = connectors.iter().find(|one| !known.insert(one.id.as_str()));
    match twin {
        Some(twin) => Err(twin.id.as_str().to_owned()),
        None => Ok(()),
    }
}

impl Listing {
    fn connector(&mut self, id: &ConnectorId) -> Result<&mut Connector, ConnectorsError> {
        let known = self.connectors.iter_mut().find(|one| one.id == *id);
        known.ok_or(ConnectorsError::NotFound)
    }

    fn role(&mut self, id: &RoleId) -> Result<&mut Role, ConnectorsError> {
        let known = self.roles.iter_mut().find(|one| one.id == *id);
        known.ok_or(ConnectorsError::NoSuchRole)
    }

    /// Две роли под одним именем человек не различил бы, и регистр букв тут не в счёт.
    fn name_is_free(&self, name: &str, but: &RoleId) -> Result<(), ConnectorsError> {
        let mut others = self.roles.iter().filter(|role| role.id != *but);
        if others.any(|role| same_name(&role.name, name)) {
            return Err(ConnectorsError::RoleName);
        }
        Ok(())
    }
}

fn read_list(bytes: &[u8]) -> Result<Listing, String> {
    let file: File = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    let mut connectors = file.connectors;
    check_roles(&file.roles)?;
    check_ids(&connectors).map_err(|id| format!("two connectors have the identifier \"{id}\""))?;
    match file.version {
        VERSION => {}
        WITHOUT_ROLES => {
            for connector in &mut connectors {
                connector.engineering = EngineeringLine::after_upgrade(&connector.grants);
            }
        }
        newer => {
            return Err(format!(
                "version {newer}, this program reads versions up to {VERSION}"
            ));
        }
    }
    // Прежний вид записи держал срок и папки на выдачах. Нынешний читают как записано: «папок нет» и «срока нет» в нём — тоже
    // ответ владельца, и выдачи на папки вне списка убирают.
    if file.version == WITHOUT_ROLES {
        for connector in &mut connectors {
            if connector.until.is_none() {
                roles::remember_term(connector);
            }
            if connector.folders.is_empty() {
                roles::remember_folders(connector);
            }
        }
    }
    for connector in &mut connectors {
        roles::drop_unseen_folders(connector);
    }
    Ok(Listing {
        connectors,
        roles: file.roles,
    })
}

fn same_name(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

/// Файл правят и руками: роль, которую не отличить от другой по номеру или имени, не берут наугад.
fn check_roles(roles: &[Role]) -> Result<(), String> {
    for (index, role) in roles.iter().enumerate() {
        let mut others = roles.iter().skip(index + 1);
        let twin = others.find(|other| other.id == role.id || same_name(&other.name, &role.name));
        if let Some(twin) = twin {
            return Err(format!(
                "two roles cannot be told apart: \"{}\" and \"{}\"",
                role.name, twin.name
            ));
        }
    }
    Ok(())
}

/// Длиннее в списке не прочитать.
const LONGEST_NAME: usize = 60;

fn plain_name(name: &str) -> Result<String, ConnectorsError> {
    let name = name.trim();
    let shown = name.chars().filter(|sign| !sign.is_control());
    let name: String = shown.take(LONGEST_NAME).collect();
    (!name.is_empty())
        .then_some(name)
        .ok_or(ConnectorsError::NoName)
}

fn random<const COUNT: usize>() -> Result<String, ConnectorsError> {
    let mut bytes = [0; COUNT];
    getrandom::fill(&mut bytes).map_err(|_| ConnectorsError::NoRandomness)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Начало по имени помогает узнать свой секрет среди чужих, а случайные 256 бит — не подобрать.
fn new_secret() -> Result<Secret, ConnectorsError> {
    let text = format!("fcreator_{}", random::<32>()?);
    Secret::new(text).map_err(|_| ConnectorsError::NoRandomness)
}

/// Имя для программ: узнаваемое и неповторимое.
fn new_id(name: &str) -> Result<ConnectorId, ConnectorsError> {
    let mut words = String::new();
    for sign in name.chars().flat_map(char::to_lowercase) {
        if sign.is_ascii_alphanumeric() {
            words.push(sign);
        } else if !words.is_empty() && !words.ends_with('-') {
            words.push('-');
        }
    }
    let words = words.trim_matches('-');
    let start = if words.is_empty() { "client" } else { words };
    let id = format!("{start}-{}", random::<3>()?);
    ConnectorId::new(id).map_err(|_| ConnectorsError::NoName)
}

/// Предел отданного — у всех выдач этого права разом: решает первая подошедшая, и предел не должен от этого зависеть.
fn limit(grants: &mut [Grant], right: Right, most: Option<u64>) {
    let own = grants.iter_mut().filter(|grant| grant.right == right);
    own.for_each(|grant| grant.scope.most_bytes = most);
}

#[cfg(test)]
#[path = "law_tests.rs"]
mod law;
