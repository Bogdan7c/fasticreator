//! Решить, где предмет: метки предмета и точки кадра по очереди смотрят друг на друга.
use super::{places::directed, silhouette::POINTS_IN_NUMBER, sizes::Sizes};
use crate::{
    attention::{Gaze, Openness},
    error::Result,
    kernel::Kernel,
    layers::{Activation, number},
    network::{Binding, Element, Network, NetworkBuilder, Operation, Shape, TensorId},
    transformer::{Attention, PICTURE_EPSILON},
    weights::Weights,
};
use gpu::Gpu;
use std::sync::Arc;

/// Точек в подсказке: два угла рамки и пустая.
pub(super) const POINTS: u32 = 3;
/// Чисел у точки: столбец и строка в долях кадра, вид и пустое.
pub(super) const POINT: u32 = 4;
/// Сколько ответов сеть предлагает: первый — на ясный вопрос, остальные — на расплывчатый.
const ANSWERS: u32 = 4;
/// Метки сети перед точками подсказки: «видно ли», «насколько уверена» и по одной на ответ.
const MARKS: u32 = 2 + ANSWERS;
const HEADS: u32 = 8;
const TOKENS: u32 = MARKS + POINTS;
/// Чисел в решении; порядок — в `choose.wgsl`.
pub(super) const VERDICT: u32 = 5;
const DECODER: &str = "mask_decoder";

pub(super) struct Decide {
    pub(super) network: Arc<Network>,
    /// Мелкие признаки кадра вместе со всем, что помнится.
    pub(super) recalled: TensorId,
    pub(super) fine: TensorId,
    pub(super) middle: TensorId,
    pub(super) points: TensorId,
    /// Расплывчат ли вопрос (0 или 1) и сколько меток вместе с точками.
    pub(super) rules: TensorId,
    /// Предмет: насколько каждая точка ему принадлежит. Больше нуля — принадлежит.
    pub(super) shape: TensorId,
    /// Она же битами.
    pub(super) silhouette: TensorId,
    /// Приметы предмета: их сеть запомнит.
    pub(super) pointer: TensorId,
    pub(super) verdict: TensorId,
}

impl Decide {
    pub(super) fn build(gpu: &Gpu, weights: &Weights<'_>, sizes: Sizes) -> Result<Self> {
        let mut network = NetworkBuilder::new("follow.decide", 1);
        let input = |network: &mut NetworkBuilder<'_>, places, channels| {
            network.tensor(Shape { places, channels })
        };
        let width = sizes.width;
        let coarse = sizes.coarse();
        let recalled = input(&mut network, coarse.places(), width);
        let middle = input(&mut network, coarse.doubled().places(), width / 4);
        let fine = input(&mut network, sizes.fine().places(), width / 8);
        let points = input(&mut network, POINTS, POINT);
        let rules = network.tensor(Shape::flat(2));

        let tokens = tokens(&mut network, weights, points, width)?;
        let (tokens, picture) = discuss(&mut network, weights, tokens, recalled, rules, sizes)?;
        let picture = enlarge(&mut network, weights, picture, [middle, fine], sizes)?;
        let answers = compose(&mut network, weights, tokens, picture, sizes)?;
        let verdict = choose(&mut network, weights, tokens, answers, rules, sizes)?;
        let shape = pick_shape(&mut network, answers, verdict, sizes);
        let silhouette = pack(&mut network, shape);
        let pointer = pick_pointer(&mut network, weights, tokens, verdict, width)?;
        Ok(Self {
            network: Arc::new(network.finish(gpu)?),
            recalled,
            fine,
            middle,
            points,
            rules,
            shape,
            silhouette,
            pointer,
            verdict,
        })
    }

    /// Сколько меток открыто, если в подсказке столько точек.
    pub(super) const fn open_tokens(points: u32) -> u32 {
        MARKS + points
    }
}

