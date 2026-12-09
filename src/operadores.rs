//! Operadores e permissões — login local da suíte (`src/operadores.rs`).
//!
//! Cobre os achados AU-C3 (não existe login), AU-A1 (o "admin" era uma
//! caixa de seleção sem senha nem sessão) e AU-M12/AU-M41 (persistência
//! e documentação de operadores) do plano de auditoria, e implementa a
//! decisão D1: três níveis — **Admin, Operador, Visitante** — com
//! operadores guardados num banco de dados local SQLite
//! (`operadores.db`, via `rusqlite` embutido) e senhas com hash Argon2
//! (nunca em texto claro).
//!
//! A matriz de permissões é a tabela do §2 do documento de análise
//! de permissões (31 ações), modelada nas permissões
//! de usuário da automação de referência e comprimida em 3 perfis
//! fixos. Exceções por operador ficam para uma fase posterior.
//!
//! # O que este módulo NÃO faz (fica para os outros esquadrões)
//!
//! - Não tem UI: as telas de login e a ligação aos 3 apps são feitas
//!   por outro esquadrão, que chama [`BancoOperadores::autenticar`] e
//!   guarda a [`Sessao`] devolvida.
//! - Não toca no motor de playout: o esquadrão do agendador liga a
//!   sessão ao log de execução através de
//!   `PlayoutEngine::definir_operador` (ver o contrato de interface
//!   em `decisoes-execucao.md`). Sem operador identificado, o log
//!   registra `"sem operador"`.
//! - Não impõe expiração de sessão por tempo: a sessão expira ao
//!   fechar o programa (regra transversal da tabela §2).
//!
//! # Admin inicial
//!
//! Se o banco estiver vazio ao abrir, é criado automaticamente um
//! operador [`NOME_ADMIN_INICIAL`] com a senha temporária
//! [`SENHA_TEMPORARIA_ADMIN_INICIAL`] e com troca obrigatória no
//! primeiro login (o campo [`Operador::trocar_senha`] vem a `true` e
//! a UI deve forçar a troca antes de deixar operar). A senha
//! temporária está documentada aqui, no relatório da fatia e em
//! `decisoes-execucao.md` — o Roberto confirma-a de manhã e define
//! a senha definitiva. **Trocar a senha do Admin é o primeiro passo
//! depois de instalar a suíte.**
//!
//! # Regras de validação
//!
//! - Nome de operador: não vazio (depois de aparar espaços), no
//!   máximo 64 caracteres, único no banco.
//! - Senha: no mínimo [`TAMANHO_MINIMO_SENHA`] caracteres.
//! - Não é possível desativar o último administrador ativo (tem de
//!   existir sempre ao menos um administrador).
//! - As ações marcadas na tabela §2 como "só o próprio" (botões dos
//!   Spaces, aparência e layout — só os próprios; log de eventos —
//!   só o próprio turno) devolvem `true` em [`pode`]: o filtro "só o
//!   próprio" é aplicado por quem chama, que sabe de quem são os
//!   botões/o layout/o turno em causa. O Visitante nunca opera o ar
//!   e não aparece no log como operador de ação — só como leitor.
//!
//! # Segurança
//!
//! - O [`Operador::hash_senha`] nunca sai do backend: para mostrar
//!   um operador na UI, usar [`Operador::sem_hash`], que devolve uma
//!   cópia com o hash apagado.
//! - As mensagens de erro de [`BancoOperadores::autenticar`]
//!   distinguem "operador não encontrado" de "senha incorreta": o
//!   nome é escolhido numa lista visível na tela de login, por isso
//!   revelar que o nome não existe não entrega nada a um atacante.

use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use rand_core::OsRng;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Nome do ficheiro do banco de dados de operadores.
pub const NOME_FICHEIRO_BANCO: &str = "operadores.db";

/// Nome do operador administrador criado quando o banco está vazio.
pub const NOME_ADMIN_INICIAL: &str = "admin";

