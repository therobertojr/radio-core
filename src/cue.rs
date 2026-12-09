//! Pré-escuta (CUE) — ouvir um ficheiro sem ir ao ar.
//!
//! A pré-escuta é um canal de áudio **separado** do playout: tem o
//! seu próprio descodificador, o seu próprio buffer e (na camada da
//! aplicação) o seu próprio dispositivo de saída e a sua própria
//! thread produtora. **Nada aqui toca no motor de playout**
//! ([`crate::engine::PlayoutEngine`]): não há fila partilhada, não
//! há estado partilhado e a pré-escuta nunca escreve no log de
//! execução — ouvir um spot antes de ir ao ar não é uma veiculação.
//!
//! O fluxo, na camada da aplicação (Play It!):
//!
//! 1. O operador escolhe o dispositivo de pré-escuta nas
//!    configurações de áudio ([`ConfigPreEscuta`]); a escolha é
//!    guardada num ficheiro próprio (`playit-pre-escuta.json`).
//! 2. [`aviso_pre_escuta`] diz à UI quando a pré-escuta não está
//!    configurada ou quando o dispositivo escolhido é o do ar —
//!    nesses casos a pré-escuta não arranca (ver [`PreEscuta`]).
//! 3. `pre_escutar` descodifica o ficheiro inteiro
//!    ([`PreEscuta::carregar`], ficheiros de rádio são curtos) e
//!    reamostra-o para a taxa/canais do dispositivo de pré-escuta
//!    ([`DecodedAudio::reamostrar_para`], como o motor).
//! 4. A thread produtora da aplicação chama
//!    [`PreEscuta::renderizar`] em blocos e empurra o PCM para o
//!    anel do canal CUE; quando o ficheiro acaba, a pré-escuta pára
//!    sozinha ([`PreEscuta::a_tocar`]).
//!
//! Sem hardware, tudo isto é testável com um descodificador falso
//! (ver os testes no fim do ficheiro): a decodificação, a
//! reamostragem e o avanço da posição não dependem de placa de som.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::decode::{DecodeError, DecodedAudio};
use crate::engine::Decodificador;

/// Configuração da pré-escuta (guardada pela aplicação).
///
/// Só o dispositivo de saída — a pré-escuta não tem volume próprio
/// nesta ronda (o volume é o do dispositivo/sistema); o volume por
/// item é P1.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigPreEscuta {
    /// Nome do dispositivo de saída (tal como o `cpal` o lista),
    /// ou `None` = pré-escuta por configurar.
    pub dispositivo: Option<String>,
}

/// Estado da pré-escuta, para a UI (serializável, lido a ~1 Hz).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EstadoPreEscuta {
    /// `true` enquanto há um ficheiro a tocar na pré-escuta.
    pub a_tocar: bool,
    /// Título a mostrar (nome do ficheiro, sem extensão).
    pub titulo: Option<String>,
    /// Caminho do ficheiro a tocar (para a UI saber qual a linha).
    pub caminho: Option<String>,
    /// Duração total do ficheiro (ms), quando conhecida.
    pub duracao_ms: Option<u64>,
    /// Posição actual da escuta (ms).
    pub posicao_ms: u64,
    /// Dispositivo de pré-escuta configurado (`None` = por configurar).
    pub dispositivo: Option<String>,
    /// De onde veio o pedido: `"ficheiro"` (Pastas) ou `"fila"`.
    pub origem: String,
    /// Índice na fila (UI) quando a origem é `"fila"`.
    pub indice_fila: Option<usize>,
}

/// Aviso da pré-escuta, para a UI mostrar antes de tentar ouvir.
///
/// - Sem dispositivo configurado → aviso para ir às configurações
///   de áudio (a pré-escuta não arranca sem dispositivo).
/// - Dispositivo igual ao do ar → aviso de que a escuta sairia no
///   ar (a pré-escuta não arranca nesse dispositivo).
/// - Nos outros casos → `None` (tudo pronto para ouvir).
pub fn aviso_pre_escuta(
    dispositivo: Option<&str>,
    dispositivo_ar: Option<&str>,
) -> Option<&'static str> {
    match dispositivo {
        None => Some(
            "Pré-escuta não configurada: escolha o dispositivo de pré-escuta nas configurações de áudio.",
        ),
        Some(d) => match dispositivo_ar {
            Some(ar) if ar == d => Some(
                "A pré-escuta está no mesmo dispositivo do ar — escolha outro dispositivo para não ouvir a pré-escuta no ar.",
            ),
            _ => None,
        },
    }
}

