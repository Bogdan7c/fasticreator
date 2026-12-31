//! Что маска показывает на одном кадре: отсюда человек начинает правку руками.
use super::{Films, OpenFilm, film::Cover};
use crate::{
    time::{MediaRange, MediaTime},
    timeline::{Cutout, Takes},
};
use neural::follow::Silhouette;

/// Клеток в стороне формы. Столько же у трекера; у другой сети форма при показе пересчитается.
const SIDE: u32 = 256;

/// Форма предмета на кадре: доли клеток квадрата, который накрывает весь кадр.
#[derive(Clone, Debug, PartialEq)]
pub struct SeenShape {
    /// Когда этот кадр файла виден.
    pub seen: MediaRange,
    pub side: u32,
    /// Строка за строкой: 128 и больше — предмет.
    pub shares: Vec<u8>,
}

impl SeenShape {
    pub fn silhouette(&self) -> Silhouette {
        Silhouette::from_cells(self.side, |column, row| {
            self.shares[(row * self.side + column) as usize] >= 128
        })
    }
}

/// Форма, которую ведёт трекер: с неё начинается правка. Край сеть потом разберёт сама, поэтому там, где человек
/// ничего не тронул, маска не изменится. `None` — этот кадр ещё не посчитан.
pub fn shape_at(takes: &Takes, moment: MediaTime) -> Option<SeenShape> {
    seen(takes, moment, |films| Some(films.rough))
}

/// То, что видно на экране, вместе с работой сети края. Пока её нет — форма трекера.
pub fn edge_at(takes: &Takes, moment: MediaTime) -> Option<SeenShape> {
    seen(takes, moment, |films| films.fine).or_else(|| shape_at(takes, moment))
}

/// Готов ли этот кадр у одного показа до конца, вместе с краем.
pub fn is_cut_out(take: &Cutout, moment: MediaTime) -> bool {
    let film = Films::of(take).ok();
    let film = film.and_then(|films| OpenFilm::open(&films.fine.unwrap_or(films.rough)));
    film.is_some_and(|film| film.seen_at(moment).is_some())
}

fn seen(
    takes: &Takes,
    moment: MediaTime,
    choose: impl Fn(Films) -> Option<std::path::PathBuf>,
) -> Option<SeenShape> {
    let frame = |cutout: &Cutout| {
        let path = Films::of(cutout).ok().and_then(&choose)?;
        let film = OpenFilm::open(&path)?;
        // Испорченного кадра здесь всё равно что нет, а чинят его, когда он понадобится показу.
        film.seen_at(moment).zip(film.cover_at(moment).ok()?)
    };
    let mut shown = None;
    let mut sum = vec![0.0_f32; (SIDE * SIDE) as usize];
    let mut whole = 0.0;
    let mut add = |(seen, cover): (MediaRange, Cover), share: f32| {
        shown = Some(seen);
        whole += share;
        for (sum, own) in sum.iter_mut().zip(shrunk(&cover)) {
            *sum += share * own;
        }
    };
    // Пока один из двух показов считается, виден другой: так же поступает и рендер.
    for (cutout, share) in takes.at(moment) {
        if let Some(found) = frame(cutout) {
            add(found, share);
        }
    }
    if whole <= 0.0 {
        // Не готов ни один: на экране стоит то, что было до правки.
        let stand_ins = takes.stand_ins(moment);
        let found = stand_ins.iter().find_map(|cutout| frame(cutout))?;
        (shown, whole) = (Some(found.0), 1.0);
        sum = shrunk(&found.1);
    }
    Some(SeenShape {
        seen: shown?,
        side: SIDE,
        shares: sum.iter().map(|sum| (sum / whole).round() as u8).collect(),
    })
}

/// Средняя доля в каждой клетке.
fn shrunk(cover: &Cover) -> Vec<f32> {
    let range = |cell: u32, points: u32| {
        let start = cell * points / SIDE;
        start
            ..((cell + 1) * points)
                .div_ceil(SIDE)
                .max(start + 1)
                .min(points)
    };
    let mut shares = Vec::with_capacity((SIDE * SIDE) as usize);
    for row in 0..SIDE {
        for column in 0..SIDE {
            let (mut sum, mut count) = (0_u32, 0_u32);
            for y in range(row, cover.height) {
                for x in range(column, cover.width) {
                    sum += u32::from(cover.points[(y * cover.width + x) as usize]);
                    count += 1;
                }
            }
            shares.push(sum as f32 / count.max(1) as f32);
        }
    }
    shares
}

/// Форма для файла проекта: пустые и сплошные места почти ничего не занимают.
pub fn pack_shape(side: u32, shares: &[u8]) -> Vec<u8> {
    Cover {
        width: side,
        height: side,
        points: shares.to_vec(),
    }
    .pack()
}

/// `None` — запись испорчена.
pub fn unpack_shape(side: u32, packed: &[u8]) -> Option<Vec<u8>> {
    // Больше не бывает ни у одной сети; число из испорченного файла не должно занять всю память.
    const LARGEST: u32 = 4096;
    let is_sound = (1..=LARGEST).contains(&side);
    let cover = is_sound.then(|| Cover::unpack(side, side, packed))??;
    Some(cover.points)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_shape_survives_the_project_file() {
        let shares: Vec<u8> = (0..64 * 64_u32)
            .map(|cell| {
                if cell % 64 < 20 {
                    255
                } else {
                    (cell % 7) as u8
                }
            })
            .collect();
        let packed = pack_shape(64, &shares);
        assert_eq!(unpack_shape(64, &packed), Some(shares));
        assert_eq!(unpack_shape(64, &packed[1..]), None);
        assert_eq!(unpack_shape(0, &packed), None);
        assert_eq!(unpack_shape(u32::MAX, &packed), None);
    }

    #[test]
    fn a_cell_is_the_mean_of_its_points() {
        let cover = Cover {
            width: SIDE * 2,
            height: SIDE * 2,
            points: (0..SIDE * SIDE * 4)
                .map(|point| if point % 2 == 0 { 255 } else { 0 })
                .collect(),
        };
        assert!(shrunk(&cover).iter().all(|share| *share == 127.5));
    }
}