/// Senha temporária do administrador inicial.
///
/// **Documentada de propósito** (ver o cabeçalho do módulo): a troca
/// é obrigatória no primeiro login ([`Operador::trocar_senha`]).
/// O Roberto confirma-a de manhã e define a senha definitiva.
pub const SENHA_TEMPORARIA_ADMIN_INICIAL: &str = "admin123";

/// Tamanho mínimo de uma senha, em caracteres.
pub const TAMANHO_MINIMO_SENHA: usize = 4;

/// Tamanho máximo do nome de um operador, em caracteres.
pub const TAMANHO_MAXIMO_NOME: usize = 64;

/// Nível de um operador (decisão D1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NivelOperador {
    /// Pode tudo, incluindo gerir operadores, pastas, códigos,
    /// configurações e limpeza de gravações.
    Admin,
    /// Opera o ar (fila, mapa do dia, Spaces, gravação) e edita
    /// mapas/grades; não gere operadores, pastas, códigos nem
    /// configurações.
    Operador,
    /// Somente leitura: vê painéis e exporta relatórios; não opera
    /// o ar, não edita nada, não pré-escuta nem ouve áudio.
    Visitante,
}

impl NivelOperador {
    /// Os três níveis, pela ordem da tabela §2.
    pub fn todos() -> [NivelOperador; 3] {
        [NivelOperador::Admin, NivelOperador::Operador, NivelOperador::Visitante]
    }

    /// Texto guardado na coluna `nivel` do banco.
    pub fn como_texto(self) -> &'static str {
        match self {
            NivelOperador::Admin => "admin",
            NivelOperador::Operador => "operador",
            NivelOperador::Visitante => "visitante",
        }
    }

    /// Lê o texto guardado no banco. Devolve `None` se for desconhecido.
    pub fn de_texto(texto: &str) -> Option<NivelOperador> {
        match texto {
            "admin" => Some(NivelOperador::Admin),
            "operador" => Some(NivelOperador::Operador),
            "visitante" => Some(NivelOperador::Visitante),
            _ => None,
        }
    }
}

/// Um operador da suíte.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operador {
    /// Identificador no banco (chave primária).
    pub id: i64,
    /// Nome de login, único no banco.
    pub nome: String,
    /// Nível de permissão.
    pub nivel: NivelOperador,
    /// Hash Argon2 da senha (formato PHC). **Nunca sai do backend.**
    pub hash_senha: String,
    /// Operador desativado não consegue autenticar.
    pub ativo: bool,
    /// `true` enquanto a senha for temporária: a UI deve forçar a
    /// troca antes de deixar operar.
    pub trocar_senha: bool,
}

impl Operador {
    /// Cópia com o hash da senha apagado, própria para enviar à UI.
    pub fn sem_hash(&self) -> Operador {
        let mut copia = self.clone();
        copia.hash_senha = String::new();
        copia
    }
}

/// Sessão de um operador autenticado.
///
/// A sessão expira ao fechar o programa; não há "lembrar admin"
/// entre operadores no mesmo PC (regra transversal da tabela §2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sessao {
    /// O operador autenticado.
    pub operador: Operador,
    /// Início da sessão, em segundos desde a época Unix.
    pub inicio: u64,
}

impl Sessao {
    /// Nova sessão, com o início em "agora".
    pub fn nova(operador: Operador) -> Sessao {
        Sessao { operador, inicio: agora_epoch() }
    }
}

