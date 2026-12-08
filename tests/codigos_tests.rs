//! Testes dos códigos personalizáveis (`src/codigos.rs`) e da sua
//! integração com o parser do mapa.
//!
//! Pedido do Roberto em 08/12/2026: os códigos da emissora são os
//! padrões `VH` / `VHC` / `HC` / `TEMP`, mas têm de ser personalizáveis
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
