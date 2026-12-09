//! Motor de playout do Play It! (Prompt 2 — guia §4.2, §8.4).
//!
//! O motor é **puro** (`radio-core`, sem Tauri, sem SO): recebe PCM
//! já decodificado, mistura-o e devolve-o. Quem decodifica é o
//! [`Decodificador`] (Symphonia por omissão —
//! [`DecodificadorSymphonia`]) e quem põe o som na placa é a camada
//! da aplicação (cpal + ring buffer, ver `play-it/src-tauri`).
//!
//! # Como o som chega ao ar
//!
//! ```text
//! mapa .txt ──parse──▶ itens ──resolver──▶ ficheiros ──decode──▶ PCM
//!                                                            │
//! produtor (thread de trabalho):  engine.renderizar(n) ──▶ RingBuffer
//!                                                            │
//! callback cpal (nunca aloca/lock/lê ficheiros): RingBuffer.drenar ──▶ placa
//! ```
//!
//! # Regras duras (guia §3.2, §4.3)
//!
//! - Falha de um ficheiro **nunca** para o ar: o item é saltado,
//!   registado no log e o motor segue para o próximo.
//! - Silêncio > N segundos → fila de emergência + alerta no log.
//! - O log de execução ([`PlayLog`]) é a fonte da verdade do que foi
//!   ao ar — é ele que o Record It! lê depois (guia §6.3).
//! - Pontos não-destrutivos ([`CuePoints`]: início/fim, fades) são
//!   aplicados na mistura; o ficheiro original nunca é reescrito.
//! - A próxima faixa é pré-carregada para o crossfade/gapless não
//!   esperar por decode — em duas fases (H25):
//!   [`PlayoutEngine::preparar_precarga`] escolhe o item (barato,
//!   sem decodificar) e [`PlayoutEngine::instalar_precarga`] instala
//!   o áudio já decodificado. A aplicação decodifica **sem segurar
//!   o lock do motor** — o decode síncrono de um Opus inteiro, com o
//!   lock retido, bloqueava as polls de 1 Hz, o Pular e o FIXO.
//!   [`PlayoutEngine::precarregar_proximo`] continua a existir como
//!   atalho síncrono (decode imediato), para quem pode pagá-lo.

//!
//! # O que este motor NÃO faz
//!
//! Não abre dispositivos de áudio nem lê ficheiros `.txt` do disco
//! (o mapa chega como `&str` já lido pela aplicação). Não corre
//! threads: a aplicação é que chama `renderizar` na thread produtora
//! e conduz a pré-carga em duas fases (`preparar_precarga` → decode
//! sem o lock → `instalar_precarga`) quando o item atual está a tocar.

use crate::agendador::{minutos_agenda, minutos_dia_de_iso};
use crate::audio::Clock;
use crate::codigos::RegistroCodigos;
use crate::decode::{decode_file, DecodeError, DecodedAudio};
use crate::map_parser::{
    parse_map_com_registro, GradeBlock, GradeRule, MapEntry, MapItem, MapItemKind, ParseError,
};
use crate::play_log::{PlayLog, PlayLogEntry};
use crate::queue::{QueueItem, QueueItemKind, QueueOrigin};
use crate::registro_ficheiros::{mesmo_caminho, RegistroFicheiros};
use crate::resolver::{Resolucao, Resolver};
use crate::schedule::{
    itens_fixos_por_agenda, minutos_agenda_de_item_fixo, Block, BlockMode, Schedule,
};
use crate::track::{CuePoints, Track};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

/// Regras de mistura por tipo de material (guia §4.2, AU-M9).
///
/// - música→música: crossfade (`musica_musica_ms`);
/// - comercial→música e música→comercial: corte limpo (o comercial
///   não entra em fade sobre a música anterior);
/// - vinheta↔música: crossfade (a vinheta soa sobre a intro);
/// - restantes transições (ex.: vinheta→comercial): crossfade geral
///   (`crossfade_ms`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegrasMistura {
    /// Crossfade música→música (ms). Por omissão: 2000.
    pub musica_musica_ms: u64,
    /// `true` = transições música↔vinheta usam crossfade (vinheta
    /// sobre a intro); `false` = corte limpo. Por omissão: `true`.
    pub vinheta_sobre_intro: bool,
    /// `true` = comerciais entram/saem em corte limpo nas transições
    /// com música (sem crossfade). Por omissão: `true`.
    pub corte_limpo_comercial: bool,
}

impl Default for RegrasMistura {
    fn default() -> Self {
        Self {
            musica_musica_ms: 2000,
            vinheta_sobre_intro: true,
            corte_limpo_comercial: true,
        }
    }
}

/// Configuração do motor (o operador pode mudar estes valores; os
/// valores por omissão são os do guia §4.2/§4.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineConfig {
    /// Taxa de amostragem da saída (Hz). Por omissão: 44100.
    pub sample_rate: u32,
    /// Canais da saída (2 = estéreo). Por omissão: 2.
    pub channels: u16,
    /// Duração do crossfade entre faixas (ms). Por omissão: 2000.
    pub crossfade_ms: u64,
    /// Silêncio contínuo que dispara a emergência (ms).
    /// Por omissão: 3000 (guia §9: sem silêncio > 3 s).
    pub silencio_limite_ms: u64,
    /// Login do operador responsável (vai para o log). Por omissão:
    /// `"sem operador"` — a sessão de login define-o com
    /// [`PlayoutEngine::definir_operador`].
    pub operador: String,
    /// Disparo automático: com o motor parado, ao chegar a hora do
    /// próximo bloco ele dispara sozinho. Por omissão: `true`.
    #[serde(default = "disparo_automatico_por_omissao")]
    pub disparo_automatico: bool,
    /// Regras de mistura por tipo de material (AU-M9).
    #[serde(default)]
    pub mistura: RegrasMistura,
}

fn disparo_automatico_por_omissao() -> bool {
    true
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            sample_rate: 44100,
            channels: 2,
            crossfade_ms: 2000,
            silencio_limite_ms: 3000,
            operador: "sem operador".to_string(),
            disparo_automatico: true,
            mistura: RegrasMistura::default(),
        }
    }
}

/// Quem decodifica ficheiros de áudio para o motor.
///
/// A implementação real é [`DecodificadorSymphonia`]; os testes usam
/// um descodificador falso que gera tons, para não depender de
/// ficheiros nem de hardware.
/// O descodificador é `Send`: o motor vive atrás de um `Mutex` na
/// camada Tauri e a thread produtora de áudio o usa a partir de
/// outra thread. Implementações que guardem estado partilhado têm
/// de o sincronizar (ex.: `Mutex`), nunca `Rc`/`RefCell`.
pub trait Decodificador: Send {
    /// Decodifica `caminho` para PCM. Um erro aqui faz o motor saltar
    /// o item e registá-lo no log — nunca parar o ar.
    fn decodificar(&self, caminho: &Path) -> Result<DecodedAudio, DecodeError>;
}

/// Descodificador Symphonia (guia §3.1, §11.2).
#[derive(Debug, Default, Clone, Copy)]
pub struct DecodificadorSymphonia;

impl Decodificador for DecodificadorSymphonia {
    fn decodificar(&self, caminho: &Path) -> Result<DecodedAudio, DecodeError> {
        decode_file(caminho)
    }
}

/// Um item da fila já resolvido para ficheiro (ou texto).
#[derive(Debug, Clone, PartialEq)]
pub struct ItemResolvido {
    /// O item da fila (tipo, código, título, origem).
    pub queue_item: QueueItem,
    /// Ficheiro de áudio a tocar (`None` para textos e itens sem
    /// ficheiro — estes nunca chegam a tocar).
    pub caminho: Option<PathBuf>,
    /// Texto ao vivo (`true` quando o item é um `TEXTO:`).
    pub e_texto: bool,
    /// Duração em ms, quando já se conhece (após o decode).
    pub duracao_ms: Option<u64>,
    /// Pontos não-destrutivos (início/fim, fades).
    pub cue: CuePoints,
    /// Ganho linear do item (1.0 = volume original; 0.5 = metade).
    /// Definido por botão dos Spaces/botoneira ou pelo operador.
    pub ganho: f32,
    /// `true` = o item repete em loop até o operador o parar/pular
    /// (trilhas na botoneira). Conta uma só execução no log.
    pub repetir: bool,
    /// Hora prevista do item, em minutos de agenda (minutos desde as
    /// 00:00 do dia da agenda; pode passar de 1440 na madrugada do
    /// bloco noturno). `None` = item manual, sem hora prevista — o
    /// agendador não o corta nem descarta.
    pub inicio_previsto_min: Option<u32>,
    /// `true` = o item tem hora marcada e **não pode começar antes
    /// dela** (NF-C1): itens do mapa comercial e itens fixos da grade
    /// (`06:05 MUS:1234`) esperam pela sua hora; a música de
    /// enchimento da grade é `false` — é ela que preenche a espera
    /// (e os itens manuais/emergência, sem hora, são sempre devidos).
    /// Sem relógio legível, todos os itens são devidos (o motor não
    /// para por falta de hora).
    pub hora_fixa: bool,
}

impl ItemResolvido {
    /// Item manual sem hora marcada (inserção do operador/botoneira/
    /// largar na fila): sem texto, sem duração conhecida, sem pontos,
    /// com o ganho e o loop dados. A pausa manual usa este construtor
    /// com `caminho = None`.
    pub fn manual(
        kind: QueueItemKind,
        titulo: String,
        caminho: Option<PathBuf>,
        origem: QueueOrigin,
        ganho: f32,
        repetir: bool,
    ) -> Self {
        Self {
            queue_item: QueueItem {
                kind,
                code: None,
                title: titulo,
                origin: origem,
                block_id: None,
            },
            caminho,
            e_texto: false,
            duracao_ms: None,
            cue: CuePoints::default(),
            ganho: ganho.clamp(0.0, 2.0),
            repetir,
            inicio_previsto_min: None,
            hora_fixa: false,
        }
    }
}

/// Resumo de um item, para a UI (serializável).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumoItem {
    /// Título a mostrar no “No Ar”.
    pub titulo: String,
    /// Código do mapa/pasta, quando aplicável.
    pub codigo: Option<String>,
    /// Tipo (`"musica"`, `"comercial"`, `"vinheta"`, …).
    pub tipo: String,
    /// Origem (`"programado"`, `"manual"`, `"sorteio"`, `"emergencia"`).
    pub origem: String,
    /// Duração em ms, quando conhecida.
    pub duracao_ms: Option<u64>,
    /// Caminho do ficheiro de áudio, quando o item tem um (P0-6:
    /// a pré-escuta da fila ouve a linha pelo caminho, sem
    /// adivinhar índices; `None` = pausa, texto ou item sem
    /// ficheiro). Só leitura — não muda o playout.
    pub caminho: Option<String>,
}

/// Estado do motor, para a UI (serializável, lido a ~1 Hz).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstadoMotor {
    /// `true` enquanto o motor está a tocar (não parado).
    pub tocando: bool,
    /// `true` quando pausado pelo operador.
    pub pausado: bool,
    /// Item no ar neste momento.
    pub atual: Option<ResumoItem>,
    /// Posição no item atual (ms).
    pub posicao_ms: u64,
    /// Restante do item atual (ms), quando conhecido.
    pub restante_ms: Option<u64>,
    /// Próximo item da fila (já pré-carregado, quando há).
    pub proximo: Option<ResumoItem>,
    /// Fila restante (sem o item atual).
    pub fila: Vec<ResumoItem>,
    /// Silêncio contínuo acumulado (ms).
    pub silencio_ms: u64,
    /// `true` enquanto toca a fila de emergência.
    pub emergencia_ativa: bool,
    /// Nº de entradas no log de execução.
    pub total_log: usize,
    /// ID do bloco operacional que cobre a hora atual, quando há
    /// agenda definida (ex.: `"grade-06:00"`).
    #[serde(default)]
    pub bloco_atual: Option<String>,
    /// Avisos do agendador para a UI (ex.: "mapa carregado às 18:00 —
    /// 5 itens anteriores saltados", "bloco X começou com atraso de
    /// 12 minutos"). Guarda só os últimos 8.
    #[serde(default)]
    pub avisos_agenda: Vec<String>,
    /// `true` enquanto uma pausa manual segura o ar (item 2 do
    /// feedback v0.1.0): sem áudio, sem avançar — só o Pular
    /// retoma a programação. O item da pausa aparece em `atual`
    /// com tipo `"pausa"`.
    #[serde(default)]
    pub pausa_manual: bool,
}

/// Nome curto e estável do tipo de item, para o log e para a UI.
pub fn tipo_nome(kind: QueueItemKind) -> &'static str {
    match kind {
        QueueItemKind::Musica => "musica",
        QueueItemKind::Comercial => "comercial",
        QueueItemKind::Vinheta => "vinheta",
        QueueItemKind::VinhetaHoraCerta => "vinheta_hora",
        QueueItemKind::HoraCerta => "hora_certa",
        QueueItemKind::TextoAoVivo => "texto",
        QueueItemKind::Trilha => "trilha",
        QueueItemKind::Programa => "programa",
        QueueItemKind::Externo => "externo",
        QueueItemKind::Pausa => "pausa",
    }
}

/// Reconstrói o [`MapItemKind`] de um item da fila, para a
/// re-resolução (H17): a correspondência com [`kind_do_mapa`] /
/// [`codigo_do_mapa`] é exacta — o único caso sem correspondência
/// directa é o código personalizado, que `kind_do_mapa` guarda como
/// `Vinheta` com código: uma vinheta COM código só pode ser um
/// código personalizado (a `VH` simples não tem código). Itens sem
/// código de mapa (manuais, pausas, emergência, programas) devolvem
/// `None` — não se re-resolvem.
fn kind_mapa_de_item(item: &ItemResolvido) -> Option<MapItemKind> {
    use QueueItemKind::*;
    match (item.queue_item.kind, item.queue_item.code.as_deref()) {
        (Comercial, Some(c)) => Some(MapItemKind::Comercial(c.to_string())),
        (Musica, Some(c)) => Some(MapItemKind::Musica(c.to_string())),
        (Trilha, Some(c)) => Some(MapItemKind::Trilha(c.to_string())),
        (TextoAoVivo, Some(c)) => Some(MapItemKind::Texto(c.to_string())),
        (Vinheta, Some(c)) => Some(MapItemKind::Personalizado {
            codigo: c.to_string(),
        }),
        (Vinheta, None) => Some(MapItemKind::Vinheta),
        (VinhetaHoraCerta, _) => Some(MapItemKind::VinhetaHoraCerta),
        (HoraCerta, _) => Some(MapItemKind::HoraCerta),
        _ => None,
    }
}

/// Converte um [`MapItemKind`] no [`QueueItemKind`] correspondente.
fn kind_do_mapa(kind: &MapItemKind) -> QueueItemKind {
    match kind {
        MapItemKind::Vinheta => QueueItemKind::Vinheta,
        MapItemKind::VinhetaHoraCerta => QueueItemKind::VinhetaHoraCerta,
        MapItemKind::HoraCerta => QueueItemKind::HoraCerta,
        MapItemKind::Comercial(_) => QueueItemKind::Comercial,
        MapItemKind::Musica(_) => QueueItemKind::Musica,
        MapItemKind::Trilha(_) => QueueItemKind::Trilha,
        MapItemKind::Texto(_) => QueueItemKind::TextoAoVivo,
        MapItemKind::Personalizado { .. } => QueueItemKind::Vinheta,
    }
}

