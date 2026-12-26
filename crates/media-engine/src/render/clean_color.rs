//! Цвет предмета без цвета старого фона: серый ореол у волос и зелень на шерсти кота.
//!
//! Полупрозрачная точка края — смесь предмета и фона. Доли известны из маски, а чистые цвета находятся рядом, поэтому
//! сеть для этого не нужна и считать впрок нечего.
use super::{
    colour::{Picture, Space},
    passes::{Inputs, Passes, Shader, WORKING_FORMAT},
};
use crate::{error::Result, timeline::PixelSize};
use gpu::{Draw, Graph, Image, Size};

/// Что остаётся на экране после маски.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kept {
    Object,
    /// Предмет убрали, виден фон вокруг него.
    Ground,
}

/// Нужен ли чистый цвет и там, где предмета уже нет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reach {
    /// Только на самом крае: рядом может быть видно то, что оставила другая маска.
    Edge,
    /// Везде: край отодвигают или размывают, и за ним не должен проступить старый фон.
    Beyond,
}

/// Чей край чистить и насколько сильно, от нуля до единицы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cleaning {
    /// Маска предмета, лежащая ровно на картинке.
    pub(super) object: Image,
    pub(super) strength: f64,
    pub(super) kept: Kept,
    pub(super) reach: Reach,
}

/// Отдаёт картинку размера `size`, на краю которой остался один цвет.
pub(super) fn clean(
    passes: &mut Passes,
    graph: &mut Graph,
    picture: Picture,
    cleaning: &Cleaning,
    size: PixelSize,
) -> Result<Picture> {
    let is_light = flag(picture.space == Space::Light);
    let sheet = |side: u32| {
        let half = |points: u32| points.div_ceil(side).max(1);
        // Двойной лист: слева цвет предмета, справа — фона.
        Size::new(half(size.width) * 2, half(size.height))
    };
    let mut draw = |graph: &mut Graph, shader, target, images: Vec<Image>, numbers: &[f32]| {
        let request = Inputs {
            label: "Clean color",
            shader,
            target,
            images,
            parameters: bytemuck::cast_slice(numbers),
            bands: Draw::WHOLE,
            places: Vec::new(),
        };
        passes.add_inputs(graph, request)
    };
    let first = graph.canvas(sheet(2), WORKING_FORMAT);
    let images = vec![picture.image, cleaning.object];
    draw(graph, Shader::CleanGather, first, images, &[is_light])?;
    let mut sheets = vec![first];
    let mut side = 4;
    // До самого конца: в последнем листе по точке-другой на весь кадр, и чистый цвет доходит до любого места.
    while size.width.max(size.height) / side >= 1 {
        let smaller = graph.canvas(sheet(side), WORKING_FORMAT);
        let larger = sheets[sheets.len() - 1];
        let shrinking = [0.0];
        draw(
            graph,
            Shader::CleanFill,
            smaller,
            vec![larger, larger],
            &shrinking,
        )?;
        sheets.push(smaller);
        side *= 2;
    }
    // Обратно: самый мелкий лист заполнен целиком, каждый следующий берёт из него только недостающее.
    let mut filled = sheets.pop().unwrap_or(first);
    let mut side = side / 2;
    while let Some(own) = sheets.pop() {
        side /= 2;
        let target = graph.canvas(sheet(side), WORKING_FORMAT);
        let rising = [1.0];
        draw(graph, Shader::CleanFill, target, vec![own, filled], &rising)?;
        filled = target;
    }
    let target = graph.canvas(size.into(), WORKING_FORMAT);
    let numbers = [
        is_light,
        cleaning.strength.clamp(0.0, 1.0) as f32,
        flag(cleaning.kept == Kept::Ground),
        flag(cleaning.reach == Reach::Beyond),
    ];
    let images = vec![picture.image, cleaning.object, filled];
    draw(graph, Shader::CleanColor, target, images, &numbers)?;
    Ok(Picture {
        image: target,
        ..picture
    })
}

