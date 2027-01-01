//! Титры от описания до готового кадра. Источников видео здесь нет, поэтому проверки идут и на
//! программном Vulkan.
use crate::{render::*, test_support::*, timeline::*};

const GREEN: Rgba = rgba(0, 255, 0, 255);
const WHITE_INK: Rgba = rgba(255, 255, 255, 255);

const fn rgba(red: u8, green: u8, blue: u8, alpha: u8) -> Rgba {
    Rgba {
        red,
        green,
        blue,
        alpha,
    }
}

fn title(text: &str, look: TextLook) -> TextContent {
    TextContent {
        text: text.into(),
        font: TextFont {
            weight: 800,
            ..TextFont::default()
        },
        parts: Vec::new(),
        alignment: TextAlignment::Center,
        placement: TextPlacement::MIDDLE,
        motion: None,
        word_starts: Vec::new(),
        digits: Digits::AsDrawn,
        counting: None,
        look: TextLooks::Constant(look),
    }
}

fn shoot_styled(content: TextContent, style: VisualStyle) -> Pixels {
    let clip = clip(1, VisualContent::Text(Box::new(content)), style);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let timeline = timeline(vec![vec![clip]]);
    let mut shot = None;
    // Сначала титр рисуется на холст, потом в запас, а последний кадр берёт готовое: все
    // обязаны быть одинаковы.
    for _ in 0..=super::SEEN_BEFORE_KEEPING {
        let frame = renderer.render(&timeline, seconds(0.5), CANVAS).unwrap();
        assert_eq!(frame.issues, vec![]);
        let pixels = read_pixels(&frame);
        if let Some(before) = shot.replace(pixels) {
            assert!(
                before.tight() == shot.as_ref().unwrap().tight(),
                "кадры титра различаются"
            );
        }
    }
    shot.unwrap()
}

fn shoot(content: TextContent) -> Pixels {
    shoot_styled(content, VisualStyle::default())
}

fn count(pixels: &Pixels, wanted: impl Fn([u8; 3]) -> bool) -> usize {
    let (width, height) = (CANVAS.width, CANVAS.height);
    let mut found = 0;
    for y in 0..height {
        for x in 0..width {
            let at = |side: u32, size: u32| (f64::from(side) + 0.5) / f64::from(size);
            found += usize::from(wanted(pixels.at(at(x, width), at(y, height))));
        }
    }
    found
}

#[test]
fn letters_have_solid_insides_and_open_holes() {
    let pixels = shoot(title("O", TextLook::plain(160.0, WHITE_INK)));
    assert_color(pixels.at(0.5, 0.5), [0, 0, 0]);
    let white = count(&pixels, |color| color == [255; 3]);
    let edge = count(&pixels, |color| color[0] > 0 && color[0] < 255);
    assert!(white > 3000, "белых {white}");
    assert!(edge < white / 4, "край резкий: {edge} из {white}");
}

#[test]
fn an_outline_surrounds_letters_and_does_not_eat_them() {
    let plain = shoot(title("HOH", TextLook::plain(90.0, WHITE_INK)));
    let mut look = TextLook::plain(90.0, WHITE_INK);
    look.outline = Some(TextOutline {
        color: GREEN,
        width: 4.0,
    });
    let outlined = shoot(title("HOH", look));
    let white = |pixels: &Pixels| count(pixels, |color| color == [255; 3]) as f64;
    assert!((white(&outlined) / white(&plain) - 1.0).abs() < 0.02);
    let green = count(&outlined, |color| color == [0, 255, 0]);
    assert!(green > 1000, "зелёных {green}");
}

#[test]
fn an_outline_of_an_empty_letter_is_a_ring() {
    let mut look = TextLook::plain(200.0, rgba(255, 255, 255, 0));
    look.outline = Some(TextOutline {
        color: GREEN,
        width: 5.0,
    });
    let pixels = shoot(title("I", look));
    assert_color(pixels.at(0.5, 0.5), [0, 0, 0]);
    assert!(count(&pixels, |color| color[1] > 200) > 500);
}

