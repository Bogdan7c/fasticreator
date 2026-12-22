//! Таблицы цвета .cube. Файл читается один раз и живёт в видеопамяти лентой срезов.
use crate::{
    error::{EngineError, Result},
    gpu::GpuContext,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Стороны таблиц: меньше двух точек нет смысла, больше 65 не выпускает никто.
const SIDE_RANGE: std::ops::RangeInclusive<u32> = 2..=65;

#[derive(Clone)]
pub(super) struct LutTexture {
    pub(super) texture: wgpu::Texture,
    pub(super) side: u32,
}

/// Прочитанные таблицы. Негодный файл тоже помнится: иначе он разбирался бы заново на каждом
/// кадре. Пропавший — нет: диск могли просто ещё не подключить.
#[derive(Default)]
pub(super) struct LutCache(HashMap<PathBuf, Result<LutTexture>>);

impl LutCache {
    pub(super) fn load(&mut self, gpu: &GpuContext, path: &Path) -> Result<LutTexture> {
        if let Some(table) = self.0.get(path) {
            return table.clone();
        }
        let table = read_cube(path).map(|(side, colors)| LutTexture {
            texture: upload(gpu, side, &colors),
            side,
        });
        if !matches!(table, Err(EngineError::SourceMissing(_))) {
            self.0.insert(path.to_owned(), table.clone());
        }
        table
    }
}

/// Проверяет, что таблицу из файла можно применить. Видеокарта для этого не нужна.
pub fn check_lut_file(path: &Path) -> Result<()> {
    read_cube(path).map(|_| ())
}

fn read_cube(path: &Path) -> Result<(u32, Vec<[f32; 3]>)> {
    let bytes = std::fs::read(path).map_err(|error| EngineError::open(path, error))?;
    // Название таблицы бывает в старой кодировке: на сами числа это не влияет.
    let text = String::from_utf8_lossy(&bytes);
    parse_cube(&text).map_err(|reason| EngineError::open(path, reason))
}

/// Разбирает трёхмерную таблицу. Порядок в файле: быстрее всего меняется красный.
fn parse_cube(text: &str) -> std::result::Result<(u32, Vec<[f32; 3]>), String> {
    let mut side = None;
    let mut colors = Vec::new();
    for line in text.lines().map(str::trim) {
        if let Some(value) = line.strip_prefix("LUT_3D_SIZE") {
            let parsed: u32 = value
                .trim()
                .parse()
                .map_err(|_| format!("непонятный размер таблицы: {value}"))?;
            if !SIDE_RANGE.contains(&parsed) {
                return Err(format!("размер таблицы {parsed} не поддерживается"));
            }
            side = Some(parsed);
        } else if line.starts_with("LUT_1D_SIZE") {
            return Err("одномерные таблицы не поддерживаются".into());
        } else if line.starts_with(|first: char| first.is_ascii_digit() || "+-.".contains(first)) {
            let values: Vec<f32> = line
                .split_whitespace()
                .map(str::parse)
                .collect::<std::result::Result<_, _>>()
                .map_err(|_| format!("непонятная строка таблицы: {line}"))?;
            let [red, green, blue] = values[..] else {
                return Err(format!("в строке таблицы не три числа: {line}"));
            };
            colors.push([red, green, blue]);
        }
    }
    let side = side.ok_or("в файле нет LUT_3D_SIZE")?;
    let expected = side.pow(3) as usize;
    if colors.len() != expected {
        return Err(format!(
            "в таблице {} цветов вместо {expected}",
            colors.len()
        ));
    }
    Ok((side, colors))
}

fn upload(gpu: &GpuContext, side: u32, colors: &[[f32; 3]]) -> wgpu::Texture {
    // Лента: ширина — все срезы по синему подряд, высота — зелёный.
    let mut pixels = vec![[0u16; 4]; colors.len()];
    for (index, color) in colors.iter().enumerate() {
        let index = index as u32;
        let (red, green, blue) = (index % side, index / side % side, index / (side * side));
        let target = (green * side * side + blue * side + red) as usize;
        let channel = |value: f32| (value.clamp(0.0, 1.0) * 65535.0).round() as u16;
        pixels[target] = [
            channel(color[0]),
            channel(color[1]),
            channel(color[2]),
            u16::MAX,
        ];
    }
    let size = wgpu::Extent3d {
        width: side * side,
        height: side,
        depth_or_array_layers: 1,
    };
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("color lookup table"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&pixels),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.width * 8), // 4 канала по 2 байта
            rows_per_image: None,
        },
        size,
    );
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_file_is_validated_and_keeps_order() {
        let text = "TITLE \"x\"\n# comment\nLUT_3D_SIZE 2\nDOMAIN_MIN 0 0 0\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n";
        let (side, colors) = parse_cube(text).unwrap();
        assert_eq!((side, colors.len()), (2, 8));
        assert_eq!(colors[1], [1.0, 0.0, 0.0]);
        assert!(parse_cube("LUT_3D_SIZE 2\n0 0 0\n").is_err());
        assert!(parse_cube("LUT_3D_SIZE 500\n").is_err());
        assert!(parse_cube("0 0 0\n").is_err());
    }
}
