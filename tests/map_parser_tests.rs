//! Testes do parser do mapa `.txt` — os 5 casos mínimos de
//! `docs/FORMATO-TXT.md` §5 (guia §8.4, Prompt 1).

use radio_core::codigos::validar_codigo;
use radio_core::map_parser::{
    format_grade, format_map, map_to_json, parse_grade, parse_grade_blocks,
    parse_grade_com_registro, parse_map, GradeRule, MapItemKind,
};
use radio_core::schedule::BlockMode;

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

/// AU-A13: bloco noturno 22:00–06:00 é travessia da meia-noite, não erro.
/// (O fixture `make-it/fixtures/grades/seg.txt` tem este bloco.)
#[test]
fn bloco_noturno_atravessa_a_meia_noite() {
    let grade = "BLOCO 22:00-06:00 | PASTA=Musicas_FM | REGRA=sequencial\n";
    let (blocks, errors) = parse_grade_blocks(grade);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(blocks.len(), 1);
    let b = &blocks[0];
    assert!(b.atravessa_meia_noite());
    assert_eq!(b.duration_minutes(), 480);
    assert!(b.contem(23 * 60), "23:00 está no bloco noturno");
    assert!(b.contem(0), "00:00 está no bloco noturno");
    assert!(b.contem(5 * 60 + 59), "05:59 está no bloco noturno");
    assert!(!b.contem(6 * 60), "06:00 já está fora do bloco noturno");
    assert!(!b.contem(12 * 60), "12:00 está fora do bloco noturno");
}

/// AU-A13: um bloco diurno normal não atravessa a meia-noite.
#[test]
fn bloco_diurno_nao_atravessa_a_meia_noite() {
    let grade = "BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sorteio\n";
    let (blocks, errors) = parse_grade_blocks(grade);
    assert!(errors.is_empty());
    let b = &blocks[0];
    assert!(!b.atravessa_meia_noite());
    assert_eq!(b.duration_minutes(), 180);
    assert!(b.contem(8 * 60));
    assert!(!b.contem(9 * 60));
    assert!(!b.contem(2 * 60));
}

/// AU-M15 (revisto pelo A1): uma linha de item fixo (`06:05 MUS:1234`)
/// é VÁLIDA na grade — é um item fixo (§3.2 da gramática), não lixo.
/// Só o lixo dá erro; nada passa em silêncio.
#[test]
fn grade_com_linhas_invalidas_da_erros() {
    let grade = "BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sorteio\n\
                 06:05 MUS:1234\n\
                 lixo qualquer\n";
    let (blocks, errors) = parse_grade_blocks(grade);
    assert_eq!(blocks.len(), 1);
    assert_eq!(errors.len(), 1, "só o lixo devia dar erro: {errors:?}");
    assert_eq!(errors[0].line, 3);
    // E a vista completa vê o item fixo da linha 2.
    let (grade, errors) = parse_grade(grade);
    assert_eq!(errors.len(), 1, "só o lixo devia dar erro: {errors:?}");
    assert_eq!(grade.blocos.len(), 1);
    assert_eq!(grade.itens_fixos.len(), 1);
    assert_eq!(grade.itens_fixos[0].time_minutes, 6 * 60 + 5);
    assert_eq!(grade.itens_fixos[0].items.len(), 1);
    assert_eq!(
        grade.itens_fixos[0].items[0].kind,
        MapItemKind::Musica("1234".to_string())
    );
}