/// Ужатый титр не отличить от набранного сразу мелко: обводка, тень и подложка уменьшились с буквами.
#[test]
fn a_squeezed_title_looks_like_a_small_one() {
    let mut look = TextLook::plain(120.0, WHITE_INK);
    look.outline = Some(TextOutline {
        color: rgba(255, 0, 0, 255),
        width: 12.0,
    });
    look.shadow = Some(TextShadow {
        color: GREEN,
        offset: [0.0, 24.0],
        blur: 0.0,
    });
    look.plate = Some(TextPlate {
        color: rgba(0, 0, 255, 255),
        shape: PlateShape::Block,
        padding: 30.0,
        roundness: 0.5,
    });
    let small = shoot(title("M", look.scaled(0.5)));
    // Места нет совсем: буква упирается в предел, и она шире своей полосы.
    look.room = TextRoom::Shrink {
        width: 0.001,
        least: 0.5,
        lines: 1,
    };
    let squeezed = shoot(title("M", look));
    assert!(count(&small, |color| color != [0, 0, 0]) > 2000);
    let (one, other) = (small.tight(), squeezed.tight());
    let farthest = one
        .iter()
        .zip(other.iter())
        .map(|(one, other)| one.abs_diff(*other));
    assert!(farthest.max().unwrap() <= 2);
}

/// Текст шире кадра сдвинули вместе с клипом: видны буквы, которым на холсте с кадр не хватило бы места.
#[test]
fn a_moved_title_shows_letters_that_were_outside_the_frame() {
    let mut look = TextLook::plain(80.0, WHITE_INK);
    look.room = TextRoom::Free;
    let letters = title(&"M".repeat(40), look);
    let away = VisualStyle {
        offset_x: f64::from(CANVAS.width),
        ..VisualStyle::default()
    };
    let share = |pixels: &Pixels| count(pixels, |color| color == [255; 3]);
    let (middle, side) = (
        share(&shoot(letters.clone())),
        share(&shoot_styled(letters, away)),
    );
    assert!(middle > 2000 && side * 10 > middle * 9, "{middle} и {side}");
}

/// Текст держат за левый край: он начинается с середины кадра, какой бы длины ни был.
#[test]
fn a_title_grows_from_the_point_it_is_held_by() {
    let look = TextLook::plain(60.0, WHITE_INK);
    let columns = |text: &str, held: [f64; 2]| {
        let mut content = title(text, look);
        content.placement = TextPlacement::Held(held);
        let pixels = shoot(content);
        let lit = |x: u32| {
            let across = (f64::from(x) + 0.5) / f64::from(CANVAS.width);
            (0..CANVAS.height).any(|y| {
                let down = (f64::from(y) + 0.5) / f64::from(CANVAS.height);
                pixels.at(across, down)[0] > 128
            })
        };
        let lit: Vec<u32> = (0..CANVAS.width).filter(|x| lit(*x)).collect();
        (lit[0], lit[lit.len() - 1])
    };
    let middle = CANVAS.width / 2;
    for text in ["H", "HHH"] {
        let (left, _) = columns(text, [0.0, 0.5]);
        assert!(left.abs_diff(middle) < 8, "{text}: слева {left}");
        let (_, right) = columns(text, [1.0, 0.5]);
        assert!(right.abs_diff(middle) < 8, "{text}: справа {right}");
    }
}

#[test]
fn neighbouring_glows_and_shadows_do_not_add_up() {
    let mut look = TextLook::plain(80.0, rgba(0, 0, 0, 0));
    look.shadow = Some(TextShadow {
        color: rgba(255, 255, 255, 128),
        offset: [0.0, 0.0],
        blur: 24.0,
    });
    let pixels = shoot(title("MMMM", look));
    let brightest = (0..CANVAS.width)
        .map(|x| pixels.at((f64::from(x) + 0.5) / f64::from(CANVAS.width), 0.5)[0])
        .max()
        .unwrap();
    assert!(
        (60..=130).contains(&brightest),
        "ярче половины: {brightest}"
    );
}

