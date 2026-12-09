//! Testes do cadastro de clientes e de contratos (OPEC mínimo,
//! P0-11): CRUD com as regras de remoção, validação de IDs/datas e
//! geração do mapa do dia (dias da semana, pares/ímpares, janela de
//! validade, ordenação por hora).
//!
//! Datas de referência (confirmadas no calendário):
//! - 2026-12-07 = segunda-feira; 2026-12-08 = terça-feira;
//! - 2026-12-09 = quarta-feira; 2026-12-12 = sábado;
//! - 2026-12-13 = domingo; 2026-12-14 = segunda-feira.

use radio_core::clientes::CadastroClientes;
use radio_core::contratos::{
    dia_da_semana, formatar_mapa_dia, gerar_mapa_dia, nome_ficheiro_mapa_dia, CadastroContratos,
    Contrato, Paridade, ProgramacaoContrato,
};
use radio_core::map_parser::parse_map;

/// Dias da semana, todos os dias: Dom–Sáb marcados.
fn todos_os_dias() -> [bool; 7] {
    [true; 7]
}

/// Só segunda a sexta.
fn dias_uteis() -> [bool; 7] {
    // 0 = Dom, 1 = Seg, …, 5 = Sex, 6 = Sáb.
    [false, true, true, true, true, true, false]
}

fn contrato_teste() -> Contrato {
    Contrato::novo(
        "55",
        "CLI-0001",
        "Cliente X — campanha de dezembro",
        "Comércio",
        "2026-12-01",
        "2026-12-31",
        "João Vendedor",
        "Agência Central",
        "Supermercado",
        60,
    )
    .expect("contrato de teste válido")
}

fn programacao_teste() -> ProgramacaoContrato {
    ProgramacaoContrato::nova(
        "2026-12-07",
        "2026-12-13",
        2,
        dias_uteis(),
        Paridade::Todos,
        &["07:00".to_string(), "12:30".to_string()],
    )
    .expect("programação de teste válida")
}

// ─── Dias da semana ─────────────────────────────────────────────────

#[test]
fn dia_da_semana_confere_com_o_calendario() {
    assert_eq!(dia_da_semana("2026-12-06"), Some(0)); // domingo
    assert_eq!(dia_da_semana("2026-12-07"), Some(1)); // segunda
    assert_eq!(dia_da_semana("2026-12-09"), Some(3)); // quarta
    assert_eq!(dia_da_semana("2026-12-12"), Some(6)); // sábado
    assert_eq!(dia_da_semana("2026-12-13"), Some(0)); // domingo
    assert_eq!(dia_da_semana("2027-01-01"), Some(5)); // sexta
    assert_eq!(dia_da_semana("2026-13-01"), None); // mês inválido
    assert_eq!(dia_da_semana("não-é-data"), None);
}

// ─── Clientes ───────────────────────────────────────────────────────

#[test]
fn cliente_adicionar_atribui_id_sequencial_e_exige_nome() {
    let mut cadastro = CadastroClientes::novo();
    let a = cadastro.adicionar("Padaria do Zé").unwrap();
    assert_eq!(a.id, "CLI-0001");
    let b = cadastro.adicionar("Mercado Central").unwrap();
    assert_eq!(b.id, "CLI-0002");
    assert_eq!(cadastro.clientes.len(), 2);
    assert!(cadastro.adicionar("   ").is_err());
    assert_eq!(cadastro.clientes.len(), 2);
}

#[test]
fn cliente_editar_muda_os_dados_mas_nao_o_id() {
    let mut cadastro = CadastroClientes::novo();
    let mut cliente = cadastro.adicionar("Padaria do Zé").unwrap();
    cliente.cidade = "Ivaiporã".to_string();
    cliente.uf = "PR".to_string();
    cliente.cnpj = "12.345.678/0001-90".to_string();
    cadastro.editar(cliente).unwrap();
    let lido = cadastro.procurar("CLI-0001").unwrap().clone();
    assert_eq!(lido.cidade, "Ivaiporã");
    assert_eq!(lido.uf, "PR");
    // Nome vazio é recusado na edição.
    let mut sem_nome = lido.clone();
    sem_nome.nome = "  ".to_string();
    assert!(cadastro.editar(sem_nome).is_err());
    // Cliente inexistente é recusado.
    let mut fantasma = lido.clone();
    fantasma.id = "CLI-9999".to_string();
    assert!(cadastro.editar(fantasma).is_err());
}

