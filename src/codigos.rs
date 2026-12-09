//! Códigos personalizáveis do mapa (`.txt`) — `src/codigos.rs`.
//!
//! Os códigos padrão da emissora, confirmados pelo Roberto em
//! 08/12/2026, são `VH`, `VHC`, `HC`. O código `TEMP` (temperatura)
//! foi descontinuado a pedido da emissora em 08/12/2026: deixou de
//! resolver e deixou de ser um código padrão, mas continua reservado
//! para não poder ser recriado com outro significado. Este módulo permite criar códigos próprios sem tocar
//! no parser nem na gramática do `.txt` — por exemplo, vinhetas
//! sazonais de verão numa pasta própria sob o código `VHTV`, e
//! vinhetas de passagem `VHTVP1`, `VHTVP2`, etc.
//!
//! # Como funciona
//!
//! - Os 3 códigos padrão vivem sempre no [`RegistroCodigos::padrao`]
//!   e não podem ser apagados nem redefinidos.
//! - Os códigos personalizados vivem num ficheiro JSON
//!   (`codigos.json`, ver [`RegistroCodigos::carregar_de_ficheiro`]) e
//!   são carregados pelo Play It! e pelo Make It! ao arrancar.
//! - O parser ([`crate::map_parser::parse_map_com_registro`]) só
//!   aceita um código personalizado se ele estiver no registro; se não
//!   estiver, o código continua a ser um erro **não-fatal** (“Código
//!   desconhecido”), como qualquer outro código por registar.
//! - A resolução código → ficheiro é feita pelo Play It! no momento da
//!   execução, a partir do [`CodigoPersonalizado`] (pasta + modo).
//!   O parser não toca no disco e por isso não verifica ficheiros.
//!
//! # Regras de validação ([`validar_codigo`])
//!
//! - Só letras `A–Z` e dígitos `0–9`, no máximo 10 caracteres,
//!   sem espaços. Minúsculas são normalizadas para maiúsculas.
//! - Não pode colidir com os reservados `VH`, `VHC`, `HC`, `TEMP`.
//! - Não pode ser só numérico: códigos só com dígitos são comerciais
//!   (`55`, `23`, …) e já têm outro significado no mapa.
//!
//! # Excepção P0-8: códigos reservados como código de pasta
//!
//! A proibição acima vale para **códigos personalizados** (os que se
//! criam em `codigos.json` e se usam no mapa). Não vale para o
//! **código de uma pasta** em `pastas.json`: uma pasta pode — e, nas
//! pastas padrão, deve — usar o código reservado da sua categoria
//! (pasta de Hora Certa → `HC`; pasta de vinhetas → `VH`/`VHC`),
//! como na tabela de pastas do manual. É a opção A do P0-8: sem ela,
//! o Gestor recusava editar a pasta padrão de Hora Certa (código
//! `HC`) que o próprio Play It! cria, e o Make It! aceitava o que o
//! Gestor recusava. A regra vive em
//! [`codigo_reservado_permitido_para_categoria`] e é espelhada nas
//! validações do Gestor (`validarCodigo`) e do Cadastro de Pastas do
//! Make It!. `TEMP` continua proibido em todo o lado: a temperatura
//! foi descontinuada e nenhuma categoria actual o usa.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Códigos reservados — os 3 códigos padrão da emissora mais o
/// `TEMP`, descontinuado: `TEMP` já não resolve nem é um código
/// padrão, mas continua reservado para não poder ser recriado com
/// outro significado (os mapas antigos ainda o contêm).
/// Um código personalizado nunca pode ser um destes.
pub const CODIGOS_RESERVADOS: [&str; 4] = ["VH", "VHC", "HC", "TEMP"];

/// Tamanho máximo de um código personalizado (em caracteres).
pub const TAMANHO_MAXIMO_CODIGO: usize = 10;

