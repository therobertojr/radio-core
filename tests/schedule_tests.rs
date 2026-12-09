//! Testes da grade do dia (`radio-core/src/schedule.rs`): modos de
//! bloco, blocos noturnos (AU-A13) e conversão grade → agenda.

use radio_core::map_parser::{parse_grade, parse_grade_blocks};
use radio_core::schedule::{
    itens_fixos_por_agenda, minutos_agenda_de_item_fixo, Block, BlockMode, Schedule,
};

fn bloco(id: &str, inicio: u16, fim: u16, modo: BlockMode) -> Block {
    Block {
        id: id.to_string(),
        name: id.to_string(),
        start_minutes: inicio,
        end_minutes: fim,
        mode: modo,
    }
}

#[test]
fn bloco_normal_e_o_modo_por_omissao_da_grade() {
    assert_eq!(BlockMode::Normal.as_str(), "normal");
    assert_eq!(BlockMode::Fixo.as_str(), "fixo");
    assert_eq!(BlockMode::Descarte.as_str(), "descarte");
}

#[test]
fn bloco_noturno_dura_ate_a_madrugada_seguinte() {
    let noturno = bloco("noite", 22 * 60, 6 * 60, BlockMode::Normal);
    assert!(noturno.atravessa_meia_noite());
    assert_eq!(noturno.duration_minutes(), 480);
    assert_eq!(noturno.fim_agenda(), 6 * 60 + 1440);
    // 01:00 do dia seguinte (agenda 1500) está no bloco; 01:00 do
    // próprio dia (agenda 60) não — pertence ao bloco da noite anterior.
    assert!(noturno.contem_agenda(1500));
    assert!(!noturno.contem_agenda(60));
    assert!(noturno.contem_agenda(23 * 60));
    assert!(!noturno.contem_agenda(6 * 60 + 1440));
    // `contains` (minuto do dia) continua a cobrir os dois lados.
    assert!(noturno.contains(23 * 60));
    assert!(noturno.contains(60));
    assert!(!noturno.contains(12 * 60));
}

#[test]
fn agenda_encontra_o_bloco_da_hora_e_o_proximo() {
    let agenda = Schedule {
        date: "2026-12-08".to_string(),
        blocks: vec![
            bloco("manha", 6 * 60, 9 * 60, BlockMode::Normal),
            bloco("comercial-09", 9 * 60, 9 * 60 + 5, BlockMode::Fixo),
            bloco("noite", 22 * 60, 6 * 60, BlockMode::Normal),
        ],
    };
    assert_eq!(agenda.bloco_em(7 * 60).unwrap().id, "manha");
    assert_eq!(agenda.bloco_em(9 * 60 + 2).unwrap().id, "comercial-09");
    assert_eq!(agenda.bloco_em(25 * 60).unwrap().id, "noite");
    assert!(agenda.bloco_em(12 * 60).is_none());
    assert_eq!(
        agenda.proximo_bloco_apos(8 * 60).unwrap().id,
        "comercial-09"
    );
    assert_eq!(agenda.proximo_bloco_apos(9 * 60 + 5).unwrap().id, "noite");
    assert!(agenda.proximo_bloco_apos(23 * 60).is_none());
    assert_eq!(agenda.bloco_noturno().unwrap().id, "noite");
}

#[test]
fn grade_weekly_vira_agenda_normal() {
    let grade = "BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sorteio\n\
                 BLOCO 22:00-06:00 | PASTA=Musicas_FM | REGRA=sequencial\n";
    let (blocos, erros) = parse_grade_blocks(grade);
    assert!(erros.is_empty());
    let agenda = Schedule::a_partir_da_grade("2026-12-08", &blocos);
    assert_eq!(agenda.blocks.len(), 2);
    assert_eq!(agenda.blocks[0].mode, BlockMode::Normal);
    assert_eq!(agenda.blocks[0].id, "grade-06:00");
    assert!(agenda.blocks[1].atravessa_meia_noite());
    assert_eq!(agenda.blocks[1].duration_minutes(), 480);
    assert_eq!(agenda.blocks[1].name, "Musicas_FM");
}

