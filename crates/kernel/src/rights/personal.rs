//! Что владелец решил об одном подключении поверх прав его коннектора: урезал или разрешил, пока оно не отключится.
//!
//! Решает только владелец. Урезание действует, пока ядро помнит клиента, и достаётся новым подключениям того же коннектора:
//! иначе программа с тем же секретом вышла бы из-под него, подключившись заново. Разрешение кончается вместе со связью.
//! Что из этого выходит по праву, считает `decide`.
use protocol::{ClientRule, Right, RuledRight};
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

    /// Накладывает всё, чем урезает `limit`: самое строгое из двух. Отвечает, стало ли строже.
    pub fn tighten_to(&mut self, limit: &Self) -> bool {
        let before = self.clone();
        for right in limit.0.keys() {
            self.tighten(*right, limit.cap(*right));
        }
        *self != before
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
}
