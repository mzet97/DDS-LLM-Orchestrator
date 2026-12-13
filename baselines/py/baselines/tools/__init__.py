"""Ferramentas de materializacao da carga real da campanha.

- make_sandbox: copia do repositorio os artefatos citados pelos casos reais
  para uma raiz de sandbox (somente leitura) com manifesto.
- make_tools_file: faz tools/list num servidor MCP e escreve o --tools-file
  do agente Rust.
"""

__all__ = ["make_sandbox", "make_tools_file"]