#[test]
fn a_shadow_falls_where_it_is_told() {
    let mut look = TextLook::plain(90.0, WHITE_INK);
    look.shadow = Some(TextShadow {
        color: GREEN,
        offset: [0.0, 60.0],
        blur: 0.0,
    });
    let pixels = shoot(title("H", look));
    let rows = |color: [u8; 3]| -> f64 {
        let rows: Vec<f64> = (0..CANVAS.height)
            .filter(|y| {
                (0..CANVAS.width).any(|x| {
                    let at = |side: u32, size: u32| (f64::from(side) + 0.5) / f64::from(size);
                    pixels.at(at(x, CANVAS.width), at(*y, CANVAS.height)) == color
                })
            })
            .map(f64::from)
            .collect();
        *rows.last().unwrap()
    };
    let distance = rows([0, 255, 0]) - rows([255; 3]);
    assert!((distance - 60.0).abs() <= 1.0, "тень ниже на {distance}");
}

#[test]
fn a_plate_lies_under_the_text_with_round_corners() {
    let mut look = TextLook::plain(60.0, WHITE_INK);
    look.plate = Some(TextPlate {
        color: GREEN,
        shape: PlateShape::Block,
        padding: 20.0,
        roundness: 1.0,
    });
    let pixels = shoot(title("Mo", look));
    let green = count(&pixels, |color| color == [0, 255, 0]);
    let white = count(&pixels, |color| color == [255; 3]);
    assert!(green > white && white > 500, "{green} {white}");
}

#[test]
fn a_part_of_the_title_has_its_own_color_and_a_gradient_runs_through_the_rest() {
    let mut look = TextLook::plain(80.0, rgba(255, 0, 0, 255));
    look.fill.gradient = Some(TextGradient {
        to: rgba(0, 0, 255, 255),
        angle_degrees: 0.0,
    });
    let mut content = title("HHHH", look);
    content.parts.push(TextPart {
        range: 1..2,
        font: content.font.clone(),
        size_ratio: 1.0,
        color: Some(GREEN),
    });
    let pixels = shoot(content);
    let red = count(&pixels, |color| color[0] > 180 && color[1] < 20);
    let blue = count(&pixels, |color| color[2] > 180 && color[1] < 20);
    let green = count(&pixels, |color| color == [0, 255, 0]);
    assert!(
        red > 100 && blue > 100 && green > 400,
        "{red} {blue} {green}"
    );
}

/// Увеличенный титр рисуется заново крупнее, а не растягивается.
/// Кадр титра из трёх слов в секунду `at`: слова звучат с 0,2, 0,4 и 0,6 секунды.
fn spoken_at(at: f64, spoken: TextSpoken) -> Pixels {
    let look = TextLook {
        spoken: Some(spoken),
        ..TextLook::plain(80.0, WHITE_INK)
    };
    let content = TextContent {
        word_starts: [0.2, 0.4, 0.6].map(seconds).to_vec(),
        ..title("НОМ\nНОМ\nНОМ", look)
    };
    let clip = clip(
        1,
        VisualContent::Text(Box::new(content)),
        VisualStyle::default(),
    );
    let timeline = timeline(vec![vec![clip]]);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    // Прошлый кадр с другим словом не должен достаться этому из запаса.
    for before in [0.0, 0.0, 0.0, at] {
        let frame = renderer.render(&timeline, seconds(before), CANVAS).unwrap();
        assert_eq!(frame.issues, vec![]);
        if before == at {
            return read_pixels(&frame);
        }
    }
    unreachable!("последний момент — искомый")
}

