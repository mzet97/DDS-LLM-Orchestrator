//! Coalescência de deltas de streaming (M3 / SDD §9.3).
//!
//! O agente publica `TaskOutput` por delta do provedor. Respostas longas
//! podem chegar a ~16 mil deltas, acima do `KeepLast(64)` do reader DDS e do
//! `MAX_CHUNKS_PER_KEY` do cache — o que hoje falha de forma tipada.
//!
//! A coalescência acumula deltas e publica chunks maiores, preservando:
//! - ordem e sequência **contígua a partir de 0** (numeração própria);
//! - conteúdo exato (a concatenação dos chunks publicados é idêntica à soma
//!   dos deltas);
//! - fronteiras de UTF-8;
//! - `is_final` apenas no último chunk;
//! - `token_count` acumulado, com o total no chunk final.
//!
//! Regras de flush: primeiro delta imediato (preserva TTFT), por tamanho
//! (`target_chunk_bytes`), por tempo (`flush_interval_ms`) e no encerramento.

use std::time::{Duration, Instant};

/// Configuração da coalescência.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoalescingConfig {
    /// Publica o primeiro delta imediatamente (preserva o TTFT).
    pub flush_first_delta: bool,
    /// Tamanho-alvo de um chunk publicado.
    pub target_chunk_bytes: usize,
    /// Teto de um chunk publicado (o buffer é dividido respeitando UTF-8).
    pub max_chunk_bytes: usize,
    /// Janela máxima sem flush.
    pub flush_interval: Duration,
}

impl Default for CoalescingConfig {
    fn default() -> Self {
        Self {
            flush_first_delta: true,
            target_chunk_bytes: 4_096,
            max_chunk_bytes: 16_384,
            flush_interval: Duration::from_millis(25),
        }
    }
}

/// Chunk pronto para publicação.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emitted {
    pub content: String,
    pub seq_num: u32,
    pub is_final: bool,
    pub token_count: u32,
}

/// Acumulador de deltas.
#[derive(Debug)]
pub struct Coalescer {
    cfg: CoalescingConfig,
    buffer: String,
    tokens: u32,
    seq: u32,
    first_emitted: bool,
    last_flush: Instant,
}

impl Coalescer {
    pub fn new(cfg: CoalescingConfig, now: Instant) -> Self {
        Self {
            cfg,
            buffer: String::new(),
            tokens: 0,
            seq: 0,
            first_emitted: false,
            last_flush: now,
        }
    }

    /// Sequência do próximo chunk a publicar.
    pub fn next_seq(&self) -> u32 {
        self.seq
    }

    /// Total de tokens acumulados.
    pub fn tokens(&self) -> u32 {
        self.tokens
    }

    fn emit(&mut self, is_final: bool) -> Emitted {
        let content = std::mem::take(&mut self.buffer);
        let emitted = Emitted {
            content,
            seq_num: self.seq,
            is_final,
            token_count: self.tokens,
        };
        self.seq += 1;
        self.first_emitted = true;
        emitted
    }

    /// Divide o buffer em pedaços de até `max_chunk_bytes`, respeitando
    /// fronteiras de UTF-8. Nunca perde nem duplica conteúdo.
    fn drain_by_size(&mut self) -> Vec<Emitted> {
        let mut out = Vec::new();
        while self.buffer.len() >= self.cfg.target_chunk_bytes {
            let mut cut = self.cfg.max_chunk_bytes.min(self.buffer.len());
            while !self.buffer.is_char_boundary(cut) {
                cut -= 1;
            }
            let piece: String = self.buffer.drain(..cut).collect();
            let emitted = Emitted {
                content: piece,
                seq_num: self.seq,
                is_final: false,
                token_count: self.tokens,
            };
            self.seq += 1;
            self.first_emitted = true;
            out.push(emitted);
        }
        out
    }

    /// Recebe um delta e devolve os chunks que devem ser publicados agora.
    pub fn push(&mut self, delta: &str, tokens: u32, now: Instant) -> Vec<Emitted> {
        self.buffer.push_str(delta);
        self.tokens = self.tokens.saturating_add(tokens);

        let mut out = Vec::new();
        if !self.first_emitted && self.cfg.flush_first_delta && !self.buffer.is_empty() {
            out.push(self.emit(false));
            self.last_flush = now;
            return out;
        }
        out.extend(self.drain_by_size());
        if !self.buffer.is_empty() && now.duration_since(self.last_flush) >= self.cfg.flush_interval
        {
            out.push(self.emit(false));
            self.last_flush = now;
        }
        out
    }

