//! Описание файла с физикой: чья она, из чего посчитана и где в нём лежит каждый кусок ленты.
use super::{
    likeness::Shapes,
    track::{Counted, REEL_STEPS},
};
use physics::{Knock, News, Profile, ReelShape};

pub(super) type Key = [u8; 32];

/// Каким файл написан. Номер растёт, когда меняется сам файл, а не расчёт: старое падение обязано играть и в новой программе.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edition {
    /// Ни сумм, ни облика предметов: целость такого файла видна только по длине кусков.
    First,
    Second,
}

impl Edition {
    /// Начало каждого такого файла. Прежнее имя программы в нём поэтому не меняется.
    pub(super) const fn mark(self) -> &'static [u8; 12] {
        match self {
            Self::First => b"FASTICUT-FL1",
            Self::Second => b"FASTICUT-FL2",
        }
    }

    pub(super) fn of(mark: &[u8; 12]) -> Option<Self> {
        [Self::First, Self::Second]
            .into_iter()
            .find(|own| own.mark() == mark)
    }
}

/// Где в файле лежит кусок ленты.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) start: u64,
    pub(super) bytes: u64,
    /// Сумма этих байтов. `None` — файл первого издания, и проверить их нечем.
    pub(super) sum: Option<u32>,
}

/// Чем и из чего посчитали. В файлах первого издания этого нет.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Origin {
    /// Отпечаток падения по одному документу, без ответов служб: по нему решают, нужен ли файл проекту.
    pub(super) document: Key,
    /// Каким решателем.
    pub(super) solver: u64,
    /// Как выглядели предметы.
    pub(super) shapes: Shapes,
}

/// Описание файла: всё, кроме самих мест.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Head {
    pub(super) key: Key,
    /// Чья это физика: по этим клипам узнают файл, который устарел.
    pub(super) clips: Vec<u64>,
    /// Отпечаток собранных тел. Верен только на той же машине, зато не замечает правок, которые на расчёт не влияют.
    pub(super) layout: u64,
    pub(super) first: i64,
    /// Вид полного куска.
    pub(super) shape: ReelShape,
    pub(super) steps: Vec<Counted>,
    pub(super) reels: Vec<Place>,
    /// `None` — первое издание.
    pub(super) origin: Option<Origin>,
}

/// Решатель, которым считали файлы первого издания: своего номера у них нет, а другого тогда и не было.
const FIRST_SOLVER: u64 = 1;

impl Head {
    /// Каким решателем это посчитано.
    pub(super) fn solver(&self) -> u64 {
        let origin = self.origin.as_ref();
        origin.map_or(FIRST_SOLVER, |own| own.solver)
    }

    pub(super) fn written(&self) -> Vec<u8> {
        let mut bytes = self.key.to_vec();
        let mut long = |number: u64| bytes.extend(number.to_le_bytes());
        long(self.clips.len() as u64);
        self.clips.iter().for_each(|clip| long(*clip));
        long(self.layout);
        long(self.first as u64);
        let shape = self.shape;
        for side in [
            shape.bodies,
            shape.steps,
            shape.shards,
            shape.grains,
            shape.gas,
            shape.waves,
        ] {
            long(side as u64);
        }
        long(self.reels.len() as u64);
        for place in &self.reels {
            long(place.start);
            long(place.bytes);
            if let Some(sum) = place.sum {
                long(u64::from(sum));
            }
        }
        long(self.steps.len() as u64);
        for step in &self.steps {
            long(step.print);
            long(step.chain);
            long(step.shown);
            let news = &step.news;
            for number in [news.fastest, news.spin, news.swiftest, news.flowing] {
                long(u64::from(number.to_bits()));
            }
            long(u64::from(news.overflows));
            long(news.hits.len() as u64);
            for hit in &news.hits {
                long(hit.body as u64);
                for number in [hit.speed, hit.place[0], hit.place[1]] {
                    long(u64::from(number.to_bits()));
                }
            }
        }
        if let Some(origin) = &self.origin {
            for word in origin.document.as_chunks().0 {
                long(u64::from_le_bytes(*word));
            }
            long(origin.solver);
            long(origin.shapes.card);
            long(origin.shapes.profiles.len() as u64);
            let numbers = origin.shapes.profiles.iter().flat_map(Profile::numbers);
            numbers.for_each(|number| long(u64::from(number.to_bits())));
        }
        bytes
    }

