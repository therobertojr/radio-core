//! Testes do registro de ficheiros (`registro_ficheiros.rs`) e da
//! verificação de validade no resolvedor — sem disco real, sem rede.

use radio_core::map_parser::{parse_map_com_registro, MapItemKind};
use radio_core::{
    chave_codigo, epoch_de_iso8601, iso8601_de_epoch, validar_codigo_arquivo, FicheiroRegistado,
    FileStore, Pastas, RegistroCodigos, RegistroFicheiros, Resolver, TipoFicheiro,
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