/// Метки сети и точки подсказки.
fn tokens(
    network: &mut NetworkBuilder<'_>,
    weights: &Weights<'_>,
    points: TensorId,
    width: u32,
) -> Result<TensorId> {
    let table = |name: &str| weights.floats::<2>(name).map(|(_, numbers)| numbers);
    let mut marks = table("mask_decoder.obj_score_token.weight")?;
    marks.extend(table("mask_decoder.iou_token.weight")?);
    marks.extend(table("mask_decoder.mask_tokens.weight")?);
    // Виды точек по порядку: пустая, лишнее, нужное, левый верхний угол, правый нижний.
    let mut kinds = table("prompt_encoder.not_a_point_embed.weight")?;
    kinds.extend(table("prompt_encoder.point_embed.weight")?);
    let directions = table("shared_image_embedding.positional_embedding")?;
    let sizes = [marks.len(), kinds.len(), directions.len()];
    let row = width as usize;
    if sizes != [MARKS as usize * row, 5 * row, row] {
        return Err(network.error(format!("метки не того размера: {sizes:?}")));
    }
    let [marks, kinds, directions] = [marks, kinds, directions].map(|table| network.table(&table));
    let output = network.tensor(Shape {
        places: TOKENS,
        channels: width,
    });
    let count = TOKENS * width;
    network.operation(Operation {
        label: "follow.tokens".into(),
        body: include_str!("shaders/tokens.wgsl"),
        constants: vec![
            ("WIDTH", number(width)),
            ("MARKS", number(MARKS)),
            ("POINT", number(POINT)),
            ("COUNT", number(count)),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("points", Element::Float, points),
            Binding::constant("marks", Element::Float, marks),
            Binding::constant("kinds", Element::Float, kinds),
            Binding::constant("directions", Element::Float, directions),
            Binding::writes("result", output),
        ],
        groups: count.div_ceil(64),
    });
    Ok(output)
}

/// Несколько кругов взаимного внимания. Отдаёт метки и точки кадра после них.
fn discuss<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    tokens: TensorId,
    recalled: TensorId,
    rules: TensorId,
    sizes: Sizes,
) -> Result<(TensorId, TensorId)> {
    let keep = Activation::Keep;
    let name = "shared_image_embedding.positional_embedding";
    let places = directed(sizes.coarse().width, &weights.floats::<2>(name)?.1);
    let nothing = weights
        .floats::<2>("prompt_encoder.no_mask_embed.weight")?
        .1;
    let mut picture = network.add_table("follow.decide.begin", recalled, &nothing)?;
    let mut rows = tokens;
    let part = format!("{DECODER}.transformer");
    let layers = (0..).map(|layer| format!("{part}.layers.{layer}"));
    let layers = layers.take_while(|name| weights.has(&format!("{name}.layer_norm1.weight")));
    // Где точки кадра: к их признакам место прибавляется перед каждым вопросом.
    let place = |network: &mut NetworkBuilder<'w>, label: String, picture| {
        network.add_table(&label, picture, &places)
    };
    for (number, layer) in layers.enumerate() {
        let calm = |network: &mut NetworkBuilder<'w>, part: u32, rows| {
            network.layer_norm(weights, &format!("{layer}.layer_norm{part}"), rows, keep)
        };
        // Метки смотрят друг на друга. В первом слое ответ не прибавляется, а заменяет их.
        let name = format!("{layer}.self_attn");
        let asked = if number == 0 {
            rows
        } else {
            network.add(&format!("{name}.places"), rows, tokens)?
        };
        let answer = Asking {
            name,
            queries: asked,
            keys: asked,
            values: rows,
            rules: Some(rules),
        };
        let answer = answer.build(network, weights)?;
        if number == 0 {
            rows = answer;
        } else {
            rows = network.add(&format!("{layer}.self_attn.join"), rows, answer)?;
        }
        rows = calm(network, 1, rows)?;
        // Метки смотрят на кадр.
        let name = format!("{layer}.cross_attn_token_to_image");
        let asked = network.add(&format!("{name}.places"), rows, tokens)?;
        let placed = place(network, format!("{name}.picture"), picture)?;
        let answer = Asking {
            name: name.clone(),
            queries: asked,
            keys: placed,
            values: picture,
            rules: None,
        };
        let answer = answer.build(network, weights)?;
        rows = network.add(&format!("{name}.join"), rows, answer)?;
        rows = calm(network, 2, rows)?;
        let wide = format!("{layer}.mlp.proj_in");
        let wide = network.dense(weights, &wide, rows, Activation::Relu)?;
        let narrow = network.dense(weights, &format!("{layer}.mlp.proj_out"), wide, keep)?;
        rows = network.add(&format!("{layer}.mlp.join"), rows, narrow)?;
        rows = calm(network, 3, rows)?;
        // Кадр смотрит на метки.
        let name = format!("{layer}.cross_attn_image_to_token");
        let answering = network.add(&format!("{name}.places"), rows, tokens)?;
        let answer = Asking {
            name: name.clone(),
            queries: placed,
            keys: answering,
            values: rows,
            rules: Some(rules),
        };
        let answer = answer.build(network, weights)?;
        picture = network.add(&format!("{name}.join"), picture, answer)?;
        picture = calm(network, 4, picture)?;
    }
    let name = format!("{part}.final_attn_token_to_image");
    let asked = network.add(&format!("{name}.places"), rows, tokens)?;
    let placed = place(network, format!("{name}.picture"), picture)?;
    let answer = Asking {
        name: name.clone(),
        queries: asked,
        keys: placed,
        values: picture,
        rules: None,
    };
    let answer = answer.build(network, weights)?;
    rows = network.add(&format!("{name}.join"), rows, answer)?;
    let calm = format!("{part}.layer_norm_final_attn");
    let rows = network.layer_norm(weights, &calm, rows, keep)?;
    Ok((rows, picture))
}

