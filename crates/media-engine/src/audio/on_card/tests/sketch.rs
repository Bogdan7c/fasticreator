//! Весь набросок ролика — 23 узла, сотни нот — на видеокарте: тот же звук, что у процессорного эталона, с начала и с
//! середины.
use super::*;

#[path = "../../../../../sound/samples/sketch/mod.rs"]
mod song;

/// Допуск целой музыки: зал и эхо складывают расхождения многих узлов. Это объявленная тишина, −80 дБ.
const WHOLE: f32 = WARMED;

/// Видеокарта и процессор играют одну и ту же музыку, а файл, начатый с середины, — ту же, что и целый. Всё в одной
/// проверке: сорок секунд музыки программная видеокарта считает долго. С `FASTICREATOR_SKETCH_CARD=путь` ответ видеокарты
/// ложится в файл голыми отсчётами, 48 кГц, стерео, `f32`: его слушают.
#[test]
fn the_card_plays_the_whole_sketch_like_the_processor() {
    let gpu = card();
    let sketch = song::sketch();
    let frames = (sketch.seconds * f64::from(STEREO.sample_rate)) as usize;
    let show = on_card(&gpu, settings(), &sketch.graph, sketch.score.clone());
    let whole = heard(&show, STEREO, frames, SILENCE);
    let reference = on_processor(settings(), &sketch.graph, sketch.score);
    let expected = heard(&reference, STEREO, frames, SILENCE);
    assert_close(&whole, &expected, WHOLE, "набросок");
    if let Ok(path) = std::env::var("FASTICREATOR_SKETCH_CARD") {
        let samples: Vec<u8> = whole
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        std::fs::write(path, samples).unwrap();
    }
    // Перед самым ударом: там звучит всё сразу, а зал и эхо полны.
    let start = 27 * STEREO.sample_rate as usize;
    let mut bench = Bench::new(&show, STEREO, Urgency::File);
    bench.begin(start as i64, SILENCE);
    let told = bench.take(4 * STEREO.sample_rate as usize, 1000, SILENCE);
    let same = &whole[start * 2..start * 2 + told.len()];
    assert_close(&told, same, WHOLE, "с середины");
    assert_only_the_card(&show);
    // Хвост объявлен заранее: по нему решают, где кончать файл.
    let tail = show.timing(STEREO).unwrap().tail.frames().unwrap();
    assert!(tail > 6 * 48_000, "{tail}");
    assert_lawful(&gpu);
}
