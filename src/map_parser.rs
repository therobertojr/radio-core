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
use crate::schedule::BlockMode;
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
    /// Comentários (`# ...`) do ficheiro, por ordem de linha.
    /// [`format_map`] reproduz-nos no lugar original (AU-B6).
    /// `#[serde(default)]` para ler mapas guardados antes desta
    /// versão, que não trazem comentários.
    #[serde(default)]
    pub comentarios: Vec<ComentarioMapa>,
    /// Marcadores de modo de bloco (`HH:MM FIXO` / `DESCARTE` /
    /// `LOCKED`, A2): o bloco que começa nesse horário executa nesse
    /// modo em vez de `Normal`. `#[serde(default)]` para mapas
    /// guardados antes desta versão.
    #[serde(default)]
    pub modos: Vec<ModoBloco>,
}

/// Marcador de modo de um bloco do mapa (`HH:MM FIXO`, A2).
///
/// Uma linha do mapa comercial com só o horário e a palavra do modo
/// (`07:00 FIXO`) não é um horário com itens: é a declaração de que
/// o bloco que começa às 07:00 é FIXO (corta o item anterior à hora
/// exata). Vale também `DESCARTE` (espera o item terminar e descarta
/// a sobra) e `LOCKED` (o bloco não se edita no ar — só o Admin o
/// desbloqueia, editando o `.txt`). Sem marcador, o bloco é normal.
/// A agenda derivada do mapa (`agenda_do_mapa`, no Play It!) aplica
/// o marcador ao bloco com o mesmo início; quando há grade do dia,
/// a agenda vem da grade e os marcadores do mapa não se aplicam.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModoBloco {
    /// Nº da linha no ficheiro original (a contar de 1).
    pub line: usize,
    /// Início do bloco, em minutos desde as 00:00.
    pub time_minutes: u16,
    /// Modo do bloco.
    pub modo: BlockMode,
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
    let mut comentarios = Vec::new();
    let mut modos = Vec::new();

    for (idx, raw_line) in input.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            // AU-B6: guardar o comentário para `format_map` o
            // reproduzir no lugar original.
            comentarios.push(ComentarioMapa {
                line: line_no,
                texto: line.to_string(),
            });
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
        // A2 — marcador de modo do bloco: uma linha com só o horário
        // e a palavra do modo (`07:00 FIXO`) declara o modo do bloco
        // que começa nesse horário (não é um horário com itens).
        if let Some(modo) = BlockMode::de_texto(rest) {
            modos.push(ModoBloco {
                line: line_no,
                time_minutes: hour as u16 * 60 + minute as u16,
                modo,
            });
            continue;
        }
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
                    } else if eh_refrao_nao_suportado(token) {
                        mensagem_refrao_nao_suportado(token)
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

    (
        MapFile {
            entries,
            comentarios,
            modos,
        },
        errors,
    )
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
/// Os comentários (`# ...`) **são** reproduzidos no lugar original
/// (AU-B6): o parser guarda-os em [`MapFile::comentarios`] com o nº da
/// linha, e esta função intercala-os com as entradas por ordem de linha.
pub fn format_map(map: &MapFile) -> String {
    // Linhas (nº original, texto) de entradas, de comentários e de
    // marcadores de modo, intercaladas por ordem de linha.
    let mut linhas: Vec<(usize, String)> = Vec::new();
    for entry in &map.entries {
        let mut texto = format!("{:02}:{:02}", entry.hour, entry.minute);
        for (i, item) in entry.items.iter().enumerate() {
            if i == 0 {
                texto.push(' ');
            } else {
                texto.push_str(", ");
            }
            texto.push_str(&item.raw);
        }
        linhas.push((entry.line, texto));
    }
    for comentario in &map.comentarios {
        linhas.push((comentario.line, comentario.texto.clone()));
    }
    for marcador in &map.modos {
        linhas.push((
            marcador.line,
            format!(
                "{:02}:{:02} {}",
                marcador.time_minutes / 60,
                marcador.time_minutes % 60,
                marcador.modo.as_str().to_ascii_uppercase()
            ),
        ));
    }
    linhas.sort_by_key(|(linha, _)| *linha);
    let mut out = String::new();
    for (_, texto) in linhas {
        out.push_str(&texto);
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

/// Um comentário (`# ...`) do mapa, guardado com o nº da linha para
/// [`format_map`] o reproduzir (AU-B6: reescrever o mapa não apaga
/// as notas do operador).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComentarioMapa {
    /// Nº da linha no ficheiro original (a contar de 1).
    pub line: usize,
    /// Texto do comentário, tal como estava no `.txt` (com o `#`).
    pub texto: String,
}

/// Um bloco da grade musical semanal.
///
/// ```text
/// BLOCO 06:00-09:00 | PASTA=Musicas_FM | REGRA=sem_repetir_artista_1h | META=sertanejo:40%,pop:30%,mpb:30%
/// BLOCO 07:00-07:05 | PASTA=Comerciais | REGRA=sorteio | MODO=FIXO
/// ```
///
/// O segmento `MODO=` (A2) declara o modo de relógio operacional do
/// bloco: `FIXO` (começa à hora exata, corta o item anterior),
/// `DESCARTE` (espera o item terminar e descarta a sobra) ou
/// `LOCKED` (não se edita no ar); sem `MODO=`, o bloco é normal.
/// É a forma de autoria dos modos nesta versão — não há ficha de
/// relógio separada nem comando/UI de bloqueio (a ação 15 da tabela
/// de permissões continua sem UI; o bloqueio faz-se ao escrever a
/// grade e desfaz-se editando o `.txt`).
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
    /// Modo de relógio operacional do bloco (A2). `#[serde(default)]`
    /// para ler grades guardadas antes desta versão (modo normal).
    #[serde(default)]
    pub modo: BlockMode,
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
    /// `true` se o bloco atravessar a meia-noite (fim ≤ início,
    /// ex.: `22:00-06:00`). A madrugada pertence ao dia anterior
    /// (AU-A13): a grade do dia D cobre 22:00 de D até 06:00 de D+1.
    pub fn atravessa_meia_noite(&self) -> bool {
        self.end_minutes <= self.start_minutes
    }
    /// Duração do bloco, em minutos. Num bloco noturno, o fim é no
    /// dia seguinte (ex.: `22:00-06:00` = 480 min).
    pub fn duration_minutes(&self) -> u16 {
        if self.end_minutes > self.start_minutes {
            self.end_minutes - self.start_minutes
        } else {
            // Travessia da meia-noite (fim == início = 24 h).
            self.end_minutes + 1440 - self.start_minutes
        }
    }
    /// `true` se o minuto `minutes` (desde as 00:00) cair dentro do
    /// bloco (início incluído, fim excluído). Num bloco noturno,
    /// cobre o fim do dia e o início do dia seguinte.
    pub fn contem(&self, minutes: u16) -> bool {
        if self.end_minutes > self.start_minutes {
            minutes >= self.start_minutes && minutes < self.end_minutes
        } else {
            minutes >= self.start_minutes || minutes < self.end_minutes
        }
    }
}

/// Uma grade musical completa: blocos + itens fixos + comentários.
///
/// Uma grade em `.txt` mistura linhas `BLOCO ...` (sorteio por regras)
/// e linhas de itens fixos (`06:05 MUS:1234`, §3.2 da gramática — o
/// operador escolhe exatamente o ficheiro e a hora). [`parse_grade`]
/// lê as duas; [`parse_grade_blocks`] é só a vista de blocos (para
/// quem só precisa deles) e NÃO devolve os itens fixos — quem guarda
/// ou volta a escrever uma grade usa sempre [`parse_grade`] /
/// [`format_grade`], para nada se perder na volta (A1).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Grade {
    /// Blocos da grade (`BLOCO ...`), por ordem de linha.
    pub blocos: Vec<GradeBlock>,
    /// Itens fixos da grade (`HH:MM item, item, ...`), por ordem de
    /// linha. Cada entrada é um [`MapEntry`] como as do mapa comercial.
    pub itens_fixos: Vec<MapEntry>,
    /// Comentários (`# ...`) do ficheiro, por ordem de linha.
    /// `#[serde(default)]` para grades guardadas antes desta versão.
    #[serde(default)]
    pub comentarios: Vec<ComentarioMapa>,
}

