//! Resolução código → ficheiro (a pasta registada é a verdade).
//!
//! O parser ([`crate::map_parser`]) lê o `.txt` e devolve códigos;
//! **este** módulo resolve cada código para um ficheiro de áudio no
//! disco, segundo as pastas registadas (guia §5.1, §7):
//!
//! | Código | Pasta | Regra |
//! |---|---|---|
//! | `55`, `23`… | `Comerciais/` | ficheiro cujo nome começa pelo código com zeros à esquerda (`0055 - Cliente X.mp3`), seguido de delimitador (AU-M8) |
//! | `VH`, `VHC` | `Vinhetas/` | sorteio determinístico na pasta |
//! | `HC` | `HoraCerta/` | ficheiro `HHMM` do minuto exacto; se faltar,
//! o minuto seguinte e depois o anterior (±1); se ainda faltar e
//! forem ≥ 13h, o mesmo com 12 h a menos; em último recurso, o
//! primeiro ficheiro da hora (`HH`). Qualquer fallback deixa um
//! aviso "hora aproximada" em [`Resolver::aviso_ultima_resolucao`]
//! (P0-9) — a hora certa vai ao ar dezenas de vezes por dia e tocar
//! a hora cheia no lugar do minuto era um erro de conteúdo no ar.
//! //! | `MUS:<c>` | `Musicas/` (ou `Musicas_FM`, AU-B5) | como os comerciais, com zeros à esquerda (AU-B9) |
//! | `TRILHA:<c>` | `Trilhas/` | nome começa pelo código, com delimitador (AU-M8) |
//! | `TEXTO:<c>` | `Textos/` | nome começa pelo código, só `.txt`/`.rtf` (AU-B9) — devolve [`Resolucao::Texto`] |
//! | `VHTV`, `VHTVP1`, … | pasta do registro | `RegistroCodigos::resolver` + modo (`FicheiroExato` / `SorteioNaPasta` / `SequencialNaPasta`) |
//!
//! O `core` nunca toca no disco diretamente aqui: o acesso às pastas
//! passa pelo trait [`FileStore`] (a aplicação fornece a implementação
//! com `std::fs`; os testes usam uma implementação em memória). A
//! ordem dentro de uma pasta é sempre **alfabética**, e o sorteio é
//! **determinístico** (semente + contador), para o mesmo mapa com a
//! mesma semente dar sempre a mesma resolução — auditável, como pede
//! o guia §5.3.

use crate::codigos::{ModoResolucao, RegistroCodigos};
use crate::map_parser::MapItemKind;
use crate::registro_ficheiros::{FicheiroRegistado, RegistroFicheiros};
use std::path::{Path, PathBuf};

/// Extensões de áudio consideradas ao procurar ficheiros numa pasta.
pub const EXTENSOES_AUDIO: [&str; 8] = ["mp3", "wav", "ogg", "opus", "m4a", "flac", "aac", "wma"];

/// Acesso às pastas — a única porta do `core` para o disco nesta
/// camada (a aplicação implementa com `std::fs`).
pub trait FileStore {
    /// Nomes dos ficheiros (só o nome, sem caminho) de `pasta`,
    /// por ordem alfabética. Pasta inexistente → lista vazia.
    fn listar(&self, pasta: &Path) -> Vec<String>;
    /// `true` se `caminho` existir e for um ficheiro.
    fn existe(&self, caminho: &Path) -> bool;
    /// Conteúdo de texto de `caminho`, quando existir (H26: ler o
    /// sidecar `<ficheiro>.registro.json` para a duração registada).
    /// Por omissão devolve `None` — as implementações em memória dos
    /// testes que não precisam disto não têm de a implementar.
    fn ler_texto(&self, _caminho: &Path) -> Option<String> {
        None
    }
}

/// Implementação de [`FileStore`] com `std::fs` (a da aplicação).
#[derive(Debug, Default, Clone, Copy)]
pub struct FsFileStore;

impl FileStore for FsFileStore {
    fn listar(&self, pasta: &Path) -> Vec<String> {
        let mut nomes: Vec<String> = match std::fs::read_dir(pasta) {
            Ok(entradas) => entradas
                .filter_map(|e| e.ok())
                .filter(|e| e.path().is_file())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect(),
            Err(_) => Vec::new(),
        };
        nomes.sort();
        nomes
    }

    fn existe(&self, caminho: &Path) -> bool {
        caminho.is_file()
    }

    fn ler_texto(&self, caminho: &Path) -> Option<String> {
        std::fs::read_to_string(caminho).ok()
    }
}