/// A2: `Schedule::a_partir_da_grade` honra o `MODO=` da grade — os
/// blocos deixam de nascer todos `Normal`.
#[test]
fn agenda_da_grade_honra_o_modo_do_bloco() {
    let grade = "BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sorteio\n\
                 BLOCO 09:00-09:05 | PASTA=Comerciais | REGRA=sorteio | MODO=FIXO\n\
                 BLOCO 12:00-13:00 | PASTA=Musicas_FM | REGRA=sequencial | MODO=DESCARTE\n\
                 BLOCO 18:00-22:00 | PASTA=Musicas_FM | REGRA=sorteio | MODO=LOCKED\n";
    let (blocos, erros) = parse_grade_blocks(grade);
    assert!(erros.is_empty(), "erros inesperados: {erros:?}");
    let agenda = Schedule::a_partir_da_grade("2026-12-08", &blocos);
    assert_eq!(agenda.blocks.len(), 4);
    assert_eq!(agenda.blocks[0].mode, BlockMode::Normal);
    assert_eq!(agenda.blocks[1].mode, BlockMode::Fixo);
    assert_eq!(agenda.blocks[2].mode, BlockMode::Descarte);
    assert_eq!(agenda.blocks[3].mode, BlockMode::Locked);
    // O bloco FIXO é encontrado à hora certa, com o modo certo.
    assert_eq!(agenda.bloco_em(9 * 60 + 2).unwrap().mode, BlockMode::Fixo);
}

/// A2: `BlockMode::de_texto` lê os nomes do `MODO=` e dos marcadores.
#[test]
fn modo_de_texto_le_os_quatro_modos() {
    assert_eq!(BlockMode::de_texto("fixo"), Some(BlockMode::Fixo));
    assert_eq!(BlockMode::de_texto("FIXO"), Some(BlockMode::Fixo));
    assert_eq!(BlockMode::de_texto("descarte"), Some(BlockMode::Descarte));
    assert_eq!(BlockMode::de_texto("locked"), Some(BlockMode::Locked));
    assert_eq!(BlockMode::de_texto("bloqueado"), Some(BlockMode::Locked));
    assert_eq!(BlockMode::de_texto("normal"), Some(BlockMode::Normal));
    assert_eq!(BlockMode::de_texto("urgente"), None);
    assert_eq!(BlockMode::de_texto(""), None);
}

/// A1: um item fixo da madrugada pertence ao dia seguinte quando há
/// bloco noturno (a mesma regra dos blocos) — 01:00 vale 1500, não 60.
#[test]
fn item_fixo_da_madrugada_pertence_ao_dia_seguinte() {
    let agenda = Schedule {
        date: "2026-12-08".to_string(),
        blocks: vec![bloco("noite", 22 * 60, 6 * 60, BlockMode::Normal)],
    };
    assert_eq!(minutos_agenda_de_item_fixo(Some(&agenda), 60), 1500);
    assert_eq!(minutos_agenda_de_item_fixo(Some(&agenda), 23 * 60), 23 * 60);
    assert_eq!(minutos_agenda_de_item_fixo(Some(&agenda), 6 * 60), 6 * 60);
    // Sem agenda (ou sem bloco noturno), vale o minuto do dia.
    assert_eq!(minutos_agenda_de_item_fixo(None, 60), 60);
    let sem_noite = Schedule {
        date: "2026-12-08".to_string(),
        blocks: vec![bloco("manha", 6 * 60, 9 * 60, BlockMode::Normal)],
    };
    assert_eq!(minutos_agenda_de_item_fixo(Some(&sem_noite), 60), 60);
}

/// A1: os itens fixos ordenam-se por minuto de agenda — o da 01:00
/// (madrugada do bloco noturno) vem depois do das 23:30.
#[test]
fn itens_fixos_ordenam_se_por_minuto_de_agenda() {
    let agenda = Schedule {
        date: "2026-12-08".to_string(),
        blocks: vec![bloco("noite", 22 * 60, 6 * 60, BlockMode::Normal)],
    };
    let (grade, errors) = parse_grade("01:00 MUS:1234\n23:30 MUS:0871\n06:05 MUS:0452\n");
    assert!(errors.is_empty(), "erros inesperados: {errors:?}");
    let ordenados = itens_fixos_por_agenda(Some(&agenda), &grade.itens_fixos);
    let horas: Vec<u32> = ordenados.iter().map(|(m, _)| *m).collect();
    assert_eq!(horas, vec![6 * 60 + 5, 23 * 60 + 30, 25 * 60]);
}

