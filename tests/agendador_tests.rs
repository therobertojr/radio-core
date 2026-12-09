//! Testes do agendador por relógio (0.6 — AU-C5, AU-C6) e das regras de
//! mistura por tipo (AU-M9), do operador no log e do LOCKED.
//!
//! Sem hardware de áudio: descodificador falso (tons sintéticos) e
//! relógio controlável (a hora avança quando o teste manda).

use radio_core::map_parser::{parse_grade, parse_grade_blocks};
use radio_core::schedule::{Block, BlockMode, Schedule};
use radio_core::FileStore;
use radio_core::{
    dias_desde_epoca, minutos_agenda, minutos_dia_de_iso, Clock, DecodeError, DecodedAudio,
    Decodificador, EngineConfig, FicheiroRegistado, Pastas, PlayoutEngine, RegistroCodigos,
    RegistroFicheiros, Resolver, TipoFicheiro,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Relógio controlável: a hora de parede é a que o teste definir.
#[derive(Clone)]
struct RelogioControlavel {
    iso: Arc<Mutex<String>>,
}

impl RelogioControlavel {
    fn novo(iso: &str) -> Self {
        Self {
            iso: Arc::new(Mutex::new(iso.to_string())),
        }
    }

    fn definir(&self, iso: &str) {
        *self.iso.lock().unwrap() = iso.to_string();
    }
}

impl Clock for RelogioControlavel {
    fn monotonic_millis(&self) -> u64 {
        0
    }

    fn wall_clock_iso8601(&self) -> String {
        self.iso.lock().unwrap().clone()
    }
}

/// Descodificador falso: tons sintéticos; ficheiros com "longa" no
/// nome duram 3 min (para o teste de DESCARTE), os outros 2 s.
struct DecodificadorFalso;

impl Decodificador for DecodificadorFalso {
    fn decodificar(&self, caminho: &Path) -> Result<DecodedAudio, DecodeError> {
        let nome = caminho.to_string_lossy().into_owned();
        let amplitude = if nome.contains("0055") || nome.contains("negativa") {
            -0.5f32
        } else {
            0.5f32
        };
        let duracao_ms = if nome.contains("longa") {
            180_000u64
        } else {
            2_000u64
        };
        let taxa = 44100u32;
        let frames = (duracao_ms as usize * taxa as usize) / 1000;
        Ok(DecodedAudio {
            samples: vec![amplitude; frames * 2],
            sample_rate: taxa,
            channels: 2,
        })
    }
}

struct FicheirosFalsos {
    pastas: HashMap<PathBuf, Vec<String>>,
}

impl FileStore for FicheirosFalsos {
    fn listar(&self, pasta: &Path) -> Vec<String> {
        let mut v = self.pastas.get(pasta).cloned().unwrap_or_default();
        v.sort();
        v
    }

    fn existe(&self, caminho: &Path) -> bool {
        let pasta = caminho.parent().unwrap_or(Path::new(""));
        let nome = caminho.file_name().unwrap_or_default().to_string_lossy();
        self.pastas
            .get(pasta)
            .map(|v| v.iter().any(|n| n == &nome))
            .unwrap_or(false)
    }
}

fn radio_teste() -> (Pastas, FicheirosFalsos) {
    let base = PathBuf::from("/radio");
    let pastas = Pastas::nova(&base);
    let mut mapa: HashMap<PathBuf, Vec<String>> = HashMap::new();
    mapa.insert(
        base.join("Vinhetas"),
        vec!["vinheta-a.wav".into(), "vinheta-b.wav".into()],
    );
    mapa.insert(
        base.join("Comerciais"),
        vec!["0055 - Cliente X.mp3".into(), "0023 - Cliente Y.mp3".into()],
    );
    mapa.insert(
        base.join("Musicas"),
        vec![
            "0001-negativa.mp3".into(),
            "0002-positiva.mp3".into(),
            "musica-a.wav".into(),
            "musica-b.wav".into(),
        ],
    );
    mapa.insert(base.join("HoraCerta"), vec!["0600.wav".into()]);
    mapa.insert(base.join("Emergencia"), vec!["emergencia.wav".into()]);
    mapa.insert(base.join("Textos"), vec!["02.txt".into()]);
    // Pasta só com músicas longas (3 min), para o teste de DESCARTE.
    mapa.insert(
        base.join("Longas"),
        vec!["longa-a.wav".into(), "longa-b.wav".into()],
    );
    (pastas, FicheirosFalsos { pastas: mapa })
}

fn motor_teste(relogio: RelogioControlavel) -> PlayoutEngine {
    PlayoutEngine::novo(
        EngineConfig {
            operador: "operador-teste".to_string(),
            ..EngineConfig::default()
        },
        Box::new(DecodificadorFalso),
        Box::new(relogio),
    )
}

fn agenda_teste() -> Schedule {
    Schedule {
        date: "2026-12-08".to_string(),
        blocks: vec![
            Block {
                id: "manha".to_string(),
                name: "Manhã".to_string(),
                start_minutes: 6 * 60,
                end_minutes: 9 * 60,
                mode: BlockMode::Normal,
            },
            Block {
                id: "comercial-09".to_string(),
                name: "Comercial 09:00".to_string(),
                start_minutes: 9 * 60,
                end_minutes: 9 * 60 + 5,
                mode: BlockMode::Fixo,
            },
            Block {
                id: "manha2".to_string(),
                name: "Manhã 2".to_string(),
                start_minutes: 9 * 60 + 5,
                end_minutes: 12 * 60,
                mode: BlockMode::Normal,
            },
        ],
    }
}

fn renderizar_ate_fim(motor: &mut PlayoutEngine) {
    for _ in 0..12000 {
        motor.renderizar(4410);
        let estado = motor.estado();
        if estado.atual.is_none() && estado.fila.is_empty() && !estado.emergencia_ativa {
            break;
        }
    }
}

// ── Matemática de tempo ─────────────────────────────────────────────

#[test]
fn minutos_de_iso_e_madrugada_do_dia_seguinte() {
    assert_eq!(
        minutos_dia_de_iso("2026-12-08T06:00:00-03:00"),
        Some(("2026-12-08".to_string(), 360, 0))
    );
    assert_eq!(
        minutos_dia_de_iso("2026-12-09T01:30:00-03:00"),
        Some(("2026-12-09".to_string(), 90, 0))
    );
    assert!(minutos_dia_de_iso("não é iso").is_none());
    // A madrugada pertence ao dia anterior: 01:30 de D+1 = 1530 na
    // agenda de D; 06:00 de D = 360.
    assert_eq!(
        minutos_agenda("2026-12-08", "2026-12-09T01:30:00-03:00"),
        Some(1530)
    );
    assert_eq!(
        minutos_agenda("2026-12-08", "2026-12-08T06:00:00-03:00"),
        Some(360)
    );
    assert_eq!(dias_desde_epoca("2026-12-08"), Some(20795));
    assert_eq!(
        dias_desde_epoca("2026-12-09").unwrap() - dias_desde_epoca("2026-12-08").unwrap(),
        1
    );
}

// ── Mapa carregado fora de hora (AU-C5) ─────────────────────────────

#[test]
fn mapa_carregado_fora_de_hora_salta_itens_passados() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T18:00:00-03:00");
    let mut motor = motor_teste(relogio.clone());
    let mapa = "06:00 VH, 55\n18:00 55\n19:00 VH\n";
    let erros = motor.carregar_mapa(mapa, &registro, &mut resolver);
    assert!(erros.is_empty());
    // Os 2 itens das 06:00 foram saltados; a fila começa às 18:00.
    assert_eq!(motor.itens_saltados_mapa(), 2);
    assert_eq!(motor.tamanho_fila(), 2);
    let aviso = motor.aviso_mapa_carregado().expect("devia haver aviso");
    assert!(aviso.contains("18:00"), "aviso: {aviso}");
    assert!(aviso.contains('2'), "aviso: {aviso}");
    let saltados: Vec<_> = motor
        .log()
        .entries
        .iter()
        .filter(|e| {
            e.cut_reason
                .as_deref()
                .is_some_and(|m| m.contains("não veiculado (hora passada)"))
        })
        .collect();
    assert_eq!(saltados.len(), 2);
    // E a fila toca a partir das 18:00. NF-C1: o item das 19:00 tem
    // hora fixa e só fica devido às 19:00 — o relógio avança até lá.
    relogio.definir("2026-12-08T19:00:00-03:00");
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let tocados: Vec<&str> = motor
        .log()
        .entries
        .iter()
        .filter(|e| e.aired)
        .map(|e| e.item_type.as_str())
        .collect();
    assert_eq!(tocados, vec!["comercial", "vinheta"]);
}

