//! Мастерская: из описания графа — готовый к звуку граф. Работает там, где можно ждать: собирает шейдеры и
//! пробует чужие узлы. Поток звука получает уже проверенное.
use super::{
    failure::{FaultReason, GraphFailure, NodeFault},
    report::{GraphMeter, GraphReport, declare_labels},
    settings::GraphSettings,
    trial::{NodeTrial, try_node},
};
use gpu::{BufferUse, ComputePipeline, ComputeSpec, Gpu, GpuError};
use sound::{
    CheckedGraph, Graph, Id, Node, Score,
    shader::{PassShader, Reach, carrying_shader},
};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// Общая для всех графов: видеокарта, настройки и память о том, какие чужие узлы уже проверены.
pub struct SoundWorkshop {
    /// `None` — граф считает процессор.
    gpu: Option<Gpu>,
    settings: GraphSettings,
    /// Чужие узлы, которые прошли пробу на этой видеокарте.
    proven: Mutex<Vec<(Node, NodeTrial)>>,
}

impl SoundWorkshop {
    pub fn on_card(gpu: Gpu, settings: GraphSettings) -> Self {
        Self {
            gpu: Some(gpu),
            settings: settings.within_reason(),
            proven: Mutex::default(),
        }
    }

    /// Без видеокарты: годятся только узлы с процессорным эталоном.
    pub fn on_processor(settings: GraphSettings) -> Self {
        Self {
            gpu: None,
            settings: settings.within_reason(),
            proven: Mutex::default(),
        }
    }

    pub fn settings(&self) -> &GraphSettings {
        &self.settings
    }

    /// Проверяет граф и собирает его шейдеры. Чужие узлы, которых мастерская ещё не видела, сначала проходят
    /// пробу. Потоку звука и окну звать это нельзя: сборка бывает долгой.
    pub fn prepare(&self, graph: &Graph) -> Result<PreparedGraph, GraphFailure> {
        declare_labels();
        let checked = Arc::new(graph.check()?);
        let mut passes = Vec::new();
        let mut carrier = None;
        match &self.gpu {
            Some(gpu) => {
                for step in checked.steps() {
                    self.prove(&step.node)?;
                }
                passes = compile_passes(gpu, &checked, &self.settings)?;
                carrier = Some(compile_carrier(gpu)?);
            }
            None => {
                let mut steps = checked.steps().iter();
                if let Some(step) = steps.find(|step| !step.node.has_reference()) {
                    return Err(GraphFailure::NeedsCard(step.key));
                }
            }
        }
        let card = self.gpu.clone().zip(carrier);
        let card = card.map(|(gpu, carrier)| Card {
            gpu,
            passes,
            carrier,
        });
        Ok(PreparedGraph::from_parts(
            graph.clone(),
            checked,
            card,
            self.settings,
        ))
    }

    /// Пробует узел, если он чужой и ещё не проверен. Ответ на тот же узел запоминается.
    pub fn prove(&self, node: &Node) -> Result<NodeTrial, GraphFailure> {
        let Some(gpu) = self.gpu.as_ref().filter(|_| node.is_foreign()) else {
            return Ok(NodeTrial::default());
        };
        let known = self
            .proven()
            .iter()
            .find(|(known, _)| known == node)
            .map(|(_, trial)| *trial);
        if let Some(trial) = known {
            return Ok(trial);
        }
        let trial = try_node(gpu, node, &self.settings)?;
        self.proven().push((node.clone(), trial));
        Ok(trial)
    }

    fn proven(&self) -> MutexGuard<'_, Vec<(Node, NodeTrial)>> {
        // Список только пополняется целыми записями: паника соседа его не портит.
        self.proven.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Граф, готовый звучать: проверен, шейдеры собраны. Копия дешёвая, и играть её могут сразу плеер и экспорт:
/// память звука у каждого своя.
#[derive(Clone)]
pub struct PreparedGraph(Arc<Inner>);

struct Inner {
    graph: Graph,
    checked: Arc<CheckedGraph>,
    card: Option<Card>,
    settings: GraphSettings,
    meter: GraphMeter,
}

/// Собранные шейдеры и видеокарта, для которой они собраны.
pub(super) struct Card {
    pub(super) gpu: Gpu,
    pub(super) passes: Vec<Pass>,
    /// Перекладывает звук на краях графа.
    pub(super) carrier: ComputePipeline,
}

pub(super) struct Pass {
    pub(super) shader: PassShader,
    pub(super) pipeline: ComputePipeline,
}

impl PreparedGraph {
    pub(super) fn from_parts(
        graph: Graph,
        checked: Arc<CheckedGraph>,
        card: Option<Card>,
        settings: GraphSettings,
    ) -> Self {
        Self(Arc::new(Inner {
            graph,
            checked,
            card,
            settings,
            meter: GraphMeter::default(),
        }))
    }

    pub(super) fn same_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Описание, из которого граф собран.
    pub fn graph(&self) -> &Graph {
        &self.0.graph
    }

    pub(super) fn checked(&self) -> &Arc<CheckedGraph> {
        &self.0.checked
    }

    pub(super) fn card(&self) -> Option<&Card> {
        self.0.card.as_ref()
    }

    pub fn settings(&self) -> &GraphSettings {
        &self.0.settings
    }

    pub(super) fn meter(&self) -> &GraphMeter {
        &self.0.meter
    }