/// Título legível de um item do mapa (o que aparece no “No Ar”).
fn titulo_do_mapa(kind: &MapItemKind, caminho: Option<&Path>) -> String {
    if let Some(c) = caminho {
        if let Some(nome) = c.file_stem().and_then(|n| n.to_str()) {
            return nome.to_string();
        }
    }
    match kind {
        MapItemKind::Vinheta => "Vinheta".to_string(),
        MapItemKind::VinhetaHoraCerta => "Vinheta de hora certa".to_string(),
        MapItemKind::HoraCerta => "Hora certa".to_string(),
        MapItemKind::Comercial(c) => format!("Comercial {c}"),
        MapItemKind::Musica(c) => format!("Música {c}"),
        MapItemKind::Trilha(c) => format!("Trilha {c}"),
        MapItemKind::Texto(c) => format!("Texto {c}"),
        MapItemKind::Personalizado { codigo } => format!("Vinheta {codigo}"),
    }
}

/// Um item em execução, com o PCM já reamostrado para a saída.
struct EmExecucao {
    item: ItemResolvido,
    audio: DecodedAudio,
    /// Frame onde o item começa (com o `start_ms` aplicado).
    inicio: usize,
    /// Posição atual, em frames (já com o `start_ms` aplicado).
    pos: usize,
    /// Frame onde o item acaba (com o `end_ms` aplicado).
    fim: usize,
    /// Frame onde começa o crossfade (com o `crossfade_ms`).
    inicio_crossfade: usize,
    /// Início da execução (ISO 8601, para o log).
    inicio_iso: String,
    /// Frames do próximo item já consumidos durante o crossfade.
    proximo_consumido: usize,
    /// Motivo de corte a registar quando o item terminar (ex.:
    /// `"cortado por bloco fixo"`). `None` = fim normal.
    motivo_fim: Option<String>,
}

/// Descarte pendente de um bloco `DESCARTE`: ao terminar o item
/// atual, descartam-se as inserções do bloco que ultrapassam o início
/// do próximo bloco.
#[derive(Debug, Clone)]
struct DescartePendente {
    /// ID do bloco `DESCARTE`.
    bloco_id: String,
    /// Início do próximo bloco (minutos de agenda).
    proximo_inicio_min: u32,
}

/// Pausa manual em espera (item 2 do feedback v0.1.0): o motor
/// segura o ar sem áudio até o operador pular — só o Pular retoma
/// a programação. O Tocar não fura a pausa e o silêncio da espera
/// não conta para o detector de silêncio (não dispara a emergência).
#[derive(Debug, Clone)]
struct PausaManual {
    /// O item da pausa (tipo `Pausa`, sem ficheiro).
    item: ItemResolvido,
    /// Início da espera (ISO 8601, para o log quando for pulada).
    inicio_iso: String,
}

/// O motor de playout.
///
/// O motor é **síncrono e sem threads**: a aplicação chama
/// [`PlayoutEngine::renderizar`] na thread produtora (que alimenta o
/// ring buffer) e conduz a pré-carga em duas fases
/// ([`PlayoutEngine::preparar_precarga`] → decode sem o lock →
/// [`PlayoutEngine::instalar_precarga`]) quando o item atual está a
/// tocar. O callback de áudio nunca toca neste motor — só drena o
/// ring buffer.
pub struct PlayoutEngine {
    config: EngineConfig,
    decodificador: Box<dyn Decodificador>,
    relogio: Box<dyn Clock>,
    fila: VecDeque<ItemResolvido>,
    atual: Option<EmExecucao>,
    proximo_precarregado: Option<DecodedAudio>,
    proximo_item: Option<ItemResolvido>,
    log: PlayLog,
    emergencia: Vec<PathBuf>,
    emergencia_idx: usize,
    silencio_ms: u64,
    emergencia_ativa: bool,
    tocando: bool,
    pausado: bool,
    /// Frames do próximo item já tocados durante o crossfade — o
    /// item seguinte começa daqui, não do início, quando o crossfade
    /// o consumiu parcialmente.
    proximo_consumido_guardado: usize,
    /// Agenda operacional do dia (blocos FIXO/LOCKED/DESCARTE/Normal),
    /// definida com [`PlayoutEngine::definir_agenda`]. `None` = sem
    /// relógio: o motor toca a fila por ordem, como antes.
    agenda: Option<Schedule>,
    /// Blocos da grade musical carregada (para `repor_grade`).
    grade_blocos: Vec<GradeBlock>,
    /// Itens fixos da grade carregada, por minuto de agenda (B3):
    /// guardados na carga para `repor_grade` os repor quando a fila
    /// esvazia — antes, a reposição só repunha músicas dos blocos e
    /// os fixos perdiam-se quando a fila era esvaziada.
    grade_itens_fixos: Vec<(u32, MapEntry)>,
    /// Data da grade carregada (`AAAA-MM-DD`).
    grade_data: Option<String>,
    /// Até que minuto de agenda a grade já foi coberta por itens na
    /// fila (para `repor_grade` continuar daqui).
    grade_ultimo_min_coberto: u32,
    /// Últimos ficheiros de música tocados da grade (não-repetição
    /// das regras `sem_repetir_2h` / `sem_repetir_artista_1h`).
    historico_recente: VecDeque<PathBuf>,
    /// Último minuto de agenda avaliado por `verificar_agendador`
    /// (o agendador só actua na mudança de minuto).
    ultimo_minuto_agenda: Option<i64>,
    /// IDs dos blocos cujo aviso de atraso já foi registado (uma vez
    /// por bloco e por dia).
    blocos_com_atraso_aviso: Vec<String>,
    /// Descarte pendente de um bloco `DESCARTE` (ver
    /// [`DescartePendente`]).
    descarte_pendente: Option<DescartePendente>,
    /// Avisos do agendador para a UI (últimos 8).
    avisos_agenda: Vec<String>,
    /// Pausa manual em espera (`None` = sem pausa a segurar o ar).
    pausa_manual: Option<PausaManual>,
    /// Nº de itens saltados por hora passada no último
    /// `carregar_mapa`.
    ultimo_mapa_saltados: usize,
    /// Aviso do último `carregar_mapa` fora de hora, se houve
    /// ("Mapa carregado às HH:MM — N itens anteriores saltados").
    ultimo_mapa_aviso: Option<String>,
    /// Registro central de ficheiros (`registos.json`), quando a
    /// aplicação o carrega (H12): é dele que sai o `sha256_snapshot`
    /// das entradas do log. `None` = sem registo ligado (o log fica
    /// como antes, com o SHA vazio).
    registro_ficheiros: Option<RegistroFicheiros>,
    /// Cadastro de faixas (ID3 + SHA-256 guardados no cadastro),
    /// quando a aplicação o carrega (H12): é dele que sai o
    /// `artist_snapshot` das entradas do log (e o SHA, quando o
    /// registo central não o tiver). Vazio = sem cadastro ligado.
    cadastro_faixas: Vec<Track>,
}

impl PlayoutEngine {
    /// Cria um motor parado, com a fila vazia.
    pub fn novo(
        config: EngineConfig,
        decodificador: Box<dyn Decodificador>,
        relogio: Box<dyn Clock>,
    ) -> Self {
        Self {
            config,
            decodificador,
            relogio,
            fila: VecDeque::new(),
            atual: None,
            proximo_precarregado: None,
            proximo_item: None,
            log: PlayLog::new(),
            emergencia: Vec::new(),
            emergencia_idx: 0,
            silencio_ms: 0,
            emergencia_ativa: false,
            tocando: false,
            pausado: false,
            proximo_consumido_guardado: 0,
            agenda: None,
            grade_blocos: Vec::new(),
            grade_itens_fixos: Vec::new(),
            grade_data: None,
            grade_ultimo_min_coberto: 0,
            historico_recente: VecDeque::new(),
            ultimo_minuto_agenda: None,
            blocos_com_atraso_aviso: Vec::new(),
            descarte_pendente: None,
            avisos_agenda: Vec::new(),
            pausa_manual: None,
            ultimo_mapa_saltados: 0,
            ultimo_mapa_aviso: None,
            registro_ficheiros: None,
            cadastro_faixas: Vec::new(),
        }
    }

    /// Define a fila de emergência (ficheiros percorridos em
    /// ciclo quando há silêncio > limite). A lista vem do resolvedor
    /// (`Resolver::ficheiros_emergencia`).
    pub fn definir_emergencia(&mut self, ficheiros: Vec<PathBuf>) {
        self.emergencia = ficheiros;
        self.emergencia_idx = 0;
    }

    /// Define o operador da sessão (contrato login↔motor). O log de
    /// execução passa a usar este nome; por omissão é `"sem operador"`.
    /// Nome vazio (ou só espaços) volta a `"sem operador"`.
    pub fn definir_operador(&mut self, nome: &str) {
        let nome = nome.trim();
        self.config.operador = if nome.is_empty() {
            "sem operador".to_string()
        } else {
            nome.to_string()
        };
    }

    /// O operador actual do log.
    pub fn operador(&self) -> &str {
        &self.config.operador
    }

    /// Define a agenda operacional do dia (blocos com relógio:
    /// `FIXO`/`LOCKED`/`DESCARTE`/`Normal`). A aplicação define-a
    /// **antes** de carregar o mapa e a grade, para os itens herdarem
    /// o bloco e a hora prevista. Trocar a agenda a meio do dia
    /// reinicia o estado do agendador (minuto avaliado, avisos de
    /// atraso, descarte pendente).
    pub fn definir_agenda(&mut self, agenda: Schedule) {
        self.agenda = Some(agenda);
        self.ultimo_minuto_agenda = None;
        self.blocos_com_atraso_aviso.clear();
        self.descarte_pendente = None;
    }

    /// A agenda operacional actual, se definida.
    pub fn agenda(&self) -> Option<&Schedule> {
        self.agenda.as_ref()
    }

    /// Liga o registro central de ficheiros (`registos.json`) ao
    /// motor (H12): as entradas do log passam a trazer o
    /// `sha256_snapshot` do ficheiro quando tocou (o hash guardado no
    /// registo) e o `artist_snapshot` (as etiquetas ID3 lidas no
    /// momento do registo), para o relatório poder assinalar
    /// "ficheiro alterado desde o cadastro" e mostrar o artista. A
    /// aplicação chama isto ao carregar o `registos.json` (e sempre
    /// que ele mudar); sem isto, o SHA e o artista do log ficam
    /// vazios (o artista cai então para o cadastro de faixas, se
    /// ligado por `definir_cadastro_faixas`).
    pub fn definir_registro_ficheiros(&mut self, registro: RegistroFicheiros) {
        self.registro_ficheiros = Some(registro);
    }

    /// Liga o cadastro de faixas (ID3 + SHA-256 guardados no
    /// cadastro) ao motor (H12): as entradas do log passam a trazer
    /// o `artist_snapshot` (o artista da ID3 guardada) e, quando o
    /// registo central não tiver o SHA, o `sha256_snapshot` do
    /// cadastro. A aplicação chama isto com a lista de faixas
    /// cadastradas; sem isto, o artista do log fica vazio, como antes.
    pub fn definir_cadastro_faixas(&mut self, cadastro: Vec<Track>) {
        self.cadastro_faixas = cadastro;
    }

    /// Snapshots de artista/SHA-256 para uma entrada do log (H12).
    ///
    /// - Artista: primeiro do registo central (`registos.json`) —
    ///   as etiquetas ID3 lidas no momento do registo — e, sem ele,
    ///   do cadastro de faixas (ID3 guardada no cadastro), procurado
    ///   pelo caminho exacto do ficheiro e, sem ele, pelo código do
    ///   item. Sem registo nem cadastro (ou sem faixa), vazio.
    /// - SHA-256: primeiro do registo central (`registos.json`) e, em
    ///   falta, do cadastro. Sem ficheiro (texto ao vivo, pausa,
    ///   alerta), `None`.
    ///
    /// A precedência (registo antes do cadastro, nos dois campos) é
    /// deliberada: o relatório compara o SHA do log com o SHA do
    /// cadastro, por isso o snapshot do log tem de vir de outra
    /// fonte — se o ficheiro for re-registado com outro hash, a
    /// divergência "ficheiro alterado desde o cadastro" dispara; o
    /// artista segue a mesma ordem para os dois campos virem da
    /// mesma fonte. O formato do CSV do log não muda: as colunas já
    /// existiam, só passam a ter valor.
    fn snapshot_para(
        &self,
        caminho: Option<&Path>,
        codigo: Option<&str>,
    ) -> (String, Option<String>) {
        let registo = caminho.and_then(|c| {
            self.registro_ficheiros
                .as_ref()
                .and_then(|r| r.procurar_por_caminho(c))
        });
        let faixa = caminho
            .and_then(|c| {
                let alvo = c.to_string_lossy();
                self.cadastro_faixas
                    .iter()
                    .find(|t| mesmo_caminho(&t.path, alvo.as_ref()))
            })
            .or_else(|| {
                codigo.and_then(|c| {
                    self.cadastro_faixas
                        .iter()
                        .find(|t| t.code.as_deref() == Some(c))
                })
            });
        let artista = registo
            .and_then(|f| f.artista.clone())
            .filter(|a| !a.trim().is_empty())
            .or_else(|| faixa.and_then(|t| t.artist.clone()))
            .unwrap_or_default();
        let sha256 = registo
            .and_then(|f| f.sha256.clone())
            .or_else(|| faixa.and_then(|t| t.sha256.clone()));
        (artista, sha256)
    }

    /// `true` enquanto um bloco noturno da agenda está no ar. A
    /// aplicação só deve trocar para a agenda do dia seguinte depois
    /// de ele terminar (a madrugada pertence ao dia anterior).
    pub fn em_bloco_noturno(&self) -> bool {
        let Some(agora) = self.minutos_agenda_atuais() else {
            return false;
        };
        let agora = agora.max(0) as u32;
        self.agenda
            .as_ref()
            .and_then(|a| a.bloco_noturno())
            .map(|b| b.contem_agenda(agora))
            .unwrap_or(false)
    }

    /// Avisos do agendador para a UI (últimos 8).
    pub fn avisos_agenda(&self) -> &[String] {
        &self.avisos_agenda
    }

    /// Nº de itens saltados por hora passada no último `carregar_mapa`.
    pub fn itens_saltados_mapa(&self) -> usize {
        self.ultimo_mapa_saltados
    }

    /// Aviso do último `carregar_mapa` fora de hora, se houve
    /// ("Mapa carregado às HH:MM — N itens anteriores saltados").
    pub fn aviso_mapa_carregado(&self) -> Option<&str> {
        self.ultimo_mapa_aviso.as_deref()
    }

    /// Taxa de amostragem da saída (Hz), para a camada de áudio.
    pub fn taxa_amostragem(&self) -> u32 {
        self.config.sample_rate
    }

    /// Canais da saída (1 = mono, 2 = estéreo).
    pub fn canais(&self) -> u16 {
        self.config.channels
    }

    /// Ajusta a taxa/canais da saída (ex.: à taxa do dispositivo
    /// cpal). A camada de áudio chama isto depois de abrir o stream;
    /// o motor reamostra os ficheiros para estes valores.
    pub fn definir_saida(&mut self, sample_rate: u32, channels: u16) {
        self.config.sample_rate = sample_rate;
        self.config.channels = channels;
    }

    /// O log de execução (fonte da verdade do Record It!).
    pub fn log(&self) -> &PlayLog {
        &self.log
    }

    /// O log em CSV (o formato que o Record It! lê).
    pub fn log_csv(&self) -> String {
        self.log.to_csv()
    }

    /// Nº de itens na fila (sem contar o item atual).
    pub fn tamanho_fila(&self) -> usize {
        self.fila.len()
    }

