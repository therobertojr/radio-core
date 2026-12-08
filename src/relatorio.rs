//! Relatórios a partir do log de execução (Record It! — guia §6.4).
//!
//! O relatório nasce do **log de execução** ([`crate::play_log`]),
//! cruzado com o cadastro ([`Track`]: ID3 + SHA-256 guardados no
//! cadastro). A gravação (prova em áudio) é a terceira camada — o
//! relatório indica o ficheiro de gravação correspondente quando a
//! aplicação o conhece (o Record It! cruza por data/hora).
//!
//! # Regras (guia §6.3)
//!
//! - Se o ficheiro mudou desde o cadastro (SHA-256 diferente do
//!   guardado), o relatório assinala `ficheiro alterado desde o
//!   cadastro` com o hash antigo e o novo — nunca esconde a
//!   divergência.
//! - A ID3 é declarativa e pode estar errada: o relatório usa a cópia
//!   guardada no cadastro, não a tag atual do ficheiro.
//! - O `.exp` do ECAD **não** é inventado aqui: a exportação `.exp`
//!   continua bloqueada em [`crate::ecad::to_exp_line`] até o layout
//!   ser confirmado com o ECAD. O relatório ECAD desta v1 é o **CSV**
//!   ([`relatorio_ecad_csv`]) — o mesmo conteúdo, em formato próprio
//!   e documentado.

use crate::play_log::PlayLog;
use crate::track::Track;
use serde::{Deserialize, Serialize};

/// Uma música executada, com o cadastro cruzado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinhaMusica {
    /// Início da execução (ISO 8601).
    pub started_at: String,
    /// Código do item, quando aplicável.
    pub codigo: Option<String>,
    /// Título (cópia da ID3 no cadastro; vazio se não cadastrado).
    pub titulo: String,
    /// Artista (cópia da ID3 no cadastro).
    pub artista: String,
    /// Duração executada (ms), quando conhecida.
    pub duracao_ms: Option<u64>,
    /// SHA-256 do ficheiro quando tocou (do log).
    pub sha256_quando_tocou: Option<String>,
    /// SHA-256 guardado no cadastro (quando há cadastro).
    pub sha256_cadastro: Option<String>,
    /// Divergência assinalada (ex.: `"ficheiro alterado desde o
    /// cadastro"`), ou `None` quando tudo confere.
    pub divergencia: Option<String>,
}

/// Um spot executado, para o comprovante de anunciante.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinhaSpot {
    /// Início da execução (ISO 8601).
    pub started_at: String,
    /// Código do spot (ex.: `"55"`).
    pub codigo: Option<String>,
    /// Título do spot (do cadastro, ou o título do log).
    pub titulo: String,
    /// Duração executada (ms), quando conhecida.
    pub duracao_ms: Option<u64>,
    /// SHA-256 do ficheiro quando tocou (do log).
    pub sha256_quando_tocou: Option<String>,
    /// Divergência assinalada, ou `None`.
    pub divergencia: Option<String>,
}

/// Relatório de execução musical (ECAD) a partir do log.
///
/// Só entram as entradas do log que foram mesmo ao ar (`aired`) e
/// são do tipo `"musica"`. A duração vem do log quando o fim está
/// registado; sem fim, usa-se a duração do cadastro.
pub fn relatorio_musicas(log: &PlayLog, cadastro: &[Track]) -> Vec<LinhaMusica> {
    log.entries
        .iter()
        .filter(|e| e.aired && e.item_type == "musica")
        .map(|e| {
            let faixa = e.track_code.as_ref().and_then(|c| {
                cadastro
                    .iter()
                    .find(|t| t.code.as_deref() == Some(c.as_str()))
            });
            // A duração executada vem do cadastro (o log regista
            // início/fim em ISO 8601; a duração exata em ms é a do
            // ficheiro cadastrado).
            let duracao_ms = faixa.and_then(|t| t.duration_ms);
            let divergencia = match (faixa, &e.sha256_snapshot) {
                (Some(t), Some(sha_log)) => match &t.sha256 {
                    Some(sha_cad) if sha_cad != sha_log => {
                        Some("ficheiro alterado desde o cadastro (SHA-256 diferente)".to_string())
                    }
                    _ => None,
                },
                _ => None,
            };
            LinhaMusica {
                started_at: e.started_at.clone(),
                codigo: e.track_code.clone(),
                titulo: faixa
                    .and_then(|t| t.title.clone())
                    .unwrap_or_else(|| e.title_snapshot.clone()),
                artista: faixa
                    .and_then(|t| t.artist.clone())
                    .unwrap_or_else(|| e.artist_snapshot.clone()),
                duracao_ms,
                sha256_quando_tocou: e.sha256_snapshot.clone(),
                sha256_cadastro: faixa.and_then(|t| t.sha256.clone()),
                divergencia,
            }
        })
        .collect()
}

/// Relatório de veiculação de spots (comprovante de anunciante).
///
/// Só entram as entradas do log que foram mesmo ao ar (`aired`) e
/// são do tipo `"comercial"`.
pub fn relatorio_spots(log: &PlayLog, cadastro: &[Track]) -> Vec<LinhaSpot> {
    log.entries
        .iter()
        .filter(|e| e.aired && e.item_type == "comercial")
        .map(|e| {
            let faixa = e.track_code.as_ref().and_then(|c| {
                cadastro
                    .iter()
                    .find(|t| t.code.as_deref() == Some(c.as_str()))
            });
            let divergencia = match (faixa, &e.sha256_snapshot) {
                (Some(t), Some(sha_log)) => match &t.sha256 {
                    Some(sha_cad) if sha_cad != sha_log => {
                        Some("ficheiro alterado desde o cadastro (SHA-256 diferente)".to_string())
                    }
                    _ => None,
                },
                _ => None,
            };
            LinhaSpot {
                started_at: e.started_at.clone(),
                codigo: e.track_code.clone(),
                titulo: faixa
                    .and_then(|t| t.title.clone())
                    .unwrap_or_else(|| e.title_snapshot.clone()),
                duracao_ms: faixa.and_then(|t| t.duration_ms),
                sha256_quando_tocou: e.sha256_snapshot.clone(),
                divergencia,
            }
        })
        .collect()
}

/// Relatório ECAD em CSV (formato próprio, documentado — o `.exp`
/// continua bloqueado até o layout ser confirmado, ver
/// [`crate::ecad::to_exp_line`]).
///
/// Colunas: `started_at,codigo,titulo,artista,duracao_ms,
/// sha256_quando_tocou,sha256_cadastro,divergencia`.
pub fn relatorio_ecad_csv(log: &PlayLog, cadastro: &[Track]) -> String {
    let mut out = String::from(
        "started_at,codigo,titulo,artista,duracao_ms,sha256_quando_tocou,sha256_cadastro,divergencia\n",
    );
    for linha in relatorio_musicas(log, cadastro) {
        let campos = [
            linha.started_at,
            linha.codigo.unwrap_or_default(),
            linha.titulo,
            linha.artista,
            linha.duracao_ms.map(|d| d.to_string()).unwrap_or_default(),
            linha.sha256_quando_tocou.unwrap_or_default(),
            linha.sha256_cadastro.unwrap_or_default(),
            linha.divergencia.unwrap_or_default(),
        ];
        let escapados: Vec<String> = campos.iter().map(|v| csv_escape(v)).collect();
        out.push_str(&escapados.join(","));
        out.push('\n');
    }
    out
}

fn csv_escape(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}