/// Segundos desde a época Unix, no relógio do PC.
fn agora_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Uma ação sujeita a permissão — as 31 ações da tabela do §2 do
/// documento de análise de permissões, numeradas como na tabela.
///
/// A permissão de cada nível para cada ação vive em [`pode`].
/// As variantes marcadas "só o próprio" devolvem `true` em `pode`
/// para o Operador; o filtro "só o próprio" é aplicado por quem
/// chama (ver o cabeçalho do módulo).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permissao {
    /// 1 — Criar/editar/remover operadores e permissões.
    GerirOperadores,
    /// 2 — Abrir configurações gerais do sistema.
    AbrirConfiguracoesGerais,
    /// 3 — Criar/editar/remover pastas de trabalho (Gestor).
    GerirPastas,
    /// 4 — Registrar pasta existente / trocar título da pasta.
    RegistrarPastaExistente,
    /// 5 — Registrar arquivos (tipo, código, validade).
    RegistrarArquivos,
    /// 6 — Editar/apagar registros de arquivos.
    EditarRegistrosArquivos,
    /// 7 — Criar/editar/remover códigos personalizados.
    GerirCodigos,
    /// 8 — Criar/editar mapas e grades (Make It!).
    CriarMapasGrades,
    /// 9 — Salvar/publicar mapa ou grade.
    PublicarMapaGrade,
    /// 10 — Carregar o mapa/grade do dia no ar.
    CarregarMapaDia,
    /// 11 — Adicionar inserções à fila (música, comercial, vinheta, genérica).
    AdicionarInsercoesFila,
    /// 12 — Remover inserções da fila.
    RemoverInsercoesFila,
    /// 13 — Mover/reordenar inserções (dentro e entre blocos).
    ReordenarInsercoesFila,
    /// 14 — Avançar para o próximo áudio (pular / barra de espaços).
    AvancarAudio,
    /// 15 — Bloquear/desbloquear blocos (LOCKED).
    BloquearDesbloquearBlocos,
    /// 16 — Definir bloco inicial / mudar de bloco manualmente.
    DefinirBlocoInicial,
    /// 17 — Disparar Spaces (botoneira).
    DispararSpaces,
    /// 18 — Criar/editar/excluir botões dos Spaces (Operador: só os próprios).
    EditarBotoesSpaces,
    /// 19 — Pré-escuta (CUE) de arquivos e pastas.
    PreEscuta,
    /// 20 — Tocar áudio diretamente das pastas (sem inserir na fila).
    TocarAudioDasPastas,
    /// 21 — Editar marcadores/pontos de áudio (início, fim, fade, intro).
    EditarPontosAudio,
    /// 22 — Editar informações ID3 do arquivo.
    EditarId3,
    /// 23 — Ver painéis (Programação, Display/No Ar, Textos,
    /// Anotações, Pastas, Propriedades, Executados).
    VerPaineis,
    /// 24 — Ver/alterar painel de aparência, cores e fontes
    /// (Operador: só o próprio).
    AlterarAparencia,
    /// 25 — Travar/destravar painéis e mudar o layout
    /// (Operador: só o próprio).
    TravarLayout,
    /// 26 — Iniciar/parar a gravação (Record It!).
    ControlarGravacao,
    /// 27 — Alterar configurações de gravação (qualidade, corte,
    /// retenção, limpeza, compactação).
    ConfigurarGravacao,
    /// 28 — Exportar relatórios CSV e comprovantes (Visitante: só
    /// leitura/exportação).
    ExportarRelatorios,
    /// 29 — Apagar gravações / limpar arquivos antigos.
    ApagarGravacoes,
    /// 30 — Ver log de eventos e auditoria (Operador: só o próprio turno).
    VerLogEventos,
    /// 31 — Operar o ar a partir de outro PC da rede / ver em tempo real.
    OperarViaRede,
}

