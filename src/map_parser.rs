//! Parser do mapa comercial e da grade musical em `.txt`.
//!
//! Implementa exatamente a gramática de `docs/FORMATO-TXT.md` (guia §5.1).
//! O mesmo código é partilhado pelo Play It! e pelo Make It!: o operador
//! monta o mapa no Bloco de Notas e o Make It! é só um editor mais
//! confortável do mesmo ficheiro.
//!
//! # Regras do parser
//!
//! - Ignorar linhas vazias e linhas `# comentário`; aceitar `HH:MM` e
//!   `H:MM` (`6:00` vale como `06:00`).
//! - Um horário pode repetir-se; **a ordem das linhas é a ordem de
//!   execução**.
//! - Código desconhecido (ex.: `ZZ`) → [`ParseError`] **não-fatal**, com o
//!   nº da linha. O item é descartado, mas o resto do mapa continua a ser
//!   lido — nunca quebra o mapa inteiro.
//! - Ficheiro em falta no horário → o Play It! salta o item e regista no
//!   log (ver [`crate::queue::PlayQueue::skip_missing`]); o Make It!
//!   mostra “em falta” antes de ir ao ar. O parser não toca no disco e
//!   por isso não verifica ficheiros.
//!
//! # Códigos reservados
//!
//! `VH` (vinheta), `VHC` (vinheta de hora certa), `HC` (hora certa);
//! códigos numéricos são comerciais.
//!
//! O código `TEMP` foi descontinuado em 08/12/2026 (a emissora não
//! usa leitura de temperatura): o parser rejeita-o com um aviso
//! próprio de descontinuação e o item é descartado, sem quebrar o mapa.
//! (ex.: `55` → ficheiro `0055 - Cliente X.mp3` na pasta `Comerciais/`).
//! Prefixos `MUS:` **[proposta]**, `TRILHA:` e `TEXTO:` resolvem para as
//! pastas `Musicas/`, `Trilhas/` e `Textos/`.
//!
//! Códigos personalizados (ex.: `VHTV`, `VHTVP1`) vivem no
//! [`crate::codigos::RegistroCodigos`] e são aceites por
//! [`parse_map_com_registro`] quando estão registados; sem registro,
//! continuam a ser erro não-fatal (“Código desconhecido”).

use crate::codigos::RegistroCodigos;
use serde::{Deserialize, Serialize};

/// Um item de um horário do mapa (ex.: `VH`, `55`, `VHC`, `HC`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapItemKind {
    /// Vinheta de hora / vinheta genérica (`VH`) — pasta `Vinhetas/`.
    Vinheta,
    /// Vinheta de hora certa (`VHC`) — pasta `Vinhetas/`.
    VinhetaHoraCerta,
    /// Hora certa (`HC`) — pasta `HoraCerta/`, ficheiros `HH` + `MM`.
    HoraCerta,
    /// Comercial / spot por código numérico (ex.: `Comercial("55")`).
    /// A pasta registada resolve código → ficheiro.
    Comercial(String),
    /// Música por código (`MUS:1234`) — **[proposta]** (guia §5.1).
    Musica(String),
    /// Trilha (`TRILHA:01`) — pasta `Trilhas/`.
    Trilha(String),
    /// Texto ao vivo (`TEXTO:02`) — pasta `Textos/`.
    Texto(String),
    /// Código personalizado registado em [`crate::codigos::RegistroCodigos`]
    /// (ex.: `VHTV`, `VHTVP1`). A resolução código → ficheiro faz-se no
    /// Play It! com `RegistroCodigos::resolver(codigo)`; o parser só
    /// guarda o código — a pasta e o modo vivem no registro, não no mapa.
    Personalizado {
        /// O código, normalizado (maiúsculas), ex.: `"VHTV"`.
        codigo: String,
    },
}

/// Um item tal como aparece numa linha do mapa, com o texto original.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapItem {
    /// O tipo do item (e o código, quando aplicável).
    pub kind: MapItemKind,
    /// Texto original do item, tal como estava no `.txt`
    /// (ex.: `"55"`, `"VH"`, `"MUS:1234"`).
    pub raw: String,
}

