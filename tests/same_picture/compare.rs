//! Сравнение готового файла с кадрами и звуком превью. Что именно не сошлось, называется словами.
//!
//! Картинку сравнивают по средним цветам плиток 8×8 точек. Точка в точку сравнивать нечего: файл хранит цвет по одному на
//! четыре точки (4:2:0) и с потерями кодека, поэтому на резком краю отдельная точка расходится на десятки уровней и при
//! верном выводе. Среднее по плитке это гасит, а сдвиг, пропавший слой или другой цвет остаются видны.

use crate::montage::{FRAMES, HEIGHT, RATE, WIDTH};
use std::collections::BTreeMap;

/// Сторона плитки в точках.
const TILE: usize = 8;
/// Доля самых несхожих плиток, по которой судят о местной разнице: один шумный блок кодека её не решает.
const WORST_SHARE: f64 = 0.01;
/// Больше этого верный вывод с превью не расходится, в уровнях из 255: средняя по кадру разница плиток и средняя по худшему
/// проценту. Кодек без потерь вывод не предлагает, поэтому запас — на его квантование и на перевод цвета. Замерено на файле
/// `libx264` тем же потоком: верный вывод даёт до 1,1 и 5,7; другой цвет — около 8 и 25; без маски — 65 и 154; сдвиг на
/// кадр — худшие 90–104. Кодер видеоблока жмёт слабее `libx264`, отсюда запас втрое; его числа прогон печатает.
const SAME_MEAN: f64 = 4.0;
const SAME_WORST: f64 = 18.0;
/// Насколько соседний кадр превью обязан отличаться от своего в худших плитках: меньше — монтаж слишком спокойный, и
/// сравнение не отличило бы кадр N от N+1.
const NEIGHBOR_APART: f64 = 2.0 * SAME_WORST;
/// Звук: наибольший сдвиг, который ищут, и наибольший допустимый — 1 мс.
const LAG_SEARCH: isize = 2_000;
const LAG_ALLOWED: isize = (RATE / 1000) as isize;
/// Насколько разность звука файла и превью тише самого превью, в децибелах: AAC 256 кбит/с на таком тоне даёт больше.
const LEAST_SNR: f64 = 20.0;
/// Окно громкости и наибольшее расхождение уровня в нём.
const WINDOW: usize = RATE as usize / 10;
const LEVEL_ALLOWED: f64 = 1.0;

/// Кадры, о которых судят: первый, середина, конец и несколько между ними. Превью снимают и соседние к ним.
pub const MOMENTS: [u32; 6] = [1, 14, 29, 30, 45, FRAMES - 2];

/// Что сняли в превью: кадры по номерам, по три байта на точку, и весь звук — отсчёты двух каналов по очереди.
pub struct Preview {
    pub frames: BTreeMap<u32, Vec<u8>>,
    pub sound: Vec<f32>,
}

/// То же, прочитанное из файла: все кадры по порядку и весь звук.
pub struct Film {
    pub frames: Vec<Vec<u8>>,
    pub sound: Vec<f32>,
}

/// Разница двух кадров по плиткам.
#[derive(Clone, Copy, Debug)]
pub struct Difference {
    pub mean: f64,
    pub worst: f64,
}

/// Средние цвета плиток кадра.
fn tiles(frame: &[u8]) -> Vec<[f64; 3]> {
    let (width, height) = (WIDTH as usize, HEIGHT as usize);
    assert_eq!(frame.len(), width * height * 3, "кадр другого размера");
    let mut tiles = vec![[0.0; 3]; (width / TILE) * (height / TILE)];
    for (number, pixel) in frame.as_chunks::<3>().0.iter().enumerate() {
        let (x, y) = (number % width / TILE, number / width / TILE);
        let tile = &mut tiles[y * (width / TILE) + x];
        for (sum, value) in tile.iter_mut().zip(pixel) {
            *sum += f64::from(*value) / (TILE * TILE) as f64;
        }
    }
    tiles
}

pub fn difference(one: &[u8], other: &[u8]) -> Difference {
    let mut apart: Vec<f64> = tiles(one)
        .iter()
        .zip(tiles(other))
        .map(|(one, other)| {
            let channels = one.iter().zip(other);
            channels.fold(0.0, |most: f64, (one, other)| most.max((one - other).abs()))
        })
        .collect();
    apart.sort_by(|one, other| other.total_cmp(one));
    let worst = ((apart.len() as f64 * WORST_SHARE) as usize).max(1);
    Difference {
        mean: apart.iter().sum::<f64>() / apart.len() as f64,
        worst: apart[..worst].iter().sum::<f64>() / worst as f64,
    }
}