/// В каких строках кадра есть зелёное: слово на строке одно, и видно, какое выделено.
fn green_words(pixels: &Pixels) -> [bool; 3] {
    let green = |[red, green, blue]: [u8; 3]| green > 200 && red < 80 && blue < 80;
    // Подложка чуть выше и ниже своей строки, поэтому смотрим на середины строк.
    [0.23, 0.5, 0.77].map(|middle| {
        (0..CANVAS.width).any(|x| {
            let x = (f64::from(x) + 0.5) / f64::from(CANVAS.width);
            green(pixels.at(x, middle))
        })
    })
}

#[test]
fn the_spoken_word_changes_its_color_in_time() {
    let words = |at, spoken| green_words(&spoken_at(at, spoken));
    let letters = TextSpoken::Letters(GREEN);
    assert_eq!(words(0.1, letters), [false; 3], "ещё ничего не сказано");
    assert_eq!(words(0.2, letters), [true, false, false]);
    assert_eq!(words(0.5, letters), [false, true, false]);
    assert_eq!(words(0.9, letters), [false, false, true]);
    let said = TextSpoken::Said(GREEN);
    assert_eq!(words(0.5, said), [true, true, false]);
}

#[test]
fn a_plate_stands_under_the_spoken_word_only() {
    let plate = TextPlate {
        color: GREEN,
        shape: PlateShape::Word,
        padding: 8.0,
        roundness: 0.3,
    };
    let shot = spoken_at(0.5, TextSpoken::Plate(plate));
    assert_eq!(green_words(&shot), [false, true, false]);
    let white = count(&shot, |color| color.iter().all(|channel| *channel > 230));
    assert!(white > 1000, "буквы остались поверх подложки: {white}");
}

#[test]
fn an_enlarged_title_stays_sharp() {
    let twice = VisualStyle {
        scale_x: 2.0,
        scale_y: 2.0,
        ..VisualStyle::default()
    };
    let enlarged = shoot_styled(title("H", TextLook::plain(80.0, WHITE_INK)), twice);
    let big = shoot(title("H", TextLook::plain(160.0, WHITE_INK)));
    let soft = |pixels: &Pixels| count(pixels, |color| color[0] > 8 && color[0] < 247) as f64;
    assert!(soft(&enlarged) <= soft(&big) * 1.5 + 50.0);
}

/// Уменьшенный предпросмотр переносит строки там же, где готовый файл.
#[test]
fn a_smaller_preview_breaks_lines_in_the_same_places() {
    let content = title(
        "Когда титр длиннее кадра, он переносится на новую строку",
        TextLook::plain(34.0, WHITE_INK),
    );
    let clip = clip(
        1,
        VisualContent::Text(Box::new(content)),
        VisualStyle::default(),
    );
    let timeline = timeline(vec![vec![clip]]);
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut lit_rows = |output: PixelSize| {
        let frame = renderer.render(&timeline, seconds(0.5), output).unwrap();
        let pixels = read_pixels(&frame);
        let mut rows = 0;
        let mut inside = false;
        for y in 0..output.height {
            let lit = (0..output.width).any(|x| {
                let at = |side: u32, size: u32| (f64::from(side) + 0.5) / f64::from(size);
                pixels.at(at(x, output.width), at(y, output.height))[0] > 60
            });
            rows += usize::from(lit && !inside);
            inside = lit;
        }
        rows
    };
    let whole = lit_rows(CANVAS);
    let half = lit_rows(PixelSize {
        width: CANVAS.width / 2,
        height: CANVAS.height / 2,
    });
    assert!(whole >= 2);
    assert_eq!(whole, half);
}

#[test]
fn empty_text_and_spaces_draw_nothing() {
    for text in ["", "   ", "\n\n"] {
        let pixels = shoot(title(text, TextLook::plain(80.0, WHITE_INK)));
        assert_eq!(count(&pixels, |color| color != [0; 3]), 0, "{text:?}");
    }
}

