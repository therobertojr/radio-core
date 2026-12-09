//! Cadastro de clientes do módulo comercial (OPEC mínimo, P0-11).
//!
//! É o cadastro que o operador preenche antes de criar um contrato:
//! cada cliente tem os campos do cadastro comercial — nome, local de
//! cobrança, razão social, contato, classe, endereço, telefones, fax,
//! bairro, e-mail, CEP, cidade, UF, CNPJ e inscrição estadual.
//!
//! # Persistência
//!
//! O cadastro vive em `clientes.json` na pasta base da rádio
//! (`{"versao": 1, "clientes": [...]}`), no mesmo padrão de
//! `registos.json` / `codigos.json` ([`crate::registro_ficheiros`]):
//! ficheiro inexistente → cadastro vazio (não é erro); ficheiro
//! inválido → erro legível, sem apagar o original.
//!
//! # Regra de integridade
//!
//! Um cliente só pode ser removido depois de removidos todos os
//! seus contratos (ver [`CadastroClientes::remover`]): a remoção é
//! recusada com uma mensagem clara enquanto houver contratos.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Nome do ficheiro do cadastro de clientes, na pasta base da rádio.
pub const NOME_FICHEIRO_CLIENTES: &str = "clientes.json";

/// Um cliente do cadastro comercial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cliente {
    /// Identificador interno, atribuído pelo cadastro (`"CLI-0001"`,
    /// …). Não é o código do mapa — o código do mapa é o ID do
    /// contrato (ver [`crate::contratos::Contrato::id`]).
    pub id: String,
    /// Nome do cliente (obrigatório — é como o operador o procura).
    pub nome: String,
    /// Local de cobrança.
    #[serde(default)]
    pub local_cobranca: String,
    /// Razão social.
    #[serde(default)]
    pub razao_social: String,
    /// Pessoa de contato.
    #[serde(default)]
    pub contato: String,
    /// Classe do cliente (usada para separar clientes por classes).
    #[serde(default)]
    pub classe: String,
    /// Endereço (rua, número, complemento).
    #[serde(default)]
    pub endereco: String,
    /// Telefones (texto livre — pode ter mais do que um).
    #[serde(default)]
    pub telefones: String,
    /// Fax.
    #[serde(default)]
    pub fax: String,
    /// Bairro.
    #[serde(default)]
    pub bairro: String,
    /// E-mail.
    #[serde(default)]
    pub email: String,
    /// CEP.
    #[serde(default)]
    pub cep: String,
    /// Cidade.
    #[serde(default)]
    pub cidade: String,
    /// UF (ex.: `"PR"`).
    #[serde(default)]
    pub uf: String,
    /// CNPJ.
    #[serde(default)]
    pub cnpj: String,
    /// Inscrição estadual.
    #[serde(default)]
    pub inscricao_estadual: String,
}

impl Cliente {
    /// Cria um cliente já validado (só o nome é obrigatório).
    ///
    /// O `id` é atribuído pelo cadastro em
    /// [`CadastroClientes::adicionar`] — aqui recebe-se o id já
    /// escolhido (normalmente o próximo livre).
    pub fn novo(id: &str, nome: &str) -> Result<Self, String> {
        let nome = nome.trim();
        if nome.is_empty() {
            return Err("O nome do cliente não pode estar vazio.".to_string());
        }
        Ok(Self {
            id: id.trim().to_string(),
            nome: nome.to_string(),
            local_cobranca: String::new(),
            razao_social: String::new(),
            contato: String::new(),
            classe: String::new(),
            endereco: String::new(),
            telefones: String::new(),
            fax: String::new(),
            bairro: String::new(),
            email: String::new(),
            cep: String::new(),
            cidade: String::new(),
            uf: String::new(),
            cnpj: String::new(),
            inscricao_estadual: String::new(),
        })
    }
}

/// O cadastro de clientes (`clientes.json`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CadastroClientes {
    /// Versão do formato do ficheiro JSON (actual: `1`).
    #[serde(default = "versao_actual")]
    pub versao: u8,
    /// Clientes registados, por ordem de registo.
    #[serde(default)]
    pub clientes: Vec<Cliente>,
}

fn versao_actual() -> u8 {
    1
}

impl CadastroClientes {
    /// Cadastro vazio.
    pub fn novo() -> Self {
        Self {
            versao: 1,
            clientes: Vec::new(),
        }
    }

