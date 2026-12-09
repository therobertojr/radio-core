//! Testes dos operadores e permissões (`src/operadores.rs`).
//!
//! Cobre: hash/verificação Argon2, matriz de permissões (31 ações ×
//! 3 níveis, tabela §2 do documento de análise de permissões), falhas de
//! autenticação (senha errada, usuário inexistente/inativo) e banco
//! vazio a criar o Admin inicial com senha temporária.

use radio_core::operadores::{
    hash_senha, pode, verificar_senha, BancoOperadores, NivelOperador, Operador, Permissao, Sessao,
    NOME_ADMIN_INICIAL, SENHA_TEMPORARIA_ADMIN_INICIAL,
};
use std::path::PathBuf;

/// Sessão de teste para um nível, sem passar pelo banco.
fn sessao_de(nivel: NivelOperador) -> Sessao {
    Sessao::nova(Operador {
        id: 1,
        nome: "teste".to_string(),
        nivel,
        hash_senha: String::new(),
        ativo: true,
        trocar_senha: false,
    })
}

/// Caminho temporário único para um banco de teste em ficheiro.
fn caminho_temporario(rotulo: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "operadores-teste-{}-{}.db",
        rotulo,
        std::process::id()
    ))
}

fn apagar(caminho: &PathBuf) {
    let _ = std::fs::remove_file(caminho);
}

// 1. Hash Argon2: verifica a senha certa e recusa a errada.
#[test]
fn hash_verifica_senha_certa_e_recusa_errada() {
    let hash = hash_senha("segredo-da-radio").expect("hash");
    assert!(verificar_senha("segredo-da-radio", &hash));
    assert!(!verificar_senha("segredo-da-radi0", &hash));
    assert!(!verificar_senha("", &hash));
}

// 2. O mesmo sal nunca se repete: dois hashes da mesma senha diferem.
#[test]
fn hash_da_mesma_senha_nunca_se_repete() {
    let a = hash_senha("mesma-senha").expect("hash a");
    let b = hash_senha("mesma-senha").expect("hash b");
    assert_ne!(a, b);
    assert!(verificar_senha("mesma-senha", &a));
    assert!(verificar_senha("mesma-senha", &b));
}

// 3. Hash corrompido ou noutro formato não autentica (não rebenta).
#[test]
fn verificar_senha_com_hash_invalido_devolve_falso() {
    assert!(!verificar_senha("qualquer", "não-é-um-hash"));
    assert!(!verificar_senha("qualquer", ""));
    assert!(!verificar_senha(
        "qualquer",
        "$argon2id$v=19$m=19456,t=2,p=1$abc"
    ));
}

// 4. Matriz de permissões (tabela §2): Admin pode tudo.
#[test]
fn admin_pode_todas_as_31_acoes() {
    let sessao = sessao_de(NivelOperador::Admin);
    for acao in Permissao::todas() {
        assert!(pode(&sessao, acao), "Admin devia poder {acao:?}");
    }
}

// 5. Matriz de permissões: Visitante só vê painéis e exporta relatórios.
#[test]
fn visitante_so_ve_paineis_e_exporta_relatorios() {
    let sessao = sessao_de(NivelOperador::Visitante);
    for acao in Permissao::todas() {
        let esperado = matches!(acao, Permissao::VerPaineis | Permissao::ExportarRelatorios);
        assert_eq!(pode(&sessao, acao), esperado, "Visitante: {acao:?}");
    }
}

