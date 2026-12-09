//! Descoberta e uso do binário `ffmpeg` embutido (decisão D3).
//!
//! O `ffmpeg` é obrigatório em runtime para o áudio do WhatsApp
//! (`.opus`/`.ogg` Opus e `.wma`) — a Symphonia não cobre bem esses
//! formatos — e por isso viaja **dentro do pacote** da suíte (binário
//! estático GPLv3, com aviso de licença no instalador). Este módulo
//! descobre onde ele está, sem nunca exigir instalação manual no PC
//! do usuário:
//!
//! 1. variável de ambiente `RADIO_FFMPEG` (caminho explícito — o
//!    operador ou o empacotamento pode apontar para outro binário);
//! 2. sidecar Tauri com nome único por app (`play-it-ffmpeg` ou
//!    `record-it-ffmpeg`, com ou sem o triplo — ver abaixo);
//! 3. ao lado do executável (`<dir-do-exe>/ffmpeg[.exe]`);
//! 4. `<dir-do-exe>/bin/ffmpeg[.exe]` (pasta `bin` do pacote);
//! 5. sidecar Tauri genérico (`ffmpeg-<triplo>[.exe]` ao lado do
//!    executável, ex.: `ffmpeg-x86_64-pc-windows-msvc.exe`);
//! 6. `PATH` do sistema (último recurso — o PC pode já ter um).
//!
//! O passo 2 existe porque o Play It! e o Record It! instalavam
//! AMBOS `/usr/bin/ffmpeg` e o `dpkg` recusava instalar o segundo
//! (`.deb` a tentar sobrescrever o ficheiro do outro pacote — e o
//! mesmo conflito existe contra o pacote `ffmpeg` do sistema). Cada
//! app embarca agora o seu sidecar com nome único
//! (`binaries/play-it-ffmpeg` / `binaries/record-it-ffmpeg` no
//! `tauri.conf.json`), que o instalador põe em
//! `/usr/bin/play-it-ffmpeg` / `/usr/bin/record-it-ffmpeg`; em
//! desenvolvimento o ficheiro é `play-it-ffmpeg-<triplo>` ao lado
//! do executável, como o genérico. O nome genérico (`ffmpeg`)
//! continua a ser procurado, para compatibilidade com instalações
//! antigas e com o PC de desenvolvimento.
//!
//! A ordem é esta porque o binário embutido é o que a suíte controla
//! (versão conhecida, sempre presente); o do `PATH` é só fallback.
//! Quem decodifica com ele é [`decodificar_com_ffmpeg`], chamado por
//! [`crate::decode::decode_file`] quando a Symphonia não cobre o
//! formato; sem `ffmpeg` em lado nenhum, o decode devolve
//! [`crate::decode::DecodeError::PrecisaFallbackExterno`] como antes.
//!
//! Este módulo corre processos externos (`std::process::Command`) —
//! é a excepção documentada à regra "o core nunca chama API de SO
//! directamente": a decodificação com `ffmpeg` é uma operação de
//! ficheiro como a leitura que `decode.rs` já fazia, corre fora do
//! callback de áudio e nunca toca na rede.

use crate::decode::{DecodeError, DecodedAudio};
use std::path::{Path, PathBuf};

/// Variável de ambiente com o caminho explícito do `ffmpeg`.
pub const VAR_AMBIENTE_FFMPEG: &str = "RADIO_FFMPEG";

/// Nome do binário `ffmpeg` nesta plataforma.
pub fn nome_binario_ffmpeg() -> &'static str {
    if cfg!(windows) {
        "ffmpeg.exe"
    } else {
        "ffmpeg"
    }
}

/// Triplo de destino do sidecar Tauri (`ffmpeg-<triplo>`).
fn triplo_alvo() -> &'static str {
    if cfg!(target_os = "windows") {
        "x86_64-pc-windows-msvc"
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            "aarch64-apple-darwin"
        } else {
            "x86_64-apple-darwin"
        }
    } else if cfg!(target_arch = "aarch64") {
        "aarch64-unknown-linux-gnu"
    } else {
        "x86_64-unknown-linux-gnu"
    }
}

/// Descobre o binário `ffmpeg`, pela ordem documentada no cabeçalho.
/// Devolve `None` quando não há `ffmpeg` em lado nenhum.
pub fn descobrir_ffmpeg() -> Option<PathBuf> {
    let variavel = std::env::var_os(VAR_AMBIENTE_FFMPEG).map(PathBuf::from);
    let dir_executavel = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.to_path_buf()));
    let diretorios_path: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    descobrir_ffmpeg_em(
        variavel.as_deref(),
        dir_executavel.as_deref(),
        &diretorios_path,
    )
}

