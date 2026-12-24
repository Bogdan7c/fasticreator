"""Эталон сети, которая рисует мягкий край: исходная программа ViTMatte (transformers) на процессоре.

    python reference.py tiny <папка для файлов>
    python reference.py real <куда положить answer.safetensors> <папка модели с Hugging Face>

`tiny` собирает крошечную модель со случайными весами и пишет `model.safetensors` вместе с ответом: эти файлы
лежат в тестах. `real` берёт настоящие веса, в файл идёт только ответ.
Кусок кадра и подсказку рисует формула, такая же есть в `src/matte/tests.rs`.

Нужны torch, transformers и safetensors.
"""
import sys

import torch
from safetensors.torch import save_file
from transformers import VitDetConfig, VitMatteConfig, VitMatteForImageMatting


def picture(side):
    """Волны от −1 до 1 и подсказка: круг предмета, вокруг него неизвестное кольцо."""
    line = (torch.arange(side, dtype=torch.float64) + 0.5) / side
    y, x = torch.meshgrid(line, line, indexing="ij")
    waves = [torch.sin(9 * x + 5 * y), torch.cos(7 * y - 3 * x), torch.sin(11 * x * y + 1)]
    far = torch.hypot(x - 0.45, y - 0.55)
    hint = torch.where(far < 0.2, 1.0, torch.where(far < 0.4, 0.5, 0.0))
    return torch.stack([wave * 0.8 for wave in waves] + [hint]).float()[None]


def tiny():
    """Два слоя: первый смотрит окошками, которые не делят кадр нацело, второй — на весь кадр."""
    torch.manual_seed(11)
    body = VitDetConfig(
        hidden_size=128, num_hidden_layers=2, num_attention_heads=2, mlp_ratio=1, image_size=80,
        num_channels=4, window_size=3, window_block_indices=[0], residual_block_indices=[1],
        use_relative_position_embeddings=True, pretrain_image_size=48, out_features=["stage2"])
    config = VitMatteConfig(backbone_config=body, hidden_size=128, convstream_hidden_sizes=[8, 12, 16],
                            fusion_hidden_sizes=[24, 16, 12, 8])
    model = VitMatteForImageMatting(config).eval()
    with torch.no_grad():
        for name, weight in model.named_parameters():
            if weight.dim() > 1:
                weight.normal_(0, 0.7 / weight[0].numel() ** 0.5)
            else:
                weight.normal_(0.8 if "norm" in name or "convs.1" in name else 0, 0.1)
        # Иначе ответ почти ровный, и промах в нём не заметен.
        model.decoder.matting_head.matting_convs[3].weight *= 25
        for name, weight in model.named_buffers():
            if "running_var" in name:
                weight.uniform_(0.5, 1.5)
            elif "running_mean" in name:
                weight.normal_(0, 0.1)
        # Середина ответа встаёт на половину.
        last = model.decoder.matting_head.matting_convs[3]
        middle = torch.logit(model(pixel_values=picture(80)).alphas.double()).median()
        last.bias -= middle.float()
        model.half().float()
    return model


def main():
    kind, target = sys.argv[1:3]
    if kind == "tiny":
        model = tiny()
        weights = {name: weight.half().contiguous().clone() for name, weight in model.state_dict().items()
                   if weight.is_floating_point()}
        save_file(weights, f"{target}/model.safetensors")
        side, target = 80, f"{target}/answer.safetensors"
    else:
        model, side = VitMatteForImageMatting.from_pretrained(sys.argv[3]).eval(), 512
    with torch.inference_mode():
        alphas = model(pixel_values=picture(side)).alphas
    print(kind, side, "от", alphas.min().item(), "до", alphas.max().item(), "разброс", alphas.std().item())
    save_file({"share": alphas.flatten().contiguous()}, target)


main()
