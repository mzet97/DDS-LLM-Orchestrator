# ADR-004 — payload_hash: port do digest documental

## Decisão

`payload_hash` é o SHA-256 da preimage documental do contrato (campos na
ordem declarada, excluindo `payload_hash`; string = u32 BE len + UTF-8;
inteiros BE na largura IDL; enum = ordinal u32; f64 IEEE-754 BE com −0
normalizado e NaN/inf rejeitados; seq = u32 count + elementos), portando
`laya_worker/digest.py:56-101` para Rust (`digest.rs`).

Prova: o teste `decision_full_golden_vector` reproduz o vetor
`decision-full` de `WorkflowPlanning.digest_vectors.json`
(sha256 `2841a96f…a06`), o mesmo vetor que o Python reproduz em
`test_digest.py`. Sem esta paridade, decisões do router e do worker
histórico teriam `payload_hash` incomparáveis no journal.

`evidence_digest` = SHA-256 hex do JSON canónico Q12 validado
(permite auditar complexity, que não vai ao wire — ADR-001).