/// Lê uma grade musical semanal em `.txt`, com o registro padrão
/// ([`RegistroCodigos::padrao`]: só `VH`, `VHC` e `HC`).
///
/// Atalho para [`parse_grade_com_registro`]; para aceitar códigos
/// personalizados (ex.: `VHTV`) nas linhas de itens fixos, use
/// [`parse_grade_com_registro`] com o registro carregado de
/// `codigos.json`.
///
/// Devolve a grade (blocos + itens fixos + comentários) e a lista de
/// erros de validação (não-fatais). Uma linha de item fixo com um
/// código desconhecido é erro (o item é descartado, o resto é lido);
/// lixo (linha que não é `BLOCO` nem `HH:MM ...`) também é erro —
/// nada passa em silêncio (A1; antes, o AU-M15, as linhas de itens
/// eram ignoradas sem erro e perdiam-se ao guardar).
pub fn parse_grade(input: &str) -> (Grade, Vec<ParseError>) {
    parse_grade_com_registro(input, &RegistroCodigos::padrao())
}

/// Lê uma grade musical semanal em `.txt` com um registro de códigos.
///
/// Igual a [`parse_grade`], mas um token como `VHTV` ou `VHTVP1`
/// numa linha de item fixo é aceite — como
/// [`MapItemKind::Personalizado`] — quando estiver no `registro`.
/// Blocos noturnos (`22:00-06:00`, fim ≤ início) são travessias da
/// meia-noite, nunca erro (AU-A13).
pub fn parse_grade_com_registro(
    input: &str,
    registro: &RegistroCodigos,
) -> (Grade, Vec<ParseError>) {
    let mut grade = Grade::default();
    let mut errors = Vec::new();

    for (idx, raw_line) in input.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('#') {
            grade.comentarios.push(ComentarioMapa {
                line: line_no,
                texto: line.to_string(),
            });
            continue;
        }
        if starts_with_word_ignore_case(line, "BLOCO") {
            let rest = line["BLOCO".len()..].trim();
            match parse_grade_block_line(rest, line_no) {
                Ok(block) => grade.blocos.push(block),
                Err(error) => errors.push(error),
            }
            continue;
        }
        match parse_linha_item_fixo(line, line_no, registro, &mut errors) {
            Some(entry) => grade.itens_fixos.push(entry),
            None => {}
        }
    }

    (grade, errors)
}

