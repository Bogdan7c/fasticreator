//! С какой подробностью писали в каждый миг. Уровни меняют на ходу, и минута, половину которой подсистема
//! молчала, подробной не считается.
use crate::{entry::Period, settings::Levels};
use trace::{Level, Moment, Subsystem};

/// Время с одними и теми же уровнями.
pub(crate) type Stretch = (Period, Levels);

/// Смены уровней журнала в памяти.
#[derive(Default)]
pub(crate) struct LevelHistory(Vec<(Moment, Levels)>);

/// О более давних сменах рассказ скажет «неизвестно»: предел держит память, а не выбирает за человека.
const MOST_CHANGES: usize = 256;

impl LevelHistory {
    pub fn change(&mut self, at: Moment, levels: Levels) {
        if self.0.last().is_some_and(|(_, last)| *last == levels) {
            return;
        }
        if self.0.len() == MOST_CHANGES {
            self.0.remove(0);
        }
        self.0.push((at, levels));
    }

    /// С какого момента уровни известны. Раньше него рекордер ещё не работал.
    pub fn begins(&self) -> Option<Moment> {
        self.0.first().map(|(at, _)| *at)
    }

    /// Уровни за это время, но не подробнее `wanted`: остальное приёмнику не показывают.
    pub fn during(&self, period: Period, wanted: &Levels) -> Vec<Stretch> {
        let next = self.0.iter().skip(1).map(|(at, _)| just_before(*at));
        let ends = next.chain([Period::ALWAYS.to]);
        let stretches = self.0.iter().zip(ends).filter_map(|((from, levels), to)| {
            let common = Period { from: *from, to }.common(period)?;
            Some((common, least(levels, wanted)))
        });
        stretches.collect()
    }
}

/// Края времени включены, поэтому прошлое кончается за миг до смены.
pub(crate) fn just_before(change: Moment) -> Moment {
    Moment::from_nanoseconds(change.nanoseconds().saturating_sub(1))
}

pub(crate) fn just_after(moment: Moment) -> Moment {
    Moment::from_nanoseconds(moment.nanoseconds().saturating_add(1))
}

/// Прибавляет время с такими уровнями; продолжение прошлого сливается с ним.
pub(crate) fn add(stretches: &mut Vec<Stretch>, period: Period, levels: Levels) {
    match stretches.last_mut() {
        Some((known, last)) if *last == levels && known.overlaps(period) => {
            *known = known.joined(period);
        }
        _ => stretches.push((period, levels)),
    }
}

/// Уровни, которые действовали всё это время. О неизвестном времени — «ничего не писали».
pub(crate) fn throughout(stretches: &[Stretch], during: Period) -> Levels {
    let known = stretches
        .iter()
        .filter(|(period, _)| period.overlaps(during));
    let levels = known.map(|(_, levels)| levels.clone());
    levels
        .reduce(|one, other| least(&one, &other))
        .unwrap_or_else(|| Levels::everywhere(Level::Off))
}

fn least(one: &Levels, other: &Levels) -> Levels {
    let mut least = one.clone();
    for subsystem in Subsystem::ALL {
        least.set(*subsystem, one.of(*subsystem).min(other.of(*subsystem)));
    }
    least
}
