//! Testes do registro de ficheiros (`registro_ficheiros.rs`) e da
//! verificação de validade no resolvedor — sem disco real, sem rede.

use radio_core::map_parser::{parse_map_com_registro, MapItemKind};
use radio_core::{
    chave_codigo, epoch_de_iso8601, iso8601_de_epoch, mesmo_caminho, validar_codigo_arquivo,
    EtiquetasAudio, FicheiroRegistado, FileStore, Pastas, RegistroCodigos, RegistroFicheiros,
    Resolver, TipoFicheiro,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// "Agora" fixo para os testes: 2026-12-08T12:00:00-03:00.
const AGORA: u64 = 1_796_742_000; // 2026-12-08T15:00:00Z

fn registado(
    ficheiro: &str,
    tipo: TipoFicheiro,
    codigo: Option<&str>,
    valido_de: Option<u64>,
    valido_ate: Option<u64>,
) -> FicheiroRegistado {
    FicheiroRegistado::novo(
        ficheiro,
        tipo,
        codigo,
        None,
        None,
        Some(30_000),
        AGORA,
        valido_de,
        valido_ate,
    )
    .expect("registo de teste válido")
}

#[test]
fn iso8601_ida_e_volta() {
    let texto = iso8601_de_epoch(AGORA, -180);
    assert_eq!(texto, "2026-12-08T12:00:00-03:00");
    assert_eq!(epoch_de_iso8601(&texto, -180), Some(AGORA));
    assert_eq!(epoch_de_iso8601("2026-12-08T15:00:00Z", -180), Some(AGORA));
    // Sem fuso, lê-se como hora da emissora (-03:00).
    assert_eq!(epoch_de_iso8601("2026-12-08T12:00", -180), Some(AGORA));
    assert_eq!(epoch_de_iso8601("não-é-data", -180), None);
    assert_eq!(epoch_de_iso8601("2026-13-40T25:00", -180), None);
}

#[test]
fn codigo_arquivo_aceita_numerico_e_rejeita_reservado() {
    assert_eq!(validar_codigo_arquivo("55").unwrap(), "55");
    assert_eq!(validar_codigo_arquivo("0055").unwrap(), "55");
    assert_eq!(validar_codigo_arquivo("vh1").unwrap(), "VH1");
    assert!(validar_codigo_arquivo("VH").is_err());
    assert!(validar_codigo_arquivo("TEMP").is_err());
    assert!(validar_codigo_arquivo("").is_err());
    assert!(validar_codigo_arquivo("CODIGOMUITOLONGO").is_err());
    assert!(validar_codigo_arquivo("A-B").is_err());
    assert_eq!(chave_codigo("0055"), "55");
    assert_eq!(chave_codigo("0000"), "0");
}

#[test]
fn sem_validade_veicula_sempre_e_com_validade_so_dentro_do_intervalo() {
    let sem = registado(
        "/radio/Comerciais/0055.mp3",
        TipoFicheiro::Comercial,
        Some("55"),
        None,
        None,
    );
    assert!(sem.esta_valido(0));
    assert!(sem.esta_valido(AGORA));
    assert!(sem.esta_valido(u64::MAX - 1));
    assert_eq!(
        sem.descricao_validade(),
        "Sem validade — veicula desde o registo"
    );

    let com = registado(
        "/radio/Comerciais/0055.mp3",
        TipoFicheiro::Comercial,
        Some("55"),
        Some(AGORA - 3_600),
        Some(AGORA + 3_600),
    );
    assert!(com.esta_valido(AGORA - 3_600)); // limite incluído
    assert!(com.esta_valido(AGORA + 3_600)); // limite incluído
    assert!(!com.esta_valido(AGORA - 3_601));
    assert!(!com.esta_valido(AGORA + 3_601));
    assert!(com
        .descricao_validade()
        .starts_with("Válido de 2026-12-08T11:00:00-03:00"));

    let futuro = registado(
        "/radio/Comerciais/0055.mp3",
        TipoFicheiro::Comercial,
        Some("55"),
        Some(AGORA + 60),
        None,
    );
    assert!(!futuro.esta_valido(AGORA));
    assert!(futuro.esta_valido(AGORA + 60));
}

#[test]
fn validade_fim_antes_do_inicio_e_rejeitada() {
    let erro = FicheiroRegistado::novo(
        "/radio/Comerciais/0055.mp3",
        TipoFicheiro::Comercial,
        Some("55"),
        None,
        None,
        None,
        AGORA,
        Some(AGORA + 100),
        Some(AGORA),
    )
    .unwrap_err();
    assert!(erro.contains("antes de começar"), "{erro}");
}

#[test]
fn codigo_duplicado_noutro_ficheiro_e_recusado_e_mesmo_ficheiro_actualiza() {
    let mut registro = RegistroFicheiros::novo();
    // Comerciais partilham o código (rodízio de spots do cliente).
    registro
        .adicionar(registado(
            "/radio/Comerciais/0055 - A.mp3",
            TipoFicheiro::Comercial,
            Some("55"),
            None,
            None,
        ))
        .unwrap();
    registro
        .adicionar(registado(
            "/radio/Comerciais/0055 - B.mp3",
            TipoFicheiro::Comercial,
            Some("0055"),
            None,
            None,
        ))
        .unwrap();
    assert_eq!(registro.por_codigo("55").len(), 2, "rodízio de comerciais");
    // Mas uma vinheta não pode roubar o código de um comercial…
    let erro = registro
        .adicionar(registado(
            "/radio/Vinhetas/vh-55.wav",
            TipoFicheiro::Vinheta,
            Some("55"),
            None,
            None,
        ))
        .unwrap_err();
    assert!(erro.contains("já pertence a outro ficheiro"), "{erro}");
    // …nem duas vinhetas podem partilhar um código.
    let mut registro2 = RegistroFicheiros::novo();
    registro2
        .adicionar(registado(
            "/radio/Vinhetas/vh-a.wav",
            TipoFicheiro::Vinheta,
            Some("VHA"),
            None,
            None,
        ))
        .unwrap();
    let erro = registro2
        .adicionar(registado(
            "/radio/Vinhetas/vh-b.wav",
            TipoFicheiro::Vinheta,
            Some("VHA"),
            None,
            None,
        ))
        .unwrap_err();
    assert!(erro.contains("já pertence a outro ficheiro"), "{erro}");
    // O mesmo ficheiro pode ser registado outra vez (actualiza).
    registro
        .adicionar(registado(
            "/radio/Comerciais/0055 - A.mp3",
            TipoFicheiro::Comercial,
            Some("55"),
            Some(AGORA),
            Some(AGORA + 86_400),
        ))
        .unwrap();
    assert_eq!(registro.ficheiros.len(), 2, "a actualização não duplicou");
    // Só o 55 está ocupado (o VHA não é numérico): o primeiro
    // código livre da faixa 0001–9999 é o 1.
    assert_eq!(registro.proximo_codigo_numerico(), "1");
}

#[test]
fn sidecar_antigo_le_sem_tipo_nem_validade_e_sidecar_novo_le_tudo() {
    let antigo = r#"{
  "ficheiro": "0055 - Cliente X.mp3",
  "origem": "/origem/0055.mp3",
  "sha256": "abc",
  "md5": "def",
  "duracao_ms": 30000,
  "tamanho_bytes": 123,
  "registado_em": "2026-12-01T09:00:00-03:00",
  "codigo": null
}"#;
    let f =
        FicheiroRegistado::a_partir_de_sidecar(antigo, "/radio/Comerciais/0055 - Cliente X.mp3")
            .unwrap();
    assert_eq!(f.tipo, TipoFicheiro::Comercial, "tipo inferido da pasta");
    assert_eq!(f.codigo, None);
    assert!(f.esta_valido(AGORA), "sem validade, veicula sempre");
    assert_eq!(f.duracao_ms, Some(30_000));

    let novo = r#"{
  "ficheiro": "0055 - Cliente X.mp3",
  "origem": "/origem/0055.mp3",
  "sha256": "abc",
  "md5": "def",
  "duracao_ms": 30000,
  "tamanho_bytes": 123,
  "registado_em": "2026-12-01T09:00:00-03:00",
  "codigo": "55",
  "tipo": "comercial",
  "valido_de": "2026-12-01T00:00:00-03:00",
  "valido_ate": "2026-12-31T23:59:00-03:00"
}"#;
    let f = FicheiroRegistado::a_partir_de_sidecar(novo, "/radio/Comerciais/0055 - Cliente X.mp3")
        .unwrap();
    assert_eq!(f.codigo.as_deref(), Some("55"));
    assert!(f.esta_valido(AGORA));
    assert!(!f.esta_valido(epoch_de_iso8601("2027-01-01T00:00:00-03:00", -180).unwrap()));
}