const fn flag(is_on: bool) -> f32 {
    if is_on { 1.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{
        render::{RenderPace, passes::Slots},
        test_support::{gpu, read_texture},
    };
    use gpu::{CanvasPool, Format, Purpose, ShaderOrigin};

    const SIZE: PixelSize = PixelSize {
        width: 160,
        height: 90,
    };
    /// Рыжая шерсть на зелёной траве.
    const FUR: [f32; 3] = [200.0, 110.0, 40.0];
    const GRASS: [f32; 3] = [30.0, 160.0, 50.0];

    /// Слева предмет, справа фон, между ними полоса в 40 точек, где предмет сходит на нет.
    fn share(x: u32) -> f32 {
        ((100.0 - x as f32) / 40.0).clamp(0.0, 1.0)
    }

    fn cleaned(change: impl Fn(&mut Cleaning)) -> Vec<[u8; 3]> {
        let gpu = gpu();
        let mut passes = Passes::new(gpu.clone(), ShaderOrigin::Embedded, RenderPace::Offline);
        let points = || (0..SIZE.width * SIZE.height).map(|place| share(place % SIZE.width));
        let mixed: Vec<u8> = points()
            .flat_map(|share| {
                let color = [0, 1, 2].map(|it| share * FUR[it] + (1.0 - share) * GRASS[it]);
                let [red, green, blue] = color.map(|number| number.round() as u8);
                [red, green, blue, 255]
            })
            .collect();
        let object: Vec<u8> = points()
            .map(|share| (share * 255.0).round() as u8)
            .collect();
        let upload = |format, bytes: &[u8], row: usize| {
            gpu.upload_texture(Purpose::Source, SIZE.into(), format, bytes, row)
                .unwrap()
        };
        let row = SIZE.width as usize;
        let picture = upload(Format::Rgba8, &mixed, row * 4);
        let object = upload(Format::R8, &object, row);
        let mut graph = Graph::default();
        let mut cleaning = Cleaning {
            object: graph.external(&object),
            strength: 1.0,
            kept: Kept::Object,
            reach: Reach::Edge,
        };
        change(&mut cleaning);
        let picture = Picture::on_screen(graph.external(&picture));
        let clean = clean(&mut passes, &mut graph, picture, &cleaning, SIZE).unwrap();
        let screen = gpu
            .create_texture(Purpose::Picture, SIZE.into(), Format::Rgba8)
            .unwrap();
        let slots: Slots = crate::render::passes::EMPTY_SLOTS;
        let request = crate::render::passes::PassRequest {
            label: "To screen",
            shader: Shader::Copy,
            target: graph.external(&screen),
            load: gpu::Load::Clear([0.0; 4]),
            first: clean.image,
            second: None,
            slots: &slots,
        };
        passes.add(&mut graph, request).unwrap();
        graph.run(&gpu, &mut CanvasPool::default(), |_| {}).unwrap();
        let pixels = read_texture(&screen);
        let middle = 0.5;
        (0..SIZE.width)
            .map(|x| pixels.at((f64::from(x) + 0.5) / f64::from(SIZE.width), middle))
            .collect()
    }

    fn is_near(color: [u8; 3], wanted: [f32; 3], error: f32) -> bool {
        (0..3).all(|it| (f32::from(color[it]) - wanted[it]).abs() <= error)
    }

    #[test]
    fn the_edge_keeps_the_color_of_the_object_only() {
        let row = cleaned(|_| {});
        assert!((0..98).all(|x| is_near(row[x], FUR, 12.0)), "{row:?}");
        // Там, где предмета нет, картинка нетронута: рядом её может показывать другая маска.
        assert!((102..160).all(|x| is_near(row[x], GRASS, 2.0)), "{row:?}");
    }

    #[test]
    fn a_removed_object_leaves_no_trace_of_its_color() {
        let row = cleaned(|cleaning| cleaning.kept = Kept::Ground);
        assert!((62..160).all(|x| is_near(row[x], GRASS, 12.0)), "{row:?}");
        assert!((0..58).all(|x| is_near(row[x], FUR, 2.0)), "{row:?}");
    }

    #[test]
    fn strength_and_reach_do_what_they_say() {
        let raw = |x: usize| {
            let share = share(x as u32);
            [0, 1, 2].map(|it| share * FUR[it] + (1.0 - share) * GRASS[it])
        };
        let untouched = cleaned(|cleaning| cleaning.strength = 0.0);
        assert!((0..160).all(|x| is_near(untouched[x], raw(x), 2.0)));
        let half = cleaned(|cleaning| cleaning.strength = 0.5);
        let between = [0, 1, 2].map(|it| f32::midpoint(raw(80)[it], FUR[it]));
        assert!(
            is_near(half[80], between, 8.0),
            "{:?} и {between:?}",
            half[80]
        );
        // Край отодвинут наружу: и там должен быть цвет предмета, а не травы.
        let beyond = cleaned(|cleaning| cleaning.reach = Reach::Beyond);
        assert!(is_near(beyond[110], FUR, 14.0), "{:?}", beyond[110]);
    }
}
