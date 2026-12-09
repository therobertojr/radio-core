//! Fila de execução do Play It!.
//!
//! A fila é a ordem do que vai ao ar. As fontes, por prioridade
//! (guia §4.2), são: (1) mapa/grade do dia, (2) inserção manual do
//! operador, (3) sorteio automático quando a fila esvazia, (4) fila
//! de emergência.
//!
//! # Regra de ouro: um ficheiro em falta nunca trava a fila
//!
//! Se um item não tiver ficheiro (ou o ficheiro estiver corrompido), o
//! motor **salta o item, regista no log e segue para o próximo** — nunca
//! congela a fila e nunca deixa o ar em silêncio por causa disso. É o
//! método [`PlayQueue::skip_missing`] que aplica esta regra: a aplicação
//! resolve código → ficheiro (a pasta registada é a verdade) e passa um
//! predicado; o `core` remove os itens sem ficheiro e devolve-os para
//! que a aplicação os registe no log. O `core` nunca toca no disco aqui
//! — a verificação de ficheiros pertence à camada da aplicação.
//!
//! Um único caminho canónico por ação (guia §3.2): UI, botoneira, mapa e
//! rede inserem na fila pelo mesmo `push`/`push_front`.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Tipo de item da fila
/// (música, comercial, vinheta, hora certa, texto, trilha).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueueItemKind {
    /// Música.
    Musica,
    /// Comercial / spot.
    Comercial,
    /// Vinheta genérica.
    Vinheta,
    /// Vinheta de hora certa.
    VinhetaHoraCerta,
    /// Hora certa (voz).
    HoraCerta,
    /// Texto ao vivo (teleprompter).
    TextoAoVivo,
    /// Trilha (música de fundo).
    Trilha,
    /// Programa (ex.: Voz do Brasil, programa gravado).
    Programa,
    /// Fonte externa (stream ou entrada de áudio).
    Externo,
    /// Pausa manual (item 2 do feedback v0.1.0): segura a
    /// programação sem áudio até o operador a pular. Não tem
    /// ficheiro nem duração — o motor segura o ar nela e só o
    /// Pular retoma a programação. Só existe por inserção manual
    /// (Spaces/fila); nunca vem do mapa `.txt`.
    Pausa,
}

/// Origem de um item da fila — registada no log de execução para a
/// auditoria (como nos “Blocos Executados” do relatório de execução).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueueOrigin {
    /// Veio do mapa/grade do dia.
    Programado,
    /// Inserido à mão pelo operador/locutor (ou pela botoneira).
    Manual,
    /// Sorteio automático (fila esvaziou).
    Sorteio,
    /// Fila de emergência (silêncio ou falha).
    Emergencia,
}

impl QueueOrigin {
    /// Nome curto e estável, usado no CSV do log (`"programado"`, ...).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Programado => "programado",
            Self::Manual => "manual",
            Self::Sorteio => "sorteio",
            Self::Emergencia => "emergencia",
        }
    }
}

/// Um item da fila de execução.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItem {
    /// Tipo de item.
    pub kind: QueueItemKind,
    /// Código do item no mapa/pasta (ex.: `"55"`), quando aplicável.
    pub code: Option<String>,
    /// Título a mostrar no “No Ar” (título da faixa ou descrição do item).
    pub title: String,
    /// De onde veio o item (mapa, manual, sorteio, emergência).
    pub origin: QueueOrigin,
    /// ID do bloco operacional a que o item pertence, quando aplicável.
    pub block_id: Option<String>,
}

impl QueueItem {
    /// Cria um item sem código e sem bloco associado.
    pub fn new(kind: QueueItemKind, title: impl Into<String>, origin: QueueOrigin) -> Self {
        Self {
            kind,
            code: None,
            title: title.into(),
            origin,
            block_id: None,
        }
    }
}

/// Fila de execução (FIFO) do Play It!.
///
/// O primeiro item é o próximo a ir ao ar. `push` mete no fim,
/// `push_front` mete já a seguir ao item atual (inserção urgente do
/// operador, sem parar o ar).
#[derive(Debug, Default)]
pub struct PlayQueue {
    items: VecDeque<QueueItem>,
}

impl PlayQueue {
    /// Cria uma fila vazia.
    pub fn new() -> Self {
        Self::default()
    }

    /// Mete um item no fim da fila.
    pub fn push(&mut self, item: QueueItem) {
        self.items.push_back(item);
    }

    /// Mete um item no início da fila (a seguir ao item atual).
    pub fn push_front(&mut self, item: QueueItem) {
        self.items.push_front(item);
    }

    /// Remove o item na posição `index` (0 = próximo a ir ao ar).
    /// Devolve o item removido, ou `None` se o índice não existir.
    pub fn remove(&mut self, index: usize) -> Option<QueueItem> {
        self.items.remove(index)
    }

    /// Pula o próximo item sem o tocar. Devolve o item saltado, para que
    /// a aplicação o registe no log.
    pub fn skip(&mut self) -> Option<QueueItem> {
        self.items.pop_front()
    }

    /// Vê o próximo item sem o remover.
    pub fn peek(&self) -> Option<&QueueItem> {
        self.items.front()
    }

    /// Esvazia a fila.
    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Número de itens na fila.
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// `true` se a fila estiver vazia.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Itera os itens por ordem de execução, sem os remover.
    pub fn iter(&self) -> impl Iterator<Item = &QueueItem> {
        self.items.iter()
    }

    /// Salta os itens sem ficheiro — **sem nunca travar a fila**.
    ///
    /// Remove da fila todos os itens para os quais `file_exists`
    /// devolver `false` e devolve-os, por ordem, para que a aplicação os
    /// registe no log de execução (item saltado + motivo). Os restantes
    /// ficam na mesma ordem.
    ///
    /// A aplicação é que resolve código → ficheiro (a pasta registada é
    /// a verdade) e implementa o predicado — por exemplo, verificando se
    /// o ficheiro do `code` existe na pasta correspondente. O `core`
    /// nunca lê o disco aqui.
    pub fn skip_missing(&mut self, file_exists: impl Fn(&QueueItem) -> bool) -> Vec<QueueItem> {
        let mut missing = Vec::new();
        self.items.retain(|item| {
            // A pausa manual não tem ficheiro — nunca é "em falta".
            if item.kind == QueueItemKind::Pausa || file_exists(item) {
                true
            } else {
                missing.push(item.clone());
                false
            }
        });
        missing
    }
}

impl Iterator for PlayQueue {
    type Item = QueueItem;

    /// Tira o próximo item da fila para ir ao ar.
    fn next(&mut self) -> Option<QueueItem> {
        self.items.pop_front()
    }
}
