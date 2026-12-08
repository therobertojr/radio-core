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
//! - A próxima faixa é pré-carregada ([`PlayoutEngine::precarregar_proximo`])
//!   para o crossfade/gapless não esperar por decode.
//!
//! # O que este motor NÃO faz
//!
//! Não abre dispositivos de áudio nem lê ficheiros `.txt` do disco
//! (o mapa chega como `&str` já lido pela aplicação). Não corre
//! threads: a aplicação é que chama `renderizar` na thread produtora
//! e `precarregar_proximo` quando o item atual está a tocar.

use crate::audio::Clock;
use crate::codigos::RegistroCodigos;
use crate::decode::{decode_file, DecodeError, DecodedAudio};
use crate::map_parser::{parse_map_com_registro, MapItemKind, ParseError};
use crate::play_log::{PlayLog, PlayLogEntry};
use crate::queue::{QueueItem, QueueItemKind, QueueOrigin};
use crate::resolver::{Resolucao, Resolver};
use crate::track::CuePoints;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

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
    /// Login do operador responsável (vai para o log).
    pub operador: String,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            sample_rate: 44100,
            channels: 2,
            crossfade_ms: 2000,
            silencio_limite_ms: 3000,
            operador: "operador".to_string(),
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
}

/// O motor de playout.
///
/// O motor é **síncrono e sem threads**: a aplicação chama
/// [`PlayoutEngine::renderizar`] na thread produtora (que alimenta o
/// ring buffer) e [`PlayoutEngine::precarregar_proximo`] quando o
/// item atual está a tocar. O callback de áudio nunca toca neste
/// motor — só drena o ring buffer.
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
        }
    }

    /// Define a fila de emergência (ficheiros percorridos em
    /// ciclo quando há silêncio > limite). A lista vem do resolvedor
    /// (`Resolver::ficheiros_emergencia`).
    pub fn definir_emergencia(&mut self, ficheiros: Vec<PathBuf>) {
        self.emergencia = ficheiros;
        self.emergencia_idx = 0;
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
    /// Devolve os erros de validação do parser (não-fatais).
    pub fn carregar_mapa(
        &mut self,
        texto: &str,
        registro: &RegistroCodigos,
        resolver: &mut Resolver,
    ) -> Vec<ParseError> {
        let (mapa, erros) = parse_map_com_registro(texto, registro);
        for entrada in mapa.entries {
            for item in entrada.items {
                let resolvido = resolver.resolver_item(&item.kind, entrada.hour, entrada.minute);
                match resolvido {
                    Some(Resolucao::Audio(caminho)) => {
                        let titulo = titulo_do_mapa(&item.kind, Some(&caminho));
                        self.fila.push_back(ItemResolvido {
                            queue_item: QueueItem {
                                kind: kind_do_mapa(&item.kind),
                                code: codigo_do_mapa(&item.kind),
                                title: titulo,
                                origin: QueueOrigin::Programado,
                                block_id: None,
                            },
                            caminho: Some(caminho),
                            e_texto: false,
                            duracao_ms: None,
                            cue: CuePoints::default(),
                            ganho: 1.0,
                            repetir: false,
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
                                block_id: None,
                            },
                            caminho: Some(caminho),
                            e_texto: true,
                            duracao_ms: None,
                            cue: CuePoints::default(),
                            ganho: 1.0,
                            repetir: false,
                        });
                    }
                    None => {
                        let motivo = resolver
                            .motivo_ultimo_salto()
                            .map(|m| format!("{m} para {}", item.raw))
                            .unwrap_or_else(|| format!("ficheiro em falta para {}", item.raw));
                        self.registar_salto(&item, &motivo);
                    }
                }
            }
        }
        erros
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
        });
        self.proximo_precarregado = None;
        self.proximo_item = None;
    }

    /// Move um item dentro da fila (`de` → `para`, índices da fila
    /// como a UI os vê: 0 = próximo a ir ao ar). O item atual não se
    /// move. Se a frente da fila muda, o pré-carregamento é invalidado
    /// (o próximo volta a ser decodificado). Devolve `false` com
    /// índices inválidos ou iguais.
    pub fn mover_na_fila(&mut self, de: usize, para: usize) -> bool {
        if de == para || de >= self.fila.len() || para >= self.fila.len() {
            return false;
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

    /// Ganho (volume) de um item da fila, por índice (0 = próximo).
    pub fn definir_ganho_na_fila(&mut self, index: usize, ganho: f32) -> bool {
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

    /// Liga/desliga o loop de um item da fila, por índice (0 = próximo).
    pub fn definir_repetir_na_fila(&mut self, index: usize, repetir: bool) -> bool {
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

    /// Remove o item da fila na posição `index` (0 = próximo a ir ao
    /// ar). Devolve o item removido, registado no log como excluído.
    pub fn remover_da_fila(&mut self, index: usize) -> Option<ItemResolvido> {
        let item = self.fila.remove(index)?;
        if index == 0 {
            self.proximo_precarregado = None;
            self.proximo_item = None;
        }
        self.log.push(PlayLogEntry {
            started_at: self.relogio.wall_clock_iso8601(),
            ended_at: None,
            track_code: item.queue_item.code.clone(),
            title_snapshot: item.queue_item.title.clone(),
            artist_snapshot: String::new(),
            sha256_snapshot: None,
            item_type: tipo_nome(item.queue_item.kind).to_string(),
            origin: item.queue_item.origin,
            operator: self.config.operador.clone(),
            aired: false,
            cut_reason: Some("excluído da fila pelo operador".to_string()),
        });
        Some(item)
    }

    /// Limpa a fila (os itens que ainda não foram ao ar), registando
    /// cada um como excluído. O item atual continua a tocar.
    pub fn limpar_fila(&mut self) {
        while let Some(item) = self.fila.pop_front() {
            self.registar_salto_item(&item, "excluído da fila pelo operador");
        }
        self.proximo_precarregado = None;
        self.proximo_item = None;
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
    pub fn tocar(&mut self) {
        self.tocando = true;
        self.pausado = false;
        if self.atual.is_none() {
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
    /// cortado (“parado pelo operador”).
    pub fn parar(&mut self) {
        if let Some(atual) = self.atual.take() {
            self.registar_fim(&atual, false, Some("parado pelo operador".to_string()));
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
    pub fn pular(&mut self) {
        if let Some(atual) = self.atual.take() {
            self.registar_fim(&atual, false, Some("cortado pelo operador".to_string()));
        }
        self.proximo_precarregado = None;
        self.proximo_item = None;
        if self.tocando {
            self.avancar();
        }
    }

    // ── Pré-carregamento (gapless) ────────────────────────────────

    /// Decodifica o próximo item da fila (se ainda não estiver
    /// pré-carregado). A aplicação chama isto na thread de trabalho
    /// enquanto o item atual toca, para o crossfade não esperar por
    /// decode. Itens que falham o decode são saltados aqui (com
    /// registo no log) e o método tenta o seguinte.
    pub fn precarregar_proximo(&mut self) {
        if self.proximo_precarregado.is_some() {
            return;
        }
        for _ in 0..32 {
            let Some(frente) = self.fila.front().cloned() else {
                return;
            };
            if frente.e_texto {
                return; // Textos não têm áudio para pré-carregar.
            }
            let Some(caminho) = frente.caminho.clone() else {
                self.fila.pop_front();
                continue;
            };
            match self.decodificador.decodificar(&caminho) {
                Ok(audio) => {
                    let audio =
                        audio.reamostrar_para(self.config.sample_rate, self.config.channels);
                    self.proximo_precarregado = Some(audio);
                    self.proximo_item = Some(frente);
                    return;
                }
                Err(erro) => {
                    let saltado = self.fila.pop_front().expect("frente verificada");
                    self.registar_salto_item(&saltado, &format!("falha ao decodificar: {erro}"));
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
            // está nos últimos `crossfade_ms`, misturar. Itens em loop
            // não fazem crossfade (o próximo só entra quando o loop pára).
            let em_crossfade = self.proximo_precarregado.is_some()
                && !atual.item.repetir
                && restantes <= self.crossfade_frames();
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
            None => (None, 0, None),
        };
        EstadoMotor {
            tocando: self.tocando,
            pausado: self.pausado,
            atual,
            posicao_ms,
            restante_ms,
            proximo: self.proximo_item.as_ref().map(resumo),
            fila: self
                .fila
                .iter()
                .skip(if self.proximo_item.is_some() { 1 } else { 0 })
                .map(resumo)
                .collect(),
            silencio_ms: self.silencio_ms,
            emergencia_ativa: self.emergencia_ativa,
            total_log: self.log.len(),
        }
    }

    // ── Internos ───────────────────────────────────────────────────

    fn crossfade_frames(&self) -> usize {
        (self.config.crossfade_ms as usize * self.config.sample_rate as usize) / 1000
    }

    /// Avança para o próximo item da fila (ou da emergência).
    /// Textos ao vivo são registados como executados na hora e o
    /// motor avança logo para o seguinte. Itens que falham o decode
    /// são saltados com registo no log.
    fn avancar(&mut self) {
        for _ in 0..64 {
            // A emergência tem prioridade quando está ativa e a fila
            // normal acabou: o item de emergência é o “próximo”.
            if self.emergencia_ativa {
                if let Some(item) = self.proximo_emergencia() {
                    self.iniciar_item(item);
                    return;
                }
                self.emergencia_ativa = false;
            }
            let Some(item) = self.fila.pop_front() else {
                return;
            };
            if item.e_texto {
                // Texto ao vivo: não há áudio — regista como executado
                // e avança imediatamente.
                let agora = self.relogio.wall_clock_iso8601();
                self.log.push(PlayLogEntry {
                    started_at: agora.clone(),
                    ended_at: Some(agora),
                    track_code: item.queue_item.code.clone(),
                    title_snapshot: item.queue_item.title.clone(),
                    artist_snapshot: String::new(),
                    sha256_snapshot: None,
                    item_type: tipo_nome(item.queue_item.kind).to_string(),
                    origin: item.queue_item.origin,
                    operator: self.config.operador.clone(),
                    aired: true,
                    cut_reason: None,
                });
                continue;
            }
            // Usar o pré-carregado quando for este item (o
            // pré-carregado corresponde sempre à frente da fila).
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
                        self.registar_salto_item(&item, "item sem ficheiro de áudio");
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
        });
        // Pré-carregar o seguinte mal o atual começa (a aplicação
        // também pode chamar `precarregar_proximo` explicitamente).
        self.precarregar_proximo();
    }

    /// Termina o item atual: regista-o no log como executado.
    fn terminar_atual(&mut self) {
        if let Some(atual) = self.atual.take() {
            self.proximo_consumido_guardado = atual.proximo_consumido;
            self.registar_fim(&atual, true, None);
            if atual.item.queue_item.origin == QueueOrigin::Emergencia {
                self.emergencia_ativa = false;
            }
        }
    }

    fn registar_fim(&mut self, atual: &EmExecucao, foi_ao_ar: bool, motivo: Option<String>) {
        let fim_iso = self.relogio.wall_clock_iso8601();
        self.log.push(PlayLogEntry {
            started_at: atual.inicio_iso.clone(),
            ended_at: Some(fim_iso),
            track_code: atual.item.queue_item.code.clone(),
            title_snapshot: atual.item.queue_item.title.clone(),
            artist_snapshot: String::new(),
            sha256_snapshot: None,
            item_type: tipo_nome(atual.item.queue_item.kind).to_string(),
            origin: atual.item.queue_item.origin,
            operator: self.config.operador.clone(),
            aired: foi_ao_ar,
            cut_reason: motivo,
        });
    }

    fn registar_salto(&mut self, item: &crate::map_parser::MapItem, motivo: &str) {
        let agora = self.relogio.wall_clock_iso8601();
        self.log.push(PlayLogEntry {
            started_at: agora.clone(),
            ended_at: Some(agora),
            track_code: codigo_do_mapa(&item.kind),
            title_snapshot: item.raw.clone(),
            artist_snapshot: String::new(),
            sha256_snapshot: None,
            item_type: tipo_nome(kind_do_mapa(&item.kind)).to_string(),
            origin: QueueOrigin::Programado,
            operator: self.config.operador.clone(),
            aired: false,
            cut_reason: Some(motivo.to_string()),
        });
    }

    fn registar_salto_item(&mut self, item: &ItemResolvido, motivo: &str) {
        let agora = self.relogio.wall_clock_iso8601();
        self.log.push(PlayLogEntry {
            started_at: agora.clone(),
            ended_at: Some(agora),
            track_code: item.queue_item.code.clone(),
            title_snapshot: item.queue_item.title.clone(),
            artist_snapshot: String::new(),
            sha256_snapshot: None,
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
        let atual = self.atual.as_mut().expect("atual verificado");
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
        let atual = self.atual.as_mut().expect("atual verificado");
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

/// Resumo de um item resolvido, para a UI.
fn resumo(item: &ItemResolvido) -> ResumoItem {
    ResumoItem {
        titulo: item.queue_item.title.clone(),
        codigo: item.queue_item.code.clone(),
        tipo: tipo_nome(item.queue_item.kind).to_string(),
        origem: item.queue_item.origin.as_str().to_string(),
        duracao_ms: item.duracao_ms,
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
