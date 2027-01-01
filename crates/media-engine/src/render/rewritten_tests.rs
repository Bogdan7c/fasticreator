//! Файл переписали под прежним именем, а читатель прежнего ещё открыт: следующий же кадр показывает новый.
use super::*;
use crate::{test_support::*, timeline::*};
use std::path::{Path, PathBuf};

/// Монтаж из одного файла, содержимое которого стоит под этим номером.
fn film(path: &Path, content: u64) -> Timeline {
    let segment = segment(path.to_owned(), 0.0);
    let own = clip(1, VisualContent::Media(segment), VisualStyle::default());
    Timeline {
        contents: FileContents::of([(path.to_owned(), content)]),
        ..timeline(vec![vec![own]])
    }
}

/// На месте красного файла с этим именем оказывается синий.
fn turns_blue(name: &str, [red, blue]: [PathBuf; 2]) {
    const RED: [u8; 3] = [255, 0, 0];
    let folder = format!("fcut-rewritten-{}-{name}", std::process::id());
    let folder = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::copy(red, &path).unwrap();
    let mut renderer = FrameRenderer::new(gpu(), RenderPace::Offline);
    let mut color_at = |montage: &Timeline, at: f64| {
        let frame = renderer.render(montage, seconds(at), CANVAS).unwrap();
        assert_eq!(frame.issues, vec![], "{name}");
        read_pixels(&frame).at(0.25, 0.25)
    };
    assert_color(color_at(&film(&path, 1), 0.5), RED);
    replace_file(&path, &blue);
    // Пока о перемене не сказали, открытый файл читают дальше: посреди показа его не меняют.
    assert_color(color_at(&film(&path, 1), 0.6), RED);
    assert_color(color_at(&film(&path, 2), 0.7), [0, 0, 255]);
    std::fs::remove_dir_all(folder).unwrap();
}

fn filmed(color: &str, codec: &str, extension: &str) -> PathBuf {
    media(
        &format!("{color}.{extension}"),
        &format!("-f lavfi -i color={color}:s=640x360:r=30:d=2 {codec}"),
    )
}

/// Картинку разбирает процессор, поэтому проверить это можно и без видеоблока.
#[test]
fn a_rewritten_picture_is_shown_at_once() {
    turns_blue("still.png", [solid("ff0000"), solid("0000ff")]);
}

/// Здесь читатель держит файл открытым между кадрами.
#[test]
fn a_rewritten_film_is_shown_at_once() {
    let codec = "-c:v libx264 -pix_fmt yuv420p";
    let films = ["red", "blue"].map(|color| filmed(color, codec, "mp4"));
    turns_blue("film.mp4", films);
}

/// То же с роликом, который видеокарте не по силам.
#[test]
fn a_rewritten_film_read_by_the_processor_is_shown_at_once() {
    let codec = "-c:v ffv1 -g 30 -color_range tv -colorspace bt709";
    let films = ["red", "blue"].map(|color| filmed(color, codec, "mkv"));
    turns_blue("film.mkv", films);
}