/// As pastas registadas da emissora (guia §7).
///
/// `base` é a pasta da rádio (ex.: `~/Radio/`); os restantes campos
/// são os **caminhos completos** de cada pasta de trabalho. Por omissão
/// são `base` + o nome fixo do guia §7; quando há um `pastas.json` na
/// pasta base, os caminhos dele valem (AU-A9) e os nomes fixos só são o
/// fallback para os tipos que o ficheiro não traz.
///
/// Os caminhos vêm de [`Pastas::nova`] (nomes fixos) ou de
/// [`Pastas::de_json`] / [`Pastas::carregar_de_ficheiro`]
/// (`pastas.json` — o formato que o Gestor do Play It! e o Make It!
/// escrevem: lista de `{codigo, nome, caminho, tipo, ...}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pastas {
    /// Pasta da rádio (ex.: `~/Radio/`).
    pub base: PathBuf,
    /// Pasta das músicas (`Musicas` por omissão; `Musicas_FM` nas grades).
    pub musicas: PathBuf,
    /// Pasta das vinhetas.
    pub vinhetas: PathBuf,
    /// Pasta dos comerciais.
    pub comerciais: PathBuf,
    /// Pasta das trilhas.
    pub trilhas: PathBuf,
    /// Pasta da hora certa.
    pub hora_certa: PathBuf,
    /// Pasta dos textos ao vivo.
    pub textos: PathBuf,
    /// Pasta da fila de emergência.
    pub emergencia: PathBuf,
}

impl Pastas {
    /// Pastas com os nomes do guia §7, a partir de `base`.
    pub fn nova(base: impl Into<PathBuf>) -> Self {
        let base: PathBuf = base.into();
        Self {
            musicas: base.join("Musicas"),
            vinhetas: base.join("Vinhetas"),
            comerciais: base.join("Comerciais"),
            trilhas: base.join("Trilhas"),
            hora_certa: base.join("HoraCerta"),
            textos: base.join("Textos"),
            emergencia: base.join("Emergencia"),
            base,
        }
    }

    /// Caminho completo de uma pasta registada, pelo **nome** da pasta
    /// dentro de `base` (ex.: `"Musicas_FM"`, `"Vinhetas/Verao"`).
    /// É o que a grade usa: o nome da pasta no `BLOCO` resolve-se
    /// sempre dentro da pasta base, tal como o código personalizado
    /// resolve a sua pasta.
    ///
    /// Este é o join cru (sem confinamento): só o usam caminhos já
    /// confiáveis (configuração do administrador, `pastas.json`).
    /// Nomes vindos do `.txt` (`PASTA=`) ou do `codigos.json` usam
    /// [`Pastas::caminho_confinado`] — ver H21.
    pub fn caminho(&self, pasta: &str) -> PathBuf {
        self.base.join(pasta)
    }

    /// Resolve `pasta` (nome vindo do `.txt` — `PASTA=` da grade —
    /// ou do `codigos.json`) **dentro da pasta base da rádio** (H21).
    ///
    /// Rejeita (`None`, sem tocar no disco):
    ///
    /// - qualquer componente `..` — mesmo que normalizasse para
    ///   dentro da base (um `PASTA=` ou um código nunca precisa de
    ///   subir um nível);
    /// - caminhos absolutos fora da base (ex.: `/etc`, `C:\Windows`);
    /// - qualquer resolução que saia da base depois de normalizada.
    ///
    /// Aceita nomes simples (`"Musicas"`), subpastas (`"Vinhetas/
    /// Verao"`) e caminhos absolutos **dentro** da base. A gramática
    /// do `.txt` não muda: `PASTA=` continua a aceitar o nome; só o
    /// caminho resolvido é confinado.
    pub fn caminho_confinado(&self, pasta: &str) -> Option<PathBuf> {
        let pasta = pasta.trim();
        if pasta.is_empty() {
            return None;
        }
        let pedido = Path::new(pasta);
        if pedido
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return None;
        }
        let base = normalizar_lexical(&self.base)?;
        let resolvido = if pedido.is_absolute() {
            normalizar_lexical(pedido)?
        } else {
            normalizar_lexical(&base.join(pedido))?
        };
        if dentro_de(&base, &resolvido) {
            Some(resolvido)
        } else {
            None
        }
    }

    /// Pastas a partir do conteúdo de um `pastas.json` (AU-A9).
    ///
    /// O formato é o do Gestor: uma lista de objetos com `tipo`
    /// (`"musica"`, `"vinheta"`, `"comercial"`, `"trilha"`,
    /// `"hora_certa"`, `"texto"`, `"emergencia"`) e `caminho`
    /// (absoluto, ou relativo à pasta base). Os tipos que o ficheiro
    /// **não** traz ficam com o nome fixo do guia §7
    /// ([`Pastas::nova`]); tipos desconhecidos são ignorados; se o
    /// mesmo tipo aparecer duas vezes, vale a última entrada.
    /// Um JSON que não seja uma lista de objetos é erro.
    pub fn de_json(base: impl Into<PathBuf>, json: &str) -> Result<Self, String> {
        let base: PathBuf = base.into();
        let mut pastas = Self::nova(base.clone());
        let valor: serde_json::Value =
            serde_json::from_str(json).map_err(|e| format!("pastas.json inválido: {e}"))?;
        let lista = valor
            .as_array()
            .ok_or_else(|| "pastas.json inválido: esperado uma lista de pastas.".to_string())?;
        for entrada in lista {
            let Some(tipo) = entrada.get("tipo").and_then(|t| t.as_str()) else {
                continue;
            };
            let Some(caminho) = entrada.get("caminho").and_then(|c| c.as_str()) else {
                continue;
            };
            let caminho = caminho.trim();
            if caminho.is_empty() {
                continue;
            }
            let caminho_absoluto = {
                let p = PathBuf::from(caminho);
                if p.is_absolute() {
                    p
                } else {
                    base.join(p)
                }
            };
            match tipo.trim().to_ascii_lowercase().as_str() {
                "musica" => pastas.musicas = caminho_absoluto,
                "vinheta" => pastas.vinhetas = caminho_absoluto,
                "comercial" => pastas.comerciais = caminho_absoluto,
                "trilha" => pastas.trilhas = caminho_absoluto,
                "hora_certa" => pastas.hora_certa = caminho_absoluto,
                "texto" => pastas.textos = caminho_absoluto,
                "emergencia" => pastas.emergencia = caminho_absoluto,
                _ => {}
            }
        }
        Ok(pastas)
    }

    /// Lê `pastas.json` na pasta base ([`Pastas::de_json`]).
    /// Ficheiro em falta → `Err` (a aplicação usa então
    /// [`Pastas::nova`] com os nomes fixos).
    pub fn carregar_de_ficheiro(base: impl Into<PathBuf>) -> Result<Self, String> {
        let base: PathBuf = base.into();
        let caminho = base.join("pastas.json");
        let texto = std::fs::read_to_string(&caminho)
            .map_err(|e| format!("Não foi possível ler {}: {e}", caminho.display()))?;
        Self::de_json(base, &texto)
    }
}