// ── Grade alimenta a fila (AU-C6) ────────────────────────────────────

#[test]
fn grade_alimenta_a_fila_automaticamente() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:30:00-03:00");
    let mut motor = motor_teste(relogio);
    let (blocos, erros) = parse_grade_blocks("BLOCO 06:00-07:00 | PASTA=Musicas | REGRA=sorteio\n");
    assert!(erros.is_empty());
    let adicionados = motor.carregar_grade(&blocos, &mut resolver);
    // Das 06:30 às 07:00 são 30 min; cada música falsa dura 2 s
    // (1 min de agenda) → 30 itens.
    assert_eq!(adicionados, 30);
    assert_eq!(motor.tamanho_fila(), 30);
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let tocados: Vec<_> = motor.log().entries.iter().filter(|e| e.aired).collect();
    assert_eq!(tocados.len(), 30);
    assert!(tocados.iter().all(|e| e.item_type == "musica"));
    // Sorteio sem repetição imediata: dois títulos seguidos diferem.
    let titulos: Vec<&str> = tocados.iter().map(|e| e.title_snapshot.as_str()).collect();
    assert!(
        titulos.windows(2).all(|w| w[0] != w[1]),
        "o sorteio não devia repetir o mesmo ficheiro em sequência: {titulos:?}"
    );
}

