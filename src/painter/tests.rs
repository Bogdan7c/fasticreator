use super::*;
use egui::{Color32, Pos2, Rect, Vec2, epaint::ColorImage, pos2, vec2};
use media_engine::test_support::{Pixels, gpu, read_texture};

const SCREEN: Screen = Screen {
    pixels: Size::new(64, 48),
    pixels_per_point: 2.0,
};
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

fn painter() -> Painter {
    Painter::new(gpu(), Format::Rgba8, Finish::Repeatable).unwrap()
}

/// Закрашенный прямоугольник в точках экрана, обрезанный по `clip`.
fn quad(texture_id: TextureId, area: Rect, clip: Rect, color: Color32) -> ClippedPrimitive {
    let mut mesh = Mesh::with_texture(texture_id);
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    mesh.add_rect_with_uv(area, whole, color);
    ClippedPrimitive {
        clip_rect: clip,
        primitive: Primitive::Mesh(mesh),
    }
}

fn delta(
    id: TextureId,
    pos: Option<[usize; 2]>,
    size: [usize; 2],
    color: Color32,
) -> TexturesDelta {
    let mut delta = TexturesDelta::default();
    let image = ColorImage::filled(size, color);
    let change = match pos {
        Some(pos) => ImageDelta::partial(pos, image, TextureOptions::NEAREST),
        None => ImageDelta::full(image, TextureOptions::NEAREST),
    };
    delta.push(id, change);
    delta
}

fn draw(painter: &Painter, jobs: &[ClippedPrimitive]) -> Pixels {
    let gpu = gpu();
    let target = gpu
        .create_texture(Purpose::Interface, SCREEN.pixels, Format::Rgba8)
        .unwrap();
    let geometry = painter.prepare(jobs).unwrap();
    let mut recorder = gpu.recorder().unwrap();
    painter
        .paint(&mut recorder, &target, BLACK, jobs, &geometry, SCREEN)
        .unwrap();
    recorder.submit().unwrap();
    read_texture(&target)
}

fn everything() -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(32.0, 24.0))
}

#[test]
fn engine_picture_and_interface_shapes_share_one_frame() {
    let mut painter = painter();
    let font = TextureId::Managed(0);
    let mut white = delta(font, None, [4, 4], Color32::WHITE);
    painter.upload(&white).unwrap();
    white.clear();
    // «Кадр видео» — обычная текстура движка, зарегистрированная без копирования.
    let video = gpu()
        .upload_texture(
            Purpose::Picture,
            Size::new(1, 1),
            Format::Rgba8,
            &[0, 0, 255, 255],
            4,
        )
        .unwrap();
    let video = painter.register(video);
    let half = Rect::from_min_size(Pos2::ZERO, Vec2::new(16.0, 24.0));
    let jobs = [
        quad(video, everything(), everything(), Color32::WHITE),
        // Полупрозрачный белый поверх видео, но только в левой половине.
        quad(font, everything(), half, Color32::from_white_alpha(128)),
    ];
    let pixels = draw(&painter, &jobs);
    let near = |found: [u8; 3], wanted: [u8; 3]| {
        assert!(
            found.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 1),
            "{found:?} вместо {wanted:?}"
        );
    };
    near(pixels.at(0.25, 0.5), [128, 128, 255]);
    near(pixels.at(0.75, 0.5), [0, 0, 255]);
    // Граница обрезки стоит ровно на 32-м пикселе из 64.
    near(pixels.at(31.5 / 64.0, 0.5), [128, 128, 255]);
    near(pixels.at(32.5 / 64.0, 0.5), [0, 0, 255]);
}

#[test]
fn part_of_a_texture_can_change_and_unknown_one_is_an_error() {
    let mut painter = painter();
    let font = TextureId::Managed(0);
    let part = |color| delta(font, Some([2, 0]), [2, 4], color);
    let mut early = part(Color32::GREEN);
    let refused = painter.upload(&early).unwrap_err();
    assert!(refused.to_string().contains("незнакомой"), "{refused}");
    early.clear();
    for mut change in [
        delta(font, None, [4, 4], Color32::RED),
        part(Color32::GREEN),
    ] {
        painter.upload(&change).unwrap();
        change.clear();
    }
    let jobs = [quad(font, everything(), everything(), Color32::WHITE)];
    let pixels = draw(&painter, &jobs);
    assert_eq!(pixels.at(0.2, 0.5), [255, 0, 0]);
    assert_eq!(pixels.at(0.8, 0.5), [0, 255, 0]);
}

#[test]
fn empty_frame_and_forgotten_texture_leave_the_background() {
    let mut painter = painter();
    assert_eq!(draw(&painter, &[]).at(0.5, 0.5), [0, 0, 0]);
    let picture = gpu()
        .upload_texture(
            Purpose::Picture,
            Size::new(1, 1),
            Format::Rgba8,
            &[255; 4],
            4,
        )
        .unwrap();
    let id = painter.register(picture);
    let jobs = [quad(id, everything(), everything(), Color32::WHITE)];
    assert_eq!(draw(&painter, &jobs).at(0.5, 0.5), [255; 3]);
    painter.free(id);
    assert_eq!(draw(&painter, &jobs).at(0.5, 0.5), [0, 0, 0]);
}

#[test]
fn clip_area_outside_the_screen_is_cut_to_it() {
    let far = Rect::from_min_max(pos2(-10.0, -10.0), pos2(500.0, 10.3));
    let area = scissor(far, SCREEN);
    assert_eq!((area.x, area.y, area.width, area.height), (0, 0, 64, 21));
    let beyond = Rect::from_min_max(pos2(100.0, 0.0), pos2(200.0, 10.0));
    assert_eq!(scissor(beyond, SCREEN).width, 0);
}
