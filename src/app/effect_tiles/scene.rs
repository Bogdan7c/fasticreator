//! Картинки, на которых показаны эффекты. Нарисованы формулами: чужих снимков в программе нет.
//!
//! В пейзаже есть работа любому эффекту: яркое солнце и окна для бликов, плавное небо для цвета,
//! мелкая рябь и трава для резкости, лево и право разные — для отражений.
use effect_catalog::Scene;

type Color = [f32; 3];

/// Что нарисовать.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum View {
    /// Картинка, которую выбрал автор эффекта.
    Scene(Scene),
    /// Следующий кадр для перехода: другой берег поздним вечером.
    NextShot,
}

/// Во что вечер превращает дневные цвета: сколько от каждого остаётся и что к нему добавлено.
const DUSK: [[f32; 2]; 3] = [[0.42, 0.10], [0.26, 0.04], [0.46, 0.20]];

const SKY_TOP: Color = [0.20, 0.36, 0.66];
const SKY_LOW: Color = [0.98, 0.74, 0.52];
const SUN: Color = [1.0, 0.97, 0.88];
const FAR_HILL: Color = [0.42, 0.44, 0.58];
const NEAR_HILL: Color = [0.13, 0.24, 0.20];
const WATER: Color = [0.24, 0.38, 0.52];
const WINDOW: Color = [1.0, 0.86, 0.55];
const SCREEN: Color = [0.10, 0.75, 0.22];
const SKIN: Color = [0.90, 0.68, 0.55];
const HAIR: Color = [0.24, 0.15, 0.11];
const SHIRT: Color = [0.80, 0.28, 0.24];

/// Место солнца на картинке: доли ширины и высоты.
const SUN_AT: [f32; 2] = [0.70, 0.36];
const SUN_RADIUS: f32 = 0.055;
const SHORE: f32 = 0.74;
/// Окна домиков на ближнем берегу.
const WINDOWS: [[f32; 2]; 5] = [
    [0.09, 0.655],
    [0.13, 0.665],
    [0.17, 0.65],
    [0.27, 0.675],
    [0.31, 0.67],
];
/// Размах шума.
const GRAIN: f32 = 0.2;

/// Места внутри точки, по которым считается её цвет: края без зубцов.
const SPOTS: [[f32; 2]; 4] = [
    [0.125, 0.375],
    [0.375, 0.875],
    [0.625, 0.125],
    [0.875, 0.625],
];

/// Непрозрачные точки RGBA в цветах экрана, строка за строкой.
pub(super) fn draw(view: View, size: [u32; 2]) -> Vec<u8> {
    let [width, height] = size;
    let rows = (0..height).flat_map(|y| (0..width).map(move |x| [x, y]));
    rows.flat_map(|point| {
        let clean = averaged(view, point, size);
        let color = match view {
            View::Scene(Scene::Landscape | Scene::GreenScreen) | View::NextShot => clean,
            // У камеры шумит каждый цвет по-своему.
            View::Scene(Scene::Grain) => std::array::from_fn(|part| {
                let noise = scatter([point[0], point[1], part as u32]) - 0.5;
                clean[part] + noise * GRAIN
            }),
        };
        let [red, green, blue] = color.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
        [red, green, blue, 255]
    })
    .collect()
}

fn averaged(view: View, point: [u32; 2], [width, height]: [u32; 2]) -> Color {
    let aspect = width as f32 / height as f32;
    let spots = SPOTS.map(|spot| {
        let at = [
            (point[0] as f32 + spot[0]) / width as f32,
            (point[1] as f32 + spot[1]) / height as f32,
        ];
        match view {
            View::Scene(Scene::Landscape | Scene::Grain) => landscape(at, aspect, point),
            View::Scene(Scene::GreenScreen) => person(at, aspect),
            View::NextShot => dusk(at, aspect, point),
        }
    });
    let sum = |part: usize| spots.iter().map(|color| color[part]).sum::<f32>();
    std::array::from_fn(|part| sum(part) / SPOTS.len() as f32)
}

fn landscape(at: [f32; 2], aspect: f32, point: [u32; 2]) -> Color {
    let [x, y] = at;
    let texture = scatter([point[0], point[1], 7]) - 0.5;
    if y > SHORE {
        return water(at, texture);
    }
    let near = SHORE - 0.10 * (1.0 - smooth(x, 0.12, 0.62)) - 0.012 * (x * 31.0).sin();
    let far = 0.60 - 0.13 * (x * 5.2 + 0.4).sin().abs() - 0.02 * (x * 23.0).sin();
    if y > near {
        let grass = NEAR_HILL.map(|part| part * (1.0 + texture * 0.9));
        let glow: f32 = WINDOWS
            .iter()
            .map(|window| 1.0 - smooth(distance(at, *window, aspect), 0.006, 0.014))
            .sum();
        return mix(grass, WINDOW, glow.min(1.0));
    }
    let from_sun = distance(at, SUN_AT, aspect);
    let glow = (-from_sun * 5.0).exp() * 0.55;
    let behind = if y > far {
        // Дымка у подножия дальней гряды.
        mix(FAR_HILL, SKY_LOW, smooth(y, far, 0.78) * 0.45)
    } else {
        let disc = 1.0 - smooth(from_sun, SUN_RADIUS, SUN_RADIUS + 0.008);
        let sky = mix(SKY_TOP, SKY_LOW, smooth(y, 0.0, 0.58));
        mix(sky, SUN, disc)
    };
    mix(behind, SUN, glow)
}