/// O que um item do mapa resolveu para.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolucao {
    /// Ficheiro de áudio a tocar.
    Audio(PathBuf),
    /// Texto ao vivo (`.rtf`/`.txt`) — não é áudio: o motor regista-o
    /// no log e avança imediatamente, sem tentar tocar.
    Texto(PathBuf),
}

/// Resolve códigos do mapa para ficheiros.
///
/// O sorteio é determinístico: com a mesma `semente`, a mesma
/// sequência de resoluções escolhe sempre os mesmos ficheiros — o
/// que torna o ar auditável e os testes repetíveis.
///
/// **Validade:** quando o resolvedor recebe um
/// [`RegistroFicheiros`] (ver [`Resolver::com_registros`]), os
/// ficheiros registados fora da validade **não são escolhidos**:
/// o rodízio só sorteia entre os válidos e, se nenhum ficheiro
/// válido existir para o código, `resolver_item` devolve `None` e
/// [`Resolver::motivo_ultimo_salto`] explica porquê (“fora da
/// validade”). Ficheiros sem registo no cadastro veiculam sempre
/// (compatibilidade com o acervo antigo).
pub struct Resolver<'a> {
    pastas: &'a Pastas,
    registro: &'a RegistroCodigos,
    ficheiros: &'a dyn FileStore,
    semente: u64,
    contador: u64,
    /// Contadores do sorteio sequencial por pasta (grade com
    /// `REGRA=sequencial`): a próxima música de cada pasta, em ciclo
    /// por ordem alfabética — sem isto, a grade sequencial tocava
    /// sempre o primeiro ficheiro.
    sequencial: std::collections::HashMap<PathBuf, usize>,
    /// Cadastro de ficheiros (tipo, código, validade), quando a
    /// aplicação o carrega de `registos.json`. `None` = sem
    /// verificação de validade.
    registros: Option<&'a RegistroFicheiros>,
    /// Instante actual (segundos desde a época Unix, UTC) para a
    /// verificação de validade. Só usado com `registros`.
    agora: Option<u64>,
    /// Motivo do último salto por validade (`None` = o último
    /// `None` foi por ficheiro em falta, não por validade).
    motivo_salto: Option<String>,
    /// Aviso da última resolução da hora certa por fallback
    /// (`None` = a última resolução foi pelo minuto exacto, ou o
    /// último item não era hora certa / não resolveu). A aplicação
    /// lê-o depois de um `resolver_item` bem sucedido para um item
    /// de hora certa e mostra-o na tela e no log ("hora aproximada",
    /// P0-9) — ver [`Resolver::aviso_ultima_resolucao`].
    aviso_ultima_resolucao: Option<String>,
}

impl<'a> Resolver<'a> {
    /// Cria um resolvedor. `semente` é a semente do sorteio
    /// determinístico (ex.: o dia em `AAAAMMDD`).
    pub fn novo(
        pastas: &'a Pastas,
        registro: &'a RegistroCodigos,
        ficheiros: &'a dyn FileStore,
        semente: u64,
    ) -> Self {
        Self {
            pastas,
            registro,
            ficheiros,
            semente,
            contador: 0,
            sequencial: std::collections::HashMap::new(),
            registros: None,
            agora: None,
            motivo_salto: None,
            aviso_ultima_resolucao: None,
        }
    }

