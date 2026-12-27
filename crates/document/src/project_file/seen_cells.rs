//! Форма предмета в файле проекта: доли клеток, сжатые так, что пустые и сплошные места почти ничего не
//! занимают.
//!
//! Поле поделено на плитки 8 × 8. Сначала идут их виды, по два бита, потом — точки тех плиток, что не
//! пусты и не сплошны. Это формат файла проекта: старые проекты записаны именно так, поэтому он не
//! зависит от того, как движок хранит маски в своём кеше.
use crate::model::mask::SeenCells;

const TILE: usize = 8;
const TILE_CELLS: usize = TILE * TILE;
/// В байте помещается столько видов плиток.
const KINDS_IN_BYTE: usize = 4;
const EMPTY: u8 = 0;
const FULL: u8 = 1;
const SOFT: u8 = 2;
/// Больше не бывает ни у одной сети; число из испорченного файла не должно занять всю память.
const LARGEST_SIDE: u32 = 4096;

pub(super) fn pack(shape: &SeenCells) -> Vec<u8> {
    let side = shape.side() as usize;
    let across = side.div_ceil(TILE);
    let mut packed = vec![0_u8; (across * across).div_ceil(KINDS_IN_BYTE)];
    let mut soft = Vec::new();
    for number in 0..across * across {
        let tile = tile_of(shape.shares(), side, (number % across, number / across));
        let kind = if tile == [0; TILE_CELLS] {
            EMPTY
        } else if tile == [255; TILE_CELLS] {
            FULL
        } else {
            soft.extend(tile);
            SOFT
        };
        packed[number / KINDS_IN_BYTE] |= kind << shift_of(number);
    }
    packed.extend(soft);
    packed
}

/// `None` — запись испорчена.
pub(super) fn unpack(side: u32, packed: &[u8]) -> Option<SeenCells> {
    if !(1..=LARGEST_SIDE).contains(&side) {
        return None;
    }
    let cells = side as usize;
    let across = cells.div_ceil(TILE);
    let kinds_length = (across * across).div_ceil(KINDS_IN_BYTE);
    let (kinds, soft) = packed.split_at_checked(kinds_length)?;
    let mut soft = soft.as_chunks::<TILE_CELLS>().0.iter();
    let mut shares = vec![0; cells * cells];
    for number in 0..across * across {
        let tile = match kinds[number / KINDS_IN_BYTE] >> shift_of(number) & 3 {
            EMPTY => continue,
            FULL => &[255; TILE_CELLS],
            _ => soft.next()?,
        };
        let (left, top) = (number % across * TILE, number / across * TILE);
        // Крайние плитки шире поля: лишнее в них — повтор крайней клетки.
        let (width, height) = (TILE.min(cells - left), TILE.min(cells - top));
        for row in 0..height {
            let start = (top + row) * cells + left;
            shares[start..start + width].copy_from_slice(&tile[row * TILE..][..width]);
        }
    }
    SeenCells::new(side, shares)
}

const fn shift_of(tile: usize) -> usize {
    tile % KINDS_IN_BYTE * 2
}

/// За краем поля повторяется крайняя клетка, чтобы сплошная плитка осталась сплошной.
fn tile_of(shares: &[u8], side: usize, (column, row): (usize, usize)) -> [u8; TILE_CELLS] {
    std::array::from_fn(|place| {
        let x = (column * TILE + place % TILE).min(side - 1);
        let y = (row * TILE + place / TILE).min(side - 1);
        shares[y * side + x]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Пятна трёх видов: пустые, сплошные и с мягким краем.
    fn spotted(side: u32) -> SeenCells {
        let shares = (0..side * side).map(|cell| {
            let (column, row) = (cell % side, cell / side);
            match (column / 9 + row / 9) % 3 {
                0 => 0,
                1 => 255,
                _ => (cell * 31 % 256) as u8,
            }
        });
        SeenCells::new(side, shares.collect()).unwrap()
    }

    /// FNV-1a.
    fn print_of(bytes: &[u8]) -> u64 {
        bytes.iter().fold(0xcbf2_9ce4_8422_2325, |print, byte| {
            (print ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        })
    }

    /// Длины и отпечатки сняты с прежнего кода из медиадвижка: им записаны уже сохранённые проекты.
    #[test]
    fn a_shape_is_written_byte_for_byte_as_before() {
        let before = [
            (1, 1, 0xaf63_bd4c_8601_b7df),
            (8, 1, 0xaf63_bd4c_8601_b7df),
            (64, 4048, 0xfa72_6a81_40da_20fc),
            (100, 10_475, 0x9a8f_0077_cd73_1b0f),
            (256, 63_680, 0x6b29_0453_fa91_568b),
        ];
        for (side, length, print) in before {
            let shape = spotted(side);
            let packed = pack(&shape);
            assert_eq!((packed.len(), print_of(&packed)), (length, print), "{side}");
            assert_eq!(unpack(side, &packed), Some(shape), "{side}");
        }
    }

    #[test]
    fn a_broken_record_is_refused() {
        let packed = pack(&spotted(64));
        assert_eq!(unpack(64, &packed[..packed.len() - 1]), None);
        assert_eq!(unpack(64, &[]), None);
        assert_eq!(unpack(0, &packed), None);
        assert_eq!(unpack(u32::MAX, &packed), None);
    }
}
