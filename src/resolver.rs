//! Resolução código → ficheiro (a pasta registada é a verdade).
//!
//! O parser ([`crate::map_parser`]) lê o `.txt` e devolve códigos;
//! **este** módulo resolve cada código para um ficheiro de áudio no
//! disco, segundo as pastas registadas (guia §5.1, §7):
//!
//! | Código | Pasta | Regra |
//! |---|---|---|
//! | `55`, `23`… | `Comerciais/` | ficheiro cujo nome começa pelo código com zeros à esquerda (`0055 - Cliente X.mp3`) |
//! | `VH`, `VHC` | `Vinhetas/` | sorteio determinístico na pasta |
//! | `HC` | `HoraCerta/` | ficheiro `HHMM…` (ex.: `0600.mp3` para as 06:00) |
//! //! | `MUS:<c>` | `Musicas/` | nome começa pelo código |
//! | `TRILHA:<c>` | `Trilhas/` | nome começa pelo código |
//! | `TEXTO:<c>` | `Textos/` | nome começa pelo código (não é áudio — devolve [`Resolucao::Texto`]) |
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
use crate::registro_ficheiros::RegistroFicheiros;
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
}

/// As pastas registadas da emissora (guia §7).
///
/// `base` é a pasta da rádio (ex.: `~/Radio/`); os restantes campos
/// são os nomes das pastas dentro dela. Os nomes por omissão são os
/// do guia §7.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pastas {
    /// Pasta da rádio (ex.: `~/Radio/`).
    pub base: PathBuf,
    /// Pasta das músicas (`Musicas` por omissão; `Musicas_FM` nas grades).
    pub musicas: String,
    /// Pasta das vinhetas.
    pub vinhetas: String,
    /// Pasta dos comerciais.
    pub comerciais: String,
    /// Pasta das trilhas.
    pub trilhas: String,
    /// Pasta da hora certa.
    pub hora_certa: String,
    /// Pasta dos textos ao vivo.
    pub textos: String,
    /// Pasta da fila de emergência.
    pub emergencia: String,
}

impl Pastas {
    /// Pastas com os nomes do guia §7, a partir de `base`.
    pub fn nova(base: impl Into<PathBuf>) -> Self {
        Self {
            base: base.into(),
            musicas: "Musicas".to_string(),
            vinhetas: "Vinhetas".to_string(),
            comerciais: "Comerciais".to_string(),
            trilhas: "Trilhas".to_string(),
            hora_certa: "HoraCerta".to_string(),
            textos: "Textos".to_string(),
            emergencia: "Emergencia".to_string(),
        }
    }

    /// Caminho completo de uma pasta registada.
    pub fn caminho(&self, pasta: &str) -> PathBuf {
        self.base.join(pasta)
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
            registros: None,
            agora: None,
            motivo_salto: None,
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
        let resultado = match kind {
            MapItemKind::Vinheta | MapItemKind::VinhetaHoraCerta => self
                .sortear_audio(&self.pastas.caminho(&self.pastas.vinhetas.clone()), None)
                .map(Resolucao::Audio),
            MapItemKind::HoraCerta => {
                let pasta = self.pastas.caminho(&self.pastas.hora_certa.clone());
                let prefixo_hhmm = format!("{hora:02}{minuto:02}");
                let prefixo_hh = format!("{hora:02}");
                self.primeiro_audio(&pasta, Some(&prefixo_hhmm))
                    .or_else(|| self.primeiro_audio(&pasta, Some(&prefixo_hh)))
                    .map(Resolucao::Audio)
            }
            MapItemKind::Comercial(codigo) => {
                let pasta = self.pastas.caminho(&self.pastas.comerciais.clone());
                self.por_codigo_numerico(&pasta, codigo)
                    .map(Resolucao::Audio)
            }
            MapItemKind::Musica(codigo) => {
                let pasta = self.pastas.caminho(&self.pastas.musicas.clone());
                self.primeiro_audio(&pasta, Some(codigo))
                    .map(Resolucao::Audio)
            }
            MapItemKind::Trilha(codigo) => {
                let pasta = self.pastas.caminho(&self.pastas.trilhas.clone());
                self.primeiro_audio(&pasta, Some(codigo))
                    .map(Resolucao::Audio)
            }
            MapItemKind::Texto(codigo) => {
                let pasta = self.pastas.caminho(&self.pastas.textos.clone());
                self.primeiro_ficheiro(&pasta, Some(codigo))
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

    /// Resolve um código personalizado (ex.: `VHTV`, `VHTVP1`) a
    /// partir do registro: pasta + modo de resolução.
    fn resolver_personalizado(&mut self, codigo: &str) -> Option<Resolucao> {
        let def = self.registro.resolver(codigo)?;
        let pasta = self.pastas.caminho(&def.pasta);
        match def.modo {
            ModoResolucao::FicheiroExato => {
                let nome = def.padrao_arquivo.as_deref()?;
                let caminho = pasta.join(nome);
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
    /// só os que começam por `prefixo`.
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

    /// Primeiro ficheiro qualquer da pasta (para textos).
    /// Ficheiros registados fora da validade são ignorados.
    fn primeiro_ficheiro(&mut self, pasta: &Path, prefixo: Option<&str>) -> Option<PathBuf> {
        let nomes: Vec<String> = self
            .ficheiros
            .listar(pasta)
            .into_iter()
            .filter(|nome| match prefixo {
                Some(p) => nome.starts_with(p),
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
    /// está (`"55 …"`).
    fn por_codigo_numerico(&mut self, pasta: &Path, codigo: &str) -> Option<PathBuf> {
        let com_zeros = format!("{:0>4}", codigo);
        self.primeiro_audio(pasta, Some(&com_zeros))
            .or_else(|| self.primeiro_audio(pasta, Some(codigo)))
    }

    /// Ficheiros de áudio da fila de emergência, por ordem
    /// alfabética (o motor percorre-os em ciclo).
    pub fn ficheiros_emergencia(&self) -> Vec<PathBuf> {
        let pasta = self.pastas.caminho(&self.pastas.emergencia.clone());
        self.audios_na_pasta(&pasta, None)
            .into_iter()
            .map(|nome| pasta.join(nome))
            .collect()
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
