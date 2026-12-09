//! Registro de ficheiros de áudio — tipo, código único e validade.
//!
//! É o cadastro que o operador preenche ao registar um ficheiro
//! (no menu de contexto do sistema operativo ou no Gestor): cada
//! ficheiro registado tem um **tipo** (comercial, vinheta, locução,
//! música, trilha ou texto), um **código único** e, opcionalmente,
//! uma **validade** (data+hora de início e/ou de fim).
//!
//! # Semântica da validade
//!
//! - Sem `valido_de` nem `valido_ate`, o ficheiro veicula desde o
//!   registo e só para quando o código sai do mapa/grade (ou o
//!   registo é removido).
//! - Com validade, o ficheiro só veicula dentro do intervalo
//!   `[valido_de, valido_ate]` (limites incluídos). Fora dele, o
//!   resolvedor ([`crate::resolver::Resolver`]) não o escolhe e o
//!   motor regista o item como saltado com o motivo
//!   “fora da validade”, sem quebrar o resto do mapa.
//! - No rodízio (vários ficheiros com o mesmo código, ex.: vários
//!   comerciais `55`), o sorteio só considera os ficheiros válidos
//!   naquele instante; se nenhum estiver válido, o item é saltado.
//!
//! # Códigos de ficheiro vs. códigos de pasta
//!
//! Os códigos de **ficheiro** seguem as mesmas regras de forma dos
//! códigos personalizados de pasta ([`crate::codigos::validar_codigo`]
//! — `A–Z0–9`, máx. 10 caracteres, sem colidir com os reservados
//! `VH`/`VHC`/`HC`/`TEMP`), com uma diferença: **códigos só
//! numéricos são permitidos** — são os comerciais (`55`, `23`, …),
//! e os zeros à esquerda são ignorados na comparação (`"0055"` é o
//! mesmo código que `"55"`).
//!
//! Unicidade: um código de ficheiro pertence a **um só ficheiro**,
//! com uma excepção — os **comerciais**: vários spots do mesmo
//! cliente partilham o código e entram em **rodízio** (o mapa
//! programa o código e o resolvedor sorteia entre os válidos).
//! Registar outro ficheiro não-comercial com um código já usado é
//! recusado com erro, e um comercial não pode roubar o código de
//! um ficheiro de outro tipo.
//! (As pastas podem partilhar código com músicas/comerciais, como
//! já documentado em `codigos.rs` — essa regra é das pastas, não
//! dos ficheiros.)
//!
//! # Persistência
//!
//! O registro vive em `registos.json` na pasta base da rádio
//! (`{"versao": 1, "ficheiros": [...]}`), lido e escrito pelo Play
//! It! e pelo Make It!. Ao lado de cada ficheiro registado fica
//! ainda um sidecar `<ficheiro>.registro.json` com os mesmos dados
//! (ver [`FicheiroRegistado::a_partir_de_sidecar`]) — os sidecars
//! antigos, sem tipo nem validade, continuam a ler: o tipo é
//! inferido da pasta e a validade fica vazia (veicula sempre).
//! **As etiquetas (`titulo`/`artista`) de um sidecar nunca são de
//! confiança** (D1-N1, 2.ª ronda): um sidecar forjado na partilha
//! podia poluir o log com título/artista inventados. Quem importa
//! um sidecar lê as etiquetas do ficheiro real (ver
//! [`crate::etiquetas::ler_etiquetas`] + `com_etiquetas`) — o
//! sidecar só traz tipo, código e validade.

use crate::audio::{epoch_de_iso8601, iso8601_de_epoch};
use crate::codigos::{validar_codigo, CODIGOS_RESERVADOS, TAMANHO_MAXIMO_CODIGO};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Fuso horário da emissora, em minutos (UTC-3), usado quando uma
/// data-hora de validade vem sem fuso.
pub const FUSO_EMISSORA_MIN: i32 = -180;

/// Nome do ficheiro do registro central, na pasta base da rádio.
pub const NOME_FICHEIRO_REGISTO: &str = "registos.json";