#[test]
fn cliente_so_remove_depois_de_removidos_os_contratos() {
    let mut cadastro = CadastroClientes::novo();
    cadastro.adicionar("Padaria do Zé").unwrap();
    // Com 1 contrato, a remoção é recusada com mensagem clara.
    let erro = cadastro.remover("CLI-0001", 1).unwrap_err();
    assert!(erro.contains("não pode ser removido"), "erro: {erro}");
    assert!(erro.contains("1 contrato"), "erro: {erro}");
    assert!(cadastro.procurar("CLI-0001").is_some());
    // Sem contratos, remove.
    assert!(cadastro.remover("CLI-0001", 0).unwrap());
    assert!(cadastro.procurar("CLI-0001").is_none());
    // Remover outra vez não remove nada (não é erro).
    assert!(!cadastro.remover("CLI-0001", 0).unwrap());
}

#[test]
fn clientes_json_ida_e_volta_e_ficheiro_inexistente() {
    let mut cadastro = CadastroClientes::novo();
    let mut cliente = cadastro.adicionar("Padaria do Zé").unwrap();
    cliente.razao_social = "Padaria do Zé Ltda.".to_string();
    cliente.telefones = "(43) 99999-0001".to_string();
    cadastro.editar(cliente).unwrap();
    let json = cadastro.guardar_em_json().unwrap();
    let lido = CadastroClientes::carregar_de_json(&json).unwrap();
    assert_eq!(lido, cadastro);
    // JSON inválido é erro; cliente sem nome é erro.
    assert!(CadastroClientes::carregar_de_json("{isto não é json").is_err());
    assert!(CadastroClientes::carregar_de_json(
        r#"{"versao":1,"clientes":[{"id":"CLI-0001","nome":"  "}]}"#
    )
    .is_err());
    // Ficheiro inexistente → cadastro vazio (não é erro).
    let vazio =
        CadastroClientes::carregar_de_ficheiro("/tmp/cadastro-clientes-que-nao-existe.json")
            .unwrap();
    assert!(vazio.clientes.is_empty());
}

// ─── Contratos: validação ───────────────────────────────────────────

#[test]
fn contrato_novo_valida_id_titulo_validade_e_total() {
    // Título vazio.
    assert!(Contrato::novo(
        "55",
        "CLI-0001",
        "  ",
        "Comércio",
        "2026-12-01",
        "2026-12-31",
        "",
        "",
        "",
        60
    )
    .is_err());
    // Sem cliente.
    assert!(Contrato::novo(
        "55",
        " ",
        "Campanha",
        "Comércio",
        "2026-12-01",
        "2026-12-31",
        "",
        "",
        "",
        60
    )
    .is_err());
    // Total 0.
    assert!(Contrato::novo(
        "55",
        "CLI-0001",
        "Campanha",
        "Comércio",
        "2026-12-01",
        "2026-12-31",
        "",
        "",
        "",
        0
    )
    .is_err());
    // Fim da validade antes do início.
    assert!(Contrato::novo(
        "55",
        "CLI-0001",
        "Campanha",
        "Comércio",
        "2026-12-31",
        "2026-12-01",
        "",
        "",
        "",
        60
    )
    .is_err());
    // Data impossível (30 de fevereiro não existe).
    assert!(Contrato::novo(
        "55",
        "CLI-0001",
        "Campanha",
        "Comércio",
        "2026-02-30",
        "2026-12-31",
        "",
        "",
        "",
        60
    )
    .is_err());
    // 29 de fevereiro de 2027 não existe (2027 não é bissexto)…
    assert!(Contrato::novo(
        "55",
        "CLI-0001",
        "Campanha",
        "Comércio",
        "2027-02-29",
        "2027-03-01",
        "",
        "",
        "",
        60
    )
    .is_err());
    // …mas 29 de fevereiro de 2028 existe (2028 é bissexto).
    assert!(Contrato::novo(
        "55",
        "CLI-0001",
        "Campanha",
        "Comércio",
        "2028-02-29",
        "2028-03-01",
        "",
        "",
        "",
        60
    )
    .is_ok());
}