/// Один вопрос: кто спрашивает, по чему ищет и что получает.
struct Asking {
    name: String,
    queries: TensorId,
    keys: TensorId,
    values: TensorId,
    /// Отвечают метки, и часть из них может быть закрыта.
    rules: Option<TensorId>,
}

impl Asking {
    fn build<'w>(
        self,
        network: &mut NetworkBuilder<'w>,
        weights: &Weights<'w>,
    ) -> Result<TensorId> {
        let name = &self.name;
        let mut part = |part: &str, input| {
            network.dense(weights, &format!("{name}.{part}"), input, Activation::Keep)
        };
        let parts = Attention {
            queries: part("q_proj", self.queries)?,
            keys: part("k_proj", self.keys)?,
            values: part("v_proj", self.values)?,
        };
        let shape = network.shape(parts.queries);
        let gaze = Gaze {
            head: shape.channels / HEADS,
            asking: 0..shape.places,
            answering: network.shape(parts.keys).places,
            open: self.rules.map(|state| Openness {
                state,
                rule: "f32(key) < state[state_start + 1u]".into(),
            }),
        };
        let found = network.tensor(shape);
        network.attend(name, parts, &gaze, found)?;
        network.dense(weights, &format!("{name}.o_proj"), found, Activation::Keep)
    }
}

/// Увеличивает точки кадра вчетверо, подмешивая подробные признаки.
fn enlarge<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    picture: TensorId,
    [middle, fine]: [TensorId; 2],
    sizes: Sizes,
) -> Result<TensorId> {
    let coarse = sizes.coarse();
    let first = format!("{DECODER}.upscale_conv1");
    let packed =
        network.dense_kernel(&first, &spread(weights, &first)?, picture, Activation::Keep)?;
    let near = network.double("follow.larger", (packed, coarse), middle, Activation::Keep)?;
    let calm = format!("{DECODER}.upscale_layer_norm");
    let calm = network.layer_norm_with(weights, &calm, near, PICTURE_EPSILON, Activation::Gelu)?;
    let second = format!("{DECODER}.upscale_conv2");
    let kernel = spread(weights, &second)?;
    let packed = network.dense_kernel(&second, &kernel, calm, Activation::Keep)?;
    let grid = coarse.doubled();
    network.double("follow.largest", (packed, grid), fine, Activation::Gelu)
}

