//! Cadastro de contratos do módulo comercial (OPEC mínimo, P0-11).
//!
//! É o cadastro que o operador preenche depois do cliente: cada
//! contrato tem título, ID, categoria, início/fim da validade,
//! agente, agência, ramo de actividade e total de inserções
//! contratadas — e uma programação (calendário) que diz em que dias
//! e a que horas o comercial vai ao ar.
//!
//! # O ID do contrato é o código do mapa
//!
//! O `id` do contrato é o código que vai para o mapa do dia — e é
//! também o código do(s) spot(s) registado(s) em `registos.json`
//! ([`crate::registro_ficheiros`]): um contrato com ID `"55"` usa
//! os spots registados com o código `"55"` (o resolvedor sorteia
//! entre eles — o rodízio de comerciais). Por isso o ID segue as
//! mesmas regras de forma dos códigos de ficheiro
//! ([`crate::registro_ficheiros::validar_codigo_arquivo`]: `A–Z0–9`,
//! máx. 10 caracteres, sem os reservados `VH`/`VHC`/`HC`/`TEMP`) e
//! é único entre os contratos. A conferência contra o
//! `registos.json` (há spot registado com este código?) é feita na
//! UI — aqui valida-se só a forma e a unicidade no cadastro.
//!
//! # Programação e mapa do dia
//!
//! Cada programação ([`ProgramacaoContrato`]) cobre um período
//! (`data_inicio`–`data_fim`), os dias da semana (Dom–Sáb), a
//! paridade dos dias (todos/pares/ímpares) e os horários do dia. O
//! nº de horários escolhidos tem de ser igual ao "Lançar" (nº de
//! inserções por dia): é o "Lançar" que diz quantas inserções há
//! por dia, e os horários dizem a que horas.
//!
//! A função `gerar_mapa_dia` recolhe, para uma data, as inserções
//! de todos os contratos activos nessa data (janela de validade do
//! contrato + período da programação + dia da semana + par/ímpar) e
//! devolve-as ordenadas por hora, já no formato das linhas do mapa
//! (`"HH:MM <código do contrato>"`). O ficheiro do dia escreve-se
//! com `formatar_mapa_dia`.
//!
//! # Persistência
//!
//! O cadastro vive em `contratos.json` na pasta base da rádio
//! (`{"versao": 1, "contratos": [...]}`), no mesmo padrão de
//! `registos.json` / `clientes.json`: ficheiro inexistente →
//! cadastro vazio (não é erro); ficheiro inválido → erro legível,
//! sem apagar o original.
//!
//! # Regra de integridade
//!
//! Um contrato só pode ser removido depois de removida toda a sua
//! programação (ver [`CadastroContratos::remover`]).

use crate::agendador::dias_desde_epoca;
use crate::registro_ficheiros::validar_codigo_arquivo;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Nome do ficheiro do cadastro de contratos, na pasta base da rádio.
pub const NOME_FICHEIRO_CONTRATOS: &str = "contratos.json";

/// Valida uma data `AAAA-MM-DD` (calendário real: mês 1–12, dia
/// dentro do mês, anos bissextos). Devolve a data normalizada.
fn validar_data(data: &str) -> Result<String, String> {
    let partes: Vec<&str> = data.trim().split('-').collect();
    if partes.len() != 3 || partes[0].len() != 4 || partes[1].len() != 2 || partes[2].len() != 2 {
        return Err(format!(
            "A data {data:?} é inválida: use o formato AAAA-MM-DD (ex.: 2026-12-09)."
        ));
    }
    let ano: i64 = partes[0]
        .parse()
        .map_err(|_| format!("A data {data:?} é inválida: o ano não é um número."))?;
    let mes: i64 = partes[1]
        .parse()
        .map_err(|_| format!("A data {data:?} é inválida: o mês não é um número."))?;
    let dia: i64 = partes[2]
        .parse()
        .map_err(|_| format!("A data {data:?} é inválida: o dia não é um número."))?;
    if !(1..=12).contains(&mes) {
        return Err(format!(
            "A data {data:?} é inválida: o mês tem de ser 1–12."
        ));
    }
    let bissexto = (ano % 4 == 0 && ano % 100 != 0) || ano % 400 == 0;
    let dias_no_mes = match mes {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if bissexto {
                29
            } else {
                28
            }
        }
    };
    if dia < 1 || dia > dias_no_mes {
        return Err(format!(
            "A data {data:?} é inválida: o mês {mes} de {ano} só tem {dias_no_mes} dias."
        ));
    }
    if dias_desde_epoca(data.trim()).is_none() {
        return Err(format!("A data {data:?} é inválida."));
    }
    Ok(data.trim().to_string())
}