#[test]
fn contrato_id_segue_as_regras_de_codigo_de_ficheiro() {
    // Reservados não podem ser ID de contrato.
    for reservado in ["VH", "VHC", "HC", "TEMP"] {
        assert!(
            Contrato::novo(
                reservado,
                "CLI-0001",
                "Campanha",
                "Comércio",
                "2026-12-01",
                "2026-12-31",
                "",
                "",
                "",
                60
            )
            .is_err(),
            "{reservado} devia ser recusado como ID"
        );
    }
    // Símbolos e espaços não podem.
    assert!(Contrato::novo(
        "55-A",
        "CLI-0001",
        "Campanha",
        "Comércio",
        "2026-12-01",
        "2026-12-31",
        "",
        "",
        "",
        60
    )
    .is_err());
    // Mais de 10 caracteres não pode.
    assert!(Contrato::novo(
        "ABCDEFGHIJK",
        "CLI-0001",
        "Campanha",
        "Comércio",
        "2026-12-01",
        "2026-12-31",
        "",
        "",
        "",
        60
    )
    .is_err());
    // Minúsculas normalizam para maiúsculas; zeros à esquerda dos
    // numéricos são ignorados ("0055" é o mesmo ID que "55").
    let contrato = Contrato::novo(
        "ab12",
        "CLI-0001",
        "Campanha",
        "Comércio",
        "2026-12-01",
        "2026-12-31",
        "",
        "",
        "",
        60,
    )
    .unwrap();
    assert_eq!(contrato.id, "AB12");
    let numerico = Contrato::novo(
        "0055",
        "CLI-0001",
        "Campanha",
        "Comércio",
        "2026-12-01",
        "2026-12-31",
        "",
        "",
        "",
        60,
    )
    .unwrap();
    assert_eq!(numerico.id, "55");
}

#[test]
fn contrato_id_unico_entre_contratos() {
    let mut cadastro = CadastroContratos::novo();
    cadastro.adicionar(contrato_teste()).unwrap();
    // Mesmo ID (e "0055" = "55") é recusado.
    let duplicado = Contrato::novo(
        "0055",
        "CLI-0002",
        "Outra campanha",
        "Comércio",
        "2026-12-01",
        "2026-12-31",
        "",
        "",
        "",
        10,
    )
    .unwrap();
    let erro = cadastro.adicionar(duplicado).unwrap_err();
    assert!(erro.contains("Já existe um contrato"), "erro: {erro}");
    assert_eq!(cadastro.contratos.len(), 1);
}

// ─── Contratos: programação ─────────────────────────────────────────

#[test]
fn programacao_valida_lancar_dias_e_horarios() {
    // Nº de horários diferente do "Lançar" é recusado.
    let erro = ProgramacaoContrato::nova(
        "2026-12-07",
        "2026-12-13",
        3,
        dias_uteis(),
        Paridade::Todos,
        &["07:00".to_string(), "12:30".to_string()],
    )
    .unwrap_err();
    assert!(erro.contains("Lançar"), "erro: {erro}");
    // Nenhum dia da semana marcado é recusado.
    assert!(ProgramacaoContrato::nova(
        "2026-12-07",
        "2026-12-13",
        1,
        [false; 7],
        Paridade::Todos,
        &["07:00".to_string()],
    )
    .is_err());
    // "Lançar" 0 é recusado.
    assert!(ProgramacaoContrato::nova(
        "2026-12-07",
        "2026-12-13",
        0,
        dias_uteis(),
        Paridade::Todos,
        &[],
    )
    .is_err());
    // Fim antes do início é recusado.
    assert!(ProgramacaoContrato::nova(
        "2026-12-13",
        "2026-12-07",
        1,
        dias_uteis(),
        Paridade::Todos,
        &["07:00".to_string()],
    )
    .is_err());
    // Horário inválido é recusado.
    assert!(ProgramacaoContrato::nova(
        "2026-12-07",
        "2026-12-13",
        1,
        dias_uteis(),
        Paridade::Todos,
        &["25:00".to_string()],
    )
    .is_err());
    // Horários fora de ordem ficam ordenados ao guardar.
    let prog = ProgramacaoContrato::nova(
        "2026-12-07",
        "2026-12-13",
        2,
        dias_uteis(),
        Paridade::Todos,
        &["12:30".to_string(), "07:00".to_string()],
    )
    .unwrap();
    assert_eq!(prog.horarios, vec!["07:00", "12:30"]);
}