/// O tipo de material que um código representa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TipoCodigo {
    /// Vinheta genérica (ex.: `VHTV`, `VHTVP1`).
    Vinheta,
    /// Vinheta de hora certa.
    VinhetaHora,
    /// Hora certa (voz).
    HoraCerta,
    /// Comercial / spot.
    Comercial,
    /// Música.
    Musica,
    /// Trilha.
    Trilha,
    /// Texto ao vivo.
    Texto,
    /// Pasta de sorteio: o código aponta para uma pasta inteira e o
    /// Play It! sorteia um ficheiro dela a cada execução.
    PastaSorteio,
}

/// Como o Play It! resolve um código para um ficheiro de áudio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModoResolucao {
    /// Um ficheiro exato dentro da pasta (ver
    /// [`CodigoPersonalizado::padrao_arquivo`], ex.: `"passagem1.mp3"`).
    FicheiroExato,
    /// Sorteia um ficheiro de áudio da pasta a cada execução.
    SorteioNaPasta,
    /// Toca os ficheiros da pasta por ordem (alfabética ou de cadastro).
    SequencialNaPasta,
}

/// Um código personalizado registado pela emissora.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodigoPersonalizado {
    /// O código, normalizado (maiúsculas, `A–Z0–9`, máx. 10 caracteres).
    /// Ex.: `"VHTV"`, `"VHTVP1"`.
    pub codigo: String,
    /// Descrição legível pelo operador, ex.: "Vinhetas de verão".
    pub descricao: String,
    /// O tipo de material que o código representa.
    pub tipo: TipoCodigo,
    /// Pasta onde vivem os ficheiros, relativa à pasta da rádio
    /// (ex.: `"Vinhetas/Verao"`). No Windows usa-se a mesma barra
    /// (`/`); o Play It! converte para o separador do SO.
    pub pasta: String,
    /// Ficheiro exato dentro da pasta, quando o modo é
    /// [`ModoResolucao::FicheiroExato`] (ex.: `"passagem1.mp3"`).
    /// `None` nos modos de sorteio/sequencial — ou um padrão como
    /// `"*.mp3"` para limitar os ficheiros considerados.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub padrao_arquivo: Option<String>,
    /// Como resolver o código para um ficheiro.
    pub modo: ModoResolucao,
}

impl CodigoPersonalizado {
    /// Cria um código já normalizado e validado.
    ///
    /// Devolve `Err` com a mensagem em pt-BR se o código for inválido
    /// ou colidir com um reservado ou com um código numérico.
    pub fn novo(
        codigo: &str,
        descricao: &str,
        tipo: TipoCodigo,
        pasta: &str,
        padrao_arquivo: Option<String>,
        modo: ModoResolucao,
    ) -> Result<Self, String> {
        let codigo = validar_codigo(codigo)?;
        let pasta = pasta.trim();
        if pasta.is_empty() {
            return Err("A pasta do código não pode estar vazia.".to_string());
        }
        if modo == ModoResolucao::FicheiroExato
            && padrao_arquivo.as_deref().map(str::trim) == Some("")
        {
            return Err(format!(
                "O código {codigo} usa modo FicheiroExato mas não tem ficheiro (padrao_arquivo)."
            ));
        }
        Ok(Self {
            codigo,
            descricao: descricao.trim().to_string(),
            tipo,
            pasta: pasta.to_string(),
            padrao_arquivo: padrao_arquivo.map(|p| p.trim().to_string()),
            modo,
        })
    }
}

/// Normaliza e valida um código personalizado.
///
/// Aceita minúsculas (normaliza para maiúsculas) e devolve o código
/// normalizado. Rejeita: vazio, mais de 10 caracteres, qualquer
/// carácter fora de `A–Z0–9` (espaços, `-`, `_`, `:`, …), códigos
/// reservados (`VH`, `VHC`, `HC`, `TEMP`) e códigos só numéricos
/// (esses são comerciais e já têm significado no mapa).
///
/// Isto vale para **códigos personalizados** (`codigos.json`). O
/// código de uma **pasta** (`pastas.json`) é outro cadastro: aí os
/// reservados são permitidos quando correspondem à categoria da
/// pasta — ver [`codigo_reservado_permitido_para_categoria`]
/// (excepção P0-8).
pub fn validar_codigo(codigo: &str) -> Result<String, String> {
    let normalizado = codigo.trim().to_ascii_uppercase();
    if normalizado.is_empty() {
        return Err("O código não pode estar vazio.".to_string());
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
            "O código {normalizado:?} é reservado (VH / VHC / HC / TEMP) e não pode ser redefinido."
        ));
    }
    if normalizado.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!(
            "O código {normalizado:?} é só numérico: códigos só com dígitos são comerciais e já têm significado no mapa."
        ));
    }
    Ok(normalizado)
}

