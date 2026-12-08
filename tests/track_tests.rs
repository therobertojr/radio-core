//! Testes de hashes e de cadastro de faixas (`track`).
//!
//! Os valores esperados são os hashes conhecidos de `""` e de `"abc"`
//! (vetores de teste públicos dos algoritmos SHA-256 e MD5).

use radio_core::track::{compute_md5, compute_sha256, hash_file, Track};

#[test]
fn sha256_e_md5_de_bytes_conhecidos() {
    // SHA-256("") e MD5("") — vetores conhecidos.
    assert_eq!(
        compute_sha256(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(compute_md5(b""), "d41d8cd98f00b204e9800998ecf8427e");

    // SHA-256("abc") e MD5("abc") — vetores conhecidos.
    assert_eq!(
        compute_sha256(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(compute_md5(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
}

#[test]
fn hash_file_confere_com_hash_de_bytes() {
    let path = std::env::temp_dir().join("radio-core-teste-hash-abc.txt");
    std::fs::write(&path, b"abc").unwrap();
    let (sha, md5) = hash_file(&path).unwrap();
    assert_eq!(sha, compute_sha256(b"abc"));
    assert_eq!(md5, compute_md5(b"abc"));
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn hash_file_de_ficheiro_inexistente_da_erro() {
    let resultado = hash_file("/caminho/que/nao/existe/ficheiro.mp3");
    assert!(resultado.is_err());
}

#[test]
fn track_novo_usa_o_nome_do_ficheiro() {
    let track = Track::new("t1", "/tmp/Musicas/0055 - Cliente X.mp3");
    assert_eq!(track.filename, "0055 - Cliente X.mp3");
    assert_eq!(track.path, "/tmp/Musicas/0055 - Cliente X.mp3");
    assert_eq!(track.code, None);
    assert_eq!(track.title, None);
    assert_eq!(track.sha256, None);
    assert_eq!(track.md5, None);
}

#[test]
fn track_serializa_para_json_e_volta() {
    let mut track = Track::new("t1", "Musicas/musica.mp3");
    track.title = Some("Exemplo".into());
    track.artist = Some("Artista Exemplo".into());
    track.sha256 = Some(compute_sha256(b"abc"));

    let json = serde_json::to_string(&track).unwrap();
    let lida: Track = serde_json::from_str(&json).unwrap();
    assert_eq!(track, lida);
}
