"""Эталон сети, которая держит предмет: официальная программа EdgeTAM на процессоре.

    python reference.py <папка EdgeTAM> tiny reference.safetensors
    python reference.py <папка EdgeTAM> real <куда положить эталон настоящей модели>

`tiny` собирает крошечную модель со случайными весами и пишет веса вместе с ответами: этот файл
лежит в тестах. `real` берёт настоящие веса (`checkpoints/edgetam.pt`), в файл идут только ответы.
Кадры рисует формула, такая же есть в `src/follow/tests.rs`.

Нужны torch, timm==1.0.15, safetensors, hydra-core, iopath. Код EdgeTAM — Meta, Apache-2.0.
"""
import math
import re
import sys

import torch
from safetensors.torch import save_file

FRAMES = 9
BOX = (0.25, 0.30, 0.60, 0.70)
POINT = (0.42, 0.50)
# Поправка к ней: лишнее место на краю круга.
EXTRA = (0.33, 0.44)
# Готовая форма: стороны прямоугольника из целых клеток.
GIVEN = (0.25, 0.3125, 0.59375, 0.6875)


def picture(side, frame):
    """Круг едет по волнистому фону."""
    line = (torch.arange(side, dtype=torch.float64) + 0.5) / side
    y, x = torch.meshgrid(line, line, indexing="ij")
    waves = torch.stack([
        torch.sin(9 * x + 5 * y),
        torch.cos(7 * y - 3 * x),
        torch.sin(11 * x * y + 1),
    ])
    away = ((x - 0.42 - 0.03 * frame) ** 2 + (y - 0.5) ** 2).sqrt()
    inside = (away < 0.17).double()
    circle = torch.stack([1.5 + 0 * x, -1.0 + 0.8 * torch.sin(40 * x), 0.3 + 0 * x])
    return (waves * (1 - inside) + circle * inside).float()[None]


def build(root, tiny):
    sys.path.insert(0, root)
    import timm.models
    import yaml
    from hydra.utils import instantiate

    import sam2.modeling.backbones.timm as backbone

    original = timm.models.create_model

    def create(name, **options):
        options["pretrained"] = False
        if tiny:
            options.update(embed_dim=(8, 16, 24, 32), depth=(2, 1, 2, 1))
        return original(name, **options)

    backbone.create_model = create
    config = yaml.safe_load(open(f"{root}/sam2/configs/edgetam.yaml"))["model"]
    config["binarize_mask_from_pts_for_mem_enc"] = True
    config["sam_mask_decoder_extra_args"] = {
        "dynamic_multimask_via_stability": True,
        "dynamic_multimask_stability_delta": 0.05,
        "dynamic_multimask_stability_thresh": 0.98,
    }
    # «1e-6» без точки YAML считает строкой.
    layer = config["memory_encoder"]["fuser"]["layer"]
    layer["layer_scale_init_value"] = float(layer["layer_scale_init_value"])
    if tiny:
        width, memory = 64, 16
        config["image_size"] = 128
        neck = config["image_encoder"]["neck"]
        neck["d_model"] = width
        neck["backbone_channel_list"] = [32, 24, 16, 8]
        neck["position_encoding"]["num_pos_feats"] = width
        attention = config["memory_attention"]
        attention["d_model"] = attention["layer"]["d_model"] = width
        attention["layer"]["dim_feedforward"] = 128
        own, back = attention["layer"]["self_attention"], attention["layer"]["cross_attention"]
        own.update(feat_sizes=[8, 8], embedding_dim=width)
        back.update(q_sizes=[8, 8], k_sizes=[2, 2], embedding_dim=width, kv_in_dim=memory)
        encoder = config["memory_encoder"]
        encoder.update(out_dim=memory, in_dim=width)
        encoder["position_encoding"]["num_pos_feats"] = memory
        encoder["mask_downsampler"]["embed_dim"] = width
        encoder["fuser"]["layer"].update(dim=width, layer_scale_init_value=0.3)
        squeezer = config["spatial_perceiver"]
        squeezer.update(dim=memory, dim_head=memory, num_latents=16, num_latents_2d=4)
        squeezer["position_encoding"]["num_pos_feats"] = memory
    torch.manual_seed(1)
    model = instantiate(config, _recursive_=True)
    if tiny:
        shake(model)
    else:
        file = torch.load(f"{root}/checkpoints/edgetam.pt", map_location="cpu", weights_only=True)
        model.load_state_dict(file["model"])
    return model.eval()