/// `true` se um código reservado pode ser o código de uma pasta
/// daquela categoria (excepção P0-8, opção A).
///
/// O mapa categoria → códigos reservados permitidos (a categoria é o
/// `tipo` do `pastas.json`, o mesmo do Gestor e do Cadastro de Pastas
/// do Make It!):
///
/// | categoria (`tipo`) | códigos permitidos |
/// |---|---|
/// | `hora_certa` | `HC` |
/// | `vinheta` | `VH`, `VHC` |
///
/// Qualquer outro reservado noutra categoria — e `TEMP` em todas,
/// porque a temperatura foi descontinuada e nenhuma categoria actual
/// o usa — continua proibido. Códigos não reservados devolvem sempre
/// `false` (aqui só se decide a excepção, não a validade geral).
///
/// Isto é a definição canónica da regra; as validações da UI
/// (Gestor `validarCodigo`, Cadastro de Pastas do Make It!)
/// espelham-na — não há pacote TypeScript partilhado entre as duas
/// apps, por isso a função vive duplicada nas duas, com um comentário
/// a apontar para aqui. O motor não precisa dela: o token `HC` no
/// mapa resolve-se pelo tipo (`MapItemKind::HoraCerta` → pasta de
/// hora certa do `pastas.json`), não pelo código da pasta.
///
/// ```
/// use radio_core::codigos::codigo_reservado_permitido_para_categoria;
/// assert!(codigo_reservado_permitido_para_categoria("HC", "hora_certa"));
/// assert!(codigo_reservado_permitido_para_categoria("VH", "vinheta"));
/// assert!(!codigo_reservado_permitido_para_categoria("HC", "vinheta"));
/// assert!(!codigo_reservado_permitido_para_categoria("TEMP", "hora_certa"));
/// ```
pub fn codigo_reservado_permitido_para_categoria(codigo: &str, categoria: &str) -> bool {
    let codigo = codigo.trim().to_ascii_uppercase();
    if !CODIGOS_RESERVADOS.contains(&codigo.as_str()) {
        return false;
    }
    match categoria.trim().to_ascii_lowercase().as_str() {
        "hora_certa" => codigo == "HC",
        "vinheta" => codigo == "VH" || codigo == "VHC",
        _ => false,
    }
}

/// O registro de códigos que o parser e o Play It! usam.
///
/// Junta os 3 códigos padrão (sempre presentes) com os códigos
/// personalizados carregados de `codigos.json`. O registo é só dados:
/// não toca no disco excepto nas funções `carregar_*` / `guardar_*`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistroCodigos {
    /// Versão do formato do ficheiro JSON (actual: `1`).
    #[serde(default = "versao_actual")]
    pub versao: u8,
    /// Os 3 códigos padrão (`VH`, `VHC`, `HC`). Não vão para o
    /// ficheiro JSON — são reconstruídos sempre que o registro é
    /// criado ou carregado — e por isso este campo é `#[serde(skip)]`.
    #[serde(skip)]
    pub padroes: Vec<CodigoPersonalizado>,
    /// Códigos personalizados, por ordem de criação.
    #[serde(default)]
    pub personalizados: Vec<CodigoPersonalizado>,
}

fn versao_actual() -> u8 {
    1
}

impl Default for RegistroCodigos {
    /// O registro por omissão é o registro padrão (3 códigos, sem
    /// personalizados) — nunca um registro vazio sem os padrões.
    fn default() -> Self {
        Self::padrao()
    }
}

