"""Эталон сети, которая видит рельеф: официальная программа MoGe-2 на процессоре.

    python reference.py <папка MoGe> tiny <папка для файлов>
    python reference.py <папка MoGe> real <куда положить answer.safetensors> <model.pt>

`tiny` собирает крошечную модель со случайными весами и пишет `model.pt` вместе с ответами: эти
файлы лежат в тестах. `real` берёт настоящие веса, в файл идут только ответы.
Кадр рисует формула, такая же есть в `src/relief/tests.rs`.

Нужны torch, safetensors, huggingface_hub и utils3d из требований MoGe. Код MoGe — Microsoft, MIT.
"""
import sys

import torch
from safetensors.torch import save_file

STACK = dict(res_block_in_norm="none", res_block_hidden_norm="none",
             resamplers=["conv_transpose", "conv_transpose", "conv_transpose", "bilinear"],
             num_res_blocks=[0, 1, 1, 1, 0])


def picture(width, height):
    """Волнистая картинка; у сети на входе уже нужный ей размер."""
    x = (torch.arange(width, dtype=torch.float64) + 0.5) / width
    y = (torch.arange(height, dtype=torch.float64) + 0.5) / height
    y, x = torch.meshgrid(y, x, indexing="ij")
    waves = [torch.sin(9 * x + 5 * y), torch.cos(7 * y - 3 * x), torch.sin(11 * x * y + 1)]
    return (torch.stack(waves) * 0.4 + 0.5).float()[None]


def tiny(root):
    sys.path.insert(0, root)
    import moge.model.modules.dinov2.hub.backbones as hub
    from moge.model.modules.dinov2.models.vision_transformer import DinoVisionTransformer
    from moge.model.v2 import MoGeModel

    torch.manual_seed(7)
    hub.dinov2_vits14 = lambda pretrained=False: DinoVisionTransformer(
        img_size=5 * 14, patch_size=14, embed_dim=128, depth=2, num_heads=2, mlp_ratio=1,
        init_values=1.0, block_chunks=0, interpolate_antialias=False, interpolate_offset=0.1)
    levels = [64, 32, 16, 8, 8]
    config = dict(
        encoder=dict(backbone="dinov2_vits14", intermediate_layers=[0, 1], dim_out=64),
        neck=dict(dim_in=[66, 2, 2, 2, 2], dim_out=None, dim_res_blocks=levels, **STACK),
        remap_output="exp", num_tokens_range=[12, 12])
    for head, outputs in (("points_head", 3), ("normal_head", 3), ("mask_head", 1)):
        config[head] = dict(dim_in=levels, dim_out=[None] * 4 + [outputs], dim_res_blocks=levels, **STACK)
    model = MoGeModel(**config).eval()
    with torch.no_grad():
        for name, weight in model.named_parameters():
            if weight.dim() > 1:
                weight.normal_(0, 0.5 / weight[0].numel() ** 0.5)
            elif "gamma" in name:
                weight.uniform_(0.3, 0.9)
            else:
                weight.normal_(0.3 if "norm" in name else 0, 0.1)
        model.half().float()
    return config, model


def answers(model, across, down):
    """Каждая вторая точка подробной картинки: ровно то, что считает наша сеть."""
    import torch.nn.functional as F
    image = picture(across * 14, down * 14)
    wide, tall = across * 16, down * 16
    # Сеть растягивает ответ до размера кадра; без этого нужны точки как есть.
    stretch = F.interpolate
    F.interpolate = lambda x, size=None, *a, **k: (
        x if tuple(x.shape[-2:]) == (tall, wide) else stretch(x, size, *a, **k))
    with torch.inference_mode():
        out = model(image, across * down)
    F.interpolate = stretch
    keep = lambda x: x[0, ::2, ::2].contiguous()
    return {"normal": keep(out["normal"]).flatten(), "points": keep(out["points"]).flatten(),
            "mask": keep(out["mask"]).flatten()}


def main():
    root, kind, target = sys.argv[1:4]
    if kind == "tiny":
        config, model = tiny(root)
        weights = {name: weight.half() for name, weight in model.state_dict().items()}
        torch.save({"model_config": config, "model": weights}, f"{target}/model.pt")
        save_file(answers(model, 4, 3), f"{target}/answer.safetensors")
        return
    sys.path.insert(0, root)
    from moge.model.v2 import MoGeModel
    model = MoGeModel.from_pretrained(sys.argv[4]).eval()
    save_file(answers(model, 80, 45), target)


main()
