//! Testes do relatório de auditoria agregado por ficheiro
//! (`relatorio.rs`) — sem disco real, sem rede.

use radio_core::{
    relatorio_auditoria, relatorio_auditoria_csv, PlayLog, PlayLogEntry, QueueOrigin, Track,
};

fn entrada(
    started_at: &str,
    codigo: Option<&str>,
    titulo: &str,
    artista: &str,
    tipo: &str,
    aired: bool,
) -> PlayLogEntry {
    PlayLogEntry {
        started_at: started_at.to_string(),
        ended_at: None,
        track_code: codigo.map(|c| c.to_string()),
        title_snapshot: titulo.to_string(),
        artist_snapshot: artista.to_string(),
        sha256_snapshot: None,
        item_type: tipo.to_string(),
        origin: QueueOrigin::Programado,
        operator: "operador".to_string(),
        aired,
        cut_reason: None,
    }
}

fn cadastrada(codigo: &str, ficheiro: &str, titulo: &str, artista: &str) -> Track {
    let mut faixa = Track::new(format!("id-{codigo}"), ficheiro);
    faixa.code = Some(codigo.to_string());
    faixa.title = Some(titulo.to_string());
    faixa.artist = Some(artista.to_string());
    faixa
}

fn log_exemplo() -> (PlayLog, Vec<Track>) {
    let mut log = PlayLog::new();
    log.push(entrada(
        "2026-12-08T06:00:00-03:00",
        Some("55"),
        "Música A",
        "Artista A",
        "musica",
        true,
    ));
    log.push(entrada(
        "2026-12-08T06:05:00-03:00",
        Some("23"),
        "Spot B",
        "Anunciante B",
        "comercial",
        true,
    ));
    log.push(entrada(
        "2026-12-08T07:00:00-03:00",
        Some("55"),
        "Música A",
        "Artista A",
        "musica",
        true,
    ));
    // Não foi ao ar: não conta.
    log.push(entrada(
        "2026-12-08T07:30:00-03:00",
        Some("55"),
        "Música A",
        "Artista A",
        "musica",
        false,
    ));
    log.push(entrada(
        "2026-12-08T08:00:00-03:00",
        Some("55"),
        "Música A",
        "Artista A",
        "musica",
        true,
    ));
    let cadastro = vec![
        cadastrada("55", "musica-a.mp3", "Música A", "Artista A"),
        cadastrada("23", "spot-b.mp3", "Spot B", "Anunciante B"),
    ];
    (log, cadastro)
}

#[test]
fn agrega_conta_veiculacoes_certas_por_ficheiro() {
    let (log, cadastro) = log_exemplo();
    let linhas = relatorio_auditoria(&log, &cadastro);
    assert_eq!(linhas.len(), 2);

    let musica = &linhas[0];
    assert_eq!(musica.ficheiro, "musica-a.mp3");
    assert_eq!(musica.titulo, "Música A");
    assert_eq!(musica.artista, "Artista A");
    assert_eq!(musica.codigo.as_deref(), Some("55"));
    assert_eq!(musica.veiculacoes, 3);

    let spot = &linhas[1];
    assert_eq!(spot.ficheiro, "spot-b.mp3");
    assert_eq!(spot.codigo.as_deref(), Some("23"));
    assert_eq!(spot.veiculacoes, 1);
}

#[test]
fn primeira_ultima_e_horarios_corretos() {
    let (log, cadastro) = log_exemplo();
    let linhas = relatorio_auditoria(&log, &cadastro);
    let musica = &linhas[0];
    assert_eq!(musica.primeira_veiculacao, "2026-12-08T06:00:00-03:00");
    assert_eq!(musica.ultima_veiculacao, "2026-12-08T08:00:00-03:00");
    assert_eq!(
        musica.horarios,
        vec![
            "2026-12-08T06:00:00-03:00",
            "2026-12-08T07:00:00-03:00",
            "2026-12-08T08:00:00-03:00",
        ]
    );
}

#[test]
fn sem_cadastro_usa_titulo_do_log_e_ficheiro_vazio() {
    let mut log = PlayLog::new();
    log.push(entrada(
        "2026-12-08T09:00:00-03:00",
        None,
        "Vinheta solta",
        "Emissora",
        "vinheta",
        true,
    ));
    let linhas = relatorio_auditoria(&log, &[]);
    assert_eq!(linhas.len(), 1);
    assert_eq!(linhas[0].ficheiro, "");
    assert_eq!(linhas[0].titulo, "Vinheta solta");
    assert_eq!(linhas[0].artista, "Emissora");
    assert_eq!(linhas[0].codigo, None);
    assert_eq!(linhas[0].veiculacoes, 1);
}

