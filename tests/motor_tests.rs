//! Testes do ring buffer (`radio-core/src/ring.rs`), do gravador
//! (`recorder.rs`) e dos relatórios (`relatorio.rs` + `PlayLog::from_csv`).

use radio_core::{
    relatorio_ecad_csv, relatorio_musicas, relatorio_spots, ConfigGravacao, Gravador, PlayLog,
    PlayLogEntry, QueueOrigin, RelogioSistema, RingBuffer, Track,
};
use std::path::PathBuf;

// ── Ring buffer ────────────────────────────────────────────────────

#[test]
fn ring_empurrar_e_drenar() {
    let ring = RingBuffer::novo(1024);
    let entrada: Vec<f32> = (0..100).map(|i| i as f32).collect();
    assert_eq!(ring.empurrar(&entrada), 100);
    assert_eq!(ring.disponiveis(), 100);
    let mut saida = vec![0.0f32; 100];
    assert_eq!(ring.drenar(&mut saida), 100);
    assert_eq!(saida, entrada);
    assert!(ring.vazio());
}

#[test]
fn ring_drenar_vazio_devolve_silencio() {
    let ring = RingBuffer::novo(1024);
    let mut saida = vec![9.9f32; 10];
    assert_eq!(ring.drenar(&mut saida), 0);
    assert!(saida.iter().all(|s| *s == 0.0));
}

#[test]
fn ring_volta_ao_inicio_sem_perder_amostras() {
    let ring = RingBuffer::novo(16);
    let mut total_lido: Vec<f32> = Vec::new();
    for bloco in 0..10 {
        let entrada: Vec<f32> = (0..8).map(|i| (bloco * 8 + i) as f32).collect();
        assert_eq!(ring.empurrar(&entrada), 8);
        let mut saida = vec![0.0f32; 8];
        assert_eq!(ring.drenar(&mut saida), 8);
        total_lido.extend(saida);
    }
    let esperado: Vec<f32> = (0..80).map(|i| i as f32).collect();
    assert_eq!(total_lido, esperado);
}

#[test]
fn ring_cheio_rejeita_o_excesso() {
    let ring = RingBuffer::novo(1024); // capacidade mínima: 1024 amostras
    let entrada = vec![1.0f32; 2000];
    assert_eq!(ring.empurrar(&entrada), 1024);
    assert_eq!(ring.livre(), 0);
}

// ── Gravador ───────────────────────────────────────────────────────

fn pasta_teste(nome: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(nome);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("criar pasta de teste");
    dir
}