// ─── P0-10 (G3): bloqueios de repetição — a validação AVISA ─────────

use radio_core::schedule::{
    validar_bloco_pode_quebrar, validar_bloqueios, validar_grade_dia, BlocoParaValidacao,
    BloqueiosRepeticao, CorAviso, ItemGradeValidacao,
};

fn item(titulo: &str, artista: Option<&str>, minuto: u32) -> ItemGradeValidacao {
    ItemGradeValidacao {
        titulo: titulo.to_string(),
        artista: artista.map(str::to_string),
        minuto_agenda: minuto,
        codigo: None,
        tem_ficheiro: true,
    }
}

fn item_com_codigo(
    titulo: &str,
    minuto: u32,
    codigo: &str,
    tem_ficheiro: bool,
) -> ItemGradeValidacao {
    ItemGradeValidacao {
        titulo: titulo.to_string(),
        artista: None,
        minuto_agenda: minuto,
        codigo: Some(codigo.to_string()),
        tem_ficheiro,
    }
}

#[test]
fn bloqueios_por_omissao_sao_120_e_60_min() {
    // Os valores por omissão vêm das regras da grade: sem_repetir_2h
    // (120 min, mesma música) e sem_repetir_artista_1h (60 min).
    let b = BloqueiosRepeticao::default();
    assert_eq!(b.mesma_musica_min, 120);
    assert_eq!(b.mesmo_artista_min, 60);
    // JSON sem campos também dá os valores por omissão.
    let vazio: BloqueiosRepeticao = serde_json::from_str("{}").expect("JSON vazio válido");
    assert_eq!(vazio, b);
}

#[test]
fn mesma_musica_dentro_de_2h_e_vermelho() {
    let b = BloqueiosRepeticao::default();
    let itens = vec![
        item("Canção A", Some("Cantora X"), 6 * 60),
        item("Canção A", Some("Cantora X"), 7 * 60 + 30),
    ];
    let avisos = validar_bloqueios(&itens, &b);
    assert_eq!(avisos.len(), 1);
    assert_eq!(avisos[0].cor, CorAviso::Vermelho);
    assert_eq!(avisos[0].minuto_agenda, 7 * 60 + 30);
    assert!(
        avisos[0].mensagem.contains("bloqueio padrão"),
        "{}",
        avisos[0].mensagem
    );
    // A ordem de entrada não importa: a validação ordena por hora.
    let invertidos = vec![
        item("Canção A", Some("Cantora X"), 7 * 60 + 30),
        item("Canção A", Some("Cantora X"), 6 * 60),
    ];
    assert_eq!(validar_bloqueios(&invertidos, &b), avisos);
}

#[test]
fn mesma_musica_a_2h_ou_mais_nao_e_aviso() {
    let b = BloqueiosRepeticao::default();
    // Exactamente 120 min depois: fora do bloqueio (é "menos de").
    let itens = vec![
        item("Canção A", None, 6 * 60),
        item("Canção A", None, 8 * 60),
    ];
    assert!(validar_bloqueios(&itens, &b).is_empty());
    // 121 min: também fora.
    let itens = vec![
        item("Canção A", None, 6 * 60),
        item("Canção A", None, 8 * 60 + 1),
    ];
    assert!(validar_bloqueios(&itens, &b).is_empty());
}

#[test]
fn mesmo_artista_dentro_de_1h_e_amarelo() {
    let b = BloqueiosRepeticao::default();
    let itens = vec![
        item("Canção A", Some("Cantora X"), 6 * 60),
        item("Canção B", Some("cantora x"), 6 * 60 + 40),
    ];
    let avisos = validar_bloqueios(&itens, &b);
    assert_eq!(avisos.len(), 1);
    assert_eq!(avisos[0].cor, CorAviso::Amarelo);
    assert!(
        avisos[0].mensagem.contains("bloqueio específico"),
        "{}",
        avisos[0].mensagem
    );
}