/// Uma linha de horário do mapa, com os seus itens por ordem de execução.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapEntry {
    /// Nº da linha no ficheiro original (a contar de 1).
    pub line: usize,
    /// Minutos desde as 00:00 (`hour * 60 + minute`).
    pub time_minutes: u16,
    /// Hora (0–23).
    pub hour: u8,
    /// Minuto (0–59).
    pub minute: u8,
    /// Itens do horário, na ordem em que aparecem na linha.
    pub items: Vec<MapItem>,
}

/// Um mapa comercial completo: as entradas por ordem de execução.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MapFile {
    /// Entradas do mapa, na ordem das linhas do ficheiro.
    pub entries: Vec<MapEntry>,
}

/// Um erro (ou aviso) de validação encontrado durante o parse.
///
/// Os erros deste parser são **não-fatais** por desenho: um código
/// desconhecido ou uma linha mal formada nunca impede a leitura do resto
/// do mapa. O campo `fatal` existe para a API futura — hoje nenhum erro
/// produzido por [`parse_map`] ou [`parse_grade_blocks`] é fatal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParseError {
    /// Nº da linha onde o problema foi encontrado (a contar de 1).
    pub line: usize,
    /// Mensagem em pt-BR, legível pelo operador.
    pub message: String,
    /// `true` só se o erro impedir qualquer continuação do parse.
    pub fatal: bool,
}

/// Lê um mapa comercial em `.txt`, com o registro padrão
/// ([`RegistroCodigos::padrao`]: só `VH`, `VHC` e `HC`).
///
/// Atalho para [`parse_map_com_registro`]; os testes existentes usam
/// esta função e continuam a passar sem alterações. Para aceitar
/// códigos personalizados (ex.: `VHTV`), use
/// [`parse_map_com_registro`] com o registro carregado de
/// `codigos.json`.
///
/// Devolve o mapa e a lista de erros de validação (não-fatais). Ver as
/// regras no cabeçalho deste módulo.
pub fn parse_map(input: &str) -> (MapFile, Vec<ParseError>) {
    parse_map_com_registro(input, &RegistroCodigos::padrao())
}

/// Lê um mapa comercial em `.txt` com um registro de códigos.
///
/// Igual a [`parse_map`], mas um token como `VHTV` ou `VHTVP1` é
/// aceite — como [`MapItemKind::Personalizado`] — quando estiver no
/// `registro`. Se não estiver, continua a ser um erro não-fatal
/// (“Código desconhecido”), exactamente como qualquer outro código por
/// registar: o item é descartado, mas o resto do mapa é lido.
pub fn parse_map_com_registro(
    input: &str,
    registro: &RegistroCodigos,
) -> (MapFile, Vec<ParseError>) {
    let mut entries = Vec::new();
    let mut errors = Vec::new();

    for (idx, raw_line) in input.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if starts_with_word_ignore_case(line, "BLOCO") {
            errors.push(ParseError {
                line: line_no,
                message: "Linha BLOCO encontrada num mapa comercial; \
                    use parse_grade_blocks para ler blocos de grade."
                    .to_string(),
                fatal: false,
            });
            continue;
        }

        let mut parts = line.splitn(2, char::is_whitespace);
        let time_token = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("").trim();
        let (hour, minute) = match parse_time_token(time_token) {
            Some(t) => t,
            None => {
                errors.push(ParseError {
                    line: line_no,
                    message: format!(
                        "Horário inválido: {time_token:?}. Esperado HH:MM (ex.: 06:00)."
                    ),
                    fatal: false,
                });
                continue;
            }
        };
        if rest.is_empty() {
            errors.push(ParseError {
                line: line_no,
                message: "Horário sem itens: a linha tem a hora mas nenhum código.".to_string(),
                fatal: false,
            });
            continue;
        }

        let mut items = Vec::new();
        for token in rest.split(',') {
            let token = token.trim();
            if token.is_empty() {
                continue;
            }
            match parse_item_token(token, registro) {
                Some(kind) => items.push(MapItem {
                    kind,
                    raw: token.to_string(),
                }),
                None => errors.push(ParseError {
                    line: line_no,
                    message: if token.eq_ignore_ascii_case("TEMP") {
                        "Código TEMP descontinuado: a leitura de temperatura foi removida a pedido da emissora (08/12/2026); retire TEMP do mapa."
                            .to_string()
                    } else {
                        format!("Código desconhecido: {token:?}.")
                    },
                    fatal: false,
                }),
            }
        }
        entries.push(MapEntry {
            line: line_no,
            time_minutes: hour as u16 * 60 + minute as u16,
            hour,
            minute,
            items,
        });
    }

    (MapFile { entries }, errors)
}