    /// Nº de itens da fila que já podem tocar (NF-C1): itens sem
    /// hora marcada, ou com hora marcada já chegada. É o número que
    /// a reposição da grade usa (`repor_grade` só repõe quando há
    /// menos de 4 itens devidos — contar a fila inteira escondia a
    /// falta de música quando a fila estava cheia de itens futuros).
    /// Sem relógio legível, todos contam como devidos.
    pub fn tamanho_fila_devida(&self) -> usize {
        let Some(agora) = self.minutos_agenda_atuais() else {
            return self.fila.len();
        };
        self.fila.iter().filter(|i| item_devido(i, agora)).count()
    }

    /// Até que minuto de agenda o bloco `bloco_id` está coberto por
    /// itens na fila (NF-A1): o fim do último item do bloco na fila
    /// (início previsto + duração; sem duração conhecida, início + 1
    /// min). `0` sem itens do bloco na fila. É a cobertura real — a
    /// reposição reenche a partir daqui, sem duplicar o que já lá está
    /// nem saltar o que já foi tocado.
    fn cobertura_bloco(&self, bloco_id: &str) -> u32 {
        self.fila
            .iter()
            .filter(|i| i.queue_item.block_id.as_deref() == Some(bloco_id))
            .filter_map(|i| {
                let inicio = i.inicio_previsto_min?;
                let duracao_min = i.duracao_ms.map(|d| d.div_ceil(60_000) as u32).unwrap_or(1);
                Some(inicio + duracao_min)
            })
            .max()
            .unwrap_or(0)
    }

    /// Índice do primeiro item da fila que já pode tocar (NF-C1):
    /// o primeiro item devido, por ordem de fila. `None` quando só
    /// há itens com hora futura — o motor espera (não toca nada antes
    /// da hora). Sem relógio legível, a frente da fila é devida.
    fn indice_proximo_devido(&self) -> Option<usize> {
        let Some(agora) = self.minutos_agenda_atuais() else {
            return if self.fila.is_empty() { None } else { Some(0) };
        };
        self.fila.iter().position(|i| item_devido(i, agora))
    }

    /// `true` enquanto o motor está a tocar.
    pub fn esta_tocando(&self) -> bool {
        self.tocando && !self.pausado
    }

    // ── Carregar mapa e inserir itens ──────────────────────────────

    /// Lê um mapa `.txt` (texto já lido do disco pela aplicação),
    /// resolve cada item para ficheiro e enfileira-o por ordem.
    ///
    /// Itens sem ficheiro **não entram na fila**: são registados no
    /// log como saltados (`aired = false`, motivo “ficheiro em
    /// falta”). Textos ao vivo entram na fila sem ficheiro e são
    /// registados como executados quando chega a vez deles.
    ///
    /// **Mapa carregado fora de hora (AU-C5):** itens com hora anterior
    /// à hora atual são saltados e registados no log como
    /// `não veiculado (hora passada)`; a fila começa no primeiro item
    /// com hora ≥ agora. O nº de saltados fica em
    /// [`PlayoutEngine::itens_saltados_mapa`] e o aviso em
    /// [`PlayoutEngine::aviso_mapa_carregado`] (a tela mostra
    /// "mapa carregado às HH:MM — N itens anteriores saltados").
    /// Sem relógio legível, nada é saltado (comportamento antigo).
    ///
    /// Cada item enfileirado herda a hora prevista (minutos de agenda)
    /// e o bloco operacional que o cobre, quando há agenda definida —
    /// é isso que o FIXO/DESCARTE usam depois.
    /// Devolve os erros de validação do parser (não-fatais).
    pub fn carregar_mapa(
        &mut self,
        texto: &str,
        registro: &RegistroCodigos,
        resolver: &mut Resolver,
    ) -> Vec<ParseError> {
        let (mapa, erros) = parse_map_com_registro(texto, registro);
        let agora = self.minutos_agenda_atuais();
        let mut saltados = 0usize;
        for entrada in mapa.entries {
            let entrada_agenda = self.minutos_agenda_de_entrada(entrada.time_minutes);
            if let Some(agora_min) = agora {
                if (entrada_agenda as i64) < agora_min {
                    // Hora passada: saltar todos os itens da entrada.
                    for item in &entrada.items {
                        self.registar_salto_hora_passada(item);
                        saltados += 1;
                    }
                    continue;
                }
            }
            let bloco_id = self
                .agenda
                .as_ref()
                .and_then(|a| a.bloco_em(entrada_agenda))
                .map(|b| b.id.clone());
            for item in entrada.items {
                let resolvido = resolver.resolver_item(&item.kind, entrada.hour, entrada.minute);
                // P0-9: hora certa por fallback deixa o aviso
                // "hora aproximada" nos avisos da agenda.
                self.registar_aviso_hora_aproximada(resolver);
                match resolvido {
                    Some(Resolucao::Audio(caminho)) => {
                        let titulo = titulo_do_mapa(&item.kind, Some(&caminho));
                        self.fila.push_back(ItemResolvido {
                            queue_item: QueueItem {
                                kind: kind_do_mapa(&item.kind),
                                code: codigo_do_mapa(&item.kind),
                                title: titulo,
                                origin: QueueOrigin::Programado,
                                block_id: bloco_id.clone(),
                            },
                            caminho: Some(caminho),
                            e_texto: false,
                            duracao_ms: None,
                            cue: CuePoints::default(),
                            ganho: 1.0,
                            repetir: false,
                            inicio_previsto_min: Some(entrada_agenda),
                            hora_fixa: true,
                        });
                    }
                    Some(Resolucao::Texto(caminho)) => {
                        let titulo = titulo_do_mapa(&item.kind, Some(&caminho));
                        self.fila.push_back(ItemResolvido {
                            queue_item: QueueItem {
                                kind: QueueItemKind::TextoAoVivo,
                                code: codigo_do_mapa(&item.kind),
                                title: titulo,
                                origin: QueueOrigin::Programado,
                                block_id: bloco_id.clone(),
                            },
                            caminho: Some(caminho),
                            e_texto: true,
                            duracao_ms: None,
                            cue: CuePoints::default(),
                            ganho: 1.0,
                            repetir: false,
                            inicio_previsto_min: Some(entrada_agenda),
                            hora_fixa: true,
                        });
                    }
                    None => {
                        let motivo = resolver
                            .motivo_ultimo_salto()
                            .map(|m| format!("{m} para {}", item.raw))
                            .unwrap_or_else(|| format!("ficheiro em falta para {}", item.raw));
                        // H17: o item fica na fila como marcador sem
                        // ficheiro, no lugar — quando o ficheiro for
                        // registado, `resolver_itens_sem_ficheiro`
                        // resolve-o sem recarregar o mapa.
                        self.enfileirar_marcador_sem_ficheiro(
                            &item,
                            entrada_agenda,
                            bloco_id.as_deref(),
                            &motivo,
                        );
                    }
                }
            }
        }
        self.ultimo_mapa_saltados = saltados;
        self.ultimo_mapa_aviso = if saltados > 0 {
            let hora = self
                .relogio
                .wall_clock_iso8601()
                .get(11..16)
                .unwrap_or("--:--")
                .to_string();
            let aviso = format!("Mapa carregado às {hora} — {saltados} itens anteriores saltados");
            self.registar_aviso(&aviso);
            Some(aviso)
        } else {
            None
        };
        erros
    }

    /// Enfileira um item do mapa/grade que falhou a resolução como
    /// MARCADOR sem ficheiro (H17, 2.ª ronda): fica na fila, no
    /// lugar, com o tipo/código/hora — e
    /// [`PlayoutEngine::resolver_itens_sem_ficheiro`] volta a
    /// resolvê-lo quando o ficheiro for registado, sem recarregar
    /// o mapa. Sem ficheiro, nunca toca: quando chega a vez dele e
    /// continua sem ficheiro, `avancar()` salta-o com “ficheiro em
    /// falta”. O motivo da falha vai para os avisos da agenda
    /// (visível antes do break), não para o log — o salto só se
    /// regista no log se o item chegar ao ar sem ficheiro. O
    /// marcador nunca é texto ao vivo (`e_texto = false` mesmo para
    /// `TEXTO:` — só passa a texto quando resolve para um ficheiro
    /// de texto), por isso `avancar()` nunca o regista como
    /// executado por engano.
    fn enfileirar_marcador_sem_ficheiro(
        &mut self,
        item: &MapItem,
        agenda_min: u32,
        bloco_id: Option<&str>,
        motivo: &str,
    ) {
        self.registar_aviso(&format!("{motivo} — fica na fila por resolver"));
        self.fila.push_back(ItemResolvido {
            queue_item: QueueItem {
                kind: kind_do_mapa(&item.kind),
                code: codigo_do_mapa(&item.kind),
                title: titulo_do_mapa(&item.kind, None),
                origin: QueueOrigin::Programado,
                block_id: bloco_id.map(str::to_string),
            },
            caminho: None,
            e_texto: false,
            duracao_ms: None,
            cue: CuePoints::default(),
            ganho: 1.0,
            repetir: false,
            inicio_previsto_min: Some(agenda_min),
            hora_fixa: true,
        });
    }

    /// Re-resolve os itens da fila que estão sem ficheiro (H17,
    /// 2.ª ronda): os marcadores que `carregar_mapa`/`carregar_grade`
    /// deixaram na fila quando o ficheiro ainda não estava registado
    /// (ex.: o spot da redacção que só foi registado depois da
    /// carga do mapa) passam a ter ficheiro, no lugar, sem
    /// recarregar o mapa. Devolve quantos itens foram resolvidos.
    ///
    /// Só toca em marcadores da programação (sem ficheiro, com
    /// código de mapa): nunca no item no ar (não está na fila) nem
    /// no pré-carregado (que tem sempre ficheiro). Itens manuais
    /// sem ficheiro não se resolvem — não têm código de mapa. Um
    /// marcador que continua sem ficheiro fica na fila, no lugar,
    /// para a próxima tentativa.
    ///
    /// A aplicação chama isto quando o registo muda (depois de
    /// importar sidecars / registar um ficheiro) e/ou no tique
    /// periódico, com um resolvedor fresco — é a peça que faltava
    /// para o spot tardio entrar no ar sem o botão “Actualizar
    /// fila”.
    pub fn resolver_itens_sem_ficheiro(&mut self, resolver: &mut Resolver) -> usize {
        let mut resolvidos = 0usize;
        // Posição do pré-carregado (se houver): um marcador nunca o
        // é — o pré-carregado tem sempre ficheiro — mas nunca se
        // mexe nele aqui, por defesa.
        let pre_pos = self.posicao_pre_carregado();
        for indice in 0..self.fila.len() {
            if Some(indice) == pre_pos {
                continue;
            }
            let item = &mut self.fila[indice];
            if item.caminho.is_some() || item.queue_item.origin != QueueOrigin::Programado {
                continue;
            }
            let Some(kind) = kind_mapa_de_item(item) else {
                continue;
            };
            // A hora certa resolve-se pela hora do item: o minuto de
            // agenda é o minuto de relógio (o +1440 da madrugada
            // sai com o resto — ver `minutos_agenda_de_item_fixo`).
            let (hora, minuto) = match item.inicio_previsto_min {
                Some(min) => (((min % 1440) / 60) as u8, (min % 60) as u8),
                None => (0, 0),
            };
            match resolver.resolver_item(&kind, hora, minuto) {
                Some(Resolucao::Audio(caminho)) => {
                    item.queue_item.title = titulo_do_mapa(&kind, Some(&caminho));
                    item.caminho = Some(caminho);
                    item.e_texto = false;
                    resolvidos += 1;
                }
                Some(Resolucao::Texto(caminho)) => {
                    item.queue_item.title = titulo_do_mapa(&kind, Some(&caminho));
                    item.caminho = Some(caminho);
                    item.e_texto = true;
                    resolvidos += 1;
                }
                None => {}
            }
        }
        if resolvidos == 1 {
            self.registar_aviso("1 item sem ficheiro foi resolvido e entrou na fila");
        } else if resolvidos > 1 {
            self.registar_aviso(&format!(
                "{resolvidos} itens sem ficheiro foram resolvidos e entraram na fila"
            ));
        }
        resolvidos
    }

    /// Carrega a grade musical do dia (AU-C6): os blocos da grade
    /// alimentam a fila automaticamente com músicas das pastas
    /// indicadas, por sorteio/sequência segundo a regra de cada bloco.
    ///
    /// Cada ficheiro é decodificado para medir a duração e os itens
    /// enchem o bloco até à sua duração prevista (com um teto de 240
    /// itens por carga, para um dia inteiro não pesar no arranque).
    /// A duração vem primeiro do registo (H26) e só se decodifica
    /// quando não há duração conhecida.
    /// Ficheiros que falham o decode são saltados sem parar a carga.
    /// Blocos já terminados são saltados (com aviso).
    ///
    /// A grade fica guardada no motor: quando a fila esvazia a meio de
    /// um bloco, a aplicação pode chamar [`PlayoutEngine::repor_grade`]
    /// para continuar a enchê-la. Devolve o nº de itens enfileirados.
    ///
    /// Atalho para [`PlayoutEngine::carregar_grade_com_itens`] sem
    /// itens fixos.
    pub fn carregar_grade(&mut self, blocos: &[GradeBlock], resolver: &mut Resolver) -> usize {
        self.carregar_grade_com_itens(blocos, &[], resolver)
    }

    /// Carrega a grade musical do dia com os seus itens fixos (A1):
    /// como [`PlayoutEngine::carregar_grade`], mas as linhas de itens
    /// fixos da grade (`06:05 MUS:1234`) são enfileiradas nas horas
    /// certas, intercaladas com as músicas dos blocos — um item fixo
    /// dentro de um bloco entra quando o enchimento chega à hora dele;
    /// um item fixo fora de qualquer bloco (ou num intervalo entre
    /// blocos) entra por ordem de hora, antes ou depois dos blocos
    /// conforme a hora. Itens fixos com hora passada são saltados com
    /// registo no log (como os do mapa). Itens sem ficheiro são
    /// registados como salto, sem parar a carga. Devolve o nº de itens
    /// enfileirados (músicas dos blocos + itens fixos).
    pub fn carregar_grade_com_itens(
        &mut self,
        blocos: &[GradeBlock],
        itens_fixos: &[MapEntry],
        resolver: &mut Resolver,
    ) -> usize {
        let agora = self.minutos_agenda_atuais();
        let data = self
            .relogio
            .wall_clock_iso8601()
            .get(..10)
            .unwrap_or("")
            .to_string();
        self.grade_blocos = blocos.to_vec();
        self.grade_data = Some(data);
        // Itens fixos por ordem de hora (a madrugada do bloco noturno
        // pertence ao dia seguinte — ver `schedule.rs`). B3: ficam
        // guardados no motor para `repor_grade` os repor.
        let fixos_por_agenda = itens_fixos_por_agenda(self.agenda.as_ref(), itens_fixos);
        self.grade_itens_fixos = fixos_por_agenda.clone();
        let mut pendentes: VecDeque<(u32, MapEntry)> = fixos_por_agenda.into();
        // Itens fixos com hora passada: saltar com registo no log.
        let mut saltados_fixos = 0usize;
        if let Some(agora_min) = agora {
            while let Some((quando, _)) = pendentes.front() {
                if (*quando as i64) >= agora_min {
                    break;
                }
                let (_, entrada) = pendentes.pop_front().unwrap();
                for item in &entrada.items {
                    self.registar_salto_hora_passada(item);
                    saltados_fixos += 1;
                }
            }
        }
        if saltados_fixos > 0 {
            self.registar_aviso(&format!(
                "{saltados_fixos} {} fixos da grade com hora passada — saltados",
                if saltados_fixos == 1 { "item" } else { "itens" }
            ));
        }
        let mut adicionados = 0usize;
        for bloco in blocos {
            let (inicio, fim) = minutos_agenda_do_bloco(bloco);
            if let Some(agora_min) = agora {
                if (fim as i64) <= agora_min {
                    self.registar_aviso(&format!(
                        "Bloco da grade {:02}:{:02}-{:02}:{:02} já terminou — saltado",
                        bloco.start_hour(),
                        bloco.start_minute(),
                        bloco.end_hour(),
                        bloco.end_minute()
                    ));
                    continue;
                }
            }
            // Itens fixos no intervalo entre o bloco anterior e este
            // (ou antes do primeiro bloco): entram antes do enchimento.
            adicionados += self.drenar_itens_fixos_ate(&mut pendentes, inicio, None, resolver);
            let comeco = match agora {
                Some(agora_min) if (inicio as i64) < agora_min => agora_min.max(0) as u32,
                _ => inicio,
            };
            adicionados += self.encher_bloco_grade(
                bloco,
                resolver,
                comeco,
                fim,
                240 - adicionados.min(240),
                &mut pendentes,
            );
            if adicionados >= 240 {
                break;
            }
        }
        // Restantes: depois do último bloco (ou grade só de itens
        // fixos, sem blocos) — entram por ordem de hora.
        adicionados += self.drenar_itens_fixos_ate(&mut pendentes, u32::MAX, None, resolver);
        // NF-A1: "coberto até" é a cobertura real do bloco atual na
        // fila — não o fim do último bloco do dia (a carga enche os
        // blocos todos, mas a reposição só precisa do bloco atual;
        // com o fim do dia marcado, nunca repunha nada).
        self.grade_ultimo_min_coberto = match agora {
            Some(agora_min) => blocos
                .iter()
                .find(|b| {
                    let (inicio, fim) = minutos_agenda_do_bloco(b);
                    (agora_min.max(0) as u32) >= inicio && (agora_min.max(0) as u32) < fim
                })
                .map(|b| {
                    self.cobertura_bloco(&format!(
                        "grade-{:02}:{:02}",
                        b.start_hour(),
                        b.start_minute()
                    ))
                })
                .unwrap_or(0),
            None => 0,
        };
        adicionados
    }

