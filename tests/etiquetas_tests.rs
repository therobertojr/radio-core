//! Testes da leitura de etiquetas ID3 (`radio-core/src/etiquetas.rs`).
//!
//! H12, metade artista: o registo lê título/artista no momento do
//! registo — sem ficheiro real de música no repositório, os MP3 de
//! teste são construídos à mão (cabeçalho ID3v2.3 + dois quadros
//! MPEG válidos, que é o mínimo que a sonda da Symphonia exige para
//! aceitar o ficheiro).

use radio_core::ler_etiquetas;
use std::path::PathBuf;

/// Um quadro de texto ID3v2.3 (`TIT2`/`TPE1`): identificador,
/// tamanho, flags, byte de codificação e texto.
fn quadro_texto(id: &[u8; 4], codificacao: u8, texto: &[u8]) -> Vec<u8> {
    let mut quadro = Vec::new();
    quadro.extend_from_slice(id);
    let tamanho = (1 + texto.len()) as u32;
    quadro.extend_from_slice(&tamanho.to_be_bytes());
    quadro.extend_from_slice(&[0, 0]);
    quadro.push(codificacao);
    quadro.extend_from_slice(texto);
    quadro
}

/// MP3 mínimo com ID3v2.3: título e artista em Latin-1 (codificação
/// 0), seguido de dois quadros MPEG (128 kbps, 44,1 kHz — 417 bytes
/// cada; a sonda exige o segundo quadro para aceitar o primeiro).
fn mp3_com_id3_latin1(titulo: &[u8], artista: &[u8]) -> Vec<u8> {
    let mut etiquetas = Vec::new();
    etiquetas.extend(quadro_texto(b"TIT2", 0, titulo));
    etiquetas.extend(quadro_texto(b"TPE1", 0, artista));
    mp3_com_etiquetas(&etiquetas)
}

/// MP3 mínimo com as etiquetas ID3v2.3 dadas + dois quadros MPEG.
fn mp3_com_etiquetas(etiquetas: &[u8]) -> Vec<u8> {
    let mut mp3 = Vec::new();
    mp3.extend_from_slice(b"ID3");
    mp3.extend_from_slice(&[3, 0, 0]);
    let tamanho = etiquetas.len() as u32;
    mp3.extend_from_slice(&[
        ((tamanho >> 21) & 0x7f) as u8,
        ((tamanho >> 14) & 0x7f) as u8,
        ((tamanho >> 7) & 0x7f) as u8,
        (tamanho & 0x7f) as u8,
    ]);
    mp3.extend_from_slice(etiquetas);
    // Dois quadros MPEG: cabeçalho FF FB 90 00 + 413 bytes de
    // enchimento (a carga não é descodificada aqui, só sondada).
    for _ in 0..2 {
        mp3.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        mp3.extend(std::iter::repeat_n(0u8, 413));
    }
    mp3
}

/// Ficheiro temporário único para um teste (o nome do teste entra
/// no caminho para os testes correrem em paralelo sem se pisarem).
fn ficheiro_temp(nome: &str, conteudo: &[u8]) -> PathBuf {
    let caminho = std::env::temp_dir().join(format!(
        "radio-core-teste-etiquetas-{nome}-{}",
        std::process::id()
    ));
    std::fs::write(&caminho, conteudo).unwrap();
    caminho
}

/// H12: um MP3 com ID3v2 real dá título e artista. O texto vai em
/// Latin-1 (codificação 0) com o byte 0xFA para o "ú" — é o que a
/// codificação 0 significa; bytes UTF-8 com codificação 0 dariam
/// mojibake (e a culpa seria do ficheiro, não da leitura).
#[test]
fn ler_etiquetas_le_titulo_e_artista_de_mp3_com_id3() {
    let caminho = ficheiro_temp(
        "mp3-com-id3.mp3",
        &mp3_com_id3_latin1(b"M\xfasica de Teste", b"Artista de Teste"),
    );
    let etiquetas = ler_etiquetas(&caminho);
    assert_eq!(etiquetas.titulo.as_deref(), Some("Música de Teste"));
    assert_eq!(etiquetas.artista.as_deref(), Some("Artista de Teste"));
    assert!(etiquetas.tem_alguma());
    let _ = std::fs::remove_file(&caminho);
}

/// H12: etiquetas em UTF-16 (comum em MP3 reais) também se lêem.
#[test]
fn ler_etiquetas_le_id3_utf16() {
    let titulo_utf16: Vec<u8> = "Título UTF-16"
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let artista_utf16: Vec<u8> = "Artista UTF-16"
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let mut etiquetas = Vec::new();
    let mut titulo = vec![0xFF, 0xFE];
    titulo.extend_from_slice(&titulo_utf16);
    etiquetas.extend(quadro_texto(b"TIT2", 1, &titulo));
    let mut artista = vec![0xFF, 0xFE];
    artista.extend_from_slice(&artista_utf16);
    etiquetas.extend(quadro_texto(b"TPE1", 1, &artista));
    let caminho = ficheiro_temp("mp3-utf16.mp3", &mp3_com_etiquetas(&etiquetas));
    let lidas = ler_etiquetas(&caminho);
    assert_eq!(lidas.titulo.as_deref(), Some("Título UTF-16"));
    assert_eq!(lidas.artista.as_deref(), Some("Artista UTF-16"));
    let _ = std::fs::remove_file(&caminho);
}

/// H12: ficheiro sem ID3 (o WAV de teste do repositório) dá
/// etiquetas vazias — e o registo não pode depender disto.
#[test]
fn ler_etiquetas_devolve_vazias_sem_id3() {
    let wav = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/audio/musica-teste.wav");
    let etiquetas = ler_etiquetas(&wav);
    assert_eq!(etiquetas, radio_core::EtiquetasAudio::vazias());
    assert!(!etiquetas.tem_alguma());
}

/// H12: ficheiro em falta ou sem áudio dá etiquetas vazias, sem erro.
#[test]
fn ler_etiquetas_devolve_vazias_para_ficheiro_em_falta_ou_texto() {
    let em_falta = std::env::temp_dir().join("radio-core-teste-etiquetas-inexistente.mp3");
    let _ = std::fs::remove_file(&em_falta);
    assert_eq!(
        ler_etiquetas(&em_falta),
        radio_core::EtiquetasAudio::vazias()
    );
    let texto = ficheiro_temp("texto.mp3", b"isto nao e audio, so texto");
    assert_eq!(ler_etiquetas(&texto), radio_core::EtiquetasAudio::vazias());
    let _ = std::fs::remove_file(&texto);
}