    /// Как граф звучал до сих пор: спрашивать может кто угодно и сколько угодно раз.
    pub fn report(&self) -> GraphReport {
        self.0.meter.report()
    }

    /// Звучит ли граф на дорожке без клипов.
    pub fn sounds_by_itself(&self) -> bool {
        self.0.checked.sounds_by_itself()
    }
}

impl std::fmt::Debug for PreparedGraph {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let keys: Vec<_> = self.0.checked.steps().iter().map(|step| step.key).collect();
        formatter.debug_tuple("PreparedGraph").field(&keys).finish()
    }
}

/// Граф на дорожке, клипе или слое: что считать и как меняются ручки. Копия дешёвая.
///
/// Ручку повернули — меняется только партитура: шейдеры и память звука остаются, хвост не обрывается.
#[derive(Clone, Debug)]
pub struct TrackGraph {
    graph: PreparedGraph,
    score: Arc<Score>,
}

/// Равны графы, которые звучат одинаково и одной и той же сборкой.
impl PartialEq for TrackGraph {
    fn eq(&self, other: &Self) -> bool {
        self.graph.same_as(&other.graph)
            && (Arc::ptr_eq(&self.score, &other.score) || self.score == other.score)
    }
}

impl TrackGraph {
    /// Отказывает, если партитура говорит о том, чего в графе нет.
    pub fn new(graph: PreparedGraph, score: Score) -> Result<Self, GraphFailure> {
        score.check(graph.graph())?;
        Ok(Self {
            graph,
            score: Arc::new(score),
        })
    }

    pub fn graph(&self) -> &PreparedGraph {
        &self.graph
    }

    pub fn score(&self) -> &Score {
        &self.score
    }
}

pub(super) fn compile_passes(
    gpu: &Gpu,
    graph: &CheckedGraph,
    settings: &GraphSettings,
) -> Result<Vec<Pass>, GraphFailure> {
    let groups = graph.passes(settings.passes).into_iter();
    groups
        .map(|nodes| compile_pass(gpu, graph, &nodes))
        .collect()
}

fn compile_pass(gpu: &Gpu, graph: &CheckedGraph, nodes: &[usize]) -> Result<Pass, GraphFailure> {
    // Пустых проходов не бывает; проход зовут по узлу, который отдаёт звук наружу.
    let root = nodes.last().copied().unwrap_or_default();
    let node = graph.steps()[root].node.id();
    let fault = |reason: FaultReason| GraphFailure::Node(NodeFault { node, reason });
    let shader = PassShader::assemble(graph, nodes).map_err(|refusal| fault(refusal.into()))?;
    let spec = ComputeSpec {
        label: &shader.label,
        wgsl: &shader.wgsl,
        entry: PassShader::ENTRY,
    };
    // За край буфера чужому коду не попасть, что бы там ни было написано.
    let has_foreign = nodes
        .iter()
        .any(|place| graph.steps()[*place].node.is_foreign());
    let compiled = if has_foreign {
        gpu.create_guarded_compute_pipeline(&spec)
    } else {
        gpu.create_compute_pipeline(&spec)
    };
    let pipeline = compiled.map_err(|error| match error {
        GpuError::Shader { fault: told, .. } => fault(FaultReason::Compile {
            line: told.line,
            summary: told.summary,
            report: told.report,
        }),
        other => other.into(),
    })?;
    check_ports(&shader, &pipeline).map_err(|told| fault(FaultReason::Ports(told)))?;
    Ok(Pass { shader, pipeline })
}

/// Сверяет то, что прочитано из собранного шейдера, с тем, что в него заложено.
fn check_ports(shader: &PassShader, pipeline: &ComputePipeline) -> Result<(), String> {
    let interface = pipeline.interface();
    let expected: Vec<BufferUse> = shader
        .bindings
        .iter()
        .map(|binding| match binding.reach() {
            Reach::Reads => BufferUse::Reads,
            Reach::Writes => BufferUse::Writes,
        })
        .collect();
    let is_alone = interface.textures == 0 && interface.parameter_bytes == 0;
    if interface.buffers == expected && is_alone {
        return Ok(());
    }
    Err(format!(
        "expected buffers {expected:?}, found {:?}, textures {}, parameters {} bytes",
        interface.buffers, interface.textures, interface.parameter_bytes
    ))
}

pub(super) fn compile_carrier(gpu: &Gpu) -> gpu::Result<ComputePipeline> {
    gpu.create_compute_pipeline(&ComputeSpec {
        label: "carry",
        wgsl: &carrying_shader(),
        entry: PassShader::ENTRY,
    })
}

/// Последняя рабочая версия каждого узла из папок.
///
/// Новую версию сначала пробуют. Сломанная не принимается и ничего не портит: граф собирается с прежней.
#[derive(Default)]
pub struct NodeShelf {
    nodes: Vec<Node>,
}

impl NodeShelf {
    /// Предлагает узел. Принятый заменяет прежний с тем же именем; отказ оставляет всё как было.
    pub fn offer(
        &mut self,
        workshop: &SoundWorkshop,
        node: Node,
    ) -> Result<NodeTrial, GraphFailure> {
        let trial = workshop.prove(&node)?;
        match self.nodes.iter_mut().find(|known| known.id() == node.id()) {
            Some(known) => *known = node,
            None => self.nodes.push(node),
        }
        Ok(trial)
    }

    pub fn node(&self, id: Id) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id() == id)
    }
}