/// Обратная свёртка окном 2 × 2: каждая точка даёт четыре. Это полносвязный слой, у которого
/// вчетверо больше выходов: по набору на каждую из новых точек.
fn spread(weights: &Weights<'_>, name: &str) -> Result<Kernel> {
    let ([inputs, outputs, rows, columns], given) =
        weights.floats::<4>(&format!("{name}.weight"))?;
    let (_, bias) = weights.floats::<1>(&format!("{name}.bias"))?;
    let places = rows * columns;
    let mut weight = vec![0.0; given.len()];
    for (index, value) in given.into_iter().enumerate() {
        let index = index as u32;
        let (place, output) = (index % places, index / places % outputs);
        let input = index / places / outputs;
        weight[((place * outputs + output) * inputs + input) as usize] = value;
    }
    Ok(Kernel {
        outputs: outputs * places,
        inputs,
        side: 1,
        weight,
        bias: bias.repeat(places as usize),
    })
}

/// Все ответы сети: у каждой точки кадра по числу на ответ.
fn compose<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    tokens: TensorId,
    picture: TensorId,
    sizes: Sizes,
) -> Result<TensorId> {
    let marks = network.take("follow.answers.marks", tokens, 2, ANSWERS)?;
    let mut rows = network.flatten(marks);
    // У каждого ответа свои слои; вместе это один слой, где у ответов отдельные каналы.
    for (part, activation) in [
        ("proj_in", Activation::Relu),
        ("layers.0", Activation::Relu),
        ("proj_out", Activation::Keep),
    ] {
        let mut halves = Vec::new();
        let mut bias = Vec::new();
        let mut shape = [ANSWERS, 0, 0];
        for answer in 0..ANSWERS {
            let name = format!("{DECODER}.output_hypernetworks_mlps.{answer}.{part}");
            let kernel = Kernel::dense(weights, &name)?;
            shape = [ANSWERS, kernel.outputs, kernel.inputs];
            halves.extend(kernel.halves());
            bias.extend(kernel.bias);
        }
        let weight = network.constant(halves.into());
        let bias = network.table(&bias);
        let label = format!("{DECODER}.output_hypernetworks_mlps.{part}");
        rows = network.linear_by(&label, rows, (weight, shape), bias, activation)?;
    }
    let places = sizes.fine().places();
    let channels = network.shape(picture).channels;
    let answers = network.tensor(Shape {
        places,
        channels: ANSWERS,
    });
    network.operation(Operation {
        label: "follow.answers".into(),
        body: include_str!("shaders/answers.wgsl"),
        constants: vec![
            ("LANES", number(channels / 4)),
            ("ANSWERS", number(ANSWERS)),
            ("COUNT", number(places)),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("picture", Element::Float4, picture),
            Binding::reads("rules", Element::Float4, rows),
            Binding::writes("result", answers),
        ],
        groups: places.div_ceil(64),
    });
    Ok(answers)
}

/// Выбирает ответ и решает, видно ли предмет.
fn choose<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    tokens: TensorId,
    answers: TensorId,
    rules: TensorId,
    sizes: Sizes,
) -> Result<TensorId> {
    let mut judge = |head: &str, token: u32, last: Activation| -> Result<TensorId> {
        let name = format!("{DECODER}.{head}");
        let mut rows = network.take(&format!("{name}.token"), tokens, token, 1)?;
        for (part, activation) in [
            ("proj_in", Activation::Relu),
            ("layers.0", Activation::Relu),
            ("proj_out", last),
        ] {
            rows = network.dense(weights, &format!("{name}.{part}"), rows, activation)?;
        }
        Ok(rows)
    };
    let presence = judge("pred_obj_score_head", 0, Activation::Keep)?;
    let quality = judge("iou_prediction_head", 1, Activation::Sigmoid)?;
    let grid = sizes.fine();
    let lines = network.tensor(Shape {
        places: grid.height,
        channels: 2,
    });
    network.operation(Operation {
        label: "follow.lines".into(),
        body: include_str!("shaders/lines.wgsl"),
        constants: vec![("WIDTH", number(grid.width)), ("ANSWERS", number(ANSWERS))],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("answers", Element::Float, answers),
            Binding::writes("result", lines),
        ],
        groups: grid.height,
    });
    let verdict = network.tensor(Shape::flat(VERDICT));
    network.operation(Operation {
        label: "follow.choose".into(),
        body: include_str!("shaders/choose.wgsl"),
        constants: vec![("LINES", number(grid.height)), ("ANSWERS", number(ANSWERS))],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("lines", Element::Float2, lines),
            Binding::reads("quality", Element::Float, quality),
            Binding::reads("presence", Element::Float, presence),
            Binding::reads("rules", Element::Float, rules),
            Binding::writes("result", verdict),
        ],
        groups: 1,
    });
    Ok(verdict)
}