def shake(model):
    """Случайные веса без особых случаев: у новой сети часть чисел ровно ноль или единица."""
    for name, numbers in model.state_dict().items():
        if not numbers.is_floating_point():
            continue
        if name.endswith("running_var"):
            numbers.uniform_(0.5, 2.0)
        elif name.endswith("running_mean"):
            numbers.normal_(0, 0.2)
        elif ".bn." in name:
            numbers.add_(torch.randn_like(numbers) * 0.2)
            if name.endswith("weight"):
                numbers.clamp_(min=0.3)
        elif numbers.ndim == 1:
            numbers.add_(torch.randn_like(numbers) * 0.1)
        elif any(part in name for part in ("embed", "_token.", "_tokens.", "tpos", "no_")):
            numbers.normal_(0, 0.5)


def published(name):
    """Имя веса в файле с Hugging Face."""
    rules = [
        (r"^image_encoder\.trunk\.body\.", "vision_encoder.backbone.timm_model."),
        (r"^image_encoder\.neck\.convs\.(\d)\.conv\.", r"vision_encoder.neck.convs.\1."),
        (r"^sam_mask_decoder\.", "mask_decoder."),
        (r"^sam_prompt_encoder\.pe_layer\.positional_encoding_gaussian_matrix",
         "shared_image_embedding.positional_embedding"),
        (r"^sam_prompt_encoder\.mask_downscaling\.0\.", "prompt_encoder.mask_embed.conv1."),
        (r"^sam_prompt_encoder\.mask_downscaling\.1\.", "prompt_encoder.mask_embed.layer_norm1."),
        (r"^sam_prompt_encoder\.mask_downscaling\.3\.", "prompt_encoder.mask_embed.conv2."),
        (r"^sam_prompt_encoder\.mask_downscaling\.4\.", "prompt_encoder.mask_embed.layer_norm2."),
        (r"^sam_prompt_encoder\.mask_downscaling\.6\.", "prompt_encoder.mask_embed.conv3."),
        (r"^sam_prompt_encoder\.", "prompt_encoder."),
        (r"^obj_ptr_proj\.", "object_pointer_proj."),
        (r"^maskmem_tpos_enc", "memory_temporal_positional_encoding"),
        (r"^no_mem_embed", "no_memory_embedding"),
        (r"^no_obj_ptr", "no_object_pointer"),
        (r"output_upscaling\.0\.", "upscale_conv1."),
        (r"output_upscaling\.1\.", "upscale_layer_norm."),
        (r"output_upscaling\.3\.", "upscale_conv2."),
        (r"norm_final_attn\.", "layer_norm_final_attn."),
        (r"^memory_attention\.norm\.", "memory_attention.layer_norm."),
        (r"\.linear1\.", ".mlp.up_proj."),
        (r"\.linear2\.", ".mlp.down_proj."),
        (r"\.out_proj\.", ".o_proj."),
        (r"^memory_encoder\.o_proj\.", "memory_encoder.projection."),
        (r"^memory_encoder\.pix_feat_proj\.", "memory_encoder.feature_projection."),
        (r"fuser\.layers\.(\d)\.dwconv\.", r"memory_fuser.layers.\1.depthwise_conv."),
        (r"fuser\.layers\.(\d)\.norm\.", r"memory_fuser.layers.\1.layer_norm."),
        (r"fuser\.layers\.(\d)\.pwconv", r"memory_fuser.layers.\1.pointwise_conv"),
        (r"fuser\.layers\.(\d)\.gamma", r"memory_fuser.layers.\1.scale"),
        (r"^spatial_perceiver\.latents$", "spatial_perceiver.latents_1d"),
        (r"^spatial_perceiver\.norm\.", "spatial_perceiver.layer_norm."),
    ]
    for pattern, replacement in rules:
        name = re.sub(pattern, replacement, name)
    if name.startswith("memory_encoder.mask_downsampler.encoder."):
        number, rest = name.split("encoder.")[-1].split(".")
        number = int(number)
        if number == 12:
            return f"memory_encoder.mask_downsampler.final_conv.{rest}"
        kind = "layer_norm" if number % 3 else "conv"
        return f"memory_encoder.mask_downsampler.layers.{number // 3}.{kind}.{rest}"
    if name.startswith("spatial_perceiver.layers."):
        name = re.sub(r"\.self_attn\.norm\.", ".layer_norm_self.", name)
        name = re.sub(r"\.attn\.norm_latents\.", ".layer_norm_latents.", name)
        name = re.sub(r"\.attn\.norm_x\.", ".layer_norm_input.", name)
        name = re.sub(r"\.self_attn\.", ".self_attention.", name)
        name = re.sub(r"\.attn\.", ".cross_attention.", name)
        name = name.replace(".to_out.", ".o_proj.").replace(".to_q.", ".q_proj.")
        name = re.sub(r"\.(self_)?ff\.", lambda m: f".{m[1] or ''}mlp.", name)
        for number, part in [("0", "layer_norm"), ("1", "up_proj"), ("3", "down_proj")]:
            name = re.sub(rf"(mlp)\.{number}\.", rf"\1.{part}.", name)
        return name
    name = re.sub(r"^(m.*\.layers\.\d)\.norm(\d)", r"\1.layer_norm\2", name)
    # У многослойных голов первый и последний слои названы отдельно.
    if match := re.match(r"(.*transformer\.layers\.\d\.mlp)\.layers\.(\d)\.(.*)", name):
        return f"{match[1]}.{['proj_in', 'proj_out'][int(match[2])]}.{match[3]}"
    if match := re.match(r"(.*(?:_head|mlps\.\d|pointer_proj))\.layers\.(\d)\.(.*)", name):
        return f"{match[1]}.{['proj_in', 'layers.0', 'proj_out'][int(match[2])]}.{match[3]}"
    return name


