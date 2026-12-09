//! Testes do resolvedor (`radio-core/src/resolver.rs`) com um
//! `FileStore` em memória — sem disco real, sem rede.

use radio_core::map_parser::{parse_map_com_registro, MapItemKind};
use radio_core::{FileStore, FsFileStore, Pastas, RegistroCodigos, Resolucao, Resolver};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

struct FicheirosFalsos {
    pastas: HashMap<PathBuf, Vec<String>>,
}

impl FileStore for FicheirosFalsos {
    fn listar(&self, pasta: &Path) -> Vec<String> {
        let mut v = self.pastas.get(pasta).cloned().unwrap_or_default();
        v.sort();
        v
    }

    fn existe(&self, caminho: &Path) -> bool {
        let pasta = caminho.parent().unwrap_or(Path::new(""));
        let nome = caminho.file_name().unwrap_or_default().to_string_lossy();
        self.pastas
            .get(pasta)
            .map(|v| v.iter().any(|n| n == &nome))
            .unwrap_or(false)
    }
}

fn radio_teste() -> (Pastas, FicheirosFalsos, RegistroCodigos) {
    let base = PathBuf::from("/radio");
    let pastas = Pastas::nova(&base);
    let mut mapa: HashMap<PathBuf, Vec<String>> = HashMap::new();
    mapa.insert(
        base.join("Vinhetas"),
        vec!["vh-a.wav".into(), "vh-b.wav".into()],
    );
    mapa.insert(
        base.join("Vinhetas/Verao"),
        vec![
            "passagem1.mp3".into(),
            "passagem2.mp3".into(),
            "verao1.mp3".into(),
        ],
    );
    mapa.insert(
        base.join("Comerciais"),
        vec!["0055 - Cliente X.mp3".into(), "0023 - Cliente Y.mp3".into()],
    );
    mapa.insert(
        base.join("HoraCerta"),
        vec!["0600.mp3".into(), "0615.mp3".into()],
    );
    mapa.insert(base.join("Musicas"), vec!["1234 - Musica.mp3".into()]);
    mapa.insert(base.join("Trilhas"), vec!["01.mp3".into()]);
    mapa.insert(base.join("Textos"), vec!["02.txt".into(), "02.rtf".into()]);
    mapa.insert(base.join("Emergencia"), vec!["emergencia.wav".into()]);
    let json = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures/codigos-exemplo.json"),
    )
    .expect("ler codigos-exemplo.json");
    let registro = RegistroCodigos::carregar_de_json(&json).expect("registro de exemplo válido");
    (pastas, FicheirosFalsos { pastas: mapa }, registro)
}

fn resolver<'a>(
    pastas: &'a Pastas,
    registro: &'a RegistroCodigos,
    ficheiros: &'a dyn FileStore,
    semente: u64,
) -> Resolver<'a> {
    Resolver::novo(pastas, registro, ficheiros, semente)
}

#[test]
fn comercial_55_resolve_para_0055() {
    let (pastas, ficheiros, registro) = radio_teste();
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    let (mapa, erros) = parse_map_com_registro("06:00 55\n", &registro);
    assert!(erros.is_empty());
    let item = &mapa.entries[0].items[0];
    assert_eq!(
        r.resolver_item(&item.kind, 6, 0),
        Some(Resolucao::Audio(PathBuf::from(
            "/radio/Comerciais/0055 - Cliente X.mp3"
        )))
    );
}

#[test]
fn comercial_sem_ficheiro_resolve_para_nada() {
    let (pastas, ficheiros, registro) = radio_teste();
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    let (mapa, _) = parse_map_com_registro("06:00 99\n", &registro);
    assert_eq!(r.resolver_item(&mapa.entries[0].items[0].kind, 6, 0), None);
}