/// Между соседними буквами свечение не темнеет швом.
#[test]
fn a_glow_is_smooth_between_letters() {
    let mut look = TextLook::plain(60.0, rgba(0, 0, 0, 0));
    look.glow = Some(TextGlow {
        color: WHITE_INK,
        radius: 60.0,
    });
    let pixels = shoot(title("HHHHH", look));
    // Чуть выше букв: здесь виден только ореол.
    let y = 0.5 - 40.0 / f64::from(CANVAS.height);
    let across: Vec<i32> = (-60..=60)
        .map(|shift| 0.5 + f64::from(shift) / f64::from(CANVAS.width))
        .map(|x| i32::from(pixels.at(x, y)[0]))
        .collect();
    let (darkest, brightest) = (across.iter().min().unwrap(), across.iter().max().unwrap());
    assert!(*darkest > 20, "ореол виден: {darkest}");
    assert!(brightest - darkest < 25, "ореол ровный: {across:?}");
}

/// Эмодзи рисуются в своих цветах, а не пустым местом.
#[test]
fn emoji_keep_their_own_colors() {
    if !lettering::Fonts::shared().has_family("Noto Color Emoji") {
        not_checked("цветные эмодзи — в системе нет Noto Color Emoji");
        return;
    }
    let pixels = shoot(title("🍓", TextLook::plain(120.0, WHITE_INK)));
    let red = count(&pixels, |color| color[0] > 180 && color[1] < 90);
    let green = count(&pixels, |color| color[1] > 120 && color[0] < 140);
    assert!(red > 1000 && green > 100, "красных {red}, зелёных {green}");
    let blurred = Posed {
        unit: TextUnit::Letter,
        pose: TextPose { blur: 40.0, ..REST },
        settled: 0,
    };
    let soft = posed("🍓", TextLook::plain(120.0, WHITE_INK), blurred);
    let (sharp, soft) = (lit(&pixels, 0), lit(&soft, 0));
    assert!(
        sharp[0] - soft[0] > 8.0 && soft[2] - sharp[2] > 8.0,
        "размытый рисунок шире: {sharp:?} {soft:?}"
    );
}

/// Мелкие буквы разного размера бывают на листе одной ячейкой: запаса должно хватить обеим.
#[test]
fn small_letters_of_different_sizes_keep_their_outlines() {
    let mut look = TextLook::plain(22.0, WHITE_INK);
    look.outline = Some(TextOutline {
        color: GREEN,
        width: 4.0,
    });
    let green = |text: &str, small: std::ops::Range<usize>| {
        let mut content = title(text, look);
        content.parts.push(TextPart {
            range: small,
            font: content.font.clone(),
            size_ratio: 0.4,
            color: None,
        });
        count(&shoot(content), |color| color[1] > 128 && color[0] < 128) as f64
    };
    let apart = green("H", 1..1) + green("H", 0..1);
    let together = green("H H", 2..3);
    assert!(
        (together / apart - 1.0).abs() < 0.1,
        "зелёного вместе {together}, порознь {apart}"
    );
}

/// Прозрачным бывает и один конец градиента, и цвет одной части.
#[test]
fn an_outline_is_empty_exactly_where_the_letter_is() {
    let clear = rgba(255, 255, 255, 0);
    let mut look = TextLook::plain(200.0, WHITE_INK);
    look.outline = Some(TextOutline {
        color: GREEN,
        width: 5.0,
    });
    let mut part = title("I", look);
    part.parts.push(TextPart {
        range: 0..1,
        font: part.font.clone(),
        size_ratio: 1.0,
        color: Some(clear),
    });
    assert_color(shoot(part).at(0.5, 0.5), [0, 0, 0]);

    look.fill.gradient = Some(TextGradient {
        to: clear,
        angle_degrees: 90.0,
    });
    let pixels = shoot(title("I", look));
    let [_, top, _, bottom] = lit(&pixels, 128);
    let at = |share: f64| {
        let y = top + (bottom - top) * share;
        pixels.at(0.5, (y + 0.5) / f64::from(CANVAS.height))
    };
    assert!(at(0.15)[0] > 150, "начало градиента залито: {:?}", at(0.15));
    // Насквозь видно чёрный фон, а не обводку.
    assert!(at(0.9)[1] < 100, "конец градиента пуст: {:?}", at(0.9));
}