/// Valida um horário `HH:MM` (00:00–23:59). Devolve-o normalizado.
fn validar_hora(hora: &str) -> Result<String, String> {
    let partes: Vec<&str> = hora.trim().split(':').collect();
    if partes.len() != 2 || partes[0].len() != 2 || partes[1].len() != 2 {
        return Err(format!(
            "O horário {hora:?} é inválido: use o formato HH:MM (ex.: 07:00)."
        ));
    }
    let hh: u32 = partes[0]
        .parse()
        .map_err(|_| format!("O horário {hora:?} é inválido: a hora não é um número."))?;
    let mm: u32 = partes[1]
        .parse()
        .map_err(|_| format!("O horário {hora:?} é inválido: o minuto não é um número."))?;
    if hh > 23 || mm > 59 {
        return Err(format!(
            "O horário {hora:?} é inválido: a hora vai de 00 a 23 e o minuto de 00 a 59."
        ));
    }
    Ok(hora.trim().to_string())
}

/// Dia da semana de uma data `AAAA-MM-DD`: 0 = domingo … 6 = sábado.
///
/// 1970-01-01 foi uma quinta-feira: `(dias + 4) % 7` dá 0 no
/// domingo (ver [`dias_desde_epoca`]).
pub fn dia_da_semana(data: &str) -> Option<usize> {
    let dias = dias_desde_epoca(data)?;
    Some((dias.rem_euclid(7) + 4).rem_euclid(7) as usize)
}

/// Dia do mês de uma data `AAAA-MM-DD` (1–31).
fn dia_do_mes(data: &str) -> Option<u32> {
    data.split('-').nth(2)?.parse().ok()
}

/// Paridade dos dias a programar: todos os dias, só os pares ou só
/// os ímpares (dias do mês).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Paridade {
    /// Todos os dias do período.
    #[default]
    Todos,
    /// Só os dias pares do mês (2, 4, 6, …).
    Pares,
    /// Só os dias ímpares do mês (1, 3, 5, …).
    Impares,
}

impl Paridade {
    /// Rótulo legível pelo operador, em pt-BR.
    pub fn rotulo(self) -> &'static str {
        match self {
            Paridade::Todos => "Todos os dias",
            Paridade::Pares => "Só dias pares",
            Paridade::Impares => "Só dias ímpares",
        }
    }
}

/// Uma programação de um contrato: em que dias e a que horas o
/// comercial vai ao ar dentro de um período.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramacaoContrato {
    /// Primeiro dia do período (`AAAA-MM-DD`).
    pub data_inicio: String,
    /// Último dia do período (`AAAA-MM-DD`, incluído).
    pub data_fim: String,
    /// Nº de inserções por dia ("Lançar"). Tem de ser igual ao nº
    /// de horários escolhidos — os horários dizem a que horas vão
    /// essas inserções.
    pub insercoes_por_dia: u32,
    /// Dias da semana a programar, por índice: 0 = domingo …
    /// 6 = sábado. Pelo menos um dia tem de estar marcado.
    pub dias_semana: [bool; 7],
    /// Paridade dos dias (todos/pares/ímpares).
    #[serde(default)]
    pub paridade: Paridade,
    /// Horários do dia (`HH:MM`), ordenados. O nº de horários é o
    /// "Lançar" — ver `insercoes_por_dia`.
    #[serde(default)]
    pub horarios: Vec<String>,
}

