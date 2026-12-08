//! Gravação do mix bus (Record It! — guia §6).
//!
//! O [`Gravador`] recebe PCM `f32` (o mix bus do motor, ou a captura
//! de loopback/entrada da aplicação) e escreve ficheiros **WAV PCM
//! 16-bit** — sem encoder externo, 100% offline e determinístico.
//!
//! **Formato:** o guia §6.2 propõe MP3 por defeito (o que o Logger
//! 2.0 e as emissoras já usam). A v1 grava **WAV** — é a prova em
//! áudio sem perdas e não exige encoder MP3 no `core`. A conversão
//! para MP3 (via `ffmpeg`, só na camada da aplicação, depois do
//! fecho do segmento) é uma pendência documentada em
//! `record-it/docs/RELATORIOS.md`, não um atalho escondido.
//!
//! # Regras (guia §6.2, §6.5)
//!
//! - Nome: `YYYY-MM-DD_HH-MM-SS_fonte.wav` dentro de
//!   `<pasta>/YYYY-MM-DD/` (a data/hora vem do [`Clock`] — o relógio
//!   da emissora, não o UTC do sistema).
//! - Corte (split) a cada N milissegundos, sem perder áudio na
//!   transição: quando o segmento chega ao corte, fecha-se e abre-se
//!   o seguinte.
//! - No fecho de cada segmento, o seu **SHA-256** é calculado e
//!   registado ([`SegmentoGravacao::sha256`]) — a gravação é prova e
//!   não pode ser editada dentro do Record It!.
//! - O gravador nunca apaga ficheiros antigos sozinho (a retenção é
//!   da aplicação, com confirmação do admin — guia §6.2).

use crate::audio::Clock;
use crate::track::hash_file;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;

/// Configuração de uma sessão de gravação (guia §6.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigGravacao {
    /// Taxa de amostragem (Hz). Por omissão: 44100.
    pub sample_rate: u32,
    /// Canais (1 = mono, 2 = estéreo). Por omissão: 2.
    pub channels: u16,
    /// Intervalo de corte (ms). Valores do guia: 15/30 min, 1/2/4 h.
    pub corte_ms: u64,
    /// Pasta base; os ficheiros vão para `<pasta>/YYYY-MM-DD/`.
    pub pasta: PathBuf,
    /// Fonte: `"mix"` (mix bus interno) ou `"loopback"`.
    pub fonte: String,
}

impl Default for ConfigGravacao {
    fn default() -> Self {
        Self {
            sample_rate: 44100,
            channels: 2,
            corte_ms: 3_600_000, // 1 h, o valor do guia §6.2.
            pasta: PathBuf::from("Gravacoes"),
            fonte: "mix".to_string(),
        }
    }
}

/// Um segmento de gravação fechado (ficheiro + prova).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentoGravacao {
    /// Caminho completo do ficheiro `.wav`.
    pub caminho: PathBuf,
    /// Início do segmento (ISO 8601).
    pub inicio_iso: String,
    /// Fim do segmento (ISO 8601).
    pub fim_iso: String,
    /// Duração em milissegundos.
    pub duracao_ms: u64,
    /// SHA-256 do ficheiro fechado — **prova de integridade**.
    pub sha256: String,
    /// Tamanho do ficheiro, em bytes.
    pub tamanho_bytes: u64,
}

/// Nome do ficheiro de gravação (guia §6.2):
/// `YYYY-MM-DD_HH-MM-SS_fonte.wav`.
pub fn nome_ficheiro_gravacao(inicio_iso: &str, fonte: &str) -> String {
    // `inicio_iso` é "AAAA-MM-DDTHH:MM:SS..." — cortar data e hora.
    let data = inicio_iso.get(0..10).unwrap_or("0000-00-00");
    let hora = inicio_iso
        .get(11..19)
        .unwrap_or("00:00:00")
        .replace(':', "-");
    format!("{data}_{hora}_{fonte}.wav")
}

/// Gravador de segmentos WAV com corte e SHA-256 no fecho.
pub struct Gravador {
    config: ConfigGravacao,
    relogio: Box<dyn Clock>,
    ficheiro: Option<File>,
    caminho_atual: Option<PathBuf>,
    inicio_iso: String,
    inicio_ms: u64,
    /// Amostras (frames) escritas no segmento atual.
    frames_no_segmento: u64,
    /// Total de frames escritos desde o início da sessão.
    frames_total: u64,
}