/// Все расхождения файла с превью. Пусто — файл показывает то же.
pub fn complaints(preview: &Preview, film: &Film) -> Vec<String> {
    let mut found = picture_complaints(preview, &film.frames);
    found.extend(sound_complaints(&preview.sound, &film.sound));
    found
}

fn picture_complaints(preview: &Preview, film: &[Vec<u8>]) -> Vec<String> {
    let mut found = Vec::new();
    if film.len() != FRAMES as usize {
        found.push(format!("кадров: в файле {}, а не {FRAMES}", film.len()));
    }
    for moment in MOMENTS {
        let (Some(shown), Some(written)) = (preview.frames.get(&moment), film.get(moment as usize))
        else {
            found.push(format!("кадр {moment}: его нет в превью или в файле"));
            continue;
        };
        let own = difference(written, shown);
        println!(
            "кадр {moment}: средняя {:.2}, худшая {:.2}",
            own.mean, own.worst
        );
        if own.mean > SAME_MEAN || own.worst > SAME_WORST {
            found.push(format!(
                "картинка: кадр {moment} другой, средняя {:.2}, худшая {:.2}",
                own.mean, own.worst
            ));
        }
        for neighbor in [moment - 1, moment + 1] {
            let Some(beside) = preview.frames.get(&neighbor) else {
                found.push(format!("кадр {neighbor}: соседа нет в превью"));
                continue;
            };
            let apart = difference(beside, shown).worst;
            if apart < NEIGHBOR_APART {
                found.push(format!(
                    "монтаж слишком спокоен: кадры {moment} и {neighbor} различаются на {apart:.2}"
                ));
            }
            // Кадр файла обязан быть ближе к своему кадру превью, чем к соседнему.
            let other = difference(written, beside).worst;
            if other <= own.worst {
                found.push(format!(
                    "момент: кадр {moment} файла похож на кадр {neighbor} превью не меньше, чем на свой"
                ));
            }
        }
    }
    found
}

/// Смесь двух каналов в один: для поиска сдвига.
fn mono(sound: &[f32]) -> Vec<f64> {
    let pairs = sound.as_chunks::<2>().0.iter();
    pairs
        .map(|[left, right]| f64::from(left + right) / 2.0)
        .collect()
}

/// На сколько отсчётов файл отстаёт от превью: сдвиг, при котором они сходятся лучше всего.
fn lag(shown: &[f64], written: &[f64]) -> isize {
    let score = |lag: &isize| {
        let pairs = shown.iter().enumerate().skip(LAG_SEARCH as usize);
        pairs
            .filter_map(|(at, value)| {
                let moved = written.get(at.checked_add_signed(*lag)?)?;
                Some(value * moved)
            })
            .sum::<f64>()
    };
    (-LAG_SEARCH..=LAG_SEARCH)
        .max_by(|one, other| score(one).total_cmp(&score(other)))
        .unwrap_or_default()
}

fn level(sound: &[f64]) -> f64 {
    let power = sound.iter().map(|value| value * value).sum::<f64>() / sound.len() as f64;
    10.0 * power.max(1e-12).log10()
}

fn sound_complaints(shown: &[f32], written: &[f32]) -> Vec<String> {
    let (shown, written) = (mono(shown), mono(written));
    let mut found = Vec::new();
    // Кодер добивает конец до целого куска в 1024 отсчёта, больше длины расходиться нечему.
    if shown.len().abs_diff(written.len()) > 1_024 {
        found.push(format!(
            "звук: длина {} отсчётов, а в превью {}",
            written.len(),
            shown.len()
        ));
    }
    let lag = lag(&shown, &written);
    if lag.abs() > LAG_ALLOWED {
        found.push(format!("звук: сдвиг на {lag} отсчётов"));
    }
    let shared = shown.len().min(written.len());
    let (shown, written) = (&shown[..shared], &written[..shared]);
    let residual: Vec<f64> = shown.iter().zip(written).map(|(a, b)| a - b).collect();
    let snr = level(shown) - level(&residual);
    println!("звук: сдвиг {lag}, сигнал к разности {snr:.1} дБ");
    if level(shown) < -60.0 {
        found.push("звук: в превью тишина, сравнивать нечего".to_owned());
    }
    if snr < LEAST_SNR {
        found.push(format!("звук: расходится с превью, {snr:.1} дБ"));
    }
    for (number, (shown, written)) in shown.chunks(WINDOW).zip(written.chunks(WINDOW)).enumerate() {
        let apart = level(shown) - level(written);
        if apart.abs() > LEVEL_ALLOWED {
            found.push(format!(
                "звук: в {number}-й десятой секунды громкость другая на {apart:.2} дБ"
            ));
        }
    }
    found
}
