//! Decodificação de ficheiros de áudio para PCM.
//!
//! **Symphonia primeiro** (guia §3.1, §11.2): MP3, FLAC, AAC-LC,
//! Vorbis, WAV, MP4/M4A, ALAC. A Symphonia **não cobre bem Opus nem
//! WMA** — para esses formatos [`decode_file`] tenta o `ffmpeg`
//! embutido ([`crate::ffmpeg`], decisão D3) e só devolve
//! [`DecodeError::PrecisaFallbackExterno`] quando não há `ffmpeg` em
//! lado nenhum. O `core` nunca chama processos de rede nem APIs de
//! SO para áudio: a excepção documentada é o `ffmpeg` local, que é
//! uma operação de ficheiro como a leitura que já se fazia aqui — ver
//! `src/ffmpeg.rs`.
//!
//! A decodificação corre **fora do callback de áudio**: o motor
//! (`engine.rs`) decodifica (ou pré-carrega) numa thread de trabalho e
//! o callback só drena o ring buffer (`ring.rs`).
//!
//! O PCM devolvido é `f32` intercalado, -1.0 a 1.0, na taxa e nos
//! canais do ficheiro; o motor reamostra para a taxa da saída
//! ([`DecodedAudio::reamostrar_para`], interpolação linear —
//! suficiente para o MVP; um reamostrador de alta qualidade, ex.:
//! `rubato`, é fase 2).

use std::fs::File;
use std::path::Path;

use symphonia::core::audio::SignalSpec;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Extensões que a Symphonia não decodifica bem e que precisam do
/// fallback externo (`ffmpeg` / `libopus`).
pub const EXTENSOES_FALLBACK_EXTERNO: [&str; 2] = ["opus", "wma"];

/// Áudio decodificado: PCM `f32` intercalado (-1.0 a 1.0).
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedAudio {
    /// Amostras intercaladas (`f32`, -1.0 a 1.0).
    pub samples: Vec<f32>,
    /// Taxa de amostragem do ficheiro (Hz).
    pub sample_rate: u32,
    /// Número de canais (1 = mono, 2 = estéreo).
    pub channels: u16,
}

impl DecodedAudio {
    /// Áudio de silêncio com a duração dada (usado nos testes e na
    /// fila de emergência quando não há ficheiro).
    pub fn silencio(duracao_ms: u64, sample_rate: u32, channels: u16) -> Self {
        let frames = (duracao_ms as usize * sample_rate as usize) / 1000;
        Self {
            samples: vec![0.0; frames * channels as usize],
            sample_rate,
            channels,
        }
    }

    /// Número de frames (amostras por canal).
    pub fn frames(&self) -> usize {
        if self.channels == 0 {
            0
        } else {
            self.samples.len() / self.channels as usize
        }
    }

    /// Duração em milissegundos.
    pub fn duracao_ms(&self) -> u64 {
        if self.sample_rate == 0 {
            0
        } else {
            (self.frames() as u64 * 1000) / self.sample_rate as u64
        }
    }

    /// `true` se todas as amostras forem silêncio (máximo absoluto
    /// abaixo de 0.001 — o limiar do detector de silêncio).
    pub fn e_silencio(&self) -> bool {
        self.samples.iter().all(|s| s.abs() < 0.001)
    }

    /// Reamostra para `taxa_alvo` (Hz) por interpolação linear e
    /// converte para `canais_alvo` (mono → estéreo duplica; estéreo →
    /// mono faz a média). O original não é alterado.
    pub fn reamostrar_para(&self, taxa_alvo: u32, canais_alvo: u16) -> Self {
        if self.sample_rate == 0 || self.channels == 0 || taxa_alvo == 0 || canais_alvo == 0 {
            return Self {
                samples: Vec::new(),
                sample_rate: taxa_alvo,
                channels: canais_alvo,
            };
        }
        let frames_in = self.frames();
        let frames_out = ((frames_in as u64 * taxa_alvo as u64) / self.sample_rate as u64) as usize;
        let mut out = Vec::with_capacity(frames_out * canais_alvo as usize);
        for i in 0..frames_out {
            // Posição fracionária no áudio original.
            let pos = (i as f64 * self.sample_rate as f64) / taxa_alvo as f64;
            let idx = pos.floor() as usize;
            let frac = (pos - idx as f64) as f32;
            let idx = idx.min(frames_in.saturating_sub(1));
            let idx_next = (idx + 1).min(frames_in.saturating_sub(1));
            for ch in 0..canais_alvo as usize {
                // Canal de origem: se o original tem menos canais,
                // repete o último; se tem mais, usa o canal pedido.
                let ch_in = ch.min(self.channels as usize - 1);
                let a = self.samples[idx * self.channels as usize + ch_in];
                let b = self.samples[idx_next * self.channels as usize + ch_in];
                out.push(a + (b - a) * frac);
            }
        }
        Self {
            samples: out,
            sample_rate: taxa_alvo,
            channels: canais_alvo,
        }
    }
}

/// Erro de decodificação (mensagens em pt-BR, legíveis pelo operador).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// O ficheiro não existe.
    NaoEncontrado(String),
    /// O formato existe mas a Symphonia não o decodifica — a aplicação
    /// deve tentar o fallback externo (`ffmpeg`/`libopus`).
    PrecisaFallbackExterno {
        /// Extensão do ficheiro (ex.: `"opus"`).
        extensao: String,
        /// Mensagem para o operador.
        mensagem: String,
    },
    /// O ficheiro existe mas está corrompido ou sem faixa de áudio.
    Corrompido(String),
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NaoEncontrado(p) => write!(f, "Ficheiro não encontrado: {p}"),
            Self::PrecisaFallbackExterno { mensagem, .. } => write!(f, "{mensagem}"),
            Self::Corrompido(m) => {
                write!(f, "Ficheiro de áudio corrompido ou sem faixa de áudio: {m}")
            }
        }
    }
}