impl Gravador {
    /// Cria um gravador parado (nenhum ficheiro aberto).
    pub fn novo(config: ConfigGravacao, relogio: Box<dyn Clock>) -> Self {
        Self {
            config,
            relogio,
            ficheiro: None,
            caminho_atual: None,
            inicio_iso: String::new(),
            inicio_ms: 0,
            frames_no_segmento: 0,
            frames_total: 0,
        }
    }

    /// `true` se houver um segmento aberto.
    pub fn a_gravar(&self) -> bool {
        self.ficheiro.is_some()
    }

    /// Total de frames escritos nesta sessão.
    pub fn frames_total(&self) -> u64 {
        self.frames_total
    }

    /// Escreve `amostras` (PCM `f32` intercalado, na taxa/canais da
    /// configuração) no segmento atual, abrindo um segmento novo se
    /// ainda não houver nenhum.
    ///
    /// `agora_ms` é o tempo monotónico (ms) — comanda o corte.
    /// Quando o segmento chega ao `corte_ms`, fecha-o e devolve o
    /// [`SegmentoGravacao`] fechado (com SHA-256); caso contrário
    /// devolve `None`.
    pub fn escrever(
        &mut self,
        amostras: &[f32],
        agora_ms: u64,
    ) -> Result<Option<SegmentoGravacao>, String> {
        if self.ficheiro.is_none() {
            self.abrir_segmento(agora_ms)?;
        }
        // Escrever em blocos de 4096 frames, para o corte cair sempre
        // numa fronteira de bloco sem perder amostras.
        let canais = self.config.channels as usize;
        let mut pos = 0usize;
        let mut fechado: Option<SegmentoGravacao> = None;
        while pos < amostras.len() {
            let fim = (pos + 4096 * canais).min(amostras.len());
            self.escrever_pcm(&amostras[pos..fim])?;
            pos = fim;
            let ms_no_segmento = (self.frames_no_segmento * 1000) / self.config.sample_rate as u64;
            if ms_no_segmento >= self.config.corte_ms {
                let segmento = self.fechar_segmento(agora_ms)?;
                fechado = Some(segmento);
                self.abrir_segmento(agora_ms)?;
            }
        }
        Ok(fechado)
    }

    /// Fecha o segmento atual (se houver) e devolve-o com SHA-256.
    pub fn fechar(&mut self, agora_ms: u64) -> Result<Option<SegmentoGravacao>, String> {
        if self.ficheiro.is_none() {
            return Ok(None);
        }
        Ok(Some(self.fechar_segmento(agora_ms)?))
    }

    fn abrir_segmento(&mut self, agora_ms: u64) -> Result<(), String> {
        let inicio_iso = self.relogio.wall_clock_iso8601();
        let data = inicio_iso.get(0..10).unwrap_or("0000-00-00").to_string();
        let pasta_dia = self.config.pasta.join(&data);
        std::fs::create_dir_all(&pasta_dia)
            .map_err(|e| format!("não foi possível criar {}: {e}", pasta_dia.display()))?;
        let nome = nome_ficheiro_gravacao(&inicio_iso, &self.config.fonte);
        // Dois segmentos no mesmo segundo (cortes curtos em testes)
        // teriam o mesmo nome: nesse caso, acrescentar `-2`, `-3`, …
        // ao nome, para nunca truncar o segmento anterior. Em uso
        // normal (cortes de 15 min ou mais) o nome é sempre o do guia.
        let mut caminho = pasta_dia.join(&nome);
        let mut sufixo = 2u32;
        while caminho.exists() {
            let base = nome.trim_end_matches(".wav");
            caminho = pasta_dia.join(format!("{base}-{sufixo}.wav"));
            sufixo += 1;
        }
        let mut ficheiro = File::create(&caminho)
            .map_err(|e| format!("não foi possível criar {}: {e}", caminho.display()))?;
        escrever_cabecalho_wav(
            &mut ficheiro,
            self.config.sample_rate,
            self.config.channels,
            0,
        )
        .map_err(|e| {
            format!(
                "não foi possível escrever o cabeçalho de {}: {e}",
                caminho.display()
            )
        })?;
        self.ficheiro = Some(ficheiro);
        self.caminho_atual = Some(caminho);
        self.inicio_iso = inicio_iso;
        self.inicio_ms = agora_ms;
        self.frames_no_segmento = 0;
        Ok(())
    }

