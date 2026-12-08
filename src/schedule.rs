//! Grade do dia: blocos operacionais com relógio.
//!
//! Um bloco tem um ID próprio, um intervalo e um modo (guia §4.2):
//!
//! - [`BlockMode::Fixo`] — começa à hora exata, corta o item anterior.
//! - [`BlockMode::Locked`] — não pode ser editado enquanto está no ar.
//! - [`BlockMode::Descarte`] — corta a sobra para fechar o bloco na hora.
//!
//! Os tempos são minutos desde as 00:00 (`06:00` = 360). O relógio
//! monotónico comanda a fila; o relógio de parede só serve para exibir a
//! hora e para os blocos `Fixo` (guia §4.3).

use serde::{Deserialize, Serialize};

/// Modo de relógio operacional de um bloco (guia §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlockMode {
    /// Começa à hora exata, cortando o item anterior.
    Fixo,
    /// Não pode ser editado enquanto está no ar.
    Locked,
    /// Corta a sobra para fechar o bloco na hora certa.
    Descarte,
}

impl BlockMode {
    /// Nome curto e estável, usado em ficheiros/JSON (`"fixo"`, ...).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Fixo => "fixo",
            Self::Locked => "locked",
            Self::Descarte => "descarte",
        }
    }
}

/// Um bloco da grade do dia, identificado por um ID próprio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    /// ID próprio do bloco (ex.: `"manha-06-09"`).
    pub id: String,
    /// Nome a mostrar ao operador (ex.: `"Manhã"`).
    pub name: String,
    /// Início do bloco, em minutos desde as 00:00.
    pub start_minutes: u16,
    /// Fim do bloco, em minutos desde as 00:00.
    pub end_minutes: u16,
    /// Modo de relógio operacional do bloco.
    pub mode: BlockMode,
}

impl Block {
    /// Duração do bloco, em minutos (0 se o intervalo for inválido).
    pub fn duration_minutes(&self) -> u16 {
        self.end_minutes.saturating_sub(self.start_minutes)
    }

    /// `true` se o minuto `minutes` (desde as 00:00) cair dentro do
    /// bloco (início incluído, fim excluído).
    pub fn contains(&self, minutes: u16) -> bool {
        minutes >= self.start_minutes && minutes < self.end_minutes
    }
}

/// A grade de um dia: data + blocos por ordem.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Schedule {
    /// Data da grade, em `AAAA-MM-DD` (ex.: `"2026-12-08"`).
    pub date: String,
    /// Blocos do dia, por ordem.
    pub blocks: Vec<Block>,
}

impl Schedule {
    /// O bloco que cobre o minuto `minutes` (desde as 00:00), se houver.
    pub fn block_at(&self, minutes: u16) -> Option<&Block> {
        self.blocks.iter().find(|b| b.contains(minutes))
    }
}