#[test]
fn json_com_codigo_duplicado_e_rejeitado_ao_carregar() {
    let json = r#"{"versao": 1, "ficheiros": [
      {"ficheiro": "/a/vh-a.wav", "nome": "vh-a.wav", "tipo": "vinheta", "codigo": "VHA", "registado_em": 1},
      {"ficheiro": "/b/vh-b.wav", "nome": "vh-b.wav", "tipo": "vinheta", "codigo": "VHA", "registado_em": 1}
    ]}"#;
    let erro = RegistroFicheiros::carregar_de_json(json).unwrap_err();
    assert!(erro.contains("mais do que um ficheiro"), "{erro}");
    // Comerciais com o mesmo código são válidos (rodízio).
    let json = r#"{"versao": 1, "ficheiros": [
      {"ficheiro": "/a/0055.mp3", "nome": "0055.mp3", "tipo": "comercial", "codigo": "55", "registado_em": 1},
      {"ficheiro": "/b/0055.mp3", "nome": "0055.mp3", "tipo": "comercial", "codigo": "0055", "registado_em": 1}
    ]}"#;
    assert!(RegistroFicheiros::carregar_de_json(json).is_ok());
}

// ─── Validade no resolvedor ────────────────────────────────────────────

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

fn cenario() -> (Pastas, FicheirosFalsos, RegistroCodigos) {
    let base = PathBuf::from("/radio");
    let pastas = Pastas::nova(&base);
    let mut mapa: HashMap<PathBuf, Vec<String>> = HashMap::new();
    mapa.insert(
        base.join("Comerciais"),
        vec![
            "0055 - Cliente A.mp3".into(),
            "0055 - Cliente B.mp3".into(),
            "0023 - Cliente Y.mp3".into(),
        ],
    );
    mapa.insert(base.join("Vinhetas"), vec!["vh-a.wav".into()]);
    (
        pastas,
        FicheirosFalsos { pastas: mapa },
        RegistroCodigos::padrao(),
    )
}

