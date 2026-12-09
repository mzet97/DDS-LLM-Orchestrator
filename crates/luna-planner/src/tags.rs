//! Parser estrito do bloco de tags do usuario (F2).
//!
//! Somente o BLOCO INICIAL delimitado por uma linha com tres hifens e
//! parseado como tags; o restante e texto comum (intencao). Tags no corpo, em
//! bloco de codigo ou em citacao NUNCA sao interpretadas. Tags duplicadas,
//! desconhecidas, valores invalidos, cabecalho sem fechamento e conflitos
//! geram erro tipado com linha e coluna.
//!
//! Sintaxe canonica (pacote SDD, nao o rascunho anterior): qos, mode,
//! max-parallel, deadline, budget-usd, output, approval, privacy.

use openrouter::Tier;
use serde::{Deserialize, Serialize};

/// Perfil logico de QoS escolhido pelo usuario (mapeia para QosIntent 0..4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QosProfile {
    Balanced,
    Critical,
    Stream,
    LowCost,
    Failover,
}

impl QosProfile {
    /// Ordinal do enum QosIntent da IDL v1 (ordem congelada).
    pub const fn ordinal(self) -> i32 {
        match self {
            QosProfile::Balanced => 0,
            QosProfile::Critical => 1,
            QosProfile::Stream => 2,
            QosProfile::LowCost => 3,
            QosProfile::Failover => 4,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            QosProfile::Balanced => "balanced",
            QosProfile::Critical => "critical",
            QosProfile::Stream => "stream",
            QosProfile::LowCost => "low_cost",
            QosProfile::Failover => "failover",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "balanced" => QosProfile::Balanced,
            "critical" => QosProfile::Critical,
            "stream" => QosProfile::Stream,
            "low_cost" => QosProfile::LowCost,
            "failover" => QosProfile::Failover,
            _ => return None,
        })
    }

    /// Nome do perfil fisico pre-provisionado (dds-contract/src/qos.rs).
    pub const fn physical_profile(self) -> &'static str {
        match self {
            QosProfile::Balanced => "QoS_Balanced",
            QosProfile::Critical => "QoS_Critical",
            QosProfile::Stream => "QoS_StreamLike",
            QosProfile::LowCost => "QoS_LowCost",
            QosProfile::Failover => "QoS_Failover",
        }
    }
}

/// Modo de planejamento.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    AutoDag,
    Sequential,
    UserDag,
}

impl Mode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Mode::AutoDag => "auto_dag",
            Mode::Sequential => "sequential",
            Mode::UserDag => "user_dag",
        }
    }
    pub const fn ordinal(self) -> i32 {
        match self {
            Mode::AutoDag => 0,
            Mode::Sequential => 1,
            Mode::UserDag => 2,
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "auto_dag" => Mode::AutoDag,
            "sequential" => Mode::Sequential,
            "user_dag" => Mode::UserDag,
            _ => return None,
        })
    }
}

/// Formato da saida final.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputFormat {
    Markdown,
    Json,
    Text,
    Artifact,
}

impl OutputFormat {
    pub const fn as_str(self) -> &'static str {
        match self {
            OutputFormat::Markdown => "markdown",
            OutputFormat::Json => "json",
            OutputFormat::Text => "text",
            OutputFormat::Artifact => "artifact",
        }
    }
    pub const fn ordinal(self) -> i32 {
        match self {
            OutputFormat::Markdown => 0,
            OutputFormat::Json => 1,
            OutputFormat::Text => 2,
            OutputFormat::Artifact => 3,
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "markdown" => OutputFormat::Markdown,
            "json" => OutputFormat::Json,
            "text" => OutputFormat::Text,
            "artifact" => OutputFormat::Artifact,
            _ => return None,
        })
    }
}

/// Politica de aprovacao para efeitos externos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Approval {
    PlanOnly,
    External,
    Always,
}

impl Approval {
    pub const fn as_str(self) -> &'static str {
        match self {
            Approval::PlanOnly => "plan_only",
            Approval::External => "external",
            Approval::Always => "always",
        }
    }
    pub const fn ordinal(self) -> i32 {
        match self {
            Approval::PlanOnly => 0,
            Approval::External => 1,
            Approval::Always => 2,
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "plan_only" => Approval::PlanOnly,
            "external" => Approval::External,
            "always" => Approval::Always,
            _ => return None,
        })
    }
}

