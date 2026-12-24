//! Поиск лиц заданием общей очереди. Кадр остаётся в видеопамяти, на процессор приходят только числа ответа.
use super::{
    Face,
    model::{FaceModel, MULTIPLE, STRIDES},
    sorting::{read, single},
};
use crate::{
    engine::{Desk, Job, Neural, Step, Ticket, Urgency},
    error::Result,
    picture::Grid,
    retina::{Light, Retina},
    session::{Input, Session},
};
use gpu::{Download, Gpu, Size, Slice, Submission, Texture};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

/// Дольше исправная видеокарта один взгляд не считает.
const PATIENCE: Duration = Duration::from_secs(20);
/// Длинные стороны входа. Сеть знает лица от 10 до 300 точек: на первом взгляде это люди вдали, на втором — лицо во
/// весь кадр. Других величин лиц не бывает, поэтому это не настройка.
const LOOKS: [u32; 2] = [1280, 384];
/// Сеть училась на яркости от нуля до 255.
const LIGHT: Light = Light::up_to(255.0);

/// Ищет лица. Рабочее место одно, поэтому кадры идут по очереди.
pub struct FaceFinder {
    neural: Neural,
    table: Arc<Mutex<Option<Table>>>,
}

impl FaceFinder {
    pub fn new(neural: Neural) -> Self {
        Self {
            neural,
            table: Arc::default(),
        }
    }

    /// Ищет лица в кадре, самые уверенные первыми. Кто меньше `least_sure`, от нуля до единицы, лицом не считается. Не
    /// ждёт; брошенный талон отменяет поиск.
    pub fn find(&self, urgency: Urgency, picture: &Texture, least_sure: f32) -> Ticket<Vec<Face>> {
        let job = Search {
            table: self.table.clone(),
            picture: picture.clone(),
            least_sure,
            look: 0,
            asked: None,
            found: Vec::new(),
        };
        self.neural.run(urgency, job)
    }
}

/// Размеры входа для такого кадра, крупный первым.
fn grids(size: Size) -> Vec<Grid> {
    let longest = size.width.max(size.height).max(1);
    let mut grids: Vec<Grid> = Vec::new();
    for look in LOOKS {
        // Увеличивать мелкий кадр незачем: лиц в нём не прибавится.
        let scale = f64::from(look.min(longest)) / f64::from(longest);
        let side = |side: u32| {
            let count = (f64::from(side) * scale / f64::from(MULTIPLE)).round();
            (count as u32).max(1) * MULTIPLE
        };
        let grid = Grid {
            width: side(size.width),
            height: side(size.height),
        };
        if !grids.contains(&grid) {
            grids.push(grid);
        }
    }
    grids
}

/// Рабочее место под кадры одного размера.
struct Table {
    size: Size,
    looks: Vec<Look>,
}

struct Look {
    grid: Grid,
    retina: Retina,
    model: Arc<FaceModel>,
    session: Session,
}

impl Table {
    fn new(desk: &Desk, size: Size) -> Result<Self> {
        let look = |grid: Grid| {
            let model = desk.model::<FaceModel>(&[grid.width, grid.height])?;
            Ok(Look {
                grid,
                retina: Retina::new(desk.gpu(), "faces", grid, LIGHT)?,
                session: Session::new(desk.gpu(), model.network.clone())?,
                model,
            })
        };
        let looks = grids(size).into_iter().map(look).collect::<Result<_>>()?;
        Ok(Self { size, looks })
    }
}

/// Ответ, который видеокарта ещё дописывает.
struct Asked {
    grid: Grid,
    levels: Vec<Download>,
    submission: Submission,
}

struct Search {
    table: Arc<Mutex<Option<Table>>>,
    picture: Texture,
    least_sure: f32,
    look: usize,
    asked: Option<Asked>,
    found: Vec<Face>,
}

impl Search {
    /// Забирает лица прошлого взгляда.
    fn collect(&mut self, gpu: &Gpu) -> Result<()> {
        let Some(asked) = self.asked.take() else {
            return Ok(());
        };
        for (stride, level) in STRIDES.into_iter().zip(&asked.levels) {
            let bytes = level.read(gpu, asked.submission, PATIENCE)?;
            let cells = asked.grid.shrunk(stride);
            let numbers = bytemuck::cast_slice(bytes);
            let faces = read(numbers, (cells, stride), asked.grid, self.least_sure);
            self.found.extend(faces);
        }
        Ok(())
    }
}

impl Job for Search {
    type Output = Vec<Face>;

    fn step(&mut self, desk: &Desk) -> Result<Step<Vec<Face>>> {
        self.collect(desk.gpu())?;
        // Задания идут по одному, замок свободен; брошенное на полпути следующее перепишет.
        let mut table = self.table.lock().unwrap_or_else(PoisonError::into_inner);
        let table = match &mut *table {
            Some(known) if known.size == self.picture.size() => known,
            other => other.insert(Table::new(desk, self.picture.size())?),
        };
        let count = table.looks.len();
        let Some(look) = table.looks.get_mut(self.look) else {
            return Ok(Step::Done(single(std::mem::take(&mut self.found))));
        };
        let shown = look
            .retina
            .show(desk.gpu(), "Лица: кадр для сети", &self.picture)?;
        let mut computation = desk.gpu().computation()?;
        computation.after(shown);
        let points = Input::Buffer(Slice {
            buffer: look.retina.points(),
            offset: 0,
        });
        let inputs = [(look.model.picture, points)];
        look.session.run(&mut computation, &inputs)?;
        let mut levels = Vec::new();
        for answer in look.model.answers {
            let bytes = look.session.row_bytes(answer);
            levels.push(computation.download(look.session.rows(answer), bytes)?);
        }
        let submission = computation.submit()?;
        self.asked = Some(Asked {
            grid: look.grid,
            levels,
            submission,
        });
        self.look += 1;
        Ok(Step::Working {
            submission,
            progress: self.look as f32 / count as f32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_frame_is_seen_twice_and_a_small_one_is_never_enlarged() {
        let sides = |width, height| -> Vec<_> {
            let grids = grids(Size { width, height });
            grids.iter().map(|grid| [grid.width, grid.height]).collect()
        };
        assert_eq!(sides(3840, 2160), [[1280, 736], [384, 224]]);
        assert_eq!(sides(1080, 1920), [[736, 1280], [224, 384]]);
        assert_eq!(sides(320, 180), [[320, 192]]);
        assert_eq!(sides(5000, 3), [[1280, 32], [384, 32]]);
    }
}