impl Permissao {
    /// As 31 ações, pela ordem da tabela §2.
    pub fn todas() -> [Permissao; 31] {
        [
            Permissao::GerirOperadores,
            Permissao::AbrirConfiguracoesGerais,
            Permissao::GerirPastas,
            Permissao::RegistrarPastaExistente,
            Permissao::RegistrarArquivos,
            Permissao::EditarRegistrosArquivos,
            Permissao::GerirCodigos,
            Permissao::CriarMapasGrades,
            Permissao::PublicarMapaGrade,
            Permissao::CarregarMapaDia,
            Permissao::AdicionarInsercoesFila,
            Permissao::RemoverInsercoesFila,
            Permissao::ReordenarInsercoesFila,
            Permissao::AvancarAudio,
            Permissao::BloquearDesbloquearBlocos,
            Permissao::DefinirBlocoInicial,
            Permissao::DispararSpaces,
            Permissao::EditarBotoesSpaces,
            Permissao::PreEscuta,
            Permissao::TocarAudioDasPastas,
            Permissao::EditarPontosAudio,
            Permissao::EditarId3,
            Permissao::VerPaineis,
            Permissao::AlterarAparencia,
            Permissao::TravarLayout,
            Permissao::ControlarGravacao,
            Permissao::ConfigurarGravacao,
            Permissao::ExportarRelatorios,
            Permissao::ApagarGravacoes,
            Permissao::VerLogEventos,
            Permissao::OperarViaRede,
        ]
    }
}

/// A sessão tem permissão para a ação?
///
/// Implementa exatamente a tabela do §2 do documento de análise
/// de permissões:
/// - **Admin:** todas as 31 ações.
/// - **Operador:** 22 ações (4, 5, 8–14, 16–21, 23–26, 28, 30, 31);
///   negadas: 1, 2, 3, 6, 7, 15, 22, 27, 29.
/// - **Visitante:** só 23 (ver painéis) e 28 (exportar relatórios).
pub fn pode(sessao: &Sessao, acao: Permissao) -> bool {
    match sessao.operador.nivel {
        NivelOperador::Admin => true,
        NivelOperador::Visitante => {
            matches!(acao, Permissao::VerPaineis | Permissao::ExportarRelatorios)
        }
        NivelOperador::Operador => matches!(
            acao,
            Permissao::RegistrarPastaExistente
                | Permissao::RegistrarArquivos
                | Permissao::CriarMapasGrades
                | Permissao::PublicarMapaGrade
                | Permissao::CarregarMapaDia
                | Permissao::AdicionarInsercoesFila
                | Permissao::RemoverInsercoesFila
                | Permissao::ReordenarInsercoesFila
                | Permissao::AvancarAudio
                | Permissao::DefinirBlocoInicial
                | Permissao::DispararSpaces
                | Permissao::EditarBotoesSpaces
                | Permissao::PreEscuta
                | Permissao::TocarAudioDasPastas
                | Permissao::EditarPontosAudio
                | Permissao::VerPaineis
                | Permissao::AlterarAparencia
                | Permissao::TravarLayout
                | Permissao::ControlarGravacao
                | Permissao::ExportarRelatorios
                | Permissao::VerLogEventos
                | Permissao::OperarViaRede
        ),
    }
}

/// Gera o hash Argon2 (formato PHC) de uma senha.
///
/// Cada chamada gera um sal aleatório novo: dois hashes da mesma
/// senha são sempre diferentes.
pub fn hash_senha(senha: &str) -> Result<String, String> {
    let sal = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(senha.as_bytes(), &sal)
        .map(|hash| hash.to_string())
        .map_err(|e| format!("Não foi possível gerar o hash da senha: {e}"))
}

/// Verifica uma senha contra um hash Argon2.
///
/// Devolve `false` se a senha estiver errada **ou** se o hash
/// guardado estiver corrompido/num formato desconhecido.
pub fn verificar_senha(senha: &str, hash: &str) -> bool {
    let Ok(hash) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(senha.as_bytes(), &hash)
        .is_ok()
}

/// Banco de dados local de operadores (`operadores.db`).
///
/// Um banco por programa (cada app abre o seu ficheiro com o mesmo
/// formato); o caminho é decidido por quem chama — por omissão, na
/// mesma pasta de dados dos outros ficheiros da suíte
/// (`pastas.json`, `registos.json`). A ligação é guardada na
/// estrutura: quem a partilha entre threads usa um `Mutex`
/// (a `Connection` do `rusqlite` não é `Sync`).
pub struct BancoOperadores {
    conn: Connection,
}

