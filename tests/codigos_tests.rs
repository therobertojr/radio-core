//! Testes dos códigos personalizáveis (`src/codigos.rs`) e da sua
//! integração com o parser do mapa.
//!
//! Pedido do Roberto em 08/12/2026: os códigos da emissora são os
//! padrões `VH` / `VHC` / `HC`, mas têm de ser personalizáveis
//! — ex.: vinhetas sazonais de verão numa pasta própria sob o código
//! `VHTV`, e vinhetas de passagem `VHTVP1`, `VHTVP2`, etc.

use radio_core::codigos::{
    validar_codigo, CodigoPersonalizado, ModoResolucao, RegistroCodigos, TipoCodigo,
};
use radio_core::map_parser::{parse_map, parse_map_com_registro, MapItemKind};

/// O ficheiro de exemplo, com `VHTV`, `VHTVP1`, `VHTVP2` e `VHTI`.
fn registro_exemplo() -> RegistroCodigos {
    let json = include_str!("../fixtures/codigos-exemplo.json");
    RegistroCodigos::carregar_de_json(json).expect("codigos-exemplo.json válido")
}

// 1. Carregar o exemplo e resolver VHTV e VHTVP1.
#[test]
fn carregar_exemplo_e_resolver_vhtv_e_vhtvp1() {
    let registro = registro_exemplo();
    assert_eq!(registro.personalizados.len(), 4);

    let vhtv = registro.resolver("VHTV").expect("VHTV registado");
    assert_eq!(vhtv.pasta, "Vinhetas/Verao");
    assert_eq!(vhtv.tipo, TipoCodigo::PastaSorteio);
    assert_eq!(vhtv.modo, ModoResolucao::SorteioNaPasta);
    assert_eq!(vhtv.padrao_arquivo, None);

    let p1 = registro.resolver("VHTVP1").expect("VHTVP1 registado");
    assert_eq!(p1.pasta, "Vinhetas/Verao");
    assert_eq!(p1.tipo, TipoCodigo::Vinheta);
    assert_eq!(p1.modo, ModoResolucao::FicheiroExato);
    assert_eq!(p1.padrao_arquivo.as_deref(), Some("passagem1.mp3"));

    let p2 = registro.resolver("VHTVP2").expect("VHTVP2 registado");
    assert_eq!(p2.padrao_arquivo.as_deref(), Some("passagem2.mp3"));

    // A resolução não distingue maiúsculas de minúsculas.
    assert!(registro.resolver("vhtv").is_some());

    // Os 4 padrões continuam a resolver-se num registro carregado.
    assert_eq!(
        registro.resolver("VH").expect("VH padrão").pasta,
        "Vinhetas"
    );
    assert_eq!(
        registro.resolver("HC").expect("HC padrão").tipo,
        TipoCodigo::HoraCerta
    );
}

// 2. Rejeitar código inválido e colisão com VH.
#[test]
fn rejeitar_codigo_invalido_e_colisao_com_vh() {
    // Espaço e símbolo: fora de A–Z0–9.
    assert!(validar_codigo("VHT V").is_err());
    assert!(validar_codigo("VHT-V").is_err());
    assert!(validar_codigo("").is_err());
    // Mais de 10 caracteres (VHTVP123456 tem 11).
    assert!(validar_codigo("VHTVP123456").is_err());
    // Só numérico: já é comercial.
    assert!(validar_codigo("123").is_err());
    // Colisão com os reservados.
    assert!(validar_codigo("VH").is_err());
    assert!(validar_codigo("VHC").is_err());
    assert!(validar_codigo("HC").is_err());
    assert!(validar_codigo("TEMP").is_err());

    // Minúsculas são normalizadas, não rejeitadas.
    assert_eq!(validar_codigo("vhtv").unwrap(), "VHTV");

    // Adicionar um duplicado ou um reservado falha no registro.
    let mut registro = registro_exemplo();
    let duplicado = CodigoPersonalizado::novo(
        "VHTV",
        "duplicado",
        TipoCodigo::Vinheta,
        "Vinhetas/Verao",
        None,
        ModoResolucao::SorteioNaPasta,
    )
    .unwrap();
    assert!(registro.adicionar(duplicado).is_err());

    // Os padrões não podem ser removidos.
    assert!(!registro.remover("VH"));
    assert!(registro.resolver("VH").is_some());
}

// 3. Parse de mapa com códigos personalizados, com o registro carregado.
#[test]
fn parse_mapa_com_codigos_personalizados_e_registro() {
    let registro = registro_exemplo();
    let (map, errors) = parse_map_com_registro("08:00 VHTV, 55, VHTVP1, VHC, HC\n", &registro);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(map.entries.len(), 1);
    let kinds: Vec<&MapItemKind> = map.entries[0].items.iter().map(|i| &i.kind).collect();
    assert_eq!(
        kinds,
        vec![
            &MapItemKind::Personalizado {
                codigo: "VHTV".to_string()
            },
            &MapItemKind::Comercial("55".into()),
            &MapItemKind::Personalizado {
                codigo: "VHTVP1".to_string()
            },
            &MapItemKind::VinhetaHoraCerta,
            &MapItemKind::HoraCerta,
        ]
    );
    // O texto original (raw) é preservado tal como estava no .txt.
    assert_eq!(map.entries[0].items[0].raw, "VHTV");
    assert_eq!(map.entries[0].items[2].raw, "VHTVP1");
}