/// Serializa um [`MapFile`] para JSON (o formato que o Make It! exporta
/// para o Play It! — guia §5.1).
///
/// A desserialização faz-se com `serde_json::from_str::<MapFile>`; o
/// JSON é só um formato de intercâmbio — o `.txt` continua a ser o
/// contrato e a fonte legível por humanos.
pub fn map_to_json(map: &MapFile) -> serde_json::Result<String> {
    serde_json::to_string_pretty(map)
}

/// Escreve um [`MapFile`] de volta para o formato `.txt` do mapa.
///
/// Garante a ida e volta sem perda de **ordem e de itens**: um ficheiro
/// gerado por esta função é lido por [`parse_map`] com as mesmas entradas.
/// Os comentários (`# ...`) **não** são guardados no `MapFile` — o parser
/// ignora-os — por isso esta função não os reproduz. A preservação de
/// comentários numa edição pertence à camada do editor (Make It!), que
/// deve manter as linhas originais; ao parser cabe garantir ordem e
/// conteúdo das entradas.
pub fn format_map(map: &MapFile) -> String {
    let mut out = String::new();
    for entry in &map.entries {
        out.push_str(&format!("{:02}:{:02}", entry.hour, entry.minute));
        for (i, item) in entry.items.iter().enumerate() {
            if i == 0 {
                out.push(' ');
            } else {
                out.push_str(", ");
            }
            out.push_str(&item.raw);
        }
        out.push('\n');
    }
    out
}

/// Regra de sorteio/sequência de um bloco da grade musical.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GradeRule {
    /// Sorteio simples dentro da pasta do bloco.
    Sorteio,
    /// Toca os ficheiros da pasta por ordem.
    Sequencial,
    /// Não repetir a mesma música num intervalo de 2 horas.
    SemRepetir2h,
    /// Não repetir o mesmo artista num intervalo de 1 hora.
    SemRepetirArtista1h,
}

impl GradeRule {
    /// Nome da regra tal como aparece no `.txt` (ex.: `"sorteio"`).
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Sorteio => "sorteio",
            Self::Sequencial => "sequencial",
            Self::SemRepetir2h => "sem_repetir_2h",
            Self::SemRepetirArtista1h => "sem_repetir_artista_1h",
        }
    }
}

impl std::str::FromStr for GradeRule {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sorteio" => Ok(Self::Sorteio),
            "sequencial" => Ok(Self::Sequencial),
            "sem_repetir_2h" => Ok(Self::SemRepetir2h),
            "sem_repetir_artista_1h" => Ok(Self::SemRepetirArtista1h),
            other => Err(format!(
                "Regra desconhecida: {other:?}. Regras válidas: sorteio | sequencial | \
                 sem_repetir_2h | sem_repetir_artista_1h."
            )),
        }
    }
}

/// Uma meta de estilo dentro de um bloco (`sertanejo:40%`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GradeMeta {
    /// Estilo (ex.: `"sertanejo"`).
    pub style: String,
    /// Percentual pretendido dentro do bloco (0–100).
    pub percent: u8,
}

/// Um bloco da grade musical semanal.
///
/// ```text
/// BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sem_repetir_artista_1h | META=sertanejo:40%,pop:30%,mpb:30%
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GradeBlock {
    /// Nº da linha no ficheiro original (a contar de 1).
    pub line: usize,
    /// Início do bloco, em minutos desde as 00:00.
    pub start_minutes: u16,
    /// Fim do bloco, em minutos desde as 00:00.
    pub end_minutes: u16,
    /// Nome da pasta registada (ex.: `"Musicas_FM"`).
    pub folder: String,
    /// Regra de sorteio/sequência do bloco.
    pub rule: GradeRule,
    /// Metas por estilo (`META=...`); vazio quando o bloco não tem metas.
    pub metas: Vec<GradeMeta>,
}