    /// `None` — чисел не хватило или они нелепы.
    pub(super) fn parse(bytes: &[u8], edition: Edition) -> Option<Self> {
        let (key, rest) = bytes.split_first_chunk::<32>()?;
        let mut numbers = rest
            .as_chunks::<8>()
            .0
            .iter()
            .map(|word| u64::from_le_bytes(*word));
        // Длина списка не больше самого файла: заводить память под обещанное нельзя.
        let most = rest.len() / 8;
        let count = |number: u64| usize::try_from(number).ok().filter(|count| *count <= most);
        let clips = count(numbers.next()?)?;
        let clips = numbers.by_ref().take(clips).collect::<Vec<_>>();
        let layout = numbers.next()?;
        let first = numbers.next()? as i64;
        let mut side = || {
            /// Больше ни тел, ни крупинок, ни клеток не бывает, а произведение таких чисел ещё не переполняется.
            const MOST_SIDE: u64 = 1 << 26;
            usize::try_from(numbers.next().filter(|side| *side <= MOST_SIDE)?).ok()
        };
        let shape = ReelShape {
            bodies: side()?,
            steps: side().filter(|steps| *steps == REEL_STEPS)?,
            shards: side()?,
            grains: side()?,
            gas: side()?,
            waves: side()?,
        };
        let reels = count(numbers.next()?)?;
        let reels = (0..reels).map(|_| {
            Some(Place {
                start: numbers.next()?,
                bytes: numbers.next()?,
                sum: match edition {
                    Edition::First => None,
                    Edition::Second => Some(u32::try_from(numbers.next()?).ok()?),
                },
            })
        });
        let reels = reels.collect::<Option<Vec<_>>>()?;
        let steps = count(numbers.next()?)?;
        let real = |number: u64| Some(f32::from_bits(u32::try_from(number).ok()?));
        let steps = (0..steps).map(|_| {
            let [print, chain, shown] = [numbers.next()?, numbers.next()?, numbers.next()?];
            let mut next = || real(numbers.next()?);
            let (fastest, spin, swiftest, flowing) = (next()?, next()?, next()?, next()?);
            let overflows = u32::try_from(numbers.next()?).ok()?;
            let hits = count(numbers.next()?)?;
            let hits = (0..hits).map(|_| {
                Some(Knock {
                    body: usize::try_from(numbers.next()?)
                        .ok()
                        .filter(|body| *body < shape.bodies)?,
                    speed: real(numbers.next()?)?,
                    place: [real(numbers.next()?)?, real(numbers.next()?)?],
                })
            });
            Some(Counted {
                print,
                chain,
                shown,
                news: News {
                    fastest,
                    spin,
                    swiftest,
                    flowing,
                    overflows,
                    hits: hits.collect::<Option<_>>()?,
                },
            })
        });
        let steps = steps.collect::<Option<_>>()?;
        let origin = match edition {
            Edition::First => None,
            Edition::Second => {
                let mut document = Key::default();
                for word in document.as_chunks_mut().0 {
                    *word = numbers.next()?.to_le_bytes();
                }
                let (solver, card) = (numbers.next()?, numbers.next()?);
                let count = count(numbers.next()?)?;
                let mut profile = || {
                    let mut own = [0.0; Profile::LENGTH];
                    for number in &mut own {
                        *number = real(numbers.next()?)?;
                    }
                    Some(Profile::from_numbers(own))
                };
                let profiles = (0..count).map(|_| profile()).collect::<Option<_>>()?;
                Some(Origin {
                    document,
                    solver,
                    shapes: Shapes { card, profiles },
                })
            }
        };
        Some(Self {
            key: *key,
            layout,
            first,
            shape,
            steps,
            clips,
            reels,
            origin,
        })
    }
}