    /// Próximo identificador livre (`"CLI-0001"`, `"CLI-0002"`, …):
    /// o maior sufixo numérico existente + 1.
    pub fn proximo_id(&self) -> String {
        let mut max: u32 = 0;
        for c in &self.clientes {
            if let Some(sufixo) = c.id.strip_prefix("CLI-") {
                if let Ok(n) = sufixo.parse::<u32>() {
                    if n > max {
                        max = n;
                    }
                }
            }
        }
        format!("CLI-{:04}", max + 1)
    }

    /// Procura um cliente pelo id.
    pub fn procurar(&self, id: &str) -> Option<&Cliente> {
        self.clientes.iter().find(|c| c.id == id)
    }

    /// Procura um cliente pelo id (mutável, para edição).
    pub fn procurar_mut(&mut self, id: &str) -> Option<&mut Cliente> {
        self.clientes.iter_mut().find(|c| c.id == id)
    }

    /// Adiciona um cliente novo (com o nome obrigatório).
    ///
    /// O id é atribuído aqui (o próximo livre) e devolvido — a UI
    /// não inventa ids. Devolve o cliente criado.
    pub fn adicionar(&mut self, nome: &str) -> Result<Cliente, String> {
        let id = self.proximo_id();
        let cliente = Cliente::novo(&id, nome)?;
        self.clientes.push(cliente.clone());
        Ok(cliente)
    }

    /// Substitui os dados de um cliente existente (pelo id).
    /// O nome continua a ser obrigatório; o id não muda.
    pub fn editar(&mut self, cliente: Cliente) -> Result<(), String> {
        if cliente.nome.trim().is_empty() {
            return Err("O nome do cliente não pode estar vazio.".to_string());
        }
        match self.procurar_mut(&cliente.id) {
            Some(existente) => {
                *existente = cliente;
                Ok(())
            }
            None => Err(format!(
                "Cliente não encontrado: {:?} (não existe no cadastro).",
                cliente.id
            )),
        }
    }

    /// Remove um cliente — **só depois de removidos todos os seus
    /// contratos**.
    ///
    /// `contratos_do_cliente` é o nº de contratos que o cliente
    /// ainda tem (a UI conta-os no cadastro de contratos): se for
    /// maior do que zero, a remoção é recusada com uma mensagem
    /// clara — o operador tem de remover primeiro os contratos.
    /// Devolve `true` se removeu alguma coisa.
    pub fn remover(&mut self, id: &str, contratos_do_cliente: usize) -> Result<bool, String> {
        if contratos_do_cliente > 0 {
            let nome = self
                .procurar(id)
                .map(|c| c.nome.clone())
                .unwrap_or_else(|| id.to_string());
            return Err(format!(
                "O cliente \"{nome}\" não pode ser removido: ainda tem {contratos_do_cliente} contrato(s). Remova primeiro os contratos do cliente e volte a tentar."
            ));
        }
        let antes = self.clientes.len();
        self.clientes.retain(|c| c.id != id);
        Ok(self.clientes.len() != antes)
    }

    /// Lê um cadastro a partir de uma string JSON.
    pub fn carregar_de_json(json: &str) -> Result<Self, String> {
        let mut cadastro: Self =
            serde_json::from_str(json).map_err(|e| format!("clientes.json inválido: {e}"))?;
        cadastro.versao = 1;
        for c in &cadastro.clientes {
            if c.nome.trim().is_empty() {
                return Err(
                    "clientes.json inválido: há um cliente sem nome no cadastro.".to_string(),
                );
            }
        }
        Ok(cadastro)
    }

    /// Lê um cadastro a partir de um ficheiro JSON no disco.
    /// Ficheiro inexistente → cadastro vazio (não é erro).
    pub fn carregar_de_ficheiro(caminho: impl AsRef<Path>) -> Result<Self, String> {
        let caminho = caminho.as_ref();
        match std::fs::read_to_string(caminho) {
            Ok(texto) => Self::carregar_de_json(&texto),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::novo()),
            Err(e) => Err(format!("Não foi possível ler {}: {e}", caminho.display())),
        }
    }

    /// Serializa o cadastro para JSON.
    pub fn guardar_em_json(&self) -> serde_json::Result<String> {
        serde_json::to_string_pretty(self)
    }

    /// Escreve o cadastro num ficheiro JSON no disco.
    pub fn guardar_em_ficheiro(&self, caminho: impl AsRef<Path>) -> Result<(), String> {
        let caminho = caminho.as_ref();
        let json = self
            .guardar_em_json()
            .map_err(|e| format!("Não foi possível serializar o cadastro de clientes: {e}"))?;
        std::fs::write(caminho, json)
            .map_err(|e| format!("Não foi possível escrever {}: {e}", caminho.display()))
    }
}