/// O tipo de material de um ficheiro registado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TipoFicheiro {
    /// Comercial / spot.
    Comercial,
    /// Vinheta.
    Vinheta,
    /// Locução gravada.
    Locucao,
    /// Música.
    Musica,
    /// Trilha.
    Trilha,
    /// Texto ao vivo (`.txt`/`.rtf`).
    Texto,
}

impl TipoFicheiro {
    /// Rótulo legível pelo operador, em pt-BR.
    pub fn rotulo(self) -> &'static str {
        match self {
            TipoFicheiro::Comercial => "Comercial",
            TipoFicheiro::Vinheta => "Vinheta",
            TipoFicheiro::Locucao => "Locução",
            TipoFicheiro::Musica => "Música",
            TipoFicheiro::Trilha => "Trilha",
            TipoFicheiro::Texto => "Texto",
        }
    }

    /// Identificador curto, igual ao usado nos cadastros de pastas
    /// (`"comercial"`, `"vinheta"`, `"locucao"`, `"musica"`,
    /// `"trilha"`, `"texto"`).
    pub fn id(self) -> &'static str {
        match self {
            TipoFicheiro::Comercial => "comercial",
            TipoFicheiro::Vinheta => "vinheta",
            TipoFicheiro::Locucao => "locucao",
            TipoFicheiro::Musica => "musica",
            TipoFicheiro::Trilha => "trilha",
            TipoFicheiro::Texto => "texto",
        }
    }

    /// Converte um identificador curto (`"comercial"`, …) em tipo.
    /// Devolve `None` para identificadores desconhecidos.
    pub fn a_partir_de_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "comercial" | "comerciais" | "spot" => Some(TipoFicheiro::Comercial),
            "vinheta" | "vinhetas" => Some(TipoFicheiro::Vinheta),
            "locucao" | "locuções" | "locucoes" => Some(TipoFicheiro::Locucao),
            "musica" | "música" | "musicas" => Some(TipoFicheiro::Musica),
            "trilha" | "trilhas" => Some(TipoFicheiro::Trilha),
            "texto" | "textos" => Some(TipoFicheiro::Texto),
            _ => None,
        }
    }

    /// Infere o tipo a partir do nome da pasta onde o ficheiro vive
    /// (`"Comerciais"` → comercial, …). Usado para sidecars antigos
    /// sem tipo; pastas desconhecidas dão música por omissão.
    pub fn inferir_da_pasta(pasta: &str) -> Self {
        match pasta.trim().to_ascii_lowercase().as_str() {
            "comerciais" | "comercial" => TipoFicheiro::Comercial,
            "vinhetas" | "vinheta" => TipoFicheiro::Vinheta,
            "locucoes" | "locuções" | "locucao" => TipoFicheiro::Locucao,
            "trilhas" | "trilha" => TipoFicheiro::Trilha,
            "textos" | "texto" => TipoFicheiro::Texto,
            _ => TipoFicheiro::Musica,
        }
    }
}

/// Normaliza um código de ficheiro para comparação.
///
/// - Alfanumérico: maiúsculas (`"vh1"` → `"VH1"`).
/// - Só numérico: zeros à esquerda ignorados (`"0055"` → `"55"`).
/// - Vazio fica vazio (código em falta, tratado pelo chamador).
pub fn chave_codigo(codigo: &str) -> String {
    let normalizado = codigo.trim().to_ascii_uppercase();
    if !normalizado.is_empty() && normalizado.chars().all(|c| c.is_ascii_digit()) {
        let sem_zeros = normalizado.trim_start_matches('0');
        if sem_zeros.is_empty() {
            "0".to_string()
        } else {
            sem_zeros.to_string()
        }
    } else {
        normalizado
    }
}