def weights(model):
    given = model.state_dict()
    points = [f"sam_prompt_encoder.point_embeddings.{kind}.weight" for kind in range(4)]
    result = {"prompt_encoder.point_embed.weight": torch.cat([given[name] for name in points])}
    for name, numbers in given.items():
        if name in points or name.endswith("num_batches_tracked"):
            continue
        name = published(name)
        if name.endswith("to_kv.weight"):
            for part, half in zip("kv", numbers.chunk(2)):
                result[name.replace("to_kv", f"{part}_proj")] = half.contiguous().clone()
        else:
            result[name] = numbers.contiguous().clone()
    return result


def cutouts(model, features, sizes):
    """Все ответы на вопрос, что под точкой, как их считает SAM2ImagePredictor. И поправка: вторая точка вместе
    с первым из этих ответов, как её передаёт SAM2VideoPredictor."""
    picture = [f[:, 0].T.reshape(1, -1, *size) for f, size in zip(features, sizes)]
    coarse = picture[-1] + model.no_mem_embed.reshape(1, -1, 1, 1)

    def ask(places, labels, previous):
        # Программа сама прибавляет к точке половину пикселя.
        points = torch.tensor([places]) * model.image_size
        sparse, dense = model.sam_prompt_encoder(
            points=(points, torch.tensor([labels])), boxes=None, masks=previous)
        shapes, qualities, _, _ = model.sam_mask_decoder(
            image_embeddings=coarse, image_pe=model.sam_prompt_encoder.get_dense_pe(),
            sparse_prompt_embeddings=sparse, dense_prompt_embeddings=dense,
            multimask_output=previous is None, repeat_image=False,
            high_res_features=picture[:-1])
        return shapes, qualities

    shapes, qualities = ask([POINT], [1], None)
    corrected, _ = ask([POINT, EXTRA], [1, 0], shapes[:, :1].clamp(-32, 32))
    return {
        "test.cutouts": shapes[0].flatten(1),
        "test.qualities": qualities[0],
        "test.corrected": corrected[0, 0],
    }