fn resolver_com_registros<'a>(
    pastas: &'a Pastas,
    registro: &'a RegistroCodigos,
    ficheiros: &'a dyn FileStore,
    registros: &'a RegistroFicheiros,
) -> Resolver<'a> {
    let mut r = Resolver::novo(pastas, registro, ficheiros, 0);
    r.com_registros(registros, AGORA);
    r
}

#[test]
fn comercial_fora_da_validade_nao_resolve_e_motivo_e_registado() {
    let (pastas, ficheiros, registro) = cenario();
    let mut registros = RegistroFicheiros::novo();
    registros
        .adicionar(registado(
            "/radio/Comerciais/0055 - Cliente A.mp3",
            TipoFicheiro::Comercial,
            Some("55"),
            None,
            Some(AGORA - 60), // expirou há 1 minuto
        ))
        .unwrap();
    registros
        .adicionar(registado(
            "/radio/Comerciais/0055 - Cliente B.mp3",
            TipoFicheiro::Comercial,
            Some("55"),
            None,
            Some(AGORA - 60),
        ))
        .unwrap();
    let mut r = resolver_com_registros(&pastas, &registro, &ficheiros, &registros);
    let (mapa, _) = parse_map_com_registro("06:00 55\n", &registro);
    let item = &mapa.entries[0].items[0];
    assert_eq!(r.resolver_item(&item.kind, 6, 0), None);
    let motivo = r.motivo_ultimo_salto().expect("motivo do salto");
    assert!(motivo.contains("fora da validade"), "{motivo}");
}