// 6. Matriz de permissões: Operador pode 22 ações, negadas 9.
#[test]
fn operador_pode_22_acoes_e_nao_as_9_de_gestao() {
    let sessao = sessao_de(NivelOperador::Operador);
    let permitidas = [
        Permissao::RegistrarPastaExistente,
        Permissao::RegistrarArquivos,
        Permissao::CriarMapasGrades,
        Permissao::PublicarMapaGrade,
        Permissao::CarregarMapaDia,
        Permissao::AdicionarInsercoesFila,
        Permissao::RemoverInsercoesFila,
        Permissao::ReordenarInsercoesFila,
        Permissao::AvancarAudio,
        Permissao::DefinirBlocoInicial,
        Permissao::DispararSpaces,
        Permissao::EditarBotoesSpaces,
        Permissao::PreEscuta,
        Permissao::TocarAudioDasPastas,
        Permissao::EditarPontosAudio,
        Permissao::VerPaineis,
        Permissao::AlterarAparencia,
        Permissao::TravarLayout,
        Permissao::ControlarGravacao,
        Permissao::ExportarRelatorios,
        Permissao::VerLogEventos,
        Permissao::OperarViaRede,
    ];
    assert_eq!(permitidas.len(), 22);
    for acao in Permissao::todas() {
        let esperado = permitidas.contains(&acao);
        assert_eq!(pode(&sessao, acao), esperado, "Operador: {acao:?}");
    }
}

// 7. Matriz de permissões: as 9 ações negadas ao Operador.
#[test]
fn operador_nao_gere_operadores_pastas_codigos_configuracoes() {
    let sessao = sessao_de(NivelOperador::Operador);
    for acao in [
        Permissao::GerirOperadores,
        Permissao::AbrirConfiguracoesGerais,
        Permissao::GerirPastas,
        Permissao::EditarRegistrosArquivos,
        Permissao::GerirCodigos,
        Permissao::BloquearDesbloquearBlocos,
        Permissao::EditarId3,
        Permissao::ConfigurarGravacao,
        Permissao::ApagarGravacoes,
    ] {
        assert!(!pode(&sessao, acao), "Operador não devia poder {acao:?}");
    }
}

// 8. Banco vazio cria o Admin inicial com troca obrigatória.
#[test]
fn banco_vazio_cria_admin_inicial_com_troca_obrigatoria() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    let operadores = banco.listar_operadores().expect("listar");
    assert_eq!(operadores.len(), 1);
    let admin = &operadores[0];
    assert_eq!(admin.nome, NOME_ADMIN_INICIAL);
    assert_eq!(admin.nivel, NivelOperador::Admin);
    assert!(admin.ativo);
    assert!(admin.trocar_senha, "o Admin inicial tem de trocar a senha");
    assert_ne!(admin.hash_senha, SENHA_TEMPORARIA_ADMIN_INICIAL);
    assert!(verificar_senha(
        SENHA_TEMPORARIA_ADMIN_INICIAL,
        &admin.hash_senha
    ));
}

// 9. O Admin inicial autentica com a senha temporária.
#[test]
fn admin_inicial_autentica_com_senha_temporaria() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    let sessao = banco
        .autenticar(NOME_ADMIN_INICIAL, SENHA_TEMPORARIA_ADMIN_INICIAL)
        .expect("autenticar");
    assert_eq!(sessao.operador.nome, NOME_ADMIN_INICIAL);
    assert!(sessao.operador.trocar_senha);
    assert!(sessao.inicio > 0);
}

// 10. Trocar a senha limpa a obrigatoriedade e a antiga deixa de valer.
#[test]
fn alterar_senha_limpa_troca_obrigatoria() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    banco
        .alterar_senha(
            NOME_ADMIN_INICIAL,
            SENHA_TEMPORARIA_ADMIN_INICIAL,
            "nova-senha-forte",
        )
        .expect("alterar senha");
    assert!(banco
        .autenticar(NOME_ADMIN_INICIAL, SENHA_TEMPORARIA_ADMIN_INICIAL)
        .is_err());
    let sessao = banco
        .autenticar(NOME_ADMIN_INICIAL, "nova-senha-forte")
        .expect("autenticar com a nova senha");
    assert!(!sessao.operador.trocar_senha);
}