#[test]
fn programacao_fora_da_vigencia_do_contrato_e_recusada() {
    let mut cadastro = CadastroContratos::novo();
    cadastro.adicionar(contrato_teste()).unwrap();
    // O contrato vale 01–31/12/2026: programar em novembro sai fora.
    let fora = ProgramacaoContrato::nova(
        "2026-11-30",
        "2026-12-05",
        1,
        todos_os_dias(),
        Paridade::Todos,
        &["07:00".to_string()],
    )
    .unwrap();
    let erro = cadastro.adicionar_programacao("55", fora).unwrap_err();
    assert!(erro.contains("validade do contrato"), "erro: {erro}");
    assert!(cadastro.procurar("55").unwrap().programacao.is_empty());
    // Dentro da vigência, entra.
    cadastro
        .adicionar_programacao("55", programacao_teste())
        .unwrap();
    assert_eq!(cadastro.procurar("55").unwrap().programacao.len(), 1);
}

#[test]
fn contrato_so_remove_depois_de_removida_a_programacao() {
    let mut cadastro = CadastroContratos::novo();
    cadastro.adicionar(contrato_teste()).unwrap();
    cadastro
        .adicionar_programacao("55", programacao_teste())
        .unwrap();
    // Com programação, a remoção é recusada com mensagem clara.
    let erro = cadastro.remover("55").unwrap_err();
    assert!(erro.contains("não pode ser removido"), "erro: {erro}");
    assert!(erro.contains("programação"), "erro: {erro}");
    assert!(cadastro.procurar("55").is_some());
    // Depois de remover a programação, remove.
    assert!(cadastro.remover_programacao("55", 0).unwrap());
    assert!(cadastro.remover("55").unwrap());
    assert!(cadastro.procurar("55").is_none());
}

#[test]
fn contrato_editar_preserva_a_programacao() {
    let mut cadastro = CadastroContratos::novo();
    cadastro.adicionar(contrato_teste()).unwrap();
    cadastro
        .adicionar_programacao("55", programacao_teste())
        .unwrap();
    // A edição traz o contrato sem programação (como a UI edita só
    // os dados) — a programação existente não se perde.
    let mut editado = contrato_teste();
    editado.titulo = "Cliente X — campanha de dezembro (revista)".to_string();
    cadastro.editar(editado).unwrap();
    let lido = cadastro.procurar("55").unwrap();
    assert!(lido.titulo.contains("revista"));
    assert_eq!(lido.programacao.len(), 1);
}

#[test]
fn contratos_json_ida_e_volta_e_duplicados() {
    let mut cadastro = CadastroContratos::novo();
    cadastro.adicionar(contrato_teste()).unwrap();
    cadastro
        .adicionar_programacao("55", programacao_teste())
        .unwrap();
    let json = cadastro.guardar_em_json().unwrap();
    let lido = CadastroContratos::carregar_de_json(&json).unwrap();
    assert_eq!(lido, cadastro);
    // ID duplicado no ficheiro é erro.
    let json_dois = format!(
        "{{\"versao\":1,\"contratos\":[{},{}]}}",
        serde_json::to_string(&contrato_teste()).unwrap(),
        serde_json::to_string(&contrato_teste()).unwrap()
    );
    assert!(CadastroContratos::carregar_de_json(&json_dois).is_err());
    // Contrato inválido no ficheiro é erro.
    assert!(CadastroContratos::carregar_de_json(
        r#"{"versao":1,"contratos":[{"id":"VH","cliente_id":"CLI-0001","titulo":"X","valido_de":"2026-12-01","valido_ate":"2026-12-31","total_insercoes":10}]}"#
    )
    .is_err());
    // Ficheiro inexistente → cadastro vazio.
    let vazio =
        CadastroContratos::carregar_de_ficheiro("/tmp/cadastro-contratos-que-nao-existe.json")
            .unwrap();
    assert!(vazio.contratos.is_empty());
}

