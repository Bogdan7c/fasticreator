//! Какие тела рядом с каждым квадратом сетки: список, по которому вещество и газ находят свои препятствия. Читает его
//! `near.wgsl`.

use gpu::Buffer;

/// Тела глазами воды и газа: буферы их расчёта, которые те читают.
pub(crate) struct Around<'a> {
    pub(crate) forms: &'a Buffer,
    pub(crate) fields: &'a Buffer,
    pub(crate) cells: &'a Buffer,
    pub(crate) bodies: &'a Buffer,
    pub(crate) steps: &'a Buffer,
    pub(crate) moments: &'a Buffer,
    pub(crate) strangers: &'a Buffer,
    pub(crate) fates: &'a Buffer,
    pub(crate) states: &'a Buffer,
}

/// Сторона квадрата, у которого свой список тел, и слов в списке: `TILE` и `RECORD`.
const TILE: u32 = 4;
const WORDS: u64 = 16;

/// Сколько квадратов в сетке такого размера.
pub(crate) const fn tiles(size: [u32; 2]) -> u32 {
    size[0].div_ceil(TILE) * size[1].div_ceil(TILE)
}

/// Сколько байтов занимают их списки.
pub(crate) const fn bytes(size: [u32; 2]) -> u64 {
    tiles(size) as u64 * WORDS * 4
}