/// Descodificador que conta as chamadas (H26): prova que carregar a
/// grade não decodifica ficheiros cuja duração já é conhecida.
struct DecodificadorContador {
    chamadas: Arc<std::sync::atomic::AtomicUsize>,
}

impl DecodificadorContador {
    fn novo() -> (Self, Arc<std::sync::atomic::AtomicUsize>) {
        let chamadas = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        (
            Self {
                chamadas: chamadas.clone(),
            },
            chamadas,
        )
    }
}

impl Decodificador for DecodificadorContador {
    fn decodificar(&self, caminho: &Path) -> Result<DecodedAudio, DecodeError> {
        self.chamadas
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        DecodificadorFalso.decodificar(caminho)
    }
}

/// `FileStore` que serve sidecars `<ficheiro>.registro.json` (H26).
struct FicheirosComSidecar<'a> {
    dentro: &'a FicheirosFalsos,
    sidecars: HashMap<PathBuf, String>,
}

impl FileStore for FicheirosComSidecar<'_> {
    fn listar(&self, pasta: &Path) -> Vec<String> {
        self.dentro.listar(pasta)
    }

    fn existe(&self, caminho: &Path) -> bool {
        self.dentro.existe(caminho)
    }

    fn ler_texto(&self, caminho: &Path) -> Option<String> {
        self.sidecars.get(caminho).cloned()
    }
}

fn motor_com_descodificador(
    relogio: RelogioControlavel,
    descodificador: Box<dyn Decodificador>,
) -> PlayoutEngine {
    PlayoutEngine::novo(
        EngineConfig {
            operador: "operador-teste".to_string(),
            ..EngineConfig::default()
        },
        descodificador,
        Box::new(relogio),
    )
}

fn registros_musicas_com_duracao(duracao_ms: Option<u64>) -> RegistroFicheiros {
    let mut registros = RegistroFicheiros::novo();
    for nome in [
        "0001-negativa.mp3",
        "0002-positiva.mp3",
        "musica-a.wav",
        "musica-b.wav",
    ] {
        registros
            .adicionar(
                FicheiroRegistado::novo(
                    &format!("/radio/Musicas/{nome}"),
                    TipoFicheiro::Musica,
                    None,
                    None,
                    None,
                    duracao_ms,
                    1_796_742_000,
                    None,
                    None,
                )
                .expect("registo de teste válido"),
            )
            .expect("adicionar registo de teste");
    }
    registros
}

/// H26: com a duração registada no `registos.json`, carregar a grade
/// NÃO decodifica os ficheiros — o bloco enche-se com a duração
/// registada (3 min por música → 20 itens numa hora) e o contador de
/// decodes fica a zero.
#[test]
fn grade_usa_duracao_registada_sem_decodificar() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let registros = registros_musicas_com_duracao(Some(180_000));
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    resolver.com_registros(&registros, 1_796_742_000);
    let (descodificador, chamadas) = DecodificadorContador::novo();
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = motor_com_descodificador(relogio, Box::new(descodificador));
    let (blocos, erros) = parse_grade_blocks("BLOCO 06:00-07:00 | PASTA=Musicas | REGRA=sorteio\n");
    assert!(erros.is_empty());
    let adicionados = motor.carregar_grade(&blocos, &mut resolver);
    assert_eq!(adicionados, 20, "60 min a 3 min por música");
    assert_eq!(
        chamadas.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "nenhum ficheiro devia ser decodificado para medir a duração"
    );
    assert!(motor
        .estado()
        .fila
        .iter()
        .all(|i| i.duracao_ms == Some(180_000)));
}

/// H26 (fallback): sem duração registada, o decode continua a medir
/// a duração como antes — 30 min de bloco, músicas de 2 s, 30 decodes.
#[test]
fn grade_sem_duracao_registada_decodifica_como_antes() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let registros = registros_musicas_com_duracao(None);
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    resolver.com_registros(&registros, 1_796_742_000);
    let (descodificador, chamadas) = DecodificadorContador::novo();
    let relogio = RelogioControlavel::novo("2026-12-08T06:30:00-03:00");
    let mut motor = motor_com_descodificador(relogio, Box::new(descodificador));
    let (blocos, erros) = parse_grade_blocks("BLOCO 06:00-07:00 | PASTA=Musicas | REGRA=sorteio\n");
    assert!(erros.is_empty());
    let adicionados = motor.carregar_grade(&blocos, &mut resolver);
    assert_eq!(adicionados, 30);
    assert_eq!(
        chamadas.load(std::sync::atomic::Ordering::SeqCst),
        30,
        "sem duração conhecida, cada ficheiro é decodificado uma vez"
    );
}