// ─── Geração do mapa do dia ─────────────────────────────────────────

#[test]
fn mapa_do_dia_respeita_dias_da_semana() {
    let mut cadastro = CadastroContratos::novo();
    cadastro.adicionar(contrato_teste()).unwrap();
    cadastro
        .adicionar_programacao("55", programacao_teste())
        .unwrap();
    let contratos = &cadastro.contratos;
    // Quarta-feira (09/12, dia útil): 2 inserções.
    let quarta = gerar_mapa_dia("2026-12-09", contratos);
    assert_eq!(quarta.len(), 2);
    assert_eq!(quarta[0].hora, "07:00");
    assert_eq!(quarta[1].hora, "12:30");
    assert!(quarta.iter().all(|i| i.codigo == "55"));
    // Sábado (12/12): dias úteis só — nada.
    assert!(gerar_mapa_dia("2026-12-12", contratos).is_empty());
    // Domingo (13/12): nada (a programação vai até 13/12, mas o
    // domingo não está marcado).
    assert!(gerar_mapa_dia("2026-12-13", contratos).is_empty());
    // Segunda (14/12): fora do período da programação — nada.
    assert!(gerar_mapa_dia("2026-12-14", contratos).is_empty());
}

#[test]
fn mapa_do_dia_respeita_paridade_dos_dias() {
    let mut cadastro = CadastroContratos::novo();
    let mut contrato = contrato_teste();
    contrato.id = "62".to_string();
    cadastro.adicionar(contrato).unwrap();
    let pares = ProgramacaoContrato::nova(
        "2026-12-07",
        "2026-12-14",
        1,
        todos_os_dias(),
        Paridade::Pares,
        &["08:00".to_string()],
    )
    .unwrap();
    cadastro.adicionar_programacao("62", pares).unwrap();
    let impares = ProgramacaoContrato::nova(
        "2026-12-07",
        "2026-12-14",
        1,
        todos_os_dias(),
        Paridade::Impares,
        &["09:00".to_string()],
    )
    .unwrap();
    let mut outro = contrato_teste();
    outro.id = "63".to_string();
    cadastro.adicionar(outro).unwrap();
    cadastro.adicionar_programacao("63", impares).unwrap();
    let contratos = &cadastro.contratos;
    // 08/12 (dia par): só o "62" às 08:00.
    let dia_par = gerar_mapa_dia("2026-12-08", contratos);
    assert_eq!(dia_par.len(), 1);
    assert_eq!(dia_par[0].codigo, "62");
    // 09/12 (dia ímpar): só o "63" às 09:00.
    let dia_impar = gerar_mapa_dia("2026-12-09", contratos);
    assert_eq!(dia_impar.len(), 1);
    assert_eq!(dia_impar[0].codigo, "63");
}

#[test]
fn mapa_do_dia_respeita_a_janela_de_validade_do_contrato() {
    let mut cadastro = CadastroContratos::novo();
    cadastro.adicionar(contrato_teste()).unwrap(); // vale 01–31/12/2026
    cadastro
        .adicionar_programacao("55", programacao_teste())
        .unwrap();
    let contratos = &cadastro.contratos;
    // Antes do início da validade: nada.
    assert!(gerar_mapa_dia("2026-11-30", contratos).is_empty());
    // Depois do fim da validade: nada.
    assert!(gerar_mapa_dia("2027-01-01", contratos).is_empty());
    // Data inválida: nada (não rebenta).
    assert!(gerar_mapa_dia("2026-02-30", contratos).is_empty());
    // Contrato sem programação não gera nada.
    let mut so_contrato = CadastroContratos::novo();
    so_contrato.adicionar(contrato_teste()).unwrap();
    assert!(gerar_mapa_dia("2026-12-09", &so_contrato.contratos).is_empty());
}