/// Выбранный ответ. Невидимому предмету не принадлежит ни одна точка.
fn pick_shape(
    network: &mut NetworkBuilder<'_>,
    answers: TensorId,
    verdict: TensorId,
    sizes: Sizes,
) -> TensorId {
    let places = sizes.fine().places();
    let shape = network.tensor(Shape {
        places,
        channels: 1,
    });
    network.operation(Operation {
        label: "follow.shape".into(),
        body: include_str!("shaders/pick_shape.wgsl"),
        constants: vec![("COUNT", number(places)), ("ANSWERS", number(ANSWERS))],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("answers", Element::Float, answers),
            Binding::reads("verdict", Element::Float, verdict),
            Binding::writes("result", shape),
        ],
        groups: places.div_ceil(64),
    });
    shape
}

/// Предмет битами: в таком виде он уходит на процессор.
fn pack(network: &mut NetworkBuilder<'_>, shape: TensorId) -> TensorId {
    let count = network.shape(shape).width() / POINTS_IN_NUMBER;
    let silhouette = network.tensor(Shape::flat(count));
    network.operation(Operation {
        label: "follow.silhouette".into(),
        body: include_str!("shaders/silhouette.wgsl"),
        constants: vec![
            ("COUNT", number(count)),
            ("POINTS", number(POINTS_IN_NUMBER)),
        ],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("source", Element::Float, shape),
            Binding::writes("result", silhouette),
        ],
        groups: count.div_ceil(64),
    });
    silhouette
}

/// Приметы предмета из метки выбранного ответа.
fn pick_pointer<'w>(
    network: &mut NetworkBuilder<'w>,
    weights: &Weights<'w>,
    tokens: TensorId,
    verdict: TensorId,
    width: u32,
) -> Result<TensorId> {
    let nothing = weights.floats::<2>("no_object_pointer")?.1;
    let nothing = network.table(&nothing);
    let pick = |network: &mut NetworkBuilder<'w>, label: &str, rule: &str, rows| {
        let output = network.tensor(Shape::flat(width));
        network.operation(Operation {
            label: label.into(),
            body: include_str!("shaders/pick_pointer.wgsl"),
            constants: vec![("WIDTH", number(width))],
            helpers: format!("fn picked(channel: u32) -> f32 {{ return {rule}; }}\n"),
            bindings: vec![
                Binding::reads("rows", Element::Float, rows),
                Binding::reads("verdict", Element::Float, verdict),
                Binding::constant("nothing", Element::Float, nothing),
                Binding::writes("result", output),
            ],
            groups: width.div_ceil(64),
        });
        output
    };
    let rule = "rows[rows_start + (2u + u32(verdict[verdict_start + 1u])) * WIDTH + channel]";
    let mut rows = pick(network, "follow.pointer.token", rule, tokens);
    for (part, activation) in [
        ("proj_in", Activation::Relu),
        ("layers.0", Activation::Relu),
        ("proj_out", Activation::Keep),
    ] {
        let name = format!("object_pointer_proj.{part}");
        rows = network.dense(weights, &name, rows, activation)?;
    }
    let rule = "select(nothing[channel], rows[rows_start + channel], \
                verdict[verdict_start + 2u] > 0.5)";
    Ok(pick(network, "follow.pointer", rule, rows))
}