/// H26 (sidecar): sem `registos.json` ligado, a duração do sidecar
/// `<ficheiro>.registro.json` também evita o decode.
#[test]
fn grade_usa_duracao_do_sidecar_sem_decodificar() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut sidecars: HashMap<PathBuf, String> = HashMap::new();
    for nome in [
        "0001-negativa.mp3",
        "0002-positiva.mp3",
        "musica-a.wav",
        "musica-b.wav",
    ] {
        sidecars.insert(
            PathBuf::from(format!("/radio/Musicas/{nome}.registro.json")),
            r#"{"tipo": "musica", "duracao_ms": 180000, "registado_em": 1}"#.to_string(),
        );
    }
    let com_sidecar = FicheirosComSidecar {
        dentro: &ficheiros,
        sidecars,
    };
    let mut resolver = Resolver::novo(&pastas, &registro, &com_sidecar, 0);
    let (descodificador, chamadas) = DecodificadorContador::novo();
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = motor_com_descodificador(relogio, Box::new(descodificador));
    let (blocos, erros) = parse_grade_blocks("BLOCO 06:00-07:00 | PASTA=Musicas | REGRA=sorteio\n");
    assert!(erros.is_empty());
    let adicionados = motor.carregar_grade(&blocos, &mut resolver);
    assert_eq!(adicionados, 20, "60 min a 3 min por música (sidecar)");
    assert_eq!(
        chamadas.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a duração do sidecar devia evitar o decode"
    );
}

/// H21: um bloco da grade com `PASTA=` fora da pasta base não enche
/// nada — é ignorado com aviso, sem tocar no disco. A gramática não
/// muda: `PASTA=../Segredo` continua a ler-se sem erro de parser.
#[test]
fn grade_com_pasta_fora_da_base_e_ignorada_com_aviso() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:30:00-03:00");
    let mut motor = motor_teste(relogio);
    let (blocos, erros) = parse_grade_blocks(
        "BLOCO 06:00-07:00 | PASTA=../Segredo | REGRA=sorteio\n\
         BLOCO 07:00-08:00 | PASTA=Musicas | REGRA=sorteio\n",
    );
    assert!(
        erros.is_empty(),
        "o parser aceita o PASTA=; é a resolução que confina: {erros:?}"
    );
    let adicionados = motor.carregar_grade(&blocos, &mut resolver);
    // Só o bloco legítimo enche (60 min → 60 músicas de 2 s); o bloco
    // com traversal enche 0.
    assert_eq!(adicionados, 60);
    assert!(
        motor
            .avisos_agenda()
            .iter()
            .any(|a| a.contains("fora da pasta base")),
        "devia haver aviso de confinamento: {:?}",
        motor.avisos_agenda()
    );
    // Nada do bloco ilegítimo entrou na fila.
    assert!(motor.estado().fila.iter().all(|i| i.titulo != "Segredo"));
}

#[test]
fn grade_com_bloco_ja_terminado_e_saltada_com_aviso() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T10:00:00-03:00");
    let mut motor = motor_teste(relogio);
    let (blocos, erros) = parse_grade_blocks(
        "BLOCO 06:00-07:00 | PASTA=Musicas | REGRA=sorteio\n\
         BLOCO 10:00-11:00 | PASTA=Musicas | REGRA=sequencial\n",
    );
    assert!(erros.is_empty());
    let adicionados = motor.carregar_grade(&blocos, &mut resolver);
    // O bloco das 06:00-07:00 já terminou; só o das 10:00-11:00 enche
    // (60 min, 2 s por música → 60 itens).
    assert_eq!(adicionados, 60);
    assert!(motor
        .avisos_agenda()
        .iter()
        .any(|a| a.contains("já terminou")));
}

// ── FIXO corta no segundo exato (AU-C5) ─────────────────────────────

#[test]
fn fixo_corta_o_item_atual_no_segundo_exato() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T08:59:00-03:00");
    let mut motor = motor_teste(relogio.clone());
    motor.definir_agenda(agenda_teste());
    motor.carregar_mapa("08:59 VH\n09:00 55\n", &registro, &mut resolver);
    assert_eq!(motor.tamanho_fila(), 2);
    motor.tocar();
    motor.renderizar(4410); // 100 ms da vinheta no ar
    assert!(motor.estado().atual.is_some());
    // Chegam as 09:00 — o FIXO corta a vinheta e descarta o resto do
    // bloco anterior (nada aqui); o 55 fica na fila.
    relogio.definir("2026-12-08T09:00:00-03:00");
    motor.verificar_agendador();
    renderizar_ate_fim(&mut motor);
    let log = motor.log();
    let vinheta = log
        .entries
        .iter()
        .find(|e| e.item_type == "vinheta")
        .expect("a vinheta devia estar no log");
    assert!(!vinheta.aired, "a vinheta cortada não conta como veiculada");
    assert!(
        vinheta
            .cut_reason
            .as_deref()
            .is_some_and(|m| m.contains("cortado por bloco fixo")),
        "motivo: {:?}",
        vinheta.cut_reason
    );
    let comercial = log
        .entries
        .iter()
        .find(|e| e.item_type == "comercial")
        .expect("o comercial das 09:00 devia ir ao ar");
    assert!(comercial.aired);
}