#[test]
fn mapa_do_dia_ordena_por_hora_e_por_codigo() {
    let mut cadastro = CadastroContratos::novo();
    let mut a = contrato_teste();
    a.id = "70".to_string();
    cadastro.adicionar(a).unwrap();
    let mut b = contrato_teste();
    b.id = "55".to_string();
    cadastro.adicionar(b).unwrap();
    for id in ["70", "55"] {
        let prog = ProgramacaoContrato::nova(
            "2026-12-07",
            "2026-12-13",
            2,
            dias_uteis(),
            Paridade::Todos,
            // Horários fora de ordem de propósito.
            &["18:00".to_string(), "07:00".to_string()],
        )
        .unwrap();
        cadastro.adicionar_programacao(id, prog).unwrap();
    }
    let dia = gerar_mapa_dia("2026-12-09", &cadastro.contratos);
    assert_eq!(dia.len(), 4);
    let linhas: Vec<(&str, &str)> = dia
        .iter()
        .map(|i| (i.hora.as_str(), i.codigo.as_str()))
        .collect();
    assert_eq!(
        linhas,
        vec![
            ("07:00", "55"),
            ("07:00", "70"),
            ("18:00", "55"),
            ("18:00", "70")
        ]
    );
}

#[test]
fn mapa_do_dia_formatado_e_legivel_pelo_parser() {
    let mut cadastro = CadastroContratos::novo();
    cadastro.adicionar(contrato_teste()).unwrap();
    cadastro
        .adicionar_programacao("55", programacao_teste())
        .unwrap();
    let dia = gerar_mapa_dia("2026-12-09", &cadastro.contratos);
    let texto = formatar_mapa_dia("2026-12-09", &dia);
    assert!(texto.contains("# Mapa comercial — 2026-12-09"));
    assert!(texto.contains("07:00 55\n"));
    assert!(texto.contains("12:30 55\n"));
    // O texto gerado volta a ler-se com o parser canónico, sem erros.
    let (mapa, erros) = parse_map(&texto);
    assert!(erros.is_empty(), "erros: {erros:?}");
    assert_eq!(mapa.entries.len(), 2);
    assert_eq!(mapa.entries[0].hour, 7);
    assert_eq!(mapa.entries[0].minute, 0);
    assert_eq!(mapa.entries[0].items[0].raw, "55");
    assert_eq!(mapa.entries[1].hour, 12);
    assert_eq!(mapa.entries[1].minute, 30);
    // Dia sem inserções: só o cabeçalho — também lê sem erros.
    let vazio = formatar_mapa_dia("2026-12-12", &[]);
    let (mapa_vazio, erros_vazio) = parse_map(&vazio);
    assert!(erros_vazio.is_empty(), "erros: {erros_vazio:?}");
    assert!(mapa_vazio.entries.is_empty());
    assert_eq!(
        nome_ficheiro_mapa_dia("2026-12-09"),
        "comercial-2026-12-09.txt"
    );
}

#[test]
fn insercoes_programadas_contam_dias_cobertos_vezes_horarios() {
    let mut contrato = contrato_teste();
    // 07–13/12, dias úteis, 2 horários/dia: seg–sex = 5 dias × 2 = 10.
    contrato.programacao.push(programacao_teste());
    assert_eq!(contrato.insercoes_programadas(), 10);
    // + programação de dias pares 07–14/12, todos os dias, 1 horário:
    // dias pares 08, 10, 12, 14 = 4 dias × 1 = 4. Total 14.
    let pares = ProgramacaoContrato::nova(
        "2026-12-07",
        "2026-12-14",
        1,
        todos_os_dias(),
        Paridade::Pares,
        &["08:00".to_string()],
    )
    .unwrap();
    contrato.programacao.push(pares);
    assert_eq!(contrato.insercoes_programadas(), 14);
}