/// Politica de privacidade do pedido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Privacy {
    RemoteAllowed,
    LocalOnly,
}

impl Privacy {
    pub const fn as_str(self) -> &'static str {
        match self {
            Privacy::RemoteAllowed => "remote_allowed",
            Privacy::LocalOnly => "local_only",
        }
    }
    pub const fn ordinal(self) -> i32 {
        match self {
            Privacy::RemoteAllowed => 0,
            Privacy::LocalOnly => 1,
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "remote_allowed" => Privacy::RemoteAllowed,
            "local_only" => Privacy::LocalOnly,
            _ => return None,
        })
    }
}

/// Tipo de saida declarada de um no.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputType {
    Text,
    Json,
    ArtifactRef,
}

impl OutputType {
    pub const fn as_str(self) -> &'static str {
        match self {
            OutputType::Text => "text",
            OutputType::Json => "json",
            OutputType::ArtifactRef => "artifact_ref",
        }
    }
    pub const fn ordinal(self) -> i32 {
        match self {
            OutputType::Text => 0,
            OutputType::Json => 1,
            OutputType::ArtifactRef => 2,
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "text" => OutputType::Text,
            "json" => OutputType::Json,
            "artifact_ref" => OutputType::ArtifactRef,
            _ => return None,
        })
    }
}

impl std::fmt::Display for QosProfile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::fmt::Display for OutputFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::fmt::Display for Approval {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::fmt::Display for Privacy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::fmt::Display for OutputType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Causa tipada de erro de parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TagErrorKind {
    #[error("linha malformada no bloco de tags")]
    MalformedLine,
    #[error("tag desconhecida")]
    UnknownTag,
    #[error("tag duplicada")]
    DuplicateTag,
    #[error("valor invalido")]
    InvalidValue,
    #[error("valor vazio")]
    EmptyValue,
    #[error("cabecalho sem fechamento")]
    UnclosedHeader,
    #[error("tags conflitantes")]
    Conflict,
}

/// Erro de parsing com linha e coluna (1-based).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{kind} na linha {line}, coluna {column}: {message}")]
pub struct TagError {
    pub kind: TagErrorKind,
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl TagError {
    fn new(kind: TagErrorKind, line: usize, column: usize, message: impl Into<String>) -> Self {
        Self {
            kind,
            line,
            column,
            message: message.into(),
        }
    }
}

/// Tags reconhecidas (None = ausente; defaults sao decididos pela politica).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedTags {
    pub qos: Option<QosProfile>,
    /// Tier de modelo: None = ausente; Some(Tier) = solicitacao explicita
    /// (imutavel para o modelo). `auto` e tratado no request (Luna propoe).
    pub tier: Option<Tier>,
    pub mode: Option<Mode>,
    pub max_parallel: Option<u16>,
    pub deadline_ms: Option<u64>,
    pub budget_microusd: Option<u64>,
    pub output: Option<OutputFormat>,
    pub approval: Option<Approval>,
    pub privacy: Option<Privacy>,
}

/// Entrada parseada: tags + corpo (intencao) + se havia cabecalho.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedInput {
    pub tags: ParsedTags,
    pub body: String,
    pub had_header: bool,
}

/// Nomes canonicos aceitos (a sintaxe do pacote).
const KNOWN: [&str; 9] = [
    "qos",
    "tier",
    "mode",
    "max-parallel",
    "deadline",
    "budget-usd",
    "output",
    "approval",
    "privacy",
];

fn next_line<'a>(input: &'a str, offset: &mut usize, lineno: &mut usize) -> Option<&'a str> {
    if *offset >= input.len() {
        return None;
    }
    let rest = &input[*offset..];
    let (line, consumed) = match rest.find('\n') {
        Some(i) => (&rest[..i], i + 1),
        None => (rest, rest.len()),
    };
    *offset += consumed;
    *lineno += 1;
    Some(line)
}

/// Converte 180s / 15m / 1h em milissegundos.
fn parse_duration_ms(value: &str) -> Option<u64> {
    let (digits, unit) = value.split_at(value.len().checked_sub(1)?);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u64 = digits.parse().ok()?;
    match unit {
        "s" => n.checked_mul(1_000),
        "m" => n.checked_mul(60_000),
        "h" => n.checked_mul(3_600_000),
        _ => None,
    }
}