/// Lê uma linha de item fixo da grade (`HH:MM item, item, ...`), com
/// a mesma gramática de itens do mapa comercial ([`parse_map`]).
/// Devolve a entrada, ou `None` (com o erro em `errors`) quando a
/// linha não é uma linha de itens válida.
fn parse_linha_item_fixo(
    line: &str,
    line_no: usize,
    registro: &RegistroCodigos,
    errors: &mut Vec<ParseError>,
) -> Option<MapEntry> {
    let mut parts = line.splitn(2, char::is_whitespace);
    let time_token = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim();
    let (hour, minute) = match parse_time_token(time_token) {
        Some(t) => t,
        None => {
            errors.push(ParseError {
                line: line_no,
                message: format!(
                    "Linha inválida na grade: {line:?}. Uma grade só tem \
                     linhas BLOCO (e comentários #) e linhas de itens fixos \
                     (HH:MM item, item, ...)."
                ),
                fatal: false,
            });
            return None;
        }
    };
    if rest.is_empty() {
        errors.push(ParseError {
            line: line_no,
            message: "Horário sem itens: a linha tem a hora mas nenhum código.".to_string(),
            fatal: false,
        });
        return None;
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
                    "Código TEMP descontinuado: a leitura de temperatura foi removida a pedido da emissora (08/12/2026); retire TEMP da grade."
                        .to_string()
                } else if eh_refrao_nao_suportado(token) {
                    mensagem_refrao_nao_suportado(token)
                } else {
                    format!("Código desconhecido: {token:?}.")
                },
                fatal: false,
            }),
        }
    }
    if items.is_empty() {
        // Todos os itens foram descartados (ex.: só códigos
        // desconhecidos): a entrada não entra na grade — sem isto,
        // `format_grade` escreveria uma linha só com a hora, que na
        // releitura daria "Horário sem itens" (a volta perdia a
        // ida e volta sem perda).
        return None;
    }
    Some(MapEntry {
        line: line_no,
        time_minutes: hour as u16 * 60 + minute as u16,
        hour,
        minute,
        items,
    })
}

/// Escreve uma [`Grade`] de volta para o formato `.txt` da grade.
///
/// Garante a ida e volta sem perda de **ordem, blocos e itens fixos**:
/// um ficheiro gerado por esta função é lido por [`parse_grade`] com
/// os mesmos blocos e itens. Os comentários (`# ...`) são reproduzidos
/// no lugar original (como [`format_map`] faz para o mapa). As linhas
/// `BLOCO` são reconstruídas na forma canónica (sempre com `REGRA=`,
/// com `META=` quando há metas e com `MODO=` quando o modo não é
/// normal); as linhas de itens fixos saem como
/// `HH:MM item, item, ...`.
pub fn format_grade(grade: &Grade) -> String {
    // Linhas (nº original, texto) de blocos, itens fixos e comentários,
    // intercaladas por ordem de linha.
    let mut linhas: Vec<(usize, String)> = Vec::new();
    for bloco in &grade.blocos {
        let mut texto = format!(
            "BLOCO {:02}:{:02}-{:02}:{:02} | PASTA={} | REGRA={}",
            bloco.start_hour(),
            bloco.start_minute(),
            bloco.end_hour(),
            bloco.end_minute(),
            bloco.folder,
            bloco.rule.as_str()
        );
        if !bloco.metas.is_empty() {
            let metas = bloco
                .metas
                .iter()
                .map(|m| format!("{}:{}%", m.style, m.percent))
                .collect::<Vec<_>>()
                .join(",");
            texto.push_str(&format!(" | META={metas}"));
        }
        if bloco.modo != BlockMode::Normal {
            texto.push_str(&format!(
                " | MODO={}",
                bloco.modo.as_str().to_ascii_uppercase()
            ));
        }
        linhas.push((bloco.line, texto));
    }
    for entrada in &grade.itens_fixos {
        let mut texto = format!("{:02}:{:02}", entrada.hour, entrada.minute);
        for (i, item) in entrada.items.iter().enumerate() {
            if i == 0 {
                texto.push(' ');
            } else {
                texto.push_str(", ");
            }
            texto.push_str(&item.raw);
        }
        linhas.push((entrada.line, texto));
    }
    for comentario in &grade.comentarios {
        linhas.push((comentario.line, comentario.texto.clone()));
    }
    linhas.sort_by_key(|(linha, _)| *linha);
    let mut out = String::new();
    for (_, texto) in linhas {
        out.push_str(&texto);
        out.push('\n');
    }
    out
}