impl ProgramacaoContrato {
    /// Cria uma programação já validada.
    ///
    /// Valida: datas (`AAAA-MM-DD`, início ≤ fim), `insercoes_por_dia`
    /// ≥ 1, pelo menos um dia da semana marcado, horários `HH:MM`
    /// (ordenados ao guardar) e nº de horários = `insercoes_por_dia`.
    pub fn nova(
        data_inicio: &str,
        data_fim: &str,
        insercoes_por_dia: u32,
        dias_semana: [bool; 7],
        paridade: Paridade,
        horarios: &[String],
    ) -> Result<Self, String> {
        let data_inicio = validar_data(data_inicio)?;
        let data_fim = validar_data(data_fim)?;
        if data_fim < data_inicio {
            return Err(
                "A programação termina antes de começar: a data de fim tem de ser igual ou posterior à de início."
                    .to_string(),
            );
        }
        if insercoes_por_dia == 0 {
            return Err(
                "O nº de inserções por dia («Lançar») tem de ser pelo menos 1.".to_string(),
            );
        }
        if !dias_semana.iter().any(|d| *d) {
            return Err(
                "Escolha pelo menos um dia da semana (Dom–Sáb) para programar o contrato."
                    .to_string(),
            );
        }
        let mut horarios_validos: Vec<String> = Vec::new();
        for h in horarios {
            horarios_validos.push(validar_hora(h)?);
        }
        horarios_validos.sort();
        horarios_validos.dedup();
        if horarios_validos.len() as u32 != insercoes_por_dia {
            return Err(format!(
                "Escolheu {} horário(s), mas o \"Lançar\" é {insercoes_por_dia} inserção(ões) por dia: o nº de horários tem de ser igual ao nº de inserções por dia.",
                horarios_validos.len()
            ));
        }
        Ok(Self {
            data_inicio,
            data_fim,
            insercoes_por_dia,
            dias_semana,
            paridade,
            horarios: horarios_validos,
        })
    }

    /// `true` se esta programação gera inserções na data `data`
    /// (`AAAA-MM-DD`): dentro do período, no dia da semana marcado
    /// e com a paridade certa (dia do mês par/ímpar).
    pub fn cobre_data(&self, data: &str) -> bool {
        if data < self.data_inicio.as_str() || data > self.data_fim.as_str() {
            return false;
        }
        let Some(semana) = dia_da_semana(data) else {
            return false;
        };
        if !self.dias_semana[semana] {
            return false;
        }
        match self.paridade {
            Paridade::Todos => true,
            Paridade::Pares => dia_do_mes(data).map(|d| d % 2 == 0).unwrap_or(false),
            Paridade::Impares => dia_do_mes(data).map(|d| d % 2 == 1).unwrap_or(false),
        }
    }

    /// Nº de dias do período cobertos por esta programação
    /// (período + dia da semana + paridade). Usado para contar as
    /// inserções programadas de um contrato.
    pub fn dias_cobertos(&self) -> usize {
        // Contagem por iteração de datas textuais, dia a dia, sem
        // depender de conversão dias → data.
        let mut total = 0;
        let mut data = self.data_inicio.clone();
        loop {
            if self.cobre_data(&data) {
                total += 1;
            }
            if data == self.data_fim {
                break;
            }
            match proximo_dia(&data) {
                Some(proxima) => data = proxima,
                None => break,
            }
        }
        total
    }
}

/// Avança uma data `AAAA-MM-DD` um dia (calendário real).
fn proximo_dia(data: &str) -> Option<String> {
    let partes: Vec<&str> = data.split('-').collect();
    if partes.len() != 3 {
        return None;
    }
    let mut ano: i64 = partes[0].parse().ok()?;
    let mut mes: i64 = partes[1].parse().ok()?;
    let mut dia: i64 = partes[2].parse().ok()?;
    let bissexto = (ano % 4 == 0 && ano % 100 != 0) || ano % 400 == 0;
    let dias_no_mes = match mes {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if bissexto {
                29
            } else {
                28
            }
        }
    };
    dia += 1;
    if dia > dias_no_mes {
        dia = 1;
        mes += 1;
        if mes > 12 {
            mes = 1;
            ano += 1;
        }
    }
    Some(format!("{ano:04}-{mes:02}-{dia:02}"))
}

/// Um contrato do cadastro comercial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contrato {
    /// ID do contrato — **é o código que vai para o mapa** e o
    /// código do(s) spot(s) registado(s) em `registos.json`
    /// (normalizado: maiúsculas; zeros à esquerda ignorados nos
    /// numéricos — ex.: `"55"`). Único entre os contratos.
    pub id: String,
    /// Id do cliente a quem o contrato pertence (`Cliente::id`).
    pub cliente_id: String,
    /// Título do contrato (nome para identificar o comercial).
    pub titulo: String,
    /// Categoria do contrato.
    #[serde(default)]
    pub categoria: String,
    /// Início da validade (`AAAA-MM-DD`).
    pub valido_de: String,
    /// Fim da validade (`AAAA-MM-DD`, incluído).
    pub valido_ate: String,
    /// Agente (quem vendeu).
    #[serde(default)]
    pub agente: String,
    /// Agência.
    #[serde(default)]
    pub agencia: String,
    /// Ramo de actividade.
    #[serde(default)]
    pub ramo: String,
    /// Total de inserções contratadas.
    pub total_insercoes: u32,
    /// Programações do contrato (calendário). Um contrato novo
    /// começa sem programação; sem programação, não gera nada no
    /// mapa do dia.
    #[serde(default)]
    pub programacao: Vec<ProgramacaoContrato>,
}

