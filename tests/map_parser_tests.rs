//! Testes do parser do mapa `.txt` — os 5 casos mínimos de
//! `docs/FORMATO-TXT.md` §5 (guia §8.4, Prompt 1).

use radio_core::codigos::validar_codigo;
use radio_core::map_parser::{
    format_map, map_to_json, parse_grade_blocks, parse_map, GradeRule, MapItemKind,
};

/// Exemplo das 06:00–08:00 (`docs/FORMATO-TXT.md` §2.3).
const EXEMPLO_MANUAL: &str = "\
06:00 VH, 55, 23, VH, 62, 12, VH, 42, VHC, HC
06:15 VH, 45, HC, 18, 03, VHC, HC
06:30 VH, 23, 62, 12, 42, 55, VHC, HC
08:00 VH, 23, 62, 12, 42, 55, VHC, HC
";

// 1. O exemplo das 06:00–08:00 é lido
// sem erros, na ordem, com os códigos certos por horário.
#[test]
fn exemplo_do_manual_e_lido_sem_erros_na_ordem() {
    let (map, errors) = parse_map(EXEMPLO_MANUAL);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(map.entries.len(), 4);

    // 06:00 — VH, 55, 23, VH, 62, 12, VH, 42, VHC, HC
    let e0 = &map.entries[0];
    assert_eq!((e0.hour, e0.minute, e0.time_minutes), (6, 0, 360));
    let kinds0: Vec<&MapItemKind> = e0.items.iter().map(|i| &i.kind).collect();
    assert_eq!(
        kinds0,
        vec![
            &MapItemKind::Vinheta,
            &MapItemKind::Comercial("55".into()),
            &MapItemKind::Comercial("23".into()),
            &MapItemKind::Vinheta,
            &MapItemKind::Comercial("62".into()),
            &MapItemKind::Comercial("12".into()),
            &MapItemKind::Vinheta,
            &MapItemKind::Comercial("42".into()),
            &MapItemKind::VinhetaHoraCerta,
            &MapItemKind::HoraCerta,
        ]
    );

    // 06:15 — VH, 45, HC, 18, 03, VHC, HC
    let e1 = &map.entries[1];
    assert_eq!((e1.hour, e1.minute, e1.time_minutes), (6, 15, 375));
    assert_eq!(e1.items.len(), 7);
    assert_eq!(e1.items[1].kind, MapItemKind::Comercial("45".into()));
    assert_eq!(e1.items[2].kind, MapItemKind::HoraCerta);
    assert_eq!(e1.items[4].kind, MapItemKind::Comercial("03".into()));

    // 06:30 e 08:00 — a ordem das linhas é a ordem de execução.
    assert_eq!(map.entries[2].time_minutes, 390);
    assert_eq!(map.entries[3].time_minutes, 480);
    let kinds3: Vec<&MapItemKind> = map.entries[3].items.iter().map(|i| &i.kind).collect();
    assert_eq!(
        kinds3,
        vec![
            &MapItemKind::Vinheta,
            &MapItemKind::Comercial("23".into()),
            &MapItemKind::Comercial("62".into()),
            &MapItemKind::Comercial("12".into()),
            &MapItemKind::Comercial("42".into()),
            &MapItemKind::Comercial("55".into()),
            &MapItemKind::VinhetaHoraCerta,
            &MapItemKind::HoraCerta,
        ]
    );
}

/// 2. Linhas `# comentário` e linhas vazias são ignoradas.
#[test]
fn comentarios_e_linhas_vazias_sao_ignorados() {
    let input =
        "# Mapa comercial — segunda-feira\n\n06:00 VH, 55\n\n# outro comentário\n07:00 HC\n";
    let (map, errors) = parse_map(input);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(map.entries.len(), 2);
    assert_eq!(map.entries[0].time_minutes, 360);
    assert_eq!(map.entries[1].time_minutes, 420);
}

/// 3. `6:00` é aceite como `06:00`.
#[test]
fn hora_sem_zero_a_esquerda_e_aceite() {
    let (map, errors) = parse_map("6:00 VH, 55\n");
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(map.entries.len(), 1);
    assert_eq!(map.entries[0].hour, 6);
    assert_eq!(map.entries[0].minute, 0);
    assert_eq!(map.entries[0].time_minutes, 360);
}