/// Lê os blocos (`BLOCO ...`) de uma grade musical semanal em `.txt`.
///
/// Vista só de blocos de [`parse_grade`]: devolve os blocos e a lista
/// de erros de validação (não-fatais; um bloco inválido é descartado
/// sem impedir a leitura dos restantes). As linhas de itens fixos
/// (`06:05 MUS:1234`) são VÁLIDAS nesta leitura — mas NÃO são
/// devolvidas: quem precisa delas (guardar, voltar a escrever, pôr
/// no ar) usa [`parse_grade`], que devolve a grade completa (A1).
/// Linhas que não são blocos nem itens fixos — comentários e linhas
/// vazias à parte — são erros (AU-M15: a validação de grade já não
/// ignora linhas em silêncio). Blocos noturnos (`22:00-06:00`,
/// fim ≤ início) são travessias da meia-noite, nunca erro (AU-A13).
pub fn parse_grade_blocks(input: &str) -> (Vec<GradeBlock>, Vec<ParseError>) {
    let (grade, errors) = parse_grade(input);
    (grade.blocos, errors)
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
    // AU-A13: fim ≤ início é travessia da meia-noite (bloco noturno
    // 22:00–06:00), nunca erro. A duração e a cobertura tratam o fim
    // como dia seguinte (ver `GradeBlock::duration_minutes` /
    // `GradeBlock::contem`).

    let mut folder: Option<String> = None;
    let mut rule = GradeRule::Sorteio;
    let mut metas = Vec::new();
    let mut modo = BlockMode::Normal;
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
            // A2: MODO=FIXO | DESCARTE | LOCKED | NORMAL — o modo de
            // relógio operacional do bloco (o motor honra-o; sem
            // MODO=, o bloco é normal).
            "MODO" => {
                modo = BlockMode::de_texto(value.trim()).ok_or_else(|| {
                    err(format!(
                        "MODO inválido: {:?}. Modos válidos: FIXO | DESCARTE | LOCKED | NORMAL.",
                        value.trim()
                    ))
                })?;
            }
            other => {
                return Err(err(format!(
                    "Chave desconhecida no bloco: {other:?}. \
                     Chaves válidas: PASTA, REGRA, META, MODO."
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
        modo,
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
    // AU-M16: as metas por estilo têm de somar 100% — uma grade com
    // metas a somar 60% ou 140% deixava o sorteio indefinido.
    let soma: u16 = metas.iter().map(|m| m.percent as u16).sum();
    if !metas.is_empty() && soma != 100 {
        return Err(format!(
            "As metas por estilo têm de somar 100% (somam {soma}%)."
        ));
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
        // NF-DOC-4: o sufixo `-R` (refrão) ainda não é suportado —
        // é erro de validação, não um código. Sem isto, o parser
        // aceitava `MUS:1234-R` e no ar só resolvia um ficheiro
        // literal `1234-R…` (senão o item era saltado em silêncio).
        if code.to_ascii_uppercase().ends_with("-R") {
            return None;
        }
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

/// `true` se o token for um `MUS:<código>-R` (refrão): o sufixo `-R`
/// ainda não é suportado e é erro de validação (NF-DOC-4).
fn eh_refrao_nao_suportado(token: &str) -> bool {
    let upper = token.to_ascii_uppercase();
    upper.starts_with("MUS:") && upper["MUS:".len()..].trim_end().ends_with("-R")
}

/// Mensagem de validação do refrão não suportado (NF-DOC-4).
fn mensagem_refrao_nao_suportado(token: &str) -> String {
    format!(
        "Refrão (-R) ainda não suportado: {token:?} é erro de validação — \
         retire o sufixo -R (ex.: MUS:1234) ou registe a música sem ele."
    )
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
