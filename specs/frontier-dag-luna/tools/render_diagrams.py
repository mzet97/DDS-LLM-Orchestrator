#!/usr/bin/env python3
"""Renderiza os diagramas Mermaid de um .md em JPG.

Uso:
    python render_diagrams.py <arquivo.md> <pasta-de-saida>

Os blocos ```mermaid são extraídos na ordem em que aparecem, o título da
seção anterior vira o nome do arquivo e o PNG é convertido para JPG com fundo
branco (o PNG do Mermaid tem fundo transparente; JPG não).

Renderização: serviço público https://mermaid.ink (o conteúdo dos diagramas é
o mesmo que já está versionado no repositório). Para renderizar offline, use
`npx @mermaid-js/mermaid-cli` no lugar deste script.
"""

from __future__ import annotations

import base64
import io
import re
import sys
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

from PIL import Image

SLUGS = [
    "01-admissao-workflow",
    "02-execucao-no",
    "03-workflow-abc",
    "04-braco-dds-piloto",
    "05-recuperacao-timeout",
    "06-plan-only-aprovacao",
]


def extract_blocks(md: str) -> list[str]:
    return re.findall(r"```mermaid\n(.*?)```", md, re.S)


def slug(text: str) -> str:
    norm = unicodedata.normalize("NFKD", text).encode("ascii", "ignore").decode()
    return re.sub(r"[^a-z0-9]+", "-", norm.lower()).strip("-")


def render(code: str, width: int = 1600) -> bytes:
    """Devolve os bytes da imagem. O /img/ do mermaid.ink já responde JPEG;
    `scale` é rejeitado (HTTP 400) — o tamanho se ajusta por `width`.

    Se o `width` for recusado, repete sem parâmetro (resolução padrão).
    """
    b64 = base64.b64encode(code.encode("utf-8")).decode("ascii")
    base = f"https://mermaid.ink/img/{urllib.parse.quote(b64, safe='')}"
    last: Exception | None = None
    for url in (f"{base}?width={width}", base):
        req = urllib.request.Request(url, headers={"User-Agent": "tese-render-diagrams/1.0"})
        try:
            with urllib.request.urlopen(req, timeout=90) as resp:
                return resp.read()
        except urllib.error.HTTPError as exc:  # 400 costuma ser erro de sintaxe do diagrama
            body = exc.read()[:300].decode("utf-8", "replace")
            last = exc
            print(f"  {url.split('?')[0][-12:]} -> HTTP {exc.code}: {body}")
    raise RuntimeError(f"mermaid.ink recusou o diagrama: {last}")


def to_jpg(raw: bytes, out: Path) -> tuple[int, int]:
    img = Image.open(io.BytesIO(raw))
    if img.mode in ("RGBA", "LA", "P"):
        bg = Image.new("RGB", img.size, (255, 255, 255))
        rgba = img.convert("RGBA")
        bg.paste(rgba, mask=rgba.split()[-1])
        img = bg
    else:
        img = img.convert("RGB")
    img.save(out, "JPEG", quality=92, optimize=True)
    return img.size


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__)
        return 2
    src, outdir = Path(sys.argv[1]), Path(sys.argv[2])
    outdir.mkdir(parents=True, exist_ok=True)

    blocks = extract_blocks(src.read_text(encoding="utf-8"))
    if not blocks:
        print("nenhum bloco mermaid encontrado")
        return 1

    for i, code in enumerate(blocks):
        name = SLUGS[i] if i < len(SLUGS) else f"{i + 1:02d}-diagrama"
        mmd = outdir / f"{name}.mmd"
        mmd.write_text(code, encoding="utf-8")
        try:
            raw = render(code)
        except Exception as exc:  # noqa: BLE001 — relatório por diagrama
            print(f"{name}: FALHOU ({exc})")
            continue
        size = to_jpg(raw, outdir / f"{name}.jpg")
        print(f"{name}.jpg {size[0]}x{size[1]}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
