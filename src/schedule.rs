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
    /// dia seguinte depois de ele terminar (ver a análise dos
    /// sistemas de referência §3).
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

// ─── Bloqueios de repetição (P0-10, G3) ─────────────────────────────
// A validação AVISA, não impede: quando um dia de programação é
// carregado, a quebra de uma regra é assinalada com um triângulo
// colorido sobre o áudio e uma mensagem ao passar o rato — o
// bloqueio não impede que a música seja adicionada, serve para
// orientar o programador. É o oposto do filtro do motor
// (`engine.rs`: histórico dos últimos 20 ficheiros), que impõe a
// não-repetição silenciosamente ao sortear. Os dois mecanismos
// medem coisas diferentes: o motor conta ficheiros recentes (os
// últimos 20, sem relógio) e a validação mede minutos entre
// veiculações — por isso os valores por omissão aqui vêm das regras
// da grade (`sem_repetir_2h` / `sem_repetir_artista_1h`), não do
// histórico do motor.

/// Bloqueios de repetição configuráveis (P0-10, G3).
///
/// Dois níveis, como na referência: o bloqueio **padrão** (a mesma
/// música) e os bloqueios **específicos** (o mesmo artista — em v1 só
/// artista; bloqueios por lista ou por mídia individual ficam para o
/// P1). Os valores por omissão são os das regras da grade que já
/// existem (`sem_repetir_2h` = 120 min, `sem_repetir_artista_1h` =
/// 60 min — ver `GradeRule` em `map_parser.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BloqueiosRepeticao {
    /// Minutos mínimos antes de a mesma música voltar a ser
    /// programada (bloqueio padrão). Por omissão 120.
    #[serde(default = "bloqueio_padrao_musica_min")]
    pub mesma_musica_min: u32,
    /// Minutos mínimos antes de o mesmo artista voltar a ser
    /// programado (bloqueio específico). Por omissão 60.
    #[serde(default = "bloqueio_padrao_artista_min")]
    pub mesmo_artista_min: u32,
}

/// Valor por omissão de [`BloqueiosRepeticao::mesma_musica_min`]:
/// 120 min (a regra `sem_repetir_2h` da grade).
pub fn bloqueio_padrao_musica_min() -> u32 {
    120
}

/// Valor por omissão de [`BloqueiosRepeticao::mesmo_artista_min`]:
/// 60 min (a regra `sem_repetir_artista_1h` da grade).
pub fn bloqueio_padrao_artista_min() -> u32 {
    60
}

impl Default for BloqueiosRepeticao {
    fn default() -> Self {
        Self {
            mesma_musica_min: bloqueio_padrao_musica_min(),
            mesmo_artista_min: bloqueio_padrao_artista_min(),
        }
    }
}

/// Cor do triângulo de aviso da validação (o código visual da
/// referência, G3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CorAviso {
    /// Bloqueio específico quebrado (mesmo artista).
    Amarelo,
    /// Bloqueio padrão quebrado (mesma música).
    Vermelho,
    /// Código sem pasta/ficheiro.
    Branco,
    /// Impossível sortear sem quebrar (poucos ficheiros no bloco).
    Azul,
}

impl CorAviso {
    /// Nome curto e estável (`"amarelo"`, `"vermelho"`, ...).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Amarelo => "amarelo",
            Self::Vermelho => "vermelho",
            Self::Branco => "branco",
            Self::Azul => "azul",
        }
    }
}

/// Um item resolvido da grade/mapa do dia, para validar bloqueios.
///
/// É o que a aplicação passa ao validador: a lista concreta do dia
/// (título/artista/hora). Nos itens fixos do mapa o título/artista
/// vem do ficheiro resolvido; nos sorteios da grade, da simulação do
/// dia (P1, "Pré-visualizar dia") — sem a lista resolvida não há
/// repetição que validar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemGradeValidacao {
    /// Título do item (nome do ficheiro ou do cadastro), para
    /// comparar repetições da mesma música.
    pub titulo: String,
    /// Artista (ID3), quando conhecido. `None` = sem metadados — e
    /// nesse caso não há verificação de artista (o núcleo, em v1,
    /// não tem metadados de artista: ver `engine.rs`).
    pub artista: Option<String>,
    /// Minuto de agenda (minutos desde as 00:00 do dia da grade,
    /// podendo passar de 1440 na madrugada).
    pub minuto_agenda: u32,
    /// Código do mapa (`"55"`, `"MUS:1234"`, …), quando o item vem
    /// de um código. `None` nos sorteios da grade.
    pub codigo: Option<String>,
    /// `false` = o código não tem pasta nem ficheiro (triângulo
    /// branco). Só vale com `codigo`: um sorteio sem ficheiro é
    /// outra situação (o motor salta-o) e não é assinalado aqui.
    pub tem_ficheiro: bool,
}