/// Normaliza e valida um código de ficheiro.
///
/// Igual a [`validar_codigo`], excepto que **códigos só numéricos
/// são aceites** (são os comerciais). Rejeita: vazio, mais de 10
/// caracteres, caracteres fora de `A–Z0–9` e os reservados
/// `VH`/`VHC`/`HC`/`TEMP`. Devolve a chave normalizada (ver
/// [`chave_codigo`]).
pub fn validar_codigo_arquivo(codigo: &str) -> Result<String, String> {
    let normalizado = codigo.trim().to_ascii_uppercase();
    if normalizado.is_empty() {
        return Err("O código do ficheiro não pode estar vazio.".to_string());
    }
    if normalizado.len() > TAMANHO_MAXIMO_CODIGO {
        return Err(format!(
            "O código {normalizado:?} tem mais de {TAMANHO_MAXIMO_CODIGO} caracteres."
        ));
    }
    if !normalizado.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(format!(
            "O código {normalizado:?} é inválido: só são permitidas letras A–Z e dígitos 0–9, sem espaços nem símbolos."
        ));
    }
    if CODIGOS_RESERVADOS.contains(&normalizado.as_str()) {
        return Err(format!(
            "O código {normalizado:?} é reservado (VH / VHC / HC / TEMP) e não pode ser usado num ficheiro."
        ));
    }
    // Códigos alfanuméricos passam pela validação de pasta; os
    // numéricos são comerciais e são sempre aceites aqui.
    if !normalizado.chars().all(|c| c.is_ascii_digit()) {
        validar_codigo(&normalizado)?;
    }
    Ok(chave_codigo(&normalizado))
}

/// Um ficheiro de áudio registado: tipo, código único e validade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FicheiroRegistado {
    /// Caminho completo do ficheiro (como registado).
    pub ficheiro: String,
    /// Nome do ficheiro (derivado de `ficheiro` em [`FicheiroRegistado::novo`]).
    pub nome: String,
    /// Tipo do material (comercial, vinheta, locução, …).
    pub tipo: TipoFicheiro,
    /// Código único, normalizado (ver [`validar_codigo_arquivo`]).
    /// `None` = ficheiro registado sem código (resolve-se pela
    /// pasta, por sorteio — ex.: uma vinheta avulsa).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codigo: Option<String>,
    /// Título lido das etiquetas (ID3) no momento do registo (H12,
    /// metade artista). Metadado declarativo: pode estar errado ou
    /// vazio; guarda-se para o relatório, sem nunca inventar um
    /// título a partir do nome do ficheiro. `None` = sem etiqueta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub titulo: Option<String>,
    /// Artista lido das etiquetas (ID3) no momento do registo (H12,
    /// metade artista): é ele que alimenta o `artist_snapshot` do
    /// log de execução (ver `snapshot_para` no motor). `None` = sem
    /// etiqueta (ficheiro sem ID3 ou formato sem etiquetas — o
    /// registo funciona na mesma, com o artista vazio).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artista: Option<String>,
    /// SHA-256 do ficheiro no registo (hash de auditoria).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// MD5 do ficheiro (só compatibilidade, nunca prova).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub md5: Option<String>,
    /// Duração em milissegundos, medida no registo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duracao_ms: Option<u64>,
    /// Instante do registo (segundos desde a época Unix, UTC).
    pub registado_em: u64,
    /// Início da validade (segundos desde a época Unix, UTC).
    /// `None` = veicula desde o registo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valido_de: Option<u64>,
    /// Fim da validade (segundos desde a época Unix, UTC).
    /// `None` = sem data limite (só para quando o código sai do
    /// mapa/grade ou o registo é removido).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valido_ate: Option<u64>,
}

