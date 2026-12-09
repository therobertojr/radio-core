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
//! - Por decisão da emissora (08/12/2026), o relatório de auditoria é
//!   o **CSV simples** ([`relatorio_auditoria_csv`]): um ficheiro por
//!   linha, com nome, título/artista (ID3 do cadastro), código, número
//!   de veiculações e horários. A exportação `.exp` está **em pausa**
//!   — fora do âmbito de entrega — e [`crate::ecad::to_exp_line`]
//!   continua a devolver `Err` de propósito. O código de validação do
//!   `.exp` (`crate::ecad`) fica guardado para o dia em que a emissora
//!   voltar a precisar dele, mas nada na UI ou nas docs o oferece
//!   como entrega.

use crate::audio::epoch_de_iso8601;
use crate::play_log::{PlayLog, PlayLogEntry};
use crate::track::Track;
use serde::{Deserialize, Serialize};

/// Duração executada de uma entrada do log (ms): `ended_at -
/// started_at`, em ISO 8601 (fuso da emissora, -180 min). É a duração
/// que foi mesmo ao ar — um item cortado a meio conta o tempo
/// executado, não a duração do ficheiro. `None` sem fim registado,
/// com hora inválida ou com fim antes do início: aí vale a duração do
/// cadastro, quando houver (AU-M27, item 3.6 do plano).
fn duracao_executada_ms(entrada: &PlayLogEntry) -> Option<u64> {
    let fim = entrada.ended_at.as_deref()?;
    let inicio = epoch_de_iso8601(&entrada.started_at, -180)?;
    let fim = epoch_de_iso8601(fim, -180)?;
    if fim < inicio {
        return None;
    }
    Some((fim - inicio) * 1000)
}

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
/// são do tipo `"musica"`. A duração é a **executada** (`ended_at -
/// started_at` do log); sem fim registado, usa-se a duração do
/// cadastro (AU-M27).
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
            // AU-M27: a duração executada vem do log (o que foi mesmo
            // ao ar, incluindo cortes); a do cadastro só vale quando o
            // log não tem fim registado.
            let duracao_ms =
                duracao_executada_ms(e).or_else(|| faixa.and_then(|t| t.duration_ms));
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
/// são do tipo `"comercial"`. A duração é a **executada** (log); sem
/// fim registado, usa-se a duração do cadastro (AU-M27, como nas
/// músicas).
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
            let duracao_ms =
                duracao_executada_ms(e).or_else(|| faixa.and_then(|t| t.duration_ms));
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
                duracao_ms,
                sha256_quando_tocou: e.sha256_snapshot.clone(),
                divergencia,
            }
        })
        .collect()
}

/// Uma linha do relatório de auditoria agregado por ficheiro.
///
/// Uma linha por ficheiro (música, spot, vinheta, …) que foi ao ar no
/// período do log, com o número de veiculações e os horários de cada
/// uma. É o relatório de auditoria simples decidido pela emissora
/// (08/12/2026): serve para conferir o que tocou, quantas vezes e
/// quando — sem depender de nenhum formato externo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinhaAuditoria {
    /// Nome do ficheiro (do cadastro; vazio quando o item não está
    /// cadastrado — nesse caso vale o título/artista do log).
    pub ficheiro: String,
    /// Título (cópia da ID3 no cadastro; sem cadastro, o título do log).
    pub titulo: String,
    /// Artista (cópia da ID3 no cadastro; sem cadastro, o do log).
    pub artista: String,
    /// Código do item, quando aplicável.
    pub codigo: Option<String>,
    /// Número de veiculações no período (só as que foram ao ar).
    pub veiculacoes: usize,
    /// Primeira veiculação do período (ISO 8601, `started_at` do log).
    pub primeira_veiculacao: String,
    /// Última veiculação do período (ISO 8601).
    pub ultima_veiculacao: String,
    /// Horários de todas as veiculações (ISO 8601), por ordem do log.
    pub horarios: Vec<String>,
}

