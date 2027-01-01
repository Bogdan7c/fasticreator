//! Плёнка с маской, сделанная без нейросети: проверкам важно, докуда она дошла и какой формы предмет, а не чем его вырезали.
use super::{
    Films,
    film::{Cover, FilmWriter},
};
use crate::{error::Result, time::MediaRange, timeline::Takes};

/// Сторона маски в точках.
const SIDE: u32 = 64;

/// Кладёт на полку маски всех показов предмета. На отрезке `within` файла предмет занимает ту часть кадра, о которой `is_object` отвечает «да»: ему называют доли сторон. Остальное время на плёнке
/// остаётся пустым — так выглядит вырезание, которое ещё идёт.
pub fn put_film(
    takes: &Takes,
    within: MediaRange,
    is_object: impl Fn(f64, f64) -> bool,
) -> Result<()> {
    let share = |place: u32| (f64::from(place) + 0.5) / f64::from(SIDE);
    let points = (0..SIDE * SIDE).map(|place| {
        let (x, y) = (share(place % SIDE), share(place / SIDE));
        if is_object(x, y) { u8::MAX } else { 0 }
    });
    let cover = Cover {
        width: SIDE,
        height: SIDE,
        points: points.collect(),
    };
    for cutout in takes.all() {
        let films = Films::of(cutout)?;
        let place = films.fine.unwrap_or(films.rough);
        FilmWriter::open(&place, &|| true)?.add(within, &cover)?;
    }
    Ok(())
}