#[test]
fn gravador_escreve_wav_valido_com_sha256() {
    let dir = pasta_teste("radio_core_teste_gravador");
    let mut gravador = Gravador::novo(
        ConfigGravacao {
            sample_rate: 8000,
            channels: 1,
            corte_ms: 60_000,
            pasta: dir.clone(),
            fonte: "mix".to_string(),
        },
        Box::new(RelogioSistema::com_deslocamento(0)),
    );
    // 1 s de tom a 8000 Hz, mono.
    let amostras: Vec<f32> = (0..8000).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
    assert!(gravador.escrever(&amostras, 0).expect("escrever").is_none());
    let segmento = gravador
        .fechar(1000)
        .expect("fechar")
        .expect("um segmento fechado");
    assert!(segmento.caminho.exists());
    assert!(segmento.caminho.to_string_lossy().ends_with(".wav"));
    assert_eq!(segmento.duracao_ms, 1000);
    assert_eq!(segmento.sha256.len(), 64);
    // O SHA-256 registado tem de ser o do ficheiro.
    let (sha, _) = radio_core::hash_file(&segmento.caminho).expect("hash do ficheiro");
    assert_eq!(segmento.sha256, sha);
    // Cabeçalho WAV válido.
    let bytes = std::fs::read(&segmento.caminho).expect("ler o wav");
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
    assert_eq!(bytes.len(), 44 + 8000 * 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn gravador_corta_no_intervalo_configurado() {
    let dir = pasta_teste("radio_core_teste_gravador_corte");
    let mut gravador = Gravador::novo(
        ConfigGravacao {
            sample_rate: 8000,
            channels: 1,
            corte_ms: 1000,
            pasta: dir.clone(),
            fonte: "mix".to_string(),
        },
        Box::new(RelogioSistema::com_deslocamento(0)),
    );
    let amostras = vec![0.25f32; 8000]; // 1 s
    let fechado = gravador.escrever(&amostras, 0).expect("escrever 1 s");
    assert!(fechado.is_some(), "ao fim de 1 s o segmento tem de fechar");
    let primeiro = fechado.unwrap();
    assert_eq!(primeiro.duracao_ms, 0); // `agora_ms` ainda é 0 neste teste
    assert!(gravador.a_gravar(), "um novo segmento abre logo a seguir");
    let segundo = gravador
        .fechar(2500)
        .expect("fechar")
        .expect("segundo segmento");
    assert_ne!(primeiro.caminho, segundo.caminho);
    assert_eq!(segundo.duracao_ms, 2500);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nome_ficheiro_gravacao_formato_do_guia() {
    assert_eq!(
        radio_core::nome_ficheiro_gravacao("2026-12-08T06:00:00-03:00", "mix"),
        "2026-12-08_06-00-00_mix.wav"
    );
}

// ── Relatórios ─────────────────────────────────────────────────────

fn entrada(
    item_type: &str,
    codigo: Option<&str>,
    titulo: &str,
    aired: bool,
    sha: Option<&str>,
) -> PlayLogEntry {
    PlayLogEntry {
        started_at: "2026-12-08T06:05:00-03:00".to_string(),
        ended_at: Some("2026-12-08T06:08:00-03:00".to_string()),
        track_code: codigo.map(|c| c.to_string()),
        title_snapshot: titulo.to_string(),
        artist_snapshot: "Artista Teste".to_string(),
        sha256_snapshot: sha.map(|s| s.to_string()),
        item_type: item_type.to_string(),
        origin: QueueOrigin::Programado,
        operator: "operador".to_string(),
        aired,
        cut_reason: None,
    }
}

fn log_teste() -> PlayLog {
    let mut log = PlayLog::new();
    log.push(entrada(
        "musica",
        Some("1234"),
        "Música Teste",
        true,
        Some("aaa"),
    ));
    log.push(entrada(
        "comercial",
        Some("55"),
        "Spot 55",
        true,
        Some("bbb"),
    ));
    log.push(entrada("vinheta", None, "Vinheta", true, None));
    let mut saltado = entrada("comercial", Some("99"), "Spot 99", false, None);
    saltado.cut_reason = Some("ficheiro em falta".to_string());
    log.push(saltado);
    log
}

fn cadastro_teste() -> Vec<Track> {
    let mut musica = Track::new("t1", "/radio/Musicas/1234 - Musica.mp3");
    musica.code = Some("1234".to_string());
    musica.title = Some("Música Teste".to_string());
    musica.artist = Some("Artista Teste".to_string());
    musica.duration_ms = Some(180_000);
    musica.sha256 = Some("aaa".to_string());
    let mut spot = Track::new("t2", "/radio/Comerciais/0055 - Cliente X.mp3");
    spot.code = Some("55".to_string());
    spot.title = Some("Spot 55".to_string());
    spot.duration_ms = Some(30_000);
    spot.sha256 = Some("ccc".to_string()); // diferente do log ("bbb")
    vec![musica, spot]
}

#[test]
fn relatorio_musicas_so_conta_o_que_foi_ao_ar() {
    let linhas = relatorio_musicas(&log_teste(), &cadastro_teste());
    assert_eq!(linhas.len(), 1);
    assert_eq!(linhas[0].titulo, "Música Teste");
    assert_eq!(linhas[0].artista, "Artista Teste");
    assert_eq!(linhas[0].duracao_ms, Some(180_000));
    assert!(linhas[0].divergencia.is_none());
}

#[test]
fn relatorio_spots_assinala_sha_diferente() {
    let linhas = relatorio_spots(&log_teste(), &cadastro_teste());
    assert_eq!(linhas.len(), 1, "o spot saltado não entra");
    assert_eq!(linhas[0].codigo.as_deref(), Some("55"));
    assert!(
        linhas[0]
            .divergencia
            .as_deref()
            .unwrap_or("")
            .contains("ficheiro alterado desde o cadastro"),
        "o SHA do log (bbb) difere do cadastro (ccc)"
    );
}

#[test]
fn relatorio_ecad_csv_tem_cabecalho_e_linha() {
    let csv = relatorio_ecad_csv(&log_teste(), &cadastro_teste());
    let linhas: Vec<&str> = csv.lines().collect();
    assert_eq!(linhas.len(), 2);
    assert!(linhas[0].starts_with("started_at,codigo,titulo,artista"));
    assert!(linhas[1].contains("Música Teste"));
}

#[test]
fn log_csv_ida_e_volta() {
    let log = log_teste();
    let csv = log.to_csv();
    let lido = PlayLog::from_csv(&csv).expect("ler o CSV de volta");
    assert_eq!(lido.len(), log.len());
    assert_eq!(lido.entries[0], log.entries[0]);
    assert!(!lido.entries[3].aired);
    assert_eq!(
        lido.entries[3].cut_reason.as_deref(),
        Some("ficheiro em falta")
    );
}
