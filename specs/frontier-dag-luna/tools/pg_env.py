#!/usr/bin/env python3
"""Le um arquivo markdown de credenciais e monta a DSN do PostgreSQL.

Dois modos:

  keys  — imprime apenas os ROTULOS encontrados (nenhum valor), para
          conferir o formato do arquivo com seguranca.
  env   — extrai host/porta/banco/usuario/senha, monta a DSN e grava um
          arquivo de ambiente (modo 600) com MCP_DATABASE_URL. Nenhum valor
          e impresso; so o caminho e o tamanho.

O arquivo de credenciais NUNCA e versionado nem impresso.
"""
from __future__ import annotations

import os
import re
import sys
import urllib.parse

LABELS = {
    "host": ("servidor", "host", "endereco", "endereço", "ip"),
    "port": ("porta", "port"),
    "db": ("banco", "database", "base", "db"),
    "user": ("usuario", "usuário", "user", "login"),
    "password": ("senha", "password", "pass", "pwd"),
}


def _clean(value: str) -> str:
    value = value.strip()
    value = value.strip("`*_ ")
    # remove comentario entre parenteses no fim, comum em markdown
    return value.strip()


def parse(path: str) -> dict[str, str]:
    with open(path, encoding="utf-8", errors="replace") as fh:
        lines = fh.read().splitlines()
    found: dict[str, str] = {}
    for line in lines:
        # "**Rotulo**: valor"  |  "- Rotulo: valor"  |  "Rotulo = valor"
        m = re.match(r"\s*[>*-]?\s*\**\s*([^:*=]{2,40}?)\s*\**\s*[:=]\s*(.+)$", line)
        if not m:
            continue
        label = m.group(1).strip().lower()
        value = _clean(m.group(2))
        if not value:
            continue
        for key, aliases in LABELS.items():
            if key in found:
                continue
            if any(alias == label or alias in label for alias in aliases):
                found[key] = value
    return found


def labels(path: str) -> list[str]:
    out = []
    with open(path, encoding="utf-8", errors="replace") as fh:
        for line in fh.read().splitlines():
            m = re.match(r"\s*[>*-]?\s*\**\s*([^:*=]{2,40}?)\s*\**\s*[:=]", line)
            if m:
                out.append(m.group(1).strip())
    return out


def main() -> int:
    if len(sys.argv) < 3:
        print(__doc__)
        return 2
    mode, path = sys.argv[1], sys.argv[2]
    if mode == "shape":
        # estrutura sem valores: cada sequencia alfanumerica vira o seu tamanho
        with open(path, encoding="utf-8", errors="replace") as fh:
            text = fh.read()
        print(re.sub(r"[A-Za-z0-9]+", lambda m: str(len(m.group())), text))
        return 0
    if mode == "keys":
        print("\n".join(labels(path)))
        return 0
    if mode == "probe":
        # testa as combinacoes (usuario, senha) das tabelas do arquivo e grava
        # a DSN da primeira que conectar, preferindo usuario NAO superusuario.
        import psycopg2  # import local: so o modo probe precisa

        found = parse(path)
        host_raw = found.get("host", "")
        m_ip = re.search(r"\((\d+\.\d+\.\d+\.\d+)\)", host_raw)
        hosts = ([m_ip.group(1)] if m_ip else []) + [host_raw.split("(")[0].strip()]
        port = found.get("port", "5432")
        db_label = found.get("db", "")

        cands: list[tuple[str, str]] = []
        with open(path, encoding="utf-8", errors="replace") as fh:
            for line in fh:
                if not line.strip().startswith("|"):
                    continue
                cells = [
                    c.strip().strip("`").strip("*").strip()
                    for c in line.strip().strip("|").split("|")
                ]
                if len(cells) >= 2 and re.fullmatch(r"[a-z_][a-z0-9_]{1,40}", cells[0]) and cells[1]:
                    cands.append((cells[0], cells[1]))

        results = []
        for user, pwd in cands:
            connected = False
            for host in hosts:
                if not host or connected:
                    continue
                for db in [db_label, "postgres"]:
                    if not db:
                        continue
                    try:
                        conn = psycopg2.connect(
                            host=host, port=port, dbname=db, user=user,
                            password=pwd, connect_timeout=5,
                        )
                    except Exception:
                        continue
                    with conn.cursor() as cur:
                        cur.execute("select usesuper from pg_user where usename = current_user")
                        superuser = bool(cur.fetchone()[0])
                    conn.close()
                    results.append((user, pwd, host, db, superuser))
                    connected = True
                    break

        if not results:
            print(f"nenhuma combinacao conectou (candidatos={len(cands)})")
            return 4
        results.sort(key=lambda r: r[4])  # nao-superusuario primeiro
        user, pwd, host, db, su = results[0]
        if len(sys.argv) < 4:
            print("uso: probe <arquivo> <destino.env>")
            return 2
        dest = sys.argv[3]
        dsn = (
            f"postgresql://{urllib.parse.quote(user, safe='')}:"
            f"{urllib.parse.quote(pwd, safe='')}@{host}:{port}/"
            f"{urllib.parse.quote(db, safe='')}"
        )
        os.makedirs(os.path.dirname(dest) or ".", exist_ok=True)
        fd = os.open(dest, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(fd, "w", encoding="utf-8") as fh:
            fh.write(f"MCP_DATABASE_URL={dsn}\n")
        print(
            f"conectado: host={host} porta={port} banco={db} "
            f"superusuario={su} candidatos={len(cands)} "
            f"(usuario e senha NAO impressos)"
        )
        return 0
    if mode != "env":
        print(__doc__)
        return 2
    if len(sys.argv) < 4:
        print("uso: env <arquivo> <destino.env>")
        return 2
    dest = sys.argv[3]
    found = parse(path)
    missing = [k for k in ("host", "db", "user", "password") if k not in found]
    if missing:
        print(f"faltam campos: {missing}")
        return 3
    host = found["host"]
    port = found.get("port", "5432")
    db = found["db"]
    user = found["user"]
    pwd = found["password"]
    dsn = (
        f"postgresql://{urllib.parse.quote(user, safe='')}:"
        f"{urllib.parse.quote(pwd, safe='')}@{host}:{port}/"
        f"{urllib.parse.quote(db, safe='')}"
    )
    os.makedirs(os.path.dirname(dest) or ".", exist_ok=True)
    fd = os.open(dest, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as fh:
        fh.write(f"MCP_DATABASE_URL={dsn}\n")
    print(f"gravado: {dest} ({os.path.getsize(dest)} bytes, modo 600)")
    print(f"host={host} porta={port} banco={db} (usuario e senha NAO impressos)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