    /// Liga a verificação de validade: o resolvedor passa a
    /// consultar `registros` e a usar `agora_epoch` (segundos desde
    /// a época Unix, UTC) como “agora”. Ficheiros registados fora da
    /// validade deixam de ser escolhidos (ver o cabeçalho do struct).
    pub fn com_registros(&mut self, registros: &'a RegistroFicheiros, agora_epoch: u64) {
        self.registros = Some(registros);
        self.agora = Some(agora_epoch);
    }

    /// Motivo do último item saltado por validade, se o último
    /// `resolver_item` devolveu `None` por o ficheiro (ou todos os
    /// candidatos do rodízio) estar fora da validade. `None` =
    /// ficheiro em falta (ou o último item resolveu bem).
    pub fn motivo_ultimo_salto(&self) -> Option<&str> {
        self.motivo_salto.as_deref()
    }

    /// Duração conhecida de `caminho` (ms), sem decodificar (H26).
    ///
    /// Ordem das fontes — a primeira que responder vale:
    ///
    /// 1. o `registos.json` ligado por [`Resolver::com_registros`]
    ///    (`duracao_ms` medida no registo);
    /// 2. o sidecar `<ficheiro>.registro.json` ao lado do ficheiro
    ///    (a mesma duração, guardada no registo do ficheiro).
    ///
    /// `None` = duração desconhecida — aí o motor decodifica o
    /// ficheiro para a medir, como antes (fallback). Uma duração
    /// registada de `0` também conta como desconhecida.
    ///
    /// Nota: a duração do sidecar só decide quanto tempo o bloco da
    /// grade ocupa na fila — não o que vai ao ar nem a validade. Um
    /// sidecar forjado com uma duração errada só enche mal o bloco;
    /// a verificação de integridade do sidecar é a da importação
    /// (C8), não daqui.
    pub fn duracao_conhecida(&self, caminho: &Path) -> Option<u64> {
        if let Some(registros) = self.registros {
            if let Some(duracao) = registros
                .procurar_por_caminho(caminho)
                .and_then(|f| f.duracao_ms)
                .filter(|d| *d > 0)
            {
                return Some(duracao);
            }
        }
        let mut sidecar = caminho.as_os_str().to_owned();
        sidecar.push(".registro.json");
        let texto = self.ficheiros.ler_texto(Path::new(&sidecar))?;
        FicheiroRegistado::a_partir_de_sidecar(&texto, &caminho.to_string_lossy())
            .ok()
            .and_then(|f| f.duracao_ms)
            .filter(|d| *d > 0)
    }

    /// Aviso da última resolução da hora certa por fallback, se o
    /// último `resolver_item` resolveu um item de hora certa sem o
    /// ficheiro do minuto exacto (ex.: `"Hora aproximada: pedido
    /// 19:38, a tocar 1939.mp3 (minuto seguinte — ...)"`). `None` =
    /// resolução exacta, ou o último item não era hora certa, ou não
    /// resolveu. A aplicação deve ler isto logo a seguir a um
    /// `resolver_item` bem sucedido para `MapItemKind::HoraCerta` e
    /// mostrar o aviso na tela e no log — o resolvedor, sozinho, não
    /// tem acesso nem à tela nem ao log (P0-9).
    pub fn aviso_ultima_resolucao(&self) -> Option<&str> {
        self.aviso_ultima_resolucao.as_deref()
    }

    /// `true` se o ficheiro pode veicular agora: sem registo no
    /// cadastro, ou com registo válido no instante actual.
    fn ficheiro_valido(&self, caminho: &Path) -> bool {
        match (self.registros, self.agora) {
            (Some(registros), Some(agora)) => registros
                .procurar_por_caminho(caminho)
                .map(|f| f.esta_valido(agora))
                .unwrap_or(true),
            _ => true,
        }
    }

    /// Filtra uma lista de nomes de ficheiros de uma pasta,
    /// removendo os registados fora da validade. Se a lista ficar
    /// vazia **e** havia candidatos registados fora da validade,
    /// regista o motivo do salto.
    fn filtrar_validos(&mut self, pasta: &Path, nomes: Vec<String>) -> Vec<String> {
        if self.registros.is_none() {
            return nomes;
        }
        let total = nomes.len();
        let validos: Vec<String> = nomes
            .into_iter()
            .filter(|nome| self.ficheiro_valido(&pasta.join(nome)))
            .collect();
        if validos.is_empty() && total > 0 {
            self.motivo_salto = Some(
                "fora da validade — o ficheiro registado já não está válido (ver o cadastro)"
                    .to_string(),
            );
        }
        validos
    }