impl Contrato {
    /// Cria um contrato já validado (sem programação — programa-se
    /// depois, na tela "Programar contrato").
    ///
    /// Valida: título obrigatório, ID com as regras de código de
    /// ficheiro ([`validar_codigo_arquivo`]), cliente obrigatório,
    /// validade (`AAAA-MM-DD`, fim ≥ início) e total de inserções
    /// ≥ 1.
    #[allow(clippy::too_many_arguments)]
    pub fn novo(
        id: &str,
        cliente_id: &str,
        titulo: &str,
        categoria: &str,
        valido_de: &str,
        valido_ate: &str,
        agente: &str,
        agencia: &str,
        ramo: &str,
        total_insercoes: u32,
    ) -> Result<Self, String> {
        let id = validar_codigo_arquivo(id)?;
        if cliente_id.trim().is_empty() {
            return Err("O contrato tem de pertencer a um cliente.".to_string());
        }
        let titulo = titulo.trim();
        if titulo.is_empty() {
            return Err("O título do contrato não pode estar vazio.".to_string());
        }
        let valido_de = validar_data(valido_de)?;
        let valido_ate = validar_data(valido_ate)?;
        if valido_ate < valido_de {
            return Err(
                "A validade termina antes de começar: o fim tem de ser igual ou posterior ao início."
                    .to_string(),
            );
        }
        if total_insercoes == 0 {
            return Err("O total de inserções contratadas tem de ser pelo menos 1.".to_string());
        }
        Ok(Self {
            id,
            cliente_id: cliente_id.trim().to_string(),
            titulo: titulo.to_string(),
            categoria: categoria.trim().to_string(),
            valido_de,
            valido_ate,
            agente: agente.trim().to_string(),
            agencia: agencia.trim().to_string(),
            ramo: ramo.trim().to_string(),
            total_insercoes,
            programacao: Vec::new(),
        })
    }

    /// `true` se o contrato está dentro da validade na data `data`
    /// (`AAAA-MM-DD`, limites incluídos).
    pub fn vigente_em(&self, data: &str) -> bool {
        data >= self.valido_de.as_str() && data <= self.valido_ate.as_str()
    }

    /// Nº total de inserções programadas no contrato (soma das
    /// programações: dias cobertos × horários por dia). Serve para
    /// comparar com o `total_insercoes` contratado.
    pub fn insercoes_programadas(&self) -> usize {
        self.programacao
            .iter()
            .map(|p| p.dias_cobertos() * p.horarios.len())
            .sum()
    }
}

/// Uma inserção do mapa do dia, gerada a partir da programação de
/// um contrato.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsercaoMapa {
    /// Hora da inserção (`HH:MM`).
    pub hora: String,
    /// Código do contrato — o código que vai para a linha do mapa.
    pub codigo: String,
    /// ID do contrato (igual ao código).
    pub contrato_id: String,
    /// Título do contrato (para a UI mostrar de quem é a inserção).
    pub titulo: String,
}

/// Gera as inserções do mapa do dia para a data `data`
/// (`AAAA-MM-DD`): recolhe as inserções programadas de todos os
/// contratos activos nessa data — janela de validade do contrato +
/// período, dia da semana e paridade da programação — e devolve-as
/// **ordenadas por hora** (em caso de empate, por código).
///
/// Um contrato fora da validade (ou sem programação que cubra a
/// data) não gera nada. Data inválida → lista vazia.
pub fn gerar_mapa_dia(data: &str, contratos: &[Contrato]) -> Vec<InsercaoMapa> {
    if validar_data(data).is_err() {
        return Vec::new();
    }
    let mut insercoes: Vec<InsercaoMapa> = Vec::new();
    for contrato in contratos {
        if !contrato.vigente_em(data) {
            continue;
        }
        for programacao in &contrato.programacao {
            if !programacao.cobre_data(data) {
                continue;
            }
            for hora in &programacao.horarios {
                insercoes.push(InsercaoMapa {
                    hora: hora.clone(),
                    codigo: contrato.id.clone(),
                    contrato_id: contrato.id.clone(),
                    titulo: contrato.titulo.clone(),
                });
            }
        }
    }
    insercoes.sort_by(|a, b| a.hora.cmp(&b.hora).then_with(|| a.codigo.cmp(&b.codigo)));
    insercoes
}