impl RegistroCodigos {
    /// O registro padrão: só os 3 códigos da emissora, sem
    /// personalizados. É o que [`crate::map_parser::parse_map`] usa
    /// quando não recebe outro registro.
    pub fn padrao() -> Self {
        Self {
            versao: 1,
            padroes: Self::codigos_padrao(),
            personalizados: Vec::new(),
        }
    }

    /// Os 3 códigos padrão, como [`CodigoPersonalizado`]s.
    pub fn codigos_padrao() -> Vec<CodigoPersonalizado> {
        vec![
            CodigoPersonalizado {
                codigo: "VH".to_string(),
                descricao: "Vinheta de hora / vinheta genérica".to_string(),
                tipo: TipoCodigo::Vinheta,
                pasta: "Vinhetas".to_string(),
                padrao_arquivo: None,
                modo: ModoResolucao::SorteioNaPasta,
            },
            CodigoPersonalizado {
                codigo: "VHC".to_string(),
                descricao: "Vinheta de hora certa".to_string(),
                tipo: TipoCodigo::VinhetaHora,
                pasta: "Vinhetas".to_string(),
                padrao_arquivo: None,
                modo: ModoResolucao::SorteioNaPasta,
            },
            CodigoPersonalizado {
                codigo: "HC".to_string(),
                descricao: "Hora certa (voz) — ficheiros HH + MM".to_string(),
                tipo: TipoCodigo::HoraCerta,
                pasta: "HoraCerta".to_string(),
                padrao_arquivo: None,
                modo: ModoResolucao::FicheiroExato,
            },
        ]
    }

    /// Resolve um código (sem sensibilidade a maiúsculas/minúsculas)
    /// para a sua definição — padrão ou personalizado.
    /// Devolve `None` se o código não estiver registado.
    pub fn resolver(&self, codigo: &str) -> Option<&CodigoPersonalizado> {
        let normalizado = codigo.trim().to_ascii_uppercase();
        // Os padrões são poucos e fixos; procurá-los primeiro deixa
        // claro que um personalizado nunca os pode tapar.
        if let Some(def) = self.padroes.iter().find(|d| d.codigo == normalizado) {
            return Some(def);
        }
        self.personalizados.iter().find(|c| c.codigo == normalizado)
    }

    /// Todos os códigos conhecidos: os 3 padrões + os personalizados.
    pub fn todos(&self) -> Vec<&CodigoPersonalizado> {
        let mut todos: Vec<&CodigoPersonalizado> = self.padroes.iter().collect();
        todos.extend(self.personalizados.iter());
        todos
    }

    /// Adiciona um código personalizado, já validado.
    ///
    /// Rejeita códigos inválidos, colisões com os reservados, códigos
    /// só numéricos e duplicados de um código já registado.
    pub fn adicionar(&mut self, codigo: CodigoPersonalizado) -> Result<(), String> {
        let normalizado = validar_codigo(&codigo.codigo)?;
        if self.resolver(&normalizado).is_some() {
            return Err(format!("O código {normalizado:?} já está registado."));
        }
        let mut codigo = codigo;
        codigo.codigo = normalizado;
        self.personalizados.push(codigo);
        Ok(())
    }

    /// Remove um código personalizado. Os 3 padrões não podem ser
    /// removidos. Devolve `true` se removeu alguma coisa.
    pub fn remover(&mut self, codigo: &str) -> bool {
        let normalizado = codigo.trim().to_ascii_uppercase();
        if CODIGOS_RESERVADOS.contains(&normalizado.as_str()) {
            return false;
        }
        let antes = self.personalizados.len();
        self.personalizados.retain(|c| c.codigo != normalizado);
        self.personalizados.len() != antes
    }