/// D2-N1 (residual do H25, 2.ª ronda): o FIXO também não descarta
/// a pré-carga quando o item pré-carregado continua a ser o próximo
/// devido — depois do corte, o 55 entra no ar sem um decode
/// síncrono novo (o contador prova-o: 2 decodes no total — vinheta
/// + pré-carga do 55 — e nenhum a mais quando o 55 começa).
#[test]
fn fixo_mantem_a_precarga_do_proximo_devido() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T08:59:00-03:00");
    let (descodificador, chamadas) = DecodificadorContador::novo();
    let mut motor = PlayoutEngine::novo(
        EngineConfig {
            crossfade_ms: 1000,
            operador: "operador-teste".to_string(),
            ..EngineConfig::default()
        },
        Box::new(descodificador),
        Box::new(relogio.clone()),
    );
    motor.definir_agenda(agenda_teste());
    motor.carregar_mapa("08:59 VH\n09:00 55\n09:05 23\n", &registro, &mut resolver);
    assert_eq!(motor.tamanho_fila(), 3);
    motor.tocar();
    assert_eq!(
        chamadas.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "só a vinheta decodificada"
    );
    // Chegam as 09:00: o 55 fica devido e é pré-carregado — ANTES
    // de o FIXO correr (a pré-carga não avalia o agendador).
    relogio.definir("2026-12-08T09:00:00-03:00");
    motor.precarregar_proximo();
    assert_eq!(
        chamadas.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "o 55 pré-carregado"
    );
    motor.verificar_agendador();
    assert_eq!(
        motor.estado().proximo.as_ref().unwrap().titulo,
        "0055 - Cliente X",
        "o FIXO não pode descartar a pré-carga do próximo devido"
    );
    // A vinheta cortada termina ao fim do fade (500 ms) e o 55
    // entra no ar — sem decodificar outra vez.
    for _ in 0..6 {
        motor.renderizar(4410);
    }
    assert_eq!(
        motor.estado().atual.as_ref().unwrap().titulo,
        "0055 - Cliente X",
        "o item pré-carregado é o que entra no ar"
    );
    assert_eq!(
        chamadas.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "o FIXO + avanço não podem decodificar o próximo em síncrono"
    );
}

// ── DESCARTE espera e descarta (AU-C5) ───────────────────────────────

#[test]
fn descarte_espera_o_item_terminar_e_descarta_a_sobra() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T08:59:00-03:00");
    let mut motor = motor_teste(relogio.clone());
    // Agenda a partir da grade, com o bloco das 09:00 em DESCARTE.
    // Pasta "Longas": só músicas de 3 min, por ordem alfabética.
    let (blocos_grade, erros) = parse_grade_blocks(
        "BLOCO 08:55-09:00 | PASTA=Longas | REGRA=sequencial\n\
         BLOCO 09:00-09:05 | PASTA=Longas | REGRA=sequencial\n\
         BLOCO 09:05-09:10 | PASTA=Longas | REGRA=sequencial\n",
    );
    assert!(erros.is_empty());
    let mut agenda = Schedule::a_partir_da_grade("2026-12-08", &blocos_grade);
    agenda.blocks[1].mode = BlockMode::Descarte;
    motor.definir_agenda(agenda);
    // Bloco 08:55-09:00 (a partir das 08:59): longa-a às 08:59.
    // Bloco 09:00-09:05: longa-b às 09:00 (fim 09:03, fica) e longa-a
    // às 09:03 (fim 09:06 — ultrapassa as 09:05, é descartada).
    // Bloco 09:05-09:10: longa-b às 09:05 e longa-a às 09:08.
    let adicionados = motor.carregar_grade(&blocos_grade, &mut resolver);
    assert_eq!(adicionados, 5, "a grade devia encher 5 itens");
    motor.tocar();
    motor.renderizar(4410); // o primeiro item está no ar
                            // Chegam as 09:00 — o DESCARTE não corta: o item actual continua.
    relogio.definir("2026-12-08T09:00:00-03:00");
    motor.verificar_agendador();
    assert!(
        motor.estado().atual.is_some(),
        "o DESCARTE não corta o item actual"
    );
    renderizar_ate_fim(&mut motor);
    // Ao terminar o item actual, as inserções do bloco 09:00-09:05 que
    // ultrapassam as 09:05 foram descartadas com registo no log.
    let descartados: Vec<_> = motor
        .log()
        .entries
        .iter()
        .filter(|e| {
            e.cut_reason
                .as_deref()
                .is_some_and(|m| m.contains("descartado (descarte de bloco)"))
        })
        .collect();
    assert!(
        !descartados.is_empty(),
        "devia haver itens descartados pelo DESCARTE; log: {:?}",
        motor.log().entries
    );
}

// ── Disparo automático (AU-C5) ───────────────────────────────────────