#[test]
fn mesmo_artista_a_1h_ou_mais_nao_e_aviso_e_sem_artista_nao_ha_amarelo() {
    let b = BloqueiosRepeticao::default();
    let itens = vec![
        item("Canção A", Some("X"), 6 * 60),
        item("Canção B", Some("X"), 7 * 60),
    ];
    assert!(validar_bloqueios(&itens, &b).is_empty());
    // Sem metadados de artista, não há verificação de artista.
    let itens = vec![
        item("Canção A", None, 6 * 60),
        item("Canção B", None, 6 * 60 + 10),
    ];
    assert!(validar_bloqueios(&itens, &b).is_empty());
}

#[test]
fn mesma_musica_nao_duplica_o_amarelo_do_artista() {
    let b = BloqueiosRepeticao::default();
    let itens = vec![
        item("Canção A", Some("Cantora X"), 6 * 60),
        item("Canção A", Some("Cantora X"), 6 * 60 + 30),
    ];
    let avisos = validar_bloqueios(&itens, &b);
    assert_eq!(avisos.len(), 1, "só o vermelho: {avisos:?}");
    assert_eq!(avisos[0].cor, CorAviso::Vermelho);
}

#[test]
fn codigo_sem_ficheiro_e_branco() {
    let b = BloqueiosRepeticao::default();
    let sem = vec![item_com_codigo("Spot 55", 6 * 60, "55", false)];
    let avisos = validar_bloqueios(&sem, &b);
    assert_eq!(avisos.len(), 1);
    assert_eq!(avisos[0].cor, CorAviso::Branco);
    // Com ficheiro, nada. Sem código, também nada (não é "código
    // sem ficheiro" — é um sorteio).
    let com = vec![item_com_codigo("Spot 55", 6 * 60, "55", true)];
    assert!(validar_bloqueios(&com, &b).is_empty());
    let sorteio = vec![ItemGradeValidacao {
        titulo: "Música".to_string(),
        artista: None,
        minuto_agenda: 6 * 60,
        codigo: None,
        tem_ficheiro: false,
    }];
    assert!(validar_bloqueios(&sorteio, &b).is_empty());
}

fn bloco_manha(ficheiros: usize, exige: bool) -> BlocoParaValidacao {
    BlocoParaValidacao {
        nome: "Manhã".to_string(),
        inicio_agenda: 6 * 60,
        fim_agenda: 9 * 60,
        ficheiros_disponiveis: ficheiros,
        duracao_media_musica_min: 3,
        exige_sem_repetir: exige,
    }
}

#[test]
fn bloco_com_poucos_ficheiros_e_azul() {
    // 06:00–09:00 = 180 min / 3 min = ~60 posições; só 10 ficheiros.
    let aviso = validar_bloco_pode_quebrar(&bloco_manha(10, true)).expect("azul");
    assert_eq!(aviso.cor, CorAviso::Azul);
    assert!(aviso.mensagem.contains("60"), "{}", aviso.mensagem);
    // Com ficheiros que cheguem, nada.
    assert!(validar_bloco_pode_quebrar(&bloco_manha(60, true)).is_none());
    assert!(validar_bloco_pode_quebrar(&bloco_manha(61, true)).is_none());
    // Sem regra de não-repetição, nada — repetir é permitido.
    assert!(validar_bloco_pode_quebrar(&bloco_manha(10, false)).is_none());
    // Sem ficheiros nenhuns, nada — isso é branco, não azul.
    assert!(validar_bloco_pode_quebrar(&bloco_manha(0, true)).is_none());
}

#[test]
fn validar_grade_dia_junta_repeticoes_e_blocos_por_hora() {
    let b = BloqueiosRepeticao::default();
    let itens = vec![
        item("Canção A", Some("X"), 6 * 60),
        item("Canção A", Some("X"), 7 * 60),
    ];
    let blocos = vec![bloco_manha(10, true)];
    let avisos = validar_grade_dia(&itens, &blocos, &b);
    assert_eq!(avisos.len(), 2);
    assert_eq!(avisos[0].cor, CorAviso::Azul, "o azul abre o dia (06:00)");
    assert_eq!(avisos[1].cor, CorAviso::Vermelho);
}