@torch.inference_mode()
def answers(model):
    """Прогон по кадрам: рамка на первом, дальше сеть ищет сама."""
    side = model.image_size
    result, outputs = {}, {"cond_frame_outputs": {}, "non_cond_frame_outputs": {}}
    for frame in range(FRAMES):
        seen = model.forward_image(picture(side, frame))
        _, features, places, sizes = model._prepare_backbone_features(seen)
        points = None
        if frame == 0:
            corners = torch.tensor(BOX).reshape(1, 2, 2) * side
            points = {"point_coords": corners, "point_labels": torch.tensor([[2, 3]])}
            for name, feature in zip(["fine", "middle", "coarse"], features):
                result[f"test.{name}"] = feature[:, 0]
            result.update(cutouts(model, features, sizes))
        out = model.track_step(
            frame_idx=frame,
            is_init_cond_frame=frame == 0,
            current_vision_feats=features,
            current_vision_pos_embeds=places,
            feat_sizes=sizes,
            point_inputs=points,
            mask_inputs=None,
            output_dict=outputs,
            num_frames=1000,
        )
        kind = "cond_frame_outputs" if frame == 0 else "non_cond_frame_outputs"
        outputs[kind][frame] = out
        result[f"test.shape.{frame}"] = out["pred_masks"][0, 0]
        result[f"test.pointer.{frame}"] = out["obj_ptr"][0]
        result[f"test.presence.{frame}"] = out["object_score_logits"][0]
        result[f"test.memory.{frame}"] = out["maskmem_features"][0]
        inside = (out["pred_masks"] > 0).float().mean()
        print(frame, "видно", float(out["object_score_logits"]), "доля", float(inside))
    return result


@torch.inference_mode()
def told(model):
    """Человек дал форму целиком: квадрат из целых клеток. Дальше сеть ведёт его сама."""
    side = model.image_size
    line = torch.arange(side) // 4 * 4 / side
    y, x = torch.meshgrid(line, line, indexing="ij")
    left, top, right, bottom = GIVEN
    mask = ((x >= left) & (x < right) & (y >= top) & (y < bottom)).float()[None, None]
    result, outputs = {}, {"cond_frame_outputs": {}, "non_cond_frame_outputs": {}}
    for frame in range(3):
        seen = model.forward_image(picture(side, frame))
        _, features, places, sizes = model._prepare_backbone_features(seen)
        out = model.track_step(
            frame_idx=frame, is_init_cond_frame=frame == 0, current_vision_feats=features,
            current_vision_pos_embeds=places, feat_sizes=sizes, point_inputs=None,
            mask_inputs=mask if frame == 0 else None, output_dict=outputs, num_frames=1000)
        kind = "cond_frame_outputs" if frame == 0 else "non_cond_frame_outputs"
        outputs[kind][frame] = out
        result[f"test.given.shape.{frame}"] = out["pred_masks"][0, 0]
        result[f"test.given.pointer.{frame}"] = out["obj_ptr"][0]
        result[f"test.given.memory.{frame}"] = out["maskmem_features"][0]
    return result


def main():
    root, kind, path = sys.argv[1:]
    model = build(root, kind == "tiny")
    result = answers(model)
    result.update(told(model))
    if kind == "tiny":
        result.update(weights(model))
    else:
        from safetensors.torch import load_file

        # Файл, который скачивает программа, обязан держать те же числа.
        known = load_file(f"{root}/../hf/model.safetensors")
        for name, numbers in weights(model).items():
            if name in known:
                assert torch.equal(known[name], numbers), name
            else:
                print("лишний вес", name)
    halves = {name: numbers.contiguous().clone().half() for name, numbers in result.items()}
    save_file(halves, path)


main()