impl BancoOperadores {
    /// Abre (ou cria) o banco no caminho indicado.
    ///
    /// Cria a pasta-mãe se não existir e as tabelas se faltarem.
    /// Se o banco estiver vazio, cria o administrador inicial
    /// (ver [`NOME_ADMIN_INICIAL`] e [`SENHA_TEMPORARIA_ADMIN_INICIAL`]).
    pub fn abrir(caminho: &Path) -> Result<BancoOperadores, String> {
        if let Some(pasta) = caminho.parent() {
            if !pasta.as_os_str().is_empty() {
                std::fs::create_dir_all(pasta).map_err(|e| {
                    format!("Não foi possível criar {}: {e}", pasta.display())
                })?;
            }
        }
        let conn = Connection::open(caminho)
            .map_err(|e| format!("Não foi possível abrir {}: {e}", caminho.display()))?;
        let banco = BancoOperadores { conn };
        banco.inicializar()?;
        Ok(banco)
    }

    /// Abre um banco em memória (só para testes).
    pub fn abrir_em_memoria() -> Result<BancoOperadores, String> {
        let conn = Connection::open_in_memory()
            .map_err(|e| format!("Não foi possível abrir o banco em memória: {e}"))?;
        let banco = BancoOperadores { conn };
        banco.inicializar()?;
        Ok(banco)
    }