#[test]
fn vh_sorteia_de_forma_deterministica() {
    let (pastas, ficheiros, registro) = radio_teste();
    let mut r0 = resolver(&pastas, &registro, &ficheiros, 0);
    let mut r0_bis = resolver(&pastas, &registro, &ficheiros, 0);
    let mut r1 = resolver(&pastas, &registro, &ficheiros, 1);
    let vh = MapItemKind::Vinheta;
    let seq0 = vec![r0.resolver_item(&vh, 6, 0), r0.resolver_item(&vh, 6, 0)];
    let seq0_bis = vec![
        r0_bis.resolver_item(&vh, 6, 0),
        r0_bis.resolver_item(&vh, 6, 0),
    ];
    let seq1 = vec![r1.resolver_item(&vh, 6, 0), r1.resolver_item(&vh, 6, 0)];
    assert_eq!(
        seq0, seq0_bis,
        "a mesma semente tem de dar a mesma sequência"
    );
    assert_ne!(
        seq0, seq1,
        "sementes diferentes deviam sortear sequências diferentes (n=2)"
    );
}

#[test]
fn hc_resolve_pelo_horario_hhmm() {
    let (pastas, ficheiros, registro) = radio_teste();
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    assert_eq!(
        r.resolver_item(&MapItemKind::HoraCerta, 6, 0),
        Some(Resolucao::Audio(PathBuf::from("/radio/HoraCerta/0600.mp3")))
    );
    assert_eq!(
        r.resolver_item(&MapItemKind::HoraCerta, 6, 15),
        Some(Resolucao::Audio(PathBuf::from("/radio/HoraCerta/0615.mp3")))
    );
}

#[test]
fn codigo_personalizado_vhtvp1_e_ficheiro_exato() {
    let (pastas, ficheiros, registro) = radio_teste();
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    let (mapa, erros) = parse_map_com_registro("08:00 VHTVP1\n", &registro);
    assert!(erros.is_empty(), "VHTVP1 está no registro: {erros:?}");
    assert_eq!(
        r.resolver_item(&mapa.entries[0].items[0].kind, 8, 0),
        Some(Resolucao::Audio(PathBuf::from(
            "/radio/Vinhetas/Verao/passagem1.mp3"
        )))
    );
}

#[test]
fn codigo_personalizado_vhtv_sorteia_na_pasta() {
    let (pastas, ficheiros, registro) = radio_teste();
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    let (mapa, erros) = parse_map_com_registro("08:00 VHTV\n", &registro);
    assert!(erros.is_empty());
    let resolvido = r.resolver_item(&mapa.entries[0].items[0].kind, 8, 0);
    assert!(matches!(resolvido, Some(Resolucao::Audio(_))));
    if let Some(Resolucao::Audio(caminho)) = resolvido {
        assert!(caminho.starts_with("/radio/Vinhetas/Verao"));
    }
}

#[test]
fn texto_resolve_para_texto_e_nao_para_audio() {
    let (pastas, ficheiros, registro) = radio_teste();
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    assert_eq!(
        r.resolver_item(&MapItemKind::Texto("02".to_string()), 6, 0),
        // Ordem alfabética na pasta: "02.rtf" vem antes de "02.txt".
        Some(Resolucao::Texto(PathBuf::from("/radio/Textos/02.rtf")))
    );
}

#[test]
fn ficheiros_emergencia_listados() {
    let (pastas, ficheiros, registro) = radio_teste();
    let r = resolver(&pastas, &registro, &ficheiros, 0);
    assert_eq!(
        r.ficheiros_emergencia(),
        vec![PathBuf::from("/radio/Emergencia/emergencia.wav")]
    );
}

#[test]
fn fs_file_store_pasta_inexistente_devolve_vazio() {
    let store = FsFileStore;
    assert!(store
        .listar(Path::new("/pasta-que-nao-existe-12345"))
        .is_empty());
    assert!(!store.existe(Path::new("/pasta-que-nao-existe-12345/x.wav")));
}