#[test]
fn disparo_automatico_dispara_o_motor_parado_no_proximo_bloco() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T08:59:00-03:00");
    let mut motor = motor_teste(relogio.clone());
    motor.definir_agenda(agenda_teste());
    motor.carregar_mapa("09:00 55\n", &registro, &mut resolver);
    assert!(!motor.estado().tocando, "o motor começa parado");
    relogio.definir("2026-12-08T09:00:00-03:00");
    motor.verificar_agendador();
    assert!(
        motor.estado().tocando,
        "o motor parado devia disparar sozinho no bloco das 09:00"
    );
    renderizar_ate_fim(&mut motor);
    assert!(motor
        .log()
        .entries
        .iter()
        .any(|e| e.item_type == "comercial" && e.aired));
}

#[test]
fn sem_disparo_automatico_o_motor_parado_fica_parado() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T08:59:00-03:00");
    let mut motor = PlayoutEngine::novo(
        EngineConfig {
            disparo_automatico: false,
            operador: "operador-teste".to_string(),
            ..EngineConfig::default()
        },
        Box::new(DecodificadorFalso),
        Box::new(relogio.clone()),
    );
    motor.definir_agenda(agenda_teste());
    motor.carregar_mapa("09:00 55\n", &registro, &mut resolver);
    relogio.definir("2026-12-08T09:00:00-03:00");
    motor.verificar_agendador();
    assert!(!motor.estado().tocando);
}

// ── Bloco normal atrasado (AU-C5) ────────────────────────────────────

#[test]
fn bloco_normal_atrasado_fica_no_log() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T08:59:00-03:00");
    let mut motor = motor_teste(relogio.clone());
    motor.definir_agenda(agenda_teste());
    motor.carregar_mapa("08:59 VH\n09:05 55\n", &registro, &mut resolver);
    motor.tocar();
    motor.renderizar(4410); // a vinheta (bloco "manha") está no ar
                            // O relógio salta para as 09:10: já estamos dentro do bloco
                            // "manha2" (09:05-12:00) com o item do bloco anterior no ar.
    relogio.definir("2026-12-08T09:10:00-03:00");
    motor.verificar_agendador();
    assert!(
        motor
            .avisos_agenda()
            .iter()
            .any(|a| a.contains("atraso de 5 minutos")),
        "avisos: {:?}",
        motor.avisos_agenda()
    );
    assert!(motor
        .log()
        .entries
        .iter()
        .any(|e| e.item_type == "aviso_agenda"
            && e.cut_reason
                .as_deref()
                .is_some_and(|m| m.contains("atraso de 5 minutos"))));
}

// ── Operador no log (contrato login↔motor) ───────────────────────────

#[test]
fn operador_por_omissao_e_sem_operador_e_definir_operador_muda_o_log() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = PlayoutEngine::novo(
        EngineConfig::default(),
        Box::new(DecodificadorFalso),
        Box::new(relogio),
    );
    assert_eq!(motor.operador(), "sem operador");
    motor.carregar_mapa("06:00 VH\n", &registro, &mut resolver);
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    assert!(motor
        .log()
        .entries
        .iter()
        .all(|e| e.operator == "sem operador"));
    // A sessão de login define o operador — o log passa a usá-lo.
    motor.definir_operador("roberto");
    assert_eq!(motor.operador(), "roberto");
    motor.carregar_mapa("06:00 55\n", &registro, &mut resolver);
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let comerciais: Vec<_> = motor
        .log()
        .entries
        .iter()
        .filter(|e| e.item_type == "comercial")
        .collect();
    assert_eq!(comerciais.len(), 1);
    assert_eq!(comerciais[0].operator, "roberto");
    // Nome vazio volta a "sem operador".
    motor.definir_operador("   ");
    assert_eq!(motor.operador(), "sem operador");
}

// ── Regras de mistura por tipo (AU-M9) ───────────────────────────────

#[test]
fn comercial_para_musica_e_corte_limpo_sem_mistura() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = PlayoutEngine::novo(
        EngineConfig {
            crossfade_ms: 1000,
            operador: "operador-teste".to_string(),
            ..EngineConfig::default()
        },
        Box::new(DecodificadorFalso),
        Box::new(relogio),
    );
    // 55 (comercial, -0.5) → MUS:2 (música, +0.5): corte limpo — as
    // amostras têm de ser sempre ±0.5, nunca uma mistura intermédia.
    motor.carregar_mapa("06:00 55, MUS:2\n", &registro, &mut resolver);
    motor.tocar();
    let mut amostras: Vec<f32> = Vec::new();
    for _ in 0..25 {
        amostras.extend(motor.renderizar(4410));
    }
    assert!(
        amostras.iter().all(|s| *s == 0.5 || *s == -0.5),
        "no corte limpo não pode haver amostras misturadas"
    );
}

