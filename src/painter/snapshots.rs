//! Снимки интерфейса для проверок: тот же рисовальщик, что у окна, но без окна.
use super::{Finish, Painter, Screen};
use egui_kittest::{LazyRenderer, TestRenderer};
use gpu::{Format, Purpose, Size};
use media_engine::test_support::{gpu, read_texture};

struct SnapshotRenderer(Painter);

/// Рисовальщик для `Harness::builder().renderer(…)`. Видеокарта понадобится только при первом
/// снимке: проверки поведения без снимков обходятся без неё.
pub(crate) fn renderer() -> LazyRenderer {
    LazyRenderer::new(|| {
        let painter = Painter::new(gpu(), Format::Rgba8, Finish::Repeatable);
        SnapshotRenderer(painter.expect("шейдер интерфейса должен собираться"))
    })
}

impl TestRenderer for SnapshotRenderer {
    fn handle_delta(&mut self, delta: &mut egui::TexturesDelta) {
        self.0
            .upload(delta)
            .expect("текстуры egui должны загрузиться");
        for id in &delta.free {
            self.0.free(*id);
        }
        delta.clear();
    }

    fn render(
        &mut self,
        context: &egui::Context,
        output: &egui::FullOutput,
    ) -> Result<image::RgbaImage, String> {
        let pixels_per_point = context.pixels_per_point();
        let size = context.content_rect().size() * pixels_per_point;
        let pixels = Size::new(size.x.round() as u32, size.y.round() as u32);
        let jobs = context.tessellate(output.shapes.clone(), pixels_per_point);
        let screen = Screen {
            pixels,
            pixels_per_point,
        };
        let picture = self
            .draw(&jobs, screen)
            .map_err(|error| error.to_string())?;
        image::RgbaImage::from_raw(pixels.width, pixels.height, read_texture(&picture).tight())
            .ok_or_else(|| "размер снимка не сошёлся".to_owned())
    }
}

impl SnapshotRenderer {
    fn draw(&self, jobs: &[egui::ClippedPrimitive], screen: Screen) -> gpu::Result<gpu::Texture> {
        let gpu = gpu();
        let picture = gpu.create_texture(Purpose::Interface, screen.pixels, Format::Rgba8)?;
        let geometry = self.0.prepare(jobs)?;
        let mut recorder = gpu.recorder()?;
        let transparent = [0.0; 4];
        self.0.paint(
            &mut recorder,
            &picture,
            transparent,
            jobs,
            &geometry,
            screen,
        )?;
        recorder.submit()?;
        Ok(picture)
    }
}