/// Pré-escuta: um ficheiro descodificado, pronto a renderizar para
/// o canal CUE.
///
/// É deliberadamente independente do motor: tem o seu próprio
/// descodificador e o seu próprio buffer. A aplicação alimenta-o a
/// partir de uma thread produtora própria (como a do ar, mas com
/// outro anel e outro dispositivo) e lê o [`EstadoPreEscuta`] para
/// a UI.
pub struct PreEscuta {
    decodificador: Box<dyn Decodificador>,
    /// Áudio descodificado, já reamostrado para a saída
    /// (taxa/canais de [`PreEscuta::definir_saida`]).
    audio: Option<DecodedAudio>,
    /// Frames já consumidos de `audio`.
    pos_frames: usize,
    titulo: Option<String>,
    caminho: Option<PathBuf>,
    /// Taxa/canais da saída CUE (do dispositivo escolhido).
    saida: Option<(u32, u16)>,
    /// Dispositivo de pré-escuta configurado.
    dispositivo: Option<String>,
    origem: String,
    indice_fila: Option<usize>,
}

impl PreEscuta {
    /// Pré-escuta vazia (nada a tocar), com o descodificador dado.
    pub fn novo(decodificador: Box<dyn Decodificador>) -> Self {
        Self {
            decodificador,
            audio: None,
            pos_frames: 0,
            titulo: None,
            caminho: None,
            saida: None,
            dispositivo: None,
            origem: "ficheiro".to_string(),
            indice_fila: None,
        }
    }

    /// Dispositivo de pré-escuta configurado (`None` = por configurar).
    pub fn dispositivo(&self) -> Option<&str> {
        self.dispositivo.as_deref()
    }

    /// Define o dispositivo de pré-escuta. Trocar de dispositivo
    /// para a escuta em curso (o stream CUE tem de reabrir).
    pub fn definir_dispositivo(&mut self, dispositivo: Option<String>) {
        if dispositivo != self.dispositivo {
            self.parar();
        }
        self.dispositivo = dispositivo;
    }

    /// Taxa/canais da saída CUE (do dispositivo escolhido). A
    /// aplicação chama isto antes de [`PreEscuta::carregar`], para
    /// o ficheiro ser reamostrado uma só vez, à taxa certa.
    pub fn definir_saida(&mut self, taxa_amostragem: u32, canais: u16) {
        self.saida = Some((taxa_amostragem, canais));
        // Já com áudio carregado (raro — a aplicação define a saída
        // antes de carregar): reamostra-se o buffer actual. É só
        // monitorização; a perda de uma segunda reamostragem é
        // inaudível para o uso (conferir um ficheiro antes do ar).
        if let Some(audio) = self.audio.take() {
            self.audio = Some(audio.reamostrar_para(taxa_amostragem, canais));
            self.pos_frames = 0;
        }
    }

    /// Carrega um ficheiro para a pré-escuta (descodifica-o inteiro
    /// e reamostra-o para a saída, se já definida). Devolve a duração
    /// em ms. Um erro aqui não toca no ar — só falha a escuta.
    ///
    /// `origem` é `"ficheiro"` (Pastas) ou `"fila"`; `indice_fila`
    /// é o índice na fila (UI) quando a origem é `"fila"`.
    pub fn carregar(
        &mut self,
        caminho: &Path,
        titulo: &str,
        origem: &str,
        indice_fila: Option<usize>,
    ) -> Result<u64, DecodeError> {
        let mut audio = self.decodificador.decodificar(caminho)?;
        if let Some((taxa, canais)) = self.saida {
            audio = audio.reamostrar_para(taxa, canais);
        }
        let duracao_ms = audio.duracao_ms();
        self.audio = Some(audio);
        self.pos_frames = 0;
        self.titulo = Some(titulo.to_string());
        self.caminho = Some(caminho.to_path_buf());
        self.origem = origem.to_string();
        self.indice_fila = indice_fila;
        Ok(duracao_ms)
    }

    /// `true` enquanto há um ficheiro a tocar na pré-escuta.
    pub fn a_tocar(&self) -> bool {
        match &self.audio {
            Some(audio) => self.pos_frames < audio.frames(),
            None => false,
        }
    }

    /// Duração total do ficheiro carregado (ms), quando há um.
    pub fn duracao_ms(&self) -> Option<u64> {
        self.audio.as_ref().map(|a| a.duracao_ms())
    }

    /// Posição actual da escuta (ms).
    pub fn posicao_ms(&self) -> u64 {
        match &self.audio {
            Some(audio) if audio.sample_rate > 0 => {
                (self.pos_frames as u64 * 1000) / audio.sample_rate as u64
            }
            _ => 0,
        }
    }

