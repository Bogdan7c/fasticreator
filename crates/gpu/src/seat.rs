//! Какое место в видеокарте досталось каждой полосе: очередь, старшинство и причина, если оно не лучшее.
use crate::{
    lane::{Lane, QueuePlaces},
    queue::Gpu,
};
use ash::vk;

/// Старшинство очереди среди всех программ компьютера.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum QueueRank {
    Low,
    /// Обычное: такое же, как у других программ.
    Usual,
    High,
}

impl QueueRank {
    /// `None`: просить нечего, такое старшинство дают и так.
    pub(crate) const fn vulkan(self) -> Option<vk::QueueGlobalPriorityKHR> {
        match self {
            Self::Low => Some(vk::QueueGlobalPriorityKHR::LOW),
            Self::Usual => None,
            Self::High => Some(vk::QueueGlobalPriorityKHR::HIGH),
        }
    }
}

/// С кем полоса делит очередь.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueShare {
    Own,
    SharedWith(Lane),
}

/// Почему место полосы хуже, чем ей хотелось бы.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SeatShortfall {
    #[error("у видеокарты нет свободной очереди")]
    NoSpareQueue,
    /// Старшинство у семейства очередей одно на всех.
    #[error("старшинство очереди общее с полосой {0:?}")]
    RankTiedTo(Lane),
    #[error("драйвер не умеет менять старшинство очередей")]
    RankUnsupported,
    #[error("система не разрешила менять старшинство очереди")]
    RankRefused,
}

/// Место полосы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaneSeat {
    pub queue: QueueShare,
    pub rank: QueueRank,
    /// `None`: полоса получила всё, что просила.
    pub shortfall: Option<SeatShortfall>,
}

/// Старшинство семейств, в которых нет очереди кадра: у него оно всегда обычное.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ranks {
    pub(crate) background: QueueRank,
    pub(crate) sound: QueueRank,
}

impl Ranks {
    /// Просить нечего: такое открытие удаётся всегда.
    const USUAL: Self = Self {
        background: QueueRank::Usual,
        sound: QueueRank::Usual,
    };

    /// Что просить у системы, от лучшего к тому, что дают всегда. Отказ в высоком старшинстве звука не должен
    /// отнимать низкое у фоновой полосы, поэтому между ними есть середина.
    pub(crate) fn wanted(places: &QueuePlaces) -> Vec<Self> {
        let low = Self {
            background: QueueRank::Low,
            ..Self::USUAL
        };
        let best = Self {
            sound: QueueRank::High,
            ..low
        };
        let is_apart = places.sound.family != places.picture.family
            && places.sound.family != places.background.family;
        let mut wanted = Vec::new();
        wanted.extend(is_apart.then_some(best));
        wanted.extend([low, Self::USUAL]);
        wanted
    }

    /// Старшинство всех очередей семейства.
    pub(crate) fn of_family(self, places: &QueuePlaces, family: u32) -> QueueRank {
        if family == places.picture.family {
            QueueRank::Usual
        } else if family == places.background.family {
            self.background
        } else {
            self.sound
        }
    }
}

/// Чем кончилась просьба о старшинстве.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ranking {
    /// Драйвер о старшинстве ничего не знает.
    Unsupported,
    Granted(Ranks),
}

impl Ranking {
    pub(crate) fn seat(self, places: &QueuePlaces, lane: Lane) -> LaneSeat {
        let place = places.of(lane);
        let ranks = match self {
            Self::Unsupported => Ranks::USUAL,
            Self::Granted(ranks) => ranks,
        };
        let rank = ranks.of_family(places, place.family);
        let owner = Lane::ALL
            .into_iter()
            .take_while(|earlier| *earlier != lane)
            .find(|earlier| places.of(*earlier) == place);
        let wanted = match lane {
            Lane::Picture => QueueRank::Usual,
            Lane::Background => QueueRank::Low,
            Lane::Sound => QueueRank::High,
        };
        let tied = Lane::ALL
            .into_iter()
            .take_while(|earlier| *earlier != lane)
            .find(|earlier| places.of(*earlier).family == place.family);
        let shortfall = match (owner, tied, self) {
            (Some(_), ..) => Some(SeatShortfall::NoSpareQueue),
            _ if rank == wanted => None,
            (None, Some(neighbour), _) => Some(SeatShortfall::RankTiedTo(neighbour)),
            (None, None, Self::Unsupported) => Some(SeatShortfall::RankUnsupported),
            (None, None, Self::Granted(_)) => Some(SeatShortfall::RankRefused),
        };
        LaneSeat {
            queue: owner.map_or(QueueShare::Own, QueueShare::SharedWith),
            rank,
            shortfall,
        }
    }
}

impl Gpu {
    /// Какое место видеокарта дала этой полосе и почему не лучше.
    pub fn lane_seat(&self, lane: Lane) -> LaneSeat {
        let device = self.device();
        device.ranking.seat(&device.queues, lane)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lane::QueuePlace;

    fn places(background: (u32, u32), sound: (u32, u32)) -> QueuePlaces {
        let at = |(family, index)| QueuePlace { family, index };
        QueuePlaces {
            picture: at((0, 0)),
            background: at(background),
            sound: at(sound),
        }
    }

    #[test]
    fn a_worse_seat_says_why() {
        // Radeon: очередь своя, а старшинство общее с фоновой.
        let radeon = places((1, 0), (1, 1));
        let wanted = Ranks::wanted(&radeon);
        assert_eq!(wanted.len(), 2, "высокое старшинство просить не для кого");
        let granted = Ranking::Granted(wanted[0]);
        let own = |rank, shortfall| LaneSeat {
            queue: QueueShare::Own,
            rank,
            shortfall,
        };
        assert_eq!(
            granted.seat(&radeon, Lane::Picture),
            own(QueueRank::Usual, None)
        );
        assert_eq!(
            granted.seat(&radeon, Lane::Background),
            own(QueueRank::Low, None)
        );
        let tied = Some(SeatShortfall::RankTiedTo(Lane::Background));
        assert_eq!(
            granted.seat(&radeon, Lane::Sound),
            own(QueueRank::Low, tied)
        );
        // Одна очередь на всех.
        let single = places((0, 0), (0, 0));
        assert_eq!(
            Ranking::Unsupported.seat(&single, Lane::Sound),
            LaneSeat {
                queue: QueueShare::SharedWith(Lane::Picture),
                rank: QueueRank::Usual,
                shortfall: Some(SeatShortfall::NoSpareQueue),
            }
        );
    }

    #[test]
    fn a_refused_rank_of_sound_leaves_the_background_low() {
        let apart = places((1, 0), (2, 0));
        let wanted = Ranks::wanted(&apart);
        let seats = wanted
            .iter()
            .map(|ranks| {
                [Lane::Background, Lane::Sound]
                    .map(|lane| Ranking::Granted(*ranks).seat(&apart, lane))
            })
            .map(|seats| seats.map(|seat| (seat.rank, seat.shortfall)))
            .collect::<Vec<_>>();
        let refused = Some(SeatShortfall::RankRefused);
        assert_eq!(
            seats,
            [
                [(QueueRank::Low, None), (QueueRank::High, None)],
                [(QueueRank::Low, None), (QueueRank::Usual, refused)],
                [(QueueRank::Usual, refused), (QueueRank::Usual, refused)],
            ]
        );
    }
}
