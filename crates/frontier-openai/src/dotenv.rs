//! Carregador OPCIONAL de OPENAI_API_KEY a partir de um arquivo .env.
//!
//! Motivacao: operacao local em Windows, onde exportar a chave no shell a cada
//! sessao e ergonomicamente ruim. O arquivo .env NUNCA e versionado
//! (.gitignore) e o valor NUNCA e registrado em log, audit ou erro.
//!
//! Precedencia: variavel de ambiente > arquivo .env. Sem os dois, erro tipado
//! MissingApiKey (o planejador continua capaz de rodar offline/mock).

use std::path::Path;

/// Le OPENAI_API_KEY de um arquivo .env (KEY=valor; # inicia comentario).
/// Devolve None se o arquivo nao existe, a chave nao existe ou o valor e vazio.
pub fn read_api_key(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "OPENAI_API_KEY" {
            continue;
        }
        let value = value.trim().trim_matches('"').trim_matches('\'');
        if value.is_empty() {
            return None;
        }
        return Some(value.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str, content: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("frontier-dotenv-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(".env");
        std::fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn reads_the_key_ignoring_comments_and_other_keys() {
        let p = tmp(
            "ok",
            "# comentario\nOUTRA=1\nOPENAI_API_KEY=sk-teste-nao-e-chave-real\n",
        );
        assert_eq!(
            read_api_key(&p).as_deref(),
            Some("sk-teste-nao-e-chave-real")
        );
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn strips_quotes_and_whitespace() {
        let p = tmp("quotes", "OPENAI_API_KEY = \"sk-teste\" \n");
        assert_eq!(read_api_key(&p).as_deref(), Some("sk-teste"));
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn empty_value_and_missing_file_return_none() {
        let p = tmp("empty", "OPENAI_API_KEY=\n");
        assert!(read_api_key(&p).is_none());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
        assert!(read_api_key(Path::new("/caminho/inexistente/.env")).is_none());
    }

    #[test]
    fn key_absent_returns_none() {
        let p = tmp("absent", "OUTRA=1\n");
        assert!(read_api_key(&p).is_none());
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }
}
