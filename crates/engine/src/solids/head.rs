//! Описание файла с физикой: чья она, из чего посчитана и где в нём лежит каждый кусок ленты.
use super::{
    likeness::{Face, Shapes, Stand},
    track::{Counted, REEL_STEPS},
};
use physics::{Contour, Knock, News, Profile, ReelShape};

pub(super) type Key = [u8; 32];

/// Начало каждого такого файла. Прежнее имя программы в нём поэтому не меняется, а цифра в конце растёт, когда меняется сам файл, а не расчёт.
///
/// Файлов прежних видов не читают: в первом нет ни сумм, ни облика предметов, во втором — краёв, и проверить, то ли это падение, по ним нельзя. Посчитать заново можно всегда.
pub(super) const MARK: &[u8; 12] = b"FASTICUT-FL3";

/// Где в файле лежит кусок ленты.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) start: u64,
    pub(super) bytes: u64,
    /// Сумма этих байтов.
    pub(super) sum: u32,
}

/// Чем и из чего посчитали.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Origin {
    /// Отпечаток падения по одному документу, без ответов служб: по нему решают, нужен ли файл проекту.
    pub(super) document: Key,
    /// Каким решателем.
    pub(super) solver: u64,
    /// Как выглядели предметы.
    pub(super) shapes: Shapes,
}

/// Какой записью начинается край.
mod edge {
    pub(super) const UNKNOWN: u64 = 0;
    pub(super) const RINGS: u64 = 1;
    pub(super) const KNOTS: u64 = 2;
}

fn real(number: u64) -> Option<f32> {
    Some(f32::from_bits(u32::try_from(number).ok()?))
}

pub(super) fn write_shapes(shapes: &Shapes, long: &mut dyn FnMut(u64)) {
    let Shapes {
        card,
        faces,
        stands,
    } = shapes;
    let point = |own: &[f32; 2], long: &mut dyn FnMut(u64)| {
        own.iter().for_each(|side| long(u64::from(side.to_bits())));
    };
    long(*card);
    long(faces.len() as u64);
    for face in faces {
        let Face {
            profile,
            contour,
            dot,
        } = face;
        let numbers = profile.numbers().into_iter().chain([*dot]);
        numbers.for_each(|number| long(u64::from(number.to_bits())));
        match contour {
            None => long(edge::UNKNOWN),
            Some(Contour::Rings(rings)) => {
                long(edge::RINGS);
                long(rings.len() as u64);
                for ring in rings {
                    long(ring.len() as u64);
                    ring.iter().for_each(|own| point(own, long));
                }
            }
            Some(Contour::Knots(knots)) => {
                long(edge::KNOTS);
                long(knots.len() as u64);
                knots.iter().for_each(|own| point(own, long));
            }
        }
    }
    long(stands.len() as u64);
    for Stand { face, middle } in stands {
        // Ноль — формы нет.
        long(face.map_or(0, |face| face as u64 + 1));
        point(middle, long);
    }
}

/// `count` не верит длине, которой в файле взяться неоткуда.
pub(super) fn read_shapes(
    numbers: &mut impl Iterator<Item = u64>,
    count: &impl Fn(u64) -> Option<usize>,
) -> Option<Shapes> {
    let card = numbers.next()?;
    let mut faces = Vec::new();
    for _ in 0..count(numbers.next()?)? {
        let mut profile = [0.0; Profile::LENGTH];
        for number in &mut profile {
            *number = real(numbers.next()?)?;
        }
        let dot = real(numbers.next()?)?;
        let contour = match numbers.next()? {
            edge::UNKNOWN => None,
            edge::RINGS => {
                let mut rings = Vec::new();
                for _ in 0..count(numbers.next()?)? {
                    rings.push(read_points(numbers, count)?);
                }
                Some(Contour::Rings(rings))
            }
            edge::KNOTS => Some(Contour::Knots(read_points(numbers, count)?)),
            _ => return None,
        };
        faces.push(Face {
            profile: Profile::from_numbers(profile),
            contour,
            dot,
        });
    }
    let mut stands = Vec::new();
    for _ in 0..count(numbers.next()?)? {
        let face = usize::try_from(numbers.next()?).ok()?;
        if face > faces.len() {
            return None;
        }
        stands.push(Stand {
            face: face.checked_sub(1),
            middle: [real(numbers.next()?)?, real(numbers.next()?)?],
        });
    }
    Some(Shapes {
        card,
        faces,
        stands,
    })
}

fn read_points(
    numbers: &mut impl Iterator<Item = u64>,
    count: &impl Fn(u64) -> Option<usize>,
) -> Option<Vec<[f32; 2]>> {
    let mut points = Vec::new();
    for _ in 0..count(numbers.next()?)? {
        points.push([real(numbers.next()?)?, real(numbers.next()?)?]);
    }
    Some(points)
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
    pub(super) origin: Origin,
}

impl Head {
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
            long(u64::from(place.sum));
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
        let Origin {
            document,
            solver,
            shapes,
        } = &self.origin;
        for word in document.as_chunks().0 {
            long(u64::from_le_bytes(*word));
        }
        long(*solver);
        write_shapes(shapes, &mut long);
        bytes
    }

    /// `None` — чисел не хватило или они нелепы.
    pub(super) fn parse(bytes: &[u8]) -> Option<Self> {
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
                sum: u32::try_from(numbers.next()?).ok()?,
            })
        });
        let reels = reels.collect::<Option<Vec<_>>>()?;
        let steps = count(numbers.next()?)?;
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
        let mut document = Key::default();
        for word in document.as_chunks_mut().0 {
            *word = numbers.next()?.to_le_bytes();
        }
        let origin = Origin {
            document,
            solver: numbers.next()?,
            shapes: read_shapes(&mut numbers, &count)?,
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