/// A1: `parse_grade` lê blocos e itens fixos (FORMATO-TXT §3.2) — os
/// itens fixos são itens da grade, com os mesmos códigos do mapa.
#[test]
fn grade_item_a_item_e_lida_como_itens_fixos() {
    let grade = "# Grade musical — segunda-feira\n\
                 06:05 MUS:1234\n\
                 06:09 MUS:0871\n\
                 06:13 VH\n\
                 BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sorteio\n";
    let (grade, errors) = parse_grade(grade);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(grade.blocos.len(), 1);
    assert_eq!(grade.itens_fixos.len(), 3);
    assert_eq!(
        grade.itens_fixos[0].items[0].kind,
        MapItemKind::Musica("1234".into())
    );
    assert_eq!(
        grade.itens_fixos[1].items[0].kind,
        MapItemKind::Musica("0871".into())
    );
    assert_eq!(grade.itens_fixos[2].items[0].kind, MapItemKind::Vinheta);
    assert_eq!(grade.comentarios.len(), 1);
}

/// A1: um código desconhecido numa linha de item fixo é erro não-fatal
/// (o item é descartado, o resto é lido) — nunca silêncio.
#[test]
fn grade_item_fixo_com_codigo_desconhecido_da_erro() {
    let grade = "06:05 MUS:1234\n06:09 ZZ\nBLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sorteio\n";
    let (grade, errors) = parse_grade(grade);
    assert_eq!(errors.len(), 1, "erros: {errors:?}");
    assert_eq!(errors[0].line, 2);
    assert!(errors[0].message.contains("ZZ"), "erro: {:?}", errors[0]);
    assert_eq!(grade.itens_fixos.len(), 1);
    assert_eq!(grade.blocos.len(), 1);
}

/// A1: `format_grade` faz a volta sem perda — blocos, itens fixos e
/// comentários no lugar original; a reescrita lê-se de volta igual.
#[test]
fn format_grade_preserva_blocos_itens_e_comentarios() {
    let texto = "# Grade musical — segunda-feira\n\
                 BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sorteio\n\
                 06:05 MUS:1234\n\
                 # Intervalo das 06:09\n\
                 06:09 MUS:0871\n\
                 BLOCO 09:00-12:00 | PASTA=Musicas_FM | REGRA=sorteio\n";
    let (grade, errors) = parse_grade(texto);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    let reescrito = format_grade(&grade);
    assert_eq!(
        reescrito, texto,
        "a reescrita devia preservar tudo e a ordem"
    );
    let (grade2, errors2) = parse_grade(&reescrito);
    assert!(errors2.is_empty());
    assert_eq!(grade2, grade);
}

/// A1: um código personalizado registado vale numa linha de item fixo;
/// sem registro, é erro (como no mapa).
#[test]
fn grade_item_fixo_aceita_codigo_personalizado_registado() {
    use radio_core::codigos::{CodigoPersonalizado, ModoResolucao, RegistroCodigos, TipoCodigo};
    let mut registro = RegistroCodigos::padrao();
    let codigo = CodigoPersonalizado::novo(
        "VHTV",
        "Vinhetas de verão",
        TipoCodigo::PastaSorteio,
        "Vinhetas/Verao",
        None,
        ModoResolucao::SorteioNaPasta,
    )
    .unwrap();
    registro.adicionar(codigo).unwrap();
    let (grade, errors) = parse_grade_com_registro("06:05 VHTV, 55\n", &registro);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(grade.itens_fixos.len(), 1);
    assert_eq!(grade.itens_fixos[0].items.len(), 2);
    let (grade, errors) = parse_grade("06:05 VHTV, 55\n");
    assert_eq!(
        errors.len(),
        1,
        "sem registro, VHTV devia dar erro: {errors:?}"
    );
    assert!(errors[0].message.contains("VHTV"), "erro: {:?}", errors[0]);
    assert_eq!(grade.itens_fixos[0].items.len(), 1);
}

/// AU-M16: as metas por estilo têm de somar 100%.
#[test]
fn metas_por_estilo_tem_de_somar_100() {
    let grade_60 = "BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sorteio | META=sertanejo:60%\n";
    let (blocks, errors) = parse_grade_blocks(grade_60);
    assert!(blocks.is_empty());
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message.contains("100%"), "erro: {:?}", errors[0]);

    let grade_140 =
        "BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sorteio | META=sertanejo:70%,pop:70%\n";
    let (_, errors) = parse_grade_blocks(grade_140);
    assert_eq!(errors.len(), 1);

    // 40+30+30 = 100 continua válido (é o fixture de segunda-feira).
    let grade_ok = "BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sorteio | META=sertanejo:40%,pop:30%,mpb:30%\n";
    let (blocks, errors) = parse_grade_blocks(grade_ok);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(blocks.len(), 1);
}