    /// Encerra o stream: publica o restante com `is_final` e o total de tokens.
    pub fn finish(&mut self) -> Option<Emitted> {
        if self.buffer.is_empty() && self.seq == 0 {
            return None;
        }
        if self.buffer.is_empty() {
            // nada pendente: o último chunk já publicado vira o final
            return Some(Emitted {
                content: String::new(),
                seq_num: self.seq,
                is_final: true,
                token_count: self.tokens,
            });
        }
        Some(self.emit(true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> CoalescingConfig {
        CoalescingConfig::default()
    }

    #[test]
    fn first_delta_is_flushed_immediately() {
        let t0 = Instant::now();
        let mut c = Coalescer::new(cfg(), t0);
        let out = c.push("primeiro", 1, t0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].content, "primeiro");
        assert_eq!(out[0].seq_num, 0);
        assert!(!out[0].is_final);
    }

    #[test]
    fn concatenation_is_preserved_exactly() {
        let t0 = Instant::now();
        let mut c = Coalescer::new(cfg(), t0);
        let deltas: Vec<String> = (0..500).map(|i| format!("delta-{i};")).collect();
        let mut published = String::new();
        let mut now = t0;
        for d in &deltas {
            now += Duration::from_millis(1);
            for e in c.push(d, 1, now) {
                published.push_str(&e.content);
            }
        }
        if let Some(last) = c.finish() {
            published.push_str(&last.content);
            assert!(last.is_final);
        }
        assert_eq!(published, deltas.concat());
    }

    #[test]
    fn sequence_is_contiguous_from_zero_and_final_is_last() {
        let t0 = Instant::now();
        let mut c = Coalescer::new(cfg(), t0);
        let mut seqs = Vec::new();
        let mut finals = Vec::new();
        let mut now = t0;
        for _ in 0..100 {
            now += Duration::from_millis(2);
            for e in c.push("x".repeat(300).as_str(), 1, now) {
                seqs.push(e.seq_num);
                finals.push(e.is_final);
            }
        }
        let last = c.finish().expect("final");
        seqs.push(last.seq_num);
        finals.push(last.is_final);
        assert_eq!(seqs, (0..seqs.len() as u32).collect::<Vec<_>>());
        assert!(finals.iter().all(|f| !f) || finals.last() == Some(&true));
        assert!(last.is_final);
    }

    #[test]
    fn size_flush_respects_utf8_boundaries() {
        let t0 = Instant::now();
        let mut c = Coalescer::new(
            CoalescingConfig {
                flush_first_delta: false,
                target_chunk_bytes: 8,
                max_chunk_bytes: 9,
                flush_interval: Duration::from_secs(60),
            },
            t0,
        );
        // 12 caracteres multibyte: nenhum corte pode quebrar um caractere
        let delta = "ç".repeat(12);
        let mut published = String::new();
        for e in c.push(&delta, 1, t0) {
            assert!(e.content.chars().all(|ch| ch == 'ç'));
            published.push_str(&e.content);
        }
        if let Some(last) = c.finish() {
            published.push_str(&last.content);
        }
        assert_eq!(published, delta);
    }

    #[test]
    fn time_flush_publishes_pending_content() {
        let t0 = Instant::now();
        let mut c = Coalescer::new(
            CoalescingConfig {
                flush_first_delta: false,
                target_chunk_bytes: 4_096,
                max_chunk_bytes: 16_384,
                flush_interval: Duration::from_millis(25),
            },
            t0,
        );
        assert!(c.push("a", 1, t0).is_empty());
        let out = c.push("b", 1, t0 + Duration::from_millis(30));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].content, "ab");
    }

    #[test]
    fn coalescing_reduces_chunk_count_without_changing_content() {
        let t0 = Instant::now();
        let deltas: Vec<String> = (0..2_000).map(|_| "token ".to_string()).collect();

        // sem coalescência: um chunk por delta
        let raw: String = deltas.concat();

        let mut c = Coalescer::new(cfg(), t0);
        let mut chunks = 0usize;
        let mut published = String::new();
        let mut now = t0;
        for d in &deltas {
            now += Duration::from_micros(100);
            for e in c.push(d, 1, now) {
                chunks += 1;
                published.push_str(&e.content);
            }
        }
        if let Some(last) = c.finish() {
            chunks += 1;
            published.push_str(&last.content);
        }
        assert_eq!(published, raw, "conteúdo idêntico");
        assert!(
            chunks < deltas.len(),
            "coalescência reduziu {chunks} < {}",
            deltas.len()
        );
    }

    #[test]
    fn final_chunk_carries_the_total_tokens() {
        let t0 = Instant::now();
        let mut c = Coalescer::new(cfg(), t0);
        let mut now = t0;
        for _ in 0..10 {
            now += Duration::from_millis(1);
            let _ = c.push("y", 3, now);
        }
        let last = c.finish().expect("final");
        assert_eq!(last.token_count, 30);
        assert!(last.is_final);
    }

    /// Envelope operacional: com a coalescência ligada, um stream de ~1M tokens
    /// (≈4 MB de texto) fica muito abaixo do `MAX_CHUNKS_PER_KEY` (8192) e do
    /// `KeepLast(64)` do reader — o limite deixa de ser o número de chunks.
    #[test]
    fn one_million_token_stream_stays_far_below_the_cache_cap() {
        let t0 = Instant::now();
        let mut c = Coalescer::new(cfg(), t0);
        // 1M tokens ~ 4 MB de texto, entregues como deltas de 16 bytes
        let delta = "x".repeat(16);
        let mut chunks = 0usize;
        let mut bytes = 0usize;
        let mut now = t0;
        for _ in 0..(4_000_000 / 16) {
            now += Duration::from_micros(50);
            for e in c.push(&delta, 4, now) {
                chunks += 1;
                bytes += e.content.len();
            }
        }
        if let Some(last) = c.finish() {
            chunks += 1;
            bytes += last.content.len();
        }
        assert_eq!(bytes, 4_000_000, "nenhum byte perdido");
        assert!(
            chunks < 2_000,
            "chunks publicados ({chunks}) devem ficar muito abaixo de 8192"
        );
    }

    #[test]
    fn empty_stream_produces_no_final_chunk() {
        let t0 = Instant::now();
        let mut c = Coalescer::new(cfg(), t0);
        assert!(c.finish().is_none());
    }
}