/// Um aviso de bloqueio/repetição, com a cor do triângulo e a
/// mensagem a mostrar ao passar o rato.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvisoBloqueio {
    /// Cor do triângulo (amarelo/vermelho/branco/azul).
    pub cor: CorAviso,
    /// Mensagem ao passar o rato (pt-BR).
    pub mensagem: String,
    /// Minuto de agenda do item assinalado.
    pub minuto_agenda: u32,
    /// Título do item assinalado.
    pub titulo: String,
}

/// "HH:MM" de um minuto de agenda; na madrugada do dia seguinte
/// (≥ 1440) acrescenta " (dia seguinte)".
fn formatar_minuto_agenda(minuto_agenda: u32) -> String {
    let hora = (minuto_agenda % 1440) / 60;
    let minuto = minuto_agenda % 60;
    if minuto_agenda >= 1440 {
        format!("{hora:02}:{minuto:02} (dia seguinte)")
    } else {
        format!("{hora:02}:{minuto:02}")
    }
}

/// Normaliza um título/artista para comparar repetições
/// (maiúsculas/minúsculas e espaços nas pontas não contam). Título
/// vazio não é comparável — dois itens sem título não são "a mesma
/// música".
fn normalizar_para_comparar(texto: &str) -> String {
    texto.trim().to_ascii_lowercase()
}

/// Valida repetições numa lista de itens resolvidos do dia contra os
/// bloqueios configuráveis (P0-10, G3).
///
/// Devolve um aviso por item e por regra quebrada, por ordem de hora:
/// **vermelho** quando a mesma música volta dentro de
/// `mesma_musica_min` (bloqueio padrão); **amarelo** quando o mesmo
/// artista volta dentro de `mesmo_artista_min` (bloqueio específico)
/// — se o item já é vermelho, o amarelo não se repete, porque a
/// mesma música é do mesmo artista; **branco** quando o código não
/// tem pasta nem ficheiro. A validação AVISA, não impede: quem chama
/// decide o que fazer com os avisos (mostrá-los com triângulos, sem
/// bloquear a gravação).
pub fn validar_bloqueios(
    itens: &[ItemGradeValidacao],
    bloqueios: &BloqueiosRepeticao,
) -> Vec<AvisoBloqueio> {
    let mut ordenados: Vec<&ItemGradeValidacao> = itens.iter().collect();
    ordenados.sort_by_key(|i| i.minuto_agenda);
    let mut avisos: Vec<AvisoBloqueio> = Vec::new();
    for (idx, item) in ordenados.iter().enumerate() {
        let hora = formatar_minuto_agenda(item.minuto_agenda);
        if item.codigo.is_some() && !item.tem_ficheiro {
            avisos.push(AvisoBloqueio {
                cor: CorAviso::Branco,
                mensagem: format!(
                    "O código {} não está associado a nenhum conteúdo (sem pasta nem ficheiro) — o item vai ser saltado no ar.",
                    item.codigo.as_deref().unwrap_or("?")
                ),
                minuto_agenda: item.minuto_agenda,
                titulo: item.titulo.clone(),
            });
        }
        let titulo = normalizar_para_comparar(&item.titulo);
        if titulo.is_empty() {
            continue;
        }
        let mut vermelho = false;
        for anterior in &ordenados[..idx] {
            let delta = item.minuto_agenda.saturating_sub(anterior.minuto_agenda);
            if delta < bloqueios.mesma_musica_min
                && normalizar_para_comparar(&anterior.titulo) == titulo
            {
                avisos.push(AvisoBloqueio {
                    cor: CorAviso::Vermelho,
                    mensagem: format!(
                        "A mesma música (\"{}\") volta às {hora}, só {delta} min depois — o bloqueio padrão é de {} min.",
                        item.titulo, bloqueios.mesma_musica_min
                    ),
                    minuto_agenda: item.minuto_agenda,
                    titulo: item.titulo.clone(),
                });
                vermelho = true;
                break;
            }
        }
        if vermelho {
            continue;
        }
        let artista = item.artista.as_deref().map(normalizar_para_comparar);
        let Some(artista) = artista.filter(|a| !a.is_empty()) else {
            continue;
        };
        for anterior in &ordenados[..idx] {
            let delta = item.minuto_agenda.saturating_sub(anterior.minuto_agenda);
            let artista_anterior = anterior
                .artista
                .as_deref()
                .map(normalizar_para_comparar)
                .unwrap_or_default();
            if delta < bloqueios.mesmo_artista_min && artista_anterior == artista {
                avisos.push(AvisoBloqueio {
                    cor: CorAviso::Amarelo,
                    mensagem: format!(
                        "O mesmo artista ({}) volta às {hora}, só {delta} min depois — o bloqueio específico é de {} min.",
                        item.artista.as_deref().unwrap_or("?"),
                        bloqueios.mesmo_artista_min
                    ),
                    minuto_agenda: item.minuto_agenda,
                    titulo: item.titulo.clone(),
                });
                break;
            }
        }
    }
    avisos
}

