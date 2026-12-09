//! Testes da descoberta do `ffmpeg` embutido (`radio-core/src/ffmpeg.rs`,
//! decisão D3) — sem depender do ambiente da máquina: as entradas são
//! injectadas em `descobrir_ffmpeg_em`.

use radio_core::ffmpeg::{descobrir_ffmpeg_em, nome_binario_ffmpeg};
use std::path::PathBuf;

fn pasta_vazia(nome: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("radio_core_teste_ffmpeg_{nome}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("criar pasta de teste");
    dir
}

fn binario_falso(dir: &std::path::Path) -> PathBuf {
    let caminho = dir.join(nome_binario_ffmpeg());
    std::fs::write(&caminho, b"falso").expect("escrever binário falso");
    caminho
}

/// Sufixo de executável nesta plataforma (`.exe` no Windows): os
/// sidecars também o usam, e sem ele o Windows nem os executa.
fn sufixo_exe() -> &'static str {
    if cfg!(windows) {
        ".exe"
    } else {
        ""
    }
}

/// Triplo de destino do sidecar Tauri nesta plataforma (o mesmo que
/// `triplo_alvo()` em `src/ffmpeg.rs` — os testes de integração só
/// veem a API pública, por isso o valor é repetido aqui).
fn triplo() -> &'static str {
    if cfg!(target_os = "windows") {
        "x86_64-pc-windows-msvc"
    } else if cfg!(target_arch = "aarch64") {
        "aarch64-unknown-linux-gnu"
    } else {
        "x86_64-unknown-linux-gnu"
    }
}

#[test]
fn descoberta_prefere_a_variavel_radio_ffmpeg() {
    let dir_env = pasta_vazia("env");
    let dir_exe = pasta_vazia("exe");
    let env = binario_falso(&dir_env);
    let _exe = binario_falso(&dir_exe);
    let achado = descobrir_ffmpeg_em(Some(&env), Some(&dir_exe), &[]);
    assert_eq!(achado, Some(env));
    let _ = std::fs::remove_dir_all(&dir_env);
    let _ = std::fs::remove_dir_all(&dir_exe);
}

#[test]
fn descoberta_usa_o_binario_ao_lado_do_executavel() {
    let dir_exe = pasta_vazia("lado");
    let exe = binario_falso(&dir_exe);
    let achado = descobrir_ffmpeg_em(None, Some(&dir_exe), &[]);
    assert_eq!(achado, Some(exe));
    let _ = std::fs::remove_dir_all(&dir_exe);
}

#[test]
fn descoberta_usa_a_pasta_bin_do_pacote() {
    let dir_exe = pasta_vazia("bin");
    let dir_bin = dir_exe.join("bin");
    std::fs::create_dir_all(&dir_bin).expect("criar bin/");
    let exe = binario_falso(&dir_bin);
    let achado = descobrir_ffmpeg_em(None, Some(&dir_exe), &[]);
    assert_eq!(achado, Some(exe));
    let _ = std::fs::remove_dir_all(&dir_exe);
}

#[test]
fn descoberta_cai_para_o_path_quando_nao_ha_embutido() {
    let dir_path = pasta_vazia("path");
    let no_path = binario_falso(&dir_path);
    let achado = descobrir_ffmpeg_em(None, None, std::slice::from_ref(&dir_path));
    assert_eq!(achado, Some(no_path));
    let _ = std::fs::remove_dir_all(&dir_path);
}

#[test]
fn descoberta_devolve_none_sem_ffmpeg_em_lado_nenhum() {
    let dir_vazio = pasta_vazia("vazio");
    let achado = descobrir_ffmpeg_em(None, Some(&dir_vazio), &[]);
    assert_eq!(achado, None);
    // Variável a apontar para um ficheiro inexistente também não vale.
    let achado = descobrir_ffmpeg_em(Some(&dir_vazio.join("nao-existe")), Some(&dir_vazio), &[]);
    assert_eq!(achado, None);
    let _ = std::fs::remove_dir_all(&dir_vazio);
}

/// ALTO (conflito /usr/bin/ffmpeg): o sidecar com nome único por
/// app (`play-it-ffmpeg`, instalado em `/usr/bin/play-it-ffmpeg`) é
/// descoberto ao lado do executável — e ganha ao `ffmpeg` genérico
/// do sistema que vive no mesmo diretório.
#[test]
fn descoberta_usa_o_sidecar_com_nome_unico_por_app() {
    let dir_exe = pasta_vazia("por-app");
    let proprio = dir_exe.join(format!("play-it-ffmpeg{}", sufixo_exe()));
    std::fs::write(&proprio, b"falso").expect("escrever sidecar falso");
    let generico = binario_falso(&dir_exe);
    let achado = descobrir_ffmpeg_em(None, Some(&dir_exe), &[]);
    assert_eq!(achado, Some(proprio));
    let _ = std::fs::remove_dir_all(&dir_exe);
    let _ = generico;
}

/// O sidecar com triplo (`record-it-ffmpeg-<triplo>[.exe]`, o ficheiro
/// de desenvolvimento) também é descoberto.
#[test]
fn descoberta_usa_o_sidecar_por_app_com_triplo() {
    let dir_exe = pasta_vazia("por-app-triplo");
    let proprio = dir_exe.join(format!("record-it-ffmpeg-{}{}", triplo(), sufixo_exe()));
    std::fs::write(&proprio, b"falso").expect("escrever sidecar falso");
    let achado = descobrir_ffmpeg_em(None, Some(&dir_exe), &[]);
    assert_eq!(achado, Some(proprio));
    let _ = std::fs::remove_dir_all(&dir_exe);
}

/// O sidecar genérico com triplo (`ffmpeg-<triplo>[.exe]`) também é
/// descoberto.
#[test]
fn descoberta_usa_o_sidecar_generico_com_triplo() {
    let dir_exe = pasta_vazia("generico-triplo");
    let proprio = dir_exe.join(format!("ffmpeg-{}{}", triplo(), sufixo_exe()));
    std::fs::write(&proprio, b"falso").expect("escrever sidecar falso");
    let achado = descobrir_ffmpeg_em(None, Some(&dir_exe), &[]);
    assert_eq!(achado, Some(proprio));
    let _ = std::fs::remove_dir_all(&dir_exe);
}