    /// Enfileira os itens fixos pendentes com minuto de agenda até
    /// `ate` (inclusive). `bloco_id` é o bloco a atribuir aos itens
    /// (o do bloco em enchimento; `None` = o bloco da agenda que cobre
    /// a hora, se houver). Devolve o nº de itens enfileirados.
    fn drenar_itens_fixos_ate(
        &mut self,
        pendentes: &mut VecDeque<(u32, MapEntry)>,
        ate: u32,
        bloco_id: Option<String>,
        resolver: &mut Resolver,
    ) -> usize {
        let mut adicionados = 0usize;
        while let Some((quando, _)) = pendentes.front() {
            if *quando > ate {
                break;
            }
            let (quando, entrada) = pendentes.pop_front().unwrap();
            let bloco = bloco_id.clone().or_else(|| {
                self.agenda
                    .as_ref()
                    .and_then(|a| a.bloco_em(quando))
                    .map(|b| b.id.clone())
            });
            adicionados +=
                self.enfileirar_entrada_fixa(&entrada, quando, bloco.as_deref(), resolver);
        }
        adicionados
    }

    /// Enfileira os itens de uma entrada fixa da grade (`06:05 MUS:1234`)
    /// já resolvidos, com `inicio_previsto_min` = minuto de agenda e o
    /// `block_id` dado (o do bloco em enchimento, ou o da agenda). Como
    /// os itens do mapa em [`PlayoutEngine::carregar_mapa`]: sem
    /// ficheiro, regista o salto e segue. Devolve o nº de itens
    /// enfileirados.
    fn enfileirar_entrada_fixa(
        &mut self,
        entrada: &MapEntry,
        agenda_min: u32,
        bloco_id: Option<&str>,
        resolver: &mut Resolver,
    ) -> usize {
        let mut adicionados = 0usize;
        for item in &entrada.items {
            let resolvido = resolver.resolver_item(&item.kind, entrada.hour, entrada.minute);
            // P0-9: hora certa por fallback deixa o aviso
            // "hora aproximada" nos avisos da agenda.
            self.registar_aviso_hora_aproximada(resolver);
            match resolvido {
                Some(Resolucao::Audio(caminho)) => {
                    let titulo = titulo_do_mapa(&item.kind, Some(&caminho));
                    self.fila.push_back(ItemResolvido {
                        queue_item: QueueItem {
                            kind: kind_do_mapa(&item.kind),
                            code: codigo_do_mapa(&item.kind),
                            title: titulo,
                            origin: QueueOrigin::Programado,
                            block_id: bloco_id.map(str::to_string),
                        },
                        caminho: Some(caminho),
                        e_texto: false,
                        duracao_ms: None,
                        cue: CuePoints::default(),
                        ganho: 1.0,
                        repetir: false,
                        inicio_previsto_min: Some(agenda_min),
                        hora_fixa: true,
                    });
                    adicionados += 1;
                }
                Some(Resolucao::Texto(caminho)) => {
                    let titulo = titulo_do_mapa(&item.kind, Some(&caminho));
                    self.fila.push_back(ItemResolvido {
                        queue_item: QueueItem {
                            kind: QueueItemKind::TextoAoVivo,
                            code: codigo_do_mapa(&item.kind),
                            title: titulo,
                            origin: QueueOrigin::Programado,
                            block_id: bloco_id.map(str::to_string),
                        },
                        caminho: Some(caminho),
                        e_texto: true,
                        duracao_ms: None,
                        cue: CuePoints::default(),
                        ganho: 1.0,
                        repetir: false,
                        inicio_previsto_min: Some(agenda_min),
                        hora_fixa: true,
                    });
                    adicionados += 1;
                }
                None => {
                    let motivo = resolver
                        .motivo_ultimo_salto()
                        .map(|m| format!("{m} para {}", item.raw))
                        .unwrap_or_else(|| format!("ficheiro em falta para {}", item.raw));
                    // H17: como os itens do mapa — marcador sem
                    // ficheiro, no lugar, para re-resolver depois.
                    self.enfileirar_marcador_sem_ficheiro(item, agenda_min, bloco_id, &motivo);
                }
            }
        }
        adicionados
    }

    /// Repõe a grade quando a fila está curta (AU-C6): se a fila tiver
    /// menos de 4 itens devidos e a hora atual cair dentro de um bloco
    /// da grade carregada, enche o resto do bloco a partir do minuto
    /// atual (ou do último minuto coberto, o maior dos dois).
    /// Devolve o nº de itens enfileirados (0 quando não há nada a repor).
    /// A aplicação chama isto periodicamente (ex.: 1×/minuto) e quando
    /// a fila esvazia.
    ///
    /// NF-A1: a reposição estava morta — `grade_ultimo_min_coberto`
    /// era o fim do último bloco do dia, por isso `comeco` caía sempre
    /// depois do fim do bloco atual. Agora "coberto até" é a cobertura
    /// real do bloco na fila ([`PlayoutEngine::cobertura_bloco`]):
    /// quando a fila esvazia, a reposição volta a encher o bloco
    /// a partir da hora atual.
    pub fn repor_grade(&mut self, resolver: &mut Resolver) -> usize {
        // NF-C1: contam os itens devidos, não a fila inteira — uma
        // fila cheia de itens com hora futura não tem nada para tocar.
        if self.tamanho_fila_devida() >= 4 || self.grade_blocos.is_empty() {
            return 0;
        }
        let Some(agora) = self.minutos_agenda_atuais() else {
            return 0;
        };
        let agora = agora.max(0) as u32;
        let blocos = self.grade_blocos.clone();
        let Some(bloco) = blocos
            .iter()
            .find(|b| {
                let (inicio, fim) = minutos_agenda_do_bloco(b);
                agora >= inicio && agora < fim
            })
            .cloned()
        else {
            return 0;
        };
        let (_, fim) = minutos_agenda_do_bloco(&bloco);
        let bloco_id = format!(
            "grade-{:02}:{:02}",
            bloco.start_hour(),
            bloco.start_minute()
        );
        let coberto = self.cobertura_bloco(&bloco_id);
        self.grade_ultimo_min_coberto = coberto;
        let comeco = agora.max(coberto);
        if comeco >= fim {
            return 0;
        }
        let mut adicionados =
            self.encher_bloco_grade(&bloco, resolver, comeco, fim, 12, &mut VecDeque::new());
        // B3: os itens fixos da grade carregada que caem no bloco
        // atual e ainda não estão na fila voltam com a reposição.
        adicionados += self.repor_itens_fixos(&bloco_id, comeco, fim, resolver);
        if adicionados > 0 {
            self.grade_ultimo_min_coberto = self.cobertura_bloco(&bloco_id);
        }
        adicionados
    }

    /// B3 — repõe os itens fixos da grade carregada (`grade_itens_fixos`,
    /// guardados em `carregar_grade_com_itens`) que caem no intervalo
    /// `[comeco, fim)` do bloco atual e ainda não estão na fila (a fila
    /// foi esvaziada por saltos/paragem). Só os com hora futura
    /// (`quando >= agora`): os já tocados, com hora passada, não
    /// voltam. Cada item é resolvido uma só vez (o resolvedor sorteia
    /// vinhetas — resolver duas vezes podia dar outro ficheiro e
    /// duplicar a entrada). Uma entrada só é reposta quando NENHUM
    /// dos seus itens está na fila, para não duplicar metade dela.
    /// Devolve o nº de itens repostos.
    fn repor_itens_fixos(
        &mut self,
        bloco_id: &str,
        comeco: u32,
        fim: u32,
        resolver: &mut Resolver,
    ) -> usize {
        let Some(agora) = self.minutos_agenda_atuais() else {
            return 0;
        };
        let agora = agora.max(0) as u32;
        let fixos = self.grade_itens_fixos.clone();
        let mut repostos = 0usize;
        for (quando, entrada) in &fixos {
            if *quando < agora.max(comeco) || *quando >= fim {
                continue;
            }
            // Resolver cada item uma só vez e ver se já está na fila.
            let mut resolvidos: Vec<(MapItem, Option<Resolucao>, Option<String>)> = Vec::new();
            let mut algum_na_fila = false;
            for item in &entrada.items {
                let resolvido = resolver.resolver_item(&item.kind, entrada.hour, entrada.minute);
                // P0-9: guardar o aviso "hora aproximada" com a
                // resolução — só se regista se o item for mesmo
                // reposto na fila, mais abaixo.
                let aviso = resolver.aviso_ultima_resolucao().map(str::to_string);
                if let Some(resolucao) = &resolvido {
                    let caminho = match resolucao {
                        Resolucao::Audio(c) | Resolucao::Texto(c) => c,
                    };
                    if self.fila.iter().any(|i| {
                        i.inicio_previsto_min == Some(*quando)
                            && i.caminho.as_deref() == Some(caminho.as_path())
                    }) {
                        algum_na_fila = true;
                    }
                }
                resolvidos.push((item.clone(), resolvido, aviso));
            }
            if algum_na_fila {
                continue;
            }
            for (item, resolvido, aviso) in resolvidos {
                let Some(resolucao) = resolvido else {
                    continue;
                };
                if let Some(aviso) = &aviso {
                    self.registar_aviso(aviso);
                }
                let (caminho, e_texto, kind) = match resolucao {
                    Resolucao::Audio(c) => (c, false, kind_do_mapa(&item.kind)),
                    Resolucao::Texto(c) => (c, true, QueueItemKind::TextoAoVivo),
                };
                let titulo = titulo_do_mapa(&item.kind, Some(&caminho));
                self.fila.push_back(ItemResolvido {
                    queue_item: QueueItem {
                        kind,
                        code: codigo_do_mapa(&item.kind),
                        title: titulo,
                        origin: QueueOrigin::Programado,
                        block_id: Some(bloco_id.to_string()),
                    },
                    caminho: Some(caminho),
                    e_texto,
                    duracao_ms: None,
                    cue: CuePoints::default(),
                    ganho: 1.0,
                    repetir: false,
                    inicio_previsto_min: Some(*quando),
                    hora_fixa: true,
                });
                repostos += 1;
            }
        }
        repostos
    }