    /// Resolve um item do mapa para um ficheiro.
    ///
    /// `hora`/`minuto` são o horário da entrada do mapa — só importam
    /// para `HC` (ficheiros `HHMM`). Devolve `None` quando não há
    /// ficheiro para o código (o motor salta o item e regista-o no
    /// log, sem parar o ar).
    pub fn resolver_item(&mut self, kind: &MapItemKind, hora: u8, minuto: u8) -> Option<Resolucao> {
        self.motivo_salto = None;
        self.aviso_ultima_resolucao = None;
        let resultado = match kind {
            MapItemKind::Vinheta | MapItemKind::VinhetaHoraCerta => self
                .sortear_audio(&self.pastas.vinhetas.clone(), None)
                .map(Resolucao::Audio),
            MapItemKind::HoraCerta => {
                // A hora certa usa prefixo de hora (`HHMM`, depois
                // `HH`) — não é um código, por isso o prefixo casa
                // sem delimitador (AU-M8 não se aplica aqui: `0600`
                // tem de casar com `0600.mp3` e `0615` com `06`).
                // O fallback é exacto → ±1 min → −12h (só ≥ 13h) →
                // prefixo `HH`, com aviso "hora aproximada" (P0-9).
                let pasta = self.pastas.hora_certa.clone();
                self.resolver_hora_certa(&pasta, hora, minuto)
                    .map(Resolucao::Audio)
            }
            MapItemKind::Comercial(codigo) => {
                let pasta = self.pastas.comerciais.clone();
                self.por_codigo_numerico(&pasta, codigo)
                    .map(Resolucao::Audio)
            }
            MapItemKind::Musica(codigo) => {
                // AU-B9: `MUS:` resolve com zeros à esquerda como os
                // comerciais (`1234` → `001234 …`). AU-B5: se a pasta
                // `Musicas` não tiver o ficheiro, tenta-se a
                // `Musicas_FM` (e vice-versa, quando a pasta registada
                // é a `Musicas_FM`).
                let pasta = self.pastas.musicas.clone();
                self.por_codigo_numerico(&pasta, codigo)
                    .or_else(|| {
                        self.pasta_musicas_alternativa()
                            .and_then(|alt| self.por_codigo_numerico(&alt, codigo))
                    })
                    .map(Resolucao::Audio)
            }
            MapItemKind::Trilha(codigo) => {
                let pasta = self.pastas.trilhas.clone();
                self.primeiro_audio_delimitado(&pasta, Some(codigo))
                    .map(Resolucao::Audio)
            }
            MapItemKind::Texto(codigo) => {
                // AU-B9: `TEXTO:` só aceita `.txt`/`.rtf`.
                let pasta = self.pastas.textos.clone();
                self.primeiro_texto(&pasta, Some(codigo))
                    .map(Resolucao::Texto)
            }
            MapItemKind::Personalizado { codigo } => self.resolver_personalizado(codigo),
        };
        if resultado.is_some() {
            // Uma tentativa falhada por validade (ex.: o `HHMM` da
            // hora certa) não deixa motivo quando outra tentativa
            // do mesmo item resolve bem.
            self.motivo_salto = None;
        }
        resultado
    }