/// Formata as inserções do dia como ficheiro `.txt` do mapa
/// comercial: uma linha por inserção (`"HH:MM <código>"`, ordenada
/// por hora — a ordem das linhas é a ordem de execução), com um
/// comentário de cabeçalho com a data (extensão nossa, `#` — ver
/// `map_parser.rs`: o parser preserva os comentários).
///
/// O ficheiro do dia é **só o mapa comercial** — escreve-se em
/// `Mapas/comercial-AAAA-MM-DD.txt`, separado do mapa do dia
/// principal. O operador usa-o de duas formas: (1) carrega-o no
/// Play It! como mapa do dia, quando o dia só tem comerciais
/// programados aqui; (2) junta as suas linhas ao mapa do dia
/// existente (copiar e colar no `.txt` do dia, mantendo a ordem
/// por hora) — a junção automática ao mapa do dia é P1.
pub fn formatar_mapa_dia(data: &str, insercoes: &[InsercaoMapa]) -> String {
    let mut texto = format!(
        "# Mapa comercial — {data} (gerado pelo Make It! a partir dos contratos programados)\n"
    );
    for insercao in insercoes {
        texto.push_str(&format!("{} {}\n", insercao.hora, insercao.codigo));
    }
    texto
}

/// Nome do ficheiro do mapa comercial do dia, na pasta `Mapas` da
/// pasta base: `comercial-AAAA-MM-DD.txt`.
pub fn nome_ficheiro_mapa_dia(data: &str) -> String {
    format!("comercial-{data}.txt")
}

/// O cadastro de contratos (`contratos.json`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CadastroContratos {
    /// Versão do formato do ficheiro JSON (actual: `1`).
    #[serde(default = "versao_actual")]
    pub versao: u8,
    /// Contratos registados, por ordem de registo.
    #[serde(default)]
    pub contratos: Vec<Contrato>,
}

fn versao_actual() -> u8 {
    1
}

impl CadastroContratos {
    /// Cadastro vazio.
    pub fn novo() -> Self {
        Self {
            versao: 1,
            contratos: Vec::new(),
        }
    }

    /// Procura um contrato pelo ID (o código do mapa).
    pub fn procurar(&self, id: &str) -> Option<&Contrato> {
        let chave = validar_codigo_arquivo(id).unwrap_or_else(|_| id.trim().to_ascii_uppercase());
        self.contratos.iter().find(|c| c.id == chave)
    }

    /// Procura um contrato pelo ID (mutável, para edição e para
    /// programar).
    pub fn procurar_mut(&mut self, id: &str) -> Option<&mut Contrato> {
        let chave = validar_codigo_arquivo(id).unwrap_or_else(|_| id.trim().to_ascii_uppercase());
        self.contratos.iter_mut().find(|c| c.id == chave)
    }

    /// Todos os contratos de um cliente.
    pub fn do_cliente(&self, cliente_id: &str) -> Vec<&Contrato> {
        self.contratos
            .iter()
            .filter(|c| c.cliente_id == cliente_id)
            .collect()
    }

    /// Adiciona um contrato novo. Recusa: ID inválido (forma de
    /// código de ficheiro), ID já usado por outro contrato, título
    /// vazio, validade inválida ou total de inserções 0.
    pub fn adicionar(&mut self, contrato: Contrato) -> Result<(), String> {
        if self.procurar(&contrato.id).is_some() {
            return Err(format!(
                "Já existe um contrato com o ID {:?} (o ID é o código que vai para o mapa — tem de ser único). Escolha outro ID.",
                contrato.id
            ));
        }
        self.contratos.push(contrato);
        Ok(())
    }

    /// Substitui os dados de um contrato existente (pelo ID). O ID
    /// não muda; a programação existente é preservada quando o
    /// contrato novo não traz nenhuma (a edição na UI não apaga a
    /// programação — só a tela "Programar contrato" a altera).
    pub fn editar(&mut self, contrato: Contrato) -> Result<(), String> {
        match self.procurar_mut(&contrato.id) {
            Some(existente) => {
                let programacao = std::mem::take(&mut existente.programacao);
                *existente = contrato;
                if existente.programacao.is_empty() {
                    existente.programacao = programacao;
                }
                Ok(())
            }
            None => Err(format!(
                "Contrato não encontrado: {:?} (não existe no cadastro).",
                contrato.id
            )),
        }
    }