#[test]
fn rodizio_so_sorteia_entre_os_validos() {
    let (pastas, ficheiros, registro) = cenario();
    let mut registros = RegistroFicheiros::novo();
    // Cliente A expirou; Cliente B está válido.
    registros
        .adicionar(registado(
            "/radio/Comerciais/0055 - Cliente A.mp3",
            TipoFicheiro::Comercial,
            Some("55"),
            None,
            Some(AGORA - 60),
        ))
        .unwrap();
    registros
        .adicionar(registado(
            "/radio/Comerciais/0055 - Cliente B.mp3",
            TipoFicheiro::Comercial,
            Some("55"),
            None,
            Some(AGORA + 86_400),
        ))
        .unwrap();
    let mut r = resolver_com_registros(&pastas, &registro, &ficheiros, &registros);
    let (mapa, _) = parse_map_com_registro("06:00 55\n", &registro);
    let item = &mapa.entries[0].items[0];
    let resolvido = r.resolver_item(&item.kind, 6, 0).expect("há um válido");
    assert!(
        format!("{resolvido:?}").contains("Cliente B"),
        "só o válido entra no rodízio: {resolvido:?}"
    );
    assert_eq!(r.motivo_ultimo_salto(), None);
}

#[test]
fn sem_validade_resolve_sempre_e_sem_registro_tambem() {
    let (pastas, ficheiros, registro) = cenario();
    let mut registros = RegistroFicheiros::novo();
    registros
        .adicionar(registado(
            "/radio/Comerciais/0023 - Cliente Y.mp3",
            TipoFicheiro::Comercial,
            Some("23"),
            None,
            None,
        ))
        .unwrap();
    let mut r = resolver_com_registros(&pastas, &registro, &ficheiros, &registros);
    let (mapa, _) = parse_map_com_registro("06:00 23\n", &registro);
    let item = &mapa.entries[0].items[0];
    assert!(r.resolver_item(&item.kind, 6, 0).is_some());

    // Sem registro de ficheiros, o comportamento antigo mantém-se.
    let mut r2 = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let (mapa, _) = parse_map_com_registro("06:00 55\n", &registro);
    let item = &mapa.entries[0].items[0];
    assert!(r2.resolver_item(&item.kind, 6, 0).is_some());
}

#[test]
fn vinheta_expirada_nao_entra_no_sorteio() {
    let (pastas, ficheiros, registro) = cenario();
    let mut registros = RegistroFicheiros::novo();
    registros
        .adicionar(registado(
            "/radio/Vinhetas/vh-a.wav",
            TipoFicheiro::Vinheta,
            Some("VHA"),
            None,
            Some(AGORA - 1),
        ))
        .unwrap();
    let mut r = resolver_com_registros(&pastas, &registro, &ficheiros, &registros);
    assert_eq!(r.resolver_item(&MapItemKind::Vinheta, 6, 0), None);
    assert!(r
        .motivo_ultimo_salto()
        .map(|m| m.contains("fora da validade"))
        .unwrap_or(false));
}

// ─── C8: procurar_por_caminho endurecido ────────────────────────────