/// A descoberta de [`descobrir_ffmpeg`], com as entradas injectadas
/// (para os testes não dependerem do ambiente da máquina).
pub fn descobrir_ffmpeg_em(
    variavel_ambiente: Option<&Path>,
    dir_executavel: Option<&Path>,
    diretorios_path: &[PathBuf],
) -> Option<PathBuf> {
    let nome = nome_binario_ffmpeg();
    // 1. Variável de ambiente (caminho explícito).
    if let Some(caminho) = variavel_ambiente {
        if caminho.is_file() {
            return Some(caminho.to_path_buf());
        }
    }
    if let Some(dir) = dir_executavel {
        // 2. Sidecar Tauri com nome único por app (o `.deb`/`.msi`
        // instala-o como `/usr/bin/play-it-ffmpeg` ou
        // `/usr/bin/record-it-ffmpeg`; em desenvolvimento é
        // `play-it-ffmpeg-<triplo>` ao lado do executável). Vem
        // ANTES do `ffmpeg` genérico ao lado do executável: em
        // `/usr/bin` vive também o `ffmpeg` do pacote do sistema, e
        // o embutido (versão conhecida) é o que a suíte controla.
        for app in ["play-it", "record-it"] {
            let sufixo = if cfg!(windows) { ".exe" } else { "" };
            for candidato in [
                dir.join(format!("{app}-ffmpeg{sufixo}")),
                dir.join(format!("{app}-ffmpeg-{}{sufixo}", triplo_alvo())),
            ] {
                if candidato.is_file() {
                    return Some(candidato);
                }
            }
        }
        // 3. Ao lado do executável (`ffmpeg` genérico).
        let candidato = dir.join(nome);
        if candidato.is_file() {
            return Some(candidato);
        }
        // 4. Pasta `bin/` do pacote.
        let candidato = dir.join("bin").join(nome);
        if candidato.is_file() {
            return Some(candidato);
        }
        // 5. Sidecar Tauri genérico (`ffmpeg-<triplo>[.exe]`).
        let sufixo = if cfg!(windows) { ".exe" } else { "" };
        let candidato = dir.join(format!("ffmpeg-{}{}", triplo_alvo(), sufixo));
        if candidato.is_file() {
            return Some(candidato);
        }
    }
    // 6. PATH do sistema.
    for dir in diretorios_path {
        let candidato = dir.join(nome);
        if candidato.is_file() {
            return Some(candidato);
        }
    }
    None
}

/// No Windows, os processos filhos não abrem janela de consola
/// (`CREATE_NO_WINDOW`, 0x08000000): sem isto, cada `ffmpeg` lançado
/// mostrava uma janela de CMD — o "monte de CMD" em cada áudio de
/// WhatsApp (Opus/WMA). Noutros sistemas operativos não faz nada,
/// para o mesmo código compilar no Linux (o CI corre nos dois).
///
/// É o mesmo helper do Play It! (`audio.rs`): o caminho protegido de
/// lá era **inalcançável para Opus/WMA**, porque é o `ffmpeg` do core
/// que decodifica esses formatos (ver [`crate::decode::decode_file`])
/// — por isso o helper vive aqui também e é usado nos DOIS spawns
/// deste módulo (`-version` e decode completo), sempre com `-nostdin`
/// (o `ffmpeg` nunca lê do stdin — sem isto, herdava o stdin da app
/// e podia bloquear à espera de input).
#[cfg(target_os = "windows")]
pub fn sem_janela(comando: &mut std::process::Command) -> &mut std::process::Command {
    use std::os::windows::process::CommandExt;
    comando.creation_flags(0x08000000)
}

#[cfg(not(target_os = "windows"))]
pub fn sem_janela(comando: &mut std::process::Command) -> &mut std::process::Command {
    comando
}

/// `true` se houver um `ffmpeg` descoberto **e** ele responder a
/// `-version` (o binário existe e corre).
pub fn ffmpeg_disponivel() -> bool {
    match descobrir_ffmpeg() {
        Some(binario) => ffmpeg_disponivel_com(&binario),
        None => false,
    }
}

/// A verificação de [`ffmpeg_disponivel`], com o binário injectado
/// (para os testes não dependerem do ambiente da máquina). O spawn
/// usa [`sem_janela`] e `-nostdin`, como o decode.
pub fn ffmpeg_disponivel_com(binario: &Path) -> bool {
    let mut comando = std::process::Command::new(binario);
    sem_janela(&mut comando);
    comando
        .arg("-nostdin")
        .arg("-version")
        .output()
        .map(|saida| saida.status.success())
        .unwrap_or(false)
}

/// Decodifica `caminho` com o `ffmpeg` para PCM `f32` intercalado, a
/// 44100 Hz estéreo (o motor reamostra para a taxa do dispositivo, se
/// for preciso). O processo corre fora do callback de áudio; os
/// ficheiros de rádio são curtos e a saída é lida inteira.
///
/// `ffmpeg` é o binário já descoberto por [`descobrir_ffmpeg`].
pub fn decodificar_com_ffmpeg(ffmpeg: &Path, caminho: &Path) -> Result<DecodedAudio, DecodeError> {
    let mut comando = std::process::Command::new(ffmpeg);
    sem_janela(&mut comando);
    let saida = comando
        .arg("-nostdin")
        .arg("-v")
        .arg("error")
        .arg("-i")
        .arg(caminho)
        .arg("-f")
        .arg("f32le")
        .arg("-ac")
        .arg("2")
        .arg("-ar")
        .arg("44100")
        .arg("-")
        .output()
        .map_err(|e| DecodeError::Corrompido(format!("não foi possível correr o ffmpeg: {e}")))?;
    if !saida.status.success() {
        return Err(DecodeError::Corrompido(format!(
            "ffmpeg falhou em {}: {}",
            caminho.display(),
            String::from_utf8_lossy(&saida.stderr).trim()
        )));
    }
    let bytes = saida.stdout;
    if bytes.len() % 4 != 0 {
        return Err(DecodeError::Corrompido(format!(
            "saída do ffmpeg com tamanho inválido em {}",
            caminho.display()
        )));
    }
    let amostras: Vec<f32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    Ok(DecodedAudio {
        sample_rate: 44100,
        channels: 2,
        samples: amostras,
    })
}