/// AU-B6: `format_map` preserva os comentários do mapa no lugar original.
#[test]
fn format_map_preserva_comentarios() {
    let texto = "# Mapa de segunda-feira\n06:00 VH, 55\n# Intervalo das 06:15\n06:15 VH, 45\n";
    let (map, errors) = parse_map(texto);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(map.comentarios.len(), 2);
    let reescrito = format_map(&map);
    assert_eq!(
        reescrito, texto,
        "a reescrita devia preservar comentários e ordem"
    );
    // E a reescrita lê-se de volta com os mesmos itens e comentários.
    let (map2, errors2) = parse_map(&reescrito);
    assert!(errors2.is_empty());
    assert_eq!(map2, map);
}

/// AU-A13 + AU-M15 + AU-M16: o conteúdo da grade de segunda-feira do
/// Make It! (`make-it/fixtures/grades/seg.txt`) é válido — incluindo o
/// bloco noturno 22:00–06:00 e as metas a somar 100%.
/// (Conteúdo copiado para aqui: o CI do radio-core não tem o repo
/// make-it no checkout, por isso o teste não lê o ficheiro do outro
/// repo — ver a verificação do ficheiro real no relatório da fatia.)
#[test]
fn grade_de_segunda_com_bloco_noturno_e_valida() {
    let grade = "# Grade musical — segunda-feira\n\
                 BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sem_repetir_artista_1h | META=sertanejo:40%,pop:30%,mpb:30%\n\
                 BLOCO 09:00-12:00 | PASTA=Musicas_FM | REGRA=sorteio\n\
                 BLOCO 12:00-13:00 | PASTA=Musicas_FM | REGRA=sequencial\n\
                 BLOCO 13:00-18:00 | PASTA=Musicas_FM | REGRA=sem_repetir_2h | META=sertanejo:30%,pop:40%,mpb:30%\n\
                 BLOCO 18:00-22:00 | PASTA=Musicas_FM | REGRA=sorteio\n\
                 BLOCO 22:00-06:00 | PASTA=Musicas_FM | REGRA=sequencial\n";
    let (blocks, errors) = parse_grade_blocks(grade);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(blocks.len(), 6);
    let noturno = &blocks[5];
    assert!(noturno.atravessa_meia_noite());
    assert_eq!(noturno.duration_minutes(), 480);
}

/// A2: o segmento `MODO=` da linha `BLOCO` declara o modo de relógio
/// operacional do bloco; sem ele, o bloco é normal.
#[test]
fn bloco_da_grade_com_modo_fixo_descarte_e_locked() {
    let grade = "BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sorteio\n\
                 BLOCO 09:00-09:05 | PASTA=Comerciais | REGRA=sorteio | MODO=FIXO\n\
                 BLOCO 12:00-13:00 | PASTA=Musicas_FM | REGRA=sequencial | MODO=descarte\n\
                 BLOCO 18:00-22:00 | PASTA=Musicas_FM | REGRA=sorteio | MODO=LOCKED\n";
    let (blocks, errors) = parse_grade_blocks(grade);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(blocks.len(), 4);
    assert_eq!(blocks[0].modo, BlockMode::Normal);
    assert_eq!(blocks[1].modo, BlockMode::Fixo);
    assert_eq!(blocks[2].modo, BlockMode::Descarte);
    assert_eq!(blocks[3].modo, BlockMode::Locked);
}