    /// Resolve a hora certa para a hora `hora`:`minuto` (P0-9).
    ///
    /// Ordem dos candidatos (minutos totais desde as 00:00, para o
    /// minuto seguinte/anterior atravessar a hora quando preciso —
    /// ex.: 06:59 → 07:00):
    ///
    /// 1. minuto exacto (`HHMM`);
    /// 2. minuto seguinte (+1) e depois o anterior (−1);
    /// 3. só quando `hora >= 13`: o mesmo com 12 h a menos
    ///    (exacto, seguinte, anterior — ex.: 19h38 → 0738, 0739, 0737);
    /// 4. em último recurso, o primeiro ficheiro da hora (`HH`).
    ///
    /// Qualquer candidato que não o exacto deixa um aviso "hora
    /// aproximada" em [`Resolver::aviso_ultima_resolucao`] — o
    /// ouvinte ouve uma hora próxima da certa, não a certa, e o
    /// operador tem de saber. Sem ficheiro em nenhuma tentativa,
    /// devolve `None` (o motor salta o item, como antes).
    fn resolver_hora_certa(&mut self, pasta: &Path, hora: u8, minuto: u8) -> Option<PathBuf> {
        let pedido = format!("{hora:02}:{minuto:02}");
        let base = hora as i32 * 60 + minuto as i32;
        // (minutos totais, origem legível, porquê este fallback)
        let mut tentativas: Vec<(i32, &str, &str)> = vec![
            (base, "o minuto exacto", ""),
            (
                base + 1,
                "o minuto seguinte",
                "o ficheiro do minuto exacto não existe",
            ),
            (
                base - 1,
                "o minuto anterior",
                "o ficheiro do minuto exacto e do minuto seguinte não existe",
            ),
        ];
        if hora >= 13 {
            tentativas.push((
                base - 720,
                "o mesmo minuto 12 h antes",
                "nem o ficheiro do minuto exacto nem os dos minutos vizinhos existe",
            ));
            tentativas.push((
                base - 719,
                "o minuto seguinte 12 h antes",
                "nem o ficheiro do minuto exacto nem os dos minutos vizinhos existe",
            ));
            tentativas.push((
                base - 721,
                "o minuto anterior 12 h antes",
                "nem o ficheiro do minuto exacto nem os dos minutos vizinhos existe",
            ));
        }
        for (total, origem, motivo) in tentativas {
            // Fora do dia (ex.: 23:59 + 1 min = 24:00, ou 00:00 − 1)
            // não há ficheiro `HHMM` que valha.
            if !(0..1440).contains(&total) {
                continue;
            }
            let (h, m) = ((total / 60) as u8, (total % 60) as u8);
            let prefixo = format!("{h:02}{m:02}");
            if let Some(caminho) = self.primeiro_audio(pasta, Some(&prefixo)) {
                if total != base {
                    let nome = caminho
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "?".to_string());
                    self.aviso_ultima_resolucao = Some(format!(
                        "Hora aproximada: pedido {pedido}, a tocar {nome} ({origem} — {motivo})."
                    ));
                }
                return Some(caminho);
            }
        }
        // Último recurso antes de saltar: o primeiro ficheiro da
        // hora — a hora cheia no lugar do minuto (ex.: às 06:37 toca
        // `0600.mp3`, "seis horas"). Também é hora aproximada.
        let prefixo_hh = format!("{hora:02}");
        if let Some(caminho) = self.primeiro_audio(pasta, Some(&prefixo_hh)) {
            let nome = caminho
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "?".to_string());
            let sem_12h = if hora >= 13 {
                " nem os de 12 h antes"
            } else {
                ""
            };
            self.aviso_ultima_resolucao = Some(format!(
                "Hora aproximada: pedido {pedido}, a tocar {nome} (primeiro ficheiro da hora {hora:02} — nem o ficheiro do minuto exacto nem os dos minutos vizinhos{sem_12h} existe)."
            ));
            return Some(caminho);
        }
        None
    }

    /// A pasta de músicas alternativa (AU-B5): quando a pasta
    /// registada é `Musicas`, a alternativa é a irmã `Musicas_FM`;
    /// quando é `Musicas_FM`, a alternativa é `Musicas`. Noutros
    /// nomes, não há alternativa.
    fn pasta_musicas_alternativa(&self) -> Option<PathBuf> {
        let nome = self.pastas.musicas.file_name()?.to_str()?;
        let alternativa = match nome {
            "Musicas" => "Musicas_FM",
            "Musicas_FM" => "Musicas",
            _ => return None,
        };
        Some(self.pastas.musicas.with_file_name(alternativa))
    }

    /// Caminho completo de uma pasta pelo **nome** dentro da pasta
    /// base (ex.: a pasta de um bloco da grade, `"Musicas_FM"`).
    /// É o que o agendador usa para resolver a pasta do bloco.
    /// Confinado à base ([`Pastas::caminho_confinado`], H21): `None`
    /// quando o nome tenta sair da pasta base da rádio.
    pub fn caminho_pasta(&self, nome: &str) -> Option<PathBuf> {
        self.pastas.caminho_confinado(nome)
    }

    /// Sorteia um ficheiro de áudio da `pasta` (para a grade com
    /// `REGRA=sorteio`). O sorteio é determinístico (semente +
    /// contador) e só considera ficheiros válidos.
    pub fn sortear_musica(&mut self, pasta: &Path) -> Option<PathBuf> {
        self.sortear_audio(pasta, None)
    }

    /// Próxima música da `pasta` por ordem alfabética, em ciclo
    /// (para a grade com `REGRA=sequencial`). O contador é por pasta
    /// e sobrevive entre chamadas, por isso a grade sequencial não
    /// repete sempre o primeiro ficheiro.
    pub fn proxima_musica_sequencial(&mut self, pasta: &Path) -> Option<PathBuf> {
        let ficheiros = self.filtrar_validos(pasta, self.audios_na_pasta(pasta, None));
        if ficheiros.is_empty() {
            return None;
        }
        let idx = self.sequencial.entry(pasta.to_path_buf()).or_insert(0);
        let escolhido = ficheiros[*idx % ficheiros.len()].clone();
        *idx += 1;
        Some(pasta.join(escolhido))
    }

    /// Repõe o contador sequencial de uma pasta (NF-A2): a aplicação
    /// carrega-o do ficheiro persistente (`playit-sequencial.json`)
    /// antes de criar o resolvedor, para a sequência continuar de
    /// onde parou na carga/reposição anterior em vez de recomeçar.
    pub fn definir_sequencial(&mut self, pasta: &Path, indice: usize) {
        self.sequencial.insert(pasta.to_path_buf(), indice);
    }

    /// Foto atual dos contadores sequenciais por pasta (NF-A2): a
    /// aplicação guarda-a no ficheiro persistente depois de cada
    /// carga/reposição da grade.
    pub fn sequencial_atual(&self) -> std::collections::HashMap<PathBuf, usize> {
        self.sequencial.clone()
    }

    /// Ficheiros de áudio da `pasta`, por ordem alfabética (para a
    /// grade com `REGRA=sem_repetir_*`: o agendador escolhe entre
    /// eles evitando os recentes).
    pub fn musicas_na_pasta(&self, pasta: &Path) -> Vec<PathBuf> {
        self.audios_na_pasta(pasta, None)
            .into_iter()
            .map(|nome| pasta.join(nome))
            .collect()
    }

    /// Resolve um código personalizado (ex.: `VHTV`, `VHTVP1`) a
    /// partir do registro: pasta + modo de resolução.
    fn resolver_personalizado(&mut self, codigo: &str) -> Option<Resolucao> {
        let def = self.registro.resolver(codigo)?;
        // H21: a pasta do código vive dentro da pasta base — um
        // `codigos.json` com `..` ou caminho absoluto fora da base
        // não resolve (o PC do ar não toca ficheiros arbitrários).
        let Some(pasta) = self.pastas.caminho_confinado(&def.pasta) else {
            self.motivo_salto = Some(
                "pasta fora da pasta base da rádio — o código aponta para fora da base (ver o cadastro de códigos)"
                    .to_string(),
            );
            return None;
        };
        match def.modo {
            ModoResolucao::FicheiroExato => {
                let nome = def.padrao_arquivo.as_deref()?;
                let caminho = pasta.join(nome);
                // H21: o ficheiro exacto também não pode sair da
                // pasta do código (`../` no nome do ficheiro).
                if !dentro_de(&pasta, &caminho) {
                    self.motivo_salto = Some(
                        "ficheiro fora da pasta do código — o nome aponta para fora da pasta (ver o cadastro de códigos)"
                            .to_string(),
                    );
                    return None;
                }
                if !self.ficheiros.existe(&caminho) {
                    return None;
                }
                if !self.ficheiro_valido(&caminho) {
                    self.motivo_salto = Some(
                        "fora da validade — o ficheiro registado já não está válido (ver o cadastro)"
                            .to_string(),
                    );
                    return None;
                }
                Some(Resolucao::Audio(caminho))
            }
            ModoResolucao::SorteioNaPasta => self
                .sortear_audio(&pasta, def.padrao_arquivo.as_deref())
                .map(Resolucao::Audio),
            ModoResolucao::SequencialNaPasta => self
                .primeiro_audio(&pasta, def.padrao_arquivo.as_deref())
                .map(Resolucao::Audio),
        }
    }

    /// Ficheiros de áudio da `pasta` (ordem alfabética), opcionalmente
    /// só os que começam por `prefixo` (prefixo simples, sem
    /// delimitador — só a hora certa o usa; os códigos usam
    /// [`Resolver::audios_na_pasta_delimitado`]).
    fn audios_na_pasta(&self, pasta: &Path, prefixo: Option<&str>) -> Vec<String> {
        self.ficheiros
            .listar(pasta)
            .into_iter()
            .filter(|nome| e_audio(nome))
            .filter(|nome| match prefixo {
                Some(p) => nome.starts_with(p),
                None => true,
            })
            .collect()
    }

    /// Ficheiros de áudio da `pasta` cujo nome começa por `prefixo`
    /// **seguido de um delimitador** (AU-M8): o código `55` casa com
    /// `0055 - Cliente.mp3` e com `55.mp3`, mas **não** com
    /// `00551 - Cliente.mp3` nem com `550 - …`. Delimitadores: espaço,
    /// `-`, `_`, `.`, `(` e `[`. Sem prefixo, devolve todos.
    fn audios_na_pasta_delimitado(&self, pasta: &Path, prefixo: Option<&str>) -> Vec<String> {
        self.ficheiros
            .listar(pasta)
            .into_iter()
            .filter(|nome| e_audio(nome))
            .filter(|nome| match prefixo {
                Some(p) => casa_com_prefixo(nome, p),
                None => true,
            })
            .collect()
    }

    /// Primeiro ficheiro de áudio da pasta (alfabético), opcionalmente
    /// com o prefixo dado. Ficheiros registados fora da validade
    /// são ignorados (ver [`Resolver::com_registros`]).
    fn primeiro_audio(&mut self, pasta: &Path, prefixo: Option<&str>) -> Option<PathBuf> {
        let nomes = self.audios_na_pasta(pasta, prefixo);
        self.filtrar_validos(pasta, nomes)
            .into_iter()
            .next()
            .map(|nome| pasta.join(nome))
    }

    /// Como [`Resolver::primeiro_audio`], mas o prefixo tem de ser
    /// seguido de um delimitador (AU-M8) — é o que os códigos
    /// (`55`, `MUS:1234`, `TRILHA:01`) usam.
    fn primeiro_audio_delimitado(
        &mut self,
        pasta: &Path,
        prefixo: Option<&str>,
    ) -> Option<PathBuf> {
        let nomes = self.audios_na_pasta_delimitado(pasta, prefixo);
        self.filtrar_validos(pasta, nomes)
            .into_iter()
            .next()
            .map(|nome| pasta.join(nome))
    }

    /// Primeiro ficheiro de texto da pasta (alfabético), com o prefixo
    /// dado. Só `.txt`/`.rtf` (AU-B9): um `02.mp3` na pasta de textos
    /// não é texto ao vivo.
    fn primeiro_texto(&mut self, pasta: &Path, prefixo: Option<&str>) -> Option<PathBuf> {
        let nomes: Vec<String> = self
            .ficheiros
            .listar(pasta)
            .into_iter()
            .filter(|nome| {
                Path::new(nome)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| matches!(e.to_ascii_lowercase().as_str(), "txt" | "rtf"))
                    .unwrap_or(false)
            })
            .filter(|nome| match prefixo {
                Some(p) => casa_com_prefixo(nome, p),
                None => true,
            })
            .collect();
        self.filtrar_validos(pasta, nomes)
            .into_iter()
            .next()
            .map(|nome| pasta.join(nome))
    }

    /// Sorteio determinístico: escolhe um ficheiro de áudio da pasta
    /// por `(semente + contador) % n`. O contador avança a cada
    /// sorteio, por isso dois `VH` seguidos no mesmo mapa não tocam
    /// sempre a mesma vinheta. O sorteio só considera ficheiros
    /// válidos (os registados fora da validade ficam de fora).
    fn sortear_audio(&mut self, pasta: &Path, prefixo: Option<&str>) -> Option<PathBuf> {
        let ficheiros = self.filtrar_validos(pasta, self.audios_na_pasta(pasta, prefixo));
        if ficheiros.is_empty() {
            return None;
        }
        let indice = ((self.semente.wrapping_add(self.contador)) % ficheiros.len() as u64) as usize;
        self.contador += 1;
        Some(pasta.join(ficheiros[indice].clone()))
    }

    /// Comercial por código numérico: o nome começa pelo código com
    /// zeros à esquerda (`"55"` → `"0055 …"`) ou pelo código tal como
    /// está (`"55 …"`). Em ambos os casos, o código tem de ser seguido
    /// de um delimitador (AU-M8): `"55"` não casa com `"00551 …"` nem
    /// com `"550 …"`.
    fn por_codigo_numerico(&mut self, pasta: &Path, codigo: &str) -> Option<PathBuf> {
        let com_zeros = format!("{:0>4}", codigo);
        self.primeiro_audio_delimitado(pasta, Some(&com_zeros))
            .or_else(|| self.primeiro_audio_delimitado(pasta, Some(codigo)))
    }

    /// Ficheiros de áudio da fila de emergência, por ordem
    /// alfabética (o motor percorre-os em ciclo).
    pub fn ficheiros_emergencia(&self) -> Vec<PathBuf> {
        let pasta = self.pastas.emergencia.clone();
        self.audios_na_pasta(&pasta, None)
            .into_iter()
            .map(|nome| pasta.join(nome))
            .collect()
    }
}

