//! Log de execução — a prova do que foi ao ar.
//!
//! O relatório (Record It!) nasce **deste log**, não da grade planeada
//! (guia R6 e §6.3). Cada item tocado regista quando começou e acabou,
//! o que era o ficheiro **naquele momento** (título/artista e SHA-256
//! guardados no cadastro), a origem, o operador, se foi mesmo ao ar e,
//! se foi cortado, o motivo.
//!
//! O log cruza-se depois com o cadastro (ID3 + SHA-256) e com a gravação
//! (prova em áudio com timestamp). Se uma camada discordar — ficheiro
//! alterado desde o cadastro, item saltado, silêncio — o relatório
//! assinala a divergência em vez de a esconder.
//!
//! [`PlayLog::to_csv`] exporta o log em CSV (RFC 4180) para conferência
//! e para alimentar o comprovante de anunciante e o relatório ECAD;
//! [`PlayLog::from_csv`] lê esse formato de volta (é o Record It! que
//! o usa para ler o log do dia).

use crate::queue::QueueOrigin;
use serde::{Deserialize, Serialize};

/// Uma entrada do log de execução: um item que foi (ou devia ter ido)
/// ao ar.
///
/// Os campos `*_snapshot` guardam o que o ficheiro era **no momento da
/// execução** (valores copiados do cadastro). Se o ficheiro for
/// substituído depois, o log continua a provar o que tocou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayLogEntry {
    /// Início da execução (ISO 8601, ex.: `"2026-12-08T06:00:00-03:00"`).
    pub started_at: String,
    /// Fim da execução (`None` enquanto o item ainda está no ar).
    pub ended_at: Option<String>,
    /// Código do item (ex.: `"55"`), quando aplicável.
    pub track_code: Option<String>,
    /// Título tal como estava no cadastro quando tocou.
    pub title_snapshot: String,
    /// Artista tal como estava no cadastro quando tocou.
    pub artist_snapshot: String,
    /// SHA-256 do ficheiro quando tocou (`None` se não havia ficheiro,
    /// ex.: texto ao vivo ou fonte externa).
    pub sha256_snapshot: Option<String>,
    /// Tipo do item (`"musica"`, `"comercial"`, `"vinheta"`,
    /// `"hora_certa"`, `"texto"`, `"trilha"`, ...).
    pub item_type: String,
    /// Origem do item (programado, manual, sorteio, emergência).
    pub origin: QueueOrigin,
    /// Login do operador responsável.
    pub operator: String,
    /// `true` se o item foi mesmo ao ar; `false` se foi saltado,
    /// excluído ou cortado antes de ir ao ar.
    pub aired: bool,
    /// Motivo do corte/exclusão (ex.: `"ficheiro em falta"`,
    /// `"cortado pelo bloco FIXO"`), quando aplicável.
    pub cut_reason: Option<String>,
}

/// O log de execução de um período (normalmente, de um dia).
#[derive(Debug, Default, Clone)]
pub struct PlayLog {
    /// Entradas por ordem cronológica.
    pub entries: Vec<PlayLogEntry>,
}

impl PlayLog {
    /// Cria um log vazio.
    pub fn new() -> Self {
        Self::default()
    }

    /// Acrescenta uma entrada ao log.
    pub fn push(&mut self, entry: PlayLogEntry) {
        self.entries.push(entry);
    }