/// A2: `MODO=` desconhecido é erro não-fatal (o bloco é descartado,
/// os outros continuam a ser lidos).
#[test]
fn modo_de_bloco_desconhecido_e_erro_nao_fatal() {
    let grade = "BLOCO 09:00-09:05 | PASTA=Comerciais | REGRA=sorteio | MODO=URGENTE\n\
                 BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sorteio\n";
    let (blocks, errors) = parse_grade_blocks(grade);
    assert_eq!(blocks.len(), 1);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].line, 1);
    assert!(errors[0].message.contains("MODO"), "erro: {:?}", errors[0]);
}

/// A2: marcador de modo no mapa (`HH:MM FIXO`) — uma linha com só o
/// horário e a palavra do modo declara o modo do bloco que começa
/// nesse horário; não cria entrada nem dá erro.
#[test]
fn mapa_com_marcador_de_modo_do_bloco() {
    let texto = "06:00 VH, 55\n07:00 FIXO\n07:00 VH, 12\n08:00 DESCARTE\n08:00 VH, 23\n09:00 LOCKED\n09:00 VH\n";
    let (map, errors) = parse_map(texto);
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    assert_eq!(
        map.entries.len(),
        4,
        "só os horários com itens são entradas"
    );
    assert_eq!(map.modos.len(), 3);
    assert_eq!(map.modos[0].time_minutes, 7 * 60);
    assert_eq!(map.modos[0].modo, BlockMode::Fixo);
    assert_eq!(map.modos[1].time_minutes, 8 * 60);
    assert_eq!(map.modos[1].modo, BlockMode::Descarte);
    assert_eq!(map.modos[2].time_minutes, 9 * 60);
    assert_eq!(map.modos[2].modo, BlockMode::Locked);
    // A reescrita preserva os marcadores no lugar original.
    let reescrito = format_map(&map);
    assert_eq!(
        reescrito, texto,
        "a reescrita devia preservar os marcadores"
    );
    let (map2, errors2) = parse_map(&reescrito);
    assert!(errors2.is_empty());
    assert_eq!(map2, map);
}

/// A2: `FIXO` a meio de uma linha de itens continua a ser código
/// desconhecido — só a linha com só o modo é marcador.
#[test]
fn fixo_com_itens_na_linha_nao_e_marcador() {
    let texto = "07:00 FIXO, 55\n";
    let (_map, errors) = parse_map(texto);
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].message.contains("desconhecido"),
        "erro: {:?}",
        errors[0]
    );
}

/// NF-DOC-4: `MUS:<código>-R` (refrão) é ERRO de validação — o
/// sufixo `-R` ainda não é suportado. O item é descartado (não
/// resolve um ficheiro literal `1234-R…` nem é saltado em silêncio
/// no ar); o resto do mapa/grade lê-se na mesma.
#[test]
fn mus_codigo_com_sufixo_r_da_erro_de_validacao() {
    let (mapa, erros) = parse_map("06:00 MUS:1234-R, 55\n07:00 MUS:1234\n");
    assert_eq!(erros.len(), 1, "só o -R devia dar erro: {erros:?}");
    assert_eq!(erros[0].line, 1);
    assert!(
        erros[0].message.contains("-R"),
        "o erro tem de citar o sufixo -R: {:?}",
        erros[0]
    );
    assert_eq!(mapa.entries.len(), 2);
    assert_eq!(mapa.entries[0].items.len(), 1, "só o 55 fica");
    assert_eq!(
        mapa.entries[1].items[0].kind,
        MapItemKind::Musica("1234".to_string())
    );
    // O mesmo na grade (linha de item fixo).
    let (grade, erros) = parse_grade("06:05 MUS:1234-R\n06:09 MUS:0871\n");
    assert_eq!(erros.len(), 1, "só o -R devia dar erro: {erros:?}");
    assert_eq!(erros[0].line, 1);
    assert_eq!(grade.itens_fixos.len(), 1);
    assert_eq!(
        grade.itens_fixos[0].items[0].kind,
        MapItemKind::Musica("0871".to_string())
    );
}