/// Складывает примеры титров картинками в папку `FASTICREATOR_GALLERY`: оценить вид можно только
/// глазами.
#[test]
#[ignore = "картинки для просмотра"]
fn title_gallery() {
    let folder = std::path::PathBuf::from(std::env::var("FASTICREATOR_GALLERY").unwrap());
    let size = PixelSize {
        width: 960,
        height: 540,
    };
    let orange = rgba(255, 122, 26, 255);
    let ink = rgba(20, 20, 24, 255);
    let plain = TextLook::plain(96.0, WHITE_INK);
    let shadow = Some(TextShadow {
        color: rgba(120, 120, 255, 200),
        offset: [6.0, 8.0],
        blur: 16.0,
    });
    let outline = |color, width| Some(TextOutline { color, width });
    let mut parts = title("Каждое слово отдельно", plain);
    let word = |text: &str, word: &str| {
        let start = text.find(word).unwrap();
        start..start + word.len()
    };
    parts.parts = vec![TextPart {
        range: word(&parts.text, "слово"),
        font: TextFont {
            family: "Noto Serif".into(),
            weight: 700,
            italic: true,
        },
        size_ratio: 1.4,
        color: Some(orange),
    }];
    let scenes = [
        ("plain", title("Привет, Fasticreator", plain)),
        (
            "small",
            title(
                "Мелкий текст в одну строку: проверяем толщину штрихов",
                TextLook::plain(18.0, WHITE_INK),
            ),
        ),
        (
            "outline",
            title(
                "Обводка",
                TextLook {
                    size: 150.0,
                    outline: outline(orange, 8.0),
                    ..plain
                },
            ),
        ),
        (
            "ring",
            title(
                "Контур",
                TextLook {
                    size: 170.0,
                    fill: TextFill {
                        color: rgba(0, 0, 0, 0),
                        gradient: None,
                    },
                    outline: outline(WHITE_INK, 4.0),
                    ..plain
                },
            ),
        ),
        (
            "glow",
            title(
                "Свечение",
                TextLook {
                    size: 130.0,
                    glow: Some(TextGlow {
                        color: orange,
                        radius: 50.0,
                    }),
                    ..plain
                },
            ),
        ),
        (
            "gradient",
            title(
                "Градиент\nв две строки",
                TextLook {
                    fill: TextFill {
                        color: rgba(255, 220, 80, 255),
                        gradient: Some(TextGradient {
                            to: rgba(255, 40, 120, 255),
                            angle_degrees: 90.0,
                        }),
                    },
                    shadow,
                    ..plain
                },
            ),
        ),
        (
            "plate",
            title(
                "Подложка\nна строках",
                TextLook {
                    size: 80.0,
                    plate: Some(TextPlate {
                        color: orange,
                        shape: PlateShape::Line,
                        padding: 20.0,
                        roundness: 0.5,
                    }),
                    fill: TextFill {
                        color: ink,
                        gradient: None,
                    },
                    ..plain
                },
            ),
        ),
        (
            "words",
            title(
                "Слова на своих подложках",
                TextLook {
                    size: 60.0,
                    plate: Some(TextPlate {
                        color: rgba(255, 255, 255, 60),
                        shape: PlateShape::Word,
                        padding: 8.0,
                        roundness: 1.0,
                    }),
                    ..plain
                },
            ),
        ),
        (
            "blur",
            title(
                "Размытый",
                TextLook {
                    size: 130.0,
                    blur: 24.0,
                    ..plain
                },
            ),
        ),
        ("parts", parts),
        (
            "spread",
            title(
                "Разрядка",
                TextLook {
                    letter_spacing: 0.3,
                    ..plain
                },
            ),
        ),
        (
            "mixed",
            title(
                "Emoji 🏖️🍓 fi لقاء 中文",
                TextLook {
                    size: 70.0,
                    shadow,
                    outline: outline(ink, 5.0),
                    ..plain
                },
            ),
        ),
    ];
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    for (name, content) in scenes {
        let mut timeline = timeline(vec![vec![clip(
            1,
            VisualContent::Text(Box::new(content)),
            VisualStyle::default(),
        )]]);
        timeline.canvas = size;
        timeline.material_frame = timeline.canvas;
        let frame = renderer.render(&timeline, seconds(0.5), size).unwrap();
        assert_eq!(frame.issues, vec![]);
        let rgb: Vec<u8> = read_pixels(&frame)
            .tight()
            .chunks(4)
            // На сером видно и белые буквы, и чёрные тени.
            .flat_map(|pixel| {
                let left = 255 - u32::from(pixel[3]);
                [0, 1, 2]
                    .map(|channel| (u32::from(pixel[channel]) + 90 * left / 255).min(255) as u8)
            })
            .collect();
        let mut file = format!("P6 {} {} 255\n", size.width, size.height).into_bytes();
        file.extend(rgb);
        std::fs::write(folder.join(format!("{name}.ppm")), file).unwrap();
    }
}

