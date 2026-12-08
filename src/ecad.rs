//! Registo ECAD — validação e exportação `.exp`.
//!
//! # ⚠️ AVISO EM DESTAQUE — LER ANTES DE USAR
//!
//! **O layout real do ficheiro `.exp` ainda NÃO foi confirmado com o
//! ECAD nem com um ficheiro `.exp` real da emissora. Por isso, este
//! módulo NÃO inventa o layout definitivo.**
//!
//! [`to_exp_line`] valida o registo e, enquanto o layout não for
//! confirmado, devolve sempre `Err` a explicar o bloqueio — de propósito.
//! Não “completar” esta função a adivinhar o formato: um `.exp` com o
//! layout errado é pior do que nenhum `.exp`, porque pode ser rejeitado
//! (ou aceite com dados errados) sem ninguém perceber.
//!
//! **O que falta fazer (decisão humana, guia §8.5):** confirmar o layout
//! atual com o ECAD ou com um `.exp` real da emissora, documentá-lo em
//! `docs/FORMATO-ECAD.md` e só depois implementar `to_exp_line` — com
//! testes contra um `.exp` real.
//!
//! O que já funciona: [`validate_ecad_record`] verifica se um registo tem
//! os dados mínimos (título, artista, duração) para entrar no relatório.
//! O relatório ECAD nasce do log de execução ([`crate::play_log`]),
//! cruzado com o cadastro (ID3 + SHA-256) — nunca só da grade planeada.

use serde::{Deserialize, Serialize};

/// Um registo musical para o relatório ECAD.
///
/// A duração vem do log de execução / do cadastro; o título e o artista
/// são os valores guardados no cadastro (cópia da ID3 no momento do
/// registo — a ID3 pode estar errada, por isso o relatório deve assinalar
/// divergências em vez de as esconder; guia §6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EcadRecord {
    /// Título da música.
    pub title: String,
    /// Artista / intérprete.
    pub artist: String,
    /// Duração executada, em milissegundos.
    pub duration_ms: u64,
    /// Álbum, quando conhecido.
    pub album: Option<String>,
}

/// Valida um registo ECAD e devolve a lista de erros (em pt-BR).
///
/// Um registo válido é o mínimo para entrar no relatório: título e
/// artista não vazios e duração maior que zero. Devolve uma lista vazia
/// quando o registo está válido.
pub fn validate_ecad_record(record: &EcadRecord) -> Vec<String> {
    let mut errors = Vec::new();
    if record.title.trim().is_empty() {
        errors.push("Título vazio: o registo ECAD precisa do título da música.".to_string());
    }
    if record.artist.trim().is_empty() {
        errors.push("Artista vazio: o registo ECAD precisa do artista/intérprete.".to_string());
    }
    if record.duration_ms == 0 {
        errors.push(
            "Duração zero: o registo ECAD precisa da duração executada em milissegundos."
                .to_string(),
        );
    }
    errors
}

/// Converte um registo validado numa linha do ficheiro `.exp`.
///
/// # ⚠️ NÃO IMPLEMENTADO DE PROPÓSITO
///
/// O layout real do `.exp` **ainda precisa de ser confirmado com o ECAD
/// / com um ficheiro `.exp` real da emissora** (ver o cabeçalho deste
/// módulo e `docs/FORMATO-ECAD.md`). Até lá, esta função devolve sempre
/// `Err` — primeiro com os erros de validação, se o registo for inválido,
/// e depois com a explicação do bloqueio.
///
/// Não inventar o layout definitivo.
pub fn to_exp_line(record: &EcadRecord) -> Result<String, String> {
    let errors = validate_ecad_record(record);
    if !errors.is_empty() {
        return Err(format!("Registo ECAD inválido: {}", errors.join(" ")));
    }
    Err(
        "Layout do ficheiro .exp ainda NÃO confirmado com o ECAD nem com um \
         ficheiro .exp real da emissora — ver docs/FORMATO-ECAD.md. \
         Não foi gerada nenhuma linha .exp; confirmar o layout antes de \
         implementar esta função."
            .to_string(),
    )
}
