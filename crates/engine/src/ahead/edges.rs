//! Края кадров из соседних: картинку, у которой убирают тряску, с ними приближают меньше.
use crate::{model::project::Project, shelves::edges_folder, steady_making::SteadyAsk};
use media_engine::{
    proxies::UsedFootage,
    steady::{EdgePart, Filmed},
};

/// Куски краёв, которых просят клипы этого монтажа, по порядку. Диска не касается.
///
/// `seen` — какие файлы видны и где: об остальных не спрашивают. Соседние куски ролика просят общий отрезок, и нужен он весь: без любого куска краёв картинку приблизят сильнее.
pub fn needed_by(document: &Project, seen: &[UsedFootage]) -> Vec<EdgePart> {
    // Вместе с краями: застывший кадр — отрезок без длины.
    let is_seen = |filmed: &Filmed| {
        seen.iter().any(|used| {
            used.source == filmed.source
                && used.range.start <= filmed.span.end
                && filmed.span.start <= used.range.end
        })
    };
    let asks = SteadyAsk::all_of(document).into_iter();
    let fills = asks.filter_map(|ask| ask.need.fill).filter(is_seen);
    let mut parts: Vec<EdgePart> = Vec::new();
    for part in fills.flat_map(|filmed| EdgePart::covering(&filmed)) {
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    parts
}

/// Лежит ли кусок в кеше. Ходит на диск.
pub fn is_ready(part: &EdgePart) -> bool {
    part.is_on(&edges_folder())
}
