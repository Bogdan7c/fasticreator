//! Стрелки в пространстве: x вправо, y вниз, z от камеры.
pub(super) type Vector = [f64; 3];

pub(super) fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `a + b * share`.
pub(super) fn plus(a: Vector, b: Vector, share: f64) -> Vector {
    [0, 1, 2].map(|axis| a[axis] + b[axis] * share)
}

/// Стрелка той же стороны длиной один. `None` — у стрелки нет стороны.
pub(super) fn unit(a: Vector) -> Option<Vector> {
    let length = dot(a, a).sqrt();
    (length.is_finite() && length > 1e-9).then(|| a.map(|side| side / length))
}

/// Плоскость: точка на ней и стрелка поперёк неё.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Plane {
    pub(super) at: Vector,
    pub(super) normal: Vector,
}

impl Plane {
    /// Насколько точка отстоит от плоскости.
    pub(super) fn away(&self, place: Vector) -> f64 {
        dot(plus(place, self.at, -1.0), self.normal).abs()
    }

    /// Две стрелки вдоль плоскости, под прямым углом друг к другу. Первая по возможности
    /// горизонтальна.
    pub(super) fn sides(&self) -> [Vector; 2] {
        // Ровно вниз или вверх смотрит только пол под камерой: там годится любая сторона.
        let across = unit(cross([0.0, 1.0, 0.0], self.normal)).unwrap_or([1.0, 0.0, 0.0]);
        [across, cross(self.normal, across)]
    }
}
