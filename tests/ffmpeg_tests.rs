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

/// C9: o decode completo (`decodificar_com_ffmpeg` — o caminho que
/// `decode_file` usa para Opus/WMA) arranca o `ffmpeg` com `-nostdin`.
/// A prova é comportamental: um `ffmpeg` falso (script que regista os
/// argumentos com que foi chamado e devolve PCM válido) e não um grep
/// ao código — o relatório de implementação anterior afirmou
/// "CREATE_NO_WINDOW em todos os spawns" só por inspecção e estava
/// errado. O `CREATE_NO_WINDOW` em si é `cfg(windows)` (nesta máquina
/// Linux o helper é um no-op); o que o teste prova nas duas
/// plataformas é que os DOIS spawns passam pelo helper `sem_janela()`
/// e levam `-nostdin`.
#[test]
fn decodificar_com_ffmpeg_usa_nostdin() {
    use radio_core::ffmpeg::decodificar_com_ffmpeg;
    use std::os::unix::fs::PermissionsExt;
    let dir = pasta_vazia("decode-nostdin");
    let falso = dir.join("ffmpeg-falso");
    std::fs::write(
        &falso,
        "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/argv.log\"\nprintf '\\000\\000\\000\\000\\000\\000\\000\\000'\n",
    )
    .expect("escrever ffmpeg falso");
    std::fs::set_permissions(&falso, std::fs::Permissions::from_mode(0o755))
        .expect("dar execução ao ffmpeg falso");
    let opus = dir.join("audio.opus");
    std::fs::write(&opus, b"opus falso").expect("escrever opus falso");
    let audio = decodificar_com_ffmpeg(&falso, &opus).expect("o ffmpeg falso tem de devolver PCM");
    assert_eq!(audio.sample_rate, 44100);
    assert_eq!(audio.channels, 2);
    assert_eq!(audio.samples.len(), 2, "8 bytes = 2 amostras f32");
    let argv = std::fs::read_to_string(dir.join("argv.log")).expect("ler argv.log");
    assert!(
        argv.contains("-nostdin"),
        "o decode tem de passar -nostdin ao ffmpeg; argv: {argv:?}"
    );
    assert!(
        argv.contains("audio.opus"),
        "o decode tem de passar o ficheiro ao ffmpeg; argv: {argv:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// C9: a verificação `-version` (`ffmpeg_disponivel_com`) também
/// passa pelo helper e leva `-nostdin` — era o segundo spawn sem
/// protecção.
#[test]
fn ffmpeg_disponivel_com_usa_nostdin() {
    use radio_core::ffmpeg::ffmpeg_disponivel_com;
    use std::os::unix::fs::PermissionsExt;
    let dir = pasta_vazia("version-nostdin");
    let falso = dir.join("ffmpeg-falso");
    std::fs::write(
        &falso,
        "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/argv.log\"\nexit 0\n",
    )
    .expect("escrever ffmpeg falso");
    std::fs::set_permissions(&falso, std::fs::Permissions::from_mode(0o755))
        .expect("dar execução ao ffmpeg falso");
    assert!(ffmpeg_disponivel_com(&falso), "o falso responde a -version");
    let argv = std::fs::read_to_string(dir.join("argv.log")).expect("ler argv.log");
    assert!(
        argv.contains("-nostdin") && argv.contains("-version"),
        "a verificação tem de passar -nostdin e -version; argv: {argv:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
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