impl GradeBlock {
    /// Hora de início (0–23).
    pub fn start_hour(&self) -> u8 {
        (self.start_minutes / 60) as u8
    }
    /// Minuto de início (0–59).
    pub fn start_minute(&self) -> u8 {
        (self.start_minutes % 60) as u8
    }
    /// Hora de fim (0–23).
    pub fn end_hour(&self) -> u8 {
        (self.end_minutes / 60) as u8
    }
    /// Minuto de fim (0–59).
    pub fn end_minute(&self) -> u8 {
        (self.end_minutes % 60) as u8
    }
    /// Duração do bloco, em minutos.
    pub fn duration_minutes(&self) -> u16 {
        self.end_minutes - self.start_minutes
    }
}

/// Lê os blocos (`BLOCO ...`) de uma grade musical semanal em `.txt`.
///
/// Devolve os blocos e a lista de erros de validação (não-fatais; um
/// bloco inválido é descartado sem impedir a leitura dos restantes).
/// Linhas que não são blocos — comentários, linhas vazias e linhas de
/// itens (`06:05 MUS:1234`, que pertencem ao mapa e se leem com
/// [`parse_map`]) — são ignoradas por esta função.
pub fn parse_grade_blocks(input: &str) -> (Vec<GradeBlock>, Vec<ParseError>) {
    let mut blocks = Vec::new();
    let mut errors = Vec::new();

    for (idx, raw_line) in input.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !starts_with_word_ignore_case(line, "BLOCO") {
            continue;
        }
        let rest = line["BLOCO".len()..].trim();
        match parse_grade_block_line(rest, line_no) {
            Ok(block) => blocks.push(block),
            Err(error) => errors.push(error),
        }
    }

    (blocks, errors)
}

fn parse_grade_block_line(rest: &str, line_no: usize) -> Result<GradeBlock, ParseError> {
    let err = |message: String| ParseError {
        line: line_no,
        message,
        fatal: false,
    };
    let segments: Vec<&str> = rest.split('|').map(str::trim).collect();
    if segments.is_empty() || segments[0].is_empty() {
        return Err(err("Bloco sem intervalo de horário. Esperado: \
             BLOCO HH:MM-HH:MM | PASTA=<nome> | REGRA=<regra>."
            .to_string()));
    }
    let (start_s, end_s) = segments[0].split_once('-').ok_or_else(|| {
        err(format!(
            "Intervalo inválido: {:?}. Esperado HH:MM-HH:MM.",
            segments[0]
        ))
    })?;
    let (start_h, start_m) = parse_time_token(start_s.trim()).ok_or_else(|| {
        err(format!(
            "Hora de início inválida: {:?}. Esperado HH:MM.",
            start_s.trim()
        ))
    })?;
    let (end_h, end_m) = parse_time_token(end_s.trim()).ok_or_else(|| {
        err(format!(
            "Hora de fim inválida: {:?}. Esperado HH:MM.",
            end_s.trim()
        ))
    })?;
    let start_minutes = start_h as u16 * 60 + start_m as u16;
    let end_minutes = end_h as u16 * 60 + end_m as u16;
    if end_minutes <= start_minutes {
        return Err(err(
            "O fim do bloco tem de ser depois do início.".to_string()
        ));
    }

    let mut folder: Option<String> = None;
    let mut rule = GradeRule::Sorteio;
    let mut metas = Vec::new();
    for seg in &segments[1..] {
        if seg.is_empty() {
            continue;
        }
        let (key, value) = seg
            .split_once('=')
            .ok_or_else(|| err(format!("Segmento inválido: {seg:?}. Esperado CHAVE=valor.")))?;
        match key.trim().to_ascii_uppercase().as_str() {
            "PASTA" => {
                let value = value.trim();
                if value.is_empty() {
                    return Err(err("PASTA sem nome.".to_string()));
                }
                folder = Some(value.to_string());
            }
            "REGRA" => {
                rule = value.trim().parse().map_err(err)?;
            }
            "META" => {
                metas = parse_metas(value.trim()).map_err(err)?;
            }
            other => {
                return Err(err(format!(
                    "Chave desconhecida no bloco: {other:?}. \
                     Chaves válidas: PASTA, REGRA, META."
                )));
            }
        }
    }
    let folder = folder.ok_or_else(|| {
        err("Bloco sem PASTA. Esperado: \
             BLOCO HH:MM-HH:MM | PASTA=<nome> | REGRA=<regra>."
            .to_string())
    })?;

    Ok(GradeBlock {
        line: line_no,
        start_minutes,
        end_minutes,
        folder,
        rule,
        metas,
    })
}

