//! Grade do dia: blocos operacionais com relógio.
//!
//! Um bloco tem um ID próprio, um intervalo e um modo (guia §4.2):
//!
//! - [`BlockMode::Normal`] — segue a fila em sequência; se atrasar,
//!   começa atrasado e o atraso fica no log (sem recuperação).
//! - [`BlockMode::Fixo`] — começa à hora exata, corta o item anterior.
//! - [`BlockMode::Locked`] — não pode ser editado enquanto está no ar.
//! - [`BlockMode::Descarte`] — espera o item actual terminar e
//!   descarta as inserções que ultrapassam o início do próximo bloco.
//!
//! Os tempos são minutos desde as 00:00 (`06:00` = 360). O relógio
//! monotónico comanda a fila; o relógio de parede só serve para exibir a
//! hora e para os blocos `Fixo` (guia §4.3).
//!
//! **Blocos noturnos (AU-A13):** fim ≤ início significa travessia da
//! meia-noite — a grade do dia D cobre 22:00 de D até 06:00 de D+1, e
//! a madrugada pertence ao dia anterior. Os métodos `*_agenda`
//! trabalham em minutos de agenda (minutos desde as 00:00 do dia da
//! grade, podendo passar de 1440), para o motor decidir sem ambiguidade
//! a que dia pertence a madrugada.

use crate::map_parser::{GradeBlock, MapEntry};
use serde::{Deserialize, Serialize};

/// Modo de relógio operacional de um bloco (guia §4.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BlockMode {
    /// Bloco normal: segue a fila em sequência, sem corte nem
    /// descarte. É o modo por omissão — um bloco sem `FIXO` nem
    /// `DESCARTE` é normal.
    #[default]
    Normal,
    /// Começa à hora exata, cortando o item anterior.
    Fixo,
    /// Não pode ser editado enquanto está no ar.
    Locked,
    /// Corta a sobra para fechar o bloco na hora certa.
    Descarte,
}

