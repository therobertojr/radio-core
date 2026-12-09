//! Leitura best-effort das etiquetas de um ficheiro de áudio
//! (título e artista) — H12, metade artista.
//!
//! O log de execução precisa de uma fonte de artista sem depender de
//! um cadastro de faixas (ID3) que o Play It! não tem: as etiquetas
//! são lidas **no momento do registo** (ver `registrar.rs` do Play
//! It!) e guardadas na entrada do registo
//! ([`crate::registro_ficheiros::FicheiroRegistado`]), de onde o
//! motor as tira para o `artist_snapshot` do log.
//!
//! A leitura usa a Symphonia, que o núcleo já usa para decodificar —
//! nenhuma dependência nova: a sonda lê os metadados fora do
//! contentor (ID3v2 no início do MP3) e os do próprio contentor
//! (comentários Vorbis no FLAC/OGG, etiquetas iTunes no MP4/M4A).
//! Formatos que a Symphonia não sonda (Opus, WMA) e ficheiros sem
//! etiquetas dão etiquetas vazias — **nunca** um erro: o registo
//! não pode falhar por falta de ID3.
//!
//! A ID3 é metadado declarativo: pode estar errada, vazia ou mentir
//! (guia §6.3). Nunca se fabrica um artista a partir do nome do
//! ficheiro — sem etiqueta, o artista fica vazio.

use std::path::Path;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTagKey, Tag, Value};
use symphonia::core::probe::Hint;

/// Título e artista lidos das etiquetas de um ficheiro de áudio
/// (ID3 ou equivalente do contentor). `None` = sem etiqueta (o
/// ficheiro não tem ID3, o formato não é sondável, ou a etiqueta
/// está vazia).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EtiquetasAudio {
    /// Título da faixa (`TIT2` / `TITLE`).
    pub titulo: Option<String>,
    /// Artista da faixa (`TPE1` / `ARTIST`).
    pub artista: Option<String>,
}

impl EtiquetasAudio {
    /// Etiquetas vazias (sem título nem artista).
    pub fn vazias() -> Self {
        Self::default()
    }

    /// `true` quando há pelo menos uma etiqueta preenchida.
    pub fn tem_alguma(&self) -> bool {
        self.titulo.is_some() || self.artista.is_some()
    }
}

/// Lê as etiquetas (título/artista) de um ficheiro de áudio.
///
/// Best-effort, sem falhar nunca: ficheiro em falta, formato não
/// reconhecido, formato sem suporte de sonda (Opus/WMA) ou ficheiro
/// sem etiquetas devolvem etiquetas vazias. O chamador (o registo)
/// guarda o que houver e segue — o registo não depende disto.
pub fn ler_etiquetas(caminho: &Path) -> EtiquetasAudio {
    let ficheiro = match std::fs::File::open(caminho) {
        Ok(f) => f,
        Err(_) => return EtiquetasAudio::vazias(),
    };
    let mss = MediaSourceStream::new(Box::new(ficheiro), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = caminho.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut probed = match symphonia::default::get_probe().format(
        &hint,
        mss,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    ) {
        Ok(p) => p,
        Err(_) => return EtiquetasAudio::vazias(),
    };
    let mut etiquetas = EtiquetasAudio::vazias();
    // Metadados fora do contentor (ID3v2 no início do MP3, ...).
    if let Some(meta) = probed.metadata.get() {
        if let Some(revisao) = meta.current() {
            recolher_etiquetas(revisao.tags(), &mut etiquetas);
        }
    }
    // Metadados do próprio contentor (comentários Vorbis no
    // FLAC/OGG, etiquetas iTunes no MP4/M4A, ...).
    let mut formato = probed.format;
    if let Some(revisao) = formato.metadata().current() {
        recolher_etiquetas(revisao.tags(), &mut etiquetas);
    }
    etiquetas
}

/// Recolhe título/artista de uma lista de etiquetas da Symphonia.
/// Só contam valores de texto não vazios; a primeira etiqueta de
/// cada campo ganha (as revisões seguintes não a substituem).
fn recolher_etiquetas(tags: &[Tag], etiquetas: &mut EtiquetasAudio) {
    for tag in tags {
        let Value::String(texto) = &tag.value else {
            continue;
        };
        let texto = texto.trim();
        if texto.is_empty() {
            continue;
        }
        match tag.std_key {
            Some(StandardTagKey::TrackTitle) if etiquetas.titulo.is_none() => {
                etiquetas.titulo = Some(texto.to_string());
            }
            Some(StandardTagKey::Artist) if etiquetas.artista.is_none() => {
                etiquetas.artista = Some(texto.to_string());
            }
            _ => {}
        }
    }
}