impl FicheiroRegistado {
    /// Cria um registo já validado.
    ///
    /// `codigo` pode ser `None` (sem código) ou `Some` — nesse caso
    /// é normalizado e validado por [`validar_codigo_arquivo`].
    /// `valido_de`/`valido_ate` são épocas Unix em segundos
    /// (`None` = sem limite); se ambos existirem, o fim tem de ser
    /// depois do início.
    #[allow(clippy::too_many_arguments)]
    pub fn novo(
        ficheiro: &str,
        tipo: TipoFicheiro,
        codigo: Option<&str>,
        sha256: Option<String>,
        md5: Option<String>,
        duracao_ms: Option<u64>,
        registado_em: u64,
        valido_de: Option<u64>,
        valido_ate: Option<u64>,
    ) -> Result<Self, String> {
        let codigo = match codigo {
            Some(c) => Some(validar_codigo_arquivo(c)?),
            None => None,
        };
        if let (Some(de), Some(ate)) = (valido_de, valido_ate) {
            if ate <= de {
                return Err(
                    "A validade termina antes de começar: o fim tem de ser depois do início."
                        .to_string(),
                );
            }
        }
        let nome = Path::new(ficheiro)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| ficheiro.to_string());
        Ok(Self {
            ficheiro: ficheiro.to_string(),
            nome,
            tipo,
            codigo,
            titulo: None,
            artista: None,
            sha256,
            md5,
            duracao_ms,
            registado_em,
            valido_de,
            valido_ate,
        })
    }

    /// Guarda as etiquetas (título/artista) lidas no momento do
    /// registo (H12, metade artista): best-effort — etiquetas
    /// vazias deixam os campos a `None` e o registo segue igual.
    pub fn com_etiquetas(mut self, etiquetas: &crate::etiquetas::EtiquetasAudio) -> Self {
        self.titulo = etiquetas.titulo.clone();
        self.artista = etiquetas.artista.clone();
        self
    }

    /// `true` se o ficheiro pode veicular no instante `agora`
    /// (segundos desde a época Unix, UTC).
    ///
    /// Sem validade marcada, veicula sempre. Com validade, só
    /// dentro de `[valido_de, valido_ate]` (limites incluídos).
    pub fn esta_valido(&self, agora: u64) -> bool {
        if let Some(de) = self.valido_de {
            if agora < de {
                return false;
            }
        }
        if let Some(ate) = self.valido_ate {
            if agora > ate {
                return false;
            }
        }
        true
    }

    /// Descrição legível da validade para a UI:
    /// `"Sem validade — veicula desde o registo"` ou
    /// `"Válido de … até …"` (datas em ISO 8601, fuso da emissora).
    pub fn descricao_validade(&self) -> String {
        match (self.valido_de, self.valido_ate) {
            (None, None) => "Sem validade — veicula desde o registo".to_string(),
            (Some(de), None) => format!(
                "Válido desde {} (sem data limite)",
                iso8601_de_epoch(de, FUSO_EMISSORA_MIN)
            ),
            (None, Some(ate)) => format!("Válido até {}", iso8601_de_epoch(ate, FUSO_EMISSORA_MIN)),
            (Some(de), Some(ate)) => format!(
                "Válido de {} até {}",
                iso8601_de_epoch(de, FUSO_EMISSORA_MIN),
                iso8601_de_epoch(ate, FUSO_EMISSORA_MIN)
            ),
        }
    }

    /// Lê um sidecar `<ficheiro>.registro.json` (o formato que o
    /// Registrar escreve ao lado do ficheiro).
    ///
    /// Compatibilidade: sidecars antigos não têm `tipo`,
    /// `valido_de` nem `valido_ate` — o tipo é inferido da pasta do
    /// ficheiro e a validade fica vazia (veicula sempre). O
    /// `registado_em` antigo vem em ISO 8601 e é convertido para
    /// época; se não der para ler, usa-se `0`.
    ///
    /// D1-N1: `titulo`/`artista` vindos do sidecar são ignorados
    /// (ficam a `None`) — as etiquetas só valem quando lidas do
    /// ficheiro real (ver `com_etiquetas`).
    pub fn a_partir_de_sidecar(json: &str, ficheiro: &str) -> Result<Self, String> {
        let valor: serde_json::Value =
            serde_json::from_str(json).map_err(|e| format!("sidecar inválido: {e}"))?;
        let obter_texto = |campo: &str| {
            valor
                .get(campo)
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
        };
        let obter_u64 = |campo: &str| valor.get(campo).and_then(|v| v.as_u64());
        let pasta = Path::new(ficheiro)
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let tipo = obter_texto("tipo")
            .and_then(|t| TipoFicheiro::a_partir_de_id(&t))
            .unwrap_or_else(|| TipoFicheiro::inferir_da_pasta(&pasta));
        let codigo = obter_texto("codigo").filter(|c| !c.trim().is_empty());
        let registado_em = match obter_texto("registado_em") {
            Some(iso) => epoch_de_iso8601(&iso, FUSO_EMISSORA_MIN).unwrap_or(0),
            None => obter_u64("registado_em").unwrap_or(0),
        };
        let valido_de =
            obter_texto("valido_de").and_then(|iso| epoch_de_iso8601(&iso, FUSO_EMISSORA_MIN));
        let valido_ate =
            obter_texto("valido_ate").and_then(|iso| epoch_de_iso8601(&iso, FUSO_EMISSORA_MIN));
        let registo = Self::novo(
            ficheiro,
            tipo,
            codigo.as_deref(),
            obter_texto("sha256"),
            obter_texto("md5"),
            obter_u64("duracao_ms"),
            registado_em,
            valido_de,
            valido_ate,
        )?;
        // D1-N1 (2.ª ronda): as etiquetas (`titulo`/`artista`) do
        // sidecar são IGNORADAS — um sidecar forjado na partilha
        // podia inventá-las e poluir o snapshot do log. Ficam a
        // `None` aqui; quem importa o sidecar lê as etiquetas do
        // ficheiro real (`ler_etiquetas` + `com_etiquetas`). O
        // `registos.json` central continua a guardar as etiquetas
        // lidas no registo — só o sidecar é que não as fornece.
        Ok(registo)
    }
}

