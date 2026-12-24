"""Эталон сети, которая видит глубину: официальная программа Depth Anything 3 на процессоре.

    python reference.py <папка Depth-Anything-3> tiny <папка для файлов>
    python reference.py <папка Depth-Anything-3> real <куда положить answer.safetensors> <папка с config.json и model.safetensors>

`tiny` собирает крошечную модель со случайными весами и пишет `model.safetensors` вместе с ответами: эти файлы
лежат в тестах. `real` берёт настоящие веса, в файл идут только ответы. Кадр рисует формула, такая же есть в
`src/relief/tests.rs`. Наклон исходная программа не считает: здесь он найден по её глубине отдельно от шейдера,
методом наименьших квадратов.

Нужны torch, safetensors, einops, addict, omegaconf. Код и веса — ByteDance, Apache-2.0.
"""
import json
import sys
import types

import torch
from safetensors.torch import load_file, save_file

REACH = 3


def program(root):
    """Гауссианы и склейка кадров нам не нужны, а просят полсотни пакетов."""
    sys.path.insert(0, root + "/src")
    for name in ("gsplat", "e3nn", "e3nn.o3", "evo"):
        sys.modules.setdefault(name, types.ModuleType(name))
    if not hasattr(torch.jit, "script"):  # в новом torch его нет
        torch.jit.script = lambda function, *rest, **named: function
    from depth_anything_3.cfg import create_object
    return create_object


def picture(width, height):
    """Волнистая картинка; у сети на входе уже нужный ей размер."""
    x = (torch.arange(width, dtype=torch.float64) + 0.5) / width
    y = (torch.arange(height, dtype=torch.float64) + 0.5) / height
    y, x = torch.meshgrid(y, x, indexing="ij")
    waves = [torch.sin(9 * x + 5 * y), torch.cos(7 * y - 3 * x), torch.sin(11 * x * y + 1)]
    image = (torch.stack(waves) * 0.4 + 0.5).float()
    mean, std = [torch.tensor(v).view(3, 1, 1) for v in ([0.485, 0.456, 0.406], [0.229, 0.224, 0.225])]
    return (image - mean) / std


def tiny(root):
    program(root)
    from depth_anything_3.model.cam_dec import CameraDec
    from depth_anything_3.model.da3 import DepthAnything3Net
    from depth_anything_3.model.dinov2.dinov2 import DinoV2
    from depth_anything_3.model.dinov2.vision_transformer import DinoVisionTransformer
    from depth_anything_3.model.dualdpt import DualDPT

    torch.manual_seed(7)
    ways = dict(alt_start=1, qknorm_start=1, rope_start=1, cat_token=True)
    eye = DinoV2("vits", [1, 3, 5, 7], **ways)
    eye.pretrained = DinoVisionTransformer(
        img_size=5 * 14, patch_size=14, embed_dim=128, depth=8, num_heads=2, mlp_ratio=0.5, **ways)
    head = DualDPT(256, output_dim=2, features=32, out_channels=[16, 16, 32, 32])
    model = DepthAnything3Net(eye, head, cam_dec=CameraDec(256), cam_enc=torch.nn.Identity()).eval()
    with torch.no_grad():
        for name, weight in model.named_parameters():
            if name.endswith("fc_fov.0.bias"):
                weight.fill_(0.9)
            elif weight.dim() > 1:
                weight.normal_(0, 0.5 / weight[0].numel() ** 0.5)
            elif "gamma" in name:
                weight.uniform_(0.3, 0.9)
            else:
                weight.normal_(0.3 if "norm" in name else 0, 0.1)
        model.half().float()
    return model


def tilt(depth, focal):
    """Плоскость по соседям каждой точки: решаем 1/z = a·x + b·y + c в лучах камеры."""
    tall, wide = depth.shape
    near = torch.nn.functional.pad((1 / depth)[None, None], [REACH] * 4, mode="replicate")[0, 0]
    windows = near.unfold(0, 2 * REACH + 1, 1).unfold(1, 2 * REACH + 1, 1).flatten(2)
    step = torch.arange(-REACH, REACH + 1, dtype=torch.float64) / wide / focal
    y, x = [side.flatten() for side in torch.meshgrid(step, step, indexing="ij")]
    a, b, middle = torch.linalg.lstsq(torch.stack([x, y, torch.ones_like(x)], 1), windows.flatten(0, 1).T).solution
    rays = [((torch.arange(side, dtype=torch.float64) + 0.5 - side / 2) / wide / focal) for side in (tall, wide)]
    v, u = [side.flatten() for side in torch.meshgrid(*rays, indexing="ij")]
    normal = -torch.stack([a, b, middle - a * u - b * v], 1)
    place = torch.stack([u, v, torch.ones_like(u)], 1) * depth.flatten()[:, None]
    return normal / normal.norm(dim=1, keepdim=True), place


def answers(model, across, down):
    with torch.inference_mode():
        out = model(picture(across * 14, down * 14)[None, None])
    depth = out["depth"].squeeze().double()
    normal, place = tilt(depth, out["intrinsics"][0, 0, 0, 0].double() / depth.shape[1])
    sure = (out["depth_conf"].squeeze() - 1 > 1e-4).float()
    return {name: numbers.float().flatten().contiguous() for name, numbers in
            (("normal", normal), ("points", place), ("mask", sure))}


def needed(name):
    """Лучи камеры рисует вторая голова, а чужие камеры читает `cam_enc`: нам они не нужны."""
    return "_aux" not in name and "cam_enc" not in name


def main():
    root, kind, target = sys.argv[1:4]
    if kind == "tiny":
        model = tiny(root)
        weights = {f"model.{name}": weight.half().contiguous() for name, weight in model.state_dict().items() if needed(name)}
        save_file(weights, f"{target}/model.safetensors")
        save_file(answers(model, 4, 3), f"{target}/answer.safetensors")
        return
    create, folder = program(root), sys.argv[4]
    from omegaconf import OmegaConf
    model = create(OmegaConf.create(json.load(open(folder + "/config.json"))["config"])).eval()
    weights = {name.removeprefix("model."): weight for name, weight in load_file(folder + "/model.safetensors").items()}
    missing, _ = model.load_state_dict(weights, strict=False)
    assert all("_aux" in name for name in missing), missing
    save_file(answers(model, 35, 20), target)


main()