#[test]
fn musica_para_musica_usa_crossfade() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = PlayoutEngine::novo(
        EngineConfig {
            crossfade_ms: 1000,
            operador: "operador-teste".to_string(),
            ..EngineConfig::default()
        },
        Box::new(DecodificadorFalso),
        Box::new(relogio),
    );
    // MUS:1 (-0.5) → MUS:2 (+0.5): crossfade — há amostras misturadas.
    motor.carregar_mapa("06:00 MUS:1, MUS:2\n", &registro, &mut resolver);
    motor.tocar();
    // H25: a pré-carga já não é automática ao começar o item — a
    // aplicação conduz-na (aqui, explicitamente, pelo atalho síncrono).
    motor.precarregar_proximo();
    let mut amostras: Vec<f32> = Vec::new();
    for _ in 0..15 {
        amostras.extend(motor.renderizar(4410));
    }
    let fim = &amostras[amostras.len() - 4410 * 2..];
    let tem_mistura = fim.iter().any(|s| *s != 0.5 && *s != -0.5 && *s != 0.0);
    assert!(
        tem_mistura,
        "no crossfade música→música tem de haver mistura"
    );
}

// ── LOCKED (AU-C5) ───────────────────────────────────────────────────

#[test]
fn locked_bloqueia_mover_remover_e_limpar_a_fila() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = motor_teste(relogio);
    let agenda = Schedule {
        date: "2026-12-08".to_string(),
        blocks: vec![Block {
            id: "manha".to_string(),
            name: "Manhã".to_string(),
            start_minutes: 6 * 60,
            end_minutes: 9 * 60,
            mode: BlockMode::Locked,
        }],
    };
    // O bloco tem de cobrir os itens do mapa para o LOCKED valer.
    motor.definir_agenda(agenda);
    motor.carregar_mapa("06:00 VH, 55\n", &registro, &mut resolver);
    assert_eq!(motor.tamanho_fila(), 2);
    assert!(!motor.mover_na_fila(0, 1), "item de bloco LOCKED não move");
    assert!(
        motor.remover_da_fila(0).is_none(),
        "item de bloco LOCKED não se remove"
    );
    motor.limpar_fila();
    assert_eq!(
        motor.tamanho_fila(),
        2,
        "limpar a fila não apaga itens de bloco LOCKED"
    );
}

// ── Bloco noturno na agenda do motor ─────────────────────────────────

#[test]
fn em_bloco_noturno_usa_a_madrugada_do_dia_anterior() {
    let relogio = RelogioControlavel::novo("2026-12-08T23:00:00-03:00");
    let mut motor = motor_teste(relogio.clone());
    let agenda = Schedule {
        date: "2026-12-08".to_string(),
        blocks: vec![Block {
            id: "noite".to_string(),
            name: "Noite".to_string(),
            start_minutes: 22 * 60,
            end_minutes: 6 * 60,
            mode: BlockMode::Normal,
        }],
    };
    motor.definir_agenda(agenda);
    assert!(motor.em_bloco_noturno(), "23:00 está no bloco noturno");
    relogio.definir("2026-12-09T01:30:00-03:00");
    assert!(
        motor.em_bloco_noturno(),
        "01:30 do dia seguinte ainda é o bloco noturno do dia anterior"
    );
    relogio.definir("2026-12-09T07:00:00-03:00");
    assert!(
        !motor.em_bloco_noturno(),
        "07:00 já está fora do bloco noturno"
    );
}

/// A1: os itens fixos da grade são enfileirados nas horas certas,
/// intercalados com as músicas do bloco — e tocam nessa ordem (NF-C1:
/// o item fixo espera pela sua hora; por isso o relógio avança para
/// as 07:00 antes de renderizar até ao fim).
#[test]
fn grade_com_itens_fixos_enfileira_os_na_hora() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = motor_teste(relogio.clone());
    let (grade, erros) = parse_grade(
        "BLOCO 06:00-07:00 | PASTA=Musicas | REGRA=sorteio\n06:05 MUS:0001\n06:10 55\n",
    );
    assert!(erros.is_empty(), "erros inesperados: {erros:?}");
    assert_eq!(grade.itens_fixos.len(), 2);
    let adicionados =
        motor.carregar_grade_com_itens(&grade.blocos, &grade.itens_fixos, &mut resolver);
    // Bloco 06:00-07:00 = 60 min, 2 s por música → 60 músicas + 2 fixos.
    assert_eq!(adicionados, 62);
    assert_eq!(motor.tamanho_fila(), 62);
    // Ordem na fila: 5 músicas, o fixo das 06:05, 5 músicas, o fixo
    // das 06:10, o resto.
    let fila = motor.estado().fila;
    assert_eq!(fila.len(), 62);
    assert_eq!(fila[5].titulo, "0001-negativa");
    assert_eq!(fila[5].tipo, "musica");
    assert_eq!(fila[11].titulo, "0055 - Cliente X");
    assert_eq!(fila[11].tipo, "comercial");
    relogio.definir("2026-12-08T07:00:00-03:00");
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let tocados: Vec<_> = motor.log().entries.iter().filter(|e| e.aired).collect();
    assert_eq!(tocados.len(), 62);
    assert_eq!(tocados[5].title_snapshot, "0001-negativa");
    assert_eq!(tocados[11].title_snapshot, "0055 - Cliente X");
}