// 11. Falha de autenticação: senha errada.
#[test]
fn autenticar_com_senha_errada_falha() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    let erro = banco
        .autenticar(NOME_ADMIN_INICIAL, "senha-errada")
        .expect_err("devia falhar");
    assert!(erro.contains("Senha incorreta"), "{erro}");
}

// 12. Falha de autenticação: usuário inexistente.
#[test]
fn autenticar_usuario_inexistente_falha() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    let erro = banco
        .autenticar("ninguem", "qualquer")
        .expect_err("devia falhar");
    assert!(erro.contains("não encontrado"), "{erro}");
}

// 13. Falha de autenticação: usuário desativado não entra.
#[test]
fn autenticar_usuario_desativado_falha() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    banco
        .criar_operador("locutor", "senha123", NivelOperador::Operador)
        .expect("criar");
    banco.desativar("locutor").expect("desativar");
    let erro = banco
        .autenticar("locutor", "senha123")
        .expect_err("devia falhar");
    assert!(erro.contains("desativado"), "{erro}");
    banco.ativar("locutor").expect("ativar");
    assert!(banco.autenticar("locutor", "senha123").is_ok());
}

// 14. Não é possível desativar o último administrador ativo.
#[test]
fn nao_da_para_desativar_o_ultimo_admin() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    let erro = banco
        .desativar(NOME_ADMIN_INICIAL)
        .expect_err("devia recusar");
    assert!(erro.contains("último administrador"), "{erro}");
    banco
        .criar_operador("admin2", "senha123", NivelOperador::Admin)
        .expect("criar segundo admin");
    banco
        .desativar(NOME_ADMIN_INICIAL)
        .expect("com dois admins, desativa");
    assert!(banco
        .autenticar(NOME_ADMIN_INICIAL, SENHA_TEMPORARIA_ADMIN_INICIAL)
        .is_err());
}

// 15. Criar operador: nome repetido, nome vazio e senha curta falham.
#[test]
fn criar_operador_rejeita_nome_repetido_vazio_e_senha_curta() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    banco
        .criar_operador("maria", "senha123", NivelOperador::Operador)
        .expect("criar maria");
    assert!(banco
        .criar_operador("maria", "outra123", NivelOperador::Operador)
        .is_err());
    assert!(banco
        .criar_operador("   ", "senha123", NivelOperador::Operador)
        .is_err());
    assert!(banco
        .criar_operador("joao", "abc", NivelOperador::Operador)
        .is_err());
    let operadores = banco.listar_operadores().expect("listar");
    assert_eq!(operadores.len(), 2, "só admin + maria");
}

// 16. Listar devolve por ordem de nome; buscar encontra por nome exato.
#[test]
fn listar_por_nome_e_buscar_por_nome_exato() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    banco
        .criar_operador("zeca", "senha123", NivelOperador::Visitante)
        .expect("criar zeca");
    banco
        .criar_operador("ana", "senha123", NivelOperador::Operador)
        .expect("criar ana");
    let nomes: Vec<String> = banco
        .listar_operadores()
        .expect("listar")
        .into_iter()
        .map(|op| op.nome)
        .collect();
    assert_eq!(nomes, vec!["admin", "ana", "zeca"]);
    let ana = banco.buscar("ana").expect("buscar").expect("ana existe");
    assert_eq!(ana.nivel, NivelOperador::Operador);
    assert!(
        banco.buscar("ANA").expect("buscar").is_none(),
        "nome é exato"
    );
}

// 17. Alterar senha com a senha atual errada falha e não muda nada.
#[test]
fn alterar_senha_com_atual_errada_falha() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    let erro = banco
        .alterar_senha(NOME_ADMIN_INICIAL, "errada", "nova-senha")
        .expect_err("devia falhar");
    assert!(erro.contains("incorreta"), "{erro}");
    assert!(banco
        .autenticar(NOME_ADMIN_INICIAL, SENHA_TEMPORARIA_ADMIN_INICIAL)
        .is_ok());
}

