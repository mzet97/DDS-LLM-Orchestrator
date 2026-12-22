"""Testes da validacao somente-leitura das tools de banco (MCP-*).

Nao ha banco real aqui: o que se testa e a RECUSA de escrita (INSERT/UPDATE/
DELETE/DDL), o teto de LIMIT, o statement_timeout e a allowlist de comandos do
Redis — o que garante que o efeito colateral do harness nao pode ser reexecutado
(o claim do gateway e permanente).

Rodar: python -m unittest discover -s src/rust/baselines/py -t src/rust/baselines/py
"""

from __future__ import annotations

import unittest

from baselines.mcp.server import (MAX_QUERY_LIMIT, REDIS_ALLOWED_COMMANDS,
                                  STATEMENT_TIMEOUT_MS, ReadOnlyViolation,
                                  validate_readonly_sql)


class ReadOnlySqlTest(unittest.TestCase):

    def test_accepts_select_and_enforces_limit(self):
        sql = validate_readonly_sql("SELECT id FROM t")
        self.assertIn("LIMIT 200", sql.upper())

    def test_accepts_explain_select(self):
        sql = validate_readonly_sql("EXPLAIN SELECT 1")
        self.assertTrue(sql.upper().startswith("EXPLAIN"))

    def test_accepts_show(self):
        sql = validate_readonly_sql("SHOW TABLES")
        self.assertIn("SHOW", sql.upper())

    def test_accepts_with_select(self):
        sql = validate_readonly_sql(
            "WITH c AS (SELECT 1 AS x) SELECT x FROM c")
        self.assertIn("WITH", sql.upper())

    def test_accepts_trailing_semicolon(self):
        sql = validate_readonly_sql("SELECT 1;")
        self.assertNotIn(";", sql)

    def test_rejects_write_statements(self):
        forbidden = [
            "INSERT INTO t VALUES (1)",
            "UPDATE t SET a = 1",
            "DELETE FROM t",
            "DROP TABLE t",
            "TRUNCATE t",
            "CREATE TABLE t (a int)",
            "ALTER TABLE t ADD COLUMN b int",
            "GRANT ALL ON t TO nobody",
            "MERGE INTO t USING s ON (1=1)",
            "COPY t TO PROGRAM ls",
            "SELECT * INTO copia FROM t",
            "SELECT 1 FOR UPDATE",
        ]
        for statement in forbidden:
            with self.subTest(statement=statement):
                with self.assertRaises(ReadOnlyViolation):
                    validate_readonly_sql(statement)

    def test_rejects_multiple_statements(self):
        with self.assertRaises(ReadOnlyViolation):
            validate_readonly_sql("SELECT 1; DROP TABLE t")

    def test_comment_cannot_smuggle_a_second_command(self):
        # o comentario e descartado: o que sobra e um SELECT puro (nem o ";"
        # nem o DROP chegam ao banco). O que nao pode passar e um ";" real.
        sql = validate_readonly_sql("SELECT 1 /* ; DROP TABLE t ; */")
        self.assertNotIn("DROP", sql.upper())
        with self.assertRaises(ReadOnlyViolation):
            validate_readonly_sql("SELECT 1 /* */ ; DROP TABLE t")

    def test_rejects_with_write(self):
        with self.assertRaises(ReadOnlyViolation):
            validate_readonly_sql(
                "WITH c AS (SELECT 1) INSERT INTO t SELECT * FROM c")

    def test_rejects_explain_analyze_write(self):
        with self.assertRaises(ReadOnlyViolation):
            validate_readonly_sql("EXPLAIN ANALYZE DELETE FROM t")

    def test_rejects_empty(self):
        with self.assertRaises(ReadOnlyViolation):
            validate_readonly_sql("   ")

    def test_clamps_limit_to_max(self):
        sql = validate_readonly_sql("SELECT * FROM t LIMIT 5000")
        self.assertIn("LIMIT " + str(MAX_QUERY_LIMIT), sql.upper())
        self.assertNotIn("5000", sql)

    def test_keeps_smaller_limit(self):
        sql = validate_readonly_sql("SELECT * FROM t LIMIT 10")
        self.assertIn("LIMIT 10", sql.upper())

    def test_statement_timeout_is_five_seconds(self):
        self.assertEqual(STATEMENT_TIMEOUT_MS, 5_000)


class RedisReadOnlyTest(unittest.TestCase):

    def test_allowlist_has_only_read_commands(self):
        self.assertEqual(REDIS_ALLOWED_COMMANDS,
                         frozenset({"GET", "SCAN", "TYPE", "INFO"}))

    def test_allowlist_excludes_mutating_commands(self):
        mutating = {"SET", "DEL", "EXPIRE", "FLUSHALL", "FLUSHDB", "SETEX",
                    "HSET", "LPUSH", "RPUSH", "INCR", "DECR", "RENAME",
                    "CONFIG", "SHUTDOWN"}
        self.assertFalse(REDIS_ALLOWED_COMMANDS & mutating)