    /// Número de entradas.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` se o log estiver vazio.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Cabeçalho do CSV do log (A3: o Play It! grava o log diário
    /// em disco por append — cabeçalho uma vez, uma linha por entrada).
    pub fn cabecalho_csv() -> &'static str {
        "started_at,ended_at,track_code,title_snapshot,artist_snapshot,\
         sha256_snapshot,item_type,origin,operator,aired,cut_reason\n"
    }

    /// Uma entrada do log como linha CSV (RFC 4180), com `\n` final
    /// (A3: append diário no Play It! — a mesma linha que `to_csv`
    /// escreve).
    pub fn linha_csv(entry: &PlayLogEntry) -> String {
        let row = [
            entry.started_at.clone(),
            entry.ended_at.clone().unwrap_or_default(),
            entry.track_code.clone().unwrap_or_default(),
            entry.title_snapshot.clone(),
            entry.artist_snapshot.clone(),
            entry.sha256_snapshot.clone().unwrap_or_default(),
            entry.item_type.clone(),
            entry.origin.as_str().to_string(),
            entry.operator.clone(),
            if entry.aired {
                "true".into()
            } else {
                "false".into()
            },
            entry.cut_reason.clone().unwrap_or_default(),
        ];
        let escaped: Vec<String> = row.iter().map(|v| csv_escape(v)).collect();
        let mut linha = escaped.join(",");
        linha.push('\n');
        linha
    }

    /// Exporta o log em CSV (RFC 4180), com cabeçalho.
    ///
    /// Colunas: `started_at,ended_at,track_code,title_snapshot,
    /// artist_snapshot,sha256_snapshot,item_type,origin,operator,aired,
    /// cut_reason`. Valores com vírgula, aspas ou quebra de linha são
    /// escapados com aspas duplas.
    pub fn to_csv(&self) -> String {
        let mut out = String::new();
        out.push_str(Self::cabecalho_csv());
        for e in &self.entries {
            out.push_str(&Self::linha_csv(e));
        }
        out
    }

    /// Lê um log no formato de [`PlayLog::to_csv`] (o formato que o
    /// Record It! lê do ficheiro do dia). Devolve `Err` com a
    /// mensagem em pt-BR se o cabeçalho não for o esperado ou se uma
    /// linha tiver o nº de colunas errado.
    pub fn from_csv(texto: &str) -> Result<Self, String> {
        let mut linhas = texto.lines();
        let cabecalho = linhas
            .next()
            .ok_or_else(|| "CSV do log vazio.".to_string())?;
        let esperado = "started_at,ended_at,track_code,title_snapshot,artist_snapshot,\
             sha256_snapshot,item_type,origin,operator,aired,cut_reason";
        if cabecalho.trim() != esperado {
            return Err(format!(
                "Cabeçalho do CSV do log inesperado: {cabecalho:?}. Esperado: {esperado:?}."
            ));
        }
        let mut log = PlayLog::new();
        for (idx, linha) in linhas.enumerate() {
            if linha.trim().is_empty() {
                continue;
            }
            let campos = parse_csv_linha(linha);
            if campos.len() != 11 {
                return Err(format!(
                    "Linha {} do CSV do log tem {} colunas (esperadas 11).",
                    idx + 2,
                    campos.len()
                ));
            }
            let origem = match campos[7].as_str() {
                "programado" => QueueOrigin::Programado,
                "manual" => QueueOrigin::Manual,
                "sorteio" => QueueOrigin::Sorteio,
                "emergencia" => QueueOrigin::Emergencia,
                outro => {
                    return Err(format!(
                        "Origem desconhecida na linha {} do CSV do log: {outro:?}.",
                        idx + 2
                    ))
                }
            };
            log.push(PlayLogEntry {
                started_at: campos[0].clone(),
                ended_at: none_se_vazio(&campos[1]),
                track_code: none_se_vazio(&campos[2]),
                title_snapshot: campos[3].clone(),
                artist_snapshot: campos[4].clone(),
                sha256_snapshot: none_se_vazio(&campos[5]),
                item_type: campos[6].clone(),
                origin: origem,
                operator: campos[8].clone(),
                aired: campos[9] == "true",
                cut_reason: none_se_vazio(&campos[10]),
            });
        }
        Ok(log)
    }
}

fn none_se_vazio(valor: &str) -> Option<String> {
    if valor.is_empty() {
        None
    } else {
        Some(valor.to_string())
    }
}

/// Lê uma linha CSV (RFC 4180) em campos (com aspas duplas).
fn parse_csv_linha(linha: &str) -> Vec<String> {
    let mut campos = Vec::new();
    let mut atual = String::new();
    let mut entre_aspas = false;
    let mut chars = linha.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if entre_aspas => {
                if chars.peek() == Some(&'"') {
                    atual.push('"');
                    chars.next();
                } else {
                    entre_aspas = false;
                }
            }
            '"' => entre_aspas = true,
            ',' if !entre_aspas => {
                campos.push(std::mem::take(&mut atual));
            }
            _ => atual.push(c),
        }
    }
    campos.push(atual);
    campos
}

fn csv_escape(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') || value.contains('\r') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}