/// O registro central de ficheiros (`registos.json`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RegistroFicheiros {
    /// Versão do formato do ficheiro JSON (actual: `1`).
    #[serde(default = "versao_actual")]
    pub versao: u8,
    /// Ficheiros registados, por ordem de registo.
    #[serde(default)]
    pub ficheiros: Vec<FicheiroRegistado>,
}

fn versao_actual() -> u8 {
    1
}

/// Dois caminhos em texto referem-se ao mesmo ficheiro quando os
/// seus componentes coincidem — a comparação por string falha no
/// Windows, onde o mesmo caminho se escreve com `\` e com `/`
/// consoante a origem (ex.: registo guardado com `/`, procura com
/// `\` — foi o que partiu o CI Windows na run #30: a duração
/// registada nunca casava, o motor decodificava tudo e o bloco de
/// 60 min enchia-se com 60 itens de 1 min em vez de 20 de 3 min).
/// A comparação por componentes normaliza ainda separadores
/// redundantes e barras finais. Não toca na reserva por nome
/// (`procurar_por_caminho` continua a exigir o ficheiro existente
/// no disco — C8/D1-N1).
pub fn mesmo_caminho(a: &str, b: &str) -> bool {
    Path::new(a) == Path::new(b)
}

impl RegistroFicheiros {
    /// Registro vazio.
    pub fn novo() -> Self {
        Self {
            versao: 1,
            ficheiros: Vec::new(),
        }
    }