    /// Valida todos os personalizados do registro (duplicados e
    /// colisões). Devolve a lista de problemas, em pt-BR; vazia = OK.
    pub fn validar_todos(&self) -> Vec<String> {
        let mut problemas = Vec::new();
        let mut vistos: Vec<&str> = Vec::new();
        for codigo in &self.personalizados {
            match validar_codigo(&codigo.codigo) {
                Ok(normalizado) => {
                    if normalizado != codigo.codigo {
                        problemas.push(format!(
                            "O código {:?} não está normalizado (devia ser {normalizado:?}).",
                            codigo.codigo
                        ));
                    }
                    if vistos.contains(&codigo.codigo.as_str()) {
                        problemas.push(format!(
                            "O código {:?} está duplicado no registro.",
                            codigo.codigo
                        ));
                    }
                    vistos.push(codigo.codigo.as_str());
                }
                Err(erro) => problemas.push(erro),
            }
            if codigo.pasta.trim().is_empty() {
                problemas.push(format!("O código {:?} não tem pasta.", codigo.codigo));
            }
        }
        problemas
    }

    /// Lê um registro a partir de uma string JSON.
    ///
    /// Formato aceite: `{"versao": 1, "personalizados": [...]}`.
    /// Os 3 padrões não vêm no ficheiro — são sempre adicionados pelo
    /// [`RegistroCodigos::padrao`].
    ///
    /// Carga **tolerante** (AU-M18): uma entrada inválida (código mau,
    /// pasta vazia, duplicado, JSON de entrada incompleto) é saltada
    /// — o resto do registro continua a valer. Só um JSON que nem sequer
    /// se consegue ler como objeto (sintaxe partida, `personalizados`
    /// sem ser lista) é que falha o registro inteiro. Use
    /// [`RegistroCodigos::carregar_de_json_com_avisos`] para saber
    /// quais as entradas saltadas e porquê.
    pub fn carregar_de_json(json: &str) -> Result<Self, String> {
        Self::carregar_de_json_com_avisos(json).map(|(registro, _avisos)| registro)
    }

    /// Como [`RegistroCodigos::carregar_de_json`], mas devolve também
    /// os avisos das entradas saltadas (uma por entrada inválida, em
    /// pt-BR, com o índice da entrada). A aplicação deve mostrar estes
    /// avisos ao operador — um `codigos.json` editado à mão com um erro
    /// já não deita abaixo o registro inteiro, mas o operador tem de
    /// saber que uma entrada foi ignorada.
    pub fn carregar_de_json_com_avisos(json: &str) -> Result<(Self, Vec<String>), String> {
        let valor: serde_json::Value =
            serde_json::from_str(json).map_err(|e| format!("codigos.json inválido: {e}"))?;
        let objeto = valor
            .as_object()
            .ok_or_else(|| "codigos.json inválido: esperado um objeto JSON.".to_string())?;
        let mut registro = Self::padrao();
        let mut avisos = Vec::new();
        let entradas = match objeto.get("personalizados") {
            None => Vec::new(),
            Some(v) => v
                .as_array()
                .ok_or_else(|| {
                    "codigos.json inválido: \"personalizados\" tem de ser uma lista.".to_string()
                })?
                .clone(),
        };
        for (idx, entrada) in entradas.iter().enumerate() {
            let codigo: CodigoPersonalizado = match serde_json::from_value(entrada.clone()) {
                Ok(c) => c,
                Err(e) => {
                    avisos.push(format!(
                        "Entrada {idx} do registro ignorada (JSON inválido): {e}."
                    ));
                    continue;
                }
            };
            if codigo.pasta.trim().is_empty() {
                avisos.push(format!(
                    "Entrada {idx} do registro ignorada: o código {:?} não tem pasta.",
                    codigo.codigo
                ));
                continue;
            }
            match registro.adicionar(codigo) {
                Ok(()) => {}
                Err(erro) => {
                    avisos.push(format!("Entrada {idx} do registro ignorada: {erro}"));
                }
            }
        }
        Ok((registro, avisos))
    }

    /// Lê um registro a partir de um ficheiro JSON no disco.
    pub fn carregar_de_ficheiro(caminho: impl AsRef<Path>) -> Result<Self, String> {
        let caminho = caminho.as_ref();
        let texto = std::fs::read_to_string(caminho)
            .map_err(|e| format!("Não foi possível ler {}: {e}", caminho.display()))?;
        Self::carregar_de_json(&texto)
    }

    /// Serializa só os personalizados para JSON (os padrões não são
    /// guardados — são reconstruídos por [`RegistroCodigos::padrao`]).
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