    /// Remove um contrato — **só depois de removida toda a sua
    /// programação**.
    ///
    /// Se o contrato ainda tiver programações, a remoção é recusada
    /// com uma mensagem clara — o operador tem de remover primeiro
    /// a programação (na tela "Programar contrato"). Devolve `true`
    /// se removeu alguma coisa.
    pub fn remover(&mut self, id: &str) -> Result<bool, String> {
        let contrato = self
            .procurar(id)
            .ok_or_else(|| format!("Contrato não encontrado: {id:?}."))?;
        if !contrato.programacao.is_empty() {
            return Err(format!(
                "O contrato \"{}\" ({}) não pode ser removido: ainda tem {} programação(ões). Remova primeiro a programação do contrato e volte a tentar.",
                contrato.titulo,
                contrato.id,
                contrato.programacao.len()
            ));
        }
        let chave = contrato.id.clone();
        let antes = self.contratos.len();
        self.contratos.retain(|c| c.id != chave);
        Ok(self.contratos.len() != antes)
    }

    /// Adiciona uma programação a um contrato.
    ///
    /// A programação tem de caber dentro da validade do contrato:
    /// um período fora da vigência é recusado com mensagem clara.
    pub fn adicionar_programacao(
        &mut self,
        contrato_id: &str,
        programacao: ProgramacaoContrato,
    ) -> Result<(), String> {
        let contrato = self
            .procurar_mut(contrato_id)
            .ok_or_else(|| format!("Contrato não encontrado: {contrato_id:?}."))?;
        if programacao.data_inicio < contrato.valido_de
            || programacao.data_fim > contrato.valido_ate
        {
            return Err(format!(
                "A programação ({} a {}) sai da validade do contrato ({} a {}): programe só dentro da vigência.",
                programacao.data_inicio,
                programacao.data_fim,
                contrato.valido_de,
                contrato.valido_ate
            ));
        }
        contrato.programacao.push(programacao);
        Ok(())
    }

    /// Remove uma programação de um contrato (pelo índice na lista
    /// de programações). Devolve `true` se removeu alguma coisa.
    pub fn remover_programacao(
        &mut self,
        contrato_id: &str,
        indice: usize,
    ) -> Result<bool, String> {
        let contrato = self
            .procurar_mut(contrato_id)
            .ok_or_else(|| format!("Contrato não encontrado: {contrato_id:?}."))?;
        if indice >= contrato.programacao.len() {
            return Ok(false);
        }
        contrato.programacao.remove(indice);
        Ok(true)
    }

    /// Lê um cadastro a partir de uma string JSON.
    ///
    /// Valida cada contrato ao ler (ID, validade, programação):
    /// um `contratos.json` com um contrato inválido é recusado
    /// inteiro, sem apagar o original.
    pub fn carregar_de_json(json: &str) -> Result<Self, String> {
        let mut cadastro: Self =
            serde_json::from_str(json).map_err(|e| format!("contratos.json inválido: {e}"))?;
        cadastro.versao = 1;
        let mut ids: Vec<String> = Vec::new();
        for c in cadastro.contratos.iter_mut() {
            if ids.contains(&c.id) {
                return Err(format!(
                    "contratos.json inválido: o ID {:?} está atribuído a mais do que um contrato.",
                    c.id
                ));
            }
            ids.push(c.id.clone());
            // Revalidar o contrato inteiro (ID, datas, programação)
            // — um ficheiro editado à mão com dados inválidos não
            // entra no cadastro em silêncio. A programação
            // revalidada substitui a lida (horários ordenados, sem
            // duplicados).
            let mut revalidado = Contrato::novo(
                &c.id,
                &c.cliente_id,
                &c.titulo,
                &c.categoria,
                &c.valido_de,
                &c.valido_ate,
                &c.agente,
                &c.agencia,
                &c.ramo,
                c.total_insercoes,
            )
            .map_err(|e| format!("contratos.json inválido (contrato {:?}): {e}", c.id))?;
            for p in &c.programacao {
                let revalidada = ProgramacaoContrato::nova(
                    &p.data_inicio,
                    &p.data_fim,
                    p.insercoes_por_dia,
                    p.dias_semana,
                    p.paridade,
                    &p.horarios,
                )
                .map_err(|e| format!("contratos.json inválido (contrato {:?}): {e}", c.id))?;
                revalidado.programacao.push(revalidada);
            }
            *c = revalidado;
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
            .map_err(|e| format!("Não foi possível serializar o cadastro de contratos: {e}"))?;
        std::fs::write(caminho, json)
            .map_err(|e| format!("Não foi possível escrever {}: {e}", caminho.display()))
    }
}
