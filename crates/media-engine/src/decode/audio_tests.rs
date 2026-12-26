//! Звук после прыжка совпадает со сплошным чтением на настоящих файлах.
use super::*;
use crate::test_support::media;

const SECONDS: usize = 4;

/// Насколько разошлись прыжок и сплошное чтение, в децибелах относительно самого звука.
fn difference_after_jumps(name: &str, file_rate: u32, codec: &str, output_rate: u32) -> f64 {
    let input =
        format!("-f lavfi -i anoisesrc=r={file_rate}:a=0.3:d={SECONDS}:seed=9 -ac 2 -c:a {codec}");
    let path = media(name, &input);
    let format = AudioFormat {
        sample_rate: output_rate,
        channels: 2,
    };
    let shape = AudioShape {
        format,
        speed: PlaybackSpeed::NORMAL,
    };
    let mut reader = AudioReader::open(&path, shape).unwrap();
    let mut whole = vec![0.0; output_rate as usize * 2 * SECONDS];
    reader.read(&mut whole).unwrap();
    let length = 4_800;
    let worst = [0, 7, 333, 20_001, 55_554, 55_555, 100_003].map(|start: usize| {
        reader
            .seek(MediaTime::from_samples(start as i64, output_rate))
            .unwrap();
        let mut heard = vec![0.0; length * 2];
        assert_eq!(reader.read(&mut heard).unwrap(), heard.len());
        let expected = &whole[start * 2..(start + length) * 2];
        let power = |samples: &mut dyn Iterator<Item = f32>| -> f64 {
            samples.map(|sample| f64::from(sample).powi(2)).sum()
        };
        let missed = power(&mut heard.iter().zip(expected).map(|(a, b)| a - b));
        let sound = power(&mut expected.iter().copied());
        10.0 * (missed / sound + 1e-20).log10()
    });
    worst.into_iter().fold(f64::MIN, f64::max)
}

/// Сдвиг хотя бы на отсчёт дал бы здесь около +3 дБ: у шума соседние отсчёты не похожи.
#[test]
fn a_jump_lands_on_the_same_sound_whatever_the_rates_and_the_container() {
    /// Совпало до бита.
    const EXACT: f64 = -150.0;
    /// Место то же, но после прыжка первые кадры декодер разбирает чуть иначе.
    const SAME_PLACE: f64 = -30.0;
    // Без `aac_pns` кодек заменяет шум случайным, у каждого чтения своим.
    let aac = "aac -aac_pns 0";
    for (name, file_rate, codec, output_rate, limit) in [
        ("jump-44.wav", 44_100, "pcm_f32le", 48_000, EXACT),
        ("jump-22.wav", 22_050, "pcm_f32le", 48_000, EXACT),
        ("jump-48.wav", 48_000, "pcm_f32le", 44_100, EXACT),
        ("jump-same.wav", 48_000, "pcm_f32le", 48_000, EXACT),
        // Здесь отсчёт — дробное число тиков.
        ("jump-32.wav", 32_000, "pcm_f32le", 32_000, EXACT),
        ("jump-96.wav", 96_000, "pcm_f32le", 96_000, EXACT),
        ("jump-192.wav", 192_000, "pcm_f32le", 192_000, EXACT),
        ("jump-96-to-48.wav", 96_000, "pcm_f32le", 48_000, EXACT),
        ("jump-44-to-96.wav", 44_100, "pcm_f32le", 96_000, EXACT),
        ("jump-96-to-192.wav", 96_000, "pcm_f32le", 192_000, EXACT),
        ("jump-96.flac", 96_000, "flac", 96_000, EXACT),
        ("jump-192.flac", 192_000, "flac", 192_000, EXACT),
        ("jump-96.mkv", 96_000, "pcm_s24le", 96_000, EXACT),
        ("jump.flac", 48_000, "flac", 48_000, EXACT),
        ("jump.mp3", 48_000, "libmp3lame", 48_000, EXACT),
        ("jump.m4a", 44_100, aac, 48_000, EXACT),
        ("jump.ts", 44_100, aac, 48_000, SAME_PLACE),
        // Время в миллисекундах.
        ("jump-aac-48.mkv", 48_000, aac, 48_000, EXACT),
        ("jump-aac-44.mkv", 44_100, aac, 48_000, EXACT),
        ("jump-pcm.mkv", 48_000, "pcm_s16le", 48_000, EXACT),
        ("jump-flac.mkv", 48_000, "flac", 48_000, EXACT),
        ("jump-mp3.mkv", 44_100, "libmp3lame", 48_000, EXACT),
        ("jump-opus.webm", 48_000, "libopus", 48_000, SAME_PLACE),
    ] {
        let difference = difference_after_jumps(name, file_rate, codec, output_rate);
        assert!(difference < limit, "{name}: {difference:.1} дБ");
    }
}
