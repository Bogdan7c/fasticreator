//! Общая память потоков одной группы.
//!
//! Группа бывает разложена по нескольким вычислительным блокам, а у каждого блока свой кэш. Поток, который дождался
//! остальных у `storageBarrier()`, без пометки «согласованный» на буфере прочтёт из своего кэша старое: на Radeon так
//! ломались группы больше двух волн. По правилам WGSL барьера достаточно, поэтому пометку ставим сами.
use naga::{
    AddressSpace, Barrier, Block, Handle, MemoryDecorations, Module, Statement, StorageAccess,
};

/// Помечает буферы, в которые вычисление `entry` пишет, если его потоки ждут друг друга посреди работы. Остальным пометка
/// не нужна: она запрещает быстрый кэш.
pub(crate) fn keep_storage_coherent(module: &mut Module, entry: &str) {
    let own = module.entry_points.iter().find(|known| known.name == entry);
    if !own.is_some_and(|own| waits(module, &own.function.body)) {
        return;
    }
    let shared: Vec<Handle<_>> = module
        .global_variables
        .iter()
        .filter(|(_, variable)| {
            matches!(variable.space, AddressSpace::Storage { access } if access.contains(StorageAccess::STORE))
        })
        .map(|(handle, _)| handle)
        .collect();
    for handle in shared {
        module
            .global_variables
            .get_mut(handle)
            .memory_decorations
            .insert(MemoryDecorations::COHERENT);
    }
}

/// Ждут ли потоки друг друга ради буферов здесь или в том, что отсюда зовут.
fn waits(module: &Module, block: &Block) -> bool {
    block.iter().any(|statement| match statement {
        Statement::ControlBarrier(barrier) | Statement::MemoryBarrier(barrier) => {
            barrier.contains(Barrier::STORAGE)
        }
        Statement::Block(inner) => waits(module, inner),
        Statement::If { accept, reject, .. } => waits(module, accept) || waits(module, reject),
        Statement::Switch { cases, .. } => cases.iter().any(|case| waits(module, &case.body)),
        Statement::Loop {
            body, continuing, ..
        } => waits(module, body) || waits(module, continuing),
        Statement::Call { function, .. } => waits(module, &module.functions[*function].body),
        _ => false,
    })
}