// 4. Código desconhecido (ex.: `ZZ`) devolve erro com o nº da linha e
// não impede a leitura do resto do mapa.
#[test]
fn codigo_desconhecido_da_erro_com_linha_sem_impedir_o_resto() {
    let input = "06:00 VH, 55\n06:15 ZZ, 45\n06:30 VH, 23\n";
    let (map, errors) = parse_map(input);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].line, 2);
    assert!(!errors[0].fatal);
    assert!(errors[0].message.contains("ZZ"));

    // O resto do mapa foi lido: as 3 linhas existem, na ordem.
    assert_eq!(map.entries.len(), 3);
    assert_eq!(map.entries[2].time_minutes, 390);
    assert_eq!(
        map.entries[2].items[1].kind,
        MapItemKind::Comercial("23".into())
    );
    // Na linha do erro, o item ZZ foi descartado mas o 45 foi lido.
    assert_eq!(map.entries[1].items.len(), 1);
    assert_eq!(
        map.entries[1].items[0].kind,
        MapItemKind::Comercial("45".into())
    );
}

// 4b. TEMP descontinuado (08/12/2026, a pedido da emissora): dá um
// aviso próprio de descontinuação, o item é descartado e o resto do
// mapa continua a ser lido — como um código desconhecido, mas com a
// mensagem certa para o operador saber o que retirar.
#[test]
fn temp_descontinuado_da_aviso_proprio_sem_impedir_o_resto() {
    let input = "06:00 VH, 55\n06:15 TEMP, 45\n06:30 VH, 23\n";
    let (map, errors) = parse_map(input);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].line, 2);
    assert!(!errors[0].fatal);
    assert!(errors[0].message.contains("TEMP descontinuado"));
    assert_eq!(map.entries.len(), 3);
    assert_eq!(map.entries[1].items.len(), 1);
    assert_eq!(
        map.entries[1].items[0].kind,
        MapItemKind::Comercial("45".into())
    );
    // TEMP continua reservado: não pode ser recriado como código
    // personalizado com outro significado.
    assert!(validar_codigo("TEMP").is_err());
}

// 5. Ida e volta: um `.txt` lido pelo parser, escrito de volta com
// `format_map` e lido outra vez mantém as mesmas entradas, na mesma
// ordem, com os mesmos itens.
//
// Nota: os comentários (`# ...`) não são guardados no `MapFile` — o
// parser ignora-os por especificação. A preservação de comentários numa
// edição pertence ao editor (Make It!), que deve manter as linhas
// originais; ao parser cabe garantir ordem e conteúdo das entradas.
#[test]
fn ida_e_volta_preserva_ordem_e_itens() {
    let original = include_str!("../fixtures/exemplo-mapa-2026-12-08-seg.txt");
    let (map, errors) = parse_map(original);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert!(!map.entries.is_empty());

    let reescrito = format_map(&map);
    let (map2, errors2) = parse_map(&reescrito);
    assert!(errors2.is_empty(), "erros inesperados: {errors2:?}");
    assert_eq!(map.entries.len(), map2.entries.len());
    for (a, b) in map.entries.iter().zip(map2.entries.iter()) {
        assert_eq!(a.time_minutes, b.time_minutes);
        assert_eq!(a.items, b.items);
    }
}

/// Extra: o mapa exportado para JSON (formato do Make It! para o
/// Play It!, guia §5.1) lê-se de volta com as mesmas entradas.
#[test]
fn mapa_exportado_para_json_le_se_de_volta() {
    use radio_core::map_parser::MapFile;
    let (map, errors) = parse_map(EXEMPLO_MANUAL);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    let json = map_to_json(&map).expect("serialização JSON");
    let lido: MapFile = serde_json::from_str(&json).expect("ler JSON");
    assert_eq!(map, lido);
}

/// Extra: os blocos da grade semanal (`BLOCO ...`) são lidos com pasta,
/// regra e metas.
#[test]
fn blocos_da_grade_sao_lidos() {
    let grade = include_str!("../fixtures/grade-seg.txt");
    let (blocks, errors) = parse_grade_blocks(grade);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(blocks.len(), 3);

    let b0 = &blocks[0];
    assert_eq!((b0.start_minutes, b0.end_minutes), (360, 540));
    assert_eq!(b0.folder, "Musicas_FM");
    assert_eq!(b0.rule, GradeRule::SemRepetirArtista1h);
    assert_eq!(b0.metas.len(), 3);
    assert_eq!(b0.metas[0].style, "sertanejo");
    assert_eq!(b0.metas[0].percent, 40);
    assert_eq!(b0.metas[1].style, "pop");
    assert_eq!(b0.metas[1].percent, 30);
    assert_eq!(b0.metas[2].style, "mpb");
    assert_eq!(b0.metas[2].percent, 30);

    assert_eq!(blocks[1].rule, GradeRule::Sorteio);
    assert_eq!(blocks[2].rule, GradeRule::Sequencial);
    assert_eq!((blocks[2].start_minutes, blocks[2].end_minutes), (720, 780));
}