    fn escrever_pcm(&mut self, amostras: &[f32]) -> Result<(), String> {
        let ficheiro = self
            .ficheiro
            .as_mut()
            .ok_or_else(|| "Gravador sem segmento aberto.".to_string())?;
        let canais = self.config.channels as usize;
        let mut bytes = Vec::with_capacity(amostras.len() * 2);
        for &a in amostras {
            let v = (a.clamp(-1.0, 1.0) * 32767.0) as i16;
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        ficheiro
            .write_all(&bytes)
            .map_err(|e| format!("falha ao escrever na gravação: {e}"))?;
        self.frames_no_segmento += (amostras.len() / canais.max(1)) as u64;
        self.frames_total += (amostras.len() / canais.max(1)) as u64;
        Ok(())
    }

    fn fechar_segmento(&mut self, agora_ms: u64) -> Result<SegmentoGravacao, String> {
        let mut ficheiro = self
            .ficheiro
            .take()
            .ok_or_else(|| "Gravador sem segmento aberto.".to_string())?;
        let caminho = self
            .caminho_atual
            .take()
            .ok_or_else(|| "Gravador sem caminho de segmento.".to_string())?;
        let bytes_dados = self.frames_no_segmento * self.config.channels as u64 * 2;
        // Atualizar o cabeçalho WAV com os tamanhos finais.
        ficheiro
            .seek(SeekFrom::Start(0))
            .and_then(|_| {
                escrever_cabecalho_wav(
                    &mut ficheiro,
                    self.config.sample_rate,
                    self.config.channels,
                    bytes_dados as u32,
                )
            })
            .map_err(|e| format!("falha ao fechar {}: {e}", caminho.display()))?;
        drop(ficheiro);
        let tamanho = std::fs::metadata(&caminho).map(|m| m.len()).unwrap_or(0);
        let (sha256, _) = hash_file(&caminho)
            .map_err(|e| format!("falha ao calcular o SHA-256 de {}: {e}", caminho.display()))?;
        let duracao_ms = agora_ms.saturating_sub(self.inicio_ms);
        let segmento = SegmentoGravacao {
            caminho,
            inicio_iso: self.inicio_iso.clone(),
            fim_iso: self.relogio.wall_clock_iso8601(),
            duracao_ms,
            sha256,
            tamanho_bytes: tamanho,
        };
        self.frames_no_segmento = 0;
        Ok(segmento)
    }
}

/// Escreve o cabeçalho WAV (44 bytes, PCM 16-bit) com `bytes_dados`
/// bytes de dados (`0` enquanto a gravar — o tamanho é corrigido no
/// fecho).
fn escrever_cabecalho_wav(
    ficheiro: &mut File,
    taxa: u32,
    canais: u16,
    bytes_dados: u32,
) -> std::io::Result<()> {
    let byte_rate = taxa * canais as u32 * 2;
    let block_align = canais * 2;
    let mut cabecalho = Vec::with_capacity(44);
    cabecalho.extend_from_slice(b"RIFF");
    cabecalho.extend_from_slice(&(36u32 + bytes_dados).to_le_bytes());
    cabecalho.extend_from_slice(b"WAVE");
    cabecalho.extend_from_slice(b"fmt ");
    cabecalho.extend_from_slice(&16u32.to_le_bytes());
    cabecalho.extend_from_slice(&1u16.to_le_bytes()); // PCM
    cabecalho.extend_from_slice(&canais.to_le_bytes());
    cabecalho.extend_from_slice(&taxa.to_le_bytes());
    cabecalho.extend_from_slice(&byte_rate.to_le_bytes());
    cabecalho.extend_from_slice(&block_align.to_le_bytes());
    cabecalho.extend_from_slice(&16u16.to_le_bytes()); // 16 bits
    cabecalho.extend_from_slice(b"data");
    cabecalho.extend_from_slice(&bytes_dados.to_le_bytes());
    ficheiro.write_all(&cabecalho)
}
