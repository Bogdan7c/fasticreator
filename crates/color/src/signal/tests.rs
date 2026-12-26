//! Формулы переехали сюда из медиадвижка, а ключи старых проектов посчитаны ещё там. Поэтому отпечатки ниже
//! сняты с прежнего кода: разошёлся хоть один бит — у человека сдвинулась бы готовая правка цвета.
use super::*;

/// Решётка цветов вместе с теми, что за краями экрана.
fn colors() -> impl Iterator<Item = [f32; 3]> {
    let part = |step: u32| step as f32 / 10.0 - 0.25;
    (0..17 * 17 * 17).map(move |place| [place / 289, place / 17 % 17, place % 17].map(part))
}

/// FNV-1a по битам чисел.
fn print_of(numbers: impl Iterator<Item = f32>) -> u64 {
    let bytes = numbers.flat_map(|number| number.to_bits().to_le_bytes());
    bytes.fold(0xcbf2_9ce4_8422_2325, |print, byte| {
        (print ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Кадр, посчитанный по ступеням так же, как его считает видеокарта.
fn counted_frame() -> Tones {
    let steps = (0..256_u32).map(|level| {
        let points = if level % 5 == 0 {
            0
        } else {
            level * 37 % 101 + 1
        };
        let sum = |share: u32| f64::from(points * share);
        ToneStep {
            points: sum(1),
            color: [level, level * 3 % 256, 255 - level].map(|channel| sum(channel) / 255.0),
            tint: sum(level * 7 % 900) / 4096.0,
        }
    });
    Tones::of_steps(steps.collect())
}

#[test]
fn signal_numbers_are_the_same_to_the_last_bit() {
    assert_eq!(print_of(colors().map(luma)), 0x299b_daa5_b4f6_9cc2);
    assert_eq!(print_of(colors().flat_map(chroma)), 0xe3d7_36e7_7d6c_3591);
    let restored =
        colors().flat_map(|[luma, blue, red]| with_chroma(luma, [blue - 0.5, red - 0.5]));
    assert_eq!(print_of(restored), 0xaf0e_ed53_6779_4b11);
}

#[test]
fn bands_of_a_frame_are_the_same_to_the_last_bit() {
    let frame = counted_frame();
    let parts = [[0.0, 0.1], [0.1, 0.3], [0.3, 0.7], [0.05, 0.95], [0.9, 1.0]];
    let numbers = parts.into_iter().flat_map(|[from, to]| {
        let band = frame.band(from, to).unwrap();
        let [red, green, blue] = band.color;
        [red, green, blue, band.spread]
    });
    assert_eq!(print_of(numbers), 0xf368_5d8b_33cf_df46);
}

#[test]
fn an_empty_frame_has_no_bands() {
    let empty = Tones::of_steps(vec![ToneStep::default(); 256]);
    assert_eq!(empty.band(0.0, 1.0), None);
    assert_eq!(counted_frame().band(0.4, 0.4), None);
}

/// Последний бит тригонометрии у каждой системы свой, поэтому здесь не отпечаток, а прежняя запись формул.
#[test]
fn hue_and_saturation_follow_the_former_formulas_to_the_last_bit() {
    let former_chroma = |[red, green, blue]: [f32; 3]| {
        let luma: f32 = [red * 0.2126, green * 0.7152, blue * 0.0722].iter().sum();
        [(blue - luma) / 1.8556, (red - luma) / 1.5748]
    };
    let direction = |[blue, red]: [f32; 2]| red.atan2(blue).to_degrees();
    let to_red = direction(former_chroma([1.0, 0.0, 0.0]));
    for color in colors() {
        let place = former_chroma(color);
        let hue = (direction(place) - to_red).rem_euclid(360.0);
        assert_eq!(hue_degrees(color).to_bits(), hue.to_bits(), "{color:?}");
        let strength = place[0].hypot(place[1]) * 2.0;
        assert_eq!(saturation(color).to_bits(), strength.to_bits(), "{color:?}");
        let (up, right) = (hue + to_red).to_radians().sin_cos();
        let back = [right, up].map(|part| (part * strength / 2.0).to_bits());
        assert_eq!(
            chroma_of(hue, strength).map(f32::to_bits),
            back,
            "{color:?}"
        );
    }
}

#[test]
fn hues_go_round_from_red_through_yellow_and_green() {
    let hues = [
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 1.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
    ]
    .map(hue_degrees);
    assert!(hues[0].abs() < 0.01);
    assert!(hues.is_sorted(), "{hues:?}");
    // Экспозиция оттенка не меняет.
    let dark = hue_degrees([0.4, 0.2, 0.1]);
    assert!((dark - hue_degrees([0.8, 0.4, 0.2])).abs() < 0.01);
}

#[test]
fn a_place_on_the_vectorscope_and_its_numbers_agree() {
    let color = [0.7, 0.45, 0.3];
    let place = chroma_of(hue_degrees(color), saturation(color));
    for (part, expected) in place.into_iter().zip(chroma(color)) {
        assert!((part - expected).abs() < 1e-5);
    }
}