/// Все части вида `unit` в одной позе.
#[derive(Debug)]
struct Posed {
    unit: TextUnit,
    pose: TextPose,
    /// Сколько первых частей уже на месте.
    settled: usize,
}

const REST: TextPose = TextPose {
    offset: [0.0, 0.0],
    scale: 1.0,
    stretch: 1.0,
    about: None,
    rotation_degrees: 0.0,
    blur: 0.0,
    opacity: 1.0,
};

impl TextMotionSource for Posed {
    fn poses_at(&self, _: crate::timeline::Moment<'_>, count: &TextCount) -> Vec<UnitPoses> {
        let pose = |index| {
            if index < self.settled {
                REST
            } else {
                self.pose
            }
        };
        vec![UnitPoses {
            unit: self.unit,
            poses: (0..count.of(self.unit)).map(pose).collect(),
        }]
    }

    fn most_blur(&self, _: crate::timeline::Moment<'_>) -> f64 {
        self.pose.blur
    }
}

fn posed(text: &str, look: TextLook, posed: Posed) -> Pixels {
    let mut content = title(text, look);
    content.motion = Some(std::sync::Arc::new(posed));
    shoot(content)
}

/// Крайние столбцы и строки, где есть что-то ярче `level`, в пикселях.
fn lit(pixels: &Pixels, level: u8) -> [f64; 4] {
    let mut area = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for y in 0..CANVAS.height {
        for x in 0..CANVAS.width {
            let at = |side: u32, size: u32| (f64::from(side) + 0.5) / f64::from(size);
            let color = pixels.at(at(x, CANVAS.width), at(y, CANVAS.height));
            if color.iter().any(|channel| *channel > level) {
                let (x, y) = (f64::from(x), f64::from(y));
                area = [
                    area[0].min(x),
                    area[1].min(y),
                    area[2].max(x),
                    area[3].max(y),
                ];
            }
        }
    }
    area
}

#[test]
fn letters_appear_one_by_one_and_the_shown_ones_do_not_move() {
    let look = TextLook::plain(90.0, WHITE_INK);
    let whole = lit(&shoot(title("HIHI", look)), 128);
    let hidden = Posed {
        unit: TextUnit::Letter,
        pose: TextPose {
            opacity: 0.0,
            ..REST
        },
        settled: 2,
    };
    let half = lit(&posed("HIHI", look, hidden), 128);
    assert_eq!(half[0], whole[0]);
    assert_eq!((half[1], half[3]), (whole[1], whole[3]));
    let shown = (half[2] - half[0]) / (whole[2] - whole[0]);
    assert!((0.3..0.6).contains(&shown), "видна половина: {shown}");
}

