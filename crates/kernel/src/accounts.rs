//! Что владелец выдал каждому коннектору и сколько байт по этим выдачам уже ушло.
use crate::{
    clients::{Client, Standing},
    reasons,
    rights::{Cap, Effective, Names, Personal, Rights, Spending, Toll, Verdict},
    time::Now,
};
use protocol::{ConnectorId, ProjectId, Refusal, RefusalCode, Right, RuledRight};
use std::{collections::BTreeMap, time::Duration};

/// Права принадлежат коннектору, а не подключившемуся, и сам он их не приносит. Поэтому переподключение не
/// возвращает отозванного и не начинает счёт байт сначала.
pub(crate) struct Accounts {
    known: BTreeMap<Standing, Account>,
    /// Для коннектора, которому владелец ничего не выдавал.
    nothing: Account,
    /// Открытый проект: права на ветки выдают в нём.
    here: Names,
}

#[derive(Default)]
pub(crate) struct Account {
    pub rights: Rights,
    pub spending: Spending,
    /// Чем урезаны новые и вернувшиеся подключения коннектора: самым строгим из того, чем владелец урезал хоть одно.
    /// Мягче это делает только явное снятие.
    pub newcomers: Personal,
    /// На какое календарное время клиентам рассказан список их прав.
    told_at: u64,
}

impl Accounts {
    pub fn new(project: ProjectId) -> Self {
        let owner = Account {
            rights: Rights::everything(),
            ..Account::default()
        };
        Self {
            known: BTreeMap::from([(Standing::Owner, owner)]),
            nothing: Account::default(),
            here: Names::of(project),
        }
    }

    pub const fn here(&self) -> &Names {
        &self.here
    }

    /// Открыт другой проект. У кого список прав от этого сменился?
    pub fn enter(&mut self, project: ProjectId, now: Now) -> Vec<Standing> {
        self.here = Names::of(project);
        let mut changed = Vec::new();
        for (standing, account) in &mut self.known {
            let told = account.rights.grants(now.unix_seconds);
            account.rights.act_in(&self.here);
            if account.rights.grants(now.unix_seconds) != told {
                changed.push(standing.clone());
            }
        }
        changed
    }

    /// Проект записали копией, и зовут его теперь иначе. Ветки в нём те же самые.
    pub fn rename(&mut self, project: ProjectId) {
        self.here = self.here.and(project);
        for account in self.known.values_mut() {
            account.rights.act_in(&self.here);
        }
    }

    pub fn of(&self, standing: &Standing) -> &Account {
        self.known.get(standing).unwrap_or(&self.nothing)
    }

    /// Что можно этому клиенту: права коннектора вместе с решениями о нём самом.
    pub fn effective<'a>(&'a self, client: &'a Client) -> Effective<'a> {
        Effective {
            rights: &self.of(&client.standing).rights,
            personal: &client.personal,
        }
    }

    pub fn tighten_newcomers(&mut self, connector: &ConnectorId, right: Right, cap: Cap) {
        let standing = Standing::Guest(connector.clone());
        let account = self.known.entry(standing).or_default();
        account.newcomers.tighten(right, cap);
    }

    pub fn newcomer_rules(&self, connector: &ConnectorId) -> Vec<RuledRight> {
        let standing = Standing::Guest(connector.clone());
        self.of(&standing).newcomers.rules()
    }

    pub fn lift_newcomers(&mut self, connector: &ConnectorId) {
        let standing = Standing::Guest(connector.clone());
        if let Some(account) = self.known.get_mut(&standing) {
            account.newcomers = Personal::default();
        }
    }

    pub fn issue(&mut self, connector: &ConnectorId, mut rights: Rights, now: Now) {
        rights.act_in(&self.here);
        let standing = Standing::Guest(connector.clone());
        let account = self.known.entry(standing).or_default();
        account.spending.follow(&rights);
        account.rights = rights;
        account.told_at = now.unix_seconds;
    }

    /// Права из файла, который прочитан до замка. Пока его читали, владелец мог решить иначе, и его слово новее.
    pub fn load(
        &mut self,
        connector: &ConnectorId,
        rights: Rights,
        now: Now,
    ) -> Result<(), Refusal> {
        if self.known.contains_key(&Standing::Guest(connector.clone())) {
            return Err(Refusal::new(RefusalCode::NotAllowedHere).because(reasons::RIGHTS_KNOWN));
        }
        self.issue(connector, rights, now);
        Ok(())
    }

    /// Записывает отданные байты на ту выдачу, которая решила.
    pub fn spend(&mut self, standing: &Standing, verdict: Verdict, bytes: u64) {
        if let Some(account) = self.known.get_mut(standing) {
            account.rights.spend(verdict, bytes, &mut account.spending);
        }
    }

    /// На какую выдачу лягут байты по этому решению.
    pub fn toll(&self, standing: &Standing, verdict: Verdict) -> Option<Toll> {
        self.of(standing).rights.toll(verdict)
    }

    /// Возвращает на выдачу байты, которые до клиента не дошли.
    pub fn give_back(&mut self, standing: &Standing, toll: &Toll, bytes: u64) {
        if let Some(account) = self.known.get_mut(standing) {
            account.spending.give_back(toll, bytes);
        }
    }

    /// У кого с прошлого рассказа сменился список действующих выдач: вышел срок или поправили часы.
    pub fn take_changed(&mut self, now: Now) -> Vec<Standing> {
        let mut changed = Vec::new();
        for (standing, account) in &mut self.known {
            if account.is_changed_by(now) {
                account.told_at = now.unix_seconds;
                changed.push(standing.clone());
            }
        }
        changed
    }

    /// Когда у кого-нибудь сменится список действующих выдач, по ровному счёту времени.
    pub fn next_change(&self, now: Now) -> Option<Duration> {
        let changes = self.known.values().filter_map(|account| {
            if account.is_changed_by(now) {
                return Some(now.running);
            }
            let left = account.rights.next_expiry(now.unix_seconds)? - now.unix_seconds;
            Some(now.running.saturating_add(Duration::from_secs(left)))
        });
        changes.min()
    }
}

impl Account {
    fn is_changed_by(&self, now: Now) -> bool {
        self.rights.is_different_at(self.told_at, now.unix_seconds)
    }
}