/// Relatório de auditoria agregado por ficheiro, a partir do log.
///
/// Agrupa todas as entradas que foram mesmo ao ar (`aired`), de
/// qualquer tipo (`musica`, `comercial`, `vinheta`, …), por ficheiro:
/// a chave é o código do item quando existe, e o par
/// título/artista do log quando não existe. O nome do ficheiro e a
/// ID3 vêm do cadastro quando há cadastro para o código; sem cadastro,
/// o ficheiro fica vazio e valem o título/artista do log. As linhas
/// saem por ordem da primeira veiculação. O log é cronológico, por
/// isso a primeira/última veiculação são a primeira/última entrada
/// do grupo no log.
pub fn relatorio_auditoria(log: &PlayLog, cadastro: &[Track]) -> Vec<LinhaAuditoria> {
    // (chave, índice na saída) — a chave é o código, ou
    // "titulo\0artista" quando não há código.
    let mut indices: Vec<(String, usize)> = Vec::new();
    let mut saida: Vec<LinhaAuditoria> = Vec::new();
    for entrada in log.entries.iter().filter(|e| e.aired) {
        let faixa = entrada.track_code.as_ref().and_then(|c| {
            cadastro
                .iter()
                .find(|t| t.code.as_deref() == Some(c.as_str()))
        });
        let chave = match &entrada.track_code {
            Some(codigo) => format!("codigo:{codigo}"),
            None => format!(
                "sem-codigo:{}\0{}",
                entrada.title_snapshot, entrada.artist_snapshot
            ),
        };
        let indice = match indices.iter().find(|(k, _)| *k == chave) {
            Some((_, i)) => *i,
            None => {
                let i = saida.len();
                indices.push((chave, i));
                saida.push(LinhaAuditoria {
                    ficheiro: faixa.map(|t| t.filename.clone()).unwrap_or_default(),
                    titulo: faixa
                        .and_then(|t| t.title.clone())
                        .unwrap_or_else(|| entrada.title_snapshot.clone()),
                    artista: faixa
                        .and_then(|t| t.artist.clone())
                        .unwrap_or_else(|| entrada.artist_snapshot.clone()),
                    codigo: entrada.track_code.clone(),
                    veiculacoes: 0,
                    primeira_veiculacao: entrada.started_at.clone(),
                    ultima_veiculacao: entrada.started_at.clone(),
                    horarios: Vec::new(),
                });
                i
            }
        };
        let linha = &mut saida[indice];
        linha.veiculacoes += 1;
        linha.ultima_veiculacao = entrada.started_at.clone();
        linha.horarios.push(entrada.started_at.clone());
    }
    saida
}

/// Relatório de auditoria agregado por ficheiro, em CSV.
///
/// Colunas: `ficheiro,titulo,artista,codigo,veiculacoes,
/// primeira_veiculacao,ultima_veiculacao,horarios`. A coluna
/// `horarios` traz as datas/horas de todas as veiculações separadas
/// por `;`. Campos com vírgula, aspas ou quebra de linha seguem a
/// RFC 4180 (aspas duplicadas).
pub fn relatorio_auditoria_csv(log: &PlayLog, cadastro: &[Track]) -> String {
    let mut out = String::from(
        "ficheiro,titulo,artista,codigo,veiculacoes,primeira_veiculacao,ultima_veiculacao,horarios\n",
    );
    for linha in relatorio_auditoria(log, cadastro) {
        let campos = [
            linha.ficheiro,
            linha.titulo,
            linha.artista,
            linha.codigo.unwrap_or_default(),
            linha.veiculacoes.to_string(),
            linha.primeira_veiculacao,
            linha.ultima_veiculacao,
            linha.horarios.join(";"),
        ];
        let escapados: Vec<String> = campos.iter().map(|v| csv_escape(v)).collect();
        out.push_str(&escapados.join(","));
        out.push('\n');
    }
    out
}

/// Relatório de músicas por execução em CSV (formato próprio,
/// documentado — uma linha por veiculação).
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