#[test]
fn a_moved_and_scaled_title_lands_where_it_is_told() {
    let look = TextLook::plain(60.0, WHITE_INK);
    let still = lit(&shoot(title("HH", look)), 128);
    let moved = Posed {
        unit: TextUnit::Whole,
        pose: TextPose {
            offset: [30.0, -20.0],
            scale: 2.0,
            stretch: 1.0,
            about: None,
            ..REST
        },
        settled: 0,
    };
    let moved = lit(&posed("HH", look, moved), 128);
    let width = |area: [f64; 4]| area[2] - area[0] + 1.0;
    assert!((width(moved) / width(still) - 2.0).abs() < 0.05);
    let middle = |area: [f64; 4]| (area[0] + area[2]) / 2.0;
    assert!((middle(moved) - middle(still) - 30.0).abs() <= 1.0);
}

#[test]
fn letters_turn_around_their_own_middles() {
    let look = TextLook::plain(90.0, WHITE_INK);
    let turned = Posed {
        unit: TextUnit::Letter,
        pose: TextPose {
            rotation_degrees: 90.0,
            ..REST
        },
        settled: 0,
    };
    let still = lit(&shoot(title("I", look)), 128);
    let turned = lit(&posed("I", look, turned), 128);
    let size = |area: [f64; 4]| [area[2] - area[0], area[3] - area[1]];
    let ([width, height], [turned_width, turned_height]) = (size(still), size(turned));
    assert!((width - turned_height).abs() <= 2.0 && (height - turned_width).abs() <= 2.0);
    let middle = |area: [f64; 4]| (area[0] + area[2]) / 2.0;
    assert!((middle(still) - middle(turned)).abs() <= 2.0);
}

#[test]
fn a_blurred_letter_is_soft_and_not_cut_by_its_cell() {
    let look = TextLook::plain(120.0, WHITE_INK);
    let blurred = Posed {
        unit: TextUnit::Letter,
        pose: TextPose { blur: 50.0, ..REST },
        settled: 0,
    };
    let still = lit(&shoot(title("O", look)), 128);
    let pixels = posed("O", look, blurred);
    assert_eq!(count(&pixels, |color| color == [255; 3]), 0);
    let soft = lit(&pixels, 0);
    // Мягкий край уходит наружу и сходит на нет сам, а не обрывается.
    assert!(still[0] - soft[0] > 15.0, "{still:?} {soft:?}");
    let edge = count(&pixels, |color| (1..12).contains(&color[0]));
    assert!(edge > 300, "плавный край: {edge}");
}

/// Подложка строки появляется вместе с первой буквой, а сама не прыгает за буквами.
#[test]
fn a_plate_waits_for_its_letters_but_does_not_jump_with_them() {
    let mut look = TextLook::plain(60.0, WHITE_INK);
    look.plate = Some(TextPlate {
        color: GREEN,
        shape: PlateShape::Line,
        padding: 15.0,
        roundness: 0.0,
    });
    let pose = |opacity| TextPose {
        offset: [0.0, 40.0],
        opacity,
        ..REST
    };
    let shot = |opacity, settled| {
        let unit = TextUnit::Letter;
        let pose = pose(opacity);
        posed(
            "HHHH",
            look,
            Posed {
                unit,
                pose,
                settled,
            },
        )
    };
    let green = |pixels: &Pixels| count(pixels, |color| color[1] > 200 && color[0] < 40);
    assert_eq!(green(&shot(0.0, 0)), 0, "до первой буквы пусто");
    let still = lit(&shoot(title("HHHH", look)), 40);
    let started = lit(&shot(0.0, 1), 40);
    assert_eq!(started, still, "подложка сразу на своём месте");
}
