//! Testes de decodificação (`radio-core/src/decode.rs`) com os
//! ficheiros reais de teste (WAV 44100 Hz, estéreo, 2 s, em
//! `fixtures/audio/` deste repositório) e com um `.opus` gerado
//! pelo `ffmpeg` (fallback externo).

use radio_core::{decode_file, precisa_fallback_externo, DecodeError};
use std::path::PathBuf;

fn caminho_fixture(nome: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures/audio")
        .join(nome)
}

#[test]
fn decode_wav_musica_teste() {
    let audio = decode_file(&caminho_fixture("musica-teste.wav"))
        .expect("o WAV de teste tem de descodificar");
    assert_eq!(audio.sample_rate, 44100);
    assert_eq!(audio.channels, 2);
    assert!((audio.duracao_ms() as i64 - 2000).abs() <= 50);
    assert!(
        !audio.samples.iter().all(|s| *s == 0.0),
        "o tom tem de soar"
    );
    assert!(audio.samples.iter().all(|s| s.abs() <= 1.0));
}

#[test]
fn decode_wav_vinheta_e_spot() {
    for nome in ["vinheta-teste.wav", "spot-0055-teste.wav"] {
        let audio =
            decode_file(&caminho_fixture(nome)).expect("o WAV de teste tem de descodificar");
        assert_eq!(audio.sample_rate, 44100);
        assert_eq!(audio.duracao_ms(), 2000);
    }
}

#[test]
fn decode_ficheiro_inexistente_da_erro() {
    let erro = decode_file(&PathBuf::from("ficheiro-que-nao-existe.wav")).unwrap_err();
    assert!(matches!(erro, DecodeError::NaoEncontrado(_)));
}

/// D3: um `.opus` (áudio do WhatsApp) é decodificado com o `ffmpeg`
/// embutido quando ele existe; sem `ffmpeg` em lado nenhum, continua
/// a pedir o fallback externo (não falha como corrompido).
#[test]
fn opus_decodificado_com_ffmpeg_quando_disponivel() {
    // Gerar um .opus de 1 s com o ffmpeg (só para o teste).
    let dir = std::env::temp_dir().join("radio_core_teste_opus");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("criar pasta de teste");
    let opus = dir.join("whatsapp.opus");
    let estado = std::process::Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=1",
            "-c:a",
            "libopus",
            opus.to_str().unwrap(),
        ])
        .status()
        .expect("correr o ffmpeg");
    assert!(estado.success(), "o ffmpeg tem de gerar o .opus de teste");
    assert!(precisa_fallback_externo(&opus));
    if radio_core::ffmpeg::ffmpeg_disponivel() {
        let audio = decode_file(&opus).expect("o .opus tem de descodificar com o ffmpeg");
        assert_eq!(audio.sample_rate, 44100);
        assert_eq!(audio.channels, 2);
        assert!((audio.duracao_ms() as i64 - 1000).abs() <= 100);
        assert!(!audio.e_silencio(), "o tom tem de soar");
    } else {
        let erro = decode_file(&opus).unwrap_err();
        assert!(
            matches!(erro, DecodeError::PrecisaFallbackExterno { .. }),
            "sem ffmpeg, o .opus tem de pedir o fallback externo, não falhar como corrompido: {erro:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reamostrar_para_metade_da_taxa() {
    let audio = decode_file(&caminho_fixture("musica-teste.wav")).unwrap();
    let metade = audio.reamostrar_para(22050, 2);
    assert_eq!(metade.sample_rate, 22050);
    assert_eq!(metade.channels, 2);
    assert!((metade.frames() as i64 - audio.frames() as i64 / 2).abs() <= 2);
    let mono = audio.reamostrar_para(44100, 1);
    assert_eq!(mono.channels, 1);
    assert_eq!(mono.frames(), audio.frames());
}

#[test]
fn silencio_e_silencio() {
    let audio = radio_core::DecodedAudio::silencio(1000, 44100, 2);
    assert_eq!(audio.duracao_ms(), 1000);
    assert!(audio.e_silencio());
    let tom = decode_file(&caminho_fixture("musica-teste.wav")).unwrap();
    assert!(!tom.e_silencio());
}