impl std::error::Error for DecodeError {}

/// `true` se a extensão do ficheiro precisar do fallback externo
/// (Opus — áudio do WhatsApp — e WMA; guia §11.2).
pub fn precisa_fallback_externo(caminho: &Path) -> bool {
    caminho
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| EXTENSOES_FALLBACK_EXTERNO.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Decodifica um ficheiro de áudio inteiro para PCM `f32`.
///
/// - Ficheiro em falta → [`DecodeError::NaoEncontrado`].
/// - `.opus` / `.wma` → tenta o `ffmpeg` embutido
///   ([`crate::ffmpeg::descobrir_ffmpeg`]); sem `ffmpeg` em lado
///   nenhum, devolve [`DecodeError::PrecisaFallbackExterno`].
/// - Ficheiro corrompido ou sem faixa de áudio →
///   [`DecodeError::Corrompido`].
/// - Pacotes que falham a meio são saltados (um pacote mau não deita
///   o ficheiro todo abaixo); se nenhum pacote decodificar, o ficheiro
///   é tratado como corrompido.
pub fn decode_file(caminho: &Path) -> Result<DecodedAudio, DecodeError> {
    if !caminho.is_file() {
        return Err(DecodeError::NaoEncontrado(caminho.display().to_string()));
    }
    if precisa_fallback_externo(caminho) {
        let extensao = caminho
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        return match crate::ffmpeg::descobrir_ffmpeg() {
            Some(ffmpeg) => crate::ffmpeg::decodificar_com_ffmpeg(&ffmpeg, caminho),
            None => Err(DecodeError::PrecisaFallbackExterno {
                extensao: extensao.clone(),
                mensagem: format!(
                    "O formato .{extensao} não é decodificado pela Symphonia e não foi \
                     encontrado nenhum ffmpeg (embutido, RADIO_FFMPEG ou PATH). Ver guia §11.2."
                ),
            }),
        };
    }
    let ficheiro = File::open(caminho).map_err(|e| {
        DecodeError::Corrompido(format!("não foi possível abrir {}: {e}", caminho.display()))
    })?;
    let mss = MediaSourceStream::new(Box::new(ficheiro), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = caminho.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| {
            DecodeError::Corrompido(format!(
                "formato não reconhecido em {}: {e}",
                caminho.display()
            ))
        })?;
    let mut formato = probed.format;
    let faixa = formato
        .default_track()
        .ok_or_else(|| {
            DecodeError::Corrompido(format!("sem faixa de áudio em {}", caminho.display()))
        })?
        .clone();
    if faixa.codec_params.codec == CODEC_TYPE_NULL {
        return Err(DecodeError::Corrompido(format!(
            "faixa de áudio sem codec em {}",
            caminho.display()
        )));
    }
    let id_faixa = faixa.id;
    let mut descodificador = symphonia::default::get_codecs()
        .make(&faixa.codec_params, &DecoderOptions::default())
        .map_err(|e| {
            DecodeError::Corrompido(format!("codec não suportado em {}: {e}", caminho.display()))
        })?;

    let mut amostras: Vec<f32> = Vec::new();
    let mut taxa: u32 = 0;
    let mut canais: u16 = 0;
    let mut pacotes_ok = 0usize;

    loop {
        let pacote = match formato.next_packet() {
            Ok(p) => p,
            Err(Error::IoError(_)) => break, // Fim do ficheiro.
            Err(_) => break,
        };
        if pacote.track_id() != id_faixa {
            continue;
        }
        match descodificador.decode(&pacote) {
            Ok(decodificado) => {
                pacotes_ok += 1;
                let spec: SignalSpec = *decodificado.spec();
                taxa = spec.rate;
                canais = spec.channels.count() as u16;
                let mut buffer = symphonia::core::audio::SampleBuffer::<f32>::new(
                    decodificado.capacity() as u64,
                    spec,
                );
                buffer.copy_interleaved_ref(decodificado);
                amostras.extend_from_slice(buffer.samples());
            }
            Err(Error::DecodeError(_)) => {
                // Pacote mau a meio do ficheiro: salta-o e continua.
                continue;
            }
            Err(Error::ResetRequired) => {
                // O descodificador pede para ser recriado (ex.: mudança
                // de parâmetros a meio do ficheiro).
                match symphonia::default::get_codecs()
                    .make(&faixa.codec_params, &DecoderOptions::default())
                {
                    Ok(novo) => descodificador = novo,
                    Err(e) => {
                        return Err(DecodeError::Corrompido(format!(
                            "falha ao reiniciar o descodificador em {}: {e}",
                            caminho.display()
                        )));
                    }
                }
            }
            Err(Error::IoError(_)) => break,
            Err(e) => {
                return Err(DecodeError::Corrompido(format!(
                    "erro a descodificar {}: {e}",
                    caminho.display()
                )));
            }
        }
        // Evita crescer sem limite com ficheiros patológicos.
        if amostras.len() > 512 * 1024 * 1024 {
            break;
        }
    }
    if pacotes_ok == 0 || amostras.is_empty() {
        return Err(DecodeError::Corrompido(format!(
            "nenhum pacote de áudio decodificado em {}",
            caminho.display()
        )));
    }
    Ok(DecodedAudio {
        samples: amostras,
        sample_rate: taxa,
        channels: canais,
    })
}