#[test]
fn procurar_por_caminho_prefere_o_caminho_exacto_ao_nome() {
    // Dois registos com o mesmo nome em pastas diferentes: a procura
    // pelo caminho exacto do segundo devolve o segundo, nunca o
    // primeiro — o casamento por nome não pode tapar o exacto.
    let mut registros = RegistroFicheiros::novo();
    registros
        .adicionar(registado(
            "/a/0055.mp3",
            TipoFicheiro::Comercial,
            Some("55"),
            None,
            None,
        ))
        .unwrap();
    registros
        .adicionar(registado(
            "/b/0055.mp3",
            TipoFicheiro::Comercial,
            Some("55"),
            None,
            None,
        ))
        .unwrap();
    let achado = registros
        .procurar_por_caminho(Path::new("/b/0055.mp3"))
        .expect("tem de haver registo");
    assert_eq!(achado.ficheiro, "/b/0055.mp3");
    let achado = registros
        .procurar_por_caminho(Path::new("/a/0055.mp3"))
        .expect("tem de haver registo");
    assert_eq!(achado.ficheiro, "/a/0055.mp3");
}

#[test]
fn procurar_por_caminho_por_nome_exige_ficheiro_existente() {
    // Um registo forjado com o mesmo nome mas noutro caminho (que não
    // existe no disco) não filtra o ficheiro verdadeiro: o casamento
    // só por nome não vale sem o ficheiro registado existir.
    let mut registros = RegistroFicheiros::novo();
    registros
        .adicionar(registado(
            "/lan/forjado/0055.mp3",
            TipoFicheiro::Comercial,
            Some("55"),
            None,
            Some(AGORA - 60), // expirado — suprimia o spot verdadeiro
        ))
        .unwrap();
    assert!(
        registros
            .procurar_por_caminho(Path::new("/radio/Comerciais/0055.mp3"))
            .is_none(),
        "o registo forjado (ficheiro inexistente) não pode filtrar o verdadeiro"
    );
}

