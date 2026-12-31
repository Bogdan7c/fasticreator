//! Что владелец решил об одном подключении поверх прав его коннектора: урезал или разрешил, пока оно не отключится.
//!
//! Решает только владелец. Урезание действует, пока ядро помнит клиента, и достаётся новым подключениям того же коннектора:
//! иначе программа с тем же секретом вышла бы из-под него, подключившись заново. Разрешение кончается вместе со связью.
use super::{Basis, Because, Need, Permit, Rights, Spending, Verdict, need::names_a_place};
use protocol::{ClientRule, Decision, Grant, Refusal, Right, RuledRight, Scope};
use std::collections::BTreeMap;

/// Решения об одном клиенте, по праву на решение. `AsConnector` здесь не хранят.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Personal(BTreeMap<Right, ClientRule>);

/// Насколько решение урезает. Разрешение и «как у коннектора» не урезают вовсе.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Cap {
    Open,
    Ask,
    Deny,
}

impl Cap {
    fn of(rule: ClientRule) -> Self {
        match rule {
            ClientRule::Ask => Self::Ask,
            ClientRule::Deny => Self::Deny,
            _ => Self::Open,
        }
    }

    const fn rule(self) -> ClientRule {
        match self {
            Self::Open => ClientRule::AsConnector,
            Self::Ask => ClientRule::Ask,
            Self::Deny => ClientRule::Deny,
        }
    }
}

impl Personal {
    pub fn set(&mut self, right: Right, rule: ClientRule) {
        match rule {
            ClientRule::AsConnector => self.0.remove(&right),
            rule => self.0.insert(right, rule),
        };
    }

    pub fn rule(&self, right: Right) -> ClientRule {
        self.0.get(&right).copied().unwrap_or_default()
    }

    pub fn cap(&self, right: Right) -> Cap {
        Cap::of(self.rule(right))
    }

    /// Урезает до `cap`, если решение об этом праве мягче. Ослабить этим нельзя.
    pub fn tighten(&mut self, right: Right, cap: Cap) {
        if cap > self.cap(right) {
            self.set(right, cap.rule());
        }
    }

    /// Накладывает всё, чем урезает `limit`: самое строгое из двух.
    pub fn tighten_to(&mut self, limit: &Self) {
        for right in limit.0.keys() {
            self.tighten(*right, limit.cap(*right));
        }
    }

    pub fn rules(&self) -> Vec<RuledRight> {
        let rules = self.0.iter();
        rules
            .map(|(right, rule)| RuledRight {
                right: *right,
                rule: *rule,
            })
            .collect()
    }

    /// Связь закончилась. Отвечает, было ли чему кончиться.
    pub fn end_visit(&mut self) -> bool {
        let before = self.0.len();
        self.0.retain(|_, rule| *rule != ClientRule::AllowWhileHere);
        self.0.len() != before
    }

    /// Что выходит из решения о коннекторе после решения о самом клиенте.
    fn apply(&self, right: Right, verdict: Verdict) -> Verdict {
        match self.rule(right) {
            ClientRule::Deny if verdict.decision != Decision::Deny => Verdict {
                decision: Decision::Deny,
                because: Because::ClientLimited,
                grant: None,
            },
            // Выдача остаётся названной: по ней считают отданные байты.
            ClientRule::Ask if verdict.decision == Decision::Allow => Verdict {
                decision: Decision::Ask,
                because: Because::MustAsk,
                ..verdict
            },
            ClientRule::AllowWhileHere if can_be_lifted(right, verdict) => Verdict {
                decision: Decision::Allow,
                because: Because::AllowedWhileHere,
                ..verdict
            },
            _ => verdict,
        }
    }
}

/// Поднимает ли разрешение клиенту такое решение. Вопрос и то, чего не давали или прямо запретили, — да. Пределы выдачи — места,
/// ветки, срок, байты — нет: разрешить «пока он здесь» не значит открыть другую папку. Права на файлы без папок не бывает вовсе:
/// иначе такое разрешение открыло бы весь диск.
fn can_be_lifted(right: Right, verdict: Verdict) -> bool {
    match verdict.decision {
        Decision::Allow => false,
        Decision::Ask => true,
        Decision::Deny => {
            let was_not_given = matches!(verdict.because, Because::NotGranted | Because::Denied);
            was_not_given && !names_a_place(right)
        }
    }
}

/// Права коннектора вместе с решениями об одном его клиенте: всё, что о клиенте решают, решают по этой паре.
#[derive(Clone, Copy)]
pub(crate) struct Effective<'a> {
    pub rights: &'a Rights,
    pub personal: &'a Personal,
}

impl Effective<'_> {
    pub fn judge(&self, need: &Need, unix_seconds: u64, spent: &Spending) -> Verdict {
        let verdict = self.rights.judge(need, unix_seconds, spent);
        self.personal.apply(need.right, verdict)
    }

    /// Действует ли ещё выданное разрешение. Байты посчитаны при выдаче и второй раз не считаются.
    pub fn honours(&self, permit: &Permit, unix_seconds: u64) -> Result<(), Refusal> {
        let need = permit.need.already_sent();
        let verdict =
            self.rights
                .judge_in(&permit.given_in, &need, unix_seconds, &Spending::default());
        let verdict = self.personal.apply(need.right, verdict);
        match (verdict.decision, permit.basis) {
            (Decision::Allow, _) | (Decision::Ask, Basis::Answer) => {}
            _ => return Err(verdict.refusal(&need)),
        }
        let mut also = permit.also.iter();
        also.try_for_each(|permit| self.honours(permit, unix_seconds))
    }

    /// Есть ли право хоть где-то.
    pub fn allows_somewhere(&self, right: Right, unix_seconds: u64) -> bool {
        match self.personal.rule(right) {
            ClientRule::Deny | ClientRule::Ask => false,
            ClientRule::AllowWhileHere if !names_a_place(right) => true,
            _ => self.rights.allows_somewhere(right, unix_seconds),
        }
    }

    /// Выдачи, какими их видит сам клиент и владелец: уже с решениями о нём.
    pub fn grants(&self, unix_seconds: u64) -> Vec<Grant> {
        let mut grants = self.rights.grants(unix_seconds);
        for RuledRight { right, rule } in self.personal.rules() {
            match rule {
                ClientRule::Deny => grants.retain(|grant| grant.right != right),
                ClientRule::Ask => {
                    for grant in grants.iter_mut().filter(|grant| grant.right == right) {
                        if grant.decision == Decision::Allow {
                            grant.decision = Decision::Ask;
                        }
                    }
                }
                ClientRule::AllowWhileHere => lift(&mut grants, right),
                _ => {}
            }
        }
        grants
    }
}

/// Показывает разрешение клиенту в списке его выдач.
fn lift(grants: &mut Vec<Grant>, right: Right) {
    let mut is_given = false;
    for grant in grants.iter_mut().filter(|grant| grant.right == right) {
        if grant.decision == Decision::Ask {
            grant.decision = Decision::Allow;
        }
        is_given |= grant.decision == Decision::Allow;
    }
    if !is_given && !names_a_place(right) {
        grants.retain(|grant| grant.right != right);
        grants.push(Grant {
            right,
            decision: Decision::Allow,
            scope: Scope::default(),
        });
    }
}