/// Converte 0.50 em micro-USD inteiros (no maximo 6 casas decimais).
fn parse_microusd(value: &str) -> Option<u64> {
    let (int_part, frac_part) = match value.split_once('.') {
        Some((a, b)) => (a, b),
        None => (value, ""),
    };
    if int_part.is_empty() || !int_part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if frac_part.len() > 6 || !frac_part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let int: u64 = int_part.parse().ok()?;
    let mut frac: u64 = if frac_part.is_empty() {
        0
    } else {
        frac_part.parse().ok()?
    };
    for _ in frac_part.len()..6 {
        frac *= 10;
    }
    int.checked_mul(1_000_000)?.checked_add(frac)
}

fn invalid(line: usize, column: usize, tag: &str, value: &str, expected: &str) -> TagError {
    TagError::new(
        TagErrorKind::InvalidValue,
        line,
        column,
        format!("valor invalido para #{tag}: {value:?} (esperado {expected})"),
    )
}

fn apply_tag_line(
    line: &str,
    lineno: usize,
    tags: &mut ParsedTags,
    seen: &mut Vec<(&'static str, usize)>,
) -> Result<(), TagError> {
    if !line.starts_with('#') {
        return Err(TagError::new(
            TagErrorKind::MalformedLine,
            lineno,
            1,
            format!("linha dentro do bloco de tags nao comeca com # : {line:?}"),
        ));
    }
    let colon = line.find(':').ok_or_else(|| {
        TagError::new(
            TagErrorKind::MalformedLine,
            lineno,
            line.len() + 1,
            format!("tag sem dois-pontos: {line:?}"),
        )
    })?;
    let name = line[1..colon].trim();
    let value = line[colon + 1..].trim();
    if name.is_empty() {
        return Err(TagError::new(
            TagErrorKind::MalformedLine,
            lineno,
            2,
            "nome de tag vazio",
        ));
    }
    if value.is_empty() {
        return Err(TagError::new(
            TagErrorKind::EmptyValue,
            lineno,
            colon + 2,
            format!("tag #{name} sem valor"),
        ));
    }
    let key = KNOWN.iter().copied().find(|k| *k == name).ok_or_else(|| {
        TagError::new(
            TagErrorKind::UnknownTag,
            lineno,
            2,
            format!("tag desconhecida: #{name}"),
        )
    })?;
    if seen.iter().any(|(n, _)| *n == key) {
        return Err(TagError::new(
            TagErrorKind::DuplicateTag,
            lineno,
            2,
            format!("tag #{key} duplicada"),
        ));
    }
    seen.push((key, lineno));

    let value_col = colon + 2;
    match key {
        "qos" => {
            tags.qos = Some(QosProfile::parse(value).ok_or_else(|| {
                invalid(
                    lineno,
                    value_col,
                    key,
                    value,
                    "balanced|critical|stream|low_cost|failover",
                )
            })?)
        }
        "tier" => {
            if value != "auto" {
                let t = Tier::parse(value).ok_or_else(|| {
                    invalid(
                        lineno,
                        value_col,
                        key,
                        value,
                        "auto|low|medium|advanced|ultra",
                    )
                })?;
                tags.tier = Some(t);
            }
        }
        "mode" => {
            tags.mode = Some(Mode::parse(value).ok_or_else(|| {
                invalid(
                    lineno,
                    value_col,
                    key,
                    value,
                    "auto_dag|sequential|user_dag",
                )
            })?)
        }
        "max-parallel" => {
            let n: u16 = value
                .parse()
                .map_err(|_| invalid(lineno, value_col, key, value, "inteiro entre 1 e 8"))?;
            if !(1..=8).contains(&n) {
                return Err(invalid(
                    lineno,
                    value_col,
                    key,
                    value,
                    "inteiro entre 1 e 8",
                ));
            }
            tags.max_parallel = Some(n);
        }
        "deadline" => {
            tags.deadline_ms = Some(parse_duration_ms(value).ok_or_else(|| {
                invalid(
                    lineno,
                    value_col,
                    key,
                    value,
                    "duracao como 180s, 15m ou 1h",
                )
            })?)
        }
        "budget-usd" => {
            tags.budget_microusd = Some(parse_microusd(value).ok_or_else(|| {
                invalid(
                    lineno,
                    value_col,
                    key,
                    value,
                    "valor em USD com ate 6 decimais",
                )
            })?)
        }
        "output" => {
            tags.output = Some(OutputFormat::parse(value).ok_or_else(|| {
                invalid(lineno, value_col, key, value, "markdown|json|text|artifact")
            })?)
        }
        "approval" => {
            tags.approval = Some(Approval::parse(value).ok_or_else(|| {
                invalid(lineno, value_col, key, value, "plan_only|external|always")
            })?)
        }
        "privacy" => {
            tags.privacy = Some(Privacy::parse(value).ok_or_else(|| {
                invalid(lineno, value_col, key, value, "remote_allowed|local_only")
            })?)
        }
        _ => unreachable!("nome canonico sempre conhecido"),
    }
    Ok(())
}

/// Parseia a entrada do usuario.
///
/// Sem cabecalho inicial, o texto inteiro e corpo e nenhuma tag e extraida
/// (o gate de politica recusara a execucao por falta de QoS).
pub fn parse(input: &str) -> Result<ParsedInput, TagError> {
    let input = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut offset = 0usize;
    let mut lineno = 0usize;
    let mut tags = ParsedTags::default();
    let mut seen: Vec<(&'static str, usize)> = Vec::new();

    let Some(first) = next_line(input, &mut offset, &mut lineno) else {
        return Ok(ParsedInput {
            tags,
            body: String::new(),
            had_header: false,
        });
    };
    if first.trim() != "---" {
        return Ok(ParsedInput {
            tags,
            body: input.to_string(),
            had_header: false,
        });
    }
    let header_line = lineno;

    loop {
        let Some(line) = next_line(input, &mut offset, &mut lineno) else {
            return Err(TagError::new(
                TagErrorKind::UnclosedHeader,
                header_line,
                1,
                "bloco de tags aberto sem linha de fechamento",
            ));
        };
        let trimmed = line.trim();
        if trimmed == "---" {
            break;
        }
        if trimmed.is_empty() {
            continue;
        }
        apply_tag_line(trimmed, lineno, &mut tags, &mut seen)?;
    }

    if tags.mode == Some(Mode::Sequential) {
        if let Some(n) = tags.max_parallel {
            if n > 1 {
                let line = seen
                    .iter()
                    .find(|(k, _)| *k == "max-parallel")
                    .map(|(_, l)| *l)
                    .unwrap_or(lineno);
                return Err(TagError::new(
                    TagErrorKind::Conflict,
                    line,
                    1,
                    format!("mode sequential nao admite max-parallel {n} (>1)"),
                ));
            }
        }
    }

    Ok(ParsedInput {
        tags,
        body: input[offset..].to_string(),
        had_header: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_full_header_and_keeps_body_intact() {
        let input = "---\n#qos:critical\n#mode:auto_dag\n#max-parallel:3\n#deadline:180s\n#budget-usd:0.50\n#output:markdown\n#approval:external\n#privacy:remote_allowed\n---\nAnalise meu projeto Rust.\n";
        let parsed = parse(input).unwrap();
        assert!(parsed.had_header);
        assert_eq!(parsed.tags.qos, Some(QosProfile::Critical));
        assert_eq!(parsed.tags.mode, Some(Mode::AutoDag));
        assert_eq!(parsed.tags.max_parallel, Some(3));
        assert_eq!(parsed.tags.deadline_ms, Some(180_000));
        assert_eq!(parsed.tags.budget_microusd, Some(500_000));
        assert_eq!(parsed.tags.output, Some(OutputFormat::Markdown));
        assert_eq!(parsed.tags.approval, Some(Approval::External));
        assert_eq!(parsed.tags.privacy, Some(Privacy::RemoteAllowed));
        assert_eq!(parsed.body, "Analise meu projeto Rust.\n");
    }

    #[test]
    fn no_header_means_no_tags_and_full_body() {
        let input = "apenas texto\n#qos:critical\n";
        let parsed = parse(input).unwrap();
        assert!(!parsed.had_header);
        assert_eq!(parsed.tags.qos, None);
        assert_eq!(parsed.body, input);
    }

    #[test]
    fn tags_in_body_and_code_fence_are_inert() {
        let input =
            "---\n#qos:balanced\n---\ntexto\n\n~~~\n#qos:critical\n---\n#mode:user_dag\n~~~\n";
        let parsed = parse(input).unwrap();
        assert_eq!(parsed.tags.qos, Some(QosProfile::Balanced));
        assert_eq!(parsed.tags.mode, None, "tag no corpo nao pode ser lida");
        assert!(parsed.body.contains("#qos:critical"));
        assert!(parsed.body.contains("---"));
    }

    #[test]
    fn unclosed_header_is_typed_with_line() {
        let err = parse("---\n#qos:critical\n").unwrap_err();
        assert_eq!(err.kind, TagErrorKind::UnclosedHeader);
        assert_eq!(err.line, 1);
    }

    #[test]
    fn duplicate_tag_is_rejected() {
        let err = parse("---\n#qos:critical\n#qos:balanced\n---\n").unwrap_err();
        assert_eq!(err.kind, TagErrorKind::DuplicateTag);
        assert_eq!(err.line, 3);
    }

    #[test]
    fn unknown_tag_is_rejected() {
        let err = parse("---\n#qos:critical\n#timeout:10s\n---\n").unwrap_err();
        assert_eq!(err.kind, TagErrorKind::UnknownTag);
        assert_eq!(err.line, 3);
    }

    #[test]
    fn invalid_and_empty_values_are_rejected() {
        let err = parse("---\n#qos:ultra\n---\n").unwrap_err();
        assert_eq!(err.kind, TagErrorKind::InvalidValue);
        let err = parse("---\n#qos:\n---\n").unwrap_err();
        assert_eq!(err.kind, TagErrorKind::EmptyValue);
        let err = parse("---\n#max-parallel:9\n---\n").unwrap_err();
        assert_eq!(err.kind, TagErrorKind::InvalidValue);
        let err = parse("---\n#max-parallel:zero\n---\n").unwrap_err();
        assert_eq!(err.kind, TagErrorKind::InvalidValue);
    }

    #[test]
    fn malformed_line_inside_header_is_rejected() {
        let err = parse("---\nqos critical\n---\n").unwrap_err();
        assert_eq!(err.kind, TagErrorKind::MalformedLine);
        assert_eq!(err.line, 2);
        assert_eq!(err.column, 1);
    }

    #[test]
    fn sequential_with_parallelism_is_conflict() {
        let err =
            parse("---\n#qos:critical\n#mode:sequential\n#max-parallel:3\n---\n").unwrap_err();
        assert_eq!(err.kind, TagErrorKind::Conflict);
        assert_eq!(err.line, 4);
    }

    #[test]
    fn duration_and_budget_parsing() {
        assert_eq!(parse_duration_ms("180s"), Some(180_000));
        assert_eq!(parse_duration_ms("15m"), Some(900_000));
        assert_eq!(parse_duration_ms("1h"), Some(3_600_000));
        assert_eq!(parse_duration_ms("180"), None);
        assert_eq!(parse_duration_ms("abc"), None);
        assert_eq!(parse_microusd("0.50"), Some(500_000));
        assert_eq!(parse_microusd("1"), Some(1_000_000));
        assert_eq!(parse_microusd("0.000001"), Some(1));
        assert_eq!(parse_microusd("0.0000001"), None);
        assert_eq!(parse_microusd("-1"), None);
        assert_eq!(parse_microusd("1.2.3"), None);
    }

    #[test]
    fn qos_ordinals_match_the_frozen_idl_enum() {
        assert_eq!(QosProfile::Balanced.ordinal(), 0);
        assert_eq!(QosProfile::Critical.ordinal(), 1);
        assert_eq!(QosProfile::Stream.ordinal(), 2);
        assert_eq!(QosProfile::LowCost.ordinal(), 3);
        assert_eq!(QosProfile::Failover.ordinal(), 4);
        assert_eq!(QosProfile::Stream.physical_profile(), "QoS_StreamLike");
    }

    #[test]
    fn profiles_serialize_in_snake_case() {
        assert_eq!(
            serde_json::to_string(&QosProfile::LowCost).unwrap(),
            "\"low_cost\""
        );
        assert_eq!(
            serde_json::to_string(&Mode::UserDag).unwrap(),
            "\"user_dag\""
        );
        assert_eq!(
            serde_json::to_string(&Approval::PlanOnly).unwrap(),
            "\"plan_only\""
        );
        assert_eq!(
            serde_json::to_string(&Privacy::LocalOnly).unwrap(),
            "\"local_only\""
        );
        assert_eq!(
            serde_json::to_string(&OutputType::ArtifactRef).unwrap(),
            "\"artifact_ref\""
        );
    }
}