    /// Procura um registo pelo caminho exacto do ficheiro.
    ///
    /// Regra de casamento (C8 + D1-N1 — um registo forjado não pode
    /// filtrar o ficheiro verdadeiro):
    ///
    /// 1. o caminho exacto ganha sempre — um casamento por nome
    ///    nunca é preferido a um casamento por caminho exacto;
    /// 2. o casamento só pelo nome (reserva para quando o caminho
    ///    registado tem outra base, ex.: outra letra de unidade no
    ///    Windows) só vale **dentro da mesma pasta**: o nome da
    ///    pasta do ficheiro registado tem de ser o nome da pasta do
    ///    ficheiro pedido (`Comerciais` casa com `Comerciais` noutra
    ///    base, mas nunca com `Entrada`) — e só se o ficheiro
    ///    registado **existir no caminho registado**. Um registo que
    ///    aponta para um ficheiro inexistente, ou para outra pasta,
    ///    não filtra nada.
    ///
    /// Porque é que isto fecha o D1-N1 sem ignorar `codigo`/
    /// `valido_*` dos sidecars: a rotação nunca escolhe um caminho
    /// a partir do registo — todos os caminhos do ar vêm da
    /// listagem das pastas registadas (ver o resolvedor) e o
    /// registo só é consultado como filtro de validade, por
    /// `procurar_por_caminho`. Um registo forjado para um ficheiro
    /// da `Entrada/` não casa com o ficheiro verdadeiro da
    /// `Comerciais/` (pastas diferentes), por isso não o suprime
    /// nem lhe empresta código/validade; e o ficheiro forjado, na
    /// `Entrada/`, nunca é listado por nenhuma pasta do ar, por
    /// isso o seu código/validade nunca o põem na rotação. O
    /// ataque que resta — escrever o sidecar forjado directamente
    /// na `Comerciais/` — exige escrita nessa pasta, o mesmo nível
    /// de acesso que substituir o áudio (fora do modelo de ameaça
    /// da partilha da `Entrada/`).
    ///
    /// Sem caminho exacto nem nome na mesma pasta com ficheiro
    /// existente, devolve `None` (o ficheiro é tratado como não
    /// registado e veicula sempre, como antes).
    pub fn procurar_por_caminho(&self, caminho: &Path) -> Option<&FicheiroRegistado> {
        let alvo = caminho.to_string_lossy();
        if let Some(exacto) = self
            .ficheiros
            .iter()
            .find(|f| mesmo_caminho(&f.ficheiro, alvo.as_ref()))
        {
            return Some(exacto);
        }
        // Reserva: comparar só o nome do ficheiro (o caminho
        // registado pode ter outra base, ex.: outra letra de
        // unidade no Windows) — mas só dentro da MESMA pasta (o
        // nome da pasta tem de coincidir) e só se o ficheiro
        // registado existir mesmo no caminho registado (C8/D1-N1).
        let nome = caminho.file_name().map(|n| n.to_string_lossy())?;
        let pasta_pedida = caminho
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy());
        let pasta_pedida = pasta_pedida?;
        self.ficheiros.iter().find(|f| {
            if f.nome != nome {
                return false;
            }
            let registado = Path::new(&f.ficheiro);
            if !registado.is_file() {
                return false;
            }
            registado
                .parent()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy())
                .as_deref()
                == Some(pasta_pedida.as_ref())
        })
    }

    /// Todos os registos com este código (chave normalizada — zeros
    /// à esquerda ignorados nos numéricos).
    pub fn por_codigo(&self, codigo: &str) -> Vec<&FicheiroRegistado> {
        let chave = chave_codigo(codigo);
        self.ficheiros
            .iter()
            .filter(|f| f.codigo.as_deref().map(chave_codigo) == Some(chave.clone()))
            .collect()
    }

    /// Os registos com este código que estão válidos no instante
    /// `agora` (para o rodízio de comerciais: sortear só entre estes).
    pub fn validos_para_codigo(&self, codigo: &str, agora: u64) -> Vec<&FicheiroRegistado> {
        self.por_codigo(codigo)
            .into_iter()
            .filter(|f| f.esta_valido(agora))
            .collect()
    }

    /// Adiciona (ou actualiza, se o ficheiro já estiver registado)
    /// um ficheiro.
    ///
    /// Rejeita códigos duplicados, excepto no rodízio de
    /// comerciais: vários spots do mesmo cliente podem partilhar o
    /// código (o resolvedor sorteia entre os válidos). Um ficheiro
    /// não-comercial nunca pode usar um código já atribuído, e um
    /// comercial nunca pode roubar o código de um ficheiro de outro
    /// tipo. Registar o mesmo ficheiro outra vez actualiza o
    /// registo (tipo, código, validade) em vez de duplicar.
    pub fn adicionar(&mut self, registo: FicheiroRegistado) -> Result<(), String> {
        if let Some(codigo) = &registo.codigo {
            let chave = chave_codigo(codigo);
            let conflito = self.ficheiros.iter().find(|f| {
                !mesmo_caminho(&f.ficheiro, &registo.ficheiro)
                    && f.codigo.as_deref().map(chave_codigo) == Some(chave.clone())
            });
            if let Some(outro) = conflito {
                // Rodízio: só comerciais com comerciais.
                let rodizio = registo.tipo == TipoFicheiro::Comercial
                    && outro.tipo == TipoFicheiro::Comercial;
                if !rodizio {
                    return Err(format!(
                        "O código {codigo:?} já pertence a outro ficheiro ({}). Cada ficheiro tem um código único — escolha outro código. (Só os comerciais partilham código, para o rodízio de spots do mesmo cliente.)",
                        outro.nome
                    ));
                }
            }
        }
        if let Some(existente) = self
            .ficheiros
            .iter_mut()
            .find(|f| mesmo_caminho(&f.ficheiro, &registo.ficheiro))
        {
            *existente = registo;
        } else {
            self.ficheiros.push(registo);
        }
        Ok(())
    }

    /// Remove o registo de um ficheiro pelo caminho. Devolve `true`
    /// se removeu alguma coisa. (Só remove o cadastro — o ficheiro
    /// no disco fica intacto.)
    pub fn remover_por_ficheiro(&mut self, caminho: &str) -> bool {
        let antes = self.ficheiros.len();
        self.ficheiros
            .retain(|f| !mesmo_caminho(&f.ficheiro, caminho));
        self.ficheiros.len() != antes
    }

    /// Remove todos os registos com este código. Devolve quantos
    /// removeu.
    pub fn remover_por_codigo(&mut self, codigo: &str) -> usize {
        let chave = chave_codigo(codigo);
        let antes = self.ficheiros.len();
        self.ficheiros
            .retain(|f| f.codigo.as_deref().map(chave_codigo) != Some(chave.clone()));
        antes - self.ficheiros.len()
    }

    /// Próximo código numérico livre (para comerciais sem código
    /// atribuído): o primeiro número livre da faixa 0001–9999
    /// (por exemplo, se só o 55 estiver ocupado, o próximo é 1;
    /// se 1–55 estiverem ocupados, é 56). Devolve-o sem zeros à
    /// esquerda (`"56"`). Se a faixa estiver esgotada, devolve o
    /// maior código + 1.
    pub fn proximo_codigo_numerico(&self) -> String {
        let mut usados = std::collections::HashSet::new();
        let mut max: u64 = 0;
        for f in &self.ficheiros {
            if let Some(c) = &f.codigo {
                let chave = chave_codigo(c);
                if chave.chars().all(|x| x.is_ascii_digit()) {
                    if let Ok(n) = chave.parse::<u64>() {
                        usados.insert(n);
                        if n > max {
                            max = n;
                        }
                    }
                }
            }
        }
        for n in 1..=9999u64 {
            if !usados.contains(&n) {
                return n.to_string();
            }
        }
        (max + 1).to_string()
    }

    /// Lê um registro a partir de uma string JSON.
    pub fn carregar_de_json(json: &str) -> Result<Self, String> {
        let mut registro: Self =
            serde_json::from_str(json).map_err(|e| format!("registos.json inválido: {e}"))?;
        registro.versao = 1;
        let mut vistos: Vec<(String, TipoFicheiro)> = Vec::new();
        for f in &registro.ficheiros {
            if let Some(c) = &f.codigo {
                let chave = chave_codigo(c);
                if let Some((_, tipo_existente)) = vistos.iter().find(|(ch, _)| *ch == chave) {
                    // O rodízio de comerciais é a única partilha
                    // de código permitida (ver `adicionar`).
                    if !(f.tipo == TipoFicheiro::Comercial
                        && *tipo_existente == TipoFicheiro::Comercial)
                    {
                        return Err(format!(
                            "registos.json inválido: o código {c:?} está atribuído a mais do que um ficheiro (só os comerciais partilham código, para o rodízio)."
                        ));
                    }
                } else {
                    vistos.push((chave, f.tipo));
                }
            }
        }
        Ok(registro)
    }

    /// Lê um registro a partir de um ficheiro JSON no disco.
    /// Ficheiro inexistente → registro vazio (não é erro).
    pub fn carregar_de_ficheiro(caminho: impl AsRef<Path>) -> Result<Self, String> {
        let caminho = caminho.as_ref();
        match std::fs::read_to_string(caminho) {
            Ok(texto) => Self::carregar_de_json(&texto),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::novo()),
            Err(e) => Err(format!("Não foi possível ler {}: {e}", caminho.display())),
        }
    }

    /// Serializa o registro para JSON.
    pub fn guardar_em_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    /// Escreve o registro num ficheiro JSON no disco.
    pub fn guardar_em_ficheiro(&self, caminho: impl AsRef<Path>) -> Result<(), String> {
        let caminho = caminho.as_ref();
        let json = self
            .guardar_em_json()
            .map_err(|e| format!("Não foi possível serializar o registro: {e}"))?;
        std::fs::write(caminho, json)
            .map_err(|e| format!("Não foi possível escrever {}: {e}", caminho.display()))
    }
}
