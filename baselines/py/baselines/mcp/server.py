"""Servidor MCP (stdio) dos baselines — filesystem somente-leitura + banco opcional.

Executar:
    python -m baselines.mcp.server --root <dir>

Contrato (MCP-*):

- as tools de filesystem recebem caminho RELATIVO a raiz: caminho absoluto, "..",
  e symlink que escape a raiz sao recusados; a leitura tem teto de 1 MiB;
- as tools de banco/Redis so sao REGISTRADAS se MCP_DATABASE_URL / MCP_REDIS_URL
  existirem no ambiente, e sao ESTRITAMENTE somente-leitura: o efeito colateral
  do harness nao pode ser reexecutado (o claim do gateway e permanente);
- a URL/credencial vem SO do ambiente: nunca e logada, nunca entra em excecao,
  nunca aparece em codigo ou teste.

O transporte stdio do MCP e newline-delimited JSON: stdout e o canal do
protocolo — nada pode ser impresso em stdout neste processo (use stderr).
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from pathlib import Path, PureWindowsPath
from typing import Any

try:
    from mcp.server.mcpserver import MCPServer
    from mcp.server.mcpserver.exceptions import ToolError
    MCP_AVAILABLE = True
except ImportError:  # pragma: no cover - ambiente sem o SDK
    MCPServer = None  # type: ignore[assignment]
    ToolError = RuntimeError  # type: ignore[assignment,misc]
    MCP_AVAILABLE = False

# ---------- limites (alinhados com o mcp-gateway Rust) ----------
MAX_READ_BYTES = 1024 * 1024
MAX_LIST_ENTRIES = 1000
DEFAULT_MAX_RESULTS = 50
MAX_RESULTS_CAP = 500

# ---------- limites do banco (somente-leitura) ----------
MAX_QUERY_LIMIT = 200
STATEMENT_TIMEOUT_MS = 5_000
MAX_SCAN_KEYS = 1000

DATABASE_URL_ENV = "MCP_DATABASE_URL"
REDIS_URL_ENV = "MCP_REDIS_URL"

# Comandos Redis permitidos: somente leitura. Qualquer outro e recusado.
REDIS_ALLOWED_COMMANDS = frozenset({"GET", "SCAN", "TYPE", "INFO"})


class McpToolError(Exception):
    """Erro previsto da tool (vira isError=true na resposta MCP)."""


class PathRejected(McpToolError):
    """Caminho recusado: absoluto, com "..", ou escapando da raiz."""


class ReadOnlyViolation(McpToolError):
    """Operacao nao somente-leitura recusada."""


# ---------- resolucao de caminho dentro da raiz ----------

def _looks_absolute(raw: str) -> bool:
    """True se raw e absoluto (POSIX, Windows com letra de drive ou UNC)."""
    if raw.startswith("/") or raw.startswith("\\"):
        return True
    windows = PureWindowsPath(raw)
    return bool(windows.drive) or windows.is_absolute()


def resolve_in_root(root: Path, raw: str) -> Path:
    """Resolve raw (RELATIVO a root) e garante que fica dentro da raiz.

    Recusa: caminho absoluto, qualquer componente ".." e symlink (em qualquer
    nivel) que resolva para fora da raiz.
    """
    if raw is None:
        raise PathRejected("caminho ausente")
    text = str(raw).strip()
    if not text:
        raise PathRejected("caminho vazio")
    if _looks_absolute(text):
        raise PathRejected(
            f"caminho absoluto recusado: {text!r} (use caminho relativo a raiz)")
    parts = PureWindowsPath(text).parts
    if any(part == ".." for part in parts):
        raise PathRejected(f"caminho com .. recusado: {text!r}")

    base = Path(root).resolve()
    resolved = (base / text).resolve()
    try:
        resolved.relative_to(base)
    except ValueError:
        raise PathRejected(
            f"caminho fora da raiz (symlink ou escape): {text!r}") from None
    return resolved


def _relative(root: Path, target: Path) -> str:
    """Caminho de target relativo a root, no formato posix."""
    try:
        return target.relative_to(Path(root).resolve()).as_posix()
    except ValueError:
        return target.name


# ---------- tools de filesystem (somente leitura) ----------

def read_file(root: Path, path: str) -> str:
    """Le um arquivo de texto (teto de 1 MiB) e devolve o conteudo."""
    target = resolve_in_root(root, path)
    if not target.exists():
        raise McpToolError(f"arquivo inexistente: {path}")
    if target.is_dir():
        raise McpToolError(f"caminho e um diretorio: {path}")
    size = target.stat().st_size
    if size > MAX_READ_BYTES:
        raise McpToolError(
            f"arquivo excede o limite de {MAX_READ_BYTES} bytes ({size} bytes)")
    data = target.read_bytes()
    if len(data) > MAX_READ_BYTES:
        raise McpToolError(f"arquivo excede o limite de {MAX_READ_BYTES} bytes")
    if b"\x00" in data[:8192]:
        raise McpToolError(f"arquivo binario (nao texto): {path}")
    return data.decode("utf-8", errors="replace")


def list_directory(root: Path, path: str) -> str:
    """Lista as entradas de um diretorio (JSON: nome, tipo, tamanho)."""
    target = resolve_in_root(root, path)
    if not target.exists():
        raise McpToolError(f"diretorio inexistente: {path}")
    if not target.is_dir():
        raise McpToolError(f"caminho nao e um diretorio: {path}")
    entries: list[dict[str, Any]] = []
    for entry in sorted(target.iterdir(), key=lambda item: item.name.lower()):
        try:
            if entry.is_symlink():
                kind, size = "symlink", entry.lstat().st_size
            elif entry.is_dir():
                kind, size = "dir", 0
            elif entry.is_file():
                kind, size = "file", entry.stat().st_size
            else:
                kind, size = "other", 0
        except OSError:
            continue
        entries.append({"name": entry.name, "type": kind, "size": size})
        if len(entries) >= MAX_LIST_ENTRIES:
            break
    return json.dumps(entries, ensure_ascii=False, indent=2)


def _walk_files(root: Path, target: Path) -> list[Path]:
    """Arquivos sob target, pulando symlinks que escapam da raiz."""
    base = Path(root).resolve()
    files: list[Path] = []
    for dirpath, dirnames, filenames in os.walk(target, followlinks=False):
        current = Path(dirpath)
        keep: list[str] = []
        for name in sorted(dirnames):
            if name.startswith("."):
                continue
            candidate = current / name
            if candidate.is_symlink():
                try:
                    candidate.resolve().relative_to(base)
                except (OSError, ValueError):
                    continue
            keep.append(name)
        dirnames[:] = keep
        for name in sorted(filenames):
            candidate = current / name
            if candidate.is_symlink():
                try:
                    candidate.resolve().relative_to(base)
                except (OSError, ValueError):
                    continue
            files.append(candidate)
    return files


def search_text(root: Path, path: str, pattern: str,
                max_results: int = DEFAULT_MAX_RESULTS,
                use_regex: bool = False) -> str:
    """Busca um padrao (literal ou regex) em um arquivo ou diretorio.

    Devolve JSON com matches (caminho, numero da linha, trecho), truncated e
    files_scanned.
    """
    if pattern is None or not str(pattern):
        raise McpToolError("padrao vazio")
    target = resolve_in_root(root, path)
    if not target.exists():
        raise McpToolError(f"caminho inexistente: {path}")
    limit = max(1, min(int(max_results), MAX_RESULTS_CAP))
    if target.is_dir():
        candidates = _walk_files(root, target)
    elif target.is_file():
        candidates = [target]
    else:
        raise McpToolError(f"caminho ilegivel: {path}")

    regex = None
    if use_regex:
        try:
            regex = re.compile(str(pattern))
        except re.error as exc:
            raise McpToolError(f"regex invalido: {exc}") from None

    matches: list[dict[str, Any]] = []
    truncated = False
    files_scanned = 0
    for file_path in candidates:
        try:
            if file_path.stat().st_size > MAX_READ_BYTES:
                continue
            content = file_path.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        files_scanned += 1
        relative = _relative(root, file_path)
        for number, line in enumerate(content.splitlines(), start=1):
            hit = regex.search(line) if regex is not None else (str(pattern) in line)
            if not hit:
                continue
            matches.append({"path": relative, "line": number,
                            "text": line.strip()[:200]})
            if len(matches) >= limit:
                truncated = True
                break
        if truncated:
            break
    return json.dumps({"matches": matches, "truncated": truncated,
                       "files_scanned": files_scanned}, ensure_ascii=False)


# ---------- validacao de SQL somente-leitura ----------

_SQL_BLOCK_COMMENT = re.compile(r"/\*.*?\*/", re.DOTALL)
_SQL_LINE_COMMENT = re.compile(r"--[^\n]*")
_SQL_STRING = re.compile(r"'(?:''|[^'])*'")
_SQL_QUOTED_IDENT = re.compile(r'"(?:""|[^"])*"')
_SQL_WRITE_KEYWORDS = (
    "INSERT", "UPDATE", "DELETE", "MERGE", "UPSERT", "REPLACE", "CREATE",
    "DROP", "ALTER", "TRUNCATE", "GRANT", "REVOKE", "COPY", "CALL", "DO",
    "VACUUM", "REINDEX", "CLUSTER", "INTO", "COMMIT", "ROLLBACK", "SET",
    "RESET", "LOCK", "PREPARE", "EXECUTE", "REFRESH",
)
_SQL_WRITE_RE = re.compile(r"\b(" + "|".join(_SQL_WRITE_KEYWORDS) + r")\b",
                            re.IGNORECASE)
_SQL_LIMIT_RE = re.compile(r"\blimit\s+(\d+)\b", re.IGNORECASE)
_SQL_LIMIT_ALL_RE = re.compile(r"\blimit\s+all\b", re.IGNORECASE)
_SQL_FETCH_RE = re.compile(r"\bfetch\s+(?:first|next)\s+(\d+)\s+rows\s+only\b",
                           re.IGNORECASE)


def _mask_literals(text: str) -> str:
    """Substitui literais e identificadores por x, preservando o tamanho."""
    def blank(match: re.Match) -> str:
        quotes = "'" + '"'
        return "".join(ch if ch in quotes else "x" for ch in match.group(0))
    text = _SQL_STRING.sub(blank, text)
    return _SQL_QUOTED_IDENT.sub(blank, text)


def _leading_keyword(text: str) -> str:
    """Primeiro identificador da sentencia, em maiusculas."""
    match = re.match(r"[A-Za-z_]+", text)
    return match.group(0).upper() if match else ""


def _explain_remainder(masked: str) -> str:
    """Parte que vem depois de EXPLAIN (sem os modificadores)."""
    rest = masked[len("EXPLAIN"):].lstrip()
    if rest.startswith("("):
        depth = 0
        for index, char in enumerate(rest):
            if char == "(":
                depth += 1
            elif char == ")":
                depth -= 1
                if depth == 0:
                    rest = rest[index + 1:].lstrip()
                    break
        else:
            return ""
    else:
        while True:
            stripped = re.sub(r"^(?:ANALYZE|VERBOSE)\b", "", rest,
                              flags=re.IGNORECASE).lstrip()
            if stripped == rest:
                break
            rest = stripped
    return rest


def _depths(text: str) -> list[int]:
    """Profundidade de parenteses em cada posicao (para achar o LIMIT externo)."""
    out: list[int] = []
    depth = 0
    for char in text:
        out.append(depth)
        if char == "(":
            depth += 1
        elif char == ")":
            depth -= 1
    return out


def _enforce_limit(working: str, masked: str) -> str:
    """Garante LIMIT no maximo MAX_QUERY_LIMIT na sentenca de nivel externo."""
    depths = _depths(masked)
    top_level = [m for m in _SQL_LIMIT_RE.finditer(masked)
                 if depths[m.start()] == 0]
    if top_level:
        match = top_level[-1]
        if int(match.group(1)) > MAX_QUERY_LIMIT:
            working = (working[:match.start(1)] + str(MAX_QUERY_LIMIT)
                       + working[match.end(1):])
        return working
    fetch = _SQL_FETCH_RE.search(masked)
    if fetch:
        if int(fetch.group(1)) > MAX_QUERY_LIMIT:
            working = (working[:fetch.start(1)] + str(MAX_QUERY_LIMIT)
                       + working[fetch.end(1):])
        return working
    limit_all = _SQL_LIMIT_ALL_RE.search(masked)
    if limit_all:
        working = working[:limit_all.start()] + working[limit_all.end():]
    return working.rstrip() + f" LIMIT {MAX_QUERY_LIMIT}"


def validate_readonly_sql(sql: str) -> str:
    """Valida um SQL somente-leitura e devolve o SQL efetivo (com LIMIT <= 200).

    Aceita apenas SELECT / EXPLAIN / SHOW / WITH ... SELECT. Recusa escrita
    (INSERT/UPDATE/DELETE/DDL), mais de um comando por chamada e commentarios
    usados para esconder a escrita. SHOW e metadado: nao recebe LIMIT.
    """
    if sql is None:
        raise ReadOnlyViolation("SQL ausente")
    working = str(sql).strip()
    if not working:
        raise ReadOnlyViolation("SQL vazio")
    # comentarios fora: um ";" escondido em comentario nao pode virar 2o comando
    working = _SQL_BLOCK_COMMENT.sub(" ", working)
    working = _SQL_LINE_COMMENT.sub(" ", working)
    working = working.strip()
    if working.endswith(";"):
        working = working[:-1].rstrip()
    masked = _mask_literals(working)
    if ";" in masked:
        raise ReadOnlyViolation("multiplos comandos recusados: uma consulta por vez")
    keyword = _leading_keyword(masked)
    if keyword == "SELECT":
        pass
    elif keyword == "SHOW":
        pass
    elif keyword == "EXPLAIN":
        rest_keyword = _leading_keyword(_explain_remainder(masked))
        if rest_keyword not in ("SELECT", "WITH"):
            raise ReadOnlyViolation("EXPLAIN so aceita SELECT ou WITH ... SELECT")
    elif keyword == "WITH":
        if not re.search(r"\bselect\b", masked, re.IGNORECASE):
            raise ReadOnlyViolation("WITH so aceita ... SELECT")
    else:
        raise ReadOnlyViolation(
            f"comando nao somente-leitura: {keyword or 'vazio'} "
            "(aceito: SELECT, EXPLAIN, SHOW, WITH ... SELECT)")
    write = _SQL_WRITE_RE.search(masked)
    if write:
        raise ReadOnlyViolation(
            f"operacao nao somente-leitura recusada: {write.group(0).upper()}")
    if keyword == "SHOW":
        return working
    return _enforce_limit(working, masked)


# ---------- conexoes: a URL vem SO do ambiente e nunca e logada ----------

_IDENTIFIER_RE = re.compile(r"[A-Za-z_][A-Za-z0-9_$]*")


def _redact(text: str, url: str) -> str:
    """Remove a URL (e a senha, se houver) de um texto de erro."""
    out = text.replace(url, "<redacted>")
    try:
        from urllib.parse import unquote, urlparse
        password = unquote(urlparse(url).password or "")
    except Exception:
        password = ""
    if password:
        out = out.replace(password, "<redacted>")
    return out


def _database_url() -> str:
    url = os.environ.get(DATABASE_URL_ENV)
    if not url:
        raise McpToolError(
            f"{DATABASE_URL_ENV} ausente: tools de banco indisponiveis")
    return url


def _redis_url() -> str:
    url = os.environ.get(REDIS_URL_ENV)
    if not url:
        raise McpToolError(
            f"{REDIS_URL_ENV} ausente: tools de redis indisponiveis")
    return url


def _connect_database(url: str):
    try:
        import psycopg2
    except ImportError:
        raise McpToolError(
            "driver psycopg2 ausente no ambiente do servidor") from None
    try:
        return psycopg2.connect(url)
    except Exception as exc:
        raise McpToolError(
            f"falha ao conectar ao banco: {_redact(str(exc), url)}") from None


def _run_readonly_query(url: str, sql: str,
                        parameters: tuple | None = None) -> tuple[list[str], list[tuple]]:
    """Consulta somente-leitura: sessao read-only + statement_timeout de 5 s."""
    connection = _connect_database(url)
    try:
        connection.set_session(readonly=True, autocommit=False)
        with connection.cursor() as cursor:
            cursor.execute("SET LOCAL statement_timeout = %s",
                          (STATEMENT_TIMEOUT_MS,))
            cursor.execute(sql, parameters or ())
            columns = [d[0] for d in cursor.description] if cursor.description else []
            rows = cursor.fetchall() if cursor.description else []
        connection.rollback()
    except Exception as exc:
        raise McpToolError(f"falha na consulta: {_redact(str(exc), url)}") from None
    finally:
        try:
            connection.close()
        except Exception:
            pass
    return columns, list(rows)


def _validate_identifier(name: str) -> str:
    """Aceita apenas identificadores simples (tabela ou schema.tabela)."""
    text = str(name or "").strip()
    parts = text.split(".")
    if not text or len(parts) > 2:
        raise McpToolError(f"identificador invalido: {text!r}")
    for part in parts:
        if not _IDENTIFIER_RE.fullmatch(part):
            raise McpToolError(f"identificador invalido: {text!r}")
    return ".".join(parts)


def _db_list_tables(url: str) -> str:
    sql = ("SELECT table_schema, table_name FROM information_schema.tables "
           "WHERE table_type IN ('BASE TABLE', 'VIEW') "
           "ORDER BY table_schema, table_name")
    columns, rows = _run_readonly_query(url, sql)
    return json.dumps({"columns": columns, "rows": [list(r) for r in rows],
                       "row_count": len(rows)}, ensure_ascii=False, default=str)


def _db_describe_table(url: str, table: str) -> str:
    identifier = _validate_identifier(table)
    parts = identifier.split(".")
    schema, name = parts if len(parts) == 2 else ("public", parts[0])
    sql = ("SELECT column_name, data_type, is_nullable, column_default "
           "FROM information_schema.columns "
           "WHERE table_schema = %s AND table_name = %s "
           "ORDER BY ordinal_position")
    columns, rows = _run_readonly_query(url, sql, (schema, name))
    return json.dumps({"table": identifier, "columns": columns,
                       "rows": [list(r) for r in rows], "row_count": len(rows)},
                      ensure_ascii=False, default=str)


def _db_query(url: str, sql: str) -> str:
    effective = validate_readonly_sql(sql)
    columns, rows = _run_readonly_query(url, effective)
    return json.dumps({"sql": effective, "columns": columns,
                       "rows": [list(r) for r in rows], "row_count": len(rows)},
                      ensure_ascii=False, default=str)


def _connect_redis(url: str):
    try:
        import redis
    except ImportError:
        raise McpToolError(
            "driver redis ausente no ambiente do servidor") from None
    try:
        return redis.Redis.from_url(url, decode_responses=True)
    except Exception as exc:
        raise McpToolError(
            f"falha ao conectar ao redis: {_redact(str(exc), url)}") from None


def _redis_command(client, command: str, *args) -> Any:
    """Executa um comando Redis da allowlist somente-leitura."""
    name = command.upper()
    if name not in REDIS_ALLOWED_COMMANDS:
        raise ReadOnlyViolation(f"comando redis nao somente-leitura: {name}")
    try:
        if name == "GET":
            return client.get(args[0])
        if name == "SCAN":
            pattern, count = args
            cursor = 0
            keys: list[str] = []
            while True:
                cursor, batch = client.scan(cursor=cursor, match=pattern,
                                           count=int(count))
                keys.extend(batch)
                if cursor == 0 or len(keys) >= MAX_SCAN_KEYS:
                    break
            return keys[:MAX_SCAN_KEYS]
        if name == "TYPE":
            return client.type(args[0])
        if name == "INFO":
            return client.info()
    except Exception as exc:
        raise McpToolError(f"falha no comando redis {name}: {exc}") from None
    raise ReadOnlyViolation(f"comando redis nao suportado: {name}")


# ---------- montagem do servidor MCP ----------

def build_server(root: Path):
    """Monta o servidor MCP: filesystem sempre, banco/Redis so se houver URL.

    As tools de banco/Redis so sao registradas quando MCP_DATABASE_URL /
    MCP_REDIS_URL existem no ambiente — a conexao vem SO do ambiente.
    """
    if not MCP_AVAILABLE:
        raise RuntimeError("SDK 'mcp' ausente: pip install 'mcp>=2,<3'")
    root = Path(root).resolve()
    server = MCPServer(
        "dds-llm-orchestrator-baselines",
        instructions=("Tools somente-leitura sobre uma raiz restrita. "
                     "O caminho e RELATIVO a raiz; caminho absoluto, '..' e "
                     "symlink para fora da raiz sao recusados."),
    )

    def filesystem_read_file(path: str) -> str:
        """Le um arquivo de texto (caminho relativo a raiz, teto de 1 MiB)."""
        try:
            return read_file(root, path)
        except McpToolError as exc:
            raise ToolError(str(exc)) from None

    def filesystem_list_directory(path: str) -> str:
        """Lista as entradas de um diretorio (JSON: nome, tipo, tamanho)."""
        try:
            return list_directory(root, path)
        except McpToolError as exc:
            raise ToolError(str(exc)) from None

    def filesystem_search_text(path: str, pattern: str,
                               max_results: int = DEFAULT_MAX_RESULTS,
                               use_regex: bool = False) -> str:
        """Busca um padrao (literal; regex com use_regex) e devolve trechos."""
        try:
            return search_text(root, path, pattern, max_results, use_regex)
        except McpToolError as exc:
            raise ToolError(str(exc)) from None

    server.tool(
        name="filesystem_read_file",
        description=("Le um arquivo de texto sob a raiz. O caminho e RELATIVO "
                     "a raiz; absoluto, '..' e symlink para fora da raiz sao "
                     "recusados. Teto de 1 MiB por arquivo."),
    )(filesystem_read_file)
    server.tool(
        name="filesystem_list_directory",
        description=("Lista as entradas de um diretorio sob a raiz "
                     "(JSON: nome, tipo, tamanho)."),
    )(filesystem_list_directory)
    server.tool(
        name="filesystem_search_text",
        description=("Busca um padrao (literal; regex com use_regex=true) em "
                     "um arquivo ou diretorio e devolve os trechos com o "
                     "numero da linha."),
    )(filesystem_search_text)

    if os.environ.get(DATABASE_URL_ENV):

        def database_list_tables() -> str:
            """Lista as tabelas e visoes do banco (somente leitura)."""
            try:
                return _db_list_tables(_database_url())
            except McpToolError as exc:
                raise ToolError(str(exc)) from None

        def database_describe_table(table: str) -> str:
            """Descreve as colunas de uma tabela (somente leitura)."""
            try:
                return _db_describe_table(_database_url(), table)
            except McpToolError as exc:
                raise ToolError(str(exc)) from None

        def database_query(sql: str) -> str:
            """Executa uma consulta SOMENTE LEITURA (SELECT/EXPLAIN/SHOW)."""
            try:
                return _db_query(_database_url(), sql)
            except McpToolError as exc:
                raise ToolError(str(exc)) from None

        server.tool(
            name="database_list_tables",
            description="Lista as tabelas e visoes do banco (somente leitura).",
        )(database_list_tables)
        server.tool(
            name="database_describe_table",
            description=("Descreve as colunas de uma tabela (somente leitura; "
                         "aceita 'tabela' ou 'schema.tabela')."),
        )(database_describe_table)
        server.tool(
            name="database_query",
            description=("Executa UMA consulta somente-leitura: apenas SELECT, "
                         "EXPLAIN, SHOW ou WITH ... SELECT. Escrita e recusada; "
                         "o LIMIT e limitado a "
                         f"{MAX_QUERY_LIMIT} linhas e a execucao a "
                         f"{STATEMENT_TIMEOUT_MS // 1000} s."),
        )(database_query)

    if os.environ.get(REDIS_URL_ENV):

        def redis_get(key: str) -> str:
            """Le o valor de uma chave (somente leitura)."""
            try:
                client = _connect_redis(_redis_url())
                value = _redis_command(client, "GET", key)
                return json.dumps({"key": key, "value": value},
                                  ensure_ascii=False, default=str)
            except McpToolError as exc:
                raise ToolError(str(exc)) from None

        def redis_scan(pattern: str, count: int = 100) -> str:
            """Lista chaves que casam com o padrao (somente leitura)."""
            try:
                client = _connect_redis(_redis_url())
                keys = _redis_command(client, "SCAN", pattern, count)
                return json.dumps({"pattern": pattern, "count": count,
                                   "keys": keys}, ensure_ascii=False,
                                  default=str)
            except McpToolError as exc:
                raise ToolError(str(exc)) from None

        def redis_type(key: str) -> str:
            """Devolve o tipo de uma chave (somente leitura)."""
            try:
                client = _connect_redis(_redis_url())
                value = _redis_command(client, "TYPE", key)
                return json.dumps({"key": key, "type": value},
                                  ensure_ascii=False, default=str)
            except McpToolError as exc:
                raise ToolError(str(exc)) from None

        def redis_info() -> str:
            """Informacoes do servidor Redis (somente leitura)."""
            try:
                client = _connect_redis(_redis_url())
                value = _redis_command(client, "INFO")
                return json.dumps(value, ensure_ascii=False, default=str)
            except McpToolError as exc:
                raise ToolError(str(exc)) from None

        server.tool(name="redis_get",
                    description="Le o valor de uma chave (somente leitura).")(
            redis_get)
        server.tool(name="redis_scan",
                    description=("Lista chaves que casam com o padrao glob "
                                 "(somente leitura)."))(redis_scan)
        server.tool(name="redis_type",
                    description="Devolve o tipo de uma chave (somente leitura).")(
            redis_type)
        server.tool(name="redis_info",
                    description="Informacoes do servidor Redis (somente leitura).")(
            redis_info)

    return server


def main(argv: list[str] | None = None) -> int:
    """Ponto de entrada: `python -m baselines.mcp.server --root <dir>`."""
    parser = argparse.ArgumentParser(
        prog="baselines.mcp.server",
        description="Servidor MCP (stdio) dos baselines — tools somente-leitura.",
    )
    parser.add_argument("--root", required=True,
                        help="diretorio raiz (sandbox) das tools de filesystem")
    args = parser.parse_args(argv)
    root = Path(args.root).expanduser()
    if not root.is_dir():
        print(f"erro: --root nao e um diretorio: {root}", file=sys.stderr)
        return 2
    server = build_server(root)
    server.run("stdio")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