// 4. O mesmo mapa SEM o registro dá erro não-fatal para VHTV/VHTVP1
// — e o resto do mapa continua a ser lido.
#[test]
fn parse_mapa_sem_registro_da_erro_nao_fatal_para_vhtv() {
    let (map, errors) = parse_map("08:00 VHTV, 55, VHTVP1, VHC, HC\n");
    assert_eq!(errors.len(), 2);
    assert!(errors.iter().all(|e| !e.fatal));
    assert!(errors.iter().any(|e| e.message.contains("VHTV")));
    assert!(errors.iter().any(|e| e.message.contains("VHTVP1")));

    // Os outros itens foram lidos na mesma.
    assert_eq!(map.entries.len(), 1);
    let kinds: Vec<&MapItemKind> = map.entries[0].items.iter().map(|i| &i.kind).collect();
    assert_eq!(
        kinds,
        vec![
            &MapItemKind::Comercial("55".into()),
            &MapItemKind::VinhetaHoraCerta,
            &MapItemKind::HoraCerta,
        ]
    );
}

// 5. Ida e volta do registro em JSON: guardar e carregar de novo dá
// os mesmos personalizados.
#[test]
fn registro_em_json_ida_e_volta() {
    let registro = registro_exemplo();
    let json = registro.guardar_em_json().expect("serializar");
    let lido = RegistroCodigos::carregar_de_json(&json).expect("ler JSON");
    assert_eq!(lido.personalizados, registro.personalizados);
    assert_eq!(lido.resolver("VHTV").unwrap().pasta, "Vinhetas/Verao");
    // Os padrões não vão para o ficheiro, mas voltam ao carregar.
    assert!(lido.resolver("VH").is_some());
}

/// AU-M18: uma entrada inválida no `codigos.json` é saltada com aviso —
/// o resto do registro continua a valer, em vez de o ficheiro inteiro
/// falhar e o Play It! ficar sem códigos.
#[test]
fn entrada_invalida_e_saltada_com_aviso_sem_quebrar_o_registro() {
    let json = r#"{
        "versao": 1,
        "personalizados": [
            {"codigo": "VHTV", "descricao": "Verão", "tipo": "PastaSorteio", "pasta": "Vinhetas/Verao", "modo": "SorteioNaPasta"},
            {"codigo": "MAU CODIGO", "descricao": "código com espaço", "tipo": "Vinheta", "pasta": "Vinhetas", "modo": "SorteioNaPasta"},
            {"codigo": "VHSF", "descricao": "sem pasta", "tipo": "Vinheta", "pasta": "", "modo": "SorteioNaPasta"},
            {"codigo": "VHTV", "descricao": "duplicado", "tipo": "Vinheta", "pasta": "Vinhetas", "modo": "SorteioNaPasta"},
            {"codigo": "VHTVP1", "descricao": "Passagem 1", "tipo": "Vinheta", "pasta": "Vinhetas/Verao", "padrao_arquivo": "passagem1.mp3", "modo": "FicheiroExato"}
        ]
    }"#;
    let (registro, avisos) = RegistroCodigos::carregar_de_json_com_avisos(json)
        .expect("o ficheiro com entradas más continua a carregar");
    assert_eq!(
        registro.personalizados.len(),
        2,
        "só VHTV e VHTVP1 deviam ficar"
    );
    assert!(registro.resolver("VHTV").is_some());
    assert!(registro.resolver("VHTVP1").is_some());
    assert_eq!(
        avisos.len(),
        3,
        "três entradas más, três avisos: {avisos:?}"
    );
    // O atalho sem avisos continua a funcionar e ignora-os.
    let registro2 = RegistroCodigos::carregar_de_json(json).expect("carregar sem avisos");
    assert_eq!(registro2.personalizados.len(), 2);
}

/// AU-M18: um JSON com a sintaxe partida continua a falhar o registro
/// inteiro — tolerância é por entrada, não por ficheiro ilegível.
#[test]
fn json_com_sintaxe_partida_continua_a_falhar() {
    assert!(RegistroCodigos::carregar_de_json("{ isto não é json").is_err());
    assert!(RegistroCodigos::carregar_de_json(r#"{"personalizados": "não é uma lista"}"#).is_err());
}

/// P0-8 (opção A): um código reservado pode ser código de pasta
/// quando corresponde à categoria — HC na Hora Certa, VH/VHC nas
/// vinhetas. TEMP continua proibido em todo o lado, e um reservado
/// noutra categoria continua proibido. `validar_codigo` (códigos
/// personalizados) continua a rejeitar todos os reservados: a
/// excepção é só para o código da pasta.
#[test]
fn reservado_permitido_como_codigo_de_pasta_quando_casa_com_a_categoria() {
    use radio_core::codigos::codigo_reservado_permitido_para_categoria as permitido;
    // Os casos que a beta distribui: as pastas padrão usam-nos.
    assert!(permitido("HC", "hora_certa"));
    assert!(permitido("VH", "vinheta"));
    assert!(permitido("VHC", "vinheta"));
    // Minúsculas e espaços: a regra normaliza como o resto.
    assert!(permitido("hc", "hora_certa"));
    assert!(permitido(" HC ", "hora_certa"));
    // Reservado na categoria errada: proibido.
    assert!(!permitido("HC", "vinheta"));
    assert!(!permitido("HC", "musica"));
    assert!(!permitido("VH", "hora_certa"));
    assert!(!permitido("VHC", "musica"));
    // TEMP nunca: a temperatura foi descontinuada.
    assert!(!permitido("TEMP", "hora_certa"));
    assert!(!permitido("TEMP", "vinheta"));
    assert!(!permitido("TEMP", "musica"));
    // Código não reservado: esta função não decide nada.
    assert!(!permitido("VHTV", "vinheta"));
    assert!(!permitido("COM", "comercial"));
    // E o código personalizado continua a não poder ser HC.
    assert!(validar_codigo("HC").is_err());
}