    /// Cria as tabelas e, se o banco estiver vazio, o Admin inicial.
    fn inicializar(&self) -> Result<(), String> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS operadores (
                    id           INTEGER PRIMARY KEY AUTOINCREMENT,
                    nome         TEXT NOT NULL UNIQUE,
                    nivel        TEXT NOT NULL,
                    hash_senha   TEXT NOT NULL,
                    ativo        INTEGER NOT NULL DEFAULT 1,
                    trocar_senha INTEGER NOT NULL DEFAULT 0
                );",
            )
            .map_err(|e| format!("Não foi possível criar as tabelas: {e}"))?;

        let total: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM operadores", [], |linha| linha.get(0))
            .map_err(|e| format!("Não foi possível contar os operadores: {e}"))?;
        if total == 0 {
            let hash = hash_senha(SENHA_TEMPORARIA_ADMIN_INICIAL)?;
            self.conn
                .execute(
                    "INSERT INTO operadores (nome, nivel, hash_senha, ativo, trocar_senha)
                     VALUES (?1, ?2, ?3, 1, 1)",
                    params![NOME_ADMIN_INICIAL, NivelOperador::Admin.como_texto(), hash],
                )
                .map_err(|e| format!("Não foi possível criar o administrador inicial: {e}"))?;
        }
        Ok(())
    }

    /// Cria um operador com senha (guardada só como hash Argon2).
    ///
    /// Erros: nome vazio ou com mais de 64 caracteres, senha com
    /// menos de [`TAMANHO_MINIMO_SENHA`] caracteres, nome repetido.
    pub fn criar_operador(
        &self,
        nome: &str,
        senha: &str,
        nivel: NivelOperador,
    ) -> Result<Operador, String> {
        let nome = validar_nome(nome)?;
        validar_senha(senha)?;
        let hash = hash_senha(senha)?;
        match self.conn.execute(
            "INSERT INTO operadores (nome, nivel, hash_senha, ativo, trocar_senha)
             VALUES (?1, ?2, ?3, 1, 0)",
            params![nome, nivel.como_texto(), hash],
        ) {
            Ok(_) => self.buscar(&nome)?.ok_or_else(|| {
                "O operador foi criado mas não foi encontrado".to_string()
            }),
            Err(rusqlite::Error::SqliteFailure(err, _))
                if err.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                Err(format!("Já existe um operador chamado \"{nome}\""))
            }
            Err(e) => Err(format!("Não foi possível criar o operador \"{nome}\": {e}")),
        }
    }

    /// Autentica um operador e abre a sessão.
    ///
    /// Erros: operador não encontrado, operador desativado, senha
    /// incorreta. Se o operador tiver `trocar_senha`, a sessão vem
    /// na mesma — a UI é que deve forçar a troca antes de operar.
    pub fn autenticar(&self, nome: &str, senha: &str) -> Result<Sessao, String> {
        let operador = self
            .buscar(nome)?
            .ok_or_else(|| format!("Operador não encontrado: \"{nome}\""))?;
        if !operador.ativo {
            return Err(format!("O operador \"{nome}\" está desativado"));
        }
        if !verificar_senha(senha, &operador.hash_senha) {
            return Err("Senha incorreta".to_string());
        }
        Ok(Sessao::nova(operador))
    }

    /// Altera a senha de um operador (precisa da senha atual).
    ///
    /// A troca limpa o sinalizador `trocar_senha`: depois desta
    /// chamada, o operador já não é obrigado a trocar a senha.
    pub fn alterar_senha(
        &self,
        nome: &str,
        senha_atual: &str,
        senha_nova: &str,
    ) -> Result<(), String> {
        let operador = self
            .buscar(nome)?
            .ok_or_else(|| format!("Operador não encontrado: \"{nome}\""))?;
        if !verificar_senha(senha_atual, &operador.hash_senha) {
            return Err("Senha atual incorreta".to_string());
        }
        validar_senha(senha_nova)?;
        let hash = hash_senha(senha_nova)?;
        self.conn
            .execute(
                "UPDATE operadores SET hash_senha = ?1, trocar_senha = 0 WHERE id = ?2",
                params![hash, operador.id],
            )
            .map_err(|e| format!("Não foi possível alterar a senha de \"{nome}\": {e}"))?;
        Ok(())
    }

    /// Repõe a senha de um operador, sem exigir a senha atual.
    ///
    /// Só um administrador (a sessão `sessao_admin` tem de ser de
    /// nível [`NivelOperador::Admin`]) pode repor a senha de outro
    /// operador — é o caminho do Admin quando um operador esquece
    /// a senha. A senha reposta é temporária: marca
    /// `trocar_senha = true`, por isso o operador é obrigado a
    /// trocá-la no próximo login, antes de operar.
    pub fn repor_senha(
        &self,
        sessao_admin: &Sessao,
        nome: &str,
        nova_senha: &str,
    ) -> Result<(), String> {
        if sessao_admin.operador.nivel != NivelOperador::Admin {
            return Err(
                "Só um administrador pode repor a senha de um operador".to_string(),
            );
        }
        let operador = self
            .buscar(nome)?
            .ok_or_else(|| format!("Operador não encontrado: \"{nome}\""))?;
        validar_senha(nova_senha)?;
        let hash = hash_senha(nova_senha)?;
        self.conn
            .execute(
                "UPDATE operadores SET hash_senha = ?1, trocar_senha = 1 WHERE id = ?2",
                params![hash, operador.id],
            )
            .map_err(|e| format!("Não foi possível repor a senha de \"{nome}\": {e}"))?;
        Ok(())
    }

    /// Lista todos os operadores, por ordem de nome.
    pub fn listar_operadores(&self) -> Result<Vec<Operador>, String> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, nome, nivel, hash_senha, ativo, trocar_senha
                 FROM operadores ORDER BY nome",
            )
            .map_err(|e| format!("Não foi possível listar os operadores: {e}"))?;
        let linhas = stmt
            .query_map([], ler_operador)
            .map_err(|e| format!("Não foi possível listar os operadores: {e}"))?;
        let mut operadores = Vec::new();
        for linha in linhas {
            operadores.push(linha.map_err(|e| format!("Linha de operador inválida: {e}"))?);
        }
        Ok(operadores)
    }

    /// Ativa um operador desativado. Erro se o nome não existir.
    pub fn ativar(&self, nome: &str) -> Result<(), String> {
        let operador = self
            .buscar(nome)?
            .ok_or_else(|| format!("Operador não encontrado: \"{nome}\""))?;
        self.conn
            .execute(
                "UPDATE operadores SET ativo = 1 WHERE id = ?1",
                params![operador.id],
            )
            .map_err(|e| format!("Não foi possível ativar \"{nome}\": {e}"))?;
        Ok(())
    }

    /// Desativa um operador. Erro se o nome não existir.
    ///
    /// Recusa desativar o último administrador ativo: tem de
    /// existir sempre ao menos um administrador (regra M3 da
    /// análise da automação de referência).
    pub fn desativar(&self, nome: &str) -> Result<(), String> {
        let operador = self
            .buscar(nome)?
            .ok_or_else(|| format!("Operador não encontrado: \"{nome}\""))?;
        if operador.nivel == NivelOperador::Admin && operador.ativo {
            let admins_ativos: i64 = self
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM operadores WHERE nivel = 'admin' AND ativo = 1",
                    [],
                    |linha| linha.get(0),
                )
                .map_err(|e| format!("Não foi possível contar os administradores: {e}"))?;
            if admins_ativos <= 1 {
                return Err(
                    "Não é possível desativar o último administrador ativo".to_string(),
                );
            }
        }
        self.conn
            .execute(
                "UPDATE operadores SET ativo = 0 WHERE id = ?1",
                params![operador.id],
            )
            .map_err(|e| format!("Não foi possível desativar \"{nome}\": {e}"))?;
        Ok(())
    }

    /// Procura um operador pelo nome exato. `None` se não existir.
    pub fn buscar(&self, nome: &str) -> Result<Option<Operador>, String> {
        self.conn
            .query_row(
                "SELECT id, nome, nivel, hash_senha, ativo, trocar_senha
                 FROM operadores WHERE nome = ?1",
                params![nome],
                ler_operador,
            )
            .optional()
            .map_err(|e| format!("Não foi possível procurar o operador \"{nome}\": {e}"))
    }
}