fn parse_metas(value: &str) -> Result<Vec<GradeMeta>, String> {
    let mut metas = Vec::new();
    for part in value.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (style, percent) = part.split_once(':').ok_or_else(|| {
            format!("META inválida: {part:?}. Esperado estilo:percentual, ex.: sertanejo:40%.")
        })?;
        let style = style.trim();
        if style.is_empty() {
            return Err(format!("META inválida: {part:?} (estilo vazio)."));
        }
        let percent = percent.trim().strip_suffix('%').unwrap_or(percent.trim());
        let percent: u8 = percent
            .parse()
            .map_err(|_| format!("Percentual inválido em META: {part:?}."))?;
        if percent > 100 {
            return Err(format!(
                "Percentual inválido em META: {part:?} (máximo 100)."
            ));
        }
        metas.push(GradeMeta {
            style: style.to_string(),
            percent,
        });
    }
    Ok(metas)
}

/// Aceita `HH:MM` e `H:MM`; devolve `(hora, minuto)` ou `None` se inválido.
fn parse_time_token(token: &str) -> Option<(u8, u8)> {
    let (hour_s, minute_s) = token.split_once(':')?;
    if hour_s.is_empty()
        || minute_s.is_empty()
        || !hour_s.chars().all(|c| c.is_ascii_digit())
        || !minute_s.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let hour: u8 = hour_s.parse().ok()?;
    let minute: u8 = minute_s.parse().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    Some((hour, minute))
}

/// Converte um item (`VH`, `55`, `VHTV`, `MUS:1234`, ...) em
/// [`MapItemKind`], com o registro de códigos para os personalizados.
/// Devolve `None` para códigos desconhecidos.
fn parse_item_token(token: &str, registro: &RegistroCodigos) -> Option<MapItemKind> {
    let upper = token.to_ascii_uppercase();
    match upper.as_str() {
        "VH" => return Some(MapItemKind::Vinheta),
        "VHC" => return Some(MapItemKind::VinhetaHoraCerta),
        "HC" => return Some(MapItemKind::HoraCerta),
        _ => {}
    }
    if !token.is_empty() && token.chars().all(|c| c.is_ascii_digit()) {
        return Some(MapItemKind::Comercial(token.to_string()));
    }
    if let Some(code) = strip_prefix_code(token, &upper, "MUS:") {
        return Some(MapItemKind::Musica(code));
    }
    if let Some(code) = strip_prefix_code(token, &upper, "TRILHA:") {
        return Some(MapItemKind::Trilha(code));
    }
    if let Some(code) = strip_prefix_code(token, &upper, "TEXTO:") {
        return Some(MapItemKind::Texto(code));
    }
    // Códigos personalizados (ex.: VHTV, VHTVP1): só valem se estiverem
    // no registro. A resolução para pasta/ficheiro é do Play It!.
    if registro.resolver(&upper).is_some() {
        return Some(MapItemKind::Personalizado {
            codigo: upper.clone(),
        });
    }
    None
}

/// Se `token` começar por `prefix` (sem sensibilidade a maiúsculas),
/// devolve o código a seguir ao prefixo; `None` se o código estiver vazio.
fn strip_prefix_code(token: &str, upper: &str, prefix: &str) -> Option<String> {
    if !upper.starts_with(prefix) {
        return None;
    }
    let code = token[prefix.len()..].trim();
    if code.is_empty() {
        None
    } else {
        Some(code.to_string())
    }
}

/// `true` se a linha começar pela palavra `word` (sem sensibilidade a
/// maiúsculas), seguida de fim de linha ou espaço.
fn starts_with_word_ignore_case(line: &str, word: &str) -> bool {
    if line.len() < word.len() {
        return false;
    }
    if !line[..word.len()].eq_ignore_ascii_case(word) {
        return false;
    }
    match line[word.len()..].chars().next() {
        None => true,
        Some(c) => c.is_whitespace(),
    }
}