/// Тот же пейзаж в зеркале и после заката: с дневным его не спутать даже на маленькой плитке.
fn dusk([x, y]: [f32; 2], aspect: f32, point: [u32; 2]) -> Color {
    let day = landscape([1.0 - x, y], aspect, point);
    std::array::from_fn(|part| {
        let [kept, added] = DUSK[part];
        day[part] * kept + added
    })
}

/// Вода отражает низкое небо, а солнце ложится на неё рваной дорожкой.
fn water([x, y]: [f32; 2], texture: f32) -> Color {
    let depth = (y - SHORE) / (1.0 - SHORE);
    let ripple = (y * 260.0 + (x * 38.0).sin() * 1.6).sin();
    let path = 1.0 - smooth((x - SUN_AT[0]).abs(), 0.0, 0.07 + depth * 0.10);
    let calm = mix(SKY_LOW, WATER, 0.45 + depth * 0.5);
    let lit = mix(calm, SUN, path * smooth(ripple, -0.1, 0.7) * 0.85);
    lit.map(|part| part + ripple * 0.025 + texture * 0.05)
}

fn person(at: [f32; 2], aspect: f32) -> Color {
    let light = 1.0 - distance(at, [0.45, 0.35], aspect) * 0.18;
    let backdrop = SCREEN.map(|part| part * light);
    let edge = 0.006;
    let inside = |center: [f32; 2], size: [f32; 2]| {
        let offset = [
            (at[0] - center[0]) * aspect / size[0],
            (at[1] - center[1]) / size[1],
        ];
        let reach = offset[0].hypot(offset[1]);
        1.0 - smooth(reach, 1.0 - edge / size[1], 1.0 + edge / size[1])
    };
    let shade = 1.0 - smooth(at[0], 0.40, 0.72) * 0.35;
    let lit = |color: Color| color.map(|part| part * shade);
    let shoulders = mix(backdrop, lit(SHIRT), inside([0.52, 1.08], [0.56, 0.36]));
    let hair = mix(shoulders, lit(HAIR), inside([0.52, 0.38], [0.225, 0.27]));
    let neck = mix(hair, lit(SKIN), inside([0.52, 0.68], [0.09, 0.14]));
    mix(neck, lit(SKIN), inside([0.52, 0.45], [0.165, 0.225]))
}

fn distance(at: [f32; 2], from: [f32; 2], aspect: f32) -> f32 {
    ((at[0] - from[0]) * aspect).hypot(at[1] - from[1])
}

fn mix(from: Color, to: Color, share: f32) -> Color {
    std::array::from_fn(|part| from[part] + (to[part] - from[part]) * share)
}

/// Плавный подъём от 0 до 1 между двумя отметками.
fn smooth(value: f32, from: f32, to: f32) -> f32 {
    let share = ((value - from) / (to - from)).clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// Число от 0 до 1, на вид случайное, но для одной точки всегда одно и то же.
fn scatter([x, y, part]: [u32; 3]) -> f32 {
    let mut mixed = x
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add(y.wrapping_mul(0x85EB_CA77))
        .wrapping_add(part.wrapping_mul(0xC2B2_AE3D));
    mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x2C1B_3C6D);
    mixed = (mixed ^ (mixed >> 12)).wrapping_mul(0x297A_2D39);
    ((mixed ^ (mixed >> 15)) >> 8) as f32 / (1 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenes_fill_the_picture_and_differ() {
        let size = [64, 38];
        let [land, green, grain] = [Scene::Landscape, Scene::GreenScreen, Scene::Grain]
            .map(|scene| draw(View::Scene(scene), size));
        assert_eq!(land.len(), 64 * 38 * 4);
        assert!(land != green && land != grain);
        let again = draw(View::Scene(Scene::Landscape), size);
        assert_eq!(land, again, "картинка всегда одна");
        assert_ne!(land, draw(View::NextShot, size));
        // Верхний левый угол зелёный: ключу есть что вырезать.
        assert!(green[1] > 2 * green[0].max(green[2]));
    }
}
