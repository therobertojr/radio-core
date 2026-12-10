//! Ajudantes partilhados pelos testes de integração que precisam de
//! um `ffmpeg` falso executável: no Unix um script `sh` (com
//! permissão 0o755), no Windows um `.bat` — o `Command` do Rust
//! executa `.bat` via `cmd.exe` (precedente do play-it, CI #18) e
//! não é preciso dar permissão de execução. Todos os falsos registam
//! os argumentos com que foram chamados em `argv.log` na mesma pasta.
//!
//! Cada crate de testes de integração compila este módulo à parte e
//! só usa parte dos ajudantes — o `dead_code` é permitido aqui por
//! isso.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// Guarda que serializa o uso da variável de ambiente
/// `RADIO_FFMPEG` entre testes do mesmo binário.
///
/// `RADIO_FFMPEG` é global ao processo e `descobrir_ffmpeg()` lê-a
/// em primeiro lugar: sem esta guarda, um teste que põe a variável
/// a apontar para um falso (o teste C9, `decode_tests.rs`) contamina
/// o decode de outro teste a correr em paralelo no mesmo processo
/// (o teste do opus, CI Windows run #31 — o `.opus` foi decodificado
/// pelo falso do C9 e o `cmd.exe` falhou quando a pasta do falso foi
/// apagada a meio da execução do `.bat`).
///
/// Quem põe a variável segura a guarda durante toda a secção
/// crítica (pôr → usar → repor → apagar a pasta); quem decodifica
/// com o ffmpeg descoberto segura-a durante o decode. Cada binário
/// de testes compila a sua cópia deste módulo — a guarda vale dentro
/// de um binário, que é o âmbito da corrida.
pub static GUARDA_RADIO_FFMPEG: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Adquire a guarda, ignorando envenenamento: um teste que entra em
/// pânico com a guarda não pode bloquear os outros.
pub fn guarda_radio_ffmpeg() -> std::sync::MutexGuard<'static, ()> {
    GUARDA_RADIO_FFMPEG
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Escreve o falso na pasta `dir` (conteúdo da plataforma) e devolve
/// o caminho: `ffmpeg-falso` no Unix, `ffmpeg-falso.bat` no Windows.
fn escrever(dir: &Path, unix: &str, windows: &str) -> PathBuf {
    let caminho = if cfg!(windows) {
        dir.join("ffmpeg-falso.bat")
    } else {
        dir.join("ffmpeg-falso")
    };
    std::fs::write(&caminho, if cfg!(windows) { windows } else { unix })
        .expect("escrever ffmpeg falso");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&caminho, std::fs::Permissions::from_mode(0o755))
            .expect("dar execução ao ffmpeg falso");
    }
    caminho
}

/// Falso que regista os argumentos em `argv.log` e devolve 8 bytes
/// zero no stdout (2 amostras `f32` PCM: 44100 Hz, 2 canais).
pub fn ffmpeg_falso_pcm(dir: &Path) -> PathBuf {
    escrever(
        dir,
        "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/argv.log\"\nprintf '\\000\\000\\000\\000\\000\\000\\000\\000'\n",
        "@echo off\r\necho %* >> \"%~dp0argv.log\"\r\npowershell -NoProfile -Command \"[Console]::OpenStandardOutput().Write([byte[]]::new(8),0,8)\"\r\n",
    )
}

/// Falso que regista os argumentos em `argv.log` e sai com código 0.
pub fn ffmpeg_falso_ok(dir: &Path) -> PathBuf {
    escrever(
        dir,
        "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/argv.log\"\nexit 0\n",
        "@echo off\r\necho %* >> \"%~dp0argv.log\"\r\nexit /b 0\r\n",
    )
}

/// Falso que regista os argumentos em `argv.log` e executa o
/// `ffmpeg` verdadeiro com os mesmos argumentos.
pub fn ffmpeg_falso_passthrough(dir: &Path) -> PathBuf {
    escrever(
        dir,
        "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/argv.log\"\nexec ffmpeg \"$@\"\n",
        "@echo off\r\necho %* >> \"%~dp0argv.log\"\r\nffmpeg %*\r\n",
    )
}