#[test]
fn entradas_que_nao_foram_ao_ar_nao_entram() {
    let mut log = PlayLog::new();
    log.push(entrada(
        "2026-12-08T09:00:00-03:00",
        Some("55"),
        "Música A",
        "Artista A",
        "musica",
        false,
    ));
    assert!(relatorio_auditoria(&log, &[]).is_empty());
    assert_eq!(
        relatorio_auditoria_csv(&log, &[]),
        "ficheiro,titulo,artista,codigo,veiculacoes,primeira_veiculacao,ultima_veiculacao,horarios\n"
    );
}

#[test]
fn csv_agregado_tem_colunas_e_horarios_separados_por_ponto_e_virgula() {
    let (log, cadastro) = log_exemplo();
    let csv = relatorio_auditoria_csv(&log, &cadastro);
    let mut linhas = csv.lines();
    assert_eq!(
        linhas.next().unwrap(),
        "ficheiro,titulo,artista,codigo,veiculacoes,primeira_veiculacao,ultima_veiculacao,horarios"
    );
    let primeira = linhas.next().unwrap();
    assert!(primeira.starts_with("musica-a.mp3,Música A,Artista A,55,3,"));
    assert!(primeira
        .contains("2026-12-08T06:00:00-03:00;2026-12-08T07:00:00-03:00;2026-12-08T08:00:00-03:00"));
    let segunda = linhas.next().unwrap();
    assert!(segunda.starts_with("spot-b.mp3,Spot B,Anunciante B,23,1,"));
    assert!(linhas.next().is_none());
}

/// AU-M27: a duração do relatório de músicas é a **executada** (fim −
/// início do log), não a duração do ficheiro no cadastro — um item
/// cortado a meio conta o tempo que foi mesmo ao ar.
#[test]
fn duracao_da_musica_vem_do_log_e_nao_do_cadastro() {
    use radio_core::{relatorio_musicas, relatorio_spots};
    let mut log = PlayLog::new();
    // Música das 06:00:00 às 06:02:30 (150 s executados); o ficheiro
    // no cadastro dura 200 s.
    let mut e = entrada(
        "2026-12-08T06:00:00-03:00",
        Some("55"),
        "Música A",
        "Artista A",
        "musica",
        true,
    );
    e.ended_at = Some("2026-12-08T06:02:30-03:00".to_string());
    log.push(e);
    // Spot das 07:00:00 às 07:00:30 (30 s); o cadastro diz 45 s.
    let mut e = entrada(
        "2026-12-08T07:00:00-03:00",
        Some("23"),
        "Spot B",
        "Anunciante B",
        "comercial",
        true,
    );
    e.ended_at = Some("2026-12-08T07:00:30-03:00".to_string());
    log.push(e);
    let mut cadastro = vec![
        cadastrada("55", "musica-a.mp3", "Música A", "Artista A"),
        cadastrada("23", "spot-b.mp3", "Spot B", "Anunciante B"),
    ];
    cadastro[0].duration_ms = Some(200_000);
    cadastro[1].duration_ms = Some(45_000);

    let musicas = relatorio_musicas(&log, &cadastro);
    assert_eq!(musicas.len(), 1);
    assert_eq!(
        musicas[0].duracao_ms,
        Some(150_000),
        "a duração executada (150 s) vale, não a do ficheiro (200 s)"
    );
    let spots = relatorio_spots(&log, &cadastro);
    assert_eq!(spots.len(), 1);
    assert_eq!(
        spots[0].duracao_ms,
        Some(30_000),
        "o spot executado (30 s) vale, não o do ficheiro (45 s)"
    );
}

/// AU-M27: sem fim registado no log, vale a duração do cadastro; sem
/// cadastro nem fim, a duração fica vazia (não inventada).
#[test]
fn sem_fim_no_log_usa_a_duracao_do_cadastro() {
    use radio_core::relatorio_musicas;
    let mut log = PlayLog::new();
    // Sem ended_at, com cadastro de 200 s.
    log.push(entrada(
        "2026-12-08T06:00:00-03:00",
        Some("55"),
        "Música A",
        "Artista A",
        "musica",
        true,
    ));
    // Sem ended_at e sem cadastro.
    log.push(entrada(
        "2026-12-08T07:00:00-03:00",
        Some("99"),
        "Música sem cadastro",
        "Artista X",
        "musica",
        true,
    ));
    let mut cadastro = vec![cadastrada("55", "musica-a.mp3", "Música A", "Artista A")];
    cadastro[0].duration_ms = Some(200_000);

    let musicas = relatorio_musicas(&log, &cadastro);
    assert_eq!(musicas.len(), 2);
    assert_eq!(musicas[0].duracao_ms, Some(200_000));
    assert_eq!(
        musicas[1].duracao_ms, None,
        "sem fim no log e sem cadastro, a duração fica vazia"
    );
}