// 18. O banco em ficheiro persiste entre aberturas.
#[test]
fn banco_em_ficheiro_persiste_entre_aberturas() {
    let caminho = caminho_temporario("persiste");
    apagar(&caminho);
    {
        let banco = BancoOperadores::abrir(&caminho).expect("abrir");
        banco
            .criar_operador("noite", "senha123", NivelOperador::Operador)
            .expect("criar");
    }
    {
        let banco = BancoOperadores::abrir(&caminho).expect("reabrir");
        let operadores = banco.listar_operadores().expect("listar");
        assert_eq!(operadores.len(), 2, "admin + noite, sem duplicar o admin");
        assert!(banco.autenticar("noite", "senha123").is_ok());
    }
    apagar(&caminho);
}

// 19. sem_hash apaga o hash sem tocar no operador guardado.
#[test]
fn sem_hash_apaga_o_hash_para_a_ui() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    let admin = banco
        .buscar(NOME_ADMIN_INICIAL)
        .expect("buscar")
        .expect("admin existe");
    let para_ui = admin.sem_hash();
    assert!(para_ui.hash_senha.is_empty());
    assert_eq!(para_ui.nome, admin.nome);
    assert!(!admin.hash_senha.is_empty(), "o original mantém o hash");
}

// 20. O Admin repõe a senha de um operador sem a senha atual; a
// senha reposta é temporária (troca obrigatória no próximo login).
#[test]
fn admin_repoe_senha_sem_a_senha_atual_e_marca_troca_obrigatoria() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    banco
        .criar_operador("locutor", "senha-antiga", NivelOperador::Operador)
        .expect("criar");
    let sessao_admin = banco
        .autenticar(NOME_ADMIN_INICIAL, SENHA_TEMPORARIA_ADMIN_INICIAL)
        .expect("autenticar admin");
    banco
        .repor_senha(&sessao_admin, "locutor", "senha-reposta")
        .expect("repor senha");
    assert!(banco.autenticar("locutor", "senha-antiga").is_err());
    let sessao = banco
        .autenticar("locutor", "senha-reposta")
        .expect("autenticar com a senha reposta");
    assert!(sessao.operador.trocar_senha, "a senha reposta é temporária");
}

// 21. Um Operador não pode repor a senha de ninguém (nem a própria
// por este caminho — para a própria usa-se `alterar_senha`).
#[test]
fn operador_nao_pode_repor_senha() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    banco
        .criar_operador("locutor", "senha123", NivelOperador::Operador)
        .expect("criar");
    let sessao_operador = banco
        .autenticar("locutor", "senha123")
        .expect("autenticar locutor");
    let erro = banco
        .repor_senha(&sessao_operador, NOME_ADMIN_INICIAL, "nova-senha")
        .expect_err("devia recusar");
    assert!(erro.contains("Só um administrador"), "{erro}");
    assert!(banco
        .autenticar(NOME_ADMIN_INICIAL, SENHA_TEMPORARIA_ADMIN_INICIAL)
        .is_ok());
}

// 22. Repor senha: usuário inexistente e senha curta falham.
#[test]
fn repor_senha_rejeita_inexistente_e_senha_curta() {
    let banco = BancoOperadores::abrir_em_memoria().expect("banco");
    let sessao_admin = banco
        .autenticar(NOME_ADMIN_INICIAL, SENHA_TEMPORARIA_ADMIN_INICIAL)
        .expect("autenticar admin");
    assert!(banco
        .repor_senha(&sessao_admin, "ninguem", "senha123")
        .is_err());
    assert!(banco
        .repor_senha(&sessao_admin, NOME_ADMIN_INICIAL, "abc")
        .is_err());
    assert!(banco
        .autenticar(NOME_ADMIN_INICIAL, SENHA_TEMPORARIA_ADMIN_INICIAL)
        .is_ok());
}
