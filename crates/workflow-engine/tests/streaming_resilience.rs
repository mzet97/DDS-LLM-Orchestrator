#![cfg(feature = "dds")]

//! Streaming e resiliência (REQ-STREAM-003/004) — validação OFFLINE.
//!
//! Fixtures SINTÉTICAS: nenhum token equivale a um chunk. O volume é modelado
//! como chunks de 32 bytes (~8 tokens), de modo que 1K..128K tokens ≈
//! 128..16 384 chunks. Estes testes validam infraestrutura; não são resultado
//! científico de inferência real.

use dds_contract::generated::dds_llm_orchestrator::TaskOutput;
use std::sync::Arc;
use workflow_engine::runtime::{assemble_task_output, OutputIncomplete};

fn chunk(task: &str, seq: u32, content: &str, is_final: bool) -> Arc<TaskOutput> {
    Arc::new(TaskOutput {
        task_id: task.into(),
        seq_num: seq,
        content: content.into(),
        is_final,
        finish_reason: if is_final { 1 } else { 0 },
        agent_id: "agent-01".into(),
        token_count: 8,
        emitted_at_ns: seq as u64,
    })
}

/// Stream completo e contíguo, com o último chunk marcado como final.
fn stream(task: &str, chunks: u32, bytes_per_chunk: usize) -> Vec<Arc<TaskOutput>> {
    (0..chunks)
        .map(|i| {
            let last = i + 1 == chunks;
            chunk(task, i, &"x".repeat(bytes_per_chunk), last)
        })
        .collect()
}

#[test]
fn assembles_every_volume_from_1k_to_64k_tokens() {
    // (tokens aproximados, chunks) — nenhum chunk carrega o conteúdo completo.
    for (tokens, chunks) in [
        (1_024u32, 128u32),
        (4_096, 512),
        (16_384, 2_048),
        (32_768, 4_096),
        (65_536, 8_192),
    ] {
        let s = stream("t", chunks, 32);
        let content = assemble_task_output(&s).expect("stream completo");
        assert_eq!(content.len(), chunks as usize * 32, "{tokens} tokens");
    }
}

#[test]
fn assembles_a_128k_equivalent_stream_from_the_raw_vector() {
    // 16 384 chunks: a montagem em si não tem teto; o limite está no CACHE do
    // dataspace (MAX_CHUNKS_PER_KEY = 8192) — ver o teste em dds-dataspace e a
    // ressalva em STREAMING_VALIDATION_REPORT.md.
    let s = stream("t", 16_384, 32);
    let content = assemble_task_output(&s).expect("stream completo");
    assert_eq!(content.len(), 16_384 * 32);
}

/// Envelope de capacidade: ~1M tokens montados integralmente a partir de
/// chunks de 64 bytes (~16 tokens). Com a coalescência ligada o número de
/// chunks publicados cai para ~1000; aqui o limite é o da montagem, que não
/// tem teto próprio.
#[test]
fn assembles_a_one_million_token_stream() {
    let chunk_bytes = 64usize;
    let chunks = 4_000_000usize / chunk_bytes; // ~1M tokens
    let s = stream("t", chunks as u32, chunk_bytes);
    let content = assemble_task_output(&s).expect("stream completo");
    assert_eq!(content.len(), chunks * chunk_bytes);
}

#[test]
fn truncated_window_after_cache_eviction_is_a_typed_gap_never_a_silent_truncation() {
    // O cache descartaria os chunks mais antigos; o que sobra começa em
    // seq > 0 e a montagem FALHA de forma tipada (não entrega artefato parcial).
    let full = stream("t", 16_384, 32);
    let window: Vec<Arc<TaskOutput>> = full.into_iter().skip(8_192).collect();
    assert_eq!(
        assemble_task_output(&window),
        Err(OutputIncomplete::SeqGap {
            expected: 0,
            got: 8_192
        })
    );
}

#[test]
fn duplicate_chunks_are_deduplicated_by_seq_num() {
    let mut s = stream("t", 4, 8);
    s.push(chunk("t", 1, "SUBSTITUIDO", false));
    let content = assemble_task_output(&s).expect("completo");
    assert!(content.contains("SUBSTITUIDO"));
    assert_eq!(content.len(), 3 * 8 + "SUBSTITUIDO".len());
}

#[test]
fn out_of_order_delivery_is_reordered() {
    let s = vec![
        chunk("t", 2, "C", true),
        chunk("t", 0, "A", false),
        chunk("t", 1, "B", false),
    ];
    assert_eq!(assemble_task_output(&s).expect("completo"), "ABC");
}

#[test]
fn hole_in_the_sequence_is_a_typed_failure() {
    let s = vec![chunk("t", 0, "A", false), chunk("t", 2, "C", true)];
    assert_eq!(
        assemble_task_output(&s),
        Err(OutputIncomplete::SeqGap {
            expected: 1,
            got: 2
        })
    );
}

#[test]
fn missing_final_chunk_is_a_typed_failure() {
    let s = vec![chunk("t", 0, "A", false), chunk("t", 1, "B", false)];
    assert_eq!(
        assemble_task_output(&s),
        Err(OutputIncomplete::NoFinalChunk)
    );
    assert_eq!(
        assemble_task_output(&[]),
        Err(OutputIncomplete::NoFinalChunk)
    );
}

#[test]
fn stream_cut_by_restart_never_produces_a_partial_artifact() {
    // Reinicialização durante a transmissão: os chunks chegam, o final não.
    let mut s = stream("t", 512, 32);
    for c in s.iter_mut().rev().take(1) {
        // o último chunk perde a marca de final (stream cortado)
        *c = chunk("t", c.seq_num, &c.content, false);
    }
    assert_eq!(
        assemble_task_output(&s),
        Err(OutputIncomplete::NoFinalChunk)
    );
}

#[test]
fn concurrent_streams_are_assembled_independently() {
    let a = stream("task-a", 1_024, 16);
    let b = stream("task-b", 2_048, 8);
    let (ca, cb) = (
        assemble_task_output(&a).expect("a"),
        assemble_task_output(&b).expect("b"),
    );
    assert_eq!(ca.len(), 1_024 * 16);
    assert_eq!(cb.len(), 2_048 * 8);
}