/// A1: uma grade só de itens fixos (sem blocos) enfileira-os por hora.
#[test]
fn grade_so_de_itens_fixos_enfileira_todos() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = motor_teste(relogio.clone());
    let (grade, erros) = parse_grade("06:05 MUS:0001\n06:10 55\n");
    assert!(erros.is_empty(), "erros inesperados: {erros:?}");
    assert!(grade.blocos.is_empty());
    let adicionados =
        motor.carregar_grade_com_itens(&grade.blocos, &grade.itens_fixos, &mut resolver);
    assert_eq!(adicionados, 2);
    assert_eq!(motor.tamanho_fila(), 2);
    motor.tocar();
    // Às 06:00 nenhum item fixo está devido (NF-C1): nada toca.
    for _ in 0..100 {
        motor.renderizar(4410);
    }
    assert_eq!(motor.log().entries.iter().filter(|e| e.aired).count(), 0);
    assert_eq!(motor.estado().fila.len(), 2);
    // Às 06:05 o primeiro fica devido e toca; às 06:10, o segundo.
    relogio.definir("2026-12-08T06:05:00-03:00");
    for _ in 0..100 {
        motor.renderizar(4410);
    }
    let tocados: Vec<_> = motor
        .log()
        .entries
        .iter()
        .filter(|e| e.aired)
        .map(|e| e.title_snapshot.as_str())
        .collect();
    assert_eq!(tocados, vec!["0001-negativa"]);
    relogio.definir("2026-12-08T06:10:00-03:00");
    renderizar_ate_fim(&mut motor);
    let tocados: Vec<_> = motor
        .log()
        .entries
        .iter()
        .filter(|e| e.aired)
        .map(|e| e.title_snapshot.as_str())
        .collect();
    assert_eq!(tocados, vec!["0001-negativa", "0055 - Cliente X"]);
}

/// P0-9: um item fixo da grade de hora certa resolvido por fallback
/// (só existe `0600.wav` para as 06:05) regista o aviso "hora
/// aproximada" nos avisos da agenda — o caminho da grade
/// (`enfileirar_entrada_fixa`) é o mesmo aviso do caminho do mapa.
#[test]
fn grade_com_hora_certa_por_fallback_regista_aviso() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = motor_teste(relogio.clone());
    let (grade, erros) = parse_grade("06:05 HC\n");
    assert!(erros.is_empty(), "erros inesperados: {erros:?}");
    let adicionados =
        motor.carregar_grade_com_itens(&grade.blocos, &grade.itens_fixos, &mut resolver);
    assert_eq!(adicionados, 1);
    let avisos = motor.estado().avisos_agenda;
    assert_eq!(avisos.len(), 1, "um aviso de hora aproximada: {avisos:?}");
    assert!(
        avisos[0].contains("Hora aproximada"),
        "aviso: {:?}",
        avisos[0]
    );
    assert!(avisos[0].contains("0600.wav"), "aviso: {:?}", avisos[0]);
}

/// A1: um item fixo com hora passada é saltado com registo no log
/// (como os itens do mapa); o item futuro entra na hora certa.
#[test]
fn grade_com_item_fixo_passado_salta_com_registo() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:30:00-03:00");
    let mut motor = motor_teste(relogio.clone());
    let (grade, erros) = parse_grade(
        "BLOCO 06:00-07:00 | PASTA=Musicas | REGRA=sorteio\n06:05 MUS:0001\n06:35 MUS:0002\n",
    );
    assert!(erros.is_empty(), "erros inesperados: {erros:?}");
    let adicionados =
        motor.carregar_grade_com_itens(&grade.blocos, &grade.itens_fixos, &mut resolver);
    // Das 06:30 às 07:00 são 30 músicas + o fixo das 06:35.
    assert_eq!(adicionados, 31);
    assert_eq!(motor.tamanho_fila(), 31);
    let saltados: Vec<_> = motor
        .log()
        .entries
        .iter()
        .filter(|e| {
            e.cut_reason
                .as_deref()
                .is_some_and(|m| m.contains("não veiculado (hora passada)"))
        })
        .collect();
    assert_eq!(saltados.len(), 1);
    assert_eq!(saltados[0].title_snapshot, "MUS:0001");
    assert!(motor
        .avisos_agenda()
        .iter()
        .any(|a| a.contains("1 item fixo")));
    relogio.definir("2026-12-08T07:00:00-03:00");
    motor.tocar();
    renderizar_ate_fim(&mut motor);
    let tocados: Vec<_> = motor.log().entries.iter().filter(|e| e.aired).collect();
    assert_eq!(tocados.len(), 31);
    assert_eq!(tocados[5].title_snapshot, "0002-positiva");
}