    /// Renderiza o próximo bloco da pré-escuta (até `frames`
    /// frames, na taxa/canais da saída). Quando o ficheiro acaba,
    /// devolve um bloco vazio e a escuta pára sozinha (o fim não
    /// é silêncio: é o fim — a thread produtora larga o stream).
    pub fn renderizar(&mut self, frames: usize) -> Vec<f32> {
        let Some(audio) = &self.audio else {
            return Vec::new();
        };
        let canais = audio.channels as usize;
        if canais == 0 {
            return Vec::new();
        }
        let disponiveis = audio.frames().saturating_sub(self.pos_frames);
        let tomar = frames.min(disponiveis);
        if tomar == 0 {
            return Vec::new();
        }
        let inicio = self.pos_frames * canais;
        let fim = inicio + tomar * canais;
        let bloco = audio.samples[inicio..fim].to_vec();
        self.pos_frames += tomar;
        bloco
    }

    /// Para a escuta e limpa o ficheiro carregado.
    pub fn parar(&mut self) {
        self.audio = None;
        self.pos_frames = 0;
        self.titulo = None;
        self.caminho = None;
        self.origem = "ficheiro".to_string();
        self.indice_fila = None;
    }

    /// Estado actual, para a UI.
    pub fn estado(&self) -> EstadoPreEscuta {
        EstadoPreEscuta {
            a_tocar: self.a_tocar(),
            titulo: self.titulo.clone(),
            caminho: self
                .caminho
                .as_ref()
                .map(|c| c.to_string_lossy().into_owned()),
            duracao_ms: self.duracao_ms(),
            posicao_ms: self.posicao_ms(),
            dispositivo: self.dispositivo.clone(),
            origem: self.origem.clone(),
            indice_fila: self.indice_fila,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{EngineConfig, PlayoutEngine};
    use crate::{Clock, QueueItemKind, QueueOrigin};
    use std::path::PathBuf;

    /// Descodificador falso: 2 s de tom a 22050 Hz mono; ficheiros
    /// com "falha" no nome devolvem erro.
    struct DecodificadorFalso;

    impl Decodificador for DecodificadorFalso {
        fn decodificar(&self, caminho: &Path) -> Result<DecodedAudio, DecodeError> {
            if caminho.to_string_lossy().contains("falha") {
                return Err(DecodeError::Corrompido(
                    "ficheiro de teste avariado".to_string(),
                ));
            }
            let taxa = 22050u32;
            let frames = (2000usize * taxa as usize) / 1000;
            Ok(DecodedAudio {
                samples: vec![0.5f32; frames],
                sample_rate: taxa,
                channels: 1,
            })
        }
    }

    fn pre_escuta_teste() -> PreEscuta {
        PreEscuta::novo(Box::new(DecodificadorFalso))
    }

    #[test]
    fn aviso_sem_dispositivo() {
        assert_eq!(
            aviso_pre_escuta(None, Some("Saída principal")),
            Some(
                "Pré-escuta não configurada: escolha o dispositivo de pré-escuta nas configurações de áudio."
            )
        );
        // Sem ar ligado, sem dispositivo do ar: o aviso é o mesmo
        // (falta o dispositivo de pré-escuta, não o do ar).
        assert!(aviso_pre_escuta(None, None).is_some());
    }

    #[test]
    fn aviso_dispositivo_igual_ao_do_ar() {
        assert_eq!(
            aviso_pre_escuta(Some("Aus auscultadores"), Some("Aus auscultadores")),
            Some(
                "A pré-escuta está no mesmo dispositivo do ar — escolha outro dispositivo para não ouvir a pré-escuta no ar."
            )
        );
    }

    #[test]
    fn aviso_sem_problema() {
        assert_eq!(
            aviso_pre_escuta(Some("Aus auscultadores"), Some("Saída principal")),
            None
        );
        // Ar desligado: não há dispositivo do ar com que conflituar.
        assert_eq!(aviso_pre_escuta(Some("Aus auscultadores"), None), None);
    }

    #[test]
    fn carregar_renderizar_ate_ao_fim() {
        let mut cue = pre_escuta_teste();
        cue.definir_saida(44100, 2);
        let duracao = cue
            .carregar(Path::new("/radio/spot.wav"), "spot", "ficheiro", None)
            .expect("o ficheiro falso devia carregar");
        assert_eq!(duracao, 2000);
        assert!(cue.a_tocar());
        assert_eq!(cue.duracao_ms(), Some(2000));
        assert_eq!(cue.posicao_ms(), 0);

        // Reamostragem 22050 mono → 44100 estéreo: o dobro dos frames.
        let mut total_frames = 0usize;
        loop {
            let bloco = cue.renderizar(4096);
            if bloco.is_empty() {
                break;
            }
            assert_eq!(bloco.len() % 2, 0, "o bloco sai em estéreo");
            total_frames += bloco.len() / 2;
        }
        assert_eq!(total_frames, 2000 * 44100 / 1000);
        assert!(!cue.a_tocar(), "a escuta pára sozinha no fim");
        assert_eq!(cue.posicao_ms(), 2000);
        // Depois do fim, renderizar devolve vazio (não silêncio).
        assert!(cue.renderizar(4096).is_empty());
    }

    #[test]
    fn carregar_sem_saida_usa_a_taxa_do_ficheiro() {
        let mut cue = pre_escuta_teste();
        let duracao = cue
            .carregar(Path::new("/radio/musica.wav"), "musica", "ficheiro", None)
            .expect("o ficheiro falso devia carregar");
        assert_eq!(duracao, 2000);
        let bloco = cue.renderizar(1024);
        assert_eq!(bloco.len(), 1024, "mono, à taxa do ficheiro");
    }

    #[test]
    fn parar_limpa_a_escuta() {
        let mut cue = pre_escuta_teste();
        cue.carregar(Path::new("/radio/spot.wav"), "spot", "ficheiro", None)
            .expect("o ficheiro falso devia carregar");
        assert!(cue.a_tocar());
        let _ = cue.renderizar(1024);
        assert!(cue.posicao_ms() > 0);
        cue.parar();
        assert!(!cue.a_tocar());
        assert_eq!(cue.posicao_ms(), 0);
        assert_eq!(cue.duracao_ms(), None);
        assert!(cue.renderizar(1024).is_empty());
        let estado = cue.estado();
        assert!(!estado.a_tocar);
        assert_eq!(estado.titulo, None);
        assert_eq!(estado.caminho, None);
    }

    #[test]
    fn carregar_ficheiro_avariado_falha_sem_tocar() {
        let mut cue = pre_escuta_teste();
        let erro = cue.carregar(Path::new("/radio/falha.wav"), "falha", "ficheiro", None);
        assert!(erro.is_err());
        assert!(!cue.a_tocar());
    }

    #[test]
    fn trocar_de_dispositivo_para_a_escuta() {
        let mut cue = pre_escuta_teste();
        cue.definir_dispositivo(Some("Aus auscultadores".to_string()));
        cue.carregar(Path::new("/radio/spot.wav"), "spot", "ficheiro", None)
            .expect("o ficheiro falso devia carregar");
        assert!(cue.a_tocar());
        cue.definir_dispositivo(Some("Colunas USB".to_string()));
        assert!(!cue.a_tocar(), "trocar de dispositivo para a escuta");
        assert_eq!(cue.dispositivo(), Some("Colunas USB"));
    }

    #[test]
    fn estado_reflete_origem_e_indice_da_fila() {
        let mut cue = pre_escuta_teste();
        cue.carregar(Path::new("/radio/musica.wav"), "musica", "fila", Some(3))
            .expect("o ficheiro falso devia carregar");
        let estado = cue.estado();
        assert!(estado.a_tocar);
        assert_eq!(estado.titulo.as_deref(), Some("musica"));
        assert_eq!(estado.caminho.as_deref(), Some("/radio/musica.wav"));
        assert_eq!(estado.origem, "fila");
        assert_eq!(estado.indice_fila, Some(3));
    }

    /// O gancho mínimo no motor (P0-6): o resumo do item da fila
    /// leva o caminho do ficheiro, para a UI pré-escutar a linha
    /// sem adivinhar índices. Sem caminho (pausa, texto, item sem
    /// ficheiro), a escuta não tem o que tocar.
    #[test]
    fn resumo_da_fila_leva_o_caminho_do_ficheiro() {
        struct RelogioFalso;
        impl Clock for RelogioFalso {
            fn monotonic_millis(&self) -> u64 {
                0
            }
            fn wall_clock_iso8601(&self) -> String {
                "2026-12-08T06:00:00-03:00".to_string()
            }
        }
        let mut motor = PlayoutEngine::novo(
            EngineConfig::default(),
            Box::new(DecodificadorFalso),
            Box::new(RelogioFalso),
        );
        motor.adicionar_manual(
            QueueItemKind::Musica,
            "Música de teste".to_string(),
            Some(PathBuf::from("/radio/musica.wav")),
            QueueOrigin::Manual,
        );
        motor.adicionar_manual(
            QueueItemKind::Pausa,
            "Pausa".to_string(),
            None,
            QueueOrigin::Manual,
        );
        let estado = motor.estado();
        assert_eq!(estado.fila.len(), 2);
        assert_eq!(estado.fila[0].caminho.as_deref(), Some("/radio/musica.wav"));
        assert_eq!(estado.fila[1].caminho, None);
    }
}