/// AU-M8: o código `55` não casa com `00551 …` nem com `550 …` —
/// sem delimitador a seguir ao código, o spot errado ia ao ar.
#[test]
fn codigo_55_nao_casa_com_00551_nem_550() {
    let (pastas, mut ficheiros, registro) = radio_teste();
    ficheiros.pastas.insert(
        PathBuf::from("/radio/Comerciais"),
        vec![
            "00551 - Cliente Z.mp3".into(),
            "550 - Outro.mp3".into(),
            "0055 - Cliente X.mp3".into(),
        ],
    );
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    let (mapa, _) = parse_map_com_registro("06:00 55\n", &registro);
    assert_eq!(
        r.resolver_item(&mapa.entries[0].items[0].kind, 6, 0),
        Some(Resolucao::Audio(PathBuf::from(
            "/radio/Comerciais/0055 - Cliente X.mp3"
        )))
    );

    // Só com os dois ficheiros "parecidos", o 55 não resolve para nada.
    ficheiros.pastas.insert(
        PathBuf::from("/radio/Comerciais"),
        vec!["00551 - Cliente Z.mp3".into(), "550 - Outro.mp3".into()],
    );
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    assert_eq!(
        r.resolver_item(&mapa.entries[0].items[0].kind, 6, 0),
        None,
        "55 não pode casar com 00551 nem com 550"
    );
}

/// AU-B9: `MUS:` resolve com zeros à esquerda como os comerciais
/// (`MUS:234` → `0234 - …`, como o comercial `55` → `0055 - …`).
#[test]
fn mus_resolve_com_zeros_a_esquerda() {
    let (pastas, mut ficheiros, registro) = radio_teste();
    ficheiros.pastas.insert(
        PathBuf::from("/radio/Musicas"),
        vec!["0234 - Musica.mp3".into(), "12345 - Outra.mp3".into()],
    );
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    let (mapa, _) = parse_map_com_registro("06:00 MUS:234\n", &registro);
    assert_eq!(
        r.resolver_item(&mapa.entries[0].items[0].kind, 6, 0),
        Some(Resolucao::Audio(PathBuf::from(
            "/radio/Musicas/0234 - Musica.mp3"
        )))
    );
    // E 1234 não casa com 12345 (delimitador a seguir ao código).
    ficheiros.pastas.insert(
        PathBuf::from("/radio/Musicas"),
        vec!["12345 - Outra.mp3".into()],
    );
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    let (mapa, _) = parse_map_com_registro("06:00 MUS:1234\n", &registro);
    assert_eq!(r.resolver_item(&mapa.entries[0].items[0].kind, 6, 0), None);
}

/// AU-B9: `TEXTO:` só aceita `.txt`/`.rtf` — um `.mp3` na pasta de
/// textos não é texto ao vivo.
#[test]
fn texto_so_aceita_txt_e_rtf() {
    let (pastas, mut ficheiros, registro) = radio_teste();
    ficheiros.pastas.insert(
        PathBuf::from("/radio/Textos"),
        vec!["02.mp3".into(), "02.txt".into()],
    );
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    let (mapa, _) = parse_map_com_registro("06:00 TEXTO:02\n", &registro);
    assert_eq!(
        r.resolver_item(&mapa.entries[0].items[0].kind, 6, 0),
        Some(Resolucao::Texto(PathBuf::from("/radio/Textos/02.txt")))
    );
    // Só com o .mp3, não há texto.
    ficheiros
        .pastas
        .insert(PathBuf::from("/radio/Textos"), vec!["02.mp3".into()]);
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    assert_eq!(r.resolver_item(&mapa.entries[0].items[0].kind, 6, 0), None);
    // O .rtf vale como texto.
    ficheiros
        .pastas
        .insert(PathBuf::from("/radio/Textos"), vec!["02.rtf".into()]);
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    assert_eq!(
        r.resolver_item(&mapa.entries[0].items[0].kind, 6, 0),
        Some(Resolucao::Texto(PathBuf::from("/radio/Textos/02.rtf")))
    );
}

