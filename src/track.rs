//! Cadastro de faixas: metadados, pontos não-destrutivos e hashes.
//!
//! # As três camadas da identificação (guia §6.3)
//!
//! Nenhuma camada sozinha chega para provar o que foi ao ar:
//!
//! 1. **Log de execução** ([`crate::play_log`]) — a fonte da verdade.
//! 2. **ID3 do ficheiro** (`title`, `artist`, `album`, `genre`,
//!    `duration_ms` aqui) — lida no cadastro e guardada em SQLite nesse
//!    momento, porque o ficheiro pode ser retaggeado depois.
//!    **A ID3 é metadado declarativo: pode estar errada, vazia ou mentir.
//!    Nunca confiar só nela.**
//! 3. **Hash do ficheiro** ([`Track::sha256`], [`Track::md5`]) — calculado
//!    no cadastro.
//!
//! # Hashes
//!
//! - **SHA-256 é o hash de auditoria.** É o padrão atual; colisões
//!   intencionais são impraticáveis. Usar sempre que for preciso provar
//!   que um ficheiro é o mesmo que foi cadastrado.
//! - **MD5 serve só para compatibilidade** (comparar com sistemas antigos
//!   que já usam MD5) e para detetar duplicados. **Nunca usar MD5 como
//!   prova de integridade** — há colisões conhecidas e é barato forjá-lo.
//!   Se for preciso escolher um só, escolher SHA-256.
//! - **Limite do hash:** o hash identifica o *ficheiro*, não o *áudio*.
//!   O mesmo spot re-exportado noutro bitrate tem outro hash; o mesmo
//!   áudio com outra tag ID3 também. Se o ficheiro mudar (hash diferente
//!   do cadastrado), o relatório deve assinalar `ficheiro alterado desde
//!   o cadastro` com o hash antigo e o novo. Identificar o áudio mesmo
//!   com re-encode exige fingerprint acústico (fase 2, não MVP).
//!
//! # Pontos não-destrutivos
//!
//! Os [`CuePoints`] (início/fim, fades, intro, ponto de mixagem) são
//! metadados guardados ao lado do ficheiro — **nunca** se reescreve o
//! MP3/WAV original (guia R7).

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

/// Uma faixa do acervo (música, comercial, vinheta, trilha, ...).
///
/// `id` é um identificador opaco decidido pela aplicação (ex.: UUID ou o
/// `id` da linha em SQLite); o `core` não impõe nenhum formato. `path` é
/// o caminho completo do ficheiro — a pasta registada é a verdade sobre
/// onde o áudio vive; `code` é o código curto que o mapa `.txt` usa para
/// referir a faixa (ex.: `"55"` para o comercial `0055 - Cliente X.mp3`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    /// Identificador opaco da faixa (decidido pela aplicação).
    pub id: String,
    /// Código curto no mapa / na pasta (ex.: `"55"`), se existir.
    pub code: Option<String>,
    /// Caminho completo do ficheiro.
    pub path: String,
    /// Nome do ficheiro (derivado de `path` em [`Track::new`]).
    pub filename: String,
    /// Título lido da ID3 no cadastro (pode estar errado — ver o cabeçalho).
    pub title: Option<String>,
    /// Artista lido da ID3 no cadastro.
    pub artist: Option<String>,
    /// Álbum lido da ID3 no cadastro.
    pub album: Option<String>,
    /// Género lido da ID3 no cadastro.
    pub genre: Option<String>,
    /// Duração em milissegundos, medida na importação.
    pub duration_ms: Option<u64>,
    /// SHA-256 do ficheiro no cadastro — **hash de auditoria**.
    pub sha256: Option<String>,
    /// MD5 do ficheiro no cadastro — **só compatibilidade**, nunca prova.
    pub md5: Option<String>,
}

impl Track {
    /// Cria uma faixa com os metadados por preencher (`None`).
    /// O `filename` é derivado de `path`.
    pub fn new(id: impl Into<String>, path: impl Into<String>) -> Self {
        let path = path.into();
        let filename = Path::new(&path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        Self {
            id: id.into(),
            code: None,
            path,
            filename,
            title: None,
            artist: None,
            album: None,
            genre: None,
            duration_ms: None,
            sha256: None,
            md5: None,
        }
    }
}

/// Pontos de edição não-destrutivos de uma faixa.
///
/// Guardados em SQLite (ou equivalente) ao lado do ficheiro — o áudio
/// original nunca é reescrito. Valores em milissegundos; `None` significa
/// “sem ponto definido” (o motor usa o comportamento por defeito).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CuePoints {
    /// Início da reprodução (corta o silêncio/ruído inicial).
    pub start_ms: Option<u64>,
    /// Fim da reprodução (corta a cauda).
    pub end_ms: Option<u64>,
    /// Duração do fade-in.
    pub fade_in_ms: Option<u64>,
    /// Duração do fade-out.
    pub fade_out_ms: Option<u64>,
    /// Fim da introdução (a vinheta/locução assenta aqui).
    pub intro_ms: Option<u64>,
    /// Ponto de mixagem: onde começa a transição para a próxima faixa.
    pub mix_point_ms: Option<u64>,
}

/// SHA-256 de `bytes`, em hexadecimal minúsculo.
///
/// É o **hash de auditoria** do projeto (ver o cabeçalho deste módulo).
pub fn compute_sha256(bytes: &[u8]) -> String {
    use sha2::Digest;
    let mut hasher = sha2::Sha256::new();
    hasher.update(bytes);
    hex_encode(&hasher.finalize())
}

/// MD5 de `bytes`, em hexadecimal minúsculo.
///
/// **Só compatibilidade** (sistemas antigos, deteção de duplicados).
/// Nunca usar como prova de integridade.
pub fn compute_md5(bytes: &[u8]) -> String {
    // O trait `Digest` é o mesmo nas crates `sha2` e `md-5`
    // (ambas usam `digest` 0.10).
    use sha2::Digest;
    let mut hasher = md5::Md5::new();
    hasher.update(bytes);
    hex_encode(&hasher.finalize())
}

/// Calcula `(SHA-256, MD5)` de um ficheiro, lendo-o em blocos de 8 KiB
/// sem o carregar todo em memória.
///
/// O primeiro elemento do par é o **hash de auditoria** (SHA-256); o
/// segundo é o MD5 de compatibilidade.
pub fn hash_file(path: impl AsRef<Path>) -> io::Result<(String, String)> {
    use sha2::Digest;
    let mut file = File::open(path.as_ref())?;
    let mut sha = sha2::Sha256::new();
    let mut md5 = md5::Md5::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
        md5.update(&buf[..n]);
    }
    Ok((hex_encode(&sha.finalize()), hex_encode(&md5.finalize())))
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}