impl BlockMode {
    /// Nome curto e estável, usado em ficheiros/JSON
    /// (`"normal"`, `"fixo"`, ...).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Fixo => "fixo",
            Self::Locked => "locked",
            Self::Descarte => "descarte",
        }
    }

    /// Lê o nome curto (`"fixo"`, `"descarte"`, `"locked"`,
    /// `"normal"` — sem sensibilidade a maiúsculas). É a leitura do
    /// segmento `MODO=` das linhas `BLOCO` da grade e dos marcadores
    /// de modo do mapa (`HH:MM FIXO`); `None` para texto desconhecido.
    pub fn de_texto(texto: &str) -> Option<Self> {
        match texto.trim().to_ascii_lowercase().as_str() {
            "normal" => Some(Self::Normal),
            "fixo" => Some(Self::Fixo),
            "locked" | "bloqueado" => Some(Self::Locked),
            "descarte" => Some(Self::Descarte),
            _ => None,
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
    /// `true` se o bloco atravessar a meia-noite (fim ≤ início,
    /// ex.: `22:00-06:00`). A madrugada pertence ao dia anterior.
    pub fn atravessa_meia_noite(&self) -> bool {
        self.end_minutes <= self.start_minutes
    }

    /// Duração do bloco, em minutos. Num bloco noturno, o fim é no
    /// dia seguinte (ex.: `22:00-06:00` = 480 min; fim == início =
    /// 24 h).
    pub fn duration_minutes(&self) -> u16 {
        if self.end_minutes > self.start_minutes {
            self.end_minutes - self.start_minutes
        } else {
            self.end_minutes + 1440 - self.start_minutes
        }
    }

    /// `true` se o minuto `minutes` (desde as 00:00) cair dentro do
    /// bloco (início incluído, fim excluído). Num bloco noturno,
    /// cobre o fim do dia e o início do dia seguinte.
    pub fn contains(&self, minutes: u16) -> bool {
        if self.end_minutes > self.start_minutes {
            minutes >= self.start_minutes && minutes < self.end_minutes
        } else {
            minutes >= self.start_minutes || minutes < self.end_minutes
        }
    }

    /// Início do bloco em minutos de agenda (minutos desde as 00:00
    /// do dia da grade). Igual a `start_minutes`.
    pub fn inicio_agenda(&self) -> u32 {
        self.start_minutes as u32
    }

    /// Fim do bloco em minutos de agenda. Num bloco noturno, o fim é
    /// no dia seguinte (ex.: `22:00-06:00` → 1800).
    pub fn fim_agenda(&self) -> u32 {
        if self.end_minutes > self.start_minutes {
            self.end_minutes as u32
        } else {
            self.end_minutes as u32 + 1440
        }
    }

    /// `true` se o minuto de agenda `agenda_min` (minutos desde as
    /// 00:00 do dia da grade, podendo passar de 1440) cair dentro do
    /// bloco. Ao contrário de [`Block::contains`], isto não é
    /// ambíguo na madrugada: 01:00 do dia D (`agenda_min` 60) **não**
    /// está no bloco noturno do dia D — está no do dia D-1.
    pub fn contem_agenda(&self, agenda_min: u32) -> bool {
        agenda_min >= self.inicio_agenda() && agenda_min < self.fim_agenda()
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

/// Minutos de agenda de um item fixo da grade (`06:05 MUS:1234` —
/// A1): a madrugada de um item antes do fim do bloco noturno pertence
/// ao dia seguinte (+1440) — a mesma regra de
/// [`PlayoutEngine::minutos_agenda_de_entrada`], aqui como função pura
/// sobre a agenda, para o motor e a aplicação a partilharem. Sem
/// agenda (ou sem bloco noturno), vale o minuto do dia.
pub fn minutos_agenda_de_item_fixo(agenda: Option<&Schedule>, time_minutes: u16) -> u32 {
    if let Some(agenda) = agenda {
        if let Some(noturno) = agenda.bloco_noturno() {
            if time_minutes < noturno.end_minutes {
                return time_minutes as u32 + 1440;
            }
        }
    }
    time_minutes as u32
}

/// Itens fixos de uma grade ordenados por minuto de agenda (A1):
/// cada item vira `(minuto de agenda, entrada)`, por ordem de hora,
/// pronto para o motor os enfileirar
/// ([`PlayoutEngine::carregar_grade_com_itens`]).
pub fn itens_fixos_por_agenda(
    agenda: Option<&Schedule>,
    itens: &[MapEntry],
) -> Vec<(u32, MapEntry)> {
    let mut ordenados: Vec<(u32, MapEntry)> = itens
        .iter()
        .map(|entrada| {
            (
                minutos_agenda_de_item_fixo(agenda, entrada.time_minutes),
                entrada.clone(),
            )
        })
        .collect();
    ordenados.sort_by_key(|(minuto, _)| *minuto);
    ordenados
}

impl Schedule {
    /// O bloco que cobre o minuto `minutes` (desde as 00:00), se houver.
    pub fn block_at(&self, minutes: u16) -> Option<&Block> {
        self.blocks.iter().find(|b| b.contains(minutes))
    }

    /// O bloco que cobre o minuto de agenda `agenda_min` (minutos
    /// desde as 00:00 do dia da grade, podendo passar de 1440), se
    /// houver. É a lookup que o agendador usa — sem a ambiguidade da
    /// madrugada de [`Schedule::block_at`].
    pub fn bloco_em(&self, agenda_min: u32) -> Option<&Block> {
        self.blocks.iter().find(|b| b.contem_agenda(agenda_min))
    }

    /// O próximo bloco a começar a partir do minuto de agenda
    /// `agenda_min` (inclusive), se houver. Serve o disparo automático:
    /// com o motor parado, o próximo bloco dispara sozinho à hora.
    pub fn proximo_bloco_apos(&self, agenda_min: u32) -> Option<&Block> {
        self.blocks
            .iter()
            .filter(|b| b.inicio_agenda() >= agenda_min)
            .min_by_key(|b| b.inicio_agenda())
    }

    /// O bloco noturno do dia (fim ≤ início), se houver — a grade só
    /// tem um, por construção. A aplicação só troca para a agenda do
    /// dia seguinte depois de ele terminar (ver
    /// `decisoes-playlist-analise.md` §3).
    pub fn bloco_noturno(&self) -> Option<&Block> {
        self.blocks.iter().find(|b| b.atravessa_meia_noite())
    }

    /// Uma agenda a partir dos blocos de uma grade musical
    /// ([`GradeBlock`]): cada bloco da grade vira um bloco operacional
    /// com o modo lido no segmento `MODO=` da linha `BLOCO`
    /// (`fixo`/`descarte`/`locked`/`normal`; sem `MODO=`, normal) —
    /// é assim que o operador cria blocos FIXO/DESCARTE/LOCKED: o
    /// motor honra o modo em `verificar_agendador` (FIXO corta,
    /// DESCARTE descarta a sobra) e em mover/remover da fila
    /// (LOCKED não se edita no ar). O ID é `grade-HH:MM` e o nome é
    /// a pasta do bloco.
    pub fn a_partir_da_grade(date: impl Into<String>, blocos: &[GradeBlock]) -> Self {
        let blocks = blocos
            .iter()
            .map(|b| Block {
                id: format!("grade-{:02}:{:02}", b.start_hour(), b.start_minute()),
                name: b.folder.clone(),
                start_minutes: b.start_minutes,
                end_minutes: b.end_minutes,
                mode: b.modo,
            })
            .collect();
        Self {
            date: date.into(),
            blocks,
        }
    }
}