/// Lê uma linha da tabela `operadores`.
fn ler_operador(linha: &rusqlite::Row<'_>) -> rusqlite::Result<Operador> {
    let nivel_texto: String = linha.get(2)?;
    let nivel = NivelOperador::de_texto(&nivel_texto).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            2,
            rusqlite::types::Type::Text,
            format!("nível desconhecido no banco: \"{nivel_texto}\"").into(),
        )
    })?;
    Ok(Operador {
        id: linha.get(0)?,
        nome: linha.get(1)?,
        nivel,
        hash_senha: linha.get(3)?,
        ativo: linha.get::<_, i64>(4)? != 0,
        trocar_senha: linha.get::<_, i64>(5)? != 0,
    })
}

/// Valida um nome de operador: apara espaços, rejeita vazio e
/// nomes com mais de [`TAMANHO_MAXIMO_NOME`] caracteres.
fn validar_nome(nome: &str) -> Result<String, String> {
    let nome = nome.trim().to_string();
    if nome.is_empty() {
        return Err("O nome do operador não pode ser vazio".to_string());
    }
    if nome.chars().count() > TAMANHO_MAXIMO_NOME {
        return Err(format!(
            "O nome do operador tem mais de {TAMANHO_MAXIMO_NOME} caracteres"
        ));
    }
    Ok(nome)
}

/// Valida uma senha: no mínimo [`TAMANHO_MINIMO_SENHA`] caracteres.
fn validar_senha(senha: &str) -> Result<(), String> {
    if senha.chars().count() < TAMANHO_MINIMO_SENHA {
        return Err(format!(
            "A senha tem de ter no mínimo {TAMANHO_MINIMO_SENHA} caracteres"
        ));
    }
    Ok(())
}