/// `true` se `nome` começar por `prefixo` e o carácter seguinte (se
/// houver) for um delimitador (espaço, `-`, `_`, `.`, `(` ou `[`) —
/// ou se o nome for exactamente o prefixo (AU-M8). Sem isto, o código
/// `55` casava com `00551 - Cliente.mp3` e com `550 - …`, e o spot
/// errado ia ao ar.
pub fn casa_com_prefixo(nome: &str, prefixo: &str) -> bool {
    if !nome.starts_with(prefixo) {
        return false;
    }
    match nome[prefixo.len()..].chars().next() {
        None => true,
        Some(c) => matches!(c, ' ' | '-' | '_' | '.' | '(' | '['),
    }
}

/// `true` se o nome do ficheiro tiver uma extensão de áudio conhecida.
pub fn e_audio(nome: &str) -> bool {
    Path::new(nome)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| EXTENSOES_AUDIO.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Normalização lexical de um caminho (sem tocar no disco): resolve
/// `.` e `..` por componentes, sem seguir links simbólicos.
/// Devolve `None` se algum `..` tentar sair da raiz do caminho.
fn normalizar_lexical(caminho: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let mut normalizado = PathBuf::new();
    for componente in caminho.components() {
        match componente {
            Component::Prefix(_) | Component::RootDir => {
                normalizado.push(componente.as_os_str());
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalizado.pop() {
                    return None;
                }
            }
            Component::Normal(c) => normalizado.push(c),
        }
    }
    Some(normalizado)
}

/// `true` se `caminho` (normalizado lexicalmente) estiver dentro de
/// `base` ou for a própria base — comparação por componentes, para
/// `/radio/Musicas2` não passar por dentro de `/radio/Musicas`.
fn dentro_de(base: &Path, caminho: &Path) -> bool {
    match (normalizar_lexical(base), normalizar_lexical(caminho)) {
        (Some(base), Some(caminho)) => caminho == base || caminho.starts_with(&base),
        _ => false,
    }
}