    /// Avalia o relógio operacional (0.6): dispara blocos FIXO e
    /// DESCARTE à hora, dispara o motor parado no próximo bloco
    /// (quando `disparo_automatico`) e regista atrasos de blocos
    /// normais. Só actua na mudança de minuto (ou nos minutos
    /// saltados desde a última avaliação, se a aplicação chamar com
    /// pouca frequência).
    ///
    /// A aplicação chama isto ~1×/segundo (ex.: no temporizador da
    /// UI); o motor também o chama em cada `renderizar()` enquanto
    /// toca. Sem agenda definida, não faz nada.
    pub fn verificar_agendador(&mut self) {
        let Some(agenda) = self.agenda.clone() else {
            return;
        };
        let Some(agora) = self.minutos_agenda_atuais() else {
            return;
        };
        let anterior = self.ultimo_minuto_agenda;
        if anterior == Some(agora) {
            return;
        }
        self.ultimo_minuto_agenda = Some(agora);
        if agora < 0 {
            return;
        }
        let agora_u32 = agora as u32;
        // Janela de minutos a avaliar: desde a última avaliação (para
        // não perder um FIXO se a aplicação chamar com pouca
        // frequência); na primeira avaliação, só o minuto actual.
        let inicio_janela = match anterior {
            Some(prev) if agora > prev => (prev + 1) as u32,
            _ => agora_u32,
        };
        let a_comecar: Vec<Block> = agenda
            .blocks
            .iter()
            .filter(|b| b.inicio_agenda() >= inicio_janela && b.inicio_agenda() <= agora_u32)
            .cloned()
            .collect();
        for bloco in &a_comecar {
            match bloco.mode {
                BlockMode::Fixo => self.aplicar_bloco_fixo(bloco),
                BlockMode::Descarte => self.aplicar_bloco_descarte(&agenda, bloco),
                _ => {}
            }
        }
        // Disparo automático: motor parado dispara sozinho no próximo
        // bloco (opção ligada por padrão no modo sem operador).
        if !a_comecar.is_empty()
            && !self.tocando
            && self.config.disparo_automatico
            && !self.fila.is_empty()
        {
            self.tocar();
        }
        // Bloco normal atrasado: o item atual ainda é do bloco
        // anterior e já estamos dentro do bloco seguinte — regista o
        // atraso uma vez por bloco (não há recuperação sem FIXO).
        if self.tocando {
            if let Some(bloco) = agenda.bloco_em(agora_u32) {
                if bloco.mode == BlockMode::Normal {
                    let item_bloco = self
                        .atual
                        .as_ref()
                        .and_then(|a| a.item.queue_item.block_id.clone());
                    if let Some(ib) = item_bloco {
                        if ib != bloco.id && !self.blocos_com_atraso_aviso.contains(&bloco.id) {
                            let atraso = agora_u32.saturating_sub(bloco.inicio_agenda());
                            if atraso > 0 {
                                self.blocos_com_atraso_aviso.push(bloco.id.clone());
                                let mensagem = format!(
                                    "Bloco {} começou com atraso de {atraso} minutos",
                                    bloco.name
                                );
                                self.registar_aviso(&mensagem);
                                let agora_iso = self.relogio.wall_clock_iso8601();
                                self.log.push(PlayLogEntry {
                                    started_at: agora_iso.clone(),
                                    ended_at: Some(agora_iso),
                                    track_code: None,
                                    title_snapshot: mensagem.clone(),
                                    artist_snapshot: String::new(),
                                    sha256_snapshot: None,
                                    item_type: "aviso_agenda".to_string(),
                                    origin: QueueOrigin::Programado,
                                    operator: self.config.operador.clone(),
                                    aired: false,
                                    cut_reason: Some(mensagem),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // ── Agendador: internos ────────────────────────────────────────

    /// Minutos de agenda actuais (minutos desde as 00:00 do dia da
    /// agenda; sem agenda, minutos desde as 00:00 de hoje). `None` se
    /// o relógio não der uma hora legível.
    fn minutos_agenda_atuais(&self) -> Option<i64> {
        let iso = self.relogio.wall_clock_iso8601();
        match &self.agenda {
            Some(agenda) => minutos_agenda(&agenda.date, &iso),
            None => minutos_dia_de_iso(&iso).map(|(_, minutos, _)| minutos as i64),
        }
    }

    /// Minutos de agenda de uma entrada do mapa (`HH:MM` do dia da
    /// agenda). Entradas da madrugada (antes do fim do bloco noturno)
    /// pertencem ao dia seguinte (+1440) — a regra vive em
    /// [`minutos_agenda_de_item_fixo`] (`schedule.rs`), partilhada
    /// com os itens fixos da grade.
    fn minutos_agenda_de_entrada(&self, entrada_min: u16) -> u32 {
        minutos_agenda_de_item_fixo(self.agenda.as_ref(), entrada_min)
    }

    /// Enche um bloco da grade com músicas, do minuto `comeco` ao
    /// minuto `fim` (minutos de agenda), até `teto` itens. A duração
    /// de cada ficheiro vem primeiro do registo (H26 — `registos.json`
    /// ou sidecar); só sem duração conhecida é que o ficheiro é
    /// decodificado para a medir. Ficheiros que falham o decode são
    /// saltados. `itens_fixos` são os itens fixos
    /// da grade ainda por enfileirar (por ordem de hora): quando o
    /// enchimento chega à hora de um deles, ele entra na fila antes
    /// da próxima música (A1). Devolve o nº de itens enfileirados.
    fn encher_bloco_grade(
        &mut self,
        bloco: &GradeBlock,
        resolver: &mut Resolver,
        comeco: u32,
        fim: u32,
        teto: usize,
        itens_fixos: &mut VecDeque<(u32, MapEntry)>,
    ) -> usize {
        if teto == 0 || comeco >= fim {
            return 0;
        }
        // H21: a pasta do bloco é confinada à pasta base da rádio —
        // um `PASTA=../...` ou absoluto fora da base não enche nada
        // (o bloco é ignorado, com aviso, sem tocar no disco).
        let Some(pasta) = resolver.caminho_pasta(&bloco.folder) else {
            self.registar_aviso(&format!(
                "Bloco da grade {:02}:{:02} ignorado — a pasta {:?} está fora da pasta base da rádio",
                bloco.start_hour(),
                bloco.start_minute(),
                bloco.folder
            ));
            return 0;
        };
        let bloco_id = format!(
            "grade-{:02}:{:02}",
            bloco.start_hour(),
            bloco.start_minute()
        );
        let mut adicionados = 0usize;
        let mut tentativas = 0usize;
        let mut minuto = comeco;
        while minuto < fim && adicionados < teto && tentativas < teto * 3 + 10 {
            // A1: item fixo cuja hora chegou — entra antes da próxima música.
            adicionados +=
                self.drenar_itens_fixos_ate(itens_fixos, minuto, Some(bloco_id.clone()), resolver);
            tentativas += 1;
            let Some(caminho) = self.escolher_musica_do_bloco(bloco, resolver, &pasta) else {
                break;
            };
            // H26: a duração vem primeiro do registo (registos.json
            // ou sidecar) — carregar a grade não decodifica cada
            // ficheiro inteiro só para a medir (cada Opus era um
            // spawn de ffmpeg). Sem duração conhecida, o decode
            // continua a ser o fallback.
            let duracao = match resolver.duracao_conhecida(&caminho) {
                Some(duracao) => duracao,
                None => match self.decodificador.decodificar(&caminho) {
                    Ok(audio) => audio.duracao_ms(),
                    Err(_) => continue,
                },
            };
            if duracao == 0 {
                continue;
            }
            let titulo = caminho
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Música".to_string());
            self.fila.push_back(ItemResolvido {
                queue_item: QueueItem {
                    kind: QueueItemKind::Musica,
                    code: None,
                    title: titulo,
                    origin: QueueOrigin::Programado,
                    block_id: Some(bloco_id.clone()),
                },
                caminho: Some(caminho),
                e_texto: false,
                duracao_ms: Some(duracao),
                cue: CuePoints::default(),
                ganho: 1.0,
                repetir: false,
                inicio_previsto_min: Some(minuto),
                hora_fixa: false,
            });
            adicionados += 1;
            minuto += duracao.div_ceil(60_000) as u32;
        }
        adicionados
    }

    /// Escolhe a próxima música de um bloco da grade, segundo a regra:
    /// sorteio determinístico, sequência alfabética em ciclo, ou
    /// sorteio sem repetir os ficheiros recentes (`sem_repetir_2h` e
    /// `sem_repetir_artista_1h` — a de artista cai para ficheiro em
    /// v1, por não haver metadados de artista no núcleo).
    fn escolher_musica_do_bloco(
        &mut self,
        bloco: &GradeBlock,
        resolver: &mut Resolver,
        pasta: &Path,
    ) -> Option<PathBuf> {
        match bloco.rule {
            GradeRule::Sequencial => resolver.proxima_musica_sequencial(pasta),
            _ => {
                for _ in 0..8 {
                    let candidato = resolver.sortear_musica(pasta)?;
                    if !self.historico_recente.contains(&candidato) {
                        self.historico_recente.push_back(candidato.clone());
                        if self.historico_recente.len() > 20 {
                            self.historico_recente.pop_front();
                        }
                        return Some(candidato);
                    }
                }
                resolver.sortear_musica(pasta)
            }
        }
    }

    /// Aplica um bloco FIXO que começa agora: corta o item atual com
    /// fade-out de 500 ms (log `cortado por bloco fixo`) e descarta o
    /// resto do bloco anterior da fila.
    fn aplicar_bloco_fixo(&mut self, bloco: &Block) {
        let item_de_outro_bloco = match &self.atual {
            Some(atual) => atual.item.queue_item.block_id.as_deref() != Some(bloco.id.as_str()),
            None => false,
        };
        if item_de_outro_bloco {
            self.cortar_atual_por_fixo();
        }
        let inicio = bloco.inicio_agenda();
        let mut restantes = VecDeque::new();
        while let Some(item) = self.fila.pop_front() {
            let descartar = match item.inicio_previsto_min {
                Some(t) => {
                    t < inicio && item.queue_item.block_id.as_deref() != Some(bloco.id.as_str())
                }
                None => false,
            };
            if descartar {
                self.registar_salto_item(&item, "descartado por bloco fixo");
            } else {
                restantes.push_back(item);
            }
        }
        self.fila = restantes;
        // D2-N1: só descartar a pré-carga se o item pré-carregado
        // saiu da fila com o descarte (ver
        // `descartar_precarga_se_item_saiu`).
        self.descartar_precarga_se_item_saiu();
    }

    /// Descarta a pré-carga só quando o item pré-carregado já não
    /// está na fila (D2-N1, 2.ª ronda): `avancar()` só usa o
    /// pré-carregado quando ele é o item que vai tocar
    /// (`proximo_item == item`), por isso manter a pré-carga de um
    /// item que continua na fila nunca está errado — e evita
    /// decodificar o próximo item em síncrono, com o lock retido,
    /// no `pular()` e no FIXO. Se o item saiu da fila (foi
    /// descartado pela operação), a pré-carga tem de sair também —
    /// senão ficava pendurada e bloqueava qualquer pré-carga nova
    /// (`instalar_precarga` recusa com um pré-carregado presente).
    fn descartar_precarga_se_item_saiu(&mut self) {
        let sobreviveu = match &self.proximo_item {
            Some(pre) => self.fila.iter().any(|item| item == pre),
            None => false,
        };
        if !sobreviveu {
            self.proximo_precarregado = None;
            self.proximo_item = None;
        }
    }
    fn cortar_atual_por_fixo(&mut self) {
        let Some(atual) = self.atual.as_mut() else {
            return;
        };
        let taxa = self.config.sample_rate as usize;
        let fade_frames = (500 * taxa) / 1000;
        atual.item.cue.fade_out_ms = Some(500);
        atual.fim = (atual.pos + fade_frames).min(atual.fim);
        atual.motivo_fim = Some("cortado por bloco fixo".to_string());
    }

    /// `true` quando há na fila um item com hora marcada (`hora_fixa`)
    /// cuja hora já chegou (NF-C1). Sem relógio legível, `false` —
    /// sem hora, nada está "devido".
    fn tem_item_fixo_devido(&self) -> bool {
        let Some(agora) = self.minutos_agenda_atuais() else {
            return false;
        };
        self.fila
            .iter()
            .any(|i| i.hora_fixa && item_devido(i, agora))
    }

    /// NF-C1/N3 — corta a emergência de enchimento quando um item com
    /// hora marcada fica devido: fade curto de 500 ms e registo no log
    /// como `cortado por item com hora`. Só corta a emergência (a
    /// música de enchimento da grade, que não tem hora dura, toca até
    /// ao fim — o item devido entra a seguir, pela ordem da fila).
    /// Sem efeito quando o atual não é de emergência ou já está a ser
    /// cortado.
    fn cortar_emergencia_se_item_fixo_devido(&mut self) {
        let e_emergencia = self
            .atual
            .as_ref()
            .map(|a| a.item.queue_item.origin == QueueOrigin::Emergencia)
            .unwrap_or(false);
        if !e_emergencia || !self.tem_item_fixo_devido() {
            return;
        }
        let Some(atual) = self.atual.as_mut() else {
            return;
        };
        if atual.motivo_fim.is_some() {
            return;
        }
        let taxa = self.config.sample_rate as usize;
        let fade_frames = (500 * taxa) / 1000;
        atual.item.cue.fade_out_ms = Some(500);
        atual.fim = (atual.pos + fade_frames).min(atual.fim);
        atual.motivo_fim = Some("cortado por item com hora".to_string());
    }

    /// Aplica um bloco DESCARTE que começa agora: não corta nada — o
    /// item atual toca até ao fim e, quando terminar, descartam-se as
    /// inserções do bloco que ultrapassam o início do próximo bloco.
    fn aplicar_bloco_descarte(&mut self, agenda: &Schedule, bloco: &Block) {
        let proximo_inicio = agenda
            .proximo_bloco_apos(bloco.fim_agenda())
            .map(|b| b.inicio_agenda())
            .unwrap_or(bloco.fim_agenda());
        self.descarte_pendente = Some(DescartePendente {
            bloco_id: bloco.id.clone(),
            proximo_inicio_min: proximo_inicio,
        });
    }

    /// Descarta as inserções do bloco `DESCARTE` que ultrapassam o
    /// início do próximo bloco (chamado quando o item atual termina).
    fn aplicar_descarte_pendente(&mut self) {
        let Some(pendente) = self.descarte_pendente.take() else {
            return;
        };
        let mut restantes = VecDeque::new();
        while let Some(item) = self.fila.pop_front() {
            let do_bloco = item.queue_item.block_id.as_deref() == Some(pendente.bloco_id.as_str());
            let ultrapassa = if do_bloco {
                match (item.inicio_previsto_min, item.duracao_ms) {
                    (Some(inicio), Some(duracao)) => {
                        inicio + duracao.div_ceil(60_000) as u32 > pendente.proximo_inicio_min
                    }
                    (Some(inicio), None) => inicio >= pendente.proximo_inicio_min,
                    _ => false,
                }
            } else {
                false
            };
            if ultrapassa {
                self.registar_salto_item(&item, "descartado (descarte de bloco)");
            } else {
                restantes.push_back(item);
            }
        }
        self.fila = restantes;
        // D2-N1: como em `aplicar_bloco_fixo` — só descartar a
        // pré-carga se o item pré-carregado saiu da fila.
        self.descartar_precarga_se_item_saiu();
    }

    /// Regista um aviso do agendador para a UI (sem ir para o log de
    /// execução — só os últimos 8; avisos iguais seguidos não repetem).
    fn registar_aviso(&mut self, mensagem: &str) {
        if self.avisos_agenda.last().map(|a| a.as_str()) == Some(mensagem) {
            return;
        }
        self.avisos_agenda.push(mensagem.to_string());
        if self.avisos_agenda.len() > 8 {
            self.avisos_agenda.remove(0);
        }
    }

    /// P0-9: quando o resolvedor resolveu uma hora certa por fallback
    /// (ficheiro do minuto exacto em falta), o aviso "hora aproximada"
    /// vai para os avisos da agenda, visíveis no No Ar. Fica fora do
    /// log de execução — o log é o registo de auditoria do que foi ao
    /// ar, e o aviso já lá está implícito no ficheiro que tocou.
    fn registar_aviso_hora_aproximada(&mut self, resolver: &Resolver) {
        if let Some(aviso) = resolver.aviso_ultima_resolucao() {
            let aviso = aviso.to_string();
            self.registar_aviso(&aviso);
        }
    }

    /// Regista um item do mapa saltado por hora passada, com o motivo
    /// decidido (`não veiculado (hora passada)`).
    fn registar_salto_hora_passada(&mut self, item: &crate::map_parser::MapItem) {
        let agora = self.relogio.wall_clock_iso8601();
        // H12: o artista vem do cadastro, pelo código (não há
        // ficheiro — o item foi saltado antes de resolver).
        let (artista, sha256) = self.snapshot_para(None, codigo_do_mapa(&item.kind).as_deref());
        self.log.push(PlayLogEntry {
            started_at: agora.clone(),
            ended_at: Some(agora),
            track_code: codigo_do_mapa(&item.kind),
            title_snapshot: item.raw.clone(),
            artist_snapshot: artista,
            sha256_snapshot: sha256,
            item_type: tipo_nome(kind_do_mapa(&item.kind)).to_string(),
            origin: QueueOrigin::Programado,
            operator: self.config.operador.clone(),
            aired: false,
            cut_reason: Some("não veiculado (hora passada)".to_string()),
        });
    }

    /// `true` se o bloco do item estiver `LOCKED` na agenda — esses
    /// itens não podem ser movidos nem removidos no ar.
    fn bloco_bloqueado(&self, block_id: &Option<String>) -> bool {
        match (block_id, &self.agenda) {
            (Some(id), Some(agenda)) => agenda
                .blocks
                .iter()
                .any(|b| &b.id == id && b.mode == BlockMode::Locked),
            _ => false,
        }
    }

    /// `true` enquanto uma pausa manual segura o ar (à espera de
    /// Pular). O Tocar não fura a pausa e o silêncio da espera não
    /// conta para o detector de silêncio.
    pub fn em_pausa_manual(&self) -> bool {
        self.pausa_manual.is_some()
    }

    // ── Índices da UI (H4) ───────────────────────────────────────
    //
    // A lista que a UI mostra (`estado().fila`) **não é** a fila
    // crua: exclui o item já pré-carregado ("próximo"), que a UI
    // mostra à parte. Sem pré-carga, os índices coincidem; com ela,
    // os índices da UI a partir da posição do pré-carregado
    // deslocam-se uma casa — e é aqui, num só sítio, que se traduz:
    // todos os métodos da fila recebem **índices da UI** (os da
    // lista que o operador vê) e traduzem-nos para índices crus
    // antes de tocar na fila. A UI nunca precisa de saber onde está
    // o pré-carregado, e nenhum método pode atingir o item errado
    // por causa de um item com hora futura (`pre_pos > 0`).

    /// Posição do item já pré-carregado ("próximo") na fila crua,
    /// quando há um. `None` = nada pré-carregado (a lista da UI é
    /// a fila crua, índice a índice).
    fn posicao_pre_carregado(&self) -> Option<usize> {
        self.proximo_item
            .as_ref()
            .and_then(|p| self.fila.iter().position(|i| i == p))
    }

    /// Traduz um índice da UI (índice em `estado().fila`) para o
    /// índice cru na fila interna. Devolve `None` para índices fora
    /// da lista da UI.
    fn indice_ui_para_cru(&self, indice_ui: usize) -> Option<usize> {
        let cru = match self.posicao_pre_carregado() {
            Some(p) if indice_ui >= p => indice_ui + 1,
            _ => indice_ui,
        };
        if cru < self.fila.len() {
            Some(cru)
        } else {
            None
        }
    }

    /// Traduz uma posição de inserção da UI (inserir **antes** do
    /// item `indice_ui` da lista; `indice_ui` igual ao tamanho da
    /// lista = inserir no fim) para a posição crua na fila interna.
    /// Índices além do fim colam-se ao fim, como antes.
    fn posicao_insercao_ui_para_cru(&self, indice_ui: usize) -> usize {
        let fim_ui = self
            .fila
            .len()
            .saturating_sub(usize::from(self.posicao_pre_carregado().is_some()));
        if indice_ui >= fim_ui {
            return self.fila.len();
        }
        self.indice_ui_para_cru(indice_ui)
            .unwrap_or(self.fila.len())
    }

    /// Insere uma pausa manual no fim da fila (item 2 do feedback
    /// v0.1.0): quando chegar a vez dela, o motor segura o ar sem
    /// áudio até o operador a pular.
    pub fn inserir_pausa(&mut self) {
        let item = ItemResolvido::manual(
            QueueItemKind::Pausa,
            "Pausa manual".to_string(),
            None,
            QueueOrigin::Manual,
            1.0,
            false,
        );
        self.inserir_item_em(self.fila.len(), item);
    }

    /// Insere uma pausa manual na posição `indice` da fila (**índice
    /// da UI**: 0 = a seguir ao item atual; `indice >= len` = no
    /// fim). É o caminho do largar (drop) do botão "Pausa" dos
    /// Spaces na fila.
    pub fn inserir_pausa_em(&mut self, indice: usize) {
        let item = ItemResolvido::manual(
            QueueItemKind::Pausa,
            "Pausa manual".to_string(),
            None,
            QueueOrigin::Manual,
            1.0,
            false,
        );
        self.inserir_item_em(indice, item);
    }

    /// Insere um item manual na posição `indice` da fila (**índice
    /// da UI**: 0 = a seguir ao item atual; `indice >= len` = no
    /// fim). É o caminho canónico dos largares (drop) na UI: pausa,
    /// ficheiro de uma pasta ou botão dos Spaces. Se a frente da
    /// fila muda, o pré-carregamento é invalidado (como em
    /// `mover_na_fila`).
    pub fn inserir_item_em(&mut self, indice: usize, item: ItemResolvido) {
        let indice = self.posicao_insercao_ui_para_cru(indice);
        self.fila.insert(indice, item);
        if indice == 0 {
            self.proximo_precarregado = None;
            self.proximo_item = None;
        }
    }

    /// Insere um item manual no fim da fila (operador/botoneira).
    /// `caminho` é o ficheiro a tocar (`None` = só título, sem áudio).
    pub fn adicionar_manual(
        &mut self,
        kind: QueueItemKind,
        titulo: String,
        caminho: Option<PathBuf>,
        origem: QueueOrigin,
    ) {
        self.fila.push_back(ItemResolvido {
            queue_item: QueueItem {
                kind,
                code: None,
                title: titulo,
                origin: origem,
                block_id: None,
            },
            caminho,
            e_texto: false,
            duracao_ms: None,
            cue: CuePoints::default(),
            ganho: 1.0,
            repetir: false,
            inicio_previsto_min: None,
            hora_fixa: false,
        });
    }

    /// Insere um item manual **a seguir ao item atual** (inserção
    /// urgente do operador, sem parar o ar).
    pub fn adicionar_urgente(
        &mut self,
        kind: QueueItemKind,
        titulo: String,
        caminho: Option<PathBuf>,
        origem: QueueOrigin,
    ) {
        self.adicionar_urgente_com_opcoes(kind, titulo, caminho, origem, 1.0, false);
    }

    /// Como `adicionar_urgente`, mas com ganho (volume) e loop próprios
    /// — é o caminho dos botões dos Spaces/botoneira.
    pub fn adicionar_urgente_com_opcoes(
        &mut self,
        kind: QueueItemKind,
        titulo: String,
        caminho: Option<PathBuf>,
        origem: QueueOrigin,
        ganho: f32,
        repetir: bool,
    ) {
        self.fila.push_front(ItemResolvido {
            queue_item: QueueItem {
                kind,
                code: None,
                title: titulo,
                origin: origem,
                block_id: None,
            },
            caminho,
            e_texto: false,
            duracao_ms: None,
            cue: CuePoints::default(),
            ganho: ganho.clamp(0.0, 2.0),
            repetir,
            inicio_previsto_min: None,
            hora_fixa: false,
        });
        self.proximo_precarregado = None;
        self.proximo_item = None;
    }

    /// Move um item dentro da fila (`de` → `para`, **índices da UI**:
    /// 0 = próximo a ir ao ar, na lista que o operador vê). O item
    /// atual não se move. Se a frente da fila muda, o
    /// pré-carregamento é invalidado (o próximo volta a ser
    /// decodificado). Devolve `false` com índices inválidos ou
    /// iguais, ou quando o item pertence a um bloco `LOCKED` (não
    /// pode ser editado no ar).
    pub fn mover_na_fila(&mut self, de: usize, para: usize) -> bool {
        let Some(de) = self.indice_ui_para_cru(de) else {
            return false;
        };
        let Some(para) = self.indice_ui_para_cru(para) else {
            return false;
        };
        if de == para {
            return false;
        }
        if let Some(item) = self.fila.get(de) {
            if self.bloco_bloqueado(&item.queue_item.block_id) {
                return false;
            }
        }
        let Some(item) = self.fila.remove(de) else {
            return false;
        };
        self.fila.insert(para, item);
        if de == 0 || para == 0 {
            self.proximo_precarregado = None;
            self.proximo_item = None;
        }
        true
    }

    /// Ganho (volume) de um item da fila, por **índice da UI**
    /// (0 = próximo, na lista que o operador vê).
    pub fn definir_ganho_na_fila(&mut self, index: usize, ganho: f32) -> bool {
        let Some(index) = self.indice_ui_para_cru(index) else {
            return false;
        };
        if let Some(item) = self.fila.get_mut(index) {
            item.ganho = ganho.clamp(0.0, 2.0);
            true
        } else {
            false
        }
    }

    /// Ganho (volume) do item que está no ar neste momento.
    pub fn definir_ganho_atual(&mut self, ganho: f32) -> bool {
        if let Some(atual) = self.atual.as_mut() {
            atual.item.ganho = ganho.clamp(0.0, 2.0);
            true
        } else {
            false
        }
    }

    /// Liga/desliga o loop de um item da fila, por **índice da UI**
    /// (0 = próximo, na lista que o operador vê).
    pub fn definir_repetir_na_fila(&mut self, index: usize, repetir: bool) -> bool {
        let Some(index) = self.indice_ui_para_cru(index) else {
            return false;
        };
        if let Some(item) = self.fila.get_mut(index) {
            item.repetir = repetir;
            true
        } else {
            false
        }
    }

    /// Liga/desliga o loop do item que está no ar neste momento.
    pub fn definir_repetir_atual(&mut self, repetir: bool) -> bool {
        if let Some(atual) = self.atual.as_mut() {
            atual.item.repetir = repetir;
            true
        } else {
            false
        }
    }

    /// Remove o item da fila na posição `index` (**índice da UI**:
    /// 0 = próximo a ir ao ar, na lista que o operador vê). Devolve
    /// o item removido, registado no log como excluído. Devolve
    /// `None` com índice inválido ou quando o item pertence a um
    /// bloco `LOCKED`.
    pub fn remover_da_fila(&mut self, index: usize) -> Option<ItemResolvido> {
        let index = self.indice_ui_para_cru(index)?;
        if let Some(item) = self.fila.get(index) {
            if self.bloco_bloqueado(&item.queue_item.block_id) {
                return None;
            }
        }
        let item = self.fila.remove(index)?;
        if index == 0 {
            self.proximo_precarregado = None;
            self.proximo_item = None;
        }
        // H12: artista/SHA do ficheiro removido (para o log provar o
        // que estava na fila).
        let (artista, sha256) =
            self.snapshot_para(item.caminho.as_deref(), item.queue_item.code.as_deref());
        self.log.push(PlayLogEntry {
            started_at: self.relogio.wall_clock_iso8601(),
            ended_at: None,
            track_code: item.queue_item.code.clone(),
            title_snapshot: item.queue_item.title.clone(),
            artist_snapshot: artista,
            sha256_snapshot: sha256,
            item_type: tipo_nome(item.queue_item.kind).to_string(),
            origin: item.queue_item.origin,
            operator: self.config.operador.clone(),
            aired: false,
            cut_reason: Some("excluído da fila pelo operador".to_string()),
        });
        Some(item)
    }

    /// Limpa a fila (os itens que ainda não foram ao ar), registando
    /// cada um como excluído. O item atual continua a tocar. Itens de
    /// blocos `LOCKED` ficam na fila (não podem ser editados no ar).
    pub fn limpar_fila(&mut self) {
        let mut restantes = VecDeque::new();
        while let Some(item) = self.fila.pop_front() {
            if self.bloco_bloqueado(&item.queue_item.block_id) {
                restantes.push_back(item);
            } else {
                self.registar_salto_item(&item, "excluído da fila pelo operador");
            }
        }
        self.fila = restantes;
        self.proximo_precarregado = None;
        self.proximo_item = None;
    }

    /// Limpa a fila na virada automática do dia (O1-N1, 2.ª ronda):
    /// descarta os itens da programação do dia anterior, mas PRESERVA
    /// os itens inseridos à mão pelo operador (`origin == Manual` — o
    /// que inclui as pausas manuais em espera, que só existem por
    /// inserção manual) e os itens de blocos `LOCKED`. Os itens
    /// descartados vão para o log com o motivo "removido na virada
    /// automática do dia" — nunca "pelo operador", porque o descarte
    /// é automático. O item atual continua a tocar. A pré-carga só é
    /// descartada se o item pré-carregado tiver sido descartado; se
    /// sobreviveu, a pré-carga mantém-se. É este o método que o
    /// caminho de sistema (arranque/virada) usa; o caminho manual
    /// continua a usar `limpar_fila()`.
    pub fn limpar_fila_preservando_manuais(&mut self) {
        let mut restantes = VecDeque::new();
        let mut preservados = 0usize;
        while let Some(item) = self.fila.pop_front() {
            let manual = item.queue_item.origin == QueueOrigin::Manual;
            if manual || self.bloco_bloqueado(&item.queue_item.block_id) {
                restantes.push_back(item);
                preservados += 1;
            } else {
                self.registar_salto_item(&item, "removido na virada automática do dia");
            }
        }
        self.fila = restantes;
        let pre_carregado_sobreviveu = match &self.proximo_item {
            Some(pre) => self.fila.iter().any(|item| item == pre),
            None => false,
        };
        if !pre_carregado_sobreviveu {
            self.proximo_precarregado = None;
            self.proximo_item = None;
        }
        if preservados == 1 {
            self.registar_aviso("Virada do dia: 1 item manual preservado na fila");
        } else if preservados > 1 {
            self.registar_aviso(&format!(
                "Virada do dia: {preservados} itens manuais preservados na fila"
            ));
        }
    }

    /// Regista uma entrada manual no log (ex.: execução registada
    /// pelo operador fora do motor). O motor é a fonte da verdade do
    /// log, mas a UI pode registar execuções manuais por aqui.
    pub fn registar_entrada(&mut self, entrada: PlayLogEntry) {
        self.log.push(entrada);
    }

    // ── Transporte ─────────────────────────────────────────────────

    /// Começa a tocar a fila (a partir do item atual, ou do primeiro
    /// da fila). Se a fila estiver vazia, o motor fica à espera —
    /// o silêncio dispara a emergência ao fim do limite.
    /// Uma pausa manual em espera **não** é furada pelo Tocar: o
    /// ar continua seguro até o Pular (item 2 do feedback v0.1.0).
    pub fn tocar(&mut self) {
        self.tocando = true;
        self.pausado = false;
        if self.atual.is_none() && self.pausa_manual.is_none() {
            self.avancar();
        }
    }

    /// Pausa o ar. O silêncio da pausa **não** conta para o detector
    /// de silêncio (a pausa é deliberada).
    pub fn pausar(&mut self) {
        self.pausado = true;
    }

    /// Retoma o ar após uma pausa.
    pub fn retomar(&mut self) {
        self.pausado = false;
        self.tocando = true;
    }

    /// Para o ar e limpa a fila. O item atual é registado como
    /// cortado (“parado pelo operador”). Uma pausa manual em espera
    /// também é desfeita (registada como parada pelo operador).
    pub fn parar(&mut self) {
        if let Some(atual) = self.atual.take() {
            self.registar_fim(&atual, false, Some("parado pelo operador".to_string()));
        }
        if let Some(pausa) = self.pausa_manual.take() {
            self.registar_fim_pausa(&pausa, "parado pelo operador");
        }
        self.fila.clear();
        self.proximo_precarregado = None;
        self.proximo_item = None;
        self.tocando = false;
        self.pausado = false;
        self.emergencia_ativa = false;
    }

    /// Pula o item atual para o próximo. O item atual é registado
    /// como cortado (“cortado pelo operador”).
    ///
    /// Com uma pausa manual em espera, é **o Pular que retoma a
    /// programação** (item 2 do feedback v0.1.0): a pausa é
    /// registada como pulada e o motor avança para o seguinte. O
    /// pré-carregado mantém-se — é o item a seguir à pausa, já
    /// decodificado.
    ///
    /// Sem pausa em espera, o pré-carregado **também se mantém**
    /// quando o item pré-carregado continua a ser o próximo devido
    /// (D2-N1): `avancar()` só o usa quando ele é o item que vai
    /// tocar, por isso o descarte era desnecessário — e custava um
    /// decode síncrono do próximo item, com o lock retido. O
    /// pré-carregado só é descartado quando já não está na fila
    /// (ver `descartar_precarga_se_item_saiu`).
    pub fn pular(&mut self) {
        if let Some(pausa) = self.pausa_manual.take() {
            self.registar_fim_pausa(&pausa, "pausa manual pulada pelo operador");
            if self.tocando {
                self.avancar();
            }
            return;
        }
        if let Some(atual) = self.atual.take() {
            self.registar_fim(&atual, false, Some("cortado pelo operador".to_string()));
        }
        self.descartar_precarga_se_item_saiu();
        if self.tocando {
            self.avancar();
        }
    }

    // ── Pré-carregamento (gapless) ────────────────────────────────

    /// Seleciona o próximo item a pré-carregar — o próximo item
    /// *devido* com áudio (textos não têm áudio para pré-carregar;
    /// itens com hora futura não são devidos; uma pausa manual é um
    /// corte limpo e nunca se pré-carrega para lá dela) — sem
    /// decodificar nem tocar na fila. É a selecção partilhada pela
    /// pré-carga síncrona e pela pré-carga em duas fases (H25).
    fn selecionar_proximo_para_precarga(&self) -> Option<ItemResolvido> {
        for i in self.fila.iter() {
            if i.queue_item.kind == QueueItemKind::Pausa {
                break;
            }
            if !i.e_texto
                && i.caminho.is_some()
                && match self.minutos_agenda_atuais() {
                    Some(agora) => item_devido(i, agora),
                    None => true,
                }
            {
                return Some(i.clone());
            }
        }
        None
    }

    /// Prepara a pré-carga do próximo item (H25): devolve o item a
    /// decodificar, **sem decodificar** e sem tocar na fila.
    ///
    /// É a primeira metade da pré-carga em duas fases: a aplicação
    /// chama isto com o lock do motor retido (é barato — só escolhe
    /// o item), larga o lock, decodifica o ficheiro sem o lock
    /// (noutra thread ou no thread de trabalho) e volta a pegar no
    /// lock para [`PlayoutEngine::instalar_precarga`]. Assim o decode
    /// de um Opus inteiro (lento, com spawn de `ffmpeg`) nunca
    /// bloqueia as polls de 1 Hz, o Pular nem o FIXO. `None` = não há
    /// nada para pré-carregar (ou já há um pré-carregado).
    pub fn preparar_precarga(&self) -> Option<ItemResolvido> {
        if self.proximo_precarregado.is_some() {
            return None;
        }
        self.selecionar_proximo_para_precarga()
    }

    /// Instala o áudio já decodificado (fora do lock) como o próximo
    /// pré-carregado (H25, segunda metade). Só instala se o item
    /// continuar a ser o próximo a pré-carregar — se a fila mudou
    /// entretanto (o operador pulou ou removeu o item), o buffer é
    /// recusado (`false`) e descarta-se, sem tocar na fila. Com o
    /// próximo instalado, o crossfade/gapless funciona como antes.
    pub fn instalar_precarga(&mut self, item: ItemResolvido, audio: DecodedAudio) -> bool {
        if self.proximo_precarregado.is_some() {
            return false;
        }
        if self.selecionar_proximo_para_precarga().as_ref() != Some(&item) {
            return false;
        }
        let audio = audio.reamostrar_para(self.config.sample_rate, self.config.channels);
        self.proximo_precarregado = Some(audio);
        self.proximo_item = Some(item);
        // A transição entre o item atual e este próximo decide se há
        // crossfade e com que duração (AU-M9).
        self.recalcular_crossfade();
        true
    }

    /// Rejeita uma pré-carga cuja decodificação falhou fora do lock
    /// (H25): remove o item da fila e regista-o no log com o motivo
    /// — o mesmo que a pré-carga síncrona fazia ao falhar o decode.
    /// Devolve `false` se o item já não estiver na fila.
    pub fn rejeitar_precarga(&mut self, item: &ItemResolvido, motivo: &str) -> bool {
        let Some(indice) = self.fila.iter().position(|i| i == item) else {
            return false;
        };
        let Some(saltado) = self.fila.remove(indice) else {
            return false;
        };
        self.registar_salto_item(&saltado, motivo);
        true
    }

    /// Decodifica o próximo item da fila (se ainda não estiver
    /// pré-carregado). A aplicação chama isto na thread de trabalho
    /// enquanto o item atual toca, para o crossfade não esperar por
    /// decode. Itens que falham o decode são saltados aqui (com
    /// registo no log) e o método tenta o seguinte.
    ///
    /// NF-C1: pré-carrega o próximo item *devido* (o que `avancar`
    /// vai tocar a seguir), não a frente da fila — a frente pode ser
    /// um item com hora futura, que ainda não vai tocar.
    ///
    /// **Síncrono (H25):** decodifica com o lock do motor retido —
    /// no caminho do produtor (renderizar/polls de 1 Hz), a aplicação
    /// deve preferir a pré-carga em duas fases
    /// ([`PlayoutEngine::preparar_precarga`] → decode sem o lock →
    /// [`PlayoutEngine::instalar_precarga`]).
    pub fn precarregar_proximo(&mut self) {
        if self.proximo_precarregado.is_some() {
            return;
        }
        for _ in 0..32 {
            let Some(item) = self.preparar_precarga() else {
                return;
            };
            let Some(caminho) = item.caminho.clone() else {
                // A selecção só devolve itens com caminho; se isto
                // acontecer, é um invariante quebrado — degradar com
                // log em vez de pânico.
                self.rejeitar_precarga(&item, "item sem ficheiro de áudio");
                continue;
            };
            match self.decodificador.decodificar(&caminho) {
                Ok(audio) => {
                    self.instalar_precarga(item, audio);
                    return;
                }
                Err(erro) => {
                    self.rejeitar_precarga(&item, &format!("falha ao decodificar: {erro}"));
                }
            }
        }
    }

    // ── Renderização (thread produtora) ───────────────────────────

    /// Renderiza `n_frames` de áudio (intercalado, `f32`) para a
    /// saída. Chamado pela thread produtora da aplicação, que empurra
    /// o resultado para o ring buffer. **Nunca** é chamado pelo
    /// callback de áudio.
    ///
    /// - Pausado ou parado → silêncio (sem contar para o detector).
    /// - Fim de um item → regista-o no log e avança para o próximo.
    /// - Crossfade: nos últimos `crossfade_ms`, mistura o próximo
    ///   item pré-carregado (ganho linear).
    /// - Silêncio contínuo > limite → fila de emergência.
    pub fn renderizar(&mut self, n_frames: usize) -> Vec<f32> {
        let canais = self.config.channels as usize;
        let mut saida = vec![0.0f32; n_frames * canais];
        if !self.tocando || self.pausado {
            return saida;
        }
        // O relógio operacional é avaliado em cada ciclo de renderização
        // (0.6): FIXO/DESCARTE à hora, disparo automático, atrasos.
        self.verificar_agendador();
        if self.pausa_manual.is_some() {
            // Pausa manual em espera: silêncio deliberado — não
            // conta para o detector de silêncio, não dispara a
            // emergência e não avança (só o Pular retoma o ar).
            return saida;
        }
        if self.atual.is_none() {
            self.avancar();
        }
        if self.atual.is_none() {
            // Nada para tocar: silêncio — conta para a emergência.
            self.contar_silencio(&saida);
            self.verificar_emergencia();
            return saida;
        }

        let mut i = 0;
        while i < n_frames {
            // NF-C1/N3: a emergência de enchimento não segura o ar
            // quando um item com hora marcada fica devido — só um item
            // FIXO corta; a música de enchimento da grade NÃO é
            // cortada (não é emergência). O corte é um fade curto,
            // como o do bloco FIXO.
            self.cortar_emergencia_se_item_fixo_devido();
            let Some(atual) = self.atual.as_mut() else {
                break;
            };
            let restantes = atual.fim.saturating_sub(atual.pos);
            if restantes == 0 {
                // Item em loop: volta ao início em vez de avançar.
                if atual.item.repetir {
                    atual.pos = atual.inicio;
                    atual.proximo_consumido = 0;
                    continue;
                }
                self.terminar_atual();
                self.avancar();
                if self.atual.is_none() {
                    break;
                }
                continue;
            }
            // Crossfade: se o próximo está pré-carregado e o item atual
            // está na janela de crossfade da transição (AU-M9 — a
            // janela é 0 no corte limpo), misturar. Itens em loop
            // não fazem crossfade (o próximo só entra quando o loop pára).
            let janela_crossfade = atual.fim.saturating_sub(atual.inicio_crossfade);
            let em_crossfade = self.proximo_precarregado.is_some()
                && !atual.item.repetir
                && janela_crossfade > 0
                && restantes <= janela_crossfade;
            let bloco = (n_frames - i).min(restantes);
            if em_crossfade {
                self.renderizar_crossfade(&mut saida, i, bloco);
            } else {
                self.renderizar_direto(&mut saida, i, bloco);
            }
            i += bloco;
            let terminado = self.atual.as_ref().map(|a| a.pos >= a.fim).unwrap_or(true);
            if terminado {
                // Item em loop: volta ao início sem registar novo fim.
                if self.atual.as_ref().map(|a| a.item.repetir).unwrap_or(false) {
                    if let Some(atual) = self.atual.as_mut() {
                        atual.pos = atual.inicio;
                        atual.proximo_consumido = 0;
                    }
                    continue;
                }
                self.terminar_atual();
                self.avancar();
                if self.atual.is_none() {
                    break;
                }
            }
        }
        self.contar_silencio(&saida);
        self.verificar_emergencia();
        saida
    }

    /// Estado atual do motor, para a UI.
    pub fn estado(&self) -> EstadoMotor {
        let (atual, posicao_ms, restante_ms) = match &self.atual {
            Some(a) => {
                let pos_ms = (a.pos as u64 * 1000) / self.config.sample_rate as u64;
                let rest_ms =
                    ((a.fim.saturating_sub(a.pos)) as u64 * 1000) / self.config.sample_rate as u64;
                (Some(resumo(&a.item)), pos_ms, Some(rest_ms))
            }
            // Pausa manual em espera: aparece como o item "no ar"
            // (tipo "pausa", sem duração) até o operador a pular.
            None => match &self.pausa_manual {
                Some(pausa) => (Some(resumo(&pausa.item)), 0, None),
                None => (None, 0, None),
            },
        };
        let bloco_atual = self.agenda.as_ref().and_then(|agenda| {
            let agora = self.minutos_agenda_atuais()?;
            agenda.bloco_em(agora.max(0) as u32).map(|b| b.id.clone())
        });
        EstadoMotor {
            tocando: self.tocando,
            pausado: self.pausado,
            atual,
            posicao_ms,
            restante_ms,
            proximo: self.proximo_item.as_ref().map(resumo),
            fila: {
                // A fila restante, sem o item já pré-carregado (que é
                // o "próximo" e não está necessariamente à frente: com
                // a espera pela hora (NF-C1), o próximo devido pode
                // estar atrás de itens com hora futura). A posição do
                // pré-carregado vive em `posicao_pre_carregado` — é
                // a mesma que os métodos da fila usam para traduzir
                // os índices da UI (H4).
                let pre_pos = self.posicao_pre_carregado();
                self.fila
                    .iter()
                    .enumerate()
                    .filter(|(idx, _)| Some(*idx) != pre_pos)
                    .map(|(_, i)| resumo(i))
                    .collect()
            },
            silencio_ms: self.silencio_ms,
            emergencia_ativa: self.emergencia_ativa,
            pausa_manual: self.pausa_manual.is_some(),
            total_log: self.log.len(),
            bloco_atual,
            avisos_agenda: self.avisos_agenda.clone(),
        }
    }

    // ── Internos ───────────────────────────────────────────────────

    fn crossfade_frames(&self) -> usize {
        (self.config.crossfade_ms as usize * self.config.sample_rate as usize) / 1000
    }

    /// Transição entre o item atual e o próximo (AU-M9, guia §4.2).
    fn transicao(&self, atual: QueueItemKind, proximo: QueueItemKind) -> Transicao {
        use QueueItemKind::*;
        // Corte limpo só nas transições comercial↔música (o comercial
        // não entra em fade sobre a música anterior, nem a música
        // sobre o fim do comercial). As restantes transições com
        // comercial (ex.: vinheta→comercial) mantêm o crossfade geral.
        if self.config.mistura.corte_limpo_comercial
            && ((atual == Comercial && proximo == Musica)
                || (atual == Musica && proximo == Comercial))
        {
            return Transicao::CorteLimpo;
        }
        match (atual, proximo) {
            (Musica, Musica) => Transicao::Crossfade(self.config.mistura.musica_musica_ms),
            (Musica, Vinheta)
            | (Musica, VinhetaHoraCerta)
            | (Vinheta, Musica)
            | (VinhetaHoraCerta, Musica) => {
                if self.config.mistura.vinheta_sobre_intro {
                    Transicao::Crossfade(self.config.crossfade_ms)
                } else {
                    Transicao::CorteLimpo
                }
            }
            _ => Transicao::Crossfade(self.config.crossfade_ms),
        }
    }

    /// Recalcula a janela de crossfade do item atual quando o próximo
    /// item é conhecido (AU-M9): a transição decide se há crossfade e
    /// com que duração. Só recalcula antes de o crossfade começar —
    /// a meio de um crossfade, não se mexe na janela.
    fn recalcular_crossfade(&mut self) {
        let Some((kind_atual, kind_proximo)) = self
            .atual
            .as_ref()
            .zip(self.proximo_item.as_ref())
            .map(|(a, p)| (a.item.queue_item.kind, p.queue_item.kind))
        else {
            return;
        };
        let transicao = self.transicao(kind_atual, kind_proximo);
        let Some(atual) = self.atual.as_mut() else {
            return;
        };
        if atual.pos > atual.inicio_crossfade {
            return;
        }
        let taxa = self.config.sample_rate as usize;
        match transicao {
            Transicao::Crossfade(ms) => {
                let frames = (ms as usize * taxa) / 1000;
                atual.inicio_crossfade = atual.fim.saturating_sub(frames).max(atual.inicio);
            }
            Transicao::CorteLimpo => {
                atual.inicio_crossfade = atual.fim;
            }
        }
    }

    /// Avança para o próximo item da fila (ou da emergência).
    /// Textos ao vivo são registados como executados na hora e o
    /// motor avança logo para o seguinte. Itens que falham o decode
    /// são saltados com registo no log.
    ///
    /// NF-C1 — espera pela hora: um item com hora marcada (mapa ou
    /// item fixo da grade) **não começa antes da sua hora**. O motor
    /// procura o primeiro item *devido* na fila — a música de
    /// enchimento da grade (sem hora marcada) é devida e preenche a
    /// espera; o item com hora futura fica na fila, no lugar, até à
    /// sua hora. Sem nenhum item devido, o motor não começa nada
    /// (silêncio — a emergência cobre-o quando configurada — até à
    /// próxima avaliação).
    fn avancar(&mut self) {
        for _ in 0..64 {
            // A emergência tem prioridade quando está ativa e a fila
            // normal acabou: o item de emergência é o “próximo”.
            // NF-C1/N3: mas não quando já há um item com hora marcada
            // devido na fila — esse item vai ao ar, não a emergência.
            if self.emergencia_ativa && !self.tem_item_fixo_devido() {
                if let Some(item) = self.proximo_emergencia() {
                    self.iniciar_item(item);
                    return;
                }
                self.emergencia_ativa = false;
            }
            let Some(indice) = self.indice_proximo_devido() else {
                // Só itens com hora futura: esperar pela hora.
                return;
            };
            let Some(item) = self.fila.remove(indice) else {
                return;
            };
            if item.queue_item.kind == QueueItemKind::Pausa {
                // Pausa manual (item 2 do feedback v0.1.0): segurar
                // o ar sem áudio até o operador pular — não avança,
                // não toca nada, não dispara a emergência.
                let inicio_iso = self.relogio.wall_clock_iso8601();
                self.pausa_manual = Some(PausaManual { item, inicio_iso });
                return;
            }
            if item.e_texto {
                // Texto ao vivo: não há áudio — regista como executado
                // e avança imediatamente.
                let agora = self.relogio.wall_clock_iso8601();
                // H12: o texto pode estar no cadastro (título/artista).
                let (artista, sha256) =
                    self.snapshot_para(item.caminho.as_deref(), item.queue_item.code.as_deref());
                self.log.push(PlayLogEntry {
                    started_at: agora.clone(),
                    ended_at: Some(agora),
                    track_code: item.queue_item.code.clone(),
                    title_snapshot: item.queue_item.title.clone(),
                    artist_snapshot: artista,
                    sha256_snapshot: sha256,
                    item_type: tipo_nome(item.queue_item.kind).to_string(),
                    origin: item.queue_item.origin,
                    operator: self.config.operador.clone(),
                    aired: true,
                    cut_reason: None,
                });
                continue;
            }
            // Usar o pré-carregado quando for este item (o
            // pré-carregado corresponde ao próximo item devido).
            let audio = if self.proximo_item.as_ref() == Some(&item) {
                self.proximo_precarregado
                    .take()
                    .inspect(|_| self.proximo_item = None)
            } else {
                None
            };
            let audio = match audio {
                Some(a) => {
                    // O crossfade já tocou parte deste item — começar daí.
                    let ja_tocado = std::mem::take(&mut self.proximo_consumido_guardado);
                    self.iniciar_item_com_audio(item, a, ja_tocado);
                    return;
                }
                None => match item.caminho.as_ref() {
                    Some(caminho) => match self.decodificador.decodificar(caminho) {
                        Ok(a) => a.reamostrar_para(self.config.sample_rate, self.config.channels),
                        Err(erro) => {
                            self.registar_salto_item(
                                &item,
                                &format!("falha ao decodificar: {erro}"),
                            );
                            continue;
                        }
                    },
                    None => {
                        self.registar_salto_item(&item, "ficheiro em falta");
                        continue;
                    }
                },
            };
            self.iniciar_item_com_audio(item, audio, 0);
            return;
        }
    }

    /// Próximo item da fila de emergência (em ciclo).
    fn proximo_emergencia(&mut self) -> Option<ItemResolvido> {
        if self.emergencia.is_empty() {
            return None;
        }
        let caminho = self.emergencia[self.emergencia_idx % self.emergencia.len()].clone();
        self.emergencia_idx += 1;
        Some(ItemResolvido {
            queue_item: QueueItem {
                kind: QueueItemKind::Musica,
                code: None,
                title: caminho
                    .file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Emergência".to_string()),
                origin: QueueOrigin::Emergencia,
                block_id: None,
            },
            caminho: Some(caminho),
            e_texto: false,
            duracao_ms: None,
            cue: CuePoints::default(),
            ganho: 1.0,
            repetir: false,
            inicio_previsto_min: None,
            hora_fixa: false,
        })
    }

    fn iniciar_item(&mut self, item: ItemResolvido) {
        let Some(caminho) = item.caminho.clone() else {
            return;
        };
        match self.decodificador.decodificar(&caminho) {
            Ok(audio) => {
                let audio = audio.reamostrar_para(self.config.sample_rate, self.config.channels);
                self.iniciar_item_com_audio(item, audio, 0);
            }
            Err(erro) => {
                self.registar_salto_item(&item, &format!("falha ao decodificar: {erro}"));
            }
        }
    }

    fn iniciar_item_com_audio(
        &mut self,
        mut item: ItemResolvido,
        audio: DecodedAudio,
        ja_tocado: usize,
    ) {
        let taxa = self.config.sample_rate as usize;
        let frames_total = audio.frames();
        let inicio = item
            .cue
            .start_ms
            .map(|ms| (ms as usize * taxa) / 1000)
            .unwrap_or(0)
            .min(frames_total);
        let fim = item
            .cue
            .end_ms
            .map(|ms| (ms as usize * taxa) / 1000)
            .unwrap_or(frames_total)
            .clamp(inicio, frames_total);
        let inicio_crossfade = fim.saturating_sub(self.crossfade_frames()).max(inicio);
        item.duracao_ms = Some(((fim - inicio) as u64 * 1000) / self.config.sample_rate as u64);
        let inicio_iso = self.relogio.wall_clock_iso8601();
        // `ja_tocado`: frames deste item já tocados durante o
        // crossfade do item anterior — começar daí, não do início.
        let pos = (inicio + ja_tocado).min(fim);
        self.atual = Some(EmExecucao {
            item,
            audio,
            inicio,
            pos,
            fim,
            inicio_crossfade,
            inicio_iso,
            proximo_consumido: 0,
            motivo_fim: None,
        });
        // H25: a pré-carga do seguinte NÃO é feita aqui — decodificar
        // o próximo item neste ponto (dentro de `renderizar`, com o
        // lock do motor retido) bloqueava as polls de 1 Hz, o Pular
        // e o FIXO pelo tempo do decode (um Opus inteiro). A aplicação
        // conduz a pré-carga em duas fases (`preparar_precarga` →
        // decode sem o lock → `instalar_precarga`), ou chama
        // `precarregar_proximo` explicitamente quando pode pagar o
        // decode síncrono.
        // Com o próximo conhecido, a transição decide a janela de
        // crossfade (AU-M9).
        self.recalcular_crossfade();
    }

    /// Termina o item atual: regista-o no log como executado (ou como
    /// cortado, quando há `motivo_fim` — ex.: FIXO) e aplica o
    /// descarte pendente de um bloco `DESCARTE`.
    fn terminar_atual(&mut self) {
        if let Some(atual) = self.atual.take() {
            self.proximo_consumido_guardado = atual.proximo_consumido;
            let motivo = atual.motivo_fim.clone();
            let foi_ao_ar = motivo.is_none();
            self.registar_fim(&atual, foi_ao_ar, motivo);
            if atual.item.queue_item.origin == QueueOrigin::Emergencia {
                self.emergencia_ativa = false;
            }
            self.aplicar_descarte_pendente();
        }
    }

    fn registar_fim(&mut self, atual: &EmExecucao, foi_ao_ar: bool, motivo: Option<String>) {
        let fim_iso = self.relogio.wall_clock_iso8601();
        // H12: artista/SHA do ficheiro que tocou — é isto que permite
        // ao relatório assinalar "ficheiro alterado desde o cadastro".
        let (artista, sha256) = self.snapshot_para(
            atual.item.caminho.as_deref(),
            atual.item.queue_item.code.as_deref(),
        );
        self.log.push(PlayLogEntry {
            started_at: atual.inicio_iso.clone(),
            ended_at: Some(fim_iso),
            track_code: atual.item.queue_item.code.clone(),
            title_snapshot: atual.item.queue_item.title.clone(),
            artist_snapshot: artista,
            sha256_snapshot: sha256,
            item_type: tipo_nome(atual.item.queue_item.kind).to_string(),
            origin: atual.item.queue_item.origin,
            operator: self.config.operador.clone(),
            aired: foi_ao_ar,
            cut_reason: motivo,
        });
    }

    /// Regista o fim de uma pausa manual em espera (pulada ou
    /// parada): uma só entrada no log, do início da espera ao fim,
    /// sem veiculação (`aired = false`).
    fn registar_fim_pausa(&mut self, pausa: &PausaManual, motivo: &str) {
        let fim_iso = self.relogio.wall_clock_iso8601();
        self.log.push(PlayLogEntry {
            started_at: pausa.inicio_iso.clone(),
            ended_at: Some(fim_iso),
            track_code: pausa.item.queue_item.code.clone(),
            title_snapshot: pausa.item.queue_item.title.clone(),
            artist_snapshot: String::new(),
            sha256_snapshot: None,
            item_type: tipo_nome(pausa.item.queue_item.kind).to_string(),
            origin: pausa.item.queue_item.origin,
            operator: self.config.operador.clone(),
            aired: false,
            cut_reason: Some(motivo.to_string()),
        });
    }

    fn registar_salto_item(&mut self, item: &ItemResolvido, motivo: &str) {
        let agora = self.relogio.wall_clock_iso8601();
        // H12: artista/SHA do ficheiro saltado.
        let (artista, sha256) =
            self.snapshot_para(item.caminho.as_deref(), item.queue_item.code.as_deref());
        self.log.push(PlayLogEntry {
            started_at: agora.clone(),
            ended_at: Some(agora),
            track_code: item.queue_item.code.clone(),
            title_snapshot: item.queue_item.title.clone(),
            artist_snapshot: artista,
            sha256_snapshot: sha256,
            item_type: tipo_nome(item.queue_item.kind).to_string(),
            origin: item.queue_item.origin,
            operator: self.config.operador.clone(),
            aired: false,
            cut_reason: Some(motivo.to_string()),
        });
    }

    /// Renderiza `bloco` frames do item atual, sem crossfade,
    /// aplicando fade-in/fade-out dos pontos não-destrutivos.
    fn renderizar_direto(&mut self, saida: &mut [f32], inicio: usize, bloco: usize) {
        let canais = self.config.channels as usize;
        // AU-B11: o item atual foi verificado pelo chamador, mas um
        // `None` aqui seria um invariante quebrado — degradar com log
        // (silêncio neste bloco) em vez de pânico no ar.
        let Some(atual) = self.atual.as_mut() else {
            eprintln!("motor: renderizar_direto sem item atual (invariante quebrado)");
            return;
        };
        let taxa = self.config.sample_rate as usize;
        let fade_in = atual
            .item
            .cue
            .fade_in_ms
            .map(|ms| (ms as usize * taxa) / 1000)
            .unwrap_or(0);
        let fade_out = atual
            .item
            .cue
            .fade_out_ms
            .map(|ms| (ms as usize * taxa) / 1000)
            .unwrap_or(0);
        let ganho_item = atual.item.ganho;
        for i in 0..bloco {
            let pos = atual.pos + i;
            let mut ganho = ganho_item;
            if fade_in > 0 && pos < fade_in {
                ganho *= pos as f32 / fade_in as f32;
            }
            if fade_out > 0 {
                let restantes = atual.fim.saturating_sub(pos);
                if restantes < fade_out {
                    ganho *= restantes as f32 / fade_out as f32;
                }
            }
            for ch in 0..canais {
                let amostra = atual.audio.samples[pos * canais + ch] * ganho;
                saida[(inicio + i) * canais + ch] += amostra;
            }
        }
        atual.pos += bloco;
    }

    /// Renderiza `bloco` frames com crossfade para o próximo item
    /// pré-carregado (ganho linear: o atual desce, o próximo sobe).
    fn renderizar_crossfade(&mut self, saida: &mut [f32], inicio: usize, bloco: usize) {
        let canais = self.config.channels as usize;
        let Some(proximo) = self.proximo_precarregado.as_ref() else {
            self.renderizar_direto(saida, inicio, bloco);
            return;
        };
        let ganho_proximo_item = self.proximo_item.as_ref().map(|i| i.ganho).unwrap_or(1.0);
        // AU-B11: ver `renderizar_direto` — degradar com log em vez
        // de pânico no ar.
        let Some(atual) = self.atual.as_mut() else {
            eprintln!("motor: renderizar_crossfade sem item atual (invariante quebrado)");
            return;
        };
        let ganho_atual_item = atual.item.ganho;
        let duracao_crossfade = (atual.fim - atual.inicio_crossfade).max(1);
        let proximo_inicio = atual.proximo_consumido;
        for i in 0..bloco {
            let pos = atual.pos + i;
            let decorrido = pos.saturating_sub(atual.inicio_crossfade);
            let ganho_atual = 1.0 - (decorrido as f32 / duracao_crossfade as f32);
            let ganho_proximo = 1.0 - ganho_atual;
            let idx_proximo = proximo_inicio + i;
            for ch in 0..canais {
                let a = atual.audio.samples[pos * canais + ch] * ganho_atual * ganho_atual_item;
                let b = if idx_proximo * canais + ch < proximo.samples.len() {
                    proximo.samples[idx_proximo * canais + ch] * ganho_proximo * ganho_proximo_item
                } else {
                    0.0
                };
                saida[(inicio + i) * canais + ch] += a + b;
            }
        }
        atual.pos += bloco;
        atual.proximo_consumido += bloco;
    }

    /// Conta o silêncio do bloco renderizado. O máximo absoluto
    /// abaixo de 0.001 é silêncio para o detector.
    fn contar_silencio(&mut self, saida: &[f32]) {
        let maximo = saida.iter().fold(0.0f32, |m, s| m.max(s.abs()));
        let canais = self.config.channels as usize;
        let frames = saida.len() / canais.max(1);
        let ms = (frames as u64 * 1000) / self.config.sample_rate as u64;
        if maximo < 0.001 {
            self.silencio_ms += ms;
        } else {
            self.silencio_ms = 0;
        }
    }

    /// Se o silêncio passar do limite, dispara a emergência (uma
    /// vez por episódio) e regista o alerta no log.
    fn verificar_emergencia(&mut self) {
        if self.silencio_ms < self.config.silencio_limite_ms
            || self.emergencia_ativa
            || self.emergencia.is_empty()
        {
            return;
        }
        let agora = self.relogio.wall_clock_iso8601();
        self.log.push(PlayLogEntry {
            started_at: agora.clone(),
            ended_at: Some(agora),
            track_code: None,
            title_snapshot: format!(
                "Silêncio de {} ms no ar — fila de emergência",
                self.silencio_ms
            ),
            artist_snapshot: String::new(),
            sha256_snapshot: None,
            item_type: "alerta_silencio".to_string(),
            origin: QueueOrigin::Emergencia,
            operator: self.config.operador.clone(),
            aired: false,
            cut_reason: Some(format!(
                "silêncio superior a {} ms",
                self.config.silencio_limite_ms
            )),
        });
        self.emergencia_ativa = true;
        self.silencio_ms = 0;
        // O item de emergência começa já neste ciclo: se não houver
        // item atual, avançar mete-o no ar.
        if self.atual.is_none() {
            self.avancar();
        }
    }
}

/// Transição entre dois itens seguidos (AU-M9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transicao {
    /// Misturar com crossfade desta duração (ms).
    Crossfade(u64),
    /// Corte limpo: o próximo começa quando o atual acaba, sem mistura.
    CorteLimpo,
}

/// Resumo de um item resolvido, para a UI.
fn resumo(item: &ItemResolvido) -> ResumoItem {
    ResumoItem {
        titulo: item.queue_item.title.clone(),
        codigo: item.queue_item.code.clone(),
        tipo: tipo_nome(item.queue_item.kind).to_string(),
        origem: item.queue_item.origin.as_str().to_string(),
        duracao_ms: item.duracao_ms,
        caminho: item
            .caminho
            .as_ref()
            .map(|c| c.to_string_lossy().into_owned()),
    }
}

/// Código de um item do mapa, quando aplicável (para o log).
fn codigo_do_mapa(kind: &MapItemKind) -> Option<String> {
    match kind {
        MapItemKind::Comercial(c)
        | MapItemKind::Musica(c)
        | MapItemKind::Trilha(c)
        | MapItemKind::Texto(c) => Some(c.clone()),
        MapItemKind::Personalizado { codigo } => Some(codigo.clone()),
        _ => None,
    }
}

/// Início e fim de um bloco da grade em minutos de agenda (o fim de
/// um bloco noturno é no dia seguinte: `22:00-06:00` → `(1320, 1800)`).
fn minutos_agenda_do_bloco(bloco: &GradeBlock) -> (u32, u32) {
    let inicio = bloco.start_minutes as u32;
    let fim = if bloco.atravessa_meia_noite() {
        bloco.end_minutes as u32 + 1440
    } else {
        bloco.end_minutes as u32
    };
    (inicio, fim)
}

/// `true` se o item já pode começar a tocar no minuto de agenda
/// `agora_min` (NF-C1): um item só espera quando tem hora marcada
/// (`hora_fixa`) e a hora ainda não chegou. Música de enchimento da
/// grade, itens manuais e emergência não têm hora marcada e são
/// sempre devidos — são eles que preenchem a espera até ao próximo
/// item com hora.
fn item_devido(item: &ItemResolvido, agora_min: i64) -> bool {
    if !item.hora_fixa {
        return true;
    }
    match item.inicio_previsto_min {
        None => true,
        Some(previsto) => (previsto as i64) <= agora_min,
    }
}