/// AU-B5: se o acervo usa `Musicas_FM`, o mapa encontra as músicas —
/// a pasta alternativa é tentada quando a registada não tem o ficheiro.
#[test]
fn musicas_fm_e_alternativa_de_musicas() {
    let (pastas, mut ficheiros, registro) = radio_teste();
    ficheiros
        .pastas
        .insert(PathBuf::from("/radio/Musicas"), vec![]);
    ficheiros.pastas.insert(
        PathBuf::from("/radio/Musicas_FM"),
        vec!["0234 - Musica FM.mp3".into()],
    );
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    let (mapa, _) = parse_map_com_registro("06:00 MUS:234\n", &registro);
    assert_eq!(
        r.resolver_item(&mapa.entries[0].items[0].kind, 6, 0),
        Some(Resolucao::Audio(PathBuf::from(
            "/radio/Musicas_FM/0234 - Musica FM.mp3"
        )))
    );
}

/// AU-A9: os caminhos do `pastas.json` valem no resolvedor; os tipos
/// que o ficheiro não traz ficam com o nome fixo (fallback).
#[test]
fn pastas_json_muda_os_caminhos_com_fallback_para_nomes_fixos() {
    let json = r#"[
        {"codigo": "COM", "nome": "Comerciais", "caminho": "/radio/Acervo/Spots", "tipo": "comercial"},
        {"codigo": "MUS_FM", "nome": "Músicas FM", "caminho": "Musicas_FM", "tipo": "musica"}
    ]"#;
    let pastas = Pastas::de_json("/radio", json).expect("pastas.json válido");
    assert_eq!(pastas.comerciais, PathBuf::from("/radio/Acervo/Spots"));
    assert_eq!(pastas.musicas, PathBuf::from("/radio/Musicas_FM"));
    // Tipo em falta no ficheiro → nome fixo.
    assert_eq!(pastas.vinhetas, PathBuf::from("/radio/Vinhetas"));
    assert_eq!(pastas.textos, PathBuf::from("/radio/Textos"));

    // O resolvedor usa mesmo o caminho do pastas.json.
    let (_, _, registro) = radio_teste();
    let mut ficheiros = FicheirosFalsos {
        pastas: HashMap::new(),
    };
    ficheiros.pastas.insert(
        PathBuf::from("/radio/Acervo/Spots"),
        vec!["0055 - Cliente X.mp3".into()],
    );
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    let (mapa, _) = parse_map_com_registro("06:00 55\n", &registro);
    assert_eq!(
        r.resolver_item(&mapa.entries[0].items[0].kind, 6, 0),
        Some(Resolucao::Audio(PathBuf::from(
            "/radio/Acervo/Spots/0055 - Cliente X.mp3"
        )))
    );
}

/// Grade sequencial: a próxima música avança por ordem alfabética,
/// em ciclo — não repete sempre o primeiro ficheiro.
#[test]
fn sequencial_avanca_por_ordem_alfabetica_em_ciclo() {
    let (pastas, ficheiros, registro) = radio_teste();
    let mut r = resolver(&pastas, &registro, &ficheiros, 0);
    // A pasta Musicas de teste só tem um ficheiro; usar Vinhetas (2).
    let pasta = PathBuf::from("/radio/Vinhetas");
    let a = r.proxima_musica_sequencial(&pasta);
    let b = r.proxima_musica_sequencial(&pasta);
    let c = r.proxima_musica_sequencial(&pasta);
    assert_eq!(a, Some(PathBuf::from("/radio/Vinhetas/vh-a.wav")));
    assert_eq!(b, Some(PathBuf::from("/radio/Vinhetas/vh-b.wav")));
    assert_eq!(c, Some(PathBuf::from("/radio/Vinhetas/vh-a.wav")));
}