/// Um bloco da grade para validar se é possível preenchê-lo sem
/// quebrar os bloqueios (triângulo azul).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlocoParaValidacao {
    /// Nome a mostrar ao operador (ex.: `"Manhã"`).
    pub nome: String,
    /// Início do bloco, em minutos de agenda.
    pub inicio_agenda: u32,
    /// Fim do bloco, em minutos de agenda.
    pub fim_agenda: u32,
    /// Nº de ficheiros distintos na pasta do bloco.
    pub ficheiros_disponiveis: usize,
    /// Duração média de uma música, em minutos — estimativa para
    /// contar as posições a preencher (3 por omissão nos testes).
    pub duracao_media_musica_min: u32,
    /// `true` quando a regra do bloco proíbe repetições
    /// (`sem_repetir_2h` / `sem_repetir_artista_1h`).
    pub exige_sem_repetir: bool,
}

/// Valida se um bloco pode ser preenchido sem quebrar os bloqueios
/// (P0-10, G3 — triângulo azul).
///
/// Conta as posições a preencher (duração do bloco / duração média
/// de uma música, por cima) e compara com os ficheiros distintos da
/// pasta: se faltam ficheiros para preencher o bloco sem repetir,
/// é impossível sortear sem quebrar — devolve o aviso azul. Sem
/// ficheiros nenhuns (`ficheiros_disponiveis == 0`) devolve `None`:
/// isso é código sem ficheiro (triângulo branco), não impossibilidade
/// de sorteio. Sem regra de não-repetição, também `None`.
pub fn validar_bloco_pode_quebrar(bloco: &BlocoParaValidacao) -> Option<AvisoBloqueio> {
    if !bloco.exige_sem_repetir || bloco.ficheiros_disponiveis == 0 {
        return None;
    }
    let duracao = bloco.fim_agenda.saturating_sub(bloco.inicio_agenda);
    let media = bloco.duracao_media_musica_min.max(1);
    let posicoes = duracao.div_ceil(media);
    if posicoes as usize > bloco.ficheiros_disponiveis {
        Some(AvisoBloqueio {
            cor: CorAviso::Azul,
            mensagem: format!(
                "Bloco {} ({}–{}): só {} ficheiros distintos para ~{posicoes} posições — impossível preencher sem repetir (a grade exige não repetir).",
                bloco.nome,
                formatar_minuto_agenda(bloco.inicio_agenda),
                formatar_minuto_agenda(bloco.fim_agenda),
                bloco.ficheiros_disponiveis
            ),
            minuto_agenda: bloco.inicio_agenda,
            titulo: bloco.nome.clone(),
        })
    } else {
        None
    }
}

/// Validação completa do dia: repetições nos itens resolvidos +
/// blocos impossíveis de preencher sem quebrar. Os avisos vêm por
/// ordem de hora (os azuis, de bloco, na hora de início do bloco).
pub fn validar_grade_dia(
    itens: &[ItemGradeValidacao],
    blocos: &[BlocoParaValidacao],
    bloqueios: &BloqueiosRepeticao,
) -> Vec<AvisoBloqueio> {
    let mut avisos = validar_bloqueios(itens, bloqueios);
    avisos.extend(blocos.iter().filter_map(validar_bloco_pode_quebrar));
    avisos.sort_by_key(|a| a.minuto_agenda);
    avisos
}