#[test]
fn procurar_por_caminho_por_nome_vale_na_mesma_pasta_noutra_base() {
    // A reserva continua a funcionar para a migração de unidade: o
    // ficheiro registado existe no caminho registado, só a base de
    // procura é outra — mas a PASTA tem de ser a mesma (D1-N1).
    let dir = std::env::temp_dir().join(format!("radio_core_teste_c8_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let pasta = dir.join("Comerciais");
    std::fs::create_dir_all(&pasta).expect("criar pasta de teste");
    let real = pasta.join("0055.mp3");
    std::fs::write(&real, b"falso").expect("escrever ficheiro de teste");
    let mut registros = RegistroFicheiros::novo();
    registros
        .adicionar(registado(
            real.to_str().unwrap(),
            TipoFicheiro::Comercial,
            Some("55"),
            None,
            None,
        ))
        .unwrap();
    let achado = registros
        .procurar_por_caminho(Path::new("/outra-base/Comerciais/0055.mp3"))
        .expect("o casamento por nome tem de valer na mesma pasta, noutra base");
    assert_eq!(achado.ficheiro, real.to_string_lossy());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn procurar_por_caminho_por_nome_nao_vale_noutra_pasta() {
    // D1-N1: um registo forjado para um ficheiro que EXISTE, mas
    // noutra pasta (`Entrada/`), não filtra o ficheiro verdadeiro
    // da `Comerciais/` — o casamento por nome só vale dentro da
    // mesma pasta, mesmo com o ficheiro forjado no disco.
    let dir = std::env::temp_dir().join(format!("radio_core_teste_d1n1_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let entrada = dir.join("Entrada");
    std::fs::create_dir_all(&entrada).expect("criar pasta de teste");
    let forjado = entrada.join("0055.mp3");
    std::fs::write(&forjado, b"falso").expect("escrever ficheiro de teste");
    let mut registros = RegistroFicheiros::novo();
    registros
        .adicionar(registado(
            forjado.to_str().unwrap(),
            TipoFicheiro::Comercial,
            Some("55"),
            None,
            Some(AGORA - 60), // expirado — suprimia o spot verdadeiro
        ))
        .unwrap();
    assert!(
        registros
            .procurar_por_caminho(Path::new("/radio/Comerciais/0055.mp3"))
            .is_none(),
        "o registo forjado noutra pasta não pode filtrar o verdadeiro"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ─── CI Windows #30: o casamento por caminho é por componentes ──────
// A comparação por string falhava no Windows: o mesmo caminho escreve-se
// com `\` ou com `/` consoante a origem (registo guardado com `/`,
// procura com `\`), por isso a duração registada nunca casava e o
// motor decodificava tudo — o bloco de 60 min enchia-se com 60 itens
// de 1 min em vez de 20 de 3 min
// (`grade_usa_duracao_registada_sem_decodificar`, run #30). No Linux
// o mesmo mecanismo prova-se com separadores redundantes, que a
// comparação por string também não normaliza.

#[test]
fn mesmo_caminho_ignora_separadores_redundantes() {
    assert!(mesmo_caminho(
        "/radio/Musicas/0001-negativa.mp3",
        "/radio//Musicas/0001-negativa.mp3"
    ));
    assert!(mesmo_caminho(
        "/radio/Musicas/0001-negativa.mp3",
        "/radio/Musicas/0001-negativa.mp3/"
    ));
    assert!(!mesmo_caminho(
        "/radio/Musicas/0001-negativa.mp3",
        "/radio/Comerciais/0001-negativa.mp3"
    ));
    assert!(!mesmo_caminho(
        "/radio/Musicas/0001-negativa.mp3",
        "/radio/Musicas/0002-positiva.mp3"
    ));
}

#[test]
fn procurar_por_caminho_casa_com_separadores_redundantes() {
    let mut registros = RegistroFicheiros::novo();
    registros
        .adicionar(registado(
            "/radio/Musicas/0001-negativa.mp3",
            TipoFicheiro::Musica,
            None,
            None,
            None,
        ))
        .unwrap();
    // Sem o casamento por componentes, a string difere e a reserva
    // por nome falha (o ficheiro não existe no disco) — devolvia None.
    let achado = registros
        .procurar_por_caminho(Path::new("/radio//Musicas/0001-negativa.mp3"))
        .expect("o caminho com separadores redundantes é o mesmo ficheiro");
    assert_eq!(achado.ficheiro, "/radio/Musicas/0001-negativa.mp3");
    assert_eq!(achado.duracao_ms, Some(30_000));
}

#[test]
fn adicionar_actualiza_em_vez_de_duplicar_com_separadores_diferentes() {
    // Registar o mesmo ficheiro com o caminho escrito de outra
    // forma actualiza o registo em vez de criar um duplicado (com
    // a comparação por string, o segundo registo nem sequer chegava
    // a ser dedup: ou duplicava, ou rebentava no conflito de código).
    let mut registros = RegistroFicheiros::novo();
    registros
        .adicionar(registado(
            "/radio/Musicas/0001-negativa.mp3",
            TipoFicheiro::Comercial,
            Some("55"),
            None,
            None,
        ))
        .unwrap();
    registros
        .adicionar(registado(
            "/radio//Musicas/0001-negativa.mp3",
            TipoFicheiro::Comercial,
            Some("55"),
            None,
            None,
        ))
        .unwrap();
    assert_eq!(
        registros.ficheiros.len(),
        1,
        "o mesmo ficheiro registado duas vezes não pode duplicar"
    );
}

#[test]
fn sidecar_forjado_nao_envenena_o_spot_verdadeiro() {
    // D1-N1 (reprodução da bateria, 2.ª ronda): um sidecar forjado
    // na `Entrada/` — `valido_ate` no passado, código e
    // título/artista falsos — junto ao ficheiro de áudio REAL, é
    // importado para o registo central, mas o spot verdadeiro da
    // `Comerciais/` continua no ar e o log não usa os campos
    // forjados: o casamento por nome não atravessa pastas e a
    // rotação só tira ficheiros das pastas registadas.
    let dir = std::env::temp_dir().join(format!(
        "radio_core_teste_d1n1_cenario_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let comerciais = dir.join("Comerciais");
    let entrada = dir.join("Entrada");
    std::fs::create_dir_all(&comerciais).expect("criar pasta de teste");
    std::fs::create_dir_all(&entrada).expect("criar pasta de teste");
    let verdadeiro = comerciais.join("0055 - Cliente A.mp3");
    let forjado_ficheiro = entrada.join("0055 - Cliente A.mp3");
    std::fs::write(&verdadeiro, b"audio verdadeiro").expect("escrever ficheiro de teste");
    std::fs::write(&forjado_ficheiro, b"audio forjado").expect("escrever ficheiro de teste");
    let pastas = Pastas::nova(&dir);
    let mut mapa: HashMap<PathBuf, Vec<String>> = HashMap::new();
    mapa.insert(comerciais.clone(), vec!["0055 - Cliente A.mp3".into()]);
    let ficheiros = FicheirosFalsos { pastas: mapa };
    let registro = RegistroCodigos::padrao();
    let mut registros = RegistroFicheiros::novo();
    let forjado = registado(
        forjado_ficheiro.to_str().unwrap(),
        TipoFicheiro::Comercial,
        Some("55"),
        None,
        Some(AGORA - 60), // expirado
    )
    .com_etiquetas(&EtiquetasAudio {
        titulo: Some("Spot Forjado".to_string()),
        artista: Some("Artista Forjado".to_string()),
    });
    registros.adicionar(forjado).unwrap();
    // O ficheiro verdadeiro não casa com o registo forjado.
    assert!(
        registros.procurar_por_caminho(&verdadeiro).is_none(),
        "o registo forjado da Entrada não pode filtrar o ficheiro da Comerciais"
    );
    // … por isso resolve (o 55 continua no ar) e nunca é o ficheiro
    // da Entrada que vai ao ar.
    let mut r = resolver_com_registros(&pastas, &registro, &ficheiros, &registros);
    let (mapa_txt, _) = parse_map_com_registro("06:00 55\n", &registro);
    let item = &mapa_txt.entries[0].items[0];
    let resolvido = r
        .resolver_item(&item.kind, 6, 0)
        .expect("o spot verdadeiro tem de continuar no ar");
    let caminho = format!("{resolvido:?}");
    assert!(
        caminho.contains("Comerciais") && !caminho.contains("Entrada"),
        "a rotação só tira ficheiros das pastas registadas: {caminho}"
    );
    assert_eq!(r.motivo_ultimo_salto(), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sidecar_forjado_nao_traz_titulo_nem_artista() {
    // D1-N1: `titulo`/`artista` vindos do sidecar são ignorados na
    // importação — ficam a `None`, mesmo que o sidecar os traga. O
    // código e a validade mantêm-se (ver o comentário em
    // `procurar_por_caminho`: a rotação não os deixa chegar ao ar
    // a partir da `Entrada/`).
    let sidecar = serde_json::json!({
        "ficheiro": "0055 - Cliente.mp3",
        "tipo": "comercial",
        "codigo": "55",
        "titulo": "Spot Forjado",
        "artista": "Artista Forjado",
        "valido_ate": "2026-12-01T12:00:00-03:00",
        "registado_em": "2026-12-08T12:00:00-03:00",
    })
    .to_string();
    let registo =
        FicheiroRegistado::a_partir_de_sidecar(&sidecar, "/radio/Entrada/0055 - Cliente.mp3")
            .unwrap();
    assert_eq!(registo.titulo, None, "o título forjado não entra");
    assert_eq!(registo.artista, None, "o artista forjado não entra");
    assert_eq!(registo.codigo.as_deref(), Some("55"));
    assert_eq!(
        registo.valido_ate,
        epoch_de_iso8601("2026-12-01T12:00:00-03:00", -180)
    );
    // As etiquetas voltam a existir quando lidas do ficheiro real.
    let com_etiquetas = registo.com_etiquetas(&EtiquetasAudio {
        titulo: Some("Spot Verdadeiro".to_string()),
        artista: Some("Artista Verdadeiro".to_string()),
    });
    assert_eq!(com_etiquetas.titulo.as_deref(), Some("Spot Verdadeiro"));
    assert_eq!(com_etiquetas.artista.as_deref(), Some("Artista Verdadeiro"));
}

/// H12 (metade artista): título e artista (ID3 do registo) fazem a
/// volta completa registo → JSON → registo, e sidecar → registo —
/// sem eles, o `artist_snapshot` do log nunca se preenchia.
#[test]
fn etiquetas_titulo_e_artista_fazem_ida_e_volta() {
    let etiquetas = EtiquetasAudio {
        titulo: Some("Spot do Cliente X".to_string()),
        artista: Some("Artista de Teste".to_string()),
    };
    let registo = registado(
        "/radio/Comerciais/0055 - Cliente X.mp3",
        TipoFicheiro::Comercial,
        Some("55"),
        None,
        None,
    )
    .com_etiquetas(&etiquetas);
    let mut registro = RegistroFicheiros::novo();
    registro.adicionar(registo).unwrap();
    // Volta pelo JSON do registo central.
    let json = registro.guardar_em_json().unwrap();
    assert!(json.contains("Artista de Teste"), "o JSON guarda o artista");
    let lido = RegistroFicheiros::carregar_de_json(&json).unwrap();
    assert_eq!(
        lido.ficheiros[0].titulo.as_deref(),
        Some("Spot do Cliente X")
    );
    assert_eq!(
        lido.ficheiros[0].artista.as_deref(),
        Some("Artista de Teste")
    );
    // Volta pelo sidecar (o formato que o Registrar escreve): as
    // etiquetas do sidecar são IGNORADAS na importação (D1-N1) —
    // ficam a `None` e só voltam quando lidas do ficheiro real, com
    // `com_etiquetas` (o caminho do Registrar/importador).
    let sidecar = serde_json::json!({
        "ficheiro": "0055 - Cliente X.mp3",
        "tipo": "comercial",
        "codigo": "55",
        "sha256": "sha-teste",
        "titulo": "Spot do Cliente X",
        "artista": "Artista de Teste",
        "registado_em": "2026-12-08T12:00:00-03:00",
    })
    .to_string();
    let do_sidecar =
        FicheiroRegistado::a_partir_de_sidecar(&sidecar, "/radio/Comerciais/0055 - Cliente X.mp3")
            .unwrap();
    assert_eq!(do_sidecar.titulo, None, "o título do sidecar não entra");
    assert_eq!(do_sidecar.artista, None, "o artista do sidecar não entra");
    let com_etiquetas = do_sidecar.com_etiquetas(&etiquetas);
    assert_eq!(com_etiquetas.titulo.as_deref(), Some("Spot do Cliente X"));
    assert_eq!(com_etiquetas.artista.as_deref(), Some("Artista de Teste"));
    // Sidecar antigo, sem etiquetas: os campos ficam vazios, sem erro.
    let antigo = serde_json::json!({
        "ficheiro": "0055 - Cliente X.mp3",
        "tipo": "comercial",
        "codigo": "55",
        "registado_em": "2026-12-08T12:00:00-03:00",
    })
    .to_string();
    let do_antigo =
        FicheiroRegistado::a_partir_de_sidecar(&antigo, "/radio/Comerciais/0055 - Cliente X.mp3")
            .unwrap();
    assert_eq!(do_antigo.titulo, None);
    assert_eq!(do_antigo.artista, None);
    // Sem etiquetas, o registo antigo (JSON sem os campos) também lê.
    let json_antigo = r#"{"versao": 1, "ficheiros": [{"ficheiro": "/radio/Comerciais/0055 - Cliente X.mp3", "nome": "0055 - Cliente X.mp3", "tipo": "comercial", "codigo": "55", "registado_em": 1796742000}]}"#;
    let registro_antigo = RegistroFicheiros::carregar_de_json(json_antigo).unwrap();
    assert_eq!(registro_antigo.ficheiros[0].titulo, None);
    assert_eq!(registro_antigo.ficheiros[0].artista, None);
}
