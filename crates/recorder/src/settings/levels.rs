//! Насколько подробно записывать каждую подсистему одним приёмником.
use crate::forms::{Named, unknown_name};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};
use std::collections::BTreeMap;
use trace::{Label, Level, Subsystem};

/// Общий уровень и подсистемы, у которых он свой.
///
/// В файле это одна таблица: `everywhere = "events"`, `decoding = "trace"`.
#[derive(Clone, Debug)]
pub struct Levels {
    everywhere: Level,
    except: BTreeMap<Subsystem, Level>,
}

const EVERYWHERE: &str = "everywhere";

impl Levels {
    pub const fn everywhere(level: Level) -> Self {
        Self {
            everywhere: level,
            except: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn with(mut self, subsystem: Subsystem, level: Level) -> Self {
        self.set(subsystem, level);
        self
    }

    pub fn set(&mut self, subsystem: Subsystem, level: Level) {
        if level == self.everywhere {
            self.except.remove(&subsystem);
        } else {
            self.except.insert(subsystem, level);
        }
    }

    pub fn of(&self, subsystem: Subsystem) -> Level {
        let own = self.except.get(&subsystem).copied();
        own.unwrap_or(self.everywhere)
    }

    pub fn admits(&self, label: &Label) -> bool {
        self.of(label.subsystem()) >= label.level()
    }

    /// Самый подробный уровень среди подсистем.
    pub fn deepest(&self) -> Level {
        let levels = Subsystem::ALL.iter().map(|subsystem| self.of(*subsystem));
        levels.max().unwrap_or(Level::Off)
    }

    /// По каждой подсистеме — подробнейший из двух: столько нужно писать в кольца, чтобы хватило обоим.
    #[must_use]
    pub fn joined(&self, other: &Self) -> Self {
        let mut joined = Self::everywhere(self.everywhere.max(other.everywhere));
        for subsystem in Subsystem::ALL {
            joined.set(*subsystem, self.of(*subsystem).max(other.of(*subsystem)));
        }
        joined
    }

    /// Всё ли, что есть в кольцах с уровнями `other`, нужно и здесь.
    pub(crate) fn covers(&self, other: &Self) -> bool {
        let mut subsystems = Subsystem::ALL.iter();
        subsystems.all(|subsystem| self.of(*subsystem) >= other.of(*subsystem))
    }
}

/// Равны, если одинаково записывают каждую подсистему, как бы это ни было сказано.
impl PartialEq for Levels {
    fn eq(&self, other: &Self) -> bool {
        self.covers(other) && other.covers(self)
    }
}

impl Eq for Levels {}

impl Serialize for Levels {
    fn serialize<To: Serializer>(&self, to: To) -> Result<To::Ok, To::Error> {
        let everywhere = (EVERYWHERE, self.everywhere.name());
        let except = self.except.iter();
        let except = except.map(|(subsystem, level)| (subsystem.name(), level.name()));
        to.collect_map(std::iter::once(everywhere).chain(except))
    }
}

impl<'de> Deserialize<'de> for Levels {
    fn deserialize<From: Deserializer<'de>>(from: From) -> Result<Self, From::Error> {
        let mut written = BTreeMap::<String, String>::deserialize(from)?;
        fn parsed<Kind: Named, Failure: Error>(name: &str) -> Result<Kind, Failure> {
            Kind::named(name).ok_or_else(|| Failure::custom(unknown_name::<Kind>(name)))
        }
        let everywhere = written
            .remove(EVERYWHERE)
            .ok_or_else(|| From::Error::missing_field(EVERYWHERE))?;
        let mut levels = Self::everywhere(parsed(&everywhere)?);
        for (subsystem, level) in &written {
            levels.set(parsed(subsystem)?, parsed(level)?);
        }
        Ok(levels)
    }
}
