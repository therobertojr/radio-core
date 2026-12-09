//! Testes de intercalação mapa/grade por hora (NF-C1), de reposição
//! da grade (NF-A1) e de sequência persistente (NF-A2).
//!
//! Sem hardware de áudio: descodificador falso (tons sintéticos) e
//! relógio controlável (a hora avança quando o teste manda).
//! Os auxiliares são cópias mínimas dos de `agendador_tests.rs`
//! (cada ficheiro de teste é uma crate separada).

use radio_core::map_parser::parse_grade_blocks;
use radio_core::FileStore;
use radio_core::{
    Clock, DecodeError, DecodedAudio, Decodificador, EngineConfig, Pastas, PlayoutEngine,
    RegistroCodigos, Resolver,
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

    fn agora_iso(&self) -> String {
        self.iso.lock().unwrap().clone()
    }
}

impl Clock for RelogioControlavel {
    fn monotonic_millis(&self) -> u64 {
        0
    }

    fn wall_clock_iso8601(&self) -> String {
        self.agora_iso()
    }
}

/// Descodificador falso: tons sintéticos, 2 s por ficheiro.
struct DecodificadorFalso;

impl Decodificador for DecodificadorFalso {
    fn decodificar(&self, caminho: &Path) -> Result<DecodedAudio, DecodeError> {
        let nome = caminho.to_string_lossy().into_owned();
        let amplitude = if nome.contains("0055") || nome.contains("negativa") {
            -0.5f32
        } else {
            0.5f32
        };
        let taxa = 44100u32;
        let frames = (2_000usize * taxa as usize) / 1000;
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

/// Avança o relógio controlável 1 minuto. Sem dia seguinte: os testes
/// não atravessam a meia-noite.
fn avancar_1_minuto(relogio: &RelogioControlavel) {
    let iso = relogio.agora_iso();
    let (data, hora) = iso
        .split_once('T')
        .unwrap_or(("2026-12-08", "06:00:00-03:00"));
    let h: u32 = hora.get(0..2).and_then(|s| s.parse().ok()).unwrap_or(6);
    let m: u32 = hora.get(3..5).and_then(|s| s.parse().ok()).unwrap_or(0);
    let (h, m) = if m == 59 { (h + 1, 0) } else { (h, m + 1) };
    relogio.definir(&format!("{data}T{h:02}:{m:02}:00-03:00"));
}

/// Renderiza até o relógio chegar a `alvo` ("2026-12-08T07:00:00-03:00"),
/// avançando 1 minuto por item tocado. Cada item falso dura 2 s e cobre
/// 1 minuto de agenda, por isso 1 minuto por item acompanha os
/// intervalos da grade/mapa. Quando só há itens com hora futura, o
/// motor fica em silêncio e o relógio avança até à próxima hora marcada.
fn renderizar_ate_minuto(motor: &mut PlayoutEngine, relogio: &RelogioControlavel, alvo: &str) {
    for _ in 0..600 {
        if relogio.agora_iso().as_str() >= alvo {
            break;
        }
        let estado = motor.estado();
        if estado.atual.is_none() && estado.fila.is_empty() && !estado.emergencia_ativa {
            break;
        }
        let antes = motor.log().len();
        for _ in 0..400 {
            motor.renderizar(4410);
            if motor.log().len() > antes || motor.estado().atual.is_none() {
                break;
            }
        }
        avancar_1_minuto(relogio);
    }
}

fn comerciais_veiculados(motor: &PlayoutEngine) -> usize {
    motor
        .log()
        .entries
        .iter()
        .filter(|e| e.aired && e.item_type == "comercial")
        .count()
}

fn musicas_veiculadas(motor: &PlayoutEngine) -> usize {
    motor
        .log()
        .entries
        .iter()
        .filter(|e| e.aired && e.item_type == "musica")
        .count()
}

// ── NF-C1: espera pela hora ─────────────────────────────────────────

/// O caso do relatório: mapa carregado às 06:00 com comerciais às
/// 06:00, 07:00 e 08:00. Os das 07:00/08:00 NÃO podem tocar às
/// ~06:05–06:15; enquanto espera, a grade preenche com música.
#[test]
fn mapa_com_itens_futuros_espera_pela_hora_e_grade_preenche() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = motor_teste(relogio.clone());
    let erros = motor.carregar_mapa("06:00 55\n07:00 55\n08:00 55\n", &registro, &mut resolver);
    assert!(erros.is_empty(), "erros inesperados: {erros:?}");
    assert_eq!(motor.tamanho_fila(), 3);
    let (blocos, erros) = parse_grade_blocks("BLOCO 06:00-09:00 | PASTA=Musicas | REGRA=sorteio\n");
    assert!(erros.is_empty());
    let adicionados = motor.carregar_grade(&blocos, &mut resolver);
    assert!(adicionados > 0);

    motor.tocar();
    // Até às 06:59: só o comercial das 06:00 veiculou; a música da
    // grade preencheu a espera; os das 07:00/08:00 continuam na fila.
    renderizar_ate_minuto(&mut motor, &relogio, "2026-12-08T06:59:00-03:00");
    assert_eq!(comerciais_veiculados(&motor), 1, "só o das 06:00");
    assert!(
        musicas_veiculadas(&motor) >= 10,
        "a grade devia preencher a espera com música"
    );
    let comerciais_na_fila = motor
        .estado()
        .fila
        .iter()
        .filter(|i| i.tipo == "comercial")
        .count();
    assert_eq!(comerciais_na_fila, 2, "os das 07:00 e 08:00 esperam");

    // Às 07:00 o segundo comercial veicula; o das 08:00 continua a esperar.
    relogio.definir("2026-12-08T07:00:00-03:00");
    for _ in 0..500 {
        motor.renderizar(4410);
        if comerciais_veiculados(&motor) >= 2 {
            break;
        }
    }
    assert_eq!(comerciais_veiculados(&motor), 2, "o das 07:00 veiculou");
    let comerciais_na_fila = motor
        .estado()
        .fila
        .iter()
        .filter(|i| i.tipo == "comercial")
        .count();
    assert_eq!(comerciais_na_fila, 1, "só o das 08:00 espera");

    // Às 08:00 o terceiro veicula.
    relogio.definir("2026-12-08T08:00:00-03:00");
    for _ in 0..500 {
        motor.renderizar(4410);
        if comerciais_veiculados(&motor) >= 3 {
            break;
        }
    }
    assert_eq!(comerciais_veiculados(&motor), 3, "o das 08:00 veiculou");
}

// ── NF-A2: sequência persistente ───────────────────────────────────

/// Carregar a grade duas vezes (com um `Resolver` novo em cada
/// carga, como a aplicação faz): a segunda continua de onde a
/// primeira parou, não recomeça do primeiro ficheiro. A persistência
/// é o ficheiro `playit-sequencial.json` na pasta base.
#[test]
fn grade_sequencial_continua_de_onde_parou_entre_cargas() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let base = std::env::temp_dir().join(format!("playit-sequencial-teste-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("criar pasta de teste");
    let (blocos, erros) =
        parse_grade_blocks("BLOCO 06:00-06:10 | PASTA=Musicas | REGRA=sequencial\n");
    assert!(erros.is_empty());

    // Primeira carga: 10 músicas em ciclo alfabético.
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = motor_teste(relogio);
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let adicionados = motor.carregar_grade(&blocos, &mut resolver);
    assert_eq!(adicionados, 10);
    let estado = motor.estado();
    let titulos: Vec<_> = estado.fila.iter().map(|i| i.titulo.as_str()).collect();
    assert_eq!(titulos[0], "0001-negativa");
    assert_eq!(titulos[1], "0002-positiva");
    // Guardar os contadores como a aplicação faz.
    radio_core::sequencial::guardar(&base, &resolver.sequencial_atual()).expect("guardar");

    // Segunda carga, resolvedor novo (como na reposição/virar do dia),
    // semeado a partir do ficheiro: continua no índice 10 % 4 = 2.
    let relogio2 = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor2 = motor_teste(relogio2);
    let mut resolver2 = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    for (pasta, indice) in radio_core::sequencial::carregar(&base) {
        resolver2.definir_sequencial(&pasta, indice);
    }
    let adicionados2 = motor2.carregar_grade(&blocos, &mut resolver2);
    assert_eq!(adicionados2, 10);
    let estado2 = motor2.estado();
    let titulos2: Vec<_> = estado2.fila.iter().map(|i| i.titulo.as_str()).collect();
    assert_eq!(
        titulos2[0], "musica-a",
        "a segunda carga continua, não recomeça"
    );
    assert_eq!(titulos2[1], "musica-b");
    let _ = std::fs::remove_dir_all(&base);
}

// ── NF-A1: reposição da grade ──────────────────────────────────────

/// A reposição estava morta: `grade_ultimo_min_coberto` era o fim do
/// último bloco do dia, por isso `repor_grade` devolvia sempre 0.
/// Bloco de 6 h com teto de 240 itens cobre só até às 10:00; depois
/// de esvaziar a fila, a reposição tem de voltar a encher o bloco.
#[test]
fn repor_grade_repoe_quando_a_fila_esvazia() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = motor_teste(relogio);
    let (blocos, erros) = parse_grade_blocks("BLOCO 06:00-12:00 | PASTA=Musicas | REGRA=sorteio\n");
    assert!(erros.is_empty());
    let adicionados = motor.carregar_grade(&blocos, &mut resolver);
    assert_eq!(adicionados, 240, "teto de 240 itens por carga");
    assert_eq!(motor.tamanho_fila(), 240);

    motor.tocar();
    while motor.tamanho_fila() > 0 {
        motor.pular();
    }
    assert_eq!(motor.tamanho_fila(), 0);
    let repostos = motor.repor_grade(&mut resolver);
    assert_eq!(repostos, 12, "a reposição enche 12 itens do bloco atual");
    assert_eq!(motor.tamanho_fila(), 12);
}

// ── NF-C1/N3: a emergência é cortada pelo item fixo devido ──────────

/// Descodificador falso com a faixa de emergência LONGA (120 s): sem
/// ela, a emergência de 2 s acabava antes de a hora do item fixo
/// chegar e o teste não provava nada.
struct DecodificadorEmergenciaLonga;

impl Decodificador for DecodificadorEmergenciaLonga {
    fn decodificar(&self, caminho: &Path) -> Result<DecodedAudio, DecodeError> {
        let nome = caminho.to_string_lossy().into_owned();
        let duracao_ms = if nome.contains("emergencia") {
            120_000
        } else {
            2_000
        };
        let taxa = 44100u32;
        let frames = (duracao_ms as usize * taxa as usize) / 1000;
        Ok(DecodedAudio {
            samples: vec![0.5f32; frames * 2],
            sample_rate: taxa,
            channels: 2,
        })
    }
}

/// Sem grade e com o próximo item fixo a >3 s: o silêncio dispara a
/// emergência, mas às 07:00 o item devido tem de estar no ar — a
/// emergência é cortada (fade curto, log "cortado por item com
/// hora"), não toca até ao fim da faixa.
#[test]
fn emergencia_e_cortada_quando_o_item_fixo_fica_devido() {
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:55:00-03:00");
    let mut motor = PlayoutEngine::novo(
        EngineConfig {
            operador: "operador-teste".to_string(),
            ..EngineConfig::default()
        },
        Box::new(DecodificadorEmergenciaLonga),
        Box::new(relogio.clone()),
    );
    let erros = motor.carregar_mapa("07:00 55\n", &registro, &mut resolver);
    assert!(erros.is_empty(), "erros inesperados: {erros:?}");
    assert_eq!(motor.tamanho_fila(), 1);
    motor.definir_emergencia(vec![PathBuf::from("/radio/Emergencia/emergencia.wav")]);
    motor.tocar();
    // 5 s de silêncio (> 3 s do limite): a emergência dispara e fica
    // no ar (faixa de 120 s — sem o corte, tocava até às 06:57).
    for _ in 0..60 {
        motor.renderizar(4410);
        if motor.estado().atual.as_ref().map(|a| a.origem.as_str()) == Some("emergencia") {
            break;
        }
    }
    assert_eq!(
        motor.estado().atual.as_ref().map(|a| a.origem.as_str()),
        Some("emergencia"),
        "a emergência devia estar no ar antes das 07:00"
    );
    // Às 07:00 o item fixo fica devido: a emergência é cortada e o
    // comercial vai ao ar.
    relogio.definir("2026-12-08T07:00:00-03:00");
    for _ in 0..500 {
        motor.renderizar(4410);
        if motor.estado().atual.as_ref().map(|a| a.tipo.as_str()) == Some("comercial") {
            break;
        }
    }
    assert_eq!(
        motor.estado().atual.as_ref().map(|a| a.tipo.as_str()),
        Some("comercial"),
        "às 07:00 o item devido tem de estar no ar, não a emergência"
    );
    assert!(
        motor
            .log()
            .entries
            .iter()
            .any(|e| e.origin.as_str() == "emergencia"
                && e.cut_reason.as_deref() == Some("cortado por item com hora")),
        "a emergência cortada tem de ficar no log com o motivo"
    );
}

// ── B3: `repor_grade` repõe os itens fixos ──────────────────────────

/// Antes, a reposição só repunha músicas dos blocos: esvaziada a
/// fila, os itens fixos da grade perdiam-se. Agora ficam guardados
/// no motor na carga e voltam com a reposição (só os de hora futura,
/// sem duplicar os que já estão na fila).
#[test]
fn repor_grade_repoe_itens_fixos_da_grade() {
    use radio_core::map_parser::parse_grade;
    let (pastas, ficheiros) = radio_teste();
    let registro = RegistroCodigos::padrao();
    let mut resolver = Resolver::novo(&pastas, &registro, &ficheiros, 0);
    let relogio = RelogioControlavel::novo("2026-12-08T06:00:00-03:00");
    let mut motor = motor_teste(relogio.clone());
    let (grade, erros) =
        parse_grade("BLOCO 06:00-12:00 | PASTA=Musicas | REGRA=sorteio\n07:00 55\n");
    assert!(erros.is_empty(), "erros inesperados: {erros:?}");
    let adicionados =
        motor.carregar_grade_com_itens(&grade.blocos, &grade.itens_fixos, &mut resolver);
    assert!(adicionados > 0);
    assert_eq!(
        motor
            .estado()
            .fila
            .iter()
            .filter(|i| i.tipo == "comercial")
            .count(),
        1,
        "o item fixo das 07:00 entra na carga"
    );
    motor.tocar();
    // Às 06:00 o item fixo das 07:00 ainda não é devido e `pular()`
    // nunca o tiraria da fila — avançar o relógio para as 07:00,
    // para o esvaziamento cobrir também o item fixo.
    relogio.definir("2026-12-08T07:00:00-03:00");
    while motor.tamanho_fila() > 0 {
        motor.pular();
    }
    assert_eq!(motor.tamanho_fila(), 0);
    let repostos = motor.repor_grade(&mut resolver);
    assert_eq!(
        repostos, 13,
        "12 músicas + o item fixo das 07:00: {repostos}"
    );
    assert_eq!(motor.tamanho_fila(), 13);
    assert_eq!(
        motor
            .estado()
            .fila
            .iter()
            .filter(|i| i.tipo == "comercial")
            .count(),
        1,
        "o item fixo volta uma só vez"
    );
}
